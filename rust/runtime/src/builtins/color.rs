use super::numeric::parse_double;
use crate::binary::Constants;
use crate::model::Value;
use crate::number::{description, double_text};
use crate::values::{Arena, Error, Result, Values};

#[derive(Clone)]
pub enum Color<'a> {
    Token(&'a str),
    Rgba(u32),
    Pair(Box<(Self, Self)>),
    Adjust(Box<Self>, Adjustment, f64),
    Mix(Box<(Self, Self)>, Blend, f64),
}
#[derive(Clone, Copy, PartialEq)]
pub enum Adjustment {
    Shade,
    Opacity,
    Fixed,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Blend {
    Premultiplied,
    Rgb,
    Hsb,
}

impl std::fmt::Display for Color<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const PART: &str = "LoomCore.ColorRef.";
        match self {
            Self::Token(name) => write!(f, "token({name:?})"),
            Self::Rgba(packed) => write!(f, "rgba({packed})"),
            Self::Pair(pair) => write!(f, "themed({PART}{}, {PART}{})", pair.0, pair.1),
            Self::Adjust(base, kind, amount) => {
                let name = match kind {
                    Adjustment::Shade => "shade",
                    Adjustment::Opacity => "alpha",
                    Adjustment::Fixed => "fixed",
                };
                write!(f, "{name}({PART}{base}, {})", description(*amount))
            }
            Self::Mix(pair, mode, t) => {
                let name = match mode {
                    Blend::Premultiplied => "mix",
                    Blend::Rgb => "mixColors",
                    Blend::Hsb => "mixHSB",
                };
                let t = description(*t);
                write!(f, "{name}({PART}{}, {PART}{}, {t})", pair.0, pair.1)
            }
        }
    }
}

fn joins_marker(c: char) -> bool {
    if c.is_ascii() {
        return false;
    }
    match u32::from(c) {
        0xe33 | 0xeb3 | 0x200c => true,
        0x1acf..=0x1add
        | 0x1ae0..=0x1aeb
        | 0x10efa..=0x10efb
        | 0x11b60..=0x11b67
        | 0x1e6e3
        | 0x1e6e6
        | 0x1e6ee..=0x1e6ef
        | 0x1e6f5 => cfg!(target_vendor = "apple"),
        0x102b..=0x102c
        | 0x1038
        | 0x1062..=0x1064
        | 0x1067..=0x106d
        | 0x1083
        | 0x1087..=0x108c
        | 0x108f
        | 0x109a..=0x109c
        | 0x1a61
        | 0x1a63..=0x1a64
        | 0xaa7b
        | 0xaa7d
        | 0xf870..=0xf87f
        | 0x11720..=0x11721 => false,
        _ => {
            let mut units = [b'#' as u16, 0, 0];
            let end = 1 + c.encode_utf16(&mut units[1..]).len();
            loom_text_tools::clusters(&units[..end], 0..end).len() == 1
        }
    }
}
fn prefix<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    s.strip_prefix(marker)
        .filter(|tail| !tail.chars().next().is_some_and(joins_marker))
}
fn fits(s: &str) -> bool {
    s.len() <= 64 || s.len() <= 160 && (prefix(s, "mix").is_some() || s.contains("|mix"))
}
fn rgba_text(value: u32, bytes: &mut [u8; 9]) -> &str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    bytes[0] = b'#';
    for (pair, channel) in bytes[1..].chunks_exact_mut(2).zip(value.to_be_bytes()) {
        pair[0] = HEX[(channel >> 4) as usize];
        pair[1] = HEX[(channel & 15) as usize];
    }
    std::str::from_utf8(bytes).unwrap()
}
fn components(packed: u32) -> [f64; 4] {
    packed.to_be_bytes().map(|v| v as f64 / 255.0)
}
fn unit(x: f64) -> f64 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
fn pack(c: [f64; 4]) -> u32 {
    u32::from_be_bytes(c.map(|x| (unit(x) * 255.0).round() as u8))
}
#[inline]
pub fn pack_components(c: [f64; 4]) -> u32 {
    u32::from_be_bytes(c.map(|v| (v.min(1.).max(0.) * 255.).round() as u8))
}

fn nested_argument(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 => return Some((&s[..i], &s[i + 1..])),
            _ => (),
        }
    }
    None
}

impl<'a> Color<'a> {
    pub fn hex(value: u32) -> [u8; 9] {
        let mut bytes = [0; 9];
        rgba_text(value, &mut bytes);
        bytes
    }

    pub fn packed(hex: &str) -> Option<u32> {
        let bytes = hex.as_bytes();
        let digits = bytes.strip_prefix(b"+").unwrap_or(bytes);
        Self::digits(digits, bytes.len())
    }

    #[inline]
    pub fn digits(bytes: &[u8], width: usize) -> Option<u32> {
        const HEX: [u64; 256] = {
            let mut table = [1 << 32; 256];
            let mut i = 0;
            while i < 16 {
                if i < 10 {
                    table[b'0' as usize + i] = i as u64;
                } else {
                    table[b'A' as usize + i - 10] = i as u64;
                    table[b'a' as usize + i - 10] = i as u64;
                }
                i += 1;
            }
            table
        };
        if width > 8 || bytes.len() > width || bytes.is_empty() {
            return None;
        }
        let v = bytes.iter().fold(0, |v, &b| v << 4 | HEX[b as usize]);
        let v = u32::try_from(v).ok()?;
        match width {
            3 => Some(((v >> 8) * 17) << 24 | ((v >> 4 & 15) * 17) << 16 | (v & 15) * 17 << 8 | 255),
            6 => Some(v << 8 | 255),
            8 => Some(v),
            _ => None,
        }
    }

    pub fn parse(s: &'a str) -> Option<Self> {
        if !fits(s) || matches!(s, "" | "clear" | "none") {
            return None;
        }
        if let Some((l, r)) = s.split_once('|') {
            if r.contains('|') {
                return None;
            }
            return Some(Self::Pair(Box::new((Self::side(l)?, Self::side(r)?))));
        }
        Self::side(s)
    }
    pub fn or_clear(s: &'a str) -> Option<Self> {
        if matches!(s, "clear" | "none") { Some(Self::Rgba(0)) } else { Self::parse(s) }
    }
    pub(crate) fn named(values: Values<'a>, value: Value) -> Result<Option<&'a str>> {
        let Value::String(id) = value else { return Ok(None) };
        let name = values.string(id)?;
        Ok(Self::parse(name).is_some().then_some(name))
    }
    fn side(s: &'a str) -> Option<Self> {
        if let Some((kind, body)) = prefix(s, "mix(")
            .map(|v| (Blend::Rgb, v))
            .or_else(|| prefix(s, "mixhsb(").map(|v| (Blend::Hsb, v)))
        {
            let (a, rest) = nested_argument(body)?;
            let (b, rest) = nested_argument(rest)?;
            let (t, suffix) = rest.split_once(')')?;
            let t = parse_double(t)?;
            if !t.is_finite() {
                return None;
            }
            let mixed = Self::Mix(
                Box::new((Self::side(a)?, Self::side(b)?)),
                kind,
                t.clamp(0.0, 1.0),
            );
            return if suffix.is_empty() {
                Some(mixed)
            } else {
                mixed.fade(suffix.strip_prefix('@')?)
            };
        }
        if let Some((a, rest)) = s.split_once('+') {
            if rest.contains('+') {
                return None;
            }
            let (b, t) = rest.rsplit_once('~')?;
            return Self::operand(a)?.blend(
                Self::operand(b)?,
                Blend::Premultiplied,
                parse_double(t)?,
            );
        }
        Self::operand(s)
    }
    fn operand(s: &'a str) -> Option<Self> {
        let (color, fade) = s.split_once('@').map_or((s, None), |(s, f)| (s, Some(f)));
        let (base, factor) = color
            .split_once('*')
            .map_or((color, None), |(s, k)| (s, Some(k)));
        if base.is_empty() {
            return None;
        }
        let mut c = if let Some(hex) = prefix(base, "#") {
            Self::Rgba(Self::packed(hex)?)
        } else {
            Self::Token(base)
        };
        if let Some(factor) = factor {
            c = c.adjust(Adjustment::Shade, parse_double(factor)?)?
        }
        if let Some(fade) = fade {
            c = c.fade(fade)?
        }
        Some(c)
    }
    fn fade(self, s: &str) -> Option<Self> {
        let (kind, number) = s
            .strip_prefix('=')
            .map_or((Adjustment::Opacity, s), |s| (Adjustment::Fixed, s));
        let n = parse_double(number)?;
        if !n.is_finite() {
            return None;
        }
        self.adjust(kind, n)
    }
    pub fn adjust(self, kind: Adjustment, amount: f64) -> Option<Self> {
        let amount = if amount.is_finite() {
            amount.clamp(0.0, if kind == Adjustment::Shade { 4.0 } else { 1.0 })
        } else if kind == Adjustment::Opacity {
            1.0
        } else {
            return None;
        };
        if amount == 1.0 && kind != Adjustment::Fixed {
            return Some(self);
        }
        match self {
            Self::Pair(pair) => Some(Self::Pair(Box::new((
                pair.0.adjust(kind, amount)?,
                pair.1.adjust(kind, amount)?,
            )))),
            Self::Rgba(packed) => {
                let mut c = components(packed);
                Some(match kind {
                    Adjustment::Shade => {
                        let high = c[0].max(c[1]).max(c[2]);
                        if high > 0.0 {
                            let scale = (high * amount).min(1.0) / high;
                            for ch in &mut c[..3] {
                                *ch *= scale
                            }
                        }
                        Self::Rgba(pack(c))
                    }
                    Adjustment::Opacity => Self::Rgba(
                        (packed & !255) | ((packed & 255) as f64 * amount).round() as u32,
                    ),
                    Adjustment::Fixed if (amount * 255.0).fract() == 0.0 => {
                        Self::Rgba((packed & !255) | (amount * 255.0) as u32)
                    }
                    Adjustment::Fixed => Self::Adjust(Box::new(self), kind, amount),
                })
            }
            Self::Adjust(base, prior, n)
                if prior == Adjustment::Shade && kind == Adjustment::Shade =>
            {
                base.adjust(kind, n * amount)
            }
            Self::Adjust(base, prior, n) if prior != Adjustment::Shade => match kind {
                Adjustment::Shade => base.adjust(kind, amount)?.adjust(prior, n),
                Adjustment::Opacity => Some(Self::Adjust(base, prior, n * amount)),
                Adjustment::Fixed => base.adjust(kind, amount),
            },
            Self::Mix(pair, mode, t)
                if kind == Adjustment::Shade || mode == Blend::Premultiplied =>
            {
                if kind == Adjustment::Fixed {
                    return None;
                }
                let pair = Box::new((pair.0.adjust(kind, amount)?, pair.1.adjust(kind, amount)?));
                if mode == Blend::Premultiplied && kind == Adjustment::Shade {
                    pair.0.blend(pair.1, mode, t)
                } else {
                    Some(Self::Mix(pair, mode, t))
                }
            }
            _ => Some(Self::Adjust(Box::new(self), kind, amount)),
        }
    }
    fn mixed(&self) -> bool {
        match self {
            Self::Mix(..) => true,
            Self::Adjust(c, ..) => c.mixed(),
            Self::Pair(p) => p.0.mixed() || p.1.mixed(),
            _ => false,
        }
    }
    pub fn blend(self, other: Self, mode: Blend, t: f64) -> Option<Self> {
        if !t.is_finite() {
            return None;
        }
        let t = t.clamp(0.0, 1.0);
        match (self, other) {
            (Self::Pair(a), Self::Pair(b)) => Some(Self::Pair(Box::new((
                a.0.blend(b.0, mode, t)?,
                a.1.blend(b.1, mode, t)?,
            )))),
            (Self::Pair(a), b) => Some(Self::Pair(Box::new((
                a.0.blend(b.clone(), mode, t)?,
                a.1.blend(b, mode, t)?,
            )))),
            (a, Self::Pair(b)) => Some(Self::Pair(Box::new((
                a.clone().blend(b.0, mode, t)?,
                a.blend(b.1, mode, t)?,
            )))),
            (a, _) if t == 0.0 => Some(a),
            (_, b) if t == 1.0 => Some(b),
            (Self::Rgba(a), Self::Rgba(b)) if mode == Blend::Premultiplied => {
                let a = components(a);
                let b = components(b);
                let alpha = a[3] + (b[3] - a[3]) * t;
                let c = std::array::from_fn(|i| {
                    if alpha <= 0.0 {
                        0.0
                    } else if i == 3 {
                        alpha
                    } else {
                        let from = a[i] * a[3];
                        (from + (b[i] * b[3] - from) * t) / alpha
                    }
                });
                Some(Self::Rgba(pack(c)))
            }
            (a, b) if mode == Blend::Premultiplied && (a.mixed() || b.mixed()) => None,
            (a, b) => Some(Self::Mix(Box::new((a, b)), mode, t)),
        }
    }
    pub fn write(&self, out: &mut String) {
        let number = |n: f64| double_text((n * 10000.0).round() / 10000.0);
        match self {
            Self::Token(s) => out.push_str(s),
            Self::Rgba(v) => out.push_str(rgba_text(*v, &mut [0; 9])),
            Self::Pair(p) => {
                p.0.write(out);
                out.push('|');
                p.1.write(out)
            }
            Self::Adjust(c, k, n) => {
                c.write(out);
                out.push_str(match k {
                    Adjustment::Shade => "*",
                    Adjustment::Opacity => "@",
                    Adjustment::Fixed => "@=",
                });
                out.push_str(&number(*n))
            }
            Self::Mix(p, mode, t) => {
                if *mode != Blend::Premultiplied {
                    out.push_str(if *mode == Blend::Rgb {
                        "mix("
                    } else {
                        "mixhsb("
                    })
                }
                p.0.write(out);
                out.push(if *mode == Blend::Premultiplied {
                    '+'
                } else {
                    ','
                });
                p.1.write(out);
                out.push(if *mode == Blend::Premultiplied {
                    '~'
                } else {
                    ','
                });
                out.push_str(&number(*t));
                if *mode != Blend::Premultiplied {
                    out.push(')')
                }
            }
        }
    }
}
pub fn hsl(h: f64, s: f64, l: f64, a: f64) -> u32 {
    let hue = if h.is_finite() {
        ((h % 360.0 + 360.0) % 360.0) / 360.0
    } else {
        0.0
    };
    let sat = unit(s / 100.0);
    let lig = unit(l / 100.0);
    let q = if lig < 0.5 {
        lig * (1.0 + sat)
    } else {
        lig + sat - lig * sat
    };
    let p = 2.0 * lig - q;
    let channel = |mut t: f64| {
        if t < 0.0 {
            t += 1.0
        }
        if t > 1.0 {
            t -= 1.0
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    pack([
        channel(hue + 1.0 / 3.0),
        channel(hue),
        channel(hue - 1.0 / 3.0),
        a,
    ])
}
fn triple(v: Values<'_>, a: Value) -> Result<Option<[f64; 3]>> {
    let Value::List(range) = a else {
        return Ok(None);
    };
    let [a, b, c] = v.list(range)? else {
        return Ok(None);
    };
    Ok(v.double(*a)
        .zip(v.double(*b))
        .zip(v.double(*c))
        .map(|((a, b), c)| [a, b, c])
        .filter(|v| v.iter().all(|c| c.is_finite())))
}
pub fn lms(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|c| {
        let c = unit(c);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    [
        0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b,
        0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b,
        0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b,
    ]
}

pub fn cube_root_inputs(v: Values<'_>, value: Value) -> Result<[f64; 3]> {
    triple(v, value)?.map(lms).ok_or(Error::InvalidReference)
}
pub(super) fn oklch([l, m, s]: [f64; 3]) -> [f64; 3] {
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        (a * a + b * b).sqrt(),
        b.atan2(a),
    ]
}
fn srgb([light, mut chroma, hue]: [f64; 3], steps: i64, factor: f64) -> [f64; 3] {
    let linear = |chroma: f64| {
        let a = chroma * hue.cos();
        let b = chroma * hue.sin();
        let l = light + 0.3963377774 * a + 0.2158037573 * b;
        let m = light - 0.1055613458 * a - 0.0638541728 * b;
        let s = light - 0.0894841775 * a - 1.2914855480 * b;
        let (l, m, s) = (l * l * l, m * m * m, s * s * s);
        [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ]
    };
    let mut rgb = linear(chroma);
    for _ in 0..steps {
        if !rgb.iter().any(|&y| y < -0.001 || y > 1.001) {
            break;
        }
        chroma *= factor;
        rgb = linear(chroma)
    }
    rgb.map(|y| {
        let y = y.clamp(0.0, 1.0);
        if y <= 0.0031308 {
            12.92 * y
        } else {
            1.055 * y.powf(1.0 / 2.4) - 0.055
        }
    })
}
pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    use Value::*;
    let v = Values { constants, arena };
    let arg = |i: usize| args.get(i).copied().unwrap_or(Null);
    let operand = |value| -> Result<Option<Color<'_>>> {
        Ok(if let String(id) = value {
            Color::or_clear(v.string(id)?)
        } else {
            None
        })
    };
    let result = match op {
        30 if args.len() >= 3 => Some(Color::Rgba(hsl(
            v.double(arg(0)).unwrap_or(0.0),
            v.double(arg(1)).unwrap_or(0.0),
            v.double(arg(2)).unwrap_or(0.0),
            args.get(3).map_or(1.0, |&a| v.double(a).unwrap_or(0.0)),
        ))),
        75 | 76 => {
            let Some(rgb) = triple(v, arg(0))? else {
                return Ok(Null);
            };
            let result = if op == 75 {
                if cfg!(target_os = "linux") {
                    return Err(Error::Unsupported("system cube roots"));
                }
                oklch(lms(rgb).map(f64::cbrt))
            } else {
                let steps = args
                    .get(1)
                    .map_or(40, |&a| v.integer(a).unwrap_or(-1).min(64));
                let factor = args.get(2).map_or(0.95, |&a| v.double(a).unwrap_or(-1.0));
                if steps < 0 || !(factor > 0.0 && factor < 1.0) {
                    return Ok(Null);
                }
                srgb(rgb, steps, factor)
            };
            return arena.list(&result.map(Double));
        }
        110 => {
            let [r, g, b] = if let Some(rgb) = triple(v, arg(0))? {
                rgb.map(unit)
            } else if let Some(Color::Rgba(color)) = operand(arg(0))? {
                let [r, g, b, _] = components(color);
                [r, g, b]
            } else {
                return Ok(Null);
            };
            return Ok(Double(0.2126 * r + 0.7152 * g + 0.0722 * b));
        }
        29 => {
            let Some(mut base) = operand(arg(0))? else {
                return Ok(Null);
            };
            let mut next = 1;
            if matches!(arg(1), String(_)) {
                let Some(dark) = operand(arg(1))? else {
                    return Ok(Null);
                };
                let light = if let Color::Pair(p) = base { p.0 } else { base };
                let dark = if let Color::Pair(p) = dark { p.1 } else { dark };
                base = Color::Pair(Box::new((light, dark)));
                next += 1;
            }
            if let List(range) = arg(next) {
                v.list(range)?
                    .first()
                    .and_then(|&value| v.double(value))
                    .and_then(|a| base.adjust(Adjustment::Fixed, a))
            } else if let Some(amount) = v.double(arg(next)) {
                base.adjust(Adjustment::Opacity, amount)
            } else {
                Some(base)
            }
        }
        78 | 79 => {
            let amount = args.get(1).map_or(Some(0.15), |&a| v.double(a));
            operand(arg(0))?.zip(amount).and_then(|(c, n)| {
                c.adjust(Adjustment::Shade, if op == 78 { 1.0 - n } else { 1.0 + n })
            })
        }
        80 | 88 => {
            if op == 88 && !matches!(args.len(), 3 | 4) {
                return Ok(Null);
            }
            let amount = args.get(2).map_or(Some(0.5), |&a| v.double(a));
            let mode = if op == 80 {
                Blend::Premultiplied
            } else if matches!(arg(3),String(id) if v.string(id)?=="hsb") {
                Blend::Hsb
            } else {
                Blend::Rgb
            };
            operand(arg(0))?
                .zip(operand(arg(1))?)
                .zip(amount)
                .and_then(|((a, b), t)| a.blend(b, mode, t))
        }
        _ => None,
    };
    let Some(color) = result else { return Ok(Null) };
    if let Color::Rgba(packed) = color {
        return arena.push_text(rgba_text(packed, &mut [0; 9]));
    }
    let mut output = std::string::String::new();
    color.write(&mut output);
    let allowed = match op {
        29 => fits(&output),
        88 => output.len() <= 160,
        _ => output.len() <= 64,
    };
    if allowed {
        arena.string(output)
    } else {
        Ok(Null)
    }
}

pub(crate) fn canonical_str(
    a: &mut Arena,
    s: &str,
    clear: bool,
) -> Result<Value> {
    if !clear && (s == "clear" || s == "none") {
        return Ok(Value::Null);
    }
    let Some(color) = Color::or_clear(s) else {
        return Ok(Value::Null);
    };
    if let Color::Token(token) = color {
        return a.push_text(token);
    }
    let mut out = String::new();
    color.write(&mut out);
    a.push_text(&out)
}

pub(crate) fn canonical(
    c: &Constants<'_>,
    a: &mut Arena,
    item: Value,
    clear: bool,
) -> Result<Value> {
    let Value::String(id) = item else {
        return Ok(Value::Null);
    };
    let s = Values {
        constants: c,
        arena: a,
    }
    .string(id)?;
    if !clear && (s == "clear" || s == "none") {
        return Ok(Value::Null);
    }
    let Some(color) = Color::or_clear(s) else {
        return Ok(Value::Null);
    };
    if let Color::Token(token) = color {
        return if token.len() == s.len() {
            Ok(item)
        } else {
            a.string(token.to_owned())
        };
    }
    let mut out = String::new();
    color.write(&mut out);
    if out == s { Ok(item) } else { a.string(out) }
}

#[test]
fn packed_colors_and_compound_fractions() {
    let mut samples = vec![0, u32::MAX, 0x1234_5678, 0x00ff_00ff, 0xff, 0xabcd_ef01];
    for bit in 0..32 {
        samples.extend([1 << bit, (1 << bit) - 1]);
    }
    let mut state = 2_463_534_242u32;
    for step in 0..20000 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        samples.push(state >> (step % 32));
    }
    for (i, n) in samples.into_iter().enumerate() {
        let mut full = String::new();
        Color::Rgba(n).write(&mut full);
        assert_eq!(full, format!("#{n:08x}"));
        let six = format!("#{:06x}", n & 0xff_ffff);
        let short = format!("{:03X}", n & 0xfff);
        let expanded = short.chars().flat_map(|c| [c, c]).collect::<String>() + "ff";
        for (text, expected) in [
            (full, n),
            (six, (n << 8) | 255),
            (
                format!("#{short}"),
                u32::from_str_radix(&expanded, 16).unwrap(),
            ),
        ] {
            assert!(
                matches!(Color::parse(&text),Some(Color::Rgba(value)) if value==expected),
                "{text}"
            );
        }
        if i < 4000 {
            for text in [format!("0.{n}"), format!("0.{n}{n}")] {
                let input = format!("mix(a,b,{text})");
                let Some(Color::Mix(_, Blend::Rgb, t)) = Color::parse(&input) else {
                    panic!("{input}")
                };
                assert_eq!(t.to_bits(), text.parse::<f64>().unwrap().to_bits());
            }
        }
    }
    for k in [Adjustment::Opacity, Adjustment::Fixed, Adjustment::Shade] {
        let wrapped = Color::Adjust(
            Box::new(Color::parse("mix(accent,text,0.5)").unwrap()),
            k,
            0.5,
        );
        for (a, b) in [
            (wrapped.clone(), Color::Token("bg")),
            (Color::Token("bg"), wrapped),
        ] {
            assert!(a.blend(b, Blend::Premultiplied, 0.5).is_none());
        }
    }
}
