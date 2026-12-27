use crate::{
    Action, ActionOp, AwaitBranch, AwaitSite, BinaryOp, Builtin, EachOp, Overlap, TimerTarget, UnaryOp, Value,
};

use super::{Codegen, CpsContext, CpsWorkItem, MAX_LOCALS, Result, Scope, error};
use crate::libraries::FunctionKind;
use crate::syntax::{Expr as Ast, Location, LoomType, Stmt, contains_await};

const MAX_GENERATED_ACTIONS: usize = 4096;

fn here() -> Location {
    Location::default()
}

pub(super) fn needs_cps(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_needs_cps)
}

fn stmt_needs_cps(s: &Stmt) -> bool {
    match s {
        Stmt::Await { .. }
        | Stmt::ForEach { .. }
        | Stmt::TryCatch { .. }
        | Stmt::CallAction { .. }
        | Stmt::Return(..) => true,
        Stmt::Local { value: e, .. }
        | Stmt::Assign(_, e, _)
        | Stmt::Compound(_, _, e, _)
        | Stmt::Append(_, e, _)
        | Stmt::Remove(_, e, _) => contains_await(e),
        Stmt::SetIndex(_, i, e, _) => contains_await(i) || contains_await(e),
        Stmt::SetField(_, i, _, e, _) => i.as_ref().is_some_and(contains_await) || contains_await(e),
        Stmt::Emit(_, args, _) | Stmt::Host(_, args, _) => args.iter().any(contains_await),
        Stmt::Animate(_, inner) => needs_cps(inner),
        Stmt::IfElse(c, t, o) => contains_await(c) || needs_cps(t) || needs_cps(o),
        Stmt::Timer { key, delay, body, .. } => {
            contains_await(delay) || key.as_ref().is_some_and(contains_await) || needs_cps(body)
        }
        Stmt::Toggle(..) | Stmt::CancelTimer(..) => false,
    }
}

fn uses_v7(action: &Action) -> bool {
    fn visit(ops: &[ActionOp]) -> bool {
        ops.iter().any(|op| match op {
            ActionOp::AwaitHost { .. } | ActionOp::AwaitGroup { .. } | ActionOp::Jump { .. } => true,
            ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => visit(ops),
            ActionOp::IfElse { then, otherwise, .. } => visit(then) || visit(otherwise),
            _ => false,
        })
    }
    action.overlap != Overlap::Together || visit(&action.ops)
}

fn writes_local(op: &ActionOp) -> bool {
    match op {
        ActionOp::SetLocal { .. } => true,
        ActionOp::Animate { ops, .. } => ops.iter().any(writes_local),
        ActionOp::IfElse { then, otherwise, .. } => then.iter().any(writes_local) || otherwise.iter().any(writes_local),
        _ => false,
    }
}

fn make_action(ops: Vec<ActionOp>, anim_duration: i32, overlap: Overlap) -> Action {
    if anim_duration > 0 && !ops.is_empty() {
        if ops.len() == 1 && matches!(ops[0], ActionOp::Jump { .. }) {
            return Action { ops, overlap };
        }
        return Action { ops: vec![ActionOp::Animate { duration: anim_duration, curve: None, ops }], overlap };
    }
    Action { ops, overlap }
}

fn stmts(prefix: Vec<Stmt>, last: Stmt) -> Vec<Stmt> {
    let mut out = prefix;
    out.push(last);
    out
}

impl Codegen<'_> {
    fn next_temp(&mut self, prefix: &str) -> String {
        let n = self.async_temp_counter;
        self.async_temp_counter += 1;
        format!("${prefix}{n}")
    }

    fn lower_operands(&mut self, operands: &[Ast]) -> Result<(Vec<Stmt>, Vec<Ast>)> {
        let Some(last_await) = operands.iter().rposition(contains_await) else {
            return Ok((vec![], operands.to_vec()));
        };
        let mut steps = Vec::new();
        let mut values = Vec::new();
        for (index, operand) in operands.iter().enumerate() {
            let (prelude, value) = self.lower_expr(operand)?;
            steps.extend(prelude);
            if index < last_await {
                match &value {
                    Ast::Literal(_) | Ast::EnumCase(_) => values.push(value),
                    Ast::Ident(name, _) if name.starts_with('$') => values.push(value),
                    _ => {
                        let temporary = self.next_temp("operand");
                        self.lowered_expressions.insert(temporary.clone(), operand.clone());
                        steps.push(Stmt::Local {
                            name: temporary.clone(),
                            value,
                            mutable: false,
                            loc: here(),
                            declared: None,
                        });
                        values.push(Ast::Ident(temporary, here()));
                    }
                }
            } else {
                values.push(value);
            }
        }
        Ok((steps, values))
    }

    fn lower_await_arguments(
        &mut self,
        args: &[Ast],
        timeout: Option<&Ast>,
    ) -> Result<(Vec<Stmt>, Vec<Ast>, Option<Ast>)> {
        let Some(timeout) = timeout else {
            let (steps, values) = self.lower_operands(args)?;
            return Ok((steps, values, None));
        };
        let mut all = args.to_vec();
        all.push(timeout.clone());
        let (steps, mut values) = self.lower_operands(&all)?;
        let last = values.pop();
        Ok((steps, values, last))
    }

    fn lower_expr(&mut self, e: &Ast) -> Result<(Vec<Stmt>, Ast)> {
        if !contains_await(e) {
            return Ok((vec![], e.clone()));
        }
        match e {
            Ast::Await { name, args, timeout, loc } => {
                let (mut pre, args, timeout) = self.lower_await_arguments(args, timeout.as_deref())?;
                let tmp = self.next_temp("aw");
                let call = Ast::Await { name: name.clone(), args, timeout: timeout.map(Box::new), loc: *loc };
                pre.push(Stmt::Local { name: tmp.clone(), value: call, mutable: false, loc: *loc, declared: None });
                Ok((pre, Ast::Ident(tmp, *loc)))
            }
            Ast::Binary(op, a, b)
                if matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Coalesce) && contains_await(b) =>
            {
                let (mut pre, a) = self.lower_expr(a)?;
                let tmp = self.next_temp("sc");
                self.lowered_expressions.insert(tmp.clone(), e.clone());
                pre.push(Stmt::Local { name: tmp.clone(), value: a, mutable: true, loc: here(), declared: None });
                let id = || Ast::Ident(tmp.clone(), here());
                let cond = match op {
                    BinaryOp::And => id(),
                    BinaryOp::Or => Ast::Unary(UnaryOp::Not, Box::new(id())),
                    _ => Ast::Binary(BinaryOp::Eq, Box::new(id()), Box::new(Ast::Literal(Value::Null))),
                };
                pre.push(Stmt::IfElse(cond, vec![Stmt::Assign(tmp.clone(), (**b).clone(), here())], vec![]));
                Ok((pre, id()))
            }
            Ast::Ternary(c, a, b) if contains_await(a) || contains_await(b) => {
                let (mut pre, c) = self.lower_expr(c)?;
                let tmp = self.next_temp("sc");
                pre.push(Stmt::Local {
                    name: tmp.clone(),
                    value: Ast::Literal(Value::Null),
                    mutable: true,
                    loc: here(),
                    declared: None,
                });
                pre.push(Stmt::IfElse(
                    c,
                    vec![Stmt::Assign(tmp.clone(), (**a).clone(), here())],
                    vec![Stmt::Assign(tmp.clone(), (**b).clone(), here())],
                ));
                Ok((pre, Ast::Ident(tmp, here())))
            }
            Ast::Lambda(_, _, loc) => Err(error("await is not allowed inside a lambda", Some(*loc))),
            Ast::Unary(op, x) => {
                let (p, x) = self.lower_expr(x)?;
                Ok((p, Ast::Unary(*op, Box::new(x))))
            }
            Ast::Binary(op, a, b) => {
                let (steps, mut v) = self.lower_operands(&[(**a).clone(), (**b).clone()])?;
                let b = v.pop().unwrap_or(Ast::Literal(Value::Null));
                let a = v.pop().unwrap_or(Ast::Literal(Value::Null));
                Ok((steps, Ast::Binary(*op, Box::new(a), Box::new(b))))
            }
            Ast::Ternary(c, a, b) => {
                let (p, c) = self.lower_expr(c)?;
                Ok((p, Ast::Ternary(Box::new(c), a.clone(), b.clone())))
            }
            Ast::Field(base, name, l) => {
                let (p, base) = self.lower_expr(base)?;
                Ok((p, Ast::Field(Box::new(base), name.clone(), *l)))
            }
            Ast::Index(base, idx) => {
                let (steps, mut v) = self.lower_operands(&[(**base).clone(), (**idx).clone()])?;
                let idx = v.pop().unwrap_or(Ast::Literal(Value::Null));
                let base = v.pop().unwrap_or(Ast::Literal(Value::Null));
                Ok((steps, Ast::Index(Box::new(base), Box::new(idx))))
            }
            Ast::Interpolation(parts) => {
                let (steps, values) = self.lower_operands(parts)?;
                Ok((steps, Ast::Interpolation(values)))
            }
            Ast::List(items) => {
                let (steps, values) = self.lower_operands(items)?;
                Ok((steps, Ast::List(values)))
            }
            Ast::Record(fields) => {
                let operands: Vec<Ast> = fields.iter().map(|f| f.1.clone()).collect();
                let (steps, values) = self.lower_operands(&operands)?;
                Ok((steps, Ast::Record(fields.iter().map(|f| f.0.clone()).zip(values).collect())))
            }
            Ast::Call(name, args, loc) => {
                let (steps, values) = self.lower_operands(args)?;
                Ok((steps, Ast::Call(name.clone(), values, *loc)))
            }
            Ast::Literal(_) | Ast::Ident(..) | Ast::Binding(..) | Ast::EnumCase(_) => Ok((vec![], e.clone())),
        }
    }

    fn is_await_group(&self, name: &str) -> bool {
        (name == "all" || name == "race") && !self.resolved_action_functions.contains_key(name)
    }

    fn await_group(
        &mut self,
        name: &str,
        args: &[Ast],
        timeout: Option<&Ast>,
        result: i32,
        resume: i32,
        scope: &Scope,
        context: CpsContext,
        loc: Location,
    ) -> Result<ActionOp> {
        if !(2..=8).contains(&args.len()) {
            return Err(error(format!("await {name} takes two to eight library async calls"), Some(loc)));
        }
        let mut branches = Vec::new();
        let mut waits = true;
        for branch in args {
            let Ast::Call(function, call_args, call_loc) = branch else {
                return Err(error(format!("expected a library async call in await {name}"), Some(loc)));
            };
            if !function.contains('.') || call_args.iter().any(contains_await) {
                return Err(error(format!("expected a library async call in await {name}"), Some(loc)));
            }
            self.note_call(function, call_args, FunctionKind::Async, None, scope, *call_loc);
            let index =
                self.host_function(function, call_args.len(), FunctionKind::Async, *call_loc, scope.module())?;
            let args = call_args.iter().map(|a| self.expr_ref(a, scope)).collect::<Result<Vec<_>>>()?;
            branches.push(AwaitBranch { function: index, args });
            waits &= self.waits(function);
        }
        let timeout = match timeout {
            Some(t) => self.expr_ref(t, scope)?,
            None => -1,
        };
        let site = AwaitSite {
            timeout,
            waits,
            result_local: result,
            resume,
            catch_local: context.catch_local,
            on_error: context.catch_action,
        };
        Ok(ActionOp::AwaitGroup { race: name == "race", branches, site })
    }

    fn waits(&self, function: &str) -> bool {
        self.libraries.function(function).is_some_and(|f| f.waits)
    }

    fn reserve_action(&mut self) -> Result<i32> {
        if self.generated_action_count >= MAX_GENERATED_ACTIONS {
            return Err(error(format!("more than {MAX_GENERATED_ACTIONS} generated actions"), None));
        }
        self.generated_action_count += 1;
        self.actions.push(Action { ops: vec![], overlap: Overlap::Together });
        Ok(self.actions.len() as i32 - 1)
    }

    fn add_cps_action(&mut self, ops: Vec<ActionOp>, anim_duration: i32) -> Result<i32> {
        let action = self.reserve_action()?;
        self.actions[action as usize] = make_action(ops, anim_duration, Overlap::Together);
        Ok(action)
    }

    fn enqueue_action(&mut self, statements: &[Stmt], scope: &Scope, context: CpsContext) -> Result<i32> {
        let action = self.reserve_action()?;
        self.pending_cps.push(CpsWorkItem { action, statements: statements.to_vec(), scope: scope.clone(), context });
        Ok(action)
    }

    pub(super) fn compile_async_action(&mut self, stmts: &[Stmt], scope: &Scope, exclusive: bool) -> Result<i32> {
        let entry = self.enqueue_action(stmts, scope, CpsContext::new())?;
        while let Some(item) = self.pending_cps.pop() {
            let ops = self.compile_cps_raw(&item.statements, &item.scope, item.context)?;
            let duration = item.context.anim_duration;
            let overlap = if item.action == entry && exclusive { Overlap::Exclusive } else { Overlap::Together };
            let action = make_action(ops.clone(), duration, overlap);
            if item.action == entry && !uses_v7(&action) && ops.iter().any(writes_local) {
                let body = self.add_cps_action(ops, duration)?;
                self.actions[entry as usize] =
                    Action { ops: vec![ActionOp::Jump { action: body }], overlap: Overlap::Together };
            } else {
                self.actions[item.action as usize] = action;
            }
        }
        Ok(entry)
    }

    fn compile_tail(&mut self, tail: &[Stmt], scope: &Scope, ctx: CpsContext) -> Result<i32> {
        if tail.is_empty() {
            return Ok(ctx.next_action);
        }
        self.enqueue_action(tail, scope, ctx)
    }

    fn compile_lowered(
        &mut self,
        steps: Vec<Stmt>,
        scope: &Scope,
        tail: &[Stmt],
        ctx: CpsContext,
    ) -> Result<Vec<ActionOp>> {
        let mut inner = ctx;
        inner.next_action = self.compile_tail(tail, scope, ctx)?;
        self.compile_cps_raw(&steps, &scope.child(), inner)
    }

    fn compile_lowered_local(
        &mut self,
        name: &str,
        mutable: bool,
        declared: Option<&LoomType>,
        steps: Vec<Stmt>,
        value: Ast,
        scope: &Scope,
        tail: &[Stmt],
        ctx: CpsContext,
        loc: Location,
    ) -> Result<Vec<ActionOp>> {
        if scope.local_count() >= MAX_LOCALS {
            return Err(error(format!("more than {MAX_LOCALS} locals in scope"), Some(loc)));
        }
        let after = scope.child();
        after.bind_local(name, mutable);
        if !mutable { after.mark_let(name); }
        if let Some(ty) = declared { after.set_type(name, Some(ty.clone())); }
        let mut inner = ctx;
        inner.next_action = self.compile_tail(tail, &after, ctx)?;
        let working = scope.child();
        let destination = self.next_temp("result");
        working.bind_local(&destination, true);
        let body = stmts(steps, Stmt::Assign(destination, value, loc));
        self.compile_cps_raw(&body, &working, inner)
    }

    fn locals_error(loc: Location) -> crate::CompileError {
        error(format!("more than {MAX_LOCALS} locals in scope"), Some(loc))
    }

    pub(super) fn timed_ops(&mut self, body: &[Stmt], scope: &Scope, ctx: CpsContext) -> Result<Vec<ActionOp>> {
        let timed = CpsContext { helper_depth: ctx.helper_depth, in_timer: true, ..CpsContext::new() };
        if needs_cps(body) {
            Ok(vec![ActionOp::Jump { action: self.enqueue_action(body, &scope.child(), timed)? }])
        } else {
            self.compile_cps_raw(body, &scope.child(), timed)
        }
    }

    fn compile_cps_raw(&mut self, statements: &[Stmt], scope: &Scope, ctx: CpsContext) -> Result<Vec<ActionOp>> {
        let mut ops = Vec::new();
        let mut scope = scope.clone();
        let mut rest = statements;
        while let Some((s, tail)) = rest.split_first() {
            rest = tail;
            match s {
                Stmt::Local { value: Ast::Await { loc, .. }, .. } | Stmt::Await { loc, .. } if ctx.in_timer => {
                    return Err(error("await is not allowed in a timer", Some(*loc)));
                }
                Stmt::Local {
                    name,
                    value: Ast::Await { name: function, args, timeout, loc: call_loc },
                    mutable,
                    loc,
                    declared,
                } => {
                    if let Some(declared) = declared {
                        self.validate_type(declared, Some(*loc), &Default::default())?;
                    }
                    if args.iter().any(contains_await) || timeout.as_deref().is_some_and(contains_await) {
                        let (pre, args, timeout) = self.lower_await_arguments(args, timeout.as_deref())?;
                        let call =
                            Ast::Await { name: function.clone(), args, timeout: timeout.map(Box::new), loc: *call_loc };
                        ops.extend(self.compile_lowered_local(name, *mutable, declared.as_ref(), pre, call, &scope, tail, ctx, *loc)?);
                        return Ok(ops);
                    }
                    if scope.local_count() >= MAX_LOCALS {
                        return Err(Self::locals_error(*loc));
                    }
                    let inner = scope.child();
                    let result = inner.local_count();
                    inner.bind_local(name, *mutable);
                    if !mutable { inner.mark_let(name); }
                    if let Some(declared) = declared {
                        inner.set_type(name, Some(declared.clone()));
                    }
                    let timeout = timeout.as_deref();
                    if self.is_await_group(function) {
                        let resume = self.compile_tail(tail, &inner, ctx)?;
                        ops.push(self.await_group(function, args, timeout, result, resume, &scope, ctx, *call_loc)?);
                        return Ok(ops);
                    }
                    if function.contains('.') {
                        ops.push(
                            self.await_host(function, args, timeout, result, tail, &scope, &inner, ctx, *call_loc)?,
                        );
                        return Ok(ops);
                    }
                    if timeout.is_some() {
                        return Err(error("timeout: applies to library async functions", Some(*call_loc)));
                    }
                    ops.extend(
                        self.inline_action_call(function, args, result, &inner, tail, &scope, ctx, *call_loc, true)?,
                    );
                    return Ok(ops);
                }
                Stmt::Await { name: function, args, timeout, loc } => {
                    if args.iter().any(contains_await) || timeout.as_ref().is_some_and(contains_await) {
                        let (pre, args, timeout) = self.lower_await_arguments(args, timeout.as_ref())?;
                        let call = Stmt::Await { name: function.clone(), args, timeout, loc: *loc };
                        ops.extend(self.compile_lowered(stmts(pre, call), &scope, tail, ctx)?);
                        return Ok(ops);
                    }
                    if self.is_await_group(function) {
                        let resume = self.compile_tail(tail, &scope, ctx)?;
                        ops.push(self.await_group(function, args, timeout.as_ref(), -1, resume, &scope, ctx, *loc)?);
                        return Ok(ops);
                    }
                    if function.contains('.') {
                        ops.push(self.await_host(
                            function,
                            args,
                            timeout.as_ref(),
                            -1,
                            tail,
                            &scope,
                            &scope,
                            ctx,
                            *loc,
                        )?);
                        return Ok(ops);
                    }
                    if timeout.is_some() {
                        return Err(error("timeout: applies to library async functions", Some(*loc)));
                    }
                    ops.extend(self.inline_action_call(function, args, -1, &scope, tail, &scope, ctx, *loc, true)?);
                    return Ok(ops);
                }
                Stmt::CallAction { name, args, loc } => {
                    if args.iter().any(contains_await) {
                        let (pre, args) = self.lower_operands(args)?;
                        let call = Stmt::CallAction { name: name.clone(), args, loc: *loc };
                        ops.extend(self.compile_lowered(stmts(pre, call), &scope, tail, ctx)?);
                        return Ok(ops);
                    }
                    ops.extend(self.inline_action_call(name, args, -1, &scope, tail, &scope, ctx, *loc, false)?);
                    return Ok(ops);
                }
                Stmt::Return(value, loc) => {
                    if let Some(e) = value {
                        if ctx.helper_depth == 0 {
                            return Err(error("only functions can return a value", Some(*loc)));
                        }
                        if contains_await(e) {
                            let (pre, e) = self.lower_expr(e)?;
                            let body = stmts(pre, Stmt::Return(Some(e), *loc));
                            ops.extend(self.compile_cps_raw(&body, &scope, ctx)?);
                            return Ok(ops);
                        }
                        if ctx.return_local >= 0 {
                            ops.push(ActionOp::SetLocal { index: ctx.return_local, expr: self.expr_ref(e, &scope)? });
                        }
                    }
                    if ctx.return_target >= 0 {
                        ops.push(ActionOp::Jump { action: ctx.return_target });
                    }
                    return Ok(ops);
                }
                Stmt::Local { name, value, mutable, loc, declared } => {
                    if let Some(declared) = declared {
                        self.validate_type(declared, Some(*loc), &Default::default())?;
                        if !contains_await(value) {
                            self.require_type(value, declared, &scope, Some(*loc), 0)?;
                        }
                    }
                    if let Some((expression, closure_scope)) = self.closure(value, &scope) {
                        if *mutable {
                            return Err(error("a closure needs an immutable let binding", Some(*loc)));
                        }
                        let inner = scope.child();
                        inner.set_param(name, expression, closure_scope);
                        inner.mark_let(name);
                        scope = inner;
                        continue;
                    }
                    if contains_await(value) {
                        let (pre, value) = self.lower_expr(value)?;
                        ops.extend(self.compile_lowered_local(name, *mutable, declared.as_ref(), pre, value, &scope, tail, ctx, *loc)?);
                        return Ok(ops);
                    }
                    if scope.local_count() >= MAX_LOCALS {
                        return Err(Self::locals_error(*loc));
                    }
                    ops.push(ActionOp::SetLocal { index: scope.local_count(), expr: self.expr_ref(value, &scope)? });
                    let inner = scope.child();
                    inner.bind_local(name, *mutable);
                    if !mutable && loc.line > 0 { inner.mark_let(name); }
                    let ty = match declared {
                        Some(t) => Some(t.clone()),
                        None if self.checks_types() => {
                            let original = self.lowered_expressions.get(name).unwrap_or(value);
                            Some(self.inferred_local_type(original, *mutable, &scope))
                        }
                        None => None,
                    };
                    if ty.is_some() {
                        inner.set_type(name, ty);
                    }
                    scope = inner;
                }
                Stmt::Timer { kind, key, delay, binding, body, loc } => {
                    if contains_await(delay) || key.as_ref().is_some_and(contains_await) {
                        return Err(error("await is not allowed in a timer", Some(*loc)));
                    }
                    let slot = scope.local_count();
                    let (op, next) =
                        self.timer_operation(*kind, key.as_ref(), delay, binding, body, &scope, Some(ctx), *loc)?;
                    scope = next;
                    if let ActionOp::Timer { kind, key, delay, target: TimerTarget::Bind, ops: inner } = op {
                        ops.push(ActionOp::SetLocal {
                            index: slot,
                            expr: self.expr_ref(&Ast::Literal(Value::Null), &scope)?,
                        });
                        ops.push(ActionOp::Timer { kind, key, delay, target: TimerTarget::Local(slot), ops: inner });
                    } else {
                        ops.push(op);
                    }
                }
                Stmt::CancelTimer(name, loc) => {
                    ops.push(ActionOp::CancelTimer { expr: self.expr_ref(&Ast::Ident(name.clone(), *loc), &scope)? });
                }
                Stmt::Assign(name, e, loc) => {
                    if !scope.declares_let(name) && let Some(ty) = self.target_type(name, &scope) {
                        self.require_type(e, ty, &scope, Some(*loc), 0)?;
                    }
                    if contains_await(e) {
                        let (pre, e) = self.lower_expr(e)?;
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::Assign(name.clone(), e, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    self.note_parameter(e, name, false, &scope);
                    ops.push(self.assignment(name, e, &scope, *loc)?);
                }
                Stmt::Compound(name, op, e, loc) => {
                    let combined = Ast::Binary(*op, Box::new(Ast::Ident(name.clone(), *loc)), Box::new(e.clone()));
                    if contains_await(e) {
                        let (pre, e) = self.lower_expr(&combined)?;
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::Assign(name.clone(), e, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    ops.push(self.assignment(name, &combined, &scope, *loc)?);
                }
                Stmt::Toggle(name, loc) => ops.push(ActionOp::Toggle { slot: self.changed_slot(name, *loc, &scope)? }),
                Stmt::Append(name, e, loc) => {
                    if contains_await(e) {
                        let (pre, e) = self.lower_expr(e)?;
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::Append(name.clone(), e, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    self.note_parameter(e, name, true, &scope);
                    let slot = self.changed_slot(name, *loc, &scope)?;
                    ops.push(ActionOp::Append { slot, expr: self.expr_ref(e, &scope)? });
                }
                Stmt::Remove(name, e, loc) => {
                    if contains_await(e) {
                        let (pre, e) = self.lower_expr(e)?;
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::Remove(name.clone(), e, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    let slot = self.changed_slot(name, *loc, &scope)?;
                    ops.push(ActionOp::Remove { slot, index: self.expr_ref(e, &scope)? });
                }
                Stmt::SetIndex(name, i, e, loc) => {
                    if contains_await(i) || contains_await(e) {
                        let (pre, mut v) = self.lower_operands(&[i.clone(), e.clone()])?;
                        let e = v.pop().unwrap_or(Ast::Literal(Value::Null));
                        let i = v.pop().unwrap_or(Ast::Literal(Value::Null));
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::SetIndex(name.clone(), i, e, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    let slot = self.changed_slot(name, *loc, &scope)?;
                    let index = self.expr_ref(i, &scope)?;
                    ops.push(ActionOp::SetIndex { slot, index, expr: self.expr_ref(e, &scope)? });
                }
                Stmt::SetField(name, i, f, e, loc) => {
                    if i.as_ref().is_some_and(contains_await) || contains_await(e) {
                        let operands: Vec<_> = i.iter().chain(std::iter::once(e)).cloned().collect();
                        let (pre, mut values) = self.lower_operands(&operands)?;
                        let e = values.pop().expect("field value");
                        let set = Stmt::SetField(name.clone(), values.pop(), f.clone(), e, *loc);
                        ops.extend(self.compile_lowered(stmts(pre, set), &scope, tail, ctx)?);
                        return Ok(ops);
                    }
                    let slot = self.changed_slot(name, *loc, &scope)?;
                    let index = self.field_index_ref(i.as_ref(), &scope)?;
                    ops.push(ActionOp::SetField {
                        slot,
                        index,
                        field: f.as_str().into(),
                        expr: self.expr_ref(e, &scope)?,
                    });
                }
                Stmt::Emit(name, args, loc) => {
                    if args.iter().any(contains_await) {
                        let (pre, args) = self.lower_operands(args)?;
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::Emit(name.clone(), args, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    self.note_event(name, args, &scope, *loc);
                    let args = args.iter().map(|a| self.expr_ref(a, &scope)).collect::<Result<Vec<_>>>()?;
                    ops.push(ActionOp::Emit { name: name.as_str().into(), args });
                }
                Stmt::Host(name, args, loc) => {
                    if args.iter().any(contains_await) {
                        let (pre, args) = self.lower_operands(args)?;
                        ops.extend(self.compile_lowered(
                            stmts(pre, Stmt::Host(name.clone(), args, *loc)),
                            &scope,
                            tail,
                            ctx,
                        )?);
                        return Ok(ops);
                    }
                    self.note_call(name, args, FunctionKind::Action, None, &scope, *loc);
                    let function = self.host_function(name, args.len(), FunctionKind::Action, *loc, 0)?;
                    let args = args.iter().map(|a| self.expr_ref(a, &scope)).collect::<Result<Vec<_>>>()?;
                    ops.push(ActionOp::Host { function, args });
                }
                Stmt::IfElse(cond, then, otherwise) => {
                    if contains_await(cond) {
                        let (pre, cond) = self.lower_expr(cond)?;
                        let branch = Stmt::IfElse(cond, then.clone(), otherwise.clone());
                        ops.extend(self.compile_lowered(stmts(pre, branch), &scope, tail, ctx)?);
                        return Ok(ops);
                    }
                    if self.unrolling > 0 && let Some(value) = self.constant(cond, &scope)? {
                        let selected = if value.is_truthy() { then } else { otherwise };
                        let leaves = needs_cps(selected);
                        let mut branch = ctx;
                        branch.next_action = if leaves { self.compile_tail(tail, &scope, ctx)? } else { -1 };
                        ops.extend(self.compile_cps_raw(selected, &scope.child(), branch)?);
                        if leaves {
                            return Ok(ops);
                        }
                    } else if !needs_cps(then) && !needs_cps(otherwise) {
                        let mut inline = ctx;
                        inline.next_action = -1;
                        let then = self.compile_cps_raw(then, &scope.child(), inline)?;
                        let otherwise = self.compile_cps_raw(otherwise, &scope.child(), inline)?;
                        ops.push(ActionOp::IfElse { cond: self.expr_ref(cond, &scope)?, then, otherwise });
                    } else {
                        let join = self.compile_tail(tail, &scope, ctx)?;
                        let mut branch = ctx;
                        branch.next_action = join;
                        let then = self.compile_cps_raw(then, &scope.child(), branch)?;
                        let otherwise = self.compile_cps_raw(otherwise, &scope.child(), branch)?;
                        ops.push(ActionOp::IfElse { cond: self.expr_ref(cond, &scope)?, then, otherwise });
                        return Ok(ops);
                    }
                }
                Stmt::ForEach { item, index, items, body, loc } => {
                    if contains_await(items) {
                        let (pre, items) = self.lower_expr(items)?;
                        let each = Stmt::ForEach {
                            item: item.clone(),
                            index: index.clone(),
                            items,
                            body: body.clone(),
                            loc: *loc,
                        };
                        ops.extend(self.compile_lowered(stmts(pre, each), &scope, tail, ctx)?);
                        return Ok(ops);
                    }
                    ops.extend(self.for_each_action(item, index.as_deref(), items, body, &scope, tail, ctx, *loc)?);
                    return Ok(ops);
                }
                Stmt::TryCatch { body, error: name, catch_body, loc } => {
                    let after = self.compile_tail(tail, &scope, ctx)?;
                    let catch_scope = scope.child();
                    let mut catch_local = -1;
                    if let Some(name) = name {
                        if catch_scope.local_count() >= MAX_LOCALS {
                            return Err(Self::locals_error(*loc));
                        }
                        catch_local = catch_scope.local_count();
                        catch_scope.bind_local(name, false);
            catch_scope.mark_let(name);
                    }
                    let mut catch_ctx = ctx;
                    catch_ctx.next_action = after;
                    let catch_action = self.enqueue_action(catch_body, &catch_scope, catch_ctx)?;
                    let mut try_ctx = ctx;
                    try_ctx.next_action = after;
                    try_ctx.catch_action = catch_action;
                    try_ctx.catch_local = catch_local;
                    ops.extend(self.compile_cps_raw(body, &scope.child(), try_ctx)?);
                    return Ok(ops);
                }
                Stmt::Animate(duration, inner) => {
                    let ms = (duration * 1000.0).clamp(0.0, 60_000.0) as i32;
                    if !needs_cps(inner) {
                        let mut inline = ctx;
                        inline.next_action = -1;
                        let inner = self.compile_cps_raw(inner, &scope.child(), inline)?;
                        ops.push(ActionOp::Animate { duration: ms, curve: None, ops: inner });
                    } else {
                        let after = self.compile_tail(tail, &scope, ctx)?;
                        let mut anim = ctx;
                        anim.next_action = after;
                        anim.anim_duration = ms;
                        let entry = self.enqueue_action(inner, &scope.child(), anim)?;
                        ops.push(ActionOp::Jump { action: entry });
                        return Ok(ops);
                    }
                }
            }
        }
        if ctx.next_action >= 0 {
            ops.push(ActionOp::Jump { action: ctx.next_action });
        }
        Ok(ops)
    }

    fn assignment(&mut self, name: &str, e: &Ast, scope: &Scope, loc: Location) -> Result<ActionOp> {
        if let Some(local) = scope.lookup_mutable(name) {
            return Ok(ActionOp::SetLocal { index: local, expr: self.expr_ref(e, scope)? });
        }
        if scope.lookup_local(name).is_some() && !self.slots.contains_key(name) {
            return Err(error(format!("{name} is a let; declare it with var to change it"), Some(loc)));
        }
        let slot = self.slot(name, loc, scope)?;
        Ok(ActionOp::Set { slot, expr: self.expr_ref(e, scope)? })
    }

    fn await_host(
        &mut self,
        function: &str,
        args: &[Ast],
        timeout: Option<&Ast>,
        result: i32,
        tail: &[Stmt],
        scope: &Scope,
        after: &Scope,
        ctx: CpsContext,
        loc: Location,
    ) -> Result<ActionOp> {
        let waits = self.waits(function);
        self.note_call(function, args, FunctionKind::Async, None, scope, loc);
        let function = self.host_function(function, args.len(), FunctionKind::Async, loc, scope.module())?;
        let args = args.iter().map(|a| self.expr_ref(a, scope)).collect::<Result<Vec<_>>>()?;
        let timeout = match timeout {
            Some(t) => self.expr_ref(t, scope)?,
            None => -1,
        };
        let resume = self.compile_tail(tail, after, ctx)?;
        let site = AwaitSite {
            timeout,
            waits,
            result_local: result,
            resume,
            catch_local: ctx.catch_local,
            on_error: ctx.catch_action,
        };
        Ok(ActionOp::AwaitHost { function, args, site })
    }

    fn for_each_action(
        &mut self,
        item: &str,
        index: Option<&str>,
        items: &Ast,
        body: &[Stmt],
        scope: &Scope,
        tail: &[Stmt],
        ctx: CpsContext,
        loc: Location,
    ) -> Result<Vec<ActionOp>> {
        let needed = if index.is_none() { 3 } else { 4 };
        if scope.local_count() + needed > MAX_LOCALS {
            return Err(Self::locals_error(loc));
        }
        let after = self.compile_tail(tail, scope, ctx)?;
        let loop_scope = scope.child();
        let list_name = self.next_temp("list");
        let idx_name = self.next_temp("idx");
        let list_slot = loop_scope.local_count();
        loop_scope.bind_local(&list_name, false);
        let idx_slot = loop_scope.local_count();
        loop_scope.bind_local(&idx_name, true);
        let item_slot = loop_scope.local_count();
        loop_scope.bind_local(item, false);
            loop_scope.mark_let(item);
        let mut index_slot = -1;
        if let Some(index) = index {
            index_slot = loop_scope.local_count();
            loop_scope.bind_local(index, false);
            loop_scope.mark_let(index);
        }
        let header = self.reserve_action()?;
        let ident = |name: &str| Box::new(Ast::Ident(name.to_owned(), loc));
        let increment = self.expr_ref(
            &Ast::Binary(BinaryOp::Add, ident(&idx_name), Box::new(Ast::Literal(Value::Int(1)))),
            &loop_scope,
        )?;
        let step = self.add_cps_action(
            vec![ActionOp::SetLocal { index: idx_slot, expr: increment }, ActionOp::Jump { action: header }],
            ctx.anim_duration,
        )?;
        let mut body_ctx = ctx;
        body_ctx.next_action = step;
        let body_ops = self.compile_cps_raw(body, &loop_scope.child(), body_ctx)?;
        let count = Ast::Call("count".into(), vec![Ast::Ident(list_name.clone(), loc)], loc);
        let condition = self.expr_ref(&Ast::Binary(BinaryOp::Lt, ident(&idx_name), Box::new(count)), &loop_scope)?;
        let element = self.expr_ref(&Ast::Index(ident(&list_name), ident(&idx_name)), &loop_scope)?;
        let mut enter = vec![ActionOp::SetLocal { index: item_slot, expr: element }];
        if index_slot >= 0 {
            enter.push(ActionOp::SetLocal {
                index: index_slot,
                expr: self.expr_ref(&Ast::Ident(idx_name.clone(), loc), &loop_scope)?,
            });
        }
        enter.extend(body_ops);
        let exit = if after >= 0 { vec![ActionOp::Jump { action: after }] } else { vec![] };
        self.actions[header as usize] = make_action(
            vec![ActionOp::IfElse { cond: condition, then: enter, otherwise: exit }],
            ctx.anim_duration,
            Overlap::Together,
        );
        Ok(vec![
            ActionOp::SetLocal {
                index: list_slot,
                expr: self.expr_ref(&Ast::Call("$entries".into(), vec![items.clone()], loc), scope)?,
            },
            ActionOp::SetLocal { index: idx_slot, expr: self.expr_ref(&Ast::Literal(Value::Int(0)), scope)? },
            ActionOp::Jump { action: header },
        ])
    }

    fn inline_action_call(
        &mut self,
        name: &str,
        args: &[Ast],
        result: i32,
        after_scope: &Scope,
        tail: &[Stmt],
        caller: &Scope,
        ctx: CpsContext,
        loc: Location,
        awaited: bool,
    ) -> Result<Vec<ActionOp>> {
        let Some(af) = self.resolved_action_functions.get(name).cloned() else {
            if self.user_functions.contains_key(name) || Builtin::named(name).is_some() || EachOp::named(name).is_some()
            {
                let message = if awaited {
                    format!("{name} is not async; remove `await`")
                } else {
                    format!("{name} returns a value; use it in an expression")
                };
                return Err(error(message, Some(loc)));
            }
            return Err(error(format!("unknown function {name}"), Some(loc)));
        };
        if af.is_async && !awaited {
            return Err(error(format!("{name} is async; call it with `await`"), Some(loc)));
        }
        if args.len() != af.params.len() {
            let plural = if af.params.len() == 1 { "" } else { "s" };
            return Err(error(format!("{name} takes {} argument{plural}", af.params.len()), Some(loc)));
        }
        if ctx.helper_depth >= 32 {
            return Err(error(format!("action function {name} expands too deeply"), Some(loc)));
        }
        let after = self.compile_tail(tail, after_scope, ctx)?;
        let mut ops = Vec::new();
        let callee = Scope::root(0);
        callee.set_local_count(after_scope.local_count());
        if result >= 0 {
            ops.push(ActionOp::SetLocal { index: result, expr: self.expr_ref(&Ast::Literal(Value::Null), caller)? });
        }
        if callee.local_count() + af.params.len() as i32 > MAX_LOCALS {
            return Err(Self::locals_error(loc));
        }
        let types = self.file.function_types.get(name).map(|t| t.parameters.clone()).unwrap_or_default();
        for (param, arg) in af.params.iter().zip(args) {
            if let Some(ty) = types.get(param) {
                self.require_type(arg, ty, caller, Some(loc), 0)?;
                callee.set_type(param, Some(ty.clone()));
            }
            ops.push(ActionOp::SetLocal { index: callee.local_count(), expr: self.expr_ref(arg, caller)? });
            callee.bind_local(param, false);
            callee.mark_let(param);
        }
        let mut callee_ctx = ctx;
        callee_ctx.next_action = after;
        callee_ctx.return_target = after;
        callee_ctx.return_local = result;
        callee_ctx.helper_depth += 1;
        if needs_cps(&af.body) {
            let body = self.enqueue_action(&af.body, &callee, callee_ctx)?;
            ops.push(ActionOp::Jump { action: body });
        } else {
            ops.extend(self.compile_cps_raw(&af.body, &callee, callee_ctx)?);
        }
        Ok(ops)
    }
}
