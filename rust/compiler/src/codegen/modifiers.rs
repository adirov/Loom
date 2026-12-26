use crate::view::is_role;
use crate::{Prop, PropKey, PropValue, Value};

use super::lint::edit_distance;
use super::{Codegen, Result, Scope, error, refuse};
use crate::features::{self, Kind};
use crate::syntax::{Arg, ArgValue, Expr as Ast, Location, LoomType, Modifier, Stmt};

const REVEAL_LABELS: [&str; 9] =
    ["leading", "trailing", "trailingInset", "style", "surface", "surfaceRadius", "surfaceInset", "edge", "drag"];
const SWIPE_DRAG_LABELS: [&str; 3] = ["leading", "trailing", "edge"];
const SWIPE_DRAG_FIELDS: [&str; 4] = ["phase", "progress", "velocity", "translation"];
const LOAD_MORE_LABELS: [&str; 6] = ["id", "threshold", "hasMore", "loading", "token", "enabled"];
const CORNER_LABELS: [&str; 7] =
    ["topLeading", "topTrailing", "bottomLeading", "bottomTrailing", "all", "curve", "clamp"];
const COLOR_MODIFIERS: [&str; 13] = [
    "color",
    "foreground",
    "background",
    "fill",
    "tint",
    "pressColor",
    "hoverColor",
    "hoverTint",
    "pressTint",
    "borderColor",
    "border",
    "hoverBorder",
    "pressBorder",
];
const COLOR_LABELS: [&str; 4] = ["opacity", "alpha", "light", "dark"];

const ACTION_MODIFIER_NAMES: [&str; 32] = [
    "onAppear",
    "onDisappear",
    "onTextAction",
    "onFlight",
    "onTap",
    "onChange",
    "onMenu",
    "onLongPress",
    "onDoubleTap",
    "onMagnify",
    "onRotate",
    "onPress",
    "onScroll",
    "onLook",
    "onHover",
    "onDrag",
    "onSwipe",
    "onSwipeDrag",
    "onFocus",
    "onLink",
    "onRemove",
    "onScrub",
    "onPage",
    "onDrop",
    "onDropHover",
    "onZoom",
    "onZoomOut",
    "reveal",
    "onReveal",
    "accessibilityAction",
    "onAccessibilityAction",
    "onAccessibilityPress",
];

fn padding_key(label: &str) -> Option<PropKey> {
    Some(match label {
        "h" | "horizontal" => PropKey::PaddingH,
        "v" | "vertical" => PropKey::PaddingV,
        "top" => PropKey::PaddingTop,
        "bottom" => PropKey::PaddingBottom,
        "leading" | "left" => PropKey::PaddingLeading,
        "trailing" | "right" => PropKey::PaddingTrailing,
        "all" => PropKey::Padding,
        _ => return None,
    })
}

fn margin_key(label: &str) -> Option<PropKey> {
    Some(match label {
        "h" | "horizontal" => PropKey::MarginH,
        "v" | "vertical" => PropKey::MarginV,
        "top" => PropKey::MarginTop,
        "bottom" => PropKey::MarginBottom,
        "leading" | "left" => PropKey::MarginLeading,
        "trailing" | "right" => PropKey::MarginTrailing,
        "all" => PropKey::Margin,
        _ => return None,
    })
}

fn side_label(label: &str) -> Option<&'static str> {
    Some(match label {
        "top" => "top",
        "bottom" => "bottom",
        "leading" | "left" => "leading",
        "trailing" | "right" => "trailing",
        _ => return None,
    })
}

fn effect_key(name: &str) -> Option<PropKey> {
    Some(match name {
        "gradient" => PropKey::Gradient,
        "shadow" => PropKey::ShadowStyle,
        "rotation3D" => PropKey::Rotation3D,
        "mask" => PropKey::Mask,
        "particles" => PropKey::Particles,
        "replicate" => PropKey::Replicate,
        "transform" => PropKey::Transform,
        "anchor" => PropKey::Anchor,
        "stroke" => PropKey::Stroke,
        "scrub" => PropKey::Scrub,
        "roll" => PropKey::Roll,
        "cube" => PropKey::Cube,
        _ => return None,
    })
}

fn action_key(name: &str) -> PropKey {
    use PropKey::*;
    match name {
        "onChange" => OnChange,
        "onAppear" => OnAppear,
        "onDisappear" => OnDisappear,
        "onTextAction" => OnTextAction,
        "onFlight" => OnFlight,
        "onMenu" => OnMenu,
        "onLink" => OnLink,
        "onDrag" => OnDrag,
        "onMove" => OnMove,
        "reveal" | "onReveal" | "onSwipeDrag" => OnReveal,
        "onLongPress" => OnLongPress,
        "onSwipe" => OnSwipe,
        "onHover" => OnHover,
        "onRemove" => OnRemove,
        "onFocus" => OnFocus,
        "onScrub" => OnScrub,
        "onPage" => OnPage,
        "onDrop" => OnDrop,
        "onDropHover" => OnDropHover,
        "onDoubleTap" => OnDoubleTap,
        "onMagnify" => OnMagnify,
        "onRotate" => OnRotate,
        "onPress" => OnPress,
        "onScroll" => OnScroll,
        "onLook" => OnLook,
        "onZoom" => OnZoom,
        "onZoomOut" => OnZoomOut,
        "accessibilityAction" | "onAccessibilityAction" => OnAccessibilityAction,
        "onAccessibilityPress" => OnAccessibilityPress,
        _ => OnTap,
    }
}

fn modifier_action_key(name: &str) -> Option<PropKey> {
    ACTION_MODIFIER_NAMES.contains(&name).then(|| action_key(name))
}

pub(super) fn argument_action_key(label: Option<&str>) -> Option<PropKey> {
    match label {
        None | Some("action") => Some(PropKey::OnTap),
        Some(label) => modifier_action_key(label),
    }
}

fn action_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "onScrollGeometryChange" | "onScrollPhaseChange" => {
            "bind the offset with ScrollView(offset: $y) or the extents with .geometry($g); .onChange { … } on the ScrollView runs as it scrolls"
        }
        "task" => "a document has no appear event; the host sets state or calls an `on` handler",
        "onSubmit" | "onCommit" => "a TextField runs its .onTap { … } on Return",
        "onTapGesture" | "onClick" => "use .onTap { … }",
        "contextMenu" => "use .onMenu { … }; the block runs on a right click or a long press",
        "onKeyPress" => {
            "keys reach a document through `on key(name, modifiers)`: arrows, escape, pageUp, pageDown, home, end, return, delete, space"
        }
        "onReceive" => "libraries publish values into state slots; an `on` handler runs when the host calls it",
        "onDelete" => "use .reveal(trailing: […]) { … } on the row, or .onRemove { … }",
        "gesture" => "use .onDrag { … }, .onLongPress { … } or .onSwipe { … }",
        _ => return None,
    })
}

fn unknown_action(what: &str, name: &str) -> String {
    if let Some(hint) = action_hint(name) {
        return format!("unknown {what}: {hint}");
    }
    let lowered = name.to_lowercase();
    let limit = (name.chars().count() / 3).max(2);
    let mut scored: Vec<(&str, usize)> = ACTION_MODIFIER_NAMES
        .iter()
        .map(|c| (*c, edit_distance(&lowered, &c.to_lowercase())))
        .filter(|c| c.1 <= limit)
        .collect();
    scored.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(b.0)));
    let near: Vec<String> = scored.iter().take(3).map(|c| format!(".{}", c.0)).collect();
    let suggestion = if near.is_empty() { String::new() } else { format!(" (did you mean {}?)", near.join(", ")) };
    format!(
        "unknown {what}{suggestion}; a block goes on .onTap, .onChange, .onMenu, .onLongPress, .onDoubleTap, .onMagnify, .onRotate, .onPress, .onScroll, .onLook, .onHover, .onDrag, .onSwipe, .onFocus, .onLink, .onRemove, .onDrop, .onDropHover, .onScrub, .onPage, .onZoom, .onZoomOut, .reveal or .accessibilityAction"
    )
}

pub(super) fn unknown_action_argument(label: &str) -> String {
    unknown_action(&format!("action argument {label}"), label)
}

fn unknown_action_modifier(name: &str) -> String {
    unknown_action(&format!("action modifier .{name}"), name)
}

pub(super) fn color_modifier(m: &Modifier) -> Result<Option<Modifier>> {
    if !COLOR_MODIFIERS.contains(&m.name.as_str())
        || !m.args.iter().any(|a| COLOR_LABELS.contains(&a.label.as_deref().unwrap_or("")))
    {
        return Ok(None);
    }
    let (mut color, mut light, mut dark, mut opacity) = (None, None, None, None);
    let mut rest = Vec::new();
    for (i, a) in m.args.iter().enumerate() {
        let ArgValue::Expr(e) = &a.value else {
            rest.push(a.clone());
            continue;
        };
        match a.label.as_deref() {
            Some("light") => light = Some(e.clone()),
            Some("dark") => dark = Some(e.clone()),
            Some("opacity" | "alpha") => opacity = Some(e.clone()),
            Some("color") => color = Some(e.clone()),
            None if i == 0 => color = Some(e.clone()),
            _ => rest.push(a.clone()),
        }
    }
    let both = color.is_some() && light.is_some();
    let mut args: Vec<Ast> = [color, light, dark].into_iter().flatten().collect();
    if args.is_empty() || args.len() > 2 || both {
        return Err(error(format!(".{}(…) takes a colour, or light: and dark:, then opacity:", m.name), Some(m.loc)));
    }
    args.extend(opacity);
    let label = (m.name == "border").then(|| "color".to_owned());
    let mut out = m.clone();
    out.args = std::iter::once(Arg { label, value: ArgValue::Expr(Ast::Call("color".into(), args, m.loc)) })
        .chain(rest)
        .collect();
    Ok(Some(out))
}

pub(super) fn titled_button_style(modifiers: &[Modifier], loc: Location) -> Vec<Modifier> {
    let m = |name: &str, args: Vec<(Option<&str>, Ast)>| Modifier {
        name: name.into(),
        args: args
            .into_iter()
            .map(|(label, e)| Arg { label: label.map(str::to_owned), value: ArgValue::Expr(e) })
            .collect(),
        loc,
        views: None,
    };
    let int = |v: i64| Ast::Literal(Value::Int(v));
    let mut out = vec![
        m("font", vec![(Some("size"), int(13)), (Some("weight"), Ast::Literal(Value::string("medium")))]),
        m("color", vec![(None, Ast::EnumCase("accentText".into()))]),
        m("padding", vec![(Some("h"), int(12)), (Some("v"), int(6))]),
        m("background", vec![(None, Ast::EnumCase("accent".into()))]),
        m("cornerRadius", vec![(None, int(8))]),
        m("pressScale", vec![(None, Ast::Literal(Value::Double(0.97)))]),
        m("cursor", vec![(None, Ast::Literal(Value::string("pointingHand")))]),
    ];
    if let Some(disabled) = modifiers.iter().rev().find(|m| m.name == "disabled") {
        let on = match disabled.args.first().map(|a| &a.value) {
            Some(ArgValue::Expr(e)) => e.clone(),
            _ => Ast::Literal(Value::Bool(true)),
        };
        let ternary = Ast::Ternary(Box::new(on), Box::new(Ast::Literal(Value::Double(0.5))), Box::new(int(1)));
        out.push(m("opacity", vec![(None, ternary)]));
    }
    out
}

fn labelled_fields(m: &Modifier, allowed: &[&str], message: &str) -> Result<Vec<(String, Ast)>> {
    let mut fields = Vec::new();
    for a in &m.args {
        match (&a.value, a.label.as_deref()) {
            (ArgValue::Expr(e), Some(label)) if allowed.contains(&label) => fields.push((label.to_owned(), e.clone())),
            _ => return Err(error(message, Some(m.loc))),
        }
    }
    Ok(fields)
}

impl Codegen<'_> {
    fn app_modifier(&mut self, m: &Modifier, props: &mut Vec<Prop>, scope: &Scope) -> Result<bool> {
        if features::find(Kind::Modifier, &m.name).is_some() || PropKey::named(&m.name).is_some() {
            return Ok(false);
        }
        let module = scope.module();
        let imports = self.modules.as_ref().and_then(|ms| ms.imports.get(&module)).unwrap_or(&self.file.imports);
        let Some(declared) = self.libraries.modifier(&m.name, |library| imports.contains(library)).cloned() else {
            return Ok(false);
        };
        if !declared.arity().contains(&m.args.len()) {
            return Err(error(format!(".{} takes {}", m.name, declared.signature()), Some(m.loc)));
        }
        let mut list = vec![Ast::Literal(Value::string(&m.name))];
        for (a, parameter) in m.args.iter().zip(&declared.parameters) {
            if a.label.as_ref().is_some_and(|l| l != parameter) {
                return Err(error(format!(".{} takes {}", m.name, declared.signature()), Some(m.loc)));
            }
            let ArgValue::Expr(e) = &a.value else {
                return Err(error(format!(".{} takes values, not actions", m.name), Some(m.loc)));
            };
            list.push(e.clone());
        }
        let value = self.prop_value(&Ast::List(list), scope)?;
        props.push(Prop::new(PropKey::AppModifier, value));
        Ok(true)
    }

    pub(super) fn modifier(&mut self, m: &Modifier, props: &mut Vec<Prop>, scope: &Scope) -> Result<()> {
        self.spend(1, Some(m.loc))?;
        if self.app_modifier(m, props, scope)? {
            return Ok(());
        }
        refuse(Kind::Modifier, &m.name, Some(m.loc))?;
        match m.name.as_str() {
            "onMove" => return Err(error(".onMove applies to a for loop", Some(m.loc))),
            "geometry" => {
                let usage = ".geometry takes one state binding: .geometry($size)";
                let e = match m.args.as_slice() {
                    [Arg { label: None, value: ArgValue::Expr(e) }] => e,
                    _ => return Err(error(usage, Some(m.loc))),
                };
                let target = self.slot_target(e, usage, m.loc, scope)?;
                props.push(Prop::new(PropKey::GeometryBinding, target));
                return Ok(());
            }
            "game" => {
                return Err(error("unknown modifier .game; use Tilemap(\"name\") or Sprite(\"sheet\")", Some(m.loc)));
            }
            _ => {}
        }
        let rewritten = color_modifier(m)?;
        let m = rewritten.as_ref().unwrap_or(m);
        match m.name.as_str() {
            "bold" => {
                props.push(Prop::new(PropKey::FontWeight, PropValue::Constant(Value::string("bold"))));
                return Ok(());
            }
            "onSwipeDrag" => {
                let mut args =
                    vec![Arg { label: Some("drag".into()), value: ArgValue::Expr(Ast::Literal(Value::Bool(true))) }];
                for a in &m.args {
                    match &a.value {
                        ArgValue::Action(stmts) => {
                            let mut body: Vec<Stmt> = SWIPE_DRAG_FIELDS
                                .iter()
                                .map(|f| Stmt::Local {
                                    name: (*f).into(),
                                    value: Ast::Field(
                                        Box::new(Ast::Ident("action".into(), m.loc)),
                                        (*f).into(),
                                        Some(m.loc),
                                    ),
                                    mutable: false,
                                    loc: m.loc,
                                    declared: None,
                                })
                                .collect();
                            body.extend(stmts.iter().cloned());
                            args.push(Arg { label: None, value: ArgValue::Action(body) });
                        }
                        ArgValue::Expr(_) => {
                            if !a.label.as_deref().is_some_and(|l| SWIPE_DRAG_LABELS.contains(&l)) {
                                return Err(error(
                                    "onSwipeDrag takes leading:, trailing:, edge: and an action block",
                                    Some(m.loc),
                                ));
                            }
                            args.push(a.clone());
                        }
                    }
                }
                let reveal = Modifier { name: "reveal".into(), args, loc: m.loc, views: None };
                return self.modifier(&reveal, props, scope);
            }
            "reveal" => {
                let mut fields = Vec::new();
                let mut exclusive = false;
                let mut blocks = Vec::new();
                for a in &m.args {
                    match &a.value {
                        ArgValue::Action(stmts) => blocks.push(stmts),
                        ArgValue::Expr(e) => {
                            if a.label.as_deref() == Some("exclusive") {
                                let Some(Value::Bool(b)) = self.constant(e, scope)? else {
                                    return Err(error("exclusive: must be a constant Bool", Some(m.loc)));
                                };
                                exclusive = b;
                                continue;
                            }
                            let Some(label) = a.label.as_deref().filter(|l| REVEAL_LABELS.contains(l)) else {
                                return Err(error(
                                    "reveal takes leading:, trailing:, trailingInset:, style:, surface:, surfaceRadius:, surfaceInset:, edge:, drag: and an action block",
                                    Some(m.loc),
                                ));
                            };
                            fields.push((label.to_owned(), e.clone()));
                        }
                    }
                }
                for stmts in blocks {
                    let action_scope = self.action_scope(PropKey::OnReveal, scope);
                    let action = self.action(stmts, &action_scope, exclusive)?;
                    props.push(Prop::new(PropKey::OnReveal, PropValue::Action(action)));
                }
                if !fields.is_empty() {
                    props.push(Prop::new(PropKey::Reveal, self.prop_value(&Ast::Record(fields), scope)?));
                }
                return Ok(());
            }
            "backdrop" => {
                let usage = ".backdrop takes material:, the name of one of the app's colors";
                let mut fields = Vec::new();
                for a in &m.args {
                    let (Some(label), ArgValue::Expr(e)) = (a.label.as_deref(), &a.value) else {
                        return Err(error(usage, Some(m.loc)));
                    };
                    if label != "material" {
                        refuse(Kind::Modifier, &format!("backdrop.{label}"), Some(m.loc))?;
                        return Err(error(usage, Some(m.loc)));
                    }
                    fields.push((label.to_owned(), e.clone()));
                }
                if fields.is_empty() {
                    return Err(error(usage, Some(m.loc)));
                }
                props.push(Prop::new(PropKey::Backdrop, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "loadMore" => {
                let fields = labelled_fields(
                    m,
                    &LOAD_MORE_LABELS,
                    "loadMore takes id:, threshold:, hasMore:, loading:, token: and enabled:; handle it in on loadMore(id)",
                )?;
                props.push(Prop::new(PropKey::LoadMore, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            _ => {}
        }
        let labelled = m.args.iter().any(|a| a.label.is_some());
        if let Some(key) = effect_key(&m.name).filter(|_| labelled) {
            let mut fields = Vec::new();
            for a in &m.args {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!("{} takes values, not actions", m.name), Some(m.loc)));
                };
                fields.push((a.label.clone().unwrap_or_else(|| "value".into()), e.clone()));
            }
            props.push(Prop::new(key, self.prop_value(&Ast::Record(fields), scope)?));
            return Ok(());
        }
        if matches!(m.name.as_str(), "cornerRadius" | "radius" | "corner") && labelled {
            let mut fields = Vec::new();
            for a in &m.args {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!("{} takes values, not actions", m.name), Some(m.loc)));
                };
                let label = a.label.clone().unwrap_or_else(|| "all".into());
                if !CORNER_LABELS.contains(&label.as_str()) {
                    return Err(error(
                        format!(
                            "unknown corner {label} (topLeading, topTrailing, bottomLeading, bottomTrailing, curve, clamp)"
                        ),
                        Some(m.loc),
                    ));
                }
                fields.push((label, e.clone()));
            }
            props.push(Prop::new(PropKey::Corners, self.prop_value(&Ast::Record(fields), scope)?));
            return Ok(());
        }
        if m.name == "contentInsets" || m.name == "scrollerInsets" {
            let mut fields = Vec::new();
            for a in &m.args {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!("{} takes values, not actions", m.name), Some(m.loc)));
                };
                let Some(label) = a.label.as_deref().filter(|l| *l == "top" || *l == "bottom") else {
                    return Err(error(format!(".{} takes top: and bottom:", m.name), Some(m.loc)));
                };
                fields.push((label.to_owned(), e.clone()));
            }
            if fields.is_empty() {
                return Err(error(format!(".{} needs top: or bottom:", m.name), Some(m.loc)));
            }
            let key = if m.name == "contentInsets" { PropKey::ContentInsets } else { PropKey::ScrollerInsets };
            props.push(Prop::new(key, self.prop_value(&Ast::Record(fields), scope)?));
            return Ok(());
        }
        let mut m = m.clone();
        if m.name == "border" && m.args.iter().any(|a| a.label.as_deref().and_then(side_label).is_some()) {
            let mut fields = Vec::new();
            let mut rest = Vec::new();
            for a in &m.args {
                if let Some(side) = a.label.as_deref().and_then(side_label) {
                    let ArgValue::Expr(e) = &a.value else {
                        return Err(error("border takes values, not actions", Some(m.loc)));
                    };
                    fields.push((side.to_owned(), e.clone()));
                } else {
                    rest.push(a.clone());
                }
            }
            props.push(Prop::new(PropKey::BorderSides, self.prop_value(&Ast::Record(fields), scope)?));
            if !rest.iter().any(|a| a.label.is_none() || a.label.as_deref() == Some("color")) {
                props.push(Prop::new(PropKey::BorderColor, PropValue::Constant(Value::string("separator"))));
            }
            m.args = rest;
            if m.args.is_empty() {
                return Ok(());
            }
        }
        if matches!(m.name.as_str(), "animation" | "keyframes" | "colorAnimation")
            && m.args.iter().any(|a| a.label.is_some())
        {
            let mut fields = Vec::new();
            for a in &m.args {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!("{} takes values, not actions", m.name), Some(m.loc)));
                };
                fields.push((a.label.clone().unwrap_or_else(|| "value".into()), e.clone()));
            }
            let key = match m.name.as_str() {
                "animation" => PropKey::Animation,
                "keyframes" => PropKey::Keyframes,
                _ => PropKey::ColorAnimation,
            };
            props.push(Prop::new(key, self.prop_value(&Ast::Record(fields), scope)?));
            return Ok(());
        }
        let mut exclusive = false;
        if m.args.iter().any(|a| matches!(a.value, ArgValue::Action(_)))
            && let Some(idx) = m.args.iter().position(|a| a.label.as_deref() == Some("exclusive"))
        {
            let value = match &m.args[idx].value {
                ArgValue::Expr(e) => self.constant(e, scope)?,
                ArgValue::Action(_) => None,
            };
            let Some(Value::Bool(b)) = value else {
                return Err(error("exclusive: must be a constant Bool", Some(m.loc)));
            };
            exclusive = b;
            m.args.remove(idx);
        }
        for (i, a) in m.args.iter().enumerate() {
            let e = match &a.value {
                ArgValue::Action(stmts) => {
                    let Some(key) = modifier_action_key(&m.name) else {
                        return Err(error(unknown_action_modifier(&m.name), Some(m.loc)));
                    };
                    self.action_prop(key, stmts, scope, exclusive, props)?;
                    continue;
                }
                ArgValue::Expr(e) => e,
            };
            let key = match a.label.as_deref() {
                Some(label) => match m.name.as_str() {
                    "padding" => padding_key(label),
                    "margin" => margin_key(label),
                    "lineHeight" => match label {
                        "points" => Some(PropKey::LineHeightPoints),
                        "multiple" => Some(PropKey::LineHeight),
                        _ => None,
                    },
                    "offset" => match label {
                        "x" => Some(PropKey::OffsetX),
                        "y" => Some(PropKey::OffsetY),
                        _ => None,
                    },
                    "scale" => match label {
                        "x" => Some(PropKey::ScaleX),
                        "y" => Some(PropKey::ScaleY),
                        _ => None,
                    },
                    "font" => match label {
                        "size" => Some(PropKey::FontSize),
                        "weight" => Some(PropKey::FontWeight),
                        _ => PropKey::named(label),
                    },
                    "border" => match label {
                        "width" => Some(PropKey::BorderWidth),
                        "color" => Some(PropKey::BorderColor),
                        "dash" => Some(PropKey::Dash),
                        "background" => Some(PropKey::BorderBackground),
                        _ => None,
                    },
                    "accessibility" => match label {
                        "label" => Some(PropKey::AccessibilityLabel),
                        "role" => Some(PropKey::AccessibilityRole),
                        "value" => Some(PropKey::AccessibilityValue),
                        "help" => Some(PropKey::AccessibilityHelp),
                        "selected" => Some(PropKey::AccessibilitySelected),
                        "unclippedFrame" => Some(PropKey::AccessibilityUnclippedFrame),
                        _ => None,
                    },
                    _ => PropKey::named(label),
                },
                None if i == 0 => match m.name.as_str() {
                    "border" => Some(PropKey::BorderColor),
                    "frame" => Some(PropKey::Width),
                    "accessibility" => Some(PropKey::AccessibilityLabel),
                    "weight" => Some(PropKey::FontWeight),
                    "onAccessibilityAction" => Some(PropKey::AccessibilityAction),
                    name => PropKey::named(name),
                },
                None if m.name == "border" => Some(PropKey::BorderWidth),
                None => None,
            };
            let Some(k) = key else {
                return Err(error(
                    format!("unknown modifier argument .{}({}:)", m.name, a.label.as_deref().unwrap_or("_")),
                    Some(m.loc),
                ));
            };
            if k == PropKey::Binding {
                let value = self.binding_slot(e, m.loc, Some(scope), None)?;
                props.push(Prop::new(PropKey::Binding, value));
            } else {
                let value = self.prop_value(e, scope)?;
                if k == PropKey::AccessibilityRole
                    && let PropValue::Constant(Value::String(role)) = &value
                    && !is_role(role)
                {
                    return Err(error(
                        format!(
                            "unknown role \"{role}\"; use button, checkBox, radioButton, switch, heading, staticText, link, image, slider, progressIndicator, group, groupWithChildren, buttonWithChildren, tabGroup or none"
                        ),
                        Some(m.loc),
                    ));
                }
                if k == PropKey::BorderBackground
                    && let PropValue::Constant(v) = &value
                    && !matches!(v.as_str(), Some("inner" | "outer"))
                {
                    return Err(error("a border's background is .inner or .outer", Some(m.loc)));
                }
                if (k == PropKey::Prefix || k == PropKey::Suffix)
                    && matches!(&value, PropValue::Constant(Value::String(s)) if s.is_empty())
                {
                    continue;
                }
                self.lint_theme(k, &value, e, scope, m.loc);
                props.push(Prop::new(k, value));
            }
        }
        if m.args.is_empty() {
            let constant = |v: Value| PropValue::Constant(v);
            match m.name.as_str() {
                "border" => {
                    props.push(Prop::new(PropKey::BorderWidth, constant(Value::Int(1))));
                    props.push(Prop::new(PropKey::BorderColor, constant(Value::string("separator"))));
                }
                "grow" | "fill" | "flexible" => props.push(Prop::new(PropKey::Grow, constant(Value::Int(1)))),
                "fillWidth" => props.push(Prop::new(PropKey::MaxWidth, constant(Value::string("infinity")))),
                "fillHeight" => props.push(Prop::new(PropKey::MaxHeight, constant(Value::string("infinity")))),
                "shadow" => props.push(Prop::new(PropKey::Shadow, constant(Value::Int(6)))),
                "animation" => props.push(Prop::new(PropKey::Animation, constant(Value::Double(0.25)))),
                "colorAnimation" => props.push(Prop::new(PropKey::ColorAnimation, constant(Value::Double(0.25)))),
                name => {
                    let Some(k) = PropKey::named(name) else {
                        return Err(error(format!("unknown modifier .{name}"), Some(m.loc)));
                    };
                    props.push(Prop::new(k, constant(Value::Bool(true))));
                }
            }
        }
        Ok(())
    }

    pub(super) fn action_scope(&self, key: PropKey, scope: &Scope) -> Scope {
        use PropKey::*;
        let names: &[&str] = match key {
            OnChange => &["newValue"],
            OnLink => &["url"],
            OnDrag => &["dx", "dy", "ended", "x", "y"],
            OnReveal | OnAccessibilityAction => &["action"],
            OnSwipe => &["direction"],
            OnHover => &["hovering"],
            OnRemove => &["id"],
            OnFocus => &["focused", "responder", "animated"],
            OnDrop => &["kinds", "files", "text", "pasteboard"],
            OnDropHover => &["hovering", "kinds", "files", "text"],
            OnDoubleTap => &["x", "y"],
            OnPress => &["pressed", "x", "y"],
            OnMagnify => &["magnification", "ended", "x", "y", "cancelled"],
            OnRotate => &["degrees", "ended", "x", "y", "cancelled"],
            OnScroll => &["dx", "dy", "phase", "momentum", "x", "y", "t", "precise", "modifiers"],
            OnLook => &["dx", "dy", "locked"],
            OnMove => &["from", "to"],
            OnScrub => &["phase", "value"],
            OnPage => &["position", "animated"],
            OnZoom => &["x", "index"],
            _ => return scope.clone(),
        };
        let inner = scope.child();
        for (i, name) in names.iter().enumerate() {
            inner.set_local(name, scope.local_count() + i as i32);
        }
        if self.notes.is_some() {
            for name in names {
                inner.set_type(name, event_value(key, name));
            }
        }
        inner.set_local_count(scope.local_count() + names.len() as i32);
        inner
    }
}

pub(super) fn modifiers_type() -> LoomType {
    LoomType::List(Box::new(LoomType::Named("string".into())))
}

fn event_value(key: PropKey, name: &str) -> Option<LoomType> {
    if name == "modifiers" {
        return Some(modifiers_type());
    }
    let ty = match name {
        "ended" | "hovering" | "focused" | "animated" | "pressed" | "cancelled" | "locked" | "momentum" | "precise" => {
            "bool"
        }
        "dx" | "dy" | "x" | "y" | "t" | "magnification" | "degrees" | "position" => "double",
        "value" if key == PropKey::OnScrub => "double",
        "url" | "action" | "direction" | "text" | "phase" => "string",
        "from" | "to" | "index" => "int",
        _ => return None,
    };
    Some(LoomType::Named(ty.into()))
}
