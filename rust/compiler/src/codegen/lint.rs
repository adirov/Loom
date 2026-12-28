use crate::{BinaryOp, ColorRef, NodeKind, Prop, PropKey, PropValue, Value};

use super::{Codegen, PRELUDE_BASE, Scope, error};
use crate::syntax::{ArgValue, Expr as Ast, Location, Modifier};

const THEME_COLOR_KEYS: [PropKey; 12] = [
    PropKey::Background,
    PropKey::Foreground,
    PropKey::Tint,
    PropKey::BorderColor,
    PropKey::PressColor,
    PropKey::HoverColor,
    PropKey::Ripple,
    PropKey::CaretColor,
    PropKey::HoverTint,
    PropKey::PressTint,
    PropKey::OffTint,
    PropKey::DisabledTint,
];

const KEPT_ON_TRANSPARENT: [PropKey; 14] = [
    PropKey::Foreground,
    PropKey::Font,
    PropKey::FontSize,
    PropKey::FontWeight,
    PropKey::FontDesign,
    PropKey::FontFeatures,
    PropKey::Monospaced,
    PropKey::OnAppear,
    PropKey::OnDisappear,
    PropKey::ChangeOf,
    PropKey::OnChangeOf,
    PropKey::Hidden,
    PropKey::AboveNatives,
    PropKey::BelowNatives,
];

const TEXT_TRANSITIONS: [&str; 6] = ["textMorph", "stream", "push", "pushUp", "pushDown", "pushNumeric"];
const HORIZONTAL_PADDING: [&str; 7] = ["leading", "trailing", "left", "right", "h", "horizontal", "all"];
const VERTICAL_PADDING: [&str; 5] = ["top", "bottom", "v", "vertical", "all"];

fn theme_leaves(e: &Ast, out: &mut Vec<String>) {
    match e {
        Ast::EnumCase(name) => out.push(name.to_string()),
        Ast::Literal(Value::String(s)) => out.push(s.to_string()),
        Ast::Ternary(_, a, b) | Ast::Binary(BinaryOp::Coalesce, a, b) => {
            theme_leaves(a, out);
            theme_leaves(b, out);
        }
        Ast::Call(name, args, _) if name == "color" => args.iter().for_each(|a| theme_leaves(a, out)),
        _ => {}
    }
}

fn known_names(name: &str, known: &std::collections::BTreeSet<String>, kind: &str) -> String {
    let lowered = name.to_lowercase();
    let limit = 2.max(lowered.chars().count() / 3);
    let mut scored = Vec::new();
    for candidate in known {
        let folded = candidate.to_lowercase();
        if lowered.chars().count().abs_diff(folded.chars().count()) > limit {
            continue;
        }
        let distance = edit_distance(&lowered, &folded);
        if distance <= limit {
            scored.push((distance, candidate));
        }
    }
    scored.sort_unstable();
    if scored.is_empty() {
        return format!("; the theme's {kind}: {}", known.iter().map(String::as_str).collect::<Vec<_>>().join(", "));
    }
    let near = scored.iter().take(3).map(|(_, name)| format!(".{name}")).collect::<Vec<_>>().join(", ");
    format!(" (did you mean {near}?)")
}

fn defines(layer: &Ast, name: &str) -> bool {
    match layer {
        Ast::Record(fields) => fields.iter().any(|(key, _)| key == name),
        Ast::Literal(Value::Record(record)) => record.get(name).is_some(),
        _ => false,
    }
}

impl Codegen<'_> {
    fn defines_token(&self, name: &str) -> bool {
        self.file.meta.iter().any(|m| match (m.key.as_str(), &m.value) {
            ("tokens", layer) => defines(layer, name),
            ("tokensState", Ast::Literal(Value::String(slot))) => {
                self.file.state.iter().any(|(s, layer, _)| s == &**slot && defines(layer, name))
            }
            _ => false,
        })
    }

    fn color_problem(&self, text: &str) -> Option<String> {
        if matches!(text, "" | "clear" | "none") {
            return None;
        }
        let Some(color) = ColorRef::parse(text) else {
            return Some(format!(
                "malformed colour \"{text}\": write a theme token such as .accent, or #rgb, #rrggbb or #rrggbbaa"
            ));
        };
        let theme = self.theme?;
        let mut pending = vec![&color];
        while let Some(color) = pending.pop() {
            match color {
                ColorRef::Token(name) => {
                    let base = name.strip_suffix(".darker").or_else(|| name.strip_suffix(".lighter")).unwrap_or(name);
                    if !matches!(name.as_str(), "none" | "clear")
                        && !theme.colors.contains(base)
                        && !self.defines_token(base)
                    {
                        return Some(format!(
                            "unknown colour token .{name}{}",
                            known_names(base, &theme.colors, "colour tokens")
                        ));
                    }
                }
                ColorRef::Themed(a, b) | ColorRef::Blend(a, b, ..) => {
                    pending.push(b);
                    pending.push(a);
                }
                ColorRef::Fixed(base, _) | ColorRef::Alpha(base, _) | ColorRef::Shade(base, _) => pending.push(base),
                ColorRef::Rgba(_) => {}
            }
        }
        None
    }

    fn font_problem(&self, name: &str) -> Option<String> {
        let theme = self.theme?;
        if name.is_empty() || theme.fonts.contains(name) {
            return None;
        }
        Some(format!(
            "unknown font style .{name}{}. For a size write .font(size: 15, weight: .semibold)",
            known_names(name, &theme.fonts, "font styles")
        ))
    }
}

pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let x: Vec<char> = a.chars().collect();
    let y: Vec<char> = b.chars().collect();
    if x.is_empty() {
        return y.len();
    }
    if y.is_empty() {
        return x.len();
    }
    let mut previous: Vec<usize> = (0..=y.len()).collect();
    let mut current = previous.clone();
    for i in 1..=x.len() {
        current[0] = i;
        for j in 1..=y.len() {
            let substitution = previous[j - 1] + usize::from(x[i - 1] != y[j - 1]);
            current[j] = (previous[j] + 1).min(current[j - 1] + 1).min(substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[y.len()]
}

fn literal_color_token(m: &Modifier) -> Option<String> {
    if m.args.len() != 1 { return None; }
    match m.args.first().map(|a| &a.value) {
        Some(ArgValue::Expr(Ast::EnumCase(s))) => Some(s.to_string()),
        Some(ArgValue::Expr(Ast::Literal(Value::String(s)))) => Some(s.to_string()),
        _ => None,
    }
}

fn exit_only(p: &Prop) -> bool {
    matches!(&p.value, PropValue::Constant(Value::String(t)) if t.starts_with('|'))
}

fn may_exit(p: &Prop) -> bool {
    match &p.value {
        PropValue::Constant(Value::String(t)) => t.contains('|'),
        _ => true,
    }
}

impl Codegen<'_> {
    pub(super) fn lint_pattern(&mut self, name: &str, expr: &Ast, scope: &Scope, loc: Location) {
        if !self.lints {
            return;
        }
        let imported = self.imported_file(scope);
        if loc.offset >= PRELUDE_BASE && imported.is_none() {
            return;
        }
        let issue = match expr {
            Ast::Ternary(_, a, b) | Ast::Binary(BinaryOp::Coalesce, a, b) => {
                self.lint_pattern(name, a, scope, loc);
                self.lint_pattern(name, b, scope, loc);
                return;
            }
            Ast::Literal(Value::String(s)) => loom_regex::problem(s),
            Ast::Literal(Value::Int(n)) => loom_regex::problem(&n.to_string()),
            Ast::EnumCase(s) => loom_regex::problem(s),
            _ => None,
        };
        if let Some(problem) = issue {
            let message = format!("{name} can't read this pattern and always returns nil: {problem}");
            if self.linted_input.insert((scope.module(), loc.offset, message.clone())) {
                let mut warning = error(message, Some(loc));
                warning.file = imported;
                self.warnings.push(warning);
            }
        }
    }

    pub(super) fn lint_theme(&mut self, key: PropKey, value: &PropValue, e: &Ast, scope: &Scope, loc: Location) {
        if !self.lints || !(THEME_COLOR_KEYS.contains(&key) || key == PropKey::Font && self.theme.is_some()) {
            return;
        }
        let imported = self.imported_file(scope);
        if loc.offset >= PRELUDE_BASE && imported.is_none() {
            return;
        }
        let mut names = Vec::new();
        match value {
            PropValue::Constant(Value::String(s)) => names.push(s.to_string()),
            _ => theme_leaves(e, &mut names),
        }
        for name in names {
            let site = (scope.module(), loc.offset, name.clone());
            if self.linted_theme.contains(&site) {
                continue;
            }
            let message = if key == PropKey::Font { self.font_problem(&name) } else { self.color_problem(&name) };
            let Some(message) = message else { continue };
            self.linted_theme.insert(site);
            let mut warning = error(message, Some(loc));
            warning.file = imported.clone();
            warning.strict = true;
            self.warnings.push(warning);
        }
    }

    pub(super) fn lint_titled_button_ink(&mut self, modifiers: &[Modifier], loc: Location, scope: &Scope) {
        if !self.lints {
            return;
        }
        let imported = self.imported_file(scope);
        if loc.offset >= PRELUDE_BASE && imported.is_none() {
            return;
        }
        let color_modifier = modifiers.iter().rev().find(|m| PropKey::named(&m.name) == Some(PropKey::Foreground));
        let background_modifier = modifiers.iter().rev().find(|m| PropKey::named(&m.name) == Some(PropKey::Background));
        let ink = color_modifier.map_or(Some("accentText".to_owned()), literal_color_token);
        let fill = background_modifier.map_or(Some("accent".to_owned()), literal_color_token);
        let (Some(color), Some(background)) = (ink, fill) else { return };
        if color != background || color.is_empty() || color == "clear" {
            return;
        }
        let at = color_modifier.map_or(loc, |m| m.loc);
        let advice = if background == "accent" {
            " A title-form Button is filled with .accent by default; a plain text button is .background(.clear).color(.accent)."
        } else {
            ""
        };
        let mut warning = error(
            format!(
                "Button(\"title\") draws its title in .{color} on a .{background} fill, so the title is invisible.{advice}"
            ),
            Some(at),
        );
        warning.file = imported;
        self.warnings.push(warning);
    }

    pub(super) fn lint_text_transition(
        &mut self,
        modifiers: &[Modifier],
        kind: NodeKind,
        view: &str,
        titled: bool,
        scope: &Scope,
    ) {
        if !self.lints {
            return;
        }
        if kind == NodeKind::Text {
            return;
        }
        let imported = self.imported_file(scope);
        for m in modifiers.iter().filter(|m| m.name == "contentTransition") {
            if m.loc.offset >= PRELUDE_BASE && imported.is_none() {
                continue;
            }
            let name = match m.args.first().map(|a| &a.value) {
                Some(ArgValue::Expr(Ast::Literal(Value::String(s)))) => s.to_string(),
                Some(ArgValue::Expr(Ast::EnumCase(s))) => s.to_string(),
                _ => continue,
            };
            if !TEXT_TRANSITIONS.contains(&name.as_str()) {
                continue;
            }
            let message = if titled {
                format!(
                    ".contentTransition(\"{name}\") on Button(\"title\") does nothing: the title is a child Text and the modifier stays on the button. Write Button {{ Text(…).contentTransition(\"{name}\") }}.onTap {{ … }}"
                )
            } else {
                format!(
                    ".contentTransition(\"{name}\") animates the string of a Text; on {view} it only fades children that are swapped. Put it on the Text whose string changes"
                )
            };
            let mut warning = error(message, Some(m.loc));
            warning.file = imported.clone();
            self.warnings.push(warning);
        }
    }

    fn loss_warning(&mut self, message: &str, loc: Location, scope: &Scope) {
        let mut warning = error(message, Some(loc));
        if loc.offset >= PRELUDE_BASE {
            warning.file = self.imported_file(scope).or_else(|| {
                let index = ((loc.offset - PRELUDE_BASE) >> 32) as usize;
                self.prelude_source?.section_names().nth(index).map(str::to_owned)
            });
        }
        self.warnings.push(warning);
    }

    pub(super) fn lint_frame_padding(&mut self, modifiers: &[Modifier], scope: &Scope) {
        if !self.lints {
            return;
        }
        let (mut fixed_width, mut fixed_height) = (false, false);
        for m in modifiers {
            if m.name == "frame" {
                for (i, a) in m.args.iter().enumerate() {
                    if a.label.as_deref() == Some("width") || (a.label.is_none() && i == 0) {
                        fixed_width = true;
                    }
                    if a.label.as_deref() == Some("height") {
                        fixed_height = true;
                    }
                }
            } else if m.name == "padding" && (fixed_width || fixed_height) {
                let hits = m.args.iter().any(|a| match a.label.as_deref() {
                    None => true,
                    Some(label) => {
                        (fixed_width && HORIZONTAL_PADDING.contains(&label))
                            || (fixed_height && VERTICAL_PADDING.contains(&label))
                    }
                });
                if !hits || !self.linted_padding.insert((scope.module(), m.loc.offset)) {
                    continue;
                }
                self.loss_warning("padding after a fixed .frame(...) is inside the frame: the view keeps the frame's size and its content shrinks. For space outside the view use .margin(...), or put the padding before the frame", m.loc, scope);
                return;
            }
        }
    }

    pub(super) fn lint_transparent_modifiers(
        &mut self,
        added: &[(String, Vec<Prop>)],
        all: &[Prop],
        component: &str,
        kind: NodeKind,
        scope: &Scope,
        loc: Location,
    ) {
        if !self.lints {
            return;
        }
        let exits = all.iter().any(|p| p.key == PropKey::Transition && may_exit(p));
        let kept = |p: &Prop| {
            if KEPT_ON_TRANSPARENT.contains(&p.key) {
                return true;
            }
            match p.key {
                PropKey::Transition => exit_only(p),
                PropKey::Animation => exits,
                _ => false,
            }
        };
        let names: Vec<&str> = added.iter().filter(|a| !a.1.iter().all(kept)).map(|a| a.0.as_str()).collect();
        if names.is_empty() {
            return;
        }
        if !self.linted_transparent.insert(format!("{}:{}", scope.module(), loc.offset)) {
            return;
        }
        let root = match kind { NodeKind::ForEach => "a for loop", NodeKind::Group => "a Group", _ => "an if" };
        let list = names.iter().map(|n| format!(".{n}")).collect::<Vec<_>>().join(", ");
        let note = if names.contains(&"transition") { " (.transition keeps only its exit side)" } else { "" };
        let verb = if names.len() == 1 { "is" } else { "are" };
        self.loss_warning(
            &format!(
                "{list} on {component} {verb} dropped{note}: its body is {root}, which has no layer or frame, so the renderer ignores them. Give {component} a ZStack root or move the modifiers into its branches"
            ),
            loc,
            scope,
        );
    }
}
