//! Port of `LoomThemeArtifact` (Sources/LoomTools/Portable/ThemeExport.swift).
//!
//! `themes.json` is written with the same bytes as `JSONSerialization` with
//! `.prettyPrinted` and `.sortedKeys`, reusing the tools' Foundation-compatible
//! writer (`export::pretty_with`, `protocol::printed`, `loom_strings::key_order`).

use crate::{Record, Value, export::pretty_with, json, protocol::printed};
use loom_runtime::{display::Rgba, host::TextStyles};
use loom_strings::key_order;
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::Path,
    rc::Rc,
};

const MAX_METADATA_BYTES: u64 = 2 << 20;
const MAX_METADATA_NODES: usize = 65_536;
const MAX_METADATA_DEPTH: usize = 24;

/// Colors are packed (rgb, alpha in 0...1) and fonts are (size, weight).
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub colors: BTreeMap<String, (u32, f64)>,
    pub fonts: Option<TextStyles>,
    pub is_dark: bool,
}

impl Decoded {
    pub fn palette(&self) -> Vec<(String, Rgba)> {
        let color = |(name, &(rgb, alpha)): (&String, &(u32, f64))| {
            let [_, red, green, blue] = unpack(rgb);
            (name.clone(), [red, green, blue, alpha])
        };
        let named = self.colors.iter().filter(|(name, _)| !name.is_empty());
        named.map(color).collect()
    }
}

pub(crate) fn unpack(rgba: u32) -> Rgba {
    rgba.to_be_bytes().map(|c| f64::from(c) / 255.)
}

/// `#rrggbbaa` from 0...1 components; alpha defaults to 1. Nil below three components.
pub fn hex(p: &[f64]) -> Option<String> {
    if p.len() < 3 {
        return None;
    }
    let a = p.get(3).copied().unwrap_or(1.0);
    let byte = |v: f64| format!("{:02x}", ((v * 255.0).round() as i64) as u32);
    Some(format!(
        "#{}{}{}{}",
        byte(p[0]),
        byte(p[1]),
        byte(p[2]),
        byte(a)
    ))
}

pub fn exported(colors: &[(&str, &str)], fonts: &[(&str, f64, &str)], is_dark: bool) -> Record {
    let colors = Record::from_pairs(colors.iter().map(|(k, v)| (Rc::from(*k), Value::string(v))));
    let fonts = Record::from_pairs(fonts.iter().map(|(k, size, weight)| {
        (
            Rc::from(*k),
            Value::list(vec![Value::Double(*size), Value::string(weight)]),
        )
    }));
    Record::from_pairs([
        (Rc::from("colors"), Value::Record(colors)),
        (Rc::from("fonts"), Value::Record(fonts)),
        (Rc::from("isDark"), Value::Bool(is_dark)),
    ])
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(i) => Some(*i as f64),
        Value::Double(d) => Some(*d),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// `#rrggbb` or `#rrggbbaa` packed as 0xRRGGBBAA; other lengths and digits are rejected.
pub(crate) fn hex_rgba(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    if !(bytes.len() == 7 || bytes.len() == 9) || bytes[0] != b'#' {
        return None;
    }
    let mut packed: u32 = 0;
    for &byte in &bytes[1..] {
        packed = packed << 4 | (byte as char).to_digit(16)?;
    }
    Some(if bytes.len() == 9 {
        packed
    } else {
        packed << 8 | 0xff
    })
}

pub fn decode(exported: &Record) -> Option<Decoded> {
    let raw_colors = exported.get("colors")?.as_record()?;
    let mut colors = BTreeMap::new();
    for (name, value) in raw_colors.iter() {
        let text = value.as_str()?;
        if let Some(rgba) = hex_rgba(text) {
            colors.insert(name.to_string(), (rgba >> 8, (rgba & 0xff) as f64 / 255.0));
        }
    }
    let fonts = exported
        .get("fonts")
        .and_then(Value::as_record)
        .and_then(|raw| {
            let mut out = BTreeMap::new();
            for (name, pair) in raw.iter() {
                let items = pair.as_list()?;
                if let [size, weight] = items
                    && let (Some(size), Some(weight)) = (number(size), weight.as_str())
                {
                    out.insert(name.to_string(), (size, weight.to_string()));
                }
            }
            Some(out)
        });
    let is_dark = matches!(exported.get("isDark"), Some(Value::Bool(true)));
    Some(Decoded {
        colors,
        fonts,
        is_dark,
    })
}

/// Themes in `order` (duplicates kept, unknown names skipped); without a valid
/// `order` array, the top-level keys sorted.
pub fn ordered_payloads(json: &Record) -> Vec<(String, &Record)> {
    let order: Option<Vec<String>> = json
        .get("order")
        .and_then(Value::as_list)
        .and_then(|items| {
            items
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect()
        });
    let names = order.unwrap_or_else(|| {
        let mut keys: Vec<String> = json.iter().map(|(k, _)| k.to_string()).collect();
        keys.sort();
        keys
    });
    names
        .into_iter()
        .filter_map(|name| {
            let payload = json.get(&name)?.as_record()?;
            Some((name, payload))
        })
        .collect()
}

fn image_files(directory: &Path) -> Option<Vec<String>> {
    let entries = fs::read_dir(directory.join("images")).ok()?;
    Some(
        entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .collect(),
    )
}

/// Writes `themes.json` and the named PNGs. Skips everything when `themes.json`
/// and every image are already present and identical. Errors are ignored, as in Swift.
pub fn export(
    themes: &[(String, Record)],
    directory: &Path,
    image_names: &[String],
    png: Option<&dyn Fn(&str) -> Option<Vec<u8>>>,
) {
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    for (name, payload) in themes {
        out.insert(name.clone(), Value::Record(payload.clone()));
    }
    out.insert(
        "order".into(),
        Value::list(themes.iter().map(|(name, _)| Value::string(name)).collect()),
    );
    let root = Record::from_pairs(out.into_iter().map(|(k, v)| (Rc::from(k.as_str()), v)));
    let text = pretty_with(&Value::Record(root), printed, key_order);
    let data = text.as_bytes();
    let themes_file = directory.join("themes.json");
    let images = directory.join("images");
    if fs::read(&themes_file).is_ok_and(|old| old == data)
        && let Some(existing) = image_files(directory)
        && image_names
            .iter()
            .all(|name| existing.contains(&format!("{name}.png")))
    {
        return;
    }
    let _ = fs::create_dir_all(&images);
    write_atomic(&themes_file, data);
    let Some(png) = png else { return };
    for name in image_names {
        if let Some(bytes) = png(name) {
            write_atomic(&images.join(format!("{name}.png")), &bytes);
        }
    }
}

fn write_atomic(path: &Path, data: &[u8]) {
    for attempt in 0..32 {
        let temporary =
            path.with_file_name(format!(".loom-theme-{}-{attempt}", std::process::id()));
        let mut file = match fs::File::create_new(&temporary) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return,
        };
        let written = file.write_all(data);
        drop(file);
        if written.is_err() || fs::rename(&temporary, path).is_err() {
            let _ = fs::remove_file(&temporary);
        }
        return;
    }
}

pub fn exported_image_names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = image_files(directory)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.strip_suffix(".png").map(str::to_owned))
        .collect();
    names.sort();
    names
}

fn read_metadata(path: &Path) -> Option<Value> {
    let info = fs::metadata(path).ok()?;
    if !info.is_file() || info.len() == 0 || info.len() > MAX_METADATA_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    json::read(&bytes, MAX_METADATA_NODES, MAX_METADATA_DEPTH, false)
}

pub fn for_appearance(themes: &[(String, Decoded)], is_dark: bool) -> Option<&Decoded> {
    let names = if is_dark {
        ["dark", "night"]
    } else {
        ["light", "day"]
    };
    let mut named = themes
        .iter()
        .filter(|(name, _)| names.contains(&name.to_lowercase().as_str()));
    named.next().map(|(_, theme)| theme)
}

/// Decodable themes from `themes.json` in `order`, skipping malformed ones.
pub fn themes(directory: &Path) -> Vec<(String, Decoded)> {
    let Some(value) = read_metadata(&directory.join("themes.json")) else {
        return Vec::new();
    };
    let Some(json) = value.as_record() else {
        return Vec::new();
    };
    ordered_payloads(json)
        .into_iter()
        .filter_map(|(name, payload)| {
            let mut decoded = decode(payload)?;
            if let Some(fonts) = &mut decoded.fonts {
                for (size, _) in fonts.values_mut() {
                    *size = size.clamp(1., 200.);
                }
            }
            Some((name, decoded))
        })
        .collect()
}
