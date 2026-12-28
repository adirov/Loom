mod goal;
mod variants;

use super::{list, read, required};
use crate::{
    Record, Value,
    arguments::Arguments,
    check::Environment,
    files,
    protocol::{encode, object},
    runner::{
        ast,
        preview::{Finding, Page, Preview},
    },
    scenario::{Scenario, Scenarios},
};
use goal::Goal;
use loom_compiler::{CompileError, Compiled, Options};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

struct Task<'a> {
    id: &'a str,
    file: &'a Path,
    beside: &'a Path,
    env: &'a Environment,
    component_error: Option<CompileError>,
    source: String,
    scenarios: Option<Scenarios>,
}

struct Review {
    passed: bool,
    tests: usize,
    failures: Vec<String>,
    regressions: Vec<Finding>,
    remaining: Vec<Finding>,
    lost: bool,
}

struct Request<'a> {
    goal: &'a str,
    element: Option<&'a str>,
    attempts: i64,
    tokens: i64,
    variants: Vec<Value>,
}

struct Report<'a> {
    rule: &'a str,
    before: usize,
    remaining: usize,
    transcript: Vec<Value>,
    cost: usize,
    tokens: usize,
}

impl Report<'_> {
    fn fits(&self, bytes: usize) -> bool {
        self.cost + bytes <= self.tokens * 3
    }
    fn stop(self, reason: &str) -> Record {
        let Value::Record(fields) = object([
            ("before", Value::Int(self.before as i64)),
            ("installed", Value::Bool(false)),
            ("remaining", Value::Int(self.remaining as i64)),
            ("rule", Value::string(self.rule)),
            ("stop", Value::string(reason)),
            (
                "tokens",
                Value::Int(self.tokens.min(self.cost.div_ceil(3)) as i64),
            ),
            ("transcript", Value::list(self.transcript)),
        ]) else {
            unreachable!()
        };
        fields
    }
}

fn debug(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\'' | '\\' => out.extend(['\\', c]),
            '\0' => out.push_str("\\0"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => out.push_str(&format!("\\u{{{:02X}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn shortened(text: &str) -> String {
    loom_strings::characters(text).take(240).collect()
}

fn shown(path: &str) -> &str {
    let short = path.strip_prefix("/private").filter(|path| {
        cfg!(target_os = "macos")
            && ["/var/", "/tmp/", "/etc/"]
                .iter()
                .any(|f| path.starts_with(f))
    });
    short.unwrap_or(path)
}

pub(crate) fn standardized(path: &Path) -> PathBuf {
    let mut parts = PathBuf::new();
    for part in std::path::absolute(path).unwrap_or_default().components() {
        if part == Component::ParentDir {
            parts.pop();
        } else {
            parts.push(part)
        }
    }
    parts
        .to_str()
        .map(shown)
        .map(PathBuf::from)
        .unwrap_or(parts)
}

fn imported<'a>(error: &'a CompileError, file: &Path) -> Option<&'a str> {
    let module = error.file.as_deref().filter(|f| Path::new(f) != file)?;
    Some(shown(module))
}

fn describe(error: &CompileError, file: &Path) -> String {
    match imported(error, file) {
        Some(module) => format!("{module}:{error}"),
        None if error.line == 0 => error.message.clone(),
        None => error.to_string(),
    }
}

fn problem(error: &CompileError, source: &str, file: &Path) -> String {
    let (line, column, message) = match imported(error, file) {
        Some(_) => (0, 0, describe(error, file)),
        None => (error.line, error.column, error.message.clone()),
    };
    let mut text = format!(
        "[[\"column\": {column}, \"line\": {line}, \"message\": {}",
        debug(&message)
    );
    if line > 0
        && let Some(shown) = source.split('\n').nth(line as usize - 1)
    {
        let shown = shown.strip_suffix('\r').unwrap_or(shown);
        let shown = loom_strings::characters(shown)
            .take(200)
            .collect::<String>();
        text.push_str(&format!(", \"text\": {}", debug(&shown)));
    }
    text.push_str("]]");
    text
}

impl<'a> Task<'a> {
    fn compile(&self, source: &str) -> std::result::Result<Compiled, CompileError> {
        let root = self.file.parent().unwrap_or(self.file);
        let resolve = |name: &str, from: Option<&str>| self.env.resolve(root, name, from);
        let imports = source.contains(".loom") && source.contains("import");
        let options = Options {
            libraries: &self.env.libraries,
            trust: self.env.trust,
            prelude: self.env.prelude.as_ref(),
            resolver: imports.then_some(&resolve as loom_compiler::Resolver<'_>),
            source_id: imports.then(|| self.file.to_str()).flatten(),
            lints: false,
            pixels: false,
        };
        loom_compiler::compile_with_source_map(source, &options, None, false).map(|(c, _)| c)
    }

    fn scenario(&self) -> Result<Scenario> {
        self.scenarios
            .as_ref()
            .ok_or("missing scenarios")?
            .resolve("default")
            .cloned()
    }

    fn page(&self, compiled: Compiled) -> Result<Page<'a>> {
        Page::new(compiled, &format!("{}.loom", self.id), self.env)
    }

    fn check(&self, source: &str) -> std::result::Result<Compiled, String> {
        let compiled = self
            .compile(source)
            .map_err(|e| shortened(&problem(&e, source, self.file)))?;
        let base = self
            .compile(&self.source)
            .map_err(|_| format!("no screen {}", self.id))?;
        let missing = base
            .document
            .state
            .iter()
            .map(|slot| slot.name.as_ref())
            .filter(|name| {
                !compiled
                    .document
                    .state
                    .iter()
                    .any(|s| s.name.as_ref() == *name)
            })
            .collect::<Vec<_>>();
        if missing.is_empty() {
            Ok(compiled)
        } else {
            Err(shortened(&format!("missing state: {}", missing.join(", "))))
        }
    }

    fn review(&self, candidate: Compiled, goal: &Goal) -> Result<Review> {
        let original = self
            .compile(&self.source)
            .map_err(|e| describe(&e, self.file))?;
        let presentation = candidate
            .document
            .meta
            .get("presentation")
            .and_then(Value::as_str)
            .unwrap_or("screen")
            .to_owned();
        let before = self.page(original)?;
        let after = self.page(candidate)?;
        let scenario = self.scenario()?;
        let mut review = Review {
            passed: false,
            tests: 0,
            failures: vec![],
            regressions: vec![],
            remaining: vec![],
            lost: false,
        };
        for dark in [false, true] {
            let prior = before.preview(&scenario, dark)?;
            let next = after.preview(&scenario, dark)?;
            review.lost |= goal.element.is_some_and(|name| !next.shows(name));
            let (passed, found) = next.compare(&prior);
            if !passed {
                review.failures.push(format!(
                    "{} layout or first frame budget",
                    if dark { "dark" } else { "light" }
                ))
            }
            review.regressions.extend(found);
            review.remaining.extend(relevant(next, goal));
        }
        let fixture = self.beside.with_extension("test.loom");
        if fixture.exists() {
            let (tests, failures) = after.test(&fixture)?;
            review.tests = tests;
            review.failures.extend(failures)
        }
        let budget =
            crate::budget::Budget::load(&self.beside.with_extension("budget.json"), &presentation)?;
        review
            .failures
            .extend(after.measure(&scenario, &budget)?.over);
        review.passed = review.failures.is_empty();
        Ok(review)
    }

    fn run(&mut self, request: Request<'_>) -> Result<Record> {
        self.run_with_source(request).map(|(record, _)| record)
    }

    fn run_with_source(&mut self, request: Request<'_>) -> Result<(Record, Option<(String, String)>)> {
        if !(1..=12).contains(&request.attempts) || !(256..=64000).contains(&request.tokens) {
            return Err("Use 1–12 attempts and 256–64000 tokens".into());
        }
        if self.compile(&self.source).is_ok_and(|c| {
            c.document
                .meta
                .get("sensitive")
                .is_some_and(Value::is_truthy)
        }) {
            return Err(format!(
                "{} is a sensitive screen and can't be changed",
                self.id
            ));
        }
        if self.file.extension().is_none_or(|e| e != "loom") {
            return Err("Save any draft first and select a screen with source".into());
        }
        let folder = self.file.parent().unwrap_or(self.file);
        let name = self.file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let mut text = files::module(folder, name, None)
            .map_err(|_| "Save any draft first and select a screen with source")?
            .text;
        if text.starts_with('\u{feff}') {
            text.remove(0);
        }
        self.source = text;
        let goal = Goal::new(request.goal, request.element)?;
        if request.variants.len() > 12 {
            return Err("Use at most twelve candidate variants".into());
        }
        let mut options = request
            .variants
            .iter()
            .map(|variant| {
                variant
                    .as_record()
                    .and_then(|v| v.get("edits"))
                    .filter(|edits| {
                        edits.as_list().is_some_and(|e| {
                            !e.is_empty()
                                && e.iter()
                                    .all(|e| e.as_record().is_some_and(|e| e.get("op").is_some()))
                        })
                    })
                    .cloned()
                    .ok_or("Each variant needs structural edits")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut report = Report {
            rule: goal.rule,
            before: 0,
            remaining: 0,
            transcript: vec![],
            cost: request.goal.len() + 240,
            tokens: request.tokens as usize,
        };
        if !report.fits(0) {
            return Ok((report.stop("tokens"), None));
        }
        if let Some(error) = self.component_error.take() {
            let error = loom_compiler::parse(&self.source).err().unwrap_or(error);
            return Err(describe(&error, self.file));
        }
        let compiled = self
            .compile(&self.source)
            .map_err(|e| describe(&e, self.file))?;
        self.scenarios = Some(Scenarios::load(self.beside)?);
        let scenario = self.scenario()?;
        let page = self.page(compiled)?;
        let mut issues = relevant(page.preview(&scenario, false)?, &goal);
        issues.extend(relevant(page.preview(&scenario, true)?, &goal));
        drop(page);
        report.before = issues.len();
        report.remaining = issues.len();
        if issues.is_empty() {
            return Ok((report.stop("satisfied"), None));
        }
        let mut best = self.source.clone();
        let mut tried = HashSet::new();
        for step in 1..=request.attempts {
            if options.is_empty() {
                options = issues
                    .iter()
                    .take(64)
                    .map(|issue| goal.proposals(self.id, issue))
                    .find(|found| !found.is_empty())
                    .unwrap_or_default();
            }
            let mut choice = None;
            while !options.is_empty() {
                let edits = options.remove(0);
                let bytes = encode(&edits);
                let size = bytes.len();
                if !tried.insert(bytes) {
                    continue;
                }
                if !report.fits(size + 160) {
                    return Ok((report.stop("tokens"), None));
                }
                choice = Some(edits);
                break;
            }
            let Some(edits) = choice else {
                return Ok((report.stop("noProgress"), None));
            };
            let mut entry = Record::empty();
            entry.set("step", Value::Int(step));
            entry.set("before", Value::Int(report.remaining as i64));
            entry.set("decision", Value::string("discard"));
            let accepted = self.attempt(&edits, &best, &goal, report.remaining, &mut entry);
            entry.set("edits", edits);
            let accepted = accepted.unwrap_or_else(|failure| {
                entry.set("failure", Value::string(&failure));
                None
            });
            let entry = Value::Record(entry);
            let size = encode(&entry).len();
            if !report.fits(size) {
                return Ok((report.stop("tokens"), None));
            }
            report.cost += size;
            report.transcript.push(entry);
            let Some((source, next)) = accepted else {
                continue;
            };
            best = source;
            report.remaining = next.len();
            issues = next;
            tried.clear();
            options.clear();
            if !issues.is_empty() {
                continue;
            }
            let diff = crate::diff::short(&self.source, &best, &format!("{}.loom", self.id));
            if !report.fits(diff.len()) {
                return Ok((report.stop("tokens"), None));
            }
            report.cost += diff.len();
            let mut result = report.stop("success");
            result.set("diff", Value::string(&diff));
            return Ok((result, Some((self.source.clone(), best))));
        }
        Ok((report.stop("budget"), None))
    }

    fn attempt(
        &self,
        edits: &Value,
        best: &str,
        goal: &Goal,
        remaining: usize,
        entry: &mut Record,
    ) -> Result<Option<(String, Vec<Finding>)>> {
        let source =
            ast::apply(best, edits.as_list().unwrap_or_default()).map_err(|e| shortened(&e))?;
        let compiled = self.check(&source)?;
        let review = self.review(compiled, goal).map_err(|e| shortened(&e))?;
        entry.set("tests", Value::Int(review.tests as i64));
        entry.set("remaining", Value::Int(review.remaining.len() as i64));
        entry.set("passed", Value::Bool(review.passed));
        if !review.passed {
            entry.set(
                "failures",
                list(review.failures.iter().take(10).map(String::as_str)),
            );
            let findings = review.regressions.iter().take(3).map(Finding::value);
            entry.set("findings", Value::list(findings.collect()));
            return Ok(None);
        }
        if review.lost {
            return Err("Target disappeared".into());
        }
        if review.remaining.len() >= remaining {
            return Err("No improvement".into());
        }
        entry.set(
            "decision",
            Value::string(if review.remaining.is_empty() {
                "accept"
            } else {
                "stage"
            }),
        );
        Ok(Some((source, review.remaining)))
    }
}

fn relevant(preview: Preview, goal: &Goal) -> Vec<Finding> {
    let mut issues = preview.issues;
    issues.retain(|issue| goal.covers(issue));
    issues
}

fn whole(number: i64, key: &str) -> Result<i64> {
    (0..=1_000_000)
        .contains(&number)
        .then_some(number)
        .ok_or_else(|| format!("{key} must be a whole number"))
}

/// `loom_task` for a screen of the host: the same run as `loomc task`, answered as a record.
pub fn tool(id: &str, file: &Path, env: &Environment, args: &Value) -> Result<Record> {
    tool_with_components(id, file, env, args, None)
}

pub(super) fn tool_with_components(
    id: &str,
    file: &Path,
    env: &Environment,
    args: &Value,
    component_error: Option<CompileError>,
) -> Result<Record> {
    tool_with_source(id, file, env, args, component_error).map(|(record, _)| record)
}

pub(super) fn tool_with_source(
    id: &str,
    file: &Path,
    env: &Environment,
    args: &Value,
    component_error: Option<CompileError>,
) -> Result<(Record, Option<(String, String)>)> {
    use crate::protocol::Fields;
    let count = |key: &str, default: i64| -> Result<i64> {
        if !args.contains(key) {
            return Ok(default);
        }
        args.integer(key)
            .ok_or_else(|| format!("{key} must be a whole number"))
    };
    let goal = required(args, "goal")?;
    let attempts = whole(count("budget", 0)?, "budget")?;
    let tokens = whole(count("tokens", 4000)?, "tokens")?;
    let variants = match args.field("variants") {
        Value::Null => vec![],
        list => variants::parse(&encode(list))?,
    };
    let beside = standardized(file);
    Task {
        id,
        file,
        beside: &beside,
        env,
        component_error,
        source: super::read_screen(file).unwrap_or_default(),
        scenarios: None,
    }
    .run_with_source(Request {
        goal,
        element: args.string("element"),
        attempts,
        tokens,
        variants,
    })
}

pub fn command(args: &[String]) -> Result<(String, bool)> {
    let options = ["--repo", "--tokens", "--element", "--variants"];
    let parsed = Arguments::parse("task", args, &options, &[])?;
    let config = parsed.runtime_environment()?;
    parsed.require("task", 3..=3)?;
    let number = |text: &str| text.parse::<i64>().map_err(|_| "Expected numeric budgets");
    let attempts = number(parsed.words[2])?;
    let tokens = number(parsed.values.get("--tokens").copied().unwrap_or("4000"))?;
    let path = files::screen(config.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let given = Path::new(parsed.words[0]);
    let beside = standardized(if given.exists() { given } else { &path });
    let id = beside.file_stem().unwrap_or_default().to_string_lossy();
    let variants = match parsed.values.get("--variants") {
        Some(text) => variants::parse(text)?,
        None => vec![],
    };
    let result = (|| {
        if id.is_empty() {
            return Err("missing screen".into());
        }
        if !files::valid_id(&id) {
            return Err(format!("unknown screen {id}; see loom_list_screens"));
        }
        let goal = parsed.words[1];
        required(&object([("goal", Value::string(goal))]), "goal")?;
        Task {
            id: &id,
            file: &path,
            beside: &beside,
            env: &config.env,
            component_error: None,
            source: read(&path).unwrap_or_default(),
            scenarios: None,
        }
        .run(Request {
            goal,
            element: parsed.values.get("--element").copied(),
            attempts: whole(attempts, "budget")?,
            tokens: whole(tokens, "tokens")?,
            variants,
        })
    })();
    let mut finished = false;
    let mut out = match result {
        Ok(mut fields) => {
            finished = fields
                .get("stop")
                .and_then(Value::as_str)
                .is_some_and(|stop| matches!(stop, "satisfied" | "success"));
            fields.set("ok", Value::Bool(true));
            fields
        }
        Err(error) => {
            let mut fields = Record::empty();
            fields.set("error", Value::string(&error));
            fields.set("ok", Value::Bool(false));
            fields
        }
    };
    if parsed.json {
        out.set("ok", Value::Bool(finished))
    }
    Ok((encode(&Value::Record(out)), finished))
}
