mod actions;
mod cps;
mod exprs;
mod lint;
mod modifiers;
mod modules;
mod pixels;
mod scene3d;
mod types;
mod views;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::{Action, Builtin, Document, EachOp, Expr, Instr, Node, NodeKind, Record, Source, StateSlot, Value};

use crate::contract::{Contract, Notes};
use crate::features::{self, Kind, Status};
use crate::libraries::{FunctionKind, Libraries};
use crate::syntax::{ActionFunction, Expr as Ast, FileAst, Location, LoomType, PureBinding, PureFunction, View};
use crate::{CompileError, Lexer, Parser};

pub(crate) use modules::ModuleGraph;
pub use modules::ModuleSource;

pub(crate) type Result<T> = std::result::Result<T, CompileError>;

pub(crate) const PRELUDE_BASE: u64 = 1 << 40;
const MAX_LOCALS: i32 = crate::limits::ACTION_LOCALS as i32;
const LITERAL_CHUNK: usize = 64;
const CODE_LIMIT: usize = 4096;

#[derive(Clone)]
pub(crate) struct Scope(Rc<ScopeData>);

pub(crate) struct ScopeData {
    parent: Option<Scope>,
    locals: RefCell<HashMap<String, i32>>,
    local_types: RefCell<HashMap<String, LoomType>>,
    params: RefCell<HashMap<String, (Ast, Scope)>>,
    component_slots: RefCell<Option<Rc<ComponentSlots>>>,
    caller: RefCell<Option<Scope>>,
    local_count: Cell<i32>,
    lifted: Cell<Option<(i32, i32)>>,
    mutables: RefCell<HashSet<String>>,
    depth: usize,
    module: i32,
    in_component: bool,
}

impl Scope {
    fn make(parent: Option<&Scope>, module: i32, in_component: bool) -> Scope {
        Scope(Rc::new(ScopeData {
            parent: parent.cloned(),
            locals: RefCell::default(),
            local_types: RefCell::default(),
            params: RefCell::default(),
            component_slots: RefCell::default(),
            caller: RefCell::default(),
            local_count: Cell::new(parent.map_or(0, Scope::local_count)),
            lifted: Cell::new(None),
            mutables: RefCell::default(),
            depth: parent.map_or(0, |p| p.0.depth) + 1,
            module: parent.map_or(module, |p| p.0.module),
            in_component: parent.map_or(in_component, |p| p.0.in_component),
        }))
    }

    pub(crate) fn root(module: i32) -> Scope {
        Scope::make(None, module, false)
    }

    pub(crate) fn component(module: i32) -> Scope {
        Scope::make(None, module, true)
    }

    pub(crate) fn child(&self) -> Scope {
        Scope::make(Some(self), 0, false)
    }

    pub(crate) fn same(&self, other: &Scope) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn module(&self) -> i32 {
        self.0.module
    }

    pub(crate) fn depth(&self) -> usize {
        self.0.depth
    }

    pub(crate) fn in_component(&self) -> bool {
        self.0.in_component
    }

    pub(crate) fn local_count(&self) -> i32 {
        self.0.local_count.get()
    }

    pub(crate) fn set_local_count(&self, count: i32) {
        self.0.local_count.set(count);
    }

    pub(crate) fn set_local(&self, name: &str, index: i32) {
        self.0.locals.borrow_mut().insert(name.to_owned(), index);
    }

    pub(crate) fn set_param(&self, name: &str, value: Ast, scope: Scope) {
        self.0.params.borrow_mut().insert(name.to_owned(), (value, scope));
    }

    pub(crate) fn params(&self) -> HashMap<String, (Ast, Scope)> {
        self.0.params.borrow().clone()
    }

    pub(crate) fn set_params(&self, params: HashMap<String, (Ast, Scope)>) {
        *self.0.params.borrow_mut() = params;
    }

    pub(crate) fn set_type(&self, name: &str, ty: Option<LoomType>) {
        let mut types = self.0.local_types.borrow_mut();
        match ty {
            Some(ty) => types.insert(name.to_owned(), ty),
            None => types.remove(name),
        };
    }

    pub(crate) fn local_types(&self) -> HashMap<String, LoomType> {
        self.0.local_types.borrow().clone()
    }

    pub(crate) fn set_local_types(&self, types: HashMap<String, LoomType>) {
        *self.0.local_types.borrow_mut() = types;
    }

    pub(crate) fn set_slots(&self, slots: Option<Rc<ComponentSlots>>) {
        *self.0.component_slots.borrow_mut() = slots;
    }

    pub(crate) fn set_caller(&self, caller: Scope) {
        *self.0.caller.borrow_mut() = Some(caller);
    }

    pub(crate) fn lookup_type(&self, name: &str) -> Option<LoomType> {
        if let Some(ty) = self.0.local_types.borrow().get(name) {
            return Some(ty.clone());
        }
        if self.0.locals.borrow().contains_key(name) {
            return Some(LoomType::Unknown);
        }
        if self.0.params.borrow().contains_key(name) {
            return None;
        }
        self.0.parent.as_ref()?.lookup_type(name)
    }

    pub(crate) fn set_lifted(&self, index: i32, tag: i32) {
        self.0.lifted.set(Some((index, tag)));
    }

    pub(crate) fn lookup_lifted(&self) -> Option<(i32, i32)> {
        if self.0.locals.borrow().contains_key("lifted") || self.0.params.borrow().contains_key("lifted") {
            return None;
        }
        if let Some(lifted) = self.0.lifted.get() {
            return Some(lifted);
        }
        if let Some(p) = &self.0.parent {
            return p.lookup_lifted();
        }
        self.0.caller.borrow().as_ref()?.lookup_lifted()
    }

    pub(crate) fn lookup_local(&self, name: &str) -> Option<i32> {
        if let Some(&l) = self.0.locals.borrow().get(name) {
            return Some(l);
        }
        if self.0.params.borrow().contains_key(name) {
            return None;
        }
        if let Some(p) = &self.0.parent {
            return p.lookup_local(name);
        }
        self.0.caller.borrow().as_ref()?.lookup_local(name)
    }

    pub(crate) fn declares_own(&self, name: &str) -> bool {
        if self.0.locals.borrow().contains_key(name) || self.0.params.borrow().contains_key(name) {
            return true;
        }
        self.0.parent.as_ref().is_some_and(|p| p.declares_own(name))
    }

    pub(crate) fn lookup_param(&self, name: &str) -> Option<(Ast, Scope)> {
        if self.0.locals.borrow().contains_key(name) {
            return None;
        }
        if let Some(p) = self.0.params.borrow().get(name) {
            return Some(p.clone());
        }
        self.0.parent.as_ref()?.lookup_param(name)
    }

    pub(crate) fn slots_in_scope(&self) -> Option<Rc<ComponentSlots>> {
        if let Some(slots) = self.0.component_slots.borrow().as_ref() {
            return Some(slots.clone());
        }
        self.0.parent.as_ref()?.slots_in_scope()
    }

    pub(crate) fn lookup_mutable(&self, name: &str) -> Option<i32> {
        if let Some(&l) = self.0.locals.borrow().get(name) {
            return self.0.mutables.borrow().contains(name).then_some(l);
        }
        if self.0.params.borrow().contains_key(name) {
            return None;
        }
        self.0.parent.as_ref()?.lookup_mutable(name)
    }

    pub(crate) fn bind_local(&self, name: &str, mutable: bool) {
        self.0.params.borrow_mut().remove(name);
        let index = self.local_count();
        self.0.locals.borrow_mut().insert(name.to_owned(), index);
        self.set_local_count(index + 1);
        if mutable {
            self.0.mutables.borrow_mut().insert(name.to_owned());
        } else {
            self.0.mutables.borrow_mut().remove(name);
        }
    }

    pub(crate) fn bind_constant(&self, name: &str, value: Value, constants: &Scope) {
        self.0.locals.borrow_mut().remove(name);
        self.0.mutables.borrow_mut().remove(name);
        self.set_param(name, Ast::Literal(value), constants.clone());
    }
}

pub(crate) struct SlotBinding {
    parameters: Vec<String>,
    body: Vec<View>,
}

pub(crate) struct ComponentSlots {
    scope: Scope,
    bindings: HashMap<String, SlotBinding>,
    unused: RefCell<BTreeSet<String>>,
}

pub(crate) struct InlineBody {
    params: Vec<String>,
    body: Ast,
    module: i32,
    expansion_counts: RefCell<HashMap<usize, usize>>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CpsContext {
    next_action: i32,
    catch_action: i32,
    catch_local: i32,
    anim_duration: i32,
    return_target: i32,
    return_local: i32,
    helper_depth: usize,
}

impl CpsContext {
    fn new() -> CpsContext {
        CpsContext {
            next_action: -1,
            catch_action: -1,
            catch_local: -1,
            anim_duration: 0,
            return_target: -1,
            return_local: -1,
            helper_depth: 0,
        }
    }
}

pub(crate) struct CpsWorkItem {
    action: i32,
    statements: Vec<crate::syntax::Stmt>,
    scope: Scope,
    context: CpsContext,
}

pub(crate) struct Codegen<'a> {
    trust: crate::Trust,
    file: Rc<FileAst>,
    pure_index: HashMap<String, usize>,
    nodes: Vec<Node>,
    exprs: Vec<Expr>,
    expr_index: HashMap<Vec<Instr>, i32>,
    lifted_loops: i32,
    actions: Vec<Action>,
    action_indices: HashMap<Action, i32>,
    indexed_action_count: usize,
    slots: HashMap<String, i32>,
    expansion_depth: usize,
    expansions: usize,
    work: usize,
    work_location: Option<Location>,
    libraries: &'a Libraries,
    functions: Vec<String>,
    modules: Option<Rc<ModuleGraph>>,
    constant_stack: HashSet<String>,
    module_values: HashMap<String, Value>,
    user_functions: HashMap<String, (i32, usize)>,
    inline_bodies: HashMap<String, Rc<InlineBody>>,
    inlining: HashSet<String>,
    inline_depth: usize,
    inline_enabled: bool,
    resolved_action_functions: BTreeMap<String, ActionFunction>,
    pending_cps: Vec<CpsWorkItem>,
    generated_action_count: usize,
    async_temp_counter: usize,
    foldable: HashMap<i32, bool>,
    json_schemas: HashMap<String, Value>,
    warnings: Vec<CompileError>,
    lints: bool,
    dynamic_repeat_warnings: HashMap<i32, CompileError>,
    constant_repeat_slots: HashMap<i32, i32>,
    linted_padding: HashSet<u64>,
    linted_transparent: HashSet<String>,
    linted_theme: HashSet<(i32, u64, String)>,
    prelude_components: HashSet<String>,
    in_3d: bool,
    panel_3d: bool,
    fold_exceeded: bool,
    constant_scope: Scope,
    pixels: bool,
    scale_slot: i32,
    uses_pixels: bool,
    lengths: Vec<f64>,
    pixel_lets: HashMap<String, Ast>,
    notes: Option<Notes>,
}

pub struct Compiled {
    pub document: Document,
    pub warnings: Vec<CompileError>,
}

fn error(message: impl Into<String>, loc: Option<Location>) -> CompileError {
    let loc = loc.unwrap_or_default();
    let mut e = CompileError::new(message, loc.line, loc.column);
    e.origin = loc.offset / PRELUDE_BASE;
    e
}

fn refuse(kind: Kind, name: &str, loc: Option<Location>) -> Result<()> {
    if kind == Kind::Modifier
        && matches!(
            name,
            "pixelSnap"
                | "pixelCenter"
                | "ceilShares"
                | "hitThrough"
                | "belowNatives"
                | "onAppear"
                | "onDisappear"
                | "busy"
                | "smoothFonts"
                | "onTextAction"
                | "onFlight"
        )
    {
        return Ok(());
    }
    match features::find(kind, name).and_then(|f| features::refusal(f, Status::Partly)) {
        Some(message) => Err(error(message, loc)),
        None => Ok(()),
    }
}

mod prelude;
pub use prelude::Prelude;

pub type Resolver<'r> = &'r dyn Fn(&str, Option<&str>) -> std::result::Result<ModuleSource, String>;

pub(crate) fn compile(source: &str, options: &crate::Options) -> Result<Compiled> {
    let mut codegen = codegen(source, options, options.lints)?;
    let document = codegen.run().map_err(|e| codegen.placed(e))?;
    Ok(Compiled { document, warnings: codegen.warnings })
}

pub(crate) fn contract(source: &str, options: &crate::Options) -> Result<Contract> {
    let libraries = options.libraries;
    let mut codegen = codegen(source, options, false)?;
    codegen.notes = Some(Notes::default());
    let document = codegen.run().map_err(|e| codegen.placed(e))?;
    let mut notes = codegen.notes.take().unwrap_or_default();
    codegen.notes = Some(Notes::default());
    let own = Libraries::standard();
    notes.calls.retain(|c| own.function(&c.name).is_none());
    notes.modules = codegen.file.module_imports.iter().map(|m| (m.path.clone(), m.loc)).collect();
    let mut imported = codegen.file.imports.clone();
    imported.extend(codegen.modules.iter().flat_map(|m| m.imports.values().flatten().cloned()));
    imported.retain(|name| libraries.library(name) != own.library(name));
    let global = Scope::root(0);
    let type_of = |name: &str| codegen.type_of(&Ast::Ident(name.to_owned(), Location::default()), &global, 0);
    Ok(Contract::new(&codegen.file, &document, notes, imported.into_iter().collect(), type_of))
}

fn codegen<'a>(source: &str, options: &crate::Options<'a>, lints: bool) -> Result<Codegen<'a>> {
    let crate::Options { trust, prelude, libraries, resolver, source_id, pixels, .. } = *options;
    if trust != crate::Trust::App && source.len() > 1 << 20 {
        return Err(CompileError::new("source is larger than 1 MiB", 1, 1));
    }
    let tokens = Lexer::new(source, 0, 1).tokens()?;
    let mut file = Parser::new(tokens, false).file(false)?;
    let mut pixel_lets = HashMap::new();
    if pixels {
        let mut names = HashSet::new();
        loop {
            let found = file.state.iter().find(|(name, e, _)| {
                !names.contains(name)
                    && file.constant_names.contains(name)
                    && (pixels::mentions_pixels(e) || pixels::names_any(e, &names))
            });
            let Some((name, _, _)) = found else { break };
            names.insert(name.clone());
        }
        let (lets, state): (Vec<_>, Vec<_>) =
            std::mem::take(&mut file.state).into_iter().partition(|(name, _, _)| names.contains(name));
        file.state = state;
        pixel_lets = lets.into_iter().map(|(name, e, _)| (name, e)).collect();
    }
    let mut graph: Option<ModuleGraph> = None;
    if let Some(first) = file.module_imports.first() {
        let builtin_only = file.module_imports.iter().all(|m| m.path.starts_with("loom:"));
        if resolver.is_none() && !builtin_only {
            return Err(error("module imports require a resolver", Some(first.loc)));
        }
        let (linked, linked_graph) = modules::link(file, resolver, source_id)?;
        file = linked;
        graph = Some(linked_graph);
    }
    let mut prelude_components = HashSet::new();
    if let Some(prelude) = prelude {
        let texts = graph.as_mut().map(|g| std::mem::take(&mut g.texts)).unwrap_or_default();
        let prelude = prelude.resolve(source, &texts)?;
        for (name, ty) in prelude.types {
            file.types.entry(name).or_insert(ty);
        }
        for function in prelude.functions {
            let name = &function.name;
            if let Some(loc) = file
                .functions
                .iter()
                .find(|f| f.name == *name)
                .map(|f| f.loc)
                .or_else(|| file.action_functions.get(name).map(|f| f.loc))
            {
                return Err(error(format!("func {name} has the name of a prelude func; rename it"), Some(loc)));
            }
            if let Some(g) = graph.as_mut() {
                for visible in g.visible.values_mut() {
                    visible.entry(name.clone()).or_insert_with(|| name.clone());
                }
            }
            file.functions.push(function);
        }
        file.function_types.extend(prelude.function_types);
        file.func_bindings.extend(prelude.func_bindings);
        if let Some(g) = graph.as_mut() {
            g.prelude = prelude.components.clone();
        }
        for (name, component) in &prelude.components {
            if !file.components.contains_key(name) {
                file.components.insert(name.clone(), component.clone());
                prelude_components.insert(name.clone());
            }
        }
        if !prelude.state.is_empty() {
            let mut linked = graph.take().unwrap_or_default();
            linked.prelude = prelude.components.clone();
            linked.add_prelude_constants(&prelude.state);
            graph = Some(linked);
        }
    }
    let mut codegen = Codegen::new(file, libraries, graph, lints, trust);
    codegen.prelude_components = prelude_components;
    codegen.pixels = pixels;
    codegen.scale_slot = codegen.file.state.len() as i32;
    codegen.pixel_lets = pixel_lets;
    Ok(codegen)
}

impl<'a> Codegen<'a> {
    fn new(
        file: FileAst,
        libraries: &'a Libraries,
        modules: Option<ModuleGraph>,
        lints: bool,
        trust: crate::Trust,
    ) -> Codegen<'a> {
        let mut pure_index = HashMap::new();
        for (i, f) in file.functions.iter().enumerate() {
            pure_index.entry(f.name.clone()).or_insert(i);
        }
        Codegen {
            trust,
            file: Rc::new(file),
            pure_index,
            nodes: Vec::new(),
            exprs: Vec::new(),
            expr_index: HashMap::new(),
            lifted_loops: 0,
            actions: Vec::new(),
            action_indices: HashMap::new(),
            indexed_action_count: 0,
            slots: HashMap::new(),
            expansion_depth: 0,
            expansions: 0,
            work: 0,
            work_location: None,
            libraries,
            functions: Vec::new(),
            modules: modules.map(Rc::new),
            constant_stack: HashSet::new(),
            module_values: HashMap::new(),
            user_functions: HashMap::new(),
            inline_bodies: HashMap::new(),
            inlining: HashSet::new(),
            inline_depth: 0,
            inline_enabled: true,
            resolved_action_functions: BTreeMap::new(),
            pending_cps: Vec::new(),
            generated_action_count: 0,
            async_temp_counter: 0,
            foldable: HashMap::new(),
            json_schemas: HashMap::new(),
            warnings: Vec::new(),
            lints,
            dynamic_repeat_warnings: HashMap::new(),
            constant_repeat_slots: HashMap::new(),
            linted_padding: HashSet::new(),
            linted_transparent: HashSet::new(),
            linted_theme: HashSet::new(),
            prelude_components: HashSet::new(),
            in_3d: false,
            panel_3d: false,
            fold_exceeded: false,
            constant_scope: Scope::root(0),
            pixels: false,
            scale_slot: 0,
            uses_pixels: false,
            lengths: Vec::new(),
            pixel_lets: HashMap::new(),
            notes: None,
        }
    }

    fn placed(&self, mut e: CompileError) -> CompileError {
        match e.origin {
            0 => {}
            1 => e.in_prelude = true,
            n if e.file.is_none() => {
                e.file = self.modules.as_ref().and_then(|m| m.sources.get(&(n as i32 - 1)).cloned());
            }
            _ => {}
        }
        e
    }

    fn pure_declaration(&self, name: &str) -> Option<&PureFunction> {
        self.pure_index.get(name).map(|&i| &self.file.functions[i])
    }

    fn symbol(&self, name: &str, module: i32) -> String {
        self.modules.as_ref().map_or_else(|| name.to_owned(), |m| m.symbol(name, module))
    }

    fn origin(&self, name: &str) -> i32 {
        self.modules.as_ref().and_then(|m| m.origins.get(name).copied()).unwrap_or(0)
    }

    fn imported_file(&self, scope: &Scope) -> Option<String> {
        if scope.module() == 0 {
            return None;
        }
        self.modules.as_ref()?.sources.get(&scope.module()).cloned()
    }

    fn host_function(&mut self, name: &str, argc: usize, kind: FunctionKind, l: Location, module: i32) -> Result<i32> {
        let (library, member) = name.split_once('.').unwrap_or((name, ""));
        let imported = match self.modules.as_ref().and_then(|m| m.imports.get(&module)) {
            Some(imports) => imports.contains(library),
            None => self.file.imports.contains(library),
        };
        if !imported {
            return Err(error(format!("add `import {library}` to use {name}"), Some(l)));
        }
        let refused = features::library(library, member).and_then(|f| features::refusal(f, Status::Partly));
        if !self.libraries.has_library(library) {
            return Err(error(refused.unwrap_or_else(|| format!("unknown library {library}")), Some(l)));
        }
        let Some(f) = self.libraries.function_of_kind(name, kind) else {
            let Some(other) = self.libraries.function(name) else {
                let hint = match name {
                    "format.bytes" => ". Use format.fileSize(bytes)",
                    "format.time" => ". Use format.date(seconds, \"time\")",
                    "format.dateTime" => ". Use format.date(seconds, \"relative\")",
                    _ => "",
                };
                let message = refused.unwrap_or_else(|| format!("unknown function {name}"));
                return Err(error(format!("{message}{hint}"), Some(l)));
            };
            let message = match (kind, other.kind) {
                (FunctionKind::Source, _) => format!("{name} is not a source; only sources go after `from`"),
                (_, FunctionKind::Source) => {
                    format!("{name} is a source; use it as `state x = initial from {name}(…)`")
                }
                (FunctionKind::Async, _) => format!("{name} is not async; remove `await`"),
                (FunctionKind::Action, FunctionKind::Async) => format!("{name} is async; call it with `await`"),
                (FunctionKind::Pure, FunctionKind::Async) => {
                    format!("{name} is async; call it with `await` inside an action")
                }
                (FunctionKind::Pure, _) => format!("{name} is an action; call it in an action block"),
                _ => format!("{name} returns a value; use it in an expression"),
            };
            return Err(error(message, Some(l)));
        };

        if self.trust < f.access {
            return Err(error(
                format!("{name} needs {} access; this document is {}", f.access.name(), self.trust.name()),
                Some(l),
            ));
        }
        let arity = f.arity();
        if !arity.contains(&argc) {
            let range = if arity.start() == arity.end() {
                arity.start().to_string()
            } else {
                format!("{}…{}", arity.start(), arity.end())
            };
            return Err(error(format!("{} takes {range} arguments", f.signature()), Some(l)));
        }
        if let Some(i) = self.functions.iter().position(|f| f == name) {
            return Ok(i as i32);
        }
        self.functions.push(name.to_owned());
        Ok(self.functions.len() as i32 - 1)
    }

    fn refuse_file_features(&self) -> Result<()> {
        let file = &self.file;
        if let Some(shader) = file.shaders.first() {
            refuse(Kind::Language, "shader", Some(shader.loc))?;
        }
        for asset in file.voxels.iter().chain(&file.game_assets) {
            refuse(Kind::Language, &asset.keyword, Some(asset.loc))?;
        }
        Ok(())
    }

    fn run(&mut self) -> Result<Document> {
        let file = self.file.clone();
        let global = Scope::root(0);
        for (i, s) in file.state.iter().enumerate() {
            if self.slots.contains_key(&s.0) {
                return Err(error(format!("duplicate state {}", s.0), Some(s.2)));
            }
            self.slots.insert(s.0.clone(), i as i32);
        }
        self.validate_declarations()?;
        self.compile_functions()?;
        if let Some(modules) = self.modules.clone() {
            for name in &modules.ordered_constants {
                let Some((expression, loc)) = modules.constants.get(name) else { continue };
                if self.pixels && pixels::mentions_pixels(expression) {
                    continue;
                }
                let scope = Scope::root(modules.origins.get(name).copied().unwrap_or(0));
                let Some(value) = self.constant(expression, &scope)? else {
                    let message = if self.fold_exceeded {
                        fold_budget_message(&format!("module let {name}"))
                    } else {
                        "module let needs a constant initial value".to_owned()
                    };
                    return Err(error(message, Some(*loc)));
                };
                self.module_values.insert(name.clone(), value);
            }
            if !self.module_values.is_empty() {
                self.exprs.clear();
                self.expr_index.clear();
                self.user_functions.clear();
                self.foldable.clear();
                self.compile_functions()?;
            }
        }
        let mut state = Vec::new();
        for (name, e, l) in &file.state {
            self.check_pixel_state(name, e, *l)?;
            if let Some(ty) = file.state_types.get(name)
                && !(self.is_pixel_state(name) && pixels::is_number_literal(e))
            {
                self.require_type(e, ty, &global, Some(*l), 0)?;
            }
            let Some(v) = self.constant(e, &global)? else {
                let message = if self.fold_exceeded {
                    fold_budget_message(&format!("state {name}"))
                } else {
                    let hint = if file.constant_names.contains(name) {
                        ". A top-level let is a state slot; to compute a value from state, move the let inside the root view, where it is a local"
                    } else {
                        ""
                    };
                    format!("state {name} needs a constant initial value{hint}")
                };
                return Err(error(message, Some(*l)));
            };
            state.push(StateSlot { name: name.as_str().into(), initial: v });
        }
        if file.roots.is_empty() {
            return Err(error("no views", None));
        }
        let root_views = self.views(&file.roots, &global)?;
        let root = if root_views.len() == 1 {
            root_views[0]
        } else {
            self.add(Node::new(NodeKind::Vstack, vec![], root_views))
        };
        let mut sources: Vec<Source> = Vec::new();
        for s in &file.sources {
            let Some(&slot) = self.slots.get(&s.slot) else {
                return Err(error(format!("unknown state {}", s.slot), Some(s.loc)));
            };
            if sources.iter().any(|x| x.slot == slot) {
                return Err(error(format!("state {} already has a source", s.slot), Some(s.loc)));
            }
            self.note_call(&s.call, &s.args, FunctionKind::Source, Some(&s.slot), &global, s.loc);
            let function = self.host_function(&s.call, s.args.len(), FunctionKind::Source, s.loc, 0)?;
            let args = s.args.iter().map(|a| self.expr_ref(a, &global)).collect::<Result<Vec<_>>>()?;
            sources.push(Source { slot, function, args });
        }
        self.refuse_file_features()?;
        let mut meta = Record::empty();
        for m in &file.meta {
            let Some(v) = self.constant(&m.value, &global)? else {
                let message = if self.fold_exceeded {
                    fold_budget_message(&format!("meta {}", m.key))
                } else {
                    format!("meta {} needs a constant value", m.key)
                };
                return Err(error(message, Some(m.loc)));
            };
            meta.set(&m.key, v);
        }
        for (name, loc) in &file.requirements {
            if name != "account" && !self.slots.contains_key(name) {
                return Err(error(
                    format!(
                        "requires {name} needs `state {name} = …`: a document requires `account` or its own state slots"
                    ),
                    Some(*loc),
                ));
            }
        }
        if !file.requirements.is_empty() {
            meta.set("requires", Value::list(file.requirements.iter().map(|(name, _)| Value::string(name)).collect()));
        }
        let mut imported = file.imports.clone();
        imported.extend(self.modules.iter().flat_map(|m| m.imports.values().flatten().cloned()));
        let bound: Vec<_> = imported
            .into_iter()
            .filter(|name| self.libraries.library(name).is_some_and(|lib| lib.binding.is_some()))
            .map(|name| Value::string(&name))
            .collect();
        if !bound.is_empty() {
            meta.set("libraries", Value::list(bound));
        }
        if self.nodes.iter().any(|node| node.prop(crate::PropKey::PixelSnap).is_some()) {
            meta.set("pixelSnap", Value::Bool(true));
        }
        let mut handlers = Vec::new();
        for h in &file.handlers {
            if h.params.len() > 16 {
                return Err(error(format!("handler {} takes at most 16 parameters", h.name), Some(h.loc)));
            }
            let scope = Scope::root(0);
            for (i, p) in h.params.iter().enumerate() {
                scope.set_local(p, i as i32);
            }
            scope.set_local_count(h.params.len() as i32);
            if let Some(notes) = &mut self.notes {
                notes.handler = vec![None; h.params.len()];
            }
            let action = self.action(&h.body, &scope, h.exclusive)?;
            if let Some(notes) = &mut self.notes {
                let found = std::mem::take(&mut notes.handler);
                notes.handlers.push(found.into_iter().map(|t| t.unwrap_or(LoomType::Unknown)).collect());
            }
            handlers.push(crate::Handler { name: h.name.as_str().into(), parameters: h.params.len(), action });
        }
        if !self.dynamic_repeat_warnings.is_empty() {
            let written = written_slots(&self.actions);
            self.warn_about_eager_repeats(root, &written);
        }
        let exprs = std::mem::take(&mut self.exprs);
        state.extend(self.scale_state());
        let mut document = Document {
            title: file.title.as_str().into(),
            state,
            exprs,
            actions: std::mem::take(&mut self.actions),
            nodes: std::mem::take(&mut self.nodes),
            root,
            functions: self.functions.iter().map(|f| f.as_str().into()).collect(),
            handlers,
            sources: sources.into(),
            meta,
            extra: None,
        };
        if self.trust != crate::Trust::App && document.sources.len() > 32 {
            return Err(CompileError::new("too many source subscriptions", 1, 1));
        }
        document.prune();
        Expr::link(&mut document.exprs);
        Ok(document)
    }

    fn compile_functions(&mut self) -> Result<()> {
        let file = self.file.clone();
        let mut pure_functions: Vec<PureFunction> = file.functions.clone();
        self.resolved_action_functions = file.action_functions.clone();
        if !self.resolved_action_functions.is_empty() {
            let known_pure: HashSet<&str> = pure_functions.iter().map(|f| f.name.as_str()).collect();
            let mut waiting: HashMap<String, Vec<String>> = HashMap::new();
            let mut ready: Vec<String> = Vec::new();
            for (name, action) in &file.action_functions {
                if action.is_async || action.body.len() != 1 {
                    continue;
                }
                match &action.body[0] {
                    crate::syntax::Stmt::Host(callee, _, _) => {
                        if self.libraries.function_of_kind(callee, FunctionKind::Pure).is_some()
                            && self.libraries.function_of_kind(callee, FunctionKind::Action).is_none()
                        {
                            ready.push(name.clone());
                        }
                    }
                    crate::syntax::Stmt::CallAction { name: callee, .. } => {
                        if Builtin::named(callee).is_some()
                            || EachOp::named(callee).is_some()
                            || known_pure.contains(callee.as_str())
                        {
                            ready.push(name.clone());
                        } else if file.action_functions.contains_key(callee) {
                            waiting.entry(callee.clone()).or_default().push(name.clone());
                        }
                    }
                    _ => {}
                }
            }
            while let Some(name) = ready.pop() {
                let Some(action) = self.resolved_action_functions.remove(&name) else { break };
                match &action.body[0] {
                    crate::syntax::Stmt::Host(callee, args, loc)
                    | crate::syntax::Stmt::CallAction { name: callee, args, loc } => {
                        pure_functions.push(PureFunction {
                            name: name.clone(),
                            params: action.params.clone(),
                            body: Ast::Call(callee.clone(), args.clone(), *loc),
                            loc: action.loc,
                        });
                    }
                    _ => {}
                }
                if let Some(callers) = waiting.remove(&name) {
                    ready.extend(callers);
                }
            }
        }
        pure_functions.sort_by_key(|f| (f.loc.offset >= PRELUDE_BASE, f.loc.offset % PRELUDE_BASE));
        for af in self.resolved_action_functions.values() {
            if Builtin::named(&af.name).is_some() || EachOp::named(&af.name).is_some() {
                return Err(error(format!("func {} has the name of a built-in function", af.name), Some(af.loc)));
            }
        }
        let higher_order = |name: &str| file.function_types.get(name).is_some_and(|t| t.is_higher_order());
        for f in pure_functions.iter().filter(|f| !higher_order(&f.name)) {
            let builtin = Builtin::named(&f.name);
            let each = EachOp::named(&f.name);
            if builtin.is_some_and(|b| (b as u8) < (Builtin::Unique as u8))
                || each.is_some_and(|e| e != EachOp::GroupBy)
            {
                return Err(error(format!("func {} has the name of a built-in function", f.name), Some(f.loc)));
            }
            self.user_functions.insert(f.name.clone(), (self.exprs.len() as i32, f.params.len()));
            self.exprs.push(Expr::new(vec![Instr::Push(Value::Null)]));
        }
        for f in &pure_functions {
            if higher_order(&f.name) || file.func_bindings.get(&f.name).is_some_and(|b| !b.is_empty()) {
                continue;
            }
            let module = self.origin(&f.name);
            if self.inline_candidate(&f.body, module) {
                let body = InlineBody {
                    params: f.params.clone(),
                    body: f.body.clone(),
                    module,
                    expansion_counts: RefCell::default(),
                };
                self.inline_bodies.insert(f.name.clone(), Rc::new(body));
            }
        }
        for f in pure_functions.iter().filter(|f| !higher_order(&f.name)) {
            let Some(&(index, _)) = self.user_functions.get(&f.name) else { continue };
            let index = index as usize;
            if let Some(notes) = &mut self.notes {
                notes.within = Some(f.name.clone());
            }
            let code = self.function_code(f)?;
            self.exprs[index] = Expr::new(code);
            if self.exprs[index].code.len() > CODE_LIMIT {
                self.inline_enabled = false;
                let code = self.function_code(f);
                self.inline_enabled = true;
                self.exprs[index] = Expr::new(code?);
            }
        }
        if let Some(notes) = &mut self.notes {
            notes.within = None;
        }
        Ok(())
    }

    fn function_code(&mut self, f: &PureFunction) -> Result<Vec<Instr>> {
        let scope = Scope::root(self.origin(&f.name));
        for p in &f.params {
            scope.bind_local(p, false);
        }
        let types = self.file.function_types.get(&f.name).cloned();
        if let Some(types) = &types {
            scope.set_local_types(types.parameters.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        }
        let bindings = self.file.func_bindings.get(&f.name).cloned().unwrap_or_default();
        let mut code = Vec::new();
        if bindings.is_empty() {
            if let Some(result) = types.as_ref().and_then(|t| t.result.as_ref()) {
                self.require_type(&f.body, result, &scope, Some(f.loc), 0)?;
            }
            self.emit(&f.body, &scope, &mut code)?;
        } else {
            if f.params.len() + bindings.len() > 64 {
                return Err(error(format!("func {} has too many local bindings (max 64)", f.name), Some(f.loc)));
            }
            code.push(Instr::Frame((f.params.len() + bindings.len()) as u8));
            let generics = types.as_ref().map(|t| t.generics.clone()).unwrap_or_default();
            let result = types.as_ref().and_then(|t| t.result.clone());
            self.emit_pure_bindings(&bindings, &f.body, result.as_ref(), &generics, &scope, f.loc, &mut code)?;
        }
        Ok(code)
    }

    fn emit_pure_bindings(
        &mut self,
        bindings: &[PureBinding],
        body: &Ast,
        result: Option<&LoomType>,
        generics: &BTreeSet<String>,
        scope: &Scope,
        loc: Location,
        code: &mut Vec<Instr>,
    ) -> Result<()> {
        let mut current = scope.clone();
        for binding in bindings {
            if let Some(declared) = &binding.declared {
                self.validate_type(declared, Some(binding.loc), generics)?;
                self.require_type(&binding.value, declared, &current, Some(binding.loc), 0)?;
            }
            self.emit(&binding.value, &current, code)?;
            let inner = current.child();
            code.push(Instr::Store(current.local_count() as u8));
            inner.bind_local(&binding.name, false);
            let ty = match &binding.declared {
                Some(t) => Some(t.clone()),
                None if self.checks_types() => Some(self.type_of(&binding.value, &current, 0)),
                None => None,
            };
            inner.set_type(&binding.name, ty);
            current = inner;
        }
        if let Some(result) = result {
            self.require_type(body, result, &current, Some(loc), 0)?;
        }
        self.emit(body, &current, code)
    }

    fn is_foldable(&mut self, f: i32) -> bool {
        if let Some(&known) = self.foldable.get(&f) {
            return known;
        }
        self.foldable.insert(f, true);
        let mut ok = true;
        let code = self.exprs[f as usize].code.clone();
        for i in &code {
            match i {
                Instr::Slot(_) | Instr::Host(..) => ok = false,
                Instr::Call(b, _) if b.needs_environment() => ok = false,
                Instr::Apply(g, _) => ok = ok && self.is_foldable(*g),
                Instr::Each(_, g, _) => ok = ok && self.is_foldable(*g),
                _ => {}
            }
            if !ok {
                break;
            }
        }
        self.foldable.insert(f, ok);
        ok
    }

    fn lowest_capture(&self, f: i32, depth: usize) -> usize {
        if depth >= crate::CALL_DEPTH_LIMIT || f as usize >= self.exprs.len() {
            return usize::MAX;
        }
        let expr = &self.exprs[f as usize];
        let mut low = expr.lowest_local();
        for i in &expr.code {
            if let Instr::Each(_, g, base) = i {
                let inner = self.lowest_capture(*g, depth + 1);
                if inner < usize::from(*base) {
                    low = low.min(inner);
                }
            }
        }
        low
    }

    fn spend(&mut self, amount: usize, location: Option<Location>) -> Result<()> {
        self.work = self.work.saturating_add(amount);
        self.work_location = location.or(self.work_location);
        if self.work > 10_000_000 {
            return Err(error("the document takes more than 10000000 steps to compile", self.work_location));
        }
        Ok(())
    }

    fn expansion(&mut self, kind: &str, name: &str, location: Option<Location>) -> Result<()> {
        self.expansions += 1;
        if self.expansions.max(self.nodes.len()) > 200_000 {
            return Err(error(format!("{kind} {name} expands the document to more than 200000 views"), location));
        }
        Ok(())
    }

    fn add(&mut self, node: Node) -> i32 {
        self.nodes.push(node);
        self.nodes.len() as i32 - 1
    }

    fn warn_about_eager_repeats(&mut self, root: i32, written: &HashSet<i32>) {
        let mut pending: Vec<(i32, Option<NodeKind>)> = vec![(root, None)];
        let mut warned: HashSet<String> = HashSet::new();
        while let Some((index, parent)) = pending.pop() {
            let node = &self.nodes[index as usize];
            if parent != Some(NodeKind::List)
                && parent != Some(NodeKind::Hlist)
                && let Some(warning) = self.dynamic_repeat_warnings.get(&index)
            {
                let constant = self.constant_repeat_slots.get(&index).is_none_or(|s| written.contains(s));
                let site = format!("{}:{}:{}", warning.file.as_deref().unwrap_or(""), warning.line, warning.column);
                if constant && warned.insert(site) {
                    self.warnings.push(warning.clone());
                }
            }
            let container = if node.kind.is_transparent() { parent } else { Some(node.kind) };
            pending.extend(node.children.iter().rev().map(|&c| (c, container)));
        }
    }
}

pub(crate) fn written_slots(actions: &[Action]) -> HashSet<i32> {
    use crate::{ActionOp, TimerTarget};
    fn visit(ops: &[ActionOp], written: &mut HashSet<i32>) {
        for op in ops {
            match op {
                ActionOp::Set { slot, .. }
                | ActionOp::Append { slot, .. }
                | ActionOp::Remove { slot, .. }
                | ActionOp::Toggle { slot }
                | ActionOp::SetField { slot, .. }
                | ActionOp::SetIndex { slot, .. } => {
                    written.insert(*slot);
                }
                ActionOp::Animate { ops, .. } => visit(ops, written),
                ActionOp::Timer { target, ops, .. } => {
                    if let TimerTarget::State(slot) = target {
                        written.insert(*slot);
                    }
                    visit(ops, written);
                }
                ActionOp::IfElse { then, otherwise, .. } => {
                    visit(then, written);
                    visit(otherwise, written);
                }
                _ => {}
            }
        }
    }
    let mut written = HashSet::new();
    for action in actions {
        visit(&action.ops, &mut written);
    }
    written
}

fn fold_budget_message(subject: &str) -> String {
    format!(
        "{subject}: computing its value when compiling takes more than {} evaluation steps, the compile-time limit. Build fewer or smaller records here; supply large data from the host (runtime.set) or, for tests and shots, from \"state\" in the screen's .mock.json",
        crate::vm::STEP_LIMIT
    )
}
