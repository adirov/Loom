use super::*;
use crate::document::Instruction;

const SECTION: u16 = 198;
const STICKY: u16 = 136;
const CONDITION: u16 = 38;
const KEY: u16 = 40;
const ROW_HEIGHT: u16 = 290;
const TEMPLATE_DEPTH: usize = 128;

#[derive(Debug, Default, PartialEq)]
pub struct RowFacts {
    pub keys: Vec<u64>,
    pub sections: Vec<usize>,
    pub heights: Vec<f64>,
    pub sticky: Vec<usize>,
    pub sticky_nodes: Vec<u32>,
    pub fixed: bool,
    pub linked: bool,
}

fn height_hint(value: Option<f64>) -> f64 {
    value.filter(|h| (0.0..=i32::MAX as f64).contains(h)).unwrap_or(-1.0)
}

impl RowFacts {
    fn follow(&mut self, edit: Edit, news: Self) -> bool {
        let old = edit.start..edit.old_end;
        let moved = edit.old_end != edit.new_end;
        let through = edit.old_end;
        let (kept, grown) = (self.keys.len() - through, news.keys.len());
        let mut changed = moved
            || self.keys[old.start..through] != news.keys
            || !self.heights.is_empty() && self.heights[old.start..through] != news.heights;
        for (known, news) in [(&mut self.sections, &news.sections), (&mut self.sticky, &news.sticky)] {
            let from = known.partition_point(|&row| row < old.start);
            let to = known.partition_point(|&row| row < through);
            changed |= known[from..to] != news[..];
            if moved {
                for row in &mut known[to..] {
                    *row = *row - through + old.start + grown;
                }
            }
            if known[from..to] != news[..] {
                known.splice(from..to, news.iter().copied());
            }
        }
        if grown > through - old.start {
            crate::values::room(&mut self.keys, grown - (through - old.start));
        }
        self.keys.splice(old.start..through, news.keys);
        if !self.heights.is_empty() || !news.heights.is_empty() {
            if news.heights.len() > through - old.start {
                crate::values::room(&mut self.heights, news.heights.len() - (through - old.start));
            }
            self.heights.splice(old.start..through, news.heights);
        }
        debug_assert_eq!(self.keys.len(), old.start + grown + kept);
        changed |= self.fixed != (self.fixed || news.fixed);
        self.fixed |= news.fixed;
        self.linked = news.linked;
        changed
    }
}

#[derive(Clone, Copy)]
enum FastExpr {
    Const(Value),
    Item,
    Ordinal,
    ItemField(StringId, ExprId),
    ItemFieldEq {
        field: StringId,
        expected: Value,
        equal: bool,
        expr: ExprId,
    },
    PrevFieldNeq {
        slot: SlotId,
        field: StringId,
        expr: ExprId,
    },
    RowCalculation(PropertyValue),
    General(PropertyValue),
}

impl FastExpr {
    fn classify(doc: &Document<'_>, item_local: Option<u8>, value: PropertyValue) -> Self {
        match value {
            PropertyValue::Constant(v) => Self::Const(v),
            PropertyValue::Expression(expr) => {
                let Some(item_local) = item_local else {
                    return Self::General(value);
                };
                let Some(code) = doc
                    .program
                    .expressions
                    .get(expr.0 as usize)
                    .and_then(|r| r.slice(&doc.program.instructions))
                else {
                    return Self::General(value);
                };
                let ord_local = item_local.checked_add(1);
                match code {
                    [Instruction::Local(slot)] if *slot == item_local => Self::Item,
                    [Instruction::Local(slot)] if Some(*slot) == ord_local => Self::Ordinal,
                    [Instruction::Local(slot), Instruction::Field(field)]
                        if *slot == item_local =>
                    {
                        Self::ItemField(*field, expr)
                    }
                    [
                        Instruction::Local(slot),
                        Instruction::Field(field),
                        Instruction::Push(expected),
                        Instruction::Binary(op @ (5 | 6)),
                    ] if *slot == item_local => Self::ItemFieldEq {
                        field: *field,
                        expected: *expected,
                        equal: *op == 5,
                        expr,
                    },
                    [
                        Instruction::Push(expected),
                        Instruction::Local(slot),
                        Instruction::Field(field),
                        Instruction::Binary(op @ (5 | 6)),
                    ] if *slot == item_local => Self::ItemFieldEq {
                        field: *field,
                        expected: *expected,
                        equal: *op == 5,
                        expr,
                    },
                    [
                        Instruction::Local(o1),
                        Instruction::Push(Value::Int(0)),
                        Instruction::Binary(5),
                        Instruction::ShortCircuit(12, 13),
                        Instruction::Local(m1),
                        Instruction::Field(f1),
                        Instruction::Slot(slot),
                        Instruction::Local(o2),
                        Instruction::Push(Value::Int(1)),
                        Instruction::Binary(1),
                        Instruction::Index,
                        Instruction::Field(f2),
                        Instruction::Binary(6),
                    ] if Some(*o1) == ord_local
                        && Some(*o2) == ord_local
                        && *m1 == item_local
                        && *f1 == *f2 =>
                    {
                        Self::PrevFieldNeq {
                            slot: *slot,
                            field: *f1,
                            expr,
                        }
                    }
                    _ if Self::reads_only_item(doc, code, item_local) => Self::RowCalculation(value),
                    _ => Self::General(value),
                }
            }
            _ => Self::General(value),
        }
    }

    fn reads_only_item(doc: &Document<'_>, code: &[Instruction], item: u8) -> bool {
        let (code, item) = match code {
            [Instruction::Local(at), Instruction::Apply(body, 1)] if *at == item => {
                let Ok(body) = kept_rows::Uses::code(doc, *body) else {
                    return false;
                };
                (body, 0)
            }
            _ => (code, item),
        };
        code.iter().all(|op| match op {
            Instruction::Local(at) => *at == item,
            Instruction::Push(_)
            | Instruction::Field(_)
            | Instruction::Index
            | Instruction::Unary(_)
            | Instruction::Binary(_)
            | Instruction::ShortCircuit(..)
            | Instruction::Jump(_)
            | Instruction::JumpIfFalse(_)
            | Instruction::Call(6..=9, 1) => true,
            _ => false,
        })
    }

    fn needs_scope(self) -> bool {
        matches!(self, Self::RowCalculation(_) | Self::General(_))
    }

    fn ties(self) -> Ties {
        match self {
            Self::Ordinal => Ties { place: true, ..Ties::default() },
            Self::PrevFieldNeq { slot, .. } => Ties { before: Some(slot), ..Ties::default() },
            Self::General(_) => Ties { free: true, ..Ties::default() },
            _ => Ties::default(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Ties {
    free: bool,
    place: bool,
    before: Option<SlotId>,
}

impl Ties {
    fn add(&mut self, expr: FastExpr) {
        let more = expr.ties();
        self.free |= more.free || matches!((self.before, more.before), (Some(a), Some(b)) if a != b);
        self.place |= more.place;
        self.before = self.before.or(more.before);
    }
}

enum HeaderStep {
    Skip,
    If {
        cond: FastExpr,
        then_step: Option<u32>,
        else_step: Option<u32>,
    },
    Group {
        children: Range<usize>,
    },
    Let {
        locals: u8,
        props: Vec<Option<PropertyValue>>,
        children: Range<usize>,
    },
    Leaf {
        sticky: Option<FastExpr>,
        section: Option<FastExpr>,
    },
}

pub struct HeaderInputs {
    pub headed: bool,
    pub sticky: Vec<u32>,
    pub expressions: Vec<u32>,
    pub reads_index: bool,
    pub reach: u8,
    pub single: Option<u32>,
}

pub(super) struct HeaderPlan {
    expressions: Vec<ExprId>,
    sticky_nodes: Vec<u32>,
    steps: Vec<HeaderStep>,
    links: Vec<u32>,
    roots: Range<usize>,
    has_headed: bool,
    needs_scope: bool,
    ties: Ties,
}

fn adjacent_rows(code: &[Instruction], slot: SlotId, field: Option<StringId>, ordinal: u8) -> Option<u8> {
    use Instruction::*;
    let mut targets = std::collections::HashSet::new();
    for op in code {
        match op {
            Jump(at) | JumpIfFalse(at) | ShortCircuit(_, at) => { targets.insert(*at as usize); }
            Push(_) | Slot(_) | Local(_) | Field(_) | Index | Unary(_) | Binary(_) | Call(..) | Concat(_) => {}
            _ => return None,
        }
    }
    let mut reach = 1;
    let mut at = 0;
    while at < code.len() {
        let start = at;
        match code[at] {
            Slot(id) if id == slot => {
                at += 1;
                if let Some(name) = field {
                    if !matches!(code.get(at), Some(Field(key)) if *key == name) { return None; }
                    at += 1;
                }
                match &code[at..] {
                    [Local(i), Index, ..] if *i == ordinal => at += 2,
                    [Local(i), Push(Value::Int(step)), Binary(0 | 1), Index, ..]
                        if *i == ordinal && (-8..=8).contains(step) => {
                        reach = reach.max(step.unsigned_abs() as u8);
                        at += 4;
                    }
                    _ => return None,
                }
            }
            Local(i) if i == ordinal => {
                if !matches!(&code[at..], [Local(_), Push(Value::Int(0)), Binary(5 | 6), ..]) { return None; }
                at += 3;
            }
            _ => at += 1,
        }
        if (start + 1..at).any(|i| targets.contains(&i)) { return None; }
    }
    Some(reach)
}

impl HeaderPlan {
    fn reach(&self, doc: &Document<'_>, node: &Node) -> Option<u8> {
        let PropertyValue::Expression(id) = property(doc, node, row_search::ITEMS)? else { return None };
        let (slot, field) = match kept_rows::Uses::code(doc, id).ok()? {
            [Instruction::Slot(slot)] => (*slot, None),
            [Instruction::Slot(slot), Instruction::Field(field)] => (*slot, Some(*field)),
            _ => return None,
        };
        let ordinal = node.locals.checked_add(1)?;
        self.expressions.iter().try_fold(1, |reach, &id| {
            let code = kept_rows::Uses::code(doc, id).ok()?;
            Some(reach.max(adjacent_rows(code, slot, field, ordinal)?))
        })
    }

    fn single(&self, doc: &Document<'_>, node: &Node) -> Option<u32> {
        use Instruction::*;
        let ordinal = node.locals.checked_add(1)?;
        let mut roots = self.links[self.roots.clone()].iter()
            .map(|&id| &self.steps[id as usize]).filter(|step| !matches!(step, HeaderStep::Skip));
        let HeaderStep::If {
            cond: FastExpr::General(PropertyValue::Expression(id)), else_step: None, ..
        } = roots.next()? else { return None };
        if roots.next().is_some() { return None; }
        match kept_rows::Uses::code(doc, *id).ok()? {
            [Local(i), Push(Value::Int(value)), Binary(5)] | [Push(Value::Int(value)), Local(i), Binary(5)]
                if *i == ordinal => u32::try_from(*value).ok(),
            _ => None,
        }
    }

    fn compile(session: &Session<'_>, list: &Node, fast: bool) -> Result<Self> {
        let doc = &session.document;
        let item_local = fast.then_some(list.locals);
        let children = list.children.slice(&doc.tree.children).ok_or(Error::InvalidReference)?;
        let mut plan = Self {
            expressions: Vec::new(),
            sticky_nodes: Vec::new(),
            steps: Vec::new(),
            links: Vec::new(),
            roots: 0..0,
            has_headed: false,
            needs_scope: false,
            ties: Ties::default(),
        };
        let mut root_ids = Vec::with_capacity(children.len());
        let mut any = false;
        for &child in children {
            let (step, headed) = plan.compile_node(session, child, item_local, 0)?;
            root_ids.push(step);
            any |= headed;
        }
        let start = plan.links.len();
        plan.links.extend(root_ids);
        plan.roots = start..plan.links.len();
        plan.has_headed = any;
        Ok(plan)
    }

    fn note(&mut self, value: PropertyValue) {
        if let PropertyValue::Expression(expr) = value {
            self.expressions.push(expr);
        }
    }

    fn compile_node(
        &mut self,
        session: &Session<'_>,
        id: NodeId,
        item_local: Option<u8>,
        depth: usize,
    ) -> Result<(u32, bool)> {
        if depth > TEMPLATE_DEPTH {
            return Err(Error::Limit("element depth"));
        }
        let doc = &session.document;
        let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
        match node.kind {
            15 => {
                let children = node
                    .children
                    .slice(&doc.tree.children)
                    .ok_or(Error::InvalidReference)?;
                let mut child_steps = Vec::with_capacity(children.len());
                let mut headed = false;
                for &child in children {
                    let (step, child_headed) =
                        self.compile_node(session, child, item_local, depth + 1)?;
                    child_steps.push(step);
                    headed |= child_headed;
                }
                if !headed {
                    let idx = self.steps.len() as u32;
                    self.steps.push(HeaderStep::Skip);
                    return Ok((idx, false));
                }
                let cond_prop = property(doc, node, CONDITION).ok_or(Error::InvalidReference)?;
                self.note(cond_prop);
                let mut cond = FastExpr::classify(doc, item_local, cond_prop);
                if let (Some(local), FastExpr::General(PropertyValue::Expression(expr))) = (item_local, cond)
                    && let [Instruction::Local(at), Instruction::Host(function, 1)] = kept_rows::Uses::code(doc, expr)?
                    && *at == local
                    && session.hosts.get(*function, Kind::Pure, 1, session.trust).is_ok()
                {
                    cond = FastExpr::RowCalculation(cond_prop);
                }
                self.needs_scope |= cond.needs_scope();
                self.ties.add(cond);
                let idx = self.steps.len() as u32;
                self.steps.push(HeaderStep::If {
                    cond,
                    then_step: child_steps.first().copied(),
                    else_step: child_steps.get(1).copied(),
                });
                Ok((idx, true))
            }
            19 | 28 => {
                let children = node
                    .children
                    .slice(&doc.tree.children)
                    .ok_or(Error::InvalidReference)?;
                let first = self.expressions.len();
                let next_local = if node.kind == 28 { None } else { item_local };
                let mut child_steps = Vec::with_capacity(children.len());
                let mut headed = false;
                for &child in children {
                    let (step, child_headed) =
                        self.compile_node(session, child, next_local, depth + 1)?;
                    child_steps.push(step);
                    headed |= child_headed;
                }
                if !headed {
                    let idx = self.steps.len() as u32;
                    self.steps.push(HeaderStep::Skip);
                    return Ok((idx, false));
                }
                let start = self.links.len();
                self.links.extend(child_steps);
                let range = start..self.links.len();
                let idx = self.steps.len() as u32;
                if node.kind == 28 {
                    self.needs_scope = true;
                    self.ties.free = true;
                    let bindings = node.properties.slice(&doc.tree.properties).ok_or(Error::InvalidReference)?;
                    let mut props = vec![None; bindings.len()];
                    for (at, prop) in bindings.iter().enumerate().rev() {
                        let local = node.locals as usize + at;
                        for &expr in &self.expressions[first..] {
                            if super::patch_rows::reads_local(doc, PropertyValue::Expression(expr), local)? {
                                props[at] = Some(prop.value);
                                break;
                            }
                        }
                        if let Some(value) = props[at] { self.note(value); }
                    }
                    self.steps.push(HeaderStep::Let {
                        locals: node.locals,
                        props,
                        children: range,
                    });
                } else {
                    self.steps.push(HeaderStep::Group { children: range });
                }
                Ok((idx, true))
            }
            _ => {
                let sticky = property(doc, node, STICKY);
                if let Some(value) = sticky {
                    if !matches!(value, PropertyValue::Constant(v) if !session.values().truth(v)?) {
                        self.sticky_nodes.push(id.0);
                    }
                    self.note(value);
                }
                let section = property(doc, node, SECTION);
                if let Some(value) = section { self.note(value); }
                let sticky = sticky.map(|v| FastExpr::classify(doc, item_local, v));
                let section = section.map(|v| FastExpr::classify(doc, item_local, v));
                if sticky.is_none() && section.is_none() {
                    let idx = self.steps.len() as u32;
                    self.steps.push(HeaderStep::Skip);
                    return Ok((idx, false));
                }
                self.needs_scope |= sticky.is_some_and(FastExpr::needs_scope)
                    || section.is_some_and(FastExpr::needs_scope);
                for expr in [sticky, section].into_iter().flatten() {
                    self.ties.add(expr);
                }
                let idx = self.steps.len() as u32;
                self.steps.push(HeaderStep::Leaf { sticky, section });
                Ok((idx, true))
            }
        }
    }
}

fn property(doc: &Document<'_>, node: &Node, key: u16) -> Option<PropertyValue> {
    let props = node.properties.slice(&doc.tree.properties)?;
    props.iter().rev().find(|p| p.key == key).map(|p| p.value)
}

struct RowCursor<'a> {
    node_locals: usize,
    index: u32,
    item: Value,
    scope: &'a mut Vec<Value>,
    scope_ready: bool,
    saved_outer: &'a mut Vec<Value>,
}

impl RowCursor<'_> {
    #[inline]
    fn ensure_scope(&mut self) {
        if !self.scope_ready {
            self.scope.resize(self.node_locals, Value::Null);
            self.scope
                .extend_from_slice(&[self.item, Value::Int(i64::from(self.index))]);
            self.scope_ready = true;
        }
    }
}

impl Turn<'_, '_> {
    pub(super) fn item_key(&mut self, local: u8, key: PropertyValue, item: Value, scope: &[Value]) -> Result<Value> {
        if let Value::Record(id) = item
            && !crate::probe::active()
            && let FastExpr::ItemField(field, _) = FastExpr::classify(self.doc, Some(local), key)
        {
            self.budget.charge(2)?;
            return self.state.arena.lookup_record_field(&self.doc.constants, id, field);
        }
        self.resolved(key, scope)
    }

    pub(super) fn resolved(&mut self, value: PropertyValue, scope: &[Value]) -> Result<Value> {
        match value {
            PropertyValue::Constant(value) => Ok(value),
            PropertyValue::Expression(expr) => self.eval(expr, scope),
            PropertyValue::Binding(slot) => self
                .state
                .slots
                .get(slot.0 as usize)
                .copied()
                .ok_or(Error::InvalidReference),
            PropertyValue::Action(_) => Ok(Value::Null),
        }
    }

    #[inline]
    fn fast_equal(&mut self, base_cost: usize, a: Value, b: Value) -> Result<bool> {
        let expr_limit = if self.trust == Trust::App {
            4_000_000
        } else {
            100_000
        };
        match (a, b) {
            (Value::String(x), Value::String(y)) => {
                if x == y {
                    let len = self.values().string(x)?.len();
                    let cost = base_cost.saturating_add((len >> 5) * 2);
                    if cost > expr_limit {
                        return Err(Error::Limit("instruction limit"));
                    }
                    self.budget.charge(cost)?;
                    Ok(true)
                } else {
                    let (extra, decided) = {
                        let v = self.values();
                        let (xs, ys) = (v.string(x)?, v.string(y)?);
                        let extra = (xs.len() >> 5) + (ys.len() >> 5);
                        let decided = if same_bytes(xs.as_bytes(), ys.as_bytes()) {
                            Some(true)
                        } else if xs.is_ascii() && ys.is_ascii() {
                            Some(false)
                        } else {
                            None
                        };
                        (extra, decided)
                    };
                    let cost = base_cost.saturating_add(extra);
                    if cost > expr_limit {
                        return Err(Error::Limit("instruction limit"));
                    }
                    self.budget.charge(cost)?;
                    match decided {
                        Some(eq) => Ok(eq),
                        None => self.values().equivalent(a, b),
                    }
                }
            }
            (Value::Int(x), Value::Int(y)) => {
                self.budget.charge(base_cost)?;
                Ok(x == y)
            }
            (Value::Bool(x), Value::Bool(y)) => {
                self.budget.charge(base_cost)?;
                Ok(x == y)
            }
            (Value::Null, Value::Null) => {
                self.budget.charge(base_cost)?;
                Ok(true)
            }
            _ => {
                let extra = self.fast_value_cost(a)? + self.fast_value_cost(b)?;
                let cost = base_cost.saturating_add(extra);
                if cost > expr_limit {
                    return Err(Error::Limit("instruction limit"));
                }
                self.budget.charge(cost)?;
                self.values().equivalent(a, b)
            }
        }
    }

    #[inline]
    fn eval_fast(&mut self, expr: FastExpr, row: &mut RowCursor<'_>) -> Result<Value> {
        match expr {
            FastExpr::Const(v) => Ok(v),
            FastExpr::Item => {
                self.budget.charge(1)?;
                Ok(row.item)
            }
            FastExpr::Ordinal => {
                self.budget.charge(1)?;
                Ok(Value::Int(i64::from(row.index)))
            }
            FastExpr::ItemField(field, fallback) => {
                if self.trust == Trust::App && !crate::probe::active() && let Value::Record(rec_id) = row.item {
                    self.budget.charge(2)?;
                    return self.state.arena.lookup_record_field(
                        &self.doc.constants,
                        rec_id,
                        field,
                    );
                }
                row.ensure_scope();
                self.eval(fallback, row.scope)
            }
            FastExpr::ItemFieldEq {
                field,
                expected,
                equal,
                expr,
            } => {
                if let Value::Record(rec_id) = row.item {
                    let _probe = crate::probe::evaluation(expr);
                    let val =
                        self.state
                            .arena
                            .lookup_record_field(&self.doc.constants, rec_id, field)?;
                    let eq = self.fast_equal(4, val, expected)?;
                    return Ok(Value::Bool(if equal { eq } else { !eq }));
                }
                row.ensure_scope();
                self.eval(expr, row.scope)
            }
            FastExpr::PrevFieldNeq { slot, field, expr } => {
                if row.index == 0 {
                    self.budget.charge(4)?;
                    return Ok(Value::Bool(true));
                }
                let list_val = *self
                    .state
                    .slots
                    .get(slot.0 as usize)
                    .ok_or(Error::InvalidReference)?;
                if let (Value::Record(cur_rec), Value::List(list_range)) = (row.item, list_val)
                    && let Some(&Value::Record(prev_rec)) = self
                        .values()
                        .list(list_range)?
                        .get((row.index - 1) as usize)
                {
                    let _probe = crate::probe::evaluation(expr);
                    if let Some((eq, extra)) = self.state.arena.compare_lazy_field_eq(
                        &self.doc.constants,
                        cur_rec,
                        prev_rec,
                        field,
                    )? {
                        let expr_limit = if self.trust == Trust::App {
                            4_000_000
                        } else {
                            100_000
                        };
                        let cost = 13usize.saturating_add(extra);
                        if cost > expr_limit {
                            return Err(Error::Limit("instruction limit"));
                        }
                        self.budget.charge(cost)?;
                        return Ok(Value::Bool(!eq));
                    }
                    let cur = self.state.arena.lookup_record_field(
                        &self.doc.constants,
                        cur_rec,
                        field,
                    )?;
                    let prev = self.state.arena.lookup_record_field(
                        &self.doc.constants,
                        prev_rec,
                        field,
                    )?;
                    let eq = self.fast_equal(13, cur, prev)?;
                    return Ok(Value::Bool(!eq));
                }
                row.ensure_scope();
                self.eval(expr, row.scope)
            }
            FastExpr::RowCalculation(prop) | FastExpr::General(prop) => {
                row.ensure_scope();
                self.resolved(prop, row.scope)
            }
        }
    }

    #[inline]
    fn fast_value_cost(&self, value: Value) -> Result<usize> {
        let v = self.values();
        Ok(match value {
            Value::List(items) => (items.count as usize) >> 4,
            Value::Record(id) => v.record(id)?.0.len() >> 4,
            Value::String(id) => v.string(id)?.len() >> 5,
            Value::Spans(id) => {
                let spans = v.spans(id)?;
                if spans.plain {
                    usize::from(!v.string(spans.text)?.is_empty()) >> 4
                } else {
                    spans.runs.len() >> 4
                }
            }
            _ => 0,
        })
    }

    fn run_header_step(
        &mut self,
        plan: &HeaderPlan,
        step_idx: u32,
        row: &mut RowCursor<'_>,
        found: &mut Header,
    ) -> Result<()> {
        self.budget.charge(1)?;
        match &plan.steps[step_idx as usize] {
            HeaderStep::Skip => Ok(()),
            HeaderStep::If {
                cond,
                then_step,
                else_step,
            } => {
                let value = found.evaluate(self, *cond, row)?;
                let target = if self.values().truth(value)? {
                    *then_step
                } else {
                    *else_step
                };
                if let Some(child) = target {
                    self.run_header_step(plan, child, row, found)?;
                }
                Ok(())
            }
            HeaderStep::Group { children } => {
                self.run_header_children(plan, children.clone(), row, found)
            }
            HeaderStep::Let {
                locals,
                props,
                children,
            } => {
                row.ensure_scope();
                let base = row.scope.len();
                let keep = *locals as usize;
                let saved_start = row.saved_outer.len();
                if keep < base {
                    row.saved_outer.extend_from_slice(&row.scope[keep..]);
                }
                row.scope.resize(keep, Value::Null);
                for &prop in props {
                    let value = match prop {
                        Some(binding) => {
                            found.evaluations += u32::from(matches!(binding, PropertyValue::Expression(_)));
                            self.resolved(binding, row.scope)?
                        }
                        None => Value::Null,
                    };
                    row.scope.push(value);
                }
                let result = self.run_header_children(plan, children.clone(), row, found);
                let saved_len = row.saved_outer.len() - saved_start;
                row.scope.resize(base - saved_len, Value::Null);
                row.scope.extend_from_slice(&row.saved_outer[saved_start..]);
                row.saved_outer.truncate(saved_start);
                result
            }
            HeaderStep::Leaf { sticky, section } => {
                if found.sticky.is_none()
                    && let Some(expr) = *sticky
                {
                    let value = found.evaluate(self, expr, row)?;
                    found.sticky = Some(value);
                    found.sticks = self.values().truth(value)?;
                }
                if !found.sticks
                    && found.section.is_none()
                    && let Some(expr) = *section
                {
                    found.section = Some(found.evaluate(self, expr, row)?);
                }
                Ok(())
            }
        }
    }

    fn run_header_children(
        &mut self,
        plan: &HeaderPlan,
        range: Range<usize>,
        row: &mut RowCursor<'_>,
        found: &mut Header,
    ) -> Result<()> {
        for link_idx in range {
            if found.sticks || found.sticky.is_some() && found.section.is_some() {
                break;
            }
            let child = plan.links[link_idx];
            self.run_header_step(plan, child, row, found)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum FastHeader {
    None,
    PrevFieldIf {
        field: StringId,
        then_step: u32,
        before_skips: usize,
        after_skips: usize,
        const_sticky: Option<bool>,
    },
}

fn classify_fast_header(
    plan: &HeaderPlan,
    values: Values<'_>,
    slots: &[Value],
    items: Value,
) -> Result<Option<FastHeader>> {
    if !plan.has_headed {
        return Ok(Some(FastHeader::None));
    }
    let mut found = None;
    let mut before_skips = 0usize;
    let mut after_skips = 0usize;
    for link_idx in plan.roots.clone() {
        let step_idx = plan.links[link_idx] as usize;
        match plan.steps[step_idx] {
            HeaderStep::Skip => {
                if found.is_none() {
                    before_skips += 1;
                } else {
                    after_skips += 1;
                }
            }
            HeaderStep::If {
                cond: FastExpr::PrevFieldNeq { slot, field, .. },
                then_step: Some(then_idx),
                else_step: None,
            } if found.is_none()
                && field.0 < crate::values::DYNAMIC
                && slots.get(slot.0 as usize) == Some(&items) =>
            {
                let const_sticky = match plan.steps[then_idx as usize] {
                    HeaderStep::Leaf {
                        sticky: Some(FastExpr::Const(sticky_val)),
                        section: None,
                    } if values.truth(sticky_val)? => {
                        Some(matches!(sticky_val, Value::String(id) if values.string(id)? == "fixed"))
                    }
                    _ => None,
                };
                found = Some((field, then_idx, const_sticky));
            }
            _ => return Ok(None),
        }
    }
    Ok(found.map(|(field, then_step, const_sticky)| FastHeader::PrevFieldIf {
        field,
        then_step,
        before_skips,
        after_skips,
        const_sticky,
    }))
}

#[derive(Clone, Copy)]
struct PrevField {
    valid: bool,
    value: Value,
    str_id: StringId,
    start: usize,
    end: usize,
    is_dynamic_str: bool,
    is_ascii: bool,
}

impl PrevField {
    const EMPTY: Self = Self {
        valid: false,
        value: Value::Null,
        str_id: StringId(0),
        start: 0,
        end: 0,
        is_dynamic_str: false,
        is_ascii: false,
    };

    #[inline]
    fn from_value(arena: &Arena, value: Value) -> Self {
        if let Value::String(id) = value
            && let Some((start, end)) = arena.dynamic_str_span(id)
        {
            return Self {
                valid: true,
                value,
                str_id: id,
                start,
                end,
                is_dynamic_str: true,
                is_ascii: arena.text_bytes()[start..end].is_ascii(),
            };
        }
        Self {
            valid: true,
            value,
            str_id: StringId(0),
            start: 0,
            end: 0,
            is_dynamic_str: false,
            is_ascii: false,
        }
    }
}

#[derive(Default)]
struct Header {
    evaluations: u32,
    sticky: Option<Value>,
    section: Option<Value>,
    sticks: bool,
}

impl Header {
    fn evaluate(&mut self, turn: &mut Turn<'_, '_>, expr: FastExpr, row: &mut RowCursor<'_>) -> Result<Value> {
        if !matches!(expr, FastExpr::Const(_) | FastExpr::ItemField(..)) {
            self.evaluations += 1;
        }
        turn.eval_fast(expr, row)
    }
}

impl Turn<'_, '_> {
    fn header(&mut self, plan: &HeaderPlan, row: &mut RowCursor<'_>) -> Result<(u8, u32)> {
        let mut found = Header::default();
        self.run_header_children(plan, plan.roots.clone(), row, &mut found)?;
        let kind = if let Some(value) = found.sticky.filter(|_| found.sticks) {
            if matches!(value, Value::String(id) if self.values().string(id)? == "fixed") { 3 } else { 2 }
        } else if let Some(value) = found.section && self.values().truth(value)? {
            1
        } else {
            0
        };
        Ok((kind, found.evaluations))
    }

    fn eval_general_row(
        &mut self,
        index: u32,
        item: Value,
        node_locals: usize,
        needs_scope: bool,
        key_uses_item_directly: bool,
        key_plan: FastExpr,
        height: Option<FastExpr>,
        header_plan: &HeaderPlan,
        scope: &mut Vec<Value>,
        saved_outer: &mut Vec<Value>,
        facts: &mut RowFacts,
    ) -> Result<()> {
        self.state.reads.clear();
        self.budget.charge(1)?;
        let mut row = RowCursor {
            node_locals,
            index,
            item,
            scope,
            scope_ready: false,
            saved_outer,
        };
        if needs_scope {
            row.ensure_scope();
        }
        let key = if key_uses_item_directly {
            item
        } else {
            self.eval_fast(key_plan, &mut row)?
        };
        facts
            .keys
            .push(crate::layout::page::fingerprint(self.values(), key)?);
        if let Some(height) = height {
            let value = self.eval_fast(height, &mut row)?;
            facts.heights.push(height_hint(self.values().double(value)));
        }
        if !header_plan.has_headed {
            return Ok(());
        }
        let (kind, _) = self.header(header_plan, &mut row)?;
        if kind == 3 { facts.fixed = true; }
        if kind >= 2 { facts.sticky.push(index as usize); }
        if kind != 0 { facts.sections.push(index as usize); }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn run_fast_lazy_facts(
        &mut self,
        base: usize,
        rows: Range<u32>,
        key_in_pos: Option<usize>,
        day_in_pos: Option<usize>,
        fast_header: FastHeader,
        node_locals: usize,
        key_plan: FastExpr,
        header_plan: &HeaderPlan,
        scope: &mut Vec<Value>,
        saved_outer: &mut Vec<Value>,
        facts: &mut RowFacts,
        backing: std::sync::Arc<crate::values::lazy::LazyBacking>,
    ) -> Result<()> {
        let enforced = self.budget.is_enforced();
        let expr_limit = if self.trust == Trust::App {
            4_000_000
        } else {
            100_000
        };
        let mut charged = 0usize;
        let mut prev_slice: Option<(&[u8], bool)> = None;
        if let Some(dpos) = day_in_pos
            && rows.start > 0
            && let Value::Record(rec_id) = self.state.arena.item_direct(base + (rows.start - 1) as usize)
            && let Some((b, prev_row)) = self.state.arena.lazy_row(rec_id)
            && std::sync::Arc::ptr_eq(b, &backing)
            && let Some((Some(ds), _)) =
                crate::values::lazy::peek_two_slices(&backing, prev_row, Some(dpos), None)
            && let Some(bytes) = crate::values::lazy::slice_str_bytes(&backing, ds)
        {
            prev_slice = Some((bytes, bytes.is_ascii()));
        }
        let mut last_chunk_idx = usize::MAX;
        let mut last_first_row = 0usize;
        let mut last_row_count = 0usize;
        for index in rows {
            let item = self.state.arena.item_direct(base + index as usize);
            let row_index = match item {
                Value::Record(rec_id) if crate::values::is_lazy(rec_id) => {
                    let (chunk_idx, local) = crate::values::lazy_parts(rec_id);
                    if chunk_idx == last_chunk_idx {
                        (local < last_row_count).then_some(last_first_row + local)
                    } else if let Some((b, row_idx)) = self.state.arena.lazy_row(rec_id)
                        && std::sync::Arc::ptr_eq(b, &backing)
                    {
                        last_chunk_idx = chunk_idx;
                        last_first_row = row_idx - local;
                        last_row_count = self.state.arena.lazy_chunk_rows(chunk_idx);
                        Some(row_idx)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let Some(row_index) = row_index else {
                if charged > 0 {
                    self.budget.charge(charged)?;
                    charged = 0;
                }
                self.eval_general_row(
                    index,
                    item,
                    node_locals,
                    false,
                    false,
                    key_plan,
                    None,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                )?;
                prev_slice = None;
                continue;
            };
            if day_in_pos.is_some() && index > 0 && prev_slice.is_none() {
                if charged > 0 {
                    self.budget.charge(charged)?;
                    charged = 0;
                }
                self.eval_general_row(
                    index,
                    item,
                    node_locals,
                    false,
                    false,
                    key_plan,
                    None,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                )?;
                if let Some((Some(ds), _)) =
                    crate::values::lazy::peek_two_slices(&backing, row_index, day_in_pos, None)
                    && let Some(bytes) = crate::values::lazy::slice_str_bytes(&backing, ds)
                {
                    prev_slice = Some((bytes, bytes.is_ascii()));
                }
                continue;
            }
            let (key_slice, day_slice) =
                crate::values::lazy::peek_two_slices(&backing, row_index, key_in_pos, day_in_pos)
                    .ok_or(Error::InvalidReference)?;
            let fp = match key_slice {
                None => Some(crate::layout::page::fingerprint(self.values(), Value::Null)?),
                Some(s) => match crate::values::lazy::peek_key_value(&backing, s) {
                    Some(crate::values::lazy::PeekKey::Null) => {
                        Some(crate::layout::page::fingerprint(self.values(), Value::Null)?)
                    }
                    Some(crate::values::lazy::PeekKey::Bool(flag)) => Some(
                        crate::layout::page::fingerprint(self.values(), Value::Bool(flag))?,
                    ),
                    Some(crate::values::lazy::PeekKey::Int(v)) => {
                        Some(crate::layout::page::fingerprint_int(v))
                    }
                    Some(crate::values::lazy::PeekKey::Double(d)) => Some(
                        crate::layout::page::fingerprint(self.values(), Value::Double(d))?,
                    ),
                    Some(crate::values::lazy::PeekKey::Text(b)) => {
                        let text = std::str::from_utf8(b).map_err(|_| Error::InvalidReference)?;
                        Some(crate::layout::page::fingerprint_str(text))
                    }
                    None => None,
                },
            };
            let cur_day = if day_in_pos.is_some() {
                day_slice.and_then(|s| crate::values::lazy::slice_str_bytes(&backing, s))
            } else {
                None
            };
            if fp.is_none() || (day_in_pos.is_some() && cur_day.is_none()) {
                if charged > 0 {
                    self.budget.charge(charged)?;
                    charged = 0;
                }
                self.eval_general_row(
                    index,
                    item,
                    node_locals,
                    false,
                    false,
                    key_plan,
                    None,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                )?;
                prev_slice = cur_day.map(|b| (b, b.is_ascii()));
                continue;
            }
            facts.keys.push(fp.unwrap());
            let row_cost = match fast_header {
                FastHeader::None => 3,
                FastHeader::PrevFieldIf {
                    then_step,
                    before_skips,
                    after_skips,
                    const_sticky,
                    ..
                } => {
                    let cur_b = cur_day.unwrap();
                    let (branch, cond_cost) = if index == 0 {
                        prev_slice = Some((cur_b, cur_b.is_ascii()));
                        (true, 4usize)
                    } else {
                        let (prev_b, prev_ascii) = prev_slice.unwrap();
                        let extra = (cur_b.len() >> 5) + (prev_b.len() >> 5);
                        let (eq, cur_ascii) = if same_bytes(cur_b, prev_b) {
                            (true, prev_ascii)
                        } else {
                            let cur_ascii = cur_b.is_ascii();
                            let eq = if cur_ascii && prev_ascii {
                                false
                            } else {
                                let cur_s = std::str::from_utf8(cur_b)
                                    .map_err(|_| Error::InvalidReference)?;
                                let prev_s = std::str::from_utf8(prev_b)
                                    .map_err(|_| Error::InvalidReference)?;
                                loom_strings::equal(cur_s, prev_s)
                            };
                            (eq, cur_ascii)
                        };
                        let eq_total = 13usize.saturating_add(extra);
                        if eq_total > expr_limit {
                            if charged > 0 {
                                self.budget.charge(charged)?;
                            }
                            return Err(Error::Limit("instruction limit"));
                        }
                        prev_slice = Some((cur_b, cur_ascii));
                        (!eq, eq_total)
                    };
                    if branch {
                        if let Some(fixed) = const_sticky {
                            facts.fixed |= fixed;
                            facts.sticky.push(index as usize);
                            facts.sections.push(index as usize);
                            1 + 2 + before_skips + 1 + cond_cost + 1
                        } else {
                            let pre = charged.saturating_add(1 + 2 + before_skips + 1 + cond_cost);
                            if pre > 0 {
                                self.budget.charge(pre)?;
                                charged = 0;
                            }
                            self.state.reads.clear();
                            let mut row = RowCursor {
                                node_locals,
                                index,
                                item,
                                scope,
                                scope_ready: false,
                                saved_outer,
                            };
                            let mut found = Header::default();
                            self.run_header_step(header_plan, then_step, &mut row, &mut found)?;
                            if let Some(value) = found.sticky.filter(|_| found.sticks) {
                                facts.fixed |= matches!(value, Value::String(id) if self.values().string(id)? == "fixed");
                                facts.sticky.push(index as usize);
                                facts.sections.push(index as usize);
                                0
                            } else {
                                if let Some(value) = found.section
                                    && self.values().truth(value)?
                                {
                                    facts.sections.push(index as usize);
                                }
                                after_skips
                            }
                        }
                    } else {
                        1 + 2 + before_skips + 1 + cond_cost + after_skips
                    }
                }
            };
            if enforced {
                self.budget.charge(row_cost)?;
            } else {
                charged = charged.saturating_add(row_cost);
            }
        }
        if charged > 0 {
            self.budget.charge(charged)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn run_fast_facts(
        &mut self,
        list_range: TableRange,
        rows: Range<u32>,
        key_field: StringId,
        fast_header: FastHeader,
        node_locals: usize,
        key_plan: FastExpr,
        header_plan: &HeaderPlan,
        scope: &mut Vec<Value>,
        saved_outer: &mut Vec<Value>,
        facts: &mut RowFacts,
    ) -> Result<()> {
        let enforced = self.budget.is_enforced();
        let expr_limit = if self.trust == Trust::App {
            4_000_000
        } else {
            100_000
        };
        let mut shape = TableRange {
            start: u32::MAX,
            count: u32::MAX,
        };
        let mut key_pos = u32::MAX;
        let mut day_pos = u32::MAX;
        let mut charged = 0usize;
        let mut prev = PrevField::EMPTY;
        let list_base = self
            .state
            .arena
            .dynamic_list_base(list_range, rows.end as usize);
        if let Some(base) = list_base
            && !rows.is_empty()
            && let Value::Record(first_rec) = self.state.arena.item_direct(base + rows.start as usize)
            && let Some((backing, _)) = self.state.arena.lazy_row(first_rec)
        {
            let backing = std::sync::Arc::clone(backing);
            let kpos = self
                .state
                .arena
                .resolve_field_pos(&self.doc.constants, backing.shape, key_field)?;
            let key_in_pos = backing.input_pos_for_sorted(kpos);
            let day_in_pos = match fast_header {
                FastHeader::None => Some(None),
                FastHeader::PrevFieldIf { field, .. } => {
                    let dpos = self.state.arena.resolve_field_pos(
                        &self.doc.constants,
                        backing.shape,
                        field,
                    )?;
                    backing.input_pos_for_sorted(dpos).map(Some)
                }
            };
            if let Some(day_in_pos) = day_in_pos
                && backing.data.snapshot.as_ref().is_none_or(|s| s.prepare(key_in_pos, day_in_pos))
            {
                return self.run_fast_lazy_facts(
                    base,
                    rows,
                    key_in_pos,
                    day_in_pos,
                    fast_header,
                    node_locals,
                    key_plan,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                    backing,
                );
            }
        }
        if let FastHeader::PrevFieldIf { field, .. } = fast_header
            && rows.start > 0
        {
            let prev_item = match list_base {
                Some(base) => self.state.arena.item_direct(base + (rows.start - 1) as usize),
                None => *self
                    .values()
                    .list(list_range)?
                    .get((rows.start - 1) as usize)
                    .ok_or(Error::InvalidReference)?,
            };
            if let Value::Record(rec_id) = prev_item
                && let Some((keys_range, vals_range)) =
                    self.state.arena.dynamic_record_parts(rec_id)
            {
                key_pos = self
                    .state
                    .arena
                    .resolve_field_pos(&self.doc.constants, keys_range, key_field)?;
                day_pos = self
                    .state
                    .arena
                    .resolve_field_pos(&self.doc.constants, keys_range, field)?;
                shape = keys_range;
                let val = self
                    .state
                    .arena
                    .item_at(vals_range, day_pos)
                    .ok_or(Error::InvalidReference)?;
                prev = PrevField::from_value(&self.state.arena, val);
            }
        }
        for index in rows {
            let item = match list_base {
                Some(base) => self.state.arena.item_direct(base + index as usize),
                None => *self
                    .values()
                    .list(list_range)?
                    .get(index as usize)
                    .ok_or(Error::InvalidReference)?,
            };
            let Value::Record(rec_id) = item else {
                if charged > 0 {
                    self.budget.charge(charged)?;
                    charged = 0;
                }
                self.eval_general_row(
                    index,
                    item,
                    node_locals,
                    false,
                    false,
                    key_plan,
                    None,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                )?;
                prev = PrevField::EMPTY;
                continue;
            };
            let Some((keys_range, vals_range)) = self.state.arena.dynamic_record_parts(rec_id)
            else {
                if charged > 0 {
                    self.budget.charge(charged)?;
                    charged = 0;
                }
                self.eval_general_row(
                    index,
                    item,
                    node_locals,
                    false,
                    false,
                    key_plan,
                    None,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                )?;
                prev = PrevField::EMPTY;
                continue;
            };
            if keys_range != shape {
                key_pos = self
                    .state
                    .arena
                    .resolve_field_pos(&self.doc.constants, keys_range, key_field)?;
                if let FastHeader::PrevFieldIf { field, .. } = fast_header {
                    day_pos = self.state.arena.resolve_field_pos(
                        &self.doc.constants,
                        keys_range,
                        field,
                    )?;
                }
                shape = keys_range;
            }
            if matches!(fast_header, FastHeader::PrevFieldIf { .. }) && index > 0 && !prev.valid
            {
                if charged > 0 {
                    self.budget.charge(charged)?;
                    charged = 0;
                }
                self.eval_general_row(
                    index,
                    item,
                    node_locals,
                    false,
                    false,
                    key_plan,
                    None,
                    header_plan,
                    scope,
                    saved_outer,
                    facts,
                )?;
                let val = self
                    .state
                    .arena
                    .item_at(vals_range, day_pos)
                    .ok_or(Error::InvalidReference)?;
                prev = PrevField::from_value(&self.state.arena, val);
                continue;
            }
            let key_val = self
                .state
                .arena
                .item_at(vals_range, key_pos)
                .ok_or(Error::InvalidReference)?;
            let fp = if let Value::Int(v) = key_val {
                crate::layout::page::fingerprint_int(v)
            } else {
                crate::layout::page::fingerprint(self.values(), key_val)?
            };
            facts.keys.push(fp);
            let row_cost = match fast_header {
                FastHeader::None => 3,
                FastHeader::PrevFieldIf {
                    then_step,
                    before_skips,
                    after_skips,
                    const_sticky,
                    ..
                } => {
                    let cur_val = self
                        .state
                        .arena
                        .item_at(vals_range, day_pos)
                        .ok_or(Error::InvalidReference)?;
                    let (branch, cond_cost) = if index == 0 {
                        prev = PrevField::from_value(&self.state.arena, cur_val);
                        (true, 4usize)
                    } else {
                        let (eq, extra, next_prev) = match cur_val {
                            Value::String(cur_id) if prev.is_dynamic_str => {
                                if cur_id == prev.str_id {
                                    let len = prev.end - prev.start;
                                    (true, (len >> 5) * 2, prev)
                                } else if let Some((cs, ce)) =
                                    self.state.arena.dynamic_str_span(cur_id)
                                {
                                    let bytes = self.state.arena.text_bytes();
                                    let cur_b = &bytes[cs..ce];
                                    let prev_b = &bytes[prev.start..prev.end];
                                    let extra = (cur_b.len() >> 5) + (prev_b.len() >> 5);
                                    if cur_b == prev_b {
                                        (
                                            true,
                                            extra,
                                            PrevField {
                                                valid: true,
                                                value: cur_val,
                                                str_id: cur_id,
                                                start: cs,
                                                end: ce,
                                                is_dynamic_str: true,
                                                is_ascii: prev.is_ascii,
                                            },
                                        )
                                    } else {
                                        let cur_ascii = cur_b.is_ascii();
                                        let eq = if cur_ascii && prev.is_ascii {
                                            false
                                        } else {
                                            self.values().equivalent(cur_val, prev.value)?
                                        };
                                        (
                                            eq,
                                            extra,
                                            PrevField {
                                                valid: true,
                                                value: cur_val,
                                                str_id: cur_id,
                                                start: cs,
                                                end: ce,
                                                is_dynamic_str: true,
                                                is_ascii: cur_ascii,
                                            },
                                        )
                                    }
                                } else {
                                    let eq_cost = self.fast_value_cost(cur_val)?
                                        + ((prev.end - prev.start) >> 5);
                                    let eq = self.values().equivalent(cur_val, prev.value)?;
                                    (eq, eq_cost, PrevField::from_value(&self.state.arena, cur_val))
                                }
                            }
                            Value::Int(a) => {
                                let eq = match prev.value {
                                    Value::Int(b) => a == b,
                                    _ => self.values().equivalent(cur_val, prev.value)?,
                                };
                                let extra = if matches!(prev.value, Value::Int(_)) {
                                    0
                                } else {
                                    self.fast_value_cost(prev.value)?
                                };
                                (eq, extra, PrevField::from_value(&self.state.arena, cur_val))
                            }
                            _ => {
                                let extra = self.fast_value_cost(cur_val)?
                                    + self.fast_value_cost(prev.value)?;
                                let eq = self.values().equivalent(cur_val, prev.value)?;
                                (eq, extra, PrevField::from_value(&self.state.arena, cur_val))
                            }
                        };
                        let eq_total = 13usize.saturating_add(extra);
                        if eq_total > expr_limit {
                            if charged > 0 {
                                self.budget.charge(charged)?;
                            }
                            return Err(Error::Limit("instruction limit"));
                        }
                        prev = next_prev;
                        (!eq, eq_total)
                    };
                    if branch {
                        if let Some(fixed) = const_sticky {
                            facts.fixed |= fixed;
                            facts.sticky.push(index as usize);
                            facts.sections.push(index as usize);
                            1 + 2 + before_skips + 1 + cond_cost + 1
                        } else {
                            let pre = charged.saturating_add(1 + 2 + before_skips + 1 + cond_cost);
                            if pre > 0 {
                                self.budget.charge(pre)?;
                                charged = 0;
                            }
                            self.state.reads.clear();
                            let mut row = RowCursor {
                                node_locals,
                                index,
                                item,
                                scope,
                                scope_ready: false,
                                saved_outer,
                            };
                            let mut found = Header::default();
                            self.run_header_step(header_plan, then_step, &mut row, &mut found)?;
                            if let Some(value) = found.sticky.filter(|_| found.sticks) {
                                facts.fixed |= matches!(value, Value::String(id) if self.values().string(id)? == "fixed");
                                facts.sticky.push(index as usize);
                                facts.sections.push(index as usize);
                                0
                            } else {
                                if let Some(value) = found.section
                                    && self.values().truth(value)?
                                {
                                    facts.sections.push(index as usize);
                                }
                                after_skips
                            }
                        }
                    } else {
                        1 + 2 + before_skips + 1 + cond_cost + after_skips
                    }
                }
            };
            if enforced {
                self.budget.charge(row_cost)?;
            } else {
                charged = charged.saturating_add(row_cost);
            }
        }
        if charged > 0 {
            self.budget.charge(charged)?;
        }
        Ok(())
    }
}

impl Session<'_> {
    fn header_plan(&mut self, id: NodeId, node: &Node) -> Result<std::sync::Arc<HeaderPlan>> {
        if let Some(plan) = self.plans.headers.get(&id) { return Ok(plan.clone()); }
        let plan = std::sync::Arc::new(HeaderPlan::compile(self, node, true)?);
        self.plans.headers.insert(id, plan.clone());
        Ok(plan)
    }

    pub fn header_inputs(&mut self, source: u32) -> Result<HeaderInputs> {
        let id = NodeId(source);
        let node = *self.document.tree.node(id).filter(|n| n.kind == 16).ok_or(Error::InvalidReference)?;
        let plan = self.header_plan(id, &node)?;
        let mut uses = kept_rows::Uses::new(node.locals as usize + 1);
        let mut reads_index = false;
        for &id in &plan.expressions {
            if uses.of(&self.document, PropertyValue::Expression(id))? & kept_rows::ORDINAL != 0 {
                reads_index = true;
                break;
            }
        }
        Ok(HeaderInputs {
            headed: plan.has_headed,
            sticky: plan.sticky_nodes.clone(),
            expressions: plan.expressions.iter().map(|x| x.0).collect(),
            reads_index,
            reach: if reads_index { plan.reach(&self.document, &node).unwrap_or(0) } else { 0 },
            single: if reads_index { plan.single(&self.document, &node) } else { None },
        })
    }

    pub fn projected_headers(
        &mut self, source: u32, start: u32, count: u32, displayed: Input<'_>, locals: &[Input<'_>], profile: bool,
    ) -> Result<(u32, Vec<(u32, u8)>)> {
        let id = NodeId(source);
        let node = *self.document.tree.node(id).filter(|n| n.kind == 16).ok_or(Error::InvalidReference)?;
        let end = start.checked_add(count).ok_or(Error::InvalidReference)?;
        let plan = if self.trust == Trust::App && !profile {
            self.header_plan(id, &node)?
        } else {
            std::sync::Arc::new(HeaderPlan::compile(self, &node, false)?)
        };
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            let offset = if matches!(displayed, Input::Null) { 0 } else { start };
            let (items, available, mut scope) = turn.projected_items(node, displayed, locals)?;
            if end - offset > available { return Err(Error::InvalidReference); }
            let mut saved_outer = Vec::new();
            let mut evaluations = 0u32;
            let mut headers = Vec::new();
            for index in start..end {
                let row_mark = turn.state.arena.mark();
                turn.state.reads.clear();
                let item = turn.place(node, items, index - offset, &mut scope)?;
                let mut row = RowCursor {
                    node_locals: node.locals as usize, index, item, scope: &mut scope,
                    scope_ready: offset == 0, saved_outer: &mut saved_outer,
                };
                let (kind, reads) = turn.header(&plan, &mut row)?;
                evaluations = evaluations.saturating_add(reads);
                if kind != 0 { headers.push((index, kind)); }
                turn.state.arena.rewind(row_mark);
            }
            Ok((evaluations, headers))
        });
        self.frame.arena.rewind(mark);
        result
    }

    pub fn row_facts(&mut self, id: InstanceId) -> Result<RowFacts> {
        let mut facts = RowFacts::default();
        let pending = self.frame.lists.get_mut(&id).ok_or(Error::InvalidReference)?.pending_touched.take();
        let result = self.follow_facts(id, &mut facts, None);
        self.frame.lists.get_mut(&id).ok_or(Error::InvalidReference)?.pending_touched = pending;
        result.map(|_| facts)
    }

    pub(crate) fn follow_facts(
        &mut self,
        id: InstanceId,
        known: &mut RowFacts,
        edit: Option<Edit>,
    ) -> Result<bool> {
        let list = self.frame.lists.get_mut(&id).ok_or(Error::InvalidReference)?;
        let (count, items, list_instance) = (list.count, list.items, list.instance);
        let pending_touched = list.pending_touched.take();
        let instance = &self.frame.instances[list_instance as usize];
        let node = *self
            .document
            .tree
            .node(instance.node)
            .ok_or(Error::InvalidReference)?;
        let item_local = Some(node.locals);
        let height = property(&self.document, &node, ROW_HEIGHT)
            .map(|v| FastExpr::classify(&self.document, item_local, v));
        let key_prop = node
            .properties
            .slice(&self.document.tree.properties)
            .ok_or(Error::InvalidReference)?
            .iter()
            .find(|p| p.key == KEY)
            .map(|p| p.value);
        let key_plan = match key_prop {
            Some(PropertyValue::Expression(expr)) => {
                FastExpr::classify(&self.document, item_local, PropertyValue::Expression(expr))
            }
            Some(PropertyValue::Constant(value)) => FastExpr::Const(value),
            _ => FastExpr::Item,
        };
        let key_uses_item_directly = !matches!(
            key_prop,
            Some(PropertyValue::Expression(_) | PropertyValue::Constant(_))
        );
        let instance_locals = instance.locals;
        let header_plan = self.header_plan(instance.node, &node)?;
        let mut facts = RowFacts { sticky_nodes: header_plan.sticky_nodes.clone(), ..Default::default() };
        let mut ties = header_plan.ties;
        for expr in [Some(key_plan), height].into_iter().flatten() {
            ties.add(expr);
        }
        facts.linked = ties.before.is_none_or(|slot| self.frame.slots.get(slot.0 as usize) == Some(&items));
        let edit = edit.filter(|edit| {
            let sticks = known.sticky.partition_point(|&row| row < edit.start)
                != known.sticky.partition_point(|&row| row <= edit.old_end);
            !ties.free
                && known.linked
                && facts.linked
                && (!ties.place || edit.old_end == edit.new_end)
                && !(known.fixed && sticks)
                && known.keys.len() + edit.new_end == count as usize + edit.old_end
        });
        if let (Some(edit), Some(mut touched)) = (edit, pending_touched)
            && edit.old_end == edit.new_end
            && known.keys.len() == count as usize
            && (height.is_none() || known.heights.len() == count as usize)
        {
            if edit.is_nothing() || touched.is_empty() {
                return Ok(false);
            }
            if ties.before.is_some() {
                let extra: Vec<u32> = touched
                    .iter()
                    .filter_map(|&i| (i + 1 < count).then_some(i + 1))
                    .collect();
                touched.extend(extra);
                touched.sort_unstable();
                touched.dedup();
            }
            let needs_scope = header_plan.needs_scope
                || key_plan.needs_scope()
                || height.is_some_and(FastExpr::needs_scope);
            let mut scope = if needs_scope {
                instance_locals
                    .slice(&self.frame.locals)
                    .ok_or(Error::InvalidReference)?
                    .to_vec()
            } else {
                Vec::new()
            };
            let mut saved_outer = Vec::new();
            let mark = self.frame.arena.mark();
            let mut changed = false;
            let result = self.with_turn(|turn| {
                for &index in &touched {
                    let idx = index as usize;
                    if idx >= count as usize {
                        continue;
                    }
                    turn.state.reads.clear();
                    turn.budget.charge(1)?;
                    let item = if let Value::List(range) = items {
                        *turn
                            .values()
                            .list(range)?
                            .get(idx)
                            .ok_or(Error::InvalidReference)?
                    } else {
                        Value::Int(i64::from(index))
                    };
                    let mut row = RowCursor {
                        node_locals: node.locals as usize,
                        index,
                        item,
                        scope: &mut scope,
                        scope_ready: false,
                        saved_outer: &mut saved_outer,
                    };
                    if needs_scope {
                        row.ensure_scope();
                    }
                    let key = if key_uses_item_directly {
                        item
                    } else {
                        turn.eval_fast(key_plan, &mut row)?
                    };
                    let fp = if let Value::Int(v) = key {
                        crate::layout::page::fingerprint_int(v)
                    } else {
                        crate::layout::page::fingerprint(turn.values(), key)?
                    };
                    if known.keys[idx] != fp {
                        known.keys[idx] = fp;
                        changed = true;
                    }
                    if let Some(height) = height {
                        let value = turn.eval_fast(height, &mut row)?;
                        let h = height_hint(turn.values().double(value));
                        if known.heights[idx] != h {
                            known.heights[idx] = h;
                            changed = true;
                        }
                    }
                    if !header_plan.has_headed {
                        continue;
                    }
                    let mut found = Header::default();
                    turn.run_header_children(
                        &header_plan,
                        header_plan.roots.clone(),
                        &mut row,
                        &mut found,
                    )?;
                    let mut is_sticky = false;
                    let mut is_section = false;
                    if let Some(value) = found.sticky.filter(|_| found.sticks) {
                        let is_fixed = matches!(value, Value::String(id) if turn.values().string(id)? == "fixed");
                        if is_fixed && !known.fixed {
                            known.fixed = true;
                            changed = true;
                        }
                        is_sticky = true;
                        is_section = true;
                    } else if let Some(value) = found.section
                        && turn.values().truth(value)?
                    {
                        is_section = true;
                    }
                    for (list, want) in [(&mut known.sticky, is_sticky), (&mut known.sections, is_section)] {
                        match (list.binary_search(&idx), want) {
                            (Ok(_), true) | (Err(_), false) => {}
                            (Ok(pos), false) => {
                                list.remove(pos);
                                changed = true;
                            }
                            (Err(pos), true) => {
                                list.insert(pos, idx);
                                changed = true;
                            }
                        }
                    }
                }
                Ok(())
            });
            self.frame.arena.rewind(mark);
            result?;
            known.linked = facts.linked;
            return Ok(changed);
        }
        if edit.is_some_and(Edit::is_nothing) {
            return Ok(false);
        }
        let edit = edit.map(|mut edit| {
            if ties.before.is_some() && edit.new_end < count as usize {
                edit.old_end += 1;
                edit.new_end += 1;
            }
            edit
        });
        let rows = match edit {
            Some(edit) => edit.start as u32..edit.new_end as u32,
            None => 0..count,
        };
        if edit.is_none() && known.keys.is_empty() {
            facts.keys = std::mem::take(&mut known.keys);
        }
        facts.keys.reserve_exact(rows.len());
        if height.is_some() {
            facts.heights.reserve_exact(rows.len());
        }
        let fast_header = if height.is_none()
            && !key_uses_item_directly
            && matches!(key_plan, FastExpr::ItemField(field, _) if field.0 < crate::values::DYNAMIC)
            && matches!(items, Value::List(_))
        {
            classify_fast_header(&header_plan, self.values(), &self.frame.slots, items)?
        } else {
            None
        };
        let needs_scope = header_plan.needs_scope
            || key_plan.needs_scope()
            || height.is_some_and(FastExpr::needs_scope);
        let mut scope = instance_locals
            .slice(&self.frame.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mut saved_outer = Vec::new();
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            if let (Some(fast_header), Value::List(list_range), FastExpr::ItemField(key_field, _)) =
                (fast_header, items, key_plan)
            {
                return turn.run_fast_facts(
                    list_range,
                    rows,
                    key_field,
                    fast_header,
                    node.locals as usize,
                    key_plan,
                    &header_plan,
                    &mut scope,
                    &mut saved_outer,
                    &mut facts,
                );
            }
            for index in rows {
                let item = if let Value::List(range) = items {
                    *turn
                        .values()
                        .list(range)?
                        .get(index as usize)
                        .ok_or(Error::InvalidReference)?
                } else {
                    Value::Int(i64::from(index))
                };
                turn.eval_general_row(
                    index,
                    item,
                    node.locals as usize,
                    needs_scope,
                    key_uses_item_directly,
                    key_plan,
                    height,
                    &header_plan,
                    &mut scope,
                    &mut saved_outer,
                    &mut facts,
                )?;
            }
            Ok(())
        });
        self.frame.arena.rewind(mark);
        result?;
        Ok(match edit {
            Some(edit) => known.follow(edit, facts),
            None => {
                known.linked = facts.linked;
                let changed = *known != facts;
                *known = facts;
                changed
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::{Constants, StateSlot};
    use crate::document::{Document, Instruction, Program};
    use crate::model::{
        Node, NodeId, NodeTable, Property, PropertyValue, SlotId, StringId, TableRange, Trust,
        Value,
    };
    use crate::session::{Event, Input, Session};

    fn push_expr(program: &mut Program, code: &[Instruction]) -> ExprId {
        let start = program.instructions.len() as u32;
        for instr in code {
            let copied = match *instr {
                Instruction::Push(v) => Instruction::Push(v),
                Instruction::Slot(s) => Instruction::Slot(s),
                Instruction::Local(l) => Instruction::Local(l),
                Instruction::Field(f) => Instruction::Field(f),
                Instruction::Index => Instruction::Index,
                Instruction::Binary(op) => Instruction::Binary(op),
                Instruction::ShortCircuit(op, target) => Instruction::ShortCircuit(op, target),
                _ => unreachable!(),
            };
            program.instructions.push(copied);
        }
        let id = ExprId(program.expressions.len() as u32);
        program.expressions.push(TableRange {
            start,
            count: code.len() as u32,
        });
        id
    }

    fn push_node(
        tree: &mut NodeTable,
        kind: u8,
        locals: u8,
        props: &[Property],
        children: &[NodeId],
    ) -> NodeId {
        let p_start = tree.properties.len() as u32;
        tree.properties.extend_from_slice(props);
        let c_start = tree.children.len() as u32;
        tree.children.extend_from_slice(children);
        let id = NodeId(tree.nodes.len() as u32);
        tree.nodes.push(Node {
            kind,
            locals,
            properties: TableRange {
                start: p_start,
                count: props.len() as u32,
            },
            children: TableRange {
                start: c_start,
                count: children.len() as u32,
            },
        });
        id
    }

    fn base_doc(
        strings: Vec<&'static str>,
        program: Program,
        tree: NodeTable,
        root: NodeId,
    ) -> Document<'static> {
        Document {
            title: StringId(0),
            slots: vec![StateSlot {
                name: StringId(0),
                initial: Value::Null,
            }],
            functions: Vec::new(),
            constants: Constants::from_strings(strings),
            program,
            tree,
            root,
            handlers: Vec::new(),
            sources: Vec::new(),
            meta: None,
        }
    }

    #[test]
    fn adjacent_row_limits_require_a_complete_indexed_access() {
        use Instruction::*;
        let slot = SlotId(2);
        let field = StringId(3);
        let shifted = [Slot(slot), Field(field), Local(1), Push(Value::Int(-8)), Binary(0), Index];
        assert_eq!(adjacent_rows(&shifted, slot, Some(field), 1), Some(8));
        assert_eq!(adjacent_rows(&shifted[..5], slot, Some(field), 1), None);
        assert_eq!(adjacent_rows(&shifted, slot, None, 1), None);
        assert_eq!(adjacent_rows(&[Slot(slot), Local(1), Push(Value::Int(9)), Binary(1), Index], slot, None, 1), None);
        assert_eq!(adjacent_rows(&[Jump(2), Slot(slot), Local(1), Index], slot, None, 1), None);
        assert_eq!(adjacent_rows(&[Local(1), Push(Value::Int(0)), Binary(6)], slot, None, 1), Some(1));
    }

    #[test]
    fn a_row_calculation_cannot_depend_on_other_locals_slots_or_the_host() {
        use Instruction::*;
        let mut program = Program::default();
        let body = push_expr(&mut program, &[Local(0), Slot(SlotId(0)), Binary(0)]);
        let doc = base_doc(vec!["size"], program, NodeTable::default(), NodeId(0));
        for other in [Local(0), Local(2), Slot(SlotId(0)), Host(0, 1), Apply(body, 1)] {
            assert!(!FastExpr::reads_only_item(&doc, &[Local(1), other], 1));
        }
    }

    #[test]
    fn prev_field_neq_handles_ascii_unicode_and_non_record_fallback() {
        let strings = vec!["items", "id", "day", "fixed"];
        let mut program = Program::default();
        let key_expr = push_expr(
            &mut program,
            &[Instruction::Local(0), Instruction::Field(StringId(1))],
        );
        let cond_expr = push_expr(
            &mut program,
            &[
                Instruction::Local(1),
                Instruction::Push(Value::Int(0)),
                Instruction::Binary(5),
                Instruction::ShortCircuit(12, 13),
                Instruction::Local(0),
                Instruction::Field(StringId(2)),
                Instruction::Slot(SlotId(0)),
                Instruction::Local(1),
                Instruction::Push(Value::Int(1)),
                Instruction::Binary(1),
                Instruction::Index,
                Instruction::Field(StringId(2)),
                Instruction::Binary(6),
            ],
        );

        let mut tree = NodeTable::default();
        let leaf = push_node(
            &mut tree,
            1,
            0,
            &[Property {
                key: STICKY,
                value: PropertyValue::Constant(Value::Bool(true)),
            }],
            &[],
        );
        let cond_node = push_node(
            &mut tree,
            15,
            0,
            &[Property {
                key: CONDITION,
                value: PropertyValue::Expression(cond_expr),
            }],
            &[leaf],
        );
        let skip_leaf = push_node(&mut tree, 1, 0, &[], &[]);
        let each = push_node(
            &mut tree,
            16,
            0,
            &[
                Property {
                    key: 39,
                    value: PropertyValue::Binding(SlotId(0)),
                },
                Property {
                    key: KEY,
                    value: PropertyValue::Expression(key_expr),
                },
            ],
            &[cond_node, skip_leaf],
        );
        let list = push_node(&mut tree, 13, 0, &[], &[each]);
        let doc = base_doc(strings, program, tree, list);

        assert!(matches!(
            FastExpr::classify(&doc, Some(0), PropertyValue::Expression(key_expr)),
            FastExpr::ItemField(StringId(1), _)
        ));
        assert!(matches!(
            FastExpr::classify(&doc, Some(0), PropertyValue::Expression(cond_expr)),
            FastExpr::PrevFieldNeq {
                slot: SlotId(0),
                field: StringId(2),
                ..
            }
        ));

        let mut session = Session::open(doc, Trust::App).unwrap();
        let rows = [
            Input::Record(&[("id", Input::Int(1)), ("day", Input::Text("Mon"))]),
            Input::Record(&[("id", Input::Int(2)), ("day", Input::Text("Mon"))]),
            Input::Record(&[("id", Input::Int(3)), ("day", Input::Text("Tue"))]),
            Input::Record(&[("id", Input::Int(4)), ("day", Input::Text("cafe\u{0301}"))]),
            Input::Record(&[("id", Input::Int(5)), ("day", Input::Text("caf\u{00e9}"))]),
            Input::Record(&[("id", Input::Int(6)), ("day", Input::Text("th\u{00e9}"))]),
            Input::Int(7),
        ];
        session
            .step(&[Event::Set(SlotId(0), Input::List(&rows))])
            .unwrap();
        let list_id = session.instances()[1].identity;
        let facts = session.row_facts(list_id).unwrap();

        assert_eq!(facts.keys.len(), 7);
        assert_eq!(facts.sticky, vec![0, 2, 3, 5, 6]);
        assert_eq!(facts.sections, vec![0, 2, 3, 5, 6]);
        assert_eq!(facts.sticky_nodes, vec![leaf.0]);
        assert!(!facts.fixed);
    }

    #[test]
    fn item_field_eq_handles_both_orders_and_fixed_sticky_precedence() {
        let strings = vec!["items", "id", "kind", "head", "sec", "fixed"];
        let mut program = Program::default();
        let key_expr = push_expr(
            &mut program,
            &[Instruction::Local(0), Instruction::Field(StringId(1))],
        );
        let eq_head = push_expr(
            &mut program,
            &[
                Instruction::Local(0),
                Instruction::Field(StringId(2)),
                Instruction::Push(Value::String(StringId(3))),
                Instruction::Binary(5),
            ],
        );
        let eq_sec = push_expr(
            &mut program,
            &[
                Instruction::Push(Value::String(StringId(4))),
                Instruction::Local(0),
                Instruction::Field(StringId(2)),
                Instruction::Binary(5),
            ],
        );

        let mut tree = NodeTable::default();
        let sticky_leaf = push_node(
            &mut tree,
            1,
            0,
            &[
                Property {
                    key: STICKY,
                    value: PropertyValue::Constant(Value::String(StringId(5))),
                },
                Property {
                    key: SECTION,
                    value: PropertyValue::Constant(Value::Bool(true)),
                },
            ],
            &[],
        );
        let sec_leaf = push_node(
            &mut tree,
            1,
            0,
            &[Property {
                key: SECTION,
                value: PropertyValue::Constant(Value::Bool(true)),
            }],
            &[],
        );
        let if_head = push_node(
            &mut tree,
            15,
            0,
            &[Property {
                key: CONDITION,
                value: PropertyValue::Expression(eq_head),
            }],
            &[sticky_leaf],
        );
        let if_sec = push_node(
            &mut tree,
            15,
            0,
            &[Property {
                key: CONDITION,
                value: PropertyValue::Expression(eq_sec),
            }],
            &[sec_leaf],
        );
        let each = push_node(
            &mut tree,
            16,
            0,
            &[
                Property {
                    key: 39,
                    value: PropertyValue::Binding(SlotId(0)),
                },
                Property {
                    key: KEY,
                    value: PropertyValue::Expression(key_expr),
                },
            ],
            &[if_head, if_sec],
        );
        let list = push_node(&mut tree, 13, 0, &[], &[each]);
        let doc = base_doc(strings, program, tree, list);

        assert!(matches!(
            FastExpr::classify(&doc, Some(0), PropertyValue::Expression(eq_head)),
            FastExpr::ItemFieldEq {
                field: StringId(2),
                equal: true,
                ..
            }
        ));
        assert!(matches!(
            FastExpr::classify(&doc, Some(0), PropertyValue::Expression(eq_sec)),
            FastExpr::ItemFieldEq {
                field: StringId(2),
                equal: true,
                ..
            }
        ));

        let mut session = Session::open(doc, Trust::App).unwrap();
        let rows = [
            Input::Record(&[("id", Input::Int(10)), ("kind", Input::Text("head"))]),
            Input::Record(&[("id", Input::Int(11)), ("kind", Input::Text("row"))]),
            Input::Record(&[("id", Input::Int(12)), ("kind", Input::Text("sec"))]),
        ];
        session
            .step(&[Event::Set(SlotId(0), Input::List(&rows))])
            .unwrap();
        let list_id = session.instances()[1].identity;
        let facts = session.row_facts(list_id).unwrap();

        assert!(facts.fixed);
        assert_eq!(facts.sticky, vec![0]);
        assert_eq!(facts.sections, vec![0, 2]);
        let inputs = session.header_inputs(each.0).unwrap();
        assert!(inputs.headed);
        assert!(!inputs.reads_index);
        assert_eq!(inputs.reach, 0);
        assert_eq!(inputs.single, None);
        let (_, all) = session.projected_headers(each.0, 0, 3, Input::Null, &[], false).unwrap();
        assert_eq!(all, [(0, 3), (2, 1)]);
        let (reads, projected) = session.projected_headers(each.0, 7, 2, Input::List(&rows[1..]), &[], true).unwrap();
        assert!(reads >= 2);
        assert_eq!(projected, [(8, 1)]);
        assert!(session.projected_headers(each.0, 1, 3, Input::Null, &[], false).is_err());
    }

    #[test]
    fn let_step_restores_outer_scope_for_sibling_header_checks() {
        let strings = vec!["items", "flag"];
        let mut program = Program::default();
        let let_cond = push_expr(&mut program, &[Instruction::Local(0)]);
        let sibling_cond = push_expr(
            &mut program,
            &[Instruction::Local(0), Instruction::Field(StringId(1))],
        );

        let mut tree = NodeTable::default();
        let let_leaf = push_node(
            &mut tree,
            1,
            0,
            &[Property {
                key: STICKY,
                value: PropertyValue::Expression(let_cond),
            }],
            &[],
        );
        let let_node = push_node(
            &mut tree,
            28,
            0,
            &[Property {
                key: 0,
                value: PropertyValue::Constant(Value::Bool(false)),
            }],
            &[let_leaf],
        );
        let sibling_leaf = push_node(
            &mut tree,
            1,
            0,
            &[Property {
                key: SECTION,
                value: PropertyValue::Expression(sibling_cond),
            }],
            &[],
        );
        let group = push_node(&mut tree, 19, 0, &[], &[let_node, sibling_leaf]);
        let each = push_node(
            &mut tree,
            16,
            0,
            &[Property {
                key: 39,
                value: PropertyValue::Binding(SlotId(0)),
            }],
            &[group],
        );
        let list = push_node(&mut tree, 13, 0, &[], &[each]);
        let doc = base_doc(strings, program, tree, list);

        let mut session = Session::open(doc, Trust::App).unwrap();
        let rows = [
            Input::Record(&[("flag", Input::Bool(false))]),
            Input::Record(&[("flag", Input::Bool(true))]),
            Input::Record(&[("flag", Input::Bool(false))]),
        ];
        session
            .step(&[Event::Set(SlotId(0), Input::List(&rows))])
            .unwrap();
        let list_id = session.instances()[1].identity;
        let facts = session.row_facts(list_id).unwrap();

        assert!(facts.sticky.is_empty());
        assert_eq!(facts.sections, vec![1]);
    }

    #[test]
    fn fast_prev_field_if_matches_let_body_shape_changes_and_incremental_edits() {
        let strings = vec!["items", "id", "day", "extra"];
        let mut program = Program::default();
        let key_expr = push_expr(
            &mut program,
            &[Instruction::Local(0), Instruction::Field(StringId(1))],
        );
        let cond_expr = push_expr(
            &mut program,
            &[
                Instruction::Local(1),
                Instruction::Push(Value::Int(0)),
                Instruction::Binary(5),
                Instruction::ShortCircuit(12, 13),
                Instruction::Local(0),
                Instruction::Field(StringId(2)),
                Instruction::Slot(SlotId(0)),
                Instruction::Local(1),
                Instruction::Push(Value::Int(1)),
                Instruction::Binary(1),
                Instruction::Index,
                Instruction::Field(StringId(2)),
                Instruction::Binary(6),
            ],
        );
        let title_expr = push_expr(
            &mut program,
            &[Instruction::Local(0), Instruction::Field(StringId(2))],
        );

        let mut tree = NodeTable::default();
        let leaf = push_node(
            &mut tree,
            1,
            0,
            &[Property {
                key: STICKY,
                value: PropertyValue::Constant(Value::Bool(true)),
            }],
            &[],
        );
        let let_node = push_node(
            &mut tree,
            28,
            2,
            &[Property {
                key: 0,
                value: PropertyValue::Expression(title_expr),
            }],
            &[leaf],
        );
        let cond_node = push_node(
            &mut tree,
            15,
            0,
            &[Property {
                key: CONDITION,
                value: PropertyValue::Expression(cond_expr),
            }],
            &[let_node],
        );
        let skip_leaf = push_node(&mut tree, 1, 0, &[], &[]);
        let each = push_node(
            &mut tree,
            16,
            0,
            &[
                Property {
                    key: 39,
                    value: PropertyValue::Binding(SlotId(0)),
                },
                Property {
                    key: KEY,
                    value: PropertyValue::Expression(key_expr),
                },
            ],
            &[cond_node, skip_leaf],
        );
        let list = push_node(&mut tree, 13, 0, &[], &[each]);
        let doc = base_doc(strings, program, tree, list);

        let mut session = Session::open(doc, Trust::App).unwrap();
        let rows = [
            Input::Record(&[("id", Input::Int(1)), ("day", Input::Text("Mon"))]),
            Input::Record(&[("id", Input::Int(2)), ("day", Input::Text("Mon"))]),
            Input::Record(&[
                ("id", Input::Int(3)),
                ("day", Input::Text("Mon")),
                ("extra", Input::Int(9)),
            ]),
            Input::Record(&[("id", Input::Int(4)), ("day", Input::Text("Tue"))]),
            Input::Record(&[("id", Input::Int(5)), ("day", Input::Text("cafe\u{0301}"))]),
            Input::Record(&[("id", Input::Int(6)), ("day", Input::Text("caf\u{00e9}"))]),
            Input::Record(&[("id", Input::Int(7)), ("day", Input::Text("Wed"))]),
        ];
        session
            .step(&[Event::Set(SlotId(0), Input::List(&rows))])
            .unwrap();
        let list_id = session.instances()[1].identity;
        let facts = session.row_facts(list_id).unwrap();

        assert_eq!(facts.keys.len(), 7);
        assert_eq!(facts.sticky, vec![0, 3, 4, 6]);
        assert_eq!(facts.sections, vec![0, 3, 4, 6]);
        assert_eq!(facts.sticky_nodes, vec![leaf.0]);
        assert!(!facts.fixed);
    }
}
