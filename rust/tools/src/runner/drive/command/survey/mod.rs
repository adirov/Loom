mod select;
use super::{
    Arguments, Fields, OPTIONS, Screen, Trace, Value, controls, missing, object, quote, rows,
    variants,
};
use crate::{
    check::Environment,
    runner::drive::{validation, with_prepared},
    scenario::{Scenario, Scenarios},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

#[derive(Default)]
struct Survey {
    cases: usize,
    attempted: HashSet<(&'static str, String)>,
    findings: Vec<Finding>,
}

#[derive(PartialEq)]
struct Finding {
    case: String,
    problem: String,
    element: String,
    source: String,
}
impl Finding {
    fn render(&self, name: &str, json: bool) -> String {
        let values = [name, &self.case, &self.problem, &self.element, &self.source].map(quote);
        if !json {
            return values.join("\t");
        }
        let [name, case, problem, element, source] = values;
        format!(
            r#"{{"screen": {name}, "case": {case}, "problem": {problem}, "element": {element}, "source": {source}}}"#
        )
    }
}

struct Visit<'a> {
    survey: &'a mut Survey,
    case: &'a str,
    file: &'a Path,
}

impl Visit<'_> {
    fn note(&mut self, problem: String, element: &str, source: Option<String>) {
        let issue = Finding {
            case: self.case.into(),
            problem,
            element: element.into(),
            source: source.unwrap_or_else(|| self.source(1)),
        };
        if !self.survey.findings.contains(&issue) {
            self.survey.findings.push(issue)
        }
    }
    fn source(&self, line: usize) -> String {
        format!(
            "{}:{line}",
            self.file.file_name().unwrap_or_default().to_string_lossy()
        )
    }
    fn review(&mut self, session: &Trace) {
        for issue in validation::all(session.screen, &session.rows) {
            self.note(
                format!("{} {}", issue.rule, issue.detail),
                &issue.element,
                issue.source,
            )
        }
    }
    fn walk(
        &mut self,
        screen: &mut Screen,
        scenario: &Scenario,
        duration: i64,
    ) -> Result<bool, String> {
        for action in &scenario.actions {
            screen.action(action)?
        }
        let rows = rows(screen)?;
        let mut session = Trace {
            screen,
            controls: controls(&rows, false),
            rows,
            frames: false,
            effects: vec![],
            record_effects: false,
        };
        self.review(&session);
        let absent = missing(session.screen, scenario);
        if let Some(names) = absent.as_list().filter(|a| !a.is_empty()) {
            let source = std::fs::read_to_string(self.file).unwrap_or_default();
            for slot in names.iter().filter_map(Value::as_str) {
                let key = slot.split_whitespace().next();
                let line = source
                    .lines()
                    .position(|line| {
                        let mut words = line.split_whitespace();
                        words.next() == Some("state")
                            && words.next().map(|s| s.trim_end_matches(':')) == key
                    })
                    .unwrap_or(0)
                    + 1;
                self.note(
                    format!("Missing mock data {slot}"),
                    "",
                    Some(self.source(line)),
                )
            }
        }
        if duration == 0 {
            return Ok(false);
        }
        let selector_counts = session.controls.iter().filter(|row| row.visible).fold(
            HashMap::<String, usize>::new(),
            |mut counts, row| {
                let id = row.id();
                *counts.entry(id.to_owned()).or_default() += 1;
                if row.path != id {
                    *counts.entry(row.path.clone()).or_default() += 1;
                }
                counts
            },
        );
        let mut pending = HashSet::new();
        let mut scrolls = HashMap::<String, usize>::new();
        loop {
            session.exchange(object([
                ("action", Value::string("advance")),
                ("value", Value::Int(duration)),
            ]))?;
            self.review(&session);
            let mut next = None;
            for (i, row) in session.controls.iter().enumerate() {
                if !row.shown() || row.disabled {
                    continue;
                }
                if let Some(verb) = ["toggle", "press", "type", "choose"]
                    .into_iter()
                    .find(|v| row.actions.contains(v))
                {
                    let mut selector = row.id().to_owned();
                    if selector_counts.get(&selector).copied().unwrap_or_default() > 1
                        && selector_counts.get(&row.path).copied().unwrap_or_default() == 1
                    {
                        selector = row.path.clone();
                    }
                    let key = (verb, selector);
                    if !self.survey.attempted.contains(&key) {
                        pending.insert(key.clone());
                        next.get_or_insert((i, key));
                    }
                }
            }
            if self.survey.attempted.len() >= 256 {
                self.note("Stopped at 256 actions on this screen".into(), "", None);
                return Ok(false);
            }
            if let Some((i, target)) = next {
                pending.remove(&target);
                self.survey.attempted.insert(target.clone());
                let (verb, key) = target;
                let id = Value::string(&key);
                let arg = match verb {
                    "type" => Value::list(vec![id, Value::string("Test")]),
                    "choose" => Value::list(vec![
                        id,
                        Value::Int(i64::from(
                            !session.rows[i].fields.field("value").is_truthy(),
                        )),
                    ]),
                    _ => id,
                };
                let source = session.rows[i].fields.string("source").map(str::to_owned);
                if let Err(e) = session.act(&object([(verb, arg)])) {
                    self.note(format!("{verb} refused, {e}"), &key, source)
                }
            } else if let Some((i, row)) = session.controls.iter().enumerate().find(|(_, row)| {
                row.visible
                    && !row.disabled
                    && row.actions.contains(&"scroll")
                    && scrolls.get(&row.path).copied().unwrap_or(0) < 16
            }) {
                let path = row.path.clone();
                let index = session.rows[i].index;
                let (frame, _) = session.screen.viewport.bounds(index);
                let size = if session.rows[i].fields.string("kind") == Some("scroll") {
                    frame.height
                } else {
                    frame.width
                };
                let before = session.screen.viewport.position(index);
                let steps = scrolls.entry(path.clone()).or_default();
                *steps += 1;
                if let Err(e) = session.exchange(object([
                    ("action", Value::string("scroll")),
                    ("target", Value::string(&path)),
                    ("value", Value::Double((size * 0.8).max(1.))),
                ])) {
                    self.note(format!("scroll refused, {e}"), &path, None);
                    return Ok(false);
                }
                if before == session.screen.viewport.position(index) {
                    *steps = 16
                }
            } else {
                return Ok(!pending.is_empty());
            }
        }
    }
}

fn cases<'a>(requested: Option<&'a str>, scenarios: Option<&'a Scenarios>) -> Vec<&'a str> {
    let mut names: Vec<_> = if let Some(s) = requested {
        s.split(',').collect()
    } else {
        variants::CASES
            .iter()
            .copied()
            .chain(scenarios.into_iter().flat_map(Scenarios::names))
            .collect()
    };
    let mut seen = HashSet::new();
    names.retain(|k| seen.insert(*k));
    names
}
fn survey(file: &Path, env: &Environment, requested: Option<&str>, duration: i64) -> Survey {
    let mut survey = Survey::default();
    let result = with_prepared(file, env, |prepared, scenarios| {
        for case in cases(requested, Some(scenarios)) {
            survey.cases += 1;
            let mut visit = Visit {
                survey: &mut survey,
                case,
                file,
            };
            let mut run = || -> Result<(), String> {
                let variant = variants::select(scenarios, case, &prepared.compiled)?;
                variant.validate(&prepared.compiled, prepared.registry)?;
                for _ in 0..16 {
                    if !Screen::run(prepared, &variant, |s| visit.walk(s, &variant, duration))? {
                        return Ok(());
                    }
                }
                Err("Stopped after 16 attempts to restore the fixture".into())
            };
            if let Err(e) = run() {
                visit.note(e, "", None)
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        let mocks = Scenarios::load(file).ok();
        for case in cases(requested, mocks.as_ref()) {
            survey.cases += 1;
            let mut visit = Visit {
                survey: &mut survey,
                case,
                file,
            };
            if e.ends_with("no views") {
                visit.note("No standalone view".into(), "", None);
                break;
            }
            let line = e
                .split(':')
                .next()
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(1);
            visit.note(e.clone(), "", Some(visit.source(line)));
        }
    }
    survey
}

pub fn command(input: &[String]) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend(["--list", "--changed", "--cases", "--duration", "--jobs"]);
    let mut args = vec![];
    for (i, arg) in input.iter().enumerate() {
        if let Some((flag, value)) = arg.split_once('=').filter(|(k, _)| options.contains(k)) {
            args.extend([flag.into(), value.into()]);
        } else {
            args.push(arg.clone());
            if arg == "--changed" && input.get(i + 1).is_none_or(|s| s.starts_with("--")) {
                args.push("HEAD".into())
            }
        }
    }
    let parsed = Arguments::parse("survey", &args, &options, &["--open-only", "--all"])?;
    parsed.require("survey", 0..=1)?;
    let get = |k: &str| parsed.values.get(k).copied();
    let list = get("--list");
    let changed = get("--changed");
    if [
        list.is_some(),
        changed.is_some(),
        parsed.flags.contains("--all"),
    ]
    .into_iter()
    .filter(|b| *b)
    .count()
        != 1
    {
        return Err("choose one of --all, --list or --changed".into());
    }
    let jobs = get("--jobs")
        .unwrap_or("3")
        .parse::<usize>()
        .unwrap_or_default();
    let duration = get("--duration")
        .unwrap_or("600")
        .parse::<i64>()
        .unwrap_or_default();
    if !(1..=12).contains(&jobs) || !(100..=2000).contains(&duration) {
        return Err("use 1 to 12 workers and 100 to 2000 virtual milliseconds".into());
    }
    let duration = if parsed.flags.contains("--open-only") {
        0
    } else {
        duration
    };
    let started = Instant::now();
    let host = get("--repo");
    let root = Path::new(
        host.or_else(|| parsed.words.first().copied())
            .unwrap_or("."),
    )
    .canonicalize()
    .map_err(|e| e.to_string())?;
    let pages = select::select(&root, host.is_some(), list, changed)?;
    let requested = get("--cases");
    let next = AtomicUsize::new(0);
    let mut output = std::thread::scope(|scope| {
        let mut handles = vec![];
        for _ in 0..jobs.min(pages.len()) {
            handles.push(
                std::thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, || -> Result<Vec<(usize, Survey)>, String> {
                        let config = parsed.runtime_environment()?;
                        let mut results = vec![];
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some((_, file)) = pages.get(i) else { break };
                            results.push((i, survey(file, &config.env, requested, duration)));
                        }
                        Ok(results)
                    })
                    .map_err(|e| e.to_string())?,
            );
        }
        let mut results = vec![];
        for h in handles {
            results.extend(h.join().map_err(|_| "survey worker stopped")??)
        }
        Ok::<_, String>(results)
    })?;
    output.sort_unstable_by_key(|(index, _)| *index);
    let mut lines = vec![];
    if !parsed.json {
        lines.push("Screen\tCase\tFinding\tElement\tSource".to_owned())
    }
    let (mut total, mut actions, mut count, mut skipped) = (0, 0, 0, 0);
    for (index, survey) in output {
        total += survey.cases;
        actions += survey.attempted.len();
        for issue in survey.findings {
            if matches!(
                issue.problem.as_str(),
                "No standalone view" | variants::UNAVAILABLE
            ) {
                skipped += 1
            } else {
                count += 1
            }
            lines.push(issue.render(&pages[index].0, parsed.json));
        }
    }
    let seconds = (started.elapsed().as_secs_f64() * 100.).round() / 100.;
    lines.push(format!(r#"{{"screens": {}, "cases": {total}, "actions": {actions}, "findings": {count}, "unavailable": {skipped}, "seconds": {seconds:?}}}"#,pages.len()));
    Ok(lines.join("\n"))
}
