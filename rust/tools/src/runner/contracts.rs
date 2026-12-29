use super::{Fonts, Screen, prepare};
use crate::{
    Record, Value,
    arguments::Arguments,
    catalog,
    check::Environment,
    protocol::{Fields, encode},
    scenario::Scenario,
};
use loom_compiler::{
    ActionOp, Document, Lexer, NodeKind, Options, Prelude, PropKey, PropValue, StateSlot,
    TokenKind, Trust, libraries::Libraries,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

type Result<T> = std::result::Result<T, String>;
type Events = BTreeMap<String, BTreeSet<usize>>;
type Names = BTreeSet<String>;

#[derive(Default)]
struct Outcome {
    failures: Vec<String>,
    events: Names,
    fired: Names,
    roles: Names,
    ids: Names,
    frames: BTreeMap<String, [f64; 4]>,
}

fn strings<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    v.field(key)
        .as_list()
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
}

fn events(ops: &[ActionOp], result: &mut Events) {
    for op in ops {
        match op {
            ActionOp::Emit { name, args } => {
                result
                    .entry(name.to_string())
                    .or_default()
                    .insert(args.len());
            }
            ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => events(ops, result),
            ActionOp::IfElse {
                then, otherwise, ..
            } => {
                events(then, result);
                events(otherwise, result)
            }
            _ => {}
        }
    }
}

fn allows(c: &Value, name: &str, count: usize) -> bool {
    c.field("events")
        .field(name)
        .as_list()
        .is_some_and(|a| a.iter().any(|v| *v == Value::Int(count as i64)))
}

fn violation(c: &Value, doc: &Document, slots: &[StateSlot], emits: &Events) -> Option<String> {
    let name = c.string("name")?;
    if doc.state != slots
        || !doc.sources.is_empty()
        || !doc.functions.is_empty()
        || !doc.handlers.is_empty()
    {
        return Some(format!(
            "{name} must be presentation only: no state, sources, handlers or library calls"
        ));
    }
    for (event, arity) in emits {
        let Some(allowed) = c.field("events").field(event).as_list() else {
            return Some(format!(
                "{name} emits {event}, which its contract doesn't list"
            ));
        };
        if arity.iter().any(|n| !allows(c, event, *n)) {
            let counts: Vec<_> = arity.iter().copied().collect();
            let allowed = allowed
                .iter()
                .map(|n| encode(n))
                .collect::<Vec<_>>()
                .join(", ");
            return Some(format!(
                "{name} emits {event} with {counts:?} arguments, the contract allows [{allowed}]"
            ));
        }
    }
    None
}

fn probe(c: &Value, sample: &str) -> Result<(String, Vec<StateSlot>)> {
    let name = c
        .string("name")
        .ok_or("contract is missing a component name")?;
    let (mut source, slots) = probe_state(sample)?;
    source.push_str(&format!("VStack(spacing: 0) {{\n{name}({sample})\nSpacer()\n}}"));
    Ok((source, slots))
}

pub(super) fn probe_component(name: &str, sample: &str) -> Result<(String, Vec<StateSlot>)> {
    let (mut source, slots) = probe_state(sample)?;
    source.push_str(&format!("{name}({sample})"));
    Ok((source, slots))
}

fn probe_state(sample: &str) -> Result<(String, Vec<StateSlot>)> {
    let mut state = Vec::new();
    let mut source = String::new();
    if sample.contains('$') {
        let tokens = Lexer::new(sample, 0, 1)
            .tokens()
            .map_err(|e| e.to_string())?;
        let mut seen = BTreeSet::new();
        for pair in tokens.windows(2) {
            if pair[0].kind == TokenKind::Symbol("$")
                && let TokenKind::Ident(name) = &pair[1].kind
                && seen.insert(name)
            {
                state.push(StateSlot {
                    name: name.as_str().into(),
                    initial: Value::string(""),
                });
                source.push_str(&format!("state {name} = \"\"\n"))
            }
        }
    }
    Ok((source, state))
}

fn run<T>(
    source: &str,
    prelude: &Prelude,
    body: impl FnOnce(&mut Screen<'_>) -> Result<T>,
) -> Result<T> {
    let env = Environment {
        trust: Trust::User,
        libraries: Libraries::default(),
        strings: Default::default(),
        modules: Default::default(),
        prelude: None,
        fonts: Fonts::Fixed,
        themes: Default::default(),
    };
    let options = Options {
        libraries: &env.libraries,
        trust: env.trust,
        prelude: Some(prelude),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let doc = loom_compiler::compile(source, &options)
        .map_err(|e| e.to_string())?
        .document;
    let prepared = prepare(doc, &env.libraries, &env, Default::default())?;
    Screen::run(
        &prepared,
        &Scenario {
            width: Some(400.),
            height: Some(640.),
            ..Default::default()
        },
        body,
    )
}

fn sizes(
    c: &Value,
    sample: &str,
    prelude: &Prelude,
    screen: &Screen,
    result: &mut Outcome,
) -> Result<()> {
    let Some(sizes) = c.field("sizes").as_record() else {
        return Ok(());
    };
    let rules: Vec<_> = sizes
        .iter()
        .flat_map(|(id, values)| {
            values
                .as_record()
                .into_iter()
                .flat_map(|entries| entries.iter())
                .filter_map(move |(key, v)| v.as_str().map(|expr| (&**id, &**key, expr)))
        })
        .collect();
    if rules.is_empty() {
        return Ok(());
    }
    let params = strings(c, "parameters").collect::<Vec<_>>().join(", ");
    let probes = rules
        .iter()
        .enumerate()
        .map(|(i, (_, _, expression))| format!("Text(str({expression})).id(\"size.{i}\")"))
        .collect::<Vec<_>>()
        .join("\n");
    let source = format!(
        "component SampleBounds({params}) {{ VStack {{\n{probes}\n}} }}\nSampleBounds({sample})"
    );
    run(&source, prelude, |host| {
        for (i, (id, key, expression)) in rules.iter().enumerate() {
            let expected = host
                .index(&format!("size.{i}"))
                .and_then(|i| host.property(i, PropKey::Text))
                .and_then(|s| s.as_str()?.parse::<f64>().ok())
                .filter(|n| n.is_finite());
            let (Some(index), Some(expected)) = (screen.index(id), expected) else {
                result
                    .failures
                    .push(format!("size {id}.{key} could not evaluate {expression}"));
                continue;
            };
            let frame = screen.viewport.bounds(index).0;
            let actual = if key.to_lowercase().contains("height") {
                frame.height
            } else {
                frame.width
            };
            let valid = if key.starts_with("min") {
                actual >= expected - 0.01
            } else if key.starts_with("max") {
                actual <= expected + 0.01
            } else {
                (actual - expected).abs() < 0.01
            };
            if !valid {
                result.failures.push(format!(
                    "size {id}.{key} measured {actual:?}, expected {expected:?}"
                ))
            }
        }
        Ok(())
    })
}

fn inputs(key: PropKey) -> Vec<Vec<Value>> {
    match key {
        PropKey::OnScrub | PropKey::OnDrag => ["start", "move", "end"]
            .into_iter()
            .map(|phase| {
                let mut args = vec![Value::string(phase)];
                if key == PropKey::OnDrag {
                    args.extend([1; 10].map(Value::Int))
                } else {
                    args.push(Value::Double(0.5))
                }
                args
            })
            .collect(),
        PropKey::OnPress | PropKey::OnHover => [true, false]
            .into_iter()
            .map(|b| vec![Value::Bool(b), Value::Int(1), Value::Int(1)])
            .collect(),
        _ => vec![vec![Value::Int(1); 3]],
    }
}

fn exercise(c: &Value, prelude: &Prelude) -> Result<Outcome> {
    let mut result = Outcome::default();
    for sample in c.string("sample").into_iter().chain(strings(c, "variants")) {
        let (source, slots) = probe(c, sample)?;
        run(&source, prelude, |screen| {
            let mut emitted = Events::new();
            for a in &screen.doc.actions {
                events(&a.ops, &mut emitted)
            }
            if let Some(issue) = violation(c, screen.doc, &slots, &emitted) {
                result.failures.push(issue)
            }
            let mut visited = BTreeSet::new();
            let mut actions = Vec::new();
            let mut finite = true;
            let mut drawn = BTreeMap::new();
            for (i, inst) in screen.runtime.instances().iter().enumerate() {
                let Some(node) = screen.doc.nodes.get(inst.node.0 as usize) else {
                    continue;
                };
                if let Some(Value::String(id)) = screen.property(i, PropKey::Id) {
                    result.ids.insert(id.to_string());
                    let f = screen.viewport.bounds(i).0;
                    drawn
                        .entry(id.to_string())
                        .or_insert([f.x, f.y, f.width, f.height]);
                }
                let role = screen.property(i, PropKey::AccessibilityRole);
                let role = role.as_ref().and_then(Value::as_str).unwrap_or("");
                result.roles.insert(role.to_owned());
                if role.is_empty() && node.kind == NodeKind::Button {
                    result.roles.insert("button".into());
                }
                let f = screen.viewport.bounds(i).0;
                finite &= [f.x, f.y, f.width, f.height]
                    .into_iter()
                    .all(f64::is_finite);
                if !emitted.is_empty() {
                    for p in &node.props {
                        if let PropValue::Action(a) = p.value
                            && visited.insert(a)
                        {
                            actions.push((i, p.key))
                        }
                    }
                }
            }
            for (id, frame) in drawn {
                result.frames.entry(id).or_insert(frame);
            }
            sizes(c, sample, prelude, screen, &mut result)?;
            result.events.extend(emitted.into_keys());
            screen.events.clear();
            let mut last_action_error: Option<String> = None;
            for (i, key) in actions {
                for args in inputs(key) {
                    if let Err(err) = screen.activate(i, key, &args) {
                        last_action_error = Some(err);
                    }
                }
            }
            for (name, args) in &screen.events {
                if allows(c, name, args.len()) {
                    result.fired.insert(name.clone());
                } else {
                    result
                        .failures
                        .push(format!("unexpected event {name}/{}", args.len()))
                }
            }
            if let Some(err) = last_action_error {
                result.failures.push(err);
            }
            if !finite {
                result.failures.push("nonfinite frame".into())
            }
            Ok(())
        })?;
    }
    for id in strings(c, "ids").filter(|id| !result.ids.contains(*id)) {
        result.failures.push(format!("missing id {id}"))
    }
    for role in strings(c, "roles").filter(|role| !result.roles.contains(*role)) {
        result.failures.push(format!("missing role {role}"))
    }
    if let Some(events) = c.field("events").as_record() {
        for (name, _) in events.iter().filter(|(k, _)| !result.fired.contains(&***k)) {
            let reason = if result.events.contains(&**name) {
                "did not fire"
            } else {
                "missing"
            };
            result.failures.push(format!("event {reason} {name}"))
        }
    }
    Ok(result)
}

fn compare(
    c: &Value,
    prelude: &Prelude,
    reference: Option<&Prelude>,
) -> Result<(Outcome, Vec<String>)> {
    let mut current = exercise(c, prelude)?;
    let mut conditional = Vec::new();
    if !current.failures.is_empty()
        && let Some(reference) = reference
    {
        let base = if std::ptr::eq(prelude, reference) {
            None
        } else {
            Some(exercise(c, reference)?)
        };
        let prefix = format!("{} emits ", c.string("name").unwrap_or_default());
        current.failures.retain(|error| {
            if (error.starts_with("event ") || error.starts_with(&prefix))
                && base.as_ref().is_none_or(|v| v.failures.contains(error))
            {
                conditional.push(error.clone());
                false
            } else {
                true
            }
        })
    }
    Ok((current, conditional))
}

pub fn command(args: &[String]) -> Result<(String, bool)> {
    let parsed = Arguments::parse(
        "contract-test",
        args,
        &[
            "--repo",
            "--profile",
            "--contracts",
            "--prelude",
            "--reference",
        ],
        &[],
    )?;
    if parsed.words.len() > 1 {
        return Err("Expected at most one component name".into());
    }
    let mut config = parsed.environment()?;
    let mut contracts = match parsed.values.get("--contracts") {
        Some(path) => catalog::load(Path::new(path))?,
        None => config
            .profile
            .as_mut()
            .map(|p| std::mem::take(&mut p.contracts))
            .unwrap_or_default(),
    };
    if let Some(&name) = parsed.words.first() {
        let c = contracts
            .remove(name)
            .ok_or_else(|| format!("Unknown component {name}"))?;
        contracts.clear();
        contracts.insert(name.to_owned(), c);
    }
    if contracts.is_empty() {
        return Err("Empty contract catalog".into());
    }
    let prelude = match config.env.prelude {
        Some(p) => p,
        None => Prelude::parse("").map_err(|e| e.to_string())?,
    };
    let reference = if let Some(path) = parsed.values.get("--reference") {
        Some(fs::read_to_string(path).map_err(|e| e.to_string())?)
    } else {
        config.profile.and_then(|p| p.reference_prelude)
    };
    let active = config
        .prelude
        .as_ref()
        .map(|(_, source)| source.as_str())
        .unwrap_or_default();
    let distinct = reference
        .as_deref()
        .filter(|&source| source != active)
        .map(Prelude::parse)
        .transpose()
        .map_err(|e| e.to_string())?;
    let reference = reference
        .as_ref()
        .map(|_| distinct.as_ref().unwrap_or(&prelude));
    drop(config.prelude);
    let mut failures = Record::empty();
    let mut conditional = Record::empty();
    let mut fired = 0;
    let list = |v: Vec<String>| Value::list(v.iter().map(|s| Value::string(s)).collect());
    for (key, c) in &contracts {
        match compare(c, &prelude, reference) {
            Ok((outcome, shared)) => {
                fired += outcome.fired.len();
                if !outcome.failures.is_empty() {
                    failures.set(key, list(outcome.failures))
                }
                if !shared.is_empty() {
                    conditional.set(key, list(shared))
                }
            }
            Err(error) => failures.set(key, list(vec![error])),
        }
    }
    let passed = failures.is_empty();
    let mut report = Record::empty();
    report.set("checked", Value::Int(contracts.len() as i64));
    report.set("conditional", Value::Record(conditional));
    report.set("events", Value::Int(fired as i64));
    report.set("failures", Value::Record(failures));
    if parsed.json {
        report.set("ok", Value::Bool(passed))
    }
    report.set("passed", Value::Bool(passed));
    Ok((encode(&Value::Record(report)), passed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: &str = r#"component Action(h = 32) { Text("Open").frame(height: h).id("press").accessibility(role: "button").onTap { emit("open") } }"#;
    const BROKEN: &str =
        r#"component Action(h = 32) { Text("Open").frame(height: 32).id("press") }"#;
    const CATALOG: &str = r#"{"Action":{"family":"test","version":1,"summary":"","parameters":["h = 32"],"sample":"","variants":["h: 48"],"ids":["press"],"roles":["button"],"events":{"open":[0]},"sizes":{"press":{"height":"h"}}},"Missing":{"family":"test","version":1,"summary":"","parameters":[],"sample":""}}"#;

    #[test]
    fn variants_check_events_roles_and_sizes() {
        let catalog = catalog::decode(CATALOG.as_bytes()).unwrap();
        let button = Prelude::parse(BUTTON).unwrap();
        let valid = exercise(&catalog["Action"], &button).unwrap();
        assert!(valid.failures.is_empty());
        assert_eq!(valid.fired.len(), 1);
        assert!(valid.fired.contains("open"));
        assert_eq!(
            exercise(&catalog["Missing"], &button).err().unwrap(),
            "2:1: unknown view Missing"
        );
        let broken = exercise(&catalog["Action"], &Prelude::parse(BROKEN).unwrap()).unwrap();
        assert_eq!(
            broken.failures,
            [
                "size press.height measured 32.0, expected 48.0",
                "missing role button",
                "event missing open"
            ]
        );
    }

    #[test]
    fn references_only_suppress_shared_event_problems() {
        let catalog = catalog::decode(CATALOG.as_bytes()).unwrap();
        let button = Prelude::parse(BUTTON).unwrap();
        let silent =
            Prelude::parse(BUTTON.replace(".onTap { emit(\"open\") }", "").as_str()).unwrap();
        let (result, conditional) = compare(&catalog["Action"], &silent, Some(&silent)).unwrap();
        assert!(result.failures.is_empty());
        assert_eq!(conditional, ["event missing open"]);
        let (result, conditional) = compare(&catalog["Action"], &silent, Some(&button)).unwrap();
        assert!(conditional.is_empty());
        assert_eq!(result.failures, ["event missing open"]);
        let broken = Prelude::parse(BROKEN).unwrap();
        let (result, conditional) = compare(&catalog["Action"], &broken, Some(&broken)).unwrap();
        assert_eq!(conditional, ["event missing open"]);
        assert_eq!(result.failures.len(), 2);
    }

    #[test]
    fn registry_alias_and_invalid_cli_arguments() {
        let folder = std::env::temp_dir().join(format!("contract-cli-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let catalog = folder.join("catalog.json");
        let prelude = folder.join("prelude.loom");
        fs::write(&prelude, BUTTON).unwrap();
        fs::write(&catalog,r#"{"version":1,"contracts":{"Primary":{"component":"Action","family":"test","version":1,"summary":"","parameters":["h = 32"],"sample":"","events":{"open":[0]}}}}"#).unwrap();
        let run = |args: &[&str]| command(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let args = &[
            "Primary",
            "--contracts",
            catalog.to_str().unwrap(),
            "--prelude",
            prelude.to_str().unwrap(),
            "--json",
        ];
        assert_eq!(run(args).unwrap(),(r#"{"checked":1,"conditional":{},"events":1,"failures":{},"ok":true,"passed":true}"#.into(),true));
        for invalid in [
            r#"{"version":2,"contracts":{}}"#,
            r#"{"version":1,"contracts":{},"contracts":{}}"#,
        ] {
            fs::write(&catalog, invalid).unwrap();
            assert!(run(args).is_err())
        }
        fs::write(&catalog, CATALOG).unwrap();
        let path = catalog.to_str().unwrap();
        for bad in [
            vec![],
            vec!["--contracts"],
            vec!["--bad"],
            vec!["a", "b"],
            vec!["--contracts", path, "Unknown"],
            vec!["--profile", "no-profile"],
            vec!["--contracts", path, "--contracts", path],
        ] {
            assert!(run(&bad).is_err())
        }
        for key in ["contracts", "referencePrelude"] {
            fs::write(
                folder.join("profile.json"),
                format!(r#"{{"name":"test","libraries":[],"{key}":"../outside"}}"#),
            )
            .unwrap();
            assert!(
                run(&["--profile", folder.to_str().unwrap()])
                    .unwrap_err()
                    .contains("outside the profile")
            )
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn duplicate_ids_report_first_element_frame() {
        let source = r#"component Dup() { VStack(spacing: 0) { Text("First").frame(width: 40, height: 10).id("dup") Text("Second").frame(width: 80, height: 30).id("dup") } }"#;
        let catalog = catalog::decode(
            r#"{"Dup":{"family":"test","version":1,"summary":"","parameters":[],"sample":"","ids":["dup"]}}"#
                .as_bytes(),
        )
        .unwrap();
        let prelude = Prelude::parse(source).unwrap();
        let report = test(&catalog["Dup"], Some(&prelude), None, "").unwrap();
        assert_eq!(report.field("passed"), &Value::Bool(true));
        let frame = report.field("frames").field("dup").as_list().unwrap();
        assert_eq!(frame.len(), 4);
        assert_eq!(frame[2], Value::Double(40.0));
        assert_eq!(frame[3], Value::Double(10.0));
    }

    #[test]
    fn action_error_is_recorded_without_dropping_other_checks() {
        let source = r#"component Mixed() { VStack { Text("Open").id("open").accessibility(role: "button").onTap { emit("open") } Text("Boom").id("boom").onTap { for i in range(200000) { let n = i } } } }"#;
        let catalog = catalog::decode(
            r#"{"Mixed":{"family":"test","version":1,"summary":"","parameters":[],"sample":"","ids":["open","missing"],"roles":["button","link"],"events":{"open":[0],"never":[0]}}}"#
                .as_bytes(),
        )
        .unwrap();
        let prelude = Prelude::parse(source).unwrap();
        let outcome = exercise(&catalog["Mixed"], &prelude).unwrap();
        assert!(outcome.fired.contains("open"));
        assert!(
            outcome
                .failures
                .iter()
                .any(|f| f.contains("instruction limit")),
            "expected action error in {:?}",
            outcome.failures
        );
        assert!(outcome.failures.contains(&"missing id missing".to_string()));
        assert!(outcome.failures.contains(&"missing role link".to_string()));
        assert!(
            outcome
                .failures
                .contains(&"event missing never".to_string())
        );
    }

    #[test]
    fn malformed_sizes_entries_do_not_panic() {
        let contract = crate::json::read(
            br#"{"name":"Action","family":"test","version":1,"summary":"","parameters":["h = 32"],"sample":"","ids":["press"],"events":{"open":[0]},"sizes":{"bad":123,"press":{"width":42,"height":"h"}}}"#,
            65_536,
            24,
            true,
        )
        .unwrap();
        let prelude = Prelude::parse(BUTTON).unwrap();
        let outcome = exercise(&contract, &prelude).unwrap();
        assert!(outcome.failures.is_empty(), "{:?}", outcome.failures);
    }
}

/// The report of the `loom_contract_test` tool for one component of the profile: the same
/// checks as the command, with the frames of the ids the sample drew.
pub fn test(
    c: &Value,
    prelude: Option<&Prelude>,
    reference: Option<&str>,
    active: &str,
) -> Result<Value> {
    let empty;
    let prelude = match prelude {
        Some(p) => p,
        None => {
            empty = Prelude::parse("").map_err(|e| e.to_string())?;
            &empty
        }
    };
    let distinct = reference
        .filter(|&source| source != active)
        .map(Prelude::parse)
        .transpose()
        .map_err(|e| e.to_string())?;
    let reference = reference.map(|_| distinct.as_ref().unwrap_or(prelude));
    let (outcome, conditional) = compare(c, prelude, reference)?;
    let list = |v: Vec<String>| Value::list(v.iter().map(|s| Value::string(s)).collect());
    let frames = outcome.frames.iter().map(|(id, f)| {
        let numbers = f.iter().map(|n| Value::Double(*n)).collect();
        (id.as_str().into(), Value::list(numbers))
    });
    let mut report = Record::empty();
    report.set("passed", Value::Bool(outcome.failures.is_empty()));
    report.set("failures", list(outcome.failures));
    report.set("frames", Value::Record(Record::from_pairs(frames)));
    report.set("conditional", list(conditional));
    report.set("fired", list(outcome.fired.into_iter().collect()));
    Ok(Value::Record(report))
}
