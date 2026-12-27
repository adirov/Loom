use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use crate::{BinaryOp, Builtin, EachOp, Expr, Instr, PropValue, Value};

use super::{CODE_LIMIT, Codegen, LITERAL_CHUNK, MAX_LOCALS, Result, Scope, error, refuse};
use crate::features::{self, Kind, Status};
use crate::libraries::FunctionKind;
use crate::syntax::{Expr as Ast, Location, LoomType, TypeShape};

const INLINE_NODE_LIMIT: usize = 48;
const INLINE_DEPTH_LIMIT: usize = 6;
const INLINE_GROWTH_LIMIT: usize = 2;

#[derive(Default)]
struct ParamUses {
    whole: usize,
    indexes: HashMap<i64, usize>,
    fields: HashMap<String, usize>,
}

impl ParamUses {
    fn total(&self) -> usize {
        self.whole + self.indexes.values().sum::<usize>() + self.fields.values().sum::<usize>()
    }
}

fn add_counts(a: usize, b: usize) -> usize {
    a.saturating_add(b)
}

pub(crate) fn location_of(e: &Ast) -> Option<Location> {
    match e {
        Ast::Ident(_, l) | Ast::Binding(_, l) | Ast::Call(_, _, l) | Ast::Lambda(_, _, l) => Some(*l),
        Ast::Await { loc, .. } => Some(*loc),
        Ast::Field(base, _, l) => location_of(base).or(*l),
        Ast::Index(base, _) => location_of(base),
        Ast::Unary(_, inner) => location_of(inner),
        Ast::Binary(_, a, b) => location_of(a).or_else(|| location_of(b)),
        Ast::Ternary(c, a, b) => location_of(c).or_else(|| location_of(a)).or_else(|| location_of(b)),
        Ast::Interpolation(parts) | Ast::List(parts) => parts.iter().find_map(location_of),
        Ast::Record(fields) => fields.iter().find_map(|f| location_of(&f.1)),
        Ast::Literal(_) | Ast::EnumCase(_) => None,
    }
}

pub(super) fn literal_value(expression: &Ast) -> (Option<Value>, usize) {
    if !matches!(expression, Ast::List(_) | Ast::Record(_)) {
        return (None, 0);
    }
    fn read(e: &Ast, remaining: &mut i64) -> Option<Value> {
        *remaining -= 1;
        if *remaining < 0 {
            return None;
        }
        match e {
            Ast::Literal(v) => Some(v.clone()),
            Ast::Unary(crate::UnaryOp::Neg, value) => match &**value {
                Ast::Literal(Value::Int(n)) => n.checked_neg().map(Value::Int),
                Ast::Literal(Value::Double(d)) => Some(Value::Double(-d)),
                _ => None,
            },
            Ast::List(items) if items.len() <= crate::vm::COLLECTION_LIMIT => {
                items.iter().map(|e| read(e, remaining)).collect::<Option<Vec<_>>>().map(Value::list)
            }
            Ast::Record(fields) if fields.len() <= LITERAL_CHUNK * 2 => {
                let mut keys = std::collections::HashSet::with_capacity(fields.len());
                if !fields.iter().all(|(name, _)| keys.insert(name)) {
                    return None;
                }
                let pairs = fields
                    .iter()
                    .map(|(name, e)| Some((name.as_str().into(), read(e, remaining)?)))
                    .collect::<Option<Vec<_>>>()?;
                Some(Value::Record(crate::Record::from_pairs(pairs)))
            }
            _ => None,
        }
    }
    let limit = (crate::vm::COLLECTION_LIMIT * 4) as i64;
    let mut remaining = limit;
    let value = read(expression, &mut remaining);
    (value, (limit - remaining) as usize)
}

fn conversion_hint(name: &str) -> &'static str {
    match name {
        "Double" | "Int" | "Float" | "CGFloat" | "Int64" | "Number" => {
            ". Numbers need no casts: / is real division (7 / 2 is 3.5) and whole results print without a fraction; use floor, round or fixed(x, 0) for whole numbers and parseInt or parseDouble for strings"
        }
        "String" => ". Use str(x) or \"\\(x)\"",
        "Bool" => ". Compare instead, for example x != 0",
        "formatNumber" => ". Use format.number(value, digits), after `import format`",
        "formatCurrency" => {
            ". Use format.currency(amount, code), with the amount in the currency's smallest unit, after `import format`"
        }
        "formatDate" => ". Use format.date(seconds, style), after `import format`",
        "relativeDate" => ". Use format.relativeDate(seconds, reference), after `import format`",
        "formatFileSize" => ". Use format.fileSize(bytes), after `import format`",
        "formatDuration" => ". Use format.duration(seconds), after `import format`",
        _ => "",
    }
}

impl Codegen<'_> {
    pub(super) fn prop_value(&mut self, e: &Ast, scope: &Scope) -> Result<PropValue> {
        if let Some(value) = self.folded_property(e, scope)? {
            return Ok(value);
        }
        Ok(PropValue::Expr(self.expr_ref(e, scope)?))
    }

    pub(super) fn folded_property(&mut self, e: &Ast, scope: &Scope) -> Result<Option<PropValue>> {
        self.check_pixel_value(e, scope)?;
        let count = self.exprs.len();
        let mut code = Vec::new();
        if let Some(value) = self.constant_into(e, scope, &mut code)? {
            return Ok(Some(PropValue::Constant(value)));
        }
        if !self.fold_exceeded && self.exprs.len() == count && code.len() <= CODE_LIMIT {
            return Ok(Some(PropValue::Expr(self.intern(code))));
        }
        Ok(None)
    }

    pub(super) fn expr_ref(&mut self, e: &Ast, scope: &Scope) -> Result<i32> {
        let code = self.expression_code(e, scope)?;
        Ok(self.intern(code))
    }

    pub(super) fn field_index_ref(&mut self, index: Option<&Ast>, scope: &Scope) -> Result<i32> {
        let Some(index) = index else { return Ok(self.intern(vec![Instr::Push(Value::Null)])); };
        let mut code = self.expression_code(index, scope)?;
        if matches!(code.as_slice(), [Instr::Push(Value::Null)]) {
            code[0] = Instr::Push(Value::string(""));
        }
        Ok(self.intern(code))
    }

    fn expression_code(&mut self, e: &Ast, scope: &Scope) -> Result<Vec<Instr>> {
        let mut code = Vec::new();
        self.emit(e, scope, &mut code)?;
        if code.len() > CODE_LIMIT && self.inline_enabled {
            self.inline_enabled = false;
            code.clear();
            let result = self.emit(e, scope, &mut code);
            self.inline_enabled = true;
            result?;
        }
        if code.len() > CODE_LIMIT {
            return Err(error("expression too long", None));
        }
        Ok(code)
    }

    pub(super) fn intern(&mut self, mut code: Vec<Instr>) -> i32 {
        if code.iter().any(|i| matches!(i,Instr::Push(v) if !self.count_value(v))) {
            code.clear();
            code.push(Instr::Push(Value::Null));
        }
        if let Some(&i) = self.expr_index.get(&code) {
            return i;
        }
        self.exprs.push(Expr::new(code.clone()));
        let index = self.exprs.len() as i32 - 1;
        self.expr_index.insert(code, index);
        index
    }

    pub(super) fn constant(&mut self, e: &Ast, scope: &Scope) -> Result<Option<Value>> {
        let mut code = Vec::new();
        self.constant_into(e, scope, &mut code)
    }

    fn folded_literal(&mut self, expression: &Ast) -> Result<Option<Value>> {
        let (value, work) = literal_value(expression);
        if work > 0 {
            self.spend(work, None)?;
        }
        Ok(value)
    }

    pub(super) fn constant_into(&mut self, e: &Ast, scope: &Scope, code: &mut Vec<Instr>) -> Result<Option<Value>> {
        if let Some(value) = self.folded_literal(e)? {
            self.fold_exceeded = false;
            return Ok(Some(value));
        }
        if let Ast::Literal(value) = e {
            self.fold_exceeded = false;
            return Ok(Some(value.clone()));
        }
        self.emit(e, scope, code)?;
        self.fold_exceeded = false;
        if let [Instr::Push(value)] = code.as_slice() {
            self.count_value(value);
            return Ok(Some(value.clone()));
        }
        for i in code.iter() {
            match i {
                Instr::Slot(_) | Instr::Local(_) | Instr::Host(..) | Instr::Lifted(..) => return Ok(None),
                Instr::Call(b, count) if b.waits_for_page(*count) => return Ok(None),
                Instr::Apply(f, _) => {
                    if !self.is_foldable(*f) {
                        return Ok(None);
                    }
                }
                Instr::Each(_, f, base)
                    if (!self.is_foldable(*f) || self.lowest_capture(*f, 0) < usize::from(*base)) =>
                {
                    return Ok(None);
                }
                _ => {}
            }
        }
        let mut work = 0;
        let value = crate::vm::eval(&Expr::new(code.clone()), &[], &self.exprs, &mut work);
        self.spend(work.max(0) as usize, None)?;
        self.count_value(&value);
        if work > crate::vm::STEP_LIMIT && value.is_null() {
            self.fold_exceeded = true;
            return Ok(None);
        }
        Ok(Some(value))
    }

    fn check_enum_comparison(&self, a: &Ast, b: &Ast, scope: &Scope) -> Result<()> {
        let left = self.type_of(a, scope, 0).unwrapped().clone();
        let right = self.type_of(b, scope, 0).unwrapped().clone();
        if matches!(self.declaration(&left), Some(TypeShape::Enumeration(_)))
            && let Ast::EnumCase(case) = b
        {
            self.require_type(b, &left, scope, Some(case.loc), 0)?;
        }
        if matches!(self.declaration(&right), Some(TypeShape::Enumeration(_)))
            && let Ast::EnumCase(case) = a
        {
            self.require_type(a, &right, scope, Some(case.loc), 0)?;
        }
        Ok(())
    }

    pub(super) fn emit(&mut self, e: &Ast, scope: &Scope, code: &mut Vec<Instr>) -> Result<()> {
        self.spend(1, None)?;
        match e {
            Ast::Literal(v) => code.push(Instr::Push(v.clone())),
            Ast::EnumCase(name) => code.push(Instr::Push(Value::string(name))),
            Ast::Ident(name, l) => {
                if self.emit_prelude_constant(name, *l, scope, code)? {
                } else if name == "lifted" && let Some((index, tag)) = scope.lookup_lifted() {
                    code.push(Instr::Lifted(index, tag));
                } else if let Some(local) = scope.lookup_local(name) {
                    code.push(Instr::Local(local));
                } else if let Some((ast, s)) = scope.lookup_param(name) {
                    self.emit(&ast, &s, code)?;
                } else if let Some(length) = self.pixel_lets.get(name).filter(|_| scope.module() == 0).cloned() {
                    self.emit(&length, &Scope::root(0), code)?;
                } else if let Some(&slot) = self.slots.get(name).filter(|_| scope.module() == 0) {
                    code.push(Instr::Slot(slot));
                } else if name == "focusedField" {
                    self.uses_focus = true;
                    code.push(Instr::Slot(self.file.state.len() as i32));
                } else if !self.emit_module_constant(name, scope, code)? {
                    return Err(error(format!("unknown name {name}"), Some(*l)));
                }
            }
            Ast::Binding(name, l) => {
                if scope.module() != 0 && !scope.declares_own(name) {
                    return Err(error(format!("unknown state {name}"), Some(*l)));
                }
                let PropValue::Binding(slot) = self.binding_slot(e, *l, Some(scope), None)? else {
                    return Err(error(format!("unknown state {name}"), Some(*l)));
                };
                code.push(Instr::Slot(slot));
            }
            Ast::Interpolation(parts) => {
                if parts.len() > LITERAL_CHUNK * 2 {
                    return Err(error(
                        format!("a string with more than {} interpolated parts; split it", LITERAL_CHUNK * 2),
                        None,
                    ));
                }
                for p in parts {
                    self.emit(p, scope, code)?;
                }
                code.push(Instr::Concat(parts.len().min(u16::MAX as usize) as u16));
            }
            Ast::List(items) => {
                if items.len() > crate::vm::COLLECTION_LIMIT {
                    return Err(error(
                        format!("a list literal with more than {} items", crate::vm::COLLECTION_LIMIT),
                        None,
                    ));
                }
                let mut start = 0;
                loop {
                    let chunk = &items[start..items.len().min(start + LITERAL_CHUNK)];
                    for i in chunk {
                        self.emit(i, scope, code)?;
                    }
                    code.push(Instr::MakeList(chunk.len() as u16));
                    if start > 0 {
                        code.push(Instr::Binary(BinaryOp::Add));
                    }
                    start += LITERAL_CHUNK;
                    if start >= items.len() {
                        break;
                    }
                }
            }
            Ast::Record(fields) => {
                if fields.len() > LITERAL_CHUNK * 2 {
                    return Err(error(
                        format!("a record literal with more than {} fields; nest it", LITERAL_CHUNK * 2),
                        None,
                    ));
                }
                for (_, v) in fields {
                    self.emit(v, scope, code)?;
                }
                code.push(Instr::MakeRecord(fields.iter().map(|f| Rc::from(f.0.as_str())).collect()));
            }
            Ast::Unary(op, x) => {
                self.emit(x, scope, code)?;
                code.push(Instr::Unary(*op));
            }
            Ast::Binary(op, a, b) => {
                if self.unrolling > 0
                    && matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && let Some(present) = self.presence(a, b, scope)
                {
                    code.push(Instr::Push(Value::Bool(present == (*op == BinaryOp::Ne))));
                    return self.check_length(code);
                }
                if self.checks_types() && matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
                    self.check_enum_comparison(a, b, scope)?;
                }
                if self.emit_pixel_binary(*op, a, b, scope, code)? {
                    return self.check_length(code);
                }
                self.emit(a, scope, code)?;
                if matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Coalesce) {
                    let test = code.len();
                    code.push(Instr::ShortCircuit(*op, 0));
                    self.emit(b, scope, code)?;
                    let simple = match &code[test + 1..] {
                        [Instr::Push(_) | Instr::Slot(_) | Instr::Local(_) | Instr::MakeList(0)]
                        | [Instr::Slot(_) | Instr::Local(_), Instr::Field(_)] => true,
                        [Instr::MakeRecord(keys)] => keys.is_empty(),
                        _ => false,
                    };
                    if simple {
                        code.remove(test);
                        code.push(Instr::Binary(*op));
                    } else {
                        code[test] = Instr::ShortCircuit(*op, code.len() as i32);
                    }
                } else {
                    self.emit(b, scope, code)?;
                    code.push(Instr::Binary(*op));
                }
            }
            Ast::Ternary(c, a, b) => {
                self.emit(c, scope, code)?;
                let jf = code.len();
                code.push(Instr::JumpIfFalse(0));
                self.emit(a, scope, code)?;
                let j = code.len();
                code.push(Instr::Jump(0));
                code[jf] = Instr::JumpIfFalse(code.len() as i32);
                self.emit(b, scope, code)?;
                code[j] = Instr::Jump(code.len() as i32);
            }
            Ast::Field(base, name, loc) => self.emit_field(base, name, *loc, scope, code)?,
            Ast::Index(base, i) => {
                if self.checks_types()
                    && let Ast::Literal(Value::String(field)) = &**i
                {
                    self.check_member(base, field, scope, None)?;
                }
                if let Ast::Literal(Value::Int(k)) = &**i
                    && let Some((items, s)) = self.list_literal(base, scope)
                    && *k >= 0
                    && (*k as usize) < items.len()
                {
                    return self.emit(&items[*k as usize], &s, code).and_then(|_| self.check_length(code));
                }
                self.emit(base, scope, code)?;
                self.emit(i, scope, code)?;
                code.push(Instr::Index);
            }
            Ast::Await { loc, .. } => return Err(error("await is only allowed inside actions", Some(*loc))),
            Ast::Lambda(_, _, l) => {
                return Err(error(
                    "a lambda only goes in map, filter, sum, sortBy, any, all, count, first, findIndex, minBy, maxBy groupBy or reduce",
                    Some(*l),
                ));
            }
            Ast::Call(name, args, l) => self.emit_call(name, args, scope, code, *l)?,
        }
        self.check_length(code)
    }

    fn check_length(&self, code: &[Instr]) -> Result<()> {
        if code.len() > CODE_LIMIT { Err(error("expression too long", None)) } else { Ok(()) }
    }

    fn emit_field(
        &mut self,
        base: &Ast,
        name: &str,
        loc: Option<Location>,
        scope: &Scope,
        code: &mut Vec<Instr>,
    ) -> Result<()> {
        if self.modules.is_some()
            && let Ast::Ident(prefix, _) = base
            && scope.lookup_local(prefix).is_none()
            && scope.lookup_param(prefix).is_none()
            && (scope.module() != 0 || !self.slots.contains_key(prefix))
            && self.emit_module_constant(&format!("{prefix}.{name}"), scope, code)?
        {
            return Ok(());
        }
        if name == "allCases"
            && let Some(enum_name) = self.enum_reference(base, scope)
            && let Some(decl) = self.file.types.get(&enum_name)
        {
            let cases = decl.bare_cases().map(|c| Value::string(c)).collect();
            code.push(Instr::Push(Value::list(cases)));
            return Ok(());
        }
        if self.checks_types()
            && let Some(value) = self.check_member(base, name, scope, loc)?
        {
            code.push(Instr::Push(Value::string(&value)));
            return Ok(());
        }
        if let Some((fields, s)) = self.record_literal(base, scope) {
            if let Some(v) = fields.iter().rev().find(|f| f.0 == name) {
                return self.emit(&v.1, &s, code);
            }
            if self.unrolling > 0 {
                code.push(Instr::Push(Value::Null));
                return Ok(());
            }
        } else if self.unrolling > 0
            && matches!(name, "count" | "isEmpty")
            && let Some((items, _)) = self.list_literal(base, scope)
        {
            code.push(Instr::Push(if name == "count" {
                Value::Int(items.len() as i64)
            } else {
                Value::Bool(items.is_empty())
            }));
            return Ok(());
        }
        self.emit(base, scope, code)?;
        code.push(Instr::Field(name.into()));
        Ok(())
    }

    fn emit_call(&mut self, name: &str, args: &[Ast], scope: &Scope, code: &mut Vec<Instr>, l: Location) -> Result<()> {
        if name == crate::syntax::PX_CALL {
            return self.emit_pixels(args, l, code);
        }
        if self.emit_pixel_rounding(name, args, scope, code, l)? {
            return Ok(());
        }
        if name == "cubicBezier" {
            if args.len() != 4 {
                return Err(error("cubicBezier takes 4 numbers: cubicBezier(x1, y1, x2, y2)", Some(l)));
            }
            for a in args {
                self.emit(a, scope, code)?;
            }
            code.push(Instr::MakeList(4));
            return Ok(());
        }
        if let Some((enumeration, member, args)) = self.enum_constructor(name, args, scope) {
            let decl = self.file.types.get(&enumeration).cloned();
            if member == "from"
                && let Some(decl) = decl
            {
                if args.len() != 1 {
                    return Err(error(format!("{}.from takes one string argument", crate::syntax::display_name(&enumeration)), Some(l)));
                }
                let allowed = Value::list(decl.bare_cases().map(|c| Value::string(c)).collect());
                let helper = vec![
                    Instr::Push(allowed),
                    Instr::Local(0),
                    Instr::Call(Builtin::Contains, 2),
                    Instr::JumpIfFalse(6),
                    Instr::Local(0),
                    Instr::Jump(7),
                    Instr::Push(Value::Null),
                ];
                let reference = match self.expr_index.get(&helper) {
                    Some(&existing) => existing,
                    None => {
                        self.exprs.push(Expr::new(helper.clone()));
                        let index = self.exprs.len() as i32 - 1;
                        self.expr_index.insert(helper, index);
                        index
                    }
                };
                self.emit(&args[0], scope, code)?;
                code.push(Instr::Apply(reference, 1));
                return Ok(());
            }
            let payload = decl.as_ref().and_then(|d| d.payloads.get(&member)).cloned();
            let Some(payload) = payload.filter(|_| args.len() == 1) else {
                return Err(error("expected an enum case with one payload", Some(l)));
            };
            self.require_type(&args[0], &payload, scope, Some(l), 0)?;
            code.push(Instr::Push(Value::string(&enumeration)));
            code.push(Instr::Push(Value::string(&member)));
            self.emit(&args[0], scope, code)?;
            code.push(Instr::MakeRecord(["$enum", "$case", "$payload"].into_iter().map(Rc::from).collect()));
            return Ok(());
        }
        if name == "match" && !self.user_functions.contains_key(name) {
            refuse(Kind::Function, "match", Some(l))?;
            return self.emit_match(args, scope, code, l);
        }
        if let Some((target, closure_scope)) = self.closure(&Ast::Ident(name.to_owned(), l), scope) {
            let Ast::Lambda(parameters, body, _) = &target else { unreachable!() };
            if parameters.len() != args.len() {
                return Err(error(format!("wrong number of closure arguments for {name}"), Some(l)));
            }
            return self.emit_scoped_call(
                args,
                parameters,
                body,
                scope,
                &closure_scope,
                HashMap::new(),
                &HashMap::new(),
                &[],
                code,
                l,
            );
        }
        let resolved = self.symbol(name, scope.module());
        if self.file.function_types.get(&resolved).is_some_and(|t| t.is_higher_order()) {
            return self.emit_higher_order(name, args, scope, code, l);
        }
        if let Some(&(index, arity)) = self.user_functions.get(&resolved) {
            if args.len() != arity {
                let plural = if arity == 1 { "" } else { "s" };
                return Err(error(format!("{name} takes {arity} argument{plural}"), Some(l)));
            }
            let types = self.file.function_types.get(&resolved).cloned();
            let params = self.pure_declaration(&resolved).map(|f| f.params.clone());
            if let (Some(types), Some(params)) = (types, params) {
                let bindings = if types.generics.is_empty() {
                    HashMap::new()
                } else {
                    self.generic_bindings(&types, &params, args, scope, Some(l), 0)?
                };
                for (parameter, value) in params.iter().zip(args) {
                    if let Some(ty) = types.parameters.get(parameter) {
                        let expected = self.substitute(ty, &types.generics, &bindings);
                        self.require_type(value, &expected, scope, Some(l), 0)?;
                    }
                }
            }
            if self.emit_inlined(&resolved, args, scope, code)? {
                return Ok(());
            }
            for a in args {
                self.emit(a, scope, code)?;
            }
            if let Some(notes) = &mut self.notes {
                notes.applied.insert(resolved);
            }
            code.push(Instr::Apply(index, arity as u8));
            return Ok(());
        }
        if let Some((owner, function)) = name.split_once('.') {
            if !self.imports_library(owner, scope.module())
                && (scope.lookup_local(owner).is_some()
                    || scope.lookup_param(owner).is_some()
                    || (scope.module() == 0 && self.slots.contains_key(owner)))
            {
                let suggestion = if self.user_functions.contains_key(&self.symbol(function, scope.module())) {
                    format!("; write {function}({owner})")
                } else {
                    format!(": a value takes only functions of the standard library, as in {owner}.upper()")
                };
                return Err(error(format!("unknown function {function} on {owner}{suggestion}"), Some(l)));
            }
            self.note_call(name, args, FunctionKind::Pure, None, scope, l);
            let index = self.host_function(name, args.len(), FunctionKind::Pure, l, scope.module())?;
            for a in args {
                self.emit(a, scope, code)?;
            }
            code.push(Instr::Host(index, args.len().min(255) as u8));
            return Ok(());
        }
        if let Some(af) = self.resolved_action_functions.get(name) {
            let message = if af.is_async {
                format!("{name} is async; call it with `await` inside an action")
            } else {
                format!("{name} is an action function; call it inside an action")
            };
            return Err(error(message, Some(l)));
        }
        if let Some(op) = EachOp::named(name) {
            if self.unrolling > 0 && self.emit_quantifier(op, args, scope, code)? {
                return Ok(());
            }
            let has_closure = args.iter().any(|a| self.closure(a, scope).is_some());
            let field = matches!(op, EachOp::Count | EachOp::Find)
                && matches!(args.get(1), Some(Ast::Literal(Value::String(_))));
            if has_closure || (args.len() == 2 && (Builtin::named(name).is_none() || field)) {
                refuse(Kind::Function, name, Some(l))?;
                let wanted = if op == EachOp::Reduce { 3 } else { 2 };
                if args.len() != wanted {
                    let message = if op == EachOp::Reduce {
                        "reduce(list, initial, (acc, x) => …)".to_owned()
                    } else {
                        format!("{name}(list, x => …)")
                    };
                    return Err(error(message, Some(l)));
                }
                for a in &args[..args.len() - 1] {
                    self.emit(a, scope, code)?;
                }
                let element =
                    if self.checks_types() { self.type_of(&args[0], scope, 0).iterated().cloned() } else { None };
                let instr = self.lambda(op, &args[args.len() - 1], element, scope, l)?;
                code.push(instr);
                return Ok(());
            }
        }
        let Some(f) = Builtin::named(name) else {
            let refused = features::find(Kind::Function, name).and_then(|f| features::refusal(f, Status::Partly));
            let message = refused.unwrap_or_else(|| format!("unknown function {name}"));
            return Err(error(format!("{message}{}", conversion_hint(name)), Some(l)));
        };
        if let Some((key, arguments)) = args.split_first()
            && matches!(f, Builtin::L10n | Builtin::L10nPlural)
        {
            self.note_string(key, arguments.len(), scope, l);
        }
        if f == Builtin::JsonDecode {
            return self.emit_json_decode(args, scope, code, l);
        }
        let count = args.len();
        let check = |ok: bool, message: &str| if ok { Ok(()) } else { Err(error(message, Some(l))) };
        use Builtin::*;
        match f {
            JsonParse | JsonEncode | DateParse | ParseInt | ParseDouble => {
                check(count == 1, &format!("{name} takes one argument"))?
            }
            DateFormat | DateDayRange => {
                check((1..=2).contains(&count), &format!("{name} takes a date and an optional time zone"))?
            }
            RegexExtract => check((2..=3).contains(&count), "regexExtract takes string, pattern and optional group")?,
            RegexFindAll => check(
                (2..=4).contains(&count),
                "regexFindAll takes string, pattern, optional limit and optional group",
            )?,
            MergeRecord => check((1..=16).contains(&count), "mergeRecord takes 1…16 records")?,
            IndexOf => check(
                (2..=3).contains(&count),
                "indexOf takes a text or a list, the part to find and an optional start index",
            )?,
            RemoveAt => check(count == 2, "removeAt takes a list and an index")?,
            Oklch => check(count == 1, "oklch takes an sRGB colour [r, g, b]")?,
            Luma => check(count == 1, "luma takes one colour: \"#rrggbb\" or [r, g, b]")?,
            OklchToRGB => check(
                (1..=3).contains(&count),
                "oklchToRGB takes an OKLCH colour [l, c, h], optional steps and an optional chroma factor",
            )?,
            Log => check((1..=2).contains(&count), "log takes a positive number and an optional base")?,
            Darker | Lighter => {
                check((1..=2).contains(&count), &format!("{name} takes a colour and an optional amount 0…1"))?
            }
            Mix => check((2..=3).contains(&count), "mix takes two colours and an optional amount 0…1 of the second")?,
            MixColors => check(
                count == 3 || count == 4,
                "mixColors takes two colours, a fraction from 0 to 1 and an optional space \"hsb\"",
            )?,
            TextRuns => check(
                (2..=3).contains(&count),
                "textRuns takes a string, a list of marks with UTF-16 offset and length, and an optional base span record",
            )?,
            BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | WrapMul | Hash32 => {
                check(count == 2, &format!("{name} takes two integers"))?
            }
            SplitWhitespace | Codepoints | FromCodepoints | EmojiStripSkinTone | EmojiNormalize | KeyLabel => {
                check(count == 1, &format!("{name} takes one argument"))?
            }
            EmojiWithSkinTone => check(count == 2, "emojiWithSkinTone takes an emoji and a skin tone modifier")?,
            DateParts => check((1..=2).contains(&count), "dateParts takes Unix seconds and an optional time zone")?,
            ShortTime => check((2..=3).contains(&count), "shortTime takes an hour, a minute and an optional locale")?,
            Uses12HourClock => check((0..=1).contains(&count), "uses12HourClock takes an optional locale")?,
            DatePattern => check((1..=2).contains(&count), "datePattern takes a date template and an optional locale")?,
            FormatDatePattern => check(
                (2..=5).contains(&count),
                "formatDatePattern takes Unix seconds, a date pattern, an optional locale, an optional time zone and an optional calendar (\"locale\" or \"current\")",
            )?,
            FormatPercent => check(
                (1..=3).contains(&count),
                "formatPercent takes a fraction, an optional maximum of fraction digits and an optional locale",
            )?,
            FormatCompactNumber => {
                check((1..=2).contains(&count), "formatCompactNumber takes an integer and an optional locale")?
            }
            CurrencyName => {
                check((1..=2).contains(&count), "currencyName takes a currency code and an optional locale")?
            }
            FormatUnits => check(
                (2..=6).contains(&count),
                "formatUnits takes an integer, its decimals, optional maximum and minimum fraction digits and optional decimal and grouping separators",
            )?,
            FormatDate => check(
                (1..=4).contains(&count),
                "formatDate takes Unix seconds, a style or date template, an optional locale and an optional time zone",
            )?,
            PercentEncode => check(
                (1..=2).contains(&count),
                "percentEncode takes a text and an optional set: \"path\", \"segment\", \"query\", \"fragment\", \"host\" or \"unreserved\"",
            )?,
            PlaceDisc => check(
                count == 1,
                "placeDisc takes one record: size, step, margin, rects, discs, mode and the fields of the mode",
            )?,
            Capitalize => check(count == 1, "capitalize takes one string")?,
            SymbolAvailable => check(count == 1, "symbolAvailable takes one SF Symbol name")?,
            ImageSize => check(count == 1, "imageSize takes one image name")?,
            Count | Str | Upper | Lower | Trim | IsEmpty | Utf16 | Keys | First | Last | Reverse | Unique | Abs
            | Round | Floor | Ceil | Hex | Compact | Sin | Cos | Tan | Sqrt | Sha256 | Uuid | Base64 | Base64Decode
            | FormatFileSize => check(count == 1, &format!("{name} takes one argument"))?,
            Contains | StartsWith | EndsWith | Split | RegexMatches | Zip | Chunk | Atan2 | Pow => {
                check(count == 2, &format!("{name} takes two arguments"))?
            }
            FormatCurrency => check((1..=2).contains(&count), "formatCurrency takes an amount and a currency code")?,
            RelativeDate => {
                check((1..=2).contains(&count), "relativeDate takes Unix seconds and reference Unix seconds")?
            }
            Clamp | Replace | FilterEq => check(count == 3, &format!("{name} takes three arguments"))?,
            Join | Sum | Sort | Range | Random | Fixed | FormatNumber | FormatDuration => {
                check((1..=2).contains(&count), &format!("{name} takes one or two arguments"))?
            }
            Slice | Substring | PadStart | PadEnd => {
                check((2..=3).contains(&count), &format!("{name} takes two or three arguments"))?
            }
            Hsl => check(
                (3..=4).contains(&count),
                &format!("{name} takes a hue, a saturation, a lightness and an optional alpha"),
            )?,
            MoveAt => check(count == 3, "move takes from: and to:")?,
            _ => {}
        }
        if self.lints
            && matches!(f, RegexMatches | RegexExtract | RegexFindAll)
            && let Some(pattern) = args.get(1)
        {
            self.lint_pattern(name, pattern, scope, l);
        }
        for a in args {
            self.emit(a, scope, code)?;
        }
        code.push(Instr::Call(f, count.min(255) as u8));
        Ok(())
    }

    pub(super) fn lambda(
        &mut self,
        op: EachOp,
        f: &Ast,
        element: Option<LoomType>,
        scope: &Scope,
        l: Location,
    ) -> Result<Instr> {
        let base = scope.local_count();
        if base + op.frame() as i32 > MAX_LOCALS {
            return Err(error(format!("more than {MAX_LOCALS} locals in scope"), Some(l)));
        }
        let resolved = self.closure(f, scope);
        let inner = resolved.as_ref().map_or(scope, |r| &r.1).child();
        inner.set_local_count(base);
        let (params, body) = match resolved.as_ref().map_or(f, |r| &r.0) {
            Ast::Lambda(p, b, _) => {
                if p.len() > op.frame() {
                    return Err(error(format!("this lambda takes at most {} parameters", op.frame()), Some(l)));
                }
                (p.clone(), (**b).clone())
            }
            Ast::Literal(Value::String(field)) => {
                (vec!["@item".to_owned()], Ast::Field(Box::new(Ast::Ident("@item".into(), l)), field.to_string(), None))
            }
            _ => return Err(error("expected a lambda like x => x.value", Some(l))),
        };
        for p in &params {
            inner.bind_local(p, false);
        }
        let item = if op == EachOp::Reduce { 1 } else { 0 };
        if let Some(p) = params.get(item) {
            inner.set_type(p, element);
        }
        if let Some(p) = params.get(item + 1) {
            inner.set_type(p, Some(LoomType::Named("int".into())));
        }
        inner.set_local_count(base + op.frame() as i32);
        let reference = self.expr_ref(&body, &inner)?;
        self.note_lambda(reference, format_args!("{} lambda", op.name()), l, scope.module());
        Ok(Instr::Each(op, reference, base as u8))
    }

    fn emit_match(&mut self, args: &[Ast], scope: &Scope, code: &mut Vec<Instr>, loc: Location) -> Result<()> {
        let usage = || error("use match(value, Enum.case, payload => expression, fallback)", Some(loc));
        if args.len() != 4 {
            return Err(usage());
        }
        let Ast::Field(base, member, _) = &args[1] else { return Err(usage()) };
        let Some(name) = self.enum_reference(base, scope) else { return Err(usage()) };
        let Some(payload) = self.file.types.get(&name).and_then(|t| t.payloads.get(member)).cloned() else {
            return Err(usage());
        };
        let Ast::Lambda(parameters, body, _) = &args[2] else { return Err(usage()) };
        if parameters.len() != 1 {
            return Err(usage());
        }
        let subject_type = self.type_of(&args[0], scope, 0).unwrapped().clone();
        let pattern = LoomType::Named(name.clone());
        if subject_type != LoomType::Unknown && self.canonical(&subject_type) != self.canonical(&pattern) {
            return Err(error(format!("pattern expects {pattern}, got {}", subject_type.beside(&pattern)), Some(loc)));
        }
        if scope.local_count() + EachOp::Map.frame() as i32 > MAX_LOCALS {
            return Err(error("too many locals in match", Some(loc)));
        }
        let subject = Ast::Ident("$subject".into(), loc);
        let frame = scope.child();
        frame.bind_local("$subject", false);
        frame.set_local_count(scope.local_count() + EachOp::Map.frame() as i32);
        let matched = frame.child();
        matched.set_param(&parameters[0], Ast::Field(Box::new(subject), "$payload".into(), None), frame.clone());
        matched.set_type(&parameters[0], Some(payload));
        self.emit(&args[0], scope, code)?;
        code.push(Instr::MakeList(1));
        let local = scope.local_count();
        let mut branch = vec![
            Instr::Local(local),
            Instr::Field("$enum".into()),
            Instr::Push(Value::string(&name)),
            Instr::Binary(BinaryOp::Eq),
            Instr::Local(local),
            Instr::Field("$case".into()),
            Instr::Push(Value::string(member)),
            Instr::Binary(BinaryOp::Eq),
            Instr::Binary(BinaryOp::And),
        ];
        let test = branch.len();
        branch.push(Instr::JumpIfFalse(0));
        self.emit(body, &matched, &mut branch)?;
        let jump = branch.len();
        branch.push(Instr::Jump(0));
        branch[test] = Instr::JumpIfFalse(branch.len() as i32);
        self.emit(&args[3], &frame, &mut branch)?;
        branch[jump] = Instr::Jump(branch.len() as i32);
        self.exprs.push(Expr::new(branch));
        let reference = self.exprs.len() as i32 - 1;
        self.note_lambda(reference, format_args!("match"), loc, scope.module());
        code.push(Instr::Each(EachOp::Map, reference, local as u8));
        code.push(Instr::Push(Value::Int(0)));
        code.push(Instr::Index);
        Ok(())
    }

    fn emit_json_decode(&mut self, args: &[Ast], scope: &Scope, code: &mut Vec<Instr>, l: Location) -> Result<()> {
        let type_name = if args.len() == 2 { self.json_decode_type_name(&args[1], scope) } else { None };
        let Some(type_name) = type_name else { return Err(error("use jsonDecode(text, Type)", Some(l))) };
        let schema = match self.json_schemas.get(&type_name) {
            Some(schema) => schema.clone(),
            None => {
                let mut budget = 1024;
                let schema = self.json_schema(&LoomType::Named(type_name.clone()), 0, &mut budget, l)?;
                self.json_schemas.insert(type_name, schema.clone());
                schema
            }
        };
        self.emit(&args[0], scope, code)?;
        code.push(Instr::Push(schema));
        code.push(Instr::Call(Builtin::JsonDecode, 2));
        Ok(())
    }

    fn json_schema(&self, ty: &LoomType, depth: usize, budget: &mut usize, loc: Location) -> Result<Value> {
        if depth >= 14 || *budget == 0 {
            return Err(error("JSON type is recursive or too large", Some(loc)));
        }
        *budget -= 1;
        let tagged = |tag: &str, v: Value| Value::list(vec![Value::string(tag), v]);
        let record = |pairs: Vec<(String, Value)>| {
            Value::Record(crate::Record::from_pairs(pairs.into_iter().map(|(k, v)| (Rc::from(k.as_str()), v))))
        };
        match ty {
            LoomType::Named(name) => match self.file.types.get(name) {
                Some(decl) => match &decl.shape {
                    TypeShape::Record(fields) => {
                        let mut schema = Vec::new();
                        for (key, field_type) in fields {
                            schema.push((key.clone(), self.json_schema(field_type, depth + 1, budget, loc)?));
                        }
                        Ok(tagged("record", record(schema)))
                    }
                    TypeShape::Enumeration(cases) => {
                        let mut payloads = Vec::new();
                        for (key, payload_type) in &decl.payloads {
                            payloads.push((key.clone(), self.json_schema(payload_type, depth + 1, budget, loc)?));
                        }
                        let bare: Vec<Value> = cases
                            .iter()
                            .filter(|c| !decl.payloads.contains_key(*c))
                            .map(|c| Value::string(c))
                            .collect();
                        let linked = self.modules.as_ref().map_or_else(|| name.clone(), |m| m.type_symbol(name, 0));
                        let fields = vec![
                            ("name".to_owned(), Value::string(&linked)),
                            ("bare".to_owned(), Value::list(bare)),
                            ("payloads".to_owned(), record(payloads)),
                        ];
                        Ok(tagged("enum", record(fields)))
                    }
                },
                None => {
                    self.validate_type(ty, Some(loc), &BTreeSet::new())?;
                    if name == "fn" {
                        return Err(error("closures cannot be decoded", Some(loc)));
                    }
                    Ok(Value::string(name))
                }
            },
            LoomType::Optional(member) => Ok(tagged("optional", self.json_schema(member, depth + 1, budget, loc)?)),
            LoomType::List(member) => Ok(tagged("list", self.json_schema(member, depth + 1, budget, loc)?)),
            LoomType::Dictionary(key, member) => {
                if **key != LoomType::Named("string".into()) {
                    return Err(error("JSON object keys must be strings", Some(loc)));
                }
                Ok(tagged("dictionary", self.json_schema(member, depth + 1, budget, loc)?))
            }
            LoomType::Unknown | LoomType::Null => Err(error("expected a JSON type", Some(loc))),
        }
    }

    pub(super) fn closure(&self, e: &Ast, scope: &Scope) -> Option<(Ast, Scope)> {
        if matches!(e, Ast::Lambda(..)) {
            return Some((e.clone(), scope.clone()));
        }
        if let Ast::Ident(name, _) = e {
            let mut current = scope.lookup_param(name)?;
            loop {
                match current.0.as_ref() {
                    Ast::Lambda(..) => return Some((Rc::unwrap_or_clone(current.0), current.1)),
                    Ast::Ident(next, _) => current = current.1.lookup_param(next)?,
                    _ => return None,
                }
            }
        }
        None
    }

    fn emit_higher_order(
        &mut self,
        name: &str,
        args: &[Ast],
        scope: &Scope,
        code: &mut Vec<Instr>,
        loc: Location,
    ) -> Result<()> {
        let symbol = self.symbol(name, scope.module());
        let function = self.pure_declaration(&symbol).cloned();
        let types = self.file.function_types.get(&symbol).cloned();
        let (Some(function), Some(types)) = (function, types) else {
            return Err(error(format!("wrong number of arguments for {name}"), Some(loc)));
        };
        if function.params.len() != args.len() {
            return Err(error(format!("wrong number of arguments for {name}"), Some(loc)));
        }
        let generics = self.generic_bindings(&types, &function.params, args, scope, Some(loc), 0)?;
        let mut bound: HashMap<String, (Ast, Scope)> = HashMap::new();
        let mut declared_types = HashMap::new();
        let mut values = Vec::new();
        let mut names = Vec::new();
        for (parameter, argument) in function.params.iter().zip(args) {
            if let Some(annotation) = types.parameters.get(parameter) {
                if *annotation == LoomType::Named("fn".into()) {
                    let Some(closure) = self.closure(argument, scope) else {
                        return Err(error(format!("{parameter} expects a closure"), Some(loc)));
                    };
                    bound.insert(parameter.clone(), closure);
                    continue;
                }
                let expected = self.substitute(annotation, &types.generics, &generics);
                self.require_type(argument, &expected, scope, Some(loc), 0)?;
                declared_types.insert(parameter.clone(), expected);
            }
            values.push(argument.clone());
            names.push(parameter.clone());
        }
        let declaration = Scope::root(self.origin(&symbol));
        let unbound = types.generics.iter().filter(|k| !generics.contains_key(*k)).cloned().collect();
        let mut lets = self.file.func_bindings.get(&symbol).map(|b| b.to_vec()).unwrap_or_default();
        for binding in &mut lets {
            binding.declared = binding
                .declared
                .as_ref()
                .filter(|ty| self.substitute(ty, &unbound, &HashMap::new()) == **ty)
                .map(|ty| self.substitute(ty, &types.generics, &generics));
        }
        self.emit_scoped_call(
            &values,
            &names,
            &function.body,
            scope,
            &declaration,
            bound,
            &declared_types,
            &lets,
            code,
            loc,
        )
    }

    fn emit_scoped_call(
        &mut self,
        args: &[Ast],
        parameters: &[String],
        body: &Ast,
        caller: &Scope,
        closure_scope: &Scope,
        bindings: HashMap<String, (Ast, Scope)>,
        declared_types: &HashMap<String, LoomType>,
        lets: &[crate::syntax::PureBinding],
        code: &mut Vec<Instr>,
        loc: Location,
    ) -> Result<()> {
        if self.expansion_depth >= 32 || caller.local_count() + EachOp::Map.frame() as i32 > MAX_LOCALS {
            return Err(error("closure expands too deeply", Some(loc)));
        }
        self.expansion_depth += 1;
        let result = (|| {
            let frame = closure_scope.child();
            frame.set_local_count(caller.local_count());
            frame.bind_local("$arguments", false);
            frame.set_local_count(caller.local_count() + EachOp::Map.frame() as i32);
            let body_scope = frame.child();
            for (name, (value, origin)) in bindings {
                body_scope.set_param(&name, value, origin);
            }
            for (index, name) in parameters.iter().enumerate() {
                let argument = Ast::Index(
                    Box::new(Ast::Ident("$arguments".into(), loc)),
                    Box::new(Ast::Literal(Value::Int(index as i64))),
                );
                body_scope.set_param(name, argument, frame.clone());
                let inferred = self.type_of(&args[index], caller, 0);
                let ty = declared_types
                    .get(name)
                    .filter(|t| !self.compatible(&inferred, t.unwrapped()))
                    .cloned()
                    .unwrap_or(inferred);
                body_scope.set_type(name, Some(ty));
            }
            for arg in args {
                self.emit(arg, caller, code)?;
            }
            code.push(Instr::MakeList(args.len() as u16));
            code.push(Instr::MakeList(1));
            let reference = if lets.is_empty() {
                self.expr_ref(body, &body_scope)?
            } else {
                let size = body_scope.local_count() as usize + lets.len();
                if size > 64 {
                    return Err(error("closure expands too deeply", Some(loc)));
                }
                let mut frame = vec![Instr::Frame(size as u8)];
                self.emit_pure_bindings(lets, body, None, &BTreeSet::new(), &body_scope, loc, &mut frame)?;
                self.intern(frame)
            };
            self.note_lambda(reference, format_args!("closure call"), loc, caller.module());
            code.push(Instr::Each(EachOp::Map, reference, caller.local_count() as u8));
            code.push(Instr::Push(Value::Int(0)));
            code.push(Instr::Index);
            Ok(())
        })();
        self.expansion_depth -= 1;
        result
    }

    pub(super) fn inline_candidate(&self, body: &Ast, module: i32) -> bool {
        let mut nodes = 0;
        self.inline_shape(body, module, &mut nodes) && nodes <= INLINE_NODE_LIMIT
    }

    fn inline_shape(&self, e: &Ast, module: i32, nodes: &mut usize) -> bool {
        *nodes += 1;
        if *nodes > INLINE_NODE_LIMIT {
            return false;
        }
        match e {
            Ast::Literal(_) | Ast::Ident(..) | Ast::EnumCase(_) => true,
            Ast::List(items) | Ast::Interpolation(items) => items.iter().all(|i| self.inline_shape(i, module, nodes)),
            Ast::Record(fields) => fields.iter().all(|f| self.inline_shape(&f.1, module, nodes)),
            Ast::Unary(_, x) | Ast::Field(x, _, _) => self.inline_shape(x, module, nodes),
            Ast::Binary(_, a, b) | Ast::Index(a, b) => {
                self.inline_shape(a, module, nodes) && self.inline_shape(b, module, nodes)
            }
            Ast::Ternary(c, a, b) => {
                self.inline_shape(c, module, nodes)
                    && self.inline_shape(a, module, nodes)
                    && self.inline_shape(b, module, nodes)
            }
            Ast::Call(name, _, _) if name == crate::syntax::PX_CALL => true,
            Ast::Call(name, args, _) => {
                let symbol = self.symbol(name, module);
                let user = self.user_functions.contains_key(&symbol)
                    && !self.file.function_types.get(&symbol).is_some_and(|t| t.is_higher_order());
                let builtin = !user
                    && !name.contains('.')
                    && Builtin::named(name).is_some()
                    && EachOp::named(name).is_none()
                    && name != "cubicBezier"
                    && name != "match";
                (user || builtin) && args.iter().all(|a| self.inline_shape(a, module, nodes))
            }
            Ast::Lambda(..) | Ast::Await { .. } | Ast::Binding(..) => false,
        }
    }

    fn param_uses(name: &str, e: &Ast, uses: &mut ParamUses) {
        match e {
            Ast::Ident(n, _) => {
                if n == name {
                    uses.whole += 1;
                }
            }
            Ast::Literal(_) | Ast::EnumCase(_) | Ast::Binding(..) | Ast::Lambda(..) | Ast::Await { .. } => {}
            Ast::Index(base, index) if matches!((&**base, &**index), (Ast::Ident(n, _), Ast::Literal(Value::Int(_))) if n == name) =>
            {
                let Ast::Literal(Value::Int(k)) = &**index else { unreachable!() };
                *uses.indexes.entry(*k).or_default() += 1;
            }
            Ast::Field(base, field, _) if matches!(&**base, Ast::Ident(n, _) if n == name) => {
                *uses.fields.entry(field.clone()).or_default() += 1;
            }
            Ast::List(items) | Ast::Interpolation(items) => items.iter().for_each(|i| Self::param_uses(name, i, uses)),
            Ast::Record(fields) => fields.iter().for_each(|f| Self::param_uses(name, &f.1, uses)),
            Ast::Unary(_, x) | Ast::Field(x, _, _) => Self::param_uses(name, x, uses),
            Ast::Binary(_, a, b) | Ast::Index(a, b) => {
                Self::param_uses(name, a, uses);
                Self::param_uses(name, b, uses);
            }
            Ast::Ternary(c, a, b) => {
                Self::param_uses(name, c, uses);
                Self::param_uses(name, a, uses);
                Self::param_uses(name, b, uses);
            }
            Ast::Call(_, args, _) => args.iter().for_each(|a| Self::param_uses(name, a, uses)),
        }
    }

    pub(super) fn resolved(&self, e: &Ast, scope: &Scope, depth: usize) -> (Ast, Scope) {
        self.resolve_members(e, scope, depth, false)
    }

    pub(super) fn unrolled_items(&self, e: &Ast, scope: &Scope) -> Option<(Vec<Ast>, Scope)> {
        match self.resolve_members(e, scope, 0, true) {
            (Ast::List(items), s) if items.len() <= 256 => Some((items, s)),
            _ => None,
        }
    }

    fn presence(&self, a: &Ast, b: &Ast, scope: &Scope) -> Option<bool> {
        let subject = match (a, b) {
            (e, Ast::Literal(Value::Null)) | (Ast::Literal(Value::Null), e) => e,
            _ => return None,
        };
        if !matches!(subject, Ast::Ident(..) | Ast::Field(..) | Ast::Index(..)) {
            return None;
        }
        match self.resolve_members(subject, scope, 0, true).0 {
            Ast::Literal(Value::Null) => Some(false),
            Ast::Literal(..) | Ast::Record(..) | Ast::List(..) => Some(true),
            Ast::Call(name, args, _)
                if matches!(name.as_str(), "l10n" | "tr")
                    && matches!(args.as_slice(), [Ast::Literal(Value::String(_))]) =>
            {
                Some(true)
            }
            _ => None,
        }
    }

    fn emit_quantifier(&mut self, op: EachOp, args: &[Ast], scope: &Scope, code: &mut Vec<Instr>) -> Result<bool> {
        let [list, Ast::Lambda(parameters, body, _)] = args else { return Ok(false) };
        if parameters.len() != 1 || !matches!(op, EachOp::Any | EachOp::All) {
            return Ok(false);
        }
        let Some((items, origin)) = self.unrolled_items(list, scope) else { return Ok(false) };
        let decided = op == EachOp::Any;
        let mut pending = Vec::new();
        for item in items {
            let inner = scope.child();
            inner.set_param(&parameters[0], item, origin.clone());
            match self.constant(body, &inner)? {
                None => pending.push(inner),
                Some(v) if v.is_truthy() == decided => {
                    code.push(Instr::Push(Value::Bool(decided)));
                    return Ok(true);
                }
                _ => {}
            }
        }
        if pending.is_empty() {
            code.push(Instr::Push(Value::Bool(!decided)));
        }
        let binary = if decided { BinaryOp::Or } else { BinaryOp::And };
        for (position, inner) in pending.iter().enumerate() {
            let start = code.len();
            if position > 0 {
                code.push(Instr::ShortCircuit(binary, 0));
            }
            self.emit(body, inner, code)?;
            code.push(Instr::Unary(crate::UnaryOp::Not));
            code.push(Instr::Unary(crate::UnaryOp::Not));
            if position > 0 {
                code[start] = Instr::ShortCircuit(binary, code.len() as i32);
            }
        }
        Ok(true)
    }

    pub(super) fn resolve_members(&self, e: &Ast, scope: &Scope, depth: usize, members: bool) -> (Ast, Scope) {
        if !self.charge(1) || depth >= 16 {
            return (e.clone(), scope.clone());
        }
        match e {
            Ast::Ident(name, _) => {
                if scope.lookup_local(name).is_some() {
                    return (e.clone(), scope.clone());
                }
                match scope.lookup_param(name) {
                    Some((ast, s)) => self.resolve_members(&ast, &s, depth + 1, members),
                    None => (e.clone(), scope.clone()),
                }
            }
            Ast::Field(base, key, _) if members => {
                if let (Ast::Record(fields), origin) = self.resolve_members(base, scope, depth + 1, true)
                    && let Some((_, item)) = fields.iter().rev().find(|(k, _)| k == key)
                {
                    return self.resolve_members(item, &origin, depth + 1, true);
                }
                (e.clone(), scope.clone())
            }
            Ast::Index(base, index) if members => {
                if let Ast::Literal(Value::Int(i)) = index.as_ref()
                    && let Ok(i) = usize::try_from(*i)
                    && let (Ast::List(items), origin) = self.resolve_members(base, scope, depth + 1, true)
                    && let Some(item) = items.get(i)
                {
                    return self.resolve_members(item, &origin, depth + 1, true);
                }
                (e.clone(), scope.clone())
            }
            Ast::Call(name, args, _) if members && name == "slice" && args.len() == 3 => {
                if let (Ast::List(items), origin) = self.resolve_members(&args[0], scope, depth + 1, true)
                    && let (Ast::Literal(Value::Int(from)), _) = self.resolve_members(&args[1], scope, depth + 1, true)
                    && let (Ast::Literal(Value::Int(to)), _) = self.resolve_members(&args[2], scope, depth + 1, true)
                {
                    let start = from.clamp(0, items.len() as i64);
                    let end = to.clamp(start, items.len() as i64);
                    return (Ast::List(items[start as usize..end as usize].to_vec()), origin);
                }
                (e.clone(), scope.clone())
            }
            Ast::Call(name, args, l) => {
                if self.closure(&Ast::Ident(name.clone(), *l), scope).is_some()
                    || self.enum_constructor(name, args, scope).is_some()
                {
                    return (e.clone(), scope.clone());
                }
                match self.inlined_body(&self.symbol(name, scope.module()), args, scope, depth + 1) {
                    Some((body, s, _)) => self.resolve_members(&body.body, &s, depth + 1, members),
                    None => (e.clone(), scope.clone()),
                }
            }
            _ => (e.clone(), scope.clone()),
        }
    }

    fn trivial(&self, e: &Ast, scope: &Scope, depth: usize) -> bool {
        if depth >= 16 {
            return false;
        }
        match e {
            Ast::Literal(_) | Ast::EnumCase(_) | Ast::Binding(..) => true,
            Ast::Ident(name, _) => {
                if scope.lookup_local(name).is_some() {
                    return true;
                }
                match scope.lookup_param(name) {
                    Some((ast, s)) => self.trivial(&ast, &s, depth + 1),
                    None => true,
                }
            }
            Ast::Field(b, _, _) => self.trivial(b, scope, depth + 1),
            Ast::Index(b, i) if matches!(&**i, Ast::Literal(_)) => self.trivial(b, scope, depth + 1),
            _ => false,
        }
    }

    fn expansion_count(&self, symbol: &str, depth: usize) -> usize {
        let Some(entry) = self.inline_bodies.get(symbol) else { return 0 };
        if !self.charge(1) || depth >= 16 {
            return 1;
        }
        if let Some(&count) = entry.expansion_counts.borrow().get(&depth) {
            return count;
        }
        let count = self.node_count(&entry.body, None, depth);
        entry.expansion_counts.borrow_mut().insert(depth, count);
        count
    }

    fn node_count(&self, e: &Ast, scope: Option<&Scope>, depth: usize) -> usize {
        if !self.charge(1) || depth >= 16 {
            return 1;
        }
        match e {
            Ast::Ident(name, _) => {
                if let Some(scope) = scope
                    && scope.lookup_local(name).is_none()
                    && let Some((ast, s)) = scope.lookup_param(name)
                {
                    return self.node_count(&ast, Some(&s), depth + 1);
                }
                1
            }
            Ast::Literal(_) | Ast::EnumCase(_) | Ast::Binding(..) | Ast::Lambda(..) | Ast::Await { .. } => 1,
            Ast::List(items) | Ast::Interpolation(items) => {
                items.iter().fold(1, |n, i| add_counts(n, self.node_count(i, scope, depth)))
            }
            Ast::Record(fields) => fields.iter().fold(1, |n, f| add_counts(n, self.node_count(&f.1, scope, depth))),
            Ast::Unary(_, x) | Ast::Field(x, _, _) => add_counts(1, self.node_count(x, scope, depth)),
            Ast::Binary(_, a, b) | Ast::Index(a, b) => {
                add_counts(1, add_counts(self.node_count(a, scope, depth), self.node_count(b, scope, depth)))
            }
            Ast::Ternary(c, a, b) => {
                let branches = add_counts(self.node_count(a, scope, depth), self.node_count(b, scope, depth));
                add_counts(add_counts(1, self.node_count(c, scope, depth)), branches)
            }
            Ast::Call(name, args, _) => {
                let symbol = match (scope, &self.modules) {
                    (Some(s), Some(m)) => m.symbol(name, s.module()),
                    _ => name.clone(),
                };
                let expanded = self.expansion_count(&symbol, depth + 1);
                args.iter().fold(add_counts(1, expanded), |n, a| add_counts(n, self.node_count(a, scope, depth)))
            }
        }
    }

    fn inlined_body(
        &self,
        symbol: &str,
        args: &[Ast],
        caller: &Scope,
        depth: usize,
    ) -> Option<(Rc<super::InlineBody>, Scope, bool)> {
        if !self.inline_enabled
            || depth >= 16
            || self.inline_depth >= INLINE_DEPTH_LIMIT
            || self.inlining.contains(symbol)
        {
            return None;
        }
        let f = self.inline_bodies.get(symbol)?;
        if f.params.len() != args.len() {
            return None;
        }
        let scope = Scope::root(f.module);
        scope.set_local_count(caller.local_count());
        let mut folded = false;
        for (p, a) in f.params.iter().zip(args) {
            let mut uses = ParamUses::default();
            Self::param_uses(p, &f.body, &mut uses);
            if uses.total() <= 1 || self.trivial(a, caller, 0) {
                scope.set_param(p, a.clone(), caller.clone());
                continue;
            }
            if uses.whole != 0 {
                return None;
            }
            let (bound, s) = self.resolved(a, caller, depth + 1);
            match &bound {
                Ast::List(items) => {
                    for (&k, &n) in &uses.indexes {
                        if k < 0 || k as usize >= items.len() || !(n <= 1 || self.trivial(&items[k as usize], &s, 0)) {
                            return None;
                        }
                    }
                    if !uses.fields.is_empty() {
                        return None;
                    }
                }
                Ast::Record(fields) => {
                    for (name, &n) in &uses.fields {
                        let v = fields.iter().rev().find(|f| f.0 == *name)?;
                        if !(n <= 1 || self.trivial(&v.1, &s, 0)) {
                            return None;
                        }
                    }
                    if !uses.indexes.is_empty() {
                        return None;
                    }
                }
                _ => return None,
            }
            scope.set_param(p, bound, s);
            folded = true;
        }
        Some((f.clone(), scope, folded))
    }

    pub(super) fn list_literal(&self, e: &Ast, scope: &Scope) -> Option<(Vec<Ast>, Scope)> {
        if !self.inline_enabled {
            return None;
        }
        match self.resolve_members(e, scope, 0, self.unrolling > 0) {
            (Ast::List(items), s) => Some((items, s)),
            _ => None,
        }
    }

    pub(super) fn record_literal(&self, e: &Ast, scope: &Scope) -> Option<(Vec<(String, Ast)>, Scope)> {
        if !self.inline_enabled {
            return None;
        }
        match self.resolve_members(e, scope, 0, self.unrolling > 0) {
            (Ast::Record(fields), s) => Some((fields, s)),
            _ => None,
        }
    }

    fn emit_inlined(&mut self, symbol: &str, args: &[Ast], scope: &Scope, code: &mut Vec<Instr>) -> Result<bool> {
        let Some((inline, s, folded)) = self.inlined_body(symbol, args, scope, 0) else { return Ok(false) };
        let body = &inline.body;
        if !folded {
            let body_nodes = self.node_count(body, Some(&s), 0);
            if body_nodes == usize::MAX {
                return Ok(false);
            }
            let call_nodes =
                args.iter().fold(1 + INLINE_GROWTH_LIMIT, |n, a| add_counts(n, self.node_count(a, Some(scope), 0)));
            if body_nodes > call_nodes {
                return Ok(false);
            }
        }
        self.inlining.insert(symbol.to_owned());
        self.inline_depth += 1;
        let result = self.emit(body, &s, code);
        self.inlining.remove(symbol);
        self.inline_depth -= 1;
        result.map(|_| true)
    }

    pub(super) fn emit_module_constant(&mut self, name: &str, scope: &Scope, code: &mut Vec<Instr>) -> Result<bool> {
        let Some(modules) = &self.modules else { return Ok(false) };
        let key = modules.symbol(name, scope.module());
        self.emit_module_constant_key(&key, name, code)
    }

    fn emit_prelude_constant(
        &mut self,
        name: &str,
        loc: Location,
        scope: &Scope,
        code: &mut Vec<Instr>,
    ) -> Result<bool> {
        if loc.offset < super::PRELUDE_BASE || scope.module() != 0 {
            return Ok(false);
        }
        let Some(modules) = self.modules.clone() else { return Ok(false) };
        let Some((index, constant)) = modules.prelude.constant(name) else { return Ok(false) };
        if scope.declares_own(name) {
            return Ok(false);
        }
        self.emit_prelude_value(index, constant, name, code)?;
        Ok(true)
    }

    fn emit_prelude_value(
        &mut self,
        index: usize,
        constant: &super::prelude::Constant,
        name: &str,
        code: &mut Vec<Instr>,
    ) -> Result<()> {
        if let Some(Some(value)) = self.prelude_values.get(index) {
            code.push(Instr::Push(value.clone()));
            return Ok(());
        }
        if let Some((value, work)) = &constant.literal {
            self.spend(*work, None)?;
            code.push(Instr::Push(value.clone()));
            return Ok(());
        }
        self.emit_constant(&constant.key, name, &constant.value, constant.loc, super::PRELUDE_MODULE, code)
    }

    fn emit_module_constant_key(&mut self, key: &str, name: &str, code: &mut Vec<Instr>) -> Result<bool> {
        let Some(modules) = self.modules.clone() else { return Ok(false) };
        if let Some((index, constant)) = modules.prelude.constant_at(key) {
            self.emit_prelude_value(index, constant, name, code)?;
            return Ok(true);
        }
        if let Some(value) = self.module_values.get(key) {
            code.push(Instr::Push(value.clone()));
            return Ok(true);
        }
        let Some((expression, loc)) = modules.constants.get(key) else { return Ok(false) };
        self.emit_constant(key, name, expression, *loc, modules.origin(key), code)?;
        Ok(true)
    }

    fn emit_constant(
        &mut self,
        key: &str,
        name: &str,
        expression: &Ast,
        loc: Location,
        module: i32,
        code: &mut Vec<Instr>,
    ) -> Result<()> {
        if let Some(value) = self.folded_literal(expression)? {
            code.push(Instr::Push(value));
            return Ok(());
        }
        if self.constant_stack.len() >= 64 || !self.constant_stack.insert(key.to_owned()) {
            return Err(error(format!("module constant cycle at {name}"), Some(loc)));
        }
        let result = self.emit(expression, &Scope::root(module), code);
        self.constant_stack.remove(key);
        result
    }
}
