use super::{
    scenario::{Scenario, Scenarios},
    swift::double_description,
};
use loom_compiler::{Value, json, language::Fields};
use std::{fs, path::Path};

pub type Row = Value;

#[derive(Clone, Debug)]
pub struct Candidate {
    pub source: String,
    pub skin: String,
    pub scenario: Scenario,
    pub label: String,
    pub scale: f64,
}

pub fn decode_variants(text: &str) -> Result<Vec<Row>, String> {
    let data = if text.trim().starts_with('[') {
        text.as_bytes().to_vec()
    } else if Path::new(text).exists() {
        fs::read(text).map_err(|e| e.to_string())?
    } else {
        text.as_bytes().to_vec()
    };
    let error = "Expected a JSON array of preview variants";
    match json::read(&data, 1 << 22, 512, false) {
        Some(Value::List(rows)) if rows.iter().all(|row| row.as_record().is_some()) => {
            Ok(rows.to_vec())
        }
        _ => Err(error.into()),
    }
}

fn number(row: &Row, key: &str) -> Option<f64> {
    match row.field(key) {
        Value::Int(n) => Some(*n as f64),
        Value::Double(n) => Some(*n),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

fn prefix(text: &str, count: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut starts: Vec<usize> = vec![];
    for (range, _) in loom_text_tools::clusters(&units, 0..units.len()) {
        if !(range.start > 0 && units[range.start - 1] == 0x0D && units[range.start] == 0x0A) {
            starts.push(range.start);
        }
    }
    match starts.get(count) {
        Some(&end) => String::from_utf16_lossy(&units[..end]),
        None => text.to_string(),
    }
}

pub fn candidates(
    variants: &[Row],
    source: &str,
    scenarios: Option<&Scenarios>,
    skins: &[String],
    edit: impl FnMut(&[Row], &str) -> Result<String, String>,
) -> Result<Vec<Candidate>, String> {
    expanded(variants, source, scenarios, skins, edit)
        .map(|items| items.into_iter().map(|(_, candidate)| candidate).collect())
}

pub fn expanded(
    variants: &[Row],
    source: &str,
    scenarios: Option<&Scenarios>,
    skins: &[String],
    mut edit: impl FnMut(&[Row], &str) -> Result<String, String>,
) -> Result<Vec<(usize, Candidate)>, String> {
    if variants.is_empty() || variants.len() > 12 {
        return Err("Expected 1 to 12 variants".into());
    }
    let mut result = Vec::new();
    for (ordinal, item) in variants.iter().enumerate() {
        let key = item.string("skin").unwrap_or("builtin");
        let theme = item.string("theme");
        if !(key == "builtin" || key == "all" || skins.iter().any(|s| s == key))
            || theme.is_some_and(|t| !["light", "dark", "both"].contains(&t))
        {
            return Err("Unknown skin or theme".into());
        }
        let scale = number(item, "scale").unwrap_or(1.0);
        let mut scenario = match scenarios {
            Some(scenarios) => scenarios
                .resolve(item.string("scenario").unwrap_or("default"))?
                .clone(),
            None => Scenario::default(),
        };
        scenario.width = number(item, "width").or(scenario.width);
        scenario.height = number(item, "height").or(scenario.height);
        if !(0.5..=3.0).contains(&scale)
            || !(1.0..=2048.0).contains(&scenario.width.unwrap_or(400.0))
            || !(1.0..=2048.0).contains(&scenario.height.unwrap_or(700.0))
        {
            return Err("Scale must be 0.5–3 and dimensions 1–2048".into());
        }
        let mut text = source.to_string();
        if item.contains("edits") {
            match item.field("edits").as_list() {
                Some(changes)
                    if !changes.is_empty() && changes.iter().all(|c| c.as_record().is_some()) =>
                {
                    text = edit(changes, source)?
                }
                _ => return Err("Expected candidate edits".into()),
            }
        }
        let themes: Vec<String> = if theme == Some("both") {
            vec!["light".into(), "dark".into()]
        } else {
            vec![
                theme
                    .map(str::to_string)
                    .or_else(|| scenario.theme.clone())
                    .unwrap_or_else(|| "light".into()),
            ]
        };
        let named: Vec<String> = if key == "all" {
            let mut sorted = skins.to_vec();
            sorted.sort_by(|a, b| loom_strings::precedence(a, b));
            std::iter::once("builtin".to_string())
                .chain(sorted)
                .collect()
        } else {
            vec![key.to_string()]
        };
        for skin in &named {
            for name in &themes {
                if result.len() >= 12 {
                    return Err("Expanded sheet exceeds 12 variants".into());
                }
                scenario.theme = Some(name.clone());
                let title = prefix(item.string("label").unwrap_or(""), 48);
                let label = [title.as_str(), skin.as_str(), name.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                result.push((
                    ordinal,
                    Candidate {
                        source: text.clone(),
                        skin: skin.clone(),
                        scenario: scenario.clone(),
                        label,
                        scale,
                    },
                ));
            }
        }
    }
    Ok(result)
}

pub fn tile_label(candidate: &Candidate, width: f64, height: f64) -> String {
    format!(
        "{} · {}×{} @{}x",
        candidate.label,
        width as i64,
        height as i64,
        double_description(candidate.scale)
    )
}
