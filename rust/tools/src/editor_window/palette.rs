//! `EditorDesignPalette` of `EditorWindowPortable.swift`.
use std::collections::BTreeMap;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ColorValue {
    pub hex: u32,
    pub alpha: f64,
}

impl ColorValue {
    pub const fn new(hex: u32) -> Self {
        Self { hex, alpha: 1.0 }
    }

    pub const fn with_alpha(hex: u32, alpha: f64) -> Self {
        Self { hex, alpha }
    }
}

const fn pick(dark: bool, on_dark: ColorValue, on_light: ColorValue) -> ColorValue {
    if dark { on_dark } else { on_light }
}

macro_rules! colors {
    ($($name:ident: $dark:expr, $light:expr;)*) => {
        $(pub const fn $name(dark: bool) -> ColorValue { pick(dark, $dark, $light) })*

        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        pub struct Palette {
            $(pub $name: ColorValue,)*
        }

        pub fn palette(dark: bool) -> Palette {
            Palette { $($name: $name(dark),)* }
        }
    };
}

const fn c(hex: u32) -> ColorValue {
    ColorValue::new(hex)
}

const fn a(hex: u32, alpha: f64) -> ColorValue {
    ColorValue::with_alpha(hex, alpha)
}

colors! {
    chrome_background: c(0x18222D), c(0xFFFFFF);
    sidebar_background: c(0x141E28), c(0xF7F7F8);
    editor_background: c(0x18222D), c(0xFFFFFF);
    gutter_background: c(0x141D27), c(0xFAFAFA);
    canvas_background: c(0x101820), c(0xF4F4F4);
    surface: c(0x213040), c(0xEFEFF1);
    surface_strong: c(0x2A3C50), c(0xE5E5EA);
    card: c(0x1D2936), c(0xFFFFFF);
    separator: c(0x213040), c(0xEAEAEA);
    accent: c(0x2EA6FF), c(0x2481CC);
    list_selection: c(0x3B6BA5), c(0x4C91C7);
    list_selection_text: c(0xFFFFFF), c(0xFFFFFF);
    section_header: c(0x7E97B0), c(0x707579);
    text: c(0xFFFFFF), c(0x000000);
    secondary: c(0xB1C3D5), c(0x707579);
    muted: c(0x7A90A6), c(0x999999);
    current_line: a(0x2EA6FF, 0.09), a(0x2481CC, 0.055);
    bracket_fill: a(0x2EA6FF, 0.22), a(0x2481CC, 0.16);
    bracket_border: a(0x52B8FF, 0.62), a(0x2481CC, 0.48);
    error: c(0xEF5B5B), c(0xFF3B30);
    warning: c(0xFFB020), c(0xD97706);
    success: c(0x49AD51), c(0x239B56);
}

/// The tokens of the chrome, as (name, dark, light).
const CHROME: [(&str, ColorValue, ColorValue); 33] = [
    ("text", c(0xFFFFFF), c(0x000000)),
    ("secondary", c(0xB1C3D5), c(0x707579)),
    ("muted", c(0x7A90A6), c(0x999999)),
    ("accent", c(0x2EA6FF), c(0x2481CC)),
    ("accentText", c(0xFFFFFF), c(0xFFFFFF)),
    ("accentSoft", a(0x2EA6FF, 0.18), a(0x2481CC, 0.12)),
    ("listSelection", c(0x3B6BA5), c(0x4C91C7)),
    ("background", c(0x18222D), c(0xFFFFFF)),
    ("editorBg", c(0x18222D), c(0xFFFFFF)),
    ("groupedBackground", c(0x101820), c(0xF4F4F4)),
    ("surface", c(0x213040), c(0xEFEFF1)),
    ("surfaceStrong", c(0x2A3C50), c(0xE5E5EA)),
    ("card", c(0x1D2936), c(0xFFFFFF)),
    ("separator", c(0x213040), c(0xEAEAEA)),
    ("red", c(0xEF5B5B), c(0xFF3B30)),
    ("redSoft", a(0xEF5B5B, 0.16), a(0xFF3B30, 0.12)),
    ("green", c(0x49AD51), c(0x239B56)),
    ("greenSoft", a(0x49AD51, 0.16), a(0x239B56, 0.13)),
    ("orange", c(0xFFB020), c(0xD97706)),
    ("orangeSoft", a(0xFFB020, 0.16), a(0xD97706, 0.13)),
    ("blue", c(0x2EA6FF), c(0x2481CC)),
    ("yellow", c(0xFFD60A), c(0xEAB308)),
    ("purple", c(0xC099FF), c(0x7C3AED)),
    ("purpleSoft", a(0xC099FF, 0.16), a(0x7C3AED, 0.12)),
    ("pink", c(0xF472B6), c(0xDB2777)),
    ("gray", c(0x8E9BB0), c(0x707579)),
    ("teal", c(0x40C8E0), c(0x0E7490)),
    ("indigo", c(0x7C83FF), c(0x4F46E5)),
    ("white", c(0xFFFFFF), c(0xFFFFFF)),
    ("black", c(0x000000), c(0x000000)),
    ("clear", a(0, 0.0), a(0, 0.0)),
    ("track", c(0x2A3C50), c(0xE5E5EA)),
    ("overlay", a(0x000000, 0.55), a(0x000000, 0.35)),
];

pub fn chrome_colors(dark: bool) -> BTreeMap<&'static str, ColorValue> {
    CHROME
        .iter()
        .map(|&(name, on_dark, on_light)| (name, if dark { on_dark } else { on_light }))
        .collect()
}

/// `#RRGGBB` or `#RRGGBBAA`; the digits are read as `UInt32(_, radix: 16)` reads them, which takes a sign.
pub fn parse_hex(string: &str) -> Option<ColorValue> {
    let digits = string.strip_prefix('#')?;
    if !digits.is_ascii() || !(digits.len() == 6 || digits.len() == 8) {
        return None;
    }
    let (negative, body) = match digits.as_bytes()[0] {
        b'+' => (false, &digits[1..]),
        b'-' => (true, &digits[1..]),
        _ => (false, digits),
    };
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(body, 16).ok()?;
    if negative && value != 0 {
        return None;
    }
    Some(if digits.len() == 6 {
        ColorValue::new(value)
    } else {
        ColorValue::with_alpha(value >> 8, f64::from(value & 0xff) / 255.0)
    })
}

pub fn format_hex(red: f64, green: f64, blue: f64, alpha: f64) -> String {
    // Swift `max(0, x)` and `min(1, x)` give the first argument for a NaN.
    let byte = |part: f64| {
        let low = if part >= 0.0 { part } else { 0.0 };
        (if 1.0 < low { 1.0 } else { low } * 255.0).round() as i64
    };
    let (r, g, b) = (byte(red), byte(green), byte(blue));
    // `%d` of `String(format:)` reads a 32-bit integer, so a percentage past it wraps as it does in Swift.
    if alpha < 0.995 {
        return format!(
            "#{r:02X}{g:02X}{b:02X} ({}%)",
            (alpha * 100.0).round() as i64 as i32
        );
    }
    format!("#{r:02X}{g:02X}{b:02X}")
}
