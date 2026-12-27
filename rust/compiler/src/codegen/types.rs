use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{BinaryOp, Builtin, EachOp, TypeCompletion, UnaryOp, Value};

use super::pixels::{is_length, is_px, is_whole, part, px};
use super::{Codegen, Result, Scope, error};
use crate::contract::{Call, merged};
use crate::libraries::FunctionKind;
use crate::syntax::{Expr as Ast, FunctionTypes, Location, LoomType, TypeShape};

fn named(name: &str) -> LoomType {
    LoomType::Named(name.into())
}

fn optional(t: LoomType) -> LoomType {
    LoomType::Optional(t.into())
}

fn list(t: LoomType) -> LoomType {
    LoomType::List(t.into())
}

impl Codegen<'_> {
    pub(super) fn checks_types(&self) -> bool {
        self.notes.is_some()
            || (!self.prelude_types_only && !self.file.types.is_empty())
            || !self.file.state_types.is_empty()
            || !self.file.function_types.is_empty()
    }

    pub(super) fn infers_types(&self) -> bool {
        self.pixels || self.notes.is_some()
    }

    pub(super) fn note_event(&mut self, name: &str, args: &[Ast], scope: &Scope, loc: Location) {
        if self.notes.is_some() {
            let types = args.iter().map(|a| self.type_of(a, scope, 0)).collect();
            if let Some(notes) = &mut self.notes {
                let loc = notes.in_page(loc);
                notes.events.push((name.to_owned(), types, loc));
            }
        }
    }

    pub(super) fn note_call(
        &mut self,
        name: &str,
        args: &[Ast],
        kind: FunctionKind,
        state: Option<&str>,
        scope: &Scope,
        loc: Location,
    ) {
        if self.notes.is_some() {
            let arguments = args.iter().map(|a| self.type_of(a, scope, 0)).collect();
            if let Some(notes) = &mut self.notes {
                notes.calls.push(Call {
                    name: name.to_owned(),
                    kind,
                    arguments,
                    state: state.map(str::to_owned),
                    within: notes.within.clone(),
                    loc: notes.in_page(loc),
                });
            }
        }
    }

    pub(super) fn note_parameter(&mut self, value: &Ast, target: &str, added: bool, scope: &Scope) {
        if self.notes.as_ref().is_none_or(|n| n.handler.is_empty()) {
            return;
        }
        let (Ast::Ident(name, _), origin) = self.resolved(value, scope, 0) else { return };
        let Some(index) = origin.lookup_local(&name) else { return };
        let whole = self.type_of(&Ast::Ident(target.to_owned(), Location::default()), scope, 0);
        let ty = if added { whole.element().cloned().unwrap_or(LoomType::Unknown) } else { whole };
        if let Some(known) = self.notes.as_mut().and_then(|n| n.handler.get_mut(index as usize)) {
            *known = Some(match known.take() {
                Some(before) => merged(&before, ty),
                None => ty,
            });
        }
    }

    pub(super) fn note_string(&mut self, key: &Ast, arguments: usize, scope: &Scope, loc: Location) {
        if self.notes.is_none() {
            return;
        }
        let (key, scope) = self.resolved(key, scope, 0);
        match &key {
            Ast::Literal(Value::String(key)) if !key.is_empty() => {
                if let Some(notes) = &mut self.notes {
                    let loc = notes.in_page(loc);
                    notes.strings.push((key.to_string(), arguments, loc));
                }
            }
            Ast::Ternary(_, a, b) => {
                self.note_string(a, arguments, &scope, loc);
                self.note_string(b, arguments, &scope, loc);
            }
            _ => {}
        }
    }

    pub(super) fn declaration(&self, ty: &LoomType) -> Option<TypeShape> {
        let LoomType::Named(name) = ty.unwrapped() else { return None };
        if let Some(decl) = self.file.types.get(name) {
            return Some(decl.shape.clone());
        }
        (name == "date").then(|| TypeShape::Record([("seconds".to_owned(), named("number"))].into_iter().collect()))
    }

    fn record_member_type(&self, field: &str, ty: &LoomType) -> Option<LoomType> {
        let Some(TypeShape::Record(fields)) = self.declaration(ty) else { return None };
        let member = fields.get(field)?.clone();
        if matches!(ty, LoomType::Optional(_)) && member == *member.unwrapped() {
            return Some(optional(member));
        }
        Some(member)
    }

    pub(super) fn validate_type(
        &self,
        ty: &LoomType,
        loc: Option<Location>,
        generics: &BTreeSet<String>,
    ) -> Result<()> {
        match ty {
            LoomType::Named(name) => {
                if !(LoomType::is_builtin(name) || self.file.types.contains_key(name) || generics.contains(name)) {
                    return Err(error(format!("unknown type {name}"), loc));
                }
                Ok(())
            }
            LoomType::Optional(t) | LoomType::List(t) => self.validate_type(t, loc, generics),
            LoomType::Dictionary(k, v) => {
                self.validate_type(k, loc, generics)?;
                self.validate_type(v, loc, generics)
            }
            LoomType::Null | LoomType::Unknown => Ok(()),
        }
    }

    pub(super) fn validate_declarations(&self) -> Result<()> {
        let none = BTreeSet::new();
        for entry in self.file.types.values() {
            if let TypeShape::Record(fields) = &entry.shape {
                for field_type in fields.values() {
                    self.validate_type(field_type, Some(entry.loc), &none)?;
                }
            }
            for ty in entry.payloads.values() {
                self.validate_type(ty, Some(entry.loc), &none)?;
            }
        }
        for (name, _, loc) in &self.file.state {
            if let Some(ty) = self.file.state_types.get(name) {
                self.validate_type(ty, Some(*loc), &none)?;
            }
        }
        let actions = self.file.action_functions.values().map(|f| (&f.name, &f.params, f.loc));
        let functions = self.file.functions.iter().map(|f| (&f.name, &f.params, f.loc));
        for (function, parameters, loc) in actions.chain(functions) {
            let Some(types) = self.file.function_types.get(function) else { continue };
            for name in parameters {
                if let Some(ty) = types.parameters.get(name) {
                    self.validate_type(ty, Some(loc), &types.generics)?;
                }
            }
            if let Some(result) = &types.result {
                self.validate_type(result, Some(loc), &types.generics)?;
            }
        }
        let inherited = self.prelude.typed_components().filter(|c| !self.file.components.contains_key(&c.name));
        for component in self.file.components.values().chain(inherited) {
            for ty in component.param_types.values() {
                self.validate_type(ty, Some(component.loc), &none)?;
            }
        }
        Ok(())
    }

    pub(super) fn inferred_local_type(&self, value: &Ast, mutable: bool, scope: &Scope) -> LoomType {
        let ty = self.type_of(value, scope, 0);
        if mutable && ty == LoomType::Null { LoomType::Unknown } else { ty }
    }

    fn merges_records(&self, name: &str, scope: &Scope) -> bool {
        name == "$mergeRecord" || (name == "mergeRecord" && self.pure_declaration(&self.symbol(name, scope.module())).is_none())
    }

    fn check_record_fields(
        &self, values: &[(String, Ast)], fields: &BTreeMap<String, LoomType>, expected: &LoomType,
        scope: &Scope, loc: Option<Location>, depth: usize, found: &mut BTreeSet<String>, reject_duplicates: bool,
    ) -> Result<()> {
        for (name, value) in values {
            if !found.insert(name.clone()) && reject_duplicates {
                return Err(error(format!("duplicate field {name} on {expected}"), loc));
            }
            let Some(ty) = fields.get(name) else {
                return Err(error(format!("unknown field {name} on {expected}"), loc));
            };
            self.require_type(value, ty, scope, loc, depth + 1)?;
        }
        Ok(())
    }

    fn check_missing_fields(
        fields: &BTreeMap<String, LoomType>, found: &BTreeSet<String>, expected: &LoomType, loc: Option<Location>,
    ) -> Result<()> {
        if found.len() != fields.len()
            && let Some((missing, _)) = fields.iter().find(|(name, ty)| !matches!(ty, LoomType::Optional(_)) && !found.contains(*name))
        {
            return Err(error(format!("missing field {missing} on {expected}"), loc));
        }
        Ok(())
    }

    pub(super) fn require_type(
        &self,
        e: &Ast,
        expected: &LoomType,
        scope: &Scope,
        loc: Option<Location>,
        depth: usize,
    ) -> Result<()> {
        if self.notes.is_some() {
            return Ok(());
        }
        if !self.charge(1) {
            return Err(error("the document takes more than 10000000 steps to compile", self.work_location.or(loc)));
        }
        if depth >= 128 {
            return Err(error("typed expression is too deeply nested", loc));
        }
        if let Ast::Ident(name, _) = e
            && let Some(original) = self.lowered_expressions.get(name)
            && !self.compatible(&self.type_of(e, scope, 0), expected)
        {
            return self.require_type(original, expected, scope, loc, depth + 1);
        }
        if self.unrolling > 0 && matches!(e, Ast::Ident(..) | Ast::Field(..) | Ast::Index(..)) {
            let (literal, origin) = self.resolve_members(e, scope, 0, true);
            if matches!(literal, Ast::Record(..) | Ast::List(..)) {
                return self.require_type(&literal, expected, &origin, loc, depth + 1);
            }
        }
        match (expected, e) {
            (LoomType::Optional(_), Ast::Literal(Value::Null)) => return Ok(()),
            (LoomType::Optional(_), Ast::Ternary(_, yes, no)) => {
                self.require_type(yes, expected, scope, loc, depth + 1)?;
                return self.require_type(no, expected, scope, loc, depth + 1);
            }
            (LoomType::Optional(ty), _) => {
                let actual = self.type_of(e, scope, 0);
                if actual == LoomType::Null { return Ok(()) }
                if !matches!(actual, LoomType::Optional(_)) {
                    return self.require_type(e, ty, scope, loc, depth + 1);
                }
            }
            (LoomType::List(element), Ast::List(items)) => {
                for item in items {
                    self.require_type(item, element, scope, loc, depth + 1)?;
                }
                return Ok(());
            }
            (LoomType::Dictionary(key, element), Ast::Record(fields)) => {
                for (name, value) in fields {
                    self.require_type(&Ast::Literal(Value::string(name)), key, scope, loc, depth + 1)?;
                    self.require_type(value, element, scope, loc, depth + 1)?;
                }
                return Ok(());
            }
            (LoomType::Dictionary(key, element), Ast::Call(name, arguments, _)) if self.merges_records(name, scope) => {
                let elements = [element.as_ref(), element.unwrapped()];
                for argument in arguments {
                    if let Ast::Record(fields) = argument {
                        for (_, value) in fields {
                            self.require_type(value, element, scope, loc, depth + 1)?;
                        }
                        continue;
                    }
                    let actual = self.type_of(argument, scope, depth + 1);
                    let base = actual.unwrapped();
                    let matches = if let Some(TypeShape::Record(fields)) = self.declaration(base) {
                        self.charge(fields.len());
                        fields.values().all(|field| elements.iter().any(|ty| self.compatible(field, ty)))
                    } else {
                        elements.iter().any(|ty| self.compatible(base, &LoomType::Dictionary(key.clone(), (*ty).clone().into())))
                            || *base == LoomType::Null || matches!(base, LoomType::Named(n) if matches!(n.as_str(),"record" | "value" | "any"))
                    };
                    if !matches { return Err(error(format!("expected {expected}, got {base}"), loc)); }
                }
                return Ok(());
            }
            (_, Ast::Ternary(_, yes, no)) => {
                self.require_type(yes, expected, scope, loc, depth + 1)?;
                return self.require_type(no, expected, scope, loc, depth + 1);
            }
            _ => {}
        }
        if let Some(shape) = self.declaration(expected) {
            match (&shape, e) {
                (TypeShape::Record(fields), Ast::Record(values)) => {
                    self.charge(fields.len());
                    let mut found = BTreeSet::new();
                    self.check_record_fields(values, fields, expected, scope, loc, depth, &mut found, true)?;
                    return Self::check_missing_fields(fields, &found, expected, loc);
                }
                (TypeShape::Record(fields), Ast::Call(name, arguments, _)) if self.merges_records(name, scope) => {
                    self.charge(fields.len());
                    let mut found = BTreeSet::new();
                    let mut all_literals = true;
                    for argument in arguments {
                        if let Ast::Record(values) = argument {
                            self.check_record_fields(values, fields, expected, scope, loc, depth, &mut found, false)?;
                        } else {
                            all_literals = false;
                            let base = self.type_of(argument, scope, depth + 1);
                            if !(self.compatible(&base, expected) || base == named("record")) {
                                return Err(error(format!("expected {expected}, got {base}"), loc));
                            }
                        }
                    }
                    if all_literals { Self::check_missing_fields(fields, &found, expected, loc)?; }
                    return Ok(());
                }
                (TypeShape::Enumeration(cases), Ast::EnumCase(case)) => {
                    let name = &case.name;
                    if name == TypeCompletion::MARKER && let LoomType::Named(ty) = expected
                        && let Some(decl) = self.file.types.get(ty)
                    {
                        let fields = decl.bare_cases().map(|c| (c.clone(), ty.clone())).collect();
                        return Err(TypeCompletion::report(fields, true));
                    }
                    if !cases.contains(name) {
                        return Err(error(format!("unknown case {name} on {expected}"), loc));
                    }
                    if let LoomType::Named(ty) = expected
                        && self.file.types.get(ty).is_some_and(|t| t.payloads.contains_key(name))
                    {
                        return Err(error(format!("{expected}.{name} requires a payload"), loc));
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        let actual = self.type_of(e, scope, 0);
        if !self.passes(&actual, expected) {
            return Err(error(format!("expected {expected}, got {}", actual.beside(expected)), loc));
        }
        Ok(())
    }

    pub(super) fn canonical(&self, ty: &LoomType) -> LoomType {
        self.canonical_in(ty, 0)
    }

    pub(super) fn linked_type(&self, declared: &Option<LoomType>, scope: &Scope) -> Option<LoomType> {
        if scope.module() == 0 {
            declared.clone()
        } else {
            declared.as_ref().map(|ty| self.canonical_in(ty, scope.module()))
        }
    }

    fn canonical_in(&self, ty: &LoomType, module: i32) -> LoomType {
        let Some(modules) = &self.modules else { return ty.clone() };
        if !self.charge(1) { return ty.clone() }
        match ty {
            LoomType::Named(name) => LoomType::Named(modules.type_symbol(name, module)),
            LoomType::List(a) => list(self.canonical_in(a, module)),
            LoomType::Optional(a) => optional(self.canonical_in(a, module)),
            LoomType::Dictionary(k, v) => {
                LoomType::Dictionary(self.canonical_in(k, module).into(), self.canonical_in(v, module).into())
            }
            LoomType::Null | LoomType::Unknown => ty.clone(),
        }
    }

    fn count_type(&self, ty: &LoomType, depth: usize) -> bool {
        if !self.charge(if depth < 384 { 1 } else { 10_000_000 }) { return false }
        match ty {
            LoomType::List(part) | LoomType::Optional(part) => self.count_type(part, depth + 1),
            LoomType::Dictionary(key, value) => self.count_type(key, depth + 1) && self.count_type(value, depth + 1),
            LoomType::Named(name) => self.charge(name.len() >> 5),
            _ => true,
        }
    }

    pub(super) fn compatible(&self, actual: &LoomType, expected: &LoomType) -> bool {
        if !self.count_type(expected, 0) { return true }
        if actual == expected
            || self.canonical(actual) == self.canonical(expected)
            || *expected == LoomType::Unknown
            || *actual == LoomType::Unknown
            || *expected == named("value")
            || *expected == named("any")
        {
            return true;
        }
        match (self.canonical(actual), self.canonical(expected)) {
            (LoomType::Named(a), LoomType::Named(b)) => {
                matches!((a.as_str(), b.as_str()), ("int", "double") | ("int", "number") | ("double", "number"))
            }
            (LoomType::List(a), LoomType::List(b)) | (LoomType::Optional(a), LoomType::Optional(b)) => {
                self.compatible(&a, &b)
            }
            (LoomType::Dictionary(ak, av), LoomType::Dictionary(bk, bv)) => {
                self.compatible(&ak, &bk) && self.compatible(&av, &bv)
            }
            (a, LoomType::Optional(b)) => a == LoomType::Null || self.compatible(&a, &b),
            _ => false,
        }
    }

    fn passes(&self, actual: &LoomType, expected: &LoomType) -> bool {
        self.charge(1);
        if self.compatible(actual, expected) { return true }
        match (self.canonical(actual), self.canonical(expected)) {
            (LoomType::List(a), LoomType::List(b)) | (LoomType::Optional(a), LoomType::Optional(b)) => self.passes(&a, &b),
            (LoomType::Dictionary(ak, av), LoomType::Dictionary(bk, bv)) => self.compatible(&ak, &bk) && self.passes(&av, &bv),
            (LoomType::Named(n), LoomType::Dictionary(key, _)) | (LoomType::Dictionary(key, _), LoomType::Named(n)) if n == "record" =>
                self.compatible(&named("string"), &key),
            (LoomType::Named(a), LoomType::Named(b)) if a == "record" || b == "record" =>
                matches!(self.declaration(&named(if a == "record" { &b } else { &a })), Some(TypeShape::Record(_))),
            _ => false,
        }
    }

    fn common_type(&self, a: &LoomType, b: &LoomType) -> Option<LoomType> {
        self.charge(1);
        if a == b || self.canonical(a) == self.canonical(b) { return Some(a.clone()) }
        match (a, b) {
            (LoomType::Unknown, other) | (other, LoomType::Unknown) => Some(other.clone()),
            (LoomType::List(a), LoomType::List(b)) => self.common_type(a,b).map(list),
            (LoomType::Optional(a), LoomType::Optional(b)) => self.common_type(a,b).map(optional),
            (LoomType::Dictionary(ak,av), LoomType::Dictionary(bk,bv)) => Some(LoomType::Dictionary(
                self.common_type(ak,bk)?.into(), self.common_type(av,bv)?.into())),
            _ if self.compatible(a,b) => Some(b.clone()),
            _ if self.compatible(b,a) => Some(a.clone()),
            _ => None,
        }
    }

    fn module_constant_type(&self, name: &str, scope: &Scope, depth: usize) -> Option<LoomType> {
        if !self.infers_types() {
            return None;
        }
        let modules = self.modules.as_ref()?;
        let key = modules.symbol(name, scope.module());
        let (expression, _) = modules.constant(&key)?;
        let origin = Scope::root(modules.origin(&key));
        Some(self.type_of(expression, &origin, depth + 1))
    }

    pub(super) fn state_type(&self, name: &str) -> Option<&LoomType> {
        let slot = *self.slots.get(name)? as usize;
        self.file.state_types.get(&self.file.state[slot].0)
    }

    pub(super) fn type_of(&self, e: &Ast, scope: &Scope, depth: usize) -> LoomType {
        if depth >= 64 || !self.charge(0) {
            return LoomType::Unknown;
        }
        let ty = self.inferred_type(e, scope, depth);
        if self.count_type(&ty, 0) { ty } else { LoomType::Unknown }
    }

    pub(super) fn substitute(
        &self, ty: &LoomType, generics: &BTreeSet<String>, bindings: &HashMap<String, LoomType>,
    ) -> LoomType {
        if !self.charge(1) { return LoomType::Unknown }
        match ty {
            LoomType::Named(name) if generics.contains(name) => bindings.get(name)
                .filter(|ty| self.count_type(ty, 0)).cloned().unwrap_or(LoomType::Unknown),
            LoomType::List(m) => list(self.substitute(m, generics, bindings)),
            LoomType::Optional(m) => optional(self.substitute(m, generics, bindings)),
            LoomType::Dictionary(k, m) => LoomType::Dictionary(
                self.substitute(k, generics, bindings).into(),
                self.substitute(m, generics, bindings).into(),
            ),
            _ => ty.clone(),
        }
    }

    fn inferred_type(&self, e: &Ast, scope: &Scope, depth: usize) -> LoomType {
        let infer = |x: &Ast| self.type_of(x, scope, depth + 1);
        match e {
            Ast::Ident(name, _) | Ast::Binding(name, _) => {
                if let Some(ty) = scope.lookup_type(name) {
                    return ty;
                }
                if let Some((value, origin)) = scope.lookup_param(name) {
                    return self.type_of(&value, &origin, depth + 1);
                }
                if scope.lookup_local(name).is_none() {
                    if scope.module() == 0
                        && let Some(length) = self.pixel_lets.get(name)
                    {
                        return self.type_of(length, &Scope::root(0), depth + 1);
                    }
                    if !(scope.module() == 0 && self.slots.contains_key(name))
                        && let Some(ty) = self.module_constant_type(name, scope, depth)
                    {
                        return ty;
                    }
                }
                if scope.module() != 0 {
                    LoomType::Unknown
                } else if let Some(ty) = self.state_type(name) {
                    ty.clone()
                } else if self.infers_types()
                    && (self.notes.is_some() || self.file.constant_names.contains(name))
                    && let Some((_, value, _)) = self.file.state.iter().find(|s| s.0 == *name)
                {
                    self.type_of(value, &Scope::root(0), depth + 1)
                } else {
                    LoomType::Unknown
                }
            }
            Ast::Literal(Value::String(_)) | Ast::Interpolation(_) | Ast::EnumCase(_) => named("string"),
            Ast::Literal(Value::Int(_)) => named("int"),
            Ast::Literal(Value::Double(_)) => named("double"),
            Ast::Literal(Value::Bool(_)) => named("bool"),
            Ast::Literal(Value::Null) => LoomType::Null,
            Ast::Record(_) => named("record"),
            Ast::List(items) => {
                let Some(first) = items.first() else { return list(LoomType::Unknown) };
                let element = infer(first);
                if items[1..].iter().all(|i| infer(i) == element) { list(element) } else { list(LoomType::Unknown) }
            }
            Ast::Field(base, field, _) => {
                if let Ast::Ident(prefix, _) = &**base
                    && scope.lookup_local(prefix).is_none()
                    && scope.lookup_param(prefix).is_none()
                    && let Some(ty) = self.module_constant_type(&format!("{prefix}.{field}"), scope, depth)
                {
                    return ty;
                }
                if let Some(enumeration) = self.enum_reference(base, scope) {
                    return if field == "allCases" { list(named(&enumeration)) } else { named(&enumeration) };
                }
                let ty = infer(base);
                if let Some(member) = self.record_member_type(field, &ty) {
                    return member;
                }
                if let LoomType::Dictionary(_, value) = ty.unwrapped() {
                    if !matches!(field.as_str(), "count" | "isEmpty" | "first" | "last") {
                        return LoomType::Unknown;
                    }
                    return if matches!(ty, LoomType::Optional(_)) && **value == *value.unwrapped() {
                        optional((**value).clone())
                    } else {
                        (**value).clone()
                    };
                }
                if ty == named("string") || ty.iterated().is_some() {
                    match field.as_str() {
                        "count" => return named("int"),
                        "isEmpty" => return named("bool"),
                        "first" | "last" => return optional(ty.iterated().cloned().unwrap_or(LoomType::Unknown)),
                        _ => {}
                    }
                }
                LoomType::Unknown
            }
            Ast::Index(base, index) => {
                let ty = infer(base);
                if let Ast::Literal(Value::String(field)) = &**index
                    && let Some(member) = self.record_member_type(field, &ty)
                {
                    return member;
                }
                ty.element().cloned().unwrap_or(LoomType::Unknown)
            }
            Ast::Unary(op, value) => {
                if *op == UnaryOp::Not {
                    named("bool")
                } else {
                    infer(value)
                }
            }
            Ast::Binary(op, left, right) => {
                let (a, b) = (infer(left), infer(right));
                use BinaryOp::*;
                if self.pixels && (is_length(&a) || is_length(&b)) {
                    match op {
                        Add | Sub if is_length(&a) && is_length(&b) => {
                            return if is_px(&a) && is_px(&b) { px() } else { part() };
                        }
                        Mul if is_length(&a) != is_length(&b) => {
                            let (length, number) = if is_length(&a) { (&a, &b) } else { (&b, &a) };
                            return if is_px(length) && is_whole(number) { px() } else { part() };
                        }
                        Div if is_length(&a) && is_length(&b) => return named("double"),
                        Div if is_length(&a) => return part(),
                        _ => {}
                    }
                }
                match op {
                    Eq | Ne | Lt | Le | Gt | Ge => named("bool"),
                    And => if a == b { a } else { LoomType::Unknown },
                    Or => if a == b || a.unwrapped() == &b { b } else { LoomType::Unknown },
                    Coalesce => {
                        if *a.unwrapped() == b {
                            b
                        } else {
                            LoomType::Unknown
                        }
                    }
                    Add if a == named("string") || b == named("string") => named("string"),
                    Div => named("double"),
                    Add | Sub | Mul if self.infers_types() && a != b && self.is_number(&a) && self.is_number(&b) => {
                        named("double")
                    }
                    _ => {
                        if a == b {
                            a
                        } else {
                            LoomType::Unknown
                        }
                    }
                }
            }
            Ast::Call(name, arguments, _) => self.call_type(name, arguments, scope, depth),
            Ast::Ternary(_, a, b) => {
                let first = infer(a);
                if first == infer(b) { first } else { LoomType::Unknown }
            }
            _ => LoomType::Unknown,
        }
    }

    fn is_number(&self, ty: &LoomType) -> bool {
        matches!(ty.unwrapped(), LoomType::Named(n) if matches!(n.as_str(), "int" | "double" | "number"))
    }

    fn call_type(&self, name: &str, arguments: &[Ast], scope: &Scope, depth: usize) -> LoomType {
        let infer = |x: &Ast| self.type_of(x, scope, depth + 1);
        if name == crate::syntax::PX_CALL {
            return px();
        }
        if self.infers_types() {
            let units: Vec<LoomType> = arguments.iter().map(infer).collect();
            let lengths = !units.is_empty() && units.iter().all(is_length);
            match name {
                "floor" | "round" | "ceil" if units.len() == 1 && lengths => return px(),
                "min" | "max" | "clamp" | "abs" if lengths => {
                    return if units.iter().all(is_px) { px() } else { part() };
                }
                "range" => return list(named("int")),
                "min" | "max" | "clamp" | "abs" if !units.is_empty() && units.iter().all(|u| self.is_number(u)) => {
                    return if units.iter().all(is_whole) { named("int") } else { named("double") };
                }
                _ => {}
            }
        }
        if let Some((enumeration, member, _)) = self.enum_constructor(name, arguments, scope) {
            if member == "from" {
                return optional(named(&enumeration));
            }
            if self.file.types.get(&enumeration).is_some_and(|t| t.payloads.contains_key(&member)) {
                return named(&enumeration);
            }
        }
        let symbol = self.symbol(name, scope.module());
        if let Some(types) = self.file.function_types.get(&symbol)
            && let Some(ty) = &types.result
        {
            if types.generics.is_empty() {
                return ty.clone();
            }
            if let Some(function) = self.pure_declaration(&symbol) {
                let bindings = self
                    .generic_bindings(types, &function.params, arguments, scope, None, depth + 1)
                    .unwrap_or_default();
                return self.substitute(ty, &types.generics, &bindings);
            }
        }
        let user = self.pure_declaration(&symbol).is_some();
        if self.infers_types()
            && let Some(function) = self.pure_declaration(&symbol)
            && function.params.len() == arguments.len()
        {
            let origin = Scope::root(self.origin(&symbol));
            for (parameter, argument) in function.params.iter().zip(arguments) {
                origin.set_param(parameter, argument.clone(), scope.clone());
            }
            if let Some(types) = self.file.function_types.get(&symbol) {
                origin.set_local_types(types.parameters.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
            }
            let body = function.body.clone();
            let ty = self.type_of(&body, &origin, depth + 1);
            if ty != LoomType::Unknown {
                return ty;
            }
        }
        if user { return LoomType::Unknown; }
        match name {
            "mergeRecord" | "$mergeRecord" => {
                let Some(base) = arguments.first().map(infer) else { return named("record") };
                let Some(TypeShape::Record(fields)) = self.declaration(&base) else { return base };
                if arguments[1..].iter().all(|patch| {
                    if let Ast::Record(entries) = patch {
                        self.charge(entries.len());
                        entries.iter().all(|(k,_)| fields.contains_key(k))
                    } else {
                        self.canonical(&infer(patch)) == self.canonical(&base)
                    }
                }) { base } else { LoomType::Unknown }
            }
            "jsonDecode" => {
                if arguments.len() == 2
                    && let Some(name) = self.json_decode_type_name(&arguments[1], scope)
                {
                    return optional(named(&name));
                }
                LoomType::Unknown
            }
            "dateParse" => optional(named("date")),
            "dateFormat" | "jsonEncode" | "regexExtract" => optional(named("string")),
            "regexFindAll" => list(named("string")),
            "parseInt" => optional(named("int")),
            "parseDouble" => optional(named("double")),
            "dateDayRange" => optional(list(named("date"))),
            "indexOf" if !user => named("int"),
            "removeAt" | "$removeAt" | "#moveAt" => arguments.first().map_or(LoomType::Unknown, infer),
            "filter" | "sort" | "sortBy" | "reverse" | "slice" | "unique" => {
                let ty = arguments.first().map_or(LoomType::Unknown, infer);
                if matches!(ty.unwrapped(), LoomType::Dictionary(..))
                    || ty.unwrapped() == &named("record")
                    || matches!(self.declaration(&ty), Some(TypeShape::Record(_)))
                { LoomType::Unknown } else { ty }
            }
            "first" | "last" | "find" | "minBy" | "maxBy" => arguments
                .first()
                .map_or(LoomType::Unknown, |a| infer(a).iterated().cloned().unwrap_or(LoomType::Unknown)),
            "str" | "string" | "trim" | "upper" | "lower" | "join" | "format" | "l10n" | "tr" => named("string"),
            "count" | "len" | "round" | "floor" | "ceil" => named("int"),
            "contains" | "isEmpty" | "startsWith" | "endsWith" | "regexMatches" if !user => named("bool"),
            _ => LoomType::Unknown,
        }
    }

    pub(super) fn generic_bindings(
        &self,
        types: &FunctionTypes,
        parameters: &[String],
        arguments: &[Ast],
        scope: &Scope,
        loc: Option<Location>,
        depth: usize,
    ) -> Result<HashMap<String, LoomType>> {
        fn bind(
            codegen: &Codegen,
            types: &FunctionTypes,
            bindings: &mut HashMap<String, LoomType>,
            pattern: &LoomType,
            actual: &LoomType,
            loc: Option<Location>,
        ) -> Result<()> {
            if *actual == LoomType::Unknown || *actual == LoomType::Null {
                return Ok(());
            }
            match (pattern, actual) {
                (LoomType::Named(name), _) if types.generics.contains(name) => {
                    let first = bindings.get(name).unwrap_or(actual);
                    let common = codegen.common_type(first, actual)
                        .ok_or_else(|| error(format!("type parameter {name} is both {first} and {actual}"), loc))?;
                    bindings.insert(name.clone(), common);
                }
                (LoomType::List(a), LoomType::List(b)) => bind(codegen, types, bindings, a, b, loc)?,
                (LoomType::Optional(a), _) => bind(codegen, types, bindings, a, actual.unwrapped(), loc)?,
                (LoomType::Dictionary(ak, av), LoomType::Dictionary(bk, bv)) => {
                    bind(codegen, types, bindings, ak, bk, loc)?;
                    bind(codegen, types, bindings, av, bv, loc)?;
                }
                _ => {}
            }
            Ok(())
        }
        let mut bindings = HashMap::new();
        for (parameter, argument) in parameters.iter().zip(arguments) {
            if let Some(pattern) = types.parameters.get(parameter) {
                bind(self, types, &mut bindings, pattern, &self.type_of(argument, scope, depth), loc)?;
            }
        }
        Ok(bindings)
    }

    pub(super) fn json_decode_type_name(&self, e: &Ast, scope: &Scope) -> Option<String> {
        let name = match e {
            Ast::Ident(ty, _) => ty.clone(),
            Ast::Field(base, ty, _) => match &**base {
                Ast::Ident(alias, _) => format!("{alias}.{ty}"),
                _ => return None,
            },
            _ => return None,
        };
        Some(self.modules.as_ref().map_or(name.clone(), |m| m.type_symbol(&name, scope.module())))
    }

    fn is_enumeration(&self, name: &str) -> bool {
        matches!(self.file.types.get(name).map(|t| &t.shape), Some(TypeShape::Enumeration(_)))
    }

    pub(super) fn enum_reference(&self, e: &Ast, scope: &Scope) -> Option<String> {
        let free = |name: &str| {
            scope.lookup_local(name).is_none()
                && scope.lookup_param(name).is_none()
                && (scope.module() != 0 || !self.slots.contains_key(name))
        };
        let qualified = match e {
            Ast::Ident(name, _) if free(name) => name.clone(),
            Ast::Field(base, name, _) => match &**base {
                Ast::Ident(alias, _) if free(alias) => format!("{alias}.{name}"),
                _ => return None,
            },
            _ => return None,
        };
        let resolved = self.modules.as_ref().map_or(qualified.clone(), |m| m.type_symbol(&qualified, scope.module()));
        if self.is_enumeration(&resolved) {
            return Some(resolved);
        }
        self.is_enumeration(&qualified).then_some(qualified)
    }

    pub(super) fn enum_constructor<'a>(
        &self, name: &str, args: &'a [Ast], scope: &Scope,
    ) -> Option<(String, String, &'a [Ast])> {
        if args.len() == 2 && (Builtin::named(name).is_some() || EachOp::named(name).is_some())
            && let Some(enumeration) = self.enum_reference(&args[0], scope)
        {
            return Some((enumeration, name.to_owned(), &args[1..]));
        }
        if !name.contains('.') { return None }
        let parts: Vec<&str> = name.split('.').filter(|p| !p.is_empty()).collect();
        if parts.len() != 2 && parts.len() != 3 {
            return None;
        }
        let member = parts.last()?.to_string();
        let loc = Location::default();
        let e = if parts.len() == 2 {
            Ast::Ident(parts[0].into(), loc)
        } else {
            Ast::Field(Box::new(Ast::Ident(parts[0].into(), loc)), parts[1].into(), None)
        };
        Some((self.enum_reference(&e, scope)?, member, args))
    }

    pub(super) fn check_member(
        &self,
        base: &Ast,
        field: &str,
        scope: &Scope,
        loc: Option<Location>,
    ) -> Result<Option<String>> {
        if let Some(name) = self.enum_reference(base, scope)
            && let Some(TypeShape::Enumeration(cases)) = self.file.types.get(&name).map(|t| &t.shape)
        {
            if field == TypeCompletion::MARKER {
                let mut fields: Vec<_> = cases.iter().map(|c| (c.clone(), name.clone())).collect();
                fields.push(("allCases".into(), format!("[{name}]")));
                return Err(TypeCompletion::report(fields, true));
            }
            if !cases.contains(field) {
                return Err(error(format!("unknown case {field} on {}", crate::syntax::display_name(&name)), loc));
            }
            if self.file.types.get(&name).is_some_and(|t| t.payloads.contains_key(field)) {
                return Err(error(format!("{}.{field} requires a payload", crate::syntax::display_name(&name)), loc));
            }
            return Ok(Some(field.to_owned()));
        }
        let ty = self.type_of(base, scope, 0);
        if let Some(TypeShape::Record(fields)) = self.declaration(&ty) {
            if field == TypeCompletion::MARKER {
                let members = fields.into_iter().map(|(key, ty)| (key, ty.to_string())).collect();
                return Err(TypeCompletion::report(members, false));
            }
            if !fields.contains_key(field) {
                return Err(error(format!("unknown field {field} on {ty}"), loc));
            }
        }
        Ok(None)
    }
}
