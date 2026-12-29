mod editing;
pub mod task;

use crate::{
    Record, Value,
    arguments::{Arguments, Configured},
    docs,
    export::pretty,
    files, find, json,
    live::paths::path_text,
    overrides::{
        checks::{LibraryCheck, Sensitivity},
        module_overrides::{ModuleResolver, file_resolver, may_import_modules},
        storage::Folder,
    },
    protocol::{Fields, object},
    repair::{Findings, Fix, repair_with},
    runner::{ast, budget, contracts::test as contract_test, drive, graph},
};
use loom_compiler::{
    CompileError, Compiled, Document, Options, Prelude, Trust, libraries::Libraries,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

const CATALOG: &str = include_str!("../../resources/agent.json");
type Result<T> = std::result::Result<T, String>;
type Screens = BTreeMap<String, PathBuf>;

fn specs() -> Vec<Value> {
    let all = json::parse(CATALOG).unwrap();
    all.as_list()
        .unwrap()
        .iter()
        .filter(|v| {
            cfg!(target_os = "macos")
                || matches!(
                    v.string("name"),
                    Some(
                        "loom_docs"
                            | "loom_strings"
                            | "loom_list_screens"
                            | "loom_read_screen"
                            | "loom_check"
                            | "loom_graph"
                            | "loom_write_screen"
                            | "loom_edit_screen"
                            | "loom_revert_screen"
                            | "loom_history"
                            | "loom_undo"
                            | "loom_redo"
                            | "loom_goto"
                            | "loom_read_components"
                            | "loom_ast"
                            | "loom_budget"
                            | "loom_contract_test"
                            | "loom_diff"
                            | "loom_task"
                            | "loom_previews"
                            | "loom_render"
                            | "loom_query"
                            | "loom_tree"
                            | "loom_why"
                            | "loom_write_components"
                            | "loom_revert_components"
                    )
                )
        })
        .cloned()
        .collect()
}

fn schemas(extra: &str) -> Value {
    Value::list(
        specs()
            .into_iter()
            .map(|spec| {
                let properties = spec
                    .field("parameters")
                    .as_list()
                    .unwrap()
                    .iter()
                    .map(|entry| {
                        let values = entry.as_list().unwrap();
                        (
                            values[0].as_str().unwrap().into(),
                            object([
                                ("type", values[1].clone()),
                                ("description", values[2].clone()),
                            ]),
                        )
                    });
                let schema = object([
                    ("type", Value::string("object")),
                    ("properties", Value::Record(Record::from_pairs(properties))),
                    ("required", spec.field("required").clone()),
                ]);
                let mut description = spec.string("description").unwrap().to_string();
                if spec.string("name") == Some("loom_docs") {
                    description.push_str(extra)
                }
                object([
                    ("name", spec.field("name").clone()),
                    ("description", Value::string(&description)),
                    ("input_schema", schema),
                ])
            })
            .collect(),
    )
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.string(key)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing {key}"))
}

fn count(args: &Value, key: &str, default: i64) -> Result<i64> {
    if !args.contains(key) {
        return Ok(default);
    }
    args.integer(key)
        .filter(|i| (0..=1_000_000).contains(i))
        .ok_or_else(|| format!("{key} must be a whole number"))
}

fn folder() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "APPDATA" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        home
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
    }
    .join("Loom Screens")
}

fn constants(source: &str) -> impl Iterator<Item = (&str, &str)> {
    let lines = source.split([
        '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ]);
    lines.filter_map(|line| {
        let (key, value) = line.strip_prefix("let ")?.split_once('=')?;
        let (key, value) = (key.trim(), value.trim());
        (key.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !value.is_empty())
        .then_some((key, value))
    })
}

pub(super) struct Baseline {
    pub(super) state: Vec<(String, Value)>,
    pub(super) sensitive: bool,
}

fn runtime_truthy(
    constants: &loom_runtime::binary::Constants<'_>,
    value: loom_runtime::model::Value,
) -> bool {
    use loom_runtime::model::Value as Runtime;
    match value {
        Runtime::Null | Runtime::Spans(_) => false,
        Runtime::Bool(b) => b,
        Runtime::Int(i) => i != 0,
        Runtime::Double(d) => d != 0.0,
        Runtime::String(id) => constants.string(id).is_some_and(|s| !s.is_empty()),
        Runtime::List(range) => range.count > 0,
        Runtime::Record(id) => constants.record(id).is_some_and(|(keys, _)| !keys.is_empty()),
    }
}

fn runtime_value(
    constants: &loom_runtime::binary::Constants<'_>,
    value: loom_runtime::model::Value,
    depth: usize,
    remaining: &mut usize,
) -> Option<Value> {
    use loom_runtime::model::Value as Runtime;
    if depth > 128 || *remaining == 0 {
        return None;
    }
    *remaining -= 1;
    Some(match value {
        Runtime::Null => Value::Null,
        Runtime::Bool(v) => Value::Bool(v),
        Runtime::Int(v) => Value::Int(v),
        Runtime::Double(v) => Value::Double(v),
        Runtime::String(id) => Value::string(constants.string(id)?),
        Runtime::List(range) => {
            let items = constants.list(range)?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(runtime_value(constants, *item, depth + 1, remaining)?);
            }
            Value::list(out)
        }
        Runtime::Record(id) => {
            let (keys, items) = constants.record(id)?;
            let mut pairs = Vec::with_capacity(keys.len());
            for (key, item) in keys.iter().zip(items) {
                pairs.push((
                    constants.string(*key)?.into(),
                    runtime_value(constants, *item, depth + 1, remaining)?,
                ));
            }
            Value::Record(Record::from_pairs(pairs))
        }
        Runtime::Spans(_) => return None,
    })
}

impl Baseline {
    fn from_compiled(doc: Document) -> Self {
        Self {
            state: doc
                .state
                .into_iter()
                .map(|s| (s.name.to_string(), s.initial))
                .collect(),
            sensitive: doc.meta.get("sensitive").is_some_and(Value::is_truthy),
        }
    }

    fn from_runtime(doc: &loom_runtime::document::Document<'_>) -> Option<Self> {
        let mut remaining = 1 << 20;
        let mut state = Vec::with_capacity(doc.slots.len());
        for slot in &doc.slots {
            let name = doc.constants.string(slot.name)?.to_owned();
            let initial = runtime_value(&doc.constants, slot.initial, 0, &mut remaining)?;
            state.push((name, initial));
        }
        let sensitive = match doc.meta {
            Some(loom_runtime::model::Value::Record(id)) => doc
                .constants
                .record(id)
                .and_then(|(keys, values)| {
                    keys.iter()
                        .zip(values)
                        .find(|(key, _)| doc.constants.string(**key) == Some("sensitive"))
                        .map(|(_, value)| runtime_truthy(&doc.constants, *value))
                })
                .unwrap_or(false),
            _ => false,
        };
        Some(Self { state, sensitive })
    }
}

struct Host {
    config: Configured,
    overrides: PathBuf,
    bundled: Screens,
    changes: Screens,
}

fn read(p: &Path) -> Option<String> {
    if p.is_symlink() {
        return None;
    }
    String::from_utf8(files::bytes(p, 1 << 20, true).ok()?).ok()
}

fn read_screen(path: &Path) -> Option<String> {
    let mut source = read(path)?;
    if source.starts_with('\u{feff}') {
        source.remove(0);
    }
    Some(source)
}

fn list<'a>(strings: impl Iterator<Item = &'a str>) -> Value {
    Value::list(strings.map(Value::string).collect())
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |value, (index, byte)| {
            value | u32::from(*byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            out.push(if index <= chunk.len() {
                ALPHABET[((group >> (18 - 6 * index)) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

type Checked = std::result::Result<Compiled, CompileError>;

impl Findings for Checked {
    fn total(&self) -> usize {
        self.as_ref().map_or(1, |c| c.warnings.len())
    }

    fn has_error(&self) -> bool {
        self.is_err()
    }

    fn fixes(&self) -> Vec<&Fix> {
        self.iter()
            .flat_map(|c| &c.warnings)
            .filter_map(|w| w.fix.as_deref())
            .collect()
    }
}

fn compiler_issue(e: &CompileError) -> Record {
    let mut issue = Record::empty();
    issue.set("message", Value::string(&e.message));
    issue.set("line", Value::Int(e.line as i64));
    issue.set("column", Value::Int(e.column as i64));
    issue
}

fn warning(w: &CompileError, file: &str) -> Value {
    let mut issue = Record::empty();
    issue.set("file", Value::string(w.file.as_deref().unwrap_or(file)));
    issue.set("line", Value::Int(w.line as i64));
    issue.set("column", Value::Int(w.column as i64));
    issue.set("severity", Value::string("warning"));
    let message = w
        .message
        .lines()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    issue.set("message", Value::string(&message.join(" ")));
    if w.fix.is_some() {
        issue.set("repairable", Value::Bool(true));
    }
    Value::Record(issue)
}

fn sensitive_functions(libraries: &Libraries) -> BTreeMap<String, Sensitivity> {
    let mut sensitive = BTreeMap::new();
    for library in libraries.all() {
        for function in &library.functions {
            if let Some(kind) = function.sensitive.as_deref().and_then(Sensitivity::named) {
                sensitive.insert(function.name.clone(), kind);
            }
        }
    }
    sensitive
}

fn first_line_mentioning(problem: &str, source: &str) -> u32 {
    let Some(name) = problem.split(' ').next().filter(|name| name.contains('.')) else {
        return 0;
    };
    source
        .split('\n')
        .position(|line| line.strip_suffix('\r').unwrap_or(line).contains(name))
        .map_or(0, |index| index as u32 + 1)
}

impl Host {
    fn id<'a>(&self, args: &'a Value) -> Result<&'a str> {
        let name = required(args, "id")?;
        if files::valid_id(name)
            && (self.bundled.contains_key(name) || self.changes.contains_key(name))
        {
            Ok(name)
        } else {
            Err(format!("unknown screen {name}; see loom_list_screens"))
        }
    }

    fn bundled_source(&self, id: &str) -> Option<String> {
        read_screen(self.bundled.get(id)?)
    }

    fn source(&self, id: &str) -> Result<String> {
        let changed = files::valid_id(id).then(|| self.overrides.join(format!("{id}.loom")));
        changed
            .as_deref()
            .and_then(read_screen)
            .or_else(|| self.bundled_source(id))
            .ok_or_else(|| format!("no screen {id}"))
    }

    fn components(&self) -> String {
        read(&self.overrides.join("components.loom")).unwrap_or_default()
    }

    fn compile(
        &self,
        source: &str,
        id: Option<&str>,
        trust: Trust,
    ) -> std::result::Result<Document, CompileError> {
        self.compile_source(source, id, trust, self.config.env.prelude.as_ref(), false)
            .map(|c| c.document)
    }

    fn screen_modules(&self, file: &Path) -> Option<(String, ModuleResolver)> {
        let local = self.overrides.canonicalize().ok()?;
        let source_id = path_text(&local.join(file.file_name()?));
        let bundled = file.parent()?.to_owned();
        let folder = Folder::new(&local, None, false);
        let resolve = file_resolver(
            &local,
            Some(Rc::new(move |name, from| {
                files::module(&bundled, name, from)
            })),
            Rc::new(|_| true),
            Some(Rc::new(move |path, data| {
                match folder.rejection(path, data) {
                    Some(problem) => Err(problem),
                    None => Ok(()),
                }
            })),
        );
        Some((source_id, resolve))
    }

    fn library_violation(&self, document: &Document, trust: Trust) -> Option<String> {
        if trust == Trust::App {
            return None;
        }
        let sensitive = sensitive_functions(&self.config.env.libraries);
        LibraryCheck {
            libraries: &self.config.env.libraries,
            sensitive: &sensitive,
            refuses_sensitive: true,
        }
        .violation(document, trust)
    }

    fn compile_source_unchecked(
        &self,
        source: &str,
        id: Option<&str>,
        trust: Trust,
        prelude: Option<&Prelude>,
        lints: bool,
    ) -> Checked {
        let file = id
            .and_then(|key| self.bundled.get(key))
            .map(PathBuf::as_path);
        let env = &self.config.env;
        let root = file.map(files::module_root).unwrap_or(&self.overrides);
        let local = file
            .filter(|_| trust == Trust::User && id.is_some_and(files::valid_id))
            .filter(|_| may_import_modules(source))
            .and_then(|path| self.screen_modules(path));
        let resolve = |name: &str, from: Option<&str>| {
            if let Some((_, modules)) = &local
                && name.starts_with('.')
                && !env.modules.contains_key(name)
            {
                return modules(name, from);
            }
            env.resolve(root, name, from)
        };
        let options = Options {
            libraries: &env.libraries,
            trust,
            prelude,
            resolver: Some(&resolve),
            source_id: local
                .as_ref()
                .map(|(id, _)| id.as_str())
                .or_else(|| file.and_then(Path::to_str)),
            lints,
            pixels: false,
        };
        if let Some(asset_file) = file {
            let resource = |name: &str| {
                if local.is_some() {
                    files::text_resource(
                        &self.overrides.join(asset_file.file_name().unwrap_or_default()),
                        name,
                    )
                    .or_else(|| files::text_resource(asset_file, name))
                } else {
                    files::text_resource(asset_file, name)
                }
            };
            let binary = |name: &str, importer: Option<&str>| {
                files::module_file(root, name, importer).map(|(_, bytes)| bytes)
            };
            loom_compiler::compile_with_assets(source, &options, &resource, &binary, None, lints)
        } else if lints {
            loom_compiler::compile_with_performance_checks(source, &options)
        } else {
            loom_compiler::compile(source, &options)
        }
    }

    fn compile_source(
        &self,
        source: &str,
        id: Option<&str>,
        trust: Trust,
        prelude: Option<&Prelude>,
        lints: bool,
    ) -> Checked {
        let compiled = self.compile_source_unchecked(source, id, trust, prelude, lints)?;
        if let Some(problem) = self.library_violation(&compiled.document, trust) {
            let line = first_line_mentioning(&problem, source);
            return Err(CompileError::new(problem, line, 1));
        }
        Ok(compiled)
    }

    fn baseline(&self, id: &str) -> Option<Baseline> {
        if let Some(path) = self.bundled.get(id) {
            let loomb = path.with_extension("loomb");
            if !loomb.is_symlink()
                && let Ok(bytes) = files::bytes(&loomb, 16 << 20, false)
                && let Ok(doc) = loom_runtime::document::decode(
                    &bytes,
                    loom_runtime::binary::DecodeProfile::Bundled,
                )
                && let Some(baseline) = Baseline::from_runtime(&doc)
            {
                return Some(baseline);
            }
        }
        self.compile(&self.bundled_source(id)?, Some(id), Trust::App)
            .ok()
            .map(Baseline::from_compiled)
    }

    fn patch(&self, args: &Value) -> Result<String> {
        let source = self.source(self.id(args)?)?;
        let edits = args
            .field("edits")
            .as_list()
            .filter(|list| !list.is_empty() && list.iter().all(|v| v.as_record().is_some()))
            .ok_or("edits is a list of {\"old\": text, \"new\": text}")?;
        ast::apply(&source, edits)
    }

    fn user_compiler(&self, id: Option<&str>, lints: bool) -> impl Fn(&str) -> Checked {
        let combined = self
            .combined_prelude()
            .map(|s| Prelude::parse(&s))
            .transpose();
        move |text: &str| {
            let prelude = match &combined {
                Ok(user) => user.as_ref().or(self.config.env.prelude.as_ref()),
                Err(error) => {
                    loom_compiler::parse(text)?;
                    return Err(error.clone());
                }
            };
            self.compile_source(text, id, Trust::User, prelude, lints)
        }
    }

    fn check(&self, id: Option<&str>, supplied: Option<&str>, fix: bool) -> Result<Value> {
        let current = id.and_then(|id| self.source(id).ok());
        let source = supplied.or(current.as_deref()).ok_or("missing source")?;
        if let Some(problem) = id.and_then(|id| self.refusal(id)) {
            return Err(problem);
        }
        let start = std::time::Instant::now();
        let mut out = Record::empty();
        let file = format!("{}.loom", id.unwrap_or("screen"));
        let compile = self.user_compiler(id, true);
        let first = compile(source);
        let (source, checked) = if fix {
            let mut repaired = Vec::new();
            let (after, checked) = repair_with(source, first, compile, |report, fixes| {
                if let Ok(c) = report {
                    repaired.extend(
                        c.warnings
                            .iter()
                            .filter(|w| w.fix.as_deref().is_some_and(|f| fixes.contains(&f)))
                            .map(|w| warning(w, &file)),
                    );
                }
            });
            out.set("repaired", Value::list(repaired));
            out.set("source", Value::string(&after));
            let diff = crate::diff::short(source, &after, &file);
            out.set("diff", Value::string(&diff));
            (after, checked)
        } else {
            if let Some(before) = current.as_deref() {
                let diff = crate::diff::short(before, source, &file);
                if !diff.is_empty() {
                    out.set("diff", Value::string(&diff));
                }
            }
            (std::borrow::Cow::Borrowed(source), first)
        };
        match checked {
            Ok(compiled) => {
                let doc = compiled.document;
                let findings = compiled
                    .warnings
                    .iter()
                    .map(|w| warning(w, &file))
                    .collect();
                out.set("findings", Value::list(findings));
                out.set(
                    "compileMs",
                    Value::Double((start.elapsed().as_secs_f64() * 10000.).round() / 10.),
                );
                out.set("nodes", Value::Int(doc.nodes.len() as i64));
                out.set("bytes", Value::Int(doc.encoded()?.len() as i64));
                out.set("state", list(doc.state.iter().map(|s| &*s.name)));
                if let Some(id) = id {
                    let base = self.baseline(id).ok_or_else(|| format!("no screen {id}"))?;
                    let missing = base
                        .state
                        .iter()
                        .filter(|(name, _)| !doc.state.iter().any(|s| &*s.name == name))
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>();
                    if !missing.is_empty() {
                        out.set(
                            "contract",
                            Value::string(&format!("missing state: {}", missing.join(", "))),
                        )
                    }
                }
            }
            Err(e) => {
                let mut issue = compiler_issue(&e);
                if e.line > 0
                    && let Some(line) = source.split('\n').nth(e.line as usize - 1)
                {
                    issue.set(
                        "text",
                        Value::string(
                            &line
                                .trim_end_matches('\r')
                                .chars()
                                .take(200)
                                .collect::<String>(),
                        ),
                    )
                }
                out.set("errors", Value::list(vec![Value::Record(issue)]));
            }
        }
        Ok(Value::Record(out))
    }
    fn theme_directory(&self) -> Option<PathBuf> {
        let mut candidates = vec![self.overrides.join("theme")];
        if let (Some(root), Some(theme_dir)) = (
            self.config.root.as_deref(),
            self.config
                .profile
                .as_ref()
                .and_then(|p| p.theme_directory.as_deref()),
        ) {
            candidates.push(root.join(theme_dir));
        }
        candidates
            .into_iter()
            .find(|dir| dir.join("themes.json").is_file())
    }

    fn host_vocabulary(&self) -> docs::HostVocabulary {
        let Some(dir) = self.theme_directory() else {
            return docs::HostVocabulary::default();
        };
        let mut vocab = docs::HostVocabulary::default();
        if let Some((_, theme)) = crate::theme_export::themes(&dir).into_iter().next() {
            let mut colors: std::collections::BTreeSet<String> = theme.colors.into_keys().collect();
            for name in docs::reference::SYSTEM_COLORS {
                colors.insert((*name).to_owned());
            }
            vocab.colors = colors.into_iter().collect();
            if let Some(fonts) = theme.fonts {
                vocab.fonts = fonts.into_keys().collect();
            }
        }
        vocab.images = crate::theme_export::exported_image_names(&dir);
        vocab
    }

    fn docs(&self, args: &Value) -> Result<Value> {
        let mut topics = docs::topics();
        if let Some(host) = &self.config.profile {
            topics.extend(host.docs.keys().map(String::as_str))
        }
        let Some(topic) = args.string("topic").filter(|s| !s.is_empty()) else {
            return Ok(object([("topics", list(topics.into_iter()))]));
        };
        let host = self.config.profile.as_ref();
        let page = host.and_then(|h| {
            if topic == "prelude" {
                h.prelude_docs.as_deref()
            } else {
                h.docs.get(topic).map(String::as_str)
            }
        });
        let text = page
            .map(|s| docs::bounded(topic, s, 1))
            .or_else(|| {
                let prelude = self.config.prelude.as_ref().map_or("", |(_, s)| s.as_str());
                let vocab = if topic.split_whitespace().next() == Some("reference") {
                    self.host_vocabulary()
                } else {
                    docs::HostVocabulary::default()
                };
                docs::lookup_with_host(topic, true, prelude, || self.components(), &vocab)
            })
            .ok_or_else(|| format!("nothing named {topic} in the docs; \"search {topic}\" finds lines that mention it. Topics: {}; also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"",topics.join(", ")))?;
        Ok(object([("text", Value::string(&text))]))
    }

    fn combined_prelude(&self) -> Option<String> {
        let user = self.components();
        let user = user.strip_prefix('\u{feff}').unwrap_or(&user);
        if user.is_empty() {
            return None;
        }
        Some(match &self.config.prelude {
            Some((_, base)) if !base.is_empty() => format!("{base}\n{user}"),
            _ => user.to_owned(),
        })
    }

    fn graph_config(&mut self) -> Result<&Configured> {
        if let Some(source) = self.combined_prelude() {
            self.config.env.prelude = Some(Prelude::parse(&source).map_err(|e| e.to_string())?);
            let path = self.config.prelude.take().and_then(|(path, _)| path);
            self.config.prelude = Some((path, source));
        }
        Ok(&self.config)
    }

    fn graph(mut self, args: &Value) -> Result<Value> {
        let query = required(args, "query")?;
        let offset = count(args, "offset", 0)?;
        let limit = count(args, "limit", 40)?.min(40);
        let mut files = std::mem::take(&mut self.bundled);
        files.append(&mut self.changes);
        files.retain(|_, p| !p.is_symlink());
        graph::slice(
            &Arguments::default(),
            || self.graph_config(),
            &files,
            graph::Page {
                query,
                limit,
                offset,
                workers: 1,
                batch: 32,
                allow_overrides: true,
            },
        )
    }

    /// The file of a screen as the host sees it: the override when there is one.
    fn file(&self, args: &Value) -> Result<&Path> {
        let id = required(args, "screen")?;
        let known = files::valid_id(id)
            .then(|| self.changes.get(id).or_else(|| self.bundled.get(id)))
            .flatten();
        known
            .map(PathBuf::as_path)
            .ok_or_else(|| format!("unknown screen {id}; see loom_list_screens"))
    }

    fn use_screen_components(&mut self) -> std::result::Result<bool, CompileError> {
        let Some(source) = self.combined_prelude() else {
            return Ok(false);
        };
        self.config.env.prelude = Some(Prelude::parse(&source)?);
        self.config.env.trust = Trust::User;
        Ok(true)
    }

    fn inspect(mut self, name: &str, args: &Value) -> Result<Value> {
        let file = self.file(args)?.to_owned();
        if name == "loom_budget" {
            self.use_screen_components().map_err(|e| e.to_string())?;
            let measured = budget::measure(&file, &self.config.env, "default")?;
            return Ok(Value::Record(measured.0));
        }
        let selector = (name == "loom_query")
            .then(|| required(args, "selector"))
            .transpose()?;
        let (element, question) = if name == "loom_why" {
            (
                Some(required(args, "element")?),
                Some(required(args, "question")?),
            )
        } else {
            (args.string("element"), None)
        };
        let errors = |error| {
            let errors = Value::list(vec![Value::Record(compiler_issue(&error))]);
            Ok(object([("errors", errors)]))
        };
        let has_components = match self.use_screen_components() {
            Ok(present) => present,
            Err(error) => return errors(error),
        };
        let env = &self.config.env;
        let width = match args.field("width") {
            Value::Int(n) => Some(*n as f64),
            Value::Double(n) if n.is_finite() => Some(*n),
            _ => None,
        }
        .map(|n| n.round().clamp(1., 4096.));
        let tokens = args.integer("tokens");
        let result = if let Some(selector) = selector {
            drive::inspect_query(&file, env, selector, tokens, width).map(Value::Record)
        } else {
            let query = drive::Query::new(element, question, tokens.unwrap_or(drive::TOKENS));
            drive::inspect_tree(&file, env, query, width).map(|rows| object([("elements", rows)]))
        };
        match result {
            Err(drive::InspectionError::Compile(error)) if has_components => errors(error),
            other => other.map_err(String::from),
        }
    }

    fn number(args: &Value, key: &str) -> Result<Option<f64>> {
        match args.field(key) {
            Value::Null if !args.contains(key) => Ok(None),
            Value::Int(n) if (0..=1_000_000).contains(n) => Ok(Some(*n as f64)),
            Value::Double(n) if (0. ..=1_000_000.).contains(n) => Ok(Some(*n)),
            _ => Err(format!("{key} must be a non-negative number")),
        }
    }

    /// The file that holds a version of a screen: the bundled file for version 0, else a scratch copy of the
    /// version's source, which `done` removes again.
    fn version_file(&self, id: &str, args: &Value, key: &str) -> Result<(PathBuf, bool)> {
        if !args.contains(key) {
            return Err(format!("Missing {key}"));
        }
        let number = count(args, key, 0)?;
        if number == 0
            && let Some(path) = self.bundled.get(id)
        {
            return Ok((path.clone(), false));
        }
        let history = self.store().history(id).map_err(|e| e.to_string())?;
        let version = history.version(number).ok_or("No such version")?;
        let folder = std::env::temp_dir().join(format!(
            "loom-diff-{}-{}-{key}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let file = folder.join(format!("{id}.loom"));
        fs::write(&file, &version.source).map_err(|e| e.to_string())?;
        Ok((file, true))
    }

    fn done(file: &(PathBuf, bool)) {
        if file.1 {
            let _ = fs::remove_file(&file.0);
            if let Some(folder) = file.0.parent() {
                let _ = fs::remove_dir(folder);
            }
        }
    }

    fn diff_rows(
        &mut self,
        id: &str,
        before: &Path,
        after: &Path,
    ) -> Result<(Vec<Value>, Vec<Value>)> {
        let unavailable = || format!("Cannot preview {id}");
        let has_components = self.use_screen_components().map_err(|_| unavailable())?;
        let rows = |file: &Path| -> Result<Vec<Value>> {
            let query = drive::Query::new(None, None, 64000);
            match drive::inspect_tree(file, &self.config.env, query, Some(400.)) {
                Ok(value) => Ok(value.as_list().unwrap_or_default().to_vec()),
                Err(drive::InspectionError::Compile(_)) if has_components => Err(unavailable()),
                Err(error) => Err(error.into()),
            }
        };
        Ok((rows(before)?, rows(after)?))
    }

    fn diff(mut self, args: &Value) -> Result<Value> {
        let id = self.id(args)?;
        let before = self.version_file(id, args, "version")?;
        let after = if args.contains("to") {
            self.version_file(id, args, "to")
        } else {
            let current = self.overrides.join(format!("{id}.loom"));
            match self.bundled.get(id) {
                _ if read(&current).is_some() => Ok((current, false)),
                Some(path) => Ok((path.clone(), false)),
                None => Err("No current source".to_owned()),
            }
        };
        let points = Self::number(args, "points")?.unwrap_or(0.);
        let color = Self::number(args, "color")?.unwrap_or(0.) as i64;
        let rows = after.and_then(|after| {
            let found = self.diff_rows(id, &before.0, &after.0);
            Self::done(&after);
            found
        });
        Self::done(&before);
        let (a, b) = rows?;
        Ok(object([(
            "changes",
            crate::elements::compare(&a, &b, points, color, 80),
        )]))
    }

    fn contract_test(&self, args: &Value) -> Result<Value> {
        let name = required(args, "component")?;
        let profile = self.config.profile.as_ref();
        let contract = profile
            .and_then(|p| p.contracts.get(name))
            .ok_or("Unknown component")?;
        if args.string("skin").is_some_and(|skin| skin != "builtin") {
            return Err("Unknown skin".into());
        }
        let active = self.config.prelude.as_ref().map_or("", |(_, s)| s.as_str());
        let reference = profile.and_then(|p| p.reference_prelude.as_deref());
        contract_test(
            contract,
            self.config.env.prelude.as_ref(),
            reference,
            active,
        )
    }

    fn previews(
        &self,
        args: &Value,
        render: &mut impl FnMut(&[String]) -> Result<String>,
    ) -> Result<Value> {
        let target = match (args.string("screen"), args.string("component")) {
            (Some(screen), None) if !screen.is_empty() => screen.to_owned(),
            (None, Some(component)) if !component.is_empty() => format!("@{component}"),
            (Some(_), Some(_)) => return Err("pass screen or component, not both".into()),
            _ => return Err("loom_previews needs screen or component".into()),
        };
        if !args.field("variants").as_list().is_some_and(|items| {
            !items.is_empty() && items.iter().all(|item| item.as_record().is_some())
        }) {
            return Err("loom_previews needs a non-empty variants array".into());
        }

        static NEXT: AtomicU64 = AtomicU64::new(0);
        let output = std::env::temp_dir().join(format!(
            "loom-agent-preview-{}-{}.png",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut command = vec![
            target,
            crate::protocol::encode(args.field("variants")),
            output.to_string_lossy().into_owned(),
            "--json".into(),
            "--overrides".into(),
            self.overrides.to_string_lossy().into_owned(),
        ];
        if let Some(root) = &self.config.root {
            command.extend(["--repo".into(), root.to_string_lossy().into_owned()]);
        }
        if let Some(profile) = self
            .config
            .profile_inputs
            .first()
            .and_then(|path| path.parent())
        {
            command.extend(["--profile".into(), profile.to_string_lossy().into_owned()]);
        }
        let cleanup = || {
            let _ = fs::remove_file(&output);
        };
        let text = match render(&command) {
            Ok(text) => text,
            Err(error) => {
                cleanup();
                return Err(error);
            }
        };
        let mut result = match json::parse(&text) {
            Some(result) => result,
            None => {
                cleanup();
                return Err("preview returned invalid JSON".into());
            }
        };
        if let Value::Record(fields) = &mut result
            && let Some(path) = fields.get("png").and_then(Value::as_str).map(str::to_owned)
        {
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    cleanup();
                    return Err(error.to_string());
                }
            };
            if bytes.len() > 2 << 20 {
                cleanup();
                return Err("Reduce the preview size or number of variants".into());
            }
            let _ = fs::remove_file(path);
            fields.remove("png");
            fields.set(
                "images",
                Value::list(vec![object([("base64", Value::string(&base64(&bytes)))])]),
            );
        }
        Ok(result)
    }

    fn render(
        &self,
        args: &Value,
        render: &mut impl FnMut(&[String]) -> Result<String>,
    ) -> Result<Value> {
        let source = match (args.string("source"), args.string("id")) {
            (Some(_), Some(_)) => return Err("pass source or id, not both".into()),
            (Some(source), None) if !source.trim().is_empty() => source.to_owned(),
            (None, Some(_)) => self.source(self.id(args)?)?,
            _ => return Err("loom_render needs source or id".into()),
        };
        let source = if args.contains("edits") {
            ast::apply(
                &source,
                args.field("edits")
                    .as_list()
                    .filter(|items| !items.is_empty() && items.iter().all(|v| v.as_record().is_some()))
                    .ok_or("edits is a list of {\"old\": text, \"new\": text}")?,
            )?
        } else {
            source
        };
        let width = Self::number(args, "width")?.unwrap_or(400.).round() as i64;
        let height = Self::number(args, "height")?.unwrap_or(700.).round() as i64;
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return Err("width and height must be between 1 and 4096".into());
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = std::env::temp_dir().join(format!(
            "loom-agent-render-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).map_err(|error| error.to_string())?;
        let cleanup = || {
            let _ = fs::remove_dir_all(&folder);
        };
        let source_path = folder.join("loom_agent_render.loom");
        let output = folder.join("render.png");
        if let Err(error) = fs::write(&source_path, source) {
            cleanup();
            return Err(error.to_string());
        }
        let mut scenario = Record::empty();
        scenario.set("width", Value::Int(width));
        scenario.set("height", Value::Int(height));
        for key in ["state", "actions", "theme"] {
            if args.contains(key) {
                scenario.set(key, args.field(key).clone());
            }
        }
        if let Err(error) = fs::write(
            source_path.with_extension("mock.json"),
            crate::protocol::encode(&Value::Record(scenario)),
        ) {
            cleanup();
            return Err(error.to_string());
        }
        let mut command = vec![
            source_path.to_string_lossy().into_owned(),
            output.to_string_lossy().into_owned(),
            "--json".into(),
            "--tree".into(),
        ];
        if let Some(root) = &self.config.root {
            command.extend(["--repo".into(), root.to_string_lossy().into_owned()]);
        }
        if let Some(profile) = self.config.profile_inputs.first().and_then(|path| path.parent()) {
            command.extend(["--profile".into(), profile.to_string_lossy().into_owned()]);
        }
        let started = std::time::Instant::now();
        let text = match render(&command) {
            Ok(text) => text,
            Err(error) => {
                cleanup();
                return Err(error);
            }
        };
        let parsed = json::parse(&text).ok_or_else(|| {
            cleanup();
            "render returned invalid JSON".to_owned()
        })?;
        let png = parsed.field("png").as_str().map(PathBuf::from).ok_or_else(|| {
            cleanup();
            "render returned no PNG".to_owned()
        })?;
        let bytes = match fs::read(&png) {
            Ok(bytes) => bytes,
            Err(error) => {
                cleanup();
                return Err(error.to_string());
            }
        };
        if bytes.len() > 8 << 20 {
            cleanup();
            return Err("Reduce the render size".into());
        }
        let tree = fs::read_to_string(output.with_added_extension("json"))
            .ok()
            .and_then(|text| json::parse(&text));
        cleanup();
        let mut result = Record::empty();
        result.set(
            "images",
            Value::list(vec![object([("base64", Value::string(&base64(&bytes)))])]),
        );
        if let Some(tree) = tree {
            result.set("tree", tree);
        }
        result.set("events", Value::list(vec![]));
        result.set("skippedActions", Value::list(vec![]));
        result.set(
            "timings",
            object([(
                "renderMs",
                Value::Double((started.elapsed().as_secs_f64() * 10_000.).round() / 10.),
            )]),
        );
        for key in ["width", "height", "scenario", "theme"] {
            if parsed.contains(key) {
                result.set(key, parsed.field(key).clone());
            }
        }
        Ok(Value::Record(result))
    }

    fn dispatch(mut self, name: &str, args: &Value) -> Result<Value> {
        match name {
            "loom_docs" => self.docs(args),
            "loom_strings" => {
                let query = required(args, "query")?;
                let limit = args.integer("limit").unwrap_or(20).clamp(0, 1000000) as usize;
                let found = find::matching(query, &self.config.env.strings, limit);
                Ok(object([(
                    "strings",
                    Value::list(
                        found
                            .into_iter()
                            .map(|(k, v)| {
                                object([("key", Value::string(k)), ("text", Value::string(v))])
                            })
                            .collect(),
                    ),
                )]))
            }
            "loom_list_screens" => {
                let mut all = self
                    .bundled
                    .keys()
                    .chain(self.changes.keys())
                    .collect::<Vec<_>>();
                all.sort_unstable();
                all.dedup();
                Ok(object([(
                    "screens",
                    Value::list(
                        all.into_iter()
                            .map(|id| {
                                object([
                                    ("id", Value::string(id)),
                                    (
                                        "origin",
                                        Value::string(if self.changes.contains_key(id) {
                                            "override"
                                        } else {
                                            "bundled"
                                        }),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                )]))
            }
            "loom_read_screen" => {
                let id = self.id(args)?;
                let source = self.source(id)?;
                let contract = self
                    .baseline(id)
                    .map(|d| {
                        d.state
                            .into_iter()
                            .map(|(name, initial)| {
                                object([("name", Value::string(&name)), ("initial", initial)])
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(object([
                    ("id", Value::string(id)),
                    ("source", Value::string(&source)),
                    ("contract", Value::list(contract)),
                ]))
            }
            "loom_read_components" => {
                let source = self.components();
                let user: BTreeMap<_, _> = constants(&source).collect();
                let prelude = self.config.prelude.as_ref().map_or("", |(_, s)| s.as_str());
                let items = constants(prelude)
                    .map(|(k, v)| {
                        let mut e = Record::empty();
                        e.set("name", Value::string(k));
                        e.set("value", Value::string(v));
                        if let Some(text) = user.get(k) {
                            e.set("user", Value::string(text))
                        }
                        Value::Record(e)
                    })
                    .collect();
                Ok(object([
                    ("source", Value::string(&source)),
                    ("constants", Value::list(items)),
                ]))
            }
            "loom_check" => {
                let fix = matches!(args.field("fix"), Value::Bool(true));
                if args.contains("edits") {
                    self.check(Some(self.id(args)?), Some(&self.patch(args)?), fix)
                } else {
                    self.check(args.string("id"), args.string("source"), fix)
                }
            }
            "loom_graph" => self.graph(args),
            "loom_write_screen" | "loom_edit_screen" => self.write(name, args),
            "loom_revert_screen" => self.revert(self.id(args)?),
            "loom_write_components" => self.write_components(args),
            "loom_revert_components" => self.revert(crate::overrides::history::COMPONENTS_ID),
            "loom_history" => self.history(args),
            "loom_undo" | "loom_redo" | "loom_goto" => self.step(name, args),
            "loom_version" => Ok(self.version()),
            "loom_pending_changes" => self.pending(args),
            "loom_diff" => self.diff(args),
            "loom_contract_test" => self.contract_test(args),
            "loom_ast" => {
                let ops = args.field("edits").as_list();
                if !ops.is_some_and(|l| {
                    l.iter().all(|e| {
                        e.string("op").is_some()
                            && e.as_record()
                                .is_some_and(|r| r.values().iter().all(|v| v.as_str().is_some()))
                    })
                }) {
                    return Err("Expected structural operations".into());
                }
                self.write("loom_edit_screen", args)
            }
            "loom_task" => {
                let file = self.file(args)?.to_owned();
                let id = required(args, "screen")?;
                let error = self.use_screen_components().err();
                let (mut result, accepted) =
                    task::tool_with_source(id, &file, &self.config.env, args, error)?;
                if let Some((original, best)) = accepted
                    && !matches!(args.field("dry_run"), Value::Bool(true))
                {
                    if self.source(id).ok().as_deref() != Some(original.as_str()) {
                        return Err("Screen changed during task".into());
                    }
                    self.install(id, &best, required(args, "goal")?)?;
                    let diff = result
                        .get("diff")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    result = result.merging(&self.applied(id, &diff));
                    result.set("installed", Value::Bool(true));
                }
                Ok(Value::Record(result))
            }
            "loom_budget" | "loom_query" | "loom_tree" | "loom_why" => self.inspect(name, args),
            _ => {
                let tools = specs();
                let names = tools
                    .iter()
                    .filter_map(|t| t.string("name"))
                    .collect::<Vec<_>>();
                if names.contains(&name) {
                    Err(format!("{name} is unavailable on this host"))
                } else {
                    Err(format!("unknown tool {name}; tools: {}", names.join(", ")))
                }
            }
        }
    }
}

pub(crate) fn command_with_captures(
    cmd: &str,
    args: &[String],
    mut previews: impl FnMut(&[String]) -> Result<String>,
    mut shot: impl FnMut(&[String]) -> Result<String>,
) -> Result<(String, bool)> {
    let parsed = Arguments::parse(
        cmd,
        args,
        &[
            "--repo",
            "--overrides",
            "--profile",
            "--prelude",
            "--library",
        ],
        &[],
    )?;
    parsed.require(cmd, if cmd == "tools" { 0..=0 } else { 1..=2 })?;
    let config = parsed.runtime_environment()?;
    if cmd == "tools" {
        let mut extra = String::new();
        if let Some(p) = &config.profile
            && !p.docs.is_empty()
        {
            let topics = p
                .docs
                .iter()
                .map(|(topic, page)| {
                    if let Some(title) = page.lines().find_map(|s| s.strip_prefix("# ")) {
                        format!("{topic} ({title})")
                    } else {
                        topic.to_string()
                    }
                })
                .collect::<Vec<_>>();
            extra = format!(" Host topics: {}.", topics.join(", "));
        }
        return Ok((pretty(&schemas(&extra)), true));
    }
    let name = parsed.words[0];
    let raw = parsed.words.get(1).copied().unwrap_or("{}");
    let result = (|| {
        let args = (raw.len() <= 1 << 20)
            .then(|| json::read(raw.as_bytes(), 32768, 24, false))
            .flatten()
            .filter(|v| v.as_record().is_some())
            .ok_or("arguments must be a JSON object")?;
        let overrides = parsed
            .values
            .get("--overrides")
            .map(PathBuf::from)
            .unwrap_or_else(folder);
        let mut changes = Screens::new();
        let mut bundled = Screens::new();
        if !matches!(
            name,
            "loom_docs"
                | "loom_strings"
                | "loom_version"
                | "loom_pending_changes"
                | "loom_read_components"
        ) {
            if let Some(root) = config.root.as_deref() {
                bundled = files::screens(root, true)
            }
            if let Ok(entries) = fs::read_dir(&overrides) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|ext| ext == "loom")
                        && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                        && files::valid_id(id)
                        && !path.is_symlink()
                    {
                        changes.insert(id.to_owned(), path);
                    }
                }
            }
        }
        let mut host = Host {
            config,
            overrides,
            changes,
            bundled,
        };
        if let Some(folder) = host.theme_directory() {
            host.config.env.themes = crate::theme_export::themes(&folder).into();
        }
        let themes = host.config.env.themes.clone();
        let shown = |is_dark| match name {
            "loom_budget" => None,
            "loom_task" => themes.iter().find(|(_, theme)| theme.is_dark == is_dark),
            _ => themes.first(),
        };
        host.config.env.themes = [("light", false), ("dark", true)]
            .into_iter()
            .filter_map(|(name, is_dark)| Some((name.to_owned(), shown(is_dark)?.1.clone())))
            .collect();
        if name == "loom_previews" {
            host.previews(&args, &mut previews)
        } else if name == "loom_render" {
            host.render(&args, &mut shot)
        } else {
            host.dispatch(name, &args)
        }
    })();
    let ok = result.is_ok();
    let mut out = match result {
        Ok(Value::Record(fields)) => fields,
        Ok(_) => Record::empty(),
        Err(error) => {
            let mut fields = Record::empty();
            fields.set("error", Value::string(&error));
            fields
        }
    };
    out.set("ok", Value::Bool(ok));
    Ok((pretty(&Value::Record(out)), ok))
}

pub fn command(cmd: &str, args: &[String]) -> Result<(String, bool)> {
    command_with_preview(cmd, args, |_| {
        Err("loom_previews requires the desktop-tools build of loom-tools".into())
    })
}

pub fn command_with_preview(
    cmd: &str,
    args: &[String],
    previews: impl FnMut(&[String]) -> Result<String>,
) -> Result<(String, bool)> {
    command_with_captures(cmd, args, previews, crate::runner::shot::command)
}

#[cfg(test)]
mod tests;
