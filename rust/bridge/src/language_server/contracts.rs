use super::contract_rules::{self as rules, Outcome, strings};
use loom_compiler::{PropKey, Record, Value, json, language::Fields};
use loom_strings::canonical;
use std::collections::BTreeMap;

fn list(items: impl IntoIterator<Item = String>) -> Value {
    Value::list(items.into_iter().map(|name| Value::string(&name)).collect())
}

fn plan(c: &Value, keys: &[Value], result: &mut Record) -> Result<(), String> {
    let sizes = rules::sizes(c);
    if !sizes.is_empty() {
        let sample = c.string("sample").ok_or("missing sample")?;
        result.set("source", Value::string(&rules::bounds(c, sample, &sizes)));
    }
    let inputs = keys
        .iter()
        .map(|key| {
            let key = PropKey::ALL
                .iter()
                .find(|&&k| *key == Value::Int(k as i64))
                .ok_or("unknown action key")?;
            Ok(Value::list(
                rules::inputs(*key).into_iter().map(Value::list).collect(),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    result.set("inputs", Value::list(inputs));
    Ok(())
}

fn sample(c: &Value, row: &Value, outcome: &mut Outcome) -> Result<(), String> {
    if let Some(issue) = row.string("issue") {
        outcome.failures.push(issue.into());
    }
    let mut frames = BTreeMap::new();
    let mut finite = true;
    for item in row.field("elements").as_list().ok_or("missing elements")? {
        let Some([Value::String(id), Value::String(role), button, frame]) = item.as_list() else {
            return Err("invalid element".into());
        };
        outcome.roles.insert(role.to_string());
        if role.is_empty() && button.is_truthy() {
            outcome.roles.insert("button".into());
        }
        let Some([x, y, w, h]) = frame.as_list() else {
            finite = false;
            frames.entry(canonical(id)).or_insert(None);
            continue;
        };
        let [Some(x), Some(y), Some(w), Some(h)] = [x, y, w, h].map(Value::as_finite_double) else {
            return Err("invalid frame".into());
        };
        frames.entry(canonical(id)).or_insert(Some([x, y, w, h]));
    }
    for id in strings(c, "ids") {
        let key = canonical(id);
        let Some(frame) = frames.get(&key) else {
            continue;
        };
        outcome.ids.insert(key.into_owned());
        if let Some(frame) = frame {
            outcome.frames.entry(id.to_owned()).or_insert(*frame);
        }
    }
    rules::measure(
        &mut outcome.failures,
        &rules::sizes(c),
        |i| {
            row.field("sizes")
                .string(&format!("size.{i}"))?
                .parse()
                .ok()
        },
        |id| frames.get(&canonical(id))?.map(|f| (f[2], f[3])),
    );
    for name in strings(row, "events") {
        outcome.events.insert(name.to_owned());
    }
    for event in row.field("emitted").as_list().ok_or("missing events")? {
        let Some([Value::String(name), Value::Int(n)]) = event.as_list() else {
            return Err("invalid emission".into());
        };
        outcome.emit(c, name, usize::try_from(*n).map_err(|_| "invalid arity")?);
    }
    if let Some(error) = row.string("error") {
        outcome.failures.push(error.into());
    }
    if !finite {
        outcome.failures.push("nonfinite frame".into());
    }
    Ok(())
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let mut result = Record::empty();
    let c = request.field("contract");
    if let Some(keys) = request.field("actions").as_list() {
        plan(c, keys, &mut result)?;
    } else if let Some(rows) = request.field("samples").as_list() {
        let mut outcome = Outcome::default();
        for row in rows {
            sample(c, row, &mut outcome)?;
        }
        if request.field("complete").is_truthy() {
            outcome.complete(c);
        }
        let frames = outcome.frames.into_iter().map(|(id, frame)| {
            (
                id.as_str().into(),
                Value::list(frame.map(Value::Double).to_vec()),
            )
        });
        result.set("frames", Value::Record(Record::from_pairs(frames)));
        result.set("events", list(outcome.events.spellings()));
        result.set("roles", list(outcome.roles.spellings()));
        result.set("fired", list(outcome.fired.spellings()));
        result.set("failures", list(outcome.failures));
        result.set("conditional", Value::list(Vec::new()));
    } else {
        let mut failures: Vec<_> = strings(request, "failures").map(str::to_owned).collect();
        let known: Vec<_> = strings(request, "reference").map(str::to_owned).collect();
        let conditional = rules::suppress(c, &mut failures, Some(&known));
        result.set("failures", list(failures));
        result.set("conditional", list(conditional));
    }
    let mut text = String::new();
    json::write_value(&Value::Record(result), &mut text);
    Ok(text)
}

#[test]
fn equivalent_names_use_the_first_frame_and_count_one_event() {
    let request = json::parse(
        r#"{
            "contract":{"ids":["café"],"roles":["café"],"events":{"café":[0]},"sizes":{"café":{"height":"32"}}},
            "complete":true,
            "samples":[{
                "elements":[["cafe\u0301","cafe\u0301",false,[0,0,80,32]],["café","cafz",false,[0,0,80,48]]],
                "sizes":{"size.0":"32"},"events":["cafe\u0301"],"emitted":[["cafe\u0301",0],["café",0]]
            }]
        }"#,
    )
    .unwrap();
    let report = json::parse(&call(&request).unwrap()).unwrap();
    assert_eq!(report.field("failures"), &Value::list(vec![]));
    assert_eq!(
        report.field("fired"),
        &Value::list(vec![Value::string("cafe\u{301}")])
    );
    assert_eq!(
        report.field("roles"),
        &Value::list(vec![Value::string("cafe\u{301}"), Value::string("cafz")])
    );
    let frame = report.field("frames").field("café").as_list().unwrap();
    assert_eq!(frame[3].as_double(), Some(32.0));
}
