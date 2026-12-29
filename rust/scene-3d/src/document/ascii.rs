use super::*;
use loom_ascii_3d::Config;

#[derive(Clone, Copy)]
pub(crate) struct AsciiNode {
    pub style: u8,
    pub settings: [f32; 4],
    pub tint: [f32; 4],
}

pub struct AsciiStyle {
    pub config: Config<'static>,
    pub palette: Vec<u32>,
    pub glyphs: [String; 4],
    pub bold: bool,
}

impl AsciiStyle {
    pub fn write(&self, bytes: &mut Vec<u8>) {
        let c = &self.config;
        let [near, far] = c.fog.unwrap_or([f32::NAN; 2]);
        let [start, end] = c.aerial_range.unwrap_or([f32::NAN; 2]);
        let flags = [c.edges, c.animate, c.crisp, self.bold, c.fog.is_some(), c.aerial_range.is_some(),
            c.fog_color.is_some(), c.background.is_some(), c.horizon.is_some(), c.outline_color.is_some()];
        let bits = flags.into_iter().rev().fold(0u32, |bits, v| (bits << 1) | u32::from(v));
        let colors = [c.fog_color, c.background, c.horizon, c.outline_color];
        let values = [
            c.cell[0], c.cell[1], c.stars, c.hue_shift, near, far, c.shade, c.exposure,
            c.edge_threshold, c.glow, c.vignette, c.quiet, c.outline, c.focus, c.ground_dim,
            c.aerial, start, end,
        ];
        bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
        bytes.extend(colors.into_iter().flat_map(|c| c.unwrap_or_default().to_le_bytes()));
        bytes.extend((bits | (self.palette.len() as u32) << 16).to_le_bytes());
        bytes.extend(u32::from(c.levels).to_le_bytes());
        for text in &self.glyphs {
            bytes.extend((text.chars().count() as u32).to_le_bytes());
            bytes.extend(text.chars().flat_map(|c| u32::from(c).to_le_bytes()));
        }
        bytes.extend(self.palette.iter().flat_map(|c| c.to_le_bytes()));
    }

    fn read(values: Values<'_>, value: Value) -> Option<Self> {
        if !matches!(value, Value::Record(_)) && !values.truth(value).ok()? {
            return None;
        }
        let r = Record::new(values, value);
        if !r.boolean("enabled", true) {
            return None;
        }
        let mut c = Config::default();
        if let Some(size) = r.get("cell").and_then(|x| r.values.double(x)) {
            c.cell = Config::scalar_cell(size as f32);
        } else if r.list("cell").is_some_and(|v| v.len() == 2) {
            c.cell = r.range("cell", c.cell);
        }
        let pair = |name| {
            let v = r.list(name).filter(|v| v.len() == 2)?;
            Some([r.values.double(v[0])? as f32, r.values.double(v[1])? as f32])
        };
        let color = |name| r.get(name).map(|value| r.packed(Some(value), 0xff000000, 0xff000000));
        c.edges = r.boolean("edges", true);
        c.crisp = r.boolean("crisp", false);
        c.animate = r.boolean("animate", true);
        c.levels = r.float("levels", 0.) as u8;
        c.stars = r.float("stars", c.stars);
        c.hue_shift = r.float("hueShift", c.hue_shift);
        c.fog = pair("fog");
        c.fog_color = color("fogColor");
        c.background = color("background");
        c.horizon = color("horizon");
        c.shade = r.float("shade", c.shade);
        c.exposure = r.float("exposure", c.exposure);
        c.edge_threshold = r.float("edgeThreshold", c.edge_threshold);
        c.glow = r.float("glow", c.glow);
        c.vignette = r.float("vignette", c.vignette);
        c.quiet = r.float("quiet", c.quiet);
        c.focus = r.float("focus", c.focus);
        c.ground_dim = r.float("groundDim", c.ground_dim);
        c.aerial = r.float("aerial", c.aerial);
        c.aerial_range = pair("aerialRange");
        if let Some(v) = r.get("outline") {
            if let Some(pair) = r
                .list("outline")
                .filter(|a| a.len() == 2 && matches!(a[0], Value::String(_)))
            {
                c.outline = r.number(Some(pair[1]), 1.);
                c.outline_color = Some(r.packed(Some(pair[0]), u32::MAX, u32::MAX));
            } else if matches!(v, Value::String(_)) {
                c.outline = 1.;
                c.outline_color = Some(r.packed(Some(v), u32::MAX, u32::MAX));
            } else {
                c.outline = r.float("outline", f32::from(matches!(v, Value::Bool(true))));
            }
        }
        let glyphs = |key, fallback, n| {
            r.text(key)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .chars()
                .take(n)
                .collect::<String>()
        };
        let edges = glyphs("edgeGlyphs", "|/-\\", 5);
        Some(AsciiStyle {
            config: c.normalized(),
            palette: r
                .list("palette")
                .unwrap_or_default()
                .iter()
                .take(16)
                .map(|&v| r.packed(Some(v), u32::MAX, u32::MAX))
                .collect(),
            glyphs: [
                glyphs("ramp", " .:-=+*#%@", 24),
                if edges.chars().count() == 4 {
                    edges
                } else {
                    "|/-\\".to_owned()
                },
                glyphs("water", " .-~=≈", 8),
                glyphs("grass", " .,;!|", 8),
            ],
            bold: r.boolean("bold", false),
        })
    }
}

impl Record<'_> {
    pub(super) fn ascii_style(self) -> Option<AsciiStyle> {
        AsciiStyle::read(self.values, self.get("ascii")?)
    }

    pub(super) fn ascii_node(self) -> Option<AsciiNode> {
        let detail = self.float("asciiDetail", 1.).round().clamp(1., 4.);
        let style = match self.text("ascii") {
            Some("water") => 1,
            Some("grass" | "foliage") => 2,
            Some("glow") => 3,
            Some("plain") => 4,
            Some("hero") if detail >= 2. => 6,
            Some("hero") => 5,
            _ if detail >= 2. => 7,
            _ => 0,
        };
        let settings = [
            self.float("asciiExposure", 1.).clamp(0.25, 2.),
            self.float("asciiFill", 0.).clamp(0., 1.),
            f32::from(!self.boolean("asciiEdges", true)),
            detail,
        ];
        let tint = self.get("asciiTint").map_or([0.; 4], |v| {
            let c = self.packed(Some(v), u32::MAX, u32::MAX);
            let rgb = [0, 8, 16].map(|i| ((c >> i) & 255u32) as f32 / 255.);
            let [l, a, b] = loom_ascii_3d::oklab(rgb, false);
            [l, a, b, self.float("asciiTintMix", 0.7).clamp(0., 1.)]
        });
        (style != 0 || settings != [1., 0., 0., 1.] || tint[3] > 0.).then_some(AsciiNode { style, settings, tint })
    }
}
