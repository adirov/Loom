use crate::{
    CompileError, Lexer, Parser, Token, TokenKind, Value,
    syntax::{Arg, ArgValue, Component, Expr, View},
};
use std::{collections::BTreeSet, ops::Range};

type Result<T> = std::result::Result<T, CompileError>;
const MAX_BUILT_INS: usize = 2;

fn failure(message: impl Into<String>) -> CompileError {
    CompileError::new(message, 1, 1)
}

fn braces(tokens: &[Token]) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut open = None;
    for (i, token) in tokens.iter().enumerate() {
        let TokenKind::Symbol(mark) = token.kind else { continue };
        if open.is_some() && !matches!(mark, "{" | "}") {
            continue;
        }
        match mark {
            "(" | "[" | "{" => {
                if mark == "{" && depth == 0 {
                    open = Some(i);
                }
                depth += 1;
            }
            ")" | "]" | "}" => {
                depth = depth.checked_sub(1)?;
                if let Some(start) = open
                    && depth == 0
                {
                    return Some((start, i));
                }
            }
            _ => {}
        }
    }
    None
}

fn byte(text: &str, offset: u64) -> Result<usize> {
    let mut at = 0;
    for (i, c) in text.char_indices() {
        if at == offset {
            return Ok(i);
        }
        at += c.len_utf16() as u64;
    }
    if at == offset { Ok(text.len()) } else { Err(failure("Invalid component range")) }
}

fn replacement(header: &[Token], tokens: &[Token], layout: bool) -> Result<std::rc::Rc<Component>> {
    let end = if layout {
        header.iter().position(|t| t.kind == TokenKind::Symbol("{"))
    } else {
        braces(header).map(|(i, _)| i)
    };
    if !end.is_some_and(|end| tokens.len() > end && header[..=end].iter().zip(tokens).all(|(a, b)| a.kind == b.kind)) {
        return Err(failure(if layout {
            "Keep the original component signature"
        } else {
            "Keep the contract's parameters and defaults exactly"
        }));
    }
    let f = Parser::new(tokens.to_vec(), false).file(false)?;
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
        return Err(failure(if layout {
            "Expected one layout component"
        } else {
            "Write exactly one component: no state, on, func, import, meta or root views"
        }));
    }
    f.components.into_values().next().ok_or_else(|| failure("Expected a component"))
}

fn single(component: &Component) -> bool {
    let mut roots = component.body.iter().filter(|v| !matches!(v, View::Local(..)));
    matches!(roots.next(), Some(View::Call {name, ..}) if name != "Group") && roots.next().is_none()
}

fn uses(source: &str, tokens: &[Token]) -> Result<Vec<Range<usize>>> {
    let mut ranges = Vec::new();
    for w in tokens.windows(3) {
        if matches!(&w[0].kind, TokenKind::Ident(s) if s=="BuiltIn")
            && w[1].kind == TokenKind::Symbol("(")
            && w[2].kind == TokenKind::Symbol(")")
        {
            if ranges.len() == MAX_BUILT_INS {
                return Err(failure(format!("Use BuiltIn() at most {MAX_BUILT_INS} times")));
            }
            ranges.push(byte(source, w[0].loc.offset)?..byte(source, w[2].end)?);
        }
    }
    Ok(ranges)
}

pub fn layer_contract(
    name: &str,
    current: Option<i64>,
    requested: Option<i64>,
    protected: bool,
    official: bool,
) -> Result<()> {
    let Some(version) = current else {
        return Err(failure(format!("Unknown component {name}. Read the contracts with loom docs skins.")));
    };
    let Some(requested) = requested else {
        return Err(failure(format!(
            "Name the contract version of {name} in manifest.contracts (the app has {version})"
        )));
    };
    if requested != version {
        return Err(failure(format!(
            "{name} implements contract version {requested}, the app has {version}"
        )));
    }
    if protected && !official {
        return Err(failure(format!("{name} frames protected screens, so only official skins implement it")));
    }
    Ok(())
}

pub fn probe_declarations(sample: &str) -> Result<(String, Vec<String>)> {
    let names = bindings(sample)?;
    let mut source = String::new();
    for name in &names {
        source.push_str(&format!("state {name} = \"\"\n"));
    }
    Ok((source, names))
}

pub fn implementation(source: &str, definition: &str, base: &str) -> Result<String> {
    let original = Lexer::new(definition, 0, 1).tokens()?;
    let tokens = Lexer::new(source, 0, 1).tokens()?;
    let component = replacement(&original, &tokens, false)?;
    let simple =
        Parser::new(original, false).file(false)?.components.values().next().is_some_and(|component| single(component));
    if simple && !single(&component) {
        return Err(failure(format!(
            "Keep one root view, as the built-in {} has: callers put modifiers on it",
            component.name
        )));
    }
    let base_tokens = Lexer::new(base, 0, 1).tokens()?;
    let (left, right) = braces(&base_tokens).ok_or_else(|| failure("Invalid base component"))?;
    let body = &base[byte(base, base_tokens[left].end)?..byte(base, base_tokens[right].loc.offset)?];
    let ranges = uses(source, &tokens)?;
    let direct = simple
        && ranges.len() == 1
        && matches!(component.body.last(), Some(View::Call { name, children: None, trailing_action: None, .. }) if name == "BuiltIn");
    let mut text = source.to_owned();
    for range in ranges.into_iter().rev() {
        let rendered = if direct { format!("{body}\n") } else { format!("Group {{\n{body}\n}}") };
        text.replace_range(range, &rendered);
    }
    Ok(text)
}

pub fn bindings(sample: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    if sample.contains('$') {
        let tokens = Lexer::new(sample, 0, 1).tokens()?;
        for pair in tokens.windows(2) {
            if pair[0].kind == TokenKind::Symbol("$")
                && let TokenKind::Ident(name) = &pair[1].kind
                && seen.insert(name)
            {
                result.push(name.clone());
            }
        }
    }
    Ok(result)
}

fn measurement(arg: &Arg) -> Result<i64> {
    if let ArgValue::Expr(Expr::Literal(Value::Int(n @ 0..=60))) = arg.value {
        Ok(n)
    } else {
        Err(failure("Use a whole number from 0 to 60"))
    }
}

fn wrap(body: &[View], original: &str, depth: usize) -> Result<String> {
    let [View::Call { name, args, children, trailing_action: None, modifiers, .. }] = body else {
        return Err(failure("Wrap exactly one BuiltIn() in layout containers"));
    };
    if name == "BuiltIn" && args.is_empty() && children.is_none() && modifiers.is_empty() {
        return Ok(original.to_owned());
    }
    let Some(children) = children.as_ref().filter(|_| {
        depth < 4
            && matches!(name.as_str(), "VStack" | "HStack" | "ZStack" | "Group")
            && args.len() <= 1
            && modifiers.len() <= 1
    }) else {
        return Err(failure("Use up to four layout containers around BuiltIn()"));
    };
    let mut text = name.clone();
    if let Some(arg) = args.first() {
        if !matches!(name.as_str(), "VStack" | "HStack") || arg.label.as_deref() != Some("spacing") {
            return Err(failure("Only stack spacing can be specified"));
        }
        text += &format!("(spacing: {})", measurement(arg)?);
    }
    text += &format!(" {{\n{}\n}}", wrap(children, original, depth + 1)?);
    if let Some(m) = modifiers.first() {
        if m.name != "padding" || m.views.is_some() || !(1..=4).contains(&m.args.len()) {
            return Err(failure("Only padding is supported on wrappers"));
        }
        let mut labels = BTreeSet::new();
        let mut padding = Vec::new();
        for arg in &m.args {
            if arg.label.is_none() && m.args.len() == 1 {
                padding.push(measurement(arg)?.to_string());
            } else if let Some(label @ ("h" | "v" | "top" | "bottom" | "leading" | "trailing")) = arg.label.as_deref()
                && labels.insert(label)
            {
                padding.push(format!("{label}: {}", measurement(arg)?));
            } else {
                return Err(failure("Use a distinct padding edge"));
            }
        }
        text += &format!(".padding({})", padding.join(", "));
    }
    Ok(text)
}

pub fn layout(source: &str, definition: &str) -> Result<String> {
    let original = Lexer::new(definition, 0, 1).tokens()?;
    let tokens = Lexer::new(source, 0, 1).tokens()?;
    let component = replacement(&original, &tokens, true)?;
    let Some((header, body)) =
        definition.split_once('{').and_then(|(h, b)| b.rsplit_once('}').map(|(inner, _)| (h, inner)))
    else {
        return Err(failure("Invalid component definition"));
    };
    let content = if component.name == "SectionGap"
        && let [View::Call { name, args, children: None, trailing_action: None, modifiers, .. }] =
            component.body.as_slice()
        && name == "Spacer"
        && args.is_empty()
        && let [frame] = modifiers.as_slice()
        && frame.name == "frame"
        && frame.views.is_none()
        && let [height] = frame.args.as_slice()
        && height.label.as_deref() == Some("height")
    {
        format!("Spacer().frame(height: {})", measurement(height)?)
    } else {
        wrap(&component.body, body, 0)?
    };
    Ok(format!("{header}{{\n{content}\n}}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_defaults_and_one_root_even_on_a_unicode_base() {
        let base = r#"component Badge(text = "🦆") { Text(text) }"#;
        let wrapped = r#"component Badge(text = "🦆") { BuiltIn().padding(2) }"#;
        let result = implementation(wrapped, base, base).unwrap();
        assert_eq!(result, "component Badge(text = \"🦆\") {  Text(text) \n.padding(2) }");
        for wrong in [
            wrapped.replace("🦆", "x"),
            wrapped.replace("BuiltIn()", "BuiltIn() BuiltIn()"),
            format!("{wrapped}\nstate x = 5"),
        ] {
            assert!(implementation(&wrong, base, base).is_err());
        }
        assert_eq!(bindings("text: $title, value: $active, other: $title").unwrap(), ["title", "active"]);
    }

    #[test]
    fn legacy_layout_is_bounded_and_keeps_the_original_view() {
        let base = "component Row() { Text(1) }";
        let proposed = "component Row() { VStack(spacing: 6) { BuiltIn() }.padding(h: 4) }";
        assert_eq!(
            layout(proposed, base).unwrap(),
            "component Row() {\nVStack(spacing: 6) {\n Text(1) \n}.padding(h: 4)\n}"
        );
        for bad in [
            "VStack(spacing: 61) { BuiltIn() }",
            "BuiltIn().padding(2)",
            "HStack { Text(2) }",
            "Group { BuiltIn() }.padding(h: 1, h: 2)",
        ] {
            assert!(layout(&format!("component Row() {{ {bad} }}"), base).is_err());
        }
    }
}
