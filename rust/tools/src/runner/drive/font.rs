use super::{Screen, Value};
use loom_compiler::PropKey;
use loom_runtime::host::TextStyles;

pub struct Font {
    pub style: Option<String>,
    pub size: f64,
    weight: String,
    design: Option<String>,
    spacing: Option<String>,
    is_featured: bool,
    is_set: bool,
}

fn has_features(value: &Value) -> bool {
    let is_tag = |tag: &str| tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_alphanumeric());
    match value.as_list() {
        Some(tags) => tags.iter().filter_map(Value::as_str).any(is_tag),
        None => value.as_str().is_some_and(|tags| {
            tags.split(',')
                .any(|tag| is_tag(tag.trim_matches([' ', '\t'])))
        }),
    }
}

#[derive(Default)]
struct FontSpec {
    style: Option<String>,
    size: Option<f64>,
    weight: Option<String>,
    design: Option<String>,
    spacing: Option<Value>,
    is_featured: bool,
    is_set: bool,
}

impl FontSpec {
    fn local(screen: &Screen<'_>, index: usize) -> Self {
        let mut spec = Self::default();
        let limited = |v: &Value| {
            v.as_double()
                .filter(|n| n.is_finite())
                .map(|n| n.clamp(0., 512.))
        };
        let filled = |v: &Value| (*v != Value::Null).then(|| v.text());
        for (key, value) in screen.fonts(index) {
            spec.is_set = true;
            match key {
                PropKey::Font => match limited(&value) {
                    Some(points) if value.as_str().is_none() => spec.size = Some(points),
                    _ => spec.style = filled(&value),
                },
                PropKey::FontSize => spec.size = limited(&value),
                PropKey::FontWeight => spec.weight = filled(&value),
                PropKey::FontDesign => {
                    spec.design = value
                        .as_str()
                        .filter(|name| {
                            matches!(
                                *name,
                                "default" | "app" | "rounded" | "serif" | "monospaced" | "mono"
                            )
                        })
                        .map(str::to_owned)
                }
                PropKey::Monospaced => spec.spacing = (value != Value::Null).then_some(value),
                PropKey::FontFeatures => spec.is_featured = has_features(&value),
                _ => {}
            }
        }
        spec
    }

    fn inherit(mut self, parent: Self) -> Self {
        if self.style.is_none() {
            self.style = parent.style;
            self.size = self.size.or(parent.size);
            self.weight = self.weight.or(parent.weight);
        }
        self.design = self.design.or(parent.design);
        self.spacing = self.spacing.or(parent.spacing);
        self.is_featured |= parent.is_featured;
        self
    }
}

impl Font {
    pub fn of<'a>(screen: &Screen<'a>, index: usize) -> Self {
        let spec = screen
            .ancestors(index)
            .skip(1)
            .fold(FontSpec::local(screen, index), |child, parent| {
                child.inherit(FontSpec::local(screen, parent))
            });
        let style = spec.style;
        let of_theme = |styles: &'a TextStyles| {
            let own = style.as_deref().and_then(|name| styles.get(name));
            let font = own.or_else(|| styles.get("body"));
            font.map_or((13., "regular"), |(size, weight)| (*size, weight))
        };
        let standard = || match style.as_deref() {
            Some("largeTitle") => (26., "bold"),
            Some("title") => (20., "semibold"),
            Some("title2") => (17., "semibold"),
            Some("headline") => (15., "semibold"),
            Some("callout" | "subheadline") => (12., "regular"),
            Some("caption") => (11., "regular"),
            Some("footnote") => (10., "regular"),
            _ => (13., "regular"),
        };
        let (points, base) = screen.styles.map_or_else(standard, of_theme);
        Self {
            style,
            size: spec.size.unwrap_or(points).clamp(1., 200.),
            weight: spec.weight.unwrap_or_else(|| base.to_owned()),
            design: spec
                .design
                .filter(|name| !matches!(name.as_str(), "default" | "app")),
            spacing: spec.spacing.filter(Value::is_truthy).map(|v| v.text()),
            is_featured: spec.is_featured,
            is_set: spec.is_set,
        }
    }
    pub fn source(&self) -> &str {
        let own = if self.is_set { ".font" } else { "default" };
        self.style.as_deref().unwrap_or(own)
    }
    pub fn is_bold(&self) -> bool {
        self.weight == "bold"
            || self.weight == "semibold"
                && (self.spacing.is_some() || self.design.is_some() || self.is_featured)
    }
    pub fn name(&self) -> String {
        const WEIGHTS: [(&str, &str, &str); 9] = [
            ("ultraLight", "UltraLight", "Ultralight"),
            ("thin", "Thin", "Thin"),
            ("light", "Light", "Light"),
            ("regular", "", "Regular"),
            ("medium", "Medium", "Medium"),
            ("semibold", "Demi", "Semibold"),
            ("bold", "Bold", "Bold"),
            ("heavy", "Heavy", "Heavy"),
            ("black", "Black", "Black"),
        ];
        let weight = WEIGHTS.iter().position(|w| w.0 == self.weight).unwrap_or(3);
        let digits = self.spacing.as_deref() == Some("digits");
        let even = self.spacing.is_some() && !digits;
        let narrowed = if even { weight.clamp(2, 7) } else { weight };
        match self.design.as_deref() {
            Some("rounded") => format!(".AppleSystemUIFontRounded-{}", WEIGHTS[narrowed].2),
            Some("serif") => format!(".NewYork-{}", WEIGHTS[narrowed.max(3)].2),
            design if design.is_some() || even => {
                format!(
                    ".AppleSystemUIFontMonospaced-{}",
                    WEIGHTS[weight.clamp(2, 7)].2
                )
            }
            _ if digits || self.is_featured => format!(".SFNS-{}", WEIGHTS[weight].2),
            _ => format!(".AppleSystemUIFont{}", WEIGHTS[weight].1),
        }
    }
}
