use super::{Fonts, Prepared, Runner, Screen, compiled};
use crate::{
    Record, Value,
    arguments::{Arguments, OPTIONS},
    files, json,
    protocol::object,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::NodeKind;
use loom_runtime::display::Display;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

const FRAME: f64 = 1000. / 120.;

struct Report {
    runs: i64,
    screens: BTreeMap<String, Vec<Value>>,
    failed: BTreeMap<String, String>,
}

pub fn command(args: &[String]) -> Result<String, String> {
    command_with_fonts(args, Fonts::Fixed)
}

pub(crate) fn command_with_fonts(args: &[String], fonts: Fonts) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend(["--runs", "--fixture", "--snapshots", "--output"]);
    let parsed = Arguments::parse("bench", args, &options, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    let (runs, targets) = targets(
        &parsed.words,
        parsed.values.get("--runs").copied(),
        |name| files::screen(configured.root.as_deref(), name),
    )?;
    if parsed.values.contains_key("--snapshots") {
        return Err("bench draws no pictures here, so --snapshots is not available".into());
    }
    let fixture = parsed.values.get("--fixture").map(std::path::absolute);
    let fixture = fixture
        .transpose()
        .map_err(|e| e.to_string())?
        .map(|file| file.with_extension("").with_extension("loom"));
    let runner = Runner::new(&configured.env)?;
    let report = measure(&targets, fixture.as_deref(), &runner, runs);
    if let Some(output) = parsed.values.get("--output") {
        save(Path::new(output), &crate::export::pretty(&report.value()))?;
    }
    if !parsed.json {
        return Ok(report.summary());
    }
    let mut fields = if parsed.values.contains_key("--output") {
        Record::from_pairs([
            ("screens".into(), Value::Int(report.screens.len() as i64)),
            ("failed".into(), report.failures()),
        ])
    } else {
        report.fields()
    };
    fields.set("ok", Value::Bool(true));
    let mut text = String::new();
    json::write_value(&Value::Record(fields), &mut text);
    Ok(text)
}

pub fn targets<'a>(
    words: &[&'a str],
    runs: Option<&str>,
    mut resolve: impl FnMut(&str) -> Option<PathBuf>,
) -> Result<(i64, Vec<(PathBuf, Option<&'a str>)>), String> {
    let runs = runs.unwrap_or("5");
    let runs = runs
        .parse::<i64>()
        .ok()
        .filter(|&runs| runs > 0 && !words.is_empty())
        .ok_or("bench takes screens or folders and a positive --runs")?;
    let mut targets = Vec::new();
    for word in words {
        let word = word.trim_start_matches('@');
        let (name, scenario) = word.split_once('@').unwrap_or((word, ""));
        let path = resolve(name).ok_or_else(|| format!("screen or path not found: {name}"))?;
        if path.is_dir() {
            let mut found = Vec::new();
            mocked(&path, &mut found);
            found.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
            targets.extend(found.into_iter().map(|file| (file, None)));
        } else {
            targets.push((path, (!scenario.is_empty()).then_some(scenario)));
        }
    }
    Ok((runs, targets))
}

fn mocked(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            mocked(&path, found);
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".loom")
            && !name.ends_with(".test.loom")
            && !name.ends_with(".mock.loom")
            && ["mock.json", "mock.loom"]
                .iter()
                .any(|kind| path.with_extension(kind).exists())
            && Scenarios::load(&path).is_ok()
        {
            found.push(path)
        }
    }
}

pub(super) fn save(path: &Path, text: &str) -> Result<(), String> {
    let mut name = path.file_name().ok_or("Invalid path")?.to_owned();
    name.push(format!(".{}", std::process::id()));
    let temporary = path.with_file_name(name);
    fs::write(&temporary, text)
        .and_then(|_| fs::rename(&temporary, path))
        .map_err(|e| {
            let _ = fs::remove_file(&temporary);
            format!("{}: {e}", path.display())
        })
}

impl Report {
    fn failures(&self) -> Value {
        Value::Record(Record::from_pairs(
            self.failed
                .iter()
                .map(|(id, error)| (id.as_str().into(), Value::string(error))),
        ))
    }

    fn summary(&self) -> String {
        let mut text = format!(
            "{} screens, {} failed",
            self.screens.len(),
            self.failed.len()
        );
        for (id, error) in &self.failed {
            text += &format!("\n{id}: {error}");
        }
        text
    }

    fn fields(&self) -> Record {
        let (model, system) = machine();
        let known = |text: Option<String>| text.map_or(Value::Null, |text| Value::string(&text));
        let screens = self
            .screens
            .iter()
            .map(|(id, runs)| (id.as_str().into(), Value::list(runs.clone())));
        Record::from_pairs([
            ("schema".into(), Value::Int(1)),
            ("backend".into(), Value::string("rust")),
            ("model".into(), known(model)),
            ("system".into(), known(system)),
            ("runs".into(), Value::Int(self.runs)),
            ("screens".into(), Value::Record(Record::from_pairs(screens))),
            ("failed".into(), self.failures()),
            ("leakedBlocksPerOpen".into(), Value::Null),
            ("maxCommitsInFrame".into(), Value::Null),
        ])
    }

    fn value(&self) -> Value {
        Value::Record(self.fields())
    }
}

fn measure(
    targets: &[(PathBuf, Option<&str>)],
    fixture: Option<&Path>,
    runner: &Runner<'_>,
    runs: i64,
) -> Report {
    let mut report = Report {
        runs,
        screens: BTreeMap::new(),
        failed: BTreeMap::new(),
    };
    let mut sources = Vec::new();
    let mut documents = Vec::new();
    for (file, name) in targets {
        let mut id = file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Some(name) = name {
            id += &format!("@{name}");
        }
        let source = fs::read_to_string(file).map_err(|e| e.to_string());
        let loaded = source.and_then(|source| {
            let (compiled, libraries) = compiled(file, &source, runner.env, false)?;
            let document = compiled.document;
            let scenarios = Scenarios::load(fixture.unwrap_or(file))?;
            let scenario = scenarios.resolve(name.unwrap_or("default"))?.clone();
            scenario.validate(&document, &libraries)?;
            Ok((document, libraries, scenario))
        });
        match loaded {
            Ok((document, libraries, scenario)) => {
                sources.push((id, libraries, scenario));
                documents.push(document);
            }
            Err(error) => {
                report.failed.insert(id, error);
            }
        }
    }
    let mut ready = Vec::new();
    for ((id, libraries, scenario), document) in sources.iter().zip(documents) {
        let opened = runner
            .prepare(document, libraries, Default::default())
            .and_then(|page| time(&page, scenario).map(|_| page));
        match opened {
            Ok(page) => ready.push((id, page, scenario)),
            Err(error) => {
                report.failed.insert(id.clone(), error);
            }
        }
    }
    for _ in 0..runs {
        for (id, page, scenario) in &ready {
            if report.failed.contains_key(*id) {
                continue;
            }
            match time(page, scenario) {
                Ok(run) => report.screens.entry(id.to_string()).or_default().push(run),
                Err(error) => {
                    report.failed.insert(id.to_string(), error);
                    report.screens.remove(*id);
                }
            }
        }
    }
    report
}

fn time(page: &Prepared<'_>, scenario: &Scenario) -> Result<Value, String> {
    let millis = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
    let memory = resident();
    let began = Instant::now();
    Screen::run(page, scenario, |screen| {
        let open = millis(began);
        let mut display = Display::default();
        screen.draw(&mut display);
        let first = millis(began);
        let mut longest = first;
        for action in &scenario.actions {
            screen.action(action)?
        }
        let mut frames = |screen: &mut Screen<'_>,
                          count: usize,
                          action: &mut dyn FnMut(&mut Screen<'_>, usize) -> Result<(), String>|
         -> Result<f64, String> {
            let mut total = 0.;
            for index in 0..count {
                let start = Instant::now();
                action(screen, index)?;
                screen.frame(FRAME)?;
                screen.draw(&mut display);
                let spent = millis(start);
                total += spent;
                longest = longest.max(spent);
            }
            Ok(total)
        };
        let settle = frames(screen, 45, &mut |_, _| Ok(()))?;
        let mut update = 0.;
        if !scenario.update.is_empty() {
            update = frames(screen, 30, &mut |screen, index| match index {
                0 => screen.set(&scenario.update),
                _ => Ok(()),
            })?;
        }
        let mut scroll = 0.;
        if let Some(mut at) = largest_scroll(screen) {
            let id = screen.runtime.instances()[at].identity;
            let mut step = if screen.viewport.position(at) >= screen.viewport.furthest(at) {
                -70.
            } else {
                70.
            };
            scroll = frames(screen, 60, &mut |screen, _| {
                let Some(now) = screen.follow(at, id) else {
                    return Ok(());
                };
                at = now;
                let next = screen.viewport.position(at) + step;
                if next < 0. || next > screen.viewport.furthest(at) {
                    step = -step
                }
                screen.viewport.scroll(at, step);
                Ok(())
            })?;
        }
        let grown = memory
            .zip(resident())
            .map_or(Value::Null, |(before, after)| {
                Value::Double((after - before).max(0.) / 1024.)
            });
        Ok(object([
            ("openMs", Value::Double(open)),
            ("firstFrameMs", Value::Double(first)),
            ("settleMs", Value::Double(settle)),
            ("updateMs", Value::Double(update)),
            ("scrollMs", Value::Double(scroll)),
            ("longestFrameMs", Value::Double(longest)),
            ("megaInstructions", Value::Null),
            ("megaCycles", Value::Null),
            ("millijoules", Value::Null),
            ("megabytes", grown),
            ("heapBlocks", Value::Null),
            ("layers", Value::Int(display.layers.len() as i64)),
        ]))
    })
}

pub(super) fn can_scroll(screen: &Screen<'_>, i: usize) -> bool {
    screen.viewport.scrollable(i)
        && screen.viewport.furthest(i) > 0.
        && screen.viewport.bounds(i).1
        && screen.viewport.active(i)
        && !screen.ancestors(i).any(|n| screen.hidden(n))
}

fn largest_scroll(screen: &Screen<'_>) -> Option<usize> {
    let area = |i: usize| {
        let (frame, _) = screen.viewport.bounds(i);
        frame.width * frame.height
    };
    (0..screen.runtime.instances().len())
        .filter(|&i| {
            screen.runtime.instances()[i].kind == NodeKind::Scroll as u8 && can_scroll(screen, i)
        })
        .take(32)
        .reduce(|best, i| if area(i) > area(best) { i } else { best })
}

fn said(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

fn field(file: &str, name: &str, separator: char) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let (_, value) = text
        .lines()
        .filter_map(|line| line.split_once(separator))
        .find(|(key, _)| key.trim() == name)?;
    Some(value.trim().trim_matches('"').to_owned())
}

fn machine() -> (Option<String>, Option<String>) {
    if cfg!(target_os = "macos") {
        let version = |key| said("/usr/bin/sw_vers", &[key]);
        let system = version("-productVersion")
            .zip(version("-buildVersion"))
            .map(|(version, build)| format!("Version {version} (Build {build})"));
        let model = said("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]);
        return (model, system);
    }
    if cfg!(windows) {
        let model = std::env::var("PROCESSOR_IDENTIFIER").ok();
        return (model, said("cmd", &["/c", "ver"]));
    }
    (
        field("/proc/cpuinfo", "model name", ':'),
        field("/etc/os-release", "PRETTY_NAME", '='),
    )
}

pub(super) fn resident() -> Option<f64> {
    if cfg!(target_os = "macos") {
        let id = std::process::id().to_string();
        return said("/bin/ps", &["-o", "rss=", "-p", &id])?.parse().ok();
    }
    field("/proc/self/status", "VmRSS", ':')?
        .trim_end_matches(" kB")
        .parse()
        .ok()
}
