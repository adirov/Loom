use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{PRELUDE_BASE, Resolver, Result, error, prelude::Selection};
use crate::syntax::{
    Component, Expr as Ast, FileAst, FunctionTypes, Location, LoomType, PureBinding, PureFunction, TypeDeclaration,
    TypeShape, View, Modifier,
};
use crate::{CompileError, Lexer, Parser};

const SOURCE_LIMIT: usize = 1_048_576;
const TOTAL_LIMIT: usize = 4 * SOURCE_LIMIT;
pub(super) const PRELUDE_MODULE: i32 = -1;

pub(crate) const BUILTIN_NAMES: [&str; 7] =
    ["loom:vec3", "loom:vec2", "loom:flight", "loom:wind", "loom:chase", "loom:steer", "loom:weather"];

pub fn builtin_module(path: &str) -> Option<&'static str> {
    Some(match path {
        "loom:vec3" => include_str!("../../modules/vec3.loom"),
        "loom:vec2" => include_str!("../../modules/vec2.loom"),
        "loom:flight" => include_str!("../../modules/flight.loom"),
        "loom:wind" => include_str!("../../modules/wind.loom"),
        "loom:chase" => include_str!("../../modules/chase.loom"),
        "loom:steer" => include_str!("../../modules/steer.loom"),
        "loom:weather" => include_str!("../../modules/weather.loom"),
        _ => return None,
    })
}

#[derive(Clone, Debug)]
pub struct ModuleSource {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Default)]
pub(crate) struct ModuleGraph {
    pub texts: Vec<String>,
    pub visible: HashMap<i32, HashMap<String, String>>,
    pub visible_types: HashMap<i32, HashMap<String, String>>,
    pub origins: HashMap<String, i32>,
    pub sources: HashMap<i32, String>,
    pub imports: HashMap<i32, BTreeSet<String>>,
    pub aliases: HashMap<i32, BTreeSet<String>>,
    pub constants: HashMap<String, (Ast, Location)>,
    pub constant_types: HashMap<String, LoomType>,
    pub ordered_constants: Vec<String>,
    pub prelude: Selection,
}

impl ModuleGraph {
    pub fn symbol(&self, name: &str, module: i32) -> String {
        if let Some(s) = self.visible.get(&module).and_then(|v| v.get(name)) {
            return s.clone();
        }
        if let Some((_, constant)) = self.prelude.constant(name) {
            return constant.key.clone();
        }
        if module == 0 { name.to_owned() } else { format!("@{module}.{name}") }
    }

    pub fn type_symbol(&self, name: &str, module: i32) -> String {
        self.visible_types.get(&module).and_then(|v| v.get(name)).cloned().unwrap_or_else(|| name.to_owned())
    }

    pub fn origin(&self, name: &str) -> i32 {
        match self.origins.get(name) {
            Some(&module) => module,
            None if self.prelude.constant_at(name).is_some() => PRELUDE_MODULE,
            None => 0,
        }
    }

    pub fn constant(&self, key: &str) -> Option<(&Ast, Location)> {
        if let Some((_, constant)) = self.prelude.constant_at(key) {
            return Some((&constant.value, constant.loc));
        }
        self.constants.get(key).map(|(value, loc)| (value, *loc))
    }
}

pub(crate) fn is_module(file: &FileAst) -> bool {
    file.roots.is_empty()
        && file.handlers.is_empty()
        && file.sources.is_empty()
        && file.meta.is_empty()
        && file.requirements.is_empty()
        && file.shaders.is_empty()
        && file.voxels.is_empty()
        && file.game_assets.is_empty()
        && file.title.is_empty()
        && file.state.iter().all(|s| file.constant_names.contains(&s.0))
        && (!file.components.is_empty()
            || !file.functions.is_empty()
            || file.action_functions.values().any(|f| f.is_single_call())
            || !file.state.is_empty()
            || !file.types.is_empty()
            || !file.module_imports.is_empty())
}

enum Failure {
    Message(String),
    Compile(CompileError),
}

impl From<CompileError> for Failure {
    fn from(e: CompileError) -> Failure {
        Failure::Compile(e)
    }
}

fn parse_module(source: &str, id: i32, compact: bool) -> std::result::Result<FileAst, Failure> {
    let tokens = Lexer::new(source, PRELUDE_BASE * (id as u64 + 1), 1).read_tokens(true)?;
    let file = Parser::new(tokens, false).with_compact_lists(compact).file(false)?;
    if !is_module(&file) {
        return Err(Failure::Message(
            "modules may declare types, enums, components, functions and let constants".into(),
        ));
    }
    Ok(file)
}

struct CachedModule {
    id: i32,
    text: String,
    file: std::rc::Rc<FileAst>,
}

#[derive(Default)]
pub(super) struct ModuleCache(std::cell::RefCell<std::collections::VecDeque<CachedModule>>);

impl ModuleCache {
    fn parse(&self, text: &str, id: i32) -> std::result::Result<std::rc::Rc<FileAst>, Failure> {
        let mut cache = self.0.borrow_mut();
        if let Some(index) = cache.iter().position(|entry| entry.id == id && entry.text == text)
            && let Some(hit) = cache.remove(index)
        {
            let file = hit.file.clone();
            cache.push_front(hit);
            return Ok(file);
        }
        let file = std::rc::Rc::new(parse_module(text, id, text.len() <= 8192)?);
        if text.len() <= 8192 {
            let mut bytes = text.len();
            let count = cache
                .iter()
                .take_while(|entry| {
                    bytes += entry.text.len();
                    bytes <= 32_768
                })
                .count();
            cache.truncate(count.min(31));
            cache.push_front(CachedModule { id, text: text.to_owned(), file: file.clone() });
        }
        Ok(file)
    }
}

pub(super) fn link(
    mut entry: FileAst,
    resolver: Option<Resolver>,
    root_id: Option<&str>,
    cache: Option<&ModuleCache>,
) -> Result<(FileAst, ModuleGraph)> {
    let mut linker = Linker {
        cache,
        resolver,
        graph: ModuleGraph::default(),
        ids: HashMap::new(),
        stack: Vec::new(),
        loaded: HashMap::new(),
        entry: FileAst { types: entry.types.clone(), ..FileAst::default() },
        total_bytes: 0,
        edges: 0,
    };
    if let Some(id) = root_id {
        linker.stack.push(id.to_owned());
    }
    match linker.connect(&entry, 0, root_id) {
        Ok(()) => {
            entry.types = linker.entry.types;
            entry.components.append(&mut linker.entry.components);
            entry.functions.append(&mut linker.entry.functions);
            entry.action_functions.append(&mut linker.entry.action_functions);
            entry.function_types.append(&mut linker.entry.function_types);
            entry.func_bindings.append(&mut linker.entry.func_bindings);
            Ok((entry, linker.graph))
        }
        Err(Failure::Compile(e)) => Err(e),
        Err(Failure::Message(m)) => Err(error(m, None)),
    }
}

type Exports = (BTreeMap<String, String>, BTreeMap<String, String>);

struct Linker<'r> {
    cache: Option<&'r ModuleCache>,
    resolver: Option<Resolver<'r>>,
    graph: ModuleGraph,
    ids: HashMap<String, i32>,
    stack: Vec<String>,
    loaded: HashMap<i32, Exports>,
    entry: FileAst,
    total_bytes: usize,
    edges: usize,
}

fn remap(ty: &LoomType, table: &BTreeMap<String, String>) -> LoomType {
    match ty {
        LoomType::Named(name) => LoomType::Named(table.get(name).cloned().unwrap_or_else(|| name.clone())),
        LoomType::List(e) => LoomType::List(remap(e, table).into()),
        LoomType::Dictionary(k, v) => LoomType::Dictionary(remap(k, table).into(), remap(v, table).into()),
        LoomType::Optional(w) => LoomType::Optional(remap(w, table).into()),
        LoomType::Null | LoomType::Unknown => ty.clone(),
    }
}

fn remap_declaration(decl: &TypeDeclaration, table: &BTreeMap<String, String>) -> TypeDeclaration {
    let shape = match &decl.shape {
        TypeShape::Record(fields) => {
            TypeShape::Record(fields.iter().map(|(k, v)| (k.clone(), remap(v, table))).collect())
        }
        TypeShape::Enumeration(cases) => TypeShape::Enumeration(cases.clone()),
    };
    TypeDeclaration {
        shape,
        loc: decl.loc,
        payloads: decl.payloads.iter().map(|(k, v)| (k.clone(), remap(v, table))).collect(),
        ordered_cases: decl.ordered_cases.clone(),
    }
}

fn remap_view(view: &View, table: &BTreeMap<String, String>) -> View {
    let all = |views: &[View]| views.iter().map(|v| remap_view(v, table)).collect::<Vec<_>>();
    match view {
        View::Local(name, e, loc, ty) => {
            View::Local(name.clone(), e.clone(), *loc, ty.as_ref().map(|t| remap(t, table)))
        }
        View::Conditional(c, then, otherwise) => View::Conditional(c.clone(), all(then), otherwise.as_deref().map(all)),
        View::ForEach { inline, item, index, items, key, body, modifiers, loc } => View::ForEach {
            inline: *inline,
            item: item.clone(),
            index: index.clone(),
            items: items.clone(),
            key: key.clone(),
            body: all(body),
            modifiers: modifiers.clone(),
            loc: *loc,
        },
        View::Call { name, args, children, trailing_action, modifiers, loc } => View::Call {
            name: name.clone(),
            args: args.clone(),
            children: children.as_deref().map(all),
            trailing_action: trailing_action.clone(),
            modifiers: modifiers.iter().map(|m| Modifier {
                name: m.name.clone(), args: m.args.clone(), loc: m.loc, views: m.views.as_deref().map(all),
            }).collect(),
            loc: *loc,
        },
        View::Slot(name, args, fallback, loc) => {
            View::Slot(name.clone(), args.clone(), fallback.as_deref().map(all), *loc)
        }
        View::Content => View::Content,
    }
}

impl Linker<'_> {
    fn connect(&mut self, file: &FileAst, id: i32, source_id: Option<&str>) -> std::result::Result<(), Failure> {
        let mut own: BTreeMap<String, String> = BTreeMap::new();
        let single_calls = file.action_functions.iter().filter(|(_, action)| id != 0 && action.is_single_call());
        let mut declarations: Vec<_> = file.components.values().map(|c| (&c.name, c.loc))
            .chain(file.functions.iter().map(|f| (&f.name, f.loc)))
            .chain(single_calls.clone().map(|(name, action)| (name, action.loc)))
            .chain(file.state.iter().map(|s| (&s.0, s.2)))
            .collect();
        declarations.sort_by_key(|&(name, loc)| (name, loc.offset));
        let linked_name = |name: &str| if id == 0 { name.to_owned() } else { format!("@{id}.{name}") };
        for (name, loc) in declarations {
            let linked = linked_name(name);
            if own.insert(name.clone(), linked.clone()).is_some() && id != 0 {
                let mut failure = error(format!("duplicate declaration {name}"), Some(loc));
                failure.file = source_id.map(str::to_owned);
                return Err(Failure::Compile(failure));
            }
            self.graph.origins.insert(linked, id);
        }
        let own_types: BTreeMap<String, String> =
            file.types.keys().map(|name| (name.clone(), linked_name(name))).collect();
        let mut visible = own.clone();
        let mut visible_types = own_types.clone();
        for dependency in &file.module_imports {
            let result = self.import(
                dependency.path.as_str(),
                dependency.alias.as_deref(),
                id,
                source_id,
                &mut visible,
                &mut visible_types,
            );
            if let Err(failure) = result {
                return Err(Failure::Compile(self.failure(failure, dependency, id, source_id)));
            }
        }
        self.graph.visible.insert(id, visible.into_iter().collect());
        self.graph.visible_types.insert(id, visible_types.clone().into_iter().collect());
        self.graph.imports.insert(id, file.imports.clone());
        self.loaded.insert(id, (own.clone(), own_types.clone()));
        if id == 0 {
            return Ok(());
        }
        for (name, decl) in &file.types {
            if let Some(key) = own_types.get(name) {
                self.entry.types.insert(key.clone(), std::rc::Rc::new(remap_declaration(decl, &visible_types)));
            }
        }
        for (name, component) in &file.components {
            let Some(key) = own.get(name) else { continue };
            let remapped = if visible_types.is_empty() {
                component.clone()
            } else {
                std::rc::Rc::new(Component {
                    loc: component.loc,
                    name: component.name.clone(),
                    params: component.params.clone(),
                    body: component.body.iter().map(|v| remap_view(v, &visible_types)).collect(),
                    param_types: component
                        .param_types
                        .iter()
                        .map(|(k, v)| (k.clone(), remap(v, &visible_types)))
                        .collect(),
                })
            };
            self.entry.components.insert(key.clone(), remapped);
        }
        for function in &file.functions {
            let Some(key) = own.get(&function.name) else { continue };
            self.entry.functions.push(PureFunction {
                name: key.clone(),
                params: function.params.clone(),
                body: function.body.clone(),
                loc: function.loc,
            });
        }
        for (name, action) in single_calls.clone() {
            self.entry.action_functions.insert(own[name].clone(), action.clone());
        }
        for name in file.functions.iter().map(|f| &f.name).chain(single_calls.map(|(name, _)| name)) {
            let key = &own[name];
            let types = file.function_types.get(name);
            let filtered;
            let table = match types {
                Some(t) if !t.generics.is_empty() => {
                    filtered = visible_types
                        .iter()
                        .filter(|(k, _)| !t.generics.contains(*k))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    &filtered
                }
                _ => &visible_types,
            };
            if let Some(types) = types {
                self.entry.function_types.insert(
                    key.clone(),
                    FunctionTypes {
                        parameters: types.parameters.iter().map(|(k, v)| (k.clone(), remap(v, table))).collect(),
                        result: types.result.as_ref().map(|r| remap(r, table)),
                        generics: types.generics.clone(),
                    },
                );
            }
            if let Some(bindings) = file.func_bindings.get(name) {
                let remapped = if table.is_empty() {
                    bindings.clone()
                } else {
                    bindings
                        .iter()
                        .map(|b| PureBinding {
                            name: b.name.clone(),
                            declared: b.declared.as_ref().map(|t| remap(t, table)),
                            value: b.value.clone(),
                            loc: b.loc,
                        })
                        .collect()
                };
                self.entry.func_bindings.insert(key.clone(), remapped);
            }
        }
        for (name, expr, loc) in &file.state {
            if let Some(key) = own.get(name) {
                self.graph.constants.insert(key.clone(), (expr.clone(), *loc));
                if let Some(ty) = file.state_types.get(name) {
                    self.graph.constant_types.insert(key.clone(), remap(ty, &visible_types));
                }
                self.graph.ordered_constants.push(key.clone());
            }
        }
        Ok(())
    }

    fn failure(
        &self,
        failure: Failure,
        dependency: &crate::syntax::ModuleImport,
        id: i32,
        source_id: Option<&str>,
    ) -> CompileError {
        match failure {
            Failure::Compile(e) if e.file.is_some() => e,
            other => {
                let text = match other {
                    Failure::Message(m) => m,
                    Failure::Compile(e) => e.message,
                };
                let mut e = error(format!("{}: {text}", dependency.path), Some(dependency.loc));
                e.file = if id == 0 { None } else { source_id.map(str::to_owned) };
                e
            }
        }
    }

    fn import(
        &mut self,
        path: &str,
        alias: Option<&str>,
        id: i32,
        source_id: Option<&str>,
        visible: &mut BTreeMap<String, String>,
        visible_types: &mut BTreeMap<String, String>,
    ) -> std::result::Result<(), Failure> {
        let (symbols, types) = self.load(path, source_id)?;
        if let Some(alias) = alias
            && !symbols.is_empty()
        {
            self.graph.aliases.entry(id).or_default().insert(alias.to_owned());
        }
        let exposed = |name: &str| alias.map_or_else(|| name.to_owned(), |a| format!("{a}.{name}"));
        for (name, linked) in &symbols {
            let shown = exposed(name);
            if visible.insert(shown.clone(), linked.clone()).is_some() {
                return Err(Failure::Message(format!("duplicate imported declaration {shown}")));
            }
        }
        for (name, linked) in &types {
            let shown = exposed(name);
            if visible_types.insert(shown.clone(), linked.clone()).is_some() {
                return Err(Failure::Message(format!("duplicate imported type {shown}")));
            }
            if id == 0
                && let Some(decl) = self.entry.types.get(linked).cloned()
            {
                if self.entry.types.contains_key(&shown) {
                    return Err(Failure::Message(format!("duplicate imported type {shown}")));
                }
                self.entry.types.insert(shown, decl);
            }
        }
        Ok(())
    }

    fn load(&mut self, path: &str, importer: Option<&str>) -> std::result::Result<Exports, Failure> {
        self.edges += 1;
        if self.edges > 256 || self.stack.len() >= 32 {
            return Err(Failure::Message("too many module imports".into()));
        }
        let builtin = path.starts_with("loom:");
        let input = if builtin {
            let Some(text) = builtin_module(path) else {
                return Err(Failure::Message(format!("unknown built-in module {path} ({})", BUILTIN_NAMES.join(", "))));
            };
            ModuleSource { id: path.to_owned(), text: text.to_owned() }
        } else {
            let relative = path.starts_with("./") || path.starts_with("../");
            let host = path.split_once(':').is_some_and(|(namespace, name)| {
                !namespace.is_empty()
                    && !name.is_empty()
                    && namespace.bytes().chain(name.bytes()).all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            });
            if path.len() > 512
                || (!host && (!relative || !path.ends_with(".loom")))
                || path.contains('\\')
                || path.chars().any(|c| (c as u32) < 32)
            {
                return Err(Failure::Message(
                    "expected a relative .loom module path or a built-in loom: module".into(),
                ));
            }
            let Some(resolver) = self.resolver else {
                return Err(Failure::Compile(CompileError::new(
                    "module imports other than loom: modules require a resolver",
                    1,
                    1,
                )));
            };
            resolver(path, importer).map_err(Failure::Message)?
        };
        if self.stack.contains(&input.id) {
            let mut cycle = self.stack.clone();
            cycle.push(input.id.clone());
            return Err(Failure::Message(format!("module import cycle: {}", cycle.join(" → "))));
        }
        if let Some(id) = self.ids.get(&input.id)
            && let Some(exports) = self.loaded.get(id)
        {
            return Ok(exports.clone());
        }
        self.total_bytes += input.text.len();
        if self.ids.len() >= 64 || input.text.len() > SOURCE_LIMIT || self.total_bytes > TOTAL_LIMIT {
            return Err(Failure::Message("module source limit exceeded".into()));
        }
        let id = self.ids.len() as i32 + 1;
        self.ids.insert(input.id.clone(), id);
        self.graph.sources.insert(id, input.id.clone());
        self.stack.push(input.id.clone());
        let result = (|| {
            let parsed = match self.cache {
                Some(cache) if !path.starts_with('.') => cache.parse(&input.text, id),
                _ => parse_module(&input.text, id, false).map(std::rc::Rc::new),
            };
            let file = match parsed {
                Ok(file) => file,
                Err(Failure::Compile(mut e)) => {
                    e.file = Some(input.id.clone());
                    return Err(Failure::Compile(e));
                }
                Err(other) => return Err(other),
            };
            self.graph.texts.push(input.text);
            self.connect(&file, id, Some(&input.id))?;
            Ok(self.loaded.get(&id).cloned().unwrap_or_default())
        })();
        self.stack.pop();
        result
    }
}
