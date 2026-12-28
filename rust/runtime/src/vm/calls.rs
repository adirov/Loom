use super::*;
use crate::values::DYNAMIC;
use std::collections::HashMap;

const PLACES: usize = 256;
const GATES: usize = 128;
const MIN_WORK: usize = 16;
const HELD_WORK: usize = 128;
const MAX_ARGS: usize = 8;
const MAX_SLOTS: usize = 16;
const SHALLOW: usize = 8;
const FIRST_TRIES: u8 = 16;
const TRIES_AFTER_PAUSE: u8 = 4;
const TRIES_FOR_HIT: u8 = 4;
const MOST_TRIES: u8 = 64;
const SHORTEST_PAUSE: u16 = 16;
const LONGEST_PAUSE: u16 = 1024;
pub(super) const TEXT_WORK: usize = 8_192;
pub(super) const TEXT_BYTES: usize = 256 << 10;

#[derive(Default)]
pub(crate) struct Calls {
    pub(super) external: u64,
    pub(super) asked: u64,
    pub(super) translated: u64,
    pub(super) peak_depth: usize,
    pub(super) peak_tail: usize,
    gates: Vec<Gate>,
    entries: Vec<Option<Entry>>,
    pub(super) texts: Texts,
}

impl Calls {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.gates.clear();
    }

    #[inline(never)]
    pub(super) fn enter(&mut self, depth: usize, tail: bool) -> bool {
        let (peak, used, most) = if tail {
            (&mut self.peak_tail, depth / DEPTH_UNIT, TAIL_DEPTH)
        } else {
            (&mut self.peak_depth, depth % DEPTH_UNIT, CALL_DEPTH)
        };
        *peak = (*peak).max(used + 1);
        used < most
    }
}

#[derive(Clone, Copy)]
struct Gate {
    function: ExprId,
    tries: u8,
    pause: u16,
    next_pause: u16,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            function: ExprId(u32::MAX),
            tries: FIRST_TRIES,
            pause: 0,
            next_pause: SHORTEST_PAUSE,
        }
    }
}

struct Entry {
    function: ExprId,
    depth: usize,
    sub_depth: usize,
    sub_tail: usize,
    hit_limit: bool,
    pure_scalar: bool,
    held: bool,
    asked: Option<u64>,
    translated: bool,
    args: Vec<Value>,
    reads: Vec<SlotId>,
    slots: Vec<(SlotId, Value)>,
    result: Value,
    work: usize,
    bytes: usize,
    rewinds: u64,
}

#[derive(Default)]
pub(super) struct Texts {
    costly: Vec<Costly>,
    pub(super) searched: Vec<ExprId>,
    pub(super) kept: HashMap<Key, Text>,
    pub(super) bytes: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Costly {
    expr: ExprId,
    function: ExprId,
    arguments: usize,
    stop: usize,
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct Key {
    function: ExprId,
    args: [(u8, u64); MAX_ARGS],
}

pub(super) struct Text {
    pub(super) text: Box<str>,
    work: usize,
    bytes: usize,
}

impl Key {
    fn new(function: ExprId, values: &[Value]) -> Option<Self> {
        let mut args = [(0, 0); MAX_ARGS];
        if values.len() > MAX_ARGS {
            return None;
        }
        for (arg, &value) in args.iter_mut().zip(values) {
            *arg = match value {
                Value::Null => (1, 0),
                Value::Bool(b) => (2, b.into()),
                Value::Int(n) => (3, n as u64),
                Value::Double(d) => (4, d.to_bits()),
                _ => return None,
            };
        }
        Some(Self { function, args })
    }
}

impl Texts {
    #[inline(always)]
    pub(super) fn find(&self, expr: ExprId) -> Option<Costly> {
        if self.costly.is_empty() {
            return None;
        }
        let at = self.costly.binary_search_by_key(&expr.0, |call| call.expr.0).ok()?;
        Some(self.costly[at])
    }

    fn keep(&mut self, key: Key, text: Text) {
        let size = text.text.len() + 256;
        if size > TEXT_BYTES / 8 {
            return;
        }
        if self.bytes + size > TEXT_BYTES {
            self.kept.clear();
            self.bytes = 0;
        }
        if self.kept.insert(key, text).is_none() {
            self.bytes += size;
        }
    }
}

#[inline]
fn is_plain(v: Value) -> bool {
    match v {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Double(_) => true,
        Value::String(id) => id.0 < DYNAMIC,
        _ => false,
    }
}

#[inline]
fn same_atom(values: Values<'_>, a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
        (Value::String(x), Value::String(y)) => {
            x == y || values.string(x).ok() == values.string(y).ok()
        }
        _ => a == b,
    }
}

fn same_arg(values: Values<'_>, a: Value, b: Value) -> bool {
    if same_atom(values, a, b) {
        return true;
    }
    match (a, b) {
        (Value::Record(x), Value::Record(y)) => {
            let (Ok((kx, vx)), Ok((ky, vy))) = (values.record(x), values.record(y)) else {
                return false;
            };
            kx.len() <= SHALLOW
                && kx == ky
                && vx.iter().zip(vy).all(|(&a, &b)| same_atom(values, a, b))
        }
        (Value::List(x), Value::List(y)) => {
            if x.count != y.count || x.count as usize > SHALLOW {
                return false;
            }
            let (Ok(vx), Ok(vy)) = (values.list(x), values.list(y)) else {
                return false;
            };
            vx.iter().zip(vy).all(|(&a, &b)| same_atom(values, a, b))
        }
        _ => false,
    }
}

fn mark(values: Values<'_>, value: Value) -> usize {
    match value {
        Value::Int(n) => (n as usize).wrapping_mul(13),
        Value::Double(d) => {
            let bits = d.to_bits();
            ((bits >> 40) ^ bits) as usize
        }
        Value::Bool(b) => if b { 5 } else { 7 },
        Value::String(id) => values
            .string(id)
            .map_or(id.0 as usize, |s| {
                s.len()
                    .wrapping_mul(31)
                    .wrapping_add(s.as_bytes().last().copied().unwrap_or(0) as usize * 3)
            }),
        Value::Record(id) => values
            .record(id)
            .map_or(id as usize, |(_, items)| items.len()),
        Value::List(range) => range.count as usize,
        Value::Spans(id) => id as usize,
        Value::Null => 1,
    }
}

fn place(values: Values<'_>, f: ExprId, args: &[Value]) -> usize {
    let mut h = (f.0 as usize).wrapping_mul(0x9e37_79b9);
    for &arg in args {
        h = h.wrapping_mul(31);
        let m = match arg {
            Value::Record(id) => values.record(id).map_or(1, |(_, items)| {
                items.len()
                    .wrapping_add(items.first().map_or(0, |&v| mark(values, v)))
                    .wrapping_add(items.last().map_or(0, |&v| mark(values, v)))
            }),
            Value::List(range) => values.list(range).map_or(range.count as usize, |items| {
                items.len()
                    .wrapping_add(items.first().map_or(0, |&v| mark(values, v)))
                    .wrapping_add(items.last().map_or(0, |&v| mark(values, v).wrapping_mul(7)))
            }),
            other => mark(values, other),
        };
        h = h.wrapping_add(m);
    }
    (h ^ (h >> 8) ^ (h >> 17)) & (PLACES - 1)
}

impl Machine<'_, '_> {
    pub(super) fn apply(
        &mut self,
        f: ExprId,
        start: usize,
        depth: usize,
    ) -> Result<Value> {
        let argc = self.stack.len() - start;
        if self.budget.enforced || argc > MAX_ARGS {
            return self.run_from(f, start, &[], depth, 0, usize::MAX, 0, false);
        }
        let gate_slot = (f.0 as usize) & (GATES - 1);
        if let Some(gate) = self.budget.calls.gates.get_mut(gate_slot)
            && gate.function == f
            && gate.pause > 0
        {
            gate.pause -= 1;
            return self.run_from(f, start, &[], depth, 0, usize::MAX, 0, false);
        }
        let call_d = depth % DEPTH_UNIT;
        let tail_d = depth / DEPTH_UNIT;
        let mut cached_index = None;
        if !self.budget.calls.entries.is_empty() {
            let values = self.values();
            let index = place(values, f, &self.stack[start..]);
            cached_index = Some(index);
            if let Some(entry) = &self.budget.calls.entries[index]
                && entry.function == f
                && (entry.depth == depth
                    || (!entry.hit_limit
                        && call_d + entry.sub_depth <= CALL_DEPTH
                        && tail_d + entry.sub_tail <= TAIL_DEPTH))
                && (entry.pure_scalar
                    || entry.rewinds == self.arena.rewinds
                    || entry.held && self.arena.holds(entry.rewinds))
                && (entry.asked.is_none() || entry.asked == self.arena.current_build())
                && entry.args.len() == argc
                && entry
                    .args
                    .iter()
                    .zip(&self.stack[start..])
                    .all(|(&a, &b)| same_arg(values, a, b))
                && entry
                    .slots
                    .iter()
                    .all(|&(id, v)| same_atom(values, self.slots[id.0 as usize], v))
                && self.budget.expression >= entry.work
                && self.arena.limit() - self.arena.used_bytes() >= entry.bytes
            {
                self.reads.extend_from_slice(&entry.reads);
                self.arena.charge(entry.bytes)?;
                let (work, result, sub_depth, sub_tail) =
                    (entry.work, entry.result, entry.sub_depth, entry.sub_tail);
                self.budget.calls.asked += u64::from(entry.asked.is_some());
                self.budget.calls.translated += u64::from(entry.translated);
                if let Some(gate) = self.budget.calls.gates.get_mut(gate_slot)
                    && gate.function == f
                {
                    gate.tries = gate.tries.saturating_add(TRIES_FOR_HIT).min(MOST_TRIES);
                    gate.next_pause = SHORTEST_PAUSE;
                }
                self.budget.calls.peak_depth = self.budget.calls.peak_depth.max(call_d + sub_depth);
                self.budget.calls.peak_tail = self.budget.calls.peak_tail.max(tail_d + sub_tail);
                self.budget.instruction(work)?;
                return Ok(result);
            }
        }
        let mut saved_args = [Value::Null; MAX_ARGS];
        saved_args[..argc].copy_from_slice(&self.stack[start..]);
        let work = self.budget.expression;
        let bytes = self.arena.used_bytes();
        let reads = self.reads.len();
        let external = self.budget.calls.external;
        let asked = self.budget.calls.asked;
        let translated = self.budget.calls.translated;
        let outer_depth = self.budget.calls.peak_depth;
        let outer_tail = self.budget.calls.peak_tail;
        self.budget.calls.peak_depth = call_d;
        self.budget.calls.peak_tail = tail_d;
        let result = self.run_from(f, start, &[], depth, 0, usize::MAX, 0, false)?;
        let peak_depth = self.budget.calls.peak_depth;
        let peak_tail = self.budget.calls.peak_tail;
        self.budget.calls.peak_depth = outer_depth.max(peak_depth);
        self.budget.calls.peak_tail = outer_tail.max(peak_tail);
        let work = work - self.budget.expression;
        if self.budget.calls.gates.is_empty() {
            self.budget.calls.gates.resize(GATES, Gate::default());
        }
        let gate = &mut self.budget.calls.gates[gate_slot];
        if gate.function != f {
            *gate = Gate {
                function: f,
                ..Gate::default()
            };
        }
        gate.tries = gate.tries.saturating_sub(1);
        if gate.tries == 0 {
            gate.tries = TRIES_AFTER_PAUSE;
            gate.pause = gate.next_pause;
            gate.next_pause = (gate.next_pause * 2).min(LONGEST_PAUSE);
        }
        if work <= MIN_WORK {
            return Ok(result);
        }
        let sub_depth = peak_depth.saturating_sub(call_d);
        let sub_tail = peak_tail.saturating_sub(tail_d);
        let hit_limit = peak_depth > CALL_DEPTH || peak_tail > TAIL_DEPTH;
        let reads = &self.reads[reads..];
        let asked = asked != self.budget.calls.asked;
        if reads.len() <= 512
            && external == self.budget.calls.external
            && (!asked || self.arena.current_build().is_some())
        {
            let mut slot_buf = [(SlotId(0), Value::Null); MAX_SLOTS];
            let mut slot_count = 0usize;
            for &id in reads {
                if !slot_buf[..slot_count].iter().any(|&(s, _)| id == s) {
                    if slot_count == MAX_SLOTS {
                        return Ok(result);
                    }
                    slot_buf[slot_count] = (id, self.slots[id.0 as usize]);
                    slot_count += 1;
                }
            }
            let args_slice = &saved_args[..argc];
            let slots_slice = &slot_buf[..slot_count];
            let pure_scalar = is_plain(result)
                && args_slice.iter().all(|&v| is_plain(v))
                && slots_slice.iter().all(|&(_, v)| is_plain(v));
            let bytes = self.arena.used_bytes() - bytes;
            let held = !pure_scalar && work >= HELD_WORK && self.arena.hold(bytes);
            let index = cached_index.unwrap_or_else(|| place(self.values(), f, args_slice));
            let asked_build = self.arena.current_build().filter(|_| asked);
            let entries = &mut self.budget.calls.entries;
            if entries.is_empty() {
                entries.resize_with(PLACES, || None);
            }
            let (mut args_vec, mut reads_vec, mut slots_vec) = match entries[index].take() {
                Some(old) => (old.args, old.reads, old.slots),
                None => (Vec::new(), Vec::new(), Vec::new()),
            };
            args_vec.clear();
            args_vec.extend_from_slice(args_slice);
            reads_vec.clear();
            reads_vec.extend_from_slice(reads);
            slots_vec.clear();
            slots_vec.extend_from_slice(slots_slice);
            entries[index] = Some(Entry {
                function: f,
                depth,
                sub_depth,
                sub_tail,
                hit_limit,
                pure_scalar,
                held,
                asked: asked_build,
                translated: translated != self.budget.calls.translated,
                args: args_vec,
                reads: reads_vec,
                slots: slots_vec,
                result,
                work,
                bytes,
                rewinds: self.arena.rewinds,
            });
        }
        Ok(result)
    }

    #[cold]
    pub(super) fn learn_costly(&mut self, expr: ExprId, result: &Result<Value>) {
        let program = &self.document.program;
        let texts = &mut self.budget.calls.texts;
        if self.budget.enforced
            || !matches!(result, Ok(text @ Value::String(_)) if !is_plain(*text))
        {
            return;
        }
        let called = |expr: usize| {
            let code = program.expressions.get(expr)?.slice(&program.instructions)?;
            let (&Instruction::Apply(function, arguments), rest) = code.split_last()? else {
                return None;
            };
            Some((function, arguments.into(), rest))
        };
        let Some((costly, ..)) = called(expr.0 as usize) else {
            return;
        };
        if texts.searched.contains(&costly) {
            return;
        }
        texts.searched.push(costly);
        for expr in 0..program.expressions.len() {
            if let Some((function, arguments, rest)) = called(expr)
                && function == costly
                && !rest.iter().any(|instruction| match instruction {
                    Instruction::Jump(to) | Instruction::JumpIfFalse(to) | Instruction::ShortCircuit(_, to) => {
                        *to as usize > rest.len()
                    }
                    _ => false,
                })
            {
                let (expr, stop) = (ExprId(expr as u32), rest.len());
                texts.costly.push(Costly { expr, function, arguments, stop });
            }
        }
        texts.costly.sort_unstable_by_key(|call| call.expr.0);
        texts.costly.dedup_by_key(|call| call.expr.0);
    }

    #[cold]
    pub(super) fn costly_call(&mut self, call: Costly, locals: &[Value]) -> Result<Value> {
        self.run_from(call.expr, 0, locals, 0, 0, call.stop, 0, false)?;
        let program = &self.document.program;
        let code = program.expressions.get(call.function.0 as usize).and_then(|f| f.slice(&program.instructions));
        if !matches!(code, Some([Instruction::Frame(_), ..])) {
            self.budget.instruction(1)?;
        }
        let start = self.stack.len().saturating_sub(call.arguments);
        let result = self.costly_text(call.function, start)?;
        self.budget.instruction(1 + self.value_cost(result, true)?)?;
        Ok(result)
    }

    fn costly_text(&mut self, function: ExprId, start: usize) -> Result<Value> {
        let key = Key::new(function, &self.stack[start..]);
        let used = self.arena.used_bytes();
        let calls = &self.budget.calls;
        if let Some(kept) = key.as_ref().and_then(|key| calls.texts.kept.get(key))
            && self.budget.expression >= kept.work
            && self.arena.limit() - used >= kept.bytes
        {
            let result = self.arena.push_text(&kept.text)?;
            let added = self.arena.used_bytes() - used;
            self.arena.charge(kept.bytes.saturating_sub(added))?;
            let work = kept.work;
            self.budget.instruction(work)?;
            return Ok(result);
        }
        let before = (calls.external, calls.asked, calls.translated, self.reads.len());
        let work = self.budget.expression;
        let result = self.run_from(function, start, &[], DEPTH_UNIT, 0, usize::MAX, 0, false)?;
        let work = work - self.budget.expression;
        let calls = &self.budget.calls;
        if work >= TEXT_WORK
            && (calls.external, calls.asked, calls.translated, self.reads.len()) == before
            && let (Some(key), Value::String(id)) = (key, result)
            && !is_plain(result)
        {
            let text = Text {
                text: self.values().string(id)?.into(),
                work,
                bytes: self.arena.used_bytes() - used,
            };
            self.budget.calls.texts.keep(key, text);
        }
        Ok(result)
    }
}
