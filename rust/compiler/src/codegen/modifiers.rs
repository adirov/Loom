mod physics;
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
const COLOR_MODIFIERS: [&str; 14] = [
    "caretColor",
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
        "animation" => PropKey::Animation,
        "keyframes" => PropKey::Keyframes,
        "colorAnimation" => PropKey::ColorAnimation,
        "gradient" => PropKey::Gradient,
        "pointerTransform" => PropKey::PointerTransform,
        "alongPath" => PropKey::AlongPath,
        "alphaMorphology" => PropKey::AlphaMorphology,
        "shadow" => PropKey::ShadowStyle,
        "rotation3D" => PropKey::Rotation3D,
        "mask" => PropKey::Mask,
        "backdrop" => PropKey::Backdrop,
        "aboveNatives" => PropKey::AboveNatives,
        "crossfade" => PropKey::Crossfade,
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

fn names_value(name: &str, label: &str) -> bool {
    if label == "color" && COLOR_MODIFIERS.contains(&name) {
        return true;
    }
    match label {
        "_0" => matches!(name, "materialColors"),
        "active" => matches!(name, "strikethrough" | "underline"),
        "alignment" => matches!(name, "fillWidth" | "fillHeight" | "align" | "alignSelf" | "textAlign"),
        "all" => matches!(name, "padding" | "margin"),
        "angle" => matches!(name, "rotation3D"),
        "binding" => matches!(name, "geometry"),
        "clip" => matches!(name, "play" | "mix"),
        "color" => matches!(name, "border"),
        "colors" => matches!(name, "gradient"),
        "condition" => matches!(
            name,
            "alignsOverflow"
                | "hidden"
                | "disabled"
                | "sticky"
                | "section"
                | "aboveNatives"
                | "belowNatives"
                | "bendsBottom"
                | "yieldsToControls"
                | "takesFocus"
                | "busy"
                | "focusable"
                | "hitThrough"
                | "blocksPaging"
                | "swallowsScroll"
                | "controlled"
        ),
        "count" => matches!(name, "counter"),
        "degrees" => matches!(name, "rotation"),
        "degreesPerSecond" => matches!(name, "spin"),
        "delay" => matches!(name, "onLongPress"),
        "design" => matches!(name, "fontDesign"),
        "direction" => matches!(name, "layoutDirection"),
        "duration" => matches!(name, "animation" | "colorAnimation" | "keyframes"),
        "factor" => matches!(name, "scale"),
        "feet" => matches!(name, "footIK"),
        "from" => matches!(name, "glyphRange"),
        "hertz" => matches!(name, "letters"),
        "hide" => matches!(name, "meshes"),
        "hold" => matches!(name, "onMove"),
        "id" => matches!(name, "matchedGeometry" | "flightSource" | "flightTarget" | "rowPin" | "loadMore"),
        "identifier" => matches!(name, "id"),
        "ids" => matches!(name, "snapshotSource"),
        "increment" => matches!(name, "accessibilityAdjustable"),
        "joint" => matches!(name, "attach"),
        "joints" => matches!(name, "springBones"),
        "kind" => matches!(name, "transition" | "contentTransition" | "material"),
        "label" => matches!(name, "accessibility"),
        "leading" => matches!(name, "onSwipeDrag" | "reveal"),
        "linear" => matches!(name, "grayscale"),
        "lines" => matches!(name, "lineLimit"),
        "markers" => matches!(name, "events"),
        "material" => matches!(name, "backdrop"),
        "mode" => matches!(
            name,
            "justify" | "renderingMode" | "monospaced" | "lineBreak" | "truncation" | "markdown" | "selectable"
        ),
        "multiple" => matches!(name, "lineHeight"),
        "multiplier" => matches!(name, "speed"),
        "music" => matches!(name, "audio"),
        "name" => matches!(
            name,
            "shader" | "secretField" | "secretText" | "cursor" | "accessibilityAction" | "sound" | "tag" | "part"
        ),
        "offset" => matches!(name, "scrollPath"),
        "on" => matches!(name, "flipsForRightToLeft" | "holdsFirst" | "windowPointerPress" | "ascii" | "hoverable"),
        "points" => matches!(name, "kerning" | "firstLineIndent" | "dragThreshold"),
        "radius" => matches!(name, "cornerRadius" | "shadow" | "blur" | "glass" | "morphRadius"),
        "ratio" => matches!(name, "aspect"),
        "scale" => matches!(name, "pressScale"),
        "seconds" => matches!(name, "crossfade" | "longPressDelay" | "time"),
        "shape" => matches!(name, "mask" | "hitShape"),
        "size" => matches!(name, "symbol"),
        "spacing" => matches!(name, "glassGroup"),
        "stopped" => matches!(name, "stop"),
        "style" => matches!(name, "font" | "strikeStyle"),
        "tags" => matches!(name, "fontFeatures"),
        "target" => matches!(name, "lookAt"),
        "text" => matches!(name, "tooltip"),
        "to" => matches!(name, "joint" | "joint3d"),
        "token" => matches!(
            name,
            "color"
                | "foreground"
                | "background"
                | "fill"
                | "tint"
                | "caretColor"
                | "hoverColor"
                | "ripple"
                | "pressColor"
        ),
        "top" => matches!(name, "contentInsets" | "scrollerInsets"),
        "type" => matches!(name, "body" | "body3d"),
        "value" => matches!(name, "priority" | "opacity" | "zIndex"),
        "velocity" => matches!(name, "move"),
        "visible" => matches!(name, "scrollIndicators"),
        "walk" => matches!(name, "locomotion"),
        "weight" => matches!(name, "grow"),
        "whd" => matches!(name, "size"),
        "width" => matches!(name, "frame"),
        "wind" => matches!(name, "sway"),
        "x" => matches!(name, "offset"),
        "xyz" => matches!(name, "position"),
        _ => false,
    }
}

fn similar_modifiers(name: &str) -> String {
    let lower = name.to_lowercase();
    let count = crate::text::count(&lower);
    let threshold = 1.max(count / 4);
    let mut candidates: Vec<_> = PropKey::ALL
        .iter()
        .map(|k| k.name())
        .filter(|name| PropKey::named(name).is_some())
        .filter(|s| {
            !matches!(
                *s,
                "binding"
                    | "condition"
                    | "items"
                    | "key"
                    | "physics"
                    | "scene3d"
                    | "node3d"
                    | "panel3d"
                    | "maskContent"
            )
        })
        .chain(["frame", "fillWidth", "fillHeight", "fill", "lineBreak", "size", "color"])
        .filter(|s| {
            let other = s.to_lowercase();
            other.starts_with(&lower)
                || (other.len() > 3 && lower.ends_with(&other))
                || (count.abs_diff(other.len()) <= threshold && edit_distance(&lower, &other) <= threshold)
        })
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    candidates.truncate(3);
    if candidates.is_empty() { String::new() } else { format!(" (did you mean .{}?)", candidates.join(", .")) }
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
        let docs = match name {
            "onScrollGeometryChange" | "onScrollPhaseChange" | "task" | "contextMenu" | "onKeyPress" => format!("`loomc docs {name}`"),
            _ => "`loomc docs start`, What a document cannot see".into(),
        };
        return format!("unknown {what}: {hint} ({docs})");
    }
    let lowered = name.to_lowercase();
    let limit = (crate::text::count(name) / 3).max(2);
    let mut scored: Vec<(&str, usize)> = ACTION_MODIFIER_NAMES
        .iter()
        .map(|c| (*c, edit_distance(&lowered, &c.to_lowercase())))
        .filter(|c| c.1 <= limit)
        .collect();
    scored.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(b.0)));
    let near: Vec<String> = scored.iter().take(3).map(|c| format!(".{}", c.0)).collect();
    let suggestion = if near.is_empty() { String::new() } else { format!(" (did you mean {}?)", near.join(", ")) };
    format!(
        "unknown {what}{suggestion}; a block goes on .onTap, .onChange, .onMenu, .onLongPress, .onDoubleTap, .onMagnify, .onRotate, .onPress, .onScroll, .onLook, .onHover, .onDrag, .onSwipe, .onFocus, .onLink, .onTextAction, .onRemove, .onDrop, .onDropHover, .onScrub, .onPage, .onZoom, .onZoomOut, .reveal or .accessibilityAction"
    )
}

pub(super) fn unknown_action_argument(label: &str) -> String {
    unknown_action(&format!("action argument {label}"), label)
}

fn unknown_action_modifier(name: &str) -> String {
    unknown_action(&format!("action modifier .{name}"), name)
}

pub(super) fn bold_weight(condition: Option<Ast>) -> Ast {
    let bold = Ast::Literal(Value::string("bold"));
    if let Some(test) = condition {
        Ast::Ternary(Box::new(test), Box::new(bold), Box::new(Ast::Literal(Value::Null)))
    } else {
        bold
    }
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
            Some("color" | "token") => color = Some(e.clone()),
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
    out.args = std::iter::once(Arg { loc: None, label, value: ArgValue::Expr(Ast::Call("color".into(), args, m.loc)) })
        .chain(rest)
        .collect();
    Ok(Some(out))
}

pub(super) fn titled_button_style(modifiers: &[Modifier], loc: Location) -> Vec<Modifier> {
    let m = |name: &str, args: Vec<(Option<&str>, Ast)>| Modifier {
        name: name.into(),
        args: args
            .into_iter()
            .map(|(label, e)| Arg { loc: None, label: label.map(str::to_owned), value: ArgValue::Expr(e) })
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
        self.branches.note_modifier(m, scope);
        self.effect_options(m, scope);
        if self.app_modifier(m, props, scope)? {
            return Ok(());
        }
        refuse(Kind::Modifier, &m.name, Some(m.loc))?;
        match m.name.as_str() {
            "body" | "joint" | "letters" => {
                return self.physics_modifier(m, props, scope);
            }
            "snapshotSource" => {
                props.push(self.snapshot_source(&m.args, scope, m.loc)?);
                return Ok(());
            }
            "shader" | "layerEffect" | "colorEffect" | "distortionEffect" => {
                props.push(self.shader_prop(&m.args, false, &m.name, scope, m.loc)?);
                return Ok(());
            }
            "sound" => {
                const LABELS: &[&str] =
                    &["fade", "loop", "pan", "pitch", "playing", "range", "spatial", "trigger", "voices", "volume"];
                let mut fields = Vec::new();
                for (index, arg) in m.args.iter().enumerate() {
                    let loc = arg.loc.or(Some(m.loc));
                    let ArgValue::Expr(value) = &arg.value else {
                        return Err(error("sound takes values, not actions", loc));
                    };
                    let label = arg.label.as_deref().unwrap_or(if index == 0 { "name" } else { "" });
                    if label != "name" && !LABELS.contains(&label) {
                        return Err(error(format!("sound takes a name, then {}:", LABELS.join(":, ")), loc));
                    }
                    if fields.iter().any(|(k, _)| k == label) {
                        return Err(error(format!("sound repeats {label}"), loc));
                    }
                    fields.push((label.to_owned(), value.clone()));
                }
                if !fields.iter().any(|(label, _)| label == "name") {
                    return Err(error(".sound(\"name\") needs a sound name", Some(m.loc)));
                }
                props.push(Prop::new(PropKey::Sound, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "audio" => {
                const LABELS: &[&str] = &[
                    "crossfade",
                    "effectsVolume",
                    "listener",
                    "loopMusic",
                    "music",
                    "musicVolume",
                    "paused",
                    "range",
                    "rolloff",
                    "spatial",
                    "voices",
                    "volume",
                ];
                let mut fields = Vec::new();
                for arg in &m.args {
                    let loc = arg.loc.or(Some(m.loc));
                    let (Some(label), ArgValue::Expr(value)) =
                        (arg.label.as_deref().filter(|l| LABELS.contains(l)), &arg.value)
                    else {
                        return Err(error(format!("audio takes {}:", LABELS.join(":, ")), loc));
                    };
                    if fields.iter().any(|(k, _)| k == label) {
                        return Err(error(format!("audio repeats {label}"), loc));
                    }
                    let value = if let ("spatial", Ast::EnumCase(mode)) = (label, value) {
                        if !matches!(mode.as_str(), "hrtf" | "panning") {
                            return Err(error("audio spatial: is one of .hrtf, .panning", loc));
                        }
                        Ast::Literal(Value::string(mode))
                    } else {
                        value.clone()
                    };
                    fields.push((label.to_owned(), value));
                }
                props.push(Prop::new(PropKey::Audio, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "rowPin" => {
                let mut fields = Vec::new();
                for a in &m.args {
                    let loc = a.loc.or(Some(m.loc));
                    let (
                        Some(label @ ("id" | "from" | "to" | "until" | "line" | "edge" | "top" | "bottom" | "level")),
                        ArgValue::Expr(value),
                    ) = (a.label.as_deref(), &a.value)
                    else {
                        return Err(error(
                            "rowPin takes id:, from:, to: or until:, line:, edge:, top:, bottom: and level:",
                            loc,
                        ));
                    };
                    if label == "edge" && matches!(value, Ast::EnumCase(c) if c != "top" && c != "bottom") {
                        return Err(error("rowPin edge is .top or .bottom", loc));
                    }
                    fields.push((label.to_owned(), value.clone()));
                }
                let has = |name: &str| fields.iter().any(|(label, _)| label == name);
                if has("to") && has("until") {
                    return Err(error("rowPin ends at to: or before until:, not both", Some(m.loc)));
                }
                if !has("from") {
                    return Err(error("rowPin needs the key of its first row: rowPin(from: row.k)", Some(m.loc)));
                }
                props.push(Prop::new(PropKey::RowPin, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "scrollPath" => {
                let mut fields = Vec::new();
                for a in &m.args {
                    let (Some(label @ ("offset" | "at" | "x" | "y" | "scale" | "opacity")), ArgValue::Expr(value)) =
                        (a.label.as_deref(), &a.value)
                    else {
                        return Err(error(
                            "scrollPath takes offset:, at:, x:, y:, scale: and opacity:",
                            a.loc.or(Some(m.loc)),
                        ));
                    };
                    fields.push((label.to_owned(), value.clone()));
                }
                if !["offset", "at"].iter().all(|required| fields.iter().any(|(label, _)| label == required)) {
                    return Err(error(
                        "scrollPath needs offset:, the scroll offset the view is drawn for, and at:, the offsets of its stops",
                        Some(m.loc),
                    ));
                }
                props.push(Prop::new(PropKey::ScrollPath, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "symbol" => {
                let mut fields = Vec::new();
                for a in &m.args {
                    let at = a.loc.or(Some(m.loc));
                    let (Some(label @ ("size" | "weight" | "fallback")), ArgValue::Expr(e)) =
                        (a.label.as_deref(), &a.value)
                    else {
                        return Err(error("symbol takes fallback:, size:, weight:", at));
                    };
                    if fields.iter().any(|(name, _)| name == label) {
                        return Err(error(format!("symbol repeats {label}"), at));
                    }
                    let value = match (label, e) {
                        ("weight", Ast::EnumCase(weight)) => Ast::Literal(Value::string(weight)),
                        _ => e.clone(),
                    };
                    fields.push((label.to_owned(), value));
                }
                if fields.is_empty() {
                    return Err(error(".symbol takes size:, weight: or fallback:", Some(m.loc)));
                }
                props.push(Prop::new(PropKey::Symbol, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "accessibilityAdjustable" => {
                let (mut increment, mut decrement) = (None, None);
                for a in &m.args {
                    match (a.label.as_deref(), &a.value) {
                        (Some("increment"), ArgValue::Action(block)) if increment.is_none() => {
                            increment = Some(block.clone())
                        }
                        (Some("decrement"), ArgValue::Action(block)) if decrement.is_none() => {
                            decrement = Some(block.clone())
                        }
                        _ => {
                            return Err(error(
                                "accessibilityAdjustable takes increment: { … } and decrement: { … }",
                                a.loc.or(Some(m.loc)),
                            ));
                        }
                    }
                }
                let (Some(yes), Some(no)) = (increment, decrement) else {
                    return Err(error(
                        "accessibilityAdjustable needs both increment: { … } and decrement: { … }",
                        Some(m.loc),
                    ));
                };
                return self.action_prop(
                    PropKey::OnAccessibilityAdjust,
                    &[Stmt::IfElse(Ast::Ident("#increment".into(), m.loc), yes, no)],
                    scope,
                    false,
                    props,
                );
            }
            "grayscale" => {
                let usage = "grayscale takes linear: and applies to an Image; .colorEffect(\"grayscale\", amount) is the shader";
                let [Arg { label: Some(label), value: ArgValue::Expr(e), .. }] = m.args.as_slice() else {
                    return Err(error(usage, Some(m.loc)));
                };
                if label != "linear" {
                    return Err(error(usage, Some(m.loc)));
                }
                props.push(Prop::new(PropKey::Grayscale, self.prop_value(e, scope)?));
                return Ok(());
            }
            "glyphRange" => {
                let [
                    Arg { label: None, value: ArgValue::Expr(from), .. },
                    Arg { label: None, value: ArgValue::Expr(to), .. },
                ] = m.args.as_slice()
                else {
                    return Err(error(
                        "glyphRange takes the first and the end UTF-16 index of the glyphs to draw: glyphRange(from, to)",
                        Some(m.loc),
                    ));
                };
                props.push(Prop::new(
                    PropKey::GlyphRange,
                    self.prop_value(&Ast::List(vec![from.clone(), to.clone()]), scope)?,
                ));
                return Ok(());
            }
            "renderingMode" | "hitShape" => {
                let (first, second) =
                    if m.name == "renderingMode" { ("original", "template") } else { ("circle", "rect") };
                let invalid = || error(format!("{} takes \"{first}\" or \"{second}\"", m.name), Some(m.loc));
                let [Arg { label: None, value: ArgValue::Expr(e), .. }] = m.args.as_slice() else {
                    return Err(invalid());
                };
                if let Some(v) = self.constant(e, scope)?
                    && v.as_str() != Some(first)
                    && v.as_str() != Some(second)
                {
                    return Err(invalid());
                }
            }
            "flightTarget" => {
                let mut fields = Vec::new();
                for (index, a) in m.args.iter().enumerate() {
                    let place = a.loc.or(Some(m.loc));
                    let ArgValue::Expr(e) = &a.value else {
                        return Err(error("flightTarget takes values, not actions", place));
                    };
                    let label = a.label.as_deref().unwrap_or(if index == 0 { "id" } else { "" });
                    if !matches!(label, "id" | "hold" | "content" | "standIn") {
                        return Err(error(
                            "flightTarget takes the flight id, hold: seconds, content: [x, y, w, h] and standIn: bool",
                            place,
                        ));
                    }
                    fields.push((label.to_owned(), e.clone()));
                }
                if !fields.iter().any(|(k, _)| k == "id") {
                    return Err(error(
                        "flightTarget needs the flight id: flightTarget(\"send\", hold: 0.5)",
                        Some(m.loc),
                    ));
                }
                props.push(Prop::new(PropKey::FlightTarget, self.prop_value(&Ast::Record(fields), scope)?));
                return Ok(());
            }
            "secretText" => {
                if let Some(index) = m.args.iter().position(|a| a.label.as_deref() == Some("format")) {
                    let mut plain = m.clone();
                    let arg = plain.args.remove(index);
                    let (ArgValue::Expr(e), 1) = (arg.value, plain.args.len()) else {
                        return Err(error("secretText takes a name, then format:", Some(m.loc)));
                    };
                    props.push(Prop::new(PropKey::SecretFormat, self.prop_value(&e, scope)?));
                    return self.modifier(&plain, props, scope);
                }
            }
            "onChange" if m.args.iter().any(|a| a.label.as_deref() == Some("of")) => {
                let usage = ".onChange(of: value) { … } takes one value and one action block, which reads newValue and oldValue";
                let watched = m.args.iter().find(|a| a.label.as_deref() == Some("of"));
                let block = m.args.iter().find(|a| a.label.is_none());
                let (
                    2,
                    Some(Arg { value: ArgValue::Expr(watched), .. }),
                    Some(Arg { value: ArgValue::Action(stmts), .. }),
                ) = (m.args.len(), watched, block)
                else {
                    return Err(error(usage, Some(m.loc)));
                };
                props.push(Prop::new(PropKey::ChangeOf, PropValue::Expr(self.expr_ref(watched, scope)?)));
                return self.action_prop(PropKey::OnChangeOf, stmts, scope, false, props);
            }
            "italic" => return Ok(()),
            "stroke" => {
                let mut positional = m.args.iter().filter(|a| a.label.is_none());
                let first = positional.next().map(|a| &a.value);
                if m.args.iter().filter_map(|a| a.label.as_deref()).any(|k| !matches!(k, "start" | "end"))
                    || positional.next().is_some()
                    || matches!(first, Some(ArgValue::Expr(Ast::EnumCase(_) | Ast::Literal(Value::String(_)))))
                    || matches!(first, Some(ArgValue::Expr(Ast::Call(name, _, _))) if name == "color")
                {
                    return Err(error("stroke(start:, end:) only trims a Path's stroke; draw the line with .border(color, width), and set caps and joins with .lineCap and .lineJoin", Some(m.loc)));
                }
            }
            "onMove" => return Err(error(".onMove applies to a for loop", Some(m.loc))),
            "geometry" => {
                let usage = ".geometry takes one state binding: .geometry($size)";
                let e = match m.args.as_slice() {
                    [Arg { label: None, value: ArgValue::Expr(e), .. }] => e,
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
                let value = if let Some(ArgValue::Expr(test)) = m.args.first().map(|arg| &arg.value) {
                    self.prop_value(&bold_weight(Some(test.clone())), scope)?
                } else {
                    PropValue::Constant(Value::string("bold"))
                };
                props.push(Prop::new(PropKey::FontWeight, value));
                return Ok(());
            }
            "onSwipeDrag" => {
                let mut args = vec![Arg {
                    loc: None,
                    label: Some("drag".into()),
                    value: ArgValue::Expr(Ast::Literal(Value::Bool(true))),
                }];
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
                                    loc: Location::default(),
                                    declared: None,
                                })
                                .collect();
                            body.extend(stmts.iter().cloned());
                            args.push(Arg { loc: None, label: None, value: ArgValue::Action(body) });
                        }
                        ArgValue::Expr(_) => {
                            if !a.label.as_deref().is_some_and(|l| SWIPE_DRAG_LABELS.contains(&l)) {
                                return Err(error(
                                    "onSwipeDrag takes leading:, trailing:, edge: and an action block",
                                    a.loc.or(Some(m.loc)),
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
                                    return Err(error("exclusive: must be a constant Bool", a.loc.or(Some(m.loc))));
                                };
                                exclusive = b;
                                continue;
                            }
                            let Some(label) = a.label.as_deref().filter(|l| REVEAL_LABELS.contains(l)) else {
                                return Err(error(
                                    "reveal takes leading:, trailing:, trailingInset:, style:, surface:, surfaceRadius:, surfaceInset:, edge:, drag: and an action block",
                                    a.loc.or(Some(m.loc)),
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
            "counter" => {
                if m.args.iter().any(|a| matches!(a.label.as_deref(), None | Some("mode"))) {
                    return Err(error(
                        "counter() has one behaviour; it takes count:, kerned: and reversed:",
                        Some(m.loc),
                    ));
                }
                if !m.args.is_empty() {
                    props.push(Prop::new(PropKey::Counter, PropValue::Constant(Value::Bool(true))));
                }
            }
            "crossfade" if m.args.iter().any(|a| a.label.is_some()) => {
                if let Some(arg) = m.args.iter().find(|a| {
                    !matches!(a.label.as_deref(), None | Some("hosted")) || !matches!(a.value, ArgValue::Expr(_))
                }) {
                    return Err(error("crossfade takes seconds and hosted:", arg.loc.or(Some(m.loc))));
                }
            }
            "glassGroup" => {
                if m.args.len() > 1 {
                    return Err(error("glassGroup takes one value, spacing:", Some(m.loc)));
                }
                let value = match m.args.first() {
                    None => PropValue::Constant(Value::Int(0)),
                    Some(a) => {
                        let ArgValue::Expr(e) = &a.value else {
                            return Err(error("glassGroup takes spacing:", Some(m.loc)));
                        };
                        if a.label.as_deref().is_some_and(|label| label != "spacing") {
                            return Err(error("glassGroup takes spacing:", Some(m.loc)));
                        }
                        self.prop_value(e, scope)?
                    }
                };
                props.push(Prop::new(PropKey::GlassGroup, value));
                return Ok(());
            }
            "glass" => {
                let mut fields = vec![("material".into(), Ast::Literal(Value::string("glass")))];
                for a in &m.args {
                    let ArgValue::Expr(e) = &a.value else {
                        return Err(error("glass takes values, not actions", a.loc.or(Some(m.loc))));
                    };
                    fields.push((a.label.clone().unwrap_or_else(|| "radius".into()), e.clone()));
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
        let shape = m.name == "mask" && m.args.len() == 1 && m.args[0].label.as_deref() == Some("shape");
        if let Some(key) = effect_key(&m.name).filter(|_| labelled && !shape) {
            let mut fields = Vec::new();
            for a in &m.args {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!("{} takes values, not actions", m.name), Some(m.loc)));
                };
                let label = a.label.clone().unwrap_or_else(|| "value".into());
                if self.lints {
                    self.lint_curve(key, &label, e, &m.name, scope, a.loc.unwrap_or(m.loc));
                }
                if key == PropKey::AboveNatives && !matches!(label.as_str(), "value" | "inScroll") {
                    return Err(error("aboveNatives takes a condition and inScroll:", a.loc.or(Some(m.loc))));
                }
                fields.push((label, e.clone()));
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
                        a.loc.or(Some(m.loc)),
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
                    return Err(error(format!("{} takes values, not actions", m.name), a.loc.or(Some(m.loc))));
                };
                let Some(label) = a.label.as_deref().filter(|l| *l == "top" || *l == "bottom") else {
                    return Err(error(format!(".{} takes top: and bottom:", m.name), a.loc.or(Some(m.loc))));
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
        let mut m = std::borrow::Cow::Borrowed(m);
        if m.name == "tint"
            && let Some(index) = m.args.iter().position(|arg| arg.label.as_deref() == Some("grey"))
        {
            let (2, ArgValue::Expr(grey)) = (m.args.len(), &m.args[index].value) else {
                return Err(error("tint takes a colour, then opacity: and grey:", Some(m.loc)));
            };
            props.push(Prop::new(PropKey::GreyTint, self.prop_value(grey, scope)?));
            m.to_mut().args.remove(index);
        }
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
            m.to_mut().args = rest;
            if m.args.is_empty() {
                return Ok(());
            }
        } else if m.name == "border"
            && !m.args.is_empty()
            && !m
                .args
                .iter()
                .enumerate()
                .any(|(i, a)| a.label.as_deref() == Some("width") || (i > 0 && a.label.is_none()))
            && !props.iter().any(|p| matches!(p.key, PropKey::BorderWidth | PropKey::BorderSides))
        {
            props.push(Prop::new(PropKey::BorderWidth, PropValue::Constant(Value::Int(1))));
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
            m.to_mut().args.remove(idx);
        }
        for (i, a) in m.args.iter().enumerate() {
            let loc = a.loc.unwrap_or(m.loc);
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
                Some("shape") if shape => Some(PropKey::Mask),
                Some(label) => match m.name.as_str() {
                    "onLongPress" if label == "delay" => Some(PropKey::LongPressDelay),
                    "onLongPress" => None,
                    "counter" => match label {
                        "count" => Some(PropKey::CounterCount),
                        "kerned" => Some(PropKey::CounterKerned),
                        "reversed" => Some(PropKey::CounterReversed),
                        _ => None,
                    },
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
                    _ => {
                        let key = PropKey::named(&m.name);
                        if self.lints
                            && key.is_none()
                            && !matches!(m.name.as_str(), "frame" | "fillWidth" | "fillHeight")
                        {
                            self.report_input(
                                format!(
                                    "unknown modifier .{}{}; its labels set properties of the view itself",
                                    m.name,
                                    similar_modifiers(&m.name)
                                ),
                                m.loc,
                                scope,
                                true,
                            );
                        }
                        if i == 0 && key.is_some() && names_value(&m.name, label) { key } else { PropKey::named(label) }
                    }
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
                    Some(loc),
                ));
            };
            if k == PropKey::Binding {
                let value = self.binding_slot(e, loc, Some(scope), None)?;
                props.push(Prop::new(PropKey::Binding, value));
            } else {
                let value = self.prop_value(e, scope)?;
                if k == PropKey::BorderBackground
                    && let PropValue::Constant(v) = &value
                    && !matches!(v.as_str(), Some("inner" | "outer"))
                {
                    return Err(error("a border's background is .inner or .outer", Some(loc)));
                }
                if (k == PropKey::Prefix || k == PropKey::Suffix)
                    && matches!(&value, PropValue::Constant(Value::String(s)) if s.is_empty())
                {
                    continue;
                }
                self.lint_theme(k, &value, e, scope, loc);
                if self.lints {
                    self.lint_value(k, e, format_args!(".{}", m.name), scope, loc);
                }
                props.push(Prop::new(k, value));
            }
        }
        if m.args.is_empty() || matches!(m.name.as_str(), "fillWidth" | "fillHeight") {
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
        let names = action_names(key);
        if names.is_empty() {
            return scope.clone();
        }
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
    LoomType::List(LoomType::Named("string".into()).into())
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

pub(crate) fn event_names(event: &str, of: bool) -> &'static [&'static str] {
    if event == "onSwipeDrag" {
        return &SWIPE_DRAG_FIELDS;
    }
    action_names(if of { PropKey::OnChangeOf } else { action_key(event) })
}

fn action_names(key: PropKey) -> &'static [&'static str] {
    use PropKey::*;
    match key {
        OnChange => &["newValue"],
        OnChangeOf => &["newValue", "oldValue"],
        OnAccessibilityAdjust => &["#increment"],
        OnLink => &["url"],
        OnDrag => &["dx", "dy", "ended", "x", "y", "vx", "vy", "began", "modifiers"],
        OnReveal | OnAccessibilityAction => &["action"],
        OnSwipe => &["direction"],
        OnHover => &["hovering"],
        OnFlight => &["landing"],
        OnTextAction => &["phase", "id", "payload", "x", "y", "width", "height"],
        OnRemove => &["id"],
        OnFocus => &["focused", "responder", "animated"],
        OnDrop => &["kinds", "files", "text", "pasteboard"],
        OnDropHover => &["hovering", "kinds", "files", "text"],
        OnDoubleTap => &["x", "y"],
        OnPress => &["pressed", "x", "y"],
        OnMagnify => &["magnification", "ended", "x", "y", "cancelled"],
        OnRotate => &["degrees", "ended", "x", "y", "cancelled"],
        OnScroll => {
            &["dx", "dy", "phase", "momentum", "x", "y", "t", "precise", "modifiers", "inverted", "momentumPhase"]
        }
        OnLook => &["dx", "dy", "locked"],
        OnMove => &["from", "to"],
        OnScrub => &["phase", "value"],
        OnPage => &["position", "animated"],
        OnZoom => &["x", "index"],
        _ => &[],
    }
}
