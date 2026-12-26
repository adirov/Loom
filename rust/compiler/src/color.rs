use crate::double_text;

#[derive(Clone, Debug, PartialEq)]
pub enum ColorRef {
    Token(String),
    Rgba(u32),
    Themed(Box<ColorRef>, Box<ColorRef>),
    Alpha(Box<ColorRef>, f64),
}

impl ColorRef {
    pub const MAX_LENGTH: usize = 64;

    pub fn parse(s: &str) -> Option<ColorRef> {
        if s.is_empty() || s == "clear" || s == "none" || s.len() > Self::MAX_LENGTH {
            return None;
        }
        if let Some((light, dark)) = s.split_once('|') {
            if dark.contains('|') {
                return None;
            }
            return Some(ColorRef::Themed(Box::new(Self::side(light)?), Box::new(Self::side(dark)?)));
        }
        Self::side(s)
    }

    fn side(side: &str) -> Option<ColorRef> {
        if let Some((base, opacity)) = side.split_once('@') {
            let base = Self::base(base)?;
            let o: f64 = opacity.parse().ok()?;
            if !o.is_finite() {
                return None;
            }
            return Some(Self::with_opacity(base, o));
        }
        Self::base(side)
    }

    fn base(base: &str) -> Option<ColorRef> {
        if base.is_empty() {
            return None;
        }
        let Some(hex) = base.strip_prefix('#') else {
            return Some(ColorRef::Token(base.to_owned()));
        };
        let mut n = u32::from_str_radix(hex, 16).ok()?;
        match hex.chars().count() {
            6 => n = (n << 8) | 0xff,
            8 => {}
            3 => {
                let (r, g, b) = ((n >> 8) & 0xf, (n >> 4) & 0xf, n & 0xf);
                n = ((r * 17) << 24) | ((g * 17) << 16) | ((b * 17) << 8) | 0xff;
            }
            _ => return None,
        }
        Some(ColorRef::Rgba(n))
    }

    pub fn with_opacity(c: ColorRef, opacity: f64) -> ColorRef {
        let o = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 1.0 };
        match c {
            ColorRef::Rgba(v) => {
                let a = (f64::from(v & 0xff) * o).round();
                ColorRef::Rgba((v & 0xffff_ff00) | a as u32)
            }
            ColorRef::Alpha(base, existing) => {
                if o == 1.0 {
                    ColorRef::Alpha(base, existing)
                } else {
                    ColorRef::Alpha(base, existing * o)
                }
            }
            ColorRef::Themed(l, d) => {
                ColorRef::Themed(Box::new(Self::with_opacity(*l, o)), Box::new(Self::with_opacity(*d, o)))
            }
            ColorRef::Token(_) if o == 1.0 => c,
            ColorRef::Token(_) => ColorRef::Alpha(Box::new(c), o),
        }
    }

    pub fn string(&self) -> String {
        match self {
            ColorRef::Token(t) => t.clone(),
            ColorRef::Rgba(v) => format!("#{v:08x}"),
            ColorRef::Themed(l, d) => format!("{}|{}", l.string(), d.string()),
            ColorRef::Alpha(base, o) => format!("{}@{}", base.string(), Self::format(*o)),
        }
    }

    fn format(o: f64) -> String {
        double_text((o * 10000.0).round() / 10000.0)
    }

    pub fn tokens(&self) -> Vec<&str> {
        match self {
            ColorRef::Token(name) => vec![name],
            ColorRef::Rgba(_) => vec![],
            ColorRef::Themed(l, d) => {
                let mut out = l.tokens();
                out.extend(d.tokens());
                out
            }
            ColorRef::Alpha(base, _) => base.tokens(),
        }
    }

    pub fn hsl(h: f64, s: f64, l: f64, a: f64) -> u32 {
        let clamp = |x: f64| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
        let hue = if h.is_finite() { ((h % 360.0) + 360.0) % 360.0 / 360.0 } else { 0.0 };
        let (sat, lig) = (clamp(s / 100.0), clamp(l / 100.0));
        let q = if lig < 0.5 { lig * (1.0 + sat) } else { lig + sat - lig * sat };
        let p = 2.0 * lig - q;
        let channel = |t0: f64| -> u32 {
            let mut t = t0;
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            let v = if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            };
            (clamp(v) * 255.0).round() as u32
        };
        (channel(hue + 1.0 / 3.0) << 24)
            | (channel(hue) << 16)
            | (channel(hue - 1.0 / 3.0) << 8)
            | (clamp(a) * 255.0).round() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        assert_eq!(ColorRef::parse("#abc").unwrap().string(), "#aabbccff");
        assert_eq!(ColorRef::parse("#102030@0.5").unwrap().string(), "#10203080");
        assert_eq!(ColorRef::parse("accent@0.25|label").unwrap().string(), "accent@0.25|label");
        assert_eq!(ColorRef::parse("#12345"), None);
        assert_eq!(ColorRef::parse("a|b|c"), None);
        assert_eq!(ColorRef::parse("clear"), None);
        assert_eq!(ColorRef::hsl(0.0, 100.0, 50.0, 1.0), 0xff0000ff);
    }
}
