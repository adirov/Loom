mod desktop;
use crate::builtins::color::{Adjustment, Blend, Color};
use crate::hashing::Map;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub type Rgba = [f64; 4];

static THEMES: AtomicU64 = AtomicU64::new(1);

const SHADE: f64 = 0.15;
const GAMMA: f64 = 1.8;
const MIX_DEPTH: usize = 32;
const PALETTE_LIMIT: usize = 65_536;
const FROM_SRGB: [[f64; 3]; 3] = [
    [0.9748595404, 0.0272938328, -0.0021534126],
    [-0.0200081405, 1.0542304567, -0.0342222652],
    [0.0016837457, 0.0015554102, 0.9967608709],
];
const TO_SRGB: [[f64; 3]; 3] = [
    [1.0252417326, -0.0265452433, 0.0013035525],
    [0.0194007643, 0.9480088353, 0.0325903520],
    [-0.0017621303, -0.0014344937, 1.0031965971],
];
const STANDARD: [(&str, u32, u32); 24] = [
    ("text", 0x000000ff, 0xffffffff),
    ("secondary", 0x8e8e93ff, 0x8e8e93ff),
    ("muted", 0x6e6e73ff, 0x98989dff),
    ("accent", 0x2481ccff, 0x3e88f7ff),
    ("accentText", 0xffffffff, 0xffffffff),
    ("background", 0xffffffff, 0x1c1c1eff),
    ("groupedBackground", 0xf4f4f5ff, 0x1c1c1eff),
    ("surface", 0xf4f4f5ff, 0x2c2c2eff),
    ("card", 0xffffffff, 0x242426ff),
    ("separator", 0xe3e3e8ff, 0x3a3a3cff),
    ("red", 0xff3b30ff, 0xff453aff),
    ("green", 0x34c759ff, 0x30d158ff),
    ("orange", 0xff9500ff, 0xff9f0aff),
    ("blue", 0x007affff, 0x0a84ffff),
    ("yellow", 0xffcc00ff, 0xffd60aff),
    ("purple", 0xaf52deff, 0xbf5af2ff),
    ("pink", 0xff2d55ff, 0xff375fff),
    ("gray", 0x8e8e93ff, 0x8e8e93ff),
    ("teal", 0x30b0c7ff, 0x40c8e0ff),
    ("indigo", 0x5856d6ff, 0x5e5ce6ff),
    ("white", 0xffffffff, 0xffffffff),
    ("black", 0x000000ff, 0x000000ff),
    ("track", 0xe5e5eaff, 0x3a3a3cff),
    ("overlay", 0x00000066, 0x00000099),
];
const SYSTEM: [(&str, &str); 4] = [
    ("systemBlue", "blue"),
    ("systemTeal", "teal"),
    ("systemOrange", "orange"),
    ("systemYellow", "yellow"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ink(u32);

impl Ink {
    pub const NONE: Ink = Ink(u32::MAX);
    pub const UNKNOWN: Ink = Ink(u32::MAX - 1);
    pub(crate) const UNSET: Ink = Ink(u32::MAX - 2);

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }

    pub fn shown(self) -> Option<Ink> {
        (self.0 < Self::UNKNOWN.0).then_some(self)
    }

    pub fn or(self, other: Ink) -> Ink {
        if self.is_none() { other } else { self }
    }
}

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    pub compact: Option<crate::controls::segments::Compact>,
    tokens: Map<String, Rgba>,
    names: HashMap<String, Ink>,
    colors: HashMap<[u64; 4], Ink>,
    palette: Vec<Rgba>,
    clear_ink: Option<Ink>,
    generation: u64,
}

fn unpacked(rgba: u32) -> Rgba {
    rgba.to_be_bytes().map(|byte| byte as f64 / 255.0)
}

fn clamped(value: f64) -> f64 {
    value.min(1.0).max(0.0)
}

fn converted(by: &[[f64; 3]; 3], c: [f64; 3]) -> [f64; 3] {
    by.map(|row| clamped(row[0] * c[0] + row[1] * c[1] + row[2] * c[2]))
}

fn generic(c: Rgba) -> Rgba {
    let linear = [c[0], c[1], c[2]].map(|value| {
        let value = clamped(value);
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    let [r, g, b] = converted(&FROM_SRGB, linear).map(|v| v.powf(1.0 / GAMMA));
    [r, g, b, c[3]]
}

fn from_generic(c: Rgba) -> Rgba {
    let linear = [c[0], c[1], c[2]].map(|v| clamped(v).powf(GAMMA));
    let [r, g, b] = converted(&TO_SRGB, linear).map(|value| {
        if value <= 0.0031308 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        }
    });
    [r, g, b, c[3]]
}

pub(super) fn hsb([r, g, b, _]: Rgba) -> [f64; 3] {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let delta = high - low;
    if delta <= 0.0 {
        return [0.0, 0.0, high];
    }
    let mut hue = if high == r {
        (g - b) / delta
    } else if high == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    } / 6.0;
    if hue < 0.0 {
        hue += 1.0;
    }
    [hue, delta / high, high]
}

pub(super) fn from_hsb([hue, s, v]: [f64; 3]) -> [f64; 3] {
    let turn = (hue - hue.floor()) * 6.0;
    let f = turn - turn.floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match turn as i64 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn mixed_hsb(a: Rgba, b: Rgba, t: f64) -> Rgba {
    let (from, to) = (hsb(a), hsb(b));
    let mut arc = to[0] - from[0];
    if arc > 0.5 {
        arc -= 1.0;
    }
    if arc < -0.5 {
        arc += 1.0;
    }
    let [r, g, b2] = from_hsb([
        (from[0] + arc * t + 1.0) % 1.0,
        from[1] + (to[1] - from[1]) * t,
        from[2] + (to[2] - from[2]) * t,
    ]);
    [r, g, b2, a[3] + (b[3] - a[3]) * t]
}

fn lerp(a: Rgba, b: Rgba, t: f64) -> Rgba {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn blend(a: Rgba, b: Rgba, mode: Blend, t: f64) -> Rgba {
    if mode == Blend::Premultiplied {
        let alpha = a[3] + (b[3] - a[3]) * t;
        if alpha <= 0.0 {
            return [0.0; 4];
        }
        let from = a.map(|v| v * a[3]);
        let mut mixed: Rgba =
            std::array::from_fn(|i| (from[i] + (b[i] * b[3] - from[i]) * t) / alpha);
        mixed[3] = alpha;
        return mixed;
    }
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    from_generic(if mode == Blend::Rgb {
        lerp(generic(a), generic(b), t)
    } else {
        mixed_hsb(a, b, t)
    })
}

pub(super) fn shaded(c: Rgba, factor: f64) -> Rgba {
    let high = c[0].max(c[1]).max(c[2]);
    if high <= 0.0 {
        return c;
    }
    let scale = (high * factor).min(1.0) / high;
    [c[0] * scale, c[1] * scale, c[2] * scale, c[3]]
}

impl Theme {
    pub fn standard(dark: bool) -> Self {
        let mut tokens: Map<String, Rgba> = STANDARD
            .iter()
            .map(|&(name, day, night)| (name.into(), unpacked(if dark { night } else { day })))
            .collect();
        tokens.insert("clear".into(), [0.0; 4]);
        for (name, base) in SYSTEM {
            tokens.insert(name.into(), tokens[base]);
        }
        Self {
            dark,
            compact: None,
            tokens,
            names: HashMap::new(),
            colors: HashMap::new(),
            palette: Vec::new(),
            clear_ink: None,
            generation: THEMES.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub fn new(dark: bool, tokens: HashMap<String, Rgba>) -> Self {
        Self {
            dark,
            compact: None,
            tokens: tokens.into_iter().collect(),
            names: HashMap::new(),
            colors: HashMap::new(),
            palette: Vec::new(),
            clear_ink: None,
            generation: THEMES.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub(crate) fn with_palette(mut self, tokens: &HashMap<String, Rgba>) -> Self {
        self.tokens
            .extend(tokens.iter().map(|(name, rgba)| (name.clone(), *rgba)));
        self.generation = THEMES.fetch_add(1, Ordering::Relaxed);
        self
    }

    pub(crate) fn with_tokens(&self, tokens: &[(String, String)]) -> Self {
        let mut theme = self.clone();
        for (name, color) in tokens {
            if let Some(rgba) = self.resolve_color(color) {
                theme.tokens.insert(name.clone(), rgba);
            }
        }
        if let Some(track) = self.tokens.get("track")
            && theme.tokens.get("toggleOff") == Some(track)
        {
            let track = theme.token("track");
            theme.tokens.insert("toggleOff".into(), track);
        }
        theme.forget_inks();
        theme
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn rgba(&self, ink: Ink) -> Rgba {
        self.palette.get(ink.0 as usize).copied().unwrap_or_default()
    }

    pub(crate) fn glass_tints(&self) -> super::GlassTints {
        let [system, light, dark] = ["glassBase", "glassBaseLight", "glassBaseDark"].map(|name| self.tokens.get(name).copied());
        super::GlassTints { system, light, dark }
    }

    pub fn token(&self, name: &str) -> Rgba {
        self.tokens.get(name).copied().unwrap_or([0.0, 0.0, 0.0, 1.0])
    }

    pub fn color(&self, ink: Ink, token: &str) -> Rgba {
        ink.shown().map_or_else(|| self.token(token), |ink| self.rgba(ink))
    }

    pub fn color_or(&self, ink: Ink, token: &str, other: &str) -> Rgba {
        self.color(ink, if self.tokens.contains_key(token) { token } else { other })
    }

    fn intern(&mut self, color: Rgba) -> Ink {
        let next = Ink(self.palette.len() as u32);
        let ink = *self.colors.entry(color.map(f64::to_bits)).or_insert(next);
        if ink == next {
            self.palette.push(color);
        }
        ink
    }

    pub fn is_crowded(&self) -> bool {
        self.palette.len().max(self.names.len()) > PALETTE_LIMIT
    }

    pub fn forget_inks(&mut self) {
        self.names.clear();
        self.colors.clear();
        self.palette.clear();
        self.clear_ink = None;
        self.generation = THEMES.fetch_add(1, Ordering::Relaxed);
    }

    pub fn ink(&mut self, name: &str, clears: bool) -> Ink {
        if matches!(name, "clear" | "none") {
            if !clears {
                return Ink::NONE;
            }
            if let Some(ink) = self.clear_ink {
                return ink;
            }
            let ink = self.intern([0.0; 4]);
            self.clear_ink = Some(ink);
            return ink;
        }
        if let Some(&ink) = self.names.get(name) {
            return ink;
        }
        let ink = match Color::parse(name) {
            None => Ink::NONE,
            Some(color) => match self.resolved(&color, 0) {
                Some(rgba) => self.intern(rgba),
                None => Ink::UNKNOWN,
            },
        };
        self.names.insert(name.into(), ink);
        ink
    }

    pub fn resolve_color(&self, name: &str) -> Option<Rgba> {
        self.resolved(&Color::or_clear(name)?, 0)
    }

    pub fn color_source(name: &str) -> Option<String> {
        Color::or_clear(name).map(|color| color.to_string())
    }

    pub(crate) fn named(&self, token: &str) -> Option<Rgba> {
        if let Some(&color) = self.tokens.get(token) {
            return Some(color);
        }
        let (base, factor) = token
            .strip_suffix(".darker")
            .map(|base| (base, 1.0 - SHADE))
            .or_else(|| token.strip_suffix(".lighter").map(|base| (base, 1.0 + SHADE)))?;
        self.tokens.get(base).map(|&color| shaded(color, factor))
    }

    fn resolved(&self, color: &Color<'_>, depth: usize) -> Option<Rgba> {
        if depth > MIX_DEPTH {
            return None;
        }
        Some(match color {
            Color::Token(name) => self.named(name)?,
            Color::Rgba(packed) => unpacked(*packed),
            Color::Pair(pair) => {
                self.resolved(if self.dark { &pair.1 } else { &pair.0 }, depth + 1)?
            }
            Color::Adjust(base, kind, amount) => {
                let mut color = self.resolved(base, depth + 1)?;
                match kind {
                    Adjustment::Shade => color = shaded(color, *amount),
                    Adjustment::Opacity => color[3] *= amount,
                    Adjustment::Fixed => color[3] = *amount,
                }
                color
            }
            Color::Mix(pair, mode, t) => {
                let from = self.resolved(&pair.0, depth + 1)?;
                blend(from, self.resolved(&pair.1, depth + 1)?, *mode, *t)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colors_of_a_page_start_from_the_theme_and_the_toggle_follows_its_track() {
        let theme = Theme::standard(false).with_desktop_defaults();
        let mut own = theme.with_tokens(&[
            ("listGray".into(), "secondary".into()),
            ("track".into(), "secondary".into()),
            ("secondary".into(), "red".into()),
            ("highlight".into(), "background@0.25".into()),
            ("accent".into(), "no such color".into()),
        ]);
        let gray = theme.token("secondary");
        assert_eq!(own.token("listGray"), gray);
        assert_eq!(own.token("toggleOff"), gray);
        assert_eq!(own.token("secondary"), theme.token("red"));
        assert_eq!(own.token("highlight"), [1., 1., 1., 0.25]);
        assert_eq!(own.token("accent"), theme.token("accent"));
        let ink = own.ink("listGray", false);
        assert_eq!(own.rgba(ink), gray);
        assert_ne!(own.generation(), theme.generation());
    }

    #[test]
    fn hues_start_at_red_and_stay_below_one() {
        for (rgb, want) in [
            ([1.0, 0.0, 0.0], [0.0, 1.0, 1.0]),
            ([1.0, 1.0, 0.0], [1.0 / 6.0, 1.0, 1.0]),
            ([0.0, 1.0, 0.0], [2.0 / 6.0, 1.0, 1.0]),
            ([0.0, 1.0, 1.0], [0.5, 1.0, 1.0]),
            ([0.0, 0.0, 1.0], [4.0 / 6.0, 1.0, 1.0]),
            ([1.0, 0.0, 1.0], [5.0 / 6.0, 1.0, 1.0]),
            ([0.25, 0.5, 0.375], [2.5 / 6.0, 0.5, 0.5]),
            ([0.0; 3], [0.0; 3]),
            ([0.4; 3], [0.0, 0.0, 0.4]),
        ] {
            assert_eq!(hsb([rgb[0], rgb[1], rgb[2], 1.0]), want);
        }
    }

    #[test]
    fn every_sector_of_the_wheel_has_its_color() {
        for (hue, want) in [
            (0.0, [1.0, 0.0, 0.0]),
            (0.125, [1.0, 0.75, 0.0]),
            (0.25, [0.5, 1.0, 0.0]),
            (0.375, [0.0, 1.0, 0.25]),
            (0.625, [0.0, 0.25, 1.0]),
            (0.75, [0.5, 0.0, 1.0]),
            (0.875, [1.0, 0.0, 0.75]),
            (1.25, [0.5, 1.0, 0.0]),
            (-0.25, [0.5, 0.0, 1.0]),
        ] {
            assert_eq!(from_hsb([hue, 1.0, 1.0]), want);
        }
        assert_eq!(from_hsb([0.25, 0.5, 0.5]), [0.375, 0.5, 0.25]);
    }

    #[test]
    fn mixes_take_the_shorter_way_around_the_wheel_and_fade_the_alpha() {
        let near = |a: Rgba, b: Rgba| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-12);
        let (red, blue) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
        let (yellow, cyan) = ([1.0, 1.0, 0.0, 1.0], [0.0, 1.0, 1.0, 1.0]);
        for (a, b, want) in [
            (red, yellow, [1.0, 0.5, 0.0, 1.0]),
            (red, blue, [1.0, 0.0, 1.0, 1.0]),
            (blue, red, [1.0, 0.0, 1.0, 1.0]),
            (red, cyan, [0.5, 1.0, 0.0, 1.0]),
            (cyan, red, [0.5, 1.0, 0.0, 1.0]),
        ] {
            assert!(near(mixed_hsb(a, b, 0.5), want), "{a:?} {b:?}");
        }
        let faded = mixed_hsb([1.0, 0.0, 0.0, 0.2], [1.0, 0.0, 0.0, 0.6], 0.25);
        assert!(near(faded, [1.0, 0.0, 0.0, 0.3]));
    }

    #[test]
    fn the_generic_space_goes_there_and_back() {
        for color in [
            [0.2, 0.5, 0.8, 0.3],
            [0.9, 0.4, 0.6, 1.0],
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 0.0],
            [0.01, 0.01, 0.01, 1.0],
        ] {
            let back = from_generic(generic(color));
            assert!(back.iter().zip(color).all(|(a, b)| (a - b).abs() <= 1e-6), "{back:?}");
        }
        let half = blend([0.0, 0.0, 0.0, 1.0], [1.0; 4], Blend::Rgb, 0.5);
        assert!(half[..3].iter().all(|v| (v * 255.0 - 146.0).abs() <= 0.1), "{half:?}");
    }

    #[test]
    fn the_system_palette_of_macos_keeps_its_colors() {
        for (generic, want) in [
            ([1.0, 0.0, 0.0], [0xff, 0x26, 0x00]),
            ([0.0, 1.0, 0.0], [0x00, 0xf9, 0x00]),
            ([0.0, 0.0, 1.0], [0x04, 0x33, 0xff]),
            ([1.0, 1.0, 0.0], [0xff, 0xfb, 0x00]),
            ([0.0, 1.0, 1.0], [0x00, 0xfd, 0xff]),
            ([1.0, 0.0, 1.0], [0xff, 0x40, 0xff]),
            ([1.0, 0.5, 0.0], [0xff, 0x93, 0x00]),
            ([0.0, 0.5, 1.0], [0x00, 0x96, 0xff]),
            ([0.5, 0.0, 1.0], [0x94, 0x37, 0xff]),
            ([0.5, 0.0, 0.0], [0x94, 0x11, 0x00]),
            ([0.5, 0.5, 0.5], [0x92, 0x92, 0x92]),
        ] {
            let got = from_generic([generic[0], generic[1], generic[2], 1.0]);
            for (part, want) in got.iter().zip(want) {
                assert!((part * 255.0 - want as f64).abs() <= 1.0, "{generic:?}: {got:?}");
            }
        }
    }

    #[test]
    fn the_ends_of_a_blend_are_the_original_colors() {
        let (blue, teal) = ([0.0, 0.0, 1.0, 1.0], [0.1, 0.7, 0.7, 0.4]);
        for mode in [Blend::Rgb, Blend::Hsb] {
            for (t, want) in [(0.0, blue), (1.0, teal), (-2.0, blue), (3.0, teal)] {
                assert_eq!(blend(blue, teal, mode, t), want);
            }
        }
    }
}
