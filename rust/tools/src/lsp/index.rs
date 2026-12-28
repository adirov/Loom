use super::{
    entries::{Entry, Function, Kind, Library, prelude},
    server::Host,
};
use crate::docs::catalog;
use loom_compiler::Trust;
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

pub const LIMIT: usize = 300;

#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub insert: String,
    pub detail: String,
    pub kind: &'static str,
    pub doc: Rc<Entry>,
    pub is_plain: bool,
    pub retriggers: bool,
}

impl Item {
    pub fn new(entry: impl Into<Rc<Entry>>, kind: &'static str, insert: impl Into<String>) -> Self {
        let doc = entry.into();
        Self {
            label: doc.name.clone(),
            insert: insert.into(),
            detail: doc.summary.clone(),
            kind,
            doc,
            is_plain: false,
            retriggers: false,
        }
    }

    pub fn detailed(self, detail: &str) -> Self {
        Self {
            detail: detail.into(),
            ..self
        }
    }

    pub fn documentation(&self) -> String {
        if !self.is_plain {
            return self.doc.markdown();
        }
        let mut out = format!("```loom\n{}\n```", self.doc.signature);
        if !self.doc.summary.is_empty() {
            out.push_str("\n\n");
            out.push_str(&self.doc.summary)
        }
        out
    }
}

pub struct Search {
    pub name: String,
    lower: String,
    initials: String,
}

impl Search {
    pub fn new(name: &str) -> Self {
        let mut initials = String::new();
        let (mut after_lower, mut at_start) = (false, true);
        for c in name.chars() {
            if matches!(c, '_' | '.' | '-') {
                (after_lower, at_start) = (false, true);
                continue;
            }
            if at_start || c.is_uppercase() && after_lower {
                initials.extend(c.to_lowercase())
            }
            after_lower = c.is_lowercase();
            at_start = false
        }
        Self {
            name: name.into(),
            lower: name.to_lowercase(),
            initials,
        }
    }
}

pub struct Indexed {
    pub item: Item,
    pub search: Search,
}

impl From<Item> for Indexed {
    fn from(item: Item) -> Self {
        let search = Search::new(&item.label);
        Self { item, search }
    }
}

pub type Pool = Vec<Rc<Indexed>>;

pub fn pool(items: impl IntoIterator<Item = Item>) -> Pool {
    items.into_iter().map(|i| Rc::new(i.into())).collect()
}

pub fn rank(pool: &[Rc<Indexed>], partial: &str) -> Vec<Item> {
    let found = ranked(pool, partial, LIMIT, |i| &i.search);
    found.into_iter().map(|i| i.item.clone()).collect()
}

pub fn ranked<'a, T>(
    pool: &'a [T],
    partial: &str,
    limit: usize,
    search: impl Fn(&T) -> &Search,
) -> Vec<&'a T> {
    if partial.is_empty() {
        return pool.iter().take(limit).collect();
    }
    let lower = partial.to_lowercase();
    let has_initials = lower.chars().nth(1).is_some();
    let mut buckets: [Vec<&T>; 5] = Default::default();
    for candidate in pool {
        let search = search(candidate);
        let bucket = if search.lower == lower {
            0
        } else if search.name.starts_with(partial) {
            1
        } else if search.lower.starts_with(&lower) {
            2
        } else if has_initials && search.initials.starts_with(&lower) {
            3
        } else if search.lower.contains(&lower) {
            4
        } else {
            continue;
        };
        if buckets[bucket].len() < limit {
            buckets[bucket].push(candidate)
        }
    }
    buckets.into_iter().flatten().take(limit).collect()
}

pub struct IndexedFunction {
    pub function: Function,
    pub group: Option<String>,
    pub short: Search,
    pub leaf: Search,
    library: Rc<Library>,
}

impl IndexedFunction {
    pub fn entry(&self) -> Entry {
        self.function.entry(&self.library)
    }

    pub fn item(&self, name: &str) -> Item {
        let doc = self.entry();
        let insert = doc.insert.as_deref().unwrap_or_default();
        let insert = format!("{name}{}", &insert[self.function.name.len()..]);
        Item {
            label: name.into(),
            ..Item::new(doc, self.function.kind.name(), insert)
        }
    }
}

pub struct Group {
    pub functions: Vec<Rc<IndexedFunction>>,
    pub access: Trust,
    pub entry: Rc<Entry>,
    pub item: Rc<Indexed>,
}

pub struct IndexedLibrary {
    pub name: String,
    pub access: Trust,
    pub entry: Rc<Entry>,
    pub import: Rc<Indexed>,
    pub bare: Rc<Indexed>,
    pub functions: Vec<Rc<IndexedFunction>>,
    pub groups: BTreeMap<String, Group>,
}

impl IndexedLibrary {
    pub fn offers(&self, trust: Trust, kinds: impl Fn(Kind) -> bool) -> bool {
        let mut functions = self.functions.iter().map(|f| &f.function);
        functions.any(|f| kinds(f.kind) && f.access <= trust)
    }
}

enum Doc {
    Entry(Rc<Entry>),
    Function(Rc<IndexedFunction>),
}

pub struct Index {
    pub views: Pool,
    pub views_3d: Pool,
    pub modifiers: Pool,
    pub modifiers_3d: Pool,
    pub span_modifiers: Pool,
    pub functions: Pool,
    pub methods: Pool,
    pub timers: Pool,
    pub action_keywords: Pool,
    pub keywords: Pool,
    pub types: Pool,
    pub components: Pool,
    pub libraries: BTreeMap<String, IndexedLibrary>,
    pub modifier_docs: HashMap<String, Rc<Entry>>,
    docs: HashMap<String, Doc>,
}

const VIEWS_3D: &[&str] = &[
    "Mesh",
    "Light",
    "Voxels",
    "Terrain",
    "Model",
    "GlyphGrass",
    "NavGrid",
    "Particles3D",
    "Emitter3D",
    "Sprites3D",
    "Group",
    "Panel3D",
];
const MODIFIERS_3D: &[&str] = &[
    "position",
    "rotation",
    "scale",
    "size",
    "color",
    "material",
    "castShadow",
    "receiveShadow",
    "visible",
    "move",
    "spin",
    "tag",
    "body3d",
    "joint3d",
    "play",
    "stop",
    "speed",
    "time",
    "attach",
    "events",
    "mix",
    "animation",
    "id",
    "ascii",
    "footIK",
    "lookAt",
    "springBones",
    "locomotion",
    "part",
    "hoverable",
    "sway",
    "meshes",
    "materialColors",
];
const SPAN_MODIFIERS: &[&str] = &[
    "bold",
    "italic",
    "fontWeight",
    "weight",
    "font",
    "fontSize",
    "monospaced",
    "rounded",
    "code",
    "color",
    "background",
    "strikethrough",
    "underline",
    "spoiler",
    "emoji",
    "image",
    "link",
];
const OWN_SPAN_MODIFIERS: &[(&str, &str, &str)] = &[
    ("italic", ".italic()", "Applies italic styling to a Span."),
    (
        "rounded",
        ".rounded()",
        "Uses SF Rounded font design inside a Span.",
    ),
    (
        "code",
        ".code()",
        "Styles a Span as inline monospaced code on a rounded fill.",
    ),
    (
        "spoiler",
        ".spoiler()",
        "Hides a Span under interactive animated spoiler dust.",
    ),
    (
        "emoji",
        ".emoji(fileId: string)",
        "Replaces a Span with an inline custom emoji or animated sticker.",
    ),
    (
        "link",
        ".link(target: string)",
        "Makes a Span a clickable link routed to onLink.",
    ),
];
const METHODS: &[&str] = &[
    "map",
    "filter",
    "sort",
    "sortBy",
    "groupBy",
    "reduce",
    "any",
    "all",
    "count",
    "first",
    "find",
    "findIndex",
    "last",
    "minBy",
    "maxBy",
    "sum",
    "unique",
    "zip",
    "chunk",
    "slice",
    "reverse",
    "contains",
    "join",
    "split",
    "replace",
    "trim",
    "upper",
    "lower",
    "startsWith",
    "endsWith",
    "substring",
    "padStart",
    "padEnd",
    "isEmpty",
    "keys",
    "clamp",
    "removeAt",
    "indexOf",
];
const ACTION_KEYWORDS: &[&str] = &[
    "let",
    "var",
    "if",
    "else",
    "for",
    "in",
    "emit",
    "withAnimation",
    "await",
    "try",
    "catch",
    "return",
    "true",
    "false",
    "nil",
];
const KEYWORDS: &[&str] = &[
    "import",
    "state",
    "let",
    "var",
    "component",
    "func",
    "async",
    "exclusive",
    "on",
    "meta",
    "requires",
    "title",
    "type",
    "enum",
    "voxels",
    "pixels",
    "tilemap",
    "spritesheet",
    "shader",
    "if",
    "else",
    "for",
    "in",
    "key",
    "slot",
    "content",
    "true",
    "false",
    "nil",
];

fn named(pool: &Pool, names: &[&str]) -> Pool {
    let mut out = pool.clone();
    out.retain(|i| names.contains(&i.item.label.as_str()));
    out
}

fn first(pool: &Pool, names: &[&str]) -> Pool {
    let mut out = pool.clone();
    out.sort_by_key(|i| !names.contains(&i.item.label.as_str()));
    out
}

pub fn cancel() -> Entry {
    let detail = "Stops the timer referenced by handle if still pending or repeating. Safe to call on nil or already-finished handles.";
    Entry {
        access: Some(Trust::Untrusted),
        detail: detail.into(),
        example: Some("clock.cancel()".into()),
        insert: Some("cancel()".into()),
        ..Entry::new(
            "cancel",
            "action",
            "Timers",
            "handle.cancel()",
            "Cancels a scheduled after, every, debounce, or throttle timer handle.",
        )
    }
}

impl Index {
    pub fn new(host: &Host, libraries: impl IntoIterator<Item = Rc<Library>>) -> Self {
        let mut docs = HashMap::new();
        let mut modifier_docs = HashMap::new();
        let bundled = catalog::with(|c| c.entries.iter().map(Entry::bundled).collect::<Vec<_>>());
        let mut kinds: HashMap<&str, Vec<Rc<Entry>>> = HashMap::new();
        for entry in bundled {
            kinds.entry(entry.kind).or_default().push(Rc::new(entry))
        }
        let items = |docs: &mut HashMap<String, Doc>, entries: Vec<Rc<Entry>>, kind, wins| {
            let items = entries.into_iter().map(|entry| {
                if wins || !docs.contains_key(&entry.name) {
                    docs.insert(entry.name.clone(), Doc::Entry(entry.clone()));
                }
                let insert = entry.insert.clone().unwrap_or_else(|| entry.name.clone());
                Item::new(entry, kind, insert)
            });
            pool(items)
        };
        let mut take = |kind| kinds.remove(kind).unwrap_or_default();
        let views = items(&mut docs, take("view"), "view", true);
        let entries = take("modifier");
        for entry in &entries {
            modifier_docs.insert(entry.name.clone(), entry.clone());
        }
        let modifiers = items(&mut docs, entries, "modifier", false);
        let mut span_modifiers = named(&modifiers, SPAN_MODIFIERS);
        for &(name, signature, summary) in OWN_SPAN_MODIFIERS {
            let insert = format!("{name}()");
            let entry = Rc::new(Entry {
                example: Some(format!("Span(\"text\").{insert}")),
                insert: Some(insert.clone()),
                ..Entry::new(name, "modifier", "Modifiers · Span", signature, summary)
            });
            modifier_docs
                .entry(name.into())
                .or_insert_with(|| entry.clone());
            docs.entry(name.into())
                .or_insert_with(|| Doc::Entry(entry.clone()));
            span_modifiers.extend(pool([Item::new(entry, "modifier", insert)]))
        }
        span_modifiers.sort_by(|a, b| a.search.lower.cmp(&b.search.lower));
        let functions = items(&mut docs, take("stdlib"), "function", true);
        let timers = items(&mut docs, take("timer"), "timer", true);
        docs.insert("cancel".into(), Doc::Entry(cancel().into()));
        let types = items(&mut docs, take("type"), "type", false);
        let keywords = items(&mut docs, take("keyword"), "keyword", false);
        let source = host.prelude.as_deref().unwrap_or_default();
        let entries = prelude(source, &host.name, &host.prelude_docs);
        let entries = entries.into_iter().map(Rc::new).collect();
        let components = items(&mut docs, entries, "component", true);
        let libraries = libraries
            .into_iter()
            .map(|library| {
                (
                    library.name.clone(),
                    IndexedLibrary::new(&library, &mut docs),
                )
            })
            .collect();
        Self {
            views_3d: first(&views, VIEWS_3D),
            modifiers_3d: first(&modifiers, MODIFIERS_3D),
            methods: named(&functions, METHODS),
            action_keywords: named(&keywords, ACTION_KEYWORDS),
            keywords: named(&keywords, KEYWORDS),
            views,
            modifiers,
            span_modifiers,
            functions,
            timers,
            types,
            components,
            libraries,
            modifier_docs,
            docs,
        }
    }

    pub fn doc(&self, name: &str) -> Option<Rc<Entry>> {
        Some(match self.docs.get(name)? {
            Doc::Entry(entry) => entry.clone(),
            Doc::Function(function) => function.entry().into(),
        })
    }
}

impl IndexedLibrary {
    fn new(library: &Rc<Library>, docs: &mut HashMap<String, Doc>) -> Self {
        let name = &library.name;
        let entry = Rc::new(library.entry());
        docs.insert(name.clone(), Doc::Entry(entry.clone()));
        let prefix = format!("{name}.");
        let mut functions = Vec::new();
        let mut members: BTreeMap<String, Vec<Rc<IndexedFunction>>> = BTreeMap::new();
        for function in library.functions.iter().cloned() {
            let short = function
                .name
                .strip_prefix(&prefix)
                .unwrap_or(&function.name);
            let parts: Vec<_> = short.split('.').filter(|s| !s.is_empty()).collect();
            let group = (parts.len() > 1).then(|| parts[..parts.len() - 1].join("."));
            let found = Rc::new(IndexedFunction {
                short: Search::new(short),
                leaf: Search::new(parts.last().unwrap_or(&short)),
                group: group.clone(),
                library: library.clone(),
                function,
            });
            docs.insert(found.function.name.clone(), Doc::Function(found.clone()));
            if let Some(group) = group {
                members.entry(group).or_default().push(found.clone())
            }
            functions.push(found)
        }
        let groups = members.into_iter().map(|(group, functions)| {
            let full = format!("{name}.{group}");
            let found = Group::new(name, &group, functions);
            docs.insert(full, Doc::Entry(found.entry.clone()));
            (group, found)
        });
        let import = Item::new(entry.clone(), "library", name.clone());
        let bare = Item {
            retriggers: true,
            ..Item::new(entry.clone(), "library", prefix.clone())
        };
        Self {
            name: name.clone(),
            access: library.access(),
            entry,
            import: Rc::new(import.into()),
            bare: Rc::new(bare.into()),
            groups: groups.collect(),
            functions,
        }
    }
}

impl Group {
    fn new(library: &str, group: &str, functions: Vec<Rc<IndexedFunction>>) -> Self {
        let access = functions.iter().map(|f| f.function.access).min();
        let access = access.unwrap_or(Trust::Untrusted);
        let mut permissions: Vec<_> = functions
            .iter()
            .filter_map(|f| f.function.permission.clone())
            .collect();
        permissions.sort();
        permissions.dedup();
        let names: Vec<_> = functions.iter().map(|f| f.leaf.name.as_str()).collect();
        let count = names.len();
        let more = if count > 5 { ", …" } else { "" };
        let shown = names[..count.min(5)].join(", ");
        let summary = format!("{count} functions ({shown}{more})");
        let insert = format!("{group}.");
        let entry = Rc::new(Entry {
            access: Some(access),
            permission: (!permissions.is_empty()).then(|| permissions.join(", ")),
            detail: format!(
                "{library} group {group} with {count} functions: {}.",
                names.join(", ")
            ),
            example: functions.first().and_then(|f| f.entry().example),
            insert: Some(insert.clone()),
            ..Entry::new(
                group,
                "library",
                format!("{library} · {group}"),
                format!("{library}.{group}.*"),
                summary,
            )
        });
        let item = Item {
            retriggers: true,
            ..Item::new(entry.clone(), "library", insert)
        };
        Self {
            functions,
            access,
            entry,
            item: Rc::new(item.into()),
        }
    }
}
