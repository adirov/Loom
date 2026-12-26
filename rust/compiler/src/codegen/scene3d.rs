use crate::{Node, NodeKind, Prop, PropKey, PropValue, Value};

use super::views::dedupe;
use super::{Codegen, Result, Scope, error, refuse};
use crate::features::Kind;
use crate::syntax::{Arg, ArgValue, Expr as Ast, Location, Modifier, Stmt, View};

type Fields = Vec<(String, Ast)>;

const SCENE_LABELS: [&str; 26] = [
    "camera",
    "background",
    "fog",
    "fogColor",
    "shadows",
    "paused",
    "exposure",
    "gravity",
    "seed",
    "fields",
    "timeScale",
    "tickHz",
    "layers",
    "tickBudget",
    "ascii",
    "vignette",
    "tiltShift",
    "shadowStrength",
    "shadowAmbient",
    "contactShadows",
    "hoverPaused",
    "frost",
    "gust",
    "wetness",
    "mist",
    "cloudShadows",
];
const FOLLOW_LABELS: [&str; 15] = [
    "case",
    "_0",
    "id",
    "offset",
    "smoothing",
    "size",
    "fov",
    "target",
    "position",
    "deadZone",
    "lookAhead",
    "lookAheadSmoothing",
    "bounds",
    "shake",
    "shakeDecay",
];
const PLAY_LABELS: [&str; 5] = ["clip", "loop", "blend", "speed", "time"];
const MESH_SHAPES: [&str; 4] = ["box", "sphere", "plane", "cylinder"];
const LIGHT_KINDS: [&str; 3] = ["directional", "ambient", "point"];
const LIGHT_LABELS: [&str; 5] = ["color", "intensity", "direction", "shadow", "range"];

fn node_modifier_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "position" => "position",
        "rotation" => "rotation",
        "scale" => "scale",
        "size" => "size",
        "material" => "material",
        "color" => "color",
        "move" => "move",
        "tag" => "tag",
        "castShadow" | "shadow" => "castShadow",
        "receiveShadow" => "receiveShadow",
        "spin" => "spin",
        "visible" => "visible",
        "speed" => "speed",
        "time" => "time",
        "events" => "events",
        "navmesh" => "navmesh",
        "part" => "part",
        "hoverable" => "hoverable",
        _ => return None,
    })
}

fn sorted(labels: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
    out.sort();
    out
}

fn set_field(key: &str, value: Ast, fields: &mut Vec<(String, Ast)>) {
    match fields.iter_mut().find(|f| f.0 == key) {
        Some(f) => f.1 = value,
        None => fields.push((key.to_owned(), value)),
    }
}

fn case_of(fields: &[(String, Ast)]) -> Option<&str> {
    fields.iter().find(|f| f.0 == "case").and_then(|f| match &f.1 {
        Ast::Literal(Value::String(s)) => Some(&**s),
        _ => None,
    })
}

fn validated_enum_case(e: &Ast, allowed: &[&str], subject: &str, loc: Location) -> Result<String> {
    match e {
        Ast::EnumCase(choice) if allowed.contains(&choice.as_str()) => Ok(choice.clone()),
        _ => {
            let options = sorted(allowed).iter().map(|c| format!(".{c}")).collect::<Vec<_>>().join(", ");
            Err(error(format!("{subject} is one of {options}"), Some(loc)))
        }
    }
}

fn material(e: &Ast, loc: Location) -> Result<Ast> {
    if let Ast::Record(fields) = e
        && matches!(case_of(fields), Some("glyphs" | "water"))
    {
        refuse(Kind::Modifier, "ascii", Some(loc))?;
    }
    Ok(e.clone())
}

fn validate_tilt_shift(e: &Ast, loc: Location) -> Result<()> {
    let shape = "tiltShift is [focus, band, blur]: the focus line as a share of the height from the top (0…1), the half-height of the sharp band (0…0.5) and the blur radius at the top and bottom edges in points (0…24)";
    match e {
        Ast::List(items) => {
            if items.len() != 3 {
                return Err(error(shape, Some(loc)));
            }
            for (item, high) in items.iter().zip([1.0, 0.5, 24.0]) {
                if let Ast::Literal(v) = item
                    && !v.as_double().is_some_and(|d| (0.0..=high).contains(&d))
                {
                    return Err(error(shape, Some(loc)));
                }
            }
            Ok(())
        }
        Ast::Literal(Value::Null) => Ok(()),
        Ast::Literal(_) => Err(error(shape, Some(loc))),
        _ => Ok(()),
    }
}

impl Codegen<'_> {
    pub(super) fn is_scene_3d(&self, args: &[Arg]) -> bool {
        args.iter().any(|a| a.label.as_deref().is_some_and(|l| SCENE_LABELS.contains(&l)))
    }

    pub(super) fn scene_3d_props(&mut self, args: &[Arg], scope: &Scope, loc: Location) -> Result<Prop> {
        let mut fields = Vec::new();
        let camera = "camera is .perspective(fov:), .ortho(size:) or .follow(\"id\", offset:, smoothing:)";
        for a in args {
            let (ArgValue::Expr(e), Some(label)) = (&a.value, a.label.as_deref()) else {
                return Err(error(
                    format!("Scene3D(camera:) takes labelled values ({})", sorted(&SCENE_LABELS).join(", ")),
                    Some(loc),
                ));
            };
            if !SCENE_LABELS.contains(&label) {
                return Err(error(
                    format!("unknown Scene3D argument {label} ({})", sorted(&SCENE_LABELS).join(", ")),
                    Some(loc),
                ));
            }
            if label == "camera" {
                match e {
                    Ast::Record(r) => {
                        if let Some(kind) = case_of(r) {
                            if !["perspective", "ortho", "follow"].contains(&kind) {
                                return Err(error(camera, Some(loc)));
                            }
                            if kind == "follow"
                                && let Some(k) = r.iter().map(|f| f.0.as_str()).find(|k| !FOLLOW_LABELS.contains(k))
                            {
                                let names = sorted(&FOLLOW_LABELS)
                                    .into_iter()
                                    .filter(|l| !l.starts_with('_') && l != "case")
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                return Err(error(format!("unknown follow camera argument {k} ({names})"), Some(loc)));
                            }
                        }
                    }
                    Ast::EnumCase(kind) if kind != "perspective" && kind != "ortho" => {
                        return Err(error(camera, Some(loc)));
                    }
                    _ => {}
                }
            }
            if label == "fields" {
                refuse(Kind::View, "Physics", Some(loc))?;
            }
            if label == "ascii" {
                refuse(Kind::Modifier, "ascii", Some(loc))?;
            }
            if label == "tiltShift" {
                validate_tilt_shift(e, loc)?;
            }
            fields.push((label.to_owned(), e.clone()));
        }
        Ok(Prop::new(PropKey::Scene3d, self.prop_value(&Ast::Record(fields), scope)?))
    }

    pub(super) fn node_3d(
        &mut self,
        name: &str,
        args: &[Arg],
        children: Option<&[View]>,
        trailing: Option<&[Stmt]>,
        modifiers: &[Modifier],
        scope: &Scope,
        loc: Location,
    ) -> Result<Option<Vec<i32>>> {
        let mut fields: Vec<(String, Ast)> = Vec::new();
        let string = |s: &str| Ast::Literal(Value::string(s));
        match name {
            "Mesh" => {
                set_field("kind", string("mesh"), &mut fields);
                for (i, a) in args.iter().enumerate() {
                    let ArgValue::Expr(e) = &a.value else { return Err(error("Mesh takes values", Some(loc))) };
                    match a.label.as_deref() {
                        None if i == 0 => {
                            let shape = validated_enum_case(e, &MESH_SHAPES, "Mesh shape", loc)?;
                            set_field("shape", string(&shape), &mut fields);
                        }
                        Some(label @ ("size" | "color" | "material")) => {
                            let value = if label == "material" { material(e, loc)? } else { e.clone() };
                            set_field(label, value, &mut fields);
                        }
                        _ => return Err(error("Mesh takes a shape, then size:, color: and material:", Some(loc))),
                    }
                }
                if !fields.iter().any(|f| f.0 == "shape") {
                    set_field("shape", string("box"), &mut fields);
                }
            }
            "Light" => {
                set_field("kind", string("light"), &mut fields);
                for (i, a) in args.iter().enumerate() {
                    let ArgValue::Expr(e) = &a.value else { return Err(error("Light takes values", Some(loc))) };
                    match a.label.as_deref() {
                        None if i == 0 => {
                            let kind = validated_enum_case(e, &LIGHT_KINDS, "Light", loc)?;
                            set_field("light", string(&kind), &mut fields);
                        }
                        Some(label) if LIGHT_LABELS.contains(&label) => set_field(label, e.clone(), &mut fields),
                        _ => {
                            let labels =
                                sorted(&LIGHT_LABELS).iter().map(|l| format!("{l}:")).collect::<Vec<_>>().join(", ");
                            return Err(error(format!("Light takes a kind, then {labels}"), Some(loc)));
                        }
                    }
                }
                if !fields.iter().any(|f| f.0 == "light") {
                    set_field("light", string("directional"), &mut fields);
                }
            }
            "Model" => {
                set_field("kind", string("model"), &mut fields);
                let mut has_asset = false;
                for (i, a) in args.iter().enumerate() {
                    let ArgValue::Expr(e) = &a.value else { return Err(error("Model takes values", Some(loc))) };
                    match a.label.as_deref() {
                        None if i == 0 => {
                            set_field("asset", e.clone(), &mut fields);
                            has_asset = true;
                        }
                        Some("asset") => {
                            set_field("asset", e.clone(), &mut fields);
                            has_asset = true;
                        }
                        Some(label @ ("color" | "material")) => {
                            let value = if label == "material" { material(e, loc)? } else { e.clone() };
                            set_field(label, value, &mut fields);
                        }
                        _ => {
                            return Err(error(
                                "Model takes an asset name, then optional color: and material:",
                                Some(loc),
                            ));
                        }
                    }
                }
                if !has_asset {
                    return Err(error("Model(\"asset.usdz\") needs an asset name", Some(loc)));
                }
            }
            "Group" => {
                set_field("kind", string("group"), &mut fields);
                if !args.is_empty() {
                    return Err(error("Group takes no arguments inside Scene3D", Some(loc)));
                }
            }
            _ => {
                if !self.in_3d {
                    return Ok(None);
                }
                return Err(error(
                    format!(
                        "only Mesh, Light, Voxels, Terrain, Model, GlyphGrass, NavGrid, Particles3D, Group, Panel3D, for, if and components go inside Scene3D(camera:); {name} is not a 3D node"
                    ),
                    Some(loc),
                ));
            }
        }
        if name != "Group" && name != "Model" && children.is_some() {
            return Err(error(format!("{name} takes no children"), Some(loc)));
        }
        for m in modifiers {
            refuse(Kind::Modifier, &m.name, Some(m.loc))?;
        }
        let (rest, all) = self.node_3d_modifiers(modifiers, fields)?;
        let mut props = vec![Prop::new(PropKey::Node3d, self.prop_value(&Ast::Record(all), scope)?)];
        let mut child_indices = Vec::new();
        if let Some(c) = children {
            let was = self.in_3d;
            self.in_3d = true;
            let result = self.views(c, scope);
            self.in_3d = was;
            child_indices = result?;
        }
        for m in &rest {
            self.modifier(m, &mut props, scope)?;
        }
        if let Some(t) = trailing {
            let action = self.action(t, scope, false)?;
            props.push(Prop::new(PropKey::OnTap, PropValue::Action(action)));
        }
        let kind = if name == "Group" || name == "Model" { NodeKind::Zstack } else { NodeKind::Rect };
        Ok(Some(vec![self.add(Node::new(kind, dedupe(props), child_indices))]))
    }

    fn node_3d_modifiers(
        &mut self,
        modifiers: &[Modifier],
        input: Vec<(String, Ast)>,
    ) -> Result<(Vec<Modifier>, Fields)> {
        let mut fields = input;
        let mut rest = Vec::new();
        for m in modifiers {
            match m.name.as_str() {
                "play" => {
                    let mut play = Vec::new();
                    for (i, a) in m.args.iter().enumerate() {
                        let ArgValue::Expr(e) = &a.value else {
                            return Err(error(".play takes values, not actions", Some(m.loc)));
                        };
                        let label =
                            a.label.clone().unwrap_or_else(|| if i == 0 { "clip".into() } else { String::new() });
                        if !PLAY_LABELS.contains(&label.as_str()) {
                            let shown = if label.is_empty() { format!("#{}", i + 1) } else { label };
                            return Err(error(
                                format!("unknown .play argument {shown} ({})", sorted(&PLAY_LABELS).join(", ")),
                                Some(m.loc),
                            ));
                        }
                        play.push((label, e.clone()));
                    }
                    if !play.iter().any(|f| f.0 == "clip") {
                        return Err(error(".play(\"clip\", loop:, blend:) needs a clip name", Some(m.loc)));
                    }
                    set_field("play", Ast::Record(play), &mut fields);
                    continue;
                }
                "stop" => {
                    match m.args.as_slice() {
                        [] => set_field("stop", Ast::Literal(Value::Bool(true)), &mut fields),
                        [Arg { label: None, value: ArgValue::Expr(e) }] => set_field("stop", e.clone(), &mut fields),
                        _ => return Err(error(".stop takes no arguments or one boolean", Some(m.loc))),
                    }
                    continue;
                }
                _ => {}
            }
            let Some(key) = node_modifier_key(&m.name) else {
                if m.views.is_some() {
                    return Err(error(format!(".{} {{ }} doesn't apply to 3D nodes", m.name), Some(m.loc)));
                }
                rest.push(m.clone());
                continue;
            };
            let mut values = Vec::new();
            for a in &m.args {
                let ArgValue::Expr(e) = &a.value else {
                    return Err(error(format!(".{} takes values", m.name), Some(m.loc)));
                };
                if key == "move" && a.label.as_deref() == Some("wrap") {
                    set_field("wrap", e.clone(), &mut fields);
                    continue;
                }
                if a.label.is_some() {
                    let wrap = if key == "move" { " and wrap:" } else { "" };
                    return Err(error(format!(".{} takes unlabelled values{wrap}", m.name), Some(m.loc)));
                }
                values.push(e.clone());
            }
            match values.len() {
                0 => set_field(key, Ast::Literal(Value::Bool(true)), &mut fields),
                1 => {
                    let value = if key == "material" { material(&values[0], m.loc)? } else { values.remove(0) };
                    set_field(key, value, &mut fields);
                }
                _ => set_field(key, Ast::List(values), &mut fields),
            }
        }
        Ok((rest, fields))
    }
}
