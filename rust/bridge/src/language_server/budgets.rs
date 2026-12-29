use super::budget::{Budget, evaluate};
use loom_compiler::{Record, Value, json, language::Fields};
use std::collections::BTreeMap;

fn fields(value: &Value) -> Result<Vec<(&str, f64)>, String> {
    value
        .as_record()
        .ok_or("missing budget metrics")?
        .iter()
        .map(|(key, v)| Ok((key.as_ref(), v.as_finite_double().ok_or("invalid metric")?)))
        .collect()
}

fn numbers(values: BTreeMap<String, f64>) -> Value {
    Value::Record(Record::from_pairs(
        values
            .into_iter()
            .map(|(k, v)| (k.as_str().into(), Value::Double(v))),
    ))
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let kind = request.string("kind").unwrap_or("screen");
    let mut result = Record::empty();
    if let Some(samples) = request.field("samples").as_list() {
        let samples = samples.iter().map(fields).collect::<Result<Vec<_>, _>>()?;
        let limits = fields(request.field("limits"))?
            .into_iter()
            .map(|(name, n)| (name.to_owned(), n))
            .collect();
        let (measured, over) = evaluate(&limits, &samples);
        result.set("passed", Value::Bool(over.is_empty()));
        result.set(
            "regressions",
            Value::list(over.iter().map(|s| Value::string(s)).collect()),
        );
        result.set("samples", Value::Int(samples.len() as i64));
        result.set("measured", numbers(measured));
        result.set("kind", Value::string(kind));
        result.set("limits", numbers(limits));
    } else {
        let budget = Budget::parse(
            kind,
            request.string("name").unwrap_or_default(),
            request.string("text").map(str::as_bytes),
        )?;
        result.set("limits", numbers(budget.limits));
        result.set("costLimits", numbers(budget.costs));
        if let Some(name) = budget.source {
            result.set("costSource", Value::string(&name))
        }
    }
    let mut text = String::new();
    json::write_value(&Value::Record(result), &mut text);
    Ok(text)
}
