use super::*;
use loom_compiler::{
    ActionOp, Lexer, NodeKind, Options as CompileOptions, TokenKind, Trust, libraries::Libraries,
};
use loom_svg::Limits;
use loom_vectors::table::is_valid_name;

fn emits(ops: &[ActionOp]) -> bool {
    ops.iter().any(|op| match op {
        ActionOp::Emit { .. } => true,
        ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => emits(ops),
        ActionOp::IfElse {
            then, otherwise, ..
        } => emits(then) || emits(otherwise),
        _ => false,
    })
}

fn screen(key: &str, source: &str, replacing: bool, catalog: &Value) -> Result<usize, String> {
    if strings(catalog, "locked")
        .iter()
        .any(|prefix| key.starts_with(prefix))
    {
        return Err("Protected screen. Remove this target and choose an unlocked id.".into());
    }
    let mut libraries = Libraries::default();
    if !replacing {
        libraries.declare(loom_compiler::libraries::Library::from_json(&encode(
            catalog.field("library"),
        ))?);
    }
    let options = CompileOptions {
        trust: Trust::User,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let doc = loom_compiler::compile(source, &options)
        .map_err(|e| e.to_string())?
        .document;
    let denied = doc.nodes.iter().any(|node| {
        matches!(
            node.kind,
            NodeKind::TextField
                | NodeKind::SearchField
                | NodeKind::TokenField
                | NodeKind::CodeField
                | NodeKind::ColorPicker
                | NodeKind::TimePicker
        )
    });
    if denied
        || doc.nodes.len() > 2048
        || doc.exprs.len() > 8192
        || doc.state.len() > 128
        || doc.sources.len() > 8
        || doc.actions.len() > 512
        || doc.meta.iter().any(|(key, _)| &**key != "contractVersion")
        || crate::sandbox::Profile::Background
            .rules()
            .skin_violation(&doc, replacing)
            .is_some()
        || doc.actions.iter().any(|a| emits(&a.ops))
        || doc.functions.iter().any(|f| {
            replacing
                || !matches!(
                    &**f,
                    "skin.account"
                        | "skin.open"
                        | "skin.switchAccount"
                        | "skin.night"
                        | "skin.status"
                        | "skin.show"
                )
        })
    {
        return Err("Use only passive layout or import skin for an added screen. Remove inputs, host events, app libraries and unsupported media.".into());
    }
    let len = doc.encoded()?.len();
    if len > 512 << 10 {
        return Err("Skin screen too large".into());
    }
    Ok(len)
}

fn component(name: &str, text: &str, m: &Value, catalog: &Value, user: bool) -> Result<(), String> {
    loom_compiler::layer_contract(
        name,
        catalog.field("versions").integer(name),
        m.field("contracts").integer(name),
        strings(catalog, "protected").contains(&name),
        !user,
    ).map_err(|e| e.to_string())?;
    let alias = catalog.field("aliases").string(name).unwrap_or(name);
    let args = catalog.field("headers").string(alias).ok_or(INVALID)?;
    let signature = format!("component {alias}({args}) {{");
    let header = Lexer::new(&signature, 0, 1)
        .tokens()
        .map_err(|e| e.to_string())?;
    let mut tokens = Lexer::new(text, 0, 1).tokens().map_err(|e| e.to_string())?;
    if name != alias
        && let Some(token) = tokens.get_mut(1)
        && matches!(&token.kind, TokenKind::Ident(s) if s==name)
    {
        token.kind = TokenKind::Ident(alias.to_owned());
    }
    if tokens.len() < header.len()
        || !header[..header.len() - 1]
            .iter()
            .zip(&tokens)
            .all(|(a, b)| a.kind == b.kind)
    {
        return Err("1:1: Keep the contract's parameters and defaults exactly".into());
    }
    let uses = tokens
        .windows(3)
        .filter(|w| {
            matches!(&w[0].kind,TokenKind::Ident(s) if s=="BuiltIn")
                && w[1].kind == TokenKind::Symbol("(")
                && w[2].kind == TokenKind::Symbol(")")
        })
        .count();
    let f = loom_compiler::Parser::new(tokens, false)
        .file(false)
        .map_err(|e| e.to_string())?;
    if f.components.len() != 1
        || !f.roots.is_empty()
        || !f.imports.is_empty()
        || !f.module_imports.is_empty()
        || !f.title.is_empty()
        || !f.types.is_empty()
        || !f.state.is_empty()
        || !f.meta.is_empty()
        || !f.shaders.is_empty()
        || !f.handlers.is_empty()
        || !f.functions.is_empty()
        || !f.action_functions.is_empty()
        || !f.game_assets.is_empty()
        || !f.voxels.is_empty()
        || !f.sources.is_empty()
    {
        return Err(
            "1:1: Write exactly one component: no state, on, func, import, meta or root views"
                .into(),
        );
    }
    if uses > 2 {
        return Err("1:1: Use BuiltIn() at most 2 times".into());
    }
    Ok(())
}

fn assets(data: &Record) -> Result<(), String> {
    let error = "Invalid RGBA skin assets";
    if data.len() > 32 {
        return Err(error.into());
    }
    let mut total = 0;
    for (name, v) in data.iter() {
        let (Some(w @ 1..=256), Some(h @ 1..=256)) = (v.integer("width"), v.integer("height"))
        else {
            return Err(error.into());
        };
        let bytes = v
            .string("rgba")
            .and_then(|s| loom_wire_bytes::decode_base64(s.as_bytes()))
            .ok_or(error)?;
        total += bytes.len();
        if !valid_id(name) || bytes.len() != (w * h * 4) as usize || total > 1 << 20 {
            return Err(error.into());
        }
    }
    Ok(())
}

fn icons(layer: &Value, user: bool, failures: &mut BTreeMap<String, String>) -> Result<(), String> {
    let id = layer.field("manifest").string("id").unwrap();
    let icons = layer.field("icons");
    let (limit, kib) = if user { (64, 512) } else { (512, 1536) };
    if count(icons) > limit {
        return Err(format!("Use at most {limit} icons in {id}."));
    }
    if entries(icons)
        .map(|(_, s)| s.as_str().unwrap().len())
        .sum::<usize>()
        > kib << 10
    {
        return Err(format!("Keep the icons of {id} under {kib} KiB of SVG."));
    }
    for (key, value) in entries(icons) {
        if !is_valid_name(key) {
            return Err(format!(
                "Rename icon {} to an app icon name: letters, digits, _, - and . only.",
                prefix(key)
            ));
        }
        let source = value.as_str().unwrap();
        let reason = if source.contains('\0') {
            "Remove binary data from the SVG."
        } else if source.len() > Limits::SKIN_ICON.max_source_bytes {
            "Keep each icon under 32 KiB of SVG."
        } else {
            match loom_svg::compile(source, &Limits::SKIN_ICON) {
                Ok(icon)
                    if (1.0..=128.).contains(&icon.vector.width)
                        && (1.0..=128.).contains(&icon.vector.height) =>
                {
                    failures.remove(&format!("icon.{key}"));
                    continue;
                }
                Ok(_) => "Give the icon a width and height of 1 to 128 points.",
                Err(error) => {
                    failures.insert(
                        format!("icon.{key}"),
                        error.to_string().chars().take(512).collect(),
                    );
                    continue;
                }
            }
        };
        failures.insert(format!("icon.{key}"), reason.into());
    }
    Ok(())
}

fn prefix(s: &str) -> String {
    s.chars().take(64).collect()
}

pub(super) fn check(
    layers: &[Value],
    catalog: &Value,
    build: i64,
    user: bool,
) -> Result<BTreeMap<String, String>, String> {
    let mut failures = BTreeMap::new();
    let mut data = [const { None }; 6];
    let keys = [
        "style",
        "theme",
        "screens",
        "replacements",
        "slots",
        "assets",
    ];
    let mut names = BTreeSet::new();
    for layer in layers {
        let id = layer.field("manifest").string("id").unwrap();
        if !names.insert(id) {
            return Err(format!("The extends chain repeats {id}"));
        }
        for (index, key) in keys.iter().enumerate() {
            let previous = data[index].take().unwrap_or_else(Record::empty);
            data[index] = Some(merge(
                previous,
                layer.field(key),
                if index < 2 { 0 } else { 3 },
            ));
        }
        for key in ["screens", "replacements", "components"] {
            for (name, v) in entries(layer.field(key)) {
                let s = v.as_str().unwrap();
                if !valid_id(name)
                    || name.to_ascii_lowercase().ends_with(".loomb")
                    || s.len() > 128 << 10
                    || s.contains('\0')
                    || s.starts_with("LOOM")
                {
                    return Err(format!(
                        "Shorten or rename {}: a source has a valid id and at most 128 KiB of plain Loom text.",
                        prefix(name)
                    ));
                }
            }
        }
        if count(layer.field("components")) > 2048 {
            return Err("Use at most 2048 components per package.".into());
        }
    }
    let [style, theme, screens, replacements, slots, images] = data.map(Option::unwrap);
    if screens.len() + replacements.len() > 32
        || screens
            .iter()
            .any(|(key, _)| replacements.get(key).is_some())
        || slots
            .values()
            .iter()
            .any(|v| screens.get(v.as_str().unwrap()).is_none())
    {
        return Err("Use at most 32 screens and replacements with different ids. Slots must point to added screens.".into());
    }
    let theme = Value::Record(theme);
    let style = Value::Record(style);
    for layer in layers {
        manifest(layer.field("manifest"), build, &theme, catalog)?;
        style::validate(&style, catalog)?;
        assets(&images)?;
        if slots.iter().any(|(key, val)| {
            !matches!(&**key, "settings" | "chatList.leading") || !valid_id(val.as_str().unwrap())
        }) {
            return Err("Invalid skin screen or slot".into());
        }
    }
    for (index, layer) in layers.iter().enumerate() {
        let last = index + 1 == layers.len();
        icons(layer, last && user, &mut failures)?;
        let m = layer.field("manifest");
        let prefix = if last {
            "component.".into()
        } else {
            format!("component.{}.", m.string("id").unwrap())
        };
        for (name, v) in entries(layer.field("components")) {
            if let Err(e) = component(name, v.as_str().unwrap(), m, catalog, last && user) {
                failures.insert(format!("{prefix}{name}"), e);
            }
        }
    }
    let top = layers.last().unwrap();
    for (key, _) in entries(top.field("manifest").field("contracts")) {
        let error = if !catalog.field("versions").contains(key) {
            format!(
                "This app has no contract {}; the component is skipped.",
                prefix(key)
            )
        } else if !top.field("components").contains(key) {
            format!(
                "manifest.contracts names {}, but the package has no such component; the version is skipped.",
                prefix(key)
            )
        } else {
            continue;
        };
        failures.insert(format!("component.{key}"), error);
    }
    let mut total = 0;
    for (group, replacing) in [(&replacements, true), (&screens, false)] {
        for (name, text) in group.iter() {
            match screen(name, text.as_str().unwrap(), replacing, catalog) {
                Ok(len) => total += len,
                Err(e) => {
                    failures.insert(name.to_string(), e);
                }
            }
            if total > 3 << 20 {
                return Err("Skin documents too large".into());
            }
        }
    }
    Ok(failures)
}
