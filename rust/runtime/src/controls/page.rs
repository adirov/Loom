use crate::display::PinPosition;
use super::{
    Point,
    actions::{Actions, Tap},
    batch::{Change, Controls, LookTarget, MorphRadius, Scene, SelectableTextTarget, Target, TextContentType, TextSelectionMode, TimedInput},
    choice::ChoiceInput,
    hit::{HitEdge, HitNode, HitTree, ProjectivePose},
    keyboard::{FocusNode, FocusOrder},
    links::Link,
    scroll::ScrollPosition,
    widgets::Kind,
};
use crate::{
    builtins::color::Color,
    display::Affine,
    layout::{
        page::{PageLayout, TextPress, TextSpot},
        tree::{Kind as Element, NIL, Tree, bit},
    },
    model::{ActionId, Frame, TableRange, Value},
    session::{EvaluatedProperty, Session},
    values::{Error, Result, Values},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PointerRoute {
    Platform,
    Editor,
    Page,
    Drag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassPress {
    Nobody,
    Glass(u32),
    Outside(u32),
}

impl Scene<'_> {
    pub(super) fn declines_focus_at(&self, walk: &mut super::hit::HitWalk, point: Point) -> bool {
        let hit = walk.first(&self.tree, self.root, point, |hit| {
            !skips_hit(self.tree.nodes, hit.instance)
                && self
                    .targets
                    .get(hit.instance as usize)
                    .is_some_and(|t| t.declines_focus || t.is_pointer_control())
        });
        hit.and_then(|h| self.targets.get(h.instance as usize))
            .is_some_and(|t| t.declines_focus)
    }

    pub(crate) fn press_targets(&self, session: &Session<'_>, layout: &PageLayout, point: Point) -> Result<(GlassPress, Option<super::hit::Hit>)> {
        let Some(hit) = super::batch::pressed(&mut super::hit::HitWalk::default(), self, point) else {
            return Ok((GlassPress::Nobody, None));
        };
        let target = &self.targets[hit.instance as usize];
        let opening = (target.takes_press() && target.control.tap_on_press && target.control.can_activate()).then_some(hit);
        if !target.takes_press() || target.control.disabled || !matches!(target.control.kind, Kind::Other | Kind::Button | Kind::Toggle) {
            return Ok((GlassPress::Nobody, opening));
        }
        let e = layout.element(hit.instance as usize).ok_or(Error::InvalidReference)?;
        let glass = match layout.pressed_glass(session, e)? {
            Some(at) if self.targets[at as usize].control.disabled => GlassPress::Nobody,
            Some(at) => GlassPress::Glass(at),
            None => GlassPress::Outside(hit.instance),
        };
        Ok((glass, opening))
    }

    pub(crate) fn pointer_route(&self, session: &Session<'_>, point: Point, press: bool, platform_controls: bool, platform_ripples: bool, platform_text: bool, mut text_hit: impl FnMut(super::hit::Hit, bool) -> bool) -> PointerRoute {
        let mut walk = super::hit::HitWalk::default();
        if press && self.bar_at(&mut walk, point).is_some() {
            return PointerRoute::Page;
        }
        let mut route = PointerRoute::Page;
        let mut text = None;
        let values = session.values();
        let instances = session.instances();
        let props = |id: u32| instances[id as usize].properties.slice(session.properties()).unwrap_or_default();
        let stop = walk.first(&self.tree, self.root, point, |hit| {
            let t = &self.targets[hit.instance as usize];
            if t.control.kind == Kind::Field {
                if !press { return false; }
                if platform_controls { return true; }
                if super::batch::pressed(&mut super::hit::HitWalk::default(), self, point).is_some_and(|p| p.instance == hit.instance) {
                    route = PointerRoute::Editor;
                    return true;
                }
                return false;
            }
            if t.is_picker { return false; }
            if press {
                if t.on_drag.is_some() && !t.control.disabled {
                    route = PointerRoute::Drag;
                }
                if platform_controls && std::iter::successors(Some(hit.instance), |&at| instances[at as usize].parent)
                    .any(|at| props(at).iter().any(|p| p.key == 114 && p.action.is_some()))
                {
                    return true;
                }
                if platform_ripples && props(hit.instance).iter().any(|p| match p.key {
                    288 => p.value == Value::Null || values.truth(p.value).unwrap_or(false),
                    _ => false,
                }) {
                    return true;
                }
            }
            if text.is_none() && t.takes_text {
                text = Some((hit, t));
            }
            false
        });
        if stop.is_some() {
            return if route == PointerRoute::Editor { route } else { PointerRoute::Platform };
        }
        if let Some((hit, t)) = text
            && t.is_text && !t.control.busy
        {
            if text_hit(hit, t.selectable || t.on_text_action.is_some()) {
                return PointerRoute::Page;
            }
            if platform_text {
                return PointerRoute::Platform;
            }
        }
        route
    }
}

fn kind(element: Element) -> Kind {
    match element {
        Element::Button => Kind::Button,
        Element::Toggle => Kind::Toggle,
        Element::Slider => Kind::Slider,
        Element::StepSlider => Kind::StepSlider,
        Element::Segments => Kind::Segments,
        Element::PieChart => Kind::PieChart,
        Element::Chart => Kind::Chart,
        Element::ChartPreview => Kind::ChartPreview,
        Element::ChartLegend => Kind::ChartLegend,
        Element::TextField
        | Element::SearchField
        | Element::TokenField
        | Element::TimePicker
        | Element::CodeField
        | Element::KeyEntry => Kind::Field,
        _ => Kind::Other,
    }
}

#[derive(Default)]
pub struct ControlPage {
    pub(crate) pin_offset: f64,
    host_pins: std::collections::HashMap<crate::identity::InstanceId, PinPosition>,
    host_pin_edges: Vec<(crate::identity::InstanceId, u32, u32)>,
    projected: Vec<(usize, Frame, Option<u32>)>,
    nodes: Vec<HitNode>,
    poses: Vec<ProjectivePose>,
    content_poses: Vec<super::hit::Affine>,
    revision: u64,
    targets: Vec<Target>,
    cursors: Vec<String>,
    tooltips: Vec<String>,
    allows: Vec<String>,
    embed_states: Vec<super::child_document::ChildValue>,
    sliders: Vec<super::tracking::SliderInput>,
    pub(crate) choices: Vec<ChoiceInput>,
    pub scale: f64,
    focus: Vec<FocusNode>,
    logical: Vec<u32>,
    edges: Vec<HitEdge>,
    z: Vec<f64>,
    rows: Vec<u32>,
    by_element: Vec<u32>,
    order: FocusOrder,
    ready: bool,
    has_text_actions: bool,
    has_selectable_text: bool,
    has_declines_focus: bool,
    has_look_handlers: bool,
    has_morph_radius: bool,
    has_embed_state: bool,
    read: Option<(u64, [u64; 3])>,
    button_feedback: crate::page::ButtonFeedback,
    indicator: Option<super::scroll::Indicator>,
    scrolls: Vec<Scrolled>,
    lists: Vec<u32>,
    pins: Vec<(u32, u32)>,
    paths: Vec<Ridden>,
    own_poses: Vec<(u32, Option<ProjectivePose>)>,
    pub(crate) reduces_motion: bool,
    pub(crate) row_dirty: bool,
}

#[derive(Clone, Copy)]
struct Scrolled {
    instance: u32,
    element: u32,
    page: Option<[f64; 2]>,
}

struct Ridden {
    slot: u32,
    element: u32,
    own: Option<ProjectivePose>,
}

fn attached(tree: &Tree, e: u32) -> Option<[f64; 2]> {
    tree.scroll(e)
        .filter(|_| tree.is_pager(e))
        .map(|s| [s.value, f64::from(s.pager_keep)])
}

fn read_scroll(tree: &Tree, e: u32, node: &mut HitNode, target: &mut Target) {
    let (position, offset, insets) = scroll_position(tree, e);
    if tree.n(e).kind == Element::TokenField {
        target.tokens = Some(position).filter(|s| s.furthest > 0. && !target.control.disabled);
        return;
    }
    node.scroll_offset = Some(offset);
    target.insets = insets;
    target.scroll = Some(position);
}

pub fn elastic_edges(name: &str) -> (bool, bool) {
    match name {
        "none" | "off" | "false" => (false, false),
        "top" | "leading" => (true, false),
        "bottom" | "trailing" => (false, true),
        _ => (true, true),
    }
}

fn elastic_policy(values: Values<'_>, value: Value) -> Result<(bool, bool)> {
    Ok(match value {
        Value::Bool(yes) => (yes, yes),
        Value::String(id) => elastic_edges(values.string(id)?),
        _ => (true, true),
    })
}

pub(crate) fn scroll_position(tree: &Tree, e: u32) -> (ScrollPosition, Point, [f64; 2]) {
    let frame = tree.n(e).frame;
    let horizontal = tree.n(e).kind == Element::HScroll;
    let offset = tree.offset(e);
    let viewport = if horizontal { frame.width } else { frame.height };
    let insets = if horizontal {
        [0.; 2]
    } else {
        tree.scroll(e)
            .map_or([0.; 2], |s| [s.inset_top, s.inset_bottom])
    };
    let position = ScrollPosition {
        value: if horizontal { offset.x } else { offset.y },
        furthest: if horizontal {
            (tree.content(e).width - frame.width).max(0.)
        } else {
            tree.max_offset(e)
        },
        viewport,
        page_length: ScrollPosition::page_step(viewport, insets),
        horizontal,
        sticks_to_bottom: tree.sticks_to_bottom(e),
    };
    (position, Point { x: offset.x, y: offset.y }, insets)
}

fn read_glass_radius(values: Values<'_>, value: Value) -> Result<Option<f64>> {
    let Value::Record(id) = value else {
        return Ok(None);
    };
    let (keys, vals) = values.record(id)?;
    let mut is_glass = false;
    let mut radius = None;
    let mut corner_radius = None;
    for (&key, &val) in keys.iter().zip(vals) {
        match values.string(key)? {
            "material" => is_glass = values.text(val)? == "glass",
            "radius" => radius = values.double(val),
            "cornerRadius" => corner_radius = values.double(val),
            _ => (),
        }
    }
    Ok(is_glass.then(|| radius.or(corner_radius).unwrap_or(16.0)))
}

pub fn resolve_radius(number: Option<f64>, automatic: bool) -> Option<MorphRadius> {
    match number {
        Some(value) => Some(MorphRadius::Fixed(super::swift_max(0., value))),
        None => automatic.then_some(MorphRadius::Auto),
    }
}

fn read_morph_radius(values: Values<'_>, value: Value) -> Result<Option<MorphRadius>> {
    Ok(match value {
        Value::Int(i) => resolve_radius(Some(i as f64), false),
        Value::Double(d) => resolve_radius(Some(d), false),
        other => resolve_radius(None, other == Value::Null || values.truth(other)?),
    })
}

struct LabelWriter<'a> {
    labels: &'a mut Vec<String>,
    used: usize,
}

impl<'a> LabelWriter<'a> {
    fn new(labels: &'a mut Vec<String>) -> Self {
        Self { labels, used: 0 }
    }

    fn write(&mut self, values: Values<'_>, value: Value) -> Result<Option<u32>> {
        let index = self.used;
        if let Some(text) = self.labels.get_mut(index) {
            values.write_text(value, text)?;
            if text.is_empty() {
                return Ok(None);
            }
            if text.capacity() / 4 > text.len().max(256) {
                text.shrink_to_fit();
            }
        } else {
            let text = values.text(value)?;
            if text.is_empty() {
                return Ok(None);
            }
            self.labels.push(text);
        }
        self.used += 1;
        Ok(Some(index as u32))
    }
}

impl Drop for LabelWriter<'_> {
    fn drop(&mut self) {
        self.labels.truncate(self.used);
    }
}

fn read_properties(
    values: Values<'_>,
    props: &[EvaluatedProperty],
    kind: Element,
    node: &mut HitNode,
    focus: &mut FocusNode,
    target: &mut Target,
    cursors: &mut LabelWriter<'_>,
    tooltips: &mut LabelWriter<'_>,
    allows: &mut Vec<String>,
    embed_states: &mut Vec<super::child_document::ChildValue>,
) -> Result<f64> {
    let control = &mut target.control;
    let mut z = 0.;
    let mut has_background = false;
    let mut border_width = 0.;
    let mut shadow = 0.;
    let mut has_effects = false;
    let mut dims = control.kind != Kind::Field
        && !matches!(
            kind,
            Element::Toggle | Element::Slider | Element::StepSlider | Element::Segments | Element::ColorPicker
                | Element::Chart | Element::ChartPreview | Element::ChartLegend
        );
    let color = |value| Color::named(values, value).map(|name| name.is_some());
    for p in props {
        let v = p.value;
        match p.key {
            17 => has_background = color(v)?,
            19 => {
                target.corner_radius = values
                    .double(v)
                    .filter(|n| n.is_finite())
                    .map(|n| {
                        n.clamp(
                            -crate::layout::style::COORDINATE,
                            crate::layout::style::COORDINATE,
                        )
                    })
                    .unwrap_or(0.);
            }
            21 => border_width = values.double(v).filter(|n| n.is_finite()).unwrap_or(0.),
            22 => {
                node.invisible = values
                    .double(v)
                    .filter(|n| n.is_finite())
                    .map(|n| n.clamp(0., 1.))
                    .unwrap_or(1.)
                    <= 0.;
            }
            23 => shadow = values.double(v).filter(|n| n.is_finite()).unwrap_or(0.),
            35 => control.tap = p.action.is_some(),
            36 => control.change = p.action.is_some(),
            37 => control.binding = p.binding.is_some(),
            41 => node.hidden = values.truth(v)?,
            42 => {
                let clip = values.truth(v)?;
                node.clips = clip;
                node.escapes_frame &= !clip;
            }
            56 => {
                target.selectable = values.truth(v)?;
                target.select_whole = matches!(v, Value::String(s) if values.string(s)? == "all");
            }
            58 => control.disabled = values.truth(v)?,
            61 => target.on_menu = p.action,
            62 => control.tap_on_press = values.truth(v)?,
            69 => {
                focus.silent = matches!(v, Value::String(s) if values.string(s)? == "none");
                target.role_none = focus.silent;
            }
            74 => target.on_drag = p.action,
            59 | 288 => target.press_feedback |= color(v)?,
            75 | 76 | 78 | 82 | 83 | 84 | 85 | 88 | 89 | 96 | 109 | 110 | 135 | 183 | 249
            | 250 => has_effects |= v != Value::Null,
            87 => {
                has_effects |= v != Value::Null;
                target.covers |= v != Value::Null;
                target.glass_radius = read_glass_radius(values, v)?;
            }
            77 => has_effects |= values.double(v).is_some_and(|n| n.is_finite() && n > 0.),
            79 => {
                has_effects |= v != Value::Null
                    && !matches!(v, Value::String(id) if matches!(values.string(id)?, "row" | "thumb"));
            }
            80 | 86 | 90 | 91 | 92 | 251 => has_effects |= !values.text(v)?.is_empty(),
            81 => {
                target.press_feedback |= values.double(v).is_some_and(|v| v.is_finite() && v != 1.)
            }
            93 => has_effects |= values.double(v).is_some_and(|n| n.is_finite() && n != 1.),
            94 | 95 => has_effects |= values.double(v).is_some_and(|n| n.is_finite() && n != 0.),
            97 => has_effects |= values.truth(v)?,
            115 => target.hover_color = color(v)?,
            116 => dims &= !values.double(v).is_some_and(|v| v.is_finite() && v >= 1.),
            117 => control.long_press = p.action,
            177 | 178 => {
                target.state_content |= match v {
                    Value::String(id) => !values.string(id)?.is_empty(),
                    _ => !values.text(v)?.is_empty(),
                }
            }
            179 | 180 => target.state_content |= color(v)?,
            138 if p.action.is_some() => {
                if let Some(offer) = super::reveal::Offer::read(values, props)?
                    && offer.offered()
                {
                    target.reveal_edge = Some(offer.edge.unwrap_or_default());
                    target.reveal_drag = offer.drag;
                    target.reveal_sides = offer.option_sides(values)?;
                }
            }
            157 => target.on_swipe = p.action,
            160 => target.on_hover = p.action,
            161 => {
                let text = values.text(v)?;
                if text.is_empty() {
                    target.allow = None;
                } else {
                    allows.push(text);
                    target.allow = Some((allows.len() - 1) as u32);
                }
            }
            171 => target.scrub_hover = p.action.is_some(),
            176 => target.move_disabled = values.truth(v)?,
            174 => {
                z = super::swift_max(
                    -1000.,
                    super::swift_min(1000., values.double(v).unwrap_or_default()),
                )
            }
            181 => target.cursor = cursors.write(values, v)?,
            184 => target.on_drop = p.action.is_some(),
            185 => target.on_drop_hover = p.action.is_some(),
            186 => target.drop_kinds = super::drops::DropKinds::read(values, v)?,
            188 => control.vertical = values.truth(v)?,
            189 => target.tooltip = tooltips.write(values, v)?,
            200 => target.on_double_tap = p.action,
            201 => {
                node.above_natives = match v {
                    Value::Record(id) => {
                        let (keys, vals) = values.record(id)?;
                        keys.iter()
                            .zip(vals)
                            .find(|&(&key, _)| values.string(key).ok() == Some("value"))
                            .map_or(Ok(true), |(_, &val)| values.truth(val))?
                    }
                    _ => values.truth(v)?,
                };
            }
            225 => {
                let (start, end) = elastic_policy(values, v)?;
                target.scroll_policy.elastic_start = start;
                target.scroll_policy.elastic_end = end;
            }
            226 => node.hit_through = values.truth(v)?,
            227 => {
                target.scroll_policy.horizontal_only = values.truth(v)?;
                target.scroll_policy.passes_wheel =
                    matches!(v,Value::String(id) if values.string(id)?=="pass");
            }
            232 => target.on_magnify = p.action,
            233 => target.on_rotate = p.action,
            234 => target.on_press = p.action,
            235 => target.on_scroll = p.action,
            236 => target.hides_indicators = v != Value::Null && !values.truth(v)?,
            243 => target.swallows_scroll = values.truth(v)?,
            242 => target.blocks_paging = values.truth(v)?,
            238 => target.yields_to_controls = values.truth(v)?,
            239 => target.declines_focus = v != Value::Null && !values.truth(v)?,
            246 => target.scroller_insets = crate::layout::page::insets(values, v)?,
            247 => target.on_look = p.action,
            253 => {
                target.drag_threshold = values
                    .double(v)
                    .filter(|v| v.is_finite())
                    .map(|v| v.max(0.))
            }
            254 => focus.skips_tab = v != Value::Null && !values.truth(v)?,
            258 => control.mirrored = values.truth(v)?,
            259 => control.busy = values.truth(v)?,
            263 => target.on_text_action = p.action,
            266 => {
                control.delay = values
                    .double(v)
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(0., 10.))
            }
            269 => {
                if v == Value::Null {
                    target.embed_state = None;
                } else {
                    let state = super::child_document::ChildValue::read(values, v)?;
                    embed_states.push(state);
                    target.embed_state = Some((embed_states.len() - 1) as u32);
                }
            }
            278 => node.round_hit = matches!(v,Value::String(s) if values.string(s)? == "circle"),
            284 => target.checks_window = v == Value::Null || values.truth(v)?,
            287 => target.morph_radius = read_morph_radius(values, v)?,
            289 => target.hover_point = values.truth(v)?,
            291 => target.content_type = TextContentType::parse(&values.text(v)?),
            _ => (),
        }
    }
    control.mirrored = target.rtl
        && (control.mirrored
            || matches!(control.kind, Kind::Toggle | Kind::StepSlider)
            || control.kind == Kind::Slider && !control.vertical);
    target.press_feedback |= dims && !target.hover_color;
    focus.kind = control.kind;
    focus.disabled = control.disabled;
    focus.interactive = control.interactive();
    focus.hidden = node.hidden;
    target.covers |= has_background;
    node.paints_itself = match kind {
        Element::Spacer => false,
        Element::VStack
        | Element::HStack
        | Element::ZStack
        | Element::List
        | Element::HList
        | Element::Grid
        | Element::Wrap
        | Element::Fits => {
            has_background
                || border_width > 0.
                || shadow > 0.
                || has_effects
                || target.control.tap
                || target.on_double_tap.is_some()
                || target.control.long_press.is_some()
                || target.on_press.is_some()
                || target.on_drag.is_some()
                || target.on_menu.is_some()
        }
        _ => true,
    };
    Ok(z)
}

fn translation_offset(poses: &[ProjectivePose], node: &HitNode) -> (f64, f64) {
    let Some(pi) = node.pose else {
        return (0., 0.);
    };
    let Some(pose) = poses.get(pi as usize) else {
        return (0., 0.);
    };
    if pose.is_translation() {
        (pose.tx, pose.ty)
    } else {
        (0., 0.)
    }
}

fn pinned_shift_for(nodes: &[HitNode], edges: &[HitEdge], parent: u32, child: u32, offset: f64) -> f64 {
    let Some(pnode) = nodes.get(parent as usize) else {
        return 0.;
    };
    pnode
        .pinned_children
        .slice(edges)
        .into_iter()
        .flatten()
        .find(|e| e.child == child)
        .and_then(|e| e.pinned_shift).map(|s| s.screen(offset))
        .unwrap_or(0.)
}

pub(super) fn absolute_frame(
    nodes: &[HitNode],
    edges: &[HitEdge],
    poses: &[ProjectivePose],
    instance: u32,
    offset: f64,
) -> crate::model::Frame {
    let Some(node) = nodes.get(instance as usize) else {
        return crate::model::Frame::default();
    };
    let (dx, dy) = translation_offset(poses, node);
    let mut x = node.frame.x + dx;
    let mut y = node.frame.y + dy;
    let width = node.frame.width;
    let height = node.frame.height;
    let mut child = instance;
    let mut current = node.parent;
    let mut steps = nodes.len();
    while let Some(parent) = current {
        if steps == 0 {
            break;
        }
        steps -= 1;
        let Some(pnode) = nodes.get(parent as usize) else {
            break;
        };
        y += pinned_shift_for(nodes, edges, parent, child, offset);
        if !pnode.transparent {
            if let Some(scroll) = pnode.scroll_offset {
                x -= scroll.x;
                y -= scroll.y;
            }
            let (pdx, pdy) = translation_offset(poses, pnode);
            x += pnode.frame.x + pdx;
            y += pnode.frame.y + pdy;
        }
        child = parent;
        current = pnode.parent;
    }
    crate::model::Frame {
        x,
        y,
        width,
        height,
    }
}

fn skips_hit(nodes: &[HitNode], instance: u32) -> bool {
    let mut current = Some(instance);
    let mut steps = nodes.len();
    while let Some(idx) = current {
        if steps == 0 {
            return true;
        }
        steps -= 1;
        let Some(node) = nodes.get(idx as usize) else {
            return true;
        };
        if node.hit_through || node.invisible {
            return true;
        }
        current = node.parent;
    }
    false
}

fn is_descendant_of(nodes: &[HitNode], candidate: u32, ancestor: u32) -> bool {
    let mut current = nodes.get(candidate as usize).and_then(|n| n.parent);
    let mut steps = nodes.len();
    while let Some(idx) = current {
        if steps == 0 {
            return false;
        }
        steps -= 1;
        if idx == ancestor {
            return true;
        }
        current = nodes.get(idx as usize).and_then(|n| n.parent);
    }
    false
}

pub(crate) fn moves_content(page: &PageLayout, e: u32) -> bool {
    let tree = &page.layout.tree;
    let kind = tree.n(e).kind;
    tree.is_pager(e)
        || kind == Element::Fits
        || tree.is_lazy(e) && page.has_pinned_views(e)
        || page.movers.projected(e).is_some()
        || page.pose(e) != crate::display::Pose::default()
        || page.resting_cube_side(e).is_some()
        || !kind.transparent()
            && page.effects.get(&e).is_some_and(|fx| {
                fx.matrix().is_some() || fx.tilt().is_some() || fx.scroll_path().is_some()
            })
}

impl ControlPage {
    pub(crate) fn has_host_pins(&self) -> bool {
        !self.host_pins.is_empty()
    }

    pub(crate) fn keyboard_scroll(page: &mut PageLayout, horizontal: bool) -> Option<u32> {
        page.follow_page();
        let mut first = None;
        for i in 0..page.scrolls.len() {
            let e = page.scrolls[i];
            let tree = &page.layout.tree;
            if !tree.is_live(e) || (tree.n(e).kind == Element::HScroll) != horizontal || tree.is_pager(e) {
                continue;
            }
            let Some(index) = page.instance(e) else { continue };
            if first.is_none_or(|best| index < best) && scroll_position(tree, e).0.furthest > 0. && !page.is_out_of_sight(e) {
                first = Some(index);
            }
        }
        first
    }

    pub(crate) fn wheel_hit_direct(
        session: &Session<'_>,
        page: &mut PageLayout,
        point: Point,
        horizontal: bool,
        bounce: bool,
        slide: Option<crate::page::Scroll>,
    ) -> Result<Option<Option<u32>>> {
        if !page.tilts.is_empty() {
            return Ok(None);
        }
        page.follow_page();
        let instances = session.instances();
        let tree = &page.layout.tree;
        let root = page.root();
        if root == NIL || page.element(instances.len()).is_some() || page.element(0) != Some(root) {
            return Ok(None);
        }
        let values = session.values();
        struct ScrollCandidate {
            element: u32,
            non_elastic: bool,
            elastic: bool,
        }
        let mut candidates: Vec<ScrollCandidate> = Vec::new();
        for &e in &page.scrolls {
            if !tree.is_live(e) {
                return Ok(None);
            }
            let Some(index) = page.instance(e) else {
                return Ok(None);
            };
            let Some(item) = instances.get(index as usize) else {
                return Ok(None);
            };
            let kind = tree.n(e).kind;
            if page.element(index as usize) != Some(e) || kind as u8 != item.kind {
                return Ok(None);
            }
            let is_horizontal = kind == Element::HScroll;
            if is_horizontal != horizontal {
                continue;
            }
            let props = item.properties.slice(session.properties()).ok_or(Error::InvalidReference)?;
            let pager = tree.is_pager(e);
            let (mut elastic_start, mut elastic_end) = (!is_horizontal, !is_horizontal);
            for p in props {
                match p.key {
                    225 => (elastic_start, elastic_end) = elastic_policy(values, p.value)?,
                    _ => {}
                }
            }
            let (pos, _, _) = scroll_position(tree, e);
            let non_elastic = !(horizontal && pager) && pos.furthest > 0.;
            let elastic = !(horizontal && pager) && (elastic_start || elastic_end);
            if non_elastic || bounce && elastic {
                candidates.push(ScrollCandidate { element: e, non_elastic, elastic });
            }
        }
        if candidates.is_empty() {
            return Ok(Some(None));
        }
        struct Ancestor {
            element: u32,
            instance: u32,
            hidden: bool,
            clips: bool,
            non_elastic: bool,
            elastic: bool,
        }
        let mut ancestors: Vec<Ancestor> = Vec::new();
        for c in &candidates {
            let mut cur = c.element;
            let mut steps = instances.len();
            loop {
                if steps == 0 {
                    return Ok(None);
                }
                steps -= 1;
                if let Some(existing) = ancestors.iter_mut().find(|a| a.element == cur) {
                    if cur == c.element {
                        existing.non_elastic |= c.non_elastic;
                        existing.elastic |= c.elastic;
                    }
                    break;
                }
                if !tree.is_live(cur) {
                    return Ok(None);
                }
                let Some(index) = page.instance(cur) else {
                    return Ok(None);
                };
                let Some(item) = instances.get(index as usize) else {
                    return Ok(None);
                };
                let n = tree.n(cur);
                if page.element(index as usize) != Some(cur)
                    || n.kind as u8 != item.kind
                    || item.parent.map_or(index != 0, |p| p >= index || page.element(p as usize) != Some(n.parent))
                {
                    return Ok(None);
                }
                if tree.is_lazy(cur) && tree.children(cur).len() > 8 || moves_content(page, cur) {
                    return Ok(None);
                }
                let props = item.properties.slice(session.properties()).ok_or(Error::InvalidReference)?;
                let mut hidden = false;
                let mut clips = false;
                for p in props {
                    match p.key {
                        41 => hidden = values.truth(p.value)?,
                        42 => clips = values.truth(p.value)?,
                        174 => return Ok(None),
                        278 if matches!(p.value, Value::String(s) if values.string(s)? == "circle") => {
                            return Ok(None);
                        }
                        _ => {}
                    }
                }
                ancestors.push(Ancestor {
                    element: cur,
                    instance: index,
                    hidden,
                    clips,
                    non_elastic: cur == c.element && c.non_elastic,
                    elastic: cur == c.element && c.elastic,
                });
                if cur == root {
                    break;
                }
                if n.parent == NIL {
                    return Ok(None);
                }
                cur = n.parent;
            }
        }
        if candidates.len() > 1 {
            for a in &ancestors {
                let kids = tree.children(a.element);
                let branches = kids.iter().filter(|&&k| ancestors.iter().any(|x| x.element == k)).count();
                if branches > 1 {
                    for &child in kids {
                        let Some(index) = page.instance(child) else {
                            return Ok(None);
                        };
                        let Some(props) = instances
                            .get(index as usize)
                            .and_then(|item| item.properties.slice(session.properties()))
                        else {
                            return Ok(None);
                        };
                        if props.iter().any(|p| p.key == 174) {
                            return Ok(None);
                        }
                    }
                }
            }
        }
        fn walk(
            tree: &Tree,
            ancestors: &[Ancestor],
            element: u32,
            point: Point,
            careful: bool,
            elastic: bool,
            slide: Option<crate::page::Scroll>,
        ) -> Option<u32> {
            let info = ancestors.iter().find(|a| a.element == element)?;
            if info.hidden {
                return None;
            }
            let n = tree.n(element);
            let transparent = n.kind.transparent();
            let (inside, child_point, next_careful) = if transparent {
                (false, point, careful)
            } else {
                let (inside, local) = super::hit::in_frame(n.frame, point);
                let escapes = !matches!(
                    n.kind,
                    Element::List | Element::HList | Element::Scroll | Element::HScroll
                ) && !info.clips;
                if !inside && !(careful && escapes) {
                    return None;
                }
                let next = if matches!(n.kind, Element::Scroll | Element::HScroll) {
                    let off = tree.offset(element);
                    let slid = slide.filter(|slide| slide.instance == info.instance).map_or(0., |slide| slide.distance);
                    Point { x: local.x + off.x, y: local.y + off.y + slid }
                } else {
                    local
                };
                (inside, next, true)
            };
            for &child in tree.children(element).iter().rev() {
                if ancestors.iter().any(|a| a.element == child)
                    && let Some(hit) = walk(tree, ancestors, child, child_point, next_careful, elastic, slide)
                {
                    return Some(hit);
                }
            }
            if inside && if elastic { info.elastic } else { info.non_elastic } {
                return Some(info.instance);
            }
            None
        }
        for elastic in [false, true] {
            if elastic && !bounce {
                break;
            }
            if let Some(hit) = walk(tree, &ancestors, root, point, true, elastic, slide) {
                return Ok(Some(Some(hit)));
            }
        }
        Ok(Some(None))
    }

    fn restore_projected(&mut self) {
        for (index, frame, pose) in self.projected.drain(..).rev() {
            self.nodes[index].frame = frame;
            self.nodes[index].pose = pose;
            self.poses.pop();
        }
    }

    pub(crate) fn project_motion(&mut self, page: &PageLayout) {
        self.restore_projected();
        for &e in &page.movers.projected_elements {
            let Some(shown) = page.movers.projected(e) else { continue };
            let index = page.instance_of(e) as usize;
            let Some(node) = self.nodes.get_mut(index) else { continue };
            self.projected.push((index, node.frame, node.pose));
            node.frame = page.projected_frame(e);
            let [x, y] = page.pivot(e, shown.frame);
            let turn = shown.turn;
            let [sx, sy] = turn.scale;
            node.pose = Some(self.poses.len() as u32);
            let pose = crate::display::Pose { offset: turn.offset, rotation: turn.angle, scale: [1., sx, sy], flips: false };
            self.poses.push(super::pose::matrix(pose, Point { x, y }));
        }
        let matched = page.matching.projected().map(|(e, [x, y])| (e, loom_motion::element_transition::Pose {
            opacity: 1., scale: 1., offset: loom_motion::Point { x, y }, blur_own: 1., blur_radius: 0.,
        }));
        for (e, entry) in page.entrances.projected().chain(matched) {
            let index = page.instance_of(e) as usize;
            let Some(node) = self.nodes.get_mut(index) else { continue };
            self.projected.push((index, node.frame, node.pose));
            let [x, y] = page.pivot(e, node.frame);
            let pose = crate::display::Pose { offset: [entry.offset.x, entry.offset.y], rotation: 0., scale: [entry.scale, 1., 1.], flips: false };
            let mut next = super::pose::matrix(pose, Point { x, y });
            if let Some(old) = node.pose {
                let own = self.poses[old as usize];
                next.tx += (1. - entry.scale) * (x - own.center.x);
                next.ty += (1. - entry.scale) * (y - own.center.y);
                next = super::pose::compose(own, next);
            }
            node.pose = Some(self.poses.len() as u32);
            self.poses.push(next);
        }
    }

    pub fn sync(&mut self, session: &Session<'_>, page: &mut PageLayout) -> Result<()> {
        self.sync_drawn(session, page, None)
    }

    pub(crate) fn sync_drawn(&mut self, session: &Session<'_>, page: &mut PageLayout, scene: Option<&crate::display::Scene>) -> Result<()> {
        self.scale = page.layout.scale;
        let physics = scene.filter(|s| s.physics_worlds().is_some());
        self.restore_projected();
        page.follow_page();
        self.unpin();
        if physics.is_none() && (self.keeps(session, page) || self.is_untouched(session, page))
            && self.follow_scrolls(&page.layout.tree)
        {
            self.follow_paths(page);
            self.follow_values(session)?;
            self.pin_headers(session, page)?;
            self.revision = session.revision();
            self.read = Some((self.revision, page.shape()));
            self.ready = true;
            return Ok(());
        }
        self.ready = false;
        self.button_feedback = page.button_feedback;
        self.indicator = page.scrollers.style;
        self.has_text_actions = false;
        self.has_selectable_text = false;
        self.has_declines_focus = false;
        self.has_look_handlers = false;
        self.has_morph_radius = false;
        self.has_embed_state = false;
        self.read = None;
        let instances = session.instances();
        self.by_element.clear();
        self.by_element.resize(page.layout.tree.nodes.len(), NIL);
        self.nodes.clear();
        self.poses.clear();
        self.content_poses.clear();
        self.paths.clear();
        self.own_poses.clear();
        self.focus.clear();
        self.targets.clear();
        let mut cursors = LabelWriter::new(&mut self.cursors);
        let mut tooltips = LabelWriter::new(&mut self.tooltips);
        self.allows.clear();
        self.embed_states.clear();
        self.sliders.clear();
        self.choices.clear();
        self.logical.clear();
        self.edges.clear();
        self.z.clear();
        self.rows.clear();
        self.scrolls.clear();
        self.lists.clear();
        let tree = &page.layout.tree;
        if page.element(instances.len()).is_some() || page.element(0) != Some(page.root()) {
            return Err(Error::InvalidReference);
        }
        let mut swallows = false;
        let mut blocks = false;
        let mut swipes = false;
        let mut scroll_handlers = false;
        let mut reveal_rows = false;
        let mut reveal_drags = false;
        let mut has_text_actions = false;
        let mut has_selectable_text = false;
        let mut has_declines_focus = false;
        let mut has_look_handlers = false;
        let mut has_morph_radius = false;
        let mut has_embed_state = false;
        let mut hover_questions = 0u8;
        let occluder = super::links::occluder(session)?;
        let table_row_activation = match session.document().meta {
            Some(meta @ Value::Record(_)) => session.values().truth(session.values().lookup(meta, "tableRowPointerActivation")?)?,
            _ => false,
        };
        for (index, item) in instances.iter().enumerate() {
            let e = page
                .element(index)
                .filter(|e| tree.is_live(*e))
                .ok_or(Error::InvalidReference)?;
            let n = tree.n(e);
            if n.kind as u8 != item.kind
                || self.by_element[e as usize] != NIL
                || item.parent.map_or(index != 0, |p| {
                    p as usize >= index || page.element(p as usize) != Some(n.parent)
                })
            {
                return Err(Error::InvalidReference);
            }
            self.by_element[e as usize] = index as u32;
            let mut node = HitNode {
                frame: n.frame,
                parent: item.parent,
                transparent: n.kind.transparent(),
                ..Default::default()
            };
            if tree.is_lazy(e) {
                self.lists.push(e);
            }
            let mut focus = FocusNode::default();
            let mut target = Target {
                table_row_activation,
                identity: item.identity,
                rtl: n.has(bit::RTL),
                is_scroll_control: matches!(
                    n.kind,
                    Element::List | Element::HList | Element::Scroll | Element::HScroll
                ),
                is_media: n.kind == Element::Media,
                row_descends: matches!(n.kind, Element::Conditional | Element::Group | Element::Bind),
                is_picker: matches!(n.kind, Element::ColorPicker | Element::TimePicker),
                is_cursor_field: matches!(
                    n.kind,
                    Element::TextField | Element::SearchField | Element::TokenField | Element::KeyEntry
                ),
                covers: matches!(
                    n.kind,
                    Element::Media
                        | Element::ColorPicker
                        | Element::TimePicker
                        | Element::CodeField
                        | Element::KeyEntry
                ),
                ..Default::default()
            };
            target.control.kind = kind(n.kind);
            node.escapes_frame = !target.is_scroll_control;
            node.moved_child = true;
            if matches!(n.kind, Element::Scroll | Element::HScroll) {
                let horizontal = n.kind == Element::HScroll;
                target.scroll_policy.pager = tree.is_pager(e);
                target.scroll_policy.elastic_start = !horizontal;
                target.scroll_policy.elastic_end = !horizontal;
                read_scroll(tree, e, &mut node, &mut target);
                self.scrolls.push(Scrolled {
                    instance: index as u32,
                    element: e,
                    page: attached(tree, e),
                });
            }
            target.takes_press_first = matches!(
                n.kind,
                Element::ColorPicker
                    | Element::TimePicker
                    | Element::CodeField
                    | Element::KeyEntry
                    | Element::TokenField
                    | Element::SearchField
            );
            let props = item
                .properties
                .slice(session.properties())
                .ok_or(Error::InvalidReference)?;
            self.z.push(read_properties(
                session.values(),
                props,
                n.kind,
                &mut node,
                &mut focus,
                &mut target,
                &mut cursors,
                &mut tooltips,
                &mut self.allows,
                &mut self.embed_states,
            )?);
            if n.kind == Element::Scroll && let Some(style) = self.indicator {
                target.scroller_insets = style.insets(target.scroller_insets, target.insets);
                target.scroller_reach = style.reach();
            }
            if !target.control.disabled && self.button_feedback.applies(session, n.kind, props)? {
                target.press_feedback = true;
                let press = props.iter().rev().find(|p| p.key == 59).map_or(Value::Null, |p| p.value);
                target.hover_color |= self.button_feedback.hover && Color::named(session.values(), press)?.is_none();
            }
            if n.kind == Element::TokenField {
                read_scroll(tree, e, &mut node, &mut target);
                self.scrolls.push(Scrolled { instance: index as u32, element: e, page: attached(tree, e) });
            }
            target.is_shut_field = target.control.disabled
                && matches!(n.kind, Element::TextField | Element::SearchField | Element::TokenField);
            target.takes_text = n.kind == Element::Text && !target.control.disabled
                || occluder.map_or(Ok(false), |id| super::links::is_named(session.values(), props, id))?;
            target.is_text = n.kind == Element::Text;
            has_text_actions |= target.on_text_action.is_some();
            has_selectable_text |= target.is_text && target.selectable;
            target.declines_focus |= n.kind == Element::ColorPicker;
            has_declines_focus |= target.declines_focus;
            has_look_handlers |= target.on_look.is_some();
            has_morph_radius |= target.morph_radius.is_some();
            has_embed_state |= target.embed_state.is_some();
            if let Some(parent) = item.parent {
                let parent = &self.targets[parent as usize];
                target.control.busy |= parent.control.busy;
                target.mirrored_coordinates = parent.mirrored_coordinates;
            }
            let mut pose = page.pose(e);
            let effects = (!node.transparent).then(|| page.effects.get(&e)).flatten();
            if effects.is_some_and(|fx| fx.has_camera())
                && let Some([x, y, zoom]) = physics.and_then(|scene| scene.body_camera(item.identity))
                && zoom > 0.
            {
                node.content_pose = Some(self.content_poses.len() as u32);
                self.content_poses.push(super::hit::Affine {
                    a: 1. / zoom, b: 0., c: 0., d: 1. / zoom, tx: -x / zoom, ty: -y / zoom,
                });
            }
            if effects.is_some_and(|fx| fx.has_body()) && let Some(scene) = physics {
                if let Some([x, y, cos, sin]) = scene.body_pose(item.identity) {
                    pose.offset = [x, y];
                    pose.rotation = sin.atan2(cos).to_degrees();
                } else if scene.broken_body(item.identity) {
                    node.hidden = true;
                }
            }
            let own_matrix = effects.and_then(|fx| fx.matrix().map(|m| **m));
            let look = page.tilt_look(e, effects.map(std::sync::Arc::as_ref), [n.frame.width, n.frame.height], page.layout.scale.max(1.));
            if look.as_ref().is_some_and(|look| !look.is_visible) || effects.is_some_and(|fx| page.shows_back(e, fx)) {
                node.hidden = true;
            }
            let leaning = look.and_then(|look| look.matrix);
            if (pose != crate::display::Pose::default() || own_matrix.is_some() || leaning.is_some())
                && !node.transparent
            {
                node.pose = Some(self.poses.len() as u32);
                self.poses.push(super::pose::project(
                    session.values(),
                    props,
                    &target,
                    n.kind,
                    n.frame,
                    page.insets(e),
                    pose,
                    own_matrix,
                    leaning,
                )?);
            }
            let posed = node.pose;
            let own = posed.and_then(|at| self.poses.get(at as usize).copied());
            if effects.is_some_and(|fx| fx.scroll_path().is_some()) {
                let slot = self.poses.len() as u32;
                node.pose = Some(slot);
                self.paths.push(Ridden { slot, element: e, own });
                self.poses.push(super::pose::on_path(page.scroll_shift(e), n.frame, own));
            }
            if let Some(face) = page.resting_cube_side(e) {
                node.pose = Some(self.poses.len() as u32);
                self.poses.push(super::pose::cube_side(face, n.frame));
            }
            if let Some(slot) = node.pose {
                let pose = &self.poses[slot as usize];
                target.mirrored_coordinates ^= pose.xx * pose.yy < pose.xy * pose.yx;
                if node.pose != posed {
                    self.own_poses.push((slot, own));
                }
            }
            match target.control.kind {
                Kind::Toggle => {
                    target.toggled = super::tracking::current(session, props) != 0.;
                    let padding = tree.style(e).padding;
                    target.switch = Point {
                        x: (n.frame.width - padding.horizontal()).max(0.),
                        y: (n.frame.height - padding.vertical()).max(0.),
                    };
                }
                Kind::Slider => self.sliders.push(super::tracking::SliderInput::read(
                    session,
                    index as u32,
                    props,
                    &target,
                    n.frame,
                    tree.style(e).padding,
                )?),
                Kind::Segments | Kind::StepSlider => {
                    let choice = ChoiceInput::read(session, page, index as u32, e, props)?;
                    self.choices.extend(choice);
                }
                _ => (),
            }
            self.nodes.push(node);
            self.focus.push(focus);
            swallows |= target.swallows_scroll;
            blocks |= target.blocks_paging;
            swipes |= target.on_swipe.is_some();
            scroll_handlers |= target.on_scroll.is_some();
            reveal_rows |= target.reveal_sides != 0;
            reveal_drags |= target.reveal_drag;
            hover_questions |= target.hover_mask();
            self.targets.push(target);
            self.rows.push(item.row_index.unwrap_or(n.row));
        }
        drop((cursors, tooltips));
        let mut painted = Vec::new();
        for index in 0..instances.len() {
            let e = page.element(index).ok_or(Error::InvalidReference)?;
            let tree = &mut page.layout.tree;
            let element = tree.n(e).kind;
            let first = self.edges.len();
            let start = self.logical.len();
            let mut sorted = true;
            let mut last = f64::NEG_INFINITY;
            let pager = tree.is_pager(e);
            if pager || element == Element::Fits {
                let laid = tree.laid(e);
                let choice = if pager {
                    tree.selected_page(e)
                } else {
                    tree.n(e).choice as usize
                };
                for i in 0..laid.len() {
                    let child = tree.id(laid, i);
                    let id = self.instance(child, index)?;
                    if i == choice {
                        self.logical.push(id);
                    }
                    if i == choice || pager && tree.page_attached(e, child) {
                        self.edges.push(HitEdge {
                            child: id,
                            pinned_shift: None,
                        });
                    }
                }
            } else {
                for &child in tree.children(e) {
                    let id = self.instance(child, index)?;
                    self.logical.push(id);
                    self.edges.push(HitEdge {
                        child: id,
                        pinned_shift: None,
                    });
                    let z = self.z[id as usize];
                    sorted &= last <= z;
                    last = z;
                }
                if !element.transparent() && page.is_layered(e)
                    && self.logical[start..].iter().any(|&id| self.nodes[id as usize].transparent)
                {
                    page.stack_children(e, None, &mut painted);
                    self.edges.truncate(first);
                    for child in painted.drain(..) {
                        self.edges.push(HitEdge { child: self.instance(child, index)?, pinned_shift: None });
                    }
                } else if !sorted {
                    let z = &self.z;
                    self.edges[first..].sort_unstable_by(|a, b| {
                        z[a.child as usize]
                            .partial_cmp(&z[b.child as usize])
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then(a.child.cmp(&b.child))
                    });
                }
                if matches!(element, Element::List | Element::HList) {
                    self.logical[start..].sort_unstable_by_key(|&id| (self.rows[id as usize], id));
                }
            }
            self.nodes[index].children = TableRange {
                start: first as u32,
                count: (self.edges.len() - first) as u32,
            };
            self.focus[index].children = TableRange {
                start: start as u32,
                count: (self.logical.len() - start) as u32,
            };
        }
        self.order
            .rebuild(&self.focus, &self.logical, 0, None, false)
            .ok_or(Error::InvalidReference)?;
        self.revision = session.revision();
        if hover_questions & 4 != 0
            && !super::appearance::content_targets(&self.nodes, &self.edges, &mut self.targets)?
        {
            hover_questions &= !4;
        }
        if let Some(root) = self.targets.first_mut() {
            root.swallows_in_tree = swallows;
            root.blocks_paging_in_tree = blocks;
            root.has_swipe_handlers = Some(swipes || reveal_rows);
            root.has_reveal_rows = reveal_rows;
            root.has_reveal_drags = reveal_drags;
            root.has_scroll_handlers = Some(scroll_handlers);
            root.hover_questions = Some(hover_questions);
        }
        self.has_text_actions = has_text_actions;
        self.has_selectable_text = has_selectable_text;
        self.has_declines_focus = has_declines_focus;
        self.has_look_handlers = has_look_handlers;
        self.has_morph_radius = has_morph_radius;
        self.has_embed_state = has_embed_state;
        self.pin_headers(session, page)?;
        self.read = Some((session.revision(), page.shape()));
        self.ready = true;
        Ok(())
    }

    pub(crate) fn position_pins(&mut self, session: &Session<'_>, page: &PageLayout, pins: std::collections::HashMap<crate::identity::InstanceId, PinPosition>) -> Result<()> {
        if self.host_pins == pins { return Ok(()) }
        let same_keys = self.host_pins.len() == pins.len()
            && self.host_pin_edges.len() == pins.len()
            && pins.keys().all(|k| self.host_pins.contains_key(k));
        if same_keys {
            for &(id, parent, child) in &self.host_pin_edges {
                let Some(&shift) = pins.get(&id) else { continue };
                let range = self.nodes[parent as usize].pinned_children;
                let start = range.start as usize;
                let end = start + range.count as usize;
                if let Some(edge) = self.edges[start..end].iter_mut().find(|e| e.child == child) {
                    edge.pinned_shift = Some(shift);
                }
            }
            self.host_pins = pins;
            return Ok(());
        }
        self.unpin();
        self.host_pins = pins;
        self.pin_headers(session, page)
    }

    pub(crate) fn original_pin_frame(&self, session: &Session<'_>, at: u32) -> Option<crate::model::Frame> {
        let mut frame = self.translated_frame(at)?;
        let mut next = Some(at);
        while let Some(index) = next {
            let instance = session.instances().get(index as usize)?;
            frame.y -= self.host_pins.get(&instance.identity).map_or(0., |p| p.screen(self.pin_offset));
            next = instance.parent;
        }
        Some(frame)
    }

    fn pin_headers(&mut self, session: &Session<'_>, page: &PageLayout) -> Result<()> {
        for at in 0..self.lists.len() {
            let list = self.lists[at];
            let Some((views, shift)) = page.pinned_views_inline(list) else { continue };
            for &view in views.as_slice() {
                let (mut child, mut shift) = (view, Some(shift));
                while child != list {
                    self.pin(self.by_element[child as usize], shift.take().map(PinPosition::Viewport))?;
                    child = page.layout.tree.n(child).parent;
                }
            }
        }
        self.host_pin_edges.clear();
        if !self.host_pins.is_empty() {
            for (at, instance) in session.instances().iter().enumerate() {
                if let Some(&shift) = self.host_pins.get(&instance.identity) {
                    let child = at as u32;
                    let parent = self.nodes.get(child as usize).and_then(|n| n.parent).ok_or(Error::InvalidReference)?;
                    self.pin(child, Some(shift))?;
                    self.host_pin_edges.push((instance.identity, parent, child));
                }
            }
        }
        Ok(())
    }

    fn unpin(&mut self) {
        self.host_pin_edges.clear();
        while let Some((parent, index)) = self.pins.pop() {
            let node = &mut self.nodes[parent as usize];
            node.pinned_children = match node.pinned_children {
                TableRange { count: 1, .. } => TableRange::default(),
                TableRange { start, count } => TableRange { start: start + 1, count: count - 1 },
            };
            node.children.count += 1;
            let start = node.children.start as usize;
            let edges = &mut self.edges[start + index as usize..start + node.children.count as usize];
            edges[edges.len() - 1].pinned_shift = None;
            edges.rotate_right(1);
        }
    }

    pub(crate) fn keeps(&self, session: &Session<'_>, page: &PageLayout) -> bool {
        self.ready && self.button_feedback == page.button_feedback && self.indicator == page.scrollers.style && self.read == Some((session.revision(), page.shape())) && page.tilts.is_empty()
    }

    pub(crate) fn is_untouched(&self, session: &Session<'_>, page: &PageLayout) -> bool {
        page.tilts.is_empty() && self.button_feedback == page.button_feedback && self.indicator == page.scrollers.style
            && self.read.is_some_and(|(read, [serial, laid, shape])| {
            let now = session.revision();
            laid == read
                && now == read + 1
                && page.shape() == [serial, now, shape]
                && session.changed().is_some_and(<[u32]>::is_empty)
        })
    }

    #[cfg(test)]
    pub(crate) fn written(&self) -> String {
        let tree = (&self.nodes, &self.poses, &self.edges, &self.by_element);
        let focus = (&self.focus, &self.logical, self.order.items());
        let read = (&self.targets, &self.cursors, &self.tooltips, &self.allows, &self.embed_states, &self.sliders, &self.choices, &self.z, &self.rows);
        format!("{:?}", (self.revision, tree, focus, read))
    }

    fn follow_values(&mut self, session: &Session<'_>) -> Result<()> {
        let sliders = self.sliders.iter_mut().map(|s| (s.instance, &mut s.current));
        let choices = self.choices.iter_mut().map(|c| (c.instance, &mut c.current));
        for (instance, current) in sliders.chain(choices) {
            let props = session.instances()[instance as usize]
                .properties
                .slice(session.properties())
                .ok_or(Error::InvalidReference)?;
            *current = super::tracking::current(session, props);
        }
        Ok(())
    }

    fn follow_paths(&mut self, page: &PageLayout) {
        for path in &self.paths {
            let frame = page.layout.tree.n(path.element).frame;
            self.poses[path.slot as usize] = super::pose::on_path(page.scroll_shift(path.element), frame, path.own);
        }
    }

    fn follow_scrolls(&mut self, tree: &Tree) -> bool {
        self.scrolls.iter().all(|scroll| {
            let at = scroll.instance as usize;
            let (node, target) = (&mut self.nodes[at], &mut self.targets[at]);
            let insets = target.insets;
            read_scroll(tree, scroll.element, node, target);
            (self.indicator.is_none() || insets == target.insets) && scroll.page == attached(tree, scroll.element)
        })
    }

    pub fn step<'a>(
        &mut self,
        controls: &'a mut Controls,
        actions: &mut Actions,
        session: &mut Session<'_>,
        page: &mut PageLayout,
        inputs: &[TimedInput<'_>],
        mut tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
        mut press: impl FnMut(TextSpot, &Session<'_>) -> Option<TextPress>,
    ) -> Result<&'a [Change]> {
        if self.revision != session.revision() {
            return Err(Error::InvalidReference);
        }
        let reduces = self.reduces_motion;
        self.row_dirty = false;
        for target in &mut self.targets {
            if target.control.kind == Kind::Toggle {
                target.chosen = controls.kept_side(target.identity);
            }
        }
        let mut scene = self.scene().ok_or(Error::InvalidReference)?;
        let mut dirty = false;
        controls.bar_scale = page.scroller_scale();
        controls.open_rows.clear();
        controls.open_rows.extend(page.swiped_rows());
        let charts = !page.charts.is_empty();
        let has_overlays = !page.row_flights.is_empty() || page.tabs.element().is_some();
        let mut failure = None;
        let mut presses = 0..;
        controls.batch_with(&mut scene, inputs, |walk, scene, input, links, changes, keeps_focus| {
            let press_index = match input.event {
                super::batch::Input::ClickPress { .. } => presses.next(),
                _ => None,
            };
            if failure.is_some() {
                return true;
            }
            if has_overlays {
                if super::tab_press::route(page, scene, walk, input, changes) {
                    dirty = true;
                    return true;
                }
                match super::row_press::route(page, session, scene, walk, input, reduces, changes) {
                    Ok((false, changed)) => dirty |= changed,
                    Ok((true, changed)) => {
                        dirty |= changed;
                        return true;
                    }
                    Err(error) => {
                        failure = Some(error);
                        return true;
                    }
                }
            }
            if charts {
                match super::charts::route(page, session, scene, walk, input, changes) {
                    Ok(chosen) => dirty |= chosen,
                    Err(error) => {
                        failure = Some(error);
                        return true;
                    }
                }
            }
            match super::token_input::route(page, session, scene, walk, input, changes, keeps_focus) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(error) => {
                    failure = Some(error);
                    return true;
                }
            }
            links.route(&input.event, changes, |point, pressing| {
                let hit = super::links::text_at(scene, walk, point, pressing)?;
                let frame = scene.tree.nodes[hit.instance as usize].frame;
                match page.text_spot(session, hit.instance, hit.point) {
                    Ok(spot) => Some(Link {
                        text: scene.targets[hit.instance as usize].identity,
                        instance: hit.instance,
                        size: [frame.width, frame.height],
                        target: press(TextSpot { press_index, ..spot? }, session)?,
                    }),
                    Err(error) => {
                        failure = Some(error);
                        None
                    }
                }
            })
        });
        if let Some(error) = failure {
            return Err(error);
        }
        if charts {
            dirty |= super::charts::click(page, session, &scene, controls.changes_mut())?;
        }
        for index in 0..controls.changes().len() {
            if let Change::ChooseToken { instance, .. } = controls.changes()[index] {
                controls.set_focus(Some(instance));
                dirty = true;
            }
        }
        if let Some(gesture) = controls.passed_row.take()
            && let Some(row) = page.element(gesture.instance as usize)
        {
            dirty |= page.close_other_rows(row, gesture.time, reduces);
        }
        if controls.changes().is_empty() {
            self.row_dirty = dirty;
            return Ok(controls.changes());
        }
        for &change in controls.changes() {
            if let Change::Uncover { instance, .. } = change
                && let Some(input) = inputs.last()
            {
                page.uncover(session, instance, input.time)?;
            }
            if let Change::Scroll {
                instance,
                offset,
                sticks_to_bottom,
            } = change
            {
                let element = page
                    .element(instance as usize)
                    .ok_or(Error::InvalidReference)?;
                let tree = &mut page.layout.tree;
                let bottom = tree.anchors_bottom(element);
                let horizontal = tree.n(element).kind == Element::HScroll;
                let scroll = tree.own_scroll(element);
                let position = scene.targets[instance as usize].scroll;
                scroll.elastic = position.is_some_and(|s| s.clamp(offset) != offset);
                if horizontal {
                    scroll.offset.x = offset;
                } else {
                    scroll.offset.y = offset;
                    if bottom {
                        scroll.sticks_to_bottom = sticks_to_bottom;
                    }
                }
            }
        }
        let captured = controls.capture(session);
        actions.links = controls.links.opened();
        use super::batch::Input;
        let direct = inputs.iter().any(|i| matches!(i.event, Input::ClickPress { .. } | Input::Release { cancelled: false, .. } | Input::Key(_)))
            && !inputs.iter().any(|i| matches!(i.event, Input::RepeatsKey));
        actions.dispatch_input(
            session,
            &self.targets,
            controls.changes(),
            direct,
            |id, local, press| {
                if local.is_none()
                    && let Some(window) = self.drawn_frame(id)
                {
                    let frame = self.nodes[id as usize].frame;
                    return Tap {
                        local: Point {
                            x: frame.width / 2.,
                            y: frame.height / 2.,
                        },
                        window: Point {
                            x: window.x + window.width / 2.,
                            y: window.y + window.height / 2.,
                        },
                        modifiers: 0,
                    };
                }
                tap(id, local, press)
            },
        )?;
        actions.keep_sides(controls);
        session.report_tabs(page)?;
        self.row_dirty = dirty;
        if self.revision != session.revision() {
            self.ready = false;
            controls.rebind(captured, session);
        }
        Ok(controls.changes())
    }

    pub(crate) fn targets(&self) -> &[Target] {
        &self.targets
    }

    fn instance(&self, e: u32, parent: usize) -> Result<u32> {
        self.by_element
            .get(e as usize)
            .copied()
            .filter(|&i| i != NIL && i as usize > parent)
            .ok_or(Error::InvalidReference)
    }

    pub fn pin_row(&mut self, row: u32, shift: f64) -> Result<()> {
        if !self.ready || !shift.is_finite() {
            return Err(Error::InvalidReference);
        }
        self.pin(row, Some(PinPosition::Viewport(shift)))
    }

    fn pin(&mut self, child: u32, shift: Option<PinPosition>) -> Result<()> {
        let parent = self.nodes.get(child as usize).and_then(|n| n.parent).ok_or(Error::InvalidReference)?;
        let node = &mut self.nodes[parent as usize];
        if node.pinned_children.slice(&self.edges).is_some_and(|edges| edges.iter().any(|e| e.child == child)) {
            return Ok(());
        }
        let start = node.children.start as usize;
        let end = start + node.children.count as usize;
        let edges = &mut self.edges[start..end];
        let index = edges.iter().position(|e| e.child == child).ok_or(Error::InvalidReference)?;
        edges[index].pinned_shift = shift;
        edges[index..].rotate_left(1);
        node.children.count -= 1;
        node.pinned_children.start = (end - 1) as u32;
        node.pinned_children.count += 1;
        self.pins.push((parent, index as u32));
        Ok(())
    }

    pub fn scene(&mut self) -> Option<Scene<'_>> {
        self.ready.then_some(Scene {
            tree: HitTree {
                pin_offset: self.pin_offset,
                nodes: &mut self.nodes,
                edges: &self.edges,
                poses: &self.poses,
                lazy: &[],
                offsets: &[],
                grid_starts: &[],
                row_edges: &[],
                content_poses: &self.content_poses,
            },
            targets: &mut self.targets,
            sliders: &mut self.sliders,
            choices: &self.choices,
            scale: self.scale.max(1.),
            focus_order: self.order.items(),
            focus_left_out: self.order.left_out(),
            root: 0,
        })
    }

    pub fn takes_click(&mut self, point: Point, paints_background: bool) -> bool {
        let Some(scene) = self.scene() else {
            return paints_background;
        };
        let mut walk = super::hit::HitWalk::default();
        walk.takes_click(&scene, point, paints_background)
    }

    pub fn foreground_hit(&mut self, point: Point) -> bool {
        self.foreground_in(0, point, false)
    }

    pub(crate) fn foreground_in(&mut self, root: u32, mut point: Point, local: bool) -> bool {
        if local {
            let Some(node) = self.nodes.get(root as usize) else { return false };
            point.x += node.frame.x;
            point.y += node.frame.y;
        }
        if !self.ready {
            return false;
        }
        let tree = HitTree {
            pin_offset: self.pin_offset,
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &self.content_poses,
        };
        let mut walk = super::hit::HitWalk::default();
        walk.foreground_hit(&tree, root, point, |i| tree.nodes[i as usize].above_natives)
    }

    pub fn foreground_hit_where(
        &mut self,
        point: Point,
        is_raised: impl Fn(u32) -> bool,
    ) -> bool {
        let Some(scene) = self.scene() else {
            return false;
        };
        let mut walk = super::hit::HitWalk::default();
        walk.foreground_hit(&scene.tree, scene.root, point, is_raised)
    }

    pub fn painted_hit(&mut self, root: u32, point: Point) -> bool {
        let Some(scene) = self.scene() else {
            return false;
        };
        let mut walk = super::hit::HitWalk::default();
        walk.painted_hit(&scene.tree, root, point)
    }

    pub fn hides_native(&self, instance: u32, is_raised: impl Fn(u32) -> bool) -> bool {
        let possible = self.nodes.iter().any(|n| n.above_natives);
        let mut cover = super::hit::NativeCover::new(possible);
        for index in 0..self.nodes.len() as u32 {
            let hidden = cover.hides(&self.nodes, &self.targets, index, &is_raised);
            if index == instance {
                return hidden;
            }
        }
        false
    }

    pub fn cursor_name(&self, instance: u32) -> &str {
        self.targets
            .get(instance as usize)
            .and_then(|t| t.cursor)
            .and_then(|i| self.cursors.get(i as usize))
            .map_or("", String::as_str)
    }

    pub fn cursor_at(&mut self, point: Point, button_pointer: bool) -> Option<&str> {
        if !self.ready {
            return None;
        }
        let possible = self.nodes.iter().any(|n| n.above_natives);
        let mut cover = super::hit::NativeCover::new(possible);
        let mut field: Option<u32> = None;
        let mut shaped: Option<(u32, Point)> = None;
        let mut walk = super::hit::HitWalk::default();
        let tree = HitTree {
            pin_offset: self.pin_offset,
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &self.content_poses,
        };
        let targets = &self.targets;
        let cursors = &self.cursors;
        walk.first(&tree, 0, point, |hit| {
            if cover.hides(tree.nodes, targets, hit.instance, |_| true) {
                return false;
            }
            let Some(t) = targets.get(hit.instance as usize) else {
                return false;
            };
            if t.is_cursor_field && !t.control.disabled {
                field = Some(hit.instance);
                return true;
            }
            if shaped.is_none() {
                let cursor = t
                    .cursor
                    .and_then(|i| cursors.get(i as usize))
                    .map_or("", String::as_str);
                let shape = super::hover::Shape {
                    kind: t.control.kind,
                    cursor,
                    interactive: t.control.interactive(),
                    disabled: t.control.disabled,
                    tap: t.control.tap,
                    role: if t.role_none { "none" } else { "" },
                };
                if shape.belongs(button_pointer) {
                    shaped = Some((hit.instance, hit.point));
                }
            }
            false
        });
        drop(tree);
        if let Some(i) = field {
            return (!self.targets[i as usize].control.busy).then_some(super::hover::BEAM);
        }
        if let Some((i, local)) = shaped {
            let t = self.targets[i as usize];
            if t.control.busy {
                return None;
            }
            let over_step = ChoiceInput::find(&self.choices, i).is_some_and(|c| c.over_step(local));
            let cursor = t
                .cursor
                .and_then(|idx| self.cursors.get(idx as usize))
                .map_or("", String::as_str);
            let shape = super::hover::Shape {
                kind: t.control.kind,
                cursor,
                interactive: t.control.interactive(),
                disabled: t.control.disabled,
                tap: t.control.tap,
                role: if t.role_none { "none" } else { "" },
            };
            return shape.name(|| over_step);
        }
        None
    }

    pub fn cursor_kind_at(&mut self, point: Point, button_pointer: bool) -> Option<u32> {
        self.cursor_at(point, button_pointer)
            .map(super::hover::cursor_kind)
    }

    pub fn tooltip_text(&self, instance: u32) -> &str {
        self.targets
            .get(instance as usize)
            .and_then(|t| t.tooltip)
            .and_then(|i| self.tooltips.get(i as usize))
            .map_or("", String::as_str)
    }

    pub(crate) fn translated_frame(&self, instance: u32) -> Option<crate::model::Frame> {
        let mut current = instance;
        for _ in 0..self.nodes.len() {
            let node = self.nodes.get(current as usize)?;
            if node.plugin_pose || node.content_pose.is_some() {
                return None;
            }
            if let Some(i) = node.pose {
                if !self.poses.get(i as usize)?.is_translation() {
                    return None;
                }
            }
            let Some(parent) = node.parent else { return Some(self.absolute_frame(instance)) };
            current = parent;
        }
        None
    }

    fn absolute_frame(&self, instance: u32) -> crate::model::Frame {
        absolute_frame(&self.nodes, &self.edges, &self.poses, instance, self.pin_offset)
    }

    fn posed(&self, node: &HitNode, frame: crate::model::Frame) -> crate::model::Frame {
        match node.pose.and_then(|pose| self.poses.get(pose as usize)) {
            Some(pose) => pose.bounds(frame),
            None => frame,
        }
    }

    pub fn drawn_frame(&self, instance: u32) -> Option<crate::model::Frame> {
        self.slid_frame(instance, None)
    }

    pub fn slid_frame(&self, instance: u32, slide: Option<crate::page::Scroll>) -> Option<Frame> {
        self.slid_part(instance, self.nodes.get(instance as usize)?.frame, slide)
    }

    pub(crate) fn inset_scroll_frame(&self, instance: u32, slide: Option<crate::page::Scroll>, top: f64, bottom: f64) -> Option<Frame> {
        let mut frame = self.nodes.get(instance as usize)?.frame;
        frame.y += top;
        frame.height -= top + bottom;
        if frame.height <= 0. { return None }
        self.slid_part(instance, frame, slide)
    }

    pub(crate) fn unposed_frame(&self, instance: u32) -> Option<Frame> {
        self.placed(instance, self.nodes.get(instance as usize)?.frame, None, None, |_, frame| frame)
    }

    pub fn inspected_frame(&self, instance: u32) -> Option<crate::model::Frame> {
        self.inspected_frame_in(instance, None)
    }

    pub fn inspected_frame_in(&self, instance: u32, container: Option<u32>) -> Option<crate::model::Frame> {
        let own = |slot| self.own_poses.binary_search_by_key(&slot, |pose| pose.0);
        self.placed(instance, self.nodes.get(instance as usize)?.frame, None, container, |node, frame| {
            match node.pose.map(own) {
                Some(Ok(at)) => self.own_poses[at].1.map_or(frame, |pose| pose.bounds(frame)),
                _ => self.posed(node, frame),
            }
        })
    }

    fn drawn_part(&self, instance: u32, part: Frame) -> Option<Frame> {
        self.slid_part(instance, part, None)
    }

    fn slid_part(&self, instance: u32, part: Frame, slide: Option<crate::page::Scroll>) -> Option<Frame> {
        self.placed(instance, part, slide, None, |node, frame| self.posed(node, frame))
    }

    fn placed(
        &self,
        instance: u32,
        part: Frame,
        slide: Option<crate::page::Scroll>,
        container: Option<u32>,
        posed: impl Fn(&HitNode, Frame) -> Frame,
    ) -> Option<Frame> {
        let mut frame = posed(self.nodes.get(instance as usize)?, part);
        let mut child = instance;
        while let Some(parent) = self.nodes[child as usize].parent {
            let node = self.nodes.get(parent as usize)?;
            frame.y += pinned_shift_for(&self.nodes, &self.edges, parent, child, self.pin_offset);
            if !node.transparent {
                let scroll = node.scroll_offset.unwrap_or_default();
                let slid = slide.filter(|slide| slide.instance == parent).map_or(0., |slide| slide.distance);
                if Some(parent) == container {
                    frame.x -= scroll.x;
                    frame.y -= scroll.y;
                    break;
                }
                frame.x += node.frame.x - scroll.x;
                frame.y += node.frame.y - scroll.y - slid;
                frame = posed(node, frame);
            }
            child = parent;
        }
        Some(frame)
    }

    pub(crate) fn reveal_steps(&self, instance: u32, part: Option<Frame>) -> Vec<(u32, f64)> {
        let mut steps = Vec::new();
        let Some(node) = self.nodes.get(instance as usize) else { return steps };
        let own = part.map_or(node.frame, |part| Frame { x: node.frame.x + part.x, y: node.frame.y + part.y, ..part });
        let mut frame = self.posed(node, own);
        let mut child = instance;
        while let Some(parent) = self.nodes[child as usize].parent {
            let Some(node) = self.nodes.get(parent as usize) else { break };
            frame.y += pinned_shift_for(&self.nodes, &self.edges, parent, child, self.pin_offset);
            if !node.transparent {
                let offset = node.scroll_offset.unwrap_or_default();
                frame.x -= offset.x;
                frame.y -= offset.y;
                if let Some(target) = self.targets.get(parent as usize)
                    && let Some(mut scroll) = target.scroll
                {
                    let before = scroll.value;
                    scroll.move_by(scroll.step_to(frame, node.frame, target.insets));
                    let distance = scroll.value - before;
                    if scroll.horizontal {
                        frame.x -= distance;
                    } else {
                        frame.y -= distance;
                    }
                    steps.push((parent, distance));
                }
                frame.x += node.frame.x;
                frame.y += node.frame.y;
                frame = self.posed(node, frame);
            }
            child = parent;
        }
        steps
    }

    pub(crate) fn spoken_frame(
        &self,
        instance: u32,
        identity: crate::identity::InstanceId,
        slide: (u32, f64),
        viewport: crate::model::Frame,
        clipped: bool,
    ) -> Option<crate::model::Frame> {
        let index = if self.targets.get(instance as usize).is_some_and(|t| t.identity == identity) {
            instance
        } else {
            self.targets.iter().position(|t| t.identity == identity)? as u32
        };
        let mut frame = self.drawn_frame(index)?;
        let mut visible = frame;
        let mut parent = self.nodes.get(index as usize)?.parent;
        while let Some(id) = parent {
            let node = self.nodes.get(id as usize)?;
            if node.hidden || node.invisible {
                return None;
            }
            if id == slide.0 {
                frame.y -= slide.1;
                visible.y -= slide.1;
            }
            if clipped && (node.scroll_offset.is_some() || node.clips && !node.transparent) {
                visible = super::popover::clipped_anchor(visible, self.drawn_frame(id)?)?;
            }
            parent = node.parent;
        }
        if clipped { super::popover::clipped_anchor(visible, viewport) } else { Some(frame) }
    }

    pub(crate) fn told_frame(&self, instance: u32, part: Option<Frame>, area: Frame) -> Option<(Frame, Option<Frame>)> {
        let own = self.nodes.get(instance as usize)?.frame;
        let frame = self.told_place(instance)?.bounds(part.map_or(own, |part| Frame { x: own.x + part.x, y: own.y + part.y, ..part }));
        let mut visible = super::popover::clipped_anchor(frame, area);
        let mut parent = self.nodes[instance as usize].parent;
        while let Some(id) = parent {
            let node = self.nodes.get(id as usize)?;
            if node.scroll_offset.is_some() || node.clips && !node.transparent {
                let around = self.told_place(id)?.bounds(node.frame);
                visible = visible.and_then(|visible| super::popover::clipped_anchor(visible, around));
            }
            parent = node.parent;
        }
        Some((frame, visible))
    }

    fn told_place(&self, instance: u32) -> Option<Affine> {
        let pose = |node: &HitNode| node.pose.and_then(|pose| self.poses.get(pose as usize)).map_or(Affine::moved(0., 0.), |pose| pose.flat());
        let mut place = pose(self.nodes.get(instance as usize)?);
        let mut child = instance;
        while let Some(parent) = self.nodes[child as usize].parent {
            let node = self.nodes.get(parent as usize)?;
            place = place.then(Affine::moved(0., pinned_shift_for(&self.nodes, &self.edges, parent, child, self.pin_offset)));
            if !node.transparent {
                let scroll = node.scroll_offset.unwrap_or_default();
                place = place.then(Affine::moved(node.frame.x - scroll.x, node.frame.y - scroll.y)).then(pose(node));
            }
            child = parent;
        }
        Some(place)
    }

    pub fn tap_at(&self, instance: u32, local: Option<Point>) -> Option<Tap> {
        let frame = self.nodes.get(instance as usize)?.frame;
        let local = local.unwrap_or(Point { x: frame.width / 2., y: frame.height / 2. });
        let point = Affine::moved(frame.x + local.x, frame.y + local.y).then(self.told_place(instance)?);
        let window = Point { x: point.tx, y: point.ty };
        Some(Tap { local, window, modifiers: 0 })
    }

    pub fn answers(&self, instance: u32) -> bool {
        self.targets
            .get(instance as usize)
            .is_some_and(|target| target.control.interactive())
    }

    pub(crate) fn visible_popover_anchor(&self, instance: u32, viewport: Frame, slide: Option<crate::page::Scroll>) -> Option<Frame> {
        let mut child = instance;
        while let Some(parent) = self.nodes.get(child as usize)?.parent {
            if !self.focus.get(parent as usize)?.children.slice(&self.logical)?.contains(&child) {
                return None;
            }
            child = parent;
        }
        if !self.is_visible_instance(instance) {
            return None;
        }
        super::popover::visible_anchor(&self.nodes, instance, viewport, |id| self.slid_frame(id, slide).unwrap_or_default())
    }

    pub fn popover_anchor(&self, instance: u32, inside: Option<Frame>, viewport: Frame) -> Option<Frame> {
        let anchor = self.visible_popover_anchor(instance, viewport, None)?;
        match inside {
            Some(inside) => {
                let frame = self.nodes[instance as usize].frame;
                let part = Frame { x: frame.x + inside.x, y: frame.y + inside.y, ..inside };
                super::popover::clipped_anchor(self.drawn_part(instance, part)?, anchor)
            }
            None => Some(anchor),
        }
    }

    fn is_visible_instance(&self, instance: u32) -> bool {
        let mut current = Some(instance);
        let mut steps = self.nodes.len();
        while let Some(index) = current {
            if steps == 0 {
                return false;
            }
            steps -= 1;
            let Some(node) = self.nodes.get(index as usize) else {
                return false;
            };
            if node.hidden || node.invisible {
                return false;
            }
            current = node.parent;
        }
        true
    }

    pub fn takes_drops(&self) -> bool {
        self.targets
            .iter()
            .any(|target| target.on_drop || target.on_drop_hover)
    }

    pub fn drop_target(&mut self, point: Point, accepts: impl Fn(&Target) -> bool) -> Option<u32> {
        let possible = self.nodes.iter().any(|n| n.above_natives);
        let mut cover = super::hit::NativeCover::new(possible);
        let scene = self.scene()?;
        let (tree, targets) = (&scene.tree, &*scene.targets);
        let mut walk = super::hit::HitWalk::default();
        let hit = walk.first(tree, scene.root, point, |hit| {
            !cover.hides(tree.nodes, targets, hit.instance, |_| true)
                && targets.get(hit.instance as usize).is_some_and(&accepts)
        })?;
        let target = targets.get(hit.instance as usize)?;
        (!target.control.busy).then_some(hit.instance)
    }

    pub fn drop_chain(
        &self,
        from: Option<u32>,
        kinds: super::drops::DropKinds,
    ) -> Vec<crate::identity::InstanceId> {
        super::drops::chain(&self.nodes, &self.targets, from, kinds)
    }

    pub fn drop_shield(
        &self,
        bounds: crate::model::Frame,
        is_raised: impl Fn(u32) -> bool,
    ) -> Option<super::drops::DropShield> {
        let mut plan = super::drops::DropShieldPlan::default();
        let mut shown = vec![0];
        while let Some(index) = shown.pop() {
            let node = self.nodes.get(index as usize)?;
            let target = self.targets.get(index as usize)?;
            if node.hidden {
                continue;
            }
            if node.above_natives && super::drops::is_shielded(node, target, is_raised(index)) {
                plan.cover(self.absolute_frame(index), target.drop_kinds);
            }
            for range in [node.pinned_children, node.children] {
                let edges = range.slice(&self.edges)?;
                shown.extend(
                    edges
                        .iter()
                        .map(|edge| edge.child)
                        .filter(|&child| child > index),
                );
            }
        }
        plan.shield(bounds)
    }

    fn tooltip_hit_index(&mut self, point: Point) -> Option<u32> {
        if !self.ready {
            return None;
        }
        let mut walk = super::hit::HitWalk::default();
        let tree = HitTree {
            pin_offset: self.pin_offset,
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &self.content_poses,
        };
        let targets = &self.targets;
        let hit = walk.first(&tree, 0, point, |hit| {
            targets
                .get(hit.instance as usize)
                .is_some_and(|t| t.tooltip.is_some())
        })?;
        let target = self.targets.get(hit.instance as usize)?;
        (!target.control.busy).then_some(hit.instance)
    }

    pub fn tooltip_at(&mut self, point: Point) -> Option<&str> {
        let index = self.tooltip_hit_index(point)?;
        let text = self.tooltip_text(index);
        (!text.is_empty()).then_some(text)
    }

    pub fn tooltip_target_at(
        &mut self,
        point: Point,
    ) -> Option<(crate::identity::InstanceId, crate::model::Frame)> {
        let index = self.tooltip_hit_index(point)?;
        let target = self.targets.get(index as usize)?;
        Some((target.identity, self.absolute_frame(index)))
    }

    fn find(&self, identity: crate::identity::InstanceId) -> Option<u32> {
        self.targets
            .iter()
            .position(|t| t.identity == identity)
            .map(|index| index as u32)
    }

    pub fn is_over(&mut self, identity: crate::identity::InstanceId, point: Point) -> bool {
        let Some((index, scene)) = self.find(identity).zip(self.scene()) else {
            return false;
        };
        let size = scene.tree.nodes[index as usize].frame;
        super::hit::HitWalk::default()
            .point_inside(&scene.tree, scene.root, index, point)
            .is_some_and(|p| (0.0..size.width).contains(&p.x) && (0.0..size.height).contains(&p.y))
    }

    pub fn tooltip_for_identity(
        &self,
        identity: crate::identity::InstanceId,
    ) -> Option<(&str, crate::model::Frame)> {
        let index = self.find(identity)?;
        if !self.is_visible_instance(index) {
            return None;
        }
        let text = self.tooltip_text(index);
        (!text.is_empty()).then_some((text, self.absolute_frame(index)))
    }

    pub fn tooltip_regions(&self, clip: crate::model::Frame) -> Vec<super::tooltip::TooltipRegion> {
        self.slid_tooltip_regions(clip, None)
    }

    pub fn slid_tooltip_regions(&self, clip: crate::model::Frame, slide: Option<(u32, f64)>) -> Vec<super::tooltip::TooltipRegion> {
        fn intersect(a: crate::model::Frame, b: crate::model::Frame) -> crate::model::Frame {
            let x0 = a.x.max(b.x);
            let y0 = a.y.max(b.y);
            let x1 = (a.x + a.width).min(b.x + b.width);
            let y1 = (a.y + a.height).min(b.y + b.height);
            crate::model::Frame {
                x: x0,
                y: y0,
                width: (x1 - x0).max(0.),
                height: (y1 - y0).max(0.),
            }
        }
        let mut found = Vec::new();
        if !self.ready || self.nodes.is_empty() {
            return found;
        }
        let mut stack = vec![(0u32, Point { x: 0., y: 0. }, clip, 0.)];
        let mut budget = self.nodes.len().saturating_mul(4).max(16);
        while let Some((index, origin, cur_clip, pinned_dy)) = stack.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(node) = self.nodes.get(index as usize) else {
                continue;
            };
            if node.hidden || node.invisible {
                continue;
            }
            let Some(target) = self.targets.get(index as usize) else {
                continue;
            };
            let (child_origin, child_clip) = if node.transparent {
                (
                    Point {
                        x: origin.x,
                        y: origin.y + pinned_dy,
                    },
                    cur_clip,
                )
            } else {
                let (dx, dy) = translation_offset(&self.poses, node);
                let drawn = crate::model::Frame {
                    x: origin.x + node.frame.x + dx,
                    y: origin.y + node.frame.y + dy + pinned_dy,
                    width: node.frame.width,
                    height: node.frame.height,
                };
                let visible = intersect(drawn, cur_clip);
                let on_screen = super::tooltip::is_visible_on_screen(visible);
                if !on_screen && !node.escapes_frame {
                    continue;
                }
                if on_screen {
                    let text = self.tooltip_text(index);
                    if !text.is_empty() {
                        found.push(super::tooltip::TooltipRegion {
                            rect: visible,
                            text: text.to_owned(),
                        });
                    }
                }
                let mut scroll = node.scroll_offset.unwrap_or_default();
                if let Some((_, distance)) = slide.filter(|(instance, _)| *instance == index) {
                    scroll.y += distance;
                }
                let next_origin = Point {
                    x: drawn.x - scroll.x,
                    y: drawn.y - scroll.y,
                };
                let next_clip = if target.is_scroll_control || node.clips {
                    visible
                } else {
                    cur_clip
                };
                (next_origin, next_clip)
            };
            for range in [node.pinned_children, node.children] {
                if let Some(edges) = range.slice(&self.edges) {
                    for edge in edges.iter().rev() {
                        stack.push((
                            edge.child,
                            child_origin,
                            child_clip,
                            edge.pinned_shift.map_or(0., |s| s.screen(self.pin_offset)),
                        ));
                    }
                }
            }
        }
        found
    }

    pub fn has_text_actions(&self) -> bool {
        self.ready && self.has_text_actions
    }

    pub(crate) fn text_action_handler_for_instance(
        &self,
        instance: u32,
    ) -> Option<super::text_actions::TextActionHandler> {
        let mut current = Some(instance);
        let mut steps = self.nodes.len();
        while let Some(idx) = current {
            if steps == 0 {
                return None;
            }
            steps -= 1;
            let target = self.targets.get(idx as usize)?;
            if let Some(action) = target.on_text_action {
                return Some(super::text_actions::TextActionHandler {
                    owner: target.identity,
                    owner_instance: idx,
                    action,
                });
            }
            current = self.nodes.get(idx as usize)?.parent;
        }
        None
    }

    pub fn text_action_handler(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<super::text_actions::TextActionHandler> {
        if !self.ready || !self.has_text_actions {
            return None;
        }
        let index = self.targets.iter().position(|t| t.identity == id)?;
        self.text_action_handler_for_instance(index as u32)
    }

    pub(crate) fn text_action_target_state(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<(bool, bool, super::text_actions::TextActionHandler)> {
        if !self.ready || !self.has_text_actions {
            return None;
        }
        let (index, target) = self
            .targets
            .iter()
            .enumerate()
            .find(|(_, t)| t.identity == id)?;
        let handler = self.text_action_handler_for_instance(index as u32)?;
        Some((target.control.disabled, target.control.busy, handler))
    }

    pub fn text_action_target_at(
        &mut self,
        point: Point,
    ) -> Option<super::text_actions::TextActionTarget> {
        fn has_handler(nodes: &[HitNode], targets: &[Target], instance: u32) -> bool {
            let mut current = Some(instance);
            let mut steps = nodes.len();
            while let Some(idx) = current {
                if steps == 0 {
                    return false;
                }
                steps -= 1;
                if targets
                    .get(idx as usize)
                    .is_some_and(|t| t.on_text_action.is_some())
                {
                    return true;
                }
                current = nodes.get(idx as usize).and_then(|n| n.parent);
            }
            false
        }
        if !self.ready || !self.has_text_actions {
            return None;
        }
        let mut walk = super::hit::HitWalk::default();
        let tree = HitTree {
            pin_offset: self.pin_offset,
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &self.content_poses,
        };
        let targets = &self.targets;
        let hit = walk.first(&tree, 0, point, |hit| {
            if skips_hit(tree.nodes, hit.instance) {
                return false;
            }
            let Some(t) = targets.get(hit.instance as usize) else {
                return false;
            };
            if t.takes_text && !t.is_text {
                return true;
            }
            t.is_text
                && !t.control.disabled
                && !t.control.busy
                && has_handler(tree.nodes, targets, hit.instance)
        })?;
        drop(tree);
        let target = self.targets.get(hit.instance as usize)?;
        if !target.is_text || target.control.disabled || target.control.busy {
            return None;
        }
        let handler = self.text_action_handler_for_instance(hit.instance)?;
        Some(super::text_actions::TextActionTarget {
            target: target.identity,
            instance: hit.instance,
            local: hit.point,
            owner: handler.owner,
            owner_instance: handler.owner_instance,
            action: handler.action,
        })
    }

    pub fn allow_for_identity(&self, id: crate::identity::InstanceId) -> Option<&str> {
        if !self.ready {
            return None;
        }
        let target = self.targets.iter().find(|t| t.identity == id)?;
        let pattern = target
            .allow
            .and_then(|i| self.allows.get(i as usize))
            .map_or("", String::as_str);
        (!pattern.is_empty()).then_some(pattern)
    }

    pub fn sync_field_allow(
        &self,
        id: crate::identity::InstanceId,
        edit: &mut super::field::TextEdit,
    ) -> bool {
        let next = self.allow_for_identity(id).unwrap_or("");
        if edit.allow == next {
            return false;
        }
        edit.allow.clear();
        edit.allow.push_str(next);
        true
    }

    pub fn content_type_for_identity(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<TextContentType> {
        if !self.ready {
            return None;
        }
        self.targets
            .iter()
            .find(|t| t.identity == id)
            .and_then(|t| t.content_type)
    }

    pub fn has_morph_radius(&self) -> bool {
        self.ready && self.has_morph_radius
    }

    pub fn has_embed_state(&self) -> bool {
        self.ready && self.has_embed_state
    }

    pub fn embed_state(&self, instance: u32) -> Option<&super::child_document::ChildValue> {
        if !self.ready {
            return None;
        }
        let index = self.targets.get(instance as usize)?.embed_state?;
        self.embed_states.get(index as usize)
    }

    pub fn embed_state_for_identity(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<&super::child_document::ChildValue> {
        if !self.ready {
            return None;
        }
        let index = self.targets.iter().find(|t| t.identity == id)?.embed_state?;
        self.embed_states.get(index as usize)
    }

    pub fn morph_radius_for_identity(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<MorphRadius> {
        if !self.ready {
            return None;
        }
        self.targets
            .iter()
            .find(|t| t.identity == id)
            .and_then(|t| t.morph_radius)
    }

    pub fn morph_corner_radius_for_identity(
        &self,
        id: crate::identity::InstanceId,
        layer_radius: f64,
    ) -> Option<f64> {
        if !self.ready {
            return None;
        }
        let index = self.find(id)?;
        let target = self.targets.get(index as usize)?;
        let frame = self.nodes.get(index as usize)?.frame;
        Some(target.morph_corner_radius(layer_radius, frame.width, frame.height))
    }

    pub fn has_selectable_text(&self) -> bool {
        self.ready && self.has_selectable_text
    }

    pub fn selectable_for_identity(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<TextSelectionMode> {
        if !self.ready {
            return None;
        }
        let target = self.targets.iter().find(|t| t.identity == id)?;
        if !target.is_text || !target.selectable {
            return None;
        }
        Some(if target.select_whole {
            TextSelectionMode::Whole
        } else {
            TextSelectionMode::Standard
        })
    }

    pub(crate) fn with_hit_poses<T>(&mut self, page: &PageLayout, transforms: &[(u32, [f64; 9])], query: impl FnOnce(&Scene<'_>) -> T) -> Option<T> {
        let start = self.poses.len();
        let mut saved = Vec::with_capacity(transforms.len() + page.row_flights.len());
        for &(at, [xx, xy, xw, yx, yy, yw, tx, ty, tw]) in transforms {
            let Some(node) = self.nodes.get_mut(at as usize) else { continue };
            let f = node.frame;
            let center = Point { x: f.x + f.width * 0.5, y: f.y + f.height * 0.5 };
            saved.push((at, node.pose, node.plugin_pose));
            node.pose = Some(self.poses.len() as u32);
            node.plugin_pose = true;
            self.poses.push(ProjectivePose { center, xx, xy, xw, yx, yy, yw, tx, ty, tw });
        }
        for row in &page.row_flights {
            let at = page.instance_of(row.element());
            let Some(node) = self.nodes.get_mut(at as usize) else { continue };
            let shift = crate::display::Pose { offset: [row.offset(), 0.], ..Default::default() };
            let pose = super::pose::matrix(shift, Point::default());
            let shown = node.pose.map_or(pose, |index| super::pose::compose(self.poses[index as usize], pose));
            saved.push((at, node.pose, node.plugin_pose));
            node.pose = Some(self.poses.len() as u32);
            self.poses.push(shown);
        }
        let result = self.scene().as_ref().map(query);
        self.poses.truncate(start);
        for (at, pose, plugin) in saved.into_iter().rev() {
            let node = &mut self.nodes[at as usize];
            node.pose = pose;
            node.plugin_pose = plugin;
        }
        result
    }

    pub fn selectable_text_at(&mut self, point: Point) -> Option<SelectableTextTarget> {
        if !self.ready || !self.has_selectable_text {
            return None;
        }
        let mut walk = super::hit::HitWalk::default();
        let tree = HitTree {
            pin_offset: self.pin_offset,
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &self.content_poses,
        };
        let targets = &self.targets;
        let hit = walk.first(&tree, 0, point, |hit| {
            if skips_hit(tree.nodes, hit.instance) {
                return false;
            }
            let Some(t) = targets.get(hit.instance as usize) else {
                return false;
            };
            if (t.takes_text && !t.is_text) || (t.control.interactive() && !t.is_text) {
                return true;
            }
            t.is_text && t.selectable && !t.control.disabled && !t.control.busy
        })?;
        drop(tree);
        let target = self.targets.get(hit.instance as usize)?;
        if !target.is_text || !target.selectable || target.control.disabled || target.control.busy {
            return None;
        }
        Some(SelectableTextTarget {
            target: target.identity,
            instance: hit.instance,
            local: hit.point,
            select_whole: target.select_whole,
        })
    }

    pub fn has_declines_focus(&self) -> bool {
        self.ready && self.has_declines_focus
    }

    pub fn declines_focus_for_identity(&self, id: crate::identity::InstanceId) -> bool {
        self.ready
            && self
                .targets
                .iter()
                .find(|t| t.identity == id)
                .is_some_and(|t| t.declines_focus)
    }

    pub fn declines_focus_at(&mut self, point: Point) -> bool {
        if !self.ready || !self.has_declines_focus {
            return false;
        }
        self.scene().is_some_and(|scene| {
            scene.declines_focus_at(&mut super::hit::HitWalk::default(), point)
        })
    }

    fn is_movable_row_instance(&self, instance: u32, depth: usize) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(target) = self.targets.get(instance as usize) else {
            return false;
        };
        if target.move_disabled {
            return false;
        }
        let Some(children) = self
            .focus
            .get(instance as usize)
            .and_then(|f| f.children.slice(&self.logical))
        else {
            return true;
        };
        for &child in children {
            let Some(child_target) = self.targets.get(child as usize) else {
                return false;
            };
            if child_target.row_descends {
                if !self.is_movable_row_instance(child, depth - 1) {
                    return false;
                }
            } else if child_target.move_disabled {
                return false;
            }
        }
        true
    }

    pub fn move_disabled_for_identity(&self, id: crate::identity::InstanceId) -> bool {
        self.ready
            && self
                .targets
                .iter()
                .find(|t| t.identity == id)
                .is_some_and(|t| t.move_disabled)
    }

    pub fn is_movable_row_for_identity(&self, id: crate::identity::InstanceId) -> bool {
        if !self.ready {
            return false;
        }
        let Some(index) = self.targets.iter().position(|t| t.identity == id) else {
            return false;
        };
        self.is_movable_row_instance(index as u32, self.nodes.len().max(1))
    }

    pub fn movable_range_for_loop(
        &self,
        loop_id: crate::identity::InstanceId,
        index: usize,
        reach: usize,
    ) -> Option<std::ops::RangeInclusive<usize>> {
        if !self.ready {
            return None;
        }
        let loop_idx = self.targets.iter().position(|t| t.identity == loop_id)?;
        let rows = self.focus.get(loop_idx)?.children.slice(&self.logical)?;
        let depth = self.nodes.len().max(1);
        super::reorder::movable_range(index, rows.len(), reach, None, |i| {
            rows.get(i)
                .map(|&row| self.is_movable_row_instance(row, depth))
        })
    }

    pub fn has_look_handlers(&self) -> bool {
        self.ready && self.has_look_handlers
    }

    pub fn look_handler_for_identity(&self, id: crate::identity::InstanceId) -> Option<ActionId> {
        if !self.ready || !self.has_look_handlers {
            return None;
        }
        let target = self.targets.iter().find(|t| t.identity == id)?;
        if target.control.disabled || target.control.busy {
            return None;
        }
        target.on_look
    }

    pub(crate) fn look_target_state(
        &self,
        id: crate::identity::InstanceId,
    ) -> Option<(u32, bool, bool, ActionId)> {
        if !self.ready || !self.has_look_handlers {
            return None;
        }
        let (index, target) = self
            .targets
            .iter()
            .enumerate()
            .find(|(_, t)| t.identity == id)?;
        let action = target.on_look?;
        Some((index as u32, target.control.disabled, target.control.busy, action))
    }

    pub fn look_target_at(&mut self, point: Point) -> Option<LookTarget> {
        if !self.ready || !self.has_look_handlers {
            return None;
        }
        let mut walk = super::hit::HitWalk::default();
        let tree = HitTree {
            pin_offset: self.pin_offset,
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &self.content_poses,
        };
        let targets = &self.targets;
        let hit = walk.first(&tree, 0, point, |hit| {
            if skips_hit(tree.nodes, hit.instance) {
                return false;
            }
            targets
                .get(hit.instance as usize)
                .is_some_and(|t| t.on_look.is_some() && !t.control.disabled && !t.control.busy)
        })?;
        let top = walk.first(&tree, 0, point, |h| {
            if skips_hit(tree.nodes, h.instance) {
                return false;
            }
            h.instance == hit.instance
                || is_descendant_of(tree.nodes, h.instance, hit.instance)
                || targets
                    .get(h.instance as usize)
                    .is_some_and(|t| t.is_pointer_control())
        });
        let blocked = top.is_some_and(|h| {
            h.instance != hit.instance && !is_descendant_of(tree.nodes, h.instance, hit.instance)
        });
        drop(tree);
        if blocked {
            return None;
        }
        let target = self.targets.get(hit.instance as usize)?;
        let action = target.on_look?;
        Some(LookTarget {
            target: target.identity,
            instance: hit.instance,
            local: hit.point,
            action,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        binary::DecodeProfile,
        controls::actions::Actions,
        controls::batch::{Change, Controls, Input, TimedInput},
        document::decode,
        layout::{
            box_model::Size,
            engine::TextAnswer,
            page::{TextHost, TextItem},
        },
        model::{Frame, Trust},
    };

    struct Measure;

    impl TextHost for Measure {
        fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer {
                size: Size {
                    width: item.text.len() as f64 * 8.,
                    height: 16.,
                },
                reusable: true,
            }
        }

        fn image(&mut self, _: &str) -> Size {
            Size {
                width: 16.,
                height: 16.,
            }
        }
    }

    fn input(event: Input<'_>) -> TimedInput<'_> {
        TimedInput { time: 1., event }
    }

    fn release(point: Point) -> TimedInput<'static> {
        input(Input::Release {
            point,
            window_local: None,
            cancelled: false,
        })
    }

    #[test]
    fn released_row_button_dispatches_only_its_own_option() {
        use crate::controls::{hit::HitWalk, reveal::Gesture, wheel::Phase};
        let bytes: Vec<_> = include_str!("../../tests/fixtures/display-swipes.txt")
            .trim()
            .as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect();
        let mut session =
            Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let size = Size {
            width: 420.,
            height: 700.,
        };
        session.show(&mut page, &mut Measure, size).unwrap();
        let mut view = ControlPage {
            reduces_motion: true,
            ..Default::default()
        };
        view.sync(&session, &mut page).unwrap();
        let scene = view.scene().unwrap();
        let instance = scene
            .targets
            .iter()
            .position(|t| t.reveal_edge.is_some())
            .unwrap() as u32;
        let identity = scene.targets[instance as usize].identity;
        let start = Gesture {
            instance,
            identity,
            rtl: false,
            phase: Phase::Began,
            direction: -1.,
            translation: 0.,
            time: 0.,
        };
        assert!(page.track_row(start, &session, &mut Measure, false, true).unwrap().0);
        let (row, layout) = page.row_flights[0].controls();
        row.buttons.tracking = false;
        row.run.motion.settle(
            row.run.motion.parameters().open_distance(),
            0.,
            false,
            false,
        );
        let header = layout.header(&row.run.motion);
        let origin = HitWalk::default()
            .local_point(&scene.tree, scene.root, instance, Point::default())
            .unwrap();
        let point = Point {
            x: header.strip.min_x() + header.distance * 0.5 - origin.x,
            y: layout.size.height * 0.5 - origin.y,
        };
        let away = Point {
            x: 1. - origin.x,
            y: point.y,
        };
        let mut controls = Controls::default();
        let mut actions = Actions::default();
        let mut step = |page: &mut PageLayout, batch: &[TimedInput<'_>]| {
            let changes = view
                .step(
                    &mut controls,
                    &mut actions,
                    &mut session,
                    page,
                    batch,
                    |_, _, _| unreachable!(),
                    |_, _| None,
                )
                .unwrap();
            assert!(view.row_dirty);
            changes.to_vec()
        };
        assert_eq!(
            step(&mut page, &[input(Input::ClickPress { point, clicks: 1 })]),
            [Change::Consumed]
        );
        assert_eq!(page.row_flights[0].controls().0.highlighted, Some(0));
        assert_eq!(
            step(
                &mut page,
                &[input(Input::MovePress {
                    point: away,
                    threshold: 1.
                })]
            ),
            [Change::Consumed]
        );
        assert_eq!(page.row_flights[0].controls().0.highlighted, None);
        assert_eq!(
            step(
                &mut page,
                &[
                    input(Input::MovePress {
                        point,
                        threshold: 1.
                    }),
                    input(Input::CancelPress)
                ]
            ),
            [Change::Consumed, Change::Consumed]
        );
        assert_eq!(page.row_flights[0].controls().0.buttons.pressed, None);
        let changes = step(&mut page, &[input(Input::Press { point }), release(point)]);
        assert!(
            matches!(changes.as_slice(), [Change::Consumed, Change::RevealOption(c), Change::Consumed] if c.identity == identity)
        );
    }

    #[test]
    fn focus_alone_adds_and_clears_the_final_stroke() {
        let bytes = include_bytes!("../../../../Tests/Fixtures/format/format.v6.loomb");
        let session =
            Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        use crate::display::{Display, Grid, Stage, Step};
        let mut view = ControlPage::default();
        let size = Size {
            width: 400.,
            height: 700.,
        };
        page.layout(&session, &mut Measure, size).unwrap();
        view.sync(&session, &mut page).unwrap();
        let scene = view.scene().unwrap();
        assert_eq!(scene.focus_order.len(), 2);
        let row = scene.focus_order[0];
        let mut display = Display::default();
        let stage = Stage::at(0.);
        let grid = Grid::default();
        page.display_at(stage, size, grid, &mut display);
        page.focus_outline(&session, Some(row), &mut view).unwrap();
        assert!(page.display_at(stage, size, grid, &mut display));
        let drawing = display.drawing().unwrap();
        assert_eq!(drawing.body() + 1, drawing.commands.len());
        let last = drawing.commands.last().unwrap();
        assert_eq!(last.instance, row);
        assert!(matches!(&last.step, Step::Border { stroke, .. } if stroke.width == 2.));
        page.focus_outline(&session, Some(row), &mut view).unwrap();
        assert!(!page.display_at(stage, size, grid, &mut display));
        page.focus_outline(&session, None, &mut view).unwrap();
        assert!(page.display_at(stage, size, grid, &mut display));
        assert!(display.drawing().is_none());
    }

    #[test]
    fn traversal_and_pointer_reach_the_same_row_across_a_flush() {
        let bytes = include_bytes!("../../../../Tests/Fixtures/format/format.v6.loomb");
        let mut session =
            Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let mut controls = Controls::default();
        let mut view = ControlPage::default();
        let size = Size {
            width: 400.,
            height: 700.,
        };
        page.layout(&session, &mut Measure, size).unwrap();
        view.sync(&session, &mut page).unwrap();
        let scene = view.scene().unwrap();
        assert_eq!(scene.focus_order.len(), 2);
        let row = scene.focus_order[0];
        let mut index = Some(row);
        let mut point = Point { x: 1., y: 1. };
        while let Some(i) = index {
            let n = scene.tree.nodes[i as usize];
            if !n.transparent {
                point.x += n.frame.x;
                point.y += n.frame.y;
            }
            index = n.parent;
        }
        let changes = view
            .step(
                &mut controls,
                &mut Actions::default(),
                &mut session,
                &mut page,
                &[
                    input(Input::Traverse { forward: true }),
                    input(Input::Press { point }),
                    release(point),
                ],
                |_, _, _| unreachable!(),
                |_, _| None,
            )
            .unwrap();
        assert_eq!(
            changes,
            &[
                Change::Focus(Some(row)),
                Change::PressLook(Some(row)),
                Change::PressLook(None),
                Change::Activate {
                    instance: row,
                    local: Some(Point { x: 1., y: 1. })
                }
            ]
        );
        assert!(view.scene().is_none());
        page.layout(&session, &mut Measure, size).unwrap();
        view.sync(&session, &mut page).unwrap();
        let mut scene = view.scene().unwrap();
        let row = scene.focus_order[0];
        assert_eq!(
            controls.batch(&mut scene, &[input(Input::Key("return"))]),
            &[Change::Activate {
                instance: row,
                local: None
            }]
        );
    }

    #[test]
    fn scroll_then_tap_in_one_batch_hits_the_newly_exposed_row() {
        let mut view = ControlPage {
            ready: true,
            ..Default::default()
        };
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 40.,
        };
        view.nodes.push(HitNode {
            frame,
            children: TableRange { start: 0, count: 2 },
            scroll_offset: Some(Point::default()),
            ..Default::default()
        });
        view.targets.push(Target {
            scroll: Some(ScrollPosition {
                value: 0.,
                furthest: 40.,
                viewport: 40.,
                page_length: 16.,
                horizontal: false,
                sticks_to_bottom: false,
            }),
            ..Default::default()
        });
        for i in 1..=2 {
            view.nodes.push(HitNode {
                parent: Some(0),
                frame: Frame {
                    y: (i - 1) as f64 * 40.,
                    ..frame
                },
                ..Default::default()
            });
            view.edges.push(HitEdge {
                child: i,
                pinned_shift: None,
            });
            let mut target = Target::default();
            target.control.tap = true;
            view.targets.push(target);
        }
        let point = Point { x: 10., y: 10. };
        let mut controls = Controls::default();
        let mut scene = view.scene().unwrap();
        let changes = controls.batch(
            &mut scene,
            &[
                input(Input::ScrollBy {
                    instance: 0,
                    distance: 45.,
                }),
                input(Input::Press { point }),
                release(point),
            ],
        );
        assert_eq!(
            changes,
            &[
                Change::Scroll {
                    instance: 0,
                    offset: 40.,
                    sticks_to_bottom: true
                },
                Change::Activate {
                    instance: 2,
                    local: Some(point)
                }
            ]
        );
    }

    #[test]
    fn menu_uses_local_and_root_coordinates_and_half_open_segment_slots() {
        let mut view = ControlPage {
            ready: true,
            ..Default::default()
        };
        let frame = Frame {
            x: 80.,
            y: 30.,
            width: 60.,
            height: 20.,
        };
        let action = crate::model::ActionId(1);
        let mut t = Target {
            on_menu: Some(action),
            ..Default::default()
        };
        t.control.kind = Kind::Segments;
        view.nodes.push(HitNode {
            frame,
            ..Default::default()
        });
        view.targets.push(t);
        let mut controls = Controls::default();
        let mut scene = view.scene().unwrap();
        let slots = [10., 20.].map(|x| Frame {
            x,
            y: 0.,
            width: 10.,
            height: 10.,
        });
        for (x, segment) in [
            (109., None),
            (110., Some(0)),
            (119., Some(0)),
            (120., Some(1)),
            (129., Some(1)),
            (130., None),
        ] {
            let point = Point { x, y: 45. };
            let events = [input(Input::ContextMenu {
                point,
                segments: Some((0, x - 100., &slots)),
            })];
            assert_eq!(
                controls.batch(&mut scene, &events),
                &[Change::ContextMenu {
                    instance: 0,
                    action,
                    local: Point { x: x - 80., y: 15. },
                    window: point,
                    segment
                }]
            );
        }
        scene.targets[0].control.kind = Kind::Other;
        let point = Point { x: 112., y: 37. };
        let events = [input(Input::ContextMenu {
            point,
            segments: None,
        })];
        assert_eq!(
            controls.batch(&mut scene, &events),
            &[Change::ContextMenu {
                instance: 0,
                action,
                local: Point { x: 32., y: 7. },
                window: point,
                segment: None
            }]
        );
        scene.targets[0].control.busy = true;
        assert!(controls.batch(&mut scene, &events).is_empty());
        scene.targets[0].control.busy = false;
        scene.targets[0].control.disabled = true;
        assert!(controls.batch(&mut scene, &events).is_empty());
    }

    #[test]
    fn clocked_scroll_glide_updates_hit_offsets_and_stops_at_the_edge() {
        use super::super::stretch::{Motion, Policy};
        let mut page = ControlPage {
            ready: true,
            ..Default::default()
        };
        page.nodes.push(HitNode {
            frame: Frame {
                x: 0.,
                y: 0.,
                width: 120.,
                height: 50.,
            },
            ..Default::default()
        });
        page.targets.push(Target {
            scroll: Some(ScrollPosition {
                value: 0.,
                furthest: 250.,
                viewport: 50.,
                page_length: 26.,
                horizontal: false,
                sticks_to_bottom: false,
            }),
            scroll_policy: Policy {
                elastic_start: true,
                elastic_end: true,
                ..Default::default()
            },
            ..Default::default()
        });
        let mut scene = page.scene().unwrap();
        let mut controls = Controls::default();
        let scroll = |time, motion| TimedInput {
            time,
            event: Input::ScrollMotion {
                instance: 0,
                motion,
                bounces: true,
            },
        };
        let events = [
            scroll(1., Motion::Pull(-50.)),
            scroll(1.01, Motion::Glide(3000.)),
            scroll(1.05, Motion::Frame),
        ];
        let changes = controls.batch(&mut scene, &events);
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes[0],
            Change::Scroll {
                instance: 0,
                offset: 50.,
                sticks_to_bottom: false
            }
        );
        let y = scene.tree.nodes[0].scroll_offset.unwrap().y;
        assert!(y > 50.);
        assert_eq!(scene.targets[0].scroll.unwrap().value, y);
        assert_eq!(controls.settling().collect::<Vec<_>>(), [0]);
        let changes = controls.batch(&mut scene, &[scroll(20., Motion::Frame)]);
        assert_eq!(
            changes,
            &[Change::Scroll {
                instance: 0,
                offset: 250.,
                sticks_to_bottom: true
            }]
        );
        assert_eq!(controls.settling().count(), 0);
        controls.batch(
            &mut scene,
            &[scroll(21., Motion::Glide(-300.)), input(Input::Detached(0))],
        );
        assert_eq!(controls.settling().count(), 0);
    }

    #[test]
    fn text_content_type_parse_and_as_str_match_swift() {
        for (raw, expected) in [
            ("username", TextContentType::Username),
            ("password", TextContentType::Password),
            ("oneTimeCode", TextContentType::OneTimeCode),
        ] {
            assert_eq!(TextContentType::parse(raw), Some(expected));
            assert_eq!(expected.as_str(), raw);
        }
        for invalid in ["", "Password", "USERNAME", "onetimecode", "email", "tel"] {
            assert_eq!(TextContentType::parse(invalid), None);
        }
    }

    #[test]
    fn control_labels_reuse_current_entries_and_discard_the_rest() {
        use crate::{binary::Constants, model::StringId, values::Arena};
        let mut arena = Arena::default();
        let next = arena.push_text("next 🐈").unwrap();
        let empty = arena.push_text("").unwrap();
        let constants = Constants::default();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let mut labels = vec![
            "old text here".to_owned(),
            "old label".to_owned(),
            "gone".to_owned(),
        ];
        let storage = labels[0].as_ptr();
        {
            let mut writer = LabelWriter::new(&mut labels);
            assert_eq!(writer.write(values, empty), Ok(None));
            assert_eq!(writer.write(values, next), Ok(Some(0)));
            assert_eq!(writer.write(values, Value::Null), Ok(None));
            assert_eq!(writer.write(values, Value::Int(42)), Ok(Some(1)));
        }
        assert_eq!(labels, ["next 🐈", "42"]);
        assert_eq!(labels[0].as_ptr(), storage);
        {
            let mut writer = LabelWriter::new(&mut labels);
            assert_eq!(writer.write(values, Value::Bool(true)), Ok(Some(0)));
            assert!(
                writer
                    .write(values, Value::String(StringId(u32::MAX)))
                    .is_err()
            );
        }
        assert_eq!(labels, ["true"]);
        drop(LabelWriter::new(&mut labels));
        assert!(labels.is_empty());
        {
            let mut writer = LabelWriter::new(&mut labels);
            assert_eq!(writer.write(values, empty), Ok(None));
            assert_eq!(writer.write(values, next), Ok(Some(0)));
        }
        assert_eq!(labels, ["next 🐈"]);
    }

    #[test]
    fn selectable_property_truthiness_and_whole_mode_match_swift() {
        use crate::{binary::Constants, values::Arena};
        let mut arena = Arena::default();
        let s_all = arena.push_text("all").unwrap();
        let s_other = arena.push_text("other").unwrap();
        let s_empty = arena.push_text("").unwrap();
        let constants = Constants::default();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let cases = [
            (Value::Bool(true), true, false),
            (Value::Bool(false), false, false),
            (Value::Null, false, false),
            (s_all, true, true),
            (s_other, true, false),
            (s_empty, false, false),
        ];
        for (value, want_selectable, want_whole) in cases {
            let prop = EvaluatedProperty {
                key: 56,
                value,
                action: None,
                binding: None,
            };
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            read_properties(
                values,
                &[prop],
                Element::Text,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(target.selectable, want_selectable);
            assert_eq!(target.select_whole, want_whole);
        }
    }

    #[test]
    fn takes_focus_property_declines_only_non_null_falsy_values() {
        use crate::{binary::Constants, values::Arena};
        let mut arena = Arena::default();
        let s_empty = arena.push_text("").unwrap();
        let s_yes = arena.push_text("yes").unwrap();
        let constants = Constants::default();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let cases = [
            (Value::Null, false),
            (Value::Bool(true), false),
            (Value::Bool(false), true),
            (Value::Int(0), true),
            (Value::Int(1), false),
            (s_empty, true),
            (s_yes, false),
        ];
        for (value, expected) in cases {
            let prop = EvaluatedProperty {
                key: 239,
                value,
                action: None,
                binding: None,
            };
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            read_properties(
                values,
                &[prop],
                Element::Rect,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(target.declines_focus, expected);
        }
    }

    #[test]
    fn move_disabled_property_matches_swift_truthiness() {
        use crate::{binary::Constants, values::Arena};
        let mut arena = Arena::default();
        let s_empty = arena.push_text("").unwrap();
        let s_fixed = arena.push_text("fixed").unwrap();
        let constants = Constants::default();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let cases = [
            (Value::Bool(true), true),
            (Value::Bool(false), false),
            (Value::Null, false),
            (Value::Int(1), true),
            (Value::Int(0), false),
            (s_empty, false),
            (s_fixed, true),
        ];
        for (value, expected) in cases {
            let prop = EvaluatedProperty {
                key: 176,
                value,
                action: None,
                binding: None,
            };
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            read_properties(
                values,
                &[prop],
                Element::Text,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(target.move_disabled, expected);
        }
    }

    #[test]
    fn on_look_property_stores_action_id() {
        use crate::{binary::Constants, values::Arena};
        let arena = Arena::default();
        let constants = Constants::default();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        for action in [Some(ActionId(7)), None] {
            let prop = EvaluatedProperty {
                key: 247,
                value: Value::Null,
                action,
                binding: None,
            };
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            read_properties(
                values,
                &[prop],
                Element::Rect,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(target.on_look, action);
        }
    }

    #[test]
    fn morph_radius_property_and_corner_radius_rules_match_swift() {
        use crate::{binary::Constants, values::Arena};
        let constants = Constants::default();
        let mut arena = Arena::default();
        let s_empty = arena.push_text("").unwrap();
        let s_text = arena.push_text("12").unwrap();
        let mut key_id = |text: &str| match arena.push_text(text).unwrap() {
            Value::String(id) => id,
            _ => unreachable!(),
        };
        let k_mat = key_id("material");
        let k_radius = key_id("radius");
        let k_corner = key_id("cornerRadius");
        let s_glass = arena.push_text("glass").unwrap();
        let s_menu = arena.push_text("menu").unwrap();
        let glass_r20 = arena
            .record(&constants, &[k_mat, k_radius], &[s_glass, Value::Double(20.0)])
            .unwrap();
        let glass_cr24 = arena
            .record(&constants, &[k_mat, k_corner], &[s_glass, Value::Int(24)])
            .unwrap();
        let glass_both = arena
            .record(
                &constants,
                &[k_mat, k_radius, k_corner],
                &[s_glass, Value::Double(10.0), Value::Double(24.0)],
            )
            .unwrap();
        let glass_default = arena.record(&constants, &[k_mat], &[s_glass]).unwrap();
        let glass_zero = arena
            .record(&constants, &[k_mat, k_radius], &[s_glass, Value::Int(0)])
            .unwrap();
        let menu_r20 = arena
            .record(&constants, &[k_mat, k_radius], &[s_menu, Value::Double(20.0)])
            .unwrap();
        let glass_null_radius = arena
            .record(
                &constants,
                &[k_mat, k_radius, k_corner],
                &[s_glass, Value::Null, Value::Double(18.0)],
            )
            .unwrap();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };

        let parse_cases = [
            (Value::Null, Some(MorphRadius::Auto)),
            (Value::Bool(true), Some(MorphRadius::Auto)),
            (Value::Bool(false), None),
            (Value::Int(0), Some(MorphRadius::Fixed(0.0))),
            (Value::Int(12), Some(MorphRadius::Fixed(12.0))),
            (Value::Int(-5), Some(MorphRadius::Fixed(0.0))),
            (Value::Double(12.5), Some(MorphRadius::Fixed(12.5))),
            (Value::Double(-3.5), Some(MorphRadius::Fixed(0.0))),
            (Value::Double(f64::NAN), Some(MorphRadius::Fixed(0.0))),
            (Value::Double(f64::NEG_INFINITY), Some(MorphRadius::Fixed(0.0))),
            (Value::Double(f64::INFINITY), Some(MorphRadius::Fixed(f64::INFINITY))),
            (s_empty, None),
            (s_text, Some(MorphRadius::Auto)),
        ];
        for (value, expected) in parse_cases {
            let prop = EvaluatedProperty {
                key: 287,
                value,
                action: None,
                binding: None,
            };
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            read_properties(
                values,
                &[prop],
                Element::Rect,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(target.morph_radius, expected, "value={value:?}");
        }

        let read_target = |props: &[EvaluatedProperty]| {
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            read_properties(
                values,
                props,
                Element::Rect,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .unwrap();
            target
        };
        let prop = |key, value| EvaluatedProperty {
            key,
            value,
            action: None,
            binding: None,
        };

        let none_target = read_target(&[prop(19, Value::Double(14.0)), prop(287, Value::Bool(false))]);
        assert_eq!(none_target.morph_corner_radius(7.0, 100.0, 60.0), 7.0);

        let fixed_target = read_target(&[prop(287, Value::Double(12.5))]);
        assert_eq!(fixed_target.morph_corner_radius(4.0, 100.0, 60.0), 12.5);
        assert_eq!(fixed_target.morph_corner_radius(4.0, 20.0, 16.0), 8.0);
        assert_eq!(fixed_target.morph_corner_radius(4.0, -10.0, 16.0), 0.0);

        let inf_target = read_target(&[prop(287, Value::Double(f64::INFINITY))]);
        assert_eq!(inf_target.morph_corner_radius(4.0, 40.0, 20.0), 10.0);

        let zero_fixed = read_target(&[prop(19, Value::Double(14.0)), prop(287, Value::Int(0))]);
        assert_eq!(zero_fixed.morph_corner_radius(8.0, 100.0, 60.0), 0.0);

        let auto_layer = read_target(&[
            prop(19, Value::Double(14.0)),
            prop(87, glass_r20),
            prop(287, Value::Null),
        ]);
        assert_eq!(auto_layer.morph_corner_radius(9.0, 100.0, 60.0), 9.0);
        assert_eq!(auto_layer.morph_corner_radius(0.0, 100.0, 60.0), 14.0);
        assert_eq!(auto_layer.morph_corner_radius(0.0, 24.0, 20.0), 10.0);

        let auto_glass_r20 = read_target(&[prop(87, glass_r20), prop(287, Value::Bool(true))]);
        assert_eq!(auto_glass_r20.morph_corner_radius(0.0, 100.0, 60.0), 20.0);
        assert_eq!(auto_glass_r20.morph_corner_radius(0.0, 30.0, 40.0), 15.0);

        let auto_glass_cr24 = read_target(&[prop(87, glass_cr24), prop(287, Value::Bool(true))]);
        assert_eq!(auto_glass_cr24.morph_corner_radius(0.0, 100.0, 60.0), 24.0);

        let auto_glass_both = read_target(&[prop(87, glass_both), prop(287, Value::Bool(true))]);
        assert_eq!(auto_glass_both.morph_corner_radius(0.0, 100.0, 60.0), 10.0);

        let auto_glass_default = read_target(&[prop(87, glass_default), prop(287, Value::Bool(true))]);
        assert_eq!(auto_glass_default.morph_corner_radius(0.0, 100.0, 60.0), 16.0);

        let auto_glass_zero = read_target(&[prop(87, glass_zero), prop(287, Value::Bool(true))]);
        assert_eq!(auto_glass_zero.morph_corner_radius(0.0, 100.0, 60.0), 0.0);

        let auto_glass_null = read_target(&[prop(87, glass_null_radius), prop(287, Value::Bool(true))]);
        assert_eq!(auto_glass_null.morph_corner_radius(0.0, 100.0, 60.0), 18.0);

        let auto_menu = read_target(&[prop(87, menu_r20), prop(287, Value::Bool(true))]);
        assert_eq!(auto_menu.morph_corner_radius(0.0, 100.0, 60.0), 0.0);
        assert_eq!(auto_menu.glass_radius, None);

        let overwritten = read_target(&[
            prop(87, glass_r20),
            prop(87, menu_r20),
            prop(287, Value::Bool(true)),
        ]);
        assert_eq!(overwritten.morph_corner_radius(0.0, 100.0, 60.0), 0.0);
    }

    #[test]
    fn embed_state_property_reads_values_and_handles_null() {
        use super::super::child_document::ChildValue;
        use crate::{binary::Constants, values::Arena};

        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut key_id = |text: &str| match arena.push_text(text).unwrap() {
            Value::String(id) => id,
            _ => unreachable!(),
        };
        let k_title = key_id("title");
        let k_count = key_id("count");
        let k_flag = key_id("flag");
        let s_card = arena.push_text("Wallet").unwrap();
        let state_rec = arena
            .record(
                &constants,
                &[k_title, k_count, k_flag],
                &[s_card, Value::Int(3), Value::Bool(false)],
            )
            .unwrap();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let prop = |key, value| EvaluatedProperty {
            key,
            value,
            action: None,
            binding: None,
        };
        let read_state = |props: &[EvaluatedProperty]| {
            let mut node = HitNode::default();
            let mut focus = FocusNode::default();
            let mut target = Target::default();
            let mut states = Vec::new();
            read_properties(
                values,
                props,
                Element::Media,
                &mut node,
                &mut focus,
                &mut target,
                &mut LabelWriter::new(&mut Vec::new()),
                &mut LabelWriter::new(&mut Vec::new()),
                &mut Vec::new(),
                &mut states,
            )
            .unwrap();
            target.embed_state.and_then(|i| states.get(i as usize).cloned())
        };

        assert_eq!(read_state(&[]), None);
        assert_eq!(read_state(&[prop(269, Value::Null)]), None);
        assert_eq!(
            read_state(&[prop(269, state_rec), prop(269, Value::Null)]),
            None
        );
        assert_eq!(
            read_state(&[prop(269, state_rec)]),
            Some(ChildValue::Record(vec![
                ("count".to_owned(), ChildValue::Int(3)),
                ("flag".to_owned(), ChildValue::Bool(false)),
                ("title".to_owned(), ChildValue::String("Wallet".to_owned())),
            ]))
        );
    }
}
