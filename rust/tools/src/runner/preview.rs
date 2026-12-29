use super::{
    Environment, Prepared, Screen, Test,
    drive::{bounds, everything, validation::validate},
    prepare,
    screen::RowWindow,
    sites,
};
use crate::process_clock::process_cpu_time;
use crate::{
    budget::Budget,
    fixture,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::{Compiled, NodeKind};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
    time::Instant,
};

const FRAME_LIMIT_MS: f64 = 500.;

pub use super::drive::Finding;

pub struct Preview {
    pub issues: Vec<Finding>,
    shown: Vec<String>,
    milliseconds: f64,
    cut: bool,
}

impl Preview {
    pub fn shows(&self, name: &str) -> bool {
        self.shown.iter().any(|s| s == name)
    }
    pub fn compare(&self, prior: &Self) -> (bool, Vec<Finding>) {
        let mut known = HashMap::<_, usize>::new();
        for issue in &prior.issues {
            *known.entry((issue.rule, &issue.element)).or_default() += 1;
        }
        let mut found = vec![];
        for issue in &self.issues {
            match known.get_mut(&(issue.rule, &issue.element)) {
                Some(count) if *count > 0 => *count -= 1,
                _ => found.push(issue.clone()),
            }
        }
        let passed = found.is_empty() && self.milliseconds <= FRAME_LIMIT_MS && !self.cut;
        found.truncate(30);
        (passed, found)
    }
}

pub struct Page<'a> {
    prepared: Prepared<'a>,
}

pub struct Measured {
    pub values: BTreeMap<String, f64>,
    pub over: Vec<String>,
    pub samples: usize,
    pub scrolled: bool,
}

impl<'a> Page<'a> {
    pub fn new(compiled: Compiled, file: &str, env: &'a Environment) -> Result<Self, String> {
        let sites = sites(&compiled, |module| module.unwrap_or(file).to_owned());
        let functions = compiled.document_functions;
        let mut prepared = prepare(compiled.document, &env.libraries, env, functions)?;
        prepared.sites = sites;
        Ok(Self { prepared })
    }

    fn play<T>(
        &self,
        scenario: &Scenario,
        run: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        scenario.validate(&self.prepared.compiled, self.prepared.registry)?;
        Screen::run_rows(&self.prepared, scenario, RowWindow::Nearest, run)
    }

    pub fn preview(&self, scenario: &Scenario, dark: bool) -> Result<Preview, String> {
        let mut scenario = scenario.clone();
        scenario.theme = Some(if dark { "dark" } else { "light" }.into());
        let started = Instant::now();
        self.play(&scenario, |screen| {
            for action in &scenario.actions {
                screen.action(action)?
            }
            let milliseconds = started.elapsed().as_secs_f64() * 1000.;
            let rows = everything(screen, false)?;
            let shown = rows.iter().filter(|r| r.is("visible"));
            Ok(Preview {
                issues: validate(screen, &rows, bounds(screen)),
                shown: shown.map(|r| r.name().to_owned()).collect(),
                milliseconds,
                cut: rows.last().is_some_and(|r| r.is("more")),
            })
        })
    }

    pub fn test(&self, file: &Path) -> Result<(usize, Vec<String>), String> {
        let source = fs::read_to_string(file).map_err(|e| e.to_string())?;
        let blocks = fixture::parse(source.trim_start_matches('\u{feff}'), "test")
            .map_err(|e| e.to_string())?;
        if blocks.is_empty() {
            return Err("expected at least one test".into());
        }
        let scenarios = Scenarios::load(&file.with_extension("").with_extension("loom"))?;
        let mut failures = vec![];
        let count = blocks.len();
        for block in blocks {
            let mut test = Test {
                file: String::new(),
                name: block.name.clone(),
                scenario: None,
                line: block.line,
                error: None,
            };
            if let Err(error) = self.prepared.execute(block, &scenarios, &mut test) {
                failures.push(format!("{}: {error}", test.name))
            }
        }
        Ok((count, failures))
    }

    pub fn measure(&self, scenario: &Scenario, budget: &Budget) -> Result<Measured, String> {
        self.play(scenario, |_| Ok(()))?;
        let mut samples = vec![];
        let mut scrolled = false;
        for _ in 0..3 {
            let (sample, moved) = self.sample(scenario)?;
            samples.push(sample);
            scrolled |= moved;
        }
        let mut over = vec![];
        let mut values = BTreeMap::new();
        for (key, limit) in &budget.limits {
            let mut numbers = samples
                .iter()
                .flatten()
                .filter(|(name, _)| name == key)
                .map(|(_, value)| *value)
                .collect::<Vec<_>>();
            if numbers.is_empty() {
                over.push(format!("{key} unavailable"));
                continue;
            }
            numbers.sort_by(f64::total_cmp);
            let value = numbers[numbers.len() / 2];
            values.insert(key.clone(), value);
            if value > *limit {
                over.push(format!("{key} {value:.3} > {limit:.3}"))
            }
        }
        Ok(Measured {
            values,
            over,
            samples: samples.len(),
            scrolled,
        })
    }

    fn sample(&self, scenario: &Scenario) -> Result<(Vec<(&'static str, f64)>, bool), String> {
        let elapsed = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
        let memory = resident_kilobytes();
        let cpu = process_cpu_time();
        let start = Instant::now();
        let (mut values, scrolled) = self.play(scenario, |screen| {
            let first = elapsed(start);
            let prepare = (screen.opened - start).as_secs_f64() * 1000.;
            for action in &scenario.actions {
                screen.action(action)?
            }
            let mut frames = vec![];
            let scroll = first_scroll(screen);
            if let Some(scroll) = scroll {
                for step in 0..12 {
                    let begin = Instant::now();
                    if screen
                        .viewport
                        .scroll(scroll, if step < 6 { 37. } else { -37. })
                    {
                        screen.layout()?;
                        screen.advance(0.)?
                    }
                    frames.push(elapsed(begin))
                }
            }
            let begin = Instant::now();
            if scenario.update.is_empty() {
                self.play(scenario, |_| Ok(()))?
            } else {
                screen.set(&scenario.update)?
            }
            frames.push(elapsed(begin));
            let mut values = vec![
                ("firstFrameMs", first),
                ("frameMs", frames.iter().copied().fold(0., f64::max)),
                (
                    "hitches",
                    frames.iter().filter(|ms| **ms > 1000. / 60.).count() as f64,
                ),
                ("prepareMs", prepare),
            ];
            if let Some(used) = process_cpu_time()
                .zip(cpu)
                .and_then(|(after, before)| after.checked_sub(before))
            {
                values.push(("cpuMs", used.as_secs_f64() * 1000.));
            }
            if let Some((before, after)) = memory.zip(resident_kilobytes()) {
                values.push(("memoryMB", (after - before).max(0.) / 1024.))
            }
            Ok((values, scroll.is_some()))
        })?;
        values.sort_by_key(|(key, _)| *key);
        Ok((values, scrolled))
    }
}

fn resident_kilobytes() -> Option<f64> {
    if cfg!(target_os = "linux") {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
        return line.split_whitespace().next()?.parse().ok();
    }
    let id = std::process::id();
    let mut command = std::process::Command::new(if cfg!(windows) { "tasklist" } else { "ps" });
    if cfg!(windows) {
        command.args(["/FI", &format!("PID eq {id}"), "/FO", "CSV", "/NH"]);
    } else {
        command.args(["-o", "rss=", "-p", &id.to_string()]);
    }
    let output = command.output().ok()?.stdout;
    let text = String::from_utf8_lossy(&output);
    let digits = text.trim().rsplit("\",\"").next()?;
    let digits = digits.chars().filter(char::is_ascii_digit);
    digits.collect::<String>().parse().ok()
}

fn first_scroll(screen: &Screen<'_>) -> Option<usize> {
    let tree = &screen.viewport.page.layout.tree;
    let kinds = screen.runtime.instances();
    (0..kinds.len()).find(|&i| {
        kinds[i].kind == NodeKind::Scroll as u8
            && screen.viewport.active(i)
            && screen
                .viewport
                .page
                .element(i)
                .is_some_and(|e| tree.max_offset(e) > 0.)
            && screen.viewport.bounds(i).1
            && !screen.ancestors(i).any(|n| screen.hidden(n))
    })
}
