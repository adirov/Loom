use std::time::{Duration, Instant};

use crate::builtins;
use crate::document::{Document, Instruction};
use crate::model::{ExprId, SlotId, Trust, Value};
use crate::operations::binary;
use crate::values::{Arena, Error, Result, Values};

pub(crate) const IMAGE_SIZE: u8 = 107;
pub(crate) const RELATIVE_DATE: u8 = 58;
const CALL_DEPTH: usize = 32;
const TAIL_DEPTH: usize = 96;
const DEPTH_UNIT: usize = 128;

pub(crate) struct Budget {
    deadline: Option<Instant>,
    work: usize,
    enforced: bool,
    action_floor: Option<usize>,
    expression: usize,
}

impl Budget {
    pub(crate) fn frame() -> Self {
        Self {
            deadline: Some(Instant::now() + Duration::from_secs(2)),
            work: 4_000_000,
            enforced: true,
            action_floor: None,
            expression: 0,
        }
    }

    pub(crate) fn for_trust(trust: Trust) -> Self {
        if trust == Trust::App {
            Self {
                deadline: None,
                work: usize::MAX,
                enforced: false,
                action_floor: None,
                expression: 0,
            }
        } else {
            Self::frame()
        }
    }

    pub(crate) fn left(&self) -> usize {
        self.work
    }

    pub(crate) fn in_action(&self) -> bool {
        self.action_floor.is_some()
    }

    pub(crate) fn begin_action(&mut self) {
        self.action_floor = self.enforced.then(|| self.work.saturating_sub(1_000_000));
    }

    pub(crate) fn end_action(&mut self) {
        self.action_floor = None;
    }

    pub(crate) fn check_time(&self) -> Result<()> {
        if self.deadline.is_some_and(|deadline| Instant::now() > deadline) {
            return Err(Error::Limit("evaluation time"));
        }
        Ok(())
    }

    pub(crate) fn charge(&mut self, n: usize) -> Result<()> {
        if !self.enforced {
            self.work = self.work.saturating_sub(n);
            return Ok(());
        }
        self.work = self.work.checked_sub(n).ok_or(Error::Limit("frame work"))?;
        if self.action_floor.is_some_and(|floor| self.work < floor) {
            return Err(Error::Limit("action work"));
        }
        if self.work % 256 < n {
            self.check_time()?;
        }
        Ok(())
    }

    fn instruction(&mut self, n: usize) -> Result<()> {
        self.expression = self
            .expression
            .checked_sub(n)
            .ok_or(Error::Limit("instruction limit"))?;
        self.charge(n)
    }
}

pub(crate) struct Machine<'a, 'input> {
    pub document: &'a Document<'input>,
    pub arena: &'a mut Arena,
    pub trust: Trust,
    pub hosts: &'a crate::host::Hosts<'input>,
    pub slots: &'a [Value],
    pub budget: &'a mut Budget,
    pub reads: &'a mut Vec<SlotId>,
    pub stack: &'a mut Vec<Value>,
}

impl Machine<'_, '_> {
    fn values(&self) -> Values<'_> {
        Values {
            constants: &self.document.constants,
            arena: self.arena,
        }
    }

    pub(crate) fn eval(&mut self, expr: ExprId, locals: &[Value]) -> Result<Value> {
        self.budget.expression = if self.trust == Trust::App {
            4_000_000
        } else {
            100_000
        };
        self.stack.clear();
        let result = self.run(expr, locals, 0);
        self.stack.clear();
        result
    }

    fn pop(&mut self, base: usize) -> Value {
        if self.stack.len() <= base {
            Value::Null
        } else {
            self.stack.pop().unwrap_or(Value::Null)
        }
    }

    fn environment_calls(
        &mut self,
        code: &[Instruction],
        pc: &mut usize,
        base: usize,
        locals: &[Value],
        op: u8,
        start: usize,
    ) -> Result<()> {
        use crate::builtins::batch::{Request, evaluate};
        use Instruction::*;
        let mut env = self
            .hosts
            .environment
            .as_deref()
            .ok_or(Error::InvalidReference)?;
        let mut calls = vec![(op, start..self.stack.len())];
        while calls.len() < 256 {
            let mut end = *pc;
            while matches!(code.get(end), Some(Push(_) | Slot(_) | Local(_))) {
                end += 1;
            }
            let Some(&Call(next, arity)) = code.get(end) else {
                break;
            };
            let argc = end - *pc;
            if argc != arity as usize
                || !env.handles(next)
                || start - base + calls.len() + argc > 256
            {
                break;
            }
            self.budget.instruction(1 + argc)?;
            let offset = self.stack.len();
            for arg in &code[*pc..end] {
                self.stack.push(match *arg {
                    Push(value) => value,
                    Slot(slot) => {
                        self.reads.push(slot);
                        *self
                            .slots
                            .get(slot.0 as usize)
                            .ok_or(Error::InvalidReference)?
                    }
                    Local(i) => locals.get(i as usize).copied().unwrap_or(Value::Null),
                    _ => return Err(Error::InvalidReference),
                });
            }
            self.budget
                .instruction(builtins::cost(self.values(), next, &self.stack[offset..])?)?;
            calls.push((next, offset..self.stack.len()));
            *pc = end + 1;
        }
        let requests: Vec<_> = calls
            .into_iter()
            .map(|(opcode, range)| Request {
                opcode,
                arguments: &self.stack[range],
            })
            .collect();
        let mut output = Vec::new();
        evaluate(
            &self.document.constants,
            self.arena,
            &requests,
            &mut env,
            &mut output,
        )?;
        self.stack.truncate(start);
        self.stack.extend(output);
        Ok(())
    }

    fn text_builtin(&mut self, opcode: u8, arguments: &[Value]) -> Result<Value> {
        let constants = &self.document.constants;
        if let Some(mut env) = self
            .hosts
            .environment
            .as_deref()
            .filter(|e| e.handles(opcode))
        {
            let mut out = Vec::new();
            builtins::batch::evaluate(
                constants,
                self.arena,
                &[builtins::batch::Request { opcode, arguments }],
                &mut env,
                &mut out,
            )?;
            return out.pop().ok_or(Error::InvalidReference);
        }
        if let [Value::String(id)] = arguments {
            if let Some((input, op, result)) = self.arena.string_field
                && input == *id
                && op == opcode
            {
                return Ok(result);
            }
            let result = crate::builtin_table::call(constants, self.arena, opcode, arguments)?;
            self.arena.string_field = Some((*id, opcode, result));
            return Ok(result);
        }
        crate::builtin_table::call(constants, self.arena, opcode, arguments)
    }

    fn text_index(
        &mut self,
        source: Value,
        id: crate::model::StringId,
        index: Value,
    ) -> Result<Value> {
        let bytes = self.values().string(id)?.len();
        self.budget.instruction(bytes >> 5)?;
        let Some(i) = self
            .values()
            .integer(index)
            .filter(|&i| i >= 0 && i < bytes as i64)
        else {
            return Ok(Value::Null);
        };
        let part = self.text_builtin(31, &[source, Value::Int(i), Value::Int(i + 1)])?;
        Ok(match part {
            Value::String(k) if !self.values().string(k)?.is_empty() => part,
            _ => Value::Null,
        })
    }

    fn literal(&mut self, value: Value) -> Result<Value> {
        let nodes = self.values().consumed(value)?;
        self.budget.instruction(nodes >> 4)?;
        Ok(if nodes > crate::values::VALUE_NODES {
            Value::Null
        } else {
            value
        })
    }

    fn value_cost(&self, value: Value, full: bool) -> Result<usize> {
        let n = match value {
            Value::List(items) => items.count as usize,
            Value::Record(id) => self.values().record(id)?.0.len(),
            Value::String(id) => return Ok(self.values().string(id)?.len() >> 5),
            Value::Spans(id) => {
                let v = self.values();
                let spans = v.spans(id)?;
                if spans.plain {
                    usize::from(!v.string(spans.text)?.is_empty())
                } else {
                    spans.runs.len()
                }
            }
            _ => 0,
        };
        Ok(if full { n } else { n >> 4 })
    }

    fn run(&mut self, expr: ExprId, outer: &[Value], depth: usize) -> Result<Value> {
        self.run_from(expr, outer, depth, 0, usize::MAX, 0)
    }

    pub(crate) fn eval_prefix(
        &mut self,
        expr: ExprId,
        locals: &[Value],
        stop: usize,
    ) -> Result<()> {
        self.budget.expression = if self.trust == Trust::App {
            4_000_000
        } else {
            100_000
        };
        self.stack.clear();
        let result = self.run_from(expr, locals, 0, 0, stop, 0);
        result.map(|_| ())
    }

    pub(crate) fn eval_resume(
        &mut self,
        expr: ExprId,
        locals: &[Value],
        start: usize,
        held: &[Value],
    ) -> Result<Value> {
        self.budget.expression = if self.trust == Trust::App {
            4_000_000
        } else {
            100_000
        };
        self.stack.clear();
        self.stack.extend_from_slice(held);
        let result = self.run_from(expr, locals, 0, start, usize::MAX, held.len());
        self.stack.clear();
        result
    }

    fn run_from(
        &mut self,
        expr: ExprId,
        outer: &[Value],
        mut depth: usize,
        start: usize,
        stop: usize,
        held: usize,
    ) -> Result<Value> {
        use Instruction::*;
        let doc = self.document;
        let program = &doc.program;
        let range = program
            .expressions
            .get(expr.0 as usize)
            .ok_or(Error::InvalidReference)?;
        let mut code = range
            .slice(&program.instructions)
            .ok_or(Error::InvalidReference)?;
        let base = self.stack.len() - held;
        let mut locals = std::borrow::Cow::Borrowed(outer);
        let mut frame = false;
        let mut returns = 0usize;
        let mut pc = start;
        while let Some(instr) = code.get(pc) {
            if pc >= stop {
                return Ok(Value::Null);
            }
            self.budget.instruction(1)?;
            if self.stack.len() - base > 256 {
                return Err(Error::Limit("stack limit"));
            }
            pc += 1;
            let out = match *instr {
                Push(v) => v,
                Slot(id) => {
                    self.reads.push(id);
                    *self
                        .slots
                        .get(id.0 as usize)
                        .ok_or(Error::InvalidReference)?
                }
                Local(id) => locals.get(id as usize).copied().unwrap_or(Value::Null),
                Field(id) => {
                    let v = self.pop(base);
                    match v {
                        Value::Record(rec_id) => {
                            self.arena.lookup_record_field(&doc.constants, rec_id, id)?
                        }
                        Value::String(_) => {
                            self.budget.instruction(self.value_cost(v, false)?)?;
                            let field = doc.constants.string(id).ok_or(Error::InvalidReference)?;
                            match field {
                                "upper" => self.text_builtin(2, &[v])?,
                                "lower" => self.text_builtin(3, &[v])?,
                                "count" => self.text_builtin(0, &[v])?,
                                _ => self.values().lookup(v, field)?,
                            }
                        }
                        _ => {
                            let field = doc.constants.string(id).ok_or(Error::InvalidReference)?;
                            self.values().lookup(v, field)?
                        }
                    }
                }
                Index => {
                    let index = self.pop(base);
                    let source = self.pop(base);
                    let v = self.values();
                    match source {
                        Value::List(range) => {
                            let items = v.list(range)?;
                            v.integer(index)
                                .and_then(|i| usize::try_from(i).ok())
                                .and_then(|i| items.get(i))
                                .copied()
                                .unwrap_or(Value::Null)
                        }
                        Value::Record(_) => v.lookup(source, &v.text(index)?)?,
                        Value::String(id) => self.text_index(source, id, index)?,
                        _ => Value::Null,
                    }
                }
                Unary(op) => {
                    let v = self.pop(base);
                    match (op, v) {
                        (0, _) => Value::Bool(!self.values().truth(v)?),
                        _ => loom_numbers::negated(self.values().number(v)).into(),
                    }
                }
                Binary(op) => {
                    let b = self.pop(base);
                    let a = self.pop(base);
                    if (5..=10).contains(&op)
                        || (op == 0
                            && !matches!(a, Value::String(_))
                            && !matches!(b, Value::String(_)))
                    {
                        self.budget
                            .instruction(self.value_cost(a, false)? + self.value_cost(b, false)?)?;
                    }
                    binary(&doc.constants, self.arena, op, a, b)?
                }
                Jump(target) => {
                    pc = target as usize;
                    continue;
                }
                JumpIfFalse(target) => {
                    let v = self.pop(base);
                    if !self.values().truth(v)? {
                        pc = target as usize;
                    }
                    continue;
                }
                ShortCircuit(op, target) => {
                    let v = self.pop(base);
                    if !self.values().decides(op, v)? {
                        continue;
                    }
                    pc = target as usize;
                    v
                }
                Call(op, n) => {
                    let start = base.max(self.stack.len().saturating_sub(n as usize));
                    let args = &self.stack[start..];
                    self.budget
                        .instruction(builtins::cost(self.values(), op, args)?)?;
                    if self
                        .hosts
                        .environment
                        .as_ref()
                        .is_some_and(|env| env.handles(op))
                    {
                        self.environment_calls(code, &mut pc, base, &locals, op, start)?;
                        continue;
                    }
                    let value = match self.hosts.environment.as_deref() {
                        Some(env) if op == IMAGE_SIZE => env.image_size(&doc.constants, self.arena, args)?,
                        None if op == IMAGE_SIZE => Value::Null,
                        _ => crate::builtin_table::call(&doc.constants, self.arena, op, args)?,
                    };
                    self.stack.truncate(start);
                    value
                }
                Concat(n) | List(n) => {
                    let start = base.max(self.stack.len().saturating_sub(n as usize));
                    let args = &self.stack[start..];
                    let value = if matches!(instr, List(_)) {
                        let list = self.arena.list(args)?;
                        self.literal(list)?
                    } else if let Some(text) = builtins::join(self.values(), args, "")? {
                        self.budget.instruction(text.len() >> 5)?;
                        self.arena.string(text)?
                    } else {
                        Value::Null
                    };
                    self.stack.truncate(start);
                    value
                }
                Record(keys) => {
                    let keys = keys
                        .slice(&program.literal_keys)
                        .ok_or(Error::InvalidReference)?;
                    let start = base.max(self.stack.len().saturating_sub(keys.len()));
                    let args = &self.stack[start..];
                    let value = self.arena.record(
                        &doc.constants,
                        &keys[keys.len() - args.len()..],
                        args,
                    )?;
                    self.stack.truncate(start);
                    self.literal(value)?
                }
                Host(f, n) => {
                    let start = base.max(self.stack.len().saturating_sub(n as usize));
                    let reply =
                        self.hosts
                            .pure(doc, self.arena, f, &self.stack[start..], self.trust)?;
                    self.stack.truncate(start);
                    reply
                }
                Apply(f, n) => {
                    let start = base.max(self.stack.len().saturating_sub(n as usize));
                    let tail = pc == code.len();
                    if (tail && depth / DEPTH_UNIT >= TAIL_DEPTH)
                        || (!tail && depth % DEPTH_UNIT >= CALL_DEPTH)
                    {
                        self.stack.truncate(start);
                        Value::Null
                    } else if tail {
                        code = program
                            .expressions
                            .get(f.0 as usize)
                            .and_then(|r| r.slice(&program.instructions))
                            .ok_or(Error::InvalidReference)?;
                        let args = match &mut locals {
                            std::borrow::Cow::Borrowed(_) => {
                                locals = std::borrow::Cow::Owned(Vec::with_capacity(
                                    self.stack.len() - start,
                                ));
                                locals.to_mut()
                            }
                            std::borrow::Cow::Owned(v) => v,
                        };
                        args.clear();
                        args.extend_from_slice(&self.stack[start..]);
                        self.stack.truncate(base);
                        frame = true;
                        pc = 0;
                        if let Some(Frame(size)) = code.first() {
                            args.resize(args.len().max(*size as usize), Value::Null);
                            pc = 1;
                        }
                        returns += 1;
                        depth += DEPTH_UNIT;
                        continue;
                    } else {
                        let args = self.stack[start..].to_vec();
                        self.stack.truncate(start);
                        let value = self.run(f, &args, depth + 1)?;
                        self.budget.instruction(1 + self.value_cost(value, true)?)?;
                        value
                    }
                }
                Each(op, f, offset) => {
                    let initial = if op == 11 {
                        self.pop(base)
                    } else {
                        Value::Null
                    };
                    let source = self.pop(base);
                    if depth % DEPTH_UNIT >= CALL_DEPTH {
                        self.stack.push(Value::Null);
                        continue;
                    }
                    let mut scope = locals.to_vec();
                    scope.resize(offset as usize, Value::Null);
                    self.each(op, f, source, initial, scope, depth + 1)?
                }
                Frame(size) => {
                    frame = true;
                    let n = locals.len().max(size as usize);
                    locals.to_mut().resize(n, Value::Null);
                    continue;
                }
                Store(index) => {
                    let v = self.pop(base);
                    if frame && let Some(slot) = locals.to_mut().get_mut(index as usize) {
                        *slot = v;
                    }
                    continue;
                }
            };
            self.stack.push(out);
        }
        let v = self.pop(base);
        self.stack.truncate(base);
        if returns > 0 {
            self.budget
                .instruction(returns * (1 + self.value_cost(v, true)?))?;
        }
        Ok(v)
    }

    fn each(
        &mut self,
        op: u8,
        f: ExprId,
        source: Value,
        initial: Value,
        mut scope: Vec<Value>,
        depth: usize,
    ) -> Result<Value> {
        use Value::*;
        let source = if matches!(source, Record(_)) {
            builtins::call(&self.document.constants, self.arena, 111, &[source])?
        } else {
            source
        };
        let count = match source {
            List(range) => self.values().list(range)?.len(),
            _ => 0,
        };
        let mut acc = if op == 2 { Int(0) } else { initial };
        let mut hits = 0;
        let mut out = Vec::new();
        let mut best = None;
        let base = scope.len();
        for i in 0..count {
            self.budget.instruction(1)?;
            let List(range) = source else {
                return Err(Error::InvalidReference);
            };
            let item = self.values().list(range)?[i];
            scope.truncate(base);
            if op == 11 {
                scope.push(acc);
            }
            scope.extend_from_slice(&[item, Int(i as i64)]);
            let result = self.run(f, &scope, depth)?;
            let v = self.values();
            match op {
                0 | 3 => out.push(result),
                12 => {
                    if matches!(result, Null | List(_) | Record(_)) {
                        return Ok(Null);
                    }
                    out.push(result);
                }
                1 => {
                    if v.truth(result)? {
                        out.push(item);
                    }
                }
                2 => acc = binary(&self.document.constants, self.arena, 0, acc, result)?,
                4 => {
                    if v.truth(result)? {
                        return Ok(Bool(true));
                    }
                }
                5 => {
                    if !v.truth(result)? {
                        return Ok(Bool(false));
                    }
                }
                6 => hits += i64::from(v.truth(result)?),
                7 => {
                    if v.truth(result)? {
                        return Ok(item);
                    }
                }
                8 => {
                    if v.truth(result)? {
                        return Ok(Int(i as i64));
                    }
                }
                9 | 10 => {
                    let order = if op == 9 {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Greater
                    };
                    if best.is_none() || v.compare(result, best.unwrap_or(Null))? == Some(order) {
                        best = Some(result);
                        acc = item;
                    }
                }
                11 => acc = result,
                _ => return Err(Error::Unsupported("collection operation")),
            }
        }
        Ok(match op {
            0 | 1 => self.arena.list(&out)?,
            2 | 9..=11 => acc,
            3 | 12 => {
                if let Some(forms) = self.arena.forms.clone() {
                    builtins::collection::finish_each_with_forms(
                        &self.document.constants,
                        self.arena,
                        op,
                        source,
                        &out,
                        &forms,
                    )?
                } else {
                    builtins::collection::finish_each(
                        &self.document.constants,
                        self.arena,
                        op,
                        source,
                        &out,
                    )?
                }
            }
            4 => Bool(false),
            5 => Bool(true),
            6 => Int(hits),
            7 => Null,
            8 => Int(-1),
            _ => return Err(Error::Unsupported("collection operation")),
        })
    }
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn an_action_has_its_own_work_limit_inside_a_frame() {
        let mut budget = Budget::frame();
        budget.begin_action();
        budget.charge(1_000_000).unwrap();
        assert_eq!(budget.charge(1), Err(Error::Limit("action work")));
        let mut budget = Budget::frame();
        for _ in 0..4 {
            budget.begin_action();
            budget.charge(1_000_000).unwrap();
            budget.end_action();
        }
        assert_eq!(budget.charge(1), Err(Error::Limit("frame work")));
    }

    #[test]
    fn expired_turns_stop_at_the_next_work_checkpoint() {
        let mut budget = Budget::frame();
        budget.deadline = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(budget.charge(256), Err(Error::Limit("evaluation time")));
        assert_eq!(budget.check_time(), Err(Error::Limit("evaluation time")));
    }

    #[test]
    fn app_trust_budget_has_no_frame_work_or_time_limit() {
        let mut budget = Budget::for_trust(Trust::App);
        budget.charge(10_000_000).unwrap();
        budget.check_time().unwrap();
        budget.expression = 4;
        budget.instruction(4).unwrap();
        assert_eq!(budget.instruction(1), Err(Error::Limit("instruction limit")));
    }
}
