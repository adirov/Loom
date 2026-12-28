//! Runs the scripts of `proof/resolver.py` through the Rust screen resolver and prints what the host can see
//! after each step, in the format of `proof/resolver/main.swift` (which runs the real Swift resolver).
//! Usage: resolver_dump <scripts> <empty root directory>

use loom_compiler::{Document, Trust, libraries::Libraries};
use loom_tools::overrides::{
    State, Versioning,
    checks::{LibraryCheck, ScreenContract, Sensitivity},
    loom_compiler_host::LoomCompiler,
    module_catalog::set_locked_screen,
    module_overrides::{Origin, ScreenResolver},
    record::sha256_hex,
    resolver::{PreludeLookup, Skin},
    signing::Signer,
};
use std::{cell::RefCell, collections::BTreeMap, fs, path::Path, path::PathBuf, rc::Rc};

type Resolver = ScreenResolver<LoomCompiler>;

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn opt(text: Option<String>) -> String {
    text.as_deref().map_or("nil".into(), hex)
}

fn unhex(text: &str) -> String {
    let bytes: Vec<u8> = (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

const LAB: &str = r#"{"name":"lab","summary":"Lab","binding":null,"functions":[
{"name":"lab.pay","parameters":["amount"],"optional":0,"kind":"action","access":"user","summary":"Pays","sensitive":"money"},
{"name":"lab.peek","parameters":[],"optional":0,"kind":"pure","access":"user","summary":"Peeks"},
{"name":"lab.secret","parameters":[],"optional":0,"kind":"pure","access":"user","summary":"Secret","sensitive":"secrets"},
{"name":"lab.root","parameters":[],"optional":0,"kind":"action","access":"app","summary":"Root"},
{"name":"lab.ask","parameters":["what"],"optional":0,"kind":"async","access":"user","summary":"Asks"},
{"name":"lab.askpay","parameters":["what"],"optional":0,"kind":"async","access":"user","summary":"Asks and pays","sensitive":"account"}]}"#;

fn compiler() -> LoomCompiler {
    let mut libraries = Libraries::standard();
    libraries.declare(loom_compiler::libraries::Library::from_json(LAB).unwrap());
    let sensitive = BTreeMap::from([
        ("lab.pay".to_owned(), Sensitivity::Money),
        ("lab.secret".to_owned(), Sensitivity::Secrets),
        ("lab.askpay".to_owned(), Sensitivity::Account),
    ]);
    LoomCompiler {
        libraries,
        sensitive,
    }
}

fn compile_with(source: &str, trust: Trust) -> Result<Document, String> {
    let libraries = compiler().libraries;
    loom_compiler::compile(
        source,
        &loom_compiler::Options {
            trust,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .map(|compiled| compiled.document)
    .map_err(|e| e.to_string())
}

fn compile(source: &str) -> Result<Document, String> {
    compile_with(source, Trust::User)
}

fn sha(document: &Document) -> String {
    sha256_hex(&document.encoded().unwrap())
}

struct Lookup {
    source: RefCell<Option<String>>,
    root: PathBuf,
    log: RefCell<Vec<String>>,
}

impl PreludeLookup<LoomCompiler> for Lookup {
    fn refuse(&self, id: &str) {
        self.log.borrow_mut().push(format!("refuse {id}"));
    }
    fn lookup(
        &self,
        id: &str,
        _: &Document,
        _: &Resolver,
        opening: bool,
    ) -> Option<(Document, Origin)> {
        self.log.borrow_mut().push(format!("ask {id} {opening}"));
        let source = self.source.borrow().clone()?;
        Some((
            compile(&source).ok()?,
            Origin::UserPrelude(self.root.clone()),
        ))
    }
}

fn dump(origin: &Origin, root: &Path) -> String {
    let rel = |path: &Path| match path.strip_prefix(root) {
        Ok(rest) if rest.as_os_str().is_empty() => String::new(),
        Ok(rest) => format!("/{}", rest.display()),
        Err(_) => path.display().to_string(),
    };
    match origin {
        Origin::Bundled => "bundled".into(),
        Origin::Skin => "skin".into(),
        Origin::Override(path) => format!("override {}", rel(path)),
        Origin::RejectedOverride(path, why) => format!("rejected {} {}", rel(path), hex(why)),
        Origin::UserPrelude(path) => format!("prelude {}", rel(path)),
        Origin::UserPreludeFallback(path, why) => format!("fallback {} {}", rel(path), hex(why)),
    }
}

fn tree(directory: &Path) -> String {
    let mut names: Vec<String> = fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    // A record carries the time it was written (the real resolver reads the clock): its fields are compared as `rec=`.
    names.retain(|name| !name.ends_with(".record") && !name.ends_with(".record.sig"));
    names.sort();
    names
        .iter()
        .map(|name| {
            let data = fs::read(directory.join(name)).unwrap_or_default();
            format!("{}:{}", hex(name), sha256_hex(&data))
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn dump_record(record: Option<loom_tools::overrides::OverrideRecord>) -> String {
    match record {
        None => "nil".into(),
        Some(r) => format!(
            "{}/{}/{}/{}/{}",
            r.state.raw_value(),
            hex(&r.request),
            r.base_source,
            r.source,
            r.base.map_or("-".into(), |b| b.summary())
        ),
    }
}

type Step = BTreeMap<String, String>;

fn run(script: &[Step], root: &Path) -> Vec<String> {
    let overrides = root.join("overrides");
    fs::create_dir_all(&overrides).unwrap();
    let mut config: BTreeMap<String, String> = BTreeMap::new();
    let lookup = Rc::new(Lookup {
        source: RefCell::new(None),
        root: root.to_path_buf(),
        log: RefCell::new(Vec::new()),
    });
    let screen = Rc::new(RefCell::new("1".to_owned()));
    let mut locked_ids: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    for (number, step) in script.iter().enumerate() {
        let flag = |config: &BTreeMap<String, String>, key: &str, fallback: bool| {
            config.get(key).map_or(fallback, |v| v == "true")
        };
        let key: Vec<u8> = (0..32u8).collect();
        let signer_on = flag(&config, "key", true);
        let signer = Rc::new(Signer::new(move || signer_on.then(|| key.clone())));
        let mut resolver = ScreenResolver::new(
            Some(overrides.clone()),
            config.get("prelude").map(String::as_str),
            Some(signer),
            flag(&config, "require", true),
            compiler(),
        );
        resolver.prelude_lookup = Some(lookup.clone());
        resolver.override_trust = if config.get("trust").map(String::as_str) == Some("app") {
            Trust::App
        } else {
            Trust::User
        };
        resolver.grants_app_access = flag(&config, "grants", false);
        if flag(&config, "versioning", false) {
            let mut versioning = Versioning::new("beta", "100", "abi");
            let shown = screen.clone();
            versioning.screen = Rc::new(move |_| shown.borrow().clone());
            resolver.versioning = Some(versioning);
        }
        let ids = locked_ids.clone();
        if ids.is_empty() {
            resolver.locked_screen = None;
            set_locked_screen(None);
        } else {
            let again = ids.clone();
            resolver.locked_screen = Some(Rc::new(move |id: &str| ids.contains(&id.to_owned())));
            set_locked_screen(Some(std::sync::Arc::new(move |id: &str| {
                again.contains(&id.to_owned())
            })));
        }
        if flag(&config, "skin", false) {
            let replacement = config
                .get("skin_replacement")
                .and_then(|source| compile(source).ok());
            let protected: Vec<String> = config
                .get("skin_protected")
                .map(|v| {
                    v.split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let (locked, failed) = (
                flag(&config, "skin_locked", false),
                flag(&config, "skin_failed", false),
            );
            let skin = Skin {
                prelude: Some("a".into()),
                protected_prelude: flag(&config, "skin_protectedPrelude", false)
                    .then(|| "b".to_owned()),
                source: root.join("ocean.skin"),
                is_locked: Rc::new(move |_| locked),
                is_protected: Rc::new(move |id| protected.contains(&id.to_owned())),
                replacement: Rc::new(move |_| replacement.clone()),
                failed: Rc::new(move |_| failed),
                official: flag(&config, "skin_official", false),
            };
            resolver.active_skin = Some(Rc::new(move || Some(skin.clone())));
        }
        resolver.folder.now = Some(Rc::new(|| 1_700_000_000.0));
        resolver.sync_folder();
        let id = step.get("id").map_or("news", String::as_str);
        let get = |key: &str| step.get(key).map(String::as_str);
        let kind = step["k"].as_str();
        let ok = |result: Result<(), String>| match result {
            Ok(()) => "ok".to_owned(),
            Err(message) => format!("err {}", hex(&message)),
        };
        let line = match kind {
            "cfg" => {
                for (key, value) in step.iter().filter(|(k, _)| *k != "k") {
                    match key.as_str() {
                        "screen" => *screen.borrow_mut() = value.clone(),
                        "locked" => {
                            locked_ids = value
                                .split(',')
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect()
                        }
                        "lookup" => *lookup.source.borrow_mut() = Some(value.clone()),
                        "nolookup" => *lookup.source.borrow_mut() = None,
                        _ => {
                            config.insert(key.clone(), value.clone());
                        }
                    }
                }
                "cfg".to_owned()
            }
            "write" => ok(resolver
                .folder
                .write_override(
                    id,
                    get("source").unwrap(),
                    get("request").unwrap_or(""),
                    get("base"),
                    State::Current,
                )
                .map_err(|e| e.to_string())),
            "binary" => ok(resolver.write_override_binary(id, &[1])),
            "raw" => {
                let hexed = get("hex").unwrap();
                let bytes: Vec<u8> = (0..hexed.len() / 2)
                    .map(|i| u8::from_str_radix(&hexed[2 * i..2 * i + 2], 16).unwrap())
                    .collect();
                let _ = fs::write(overrides.join(get("name").unwrap()), bytes);
                "raw".into()
            }
            "remove" => {
                let _ = fs::remove_file(overrides.join(get("name").unwrap()));
                "remove".into()
            }
            "removeOverride" => ok(resolver
                .folder
                .remove_override(id)
                .map_err(|e| e.to_string())),
            "resolve" => {
                let bundled = compile(get("bundled").unwrap()).unwrap();
                let (document, origin) = resolver.resolve(id, &bundled);
                format!(
                    "{} doc={} outdated={} user={}",
                    dump(&origin, root),
                    sha(&document),
                    origin.is_outdated(),
                    origin.is_user_change()
                )
            }
            "validate" => {
                let bundled = compile(get("bundled").unwrap()).unwrap();
                opt(resolver.validate(id, get("source").unwrap(), &bundled))
            }
            "active" => opt(resolver.active_override_source(id)),
            "problem" => {
                let data = fs::read(overrides.join(format!("{id}.loom"))).unwrap_or_default();
                opt(resolver.version_problem(id, &data))
            }
            "refusal" => {
                let bundled = compile(get("bundled").unwrap()).unwrap();
                let skin = resolver.active_skin.as_ref().and_then(|skin| skin());
                format!(
                    "change={} skin={} locked={}",
                    opt(resolver.change_refusal(id, Some(&bundled))),
                    skin.map_or("-".into(), |skin| opt(resolver.skin_refusal(
                        id,
                        Some(&bundled),
                        &skin
                    ))),
                    resolver.is_locked(id)
                )
            }
            "components" => {
                if let Some(source) = get("source") {
                    let _ = resolver.folder.write_components(source);
                }
                format!(
                    "effective={} problem={} user={}",
                    opt(resolver.effective_prelude()),
                    opt(resolver.components_problem()),
                    opt(resolver.user_components().and_then(|joined| {
                        let base = resolver.base_prelude().map(|b| format!("{b}\n"));
                        let base = base.as_deref().unwrap_or("");
                        joined.strip_prefix(base).map(str::to_owned)
                    }))
                )
            }
            "baseline" => {
                let file = root.join(get("file").unwrap());
                let _ = fs::create_dir_all(file.parent().unwrap());
                if let Some(text) = get("text") {
                    let _ = fs::write(&file, text);
                }
                match resolver.baseline_text(id, &file) {
                    Ok(text) => format!("ok {}", hex(&text)),
                    Err(message) => format!("err {}", hex(&message)),
                }
            }
            "violation" => match compile_with(get("source").unwrap(), Trust::App) {
                Ok(document) => {
                    let host = compiler();
                    let trust = match get("trust") {
                        Some("app") => Trust::App,
                        Some("user") => Trust::User,
                        _ => Trust::Untrusted,
                    };
                    opt(LibraryCheck {
                        libraries: &host.libraries,
                        sensitive: &host.sensitive,
                        refuses_sensitive: get("refuse") == Some("true"),
                    }
                    .violation(&document, trust))
                }
                Err(message) => format!("compile {}", hex(&message)),
            },
            "contract" => match (compile(get("a").unwrap()), compile(get("b").unwrap())) {
                (Ok(a), Ok(b)) => {
                    let (a, b) = (ScreenContract::new(&a), ScreenContract::new(&b));
                    format!("{} {}", a.accepts(&b), b.accepts(&a))
                }
                (Err(message), _) | (_, Err(message)) => format!("compile {}", hex(&message)),
            },
            _ => "unknown".into(),
        };
        lines.push(format!(
            "{number} {kind} {line} | rec={} tree={} log={}",
            dump_record(resolver.folder.record(id)),
            tree(&overrides),
            lookup.log.borrow().join(";")
        ));
    }
    lines
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let text = fs::read_to_string(&arguments[1]).unwrap();
    let root = fs::canonicalize(&arguments[2]).unwrap();
    let mut scripts: Vec<Vec<Step>> = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        if line == "script" {
            scripts.push(Vec::new());
            continue;
        }
        let mut parts = line.split(' ');
        let mut step = Step::new();
        step.insert("k".into(), parts.next().unwrap().into());
        for pair in parts {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if value != "-" {
                step.insert(key.into(), unhex(value));
            }
        }
        scripts.last_mut().unwrap().push(step);
    }
    for (index, script) in scripts.iter().enumerate() {
        println!("script {index}");
        let directory = root.join(index.to_string());
        for line in run(script, &directory) {
            println!("{line}");
        }
    }
}
