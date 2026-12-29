use crate::{
    Value,
    check::Environment,
    docs::catalog,
    formatter, json,
    lsp::{
        frames::Item,
        text::{Position, Text},
    },
    protocol::{Fields, object},
};

use std::collections::{BTreeMap, HashSet, VecDeque};

const LOST: &str = "The language server lost an edit, so its text may differ from yours. Close the document and open it again.";
const SIZE: &str = "The document is too large for the language server. Close it and open it again when it is smaller.";
const COUNT: &str = "Too many documents are open in the language server. Close some of them and open this one again.";

pub fn parse(item: &Item) -> Result<Value, (i64, String)> {
    match item {
        Item::Message(body) => match json::read(body, 200_000, 48, false) {
            Some(v @ Value::Record(_)) => Ok(v),
            Some(_) => Err((-32600, "A message is one JSON object".into())),
            None => Err((-32700, "The message is not valid JSON in UTF-8".into())),
        },
        Item::TooLarge(count) => Err((
            -32600,
            format!(
                "The message has {count} bytes, the limit is {}",
                super::frames::MESSAGE_LIMIT
            ),
        )),
        Item::Broken => Err((-32700, "Expected a Content-Length header".into())),
    }
}

fn string(s: &str) -> Value {
    Value::string(s)
}
fn array<I: IntoIterator<Item = Value>>(i: I) -> Value {
    Value::list(i.into_iter().collect())
}
fn outgoing(id: &Value, key: &str, body: Value) -> Value {
    object([("jsonrpc", string("2.0")), ("id", id.clone()), (key, body)])
}
fn error(id: &Value, code: i64, text: &str) -> Value {
    outgoing(
        id,
        "error",
        object([("code", Value::Int(code)), ("message", string(text))]),
    )
}
fn pos(p: Position) -> Value {
    object([
        ("line", Value::Int(p.line as i64)),
        ("character", Value::Int(p.character as i64)),
    ])
}
fn position(v: &Value) -> Option<Position> {
    Some(Position {
        line: usize::try_from(v.integer("line")?).ok()?,
        character: usize::try_from(v.integer("character")?).ok()?,
    })
}
pub(super) fn range(text: &Text, a: usize, b: usize) -> Value {
    object([
        ("start", pos(text.position(a))),
        ("end", pos(text.position(b))),
    ])
}
fn capabilities() -> Value {
    object([
        ("positionEncoding", string("utf-16")),
        (
            "textDocumentSync",
            object([
                ("openClose", Value::Bool(true)),
                ("change", Value::Int(2)),
                ("save", Value::Bool(true)),
            ]),
        ),
        (
            "completionProvider",
            object([
                (
                    "triggerCharacters",
                    array([".", "\"", "$", "("].map(string)),
                ),
                ("resolveProvider", Value::Bool(true)),
            ]),
        ),
        (
            "signatureHelpProvider",
            object([
                ("triggerCharacters", array(["(", ","].map(string))),
                ("retriggerCharacters", array([string(")")])),
            ]),
        ),
        ("hoverProvider", Value::Bool(true)),
        ("definitionProvider", Value::Bool(true)),
        ("referencesProvider", Value::Bool(true)),
        ("documentSymbolProvider", Value::Bool(true)),
        ("documentFormattingProvider", Value::Bool(true)),
    ])
}

use super::{
    completion::{self, Data},
    entries::Library,
    index::{Index, Search},
    names::Names,
    symbols::Symbols,
    units::Units,
};
use loom_compiler::libraries::Libraries;
use std::{cell::OnceCell, rc::Rc};
#[derive(Clone)]
pub(super) struct Open {
    pub(super) text: Text,
    version: Option<i64>,
    names: OnceCell<Rc<Names>>,
    symbols: OnceCell<Rc<(Units, Symbols)>>,
    pub(super) local: OnceCell<Option<Rc<Local>>>,
}

pub(super) struct Local {
    pub(super) libraries: Libraries,
    pub(super) manifest: Value,
}
impl Open {
    pub(super) fn new(source: String, version: Option<i64>) -> Self {
        Self {
            text: Text::new(source),
            version,
            names: OnceCell::new(),
            symbols: OnceCell::new(),
            local: OnceCell::new(),
        }
    }
    pub(super) fn names(&self) -> &Names {
        self.names
            .get_or_init(|| Rc::new(Names::new(self.text.as_str())))
    }
    fn symbols(&self) -> &(Units, Symbols) {
        self.symbols.get_or_init(|| {
            let units = Units::new(self.text.as_str());
            let symbols = Symbols::new(self.text.as_str(), &units);
            Rc::new((units, symbols))
        })
    }
}

pub struct Hints {
    pub libraries: Vec<String>,
    pub choices: BTreeMap<String, (Vec<String>, String)>,
}

impl Default for Hints {
    fn default() -> Self {
        Self {
            libraries: ["format", "text", "time", "motion", "p2d", "g3d", "audio"]
                .map(String::from)
                .to_vec(),
            choices: BTreeMap::new(),
        }
    }
}

impl From<&Value> for Hints {
    fn from(value: &Value) -> Self {
        if value.as_record().is_none() {
            return Self::default();
        }
        let words = |v: &Value| {
            v.as_list()
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let choices = value.field("stringChoices").as_record().map(|record| {
            record
                .iter()
                .map(|(call, v)| {
                    let detail = v.string("detail").unwrap_or_default().to_owned();
                    (call.to_string(), (words(v.field("values")), detail))
                })
                .collect()
        });
        Self {
            libraries: words(value.field("libraryOrder")),
            choices: choices.unwrap_or_default(),
        }
    }
}

pub struct Host {
    pub name: String,
    pub prelude: Option<String>,
    pub prelude_docs: String,
    pub prelude_path: Option<std::path::PathBuf>,
    pub module_paths: BTreeMap<String, std::path::PathBuf>,
    pub manifests: Vec<Value>,
    pub strings: std::collections::HashMap<String, String>,
    pub hints: Hints,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            name: "Loom".into(),
            prelude: None,
            prelude_docs: String::new(),
            prelude_path: None,
            module_paths: BTreeMap::new(),
            manifests: Vec::new(),
            strings: Default::default(),
            hints: Hints::default(),
        }
    }
}

#[derive(Default)]
pub struct Server {
    pub environment: Environment,
    host: Host,
    prelude_error: Option<loom_compiler::CompileError>,
    prelude_dirty: bool,
    initialized: bool,
    completion_base: i64,
    completions: Vec<super::index::Item>,
    indexes: Vec<(Option<Rc<Local>>, Rc<Index>)>,
    localized_keys: OnceCell<Vec<Search>>,
    shutdown: bool,
    pub exit: Option<u8>,
    docs: BTreeMap<String, Rc<Open>>,
    prelude: Option<(String, Rc<Open>)>,
    reports: BTreeMap<String, BTreeMap<String, (Option<u64>, Vec<Value>)>>,
    revisions: BTreeMap<String, u64>,
    revision: u64,
    outgoing: VecDeque<Value>,
    dirty: VecDeque<String>,
    closed: Vec<String>,
    suspended: HashSet<String>,
    refused: Vec<(String, &'static str)>,
}

impl Server {
    pub fn new(environment: Environment, mut host: Host) -> Self {
        host.module_paths
            .retain(|name, _| environment.modules.contains_key(name));
        let mut server = Self {
            environment,
            host,
            ..Self::default()
        };
        if let Some(path) = server.host.prelude_path.clone()
            && let Some(source) = server.host.prelude.take()
        {
            server.bind_prelude(source, &path);
        } else if server.host.prelude.is_some() {
            server.parse_prelude();
        }
        server
    }

    pub fn has_work(&self) -> bool {
        !self.outgoing.is_empty()
            || !self.dirty.is_empty()
            || !self.closed.is_empty()
            || !self.refused.is_empty()
            || self.prelude_dirty
    }

    fn fits(&self, units: usize) -> bool {
        units <= 4 << 20
            && self.docs.values().map(|d| d.text.units()).sum::<usize>() + units <= 32 << 20
    }
    fn discard(&mut self, uri: &str) {
        self.docs.remove(uri);
        self.prelude_dirty |= self.is_prelude(uri);
        self.revisions.remove(uri);
        self.dirty.retain(|s| s != uri);
        self.refused.retain(|(s, _)| s != uri);
    }
    fn suspend(&mut self, uri: &str, reason: &'static str) {
        self.discard(uri);
        self.suspended.insert(uri.into());
        self.refused.push((uri.into(), reason));
    }
    fn open(&mut self, uri: &str, text: &str, version: Option<i64>) {
        self.discard(uri);
        if self.docs.len() >= 256 {
            self.suspend(uri, COUNT);
            return;
        }
        if !self.fits(text.encode_utf16().count()) {
            self.suspend(uri, SIZE);
            return;
        }
        self.suspended.remove(uri);
        self.docs
            .insert(uri.into(), Rc::new(Open::new(text.into(), version)));
        self.changed(uri);
    }
    fn changed(&mut self, uri: &str) {
        self.revision += 1;
        self.revisions.insert(uri.into(), self.revision);
        self.dirty.retain(|s| s != uri);
        self.dirty.push_front(uri.into());
        if let Some(path) = super::navigation::file(uri) {
            if self.host.prelude_path.as_ref() == Some(&path) {
                self.prelude_dirty = true;
                return;
            }
            for (other, doc) in &self.docs {
                if other != uri && !self.dirty.contains(other) && !doc.names().imports.is_empty() {
                    self.dirty.push_back(other.clone())
                }
            }
        }
    }

    pub fn bind_prelude(&mut self, source: String, path: &std::path::Path) {
        self.host.prelude_path = Some(path.to_owned());
        self.host.prelude = Some(source.clone());
        self.prelude = Some((
            super::navigation::uri(path),
            Rc::new(Open::new(source, None)),
        ));
        self.parse_prelude();
    }

    fn parse_prelude(&mut self) {
        self.indexes.clear();
        self.completion_base += self.completions.len() as i64;
        self.completions.clear();
        self.prelude_error = None;
        self.environment.prelude = match self
            .host
            .prelude
            .as_deref()
            .map(loom_compiler::Prelude::parse)
        {
            Some(Ok(prelude)) => Some(prelude),
            Some(Err(error)) => {
                self.prelude_error = Some(error);
                if self.host.prelude_path.is_some() {
                    self.host.prelude = None;
                }
                None
            }
            None => None,
        };
    }

    fn is_prelude(&self, uri: &str) -> bool {
        self.host
            .prelude_path
            .as_ref()
            .is_some_and(|path| super::navigation::file(uri).as_ref() == Some(path))
    }

    fn refresh_prelude(&mut self) {
        if !std::mem::take(&mut self.prelude_dirty) {
            return;
        }
        let Some(path) = self.host.prelude_path.as_deref() else {
            return;
        };
        let open = super::navigation::ByPath::new(&self.docs).find(path);
        self.prelude = match open {
            Some((u, doc)) => Some((u.clone(), doc.clone())),
            None if path.canonicalize().ok().as_deref() == Some(path) => {
                crate::files::bytes(path, super::frames::MESSAGE_LIMIT, true)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .map(|text| (super::navigation::uri(path), Rc::new(Open::new(text, None))))
            }
            None => None,
        };
        let text = self.prelude.as_ref().map(|(_, doc)| doc.text.as_str());
        let had_error = self.prelude_error.is_some();
        if !had_error && text == self.host.prelude.as_deref() {
            return;
        }
        let closed = open.is_none().then(|| super::navigation::uri(path));
        self.host.prelude = text.map(str::to_owned);
        self.parse_prelude();
        self.dirty = self.docs.keys().cloned().collect();
        if (had_error || self.prelude_error.is_some())
            && let Some(uri) = closed
            && !self.closed.contains(&uri)
        {
            self.closed.push(uri)
        }
    }

    fn prelude_report(&self, uri: &str) -> Option<super::diagnostics::Found> {
        let (target, doc) = self.prelude.as_ref()?;
        if uri != target {
            return None;
        }
        let issues = self
            .prelude_error
            .as_ref()
            .map(|error| super::diagnostics::issue(&doc.text, error, true))
            .into_iter()
            .collect();
        Some(BTreeMap::from([(target.clone(), issues)]))
    }

    fn notify(&mut self, method: &str, params: &Value) {
        if method == "exit" {
            self.exit = Some(u8::from(!self.shutdown));
            return;
        }
        if !self.initialized {
            return;
        }
        if matches!(
            method,
            "textDocument/didSave" | "workspace/didChangeWatchedFiles"
        ) {
            self.prelude_dirty |= params
                .field("textDocument")
                .string("uri")
                .is_some_and(|uri| self.is_prelude(uri))
                || params
                    .field("changes")
                    .as_list()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|change| change.string("uri"))
                    .any(|uri| self.is_prelude(uri));
            for (uri, doc) in &mut self.docs {
                Rc::make_mut(doc).local.take();
                if !self.dirty.contains(uri) {
                    self.dirty.push_back(uri.clone())
                }
            }
            return;
        }
        let item = params.field("textDocument");
        let Some(uri) = item.string("uri") else {
            return;
        };
        let version = item.integer("version");
        match method {
            "textDocument/didOpen" if !uri.is_empty() => {
                if let Some(text) = item.string("text") {
                    self.open(uri, text, version)
                }
            }
            "textDocument/didClose"
                if self.docs.contains_key(uri) || self.suspended.contains(uri) =>
            {
                self.discard(uri);
                self.suspended.remove(uri);
                self.closed.push(uri.into());
                self.dirty = self.docs.keys().cloned().collect()
            }
            "textDocument/didChange" => {
                let mut changes = params.field("contentChanges").as_list().unwrap_or_default();
                if self.suspended.contains(uri)
                    && let Some(i) = changes
                        .iter()
                        .rposition(|v| !v.contains("range") && v.string("text").is_some())
                {
                    self.open(uri, changes[i].string("text").unwrap(), version);
                    changes = &changes[i + 1..]
                }
                let Some(mut doc) = self.docs.remove(uri) else {
                    return;
                };
                if self.prelude.as_ref().is_some_and(|(u, _)| u == uri) {
                    self.prelude = None;
                    self.prelude_dirty = true;
                }
                let editing = Rc::make_mut(&mut doc);
                editing.names.take();
                editing.symbols.take();
                for change in changes {
                    let Some(text) = change.string("text") else {
                        self.suspend(uri, LOST);
                        return;
                    };
                    let r = change.field("range");
                    if r.as_record().is_some() {
                        let positions = position(r.field("start")).zip(position(r.field("end")));
                        if !positions.is_some_and(|(a, b)| editing.text.replace(a, b, text)) {
                            self.suspend(uri, LOST);
                            return;
                        }
                    } else {
                        editing.text = Text::new(text.into())
                    }
                    if !self.fits(editing.text.units()) {
                        self.suspend(uri, SIZE);
                        return;
                    }
                }
                editing.version = version;
                self.docs.insert(uri.into(), doc);
                self.dirty.retain(|s| s != uri);
                self.changed(uri);
            }
            _ => {}
        }
    }

    pub fn handle(
        &mut self,
        message: Result<Value, (i64, String)>,
        cancelled: bool,
    ) -> Option<Value> {
        let m = match message {
            Ok(v) => v,
            Err((code, text)) => {
                for uri in self.docs.keys().cloned().collect::<Vec<_>>() {
                    self.suspend(&uri, LOST)
                }
                return Some(error(&Value::Null, code, &text));
            }
        };
        let id = m.field("id");
        let params = m.field("params");
        let Some(method) = m.string("method") else {
            return if m.contains("result") || m.contains("error") {
                None
            } else {
                Some(error(id, -32600, "The message has no method"))
            };
        };
        if !m.contains("id") {
            self.notify(method, params);
            return None;
        }
        if cancelled {
            return Some(error(id, -32800, "Cancelled"));
        }
        if !self.initialized && method != "initialize" {
            return Some(error(id, -32002, "The server is not initialized"));
        }
        if self.initialized && method == "initialize" {
            return Some(error(id, -32600, "The server is already initialized"));
        }
        if self.shutdown {
            return Some(error(id, -32600, "The server is shutting down"));
        }
        let result = match method {
            "initialize" => {
                self.initialized = true;
                if self.prelude_error.is_some()
                    && let Some((uri, _)) = &self.prelude
                {
                    self.closed.push(uri.clone());
                }
                object([
                    ("capabilities", capabilities()),
                    ("serverInfo", object([("name", string("loomc"))])),
                ])
            }
            "shutdown" => {
                self.shutdown = true;
                Value::Null
            }
            "completionItem/resolve" => {
                self.refresh_prelude();
                resolve(params, self.completion_base, &self.completions)
            }
            "textDocument/completion"
            | "textDocument/signatureHelp"
            | "textDocument/hover"
            | "textDocument/documentSymbol"
            | "textDocument/definition"
            | "textDocument/references" => {
                self.refresh_prelude();
                let Some(uri) = params.field("textDocument").string("uri") else {
                    return Some(error(id, -32602, "Expected textDocument.uri"));
                };
                let Some(doc) = self.docs.get(uri) else {
                    return Some(error(
                        id,
                        -32602,
                        &format!("The document is not open: {uri}"),
                    ));
                };
                if method == "textDocument/documentSymbol" {
                    super::navigation::outline(doc)
                } else {
                    let Some(pos) = position(params.field("position")) else {
                        return Some(error(id, -32602, "Expected a position"));
                    };
                    let offset = doc.text.offset(pos);
                    match method {
                        "textDocument/completion" => self.complete(uri, offset),
                        "textDocument/signatureHelp" => self
                            .with_data(uri, offset, |data| data.help(offset).map(|h| signature(&h)))
                            .unwrap_or(Value::Null),
                        "textDocument/hover" => self
                            .with_data(uri, offset, |data| data.documentation())
                            .map_or(Value::Null, |(at, entry)| {
                                object([
                                    ("range", range(&self.docs[uri].text, at.start, at.end)),
                                    ("contents", markdown(&entry.markdown())),
                                ])
                            }),
                        _ => {
                            let nav = super::navigation::Navigation::new(
                                &self.docs,
                                self.prelude
                                    .clone()
                                    .filter(|_| self.prelude_error.is_none()),
                                &self.host.module_paths,
                            );
                            if method == "textDocument/definition" {
                                nav.definition(uri, offset)
                            } else {
                                nav.references(
                                    uri,
                                    offset,
                                    *params.field("context").field("includeDeclaration")
                                        != Value::Bool(false),
                                )
                            }
                            .unwrap_or(Value::Null)
                        }
                    }
                }
            }
            "textDocument/formatting" => {
                let Some(uri) = params.field("textDocument").string("uri") else {
                    return Some(error(id, -32602, "Expected textDocument.uri"));
                };
                let Some(doc) = self.docs.get(uri) else {
                    return Some(error(
                        id,
                        -32602,
                        &format!("The document is not open: {uri}"),
                    ));
                };
                let opts = params.field("options");
                let indent = if *opts.field("insertSpaces") == Value::Bool(false) {
                    "\t".into()
                } else {
                    " ".repeat(opts.integer("tabSize").unwrap_or(4).clamp(1, 16) as usize)
                };
                let (text, _) = formatter::format(doc.text.as_str(), &indent, 1);
                if text == doc.text.as_str() {
                    Value::list(vec![])
                } else {
                    array([object([
                        ("newText", string(&text)),
                        ("range", range(&doc.text, 0, doc.text.units())),
                    ])])
                }
            }
            _ => return Some(error(id, -32601, &format!("Unknown method {method}"))),
        };
        Some(outgoing(id, "result", result))
    }

    fn index(&mut self, local: Option<&Rc<Local>>) -> Rc<Index> {
        let is_same = |known: &Option<Rc<Local>>| match (known, local) {
            (Some(a), Some(b)) => a.manifest == b.manifest,
            (None, None) => true,
            _ => false,
        };
        if let Some((_, index)) = self.indexes.iter().find(|(known, _)| is_same(known)) {
            return index.clone();
        }
        self.indexes.retain(|(known, _)| {
            known
                .as_ref()
                .is_none_or(|entry| Rc::strong_count(entry) > 1)
        });
        let mut manifests = BTreeMap::new();
        catalog::with(|c| {
            let own = c.manifests.iter().chain(&self.host.manifests);
            for manifest in own.chain(local.map(|l| &l.manifest)) {
                let library = Library::read(manifest);
                manifests.insert(library.name.clone(), Rc::new(library));
            }
        });
        let known = local.map_or(&self.environment.libraries, |l| &l.libraries);
        manifests.retain(|name, _| known.has_library(name));
        let index = Rc::new(Index::new(&self.host, manifests.into_values()));
        self.indexes.push((local.cloned(), index.clone()));
        index
    }

    fn localized_keys(&self) -> &[Search] {
        self.localized_keys.get_or_init(|| {
            let mut keys: Vec<_> = self.host.strings.keys().collect();
            keys.sort_by(|a, b| loom_strings::order(a, b));
            keys.into_iter().map(|key| Search::new(key)).collect()
        })
    }

    fn with_data<T>(&mut self, uri: &str, offset: usize, answer: impl FnOnce(&Data<'_>) -> T) -> T {
        let doc = self.docs[uri].clone();
        let file = super::navigation::file(uri);
        let local = doc.local.get_or_init(|| {
            file.as_deref()
                .and_then(|path| super::diagnostics::local(path, &self.environment).ok()?)
                .map(Rc::new)
        });
        let index = self.index(local.as_ref());
        let docs = super::navigation::ByPath::new(&self.docs);
        let resolve = |name: &str, from: Option<&str>| {
            super::diagnostics::resolve(
                file.as_deref(),
                &docs,
                &self.environment,
                &self.host,
                name,
                from,
            )
        };
        let has_modules =
            super::diagnostics::has_modules(file.as_deref(), doc.text.as_str(), &self.environment);
        let (units, symbols) = doc.symbols();
        answer(&Data {
            source: doc.text.as_str(),
            units,
            symbols,
            index: &index,
            hints: &self.host.hints,
            localized_keys: &|| self.localized_keys(),
            trust: self.environment.trust,
            prelude: self.environment.prelude.as_ref(),
            libraries: local
                .as_ref()
                .map_or(&self.environment.libraries, |l| &l.libraries),
            modules: &self.environment.modules,
            resolver: &resolve,
            has_modules,
            source_id: file.as_deref().and_then(std::path::Path::to_str),
            cursor: offset,
        })
    }

    fn complete(&mut self, uri: &str, offset: usize) -> Value {
        let doc = self.docs[uri].clone();
        let base = self.completion_base + self.completions.len() as i64;
        let (items, saved) = self.with_data(uri, offset, |data| {
            let (prefix, items) = data.complete();
            let edits = items.iter().enumerate().map(|(i, item)| {
                let (at, text) = data.edit(item, &prefix);
                let edit = object([
                    ("range", range(&doc.text, at.start, at.end)),
                    ("newText", string(&text)),
                ]);
                object([
                    ("label", string(&item.label)),
                    ("kind", Value::Int(completion_kind(item.kind))),
                    ("detail", string(&item.detail)),
                    ("sortText", string(&format!("{i:04}"))),
                    ("filterText", string(&item.label)),
                    ("data", Value::Int(base + i as i64)),
                    ("textEdit", edit),
                ])
            });
            (array(edits), items)
        });
        self.completion_base = base;
        self.completions = saved;
        object([("isIncomplete", Value::Bool(true)), ("items", items)])
    }

    fn publish_report(&mut self, source: String, found: super::diagnostics::Found, stops: bool) {
        let mut next: BTreeMap<_, _> = found
            .into_iter()
            .map(|(u, list)| {
                let revision = self.revisions.get(&u).copied();
                (u, (revision, list))
            })
            .collect();
        let old = self.reports.remove(&source).unwrap_or_default();
        let touched: std::collections::BTreeSet<_> =
            next.keys().chain(old.keys()).cloned().collect();
        if stops {
            for (u, (rev, list)) in old {
                if rev == self.revisions.get(&u).copied() {
                    next.entry(u).or_insert((rev, list));
                }
            }
        }
        if !next.is_empty() {
            self.reports.insert(source, next);
        }
        for uri in touched {
            let current = self.revisions.get(&uri).copied();
            let mut seen = HashSet::new();
            let mut list = Vec::new();
            for report in self.reports.get(&uri).into_iter().chain(
                self.reports
                    .iter()
                    .filter(|(key, _)| *key != &uri)
                    .map(|(_, r)| r),
            ) {
                if let Some((revision, issues)) = report.get(&uri)
                    && *revision == current
                {
                    for issue in issues {
                        let start = issue.field("range").field("start");
                        let key = (
                            start.integer("line"),
                            start.integer("character"),
                            issue.string("message").unwrap_or("").to_owned(),
                        );
                        if seen.insert(key) {
                            list.push(issue.clone())
                        }
                    }
                }
            }
            self.outgoing.push_back(publish(
                &uri,
                self.docs.get(&uri).and_then(|d| d.version),
                list,
            ))
        }
    }
    pub fn work(&mut self) -> Option<Value> {
        if let Some(reply) = self.outgoing.pop_front() {
            return Some(reply);
        }
        self.refresh_prelude();
        if let Some(uri) = self.closed.pop() {
            if !self.docs.contains_key(&uri) && !self.suspended.contains(&uri) {
                let found = self.prelude_report(&uri).unwrap_or_default();
                self.publish_report(uri, found, false)
            }
        } else if let Some((uri, reason)) = self.refused.pop() {
            let zero = pos(Position {
                line: 0,
                character: 0,
            });
            let issue = diagnostic(
                object([("start", zero.clone()), ("end", zero)]),
                true,
                reason,
            );
            self.publish_report(uri.clone(), BTreeMap::from([(uri, vec![issue])]), false)
        } else {
            let uri = self.dirty.pop_front()?;
            if let Some(found) = self.prelude_report(&uri) {
                self.publish_report(uri, found, false);
                return self.outgoing.pop_front();
            }
            let doc = self.docs.get(&uri)?;
            let (found, stops) = super::diagnostics::check(
                &uri,
                doc,
                &self.docs,
                &self.environment,
                &self.host,
                self.prelude_error.as_ref(),
            );
            self.publish_report(uri, found, stops)
        }
        self.outgoing.pop_front()
    }
}

fn completion_kind(kind: &str) -> i64 {
    match kind {
        "view" | "component" => 7,
        "modifier" => 2,
        "function" | "pure" | "action" | "source" | "async" | "timer" => 3,
        "state" => 6,
        "field" => 5,
        "library" => 9,
        "type" => 22,
        "enumCase" => 20,
        "keyword" => 14,
        "token" => 21,
        _ => 12,
    }
}

fn markdown(text: &str) -> Value {
    object([("kind", string("markdown")), ("value", string(text))])
}

fn resolve(params: &Value, base: i64, saved: &[super::index::Item]) -> Value {
    let mut out = params.clone();
    if let Some(item) = params
        .integer("data")
        .and_then(|id| id.checked_sub(base))
        .and_then(|i| saved.get(usize::try_from(i).ok()?))
        && params.string("label") == Some(&item.label)
        && let Value::Record(record) = &mut out
    {
        record.set("documentation", markdown(&item.documentation()))
    }
    out
}

fn signature(help: &completion::Help) -> Value {
    let entry = &help.entry;
    let parameters = entry.parameters.iter().map(|p| {
        let label = p.label();
        let label = if entry.signature.contains(&label) {
            &label
        } else {
            &p.name
        };
        let label = ("label", string(label));
        match &p.summary {
            Some(summary) => object([label, ("documentation", string(summary))]),
            None => object([label]),
        }
    });
    let signature = object([
        ("label", string(&entry.signature)),
        ("documentation", string(&entry.summary)),
        ("parameters", array(parameters)),
    ]);
    object([
        ("signatures", array([signature])),
        ("activeSignature", Value::Int(0)),
        ("activeParameter", Value::Int(help.active.max(0))),
    ])
}

pub(super) fn diagnostic(range: Value, is_error: bool, text: &str) -> Value {
    object([
        ("range", range),
        ("severity", Value::Int(if is_error { 1 } else { 2 })),
        ("source", string("loomc")),
        ("message", string(text)),
    ])
}
fn publish(uri: &str, version: Option<i64>, diagnostics: Vec<Value>) -> Value {
    let mut params = object([
        ("uri", string(uri)),
        ("diagnostics", Value::list(diagnostics)),
    ]);
    if let (Some(version), Value::Record(record)) = (version, &mut params) {
        record.set("version", Value::Int(version))
    }
    object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/publishDiagnostics")),
        ("params", params),
    ])
}
