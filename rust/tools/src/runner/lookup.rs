use super::screen::Screen;
use loom_compiler::PropKey;
use loom_runtime::model::Value;
use loom_strings::canonical;
use std::collections::HashMap;

const NONE: u32 = u32::MAX;

#[derive(Default)]
pub(super) struct Lookup {
    revision: Option<u64>,
    names: HashMap<String, u32>,
    next_named: Vec<u32>,
    has_alternatives: bool,
    children: Vec<u32>,
    siblings: Vec<u32>,
}

impl Lookup {
    pub(super) fn update(&mut self, screen: &Screen<'_>) {
        let revision = screen.runtime.revision();
        if self.revision == Some(revision) {
            return;
        }
        let instances = screen.runtime.instances();
        self.names.clear();
        self.next_named.clear();
        self.next_named.resize(instances.len(), NONE);
        self.has_alternatives = false;
        self.children.clear();
        self.children.resize(instances.len(), NONE);
        self.siblings.clear();
        self.siblings.resize(instances.len(), NONE);
        let values = screen.runtime.values();
        for (i, item) in instances.iter().enumerate().rev() {
            if let Some(parent) = item.parent {
                self.siblings[i] = std::mem::replace(&mut self.children[parent as usize], i as u32);
            }
            self.has_alternatives |= item.kind == loom_compiler::NodeKind::Fits as u8;
            let formatted;
            let name = match screen.prop(i, PropKey::Id).map(|p| p.value) {
                Some(Value::String(id)) => values.string(id).unwrap_or_default(),
                None => "",
                Some(value) => {
                    formatted = super::values::export(values, value)
                        .map(|v| v.text())
                        .unwrap_or_default();
                    &formatted
                }
            };
            let key = canonical(name);
            if let Some(first) = self.names.get_mut(key.as_ref()) {
                self.next_named[i] = std::mem::replace(first, i as u32);
            } else {
                self.names.insert(key.into_owned(), i as u32);
            }
        }
        self.revision = Some(revision);
    }
    fn matches<'a>(&'a self, screen: &'a Screen<'_>, id: &str) -> impl Iterator<Item = usize> + 'a {
        let first = self.names.get(canonical(id).as_ref()).copied();
        std::iter::successors(first, |&i| {
            let next = self.next_named[i as usize];
            (next != NONE).then_some(next)
        })
        .map(|i| i as usize)
        .filter(|&i| !self.has_alternatives || screen.viewport.active(i))
    }
    pub(super) fn named(&self, screen: &Screen<'_>, id: &str) -> Option<usize> {
        let mut matches = self.matches(screen, id);
        let first = matches.next()?;
        if self.next_named[first] == NONE || screen.viewport.has_size(first) {
            return Some(first);
        }
        Some(
            matches
                .find(|&i| screen.viewport.has_size(i))
                .unwrap_or(first),
        )
    }
    pub(super) fn duplicates(&self, screen: &Screen<'_>, id: &str) -> String {
        let count = self.matches(screen, id).count();
        if count > 1 {
            format!(
                "; {count} elements have id {id} and the first one with a size is used, so give each one its own id"
            )
        } else {
            String::new()
        }
    }
    pub(super) fn visit(&self, screen: &Screen<'_>, root: usize, mut f: impl FnMut(usize)) {
        let mut next = self.children[root];
        while next != NONE {
            let mut i = next as usize;
            f(i);
            if self.children[i] != NONE {
                next = self.children[i];
                continue;
            }
            while self.siblings[i] == NONE {
                let Some(parent) = screen.parent(i) else {
                    return;
                };
                if parent == root {
                    return;
                }
                i = parent;
            }
            next = self.siblings[i];
        }
    }
}
