use super::*;
use crate::document::Instruction;
use crate::vm::{IMAGE_SIZE, RELATIVE_DATE};
use std::cell::{Cell, OnceCell, RefCell};

const COMPARED_VALUES: usize = 1 << 17;
const FAR_LOCAL: u8 = 63;

#[derive(Clone, Copy)]
struct Needs {
    locals: u64,
    scope: u8,
    outside: bool,
}

pub(super) struct Reads {
    words: usize,
    slots: Vec<u64>,
    needs: Vec<Needs>,
}

pub(crate) struct Before<'a> {
    frame: &'a FrameState,
    reads: &'a Reads,
    changed: Vec<u64>,
    left: Cell<usize>,
    compared: RefCell<HashMap<[u32; 4], bool>>,
}

fn mark(slots: &mut [u64], slot: SlotId) -> bool {
    let word = slots.get_mut(slot.0 as usize / 64);
    word.map(|word| *word |= 1 << (slot.0 % 64)).is_some()
}

impl Reads {
    fn of(doc: &Document<'_>, slots: usize) -> Self {
        let words = slots.div_ceil(64);
        let none = Needs { locals: 0, scope: u8::MAX, outside: false };
        let count = doc.tree.nodes.len();
        let mut all = Self { words, slots: vec![0; words * count], needs: vec![none; count] };
        let mut order = vec![doc.root];
        let mut seen = vec![false; count];
        seen[doc.root.0 as usize] = true;
        let mut at = 0;
        while let Some(&id) = order.get(at) {
            at += 1;
            let node = &doc.tree.nodes[id.0 as usize];
            for &child in node.children.slice(&doc.tree.children).unwrap_or_default() {
                match seen.get_mut(child.0 as usize) {
                    Some(seen) if !*seen => {
                        *seen = true;
                        order.push(child);
                    }
                    _ => all.needs[id.0 as usize].outside = true,
                }
            }
        }
        for &id in order.iter().rev() {
            if all.collect(doc, id).is_none() {
                all.needs[id.0 as usize].outside = true;
            }
        }
        all
    }

    fn collect(&mut self, doc: &Document<'_>, id: NodeId) -> Option<()> {
        let node = doc.tree.node(id)?;
        let mut slots = vec![0; self.words];
        let mut needs = self.needs[id.0 as usize];
        if matches!(node.kind, 16 | 28) {
            needs.scope = node.locals;
        }
        for child in node.children.slice(&doc.tree.children)? {
            let (theirs, other) = (self.slots(*child)?, self.needs.get(child.0 as usize)?);
            slots.iter_mut().zip(theirs).for_each(|(slot, other)| *slot |= other);
            needs.locals |= other.locals;
            needs.scope = needs.scope.min(other.scope);
            needs.outside |= other.outside;
        }
        let mut code = Vec::new();
        for property in node.properties.slice(&doc.tree.properties)? {
            match property.value {
                PropertyValue::Binding(slot) => needs.outside |= !mark(&mut slots, slot),
                PropertyValue::Expression(expr) => code.push((expr, true)),
                _ => (),
            }
        }
        let mut at = 0;
        while let Some(&(expr, own)) = code.get(at) {
            at += 1;
            let range = doc.program.expressions.get(expr.0 as usize)?;
            for instruction in range.slice(&doc.program.instructions)? {
                let next = match *instruction {
                    Instruction::Apply(expr, _) => (expr, false),
                    Instruction::Each(_, expr, _) => (expr, own),
                    Instruction::Slot(slot) => {
                        needs.outside |= !mark(&mut slots, slot);
                        continue;
                    }
                    Instruction::Local(local) if own => {
                        needs.locals |= 1 << local.min(FAR_LOCAL);
                        continue;
                    }
                    Instruction::Host(..) | Instruction::Call(IMAGE_SIZE | RELATIVE_DATE, _) => {
                        needs.outside = true;
                        continue;
                    }
                    _ => continue,
                };
                if !code.contains(&next) {
                    code.push(next);
                }
            }
        }
        let start = id.0 as usize * self.words;
        self.slots[start..start + self.words].copy_from_slice(&slots);
        self.needs[id.0 as usize] = needs;
        Some(())
    }

    fn slots(&self, id: NodeId) -> Option<&[u64]> {
        let start = id.0 as usize * self.words;
        self.slots.get(start..start + self.words)
    }
}

impl<'a> Before<'a> {
    pub(super) fn new(
        frame: &'a FrameState,
        doc: &Document<'_>,
        reads: &'a OnceCell<Reads>,
        state: &FrameState,
    ) -> Self {
        let reads = reads.get_or_init(|| Reads::of(doc, state.slots.len()));
        let mut changed = vec![0; reads.words];
        for &slot in &state.written {
            mark(&mut changed, slot);
        }
        Self {
            frame,
            reads,
            changed,
            left: COMPARED_VALUES.into(),
            compared: RefCell::default(),
        }
    }

    fn identical(&self, values: Values<'_>, a: Value, b: Value) -> bool {
        let Some(left) = self.left.get().checked_sub(1) else {
            return false;
        };
        self.left.set(left);
        let text = |a, b| a == b || matches!((values.string(a), values.string(b)), (Ok(a), Ok(b)) if a == b);
        let all = |a: &[Value], b: &[Value]| {
            a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| self.identical(values, a, b))
        };
        match (a, b) {
            (Value::Double(a), Value::Double(b)) => a.to_bits() == b.to_bits(),
            _ if a == b => true,
            (Value::String(a), Value::String(b)) => text(a, b),
            (Value::List(a), Value::List(b)) => {
                matches!((values.list(a), values.list(b)), (Ok(a), Ok(b)) if all(a, b))
            }
            (Value::Record(a), Value::Record(b)) => match (values.record(a), values.record(b)) {
                (Ok((names, a)), Ok((others, b))) => {
                    names.len() == others.len()
                        && names.iter().zip(others).all(|(&a, &b)| text(a, b))
                        && all(a, b)
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn same(&self, values: Values<'_>, a: Value, b: Value) -> bool {
        let pair = match (a, b) {
            (Value::List(a), Value::List(b)) if a != b => [a.start, a.count, b.start, b.count],
            (Value::Record(a), Value::Record(b)) if a != b => [a, u32::MAX, b, u32::MAX],
            _ => return self.identical(values, a, b),
        };
        let known = self.compared.borrow().get(&pair).copied();
        known.unwrap_or_else(|| {
            let same = self.identical(values, a, b);
            self.compared.borrow_mut().insert(pair, same);
            same
        })
    }

    fn keeps(&self, node: NodeId, at: usize, values: Values<'_>, scope: &[Value]) -> Option<Range<u32>> {
        let reads = self.reads;
        let needs = reads.needs.get(node.0 as usize)?;
        let old = self.frame;
        let was = old.instances[at].locals.slice(&old.locals)?;
        let changed = reads.slots(node)?.iter().zip(&self.changed).any(|(a, b)| a & b != 0);
        if needs.outside
            || changed
            || was.len() != scope.len()
            || usize::from(needs.scope) < scope.len()
            || scope.len() > usize::from(FAR_LOCAL)
        {
            return None;
        }
        let mut locals = was.iter().zip(scope).enumerate();
        if !locals.all(|(at, (&a, &b))| needs.locals & 1 << at == 0 || self.same(values, a, b)) {
            return None;
        }
        let below = old.instances[at + 1..].iter();
        let below = below.take_while(|i| i.parent.is_some_and(|p| p as usize >= at)).count();
        let range = at as u32..(at + 1 + below) as u32;
        (!old.lists.values().any(|list| range.contains(&list.instance))).then_some(range)
    }
}

impl Turn<'_, '_> {
    pub(super) fn keep(&mut self, node: NodeId, id: u32, scope: &[Value]) -> Result<bool> {
        let (Some(before), Some(at)) = (&self.ids.before, self.ids.place()) else {
            return Ok(false);
        };
        let Some(range) = before.keeps(node, at, self.values(), scope) else {
            return Ok(false);
        };
        let old = before.frame;
        let below = range.len() - 1;
        self.budget.charge(below)?;
        let state = &mut *self.state;
        if state.instances.len() + below > 100_000 + state.leaving {
            return Err(Error::Limit("element count"));
        }
        for instance in &old.instances[at..range.end as usize] {
            let start = state.properties.len() as u32;
            let properties = instance.properties.slice(&old.properties).ok_or(Error::InvalidReference)?;
            state.properties.extend_from_slice(properties);
            let properties = TableRange { start, ..instance.properties };
            if instance.identity == state.instances[id as usize].identity {
                state.instances[id as usize].properties = properties;
                continue;
            }
            let locals = instance.locals.slice(&old.locals).and_then(|all| all.get(scope.len()..));
            let start = state.locals.len() as u32;
            state.locals.extend_from_slice(scope);
            state.locals.extend_from_slice(locals.ok_or(Error::InvalidReference)?);
            state.instances.push(Instance {
                parent: instance.parent.map(|parent| parent - range.start + id),
                properties,
                locals: TableRange { start, ..instance.locals },
                ..*instance
            });
        }
        let place = |instance: u32, property: usize| {
            let new = instance - range.start + id;
            let start = old.instances[instance as usize].properties.start;
            (new, property - start as usize + state.instances[new as usize].properties.start as usize)
        };
        state.dependencies.copy(&old.dependencies, &range, place);
        let from = old.watches.partition_point(|watch| watch.instance < range.start);
        for watch in old.watches[from..].iter().take_while(|watch| watch.instance < range.end) {
            let (instance, property) = place(watch.instance, watch.property);
            state.watches.push(changes::Watch { instance, property, ..*watch });
        }
        for (at, &word) in before.reads.slots(node).unwrap_or_default().iter().enumerate() {
            let mut left = word;
            while left != 0 {
                let slot = SlotId(at as u32 * 64 + left.trailing_zeros());
                left &= left - 1;
                if old.dependencies.rebuilds(slot) {
                    state.dependencies.require_rebuild(&[slot]);
                }
            }
        }
        self.ids.pass(below);
        Ok(true)
    }
}
