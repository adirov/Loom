//! The part of `CodeEditorInk` and `DocDetail.swift` the browser document uses: tints, badges and runs as the values of the document.
use super::palette::{self, ColorValue};
use crate::{Record, Value};
use std::rc::Rc;

pub fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Record(Record::from_pairs(
        fields
            .into_iter()
            .map(|(key, value)| (Rc::from(key), value)),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Teal,
    Purple,
    Blue,
    Orange,
    Green,
    Pink,
    Indigo,
    Red,
    Brown,
    Secondary,
    Custom(f64, f64, f64),
}

/// `EditorTint(kind)` for the name of a kind of the library browser.
pub fn tint_of_kind(kind: &str) -> Tint {
    match kind {
        "view" | "source" => Tint::Teal,
        "component" | "async" => Tint::Purple,
        "modifier" => Tint::Blue,
        "token" | "action" => Tint::Orange,
        "state" | "field" => Tint::Green,
        "keyword" | "timer" => Tint::Pink,
        "stdlib" | "pure" | "function" => Tint::Indigo,
        "string" => Tint::Red,
        "library" => Tint::Custom(0.22, 0.50, 0.85),
        "type" => Tint::Custom(0.14, 0.62, 0.72),
        _ => Tint::Brown,
    }
}

/// `EditorTint(access:permission:)`.
pub fn tint_of_access(access: Option<loom_code_editor::Access>, permission: Option<&str>) -> Tint {
    use loom_code_editor::Access;
    if permission.is_some_and(|permission| !permission.is_empty()) {
        return Tint::Blue;
    }
    match access {
        Some(Access::App) => Tint::Red,
        Some(Access::User) => Tint::Orange,
        Some(Access::Public) => Tint::Green,
        None => Tint::Secondary,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BadgeStyle {
    pub white_text: bool,
    pub white_plate: bool,
    pub plate: f64,
    pub border: Option<f64>,
}

impl BadgeStyle {
    pub const SOLID: Self = Self {
        white_text: true,
        white_plate: false,
        plate: 0.92,
        border: None,
    };
    pub const SUBTLE: Self = Self {
        white_text: false,
        white_plate: false,
        plate: 0.18,
        border: Some(0.40),
    };
    pub const SELECTED: Self = Self {
        white_text: true,
        white_plate: true,
        plate: 0.24,
        border: Some(0.45),
    };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    pub text: String,
    pub tint: Tint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Plain,
    Code,
    StrongCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Primary,
    Secondary,
    Tertiary,
    Accent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub face: Face,
    pub ink: Ink,
    pub underlined: bool,
}

impl TextRun {
    pub fn new(text: &str, face: Face, ink: Ink) -> Self {
        Self {
            text: text.into(),
            face,
            ink,
            underlined: false,
        }
    }
}

/// The page of the library browser's detail, what `DocDetail` makes of an entry.
#[derive(Clone, Debug, PartialEq)]
pub struct DocPage {
    pub title: String,
    pub kind: Badge,
    pub trust: Option<Badge>,
    pub category: String,
    pub signature: String,
    pub body: String,
    pub parameters: Option<Vec<TextRun>>,
    pub returns: Option<Vec<TextRun>>,
    pub example: Option<String>,
    pub snippet: Option<String>,
}

/// `CodeEditorInk.hex(_: UInt32, alpha:)`: `#RRGGBB`, and a byte of alpha below 1.
pub fn hex(hex: u32, alpha: f64) -> String {
    let mut text = format!(
        "#{:02X}{:02X}{:02X}",
        hex >> 16 & 255,
        hex >> 8 & 255,
        hex & 255
    );
    if alpha < 1.0 {
        text.push_str(&format!("{:02X}", (alpha * 255.0).round() as u32));
    }
    text
}

pub fn hex_color(value: ColorValue, alpha: f64) -> String {
    hex(value.hex, value.alpha * alpha)
}

pub fn hex_rgb(red: f64, green: f64, blue: f64, alpha: f64) -> String {
    let byte = |part: f64| {
        let low = if part >= 0.0 { part } else { 0.0 };
        (if 1.0 < low { 1.0 } else { low } * 255.0).round() as u32
    };
    hex(byte(red) << 16 | byte(green) << 8 | byte(blue), alpha)
}

fn tint_color(tint: Tint, dark: bool, alpha: f64) -> String {
    let pick = |on_dark: u32, on_light: u32| hex(if dark { on_dark } else { on_light }, alpha);
    match tint {
        Tint::Teal => pick(0x40C8E0, 0x30B0C7),
        Tint::Purple => pick(0xBF5AF2, 0xAF52DE),
        Tint::Blue => pick(0x0A84FF, 0x007AFF),
        Tint::Orange => pick(0xFF9F0A, 0xFF9500),
        Tint::Green => pick(0x30D158, 0x34C759),
        Tint::Pink => pick(0xFF375F, 0xFF2D55),
        Tint::Indigo => pick(0x5E5CE6, 0x5856D6),
        Tint::Red => pick(0xFF453A, 0xFF3B30),
        Tint::Brown => pick(0xAC8E68, 0xA2845E),
        Tint::Secondary => hex_color(palette::secondary(dark), alpha),
        Tint::Custom(red, green, blue) => hex_rgb(red, green, blue, alpha),
    }
}

/// `CodeEditorInk.badge`: the record a badge of the document is made of.
pub fn badge(dark: bool, text: &str, tint: Tint, style: BadgeStyle) -> Value {
    record(vec![
        ("text", Value::string(text)),
        (
            "color",
            Value::string(&if style.white_text {
                "#FFFFFF".to_string()
            } else {
                tint_color(tint, dark, 1.0)
            }),
        ),
        (
            "plate",
            Value::string(&if style.white_plate {
                hex(0xFFFFFF, style.plate)
            } else {
                tint_color(tint, dark, style.plate)
            }),
        ),
        (
            "edge",
            Value::string(&style.border.map_or("#00000000".to_string(), |border| {
                tint_color(tint, dark, border)
            })),
        ),
    ])
}

/// `CodeEditorInk.spans`: the runs with text, as the spans of a text of the document.
pub fn spans(dark: bool, runs: &[TextRun], size: f64, is_selected: bool) -> Value {
    Value::list(
        runs.iter()
            .filter(|run| !run.text.is_empty())
            .map(|run| {
                let ink = if is_selected {
                    "#FFFFFF".to_string()
                } else {
                    hex_color(
                        match run.ink {
                            Ink::Primary => palette::text(dark),
                            Ink::Secondary => palette::secondary(dark),
                            Ink::Tertiary => palette::muted(dark),
                            Ink::Accent => palette::accent(dark),
                        },
                        1.0,
                    )
                };
                record(vec![
                    ("text", Value::string(&run.text)),
                    ("size", Value::Double(size)),
                    ("mono", Value::Bool(run.face != Face::Plain)),
                    (
                        "weight",
                        Value::string(if run.face == Face::StrongCode {
                            "semibold"
                        } else {
                            "regular"
                        }),
                    ),
                    ("color", Value::string(&ink)),
                    ("underline", Value::Bool(run.underlined)),
                ])
            })
            .collect(),
    )
}
