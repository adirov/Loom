pub mod ast;
pub mod bench;
mod commands;
pub mod contracts;
pub mod drive;
pub mod profile;
pub mod expression;
mod lookup;
mod mocks;
pub mod preview;
mod screen;
pub mod strings;
mod values;
mod viewport;

use crate::{
    Value,
    check::Environment,
    files,
    fixture::{self, Block},
    protocol::{encode, object},
    scenario::Scenarios,
};
use loom_compiler::{Document, Options, libraries::Libraries};
use screen::Screen;
use std::{
    fs,
    path::{Path, PathBuf},
};

type Functions = std::collections::BTreeMap<String, loom_compiler::DocumentFunction>;

pub struct Test {
    file: String,
    name: String,
    scenario: Option<String>,
    line: u32,
    error: Option<String>,
}

pub struct Report(pub Vec<Test>);

impl Report {
    pub fn failed(&self) -> usize {
        self.0.iter().filter(|t| t.error.is_some()).count()
    }
    pub fn summary(&self) -> String {
        let failed = self.failed();
        let mut lines = vec![format!("{} passed, {failed} failed", self.0.len() - failed)];
        for test in &self.0 {
            if let Some(e) = &test.error {
                lines.push(format!("{}:{} {}: {e}", test.file, test.line, test.name))
            }
        }
        lines.join("\n")
    }
    pub fn json(&self) -> String {
        let failed = self.failed();
        let tests = self
            .0
            .iter()
            .map(|test| {
                let mut data = object([
                    ("file", Value::string(&test.file)),
                    ("name", Value::string(&test.name)),
                    ("line", Value::Int(test.line.into())),
                ]);
                if let Value::Record(r) = &mut data {
                    if let Some(s) = &test.scenario {
                        r.set("scenario", Value::string(s))
                    }
                    if let Some(e) = &test.error {
                        r.set("error", Value::string(e))
                    }
                }
                data
            })
            .collect();
        encode(&object([
            ("ok", Value::Bool(failed == 0)),
            ("passed", Value::Int((self.0.len() - failed) as i64)),
            ("failed", Value::Int(failed as i64)),
            ("tests", Value::list(tests)),
        ]))
    }
}

fn test_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.exists() {
        return Err(format!("file not found: {}", path.display()));
    }
    let is_test = |p: &Path| p.to_string_lossy().ends_with(".test.loom");
    if path.is_file() {
        let test = if is_test(path) {
            path.to_owned()
        } else {
            path.with_extension("test.loom")
        };
        return if test.exists() {
            Ok(vec![test])
        } else {
            Err(format!("missing test file: {}", test.display()))
        };
    }
    let mut tests = match crate::check::input_files(path) {
        Ok(files) => files,
        Err(e) if e.starts_with("no Loom sources") => vec![],
        Err(e) => return Err(e),
    };
    tests.retain(|p| is_test(p));
    if tests.is_empty() {
        return Err(format!("no .test.loom files in {}", path.display()));
    }
    Ok(tests)
}

struct Prepared<'a> {
    sites: Vec<Option<Value>>,
    compiled: Document,
    functions: Functions,
    strings: Vec<(&'a str, &'a str)>,
    bytes: Vec<u8>,
    registry: &'a Libraries,
    trust: loom_compiler::Trust,
}

impl Prepared<'_> {
    fn execute(&self, block: Block, scenarios: &Scenarios, test: &mut Test) -> Result<(), String> {
        let mut steps = block.steps.as_slice();
        if let Some(step) = steps
            .first()
            .filter(|s| matches!(s.name.as_str(), "scenario" | "fixture"))
        {
            test.line = step.line;
            let args = commands::Args::read(step, &expression::Constant)?;
            test.scenario = Some(args.string(0)?.into());
            args.validate(1, &[])?;
            steps = &steps[1..];
        }
        let scenario = scenarios.resolve(test.scenario.as_deref().unwrap_or("default"))?;
        scenario.validate(&self.compiled, self.registry)?;
        Screen::run(self, scenario, |screen| {
            for action in &scenario.actions {
                screen.action(action)?
            }
            for step in steps {
                test.line = step.line;
                screen.command(step)?
            }
            Ok(())
        })
    }
}

fn run_file(
    file: &Path,
    env: &Environment,
    filter: Option<&str>,
    selected: Option<&str>,
    report: &mut Report,
) -> Result<(), (u32, String)> {
    let read = |p: &Path| fs::read_to_string(p).map_err(|e| (1, e.to_string()));
    let source = read(file)?;
    let mut blocks = fixture::parse(source.trim_start_matches('\u{feff}'), "test")
        .map_err(|e| (e.line, e.to_string()))?;
    if blocks.is_empty() {
        return Err((1, "expected at least one test".into()));
    }
    if let Some(filter) = filter {
        let lower = filter.to_lowercase();
        blocks.retain(|b| b.name.to_lowercase().contains(&lower))
    }
    if blocks.is_empty() {
        return Ok(());
    }
    let screen = file.with_extension("").with_extension("loom");
    let source = read(&screen)?;
    let text = source.trim_start_matches('\u{feff}');
    let root = files::module_root(&screen);
    let resolve = |name: &str, from: Option<&str>| env.resolve(root, name, from);
    let libraries = registry(&screen, env).map_err(|e| (1, e))?;
    let registry = libraries.as_ref();
    let options = Options {
        libraries: registry,
        trust: env.trust,
        prelude: env.prelude.as_ref(),
        resolver: Some(&resolve),
        source_id: screen.to_str(),
        lints: false,
        pixels: false,
    };
    let resource = |name: &str| files::text_resource(&screen, name);
    let compile = |source: &str| {
        loom_compiler::compile_with_source_map(source, &options, Some(&resource), false)
            .map(|(compiled, _)| compiled)
    };
    let mut result = compile(text);
    if result
        .as_ref()
        .is_err_and(|e| e.message == "no views" && e.file.is_none())
        && files::is_module(text)
    {
        result = compile(&format!("{text}\nSpacer()\n"));
    }
    let compiled = match result {
        Ok(c) => c,
        Err(e) => {
            report.0.push(Test {
                file: e
                    .file
                    .unwrap_or_else(|| screen.to_string_lossy().into_owned()),
                name: format!(
                    "{} did not run, the screen does not compile",
                    file.file_name().unwrap().to_string_lossy()
                ),
                line: e.line,
                scenario: selected.map(str::to_owned),
                error: Some(e.message),
            });
            return Ok(());
        }
    };
    let scenarios = Scenarios::load(&screen).map_err(|s| (1, s))?;
    let prepared = prepare(
        compiled.document,
        registry,
        env,
        compiled.document_functions,
    )
    .map_err(|e| (1, e))?;
    for block in blocks {
        let mut test = Test {
            file: file.to_string_lossy().into_owned(),
            name: block.name.clone(),
            scenario: selected.map(str::to_owned),
            line: block.line,
            error: None,
        };
        test.error = prepared.execute(block, &scenarios, &mut test).err();
        report.0.push(test)
    }
    Ok(())
}

pub fn run(
    path: &Path,
    env: &Environment,
    filter: Option<&str>,
    selected: Option<&str>,
) -> Result<Report, String> {
    let mut report = Report(vec![]);
    for file in test_files(path)? {
        if let Err((line, e)) = run_file(&file, env, filter, selected, &mut report) {
            report.0.push(Test {
                file: file.to_string_lossy().into_owned(),
                name: file
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                scenario: selected.map(str::to_owned),
                line,
                error: Some(e),
            })
        }
    }
    if report.0.is_empty() {
        return Err(format!(
            "no tests matched {}",
            filter.unwrap_or("the selection")
        ));
    }
    Ok(report)
}

fn compiled<'a>(
    file: &Path,
    source: &str,
    env: &'a Environment,
    symbols: bool,
) -> Result<(loom_compiler::Compiled, std::borrow::Cow<'a, Libraries>), String> {
    let root = files::module_root(file);
    let resolve = |name: &str, from: Option<&str>| env.resolve(root, name, from);
    let libraries = registry(file, env)?;
    let options = Options {
        libraries: &libraries,
        trust: env.trust,
        prelude: env.prelude.as_ref(),
        resolver: Some(&resolve),
        source_id: file.to_str(),
        lints: false,
        pixels: false,
    };
    let source = source.trim_start_matches('\u{feff}');
    let compiled = if symbols {
        files::compile_symbols(file, source, &options)
    } else {
        files::compile_file(source, &options, false)
    };
    Ok((compiled.map_err(|e| e.to_string())?, libraries))
}

fn registry<'a>(
    screen: &Path,
    env: &'a Environment,
) -> Result<std::borrow::Cow<'a, Libraries>, String> {
    use std::borrow::Cow;
    let manifest = screen.with_extension("libraries.json");
    if manifest.exists() {
        let library = crate::profile::library(&manifest)?;
        if !env.libraries.has_library(&library.name) {
            let mut local = env.libraries.clone();
            local.declare(library);
            return Ok(Cow::Owned(local));
        }
    }
    Ok(Cow::Borrowed(&env.libraries))
}
fn prepare<'a>(
    doc: Document,
    registry: &'a Libraries,
    env: &'a Environment,
    functions: Functions,
) -> Result<Prepared<'a>, String> {
    let bytes = doc.encoded().map_err(str::to_string)?;
    let mut strings = Vec::new();
    if !env.strings.is_empty() {
        use loom_runtime::{binary::DecodeProfile, document::decode, model::StringId};
        if let Ok(decoded) = decode(&bytes, DecodeProfile::Bundled) {
            let mut seen = std::collections::HashSet::new();
            for index in 0.. {
                let Some(key) = decoded.constants.string(StringId(index)) else {
                    break;
                };
                if !key.contains('.') && !env.strings.contains_key(key) {
                    continue;
                }
                let mut add = |key: &str| {
                    if let Some((name, value)) = env.strings.get_key_value(key)
                        && seen.insert(name.as_str())
                    {
                        strings.push((name.as_str(), value.as_str()))
                    }
                };
                add(key);
                if !env.strings.contains_key(key) || key.ends_with("_other") {
                    let base = key.strip_suffix("_other").unwrap_or(key);
                    add(&format!("{base}_one"));
                    add(&format!("{base}_other"));
                }
            }
        }
    }
    Ok(Prepared {
        sites: vec![],
        strings,
        bytes,
        compiled: doc,
        functions,
        registry,
        trust: env.trust,
    })
}
pub mod graph;
