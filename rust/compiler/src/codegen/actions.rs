use crate::{Action, ActionOp, Overlap, TimerKind, TimerTarget, UnaryOp, Value};

use super::{Codegen, MAX_LOCALS, Result, Scope, error};
use crate::libraries::FunctionKind;
use crate::syntax::{Expr as Ast, Location, LoomType, Stmt, TimerBinding, TypeShape};

impl Codegen<'_> {
    pub(super) fn action(&mut self, stmts: &[Stmt], scope: &Scope, exclusive: bool) -> Result<i32> {
        if exclusive || super::cps::needs_cps(stmts) {
            return self.compile_async_action(stmts, scope, exclusive);
        }
        let ops = self.action_ops(stmts, scope)?;
        Ok(self.intern_action(Action { ops, overlap: Overlap::Together }))
    }

    pub(super) fn intern_action(&mut self, a: Action) -> i32 {
        let index = self.actions.len() as i32;
        if self.actions.len() < 24 {
            if let Some(i) = self.actions.iter().position(|x| *x == a) {
                return i as i32;
            }
        } else {
            for i in self.indexed_action_count..self.actions.len() {
                let existing = self.actions[i].clone();
                self.action_indices.entry(existing).or_insert(i as i32);
            }
            self.indexed_action_count = self.actions.len();
            if let Some(&i) = self.action_indices.get(&a) {
                return i;
            }
            self.action_indices.insert(a.clone(), index);
            self.indexed_action_count += 1;
        }
        self.actions.push(a);
        index
    }

    pub(super) fn changed_slot(&self, name: &str, loc: Location, scope: &Scope) -> Result<i32> {
        if scope.lookup_mutable(name).is_some() {
            return Err(error(format!("{name} is a local var here; assign it a new value with ="), Some(loc)));
        }
        self.slot(name, loc, scope)
    }

    pub(super) fn slot(&self, name: &str, l: Location, scope: &Scope) -> Result<i32> {
        if scope.declares_let(name) { return Err(error(format!("{name} is a let; declare it with var to change it"), Some(l))); }
        if let Some(bound) = bound_state(name, scope) {
            return self.slots.get(&bound).copied().ok_or_else(|| error(format!("unknown state {bound}"), Some(l)));
        }
        if let Some(item) = bound_item(name, scope) {
            return Err(error(
                format!("{name} is a part of {}: only =, a compound assignment and toggle() change it", item.state),
                Some(l),
            ));
        }
        if scope.lookup_param(name).is_some() {
            return Err(error(format!("{name} was not given a $binding, so an action cannot change it; pass $slot"), Some(l)));
        }
        match self.slots.get(name) {
            Some(&s) if scope.module() == 0 => Ok(s),
            _ => Err(error(format!("unknown state {name}"), Some(l))),
        }
    }

    fn set_item(&mut self, item: &BoundItem, value: &Ast, scope: &Scope, l: Location) -> Result<ActionOp> {
        let slot = self
            .slots
            .get(&item.state)
            .copied()
            .ok_or_else(|| error(format!("unknown state {}", item.state), Some(l)))?;
        if let Some(ty) = self.item_type(item) {
            self.require_type(value, &ty, scope, Some(l), 0)?;
        }
        let index = match &item.index {
            Some(i) => self.expr_ref(i, &item.scope)?,
            None => self.expr_ref(&Ast::Literal(Value::Null), &item.scope)?,
        };
        let expr = self.expr_ref(value, scope)?;
        Ok(match &item.field {
            Some(field) => ActionOp::SetField { slot, index, field: field.as_str().into(), expr },
            None => ActionOp::SetIndex { slot, index, expr },
        })
    }

    pub(super) fn target_type(&self, name: &str, scope: &Scope) -> Option<&LoomType> {
        self.state_type(bound_state(name, scope).as_deref().unwrap_or(name))
    }

    fn item_type(&self, item: &BoundItem) -> Option<LoomType> {
        let whole = self.state_type(&item.state)?;
        let base = match &item.index {
            Some(_) => whole.element()?.clone(),
            None => whole.clone(),
        };
        match &item.field {
            None => Some(base),
            Some(field) => match self.declaration(&base)? {
                TypeShape::Record(fields) => fields.get(field).cloned(),
                _ => None,
            },
        }
    }

    pub(super) fn action_ops(&mut self, stmts: &[Stmt], scope: &Scope) -> Result<Vec<ActionOp>> {
        self.emit_action_ops(stmts, scope, true)
    }

    pub(super) fn check_mutation(&self, statement: &Stmt, scope: &Scope) -> Result<()> {
        if self.file.state_types.is_empty() {
            return Ok(());
        }
        let target = |name: &str| self.target_type(name, scope).filter(|_| !scope.declares_let(name));
        let indexed = |ty: &LoomType, index: &Ast, loc| -> Result<Option<LoomType>> {
            if let Some(element) = ty.element() {
                return Ok(Some(element.clone()));
            }
            let Some(TypeShape::Record(fields)) = self.declaration(ty) else { return Ok(None) };
            if let Ast::Literal(Value::String(field)) = index
                && let Some(member) = fields.get(field.as_ref())
            {
                return Ok(Some(member.clone()));
            }
            Err(error(format!("use a declared field to update {ty}"), Some(loc)))
        };
        match statement {
            Stmt::Assign(name, value, loc) | Stmt::Compound(name, _, value, loc)
                if scope.lookup_mutable(name).is_none() && let Some(ty) = target(name) =>
            {
                if let Stmt::Compound(_, op, _, _) = statement {
                    let combined = Ast::Binary(*op, Box::new(Ast::Ident(name.clone(), *loc)), Box::new(value.clone()));
                    self.require_type(&combined, ty, scope, Some(*loc), 0)?;
                } else {
                    self.require_type(value, ty, scope, Some(*loc), 0)?;
                }
            }
            Stmt::Toggle(name, loc) if let Some(ty) = target(name) => {
                self.require_type(&Ast::Literal(Value::Bool(false)), ty, scope, Some(*loc), 0)?;
            }
            Stmt::Append(name, value, loc) if let Some(element) = target(name).and_then(LoomType::element) => {
                self.require_type(value, element, scope, Some(*loc), 0)?;
            }
            Stmt::SetIndex(name, index, value, loc)
                if let Some(ty) = target(name) && let Some(expected) = indexed(ty, index, *loc)? =>
            {
                self.require_type(value, &expected, scope, Some(*loc), 0)?;
            }
            Stmt::SetField(name, index, field, value, loc) if let Some(ty) = target(name) => {
                let holder = match index {
                    Some(i) => indexed(ty, i, *loc)?,
                    None => Some(ty.clone()),
                };
                let Some(holder) = holder else { return Ok(()) };
                if let LoomType::Dictionary(_, element) = holder.unwrapped() {
                    self.require_type(value, element, scope, Some(*loc), 0)?;
                } else {
                    let item = holder.element().unwrap_or(&holder);
                    if let Some(TypeShape::Record(fields)) = self.declaration(item) {
                        let expected = fields.get(field)
                            .ok_or_else(|| error(format!("unknown field {field} on {item}"), Some(*loc)))?;
                        self.require_type(value, expected, scope, Some(*loc), 0)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn emit_action_ops(&mut self, stmts: &[Stmt], scope: &Scope, check: bool) -> Result<Vec<ActionOp>> {
        self.spend(stmts.len(), None)?;
        let mut ops = Vec::new();
        let mut scope = scope.clone();
        for s in stmts {
            if check { self.check_mutation(s, &scope)?; }
            match s {
                Stmt::Local { name, value, mutable, loc, declared } => {
                    let declared = &self.linked_type(declared, &scope);
                    if let Some(declared) = declared {
                        self.validate_type(declared, Some(*loc), &Default::default())?;
                        self.require_type(value, declared, &scope, Some(*loc), 0)?;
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
                    if scope.local_count() >= MAX_LOCALS {
                        return Err(error(format!("more than {MAX_LOCALS} locals in scope"), Some(*loc)));
                    }
                    ops.push(ActionOp::Bind { expr: self.expr_ref(value, &scope)? });
                    let inner = scope.child();
                    inner.bind_local(name, *mutable);
                    if !mutable && loc.line > 0 { inner.mark_let(name); }
                    let ty = match declared {
                        Some(t) => Some(t.clone()),
                        None if self.checks_types() => Some(self.inferred_local_type(value, *mutable, &scope)),
                        None => None,
                    };
                    if ty.is_some() {
                        inner.set_type(name, ty);
                    }
                    scope = inner;
                }
                Stmt::Assign(name, e, l)
                    if scope.lookup_local(name).is_none() && bound_item(name, &scope).is_some() =>
                {
                    let item = bound_item(name, &scope).expect("matched above");
                    ops.push(self.set_item(&item, e, &scope, *l)?);
                }
                Stmt::Compound(name, op, e, l)
                    if scope.lookup_local(name).is_none() && bound_item(name, &scope).is_some() =>
                {
                    let item = bound_item(name, &scope).expect("matched above");
                    let combined = Ast::Binary(*op, Box::new(Ast::Ident(name.clone(), *l)), Box::new(e.clone()));
                    ops.push(self.set_item(&item, &combined, &scope, *l)?);
                }
                Stmt::Toggle(name, l) if bound_item(name, &scope).is_some() => {
                    let item = bound_item(name, &scope).expect("matched above");
                    let flipped = Ast::Unary(UnaryOp::Not, Box::new(Ast::Ident(name.clone(), *l)));
                    ops.push(self.set_item(&item, &flipped, &scope, *l)?);
                }
                Stmt::Assign(name, e, l) => {
                    self.note_parameter(e, name, false, &scope);
                    if let Some(local) = scope.lookup_mutable(name) {
                        ops.push(ActionOp::SetLocal { index: local, expr: self.expr_ref(e, &scope)? });
                    } else if scope.lookup_local(name).is_some() && !self.slots.contains_key(name) {
                        return Err(error(format!("{name} is a let; declare it with var to change it"), Some(*l)));
                    } else {
                        let slot = self.slot(name, *l, &scope)?;
                        ops.push(ActionOp::Set { slot, expr: self.expr_ref(e, &scope)? });
                    }
                }
                Stmt::Compound(name, op, e, l) => {
                    let combined = Ast::Binary(*op, Box::new(Ast::Ident(name.clone(), *l)), Box::new(e.clone()));
                    if let Some(local) = scope.lookup_mutable(name) {
                        ops.push(ActionOp::SetLocal { index: local, expr: self.expr_ref(&combined, &scope)? });
                    } else {
                        let slot = self.slot(name, *l, &scope)?;
                        ops.push(ActionOp::Set { slot, expr: self.expr_ref(&combined, &scope)? });
                    }
                }
                Stmt::Toggle(name, l) => {
                    ops.push(ActionOp::Toggle { slot: self.changed_slot(name, *l, &scope)? });
                }
                Stmt::Append(name, e, l) => {
                    self.note_parameter(e, name, true, &scope);
                    let slot = self.changed_slot(name, *l, &scope)?;
                    ops.push(ActionOp::Append { slot, expr: self.expr_ref(e, &scope)? });
                }
                Stmt::Remove(name, e, l) => {
                    let slot = self.changed_slot(name, *l, &scope)?;
                    ops.push(ActionOp::Remove { slot, index: self.expr_ref(e, &scope)? });
                }
                Stmt::SetIndex(name, i, e, l) => {
                    let slot = self.changed_slot(name, *l, &scope)?;
                    let index = self.expr_ref(i, &scope)?;
                    ops.push(ActionOp::SetIndex { slot, index, expr: self.expr_ref(e, &scope)? });
                }
                Stmt::SetField(name, i, f, e, l) => {
                    let slot = self.changed_slot(name, *l, &scope)?;
                    let index = self.field_index_ref(i.as_ref(), &scope)?;
                    ops.push(ActionOp::SetField {
                        slot,
                        index,
                        field: f.as_str().into(),
                        expr: self.expr_ref(e, &scope)?,
                    });
                }
                Stmt::Emit(name, args, loc) => {
                    self.note_event(name, args, &scope, *loc);
                    let args = args.iter().map(|a| self.expr_ref(a, &scope)).collect::<Result<Vec<_>>>()?;
                    ops.push(ActionOp::Emit { name: name.as_str().into(), args });
                }
                Stmt::Timer { kind, key, delay, binding, body, loc } => {
                    let (op, next) =
                        self.timer_operation(*kind, key.as_ref(), delay, binding, body, &scope, None, *loc)?;
                    ops.push(op);
                    scope = next;
                }
                Stmt::CancelTimer(name, loc) => {
                    ops.push(ActionOp::CancelTimer { expr: self.expr_ref(&Ast::Ident(name.clone(), *loc), &scope)? });
                }
                Stmt::Animate(d, inner) => {
                    let duration = (d * 1000.0).clamp(0.0, 60_000.0) as i32;
                    ops.push(ActionOp::Animate { duration, curve: None, ops: self.action_ops(inner, &scope)? });
                }
                Stmt::IfElse(c, t, o) => {
                    if self.unrolling > 0
                        && let Some(value) = self.constant(c, &scope)?
                    {
                        let branch = self.action_ops(if value.is_truthy() { t } else { o }, &scope)?;
                        if branch.iter().any(|op| {
                            matches!(op, ActionOp::Bind { .. } | ActionOp::Timer { target: TimerTarget::Bind, .. })
                        }) {
                            let cond = self.expr_ref(&Ast::Literal(Value::Bool(true)), &scope)?;
                            ops.push(ActionOp::IfElse { cond, then: branch, otherwise: Vec::new() });
                        } else {
                            ops.extend(branch);
                        }
                        continue;
                    }
                    let cond = self.expr_ref(c, &scope)?;
                    let then = self.action_ops(t, &scope)?;
                    ops.push(ActionOp::IfElse { cond, then, otherwise: self.action_ops(o, &scope)? });
                }
                Stmt::Host(name, args, l) => {
                    self.note_call(name, args, FunctionKind::Action, None, &scope, *l);
                    let function = self.host_function(name, args.len(), FunctionKind::Action, *l, scope.module())?;
                    let args = args.iter().map(|a| self.expr_ref(a, &scope)).collect::<Result<Vec<_>>>()?;
                    ops.push(ActionOp::Host { function, args });
                }
                Stmt::Await { .. }
                | Stmt::ForEach { .. }
                | Stmt::TryCatch { .. }
                | Stmt::CallAction { .. }
                | Stmt::Return(..) => {}
            }
        }
        Ok(ops)
    }

    pub(super) fn timer_operation(
        &mut self,
        kind: TimerKind,
        key: Option<&Ast>,
        delay: &Ast,
        binding: &TimerBinding,
        body: &[Stmt],
        scope: &Scope,
        context: Option<super::CpsContext>,
        loc: Location,
    ) -> Result<(ActionOp, Scope)> {
        let delay = self.expr_ref(delay, scope)?;
        let key = key.map(|k| self.expr_ref(k, scope)).transpose()?;
        let mut scope = scope.clone();
        let target = match binding {
            TimerBinding::Discard => TimerTarget::Discard,
            TimerBinding::Local { name, mutable } => {
                if scope.local_count() >= MAX_LOCALS {
                    return Err(error(format!("more than {MAX_LOCALS} locals in scope"), Some(loc)));
                }
                let inner = scope.child();
                inner.bind_local(name, *mutable);
                scope = inner;
                TimerTarget::Bind
            }
            TimerBinding::Assign(name) => {
                if let Some(index) = scope.lookup_local(name) {
                    if scope.lookup_mutable(name).is_none() {
                        return Err(error(format!("{name} is a let; declare it with var to change it"), Some(loc)));
                    }
                    TimerTarget::Local(index)
                } else {
                    TimerTarget::State(self.slot(name, loc, &scope)?)
                }
            }
        };
        let ops =
            if let Some(ctx) = context { self.timed_ops(body, &scope, ctx)? } else { self.action_ops(body, &scope)? };
        Ok((ActionOp::Timer { kind, key, delay, target, ops }, scope))
    }
}

fn bound_state(name: &str, scope: &Scope) -> Option<String> {
    let (mut value, mut scope) = scope.lookup_param(name)?;
    while let Some((member, origin)) = super::views::literal_member(&value, &scope, 0) {
        value = member.into();
        scope = origin;
    }
    match value.as_ref() {
        Ast::Binding(state, _) if scope.lookup_param(state).is_none() => Some(state.clone()),
        Ast::Ident(next, _) | Ast::Binding(next, _) => bound_state(next, &scope),
        _ => None,
    }
}

struct BoundItem {
    state: String,
    index: Option<Ast>,
    field: Option<String>,
    scope: Scope,
}

fn bound_item(name: &str, scope: &Scope) -> Option<BoundItem> {
    let (value, scope) = scope.lookup_param(name)?;
    let item = |state: &str, index: Option<&Ast>, field: Option<&str>, scope: Scope| {
        let state = match scope.lookup_param(state) {
            Some(_) => bound_state(state, &scope)?,
            None => state.to_owned(),
        };
        Some(BoundItem { state, index: index.cloned(), field: field.map(str::to_owned), scope })
    };
    match value.as_ref() {
        Ast::Ident(next, _) | Ast::Binding(next, _) => bound_item(next, &scope),
        Ast::Index(base, index) => match &**base {
            Ast::Binding(state, _) => item(state, Some(index), None, scope),
            _ => None,
        },
        Ast::Field(base, field, _) => match &**base {
            Ast::Binding(state, _) => item(state, None, Some(field), scope),
            Ast::Index(inner, index) => match &**inner {
                Ast::Binding(state, _) => item(state, Some(index), Some(field), scope),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}
