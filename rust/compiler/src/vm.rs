use std::rc::Rc;

use crate::builtins;
use crate::host::{Host, NoHost};
use crate::{BinaryOp, EachOp, Expr, Instr, Record, Shape, UnaryOp, Value, limits, text};

pub const STACK_LIMIT: usize = 256;
pub const STEP_LIMIT: i64 = 100_000;
pub const COLLECTION_LIMIT: usize = limits::COLLECTION_ITEMS;
pub const CALL_DEPTH_LIMIT: usize = crate::CALL_DEPTH_LIMIT;
pub const TAIL_DEPTH_LIMIT: usize = 96;
pub(crate) const TAIL_DEPTH_UNIT: usize = 128;
pub const STRING_LIMIT: usize = limits::STRING_BYTES;

#[derive(Clone, Copy)]
enum Locals<'a> {
    Entry(&'a [Value]),
    Frame { base: usize, size: usize },
}

impl Locals<'_> {
    fn is_frame(&self) -> bool {
        matches!(self, Locals::Frame { .. })
    }

    fn count(&self) -> usize {
        match self {
            Locals::Entry(values) => values.len(),
            Locals::Frame { size, .. } => *size,
        }
    }

    fn all<'s>(&'s self, stack: &'s [Value]) -> &'s [Value] {
        match self {
            Locals::Entry(values) => values,
            Locals::Frame { base, size } => stack.get(*base..base + size).unwrap_or(&[]),
        }
    }

    fn at(&self, l: usize, stack: &[Value]) -> Option<Value> {
        match self {
            Locals::Entry(values) => values.get(l).cloned(),
            Locals::Frame { base, size } => {
                if l < *size {
                    stack.get(base + l).cloned()
                } else {
                    None
                }
            }
        }
    }
}

enum Operand {
    Constant(Value),
    Slot(usize),
    SlotField(usize, Rc<str>),
    Local(usize),
    LocalField(usize, Rc<str>),
}

enum Fast {
    Operand(Operand),
    Binary(Operand, Operand, BinaryOp),
}

fn operand(code: &[Instr], i: &mut usize, end: usize) -> Option<Operand> {
    if *i >= end {
        return None;
    }
    if let Instr::Local(l) = code[*i]
        && *i + 1 < end
        && let Instr::Field(f) = &code[*i + 1]
    {
        *i += 2;
        return Some(Operand::LocalField(l as usize, f.clone()));
    }
    if let Instr::Slot(s) = code[*i]
        && *i + 1 < end
        && let Instr::Field(f) = &code[*i + 1]
    {
        *i += 2;
        return Some(Operand::SlotField(s as usize, f.clone()));
    }
    let o = match &code[*i] {
        Instr::Push(v) => Operand::Constant(v.clone()),
        Instr::Slot(s) => Operand::Slot(*s as usize),
        Instr::Local(l) => Operand::Local(*l as usize),
        _ => return None,
    };
    *i += 1;
    Some(o)
}

fn fast_path(code: &[Instr]) -> Option<Fast> {
    if code.len() > 5 {
        return None;
    }
    let mut i = 0;
    if let Some(o) = operand(code, &mut i, code.len())
        && i == code.len()
    {
        return Some(Fast::Operand(o));
    }
    let Some(Instr::Binary(op)) = code.last() else { return None };
    let end = code.len() - 1;
    i = 0;
    let a = operand(code, &mut i, end)?;
    let b = operand(code, &mut i, end)?;
    if i != end {
        return None;
    }
    Some(Fast::Binary(a, b, *op))
}

pub fn eval(expr: &Expr, slots: &[Value], program: &[Expr], work: &mut i64) -> Value {
    eval_in(expr, slots, &[], program, work, &mut Vec::new())
}

pub fn eval_in(
    expr: &Expr,
    slots: &[Value],
    locals: &[Value],
    program: &[Expr],
    work: &mut i64,
    stack: &mut Vec<Value>,
) -> Value {
    eval_allowing(expr, slots, locals, program, work, stack, STEP_LIMIT, &mut NoHost)
}

pub fn eval_allowing(
    expr: &Expr,
    slots: &[Value],
    locals: &[Value],
    program: &[Expr],
    work: &mut i64,
    stack: &mut Vec<Value>,
    allowance: i64,
    host: &mut dyn Host,
) -> Value {
    let start = STEP_LIMIT - allowance.max(STEP_LIMIT);
    let mut steps = start;
    stack.clear();
    let value = execute(expr, slots, Locals::Entry(locals), program, &mut steps, stack, host);
    *work += steps - start;
    value
}

pub fn cost(v: &Value) -> i64 {
    (match v {
        Value::List(l) => l.len(),
        Value::Record(r) => r.len(),
        Value::String(s) => s.len() >> 5,
        _ => 0,
    }) as i64
}

pub fn size(v: &Value) -> i64 {
    (match v {
        Value::String(s) => s.len() >> 5,
        Value::List(l) => l.len() >> 4,
        Value::Record(r) => r.len() >> 4,
        _ => 0,
    }) as i64
}

pub(crate) fn binary_cost(op: BinaryOp, a: &Value, b: &Value) -> i64 {
    use BinaryOp::*;
    match op {
        And | Or | Coalesce | Sub | Mul | Div | Mod => 0,
        Add if matches!(a, Value::String(_)) || matches!(b, Value::String(_)) => 0,
        _ => size(a) + size(b),
    }
}

fn read_field(base: &Value, name: &str, steps: &mut i64) -> Value {
    match base {
        Value::Record(r) => r.get(name).cloned().unwrap_or_default(),
        _ => {
            if let Value::String(s) = base {
                *steps += (s.len() >> 5) as i64;
            }
            field(base, name)
        }
    }
}

fn operand_value(o: &Operand, slots: &[Value], locals: Locals, stack: &[Value], steps: &mut i64) -> Value {
    match o {
        Operand::Constant(v) => v.clone(),
        Operand::Slot(s) => slots.get(*s).cloned().unwrap_or_default(),
        Operand::SlotField(s, f) => match slots.get(*s) {
            Some(base) => read_field(base, f, steps),
            None => Value::Null,
        },
        Operand::Local(l) => locals.at(*l, stack).unwrap_or_default(),
        Operand::LocalField(l, f) => match locals.at(*l, stack) {
            Some(base) => read_field(&base, f, steps),
            None => Value::Null,
        },
    }
}

enum Started<'a> {
    Value(Value),
    Running(Activation<'a>),
}

struct Activation<'a> {
    expr: &'a Expr,
    pc: usize,
    locals: Locals<'a>,
    bottom: usize,
    entry: usize,
    depth: usize,
    waiting: Waiting<'a>,
}

enum Waiting<'a> {
    Nothing,
    Apply(usize),
    Each(Box<Walk<'a>>),
}

enum Exit<'a> {
    Return(Value),
    Apply { callee: &'a Expr, base: usize, n: usize, inner: usize },
    Each { op: EachOp, source: Value, initial: Value, body: &'a Expr, base: usize },
}

impl<'a> Activation<'a> {
    fn new(expr: &'a Expr, pc: usize, locals: Locals<'a>, depth: usize, entry: usize) -> Activation<'a> {
        Activation { expr, pc, locals, bottom: entry, entry, depth, waiting: Waiting::Nothing }
    }
}

fn start<'a>(
    expr: &'a Expr,
    slots: &[Value],
    locals: Locals<'a>,
    depth: usize,
    steps: &mut i64,
    stack: &[Value],
) -> Started<'a> {
    match fast_path(&expr.code) {
        Some(Fast::Operand(o)) => {
            *steps += 1;
            Started::Value(operand_value(&o, slots, locals, stack, steps))
        }
        Some(Fast::Binary(a, b, op)) => {
            *steps += 1;
            let x = operand_value(&a, slots, locals, stack, steps);
            let y = operand_value(&b, slots, locals, stack, steps);
            *steps += binary_cost(op, &x, &y);
            Started::Value(binary(op, &x, &y))
        }
        None => Started::Running(Activation::new(expr, 0, locals, depth, stack.len())),
    }
}

fn execute<'a>(
    expr: &'a Expr,
    slots: &[Value],
    locals: Locals<'a>,
    program: &'a [Expr],
    steps: &mut i64,
    stack: &mut Vec<Value>,
    host: &mut dyn Host,
) -> Value {
    let mut callers: Vec<Activation<'a>> = Vec::new();
    let mut started = start(expr, slots, locals, 0, steps, stack);
    loop {
        let mut value = match started {
            Started::Value(v) => v,
            Started::Running(mut act) => match advance(&mut act, slots, program, steps, stack, host) {
                Exit::Return(v) => {
                    stack.truncate(act.entry);
                    v
                }
                Exit::Apply { callee, base, n, inner } => {
                    started = if let Some(Instr::Frame(s)) = callee.code.first() {
                        let size = n.max(*s as usize);
                        append_nulls(stack, size as isize - n as isize);
                        Started::Running(Activation::new(callee, 1, Locals::Frame { base, size }, inner, stack.len()))
                    } else {
                        start(callee, slots, Locals::Frame { base, size: n }, inner, steps, stack)
                    };
                    act.waiting = Waiting::Apply(base);
                    callers.push(act);
                    continue;
                }
                Exit::Each { op, source, initial, body, base } => {
                    let mut walk = Walk::new(op, &source, initial, body, base, act.locals, stack);
                    if walk.items.is_empty() {
                        let r = walk.finish(stack);
                        stack.truncate(walk.frame);
                        stack.push(r);
                        started = Started::Running(act);
                        continue;
                    }
                    walk.advance(stack);
                    started = start(body, slots, walk.view, act.depth + 1, steps, stack);
                    act.waiting = Waiting::Each(Box::new(walk));
                    callers.push(act);
                    continue;
                }
            },
        };
        loop {
            let Some(mut act) = callers.pop() else { return value };
            *steps += 1 + cost(&value);
            if *steps > STEP_LIMIT {
                stack.truncate(act.entry);
                value = Value::Null;
                continue;
            }
            match std::mem::replace(&mut act.waiting, Waiting::Nothing) {
                Waiting::Apply(base) => {
                    stack.truncate(base);
                    stack.push(value);
                    started = Started::Running(act);
                    break;
                }
                Waiting::Each(mut walk) => match walk.take(value, steps, stack) {
                    None => {
                        stack.truncate(act.entry);
                        value = Value::Null;
                    }
                    Some(Some(r)) => {
                        stack.truncate(walk.frame);
                        stack.push(r);
                        started = Started::Running(act);
                        break;
                    }
                    Some(None) => {
                        walk.advance(stack);
                        started = start(walk.body, slots, walk.view, act.depth + 1, steps, stack);
                        act.waiting = Waiting::Each(walk);
                        callers.push(act);
                        break;
                    }
                },
                Waiting::Nothing => unreachable!(),
            }
        }
    }
}

fn pop(stack: &mut Vec<Value>, base: usize) -> Value {
    if stack.len() > base { stack.pop().unwrap() } else { Value::Null }
}

fn append_nulls(stack: &mut Vec<Value>, count: isize) {
    for _ in 0..count.max(0) {
        stack.push(Value::Null);
    }
}

fn advance<'a>(
    act: &mut Activation<'a>,
    slots: &[Value],
    program: &'a [Expr],
    steps: &mut i64,
    stack: &mut Vec<Value>,
    host: &mut dyn Host,
) -> Exit<'a> {
    let code = &act.expr.code;
    let depth = act.depth;
    let mut bottom = act.bottom;
    let mut locals = act.locals;
    let mut pc = act.pc as isize;
    while pc >= 0 && (pc as usize) < code.len() {
        *steps += 1;
        if *steps > STEP_LIMIT || stack.len() - bottom > STACK_LIMIT {
            return Exit::Return(Value::Null);
        }
        match &code[pc as usize] {
            Instr::Push(v) => stack.push(v.clone()),
            Instr::Slot(s) => stack.push(slots.get(*s as usize).cloned().unwrap_or_default()),
            Instr::Local(l) => {
                let v = locals.at(*l as usize, stack).unwrap_or_default();
                stack.push(v);
            }
            Instr::LocalField(l, f) => {
                *steps += 1;
                let v = match locals.at(*l as usize, stack) {
                    Some(base) => read_field(&base, f, steps),
                    None => Value::Null,
                };
                stack.push(v);
            }
            Instr::LocalIndex(l, k) => {
                *steps += 2;
                let v = match locals.at(*l as usize, stack) {
                    Some(Value::List(items)) if (*k as usize) < items.len() => items[*k as usize].clone(),
                    Some(base) => {
                        if let Value::String(s) = &base {
                            *steps += (s.len() >> 5) as i64;
                        }
                        subscript(&base, &Value::Int(*k as i64))
                    }
                    None => Value::Null,
                };
                stack.push(v);
            }
            Instr::Lifted(l, node) => {
                let all = locals.all(stack);
                let v = *l >= 0 && (*l as usize) < all.len() && host.lifted(*node as u32, &all[..=*l as usize]);
                stack.push(Value::Bool(v));
            }
            Instr::Field(name) => {
                let base = pop(stack, bottom);
                let v = read_field(&base, name, steps);
                stack.push(v);
            }
            Instr::Index => {
                let i = pop(stack, bottom);
                let base = pop(stack, bottom);
                if let Value::String(s) = &base {
                    *steps += (s.len() >> 5) as i64;
                }
                stack.push(subscript(&base, &i));
            }
            Instr::Unary(op) => {
                let v = pop(stack, bottom);
                stack.push(match op {
                    UnaryOp::Not => Value::Bool(!v.is_truthy()),
                    UnaryOp::Neg => match v {
                        Value::Int(i) => Value::Int(0i64.wrapping_sub(i)),
                        _ => Value::Double(-v.as_double().unwrap_or(0.0)),
                    },
                });
            }
            Instr::Binary(op) => {
                let b = pop(stack, bottom);
                let a = pop(stack, bottom);
                *steps += binary_cost(*op, &a, &b);
                stack.push(binary(*op, &a, &b));
            }
            Instr::ShortCircuit(op, t) => {
                let value = pop(stack, bottom);
                if match op {
                    BinaryOp::And => !value.is_truthy(),
                    BinaryOp::Or => value.is_truthy(),
                    BinaryOp::Coalesce => !value.is_null(),
                    _ => false,
                } {
                    stack.push(value);
                    pc = *t as isize;
                    continue;
                }
            }
            Instr::Jump(t) => {
                pc = *t as isize;
                continue;
            }
            Instr::JumpIfFalse(t) => {
                let v = pop(stack, bottom);
                if !v.is_truthy() {
                    pc = *t as isize;
                    continue;
                }
            }
            Instr::Call(f, argc) => {
                let n = (*argc as usize).min(stack.len() - bottom);
                let at = stack.len() - n;
                *steps += builtins::cost(*f, &stack[at..]);
                let r = if *steps > STEP_LIMIT {
                    Value::Null
                } else if f.needs_environment() {
                    builtins::ask(host, *f, &stack[at..])
                } else {
                    builtins::call(*f, &stack[at..])
                };
                stack.truncate(at);
                stack.push(r);
            }
            Instr::Host(f, argc) => {
                let n = (*argc as usize).min(stack.len() - bottom);
                let at = stack.len() - n;
                let r = if *f < 0 { Value::Null } else { admitted(host.call(*f as u32, &stack[at..])) };
                stack.truncate(at);
                stack.push(r);
            }
            Instr::Apply(f, argc) => {
                let n = (*argc as usize).min(stack.len() - bottom);
                let tail = pc as usize == code.len() - 1;
                let allowed = if tail {
                    depth / TAIL_DEPTH_UNIT < TAIL_DEPTH_LIMIT
                } else {
                    depth % TAIL_DEPTH_UNIT < CALL_DEPTH_LIMIT
                };
                if !allowed || *f < 0 || *f as usize >= program.len() {
                    stack.truncate(stack.len() - n);
                    stack.push(Value::Null);
                } else {
                    act.pc = pc as usize + 1;
                    act.bottom = bottom;
                    act.locals = locals;
                    return Exit::Apply {
                        callee: &program[*f as usize],
                        base: stack.len() - n,
                        n,
                        inner: depth + if tail { TAIL_DEPTH_UNIT } else { 1 },
                    };
                }
            }
            Instr::Each(op, f, frame_base) => {
                let initial = if *op == EachOp::Reduce { pop(stack, bottom) } else { Value::Null };
                let source = pop(stack, bottom);
                if depth % TAIL_DEPTH_UNIT >= CALL_DEPTH_LIMIT || *f < 0 || *f as usize >= program.len() {
                    stack.push(Value::Null);
                } else {
                    act.pc = pc as usize + 1;
                    act.bottom = bottom;
                    act.locals = locals;
                    return Exit::Each {
                        op: *op,
                        source,
                        initial,
                        body: &program[*f as usize],
                        base: *frame_base as usize,
                    };
                }
            }
            Instr::Frame(size) => {
                let count = locals.count();
                if !(locals.is_frame() && count >= *size as usize) {
                    let base = stack.len();
                    for i in 0..count {
                        let v = locals.at(i, stack).unwrap_or_default();
                        stack.push(v);
                    }
                    append_nulls(stack, *size as isize - count as isize);
                    locals = Locals::Frame { base, size: stack.len() - base };
                    bottom = stack.len();
                }
            }
            Instr::Store(index) => {
                let v = pop(stack, bottom);
                if let Locals::Frame { base, size } = locals
                    && (*index as usize) < size
                {
                    stack[base + *index as usize] = v;
                }
            }
            Instr::Concat(n) => {
                let n = (*n as usize).min(stack.len() - bottom);
                let at = stack.len() - n;
                let mut s = String::new();
                let mut fits = true;
                for v in &stack[at..] {
                    if !fits {
                        break;
                    }
                    let t = v.text();
                    fits = s.len() + t.len() <= STRING_LIMIT;
                    if fits {
                        s.push_str(&t);
                    }
                }
                stack.truncate(at);
                *steps += (s.len() >> 5) as i64;
                stack.push(if fits { Value::string(&s) } else { Value::Null });
            }
            Instr::MakeRecord(keys) => {
                let available = stack.len() - bottom;
                let n = keys.len().min(available);
                let at = stack.len() - n;
                let pairs = keys[keys.len() - n..].iter().cloned().zip(stack.drain(at..));
                let made = Value::Record(Record::from_pairs(pairs.collect::<Vec<_>>()));
                let nodes = consumed(&made);
                *steps += (nodes >> 4) as i64;
                stack.push(if nodes <= limits::VALUE_NODES { made } else { Value::Null });
            }
            Instr::MakeList(n) => {
                let n = (*n as usize).min(stack.len() - bottom);
                let at = stack.len() - n;
                let made = Value::list(stack.drain(at..).collect());
                let nodes = consumed(&made);
                *steps += (nodes >> 4) as i64;
                stack.push(if nodes <= limits::VALUE_NODES { made } else { Value::Null });
            }
        }
        pc += 1;
    }
    Exit::Return(if stack.len() > bottom { stack[stack.len() - 1].clone() } else { Value::Null })
}

struct Walk<'a> {
    op: EachOp,
    items: Vec<Value>,
    next: usize,
    body: &'a Expr,
    frame: usize,
    x: usize,
    view: Locals<'a>,
    out: Vec<Value>,
    acc: Value,
    best: Value,
    hits: i64,
    keyed: Vec<(Value, usize)>,
    grouped: Vec<(Rc<str>, Vec<Value>)>,
}

impl<'a> Walk<'a> {
    fn new(
        op: EachOp,
        source: &Value,
        initial: Value,
        body: &'a Expr,
        base: usize,
        locals: Locals,
        stack: &mut Vec<Value>,
    ) -> Walk<'a> {
        let items: Vec<Value> = match source {
            Value::List(values) => values.as_ref().clone(),
            Value::Record(r) => r.iter().map(|(k, v)| entry(k, v)).collect(),
            _ => Vec::new(),
        };
        let frame = stack.len();
        let kept = base.min(locals.count());
        for j in 0..kept {
            let v = locals.at(j, stack).unwrap_or_default();
            stack.push(v);
        }
        append_nulls(stack, base as isize - kept as isize);
        let reduce = op == EachOp::Reduce;
        let x = frame + base + usize::from(reduce);
        if reduce {
            stack.push(initial);
        }
        stack.push(Value::Null);
        stack.push(Value::Null);
        Walk {
            op,
            items,
            next: 0,
            body,
            frame,
            x,
            view: Locals::Frame { base: frame, size: stack.len() - frame },
            out: Vec::new(),
            acc: if op == EachOp::Sum { Value::Int(0) } else { Value::Null },
            best: Value::Null,
            hits: 0,
            keyed: Vec::new(),
            grouped: Vec::new(),
        }
    }

    fn advance(&mut self, stack: &mut [Value]) {
        stack[self.x] = self.items[self.next].clone();
        stack[self.x + 1] = Value::Int(self.next as i64);
        self.next += 1;
    }

    fn take(&mut self, r: Value, steps: &mut i64, stack: &mut [Value]) -> Option<Option<Value>> {
        let i = self.next - 1;
        let item = &self.items[i];
        match self.op {
            EachOp::Map => self.out.push(r),
            EachOp::Filter => {
                if r.is_truthy() {
                    self.out.push(item.clone());
                }
            }
            EachOp::Sum => self.acc = binary(BinaryOp::Add, &self.acc, &r),
            EachOp::SortBy => self.keyed.push((r, i)),
            EachOp::Any => {
                if r.is_truthy() {
                    return Some(Some(Value::Bool(true)));
                }
            }
            EachOp::All => {
                if !r.is_truthy() {
                    return Some(Some(Value::Bool(false)));
                }
            }
            EachOp::Count => {
                if r.is_truthy() {
                    self.hits += 1;
                }
            }
            EachOp::Find => {
                if r.is_truthy() {
                    return Some(Some(item.clone()));
                }
            }
            EachOp::FindIndex => {
                if r.is_truthy() {
                    return Some(Some(Value::Int(i as i64)));
                }
            }
            EachOp::MinBy | EachOp::MaxBy => {
                let better = self.best == Value::Null
                    || compare(&r, &self.best).is_some_and(|c| if self.op == EachOp::MinBy { c < 0 } else { c > 0 });
                if better {
                    self.best = r;
                    self.acc = item.clone();
                }
            }
            EachOp::Reduce => stack[self.x - 1] = r,
            EachOp::GroupBy => {
                *steps += cost(item);
                if *steps > STEP_LIMIT || matches!(r, Value::List(_) | Value::Record(_) | Value::Null) {
                    return None;
                }
                let key: Rc<str> = r.text().into();
                match self.grouped.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, members)) => members.push(item.clone()),
                    None => self.grouped.push((key, vec![item.clone()])),
                }
            }
        }
        Some(if self.next < self.items.len() { None } else { Some(self.finish(stack)) })
    }

    fn finish(&mut self, stack: &[Value]) -> Value {
        match self.op {
            EachOp::Map | EachOp::Filter => Value::list(std::mem::take(&mut self.out)),
            EachOp::Sum | EachOp::MinBy | EachOp::MaxBy => std::mem::take(&mut self.acc),
            EachOp::SortBy => {
                let mut keyed = std::mem::take(&mut self.keyed);
                keyed.sort_by(|a, b| sort_order(&a.0, &b.0).then(a.1.cmp(&b.1)));
                Value::list(keyed.into_iter().map(|(_, i)| self.items[i].clone()).collect())
            }
            EachOp::Any => Value::Bool(false),
            EachOp::All => Value::Bool(true),
            EachOp::Count => Value::Int(self.hits),
            EachOp::Find => Value::Null,
            EachOp::FindIndex => Value::Int(-1),
            EachOp::Reduce => stack.get(self.x - 1).cloned().unwrap_or_default(),
            EachOp::GroupBy => admitted(Value::Record(Record::from_pairs(
                std::mem::take(&mut self.grouped).into_iter().map(|(k, members)| (k, Value::list(members))),
            ))),
        }
    }
}

pub(crate) fn entry(key: &Rc<str>, value: &Value) -> Value {
    Value::Record(Record::new(
        Shape::of(vec![Rc::from("key"), Rc::from("value")]),
        vec![Value::String(key.clone()), value.clone()],
    ))
}

pub fn to_int(d: f64) -> Value {
    if !d.is_finite() || d.abs() >= 9.2e18 { Value::Double(d) } else { Value::Int(d as i64) }
}

pub fn string(s: String) -> Value {
    if s.len() <= STRING_LIMIT { Value::string(&s) } else { Value::Null }
}

pub fn admitted(v: Value) -> Value {
    if consumed(&v) <= limits::VALUE_NODES { v } else { Value::Null }
}

pub fn consumed(value: &Value) -> usize {
    let mut budget = limits::VALUE_NODES as isize;
    if fits(value, &mut budget, limits::VALUE_DEPTH) {
        limits::VALUE_NODES - budget as usize
    } else {
        limits::VALUE_NODES + 1
    }
}

fn is_collection(v: &Value) -> bool {
    matches!(v, Value::List(_) | Value::Record(_))
}

fn fits(value: &Value, budget: &mut isize, depth: usize) -> bool {
    *budget -= 1;
    if *budget < 0 {
        return false;
    }
    let items: &[Value] = match value {
        Value::List(items) => items,
        Value::Record(r) => r.values(),
        _ => return true,
    };
    if items.is_empty() {
        return true;
    }
    if depth == 0 {
        return false;
    }
    *budget -= items.len() as isize;
    if *budget < 0 {
        return false;
    }
    for item in items {
        if is_collection(item) {
            *budget += 1;
            if !fits(item, budget, depth - 1) {
                return false;
            }
        }
    }
    true
}

pub fn field(base: &Value, name: &str) -> Value {
    match base {
        Value::Record(r) => r.get(name).cloned().unwrap_or_default(),
        Value::List(l) => match name {
            "count" => Value::Int(l.len() as i64),
            "first" => l.first().cloned().unwrap_or_default(),
            "last" => l.last().cloned().unwrap_or_default(),
            "isEmpty" => Value::Bool(l.is_empty()),
            _ => Value::Null,
        },
        Value::LongList(l) => match name {
            "count" => Value::Int(l.len.min(i64::MAX as u64) as i64),
            "isEmpty" => Value::Bool(l.len == 0),
            _ => Value::Null,
        },
        Value::String(s) => match name {
            "count" => {
                if s.len() > STRING_LIMIT {
                    Value::Null
                } else {
                    Value::Int(text::count(s) as i64)
                }
            }
            "isEmpty" => Value::Bool(s.is_empty()),
            "upper" => string(builtins::upper(s)),
            "lower" => string(builtins::lower(s)),
            _ => Value::Null,
        },
        _ => Value::Null,
    }
}

pub fn subscript(base: &Value, i: &Value) -> Value {
    match base {
        Value::List(l) => match i.as_int() {
            Some(i) if i >= 0 && (i as usize) < l.len() => l[i as usize].clone(),
            _ => Value::Null,
        },
        Value::Record(r) => r.get(&i.text()).cloned().unwrap_or_default(),
        Value::String(s) => match i.as_int() {
            Some(i) if i >= 0 => match text::clusters(s).get(i as usize) {
                Some(&(start, end)) => Value::string(&s[start as usize..end as usize]),
                None => Value::Null,
            },
            _ => Value::Null,
        },
        _ => Value::Null,
    }
}

fn numeric(a: &Value, b: &Value, i: fn(i64, i64) -> Option<i64>, d: fn(f64, f64) -> f64) -> Value {
    if let (Value::Int(x), Value::Int(y)) = (a, b) {
        return match i(*x, *y) {
            Some(r) => Value::Int(r),
            None => Value::Double(d(*x as f64, *y as f64)),
        };
    }
    match (a.as_double(), b.as_double()) {
        (Some(x), Some(y)) => Value::Double(d(x, y)),
        _ => Value::Null,
    }
}

pub fn int_exactly(d: f64) -> Option<i64> {
    if d.fract() == 0.0 && (-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&d) {
        Some(d as i64)
    } else {
        None
    }
}

fn ordering<T: PartialOrd>(x: T, y: T) -> i32 {
    if x < y {
        -1
    } else if x > y {
        1
    } else {
        0
    }
}

pub fn compare(a: &Value, b: &Value) -> Option<i32> {
    match (a, b) {
        (Value::String(x), Value::String(y)) => Some(ordering(x, y)),
        (Value::Int(x), Value::Int(y)) => Some(ordering(x, y)),
        (Value::Int(x), Value::Double(y)) => Some(integer_double_order(*x, *y)),
        (Value::Double(x), Value::Int(y)) => Some(-integer_double_order(*y, *x)),
        _ => match (a.as_double(), b.as_double()) {
            (Some(x), Some(y)) => Some(ordering(x, y)),
            _ => None,
        },
    }
}

pub fn sort_order(a: &Value, b: &Value) -> std::cmp::Ordering {
    fn class(v: &Value) -> u8 {
        match v {
            Value::String(_) => 1,
            Value::Int(_) | Value::Bool(_) => 0,
            Value::Double(d) if !d.is_nan() => 0,
            _ => 2,
        }
    }
    let (x, y) = (class(a), class(b));
    if x != y || x == 2 {
        return x.cmp(&y);
    }
    compare(a, b).unwrap_or(0).cmp(&0)
}

fn integer_double_order(integer: i64, number: f64) -> i32 {
    let rounded = integer as f64;
    if rounded < number {
        return -1;
    }
    if rounded > number {
        return 1;
    }
    if rounded == number {
        return match int_exactly(number) {
            Some(exact) => ordering(integer, exact),
            None => -1,
        };
    }
    0
}

pub fn equal(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (Value::Int(integer), Value::Double(number)) | (Value::Double(number), Value::Int(integer)) => {
            int_exactly(*number) == Some(*integer)
        }
        (Value::List(x), Value::List(y)) => x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| equal(p, q)),
        (Value::Record(x), Value::Record(y)) => {
            x.same_keys(y) && x.values().iter().zip(y.values()).all(|(p, q)| equal(p, q))
        }
        _ => false,
    }
}

pub fn binary(op: BinaryOp, a: &Value, b: &Value) -> Value {
    let quick = match (a, b) {
        (Value::Int(x), Value::Int(y)) => integers(op, *x, *y),
        (Value::Double(x), Value::Double(y)) => doubles(op, *x, *y),
        (Value::Int(x), Value::Double(y)) => mixed_comparison(op, *x, *y, true).or_else(|| doubles(op, *x as f64, *y)),
        (Value::Double(x), Value::Int(y)) => mixed_comparison(op, *y, *x, false).or_else(|| doubles(op, *x, *y as f64)),
        _ => None,
    };
    quick.unwrap_or_else(|| mixed(op, a, b))
}

fn mixed_comparison(op: BinaryOp, integer: i64, number: f64, integer_first: bool) -> Option<Value> {
    use BinaryOp::*;
    let order = || integer_double_order(integer, number);
    Some(Value::Bool(match (op, integer_first) {
        (Eq, _) => int_exactly(number) == Some(integer),
        (Ne, _) => int_exactly(number) != Some(integer),
        (Lt, true) | (Gt, false) => order() < 0,
        (Le, true) | (Ge, false) => order() <= 0,
        (Gt, true) | (Lt, false) => order() > 0,
        (Ge, true) | (Le, false) => order() >= 0,
        _ => return None,
    }))
}

fn doubles(op: BinaryOp, x: f64, y: f64) -> Option<Value> {
    use BinaryOp::*;
    Some(match op {
        Add => Value::Double(x + y),
        Sub => Value::Double(x - y),
        Mul => Value::Double(x * y),
        Div => {
            if y != 0.0 {
                Value::Double(x / y)
            } else {
                Value::Null
            }
        }
        Lt => Value::Bool(x < y),
        Le => Value::Bool(x.partial_cmp(&y) != Some(std::cmp::Ordering::Greater)),
        Gt => Value::Bool(x > y),
        Ge => Value::Bool(x.partial_cmp(&y) != Some(std::cmp::Ordering::Less)),
        Eq => Value::Bool(x == y),
        Ne => Value::Bool(x != y),
        _ => return None,
    })
}

fn integers(op: BinaryOp, x: i64, y: i64) -> Option<Value> {
    use BinaryOp::*;
    Some(match op {
        Add => Value::Int(x.checked_add(y)?),
        Sub => Value::Int(x.checked_sub(y)?),
        Mul => Value::Int(x.checked_mul(y)?),
        Mod => {
            if y == 0 || (x == i64::MIN && y == -1) {
                Value::Null
            } else {
                Value::Int(x % y)
            }
        }
        Eq => Value::Bool(x == y),
        Ne => Value::Bool(x != y),
        Lt => Value::Bool(x < y),
        Le => Value::Bool(x <= y),
        Gt => Value::Bool(x > y),
        Ge => Value::Bool(x >= y),
        And => Value::Int(if x != 0 { y } else { x }),
        Or => Value::Int(if x != 0 { x } else { y }),
        Coalesce => Value::Int(x),
        Div => return None,
    })
}

fn mixed(op: BinaryOp, a: &Value, b: &Value) -> Value {
    use BinaryOp::*;
    match op {
        Add => {
            if let Value::String(x) = a {
                return joined(x, &b.text());
            }
            if let Value::String(y) = b {
                return joined(&a.text(), y);
            }
            if let (Value::List(x), Value::List(y)) = (a, b)
                && x.len() + y.len() <= COLLECTION_LIMIT
            {
                let mut all = x.as_ref().clone();
                all.extend(y.iter().cloned());
                return admitted(Value::list(all));
            }
            numeric(a, b, i64::checked_add, |x, y| x + y)
        }
        Sub => numeric(a, b, i64::checked_sub, |x, y| x - y),
        Mul => numeric(a, b, i64::checked_mul, |x, y| x * y),
        Div => {
            if let (Value::Int(x), Value::Int(y)) = (a, b) {
                if *y == 0 {
                    return Value::Null;
                }
                if !(*x == i64::MIN && *y == -1) && x % y == 0 {
                    return Value::Int(x / y);
                }
            }
            match (a.as_double(), b.as_double()) {
                (Some(x), Some(y)) if y != 0.0 => Value::Double(x / y),
                _ => Value::Null,
            }
        }
        Mod => {
            if let (Value::Int(x), Value::Int(y)) = (a, b) {
                if *y == 0 || (*x == i64::MIN && *y == -1) {
                    return Value::Null;
                }
                return Value::Int(x % y);
            }
            match (a.as_double(), b.as_double()) {
                (Some(x), Some(y)) if y != 0.0 => Value::Double(x % y),
                _ => Value::Null,
            }
        }
        Eq => Value::Bool(equal(a, b)),
        Ne => Value::Bool(!equal(a, b)),
        Lt => Value::Bool(compare(a, b).unwrap_or(0) < 0),
        Le => Value::Bool(compare(a, b).is_some_and(|c| c <= 0)),
        Gt => Value::Bool(compare(a, b).unwrap_or(0) > 0),
        Ge => Value::Bool(compare(a, b).is_some_and(|c| c >= 0)),
        And => {
            if a.is_truthy() {
                b.clone()
            } else {
                a.clone()
            }
        }
        Or => {
            if a.is_truthy() {
                a.clone()
            } else {
                b.clone()
            }
        }
        Coalesce => {
            if a.is_null() {
                b.clone()
            } else {
                a.clone()
            }
        }
    }
}

pub fn joined(a: &str, b: &str) -> Value {
    if a.len() + b.len() > STRING_LIMIT {
        Value::Null
    } else {
        let mut s = String::with_capacity(a.len() + b.len());
        s.push_str(a);
        s.push_str(b);
        Value::string(&s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Builtin, Instr};

    fn run_code(code: Vec<Instr>) -> (Value, i64) {
        let mut work = 0;
        let value = eval(&Expr::new(code), &[], &[], &mut work);
        (value, work)
    }

    #[test]
    fn a_binary_op_on_two_operands_costs_one_step() {
        let (value, work) =
            run_code(vec![Instr::Push(Value::Int(2)), Instr::Push(Value::Int(3)), Instr::Binary(BinaryOp::Add)]);
        assert_eq!(value, Value::Int(5));
        assert_eq!(work, 1);
    }

    #[test]
    fn values_of_every_kind_sort_in_a_total_order() {
        let values = [
            Value::String("10".into()),
            Value::String("9".into()),
            Value::String("a".into()),
            Value::Double(9.5),
            Value::Double(f64::NAN),
            Value::Int(9),
            Value::Int(10),
            Value::Bool(true),
            Value::Null,
        ];
        for a in &values {
            for b in &values {
                assert_eq!(sort_order(a, b), sort_order(b, a).reverse());
                for c in &values {
                    if sort_order(a, b).is_le() && sort_order(b, c).is_le() {
                        assert!(sort_order(a, c).is_le(), "{a:?} {b:?} {c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn strings_join() {
        let (value, _) = run_code(vec![
            Instr::Push(Value::String("a".into())),
            Instr::Push(Value::String("b".into())),
            Instr::Binary(BinaryOp::Add),
        ]);
        assert_eq!(value, Value::String("ab".into()));
    }

    #[test]
    fn lists_and_records_are_equal_when_their_numbers_are() {
        let list = |items: Vec<Value>| Value::list(items);
        assert!(equal(&list(vec![Value::Int(2)]), &list(vec![Value::Double(2.0)])));
        assert!(!equal(&list(vec![Value::Int(2)]), &list(vec![Value::Double(2.5)])));
        assert!(!equal(&list(vec![Value::Int(2)]), &list(vec![Value::Int(2), Value::Int(2)])));
        assert!(!equal(&list(vec![Value::Double(f64::NAN)]), &list(vec![Value::Double(f64::NAN)])));
    }

    #[test]
    fn nan_is_at_most_anything() {
        assert_eq!(binary(BinaryOp::Le, &Value::Double(f64::NAN), &Value::Double(1.0)), Value::Bool(true));
        assert_eq!(binary(BinaryOp::Lt, &Value::Double(f64::NAN), &Value::Double(1.0)), Value::Bool(false));
    }

    #[test]
    fn builtins_run() {
        let (value, _) = run_code(vec![
            Instr::Push(Value::Int(1)),
            Instr::Push(Value::Int(2)),
            Instr::MakeList(2),
            Instr::Call(Builtin::Count, 1),
        ]);
        assert_eq!(value, Value::Int(2));
    }

    #[test]
    fn members_map_case_per_character() {
        assert_eq!(field(&Value::string("ΟΔΟΣ ΣΑΣ"), "lower"), Value::string("οδοσ σασ"));
        assert_eq!(field(&Value::string("straße ﬁ"), "upper"), Value::string("STRASSE FI"));
    }
}
