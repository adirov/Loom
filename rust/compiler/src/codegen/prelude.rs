use super::{PRELUDE_BASE, Result, error};
use crate::{Lexer, Parser, syntax::FileAst};
use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap, HashSet},
};

struct Section {
    name: String,
    source: String,
    dependencies: Vec<usize>,
    parsed: OnceCell<Result<FileAst>>,
}

pub struct Prelude {
    sections: Vec<Section>,
    owners: HashMap<String, usize>,
    references: HashMap<String, Vec<String>>,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|s| !s.is_empty())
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

    fn ast(&self, index: usize) -> Result<&FileAst> {
        self.parsed
            .get_or_init(|| {
                let tokens = Lexer::new(&self.source, PRELUDE_BASE + ((index as u64) << 32), 1).tokens()?;
                let file = Parser::new(tokens, false).file(true)?;
                if let Some(action) = file.action_functions.values().min_by_key(|a| a.loc.offset) {
                    return Err(error(
                        format!("a prelude func must be pure: {} runs actions", action.name),
                        Some(action.loc),
                    ));
                }
                Ok(file)
            })
            .as_ref()
            .map_err(|e| {
                let mut e = e.clone();
                e.file = Some(self.name.clone());
                e.in_prelude = true;
                e
            })
    }
}

impl Prelude {
    pub fn parse(source: &str) -> Result<Self> {
        let mut sections = vec![Section::new("prelude")];
        let mut owners = HashMap::new();
        let mut references = HashMap::<String, Vec<String>>::new();
        for line in source.split_inclusive('\n') {
            if let Some(name) = line.strip_prefix("//@family ") {
                if sections.len() >= 256 {
                    return Err(error("too many prelude families", None));
                }
                sections.push(Section::new(&format!("prelude/{}", name.trim_end())));
                continue;
            }
            if let Some(name) = declaration(line) {
                owners.insert(name.to_owned(), sections.len() - 1);
            }
            sections.last_mut().unwrap().source.push_str(line);
        }
        let declared: HashSet<_> = owners.keys().map(String::as_str).collect();
        for section in &mut sections {
            let mut current = None;
            let mut dependencies = BTreeSet::new();
            for line in section.source.lines() {
                if let Some(name) = declaration(line) {
                    references.insert(name.to_owned(), Vec::new());
                    current = Some(name.to_owned());
                }
                for word in words(line).filter(|word| declared.contains(word)) {
                    dependencies.insert(owners[word]);
                    if let Some(name) = &current {
                        references.get_mut(name).unwrap().push(word.to_owned());
                    }
                }
            }
            section.dependencies = dependencies.into_iter().collect();
        }
        sections[0].ast(0)?;
        Ok(Self { sections, owners, references })
    }

    pub(super) fn resolve(&self, source: &str, modules: &[String]) -> Result<FileAst> {
        let mut pending = vec![0];
        let mut queue = Vec::new();
        for text in std::iter::once(source).chain(modules.iter().map(String::as_str)) {
            for word in words(text) {
                if let Some(&id) = self.owners.get(word) {
                    pending.push(id);
                    queue.push(word);
                }
            }
        }
        let mut reached = HashSet::new();
        while let Some(word) = queue.pop() {
            if reached.insert(word)
                && let Some(more) = self.references.get(word)
            {
                queue.extend(more.iter().map(String::as_str));
            }
        }
        let mut selected = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if selected.insert(id) {
                pending.extend(&self.sections[id].dependencies);
            }
        }
        let mut result = FileAst::default();
        for id in selected {
            let file = self.sections[id].ast(id)?;
            result.components.extend(file.components.clone());
            result.types.extend(file.types.clone());
            result.state.extend(file.state.iter().filter(|s| file.constant_names.contains(&s.0)).cloned());
            for function in &file.functions {
                let name = &function.name;
                if self.owners.get(name) != Some(&id) || !reached.contains(name.as_str()) {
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
        Ok(result)
    }
}
