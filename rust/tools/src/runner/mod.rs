pub mod ast;
pub mod bench;
pub mod budget;
mod commands;
pub mod contracts;
pub mod drive;
pub mod profile;
pub mod run;
pub mod expression;
mod locale;
mod lookup;
mod mocks;
pub mod preview;
pub mod previews;
mod screen;
pub mod shot;
pub mod strings;
pub mod values;
mod viewport;

use crate::{
    Value,
    check::Environment,
    elements::query::contains_case_insensitive,
    files,
    fixture::{self, Block},
    protocol::{encode, object},
    scenario::{Scenario, Scenarios},
};
use loom_compiler::{Document, Options, libraries::Libraries};
use loom_runtime::environment::{Translations, asks_letters};
use screen::Screen;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
pub use viewport::{Fonts, LayoutHost};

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

#[derive(Clone, Default)]
struct Site {
    place: Option<Value>,
    components: Vec<Value>,
}
struct Prepared<'a> {
    sites: Vec<Site>,
    compiled: Document,
    functions: Functions,
    translations: Arc<Translations>,
    bytes: Vec<u8>,
    registry: &'a Libraries,
    trust: loom_compiler::Trust,
    fonts: Fonts,
    journal: Option<std::rc::Rc<run::Log>>,
    simulate_mocks: bool,
    observer: Option<screen::Observer>,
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
    runner: &Runner<'_>,
    filter: Option<&str>,
    selected: Option<&str>,
    report: &mut Report,
) -> Result<(), (u32, String)> {
    let env = runner.env;
    let read = |p: &Path| fs::read_to_string(p).map_err(|e| (1, e.to_string()));
    let source = read(file)?;
    let mut blocks = fixture::parse(source.trim_start_matches('\u{feff}'), "test")
        .map_err(|e| (e.line, e.to_string()))?;
    if blocks.is_empty() {
        return Err((1, "expected at least one test".into()));
    }
    if let Some(query) = filter.filter(|query| !query.is_empty()) {
        blocks.retain(|block| contains_case_insensitive(&block.name, query));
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
    let prepared = runner
        .prepare(compiled.document, registry, compiled.document_functions)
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
    let runner = Runner::new(env)?;
    for file in test_files(path)? {
        if let Err((line, e)) = run_file(&file, &runner, filter, selected, &mut report) {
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
    let libraries = registry(file, env)?;
    let compiled = compiled_with(file, source, env, &libraries, symbols)?;
    Ok((compiled, libraries))
}

fn compiled_with(
    file: &Path,
    source: &str,
    env: &Environment,
    libraries: &Libraries,
    symbols: bool,
) -> Result<loom_compiler::Compiled, String> {
    compiled_with_observer(file, source, env, libraries, symbols, &|_| {})
}

fn compiled_with_observer(
    file: &Path,
    source: &str,
    env: &Environment,
    libraries: &Libraries,
    symbols: bool,
    observe: &dyn Fn(&Path),
) -> Result<loom_compiler::Compiled, String> {
    let root = files::module_root(file);
    let resolve = |name: &str, from: Option<&str>| env.resolve_observing(root, name, from, observe);
    let options = Options {
        libraries,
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
    compiled.map_err(|e| e.to_string())
}

fn sites(compiled: &loom_compiler::Compiled, name: impl Fn(Option<&str>) -> String) -> Vec<Site> {
    const COMPONENTS: usize = 12;
    let mut sites = vec![Site::default(); compiled.document.nodes.len()];
    let Some(symbols) = &compiled.symbols else {
        return sites;
    };
    let place = |site: &loom_compiler::SourceSite| {
        let file = name(site.file.as_deref());
        format!("{file}:{}:{}", site.line, site.column)
    };
    for (&node, site) in &symbols.node_sites {
        sites[node as usize].place = Some(Value::string(&place(site)))
    }
    let call = |index: i32| symbols.calls.get(usize::try_from(index).ok()?);
    for (&node, &index) in &symbols.node_calls {
        sites[node as usize].components = std::iter::successors(call(index), |c| call(c.parent?))
            .take(COMPONENTS)
            .map(|c| Value::string(&format!("{}@{}", c.name, place(&c.site))))
            .collect()
    }
    sites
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
    Runner::new(env)?.prepare(doc, registry, functions)
}

struct Runner<'a> {
    env: &'a Environment,
    translations: Arc<Translations>,
}

impl<'a> Runner<'a> {
    fn new(env: &'a Environment) -> Result<Self, String> {
        let pairs = env.strings.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        Ok(Self {
            env,
            translations: Arc::new(Translations::new(pairs).map_err(values::reason)?),
        })
    }

    fn prepare<'r>(
        &self,
        doc: Document,
        registry: &'r Libraries,
        functions: Functions,
    ) -> Result<Prepared<'r>, String> {
        let fonts = match self.env.fonts {
            Fonts::Host(open)
                if doc.functions.iter().any(|name| asks_letters(name))
                    && open(&Scenario::default()).text_queries().is_none() =>
            {
                eprintln!("this page measures text itself, so its letters are 7×16 pt");
                Fonts::Fixed
            }
            fonts => fonts,
        };
        Ok(Prepared {
            sites: vec![],
            translations: self.translations.clone(),
            bytes: doc.encoded().map_err(str::to_string)?,
            compiled: doc,
            functions,
            registry,
            trust: self.env.trust,
            fonts,
            journal: None,
            simulate_mocks: false,
            observer: None,
        })
    }
}
pub mod graph;
