use super::*;
use std::collections::HashMap;

const TOO_BIG: &str = "shader program does not fit the CPU evaluator";

pub(super) fn compile<const N: usize>(p: &Program, prices: &[u64]) -> Result<Machine<N>> {
    let reserved = 32 + Input::ALL.iter().filter(|i| i.available(p.kind)).map(|i| i.ty().components()).sum::<usize>();
    let mut pure = vec![false; p.functions.len()];
    for (i, f) in p.functions.iter().enumerate() {
        pure[i] = stmts_pure(&f.body, &pure);
    }
    let mut b = Builder {
        p,
        code: vec![],
        prepare: vec![],
        shared: vec![],
        calls: vec![vec![]; p.functions.len()],
        pure,
        owner: None,
        idle: false,
        in_dynamic_control: false,
        const_locals: vec![],
        frames: vec![],
        registers: vec![],
        stable: vec![],
        literals: HashMap::new(),
        inputs: [None; Input::ALL.len()],
        arguments: [None; 8],
        dynamic_arguments: None,
        widths: vec![],
        globals: vec![],
        locals: vec![],
        result: 0,
        charged: reserved,
        cost: 0.,
        loops: prices.iter(),
        deepest: 0,
        read: vec![],
        writes: vec![],
    };
    for (&t, values) in p.globals.iter().zip(&p.global_values) {
        let at = b.alloc(t.components())?;
        b.globals.push(at);
        let n = t.element().components();
        for (k, v) in values.iter().enumerate() {
            let src = b.expr(v, 1)?;
            b.copy(at + k * n, src, n);
        }
    }
    let constants = std::mem::take(&mut b.prepare);
    for (i, f) in p.functions.iter().enumerate() {
        b.owner = Some(i);
        b.in_dynamic_control = false;
        b.cost = 0.;
        b.deepest = 0;
        b.locals = f.locals.iter().map(|t| b.alloc(t.components())).collect::<Result<_>>()?;
        b.const_locals = vec![None; f.locals.len()];
        b.result = b.alloc(f.returns.components())?;
        b.read = vec![false; f.locals.len()];
        b.writes = vec![0; f.locals.len()];
        writes(&f.body, &mut b.writes);
        let start = b.code.len();
        b.block(&f.body, 1)?;
        if b.deepest > Machine::<N>::MAX_LEVELS {
            return Err(TOO_BIG.into());
        }
        let clear = b.locals.get(f.parameters).copied().unwrap_or(b.result);
        b.frames.push(Frame {
            locals: std::mem::take(&mut b.locals),
            first: 0,
            clear,
            zero: None,
            result: b.result,
            width: f.returns.components(),
            body: start..b.code.len(),
            depth: b.deepest,
            cost: b.cost,
            fast: Default::default(),
            is_apart: false,
        });
    }
    let mut used = vec![false; p.functions.len()];
    if let Some(entry) = used.last_mut() {
        *entry = true
    }
    for i in (0..used.len()).rev() {
        if used[i] {
            for &callee in &b.calls[i] {
                used[callee] = true
            }
        }
    }
    let settled = constants.len();
    let mut prepare: Vec<Op> = constants
        .into_iter()
        .chain(b.shared)
        .chain(b.prepare)
        .filter(|(owner, _)| owner.is_none_or(|i| used[i]))
        .map(|(_, op)| op)
        .collect();
    pack::pack(
        &b.widths,
        &mut b.registers,
        (&mut prepare, settled),
        &mut b.code,
        &mut b.frames,
        (&mut b.inputs, b.literals.get(&0).copied()),
        &mut b.arguments,
    );
    let mut registers: Vec<_> = b.registers.into_iter().map(|v| [v; N]).collect();
    let mut flow = Flow { active: u32::MAX, ..Flow::default() };
    run(&prepare, &b.code, 0..settled, &b.frames, &mut registers, &mut flow, &mut |_, _, _| [0.; 4]);
    prepare.drain(..settled);
    for i in 0..used.len() {
        if used[i] {
            b.frames[i].is_apart = b.code[b.frames[i].body.clone()].iter().all(|op| match *op {
                Op::Sample(.., level) => level.is_some(),
                Op::Call { function, .. } => b.frames[function].is_apart,
                _ => true,
            });
        }
    }
    let fast = fast::compile(&b.code, &b.frames, registers.len(), true);
    let steps = b.code.iter().any(|op| matches!(op, Op::Sample(.., None)));
    Ok(Machine {
        kind: p.kind,
        code: b.code.into(),
        fast,
        prepare: prepare.into(),
        frames: b.frames.into(),
        registers,
        inputs: b.inputs,
        arguments: b.arguments,
        dirty: true,
        prepared_mask: 0,
        settled: settled::is_settled(p) && !steps,
        slopes: false,
        settled_spared: flow.spared,
        prepared_spared: 0,
        spared: 0,
    })
}

fn stmts_pure(body: &[Stmt], pure: &[bool]) -> bool {
    body.iter().all(|s| match s {
        Stmt::Assign(_, path, e) => {
            path.iter().all(|step| match step {
                PathStep::Index(i) => expr_pure(i, pure),
                PathStep::Swizzle(_) => true,
            }) && expr_pure(e, pure)
        }
        Stmt::Branch(c, a, b) => expr_pure(c, pure) && stmts_pure(a, pure) && stmts_pure(b, pure),
        Stmt::Loop { body, .. } => stmts_pure(body, pure),
        Stmt::Result(e) => e.as_ref().is_none_or(|e| expr_pure(e, pure)),
        Stmt::Exit | Stmt::Skip => true,
    })
}

fn expr_pure(e: &Expr, pure: &[bool]) -> bool {
    match e {
        Expr::Float(_) | Expr::Int(_) | Expr::Uint(_) | Expr::Bool(_) | Expr::Local(_) | Expr::Global(_) => true,
        Expr::Input(i) => !varying(*i),
        Expr::Argument(i) | Expr::Unary(_, i) | Expr::Convert(_, i) | Expr::Swizzle(i, _) => expr_pure(i, pure),
        Expr::Binary(_, a, b) | Expr::Index(a, b) => expr_pure(a, pure) && expr_pure(b, pure),
        Expr::Select(c, a, b) => expr_pure(c, pure) && expr_pure(a, pure) && expr_pure(b, pure),
        Expr::Call(i, args) => pure[*i] && args.iter().all(|a| expr_pure(a, pure)),
        Expr::Intrinsic(k, args) => {
            !matches!(k, Intrinsic::Dfdx | Intrinsic::Dfdy | Intrinsic::Fwidth)
                && args.iter().all(|a| expr_pure(a, pure))
        }
        Expr::Construct(_, args) => args.iter().all(|a| expr_pure(a, pure)),
        Expr::Sample(..) => false,
    }
}

fn can_unroll_body(body: &[Stmt], slot: usize) -> bool {
    body.iter().all(|s| match s {
        Stmt::Assign(target, path, e) => {
            *target != slot
                && path.iter().all(|step| match step {
                    PathStep::Index(i) => !expr_has_call(i),
                    PathStep::Swizzle(_) => true,
                })
                && !expr_has_call(e)
        }
        Stmt::Branch(c, a, b) => !expr_has_call(c) && can_unroll_body(a, slot) && can_unroll_body(b, slot),
        Stmt::Loop { .. } | Stmt::Result(_) | Stmt::Exit | Stmt::Skip => false,
    })
}

fn expr_has_call(e: &Expr) -> bool {
    match e {
        Expr::Call(..) => true,
        Expr::Float(_)
        | Expr::Int(_)
        | Expr::Uint(_)
        | Expr::Bool(_)
        | Expr::Local(_)
        | Expr::Global(_)
        | Expr::Input(_) => false,
        Expr::Argument(a) | Expr::Unary(_, a) | Expr::Convert(_, a) | Expr::Swizzle(a, _) => expr_has_call(a),
        Expr::Binary(_, a, b) | Expr::Index(a, b) => expr_has_call(a) || expr_has_call(b),
        Expr::Select(c, a, b) => expr_has_call(c) || expr_has_call(a) || expr_has_call(b),
        Expr::Intrinsic(_, args) | Expr::Construct(_, args) => args.iter().any(expr_has_call),
        Expr::Sample(_, uv, lod) => expr_has_call(uv) || lod.as_deref().is_some_and(expr_has_call),
    }
}

fn writes(body: &[Stmt], counts: &mut [usize]) {
    for s in body {
        match s {
            Stmt::Assign(i, _, _) => counts[*i] += 1,
            Stmt::Branch(_, a, b) => {
                writes(a, counts);
                writes(b, counts)
            }
            Stmt::Loop { slot, body, .. } => {
                counts[*slot] += 1;
                writes(body, counts)
            }
            _ => {}
        }
    }
}

struct Builder<'a> {
    p: &'a Program,
    code: Vec<Op>,
    prepare: Vec<(Option<usize>, Op)>,
    shared: Vec<(Option<usize>, Op)>,
    calls: Vec<Vec<usize>>,
    pure: Vec<bool>,
    owner: Option<usize>,
    idle: bool,
    in_dynamic_control: bool,
    const_locals: Vec<Option<i32>>,
    frames: Vec<Frame>,
    registers: Vec<f32>,
    stable: Vec<bool>,
    literals: HashMap<u32, usize>,
    inputs: [Option<usize>; Input::ALL.len()],
    arguments: [Option<usize>; 8],
    dynamic_arguments: Option<usize>,
    widths: Vec<usize>,
    globals: Vec<usize>,
    locals: Vec<usize>,
    result: usize,
    charged: usize,
    cost: f64,
    loops: std::slice::Iter<'a, u64>,
    deepest: usize,
    read: Vec<bool>,
    writes: Vec<usize>,
}

impl Builder<'_> {
    fn in_entry_top(&self) -> bool {
        self.owner == Some(self.p.functions.len() - 1) && !self.in_dynamic_control && !self.idle
    }
    fn expr_is_stable(&self, e: &Expr) -> bool {
        match e {
            Expr::Float(_) | Expr::Int(_) | Expr::Uint(_) | Expr::Bool(_) | Expr::Global(_) => true,
            Expr::Local(i) => {
                if self.const_locals[*i].is_some() {
                    return true;
                }
                let at = self.locals[*i];
                let width = self.p.functions[self.frames.len()].locals[*i].components();
                self.stable[at..at + width].iter().all(|&v| v)
            }
            Expr::Input(i) => !varying(*i),
            Expr::Argument(i) | Expr::Unary(_, i) | Expr::Convert(_, i) | Expr::Swizzle(i, _) => {
                self.expr_is_stable(i)
            }
            Expr::Binary(_, a, b) | Expr::Index(a, b) => self.expr_is_stable(a) && self.expr_is_stable(b),
            Expr::Select(c, a, b) => {
                self.expr_is_stable(c) && self.expr_is_stable(a) && self.expr_is_stable(b)
            }
            Expr::Call(i, args) => self.pure[*i] && args.iter().all(|a| self.expr_is_stable(a)),
            Expr::Intrinsic(k, args) => {
                !matches!(k, Intrinsic::Dfdx | Intrinsic::Dfdy | Intrinsic::Fwidth)
                    && args.iter().all(|a| self.expr_is_stable(a))
            }
            Expr::Construct(_, args) => args.iter().all(|a| self.expr_is_stable(a)),
            Expr::Sample(..) => false,
        }
    }
    fn reserve(&mut self, n: usize, stable: bool) -> usize {
        self.widths.push(n);
        let at = self.registers.len();
        self.registers.resize(at + n, 0.);
        self.stable.resize(at + n, stable);
        at
    }
    fn charge(&mut self, n: usize) -> Result<()> {
        self.charged += n;
        if self.charged > Machine::<4>::MAX_REGISTERS {
            return Err(TOO_BIG.into());
        }
        self.cost += n as f64;
        Ok(())
    }
    fn alloc(&mut self, n: usize) -> Result<usize> {
        self.charge(n)?;
        Ok(self.reserve(n, false))
    }
    fn literal(&mut self, x: f32) -> Result<usize> {
        self.charge(1)?;
        if let Some(&at) = self.literals.get(&x.to_bits()) {
            return Ok(at);
        }
        let at = self.reserve(1, true);
        self.registers[at] = x;
        self.literals.insert(x.to_bits(), at);
        Ok(at)
    }
    fn ty(&self, e: &Expr) -> Result<Type> {
        self.p.type_of(e, self.frames.len())
    }
    fn emit(&mut self, op: Op, dst: usize, n: usize, stable: bool) {
        if stable {
            self.stable[dst..dst + n].fill(true);
            if !self.idle {
                self.prepare.push((self.owner, op))
            }
        } else {
            self.code.push(op)
        }
    }
    fn eval(&mut self, k: Kernel, dst: usize, args: [usize; 3], arity: usize) {
        let allow_active = !k.active_only() || self.in_entry_top();
        let stable = allow_active && args[..arity].iter().all(|&a| self.stable[a]);
        self.emit(Op::Eval(k, dst, args), dst, 1, stable)
    }
    fn copy(&mut self, dst: usize, src: usize, n: usize) {
        for i in 0..n {
            self.eval(Kernel::Copy, dst + i, [src + i, 0, 0], 1)
        }
    }
    fn block(&mut self, body: &[Stmt], d: usize) -> Result<()> {
        self.deepest = self.deepest.max(d);
        for s in body {
            match s {
                Stmt::Assign(slot, path, e) => {
                    let dst = self.locals[*slot];
                    let n = self.ty(e)?.components();
                    let start = self.code.len();
                    let mut steps = Vec::new();
                    let mut t = self.p.functions[self.frames.len()].locals[*slot];
                    for step in path {
                        if let PathStep::Index(i) = step {
                            steps.push(Index {
                                at: self.expr(i, d + 1)?,
                                last: t.len_for_index() - 1,
                                width: t.element().components(),
                                unsigned: self.ty(i)?.scalar == Scalar::Uint,
                            });
                            t = t.element();
                        }
                    }
                    let index_ops = self.code.len() - start;
                    let src = self.expr(e, d + 1)?;
                    if index_ops != 0 {
                        self.code[start..].rotate_left(index_ops);
                    }
                    self.cost += (1 + n) as f64;
                    if path.is_empty() {
                        let invariant = d == 1
                            && self.frames.len() + 1 == self.p.functions.len()
                            && !self.read[*slot]
                            && self.writes[*slot] == 1
                            && self.stable[src..src + n].iter().all(|&v| v);
                        self.emit(Op::Store(dst, src, n), dst, n, invariant);
                    } else {
                        let map = if let Some(PathStep::Swizzle(c)) = path.last() {
                            if n > 1 && src == dst {
                                let known = self.cost;
                                self.charge(n)?;
                                self.cost = known;
                            }
                            c.clone()
                        } else {
                            (0..n as u8).collect()
                        };
                        if steps.is_empty() && n == 1 {
                            self.code.push(Op::Store(dst + map[0] as usize, src, 1))
                        } else {
                            self.code.push(Op::Scatter(Box::new(Assignment { dst, src, steps, map })))
                        }
                    }
                }
                Stmt::Branch(c, a, b) => {
                    self.cost += 1.;
                    let cond = self.expr(c, d + 1)?;
                    let pc = self.code.len();
                    self.code.push(Op::Result);
                    let prev_dyn = self.in_dynamic_control;
                    self.in_dynamic_control = true;
                    self.block(a, d + 1)?;
                    let no = self.code.len();
                    self.block(b, d + 1)?;
                    self.in_dynamic_control = prev_dyn;
                    self.code[pc] = Op::Branch { cond, no, end: self.code.len() };
                }
                Stmt::Loop { slot, start, count, step, body } => {
                    let outside = std::mem::take(&mut self.cost);
                    let price = self.loops.next().copied().unwrap_or(0);
                    if (1..=8).contains(count) && !self.idle && can_unroll_body(body, *slot) {
                        let saved_charged = self.charged;
                        let mut iter_cost = 0.;
                        let mut iter_charged = saved_charged;
                        let prev_const = self.const_locals[*slot];
                        for k in 0..*count {
                            let value = start.wrapping_add((k as i32).wrapping_mul(*step));
                            self.const_locals[*slot] = Some(value);
                            self.cost = 0.;
                            self.charged = saved_charged;
                            self.block(body, d + 1)?;
                            if k == 0 {
                                iter_cost = self.cost;
                                iter_charged = self.charged;
                            }
                        }
                        self.const_locals[*slot] = prev_const;
                        let final_value = f32::from_bits(
                            start.wrapping_add((*count as i32 - 1).wrapping_mul(*step)) as u32,
                        );
                        self.charged = saved_charged;
                        let lit = self.literal(final_value)?;
                        let hoist_slot = self.in_entry_top() && !self.read[*slot] && self.writes[*slot] == 1;
                        self.emit(Op::Store(self.locals[*slot], lit, 1), self.locals[*slot], 1, hoist_slot);
                        self.charged = iter_charged;
                        self.cost = outside + (iter_cost + 1.) * *count as f64;
                    } else {
                        let pc = self.code.len();
                        self.code.push(Op::Result);
                        let idle = self.idle;
                        let prev_dyn = self.in_dynamic_control;
                        self.idle |= *count == 0;
                        self.in_dynamic_control = true;
                        self.block(body, d + 1)?;
                        self.idle = idle;
                        self.in_dynamic_control = prev_dyn;
                        self.cost = outside + if *count == 0 { 0. } else { (self.cost + 1.) * *count as f64 };
                        self.code[pc] = Op::Loop {
                            at: self.locals[*slot],
                            start: *start,
                            count: *count,
                            step: *step,
                            end: self.code.len(),
                            price,
                        };
                    }
                }
                Stmt::Result(e) => {
                    let width = self.p.functions[self.frames.len()].returns.components();
                    self.cost += (1 + width) as f64;
                    if let Some(e) = e {
                        let src = self.expr(e, d + 1)?;
                        self.code.push(Op::Store(self.result, src, width))
                    }
                    self.code.push(Op::Result);
                    self.in_dynamic_control = true;
                }
                Stmt::Exit => {
                    self.code.push(Op::Exit);
                    self.in_dynamic_control = true;
                }
                Stmt::Skip => {
                    self.code.push(Op::Skip);
                    self.in_dynamic_control = true;
                }
            }
        }
        Ok(())
    }
    fn gated(&mut self, cond: usize, yes: bool, e: &Expr, d: usize) -> Result<usize> {
        if self.in_entry_top() && self.stable[cond] && self.expr_is_stable(e) {
            let pc = self.prepare.len();
            self.prepare.push((self.owner, Op::Result));
            let at = self.expr(e, d)?;
            if self.prepare.len() == pc + 1 {
                self.prepare.pop();
            } else {
                self.prepare[pc].1 = Op::Gate { cond, yes, skip: self.prepare.len() - pc - 1 };
            }
            return Ok(at);
        }
        let pc = self.code.len();
        self.code.push(Op::Result);
        let prev_dyn = self.in_dynamic_control;
        self.in_dynamic_control = true;
        let at = self.expr(e, d)?;
        self.in_dynamic_control = prev_dyn;
        if self.code.len() == pc + 1 {
            self.code.pop();
        } else {
            self.code[pc] = Op::Gate { cond, yes, skip: self.code.len() - pc - 1 }
        }
        Ok(at)
    }
    fn expr(&mut self, e: &Expr, depth: usize) -> Result<usize> {
        self.deepest = self.deepest.max(depth);
        let d = depth + 1;
        match e {
            Expr::Float(v) => self.literal(*v),
            Expr::Int(i) => self.literal(f32::from_bits(*i as u32)),
            Expr::Uint(i) => self.literal(f32::from_bits(*i)),
            Expr::Bool(b) => self.literal(*b as u8 as f32),
            Expr::Local(i) => {
                if let Some(v) = self.const_locals[*i] {
                    let saved = self.charged;
                    let saved_cost = self.cost;
                    let at = self.literal(f32::from_bits(v as u32))?;
                    self.charged = saved;
                    self.cost = saved_cost;
                    return Ok(at);
                }
                self.read[*i] = true;
                Ok(self.locals[*i])
            }
            Expr::Global(i) => Ok(self.globals[*i]),
            Expr::Input(i) => {
                let id = *i as usize;
                if let Some(at) = self.inputs[id] {
                    return Ok(at);
                }
                let at = self.reserve(i.ty().components(), !varying(*i));
                self.inputs[id] = Some(at);
                Ok(at)
            }
            Expr::Argument(i) => {
                let constant = match **i {
                    Expr::Int(k) => Some(k.clamp(0, 7) as usize),
                    Expr::Uint(k) => Some(k.min(7) as usize),
                    _ => None,
                };
                if let Some(k) = constant {
                    self.deepest = self.deepest.max(d);
                    self.charge(5)?;
                    if let Some(at) = self.arguments[k] {
                        return Ok(at);
                    }
                    let at = self.reserve(4, true);
                    self.arguments[k] = Some(at);
                    return Ok(at);
                }
                let base = if let Some(at) = self.dynamic_arguments {
                    at
                } else {
                    let at = self.reserve(32, true);
                    let prior = std::mem::take(&mut self.prepare);
                    let (owner, idle) = (self.owner.take(), std::mem::take(&mut self.idle));
                    for k in 0..8 {
                        if let Some(old) = self.arguments[k] {
                            self.copy(old, at + k * 4, 4)
                        }
                        self.arguments[k] = Some(at + k * 4);
                    }
                    self.shared = std::mem::replace(&mut self.prepare, prior);
                    (self.owner, self.idle) = (owner, idle);
                    self.dynamic_arguments = Some(at);
                    at
                };
                let at = self.expr(i, d)?;
                let index = Index { at, last: 7, width: 4, unsigned: self.ty(i)?.scalar == Scalar::Uint };
                let dst = self.alloc(4)?;
                self.emit(Op::Gather { dst, base, index }, dst, 4, self.stable[at]);
                Ok(dst)
            }
            Expr::Unary(_, a) | Expr::Convert(_, a) => {
                let t = self.ty(a)?;
                let k = match e {
                    Expr::Unary(op, _) => Kernel::Unary(*op, t.scalar),
                    _ => Kernel::Convert(t.scalar, self.ty(e)?.scalar),
                };
                let at = self.expr(a, d)?;
                let dst = self.alloc(t.components())?;
                for j in 0..t.components() {
                    self.eval(k, dst + j, [at + j, 0, 0], 1)
                }
                Ok(dst)
            }
            Expr::Binary(op, a, b) => {
                let (x, y, t) = (self.ty(a)?, self.ty(b)?, self.ty(e)?);
                let aa = self.expr(a, d)?;
                let ba = if matches!(op, Binary::And | Binary::Or) {
                    self.gated(aa, *op == Binary::And, b, d)?
                } else {
                    self.expr(b, d)?
                };
                let dst = self.alloc(t.components())?;
                if *op == Binary::Multiply && (x.is_matrix() || y.is_matrix()) && !x.is_scalar() && !y.is_scalar() {
                    let size = y.size as usize;
                    self.cost += ((size - 1) * t.components()) as f64;
                    let stable = self.stable[aa..aa + x.components()]
                        .iter()
                        .chain(&self.stable[ba..ba + y.components()])
                        .all(|&v| v);
                    self.emit(
                        Op::Product {
                            dst,
                            a: aa,
                            b: ba,
                            size,
                            rows: if x.is_vector() { 1 } else { size },
                            cols: y.columns as usize,
                        },
                        dst,
                        t.components(),
                        stable,
                    )
                } else {
                    for j in 0..t.components() {
                        let right = b;
                        let a = aa + if x.is_scalar() { 0 } else { j };
                        let b = ba + if y.is_scalar() { 0 } else { j };
                        let args = if !t.is_scalar()
                            && t.scalar == Scalar::Float
                            && matches!(op, Binary::Add | Binary::Multiply)
                        {
                            [b, a, 0]
                        } else {
                            [a, b, 0]
                        };
                        if let (Binary::Remainder, Expr::Int(divisor)) = (op, &**right)
                            && divisor.unsigned_abs().is_power_of_two()
                        {
                            self.eval(Kernel::RemainderMask(divisor.unsigned_abs() - 1), dst + j, args, 1);
                        } else {
                            self.eval(Kernel::Binary(*op, x.scalar), dst + j, args, 2)
                        }
                    }
                }
                Ok(dst)
            }
            Expr::Select(c, a, b) => {
                let cond = self.expr(c, d)?;
                let x = self.gated(cond, true, a, d)?;
                let y = self.gated(cond, false, b, d)?;
                let n = self.ty(a)?.components();
                let dst = self.alloc(n)?;
                for k in 0..n {
                    self.eval(Kernel::Select, dst + k, [cond, x + k, y + k], 3)
                }
                Ok(dst)
            }
            Expr::Call(i, args) => {
                if !self.idle {
                    self.calls[self.frames.len()].push(*i)
                }
                let f = &self.frames[*i];
                let n = f.width;
                self.deepest = self.deepest.max(depth + f.depth);
                self.cost += f.cost + (1 + n) as f64;
                let mut params = vec![];
                let mut all_stable = self.in_entry_top() && self.pure[*i];
                for (j, a) in args.iter().enumerate() {
                    let at = self.expr(a, d)?;
                    let width = self.p.functions[*i].locals[j].components();
                    all_stable &= self.stable[at..at + width].iter().all(|&v| v);
                    params.push((self.frames[*i].locals[j], at, width))
                }
                let dst = self.alloc(n)?;
                self.cost += params.iter().map(|p| p.2).sum::<usize>() as f64;
                if all_stable {
                    for (to, from, width) in params {
                        self.prepare.push((self.owner, Op::Store(to, from, width)));
                    }
                    self.prepare.push((self.owner, Op::Call { function: *i, dst }));
                    self.stable[dst..dst + n].fill(true);
                } else {
                    for (to, from, width) in params {
                        self.code.push(Op::Store(to, from, width))
                    }
                    self.code.push(Op::Call { function: *i, dst });
                }
                Ok(dst)
            }
            Expr::Intrinsic(k, args) => self.intrinsic(*k, args, d),
            Expr::Construct(t, args) => {
                let n = t.components();
                let dst = self.alloc(n)?;
                let mut offset = 0;
                for a in args {
                    let at = self.expr(a, d)?;
                    let width = self.ty(a)?.components();
                    if width == 1 && args.len() == 1 {
                        for k in 0..n {
                            self.copy(dst + k, at, 1)
                        }
                    } else {
                        self.copy(dst + offset, at, width)
                    }
                    offset += width;
                }
                Ok(dst)
            }
            Expr::Swizzle(a, c) => {
                let at = self.expr(a, d)?;
                if c.len() == 1 {
                    self.charge(1)?;
                    return Ok(at + c[0] as usize);
                }
                let dst = self.alloc(c.len())?;
                for (j, &k) in c.iter().enumerate() {
                    self.copy(dst + j, at + k as usize, 1)
                }
                Ok(dst)
            }
            Expr::Index(a, i) => {
                let t = self.ty(a)?;
                let base = self.expr(a, d)?;
                let at = self.expr(i, d)?;
                let width = t.element().components();
                let index =
                    Index { at, last: t.len_for_index() - 1, width, unsigned: self.ty(i)?.scalar == Scalar::Uint };
                let dst = self.alloc(width)?;
                let stable = self.stable[at] && self.stable[base..base + t.components()].iter().all(|&v| v);
                self.emit(Op::Gather { dst, base, index }, dst, width, stable);
                Ok(dst)
            }
            Expr::Sample(tex, uv, lod) => {
                let at = self.expr(uv, d)?;
                let lod = lod.as_deref().map(|e| self.expr(e, d)).transpose()?;
                let dst = self.alloc(4)?;
                self.code.push(Op::Sample(*tex, dst, at, lod));
                Ok(dst)
            }
        }
    }

    fn intrinsic(&mut self, k: Intrinsic, args: &[Expr], d: usize) -> Result<usize> {
        use Intrinsic::*;
        let mut bases = [0; 3];
        let mut types = [Type::FLOAT; 3];
        for (j, a) in args.iter().enumerate() {
            bases[j] = self.expr(a, d)?;
            types[j] = self.ty(a)?
        }
        let ty = types[0];
        let n = ty.components();
        let width = k.result(&types[..args.len()]).ok_or(TOO_BIG)?.components();
        let dst = self.alloc(width)?;
        match k {
            Exp | Exp2 | Log | Log2 | Sin | Cos | Tan | Asin | Acos | Atan | Sinh | Cosh | Tanh | Pow | Atan2 => {
                self.cost += (15 * n) as f64
            }
            Determinant => {
                self.cost += match ty.size {
                    2 => 7.,
                    3 => 14.,
                    _ => 100.,
                }
            }
            _ => {}
        }
        if matches!(
            k,
            Length | Dot | Distance | Cross | Normalize | Reflect | Refract | Faceforward | Transpose | Determinant
        ) {
            let stable =
                (0..args.len()).all(|j| self.stable[bases[j]..bases[j] + types[j].components()].iter().all(|&v| v));
            self.emit(Op::Geometry(k, dst, bases, ty.size as usize), dst, width, stable);
        } else {
            for j in 0..n {
                self.eval(Kernel::Intrinsic(k, ty.scalar), dst + j, bases.map(|base| base + j), args.len())
            }
        }
        Ok(dst)
    }
}
