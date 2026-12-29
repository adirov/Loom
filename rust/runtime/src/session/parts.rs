use super::changes::identical;
use super::*;
use crate::dependencies::Consumer;
use crate::document::{Instruction, Program};
use crate::vm::IMAGE_SIZE;
use std::cell::OnceCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

const MOST_LOOKED_AT: usize = 4096;
const MOST_COMPARED: usize = 256;
const MOST_CHANGED: usize = 16;
const RUNS_BEFORE_A_LOOK: u8 = 8;
const TOGETHER: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Field(StringId),
    Item(usize),
}

#[derive(Debug)]
struct PartsRead(Vec<(SlotId, Option<Part>)>);

#[derive(Debug, Default)]
struct Formula {
    runs: AtomicU8,
    reads: OnceLock<Option<Box<PartsRead>>>,
}

#[derive(Debug)]
pub(crate) struct KnownParts(Vec<OnceLock<Box<[Formula; TOGETHER]>>>);

impl KnownParts {
    fn read_by(program: &Program, expression: ExprId, record: bool) -> Option<&PartsRead> {
        let known = program.parts.get_or_init(|| Self((0..program.expressions.len().div_ceil(TOGETHER)).map(|_| OnceLock::new()).collect()));
        let at = expression.0 as usize;
        let formula = &known.0.get(at / TOGETHER)?.get_or_init(Default::default)[at % TOGETHER];
        if !record && formula.runs.load(Ordering::Relaxed) < RUNS_BEFORE_A_LOOK {
            formula.runs.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        formula.reads.get_or_init(|| PartsRead::of(program, expression)).as_deref()
    }
}

fn callee_of_first_argument(code: &[Instruction]) -> Option<ExprId> {
    use Instruction::*;
    match code {
        [Apply(body, 1), ..]
        | [Push(_) | Local(_) | Slot(_), Apply(body, 2), ..]
        | [Local(_) | Slot(_), Push(_), Binary(_), Apply(body, 2), ..] => Some(*body),
        _ => None,
    }
}

fn local_fields(
    program: &Program, expr: ExprId, local: u8, remaining: &mut usize,
    depth: u8, field: &mut impl FnMut(StringId) -> bool,
) -> Option<()> {
    let code = program.expressions.get(expr.0 as usize)?.slice(&program.instructions)?;
    *remaining = remaining.checked_sub(code.len())?;
    if depth >= 8 { return None; }
    for (at, op) in code.iter().enumerate() {
        let call = match *op {
            Instruction::Host(..) | Instruction::Call(IMAGE_SIZE, _) => return None,
            Instruction::Local(index) if index == local => match &code[at + 1..] {
                [Instruction::Field(name), ..] => {
                    if !field(*name) { return None; }
                    continue;
                }
                rest => (callee_of_first_argument(rest)?, 0),
            },
            Instruction::Each(_, body, _) => (body, local),
            _ => continue,
        };
        if call != (expr, local) {
            local_fields(program, call.0, call.1, remaining, depth + 1, field)?;
        }
    }
    Some(())
}

impl PartsRead {
    fn of(program: &Program, expression: ExprId) -> Option<Box<Self>> {
        let mut reads = Vec::new();
        let mut functions = vec![expression];
        let (mut at, mut looked_at) = (0, 0);
        while let Some(&function) = functions.get(at) {
            at += 1;
            let code = program.expressions.get(function.0 as usize)?.slice(&program.instructions)?;
            looked_at += code.len() + functions.len();
            if looked_at > MOST_LOOKED_AT {
                return None;
            }
            for (place, op) in code.iter().enumerate() {
                match *op {
                    Instruction::Slot(slot) => {
                        let rest = &code[place + 1..];
                        if let Some(body) = callee_of_first_argument(rest) {
                            let mut left = MOST_LOOKED_AT - looked_at;
                            let start = reads.len();
                            let known = local_fields(program, body, 0, &mut left, 0, &mut |name| {
                                reads.push((slot, Some(Part::Field(name))));
                                true
                            });
                            looked_at = MOST_LOOKED_AT - left;
                            if known.is_some() && start != reads.len() { continue; }
                            reads.truncate(start);
                        }
                        reads.push((slot, match *rest {
                            [Instruction::Field(name), ..] => Some(Part::Field(name)),
                            [Instruction::Push(Value::Int(item)), Instruction::Index, ..] => usize::try_from(item).ok().map(Part::Item),
                            _ => None,
                        }));
                    }
                    Instruction::Apply(next, _) | Instruction::Each(_, next, _) if !functions.contains(&next) => functions.push(next),
                    Instruction::Host(..) | Instruction::Call(IMAGE_SIZE, _) => return None,
                    _ => (),
                }
            }
        }
        reads.sort_unstable_by_key(|read: &(SlotId, _)| read.0.0);
        reads.dedup();
        reads.iter().any(|(_, part)| part.is_some()).then(|| Box::new(Self(reads)))
    }

    fn of_slot(&self, slot: SlotId) -> &[(SlotId, Option<Part>)] {
        let reads = &self.0[self.0.partition_point(|read| read.0.0 < slot.0)..];
        &reads[..reads.partition_point(|read| read.0 == slot)]
    }
}

pub(super) type Before<'a> = &'a dyn Fn(SlotId) -> Option<Value>;

pub(super) struct Changes<'a> {
    written: &'a [SlotId],
    before: Before<'a>,
    after: &'a [Value],
    parts: OnceCell<Vec<Option<Vec<Part>>>>,
}

impl<'a> Changes<'a> {
    pub(super) fn new(written: &'a [SlotId], before: Before<'a>, after: &'a [Value]) -> Option<Self> {
        let changes = Self { written, before, after, parts: OnceCell::new() };
        let has_parts = |pair| matches!(pair, Some((Value::Record(_), Value::Record(_)) | (Value::List(_), Value::List(_))));
        (written.len() == 1 || written.iter().any(|&slot| has_parts(changes.values_of(slot)))).then_some(changes)
    }

    fn values_of(&self, slot: SlotId) -> Option<(Value, Value)> {
        Some(((self.before)(slot)?, *self.after.get(slot.0 as usize)?))
    }

    fn parts_of(&self, values: Values<'_>, slot: SlotId) -> Option<&[Part]> {
        let changed = |&slot: &SlotId| self.values_of(slot).and_then(|(before, after)| changed_parts(values, before, after));
        let parts = self.parts.get_or_init(|| self.written.iter().map(changed).collect());
        parts[self.written.iter().position(|&written| written == slot)?].as_deref()
    }

    pub(super) fn reaches_target(&self, values: Values<'_>, program: &Program, tree: &FrameState, consumer: &Consumer) -> bool {
        if let &[slot] = self.written && let Some((old, new)) = self.values_of(slot) {
            if values.arena.app && let Some(changed) = self.selection(values, program, tree, consumer) {
                return changed;
            }
            if !matches!((old, new), (Value::Record(_), Value::Record(_)) | (Value::List(_), Value::List(_))) { return true; }
        }
        self.reach(values, program, consumer)
    }

    fn selection(&self, values: Values<'_>, program: &Program, tree: &FrameState, consumer: &Consumer) -> Option<bool> {
        use Instruction::*;
        let PropertyValue::Expression(expr) = consumer.source else { return None };
        let code = program.expressions.get(expr.0 as usize)?.slice(&program.instructions)?;
        let [Slot(slot), Local(local), rest @ ..] = code else { return None };
        if self.written != [*slot] { return None; }
        let (before, after) = self.values_of(*slot)?;
        let scope = tree.instances.get(consumer.instance as usize)?.locals.slice(&tree.locals)?;
        let item = *scope.get(*local as usize)?;
        let (key, test) = match rest {
            [Field(id), tail @ ..] if matches!(item, Value::Record(_)) => (values.lookup(item, values.string(*id).ok()?).ok()?, tail),
            _ => (item, rest),
        };
        let simple = |v| matches!(v, Value::Int(_) | Value::Double(_) | Value::Bool(_) | Value::String(_) | Value::Null);
        if !simple(key) { return None; }
        match test {
            [Call(11, 2)] => {
                let Value::List(range) = after else { return None };
                if range.count as usize > MOST_CHANGED { return None; }
                let Value::Bool(selected) = tree.properties.get(consumer.property)?.value else { return None };
                let plain = crate::builtins::canonical::Forms::default();
                let forms = values.arena.forms.as_deref().unwrap_or(&plain);
                for &choice in values.list(range).ok()? {
                    if !simple(choice) { return None; }
                    if forms.equal(values, choice, key).ok()? { return Some(!selected); }
                }
                Some(selected)
            }
            [Binary(5 | 6)] | [Binary(5 | 6), JumpIfFalse(_), Push(_), Jump(_), Push(_)]
                if simple(before) && simple(after) => {
                Some(values.equivalent(before, key).ok()? != values.equivalent(after, key).ok()?)
            }
            _ => None,
        }
    }

    pub(super) fn reach(&self, values: Values<'_>, program: &Program, consumer: &Consumer) -> bool {
        let PropertyValue::Expression(expression) = consumer.source else { return true };
        let record = matches!(self.written, &[slot] if matches!(
            self.values_of(slot), Some((Value::Record(old), Value::Record(new))) if old != new
        ));
        let Some(reads) = KnownParts::read_by(program, expression, record) else { return true };
        let mut slots = consumer.slots().iter().filter(|slot| self.written.contains(slot));
        if slots.clone().any(|&slot| reads.of_slot(slot).iter().any(|&(_, part)| part.is_none())) {
            return true;
        }
        slots.any(|&slot| {
            let Some(changed) = self.parts_of(values, slot) else { return true };
            reads.of_slot(slot).iter().filter_map(|&(_, part)| part).any(|part| touches(values, changed, part))
        })
    }
}

fn touches(values: Values<'_>, changed: &[Part], part: Part) -> bool {
    changed.iter().any(|&changed| match (changed, part) {
        (Part::Item(changed), Part::Item(part)) => changed == part,
        (Part::Field(changed), Part::Field(part)) => is_same_name(values, changed, part),
        _ => true,
    })
}

fn is_same_name(values: Values<'_>, a: StringId, b: StringId) -> bool {
    a == b || matches!((values.key(a), values.key(b)), (Ok(a), Ok(b)) if a == b)
}

fn is_worth(changed: &[Part], parts: usize) -> bool {
    changed.len() < parts && changed.len() <= MOST_CHANGED
}

fn changed_parts(values: Values<'_>, before: Value, after: Value) -> Option<Vec<Part>> {
    let mut left = MOST_LOOKED_AT;
    let mut is_changed = |(before, after): (&Value, &Value)| {
        let mut available = left.max(MOST_COMPARED);
        let same = identical(values, *before, *after, &mut available);
        left = left.min(available);
        same != Some(true)
    };
    match (before, after) {
        (Value::Record(before), Value::Record(after)) => {
            let ((names, before), (names_after, after)) = (values.record(before).ok()?, values.record(after).ok()?);
            let size = names.len().max(names_after.len());
            if size > MOST_COMPARED { return None; }
            if names.len() != names_after.len() {
                let mut old = HashMap::with_capacity(names.len());
                for (&name, value) in names.iter().zip(before) {
                    if old.insert(values.key(name).ok()?, (name, value)).is_some() { return None; }
                }
                let mut changed = Vec::new();
                for (&name, value) in names_after.iter().zip(after) {
                    if old.remove(&values.key(name).ok()?).is_none_or(|(_, prior)| is_changed((prior, value))) {
                        changed.push(Part::Field(name));
                    }
                }
                changed.extend(old.into_values().map(|(name, _)| Part::Field(name)));
                return is_worth(&changed, size).then_some(changed);
            }
            let changed = names.iter().zip(before.iter().zip(after)).filter(|(_, pair)| is_changed(*pair));
            let changed: Vec<_> = changed.map(|(&name, _)| Part::Field(name)).take(MOST_CHANGED + 1).collect();
            (is_worth(&changed, names.len()) && names.iter().zip(names_after).all(|(&a, &b)| is_same_name(values, a, b))).then_some(changed)
        }
        (Value::List(before), Value::List(after)) => {
            let (before, after) = (values.list(before).ok()?, values.list(after).ok()?);
            if before.len() != after.len() || before.len() > MOST_COMPARED {
                return None;
            }
            let changed = before.iter().zip(after).enumerate().filter(|(_, pair)| is_changed(*pair));
            let changed: Vec<_> = changed.map(|(at, _)| Part::Item(at)).take(MOST_CHANGED + 1).collect();
            is_worth(&changed, before.len()).then_some(changed)
        }
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct LocalChange(Vec<Part>);

impl LocalChange {
    pub(super) fn between(values: Values<'_>, old: Value, new: Value) -> Option<Self> {
        if !matches!((old, new), (Value::Record(_), Value::Record(_))) { return None; }
        changed_parts(values, old, new).map(Self)
    }

    pub(super) fn reaches(
        &self, doc: &Document<'_>, values: Values<'_>, expr: ExprId, local: u8, remaining: &mut usize,
    ) -> bool {
        local_fields(&doc.program, expr, local, remaining, 0, &mut |name| {
            !touches(values, &self.0, Part::Field(name))
        }).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::{Constants, StateSlot};
    use crate::document::Instruction::*;

    const NAMES: [&str; 4] = ["a", "é", "e\u{301}", "c"];
    const SLOTS: usize = 4;

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % sides
        }

        fn number(&mut self) -> Input<'static> {
            match self.roll(4) {
                0 => Input::Double(self.roll(3) as f64),
                _ => Input::Int(self.roll(3) as i64),
            }
        }

        fn slot(&mut self) -> Instruction {
            Slot(SlotId(self.roll(SLOTS) as u32))
        }

        fn read(&mut self, functions: usize) -> Vec<Instruction> {
            let name = Field(StringId(self.roll(NAMES.len()) as u32));
            let item = Push(Value::Int(self.roll(4) as i64 - 1));
            let function = ExprId(self.roll(functions.max(1)) as u32);
            match self.roll(if functions == 0 { 5 } else { 8 }) {
                0 | 1 => vec![self.slot(), name],
                2 => vec![self.slot(), item, Index],
                3 => vec![self.slot()],
                4 => {
                    let (condition, yes, no) = (self.slot(), self.slot(), self.slot());
                    vec![condition, Push(Value::Int(0)), Index, JumpIfFalse(6), yes, Jump(7), no, name]
                }
                5 => vec![self.slot(), Apply(function, 1)],
                6 => vec![Slot(SlotId(2)), Each(0, function, 1)],
                _ => vec![self.slot(), name, Apply(function, 1)],
            }
        }

        fn formula(&mut self, functions: usize) -> Vec<Instruction> {
            let count = 1 + self.roll(3);
            let mut code = Vec::new();
            for _ in 0..count {
                let start = code.len() as u32;
                code.extend(self.read(functions).into_iter().map(|op| match op {
                    Jump(to) => Jump(to + start),
                    JumpIfFalse(to) => JumpIfFalse(to + start),
                    op => op,
                }));
            }
            if self.roll(2) == 0 {
                code.push(Local(0));
                code.push(List(count as u32 + 1));
            } else {
                code.push(List(count as u32));
            }
            code
        }
    }

    fn document(dice: &mut Dice) -> Document<'static> {
        const FORMULAS: usize = 12;
        let mut program = Program::default();
        for at in 0..FORMULAS {
            let code = dice.formula(at.min(FORMULAS / 2));
            program.expressions.push(TableRange { start: program.instructions.len() as u32, count: code.len() as u32 });
            program.instructions.extend(code);
        }
        let condition = [dice.slot(), Field(StringId(0)), Push(Value::Int(1)), Binary(5)];
        program.expressions.push(TableRange { start: program.instructions.len() as u32, count: 4 });
        program.instructions.extend(condition);
        let range = |start, count| TableRange { start, count };
        let node = |kind, locals, properties, children| Node { kind, locals, properties, children };
        let formula = |key, at: usize| Property { key, value: PropertyValue::Expression(ExprId(at as u32)) };
        Document {
            title: StringId(0),
            slots: vec![StateSlot { name: StringId(0), initial: Value::Null }; SLOTS],
            functions: vec![],
            constants: Constants::of_texts(&NAMES),
            program,
            tree: NodeTable {
                nodes: vec![
                    node(1, 0, range(0, 3), range(0, 2)),
                    node(28, 0, range(3, 1), range(2, 1)),
                    node(15, 0, range(4, 1), range(3, 1)),
                    node(1, 1, range(5, 1), range(0, 0)),
                    node(1, 0, range(6, 1), range(0, 0)),
                ],
                children: (1..5).map(NodeId).collect(),
                properties: vec![
                    formula(200, FORMULAS - 1),
                    formula(201, FORMULAS - 2),
                    formula(202, FORMULAS - 3),
                    formula(39, FORMULAS - 4),
                    formula(38, FORMULAS),
                    formula(200, FORMULAS - 5),
                    formula(200, FORMULAS - 6),
                ],
            },
            root: NodeId(0),
            handlers: vec![],
            sources: vec![],
            meta: None,
        }
    }

    fn describe(values: Values<'_>, value: Value) -> String {
        match value {
            Value::Double(number) => format!("{:x}", number.to_bits()),
            Value::String(id) => format!("{:?}", values.string(id).unwrap()),
            Value::List(id) => format!("{:?}", values.list(id).unwrap().iter().map(|&v| describe(values, v)).collect::<Vec<_>>()),
            Value::Record(id) => {
                let (names, fields) = values.record(id).unwrap();
                let fields = names.iter().zip(fields).map(|(&name, &v)| (values.string(name).unwrap(), describe(values, v)));
                format!("{:?}", fields.collect::<Vec<_>>())
            }
            other => format!("{other:?}"),
        }
    }

    fn shown(session: &Session<'_>) -> Vec<String> {
        let nodes = session.instances().iter().map(|instance| format!("{:?}", instance.node));
        let values = session.properties().iter().map(|property| format!("{} {}", property.key, describe(session.values(), property.value)));
        nodes.chain(values).collect()
    }

    fn set(dice: &mut Dice, sessions: &mut [&mut Session<'static>; 2]) {
        let changed: Vec<_> = (0..1 + dice.roll(2)).map(|_| SlotId(dice.roll(SLOTS) as u32)).collect();
        let numbers: Vec<[Input<'static>; 6]> = changed.iter().map(|_| std::array::from_fn(|_| dice.number())).collect();
        let second: Vec<_> = changed.iter().map(|_| ["b", "é", "é", "e\u{301}"][dice.roll(4)]).collect();
        let fields: Vec<_> = numbers.iter().zip(second).map(|(n, second)| [("a", n[0]), (second, n[1]), ("c", Input::List(&n[2..4]))]).collect();
        let events = changed.iter().zip(&fields).zip(&numbers).map(|((&slot, fields), numbers)| {
            let value = match dice.roll(8) {
                0 => numbers[0],
                1 => Input::Record(&fields[..2]),
                _ if slot.0 >= 2 => Input::List(&numbers[..2 + dice.roll(2)]),
                _ => Input::Record(fields),
            };
            Event::Set(slot, value)
        });
        let events: Vec<_> = events.collect();
        let [narrow, whole] = sessions;
        let outcome = narrow.step(&events).map(|_| ());
        assert_eq!(outcome, whole.step(&events).and_then(|_| whole.step(&[Event::Refresh])).map(|_| ()));
    }

    #[test]
    fn formulas_left_alone_show_what_a_whole_rebuild_shows() {
        for seed in 0..300 {
            let (mut dice, mut twin) = (Dice(seed), Dice(seed));
            let mut narrow = Session::open(document(&mut dice), Trust::App).unwrap();
            let mut whole = Session::open(document(&mut twin), Trust::App).unwrap();
            for _ in 0..12 + usize::from(RUNS_BEFORE_A_LOOK) {
                set(&mut dice, &mut [&mut narrow, &mut whole]);
                assert_eq!(shown(&narrow), shown(&whole), "seed {seed}");
            }
        }
    }

    #[test]
    fn field_reads_follow_arguments_and_captures_but_stop_at_whole_uses() {
        let slot = SlotId(0);
        let field = StringId(1);
        let mut program = Program::default();
        let mut add = |code: Vec<Instruction>| {
            let id = ExprId(program.expressions.len() as u32);
            program.expressions.push(TableRange { start: program.instructions.len() as u32, count: code.len() as u32 });
            program.instructions.extend(code);
            id
        };
        let read = add(vec![Local(0), Field(field)]);
        let capture = add(vec![Push(Value::Null), Each(0, read, 1)]);
        let call = add(vec![Slot(slot), Push(Value::Int(2)), Apply(capture, 2)]);
        let whole = add(vec![Local(0), Field(field), Local(0), Binary(5)]);
        let either = add(vec![Slot(slot), Apply(whole, 1)]);
        assert_eq!(PartsRead::of(&program, call).unwrap().of_slot(slot), &[(slot, Some(Part::Field(field)))]);
        assert!(PartsRead::of(&program, either).is_none());
    }

    #[test]
    fn only_formulas_that_read_a_changed_part_are_reached() {
        let mut document = document(&mut Dice(1));
        let (width, item, both) = (vec![Slot(SlotId(0)), Field(StringId(0))], vec![Slot(SlotId(0)), Push(Value::Int(1)), Index], vec![Slot(SlotId(0))]);
        let called = vec![Apply(ExprId(0), 0)];
        document.program = Program::default();
        for code in [width, item, both, called] {
            document.program.expressions.push(TableRange { start: document.program.instructions.len() as u32, count: code.len() as u32 });
            document.program.instructions.extend(code);
        }
        let mut arena = Arena::default();
        let names = [StringId(0), StringId(1)];
        let mut record = |a, b| arena.record(&document.constants, &names, &[Value::Int(a), Value::Int(b)]).unwrap();
        let (first, moved, wider) = (record(1, 1), record(1, 2), record(2, 1));
        let lists = [[1, 1], [2, 1], [1, 2]].map(|items| arena.list(&items.map(Value::Int)).unwrap());
        let mut dependencies = crate::dependencies::Dependencies::default();
        for at in 0..4 {
            dependencies.add(0, at, PropertyValue::Expression(ExprId(at as u32)), &mut vec![SlotId(0)]);
        }
        let values = Values { constants: &document.constants, arena: &arena };
        let reached = |before, after| {
            let (before, after) = (|_| Some(before), [after]);
            let changes = Changes::new(&[SlotId(0)], &before, &after);
            [0, 1, 2, 3].map(|at| changes.as_ref().is_none_or(|changes| changes.reach(values, &document.program, dependencies.consumer(at))))
        };
        for _ in 0..RUNS_BEFORE_A_LOOK {
            assert_eq!(reached(first, first), [true; 4]);
        }
        assert_eq!(reached(first, moved), [false, true, true, false]);
        assert_eq!(reached(first, wider), [true, true, true, true]);
        assert_eq!(reached(lists[0], lists[1]), [true, false, true, true]);
        assert_eq!(reached(lists[0], lists[2]), [true, true, true, true]);
        assert_eq!(reached(first, lists[0]), [true; 4]);
    }

    #[test]
    fn a_list_with_many_changed_items_is_read_as_a_whole() {
        let constants = Constants::of_texts(&[]);
        let mut arena = Arena::default();
        let mut list = |changed: usize| {
            let items: Vec<_> = (0..MOST_CHANGED + 9).map(|at| Value::Int(i64::from(at < changed))).collect();
            arena.list(&items).unwrap()
        };
        let [before, few, many] = [0, MOST_CHANGED, MOST_CHANGED + 1].map(&mut list);
        let values = Values { constants: &constants, arena: &arena };
        assert_eq!(changed_parts(values, before, few).map(|parts| parts.len()), Some(MOST_CHANGED));
        assert_eq!(changed_parts(values, before, many), None);
    }

    #[test]
    fn the_app_is_asked_again_after_any_change() {
        use crate::environment::{Answer, Environment, FactHost, Query};
        use crate::host::{Binding, Kind, PureHost};
        use std::sync::atomic::AtomicUsize;
        struct App(AtomicUsize);
        impl FactHost for App {
            fn resolve(&self, _: Values<'_>, _: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(vec![Answer::Value(Input::Null)])
            }
        }
        impl PureHost for App {
            fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(Some(Input::Null))
            }
        }

        let binding = Binding { name: "a", kind: Kind::Pure, access: Trust::App, min_arguments: 1, max_arguments: 1, replies: &[] };
        let record = |other| [("a", Input::Text("picture")), ("c", Input::Int(other))];
        for (name, question) in [("image size", Call(IMAGE_SIZE, 1)), ("library", Host(0, 1))] {
            let mut document = document(&mut Dice(1));
            document.program = Program {
                expressions: vec![TableRange { start: 0, count: 3 }],
                instructions: vec![Slot(SlotId(0)), Field(StringId(0)), question],
                ..Default::default()
            };
            document.functions = vec![StringId(0)];
            document.tree.nodes = vec![Node { kind: 1, locals: 0, properties: TableRange { start: 0, count: 1 }, children: TableRange { start: 0, count: 0 } }];
            document.tree.children = vec![];
            document.tree.properties = vec![Property { key: 200, value: PropertyValue::Expression(ExprId(0)) }];
            let app = App(AtomicUsize::new(0));
            let env = Environment::default().with_fact_host(&[IMAGE_SIZE], &app).with_pure_host(&app);
            let mut session = Session::open_with_environment(document, Trust::App, &[(SlotId(0), Input::Record(&record(0)))], &[binding], env).unwrap();
            for other in 1..=i64::from(RUNS_BEFORE_A_LOOK) + 1 {
                let asked = app.0.load(Ordering::Relaxed);
                session.step(&[Event::Set(SlotId(0), Input::Record(&record(other)))]).unwrap();
                assert_eq!(app.0.load(Ordering::Relaxed), asked + 1, "{name} {other}");
            }
        }
    }
}
