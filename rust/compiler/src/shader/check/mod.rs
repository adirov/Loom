mod expressions;
mod loops;

use super::{Declaration, Expr, Id, Item, Location, Result, Stmt, Syntax, type_name};
use loom_shader_program::{
    Binary, Expr as E, Function, Image, Input, Intrinsic, Kind, PathStep, Program, Scalar, Stmt as S, Type, Unary,
    limits,
};
use loops::Span;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    Uniforms,
    Inputs,
    Layer,
    Instance,
    Surface,
}

fn handle(name: &str) -> Option<Handle> {
    Some(match name {
        "LoomUniforms" | "LoomSceneUniforms" => Handle::Uniforms,
        "LoomShaderInputs" => Handle::Inputs,
        "LoomContent" => Handle::Layer,
        "LoomInstance" => Handle::Instance,
        "LoomSurface" => Handle::Surface,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum Binding {
    Local(usize, Type, bool, Option<i64>),
    Global(usize, Type, Option<i64>),
    Handle(Handle),
}
#[derive(Clone, Copy)]
enum Param {
    Value(Type),
    Handle(Handle),
}
struct Signature {
    index: usize,
    params: Vec<Param>,
    returns: Type,
}

struct Typed {
    e: E,
    t: Type,
    literal: bool,
}
impl Typed {
    fn new(e: E, t: Type) -> Self {
        Self { e, t, literal: false }
    }
    fn literal(e: E, t: Type) -> Self {
        Self { e, t, literal: true }
    }
}

struct Checker<'t, 'a> {
    tree: &'t Syntax<'a>,
    program: Program,
    signatures: HashMap<&'a str, Signature>,
    scopes: Vec<HashMap<&'a str, Binding>>,
    changed: HashSet<&'a str>,
    loop_slots: HashSet<usize>,
    iterations: usize,
    held: Vec<S>,
    ranges: HashMap<usize, Span>,
    depth: usize,
    work: usize,
    level: usize,
    deep: Option<Location>,
}

const READER_DEPTH: usize = 128;
const BODY_DEPTH: usize = 8;

fn height(e: &E) -> usize {
    let (a, b, c) = match e {
        E::Argument(a) | E::Unary(_, a) | E::Convert(_, a) | E::Swizzle(a, _) => (Some(a), None, None),
        E::Binary(_, a, b) | E::Index(a, b) => (Some(a), Some(b), None),
        E::Select(a, b, c) => (Some(a), Some(b), Some(c)),
        E::Sample(_, a, level) => (Some(a), level.as_ref(), None),
        E::Call(_, args) | E::Intrinsic(_, args) | E::Construct(_, args) => {
            return 1 + args.iter().map(height).max().unwrap_or(0);
        }
        _ => return 1,
    };
    1 + [a, b, c].into_iter().flatten().map(|e| height(e)).max().unwrap_or(0)
}

fn intrinsic(name: &str) -> Option<Intrinsic> {
    Intrinsic::ALL.iter().copied().find(|f| f.name() == name)
}

pub(super) fn program(tree: &Syntax<'_>, name: &str) -> Result<(Program, Option<Location>)> {
    let mut entry = None;
    let mut other = None;
    for item in &tree.items {
        if let Item::Entry { kind, name: n, body, loc } = item {
            if *n == name {
                entry.get_or_insert((*kind, body, *loc));
            } else {
                other.get_or_insert((*n, *loc));
            }
        }
    }
    let (kind,body,loc)=entry.ok_or_else(|| Location{line:1,column:1}.error(format!("shader {name} must define LOOM_FILL({name}), LOOM_COLOR_EFFECT({name}), LOOM_DISTORTION_EFFECT({name}), LOOM_LAYER_EFFECT({name}), LOOM_INSTANCE({name}), LOOM_MATERIAL({name}) or LOOM_PLACE({name})")))?;
    if let Some((n, at)) = other {
        return Err(at.error(format!(
            "a shader block holds one entry, named like the block; move {n} into its own shader block"
        )));
    }
    let mut globals =
        HashMap::from([("u", Binding::Handle(Handle::Uniforms)), ("inputs", Binding::Handle(Handle::Inputs))]);
    match kind {
        Kind::Layer => {
            globals.insert("layer", Binding::Handle(Handle::Layer));
        }
        Kind::Instance | Kind::Place => {
            globals.insert("instance", Binding::Handle(Handle::Instance));
        }
        Kind::Material => {
            globals.insert("surface", Binding::Handle(Handle::Surface));
        }
        _ => {}
    }
    let mut c = Checker {
        tree,
        program: Program { kind, globals: Vec::new(), global_values: Vec::new(), functions: Vec::new() },
        signatures: HashMap::new(),
        scopes: vec![globals],
        changed: HashSet::new(),
        loop_slots: HashSet::new(),
        iterations: 1,
        held: Vec::new(),
        ranges: HashMap::new(),
        depth: 0,
        work: 0,
        level: 0,
        deep: None,
    };
    for item in &tree.items {
        match item {
            Item::Constant(id) => {
                let statement = &tree.statements[*id];
                if let Stmt::Declare(type_name_str, _, decls) = &statement.kind {
                    let ty = type_name(type_name_str)
                        .ok_or_else(|| statement.loc.error(format!("unknown type {type_name_str}")))?;
                    c.begin(Type::FLOAT4, &[]);
                    c.scopes.truncate(1);
                    for d in decls {
                        c.check_name(d.name, d.loc)?;
                        let binding = c.constant(d, ty)?;
                        c.scopes[0].insert(d.name, binding);
                    }
                    c.program.functions.pop();
                }
            }
            Item::Function { returns, name, params, body, loc } => {
                c.check_name(name, *loc)?;
                if type_name(name).is_some()
                    || intrinsic(name).is_some()
                    || matches!(*name, "loom_color" | "loom_arg" | "select" | "any" | "all")
                {
                    return Err(loc.error(format!("{name} is the name of a built-in function")));
                }
                if c.program.functions.len() >= limits::FUNCTIONS - 1 {
                    return Err(loc.error("a shader has at most 127 functions"));
                }
                let returns = type_name(returns).ok_or_else(|| {
                    loc.error(if *returns == "void" {
                        "shader functions return a value".into()
                    } else {
                        format!("unknown type {returns}")
                    })
                })?;
                c.begin(returns, body);
                let mut parameters = Vec::new();
                for p in params {
                    if let Some(h) = handle(p.ty) {
                        parameters.push(Param::Handle(h));
                        continue;
                    }
                    if p.reference {
                        return Err(p.loc.error("references are not part of Loom shaders; return a value instead"));
                    }
                    let ty = type_name(p.ty).ok_or_else(|| p.loc.error(format!("unknown type {}", p.ty)))?;
                    parameters.push(Param::Value(ty));
                }
                for (p, param) in params.iter().zip(&parameters) {
                    if let Param::Value(t) = param {
                        let slot = c.allocate(*t, p.loc)?;
                        c.bind(p.name, Binding::Local(slot, *t, false, None), p.loc)?;
                    }
                }
                for (p, param) in params.iter().zip(&parameters) {
                    if let Param::Handle(h) = param {
                        c.bind(p.name, Binding::Handle(*h), p.loc)?;
                    }
                }
                let index = c.program.functions.len() - 1;
                c.program.functions[index].parameters = c.program.functions[index].locals.len();
                c.program.functions[index].body = c.block(body)?;
                c.signatures.insert(name, Signature { index, params: parameters, returns });
            }
            Item::Entry { .. } => {}
        }
    }
    c.begin(kind.returns(), body);
    let mut code = Vec::new();
    if !matches!(kind, Kind::Material | Kind::Place) {
        let slot = c.allocate(Type::FLOAT2, loc)?;
        c.bind("position", Binding::Local(slot, Type::FLOAT2, false, None), loc)?;
        code.push(S::Assign(slot, vec![], E::Input(Input::Position)));
    }
    if kind == Kind::Color {
        let slot = c.allocate(Type::FLOAT4, loc)?;
        c.bind("color", Binding::Local(slot, Type::FLOAT4, false, None), loc)?;
        code.push(S::Assign(slot, vec![], E::Input(Input::Color)));
    }
    c.scopes.push(HashMap::new());
    code.extend(c.block(body)?);
    c.function().body = code;
    c.program.validate().map_err(|m| loc.error(format!("internal shader check failed: {m}")))?;
    Ok((c.program, c.deep))
}

fn literal(e: &E) -> bool {
    match e {
        E::Float(_) | E::Int(_) | E::Uint(_) | E::Bool(_) => true,
        E::Construct(_, args) => args.iter().all(literal),
        E::Unary(Unary::Negate, a) => literal(a),
        _ => false,
    }
}
fn zero(t: Type) -> E {
    let v = match t.scalar {
        Scalar::Float => E::Float(0.),
        Scalar::Uint => E::Uint(0),
        Scalar::Int => E::Int(0),
        Scalar::Bool => E::Bool(false),
    };
    if t.is_scalar() { v } else { E::Construct(t, vec![v; if t.is_matrix() { t.components() } else { 1 }]) }
}

impl<'t, 'a> Checker<'t, 'a> {
    fn at(&self, id: Id) -> Location {
        self.tree.expressions[id].loc
    }

    fn begin(&mut self, returns: Type, body: &[Id]) {
        self.changed.clear();
        let mut pending = body.to_vec();
        while let Some(id) = pending.pop() {
            match &self.tree.statements[id].kind {
                Stmt::Step(target, _) | Stmt::Assign(target, ..) => {
                    let mut node = *target;
                    loop {
                        match self.tree.expressions[node].kind {
                            Expr::Member(base, _) | Expr::Index(base, _) => node = base,
                            Expr::Name(n) => {
                                self.changed.insert(n);
                                break;
                            }
                            _ => break,
                        }
                    }
                }
                Stmt::Block(b) => pending.extend(b),
                Stmt::Branch(_, y, n) => {
                    pending.push(*y);
                    pending.extend(n);
                }
                Stmt::Loop { body, .. } => pending.push(*body),
                _ => {}
            }
        }
        self.scopes.truncate(1);
        self.scopes.push(HashMap::new());
        self.loop_slots.clear();
        self.iterations = 1;
        self.ranges.clear();
        self.held.clear();

        self.program.functions.push(Function { parameters: 0, locals: vec![], returns, body: vec![] });
    }
    fn function(&mut self) -> &mut Function {
        let index = self.program.functions.len() - 1;
        &mut self.program.functions[index]
    }

    fn check_name(&self, name: &str, loc: Location) -> Result<()> {
        if self.signatures.contains_key(name) || self.scopes[0].contains_key(name) {
            return Err(loc.error(format!("{name} is declared twice")));
        }
        Ok(())
    }
    fn lookup(&self, name: &str) -> Option<Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }

    fn bind(&mut self, name: &'a str, b: Binding, loc: Location) -> Result<()> {
        let i = self.scopes.len() - 1;
        if self.scopes[i].contains_key(name) {
            return Err(loc.error(format!("{name} is declared twice")));
        }
        if self.signatures.contains_key(name) || type_name(name).is_some() {
            return Err(loc.error(format!("{name} is the name of a type or function")));
        }
        self.scopes[i].insert(name, b);
        Ok(())
    }

    fn allocate(&mut self, t: Type, loc: Location) -> Result<usize> {
        let locals = &mut self.function().locals;
        if locals.len() >= limits::LOCALS {
            return Err(loc.error("a shader function has at most 1024 variables"));
        }
        locals.push(t);
        Ok(locals.len() - 1)
    }
    fn array_size(&self, id: Id) -> Result<usize> {
        self.const_int(id)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=limits::ARRAY_LENGTH).contains(n))
            .ok_or_else(|| self.at(id).error("an array size is a constant from 1 to 256"))
    }
    fn initial(&mut self, d: &Declaration<'_>, ty: Type, constant: bool) -> Result<(E, Option<i64>)> {
        let Some(id) = d.value else {
            if constant {
                return Err(d.loc.error(format!("constant {} needs a value", d.name)));
            }
            return Ok((zero(ty), None));
        };
        if let Expr::List(items) = &self.tree.expressions[id].kind {
            if items.len() != 1 {
                return Err(self.at(id).error(format!("{} takes one value", d.name)));
            }
            return Ok((self.convert(items[0], ty)?, None));
        }
        let v = self.convert(id, ty)?;
        let folded = if constant && matches!(ty, Type::INT | Type::UINT) { self.const_int(id) } else { None };
        Ok((v, folded))
    }
    fn array_items(&self, d: &Declaration<'_>, n: usize) -> Result<&'t [Id]> {
        let Some(id) = d.value else { return Ok(&[]) };
        if let Expr::List(items) = &self.tree.expressions[id].kind
            && items.len() <= n
        {
            return Ok(items);
        }
        Err(self.at(id).error(format!("array {} takes a list of at most {n} values", d.name)))
    }
    fn constant(&mut self, d: &Declaration<'_>, ty: Type) -> Result<Binding> {
        let Some(id) = d.value else {
            return Err(d.loc.error(format!("constant {} needs a value", d.name)));
        };
        let slot = self.program.globals.len();
        if slot >= limits::LOCALS {
            return Err(d.loc.error("too many constants"));
        }
        let (t, values, folded) = if let Some(size) = d.size {
            let n = self.array_size(size)?;
            let mut values = Vec::with_capacity(n);
            for &item in self.array_items(d, n)? {
                values.push(self.convert(item, ty)?);
            }
            values.resize_with(n, || zero(ty));
            (Type { count: n as u16, ..ty }, values, None)
        } else {
            let (value, folded) = self.initial(d, ty, true)?;
            (ty, vec![value], folded)
        };
        if !values.iter().all(literal) {
            return Err(self.at(id).error(format!("constant {} takes literal values", d.name)));
        }
        self.program.globals.push(t);
        self.program.global_values.push(values);
        Ok(Binding::Global(slot, t, folded))
    }

    fn declare(&mut self, name: &str, constant: bool, decls: &[Declaration<'a>], loc: Location) -> Result<Vec<S>> {
        let ty = type_name(name).ok_or_else(|| {
            loc.error(if handle(name).is_some() {
                format!("{name} values are provided by Loom; read u, inputs, layer, instance or surface directly")
            } else {
                format!("unknown type {name}")
            })
        })?;
        let mut out = Vec::new();
        for d in decls {
            let binding = if let Some(size) = d.size {
                if constant && d.value.is_some() {
                    let before = self.held.len();
                    if let Ok(hoisted) = self.constant(d, ty) {
                        self.bind(d.name, hoisted, d.loc)?;
                        continue;
                    }
                    self.held.truncate(before);
                }
                let n = self.array_size(size)?;
                let array = Type { count: n as u16, ..ty };
                let slot = self.allocate(array, d.loc)?;
                let items = self.array_items(d, n)?;
                for k in 0..n {
                    let value = if let Some(&id) = items.get(k) { self.convert(id, ty)? } else { zero(ty) };
                    out.append(&mut self.held);
                    out.push(S::Assign(slot, vec![PathStep::Index(E::Int(k as i32))], value));
                }
                Binding::Local(slot, array, constant, None)
            } else {
                let (value, folded) = self.initial(d, ty, constant)?;
                let slot = self.allocate(ty, d.loc)?;
                if ty == Type::INT
                    && !self.changed.contains(d.name)
                    && let Some(id) = d.value
                    && let Some(range) = self.range(id)
                {
                    self.ranges.insert(slot, range);
                }
                out.append(&mut self.held);
                out.push(S::Assign(slot, vec![], value));
                Binding::Local(slot, ty, constant, folded)
            };
            self.bind(d.name, binding, d.loc)?;
        }
        Ok(out)
    }
    fn block(&mut self, body: &[Id]) -> Result<Vec<S>> {
        self.scopes.push(HashMap::new());
        let mut out = Vec::new();
        for &id in body {
            let mut made = self.statement(id)?;
            let first = out.len();
            out.append(&mut self.held);
            out.append(&mut made);
            let statement = &self.tree.statements[id];
            if !matches!(statement.kind, Stmt::Block(_)) {
                self.measure(&out[first..], statement.loc);
            }
        }
        self.scopes.pop();
        Ok(out)
    }
    fn nested(&mut self, body: Id) -> Result<Vec<S>> {
        self.level += 1;
        let made = self.block(&[body]);
        self.level -= 1;
        made
    }
    fn measure(&mut self, made: &[S], loc: Location) {
        let tallest = made.iter().map(|s| match s {
            S::Assign(_, path, e) => path.iter().fold(height(e), |most, step| {
                most.max(match step {
                    PathStep::Index(i) => 2 + height(i),
                    PathStep::Swizzle(_) => 3,
                })
            }),
            S::Branch(e, ..) | S::Result(Some(e)) => height(e),
            _ => 1,
        });
        if self.deep.is_none() && tallest.max().is_some_and(|n| BODY_DEPTH + 2 * self.level + n >= READER_DEPTH) {
            self.deep = Some(loc);
        }
    }
    fn condition(&mut self, id: Id) -> Result<E> {
        let v = self.expr(id)?;
        if v.t != Type::BOOL {
            return Err(self.at(id).error(format!("a condition is a bool; got {}", v.t)));
        }
        Ok(v.e)
    }
    fn statement(&mut self, id: Id) -> Result<Vec<S>> {
        let s = &self.tree.statements[id];
        Ok(vec![match &s.kind {
            Stmt::Empty => return Ok(vec![]),
            Stmt::Block(body) => return self.block(body),
            Stmt::Declare(name, c, decls) => return self.declare(name, *c, decls, s.loc),
            Stmt::Assign(target, op, v) => self.assign(*target, op, Some(*v))?,
            Stmt::Step(target, d) => self.assign(*target, if *d > 0 { "+=" } else { "-=" }, None)?,
            Stmt::Branch(c, yes, no) => {
                let test = self.condition(*c)?;
                let mut out = std::mem::take(&mut self.held);
                let a = self.nested(*yes)?;
                let b = if let Some(n) = no { self.nested(*n)? } else { vec![] };
                out.push(S::Branch(test, a, b));
                return Ok(out);
            }
            Stmt::Loop { initial, condition, step, body } => {
                return self.for_loop(*initial, *condition, *step, *body, s.loc);
            }
            Stmt::Return(v) => {
                let t = self.function().returns;
                let Some(id) = v else {
                    return Err(s.loc.error(format!("return needs a value of type {t}")));
                };
                S::Result(Some(self.convert(*id, t)?))
            }
            Stmt::Break | Stmt::Continue => {
                if self.loop_slots.is_empty() {
                    return Err(s.loc.error("break and continue belong in a for loop"));
                }
                if matches!(s.kind, Stmt::Break) { S::Exit } else { S::Skip }
            }
        }])
    }
}
