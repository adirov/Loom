pub struct Vocabulary<'a> {
    pub views: Vec<&'a str>,
    pub properties: Vec<&'a str>,
    pub aliases: Vec<String>,
    pub functions: Vec<&'a str>,
    pub lambdas: Vec<&'a str>,
    pub keywords: Vec<&'a str>,
    pub colors: Vec<&'a str>,
    pub fonts: Vec<&'a str>,
    pub images: Vec<&'a str>,
    pub capabilities: Vec<&'a str>,
}

pub fn component_section(
    out: &mut String,
    title: &str,
    source: &str,
    fallback_word: Option<fn(char) -> bool>,
) {
    if source.is_empty() {
        return;
    }
    out.push_str(&format!("## {title} components\n\n"));
    let mut signature = |name: &str, parameters: Vec<&str>| {
        out.push_str(&format!("- `{name}({})`\n", parameters.join(", ")));
    };
    if let Ok(file) = crate::parse(source) {
        let mut components: Vec<_> = file.components.values().collect();
        components.sort_by_key(|c| c.loc.offset);
        for component in components {
            let parameters = component
                .params
                .iter()
                .map(|(name, _)| name.as_str())
                .collect();
            signature(&component.name, parameters);
        }
    } else if let Some(word) = fallback_word {
        for (name, parameters) in crate::language::component_headers(source, word) {
            signature(name, parameters);
        }
    }
    out.push_str("\n```\n");
    out.push_str(source.trim());
    out.push_str("\n```\n\n");
}

pub fn render(vocabulary: Vocabulary<'_>, prelude: &str, components: &str, word: fn(char) -> bool) -> String {
    let Vocabulary {
        views, properties: mut props, mut aliases, functions, lambdas, mut keywords,
        colors, fonts, images, capabilities,
    } = vocabulary;
    let mut out = format!(
        "# Loom reference (generated from the running engine)\n\n## Views\n\n{}\n\n",
        views.join(", ")
    );
    props.sort_unstable();
    out.push_str(&format!(
        "## Properties (use as `.name(value)` or `name:`)\n\n{}\n\n",
        props.join(", ")
    ));
    aliases.sort();
    aliases.dedup();
    out.push_str(&format!("Aliases: {}\n\n", aliases.join(", ")));
    out.push_str("Shorthand modifiers: bold(), fillWidth(), fillHeight(), grow(), border(), shadow(), animation(), padding(h:v:top:bottom:leading:trailing:), margin(h:v:top:bottom:leading:trailing:), lineHeight(n)/lineHeight(points:), cornerRadius(topLeading:topTrailing:bottomLeading:bottomTrailing:), border(color, top:bottom:leading:trailing:), border(color, width, dash:), frame(width:height:min…:max…:), offset(x:y:), font(size:weight:)\n\n");
    out.push_str(&format!("## Functions\n\n{} (aliases: len, string, tr, sorted, reversed, where)\n\nWith a lambda (`x => e`, `(x, i) => e`): {}\n\n", functions.join(", "), lambdas.join(", ")));
    keywords.sort_unstable();
    out.push_str(&format!("## Keywords\n\n{}\n\n", keywords.join(", ")));
    component_section(&mut out, "Prelude", prelude, Some(word));
    component_section(&mut out, "User", components, Some(word));
    for (title, mut items) in [
        ("Theme colour tokens", colors),
        ("Font styles", fonts),
        ("Images", images),
        ("Host capabilities", capabilities),
    ] {
        if !items.is_empty() {
            items.sort_by(|a, b| loom_strings::canonical(a).cmp(&loom_strings::canonical(b)));
            out.push_str(&format!("## {title}\n\n{}\n\n", items.join(", ")));
            if title == "Images" {
                out.push_str("Any other name is drawn as an SF Symbol.\n\n");
            }
        }
    }
    out
}
