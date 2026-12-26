use std::collections::{BTreeSet, HashMap};

use crate::{BinaryOp, UnaryOp, Value};

use super::exprs::substitute;
use super::pixels::{is_length, is_px, is_whole, part, px};
use super::{Codegen, Result, Scope, error};
use crate::contract::{Call, merged};
use crate::libraries::FunctionKind;
use crate::syntax::{Expr as Ast, FunctionTypes, Location, LoomType, TypeShape};

fn named(name: &str) -> LoomType {
    LoomType::Named(name.into())
}

fn optional(t: LoomType) -> LoomType {
    LoomType::Optional(Box::new(t))
}

fn list(t: LoomType) -> LoomType {
    LoomType::List(Box::new(t))
}

impl Codegen<'_> {
    pub(super) fn checks_types(&self) -> bool {
        self.notes.is_some()
            || !self.file.types.is_empty()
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
        for function in &self.file.functions {
            let Some(types) = self.file.function_types.get(&function.name) else { continue };
            for name in &function.params {
                if let Some(ty) = types.parameters.get(name) {
                    self.validate_type(ty, Some(function.loc), &types.generics)?;
                }
            }
            if let Some(result) = &types.result {
                self.validate_type(result, Some(function.loc), &types.generics)?;
            }
        }
        for component in self.file.components.values() {
            for ty in component.param_types.values() {
                self.validate_type(ty, None, &none)?;
            }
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
        if depth >= 128 {
            return Err(error("typed expression is too deeply nested", loc));
        }
        match (expected, e) {
            (LoomType::Optional(_), Ast::Literal(Value::Null)) => return Ok(()),
            (LoomType::Optional(_), Ast::Ternary(_, yes, no)) => {
                self.require_type(yes, expected, scope, loc, depth + 1)?;
                return self.require_type(no, expected, scope, loc, depth + 1);
            }
            (LoomType::Optional(ty), _) => {
                if !matches!(self.type_of(e, scope, 0), LoomType::Optional(_)) {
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
            (_, Ast::Ternary(_, yes, no)) => {
                self.require_type(yes, expected, scope, loc, depth + 1)?;
                return self.require_type(no, expected, scope, loc, depth + 1);
            }
            _ => {}
        }
        if let Some(shape) = self.declaration(expected) {
            match (&shape, e) {
                (TypeShape::Record(fields), Ast::Record(values)) => {
                    let mut found = BTreeSet::new();
                    for (name, value) in values {
                        if !found.insert(name.clone()) {
                            return Err(error(format!("duplicate field {name} on {expected}"), loc));
                        }
                        let Some(ty) = fields.get(name) else {
                            return Err(error(format!("unknown field {name} on {expected}"), loc));
                        };
                        self.require_type(value, ty, scope, loc, depth + 1)?;
                    }
                    if found.len() != fields.len() {
                        let missing = fields
                            .iter()
                            .filter(|(name, ty)| !matches!(ty, LoomType::Optional(_)) && !found.contains(*name))
                            .map(|(name, _)| name)
                            .min();
                        if let Some(missing) = missing {
                            return Err(error(format!("missing field {missing} on {expected}"), loc));
                        }
                    }
                    return Ok(());
                }
                (TypeShape::Record(fields), Ast::Call(name, arguments, _)) if name == "mergeRecord" => {
                    for argument in arguments {
                        if let Ast::Record(values) = argument {
                            for (name, value) in values {
                                let Some(ty) = fields.get(name) else {
                                    return Err(error(format!("unknown field {name} on {expected}"), loc));
                                };
                                self.require_type(value, ty, scope, loc, depth + 1)?;
                            }
                        } else {
                            let base = self.type_of(argument, scope, depth + 1);
                            if !(self.compatible(&base, expected) || base == named("record")) {
                                return Err(error(format!("expected {expected}, got {base}"), loc));
                            }
                        }
                    }
                    return Ok(());
                }
                (TypeShape::Enumeration(cases), Ast::EnumCase(name)) => {
                    if !cases.contains(name) {
                        return Err(error(format!("unknown case {name} on {expected}"), loc));
                    }
                    if let LoomType::Named(ty) = expected
                        && self.file.types.get(ty).is_some_and(|t| t.payloads.contains_key(name))
                    {
                        return Err(error(format!("{ty}.{name} requires a payload"), loc));
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        let actual = self.type_of(e, scope, 0);
        if !self.compatible(&actual, expected) {
            return Err(error(format!("expected {expected}, got {actual}"), loc));
        }
        Ok(())
    }

    fn canonical(&self, ty: &LoomType) -> LoomType {
        let Some(modules) = &self.modules else { return ty.clone() };
        match ty {
            LoomType::Named(name) => LoomType::Named(modules.type_symbol(name, 0)),
            LoomType::List(a) => list(self.canonical(a)),
            LoomType::Optional(a) => optional(self.canonical(a)),
            LoomType::Dictionary(k, v) => {
                LoomType::Dictionary(Box::new(self.canonical(k)), Box::new(self.canonical(v)))
            }
            LoomType::Null | LoomType::Unknown => ty.clone(),
        }
    }

    fn compatible(&self, actual: &LoomType, expected: &LoomType) -> bool {
        if actual == expected
            || self.canonical(actual) == self.canonical(expected)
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
            _ => false,
        }
    }

    fn module_constant_type(&self, name: &str, scope: &Scope, depth: usize) -> Option<LoomType> {
        if !self.infers_types() {
            return None;
        }
        let modules = self.modules.as_ref()?;
        let key = modules.symbol(name, scope.module());
        let (expression, _) = modules.constants.get(&key)?;
        let origin = Scope::root(modules.origins.get(&key).copied().unwrap_or(0));
        Some(self.type_of(expression, &origin, depth + 1))
    }

    pub(super) fn type_of(&self, e: &Ast, scope: &Scope, depth: usize) -> LoomType {
        if depth >= 64 {
            return LoomType::Unknown;
        }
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
                } else if let Some(ty) = self.file.state_types.get(name) {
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
                if ty == list(LoomType::Unknown) || ty == named("string") || ty.element().is_some() {
                    match field.as_str() {
                        "count" => return named("int"),
                        "isEmpty" => return named("bool"),
                        "first" | "last" => return optional(ty.element().cloned().unwrap_or(LoomType::Unknown)),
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
                    Eq | Ne | Lt | Le | Gt | Ge | And | Or => named("bool"),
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
        if let Some((enumeration, member)) = self.enum_constructor(name, scope) {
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
                return substitute(ty, &types.generics, &bindings);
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
        match name {
            "mergeRecord" => arguments.first().map_or(named("record"), infer),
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
            "removeAt" | "#moveAt" if !user => arguments.first().map_or(LoomType::Unknown, infer),
            "filter" | "sort" | "sortBy" | "reverse" | "slice" | "unique" => {
                arguments.first().map_or(LoomType::Unknown, infer)
            }
            "first" | "last" | "find" | "minBy" | "maxBy" => arguments
                .first()
                .map_or(LoomType::Unknown, |a| infer(a).element().cloned().unwrap_or(LoomType::Unknown)),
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
                    if let Some(first) = bindings.get(name)
                        && first != actual
                    {
                        return Err(error(format!("type parameter {name} is both {first} and {actual}"), loc));
                    }
                    bindings.insert(name.clone(), actual.clone());
                }
                (LoomType::List(a), LoomType::List(b)) => bind(types, bindings, a, b, loc)?,
                (LoomType::Optional(a), _) => bind(types, bindings, a, actual.unwrapped(), loc)?,
                (LoomType::Dictionary(ak, av), LoomType::Dictionary(bk, bv)) => {
                    bind(types, bindings, ak, bk, loc)?;
                    bind(types, bindings, av, bv, loc)?;
                }
                _ => {}
            }
            Ok(())
        }
        let mut bindings = HashMap::new();
        for (parameter, argument) in parameters.iter().zip(arguments) {
            if let Some(pattern) = types.parameters.get(parameter) {
                bind(types, &mut bindings, pattern, &self.type_of(argument, scope, depth), loc)?;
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

    pub(super) fn enum_constructor(&self, name: &str, scope: &Scope) -> Option<(String, String)> {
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
        Some((self.enum_reference(&e, scope)?, member))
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
            if !cases.contains(field) {
                return Err(error(format!("unknown case {field} on {name}"), loc));
            }
            if self.file.types.get(&name).is_some_and(|t| t.payloads.contains_key(field)) {
                return Err(error(format!("{name}.{field} requires a payload"), loc));
            }
            return Ok(Some(field.to_owned()));
        }
        let ty = self.type_of(base, scope, 0);
        if let Some(TypeShape::Record(fields)) = self.declaration(&ty)
            && !fields.contains_key(field)
        {
            return Err(error(format!("unknown field {field} on {ty}"), loc));
        }
        Ok(None)
    }
}
