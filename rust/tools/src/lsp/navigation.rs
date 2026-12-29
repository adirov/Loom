use super::{
    names::{Declaration, Kind, Qualification, Reference},
    server::{Open, range},
    text::Text,
};
use crate::{Value, files, protocol::object};
use loom_runtime::letters::letter_has_one_spelling;
use loom_strings::{canonical, equal};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, btree_map},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

pub fn file(uri: &str) -> Option<PathBuf> {
    let tail = after_prefix(uri, "file:")?;
    let path = match tail.strip_prefix("//") {
        Some(local) => after_prefix(local, "localhost").unwrap_or(local),
        None => tail,
    };
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return None;
    }
    let mut bytes = path.bytes();
    let mut out = Vec::new();
    while let Some(c) = bytes.next() {
        out.push(if c == b'%' {
            let a = (bytes.next()? as char).to_digit(16)?;
            let b = (bytes.next()? as char).to_digit(16)?;
            (16 * a + b) as u8
        } else {
            c
        });
    }
    let path = String::from_utf8(out).ok()?;
    let path = if cfg!(windows) && path.as_bytes().get(2) == Some(&b':') {
        &path[1..]
    } else {
        &path
    };
    Some(resolved(Path::new(path)))
}

fn after_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.as_bytes().get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix.as_bytes()) {
        text.get(prefix.len()..)
    } else {
        None
    }
}

fn resolved(path: &Path) -> PathBuf {
    let of_folder = |folder: &Path| {
        let rest = path.strip_prefix(folder).ok()?;
        Some(folder.canonicalize().ok()?.join(rest))
    };
    path.canonicalize()
        .ok()
        .or_else(|| path.ancestors().skip(1).find_map(of_folder))
        .unwrap_or_else(|| path.to_owned())
}

pub fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    let raw = path.to_string_lossy();
    #[cfg(not(unix))]
    let raw = raw.replace('\\', "/");
    let path = raw.strip_prefix("//?/").unwrap_or(&raw);
    let path = files::shown_path(path);
    if !path.starts_with('/') {
        out.push('/')
    }
    for c in path.bytes() {
        if c.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&c) {
            out.push(char::from(c))
        } else {
            out.push_str(&format!("%{c:02X}"))
        }
    }
    out
}

pub fn paths(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![root.to_owned()];
    let mut visited = 0;
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if visited >= 50000 || out.len() >= 4000 {
                out.sort();
                return out;
            }
            visited += 1;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || matches!(&*name, "submodules" | "third-party" | "node_modules")
            {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                pending.push(entry.path())
            } else if name.ends_with(".loom") {
                out.push(entry.path())
            }
        }
    }
    out.sort();
    out
}

pub(super) fn outline(doc: &Open) -> Value {
    fn symbol(text: &Text, d: &Declaration, children: Vec<Value>) -> Value {
        let name = if d.kind == Kind::Handler {
            format!("on {}", d.name)
        } else {
            d.name.clone()
        };
        let mut v = object([
            ("name", Value::string(&name)),
            ("kind", Value::Int(d.kind.symbol())),
            ("range", range(text, d.extent.start, d.extent.end)),
            ("selectionRange", range(text, d.range.start, d.range.end)),
        ]);
        if !children.is_empty()
            && let Value::Record(r) = &mut v
        {
            r.set("children", Value::list(children))
        }
        v
    }
    let mut groups: Vec<(&Declaration, Vec<Value>)> = Vec::new();
    for d in &doc.names().declarations {
        if d.depth == 0 {
            groups.push((d, vec![]))
        } else if matches!(
            d.kind,
            Kind::Component | Kind::Function | Kind::State | Kind::Constant
        ) && let Some((parent, children)) = groups.last_mut()
            && parent.extent.contains(&d.range.start)
        {
            children.push(symbol(&doc.text, d, vec![]))
        }
    }
    Value::list(
        groups
            .into_iter()
            .map(|(d, c)| symbol(&doc.text, d, c))
            .collect(),
    )
}

pub(super) struct ByPath<'a> {
    rest: RefCell<btree_map::Iter<'a, String, Rc<Open>>>,
    known: RefCell<HashMap<PathBuf, (&'a String, &'a Rc<Open>)>>,
}

impl<'a> ByPath<'a> {
    pub fn new(docs: &'a BTreeMap<String, Rc<Open>>) -> Self {
        Self {
            rest: RefCell::new(docs.iter()),
            known: RefCell::default(),
        }
    }
    pub(super) fn profile_module(&self, path: &Path) -> Result<String, String> {
        if let Some((_, doc)) = self.find(path) {
            return Ok(doc.text.as_str().into());
        }
        let resolved = path
            .canonicalize()
            .map_err(|e| files::read_error(path, e))?;
        if resolved != path {
            return Err("profile module path has changed".into());
        }
        crate::profile::module_source(path)
    }

    pub fn find(&self, path: &Path) -> Option<(&'a String, &'a Rc<Open>)> {
        let mut known = self.known.borrow_mut();
        if let Some(doc) = known.get(path) {
            return Some(*doc);
        }
        self.rest.borrow_mut().find_map(|doc| {
            let resolved = file(doc.0)?;
            let is_wanted = resolved == path;
            known.entry(resolved).or_insert(doc);
            is_wanted.then_some(doc)
        })
    }
}

#[derive(Clone)]
struct Document {
    uri: String,
    path: Option<PathBuf>,
    open: Rc<Open>,
}

pub(super) struct Navigation<'a> {
    docs: &'a BTreeMap<String, Rc<Open>>,
    by_path: ByPath<'a>,
    module_paths: &'a BTreeMap<String, PathBuf>,
    cached: RefCell<HashMap<PathBuf, Document>>,
    pub prelude: Option<(String, Rc<Open>)>,
}

impl<'a> Navigation<'a> {
    pub fn new(
        docs: &'a BTreeMap<String, Rc<Open>>,
        prelude: Option<(String, Rc<Open>)>,
        module_paths: &'a BTreeMap<String, PathBuf>,
    ) -> Self {
        Self {
            docs,
            by_path: ByPath::new(docs),
            module_paths,
            cached: RefCell::new(HashMap::new()),
            prelude,
        }
    }
    fn opened(&self, uri: &str) -> Option<Document> {
        Some(Document {
            uri: uri.into(),
            path: file(uri),
            open: self.docs.get(uri)?.clone(),
        })
    }
    fn module(&self, path: &str, importer: Option<&Path>) -> Option<Document> {
        if let Some(target) = self.module_paths.get(path) {
            return self.document(target.clone(), || self.by_path.profile_module(target).ok());
        }
        let from = importer?;
        let root = files::module_root(from);
        let target = from.parent()?.join(path).canonicalize().ok()?;
        if !target.starts_with(root) || target == root {
            return None;
        }
        self.document(target, || {
            files::module(root, path, from.to_str())
                .ok()
                .map(|m| m.text)
        })
    }
    fn document(&self, target: PathBuf, read: impl FnOnce() -> Option<String>) -> Option<Document> {
        if let Some(doc) = self.cached.borrow().get(&target) {
            return Some(doc.clone());
        }
        let source = read()?;
        let doc = self
            .by_path
            .find(&target)
            .map(|(uri, open)| Document {
                uri: uri.clone(),
                path: Some(target.clone()),
                open: open.clone(),
            })
            .unwrap_or_else(|| Document {
                uri: uri(&target),
                path: Some(target.clone()),
                open: Rc::new(Open::new(source, None)),
            });
        self.cached.borrow_mut().insert(target, doc.clone());
        Some(doc)
    }
    fn place(&self, doc: &Document, r: &Reference) -> Option<(Document, Declaration)> {
        let names = doc.open.names();
        if r.qualification == Qualification::Event {
            return names.resolve(r).map(|d| (doc.clone(), d.clone()));
        }
        if let Some(owner) = r.owner.as_deref() {
            let path = &names
                .imports
                .iter()
                .find(|i| i.alias.as_deref().is_some_and(|a| equal(a, owner)))?
                .path;
            return self
                .module(path, doc.path.as_deref())
                .and_then(|m| Self::exported(m, r));
        }
        let local = names.resolve(r).and_then(|d| {
            if d.range == r.range || names.imports.is_empty() {
                return Some(d);
            }
            let ordinary = if d.kind == Kind::Import {
                names.exported(&r.name)
            } else {
                Some(d)
            };
            if r.qualification == Qualification::Bare {
                return ordinary;
            }
            let alias = names.named(&r.name).find(|d| d.kind == Kind::Import);
            let Some(alias) = alias else { return ordinary };
            if r.qualification != Qualification::Call
                && let Some(value) = ordinary
                && matches!(
                    value.kind,
                    Kind::State | Kind::Constant | Kind::Parameter | Kind::Local
                )
                && !(r.qualification == Qualification::ViewOrType && self.is_view_or_type(doc, r))
            {
                return Some(value);
            }
            Some(alias)
        });
        if let Some(d) = local {
            return Some((doc.clone(), d.clone()));
        }
        for i in names.imports.iter().filter(|i| i.alias.is_none()) {
            if let Some(p) = self
                .module(&i.path, doc.path.as_deref())
                .and_then(|m| Self::exported(m, r))
            {
                return Some(p);
            }
        }
        let (u, open) = self.prelude.as_ref()?;
        Self::exported(
            Document {
                uri: u.clone(),
                path: None,
                open: open.clone(),
            },
            r,
        )
    }
    fn is_view_or_type(&self, doc: &Document, alias: &Reference) -> bool {
        let refs = &doc.open.names().references;
        let next = refs.partition_point(|r| r.range.start < alias.range.end);
        refs.get(next)
            .filter(|r| {
                r.owner
                    .as_deref()
                    .is_some_and(|owner| equal(owner, &alias.name))
            })
            .and_then(|member| self.place(doc, member))
            .is_some_and(|(_, d)| matches!(d.kind, Kind::Component | Kind::Type | Kind::Enum))
    }
    fn exported(doc: Document, r: &Reference) -> Option<(Document, Declaration)> {
        let d = doc.open.names().exported_for(r)?.clone();
        Some((doc, d))
    }
    fn location(doc: &Document, r: &std::ops::Range<usize>) -> Value {
        object([
            ("uri", Value::string(&doc.uri)),
            ("range", range(&doc.open.text, r.start, r.end)),
        ])
    }
    pub fn definition(&self, u: &str, offset: usize) -> Option<Value> {
        let doc = self.opened(u)?;
        let names = doc.open.names();
        if let Some(i) = names
            .imports
            .iter()
            .find(|i| i.range.start <= offset && offset <= i.range.end)
        {
            return self
                .module(&i.path, doc.path.as_deref())
                .map(|m| Self::location(&m, &(0..0)));
        }
        let (target, d) = self.place(&doc, names.at(offset)?)?;
        if d.kind == Kind::Import
            && let Some(i) = target
                .open
                .names()
                .imports
                .iter()
                .find(|i| i.alias.as_ref() == Some(&d.name))
            && let Some(m) = self.module(&i.path, target.path.as_deref())
        {
            return Some(Self::location(&m, &(0..0)));
        }
        Some(Self::location(&target, &d.range))
    }
    pub fn references(&self, u: &str, offset: usize, include: bool) -> Option<Value> {
        let doc = self.opened(u)?;
        let (target, d) = self.place(&doc, doc.open.names().at(offset)?)?;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |other: &Document| {
            if !seen.insert(other.uri.clone()) {
                return;
            }
            for r in other
                .open
                .names()
                .references
                .iter()
                .filter(|r| equal(&r.name, &d.name))
                .take(5000)
            {
                if out.len() == 5000 {
                    break;
                }
                if !include && other.uri == target.uri && r.range == d.range {
                    continue;
                }
                if self
                    .place(other, r)
                    .is_some_and(|(p, found)| p.uri == target.uri && found == d)
                {
                    out.push(Self::location(other, &r.range))
                }
            }
        };
        add(&target);
        if d.depth == 0 && !matches!(d.kind, Kind::Import | Kind::Handler) {
            let name = canonical(&d.name);
            let ascii = name.is_ascii();
            let literal = name
                .split(|c| !letter_has_one_spelling(c))
                .max_by_key(|s| s.len())
                .unwrap_or_default();
            let mentions = |source: &str| {
                source.contains(literal)
                    && (literal.len() == name.len()
                        || source.contains(name.as_ref())
                        || (!ascii || source.contains('\u{212a}'))
                            && canonical(source).contains(name.as_ref()))
            };
            for (u, open) in self.docs {
                if mentions(open.text.as_str()) {
                    add(&self.opened(u).unwrap())
                }
            }
            if let Some(file) = doc.path.as_deref() {
                let root = files::module_root(file);
                for path in paths(root) {
                    let Ok(relative) = path.strip_prefix(root) else {
                        continue;
                    };
                    let Ok(s) = files::module(root, &relative.to_string_lossy(), None) else {
                        continue;
                    };
                    if !mentions(&s.text) || self.by_path.find(Path::new(&s.id)).is_some() {
                        continue;
                    }
                    let other = Document {
                        uri: uri(Path::new(&s.id)),
                        path: Some(s.id.into()),
                        open: Rc::new(Open::new(s.text, None)),
                    };
                    add(&other)
                }
            }
        }
        Some(Value::list(out))
    }
}

#[cfg(unix)]
#[test]
fn one_answer_resolves_each_path_once() {
    let folder = std::env::temp_dir().join(format!("loom-tools-by-path-{}", std::process::id()));
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let link = folder.join("page.loom");
    let turn = |target| {
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(folder.join(target), &link).unwrap()
    };
    fs::write(folder.join("one.loom"), "").unwrap();
    fs::write(folder.join("two.loom"), "").unwrap();
    let docs = BTreeMap::from([(uri(&link), Rc::new(Open::new(String::new(), None)))]);
    let finds = |answer: &ByPath, name| answer.find(&folder.join(name)).is_some();
    turn("one.loom");
    let answer = ByPath::new(&docs);
    assert!(finds(&answer, "one.loom"));
    turn("two.loom");
    assert!(finds(&answer, "one.loom") && !finds(&answer, "two.loom"));
    let next = ByPath::new(&docs);
    assert!(finds(&next, "two.loom") && !finds(&next, "one.loom"));
    fs::remove_dir_all(folder).unwrap()
}
