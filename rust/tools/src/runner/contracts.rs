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
    ActionOp, Document, NodeKind, Options, Prelude, PropKey, PropValue, StateSlot,
    Trust, libraries::Libraries,
};
use loom_strings::canonical;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

type Result<T> = std::result::Result<T, String>;
type Events = BTreeMap<String, BTreeSet<usize>>;
use super::contract_rules::{self, Outcome, allows, inputs, strings};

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
    source.push_str(&format!(
        "VStack(spacing: 0) {{\n{name}({sample})\nSpacer()\n}}"
    ));
    Ok((source, slots))
}

pub(super) fn probe_component(name: &str, sample: &str) -> Result<(String, Vec<StateSlot>)> {
    let (mut source, slots) = probe_state(sample)?;
    source.push_str(&format!("{name}({sample})"));
    Ok((source, slots))
}

fn probe_state(sample: &str) -> Result<(String, Vec<StateSlot>)> {
    let (source, names) = loom_compiler::probe_declarations(sample).map_err(|e| e.to_string())?;
    let state = names.into_iter().map(|name| StateSlot {
        name: name.as_str().into(),
        initial: Value::string(""),
    }).collect();
    Ok((source, state))
}

fn compile_document(
    source: &str,
    prelude: Option<&Prelude>,
    libraries: &Libraries,
) -> Result<Document> {
    let options = Options {
        libraries,
        trust: Trust::User,
        prelude,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .map(|compiled| compiled.document)
        .map_err(|error| error.to_string())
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
    let doc = compile_document(source, Some(prelude), &env.libraries)?;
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
    let rules = contract_rules::sizes(c);
    if rules.is_empty() {
        return Ok(());
    }
    let source = contract_rules::bounds(c, sample, &rules);
    run(&source, prelude, |host| {
        contract_rules::measure(
            &mut result.failures,
            &rules,
            |i| {
                host.index(&format!("size.{i}"))
                    .and_then(|i| host.property(i, PropKey::Text))
                    .and_then(|s| s.as_str()?.parse().ok())
            },
            |id| {
                let frame = screen.viewport.bounds(screen.index(id)?).0;
                Some((frame.width, frame.height))
            },
        );
        Ok(())
    })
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
            for (i, inst) in screen.runtime.instances().iter().enumerate() {
                let Some(node) = screen.doc.nodes.get(inst.node.0 as usize) else {
                    continue;
                };
                if let Some(Value::String(id)) = screen.property(i, PropKey::Id)
                    && result.ids.insert(canonical(&id).into_owned())
                {
                    let f = screen.viewport.bounds(i).0;
                    result
                        .frames
                        .insert(id.to_string(), [f.x, f.y, f.width, f.height]);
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
            sizes(c, sample, prelude, screen, &mut result)?;
            for name in emitted.into_keys() {
                result.events.insert(name);
            }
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
                result.emit(c, name, args.len());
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
    result.complete(c);
    Ok(result)
}

fn exact_empty_fallback(c: &Value, prelude: &Prelude, reference: &Prelude) -> bool {
    if !matches!(c.field("allowsEmptyFallback"), Value::Bool(true))
        || strings(c, "parameters").next().is_some()
        || strings(c, "variants").next().is_some()
        || c.string("sample") != Some("")
    {
        return false;
    }
    let Some(name) = c.string("name") else {
        return false;
    };
    let Ok((source, _)) = probe_component(name, "") else {
        return false;
    };
    let libraries = Libraries::default();
    let encoded = |source, prelude| {
        compile_document(source, prelude, &libraries)
            .ok()
            .and_then(|doc| doc.encoded().ok())
    };
    let Some(empty) = encoded("Spacer().frame(width: 0, height: 0)", None) else {
        return false;
    };
    encoded(&source, Some(prelude)).is_some_and(|doc| doc == empty)
        && (std::ptr::eq(prelude, reference)
            || encoded(&source, Some(reference)).is_some_and(|doc| doc == empty))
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
        let empty_fallback = current
            .failures
            .iter()
            .any(|error| error.starts_with("missing role "))
            && exact_empty_fallback(c, prelude, reference);
        if empty_fallback {
            current.failures.retain(|error| {
                !error.starts_with("missing role ")
                    || base
                        .as_ref()
                        .is_some_and(|value| !value.failures.contains(error))
            });
        }
        conditional = contract_rules::suppress(
            c,
            &mut current.failures,
            base.as_ref().map(|v| v.failures.as_slice()),
        );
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
    fn a_fired_reference_event_cannot_excuse_its_loss_under_an_equivalent_name() {
        let lost = Prelude::parse(&BUTTON.replace(".onTap { emit(\"open\") }", "")).unwrap();
        for (required, emitted) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
            let catalog = catalog::decode(CATALOG.replace("open", required).as_bytes()).unwrap();
            let contract = &catalog["Action"];
            let reference = Prelude::parse(&BUTTON.replace("open", emitted)).unwrap();
            let (result, conditional) = compare(contract, &lost, Some(&reference)).unwrap();
            assert_eq!(result.failures, [format!("event missing {required}")]);
            assert!(conditional.is_empty());
            let live = exercise(contract, &reference).unwrap();
            assert!(live.failures.is_empty());
            assert_eq!(live.fired.len(), 1);
        }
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
    fn explicit_empty_fallback_preserves_visible_and_other_contract_checks() {
        let c = catalog::decode(
            br#"{"Close":{"family":"test","version":1,"summary":"","parameters":[],"sample":"","roles":["button"],"allowsEmptyFallback":true}}"#,
        )
        .unwrap();
        let contract = &c["Close"];
        let empty =
            Prelude::parse("component Close() { Spacer().frame(width: 0, height: 0) }").unwrap();
        let another_empty = Prelude::parse("component Close() { Spacer().frame(width: 0, height: 0) }\ncomponent Extra() { Text(\"unused\") }").unwrap();
        let visible =
            Prelude::parse(r#"component Close() { Text("Close").accessibility(role: "button") }"#)
                .unwrap();
        let missing = Prelude::parse(r#"component Close() { Text("Close") }"#).unwrap();
        let nonempty =
            Prelude::parse("component Close() { Spacer().frame(width: 44, height: 32) }").unwrap();
        let invisible_text =
            Prelude::parse(r#"component Close() { Text("Close").frame(width: 0, height: 0) }"#)
                .unwrap();
        for (active, reference, passed) in [
            (&empty, Some(&empty), true),
            (&another_empty, Some(&empty), true),
            (&visible, Some(&empty), true),
            (&missing, Some(&empty), false),
            (&missing, Some(&missing), false),
            (&empty, None, false),
            (&nonempty, Some(&empty), false),
            (&empty, Some(&visible), false),
            (&invisible_text, Some(&empty), false),
        ] {
            let (result, conditional) = compare(contract, active, reference).unwrap();
            assert_eq!(result.failures.is_empty(), passed, "{:?}", result.failures);
            assert!(conditional.is_empty());
        }
        for value in [Value::Bool(false), Value::Null, Value::string("true")] {
            let mut strict = contract.as_record().unwrap().clone();
            strict.set("allowsEmptyFallback", value);
            let (result, _) = compare(&Value::Record(strict), &empty, Some(&empty)).unwrap();
            assert_eq!(result.failures, ["missing role button"]);
        }
        for key in ["parameters", "variants"] {
            let mut strict = contract.as_record().unwrap().clone();
            strict.set(
                key,
                Value::list(vec![Value::string(if key == "parameters" {
                    "h = 0"
                } else {
                    ""
                })]),
            );
            let (result, _) = compare(&Value::Record(strict), &empty, Some(&empty)).unwrap();
            assert_eq!(result.failures, ["missing role button"]);
        }
        let mut with_id = contract.as_record().unwrap().clone();
        with_id.set("ids", Value::list(vec![Value::string("required")]));
        let (result, _) = compare(&Value::Record(with_id), &empty, Some(&empty)).unwrap();
        assert_eq!(result.failures, ["missing id required"]);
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
    report.set("fired", list(outcome.fired.spellings()));
    Ok(Value::Record(report))
}
