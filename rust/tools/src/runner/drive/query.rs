use super::{chosen, everything};
use crate::{
    Value, arguments::Arguments, elements::query::find, files, protocol::printed, runner::Fonts,
};

const OPTIONS: [&str; 7] = [
    "--repo",
    "--tokens",
    "--scenario",
    "--width",
    "--profile",
    "--prelude",
    "--library",
];
const TOKENS: i64 = 2000;

/// The answer of `loomc query` for a tool call, as a record.
pub fn tool(
    file: &std::path::Path,
    env: &super::Environment,
    selector: &str,
    tokens: Option<i64>,
    width: Option<f64>,
) -> Result<crate::Record, String> {
    inspect(file, env, selector, tokens, width).map_err(String::from)
}

pub(crate) fn inspect(
    file: &std::path::Path,
    env: &super::Environment,
    selector: &str,
    tokens: Option<i64>,
    width: Option<f64>,
) -> Result<crate::Record, super::InspectionError> {
    let rows = super::chosen_at(file, env, width, "default", |screen| everything(screen, true))?;
    let rows = rows.into_iter().map(|row| row.fields).collect::<Vec<_>>();
    Ok(find(&rows, selector, tokens.unwrap_or(TOKENS))?)
}

pub fn command(args: &[String], fonts: Fonts) -> Result<String, String> {
    let parsed = Arguments::parse("query", args, &OPTIONS, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("query", 2..=2)?;
    let file = files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let rows = chosen(&file, &configured.env, &parsed, |screen| {
        everything(screen, true)
    })?;
    let rows = rows.into_iter().map(|row| row.fields).collect::<Vec<_>>();
    let tokens = parsed.values.get("--tokens").map(|value| value.parse());
    let tokens = tokens.transpose();
    let tokens = tokens.map_err(|_| "--tokens takes an integer")?;
    let mut answer = find(&rows, parsed.words[1], tokens.unwrap_or(TOKENS))?;
    if parsed.json {
        answer.set("ok", Value::Bool(true))
    }
    Ok(printed(&Value::Record(answer)))
}
