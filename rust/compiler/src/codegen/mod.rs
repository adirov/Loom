mod actions;
mod branches;
mod cps;
mod effect_options;
mod exprs;
mod game;
mod growing_lists;
mod known_part;
mod picture_size;
mod idle;
mod inspection;
pub use inspection::{ComponentCall, DebugSymbols, ExpressionSymbol, SourceSite};
use inspection::ViewSites;
mod lint;
pub(crate) use lint::edit_distance;
mod modifiers;
mod modules;
mod pixels;
mod repair;
mod repeated;
mod row_effects;
mod row_height;
mod scans;
mod scene3d;
mod shaders;
mod timeline_end;
mod types;
mod value_lint;
mod vector;
mod views;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::{Action, Builtin, Document, EachOp, Expr, Instr, Node, NodeKind, Record, Source, StateSlot, Value};

use crate::CompileError;
use crate::contract::{Contract, Notes};
use crate::features::{self, Kind, Status};
use crate::libraries::{FunctionKind, Libraries};
use crate::syntax::{
    ActionFunction, Component, Expr as Ast, FileAst, Location, LoomType, PureBinding, PureFunction, View,
};

pub use modules::{ModuleSource, builtin_module};
pub(crate) use modules::{ModuleGraph, is_module};
pub(crate) use modifiers::event_names;
use modules::PRELUDE_MODULE;

pub(crate) type Result<T> = std::result::Result<T, CompileError>;

pub(crate) fn loads_only_modules(source: &str, resolver: Resolver, id: Option<&str>) -> Result<bool> {
    let (file, _, _) = crate::parser::document(source, false, false)?;
    if !file.game_assets.is_empty() {
        return Ok(false);
    }
    modules::link(file, Some(resolver), id, None)?;
    Ok(true)
}

pub(crate) const PRELUDE_BASE: u64 = 1 << 40;
const MAX_LOCALS: i32 = crate::limits::ACTION_LOCALS as i32;
const LITERAL_CHUNK: usize = 64;
const CODE_LIMIT: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalBinding {
    Let,
    Var,
}

#[derive(Clone)]
pub(crate) struct Scope(Rc<ScopeData>);

pub(crate) struct ScopeData {
    parent: Option<Scope>,
    reads: Option<Rc<branches::Reads>>,
    let_values: RefCell<BTreeMap<String, Ast>>,
    locals: RefCell<BTreeMap<String, i32>>,
    local_types: RefCell<BTreeMap<String, LoomType>>,
    params: RefCell<BTreeMap<String, (Rc<Ast>, Scope)>>,
    value_numbers: RefCell<BTreeMap<String, i32>>,
    component_slots: RefCell<Option<Rc<ComponentSlots>>>,
    caller: RefCell<Option<Scope>>,
    local_count: Cell<i32>,
    lifted: Cell<Option<(i32, i32)>>,
    local_bindings: RefCell<BTreeMap<String, LocalBinding>>,
    depth: usize,
    module: i32,
    call: Option<(Rc<Component>, Location)>,
}

impl Scope {
    fn make(parent: Option<&Scope>, module: i32, call: Option<(Rc<Component>, Location)>) -> Scope {
        Scope(Rc::new(ScopeData {
            parent: parent.cloned(),
            reads: None,
            let_values: RefCell::default(),
            locals: RefCell::default(),
            local_types: RefCell::default(),
            params: RefCell::default(),
            value_numbers: RefCell::default(),
            component_slots: RefCell::default(),
            caller: RefCell::default(),
            local_count: Cell::new(parent.map_or(0, Scope::local_count)),
            lifted: Cell::new(None),
            local_bindings: RefCell::default(),
            depth: parent.map_or(0, |p| p.0.depth) + 1,
            module: parent.map_or(module, |p| p.0.module),
            call,
        }))
    }

    pub(crate) fn root(module: i32) -> Scope {
        Scope::make(None, module, None)
    }

    pub(crate) fn component(module: i32, component: Rc<Component>, loc: Location) -> Scope {
        Scope::make(None, module, Some((component, loc)))
    }

    pub(crate) fn child(&self) -> Scope {
        Scope::make(Some(self), 0, None)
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

    fn component_call(&self) -> Option<&(Rc<Component>, Location)> {
        let mut scope = self;
        while let Some(parent) = &scope.0.parent {
            scope = parent;
        }
        scope.0.call.as_ref()
    }

    pub(crate) fn local_count(&self) -> i32 {
        self.0.local_count.get()
    }

    pub(crate) fn set_local_count(&self, count: i32) {
        self.0.local_count.set(count);
    }

    pub(crate) fn set_local(&self, name: &str, index: i32) {
        let name = &*loom_strings::canonical(name);
        self.0.locals.borrow_mut().insert(name.to_owned(), index);
    }

    pub(crate) fn set_param(&self, name: &str, value: Ast, scope: Scope) {
        let name = &*loom_strings::canonical(name);
        self.0.params.borrow_mut().insert(name.to_owned(), (Rc::new(value), scope));
    }

    pub(crate) fn params(&self) -> BTreeMap<String, (Rc<Ast>, Scope)> {
        self.0.params.borrow().clone()
    }

    pub(crate) fn set_params(&self, params: BTreeMap<String, (Rc<Ast>, Scope)>) {
        *self.0.params.borrow_mut() = params;
    }

    pub(crate) fn set_type(&self, name: &str, ty: Option<LoomType>) {
        let name = &*loom_strings::canonical(name);
        let mut types = self.0.local_types.borrow_mut();
        match ty {
            Some(ty) => types.insert(name.to_owned(), ty),
            None => types.remove(name),
        };
    }

    pub(crate) fn local_types(&self) -> BTreeMap<String, LoomType> {
        self.0.local_types.borrow().clone()
    }

    pub(crate) fn set_local_types(&self, types: BTreeMap<String, LoomType>) {
        *self.0.local_types.borrow_mut() = types;
    }

    pub(crate) fn set_slots(&self, slots: Option<Rc<ComponentSlots>>) {
        *self.0.component_slots.borrow_mut() = slots;
    }

    pub(crate) fn set_caller(&self, caller: Scope) {
        *self.0.caller.borrow_mut() = Some(caller);
    }

    pub(crate) fn lookup_type(&self, name: &str) -> Option<LoomType> {
        let name = &*loom_strings::canonical(name);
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
        let name = &*loom_strings::canonical(name);
        if let Some(&l) = self.0.locals.borrow().get(name) {
            return Some(l);
        }
        if self.0.params.borrow().contains_key(name) {
            return None;
        }
        if let Some(p) = &self.0.parent {
            let local = p.lookup_local(name);
            if local.is_some()
                && let Some(reads) = &self.0.reads
            {
                reads.note(name, false);
            }
            return local;
        }
        self.0.caller.borrow().as_ref()?.lookup_local(name)
    }

    pub(crate) fn declares_own(&self, name: &str) -> bool {
        let name = &*loom_strings::canonical(name);
        if self.0.locals.borrow().contains_key(name) || self.0.params.borrow().contains_key(name) {
            return true;
        }
        self.0.parent.as_ref().is_some_and(|p| p.declares_own(name))
    }

    pub(crate) fn lookup_param(&self, name: &str) -> Option<(Rc<Ast>, Scope)> {
        let name = &*loom_strings::canonical(name);
        if self.0.locals.borrow().contains_key(name) {
            return None;
        }
        if let Some(p) = self.0.params.borrow().get(name) {
            return Some(p.clone());
        }
        let param = self.0.parent.as_ref()?.lookup_param(name);
        if param.is_some()
            && let Some(reads) = &self.0.reads
        {
            reads.note(name, true);
        }
        param
    }

    pub(crate) fn slots_in_scope(&self) -> Option<Rc<ComponentSlots>> {
        if let Some(slots) = self.0.component_slots.borrow().as_ref() {
            return Some(slots.clone());
        }
        self.0.parent.as_ref()?.slots_in_scope()
    }

    fn mark_let(&self, name: &str) {
        let name = &*loom_strings::canonical(name);
        self.0.local_bindings.borrow_mut().insert(name.to_owned(), LocalBinding::Let);
    }

    fn declares_let(&self, name: &str) -> bool {
        let name = &*loom_strings::canonical(name);
        if let Some(kind) = self.0.local_bindings.borrow().get(name) { return *kind == LocalBinding::Let; }
        if self.0.locals.borrow().contains_key(name) || self.0.params.borrow().contains_key(name) { return false; }
        self.0.parent.as_ref().is_some_and(|parent| parent.declares_let(name))
    }

    pub(crate) fn lookup_mutable(&self, name: &str) -> Option<i32> {
        let name = &*loom_strings::canonical(name);
        if let Some(&l) = self.0.locals.borrow().get(name) {
            return (self.0.local_bindings.borrow().get(name) == Some(&LocalBinding::Var)).then_some(l);
        }
        if self.0.params.borrow().contains_key(name) {
            return None;
        }
        self.0.parent.as_ref()?.lookup_mutable(name)
    }

    pub(crate) fn bind_local(&self, name: &str, mutable: bool) {
        let name = &*loom_strings::canonical(name);
        self.0.params.borrow_mut().remove(name);
        let index = self.local_count();
        self.0.locals.borrow_mut().insert(name.to_owned(), index);
        self.set_local_count(index + 1);
        if mutable {
            self.0.local_bindings.borrow_mut().insert(name.to_owned(), LocalBinding::Var);
        } else {
            self.0.local_bindings.borrow_mut().remove(name);
        }
    }

    pub(crate) fn bind_constant(&self, name: &str, value: Value, constants: &Scope) {
        let name = &*loom_strings::canonical(name);
        self.0.locals.borrow_mut().remove(name);
        self.0.local_bindings.borrow_mut().remove(name);
        self.set_param(name, Ast::Literal(value), constants.clone());
    }
}

pub(crate) struct SlotBinding {
    parameters: Vec<String>,
    body: Rc<[View]>,
    loc: Location,
    implicit: bool,
}

pub(crate) struct ComponentSlots {
    scope: Scope,
    bindings: HashMap<String, SlotBinding>,
    unused: RefCell<BTreeSet<String>>,
}

pub(crate) struct InlineBody {
    params: Vec<String>,
    body: Rc<Ast>,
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
    in_timer: bool,
    mutation_checked: bool,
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
            in_timer: false,
            mutation_checked: false,
        }
    }
}

pub(crate) struct CpsWorkItem {
    action: i32,
    statements: Vec<crate::syntax::Stmt>,
    scope: Scope,
    context: CpsContext,
}

#[derive(Default)]
struct StateSlots(HashMap<String, i32>);

impl StateSlots {
    fn insert(&mut self, name: &str, index: i32) -> Option<i32> {
        self.0.insert(loom_strings::canonical(name).into_owned(), index)
    }

    fn get(&self, name: &str) -> Option<&i32> {
        self.0.get(loom_strings::canonical(name).as_ref())
    }

    fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

pub(crate) struct Codegen<'a> {
    branches: branches::Branches,
    repeated: repeated::Repeated,
    trust: crate::Trust,
    file: Rc<FileAst>,
    shader_info: HashMap<String, shaders::Block>,
    textures: shaders::TextureSources,
    pure_index: HashMap<String, usize>,
    nodes: Vec<Node>,
    exprs: Vec<Expr>,
    expr_index: HashMap<Vec<Instr>, i32>,
    lifted_loops: i32,
    unrolling: usize,
    uses_focus: bool,
    actions: Vec<Action>,
    action_indices: HashMap<Action, i32>,
    indexed_action_count: usize,
    slots: StateSlots,
    expansion_depth: usize,
    expansions: usize,
    work: Cell<usize>,
    work_location: Option<Location>,
    libraries: &'a Libraries,
    functions: Vec<String>,
    modules: Option<Rc<ModuleGraph>>,
    constant_stack: HashSet<String>,
    module_values: HashMap<String, Value>,
    prelude_values: Vec<Option<Value>>,
    user_functions: HashMap<String, (i32, usize)>,
    inline_bodies: HashMap<String, Rc<InlineBody>>,
    joint_sources: HashMap<crate::PropValue, Vec<(Ast, Scope)>>,
    voxel_cache: HashMap<String, Value>,
    inlining: HashSet<String>,
    inline_depth: usize,
    inline_enabled: bool,
    resolved_action_functions: BTreeMap<String, ActionFunction>,
    pending_cps: Vec<CpsWorkItem>,
    generated_action_count: usize,
    async_temp_counter: usize,
    lowered_expressions: HashMap<String, Ast>,
    foldable: HashMap<i32, bool>,
    json_schemas: HashMap<String, Value>,
    warnings: Vec<CompileError>,
    lints: bool,
    performance_checks: bool,
    unscrolled_lists: HashMap<i32, CompileError>,
    dynamic_repeat_warnings: HashMap<i32, CompileError>,
    constant_repeat_slots: HashMap<i32, i32>,
    linted_padding: HashSet<(i32, u64)>,
    linted_transparent: HashSet<String>,
    theme: Option<&'a crate::ThemeVocabulary>,
    binary_assets: Option<crate::BinaryAssets<'a>>,
    module_resolver: Option<Resolver<'a>>,
    source_id: Option<&'a str>,
    prelude_source: Option<&'a Prelude>,
    game_assets: HashMap<String, Value>,
    resources: Option<crate::Resources<'a>>,
    vectors: Vec<Rc<[u8]>>,
    vector_indices: HashMap<Rc<[u8]>, usize>,
    linted_theme: HashSet<(i32, u64, String)>,
    linted_input: HashSet<(i32, u64, String)>,
    prelude: prelude::Selection,
    prelude_types_only: bool,
    source_is_module: bool,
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
    view_sites: Option<ViewSites>,
    retain_expressions: bool,
    timelines: Vec<timeline_end::TimelinePlace>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentFunction {
    Pure { index: i32, arity: usize },
    Action { asynchronous: bool },
    HigherOrder,
}

pub struct Compiled {
    pub symbols: Option<DebugSymbols>,
    pub document_functions: BTreeMap<String, DocumentFunction>,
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
    if kind == Kind::View
        && matches!(
            name,
            "KeyEntry"
                | "MetalView"
                | "InfiniteProgress"
                | "ArcProgress"
                | "Particles"
                | "RadialProgress"
                | "CodeField"
                | "TokenField"
                | "StepSlider"
                | "TimePicker"
                | "FireTimer"
                | "ColorPicker"
                | "GlassWave"
                | "VoiceBlob"
                | "PieChart"
                | "Chart"
                | "Terrain"
                | "Voxels"
                | "ChartPreview"
                | "ChartLegend"
        )
    {
        return Ok(());
    }
    if kind == Kind::Modifier
        && matches!(
            name,
            "audio"
                | "shader"
                | "snapshotSource"
                | "fontFeatures"
                | "caretColor"
                | "letters"
                | "body"
                | "joint"
                | "layerEffect"
                | "colorEffect"
                | "distortionEffect"
                | "alphaMorphology"
                | "pointerTransform"
                | "alongPath"
                | "windowPointerPress"
                | "roll"
                | "scrollPath"
                | "onZoom"
                | "onZoomOut"
                | "onDrop"
                | "onDropHover"
                | "holdsFirst"
                | "dropKinds"
                | "lineWidth"
                | "longPressDelay"
                | "pixelSnap"
                | "crossfade"
                | "counter"
                | "rich"
                | "focusable"
                | "symbol"
                | "ScrollView.wheel"
                | "preventsCapture"
                | "kerning"
                | "onSwipe"
                | "grayscale"
                | "linear"
                | "sampling"
                | "morphRadius"
                | "footIK"
                | "lookAt"
                | "springBones"
                | "locomotion"
                | "attach"
                | "game"
                | "italic"
                | "vertical"
                | "flightSource"
                | "onLook"
                | "flightTarget"
                | "accessibilityAdjustable"
                | "renderingMode"
                | "secretText"
                | "glyphRange"
                | "hitShape"
                | "Span.badge"
                | "Span.emoji"
                | "onScrub"
                | "onRemove"
                | "mask"
                | "glass"
                | "glassGroup"
                | "markdown"
                | "selectable"
                | "firstLineIndent"
                | "hardEdges"
                | "aboveNatives"
                | "playback"
                | "loading"
                | "checkmark"
                | "ripple"
                | "allow"
                | "dragThreshold"
                | "strikeStyle"
                | "secretField"
                | "alignsOverflow"
                | "zIndex"
                | "blur"
                | "blend"
                | "rotation3D"
                | "backface"
                | "cube"
                | "particles"
                | "replicate"
                | "controlled"
                | "offTint"
                | "disabledTint"
                | "overlapping"
                | "placeholderLines"
                | "prefix"
                | "suffix"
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

pub(crate) enum Capture<'a> {
    Document,
    SourceMap(&'a mut crate::SourceMap),
    Check(&'a mut dyn FnMut()),
    Families(&'a mut Vec<String>),
    Service(&'a mut crate::SourceMap, &'a mut Vec<String>, &'a mut usize),
}

pub(crate) fn compile<'a>(
    source: &str,
    options: &crate::Options<'a>,
    performance_checks: bool,
    theme: Option<&'a crate::ThemeVocabulary>,
    resources: Option<crate::Resources<'a>>,
    binary_assets: Option<crate::BinaryAssets<'a>>,
    capture: Capture<'_>,
) -> Result<Compiled> {
    let mut spent = None;
    let (source_map, families, check) = match capture {
        Capture::Service(map, names, steps) => {
            spent = Some(steps);
            (Some(map), Some(names), None)
        }
        Capture::Document => (None, None, None),
        Capture::SourceMap(map) => (Some(map), None, None),
        Capture::Families(families) => (None, Some(families), None),
        Capture::Check(scan) => (None, None, Some(scan)),
    };
    let scans = performance_checks && options.lints && !source.as_bytes().contains(&1);
    let (mut codegen, original) = codegen(source, options, options.lints, scans, source_map.is_some(), families)?;
    codegen.retain_expressions = source_map.is_some() || check.is_some();
    if let Some(scan) = check {
        scan();
    }
    if codegen.retain_expressions || (options.lints && (performance_checks || source.contains("for") || codegen.modules.is_some())) {
        codegen.view_sites = Some(ViewSites::new(options, codegen.modules.as_deref()));
    }
    let before_codegen = codegen.warnings.len();
    codegen.binary_assets = binary_assets;
    codegen.resources = resources;
    codegen.theme = theme;
    codegen.performance_checks = performance_checks && options.lints;
    let result = codegen.run(source);
    if let Some(steps) = spent {
        *steps = codegen.work.get().saturating_add(codegen.expansions);
    }
    codegen.spend(0, None)?;
    let document = result.map_err(|mut e| {
        if codegen.source_is_module && e.line == 0 && e.message == "no views" && e.file.is_none() {
            codegen.warnings.truncate(before_codegen);
            e.module_warnings = Some(std::mem::take(&mut codegen.warnings).into_boxed_slice());
        }
        codegen.placed(e)
    })?;
    if scans {
        let found = scans::warnings(original.as_ref().unwrap_or(&codegen.file), source, &codegen);
        codegen.warnings.extend(found);
    }
    let mut document_functions = BTreeMap::new();
    let mut symbols = None;
    if let Some(sites) = codegen.view_sites.take().filter(|_| codegen.retain_expressions) {
        symbols = Some(sites.symbols);
        if let Some(map) = source_map {
            document_functions = codegen.document_function_table();
            for (index, start) in sites.nodes {
                if let Some(&end) = codegen.file.spans.get(&start)
                    && start < end
                {
                    map.insert(index, start..end);
                }
            }
        }
    }
    Ok(Compiled { document, document_functions, symbols, warnings: codegen.warnings })
}

pub(crate) fn contract<'a>(
    source: &str,
    options: &crate::Options<'a>,
    resources: Option<crate::Resources<'a>>,
) -> Result<Contract> {
    let libraries = options.libraries;
    let (mut codegen, _) = codegen(source, options, false, false, false, None)?;
    codegen.resources = resources;
    codegen.notes = Some(Notes::default());
    let result = codegen.run(source);
    codegen.spend(0, None)?;
    let document = result.map_err(|e| codegen.placed(e))?;
    let mut notes = codegen.notes.take().unwrap_or_default();
    codegen.resources = resources;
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

fn codegen<'a>(
    source: &str,
    options: &crate::Options<'a>,
    lints: bool,
    scans: bool,
    record_spans: bool,
    families: Option<&mut Vec<String>>,
) -> Result<(Box<Codegen<'a>>, Option<FileAst>)> {
    let crate::Options { trust, prelude, libraries, resolver, source_id, pixels, .. } = *options;
    if trust != crate::Trust::App && source.len() > 1 << 20 {
        return Err(CompileError::new("source is larger than 1 MiB", 1, 1));
    }
    let (mut file, warnings, tokens) = crate::parser::document(source, lints, record_spans)?;
    let original = (scans && (pixels || prelude.is_some() || !file.module_imports.is_empty())).then(|| file.clone());
    let source_is_module = modules::is_module(&file);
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
        let (linked, linked_graph) = modules::link(
            file,
            resolver,
            source_id,
            prelude.filter(|_| trust == crate::Trust::App).map(|p| &p.modules),
        )?;
        file = linked;
        graph = Some(linked_graph);
    }
    let prelude_types_only = file.types.is_empty();
    let mut selection = prelude::Selection::default();
    if let Some(prelude) = prelude {
        let texts = graph.as_mut().map(|g| std::mem::take(&mut g.texts)).unwrap_or_default();
        let (prelude, selected) = prelude.resolve(source, &texts, families)?;
        for shader in prelude.shaders {
            if !file.shaders.iter().any(|other| other.name == shader.name) {
                file.shaders.push(shader);
            }
        }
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
        if !selected.constants().is_empty() {
            graph.get_or_insert_with(ModuleGraph::default).prelude = selected.clone();
        }
        selection = selected;
    }
    let mut codegen = Box::new(Codegen::new(file, libraries, graph, lints, trust));
    codegen.spend(tokens, None)?;
    codegen.module_resolver = resolver;
    codegen.source_id = source_id;
    codegen.prelude_source = prelude;
    codegen.warnings = warnings;
    codegen.source_is_module = source_is_module;
    codegen.prelude = selection;
    codegen.prelude_types_only = prelude_types_only;
    codegen.pixels = pixels;
    codegen.scale_slot = codegen.file.state.len() as i32;
    codegen.pixel_lets = pixel_lets;
    Ok((codegen, original))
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
            branches: branches::Branches::default(),
            repeated: repeated::Repeated::default(),
            trust,
            textures: Default::default(),
            shader_info: file
                .shaders
                .iter()
                .enumerate()
                .map(|(i, s)| (s.name.clone(), shaders::Block::new(i, s)))
                .collect(),
            file: Rc::new(file),
            pure_index,
            nodes: Vec::new(),
            exprs: Vec::new(),
            expr_index: HashMap::new(),
            lifted_loops: 0,
            unrolling: 0,
            uses_focus: false,
            actions: Vec::new(),
            action_indices: HashMap::new(),
            indexed_action_count: 0,
            slots: StateSlots::default(),
            expansion_depth: 0,
            expansions: 0,
            work: Cell::new(0),
            work_location: None,
            libraries,
            functions: Vec::new(),
            modules: modules.map(Rc::new),
            constant_stack: HashSet::new(),
            module_values: HashMap::new(),
            prelude_values: Vec::new(),
            user_functions: HashMap::new(),
            inline_bodies: HashMap::new(),
            joint_sources: HashMap::new(),
            voxel_cache: HashMap::new(),
            inlining: HashSet::new(),
            inline_depth: 0,
            inline_enabled: true,
            resolved_action_functions: BTreeMap::new(),
            pending_cps: Vec::new(),
            generated_action_count: 0,
            async_temp_counter: 0,
            lowered_expressions: HashMap::new(),
            foldable: HashMap::new(),
            json_schemas: HashMap::new(),
            warnings: Vec::new(),
            lints,
            performance_checks: false,
            unscrolled_lists: HashMap::new(),
            dynamic_repeat_warnings: HashMap::new(),
            constant_repeat_slots: HashMap::new(),
            linted_padding: HashSet::new(),
            linted_transparent: HashSet::new(),
            theme: None,
            binary_assets: None,
            module_resolver: None,
            source_id: None,
            prelude_source: None,
            game_assets: HashMap::new(),
            resources: None,
            vectors: Vec::new(),
            vector_indices: HashMap::new(),
            linted_theme: HashSet::new(),
            linted_input: HashSet::new(),
            prelude: Default::default(),
            prelude_types_only: false,
            source_is_module: false,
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
            view_sites: None,
            retain_expressions: false,
            timelines: Vec::new(),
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
        self.modules.as_ref().map_or(0, |m| m.origin(name))
    }

    fn prelude_value(&self, name: &str) -> Option<&Value> {
        let (index, _) = self.modules.as_ref()?.prelude.constant(name)?;
        self.prelude_values.get(index)?.as_ref()
    }

    fn imported_file(&self, scope: &Scope) -> Option<String> {
        if scope.module() == 0 {
            return None;
        }
        self.modules.as_ref()?.sources.get(&scope.module()).cloned()
    }

    fn imports_library(&self, library: &str, module: i32) -> bool {
        match self.modules.as_ref().and_then(|m| m.imports.get(&module)) {
            Some(imports) => imports.contains(library),
            None => self.file.imports.contains(library),
        }
    }

    fn host_function(&mut self, name: &str, argc: usize, kind: FunctionKind, l: Location, module: i32) -> Result<i32> {
        let (library, member) = name.split_once('.').unwrap_or((name, ""));
        if self.modules.as_ref().and_then(|m| m.aliases.get(&module)).is_some_and(|names| names.contains(library)) {
            return Err(error(
                format!("{name} is not a function {library} exports: a module exports pure functions only, whose body is an expression or lets and ifs where every path returns"),
                Some(l),
            ));
        }
        if !self.imports_library(library, module) {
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
        if let Some(reason) = &f.refusal {
            return Err(error(reason.clone(), Some(l)));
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

    fn document_function_table(&self) -> BTreeMap<String, DocumentFunction> {
        let mut table = BTreeMap::new();
        let mut add = |name: &str, function| {
            if let Some((_, shown)) = name.strip_prefix('@').and_then(|name| name.split_once('.')) {
                table.entry(shown.to_owned()).or_insert(function);
            } else {
                table.insert(name.to_owned(), function);
            }
        };
        for (name, types) in &self.file.function_types {
            if types.is_higher_order() {
                add(name, DocumentFunction::HigherOrder);
            }
        }
        for (name, action) in &self.resolved_action_functions {
            add(name, DocumentFunction::Action { asynchronous: action.is_async });
        }
        let mut pure: Vec<_> = self.user_functions.iter().collect();
        pure.sort_unstable_by_key(|(_, (index, _))| *index);
        for (name, &(index, arity)) in pure {
            add(name, DocumentFunction::Pure { index, arity });
        }
        table
    }

    fn module_constant(&mut self, name: &str, expression: &Ast, loc: Location, module: i32) -> Result<Value> {
        if let Some(value) = self.constant(expression, &Scope::root(module))? {
            return Ok(value);
        }
        let message = if self.fold_exceeded {
            fold_budget_message(&format!("module let {name}"))
        } else {
            "module let needs a constant initial value".to_owned()
        };
        Err(error(message, Some(loc)))
    }

    fn run(&mut self, source_text: &str) -> Result<Document> {
        let file = self.file.clone();
        let global = Scope::root(0);
        for (i, s) in file.state.iter().enumerate() {
            if self.slots.insert(&s.0, i as i32).is_some() {
                return Err(error(format!("duplicate state {}", s.0), Some(s.2)));
            }
        }
        self.validate_declarations()?;
        self.compile_functions()?;
        if let Some(modules) = self.modules.clone() {
            self.prelude_values = vec![None; modules.prelude.constant_count()];
            for listed in modules.prelude.constants() {
                let Some((index, constant)) = modules.prelude.constant_at(&listed.key) else { continue };
                if self.pixels && pixels::mentions_pixels(&constant.value) {
                    continue;
                }
                let value = match (&constant.literal, &constant.value) {
                    (Some((value, work)), _) => {
                        self.spend(*work, None)?;
                        value.clone()
                    }
                    (None, Ast::Literal(value)) => value.clone(),
                    _ => self.module_constant(&constant.key, &constant.value, constant.loc, PRELUDE_MODULE)?,
                };
                self.prelude_values[index] = Some(value);
            }
            for name in &modules.ordered_constants {
                let Some((expression, loc)) = modules.constants.get(name) else { continue };
                if self.pixels && pixels::mentions_pixels(expression) {
                    continue;
                }
                let module = modules.origin(name);
                if let Some(ty) = modules.constant_types.get(name) {
                    self.validate_type(ty, Some(*loc), &Default::default())
                        .and_then(|_| self.require_type(expression, ty, &Scope::root(module), Some(*loc), 0))
                        .map_err(|mut e| {
                            e.file = modules.sources.get(&module).cloned();
                            e
                        })?;
                }
                let value = self.module_constant(name, expression, *loc, module)?;
                self.module_values.insert(name.clone(), value);
            }
            if !self.module_values.is_empty() || self.prelude_values.iter().any(Option::is_some) {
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
        let mut meta = Record::empty();
        if !file.shaders.is_empty() {
            self.shader_table(&mut meta)?;
        }
        let mut opening = Vec::new();
        let mut initial = None;
        for m in &file.meta {
            if let Some(v) = self.constant(&m.value, &global)? {
                meta.set(&m.key, v);
                continue;
            }
            if self.fold_exceeded {
                return Err(error(fold_budget_message(&format!("meta {}", m.key)), Some(m.loc)));
            }
            let index = self.expr_ref(&m.value, &global)?;
            let slots =
                initial.get_or_insert_with(|| state.iter().map(|slot| slot.initial.clone()).collect::<Vec<_>>());
            let mut work = 0;
            let value = crate::vm::eval(&self.exprs[index as usize], slots, &self.exprs, &mut work);
            self.spend(work.max(0) as usize, Some(m.loc))?;
            self.count_value(&value);
            meta.set(&m.key, value);
            opening.push(crate::ActionOp::Emit { name: m.key.as_str().into(), args: vec![index] });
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
        if !opening.is_empty() {
            handlers.push(crate::Handler {
                name: "openingMeta".into(),
                parameters: 0,
                action: self.actions.len() as i32,
            });
            self.actions.push(Action { ops: opening, overlap: crate::Overlap::Together });
        }
        for h in &file.handlers {
            if h.params.len() > 16 {
                return Err(error(format!("handler {} takes at most 16 parameters", h.name), Some(h.loc)));
            }
            let names: &[&str] = match h.name.as_str() {
                "liveScroll" => &["phase", "y", "id", "t"],
                "windowInput" => &["kind", "dx", "dy", "phase", "precise", "over", "momentum"],
                _ => &[],
            };
            if !names.is_empty() && h.params.len() > names.len() {
                return Err(error(
                    format!("on {} receives at most {} arguments: {}", h.name, names.len(), names.join(", ")),
                    Some(h.loc),
                ));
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
        if self.performance_checks || !self.dynamic_repeat_warnings.is_empty() {
            let written = if self.dynamic_repeat_warnings.is_empty() { HashSet::new() } else { written_slots(&self.actions) };
            let growing = self.prelude_value("growingLists").and_then(Value::as_list)
                .map(|words| if self.performance_checks && !self.dynamic_repeat_warnings.is_empty() {
                    growing_lists::places(&self.file, self.modules.as_deref(), words)
                } else { HashSet::new() });
            self.warn_about_rows(root, &written, growing.as_ref(), &state, &sources);
        }
        if self.performance_checks {
            self.warn_about_timeline_ends(root);
            self.warn_about_unsized_pictures(root, &state);
        }
        if !self.unscrolled_lists.is_empty() {
            let mut pending = vec![root];
            while let Some(index) = pending.pop() {
                let node = &self.nodes[index as usize];
                if let Some(warning) = self.unscrolled_lists.get(&index) {
                    self.warnings.push(warning.clone());
                }
                if node.kind != crate::NodeKind::Scroll {
                    pending.extend(node.children.iter().copied());
                }
            }
        }
        let exprs = std::mem::take(&mut self.exprs);
        state.extend(self.scale_state());
        if self.uses_focus {
            state.push(StateSlot { name: "$focusedField".into(), initial: Value::string("") });
        }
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
            extra: (!self.vectors.is_empty())
                .then(|| Box::new(crate::Extra { vectors: std::mem::take(&mut self.vectors), ..Default::default() })),
        };
        if self.trust != crate::Trust::App && document.sources.len() > 32 {
            return Err(CompileError::new("too many source subscriptions", 1, 1));
        }
        if self.lints && !document.sources.is_empty() {
            self.lint_idle_clocks(&mut document, source_text);
        }
        if let Some(indices) = document.prune_nodes()
            && let Some(sites) = &mut self.view_sites
        {
            sites.renumber(&indices);
        }
        if !self.retain_expressions {
            document.remove_unused_expressions();
        }
        self.textures.layers(&document.nodes, &mut document.meta);
        Expr::link(&mut document.exprs);
        Ok(document)
    }

    fn calls_action<'f>(&'f self, first: &'f str, known: &mut HashMap<&'f str, bool>) -> bool {
        use crate::syntax::Stmt;
        let mut chain = Vec::new();
        let mut name = first;
        let result = loop {
            if let Some(value) = known.get(name) {
                break *value;
            }
            known.insert(name, false);
            chain.push(name);
            let reading = self.file.action_readings.get(name);
            let Some(function) = reading.or_else(|| self.file.action_functions.get(name)) else {
                break false;
            };
            if reading.is_none() && !function.is_single_call() {
                break true;
            }
            match function.body.last() {
                Some(Stmt::Host(callee, _, _)) => {
                    break self.libraries.function_of_kind(callee, FunctionKind::Action).is_some();
                }
                Some(Stmt::CallAction { name: callee, .. }) if !function.params.contains(callee) => name = callee,
                Some(
                    Stmt::Emit(..) | Stmt::Append(..) | Stmt::Remove(..) | Stmt::Toggle(..) | Stmt::CancelTimer(..),
                ) => {
                    if let Some(Ast::Call(callee, args, _)) = self.pure_declaration(name).map(|f| &*f.body) {
                        break self.pure_declaration(&self.symbol(callee, 0)).is_none()
                            && self.enum_constructor(callee, args, &Scope::root(0)).is_none();
                    }
                    break true;
                }
                _ => break false,
            }
        };
        for name in chain {
            known.insert(name, result);
        }
        result
    }

    fn compile_functions(&mut self) -> Result<()> {
        let file = self.file.clone();
        let mut promoted = Vec::new();
        let mut actions = file.action_functions.clone();
        let mut known = HashMap::new();
        for (name, action) in &file.action_readings {
            if self.calls_action(name, &mut known) {
                actions.insert(name.clone(), action.clone());
            }
        }
        self.resolved_action_functions = actions;
        let mut pure_functions: Vec<_> =
            file.functions.iter().filter(|f| !self.resolved_action_functions.contains_key(&f.name)).collect();
        if !self.resolved_action_functions.is_empty() {
            let known_pure: HashSet<&str> = pure_functions.iter().map(|f| f.name.as_str()).collect();
            let mut waiting: HashMap<String, Vec<String>> = HashMap::new();
            let mut ready: Vec<String> = Vec::new();
            for (name, action) in &file.action_functions {
                if !action.is_single_call() {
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
                        let linked = self.symbol(callee, self.origin(name));
                        if Builtin::named(callee).is_some()
                            || EachOp::named(callee).is_some()
                            || known_pure.contains(linked.as_str())
                        {
                            ready.push(name.clone());
                        } else if file.action_functions.contains_key(&linked) {
                            waiting.entry(linked).or_default().push(name.clone());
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
                        promoted.push(PureFunction {
                            name: name.clone(),
                            params: action.params.clone(),
                            body: Ast::Call(callee.clone(), args.clone(), *loc).into(),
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
        pure_functions.extend(&promoted);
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
            let module = self.origin(&f.name);
            if self.retain_expressions
                && let Some(sites) = &mut self.view_sites
            {
                sites.note_function(index, &f.name, f.loc, module);
            }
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
        if let Some(sites) = &mut self.view_sites {
            sites.function = None;
        }
        Ok(())
    }

    fn note_lambda(&mut self, index: i32, what: std::fmt::Arguments<'_>, loc: Location, module: i32) {
        if self.retain_expressions
            && let Some(sites) = &mut self.view_sites
        {
            sites.note_lambda(index, what, loc, module);
        }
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
        let mut visited = HashSet::from([f]);
        let mut pending = vec![f];
        while let Some(current) = pending.pop() {
            let code = &self.exprs[current as usize].code;
            self.charge(code.len());
            for instruction in code {
                let callee = match instruction {
                    Instr::Apply(callee, _) | Instr::Each(_, callee, _) => *callee,
                    Instr::Slot(_) | Instr::Host(..) => {
                        self.foldable.insert(f, false);
                        return false;
                    }
                    Instr::Call(builtin, count) if builtin.waits_for_page(*count) => {
                        self.foldable.insert(f, false);
                        return false;
                    }
                    _ => continue,
                };
                match self.foldable.get(&callee) {
                    Some(false) => {
                        self.foldable.insert(f, false);
                        return false;
                    }
                    None if visited.insert(callee) => pending.push(callee),
                    _ => {}
                }
            }
        }
        self.foldable.extend(visited.into_iter().map(|index| (index, true)));
        true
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

    fn charge(&self, amount: usize) -> bool {
        let used = self.work.get().saturating_add(amount);
        self.work.set(used);
        used <= 10_000_000
    }

    fn count_value(&self, value: &Value) -> bool {
        let mut pending = Vec::new();
        let mut next = Some(value);
        while let Some(value) = next {
            if !self.charge(1) {
                return false;
            }
            match value {
                Value::String(s) => {
                    if !self.charge(s.len() >> 5) {
                        return false;
                    }
                }
                Value::List(items) => pending.extend(items.iter()),
                Value::Record(fields) => pending.extend(fields.iter().map(|(_, v)| v)),
                _ => {}
            }
            next = pending.pop();
        }
        true
    }

    fn spend(&mut self, amount: usize, location: Option<Location>) -> Result<()> {
        self.work_location = location.or(self.work_location);
        if !self.charge(amount) {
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
        let index = self.nodes.len() as i32;
        self.nodes.push(node);
        if let Some(sites) = &mut self.view_sites
            && let Some(call) = sites.active_call
        {
            sites.symbols.node_calls.insert(index, call);
        }
        index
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
