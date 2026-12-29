use crate::{Record, Value, files, json, scenario::Scenario, theme_export::hex_rgba};
use loom_runtime::display::Rgba;
use std::path::Path;

fn entry(value: &Value) -> Option<(bool, &Record)> {
    let slot = value.as_record()?;
    let Value::Bool(dark) = slot.get("isDark")? else {
        return None;
    };
    for (_, font) in slot.get("fonts")?.as_record()?.iter() {
        let [Value::Int(_) | Value::Double(_), weight, ..] = font.as_list()? else {
            return None;
        };
        weight.as_str()?;
    }
    let colors = slot.get("colors")?.as_record()?;
    colors
        .iter()
        .all(|(_, v)| v.as_str().is_some())
        .then_some((*dark, colors))
}

fn unpack(rgba: u32) -> Rgba {
    rgba.to_be_bytes().map(|c| f64::from(c) / 255.)
}

pub(super) fn load(value: &str, scenario: &mut Scenario) -> Result<Vec<(String, Rgba)>, String> {
    let lower = value.to_ascii_lowercase();
    let (path, name) = if let Some(index) = lower.find(".json:") {
        (Some(&value[..index + 5]), &value[index + 6..])
    } else if lower.ends_with(".json") {
        let dark = scenario.theme.as_deref() == Some("dark");
        (Some(value), if dark { "Night" } else { "Day" })
    } else {
        (None, value)
    };
    let mut colors = Vec::new();
    let dark = if let Some(path) = path {
        let bytes = files::bytes(Path::new(path), 2 << 20, false)?;
        let Some(Value::Record(slots)) = json::read(&bytes, 65536, 24, true) else {
            return Err(format!("invalid themes file {path}"));
        };
        let Some((dark, raw)) = slots.get(name).and_then(entry) else {
            let mut names = slots
                .iter()
                .filter_map(|(k, v)| entry(v).map(|_| k.to_string()))
                .collect::<Vec<_>>();
            names.sort();
            return Err(format!(
                "no theme {name} in {path}; available: {}",
                names.join(", ")
            ));
        };
        for (key, color) in raw.iter() {
            let text = color.as_str().unwrap();
            let rgba = hex_rgba(text).ok_or_else(|| format!("bad color {text} for {key}"))?;
            colors.push((key.to_string(), unpack(rgba)));
        }
        dark
    } else {
        matches!(name, "Night" | "dark")
    };
    if !dark {
        for token in ["background", "groupedBackground"] {
            if !colors.iter().any(|(key, _)| key == token) {
                colors.push((token.into(), unpack(0xefeff3ff)));
            }
        }
    }
    scenario.theme = Some(if dark { "dark" } else { "light" }.into());
    Ok(colors)
}
