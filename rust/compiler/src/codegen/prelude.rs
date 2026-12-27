use super::{PRELUDE_BASE, Result, error, exprs::literal_value};
use crate::{
    Lexer, Parser, Value,
    syntax::{Component, Expr, FileAst, Location},
};
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};

const KEY_PREFIX: &str = "@prelude.";

pub(crate) struct Constant {
    pub(super) key: String,
    pub(super) value: Expr,
    pub(super) loc: Location,
    pub(super) literal: Option<(Value, usize)>,
}

impl Constant {
    fn new(name: &str, value: Expr, loc: Location) -> Self {
        let literal = match literal_value(&value) {
            (Some(literal), work) => Some((literal, work)),
            (None, _) => None,
        };
        Self { key: format!("{KEY_PREFIX}{name}"), value, loc, literal }
    }

    fn name(&self) -> &str {
        &self.key[KEY_PREFIX.len()..]
    }
}

struct Parsed {
    file: FileAst,
    constants: Vec<Rc<Constant>>,
}

#[derive(Clone, Default)]
struct Names {
    known: Vec<bool>,
    components: Vec<(usize, Rc<Component>)>,
    constants: Vec<(usize, Rc<Constant>)>,
}

impl Names {
    fn add(&mut self, id: usize, parsed: &Parsed) {
        self.known[id] = true;
        self.components.extend(parsed.file.components.values().map(|c| (id, c.clone())));
        self.components.sort_by(|a, b| (&a.1.name, a.0).cmp(&(&b.1.name, b.0)));
        self.constants.extend(parsed.constants.iter().map(|c| (id, c.clone())));
        self.constants.sort_by(|a, b| (&a.1.key, a.0).cmp(&(&b.1.key, b.0)));
    }
}

#[derive(Clone, Default)]
pub(crate) struct Selection {
    names: Rc<Names>,
    sections: Rc<[bool]>,
    constants: Vec<Rc<Constant>>,
}

impl Selection {
    fn last<T>(&self, list: &[(usize, T)], name: &str, name_of: impl Fn(&T) -> &str) -> Option<usize> {
        let end = list.partition_point(|(_, item)| name_of(item) <= name);
        let same = list[..end].iter().rev().take_while(|(_, item)| name_of(item) == name);
        same.zip((0..end).rev()).find(|((section, _), _)| self.sections[*section]).map(|(_, index)| index)
    }

    pub(super) fn component(&self, name: &str) -> Option<&Rc<Component>> {
        let list = &self.names.components;
        self.last(list, name, |c| &c.name).map(|index| &list[index].1)
    }

    pub(super) fn typed_components(&self) -> impl Iterator<Item = &Rc<Component>> {
        self.names.components.iter().enumerate().filter_map(|(index, (_, component))| {
            let shown = !component.param_types.is_empty()
                && self.last(&self.names.components, &component.name, |c| &c.name) == Some(index);
            shown.then_some(component)
        })
    }

    pub(super) fn constants(&self) -> &[Rc<Constant>] {
        &self.constants
    }

    pub(super) fn constant_count(&self) -> usize {
        self.names.constants.len()
    }

    pub(super) fn constant(&self, name: &str) -> Option<(usize, &Rc<Constant>)> {
        let list = &self.names.constants;
        self.last(list, name, |c| c.name()).map(|index| (index, &list[index].1))
    }

    pub(super) fn constant_at(&self, key: &str) -> Option<(usize, &Rc<Constant>)> {
        self.constant(key.strip_prefix(KEY_PREFIX)?)
    }
}

struct Section {
    name: String,
    source: String,
    dependencies: Vec<usize>,
    parsed: OnceCell<Result<Parsed>>,
}

struct Declaration {
    section: usize,
    dependencies: Vec<usize>,
}

pub struct Prelude {
    pub(super) modules: super::modules::ModuleCache,
    sections: Vec<Section>,
    owners: HashMap<String, usize>,
    shapes: [u64; 128],
    declarations: Vec<Declaration>,
    names: RefCell<Rc<Names>>,
}

const WORD_PARTS: [bool; 256] = {
    let mut parts = [false; 256];
    let mut b = 0;
    while b < 128 {
        parts[b] = (b as u8).is_ascii_alphanumeric() || b as u8 == b'_';
        b += 1;
    }
    parts
};

fn words(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    let part = |b: &u8| WORD_PARTS[usize::from(*b)];
    let mut end = 0;
    std::iter::from_fn(move || {
        let start = end + bytes[end..].iter().position(part)?;
        end = bytes[start..].iter().position(|b| !part(b)).map_or(bytes.len(), |count| start + count);
        Some(&text[start..end])
    })
}

fn shape(word: &str) -> (usize, u64) {
    (usize::from(word.as_bytes()[0]), 1 << word.len().min(63))
}

fn declaration(line: &str) -> Option<&str> {
    let (keyword, rest) = line.split_once(' ')?;
    if !matches!(keyword, "component" | "func" | "let" | "type" | "enum") {
        return None;
    }
    words(rest).next()
}

impl Section {
    fn new(name: &str) -> Self {
        Self { name: name.into(), source: String::new(), dependencies: Vec::new(), parsed: OnceCell::new() }
    }

    fn ast(&self, index: usize) -> Result<&Parsed> {
        self.parsed
            .get_or_init(|| {
                let tokens = Lexer::new(&self.source, PRELUDE_BASE + ((index as u64) << 32), 1).tokens()?;
                let mut file = Parser::new(tokens, false).with_compact_lists(true).file(true)?;
                if let Some(action) = file.action_functions.values().min_by_key(|a| a.loc.offset) {
                    return Err(error(
                        format!("a prelude func must be pure: {} runs actions", action.name),
                        Some(action.loc),
                    ));
                }
                let constants = std::mem::take(&mut file.state)
                    .into_iter()
                    .filter(|(name, _, _)| file.constant_names.contains(name))
                    .map(|(name, value, loc)| Rc::new(Constant::new(&name, value, loc)))
                    .collect();
                Ok(Parsed { file, constants })
            })
            .as_ref()
            .map_err(|e| {
                let mut e = e.clone();
                e.in_prelude = true;
                e
            })
    }
}

impl Prelude {
    pub(crate) fn build_sections(&self) -> impl Iterator<Item = (&str, &str)> {
        self.sections.iter().map(|s| (s.name.strip_prefix("prelude/").unwrap_or(""), s.source.as_str()))
    }

    pub(super) fn section_names(&self) -> impl Iterator<Item = &str> {
        self.sections.iter().map(|section| section.name.as_str())
    }

    pub fn parse(source: &str) -> Result<Self> {
        let mut sections = vec![Section::new("prelude")];
        let mut owners = HashMap::new();
        let mut declarations = Vec::new();
        for line in source.split_inclusive('\n') {
            if let Some(name) = line.strip_prefix("//@family ") {
                if sections.len() >= 256 {
                    return Err(error("too many prelude families", None));
                }
                let previous = &mut sections.last_mut().unwrap().source;
                if previous.ends_with('\n') {
                    previous.pop();
                }
                let name = name.strip_suffix('\n').unwrap_or(name);
                sections.push(Section::new(&format!("prelude/{name}")));
                continue;
            }
            if let Some(name) = declaration(line) {
                let index = *owners.entry(name.to_owned()).or_insert_with(|| {
                    let index = declarations.len();
                    declarations.push(Declaration { section: 0, dependencies: Vec::new() });
                    index
                });
                declarations[index].section = sections.len() - 1;
            }
            sections.last_mut().unwrap().source.push_str(line);
        }
        let mut used = vec![false; sections.len()];
        for section in &mut sections {
            used.fill(false);
            let mut current = None;
            for line in section.source.lines() {
                if let Some(name) = declaration(line) {
                    current = owners.get(name).copied();
                    if let Some(index) = current {
                        declarations[index].dependencies.clear();
                    }
                }
                for index in words(line).filter_map(|word| owners.get(word).copied()) {
                    used[declarations[index].section] = true;
                    if let Some(at) = current
                        && at != index
                    {
                        declarations[at].dependencies.push(index);
                    }
                }
            }
            section.dependencies.extend(used.iter().enumerate().filter_map(|(id, &present)| present.then_some(id)));
        }
        for declaration in &mut declarations {
            declaration.dependencies.sort_unstable();
            declaration.dependencies.dedup();
        }
        sections[0].ast(0)?;
        let mut shapes = [0; 128];
        for name in owners.keys() {
            let (first, length) = shape(name);
            shapes[first] |= length;
        }
        let names = Names { known: vec![false; sections.len()], ..Names::default() };
        Ok(Self {
            sections,
            owners,
            shapes,
            declarations,
            names: RefCell::new(Rc::new(names)),
            modules: Default::default(),
        })
    }

    fn selection<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> (Vec<bool>, Vec<bool>) {
        let mut pending = vec![0];
        let mut queue = Vec::new();
        let mut reached = vec![false; self.declarations.len()];
        for text in texts {
            let known = words(text).filter(|word| {
                let (first, length) = shape(word);
                self.shapes[first] & length != 0
            });
            for &index in known.filter_map(|word| self.owners.get(word)) {
                if !reached[index] {
                    reached[index] = true;
                    pending.push(self.declarations[index].section);
                    queue.push(index);
                }
            }
        }
        while let Some(index) = queue.pop() {
            for &next in &self.declarations[index].dependencies {
                if !reached[next] {
                    reached[next] = true;
                    queue.push(next);
                }
            }
        }
        let mut selected = vec![false; self.sections.len()];
        while let Some(id) = pending.pop() {
            if !selected[id] {
                selected[id] = true;
                pending.extend(&self.sections[id].dependencies);
            }
        }
        (selected, reached)
    }

    pub fn families_referencing<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Vec<(&str, &str)> {
        let (selected, _) = self.selection(texts);
        self.sections.iter().zip(selected).skip(1).filter_map(|(section, active)| {
            active.then(|| (section.name.strip_prefix("prelude/").unwrap(), section.source.as_str()))
        }).collect()
    }

    pub(super) fn resolve(
        &self,
        source: &str,
        modules: &[String],
        families: Option<&mut Vec<String>>,
    ) -> Result<(FileAst, Selection)> {
        let (selected, reached) = self.selection(std::iter::once(source).chain(modules.iter().map(String::as_str)));
        if let Some(families) = families {
            families.extend(self.sections.iter().zip(&selected).skip(1).filter_map(|(section, active)| {
                active.then(|| section.name["prelude/".len()..].to_owned())
            }));
        }
        let mut result = FileAst::default();
        let mut constants = Vec::new();
        for (id, &active) in selected.iter().enumerate() {
            if !active {
                continue;
            }
            let parsed = self.sections[id].ast(id)?;
            let mut names = self.names.borrow_mut();
            if !names.known[id] {
                Rc::make_mut(&mut names).add(id, parsed);
            }
            constants.extend(parsed.constants.iter().cloned());
            let file = &parsed.file;
            for shader in &file.shaders {
                result.shaders.retain(|other| other.name != shader.name);
                result.shaders.push(shader.clone());
            }
            result.types.extend(file.types.clone());
            for function in &file.functions {
                let name = &function.name;
                if !self.owners.get(name).is_some_and(|&i| self.declarations[i].section == id && reached[i]) {
                    continue;
                }
                result.functions.push(function.clone());
                if let Some(ty) = file.function_types.get(name) {
                    result.function_types.insert(name.clone(), ty.clone());
                }
                if let Some(bindings) = file.func_bindings.get(name) {
                    result.func_bindings.insert(name.clone(), bindings.clone());
                }
            }
        }
        let names = self.names.borrow().clone();
        Ok((result, Selection { names, sections: selected.into(), constants }))
    }
}
