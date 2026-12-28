//! Runs one script of file events through the Rust live registry and prints what the host can see after each
//! step, in the format of `proof/live/registry.swift`. Usage: live_dump <script> <empty root directory>

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use loom_tools::live::{CompileFailure, Compiler, LiveRegistry, Options, Resolver, Subscription};

/// Fails on `FAIL` and on a source with no `Text(` view, resolves `import "path"` lines through the resolver, and answers the source and the
/// modules it read as the document, so equal inputs give equal bytes.
struct Fake;

impl Compiler for Fake {
    fn compile(
        &mut self,
        source: &str,
        _id: &str,
        _prelude: &str,
        _libraries: &[u8],
        _in_process: bool,
        modules: &mut Resolver,
    ) -> Result<Vec<u8>, CompileFailure> {
        let fail = |message: String| CompileFailure {
            message,
            transient: false,
        };
        let mut document = Vec::new();
        for line in source.lines() {
            if let Some(path) = line
                .strip_prefix("import \"")
                .and_then(|rest| rest.strip_suffix('"'))
            {
                let module = modules(path, None).map_err(fail)?;
                if module.text.contains("FAIL") {
                    return Err(fail("module".into()));
                }
                document.extend(module.text.bytes());
            }
        }
        // A file without a view, like a module compiled as a screen, is an error: "no views".
        if source.contains("FAIL") || !source.contains("Text(") {
            return Err(fail("source".into()));
        }
        document.extend(source.bytes());
        Ok(document)
    }
}

fn unhex(text: &str) -> Vec<u8> {
    if text == "-" {
        return Vec::new();
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn hex(text: &str) -> String {
    if text.is_empty() {
        return "-".into();
    }
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let script = fs::read_to_string(&arguments[1]).unwrap();
    let base = PathBuf::from(&arguments[2]);
    fs::create_dir_all(base.join("packages/App/Sources/App")).unwrap();
    let languages = ["en", "ru"];
    let screens = ["home", "chat", "list", "a.b"];
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let counts = Rc::new(RefCell::new(BTreeMap::<String, u32>::new()));
    let mut subscriptions: BTreeMap<String, Subscription> = BTreeMap::new();

    let file = {
        let base = base.clone();
        move |relative: &str| base.join(relative)
    };
    let options = Options {
        prelude: String::new(),
        prelude_path: Some("Resources/prelude.loom".into()),
        prelude_families_path: Some("Resources/families".into()),
        libraries: b"standard".to_vec(),
        libraries_path: Some("libraries.json".into()),
        read_prelude: Box::new({
            let file = file.clone();
            move || fs::read_to_string(file("Resources/prelude.loom")).ok()
        }),
        read_libraries: Box::new({
            let file = file.clone();
            move || fs::read(file("libraries.json")).ok()
        }),
        read_strings: Box::new({
            let file = file.clone();
            move || {
                let mut strings = BTreeMap::new();
                for language in languages {
                    let Ok(text) = fs::read_to_string(file(&format!(
                        "Localizations/{language}.lproj/Localizable.strings"
                    ))) else {
                        continue;
                    };
                    let mut table = BTreeMap::new();
                    for line in text.split('\n').filter(|line| !line.is_empty()) {
                        if let Some((key, value)) = line.split_once('=') {
                            table.insert(key.to_string(), value.to_string());
                        }
                    }
                    strings.insert(language.to_string(), table);
                }
                Some(strings)
            }
        }),
        source_directories: vec!["packages".into()],
        localization_directory: Some("Localizations".into()),
        theme_override_path: Some("theme.json".into()),
        debounce: Duration::from_millis(300),
        longest_delay: Duration::from_secs(1),
        baseline_check: None,
    };
    let mut registry = LiveRegistry::new(&base, options, Fake);
    let mut clock = Duration::from_secs(10);
    // The Swift registry polls the files on hosts without file events, as often as it can, so a file it has
    // not looked at yet is reported the first time it does. The script does the same after every step.
    macro_rules! settle {
        () => {{
            // A compile can change what there is to poll (a source that imports modules makes its directory
            // polled), so the polling goes on until a pass reports nothing.
            for _ in 0..8 {
                registry.poll(clock);
                if registry.next_flush().is_none() {
                    break;
                }
                clock += Duration::from_secs(10);
                registry.run_due(clock);
            }
        }};
    }
    settle!();
    let relative = |path: Option<&str>, root: &str| match path {
        None => "-".to_string(),
        Some(path) => path
            .strip_prefix(&format!("{root}/"))
            .unwrap_or(path)
            .to_string(),
    };
    let root = registry.root().to_string_lossy().into_owned();
    let mut step = 0;
    for line in script.lines().filter(|line| !line.is_empty()) {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "W" => {
                let target = file(words[1]);
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::write(target, unhex(words[2])).unwrap();
            }
            "D" => {
                let _ = fs::remove_file(file(words[1]));
                let _ = fs::remove_dir(file(words[1]));
            }
            "SUB" => {
                let id = words[1].to_string();
                let (log, counts) = (log.clone(), counts.clone());
                let name = id.clone();
                let subscription = registry.revisions.subscribe(&id, {
                    move || {
                        *counts.borrow_mut().entry(name.clone()).or_default() += 1;
                        log.borrow_mut().push(name.clone());
                    }
                });
                subscriptions.insert(id, subscription);
                settle!();
            }
            "UNSUB" => {
                subscriptions.remove(words[1]);
                settle!();
            }
            "REG" => {
                registry.register(words[1], &file(words[2]));
                settle!();
            }
            "E" => {
                let paths: Vec<String> = words[2..]
                    .iter()
                    .map(|path| format!("{root}/{path}"))
                    .collect();
                registry.deliver(&paths, words[1] == "1", clock);
                settle!();
            }
            "DUMP" => {
                step += 1;
                println!("step {step} {}", words[1..].join(" "));
                let order = std::mem::take(&mut *log.borrow_mut());
                println!(
                    " order {}",
                    if order.is_empty() {
                        "-".to_string()
                    } else {
                        order.join(" ")
                    }
                );
                let notes: Vec<String> = counts
                    .borrow()
                    .iter()
                    .map(|(id, count)| format!("{id}={count}"))
                    .collect();
                println!(" notes {}", notes.join(" "));
                let each = |body: &dyn Fn(&str) -> String| {
                    screens
                        .iter()
                        .map(|id| body(id))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                println!(
                    " compiles {}",
                    each(&|id| format!("{id}={}", registry.compilations(id)))
                );
                println!(
                    " snaps {}",
                    each(&|id| match registry.revisions.snapshot(id) {
                        Some(snapshot) =>
                            format!("{id}:{}:{}", snapshot.revision, snapshot.has_document()),
                        None => format!("{id}:-"),
                    })
                );
                println!(" prelude {}", hex(registry.prelude()));
                println!(" libraries {}", registry.declarations_changed());
                println!(
                    " paths {}",
                    each(&|id| format!("{id}={}", relative(registry.source_url(id), &root)))
                );
                println!(
                    " mocks {}",
                    each(&|id| format!(
                        "{id}={}",
                        relative(
                            registry
                                .mock_url(id)
                                .map(|path| path.to_string_lossy().into_owned())
                                .as_deref(),
                            &root
                        )
                    ))
                );
                println!(
                    " sources {}",
                    each(&|id| format!(
                        "{id}={}",
                        hex(&registry.checkout_source(id).unwrap_or_default())
                    ))
                );
                println!(" open {}", registry.open_screen_ids().join(","));
                let strings: Vec<String> = languages
                    .iter()
                    .map(|language| {
                        let mut keys = registry.localization_keys(language);
                        keys.sort();
                        let keys: Vec<String> = keys
                            .iter()
                            .map(|key| {
                                format!(
                                    "{key}:{}",
                                    registry.localized(key, language).unwrap_or("-")
                                )
                            })
                            .collect();
                        format!("{language}={}", keys.join(","))
                    })
                    .collect();
                println!(" strings {}", strings.join(" "));
            }
            other => panic!("unknown command {other}"),
        }
    }
}
