use super::scenario;
use loom_compiler::{Record, Value, json, language::Fields};
#[cfg(feature = "language-server")]
use loom_tools::preview as expansion;
#[cfg(not(feature = "language-server"))]
#[path = "../../../tools/src/preview/expansion.rs"]
#[allow(dead_code)]
mod expansion;
#[cfg(not(feature = "language-server"))]
use crate::code_editor::swift;

fn candidates(request: &Value) -> Result<Value, String> {
    let variants = request
        .field("variants")
        .as_list()
        .ok_or("missing variants")?;
    let skins = request
        .field("skins")
        .as_list()
        .ok_or("missing skins")?
        .iter()
        .map(|skin| skin.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("invalid skin")?;
    let scenarios = request
        .contains("scenarios")
        .then(|| {
            let mut record = Record::empty();
            record.set("scenarios", request.field("scenarios").clone());
            scenario::Scenarios::from_value(Value::Record(record))
        })
        .transpose()?;
    let tiles = expansion::expanded(variants, "", scenarios.as_ref(), &skins, |_, _| {
        Ok(String::new())
    })?;
    Ok(Value::list(
        tiles
            .into_iter()
            .map(|(index, tile)| {
                let mut result = Record::empty();
                result.set("row", Value::Int(index as i64));
                result.set("label", Value::string(&tile.label));
                result.set("skin", Value::string(&tile.skin));
                result.set(
                    "theme",
                    Value::string(tile.scenario.theme.as_deref().unwrap_or_default()),
                );
                result.set("scale", Value::Double(tile.scale));
                if let Some(width) = tile.scenario.width {
                    result.set("width", Value::Double(width));
                }
                if let Some(height) = tile.scenario.height {
                    result.set("height", Value::Double(height));
                }
                Value::Record(result)
            })
            .collect(),
    ))
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let value = if let Some(input) = request.string("input") {
        Value::list(expansion::decode_variants(input)?)
    } else {
        candidates(request)?
    };
    let mut text = String::new();
    json::write_value(&value, &mut text);
    Ok(text)
}
