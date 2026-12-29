pub mod survey;
mod variants;
use super::report::{Control, controls, difference, json, list_string, quote, resolve};
use super::{Fields, Record, Row, Screen, Value, dispatch, missing, open, rows, state};
use crate::{
    arguments::{Arguments, OPTIONS},
    protocol::object,
    runner::Fonts,
};
use std::collections::HashSet;

struct Trace<'s, 'a> {
    screen: &'s mut Screen<'a>,
    rows: Vec<Row>,
    controls: Vec<Control>,
    frames: bool,
    effects: Vec<String>,
    record_effects: bool,
}

impl Trace<'_, '_> {
    fn exchange(&mut self, command: Value) -> Result<(), String> {
        if self.record_effects {
            self.record(command)?;
        } else {
            dispatch(self.screen, &self.rows, &command)?;
        }
        self.rows = rows(self.screen)?;
        self.controls = controls(&self.rows, self.frames);
        Ok(())
    }
    fn record(&mut self, command: Value) -> Result<(), String> {
        let before = state(self.screen)?;
        let calls = self.screen.calls.len();
        let events = self.screen.events.len();
        dispatch(self.screen, &self.rows, &command)?;
        let current = state(self.screen)?;
        let changed = self
            .screen
            .doc
            .state
            .iter()
            .zip(before.iter().zip(&current))
            .filter_map(|(slot, (x, y))| (x != y).then_some(slot.name.as_ref()));
        fn collect(
            effects: &mut Vec<String>,
            key: &str,
            items: impl Iterator<Item = impl AsRef<str>>,
        ) {
            let mut seen = HashSet::new();
            let values = list_string(items.filter_map(|v| {
                let s = v.as_ref();
                if seen.contains(s) {
                    return None;
                }
                seen.insert(s.to_owned());
                Some(quote(s))
            }));
            if values != "[]" {
                effects.push(format!("{{\"{key}\": {values}}}"))
            }
        }
        collect(&mut self.effects, "changed", changed);
        collect(
            &mut self.effects,
            "events",
            self.screen.events[events..].iter().map(|(k, _)| k),
        );
        collect(
            &mut self.effects,
            "calls",
            self.screen.calls[calls..].iter().map(|(k, _)| k),
        );
        Ok(())
    }
    fn act(&mut self, step: &Value) -> Result<String, String> {
        let (name, arg) = step
            .as_record()
            .filter(|r| r.len() == 1)
            .and_then(|r| r.iter().next())
            .ok_or("each step needs exactly one action")?;
        let name = name.as_ref();
        match name {
            "back" | "key" | "advance" => {
                let key = if name == "advance" { "advance" } else { "key" };
                let value = if name == "back" {
                    Value::string("escape")
                } else {
                    arg.clone()
                };
                self.exchange(object([("action", Value::string(key)), ("value", value)]))?;
            }
            "scrollTo" | "waitFor" => {
                let mut direction = 1.;
                for _ in 0..64 {
                    if resolve(&self.controls, arg, true)?.is_some() {
                        return Ok(name.into());
                    }
                    if name == "waitFor" {
                        self.exchange(object([
                            ("action", Value::string("advance")),
                            ("value", Value::Int(50)),
                        ]))?;
                        continue;
                    }
                    let Some((i, scroll)) = self
                        .controls
                        .iter()
                        .enumerate()
                        .find(|(_, item)| item.visible && item.actions.contains(&"scroll"))
                    else {
                        break;
                    };
                    let index = self.rows[i].index;
                    let (frame, _) = self.screen.viewport.bounds(index);
                    let by = direction
                        * ((if self.rows[i].fields.string("kind") == Some("scroll") {
                            frame.height
                        } else {
                            frame.width
                        }) * 0.75)
                            .max(1.);
                    let old = self.screen.viewport.position(index);
                    self.exchange(object([
                        ("action", Value::string("scroll")),
                        ("target", Value::string(&scroll.path)),
                        ("value", Value::Double(by)),
                    ]))?;
                    if old == self.screen.viewport.position(index) {
                        if direction < 0. {
                            break;
                        }
                        direction = -1.;
                    }
                }
                if resolve(&self.controls, arg, true)?.is_none() {
                    return Err(format!("{name} could not reach {}", json(arg)));
                }
            }
            _ => {
                let verb = match name {
                    "press" | "toggle" => "tap",
                    "choose" => "select",
                    "drag" => "move",
                    "focus" | "menu" | "type" => name,
                    _ => return Err(format!("unsupported action {}", quote(name))),
                };
                let (selector, value) = if matches!(name, "type" | "choose" | "drag") {
                    let Some([selector, value]) = arg.as_list() else {
                        return Err(format!("{name} needs [target, value]"));
                    };
                    (selector, Some(value))
                } else {
                    (arg, None)
                };
                let control = resolve(&self.controls, selector, false)?.ok_or("no such element")?;
                if control.disabled {
                    return Err("disabled".into());
                }
                if name == "toggle" && !control.actions.contains(&"toggle") {
                    return Err("target is not a toggle".into());
                }
                if name == "focus" && !control.actions.contains(&"focus") {
                    return Err("target does not take text focus".into());
                }
                let mut command = Record::empty();
                command.set("action", Value::string(verb));
                command.set("target", Value::string(&control.path));
                if let Some(v) = value {
                    if name == "drag" {
                        let to = resolve(&self.controls, v, false)?.ok_or("no such element")?;
                        command.set("to", Value::string(&to.path));
                    } else {
                        command.set("value", v.clone())
                    }
                }
                self.exchange(Value::Record(command))?;
            }
        }
        Ok(name.into())
    }
}

pub struct Request<'a> {
    pub case: &'a str,
    pub setup: Record,
    pub frames: bool,
    pub focus: Option<&'a str>,
    pub steps: &'a [Value],
    pub json: bool,
    pub tokens: usize,
}

pub fn run(
    file: &std::path::Path,
    env: &super::Environment,
    request: Request<'_>,
) -> Result<String, String> {
    run_at_scale(file, env, request, None)
}

fn run_at_scale(
    file: &std::path::Path,
    env: &super::Environment,
    request: Request<'_>,
    scale: Option<f64>,
) -> Result<String, String> {
    if request.steps.len() > 100 {
        return Err("--steps expects at most 100 actions".into());
    }
    open(
        file,
        env,
        request.case,
        request.setup,
        scale,
        None,
        |screen, scenario| {
            let missing = missing(screen, scenario);
            let frames = request.frames;
            let rows = rows(screen)?;
            let mut session = Trace {
                screen,
                controls: controls(&rows, frames),
                rows,
                frames,
                effects: vec![],
                record_effects: true,
            };
            if let Some(focus) = request.focus {
                session.act(&object([("focus", Value::string(focus))]))?;
            }
            let mut lines = Vec::new();
            if missing.is_truthy() {
                lines.push(format!("Missing mock data {}", json(&missing)))
            }
            let mut findings = super::validation::all(session.screen, &session.rows);
            let mut records = Vec::new();
            let key = if request.steps.is_empty() {
                for item in session.controls.iter().filter(|c| c.shown()) {
                    if request.json {
                        records.push(item.json())
                    } else {
                        lines.push(item.describe())
                    }
                }
                if !session.controls.iter().any(|c| c.shown() && c.content()) {
                    lines.push("No visible text or controls".into())
                }
                "elements"
            } else {
                let mut seen: HashSet<_> = findings.drain(..).collect();
                for (index, step) in request.steps.iter().enumerate() {
                    let n = index + 1;
                    let before = session
                        .controls
                        .iter()
                        .filter(|c| c.shown())
                        .cloned()
                        .collect::<Vec<_>>();
                    session.effects.clear();
                    let action = session
                        .act(step)
                        .map_err(|e| format!("step {n} {} failed, {e}", json(step)))?;
                    findings.extend(
                        super::validation::all(session.screen, &session.rows)
                            .into_iter()
                            .filter(|finding| seen.insert(finding.clone())),
                    );
                    let (removed, shown) = difference(&before, &session.controls);
                    let removed = list_string(removed.iter().map(|s| quote(s)));
                    let effects = list_string(session.effects.drain(..));
                    if request.json {
                        let shown = list_string(shown.iter().map(|&i| session.controls[i].json()));
                        records.push(format!("{{\"action\": {}, \"effects\": {effects}, \"removed\": {removed}, \"shown\": {shown}}}",quote(&action)));
                    } else {
                        lines.push(format!(
                            "{n} {action} {}",
                            if effects == "[]" { "handled" } else { &effects }
                        ));
                        if removed != "[]" {
                            lines.push(format!("- {removed}"))
                        }
                        lines.extend(
                            shown
                                .iter()
                                .map(|&i| format!("+ {}", session.controls[i].describe())),
                        )
                    }
                }
                "steps"
            };
            if !findings.is_empty() {
                let mut counts = Record::empty();
                for issue in &findings {
                    let count = counts
                        .get(issue.rule)
                        .and_then(Value::as_double)
                        .unwrap_or_default() as i64;
                    counts.set(issue.rule, Value::Int(count + 1))
                }
                lines.push(format!("Review {}", json(&Value::Record(counts))));
                lines.extend(findings.iter().take(3).map(|f| f.json()));
            }
            let findings = list_string(findings.iter().map(|f| f.json()));
            if request.json {
                return Ok(format!(
                    "{{\"missing\": {}, \"findings\": {findings}, \"{key}\": {}}}",
                    json(&missing),
                    list_string(records.into_iter())
                ));
            }
            let mut budget = request.tokens.max(256).saturating_mul(3);
            let mut out = String::new();
            for line in lines {
                if line.len() >= budget {
                    out.push_str("… more with --tokens or --json\n");
                    break;
                }
                budget -= line.len() + 1;
                out.push_str(&line);
                out.push('\n')
            }
            out.pop();
            Ok(out)
        },
    )
}

fn json_option(parsed: &Arguments<'_>, name: &str, default: &str) -> Result<Value, String> {
    let text = parsed.values.get(name).copied().unwrap_or(default);
    crate::json::read(text.as_bytes(), 65536, 24, true)
        .ok_or_else(|| format!("{name} requires JSON"))
}

pub(in crate::runner) fn setup(parsed: &Arguments<'_>) -> Result<Record, String> {
    let get = |k: &str| parsed.values.get(k).copied();
    let mut setup = Record::empty();
    for (option, name) in [
        ("--state", "state"),
        ("--strings", "strings"),
        ("--data", "libraries"),
    ] {
        let value = json_option(parsed, option, "{}")?;
        if value.as_record().is_none() {
            return Err("--state, --strings and --data take JSON objects".into());
        }
        setup.set(name, value);
    }
    if let Some(size) = get("--size") {
        let (w, h) = size
            .split_once('x')
            .and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?)))
            .ok_or("use --size WIDTHxHEIGHT in points")?;
        setup.set("width", Value::Int(w));
        setup.set("height", Value::Int(h))
    }
    if parsed.flags.contains("--rtl") {
        setup.set("direction", Value::string("rtl"))
    }
    if parsed.flags.contains("--reduced-motion") {
        setup.set("reducedMotion", Value::Bool(true))
    }
    if parsed.flags.contains("--day") && parsed.flags.contains("--night") {
        return Err("choose one of --day and --night".into());
    }
    if parsed.flags.contains("--day") {
        setup.set("theme", Value::string("light"))
    }
    if parsed.flags.contains("--night") {
        setup.set("theme", Value::string("dark"))
    }
    Ok(setup)
}

pub(crate) fn is_survey(args: &[String]) -> bool {
    args.iter().any(|arg| {
        matches!(
            arg.split('=').next(),
            Some("--all" | "--list" | "--changed")
        )
    })
}

pub fn command(args: &[String]) -> Result<String, String> {
    if is_survey(args) {
        return survey::command(args);
    }
    command_with_fonts(args, Fonts::Fixed)
}

pub(crate) fn command_with_fonts(args: &[String], fonts: Fonts) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend([
        "--case",
        "--platform",
        "--state",
        "--strings",
        "--data",
        "--size",
        "--steps",
        "--focus",
        "--tokens",
        "--scale",
    ]);
    let parsed = Arguments::parse(
        "drive",
        args,
        &options,
        &["--day", "--night", "--rtl", "--frames", "--reduced-motion"],
    )?;
    parsed.require("drive", 1..=1)?;
    let mut config = parsed.runtime_environment()?.measured_with(fonts);
    let file = crate::files::screen(config.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("cannot open {}", parsed.words[0]))?;
    let get = |k: &str| parsed.values.get(k).copied();
    if let Some(platform) = get("--platform")
        && platform != "host"
        && platform != std::env::consts::OS
    {
        return Err(format!(
            "this host runs {}. Run the same request on {platform} for that platform look",
            std::env::consts::OS
        ));
    }
    let setup = setup(&parsed)?;
    let steps = json_option(&parsed, "--steps", "[]")?;
    crate::runner::strings::load_nearby(&file, &mut config.env)?;
    run_at_scale(
        &file,
        &config.env,
        Request {
            case: get("--case").unwrap_or("default"),
            setup,
            frames: parsed.flags.contains("--frames"),
            focus: get("--focus"),
            steps: steps
                .as_list()
                .ok_or("--steps expects at most 100 actions")?,
            json: parsed.json,
            tokens: get("--tokens")
                .unwrap_or("650")
                .parse()
                .map_err(|_| "--tokens requires an integer")?,
        },
        super::scale(&parsed)?,
    )
}
