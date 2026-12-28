use std::time::{Duration, Instant};

use crate::builtins;
use crate::document::{Document, Instruction};
use crate::journal::Moment;
use crate::model::{ExprId, SlotId, Trust, Value};
use crate::operations::binary;
use crate::values::{Arena, Error, Result, Values};

pub(crate) const IMAGE_SIZE: u8 = 107;
const CALL_DEPTH: usize = 32;
const TAIL_DEPTH: usize = 96;
const DEPTH_UNIT: usize = 128;

mod calls;
pub(crate) use calls::Calls;
#[cfg(test)]
mod calls_tests;
mod fast;
pub(crate) use fast::{ExprPlan, try_eval};
#[cfg(test)]
mod limit_tests;
mod search;

pub(crate) struct Budget {
    calls: calls::Calls,
    deadline: Option<Instant>,
    work: usize,
    enforced: bool,
    action_floor: Option<usize>,
    expression: usize,
    copies_searched_text: bool,
}

impl Budget {
    pub(crate) fn expression_limit(trust: Trust) -> usize {
        if trust == Trust::App { 4_000_000 } else { 100_000 }
    }

    pub(crate) fn frame() -> Self {
        Self {
            calls: Default::default(),
            deadline: Some(Instant::now() + Duration::from_secs(2)),
            work: 4_000_000,
            enforced: true,
            action_floor: None,
            expression: 0,
            copies_searched_text: false,
        }
    }

    pub(crate) fn for_trust(trust: Trust) -> Self {
        if trust == Trust::App {
            Self {
                calls: Default::default(),
                deadline: None,
                work: usize::MAX,
                enforced: false,
                action_floor: None,
                expression: 0,
                copies_searched_text: false,
            }
        } else {
            Self::frame()
        }
    }

    pub(crate) fn left(&self) -> usize {
        self.work
    }

    pub(crate) fn is_enforced(&self) -> bool {
        self.enforced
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

    pub(crate) fn swap_calls(&mut self, other: &mut Self) {
        std::mem::swap(&mut self.calls, &mut other.calls);
    }

    pub(crate) fn swap_calls_with(&mut self, calls: &mut Calls) {
        std::mem::swap(&mut self.calls, calls);
    }

    pub(crate) fn take_calls(&mut self) -> Calls {
        std::mem::take(&mut self.calls)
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

    #[inline(always)]
    pub(crate) fn charge_fast(&mut self, n: usize) -> Result<()> {
        if !self.enforced {
            self.work = self.work.saturating_sub(n);
            return Ok(());
        }
        if n > 100_000 {
            return Err(Error::Limit("instruction limit"));
        }
        self.charge(n)
    }

    pub(crate) fn instruction(&mut self, n: usize) -> Result<()> {
        let Some(remaining) = self.expression.checked_sub(n) else {
            self.work = self.work.saturating_sub(n);
            return Err(Error::Limit("instruction limit"));
        };
        self.expression = remaining;
        self.charge(n)
    }

    fn slice(&self) -> usize {
        if !self.enforced {
            return self.expression;
        }
        let work = self.work.saturating_sub(self.action_floor.unwrap_or(0));
        let to_tick = self.work.wrapping_sub(1) % 256;
        self.expression.min(work).min(to_tick)
    }

    fn consume(&mut self, n: usize) {
        self.expression -= n;
        self.work = self.work.saturating_sub(n);
    }

    #[cold]
    fn step_slow(&mut self, spent: usize, extra: usize) -> Result<usize> {
        self.consume(spent);
        self.instruction(extra)?;
        Ok(self.slice())
    }
}

#[inline(always)]
fn numbers(op: u8, a: Value, b: Value) -> Option<Value> {
    use loom_numbers::{BinaryOp, Number, binary, doubles, integers};
    let op = *BinaryOp::ALL.get(usize::from(op))?;
    Some(match (a, b) {
        (Value::Double(a), Value::Double(b)) => doubles(op, a, b).into(),
        (Value::Int(a), Value::Int(b)) => integers(op, a, b).into(),
        (Value::Int(a), Value::Double(b)) => binary(op, Number::Int(a), Number::Double(b)).into(),
        (Value::Double(a), Value::Int(b)) => binary(op, Number::Double(a), Number::Int(b)).into(),
        _ => return None,
    })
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
        if let Some(plan) = self.document.program.expr_plan(expr)
            && let Some(value) = fast::try_eval::<false>(
                self.document,
                self.arena,
                self.hosts,
                self.slots,
                locals,
                self.budget,
                self.reads,
                plan,
            )?
        {
            return Ok(value);
        }
        self.eval_slow(expr, locals)
    }

    pub(crate) fn eval_slow(&mut self, expr: ExprId, locals: &[Value]) -> Result<Value> {
        let most = Budget::expression_limit(self.trust);
        self.budget.expression = most;
        self.stack.clear();
        let result = match self.budget.calls.texts.find(expr) {
            Some(call) => self.costly_call(call, locals),
            None => self.run(expr, locals, 0),
        };
        self.stack.clear();
        if most - self.budget.expression >= calls::TEXT_WORK {
            self.learn_costly(expr, &result);
        }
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
        locals: std::ops::Range<usize>,
        outer: &[Value],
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
                || start - locals.end + calls.len() + argc > 256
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
                    Local(i) => {
                        if !outer.is_empty() {
                            outer.get(i as usize).copied().unwrap_or(Value::Null)
                        } else {
                            self.local(&locals, i)
                        }
                    }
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
        if requests.iter().any(|r| !env.local_translation(r.opcode)) {
            self.budget.calls.external += 1;
        } else {
            self.budget.calls.translated += 1;
        }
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
        self.budget.calls.external += 1;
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

    fn text_field(&mut self, value: Value, id: crate::model::StringId) -> Result<Value> {
        self.budget.instruction(self.value_cost(value, false)?)?;
        let field = self
            .document
            .constants
            .string(id)
            .ok_or(Error::InvalidReference)?;
        match field {
            "upper" => self.text_builtin(2, &[value]),
            "lower" => self.text_builtin(3, &[value]),
            "count" => self.text_builtin(0, &[value]),
            _ => self.values().lookup(value, field),
        }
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

    #[inline]
    fn local(&self, locals: &std::ops::Range<usize>, index: u8) -> Value {
        let at = locals.start + index as usize;
        if at < locals.end {
            self.stack.get(at).copied().unwrap_or(Value::Null)
        } else {
            Value::Null
        }
    }

    fn run(&mut self, expr: ExprId, outer: &[Value], depth: usize) -> Result<Value> {
        let first = self.stack.len();
        self.run_from(expr, first, outer, depth, 0, usize::MAX, 0, false)
    }

    pub(crate) fn eval_prefix(
        &mut self,
        expr: ExprId,
        locals: &[Value],
        stop: usize,
    ) -> Result<()> {
        self.budget.expression = Budget::expression_limit(self.trust);
        self.stack.clear();
        self.stack.extend_from_slice(locals);
        self.run_from(expr, 0, &[], 0, 0, stop, 0, false).map(|_| ())
    }

    pub(crate) fn eval_resume(
        &mut self,
        expr: ExprId,
        locals: &[Value],
        start: usize,
        held: &[Value],
    ) -> Result<Value> {
        self.budget.expression = Budget::expression_limit(self.trust);
        self.stack.clear();
        self.stack.extend_from_slice(locals);
        self.stack.extend_from_slice(held);
        let result = self.run_from(expr, 0, &[], 0, start, usize::MAX, held.len(), false);
        self.stack.clear();
        result
    }

    fn run_from(
        &mut self,
        expr: ExprId,
        first: usize,
        mut outer: &[Value],
        mut depth: usize,
        start: usize,
        stop: usize,
        held: usize,
        keep_locals: bool,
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
        if stop < code.len() {
            code = &code[..stop];
        }
        let mut base = self.stack.len() - held;
        let mut stack_limit = base + 256;
        let mut frame = false;
        let mut returns = 0usize;
        let mut tails = crate::probe::Tail::default();
        let mut pc = start;
        let mut slice = self.budget.slice();
        let mut left = slice;
        while let Some(instr) = code.get(pc) {
            if left == 0 {
                slice = self.budget.step_slow(slice, 1)?;
                left = slice;
            } else {
                left -= 1;
            }
            if self.stack.len() > stack_limit {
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
                Local(id) => {
                    if !outer.is_empty() {
                        outer.get(id as usize).copied().unwrap_or(Value::Null)
                    } else {
                        self.local(&(first..base), id)
                    }
                }
                Field(id) => {
                    let v = self.pop(base);
                    match v {
                        Value::Record(rec_id) => {
                            self.arena.lookup_record_field(&doc.constants, rec_id, id)?
                        }
                        Value::String(_) => {
                            self.budget.consume(slice - left);
                            let out = self.text_field(v, id)?;
                            slice = self.budget.slice();
                            left = slice;
                            out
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
                        Value::String(id) => {
                            self.budget.consume(slice - left);
                            let out = self.text_index(source, id, index)?;
                            slice = self.budget.slice();
                            left = slice;
                            out
                        }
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
                    if self.stack.len() >= base + 2 {
                        let b = self.stack.pop().unwrap();
                        let top = self.stack.last_mut().unwrap();
                        if let Some(value) = numbers(op, *top, b) {
                            *top = value;
                            continue;
                        }
                        let a = self.stack.pop().unwrap();
                        if (5..=10).contains(&op)
                            || (op == 0
                                && !matches!(a, Value::String(_))
                                && !matches!(b, Value::String(_)))
                        {
                            let extra = self.value_cost(a, false)? + self.value_cost(b, false)?;
                            if extra <= left {
                                left -= extra;
                            } else {
                                slice = self.budget.step_slow(slice - left, extra)?;
                                left = slice;
                            }
                        }
                        binary(&doc.constants, self.arena, op, a, b)?
                    } else {
                        let b = self.pop(base);
                        let a = self.pop(base);
                        if let Some(value) = numbers(op, a, b) {
                            self.stack.push(value);
                            continue;
                        }
                        if (5..=10).contains(&op)
                            || (op == 0
                                && !matches!(a, Value::String(_))
                                && !matches!(b, Value::String(_)))
                        {
                            let extra = self.value_cost(a, false)? + self.value_cost(b, false)?;
                            if extra <= left {
                                left -= extra;
                            } else {
                                slice = self.budget.step_slow(slice - left, extra)?;
                                left = slice;
                            }
                        }
                        binary(&doc.constants, self.arena, op, a, b)?
                    }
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
                    if matches!(op, 3 | 40 | IMAGE_SIZE) {
                        if op != 3 {
                            self.budget.calls.external += 1;
                        } else if !self.budget.copies_searched_text
                            && matches!(code.get(pc + 1), Some(Call(11 | 74, 2)))
                        {
                            self.budget.consume(slice - left);
                            let found =
                                self.search_lowered(code, &mut pc, first..base, outer, start)?;
                            slice = self.budget.slice();
                            left = slice;
                            if found {
                                continue;
                            }
                        }
                    }
                    let args = &self.stack[start..];
                    let cost = builtins::cost(self.values(), op, args)?;
                    if cost <= left {
                        left -= cost;
                    } else {
                        slice = self.budget.step_slow(slice - left, cost)?;
                        left = slice;
                    }
                    if self
                        .hosts
                        .environment
                        .as_ref()
                        .is_some_and(|env| env.handles(op))
                    {
                        self.budget.consume(slice - left);
                        self.environment_calls(code, &mut pc, first..base, outer, op, start)?;
                        slice = self.budget.slice();
                        left = slice;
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
                        let nodes = self.values().consumed(list)?;
                        let extra = nodes >> 4;
                        if extra <= left {
                            left -= extra;
                        } else {
                            slice = self.budget.step_slow(slice - left, extra)?;
                            left = slice;
                        }
                        if nodes > crate::values::VALUE_NODES {
                            Value::Null
                        } else {
                            list
                        }
                    } else if let Some(text) = builtins::join(self.values(), args, "")? {
                        let extra = text.len() >> 5;
                        if extra <= left {
                            left -= extra;
                        } else {
                            slice = self.budget.step_slow(slice - left, extra)?;
                            left = slice;
                        }
                        self.arena.string(text)?
                    } else {
                        Value::Null
                    };
                    self.stack.truncate(start);
                    value
                }
                Record(source) => {
                    let keys = source
                        .slice(&program.literal_keys)
                        .ok_or(Error::InvalidReference)?;
                    let start = base.max(self.stack.len().saturating_sub(keys.len()));
                    let args = &self.stack[start..];
                    let value = if args.len() == keys.len() {
                        self.arena.literal_record(&doc.constants, source, keys, args)?
                    } else {
                        let keys = &keys[keys.len() - args.len()..];
                        self.arena.record(&doc.constants, keys, args)?
                    };
                    self.stack.truncate(start);
                    let nodes = self.values().consumed(value)?;
                    let extra = nodes >> 4;
                    if extra <= left {
                        left -= extra;
                    } else {
                        slice = self.budget.step_slow(slice - left, extra)?;
                        left = slice;
                    }
                    if nodes > crate::values::VALUE_NODES {
                        Value::Null
                    } else {
                        value
                    }
                }
                Host(f, n) => {
                    self.budget.calls.asked += 1;
                    let start = base.max(self.stack.len().saturating_sub(n as usize));
                    let started = crate::journal::started();
                    let reply =
                        self.hosts
                            .pure(doc, self.arena, f, &self.stack[start..], self.trust)?;
                    if let Some(started) = started {
                        let nanos = started.elapsed().as_nanos() as u64;
                        let name = doc.functions.get(f as usize).and_then(|id| doc.constants.string(*id)).ok_or(Error::InvalidReference)?;
                        let arguments = &self.stack[start..];
                        let values = Values { constants: &doc.constants, arena: self.arena };
                        crate::journal::record(values, self.slots, Moment::Asked { name, arguments, value: reply, nanos })
                    }
                    self.stack.truncate(start);
                    reply
                }
                Apply(f, n) => {
                    let start = base.max(self.stack.len().saturating_sub(n as usize));
                    let tail = pc == code.len() && stop == usize::MAX;
                    if !self.budget.calls.enter(depth, tail) {
                        self.stack.truncate(start);
                        Value::Null
                    } else if tail {
                        tails.call(f);
                        code = program
                            .expressions
                            .get(f.0 as usize)
                            .and_then(|r| r.slice(&program.instructions))
                            .ok_or(Error::InvalidReference)?;
                        let count = self.stack.len() - start;
                        self.stack.copy_within(start.., first);
                        base = first + count;
                        self.stack.truncate(base);
                        outer = &[];
                        frame = true;
                        pc = 0;
                        if let Some(Frame(size)) = code.first() {
                            base = first + count.max(*size as usize);
                            self.stack.resize(base, Value::Null);
                            pc = 1;
                        }
                        stack_limit = base + 256;
                        returns += 1;
                        depth += DEPTH_UNIT;
                        continue;
                    } else {
                        self.budget.consume(slice - left);
                        let value = {
                            let _probe = crate::probe::call(f);
                            self.apply(f, start, depth + 1)?
                        };
                        self.stack.truncate(start);
                        self.budget.instruction(1 + self.value_cost(value, true)?)?;
                        slice = self.budget.slice();
                        left = slice;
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
                    if !self.budget.calls.enter(depth, false) {
                        self.stack.push(Value::Null);
                        continue;
                    }
                    self.budget.consume(slice - left);
                    let probe = crate::probe::call(f);
                    let value = self.each(
                        op,
                        f,
                        source,
                        initial,
                        first..base,
                        outer,
                        offset as usize,
                        depth + 1,
                    )?;
                    drop(probe);
                    slice = self.budget.slice();
                    left = slice;
                    value
                }
                Frame(size) => {
                    frame = true;
                    if !outer.is_empty() {
                        let need = outer.len().max(size as usize);
                        if self.stack.len() == base {
                            self.stack.extend_from_slice(outer);
                            self.stack.resize(base + need, Value::Null);
                        } else {
                            let tail = self.stack.len();
                            self.stack.resize(tail + need, Value::Null);
                            self.stack.copy_within(base..tail, base + need);
                            self.stack[base..base + outer.len()].copy_from_slice(outer);
                            self.stack[base + outer.len()..base + need].fill(Value::Null);
                        }
                        base += need;
                        outer = &[];
                    } else {
                        let more = (first + size as usize).saturating_sub(base);
                        if self.stack.len() == base {
                            self.stack.resize(base + more, Value::Null);
                        } else {
                            self.stack
                                .splice(base..base, std::iter::repeat_n(Value::Null, more));
                        }
                        base += more;
                    }
                    stack_limit = base + 256;
                    continue;
                }
                Store(index) => {
                    let v = self.pop(base);
                    let at = first + index as usize;
                    if frame && at < base && let Some(slot) = self.stack.get_mut(at) {
                        *slot = v;
                    }
                    continue;
                }
            };
            self.stack.push(out);
        }
        self.budget.consume(slice - left);
        if pc >= stop {
            self.stack.drain(first..base);
            return Ok(Value::Null);
        }
        let v = self.pop(base);
        self.stack.truncate(if keep_locals { base } else { first });
        if returns > 0 {
            self.budget
                .instruction(returns * (1 + self.value_cost(v, true)?))?;
        }
        Ok(v)
    }

    fn collection_operand(
        &mut self,
        code: &[Instruction],
        locals: std::ops::Range<usize>,
    ) -> Result<Option<Value>> {
        use Instruction::*;
        let (left, field, comparison) = match code {
            [Local(i), Field(id)] => (*i, Some(*id), None),
            [Local(i), Field(id), rhs, Binary(op @ 5..=10)] => (*i, Some(*id), Some((rhs, *op))),
            [Local(i), rhs, Binary(op @ 5..=10)] => (*i, None, Some((rhs, *op))),
            _ => return Ok(None),
        };
        let right = match comparison {
            Some((Push(v), op)) => Some((*v, op)),
            Some((Local(i), op)) => Some((self.local(&locals, *i), op)),
            Some((Slot(id), op)) => {
                self.reads.push(*id);
                Some((
                    *self
                        .slots
                        .get(id.0 as usize)
                        .ok_or(Error::InvalidReference)?,
                    op,
                ))
            }
            Some(_) => return Ok(None),
            None => None,
        };
        let value = self.local(&locals, left);
        let value = match (field, value) {
            (None, _) => value,
            (Some(id), Value::Record(rec)) => {
                self.arena
                    .lookup_record_field(&self.document.constants, rec, id)?
            }
            (Some(id), Value::String(_)) => self.text_field(value, id)?,
            (Some(id), _) => self.values().lookup(
                value,
                self.document
                    .constants
                    .string(id)
                    .ok_or(Error::InvalidReference)?,
            )?,
        };
        let result = if let Some((rhs, op)) = right {
            self.budget
                .instruction(self.value_cost(value, false)? + self.value_cost(rhs, false)?)?;
            binary(&self.document.constants, self.arena, op, value, rhs)?
        } else {
            value
        };
        Ok(Some(result))
    }

    fn each(
        &mut self,
        op: u8,
        f: ExprId,
        source: Value,
        initial: Value,
        locals: std::ops::Range<usize>,
        outer: &[Value],
        offset: usize,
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
        let mut out = if matches!(op, 0 | 3 | 12) {
            Vec::with_capacity(count)
        } else {
            Vec::new()
        };
        let mut best = Null;
        let mut improves = |values: Values<'_>, key: Value| -> Result<bool> {
            if matches!(key, Null) {
                return Ok(false);
            }
            let order = if op == 9 {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
            if matches!(best, Null) || values.compare(key, best)? == Some(order) {
                best = key;
                return Ok(true);
            }
            Ok(false)
        };
        if count > 0 {
            let List(range) = source else {
                return Err(Error::InvalidReference);
            };
            let body_code = self
                .document
                .program
                .expressions
                .get(f.0 as usize)
                .and_then(|r| r.slice(&self.document.program.instructions))
                .ok_or(Error::InvalidReference)?;
            let body_plan = self
                .document
                .program
                .expr_plan(f)
                .unwrap_or(ExprPlan::General);
            let in_place = !body_code.iter().any(|instr| {
                matches!(
                    instr,
                    Instruction::Frame(_) | Instruction::Store(_) | Instruction::Apply(..)
                )
            });
            let start = self.stack.len();
            if in_place {
                if !outer.is_empty() {
                    let take = outer.len().min(offset);
                    self.stack.extend_from_slice(&outer[..take]);
                } else {
                    let shown = locals.start..locals.end.min(locals.start + offset);
                    self.stack.extend_from_within(shown);
                }
                self.stack.resize(start + offset, Null);
                let acc_slot = if op == 11 {
                    let at = self.stack.len();
                    self.stack.push(acc);
                    Some(at)
                } else {
                    None
                };
                let item_slot = self.stack.len();
                self.stack.push(Null);
                let idx_slot = self.stack.len();
                self.stack.push(Null);
                let body_base = self.stack.len();
                for i in 0..count {
                    let item = self.values().list(range)?[i];
                    if let Some(at) = acc_slot {
                        self.stack[at] = acc;
                    }
                    self.stack[item_slot] = item;
                    self.stack[idx_slot] = Int(i as i64);
                    let (result, work) = if let Some(value) =
                        self.collection_operand(body_code, start..body_base)?
                    {
                        (value, 2)
                    } else if let Some(value) = fast::try_eval::<true>(
                        self.document,
                        self.arena,
                        self.hosts,
                        self.slots,
                        &self.stack[start..body_base],
                        self.budget,
                        self.reads,
                        body_plan,
                    )? {
                        (value, 1)
                    } else {
                        (
                            self.run_from(f, start, &[], depth, 0, usize::MAX, 0, true)?,
                            1,
                        )
                    };
                    self.budget
                        .instruction(work + self.value_cost(result, true)?)?;
                    let v = self.values();
                    match op {
                        0 | 3 => out.push(result),
                        12 => {
                            if matches!(result, Null | List(_) | Record(_)) {
                                self.stack.truncate(start);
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
                                self.stack.truncate(start);
                                return Ok(Bool(true));
                            }
                        }
                        5 => {
                            if !v.truth(result)? {
                                self.stack.truncate(start);
                                return Ok(Bool(false));
                            }
                        }
                        6 => hits += i64::from(v.truth(result)?),
                        7 => {
                            if v.truth(result)? {
                                self.stack.truncate(start);
                                return Ok(item);
                            }
                        }
                        8 => {
                            if v.truth(result)? {
                                self.stack.truncate(start);
                                return Ok(Int(i as i64));
                            }
                        }
                        9 | 10 => {
                            if improves(v, result)? {
                                acc = item;
                            }
                        }
                        11 => acc = result,
                        _ => {
                            self.stack.truncate(start);
                            return Err(Error::Unsupported("collection operation"));
                        }
                    }
                }
                self.stack.truncate(start);
            } else {
                let shown = locals.start..locals.end.min(locals.start + offset);
                for i in 0..count {
                    let item = self.values().list(range)?[i];
                    if !outer.is_empty() {
                        let take = outer.len().min(offset);
                        self.stack.extend_from_slice(&outer[..take]);
                    } else {
                        self.stack.extend_from_within(shown.clone());
                    }
                    self.stack.resize(start + offset, Null);
                    if op == 11 {
                        self.stack.push(acc);
                    }
                    self.stack.push(item);
                    self.stack.push(Int(i as i64));
                    let result = self.run_from(f, start, &[], depth, 0, usize::MAX, 0, false)?;
                    self.budget.instruction(1 + self.value_cost(result, true)?)?;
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
                            if improves(v, result)? {
                                acc = item;
                            }
                        }
                        11 => acc = result,
                        _ => return Err(Error::Unsupported("collection operation")),
                    }
                }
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

    #[test]
    fn tight_jump_loops_still_stop_at_exact_instruction_work_and_time_limits() {
        use crate::document::{Instruction::Jump, Program};
        use crate::host::Hosts;
        use crate::model::{NodeId, NodeTable, StringId, TableRange};
        let doc = Document {
            title: StringId(0),
            constants: crate::binary::Constants::default(),
            slots: vec![],
            functions: vec![],
            program: Program {
                instructions: vec![Jump(0)],
                expressions: vec![TableRange { start: 0, count: 1 }],
                ..Default::default()
            },
            tree: NodeTable::default(),
            root: NodeId(0),
            handlers: vec![],
            sources: vec![],
            meta: None,
        };
        let hosts = Hosts::resolve(&doc, &[]).unwrap();
        let mut run = |budget: &mut Budget, trust: Trust| {
            let mut m = Machine {
                document: &doc,
                arena: &mut Arena::default(),
                trust,
                hosts: &hosts,
                slots: &[],
                budget,
                reads: &mut vec![],
                stack: &mut vec![],
            };
            m.run(ExprId(0), &[], 0)
        };
        let mut budget = Budget::for_trust(Trust::App);
        budget.expression = 17;
        assert_eq!(run(&mut budget, Trust::App), Err(Error::Limit("instruction limit")));
        assert_eq!(budget.expression, 0);

        let mut budget = Budget::frame();
        budget.expression = 5000;
        budget.work = 300;
        budget.action_floor = Some(250);
        assert_eq!(run(&mut budget, Trust::Untrusted), Err(Error::Limit("action work")));
        assert_eq!(budget.work, 249);

        let mut budget = Budget::frame();
        budget.expression = 5000;
        budget.deadline = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(run(&mut budget, Trust::Untrusted), Err(Error::Limit("evaluation time")));
        assert_eq!(budget.expression, 5000 - 256);
    }
}
