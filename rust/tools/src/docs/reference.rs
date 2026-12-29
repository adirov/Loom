use loom_compiler::{Builtin, PropKey, documentation::reference::{Vocabulary, render}};

pub const VIEWS: &[&str] = &[
    "VStack",
    "HStack",
    "ZStack",
    "Text",
    "Image",
    "Spacer",
    "Divider",
    "Button",
    "Toggle",
    "TextField",
    "SearchField",
    "TokenField",
    "Slider",
    "Progress",
    "ScrollView",
    "Pager",
    "List",
    "LazyGrid",
    "Grid",
    "Rect",
    "Circle",
    "Path",
    "MetalView",
    "Group",
    "Wrap",
    "Spinner",
    "StepSlider",
    "Media",
    "Scene3D",
    "Particles",
    "Segments",
    "ViewThatFits",
    "RadialProgress",
    "InfiniteProgress",
    "VoiceBlob",
    "PieChart",
    "Chart",
    "ChartPreview",
    "ChartLegend",
    "Svg",
    "Span",
    "Physics",
    "Mesh",
    "Light",
    "Voxels",
    "Terrain",
    "Model",
    "GlyphGrass",
    "Particles3D",
    "Emitter3D",
    "Sprites3D",
    "NavGrid",
    "Panel3D",
    "FireTimer",
    "TimePicker",
    "ColorPicker",
    "CodeField",
    "KeyEntry",
    "GlassWave",
];
pub const KEYWORDS: &[&str] = &[
    "after",
    "animate",
    "async",
    "await",
    "catch",
    "component",
    "content",
    "debounce",
    "else",
    "emit",
    "enum",
    "every",
    "exclusive",
    "false",
    "for",
    "from",
    "func",
    "id",
    "if",
    "import",
    "in",
    "key",
    "let",
    "meta",
    "nil",
    "pixels",
    "requires",
    "return",
    "shader",
    "slot",
    "spritesheet",
    "state",
    "throttle",
    "tilemap",
    "title",
    "true",
    "try",
    "type",
    "var",
    "voxels",
    "withAnimation",
];

pub(crate) const DEFAULT_COLORS: &[&str] = &[
    "accent",
    "accentText",
    "background",
    "black",
    "blue",
    "card",
    "clear",
    "gray",
    "green",
    "groupedBackground",
    "indigo",
    "muted",
    "orange",
    "overlay",
    "pink",
    "purple",
    "red",
    "secondary",
    "separator",
    "surface",
    "systemBlue",
    "systemOrange",
    "systemTeal",
    "systemYellow",
    "teal",
    "text",
    "track",
    "white",
    "yellow",
];

pub(crate) const DEFAULT_FONTS: &[&str] = &[
    "body",
    "callout",
    "caption",
    "footnote",
    "headline",
    "largeTitle",
    "subheadline",
    "title",
    "title2",
];

pub(crate) const SYSTEM_COLORS: &[&str] =
    &["systemBlue", "systemOrange", "systemTeal", "systemYellow"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostVocabulary {
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub images: Vec<String>,
}

impl Default for HostVocabulary {
    fn default() -> Self {
        Self {
            colors: DEFAULT_COLORS.iter().map(|s| (*s).to_owned()).collect(),
            fonts: DEFAULT_FONTS.iter().map(|s| (*s).to_owned()).collect(),
            images: Vec::new(),
        }
    }
}

pub fn reference(desktop: bool) -> String {
    with_host(desktop, "", "", &HostVocabulary::default())
}

pub(super) fn with_host(
    desktop: bool,
    prelude: &str,
    components: &str,
    host: &HostVocabulary,
) -> String {
    let props: Vec<_> = PropKey::ALL
        .iter()
        .filter(|p| {
            !p.is_internal()
                && !matches!(
                    p.name(),
                    "storyRing"
                        | "pressBorder"
                        | "bars"
                        | "hoverPoint"
                        | "changeOf"
                        | "borderBackground"
                        | "revealsSpoilers"
                        | "onChangeOf"
                        | "ticks"
                        | "hoverBorder"
                        | "peaks"
                        | "italic"
                )
        })
        .map(|p| p.name())
        .collect();
    let mut aliases: Vec<_> = PropKey::aliases()
        .iter()
        .map(|(a, p)| format!("{a} → {}", p.name()))
        .collect();
    aliases.extend([
        "direction → layoutDirection".into(),
        "features → fontFeatures".into(),
    ]);
    let functions: Vec<_> = Builtin::ALL
        .iter()
        .filter(|b| b.name() != "entries" && !b.name().starts_with('#'))
        .map(|b| b.name())
        .collect();
    fn items(values: &[String], desktop: bool) -> Vec<&str> {
        if desktop { values.iter().map(String::as_str).collect() } else { Vec::new() }
    }
    render(Vocabulary {
        views: VIEWS.to_vec(),
        properties: props,
        aliases,
        functions,
        lambdas: vec!["map", "filter", "sum", "sortBy", "any", "all", "count", "first", "findIndex", "minBy", "maxBy", "reduce", "groupBy", "find"],
        keywords: KEYWORDS.to_vec(),
        colors: items(&host.colors, desktop),
        fonts: items(&host.fonts, desktop),
        images: items(&host.images, desktop),
        capabilities: Vec::new(),
    }, prelude.strip_prefix('\u{feff}').unwrap_or(prelude),
       components.strip_prefix('\u{feff}').unwrap_or(components),
       loom_text_tools::is_word_scalar)
}
