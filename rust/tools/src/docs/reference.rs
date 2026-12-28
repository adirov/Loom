use loom_compiler::{Builtin, Lexer, PropKey, TokenKind};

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

fn sorted_csv(items: &[String]) -> String {
    let mut sorted: Vec<&str> = items.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.join(", ")
}

pub fn reference(desktop: bool) -> String {
    with_host(desktop, "", "", &HostVocabulary::default())
}

fn component_section(out: &mut String, title: &str, source: &str) {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if source.is_empty() {
        return;
    }
    out.push_str(&format!("## {title} components\n\n"));
    let (tokens, _) = Lexer::new(source, 0, 1).tokens_without_invalid();
    let mut tokens = tokens.iter().map(|t| &t.kind).peekable();
    while let Some(token) = tokens.next() {
        if !matches!(token, TokenKind::Ident(word) if word == "component") {
            continue;
        }
        let Some(TokenKind::Ident(name)) = tokens.next() else {
            continue;
        };
        let mut params = Vec::new();
        if matches!(tokens.peek(), Some(TokenKind::Symbol("("))) {
            tokens.next();
            let mut parameter = true;
            for token in tokens.by_ref() {
                match token {
                    TokenKind::Symbol(")") => break,
                    TokenKind::Symbol(",") => parameter = true,
                    TokenKind::Ident(value) if parameter => {
                        params.push(value.as_str());
                        parameter = false;
                    }
                    TokenKind::Eof => params.clear(),
                    _ => {}
                }
            }
        }
        out.push_str(&format!("- `{name}({})`\n", params.join(", ")));
    }
    out.push_str("\n```\n");
    out.push_str(source.trim());
    out.push_str("\n```\n\n");
}

pub(super) fn with_host(
    desktop: bool,
    prelude: &str,
    components: &str,
    host: &HostVocabulary,
) -> String {
    let mut out = format!(
        "# Loom reference (generated from the running engine)\n\n## Views\n\n{}\n\n",
        VIEWS.join(", ")
    );
    let mut props: Vec<_> = PropKey::ALL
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
    props.sort_unstable();
    out.push_str(&format!(
        "## Properties (use as `.name(value)` or `name:`)\n\n{}\n\n",
        props.join(", ")
    ));
    let mut aliases: Vec<_> = PropKey::aliases()
        .iter()
        .map(|(a, p)| format!("{a} → {}", p.name()))
        .collect();
    aliases.extend([
        "direction → layoutDirection".into(),
        "features → fontFeatures".into(),
    ]);
    aliases.sort();
    aliases.dedup();
    out.push_str(&format!("Aliases: {}\n\n", aliases.join(", ")));
    out.push_str("Shorthand modifiers: bold(), fillWidth(), fillHeight(), grow(), border(), shadow(), animation(), padding(h:v:top:bottom:leading:trailing:), margin(h:v:top:bottom:leading:trailing:), lineHeight(n)/lineHeight(points:), cornerRadius(topLeading:topTrailing:bottomLeading:bottomTrailing:), border(color, top:bottom:leading:trailing:), border(color, width, dash:), frame(width:height:min…:max…:), offset(x:y:), font(size:weight:)\n\n");
    let functions: Vec<_> = Builtin::ALL
        .iter()
        .filter(|b| b.name() != "entries" && !b.name().starts_with('#'))
        .map(|b| b.name())
        .collect();
    out.push_str(&format!("## Functions\n\n{} (aliases: len, string, tr, sorted, reversed, where)\n\nWith a lambda (`x => e`, `(x, i) => e`): map, filter, sum, sortBy, any, all, count, first, findIndex, minBy, maxBy, reduce, groupBy, find\n\n",functions.join(", ")));
    out.push_str(&format!("## Keywords\n\n{}\n\n", KEYWORDS.join(", ")));
    component_section(&mut out, "Prelude", prelude);
    component_section(&mut out, "User", components);
    if desktop {
        if !host.colors.is_empty() {
            out.push_str(&format!(
                "## Theme colour tokens\n\n{}\n\n",
                sorted_csv(&host.colors)
            ));
        }
        if !host.fonts.is_empty() {
            out.push_str(&format!(
                "## Font styles\n\n{}\n\n",
                sorted_csv(&host.fonts)
            ));
        }
        if !host.images.is_empty() {
            out.push_str(&format!(
                "## Images\n\n{}\n\nAny other name is drawn as an SF Symbol.\n\n",
                sorted_csv(&host.images)
            ));
        }
    }
    out
}
