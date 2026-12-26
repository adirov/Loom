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
    PropKey::HoverBorder,
    PropKey::PressBorder,
    PropKey::HoverTint,
    PropKey::PressTint,
    PropKey::OffTint,
    PropKey::DisabledTint,
];

const KEPT_ON_TRANSPARENT: [PropKey; 10] = [
    PropKey::Foreground,
    PropKey::Font,
    PropKey::FontSize,
    PropKey::FontWeight,
    PropKey::FontDesign,
    PropKey::Monospaced,
    PropKey::Italic,
    PropKey::Hidden,
    PropKey::AboveNatives,
    PropKey::BelowNatives,
];

const TEXT_TRANSITIONS: [&str; 4] = ["textMorph", "push", "pushUp", "pushDown"];
const HORIZONTAL_PADDING: [&str; 7] = ["leading", "trailing", "left", "right", "h", "horizontal", "all"];
const VERTICAL_PADDING: [&str; 5] = ["top", "bottom", "v", "vertical", "all"];

fn theme_leaves(e: &Ast, out: &mut Vec<String>) {
    match e {
        Ast::EnumCase(name) => out.push(name.clone()),
        Ast::Literal(Value::String(s)) => out.push(s.to_string()),
        Ast::Ternary(_, a, b) | Ast::Binary(BinaryOp::Coalesce, a, b) => {
            theme_leaves(a, out);
            theme_leaves(b, out);
        }
        Ast::Call(name, args, _) if name == "color" => args.iter().for_each(|a| theme_leaves(a, out)),
        _ => {}
    }
}

fn color_problem(text: &str) -> Option<String> {
    if text.is_empty() || text == "clear" || text == "none" || ColorRef::parse(text).is_some() {
        return None;
    }
    Some(format!("malformed colour \"{text}\": write a theme token such as .accent, or #rgb, #rrggbb or #rrggbbaa"))
}

pub(super) fn edit_distance(a: &str, b: &str) -> usize {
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
    match m.args.first().map(|a| &a.value) {
        Some(ArgValue::Expr(Ast::EnumCase(s))) => Some(s.clone()),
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
    pub(super) fn lint_theme(&mut self, key: PropKey, value: &PropValue, e: &Ast, scope: &Scope, loc: Location) {
        if !self.lints || !THEME_COLOR_KEYS.contains(&key) {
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
            let Some(message) = color_problem(&name) else { continue };
            self.linted_theme.insert(site);
            let mut warning = error(message, Some(loc));
            warning.file = imported.clone();
            warning.strict = true;
            self.warnings.push(warning);
        }
    }

    pub(super) fn lint_titled_button_ink(&mut self, modifiers: &[Modifier], loc: Location, scope: &Scope) {
        let imported = self.imported_file(scope);
        if loc.offset >= PRELUDE_BASE && imported.is_none() {
            return;
        }
        let color_modifier = modifiers.iter().rev().find(|m| m.name == "color");
        let background_modifier = modifiers.iter().rev().find(|m| m.name == "background");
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
                Some(ArgValue::Expr(Ast::EnumCase(s))) => s.clone(),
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

    pub(super) fn lint_frame_padding(&mut self, modifiers: &[Modifier]) {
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
            } else if m.name == "padding" && (fixed_width || fixed_height) && m.loc.offset < PRELUDE_BASE {
                let hits = m.args.iter().any(|a| match a.label.as_deref() {
                    None => true,
                    Some(label) => {
                        (fixed_width && HORIZONTAL_PADDING.contains(&label))
                            || (fixed_height && VERTICAL_PADDING.contains(&label))
                    }
                });
                if !hits || !self.linted_padding.insert(m.loc.offset) {
                    continue;
                }
                self.warnings.push(error("padding after a fixed .frame(...) is inside the frame: the view keeps the frame's size and its content shrinks. For space outside the view use .margin(...), or put the padding before the frame", Some(m.loc)));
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
        let file = if loc.offset < PRELUDE_BASE {
            None
        } else {
            match self.imported_file(scope) {
                Some(path) => Some(path),
                None => return,
            }
        };
        if !self.linted_transparent.insert(format!("{}:{}", scope.module(), loc.offset)) {
            return;
        }
        let root = if kind == NodeKind::ForEach { "a for loop" } else { "an if" };
        let list = names.iter().map(|n| format!(".{n}")).collect::<Vec<_>>().join(", ");
        let note = if names.contains(&"transition") { " (.transition keeps only its exit side)" } else { "" };
        let verb = if names.len() == 1 { "is" } else { "are" };
        let mut warning = error(
            format!(
                "{list} on {component} {verb} dropped{note}: its body is {root}, which has no layer or frame, so the renderer ignores them. Give {component} a ZStack root or move the modifiers into its branches"
            ),
            Some(loc),
        );
        warning.file = file;
        self.warnings.push(warning);
    }
}
