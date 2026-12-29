use super::scenario::{Scenario, Scenarios};
use loom_compiler::{Record, Value, json, language::Fields};
use std::collections::BTreeMap;

fn record(fields: &BTreeMap<String, Value>) -> Value {
    Value::Record(Record::from_pairs(
        fields.iter().map(|(k, v)| (k.as_str().into(), v.clone())),
    ))
}

fn export(s: &Scenario) -> Value {
    let mut fields = Record::empty();
    fields.set("state", record(&s.state));
    fields.set("update", record(&s.update));
    fields.set("libraries", record(&s.libraries));
    fields.set("strings", record(&s.strings));
    fields.set("actions", Value::list(s.actions.clone()));
    for (name, value) in [("theme", &s.theme), ("direction", &s.direction)] {
        if let Some(v) = value {
            fields.set(name, Value::string(v))
        }
    }
    for (name, value) in [("width", s.width), ("height", s.height)] {
        if let Some(v) = value {
            fields.set(name, Value::Double(v))
        }
    }
    Value::Record(fields)
}

fn parse(source: &str) -> Result<Scenarios, String> {
    #[cfg(feature = "language-server")]
    return Scenarios::loom(source);
    #[cfg(not(feature = "language-server"))]
    {
        use loom_compiler::{
            Expr,
            fixture::expression::{Constant, evaluate},
            vm,
        };
        Scenarios::parse(source, |expr| {
            evaluate(expr, &Constant, |ops| {
                Ok(vm::eval(&Expr::new(ops), &[], &[], &mut 0))
            })
        })
    }
}

pub(super) fn profile(request: &Value) -> Result<String, String> {
    let mut text = String::new();
    if let Some(states) = request.field("profile").as_list() {
        let slots = states.iter().filter_map(|entry| {
            let [name, value] = entry.as_list()? else {
                return None;
            };
            Some((name.as_str()?, value))
        });
        let mut result = Record::empty();
        if let Some((name, value)) = super::scenario::profile_change(slots) {
            result.set(&name, value);
        }
        json::write_value(&Value::Record(result), &mut text);
        return Ok(text);
    }
    let steps = [false, true].map(|end| {
        let steps = super::scenario::profile_scroll(end);
        Value::list(steps.map(Value::Double).to_vec())
    });
    json::write_value(&Value::list(steps.to_vec()), &mut text);
    Ok(text)
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let mut text = String::new();
    if let Some(base) = request.field("base").as_record() {
        let mut s = Scenario::default();
        s.apply(base)?;
        if let Some(add) = request.field("apply").as_record() {
            s.apply(add)?;
            json::write_value(&export(&s), &mut text);
        } else {
            let has = |key: &str, name: &str| {
                request.field(key).as_list().is_some_and(|list| {
                    list.iter()
                        .any(|v| v.as_str().is_some_and(|s| loom_strings::equal(s, name)))
                })
            };
            s.validate_names(|name| has("slots", name), |name| has("functions", name))?;
        }
        return Ok(text);
    }
    let all = if let Some(source) = request.string("source") {
        parse(source)?
    } else {
        Scenarios::from_value(request.field("input").clone())?
    };
    text.push('[');
    for name in all.names() {
        if text.len() > 1 {
            text.push(',')
        }
        let mut item = Record::empty();
        item.set("name", Value::string(name));
        item.set("scenario", export(all.resolve(name)?));
        json::write_value(&Value::Record(item), &mut text);
        if text.len() > 128 << 20 {
            return Err("scenario data exceeds its size limit".into());
        }
    }
    text.push(']');
    Ok(text)
}
