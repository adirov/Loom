use super::{Fonts, compiled_with, preview::Page};
use crate::{
    Record, Value, arguments::Arguments, budget::Budget, files, protocol::printed,
    scenario::Scenarios,
};
use std::{collections::BTreeMap, fs};

const OPTIONS: [&str; 5] = [
    "--repo",
    "--profile",
    "--prelude",
    "--library",
    "--scenario",
];

fn numbers(values: &BTreeMap<String, f64>) -> Value {
    Value::Record(Record::from_pairs(
        values
            .iter()
            .map(|(name, &value)| (name.as_str().into(), Value::Double(value))),
    ))
}

pub fn command(args: &[String], fonts: Fonts) -> Result<(String, bool), String> {
    let parsed = Arguments::parse("budget", args, &OPTIONS, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("budget", 1..=1)?;
    let file = files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let name = parsed.values.get("--scenario").copied();
    let (mut report, passed) = measure(&file, &configured.env, name.unwrap_or("default"))?;
    if parsed.json {
        report.set("ok", Value::Bool(passed))
    }
    Ok((printed(&Value::Record(report)), passed))
}

/// The report of `loomc budget` and whether the screen passed, shared with the `loom_budget` tool.
pub fn measure(
    file: &std::path::Path,
    env: &crate::check::Environment,
    case: &str,
) -> Result<(Record, bool), String> {
    let scenarios = Scenarios::load(file)?;
    let scenario = scenarios.resolve(case)?;
    let source = fs::read_to_string(file).map_err(|e| e.to_string())?;
    let page = compiled_with(file, &source, env, &env.libraries, false)?;
    let kind = page.document.meta.get("presentation");
    let kind = kind.and_then(Value::as_str).unwrap_or("screen").to_owned();
    let budget = Budget::load(&file.with_extension("budget.json"), &kind)?;
    let measured = Page::new(page, "", env)?.measure(scenario, &budget)?;
    let passed = measured.over.is_empty();
    let over = measured.over.iter().map(|text| Value::string(text));
    let switch = if scenario.update.is_empty() {
        "reopen"
    } else {
        "mock update"
    };
    let report = Record::from_pairs([
        ("kind".into(), Value::string(&kind)),
        ("limits".into(), numbers(&budget.limits)),
        ("measured".into(), numbers(&measured.values)),
        ("samples".into(), Value::Int(measured.samples as i64)),
        ("regressions".into(), Value::list(over.collect())),
        ("passed".into(), Value::Bool(passed)),
        ("scroll".into(), Value::Bool(measured.scrolled)),
        ("switch".into(), Value::string(switch)),
    ]);
    Ok((report, passed))
}
