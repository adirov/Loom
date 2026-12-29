use super::changes::identical;
use super::*;
use crate::document::Instruction;
use std::cell::RefCell;

const ALWAYS: u8 = 1;
pub(super) const ORDINAL: u8 = 2;
pub(super) const SLOTS: u8 = 4;
pub(super) const HOST: u8 = 8;
const KNOWN: u8 = 16;
pub(super) const SIZES: u8 = 32;
const UNSET: u32 = u32::MAX;
const EAGER_LIMIT: usize = 512;

pub(super) struct RowPlan {
    pub(super) ordinal: usize,
    pub(super) keeps: bool,
    pub(super) shifts: bool,
    pub(super) checks: ChecksTable,
}

pub(super) enum ChecksTable {
    Empty,
    Ready {
        ranges: Vec<TableRange>,
        items: Vec<(u32, u8)>,
    },
    Lazy(LazyChecks),
}

pub(super) struct LazyChecks {
    uses: Uses,
    ranges: Vec<TableRange>,
    items: Vec<(u32, u8)>,
}

#[derive(Default)]
pub(super) struct Plans {
    pub(super) rows: RefCell<HashMap<NodeId, RowPlan>>,
    pub elements: RefCell<kept_elements::Elements>,
    pub headers: HashMap<NodeId, std::sync::Arc<row_facts::HeaderPlan>>,
    pub slot_uses: RefCell<HashMap<(NodeId, SlotId, Option<Box<str>>), patch_rows::SlotUse>>,
    pub locals: RefCell<Vec<kept_elements::Locals>>,
    compared: RefCell<Vec<(Value, Value, bool)>>,
}

#[derive(Clone, Copy)]
pub(super) struct Before<'a> {
    pub frame: &'a FrameState,
    pub refreshing: bool,
    pub plans: &'a Plans,
}

impl Plans {
    pub(super) fn before<'a>(&'a self, doc: &Document<'_>, frame: &'a FrameState, written: &[SlotId]) -> Before<'a> {
        self.compared.borrow_mut().clear();
        self.locals.borrow_mut().clear();
        let mut elements = self.elements.borrow_mut();
        if elements.look(doc, frame, written).is_none() {
            elements.needs.clear();
        }
        Before { frame, plans: self, refreshing: false }
    }
}

pub(super) struct Uses {
    ordinal: usize,
    known: Vec<u8>,
    seen: Vec<u32>,
    walks: u32,
    left: Vec<ExprId>,
}

impl Uses {
    pub(super) fn new(ordinal: usize) -> Self {
        Self {
            ordinal,
            known: Vec::new(),
            seen: Vec::new(),
            walks: 0,
            left: Vec::new(),
        }
    }

    pub(super) fn code<'a>(doc: &'a Document<'_>, expression: ExprId) -> Result<&'a [Instruction]> {
        let program = &doc.program;
        let range = program.expressions.get(expression.0 as usize);
        range.and_then(|range| range.slice(&program.instructions)).ok_or(Error::InvalidReference)
    }

    fn step(&self, op: &Instruction) -> (u8, Option<ExprId>) {
        match *op {
            Instruction::Slot(_) => (SLOTS, None),
            Instruction::Local(at) if at as usize == self.ordinal => (ORDINAL, None),
            Instruction::Host(..) => (HOST, None),
            Instruction::Call(call, _) if call == crate::vm::IMAGE_SIZE => (SIZES, None),
            Instruction::Apply(next, _) | Instruction::Each(_, next, _) => (0, Some(next)),
            _ => (0, None),
        }
    }

    pub(super) fn of(&mut self, doc: &Document<'_>, value: PropertyValue) -> Result<u8> {
        let expression = match value {
            PropertyValue::Expression(expression) => expression,
            PropertyValue::Binding(_) => return Ok(SLOTS),
            _ => return Ok(0),
        };
        let mut uses = 0;
        for op in Self::code(doc, expression)? {
            let (bits, next) = self.step(op);
            uses |= bits;
            if let Some(next) = next {
                let inner = self.function(doc, next)?;
                uses |= if matches!(op, Instruction::Apply(..)) { inner & !ORDINAL } else { inner };
            }
        }
        Ok(uses)
    }

    pub(super) fn function(&mut self, doc: &Document<'_>, function: ExprId) -> Result<u8> {
        let at = function.0 as usize;
        if self.known.is_empty() {
            let count = doc.program.expressions.len();
            self.known.resize(count, 0);
            self.seen.resize(count, 0);
        }
        let known = *self.known.get(at).ok_or(Error::InvalidReference)?;
        if known != 0 {
            return Ok(known & !KNOWN);
        }
        self.walks += 1;
        self.left.push(function);
        let mut uses = 0;
        while let Some(expression) = self.left.pop() {
            let code = Self::code(doc, expression)?;
            let at = expression.0 as usize;
            if self.known[at] != 0 {
                uses |= self.known[at] & !KNOWN;
            } else if std::mem::replace(&mut self.seen[at], self.walks) != self.walks {
                for op in code {
                    let (bits, next) = self.step(op);
                    uses |= bits;
                    self.left.extend(next);
                }
            }
        }
        self.known[at] = uses | KNOWN;
        Ok(uses)
    }
}

impl LazyChecks {
    pub(super) fn of(&mut self, doc: &Document<'_>, id: NodeId) -> Result<&[(u32, u8)]> {
        let index = id.0 as usize;
        let range = *self.ranges.get(index).ok_or(Error::InvalidReference)?;
        let range = if range.start == UNSET {
            let range = collect_checks(doc, id, &mut self.uses, &mut self.items)?;
            self.ranges[index] = range;
            range
        } else {
            range
        };
        Ok(range.slice(&self.items).unwrap_or(&[]))
    }
}

fn collect_checks(
    doc: &Document<'_>,
    id: NodeId,
    uses: &mut Uses,
    items: &mut Vec<(u32, u8)>,
) -> Result<TableRange> {
    let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
    let properties = node.properties.slice(&doc.tree.properties).ok_or(Error::InvalidReference)?;
    let start = items.len() as u32;
    for (at, property) in properties.iter().enumerate() {
        if node.kind == 16 && property.key == 40 {
            continue;
        }
        let bits = uses.of(doc, property.value)?;
        let strict = is_strict(node.kind, property.key);
        let always = bits & SIZES != 0 || strict && bits & SLOTS != 0;
        let mask = if always { ALWAYS } else { 0 } | bits & ORDINAL;
        if mask != 0 {
            items.push((at as u32, mask));
        }
    }
    Ok(TableRange {
        start,
        count: items.len() as u32 - start,
    })
}

impl RowPlan {
    pub(super) fn new(doc: &Document<'_>, list: &Node) -> Result<Self> {
        let ordinal = list.locals as usize + 1;
        let mut keeps = true;
        let mut shifts = true;
        let mut left = list.children.slice(&doc.tree.children).ok_or(Error::InvalidReference)?.to_vec();
        let node_count = doc.tree.nodes.len();
        let eager = node_count <= EAGER_LIMIT;
        let mut seen = vec![false; node_count];
        let mut reads = Uses::new(ordinal);
        let mut ranges = if eager {
            vec![TableRange::default(); node_count]
        } else {
            Vec::new()
        };
        let mut items = Vec::new();
        while let Some(id) = left.pop() {
            let Some(visited) = seen.get_mut(id.0 as usize) else {
                return Err(Error::InvalidReference);
            };
            if std::mem::replace(visited, true) {
                continue;
            }
            let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
            left.extend(node.children.slice(&doc.tree.children).ok_or(Error::InvalidReference)?);
            if matches!(node.kind, 16 | 28) && node.locals as usize <= ordinal {
                shifts = false;
            }
            if node.kind == 16 {
                let properties = node.properties.slice(&doc.tree.properties).ok_or(Error::InvalidReference)?;
                for property in properties {
                    if property.key == 40 {
                        let uses = reads.of(doc, property.value)?;
                        keeps &= uses & (SLOTS | HOST | SIZES) == 0;
                        shifts &= uses & ORDINAL == 0;
                    }
                }
            }
            if eager {
                ranges[id.0 as usize] = collect_checks(doc, id, &mut reads, &mut items)?;
            }
        }
        let checks = if eager {
            if items.is_empty() {
                ChecksTable::Empty
            } else {
                ChecksTable::Ready { ranges, items }
            }
        } else {
            ChecksTable::Lazy(LazyChecks {
                uses: reads,
                ranges: vec![TableRange { start: UNSET, count: 0 }; node_count],
                items,
            })
        };
        Ok(Self {
            ordinal,
            keeps,
            shifts,
            checks,
        })
    }
}

pub(super) fn is_only_local(node: &Node, scope: usize, key: u16) -> bool {
    node.kind == 28 && node.properties.count == 1 && node.locals as usize == scope && key == 39
}

pub(super) fn is_strict(kind: u8, key: u16) -> bool {
    kind == 28 || matches!(key, 39 | 40 | 276 | 290)
}

pub(crate) struct Kept {
    pub(crate) start: usize,
    pub(crate) from: usize,
    pub(crate) count: usize,
    pub(crate) lists: bool,
}

pub(super) struct Checked {
    instance: u32,
    source: PropertyValue,
    property: usize,
    value: Value,
    reads: Vec<SlotId>,
}

fn span(items: &[Instance], of: fn(&Instance) -> TableRange) -> Range<usize> {
    let mut used = items.iter().map(of).filter(|range| range.count > 0);
    let first = used.next().unwrap_or_default();
    let last = used.next_back().unwrap_or(first);
    first.start as usize..(last.start + last.count) as usize
}

impl<'a> Turn<'a, '_> {
    fn row_plan_flags(&self, before: Before<'_>, id: NodeId) -> Result<(usize, bool, bool)> {
        if let Some(plan) = before.plans.rows.borrow().get(&id) {
            return Ok((plan.ordinal, plan.keeps, plan.shifts));
        }
        let node = self.doc.tree.node(id).ok_or(Error::InvalidReference)?;
        let plan = RowPlan::new(self.doc, node)?;
        let flags = (plan.ordinal, plan.keeps, plan.shifts);
        before.plans.rows.borrow_mut().insert(id, plan);
        Ok(flags)
    }

    pub(super) fn keep_row(&mut self, row: u32, scope: &[Value]) -> Result<bool> {
        let (Some(before), Some(from)) = (self.before.filter(|old| !old.refreshing), self.ids.found()) else {
            return Ok(false);
        };
        let list_node = self.state.instances[row as usize].node;
        let (ordinal, keeps, shifts) = self.row_plan_flags(before, list_node)?;
        if !keeps {
            return Ok(false);
        }
        let old = before.frame;
        let inside = |i: &&Instance| i.parent.is_some_and(|parent| parent as usize >= from);
        let to = from + 1 + old.instances[from + 1..].iter().take_while(inside).count();
        let known = old.instances[from]
            .locals
            .slice(&old.locals)
            .ok_or(Error::InvalidReference)?;
        if known.len() != scope.len()
            || old.lists.values().any(|list| (from..to).contains(&(list.instance as usize)))
            || old.watches.iter().any(|watch| (from..to).contains(&(watch.instance as usize)))
        {
            return Ok(false);
        }
        let mut moved = None;
        for (at, (&a, &b)) in known.iter().zip(scope).enumerate() {
            if self.same_local(before, at, a, b) {
                continue;
            }
            if at != ordinal || !shifts {
                return Ok(false);
            }
            moved = Some((at, b));
        }
        let mark = self.state.arena.mark();
        let Some(checked) = self.check_row(before, list_node, from..to, moved)? else {
            self.state.arena.rewind(mark);
            return Ok(false);
        };
        self.copy_row(old, from..to, row, moved.as_slice(), checked)?;
        self.ids.skip(from, to);
        Ok(true)
    }

    pub(super) fn same_local(&self, before: Before<'_>, at: usize, old: Value, new: Value) -> bool {
        let mut compared = before.plans.compared.borrow_mut();
        if let Some(&(a, b, same)) = compared.get(at)
            && (a, b) == (old, new)
        {
            return same;
        }
        let mut remaining = crate::values::STRING_BYTES;
        let same = identical(self.values(), old, new, &mut remaining) == Some(true);
        if matches!(new, Value::List(_) | Value::Record(_)) {
            if compared.len() <= at {
                compared.resize(at + 1, (Value::Null, Value::Null, true));
            }
            compared[at] = (old, new, same);
        }
        same
    }

    fn check_row(
        &mut self,
        before: Before<'_>,
        list_node: NodeId,
        rows: Range<usize>,
        moved: Option<(usize, Value)>,
    ) -> Result<Option<Vec<Checked>>> {
        let old = before.frame;
        let wanted = ALWAYS | if moved.is_some() { ORDINAL } else { 0 };
        let mut asked: Vec<(usize, u32)> = Vec::new();
        {
            let mut plans = before.plans.rows.borrow_mut();
            let plan = plans.get_mut(&list_node).ok_or(Error::InvalidReference)?;
            match &mut plan.checks {
                ChecksTable::Empty => {}
                ChecksTable::Ready { ranges, items } => {
                    for (at, instance) in old.instances[rows.clone()].iter().enumerate() {
                        if instance.properties.count == 0 {
                            continue;
                        }
                        let Some(checks) = ranges
                            .get(instance.node.0 as usize)
                            .and_then(|range| range.slice(items))
                        else {
                            continue;
                        };
                        let due = checks.iter().filter(|check| check.1 & wanted != 0);
                        asked.extend(due.map(|check| ((instance.properties.start + check.0) as usize, (rows.start + at) as u32)));
                    }
                }
                ChecksTable::Lazy(cache) => {
                    for (at, instance) in old.instances[rows.clone()].iter().enumerate() {
                        if instance.properties.count == 0 {
                            continue;
                        }
                        let checks = cache.of(self.doc, instance.node)?;
                        let due = checks.iter().filter(|check| check.1 & wanted != 0);
                        asked.extend(due.map(|check| ((instance.properties.start + check.0) as usize, (rows.start + at) as u32)));
                    }
                }
            }
        }
        let properties = span(&old.instances[rows.clone()], |i| i.properties);
        if !self.state.written.is_empty() {
            let written = &self.state.written;
            let due = old.dependencies.within(properties).iter().filter(|consumer| consumer.reads_any(written));
            asked.extend(due.map(|consumer| (consumer.property, consumer.instance)));
        }
        asked.sort_unstable();
        asked.dedup();
        let mut checked = Vec::with_capacity(asked.len());
        let mut remaining = crate::values::STRING_BYTES;
        let mut scope = Vec::new();
        for (property, index) in asked {
            let instance = &old.instances[index as usize];
            let node = self.doc.tree.node(instance.node).ok_or(Error::InvalidReference)?;
            let start = instance.properties.start as usize;
            let source = node
                .properties
                .slice(&self.doc.tree.properties)
                .and_then(|all| all.get(property - start))
                .ok_or(Error::InvalidReference)?;
            scope.clear();
            scope.extend_from_slice(instance.locals.slice(&old.locals).ok_or(Error::InvalidReference)?);
            if let Some((at, value)) = moved
                && let Some(local) = scope.get_mut(at)
            {
                *local = value;
            }
            if node.kind == 28 {
                scope.resize(node.locals as usize, Value::Null);
                scope.extend(old.properties[start..property].iter().map(|p| p.value));
            }
            self.budget.charge(1)?;
            self.state.reads.clear();
            let mark = self.state.arena.mark();
            let value = match source.value {
                PropertyValue::Expression(expression) => self.eval(expression, &scope)?,
                PropertyValue::Binding(slot) => {
                    self.state.reads.push(slot);
                    *self.state.slots.get(slot.0 as usize).ok_or(Error::InvalidReference)?
                }
                _ => continue,
            };
            let known = old.properties[property].value;
            let same = identical(self.values(), known, value, &mut remaining) == Some(true);
            let strict = is_strict(node.kind, source.key);
            if !same
                && (strict
                    || source.key == 38 && self.values().truth(known)? != self.values().truth(value)?)
            {
                return Ok(None);
            }
            if same {
                self.state.arena.rewind(mark);
            }
            if strict {
                self.state.dependencies.require_rebuild(&self.state.reads);
            }
            checked.push(Checked {
                instance: index,
                source: source.value,
                property,
                value: if same { known } else { value },
                reads: self.state.reads.clone(),
            });
        }
        Ok(Some(checked))
    }

    pub(super) fn copy_row(
        &mut self,
        old: &FrameState,
        rows: Range<usize>,
        row: u32,
        moved: &[(usize, Value)],
        checked: Vec<Checked>,
    ) -> Result<()> {
        let inner = &old.instances[rows.start + 1..rows.end];
        self.budget.charge(inner.len())?;
        if self.state.instances.len() + inner.len() > self.hosts.element_limit + self.state.leaving {
            return Err(Error::Limit("element count"));
        }
        let properties = span(&old.instances[rows.clone()], |i| i.properties);
        let locals = span(inner, |i| i.locals);
        let property_shift = self.state.properties.len() as i64 - properties.start as i64;
        let local_shift = self.state.locals.len() as i64 - locals.start as i64;
        let instance_shift = i64::from(row) - rows.start as i64;
        let shifted = |range: TableRange, by: i64| TableRange {
            start: if range.count == 0 { 0 } else { (i64::from(range.start) + by) as u32 },
            count: range.count,
        };
        self.state.properties.extend_from_slice(&old.properties[properties.clone()]);
        self.state.locals.extend_from_slice(&old.locals[locals]);
        self.state.instances[row as usize].properties = shifted(old.instances[rows.start].properties, property_shift);
        for instance in inner {
            let locals = shifted(instance.locals, local_shift);
            for &(at, value) in moved {
                if at < locals.count as usize {
                    self.state.locals[locals.start as usize + at] = value;
                }
            }
            self.state.instances.push(Instance {
                parent: instance.parent.map(|parent| (i64::from(parent) + instance_shift) as u32),
                properties: shifted(instance.properties, property_shift),
                locals,
                ..*instance
            });
        }
        if !inner.is_empty() && checked.iter().all(|next| old.properties[next.property].value == next.value) {
            self.state.kept.push(Kept {
                start: row as usize + 1,
                from: rows.start + 1,
                count: inner.len(),
                lists: old.instances[rows.clone()].iter().any(|instance| instance.kind == 16),
            });
        }
        let mut checked = checked.into_iter().peekable();
        for consumer in old.dependencies.within(properties) {
            while let Some(next) = checked.next_if(|next| next.property < consumer.property) {
                self.keep_checked(next, instance_shift, property_shift);
            }
            match checked.next_if(|next| next.property == consumer.property) {
                Some(next) => self.keep_checked(next, instance_shift, property_shift),
                None => {
                    let instance = (i64::from(consumer.instance) + instance_shift) as u32;
                    let property = (consumer.property as i64 + property_shift) as usize;
                    self.state.dependencies.copy(consumer, instance, property);
                }
            }
        }
        for next in checked {
            self.keep_checked(next, instance_shift, property_shift);
        }
        Ok(())
    }

    fn keep_checked(&mut self, mut next: Checked, instance_shift: i64, property_shift: i64) {
        let property = (next.property as i64 + property_shift) as usize;
        self.state.properties[property].value = next.value;
        let instance = (i64::from(next.instance) + instance_shift) as u32;
        self.state.dependencies.add(instance, property, next.source, &mut next.reads);
    }
}
