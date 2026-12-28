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
const SECONDARY: &[&str] = &[
    "recipes",
    "screen-recipes",
    "agents",
    "shaders",
    "specialised",
    "physics",
    "scene3d",
    "glyphs3d",
    "emitters3d",
    "game",
    "audio",
];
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
fn get<'a>(v: &'a Value, key: &str) -> &'a str {
    v.string(key).unwrap_or("")
}
fn functions(v: &Value) -> &[Value] {
    v.field("functions").as_list().unwrap_or_default()
}
pub fn with<T>(f: impl FnOnce(&Catalog) -> T) -> T {
    SHARED.with(f)
}

impl Catalog {
    fn new() -> Self {
        let mut entries = items(include_str!("../../resources/entries.jsonl"));
        for entry in &mut entries {
            if !matches!(get(entry, "kind"), "view" | "modifier") {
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
        self.reference.get_or_init(||{
        let mut out=String::from(include_str!("../../resources/library-intro.md"));
        for lib in &self.libraries{
            out.push_str(&format!("## {}\n\n{}\n\n| Function | Kind | Access | What it does |\n|---|---|---|---|\n",get(lib,"name"),get(lib,"summary")));
            for f in functions(lib){
                out.push_str(&format!("| `{}` | {} | {}{} | {} |\n",get(f,"signature"),get(f,"kind"),get(f,"access"),if *f.field("sensitive")==Value::Bool(true){", sensitive"}else{""},get(f,"summary")));
            }
            out.push('\n');
        }
        out
    })
    }
    pub fn index(&self) -> &Index {
        self.index.get_or_init(|| Index::new(self.sections()))
    }
    fn sections(&self) -> Vec<Section> {
        let mut out = Vec::new();
        for e in &self.entries {
            let kind = get(e, "kind");
            let name = get(e, "name");
            out.push(Section {
                id: format!("{kind}/{name}"),
                title: format!("{}{name} {kind}", if kind == "modifier" { "." } else { "" }),
                kind: kind.into(),
                names: name.into(),
                keywords: get(e, "category").into(),
                text: entry_text(e),
                prior: 1.,
            });
        }
        for topic in super::topics() {
            let Some(text) = super::page(topic) else {
                continue;
            };
            let prior = if SECONDARY.contains(&topic) { 0.85 } else { 1. };
            out.extend(
                index_sources::markdown(text, topic, topic, "language", 4000, prior)
                    .into_iter()
                    .filter(|s| {
                        s.names.is_empty()
                            || s.id.contains('#')
                            || !s
                                .names
                                .split_whitespace()
                                .all(|w| DESCRIPTIONS.contains_key(w))
                    }),
            );
        }
        for lib in &self.libraries {
            let name = get(lib, "name");
            let summary = get(lib, "summary");
            let mut overview =
                format!("# {name} library\n\n{summary}\n\nUse with `import {name}`.\n");
            for f in functions(lib) {
                overview.push_str(&format!(
                    "\n- `{}` — {}",
                    get(f, "signature"),
                    get(f, "summary")
                ))
            }
            out.push(Section {
                id: format!("library/{name}"),
                title: format!("{name} library"),
                kind: "library".into(),
                names: name.into(),
                keywords: summary.into(),
                text: index_sources::clipped(&overview, 4000),
                prior: 0.9,
            });
            let qualify = |s: &str| {
                if s.starts_with(&format!("{name}.")) {
                    s.to_owned()
                } else {
                    format!("{name}.{s}")
                }
            };
            for f in functions(lib) {
                let fname = get(f, "name");
                let qualified = qualify(fname);
                let summary = get(f, "summary");
                let mut text = format!(
                    "`{}`\n\n{summary}\n\nKind: {}. Access: {}. Library: {name} (`import {name}`).",
                    qualify(get(f, "signature")),
                    get(f, "kind"),
                    get(f, "access")
                );
                if let Some(v) = f.string("permission") {
                    text.push_str(&format!("\nPermission: {v}."))
                }
                out.push(Section {
                    id: format!("library/{qualified}"),
                    title: qualified.clone(),
                    kind: "library".into(),
                    names: if fname == qualified {
                        qualified
                    } else {
                        format!("{qualified} {fname}")
                    },
                    keywords: format!("{name} {}", summary.split(". ").next().unwrap_or("")),
                    text,
                    prior: 1.,
                });
            }
        }
        out.extend_from_slice(&self.host);
        out
    }
}

fn entry_text(e: &Value) -> String {
    let summary = get(e, "summary");
    let mut out = format!("`{}`\n\n{summary}", get(e, "signature"));
    let params = e.field("parameters").as_list().unwrap_or_default();
    if !params.is_empty() {
        out.push('\n')
    }
    for p in params {
        out.push_str("\n- ");
        out.push_str(get(p, "name"));
        for (key, join) in [("type", ": "), ("default", " = "), ("summary", " — ")] {
            if let Some(s) = p.string(key) {
                out.push_str(join);
                out.push_str(s)
            }
        }
    }
    if let Some(s) = e.string("example") {
        out.push_str(&format!("\n\nExample: `{s}`"))
    }
    if let Some(s) = e.string("permission") {
        out.push_str(&format!("\n\nPermission: {s}"))
    }
    let detail = get(e, "detail");
    if !detail.is_empty() && detail != summary {
        out.push_str("\n\n");
        out.push_str(detail)
    }
    index_sources::clipped(&out, 4000)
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
    let lower = term.to_lowercase();
    let word = !lower.is_empty() && lower.chars().all(char::is_alphanumeric);
    let variant = lower
        .strip_suffix('s')
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{lower}s"));
    let mentions = |s: &str| {
        word && s
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| !w.is_empty() && (w == lower || w == variant))
    };
    let code = [
        format!("`{term}("),
        format!("`{term}`"),
        format!("`{term} "),
        format!("`.{term}("),
        format!("`.{term}`"),
    ];
    let has_code = |s: &str| code.iter().any(|x| s.contains(x));
    let mut hits = Vec::new();
    for topic in super::topics() {
        let Some(text) = super::page(topic) else {
            continue;
        };
        let penalty = if SECONDARY.contains(&topic) { 40 } else { 0 };
        for section in sections::sections(text) {
            let place = || format!("{topic} topic, {}\n\n", section.heading);
            if section.heading.replace('`', "").to_lowercase() == lower || mentions(section.heading)
            {
                hits.push((
                    100 - penalty,
                    place() + &sections::clip(&section.text(), 1500),
                ));
                continue;
            }
            let mut fence = false;
            let mut header = None;
            let mut best = (0, String::new());
            for line in section.body {
                if line.starts_with("```") {
                    fence = !fence
                }
                if fence {
                    continue;
                }
                if !line.starts_with('|') {
                    header = None
                } else if header.is_none() {
                    header = Some(line);
                    continue;
                }
                let lead = line.trim().trim_start_matches(['-', ' ']);
                let score = if header.is_some() {
                    if !line.starts_with("| ") {
                        continue;
                    }
                    let first = line[1..].split('|').next().unwrap_or_default().trim_start();
                    if code.iter().any(|s| first.starts_with(s)) {
                        85
                    } else if has_code(first) {
                        72
                    } else if mentions(first) {
                        70
                    } else {
                        0
                    }
                } else if let Some((bold, _)) =
                    lead.strip_prefix("**").and_then(|s| s.split_once("**"))
                {
                    if has_code(bold) {
                        90
                    } else if mentions(bold) {
                        85
                    } else if has_code(lead) {
                        78
                    } else {
                        0
                    }
                } else if code.iter().take(3).any(|s| lead.starts_with(s)) {
                    75
                } else if penalty == 0 && has_code(lead) {
                    50
                } else {
                    0
                };
                let score = score - penalty;
                if score >= 50 && score > best.0 {
                    best = (
                        score,
                        match header {
                            Some(h) => format!("{h}\n|---|---|\n{line}"),
                            None => line.trim().to_owned(),
                        },
                    )
                }
            }
            if best.0 > 0 {
                hits.push((best.0, place() + &best.1))
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    (!hits.is_empty()).then(|| {
        sections::clip(
            &hits
                .into_iter()
                .take(4)
                .map(|(_, s)| s)
                .collect::<Vec<_>>()
                .join("\n\n"),
            4000,
        )
    })
}
