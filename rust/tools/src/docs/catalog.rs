use super::command::document;
use super::{
    descriptions::DESCRIPTIONS,
    index_sources,
    search::{Index, Section},
    sections,
};
use crate::{
    Value,
    protocol::{Fields, encode},
};
use loom_compiler::libraries::Library;
use std::cell::OnceCell;

pub const SYMBOL_PAGES: &[&str] = &[
    "state",
    "language",
    "layout",
    "lists",
    "overlays",
    "input",
    "accessibility",
    "controls",
    "views",
    "text",
    "theme",
    "surface",
    "animation",
    "stdlib",
    "specialised",
    "screens",
    "physics",
    "scene3d",
    "glyphs3d",
    "emitters3d",
    "game",
    "audio",
    "shaders",
    "metrics",
    "effect-metrics",
    "hosting",
    "hosting-surfaces",
    "hosting-editor",
    "hosting-windows",
];
use loom_compiler::documentation::lookup;
pub struct Catalog {
    pub entries: Vec<Value>,
    pub libraries: Vec<Value>,
    pub manifests: Vec<Value>,
    host: Vec<Section>,
    index: OnceCell<Index>,
    reference: OnceCell<String>,
}
thread_local! {static SHARED:Catalog=Catalog::new();}

fn items(source: &str) -> Vec<Value> {
    source
        .lines()
        .map(|s| {
            crate::json::read(s.as_bytes(), 100000, 24, true).expect("invalid bundled catalog")
        })
        .collect()
}
use index_sources::get;
pub fn with<T>(f: impl FnOnce(&Catalog) -> T) -> T {
    SHARED.with(f)
}

fn view_or_modifier(entry: &Value) -> bool {
    matches!(get(entry, "kind"), "view" | "modifier")
}

impl Catalog {
    fn new() -> Self {
        let mut entries = items(include_str!("../../resources/entries.jsonl"));
        for entry in &mut entries {
            if !view_or_modifier(entry) {
                continue;
            }
            let detail = DESCRIPTIONS
                .get(get(entry, "name"))
                .map_or_else(|| get(entry, "summary"), String::as_str);
            let detail = Value::string(detail);
            if let Value::Record(record) = entry {
                record.set("detail", detail);
            }
        }
        let manifests = items(include_str!("../../resources/libraries.jsonl"));
        let documents = manifests.iter().map(|manifest| {
            let library = Library::from_json(&encode(manifest)).expect("invalid bundled library");
            document(&library, manifest)
        });
        Self {
            entries,
            libraries: documents.collect(),
            manifests,
            host: Vec::new(),
            index: OnceCell::new(),
            reference: OnceCell::new(),
        }
    }
    pub(super) fn extending(&self, libraries: &[Value], host: Vec<Section>) -> Self {
        let mut libs = self.libraries.clone();
        for lib in libraries {
            let name = get(lib, "name");
            match libs.binary_search_by_key(&name, |v| get(v, "name")) {
                Ok(index) => libs[index] = lib.clone(),
                Err(index) => libs.insert(index, lib.clone()),
            }
        }
        Self {
            entries: self.entries.clone(),
            libraries: libs,
            manifests: self.manifests.clone(),
            host,
            index: OnceCell::new(),
            reference: OnceCell::new(),
        }
    }
    pub fn reference(&self) -> &str {
        self.reference.get_or_init(|| index_sources::libraries_reference(&self.libraries))
    }
    pub fn index(&self) -> &Index {
        self.index.get_or_init(|| Index::new(self.sections()))
    }
    fn sections(&self) -> Vec<Section> {
        let mut out: Vec<_> = self.entries.iter().map(index_sources::catalog_entry).collect();
        let pages = super::topics()
            .into_iter()
            .filter_map(|topic| super::page(topic).map(|text| (topic, text)));
        let names = self
            .entries
            .iter()
            .filter(|entry| view_or_modifier(entry))
            .map(|entry| get(entry, "name"));
        out.extend(index_sources::language_pages(pages, names));
        for lib in &self.libraries {
            out.extend(index_sources::library(lib, "library"));
        }
        out.extend_from_slice(&self.host);
        out
    }
}

pub fn symbol(raw: &str) -> Option<String> {
    let name = raw.trim().trim_start_matches('.').split('(').next()?;
    let all: Vec<_> = super::topics()
        .into_iter()
        .filter(|t| SYMBOL_PAGES.contains(t))
        .flat_map(|t| {
            sections::sections(super::page(t).unwrap())
                .into_iter()
                .filter(|s| s.level == 3)
                .map(move |s| (t, s))
        })
        .collect();
    let mut exact: Vec<_> = all
        .iter()
        .filter(|(_, s)| sections::names(s.heading).any(|v| v == name))
        .collect();
    if exact.is_empty() {
        exact.extend(
            all.iter()
                .filter(|(_, s)| sections::names(s.heading).any(|v| v.eq_ignore_ascii_case(name))),
        );
    }
    if exact.is_empty()
        && let Some(p) = loom_compiler::PropKey::aliases()
            .iter()
            .find(|(a, _)| *a == name)
    {
        exact.extend(
            all.iter()
                .filter(|(_, s)| sections::names(s.heading).any(|v| v == p.1.name())),
        );
    }
    if exact.is_empty()
        && !with(|c| {
            c.entries.iter().any(|e| {
                matches!(get(e, "kind"), "function" | "keyword" | "timer") && get(e, "name") == name
            })
        })
        && let Some(hit) = definitions(name)
    {
        return Some(hit);
    }
    if exact.is_empty() {
        let forms = [
            format!("`{name}`"),
            format!("`{name}("),
            format!("`.{name}("),
        ];
        exact.extend(all.iter().filter(|(_, s)| {
            let head: String = s.body.join(" ").chars().take(400).collect();
            forms.iter().any(|word| head.contains(word))
        }));
    }
    if !exact.is_empty() {
        return Some(sections::clip(
            &exact
                .iter()
                .map(|(t, s)| format!("{t} topic\n\n{}", s.text()))
                .collect::<Vec<_>>()
                .join("\n\n"),
            4000,
        ));
    }
    with(|c| {
        let found: Vec<_> = c
            .entries
            .iter()
            .filter(|e| {
                matches!(get(e, "kind"), "function" | "keyword" | "timer") && get(e, "name") == name
            })
            .map(|e| {
                let mut text = format!("`{}`\n\n{}", get(e, "signature"), get(e, "summary"));
                if let Some(ex) = e.string("example") {
                    text.push_str(&format!("\n\nExample: `{ex}`"))
                }
                text
            })
            .collect();
        (!found.is_empty()).then(|| sections::clip(&found.join("\n\n"), 4000))
    })
}

fn definitions(term: &str) -> Option<String> {
    let search = super::topics().into_iter().filter_map(|id| super::page(id).map(|text| (id, text)));
    let hits = lookup::definitions(term, search, 4);
    (!hits.is_empty()).then(|| sections::clip(&hits.join("\n\n"), 4000))
}
