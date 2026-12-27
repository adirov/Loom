use super::{
    Point,
    actions::{Actions, Tap},
    batch::{Change, Controls, Scene, Target, TimedInput},
    choice::ChoiceInput,
    hit::{HitEdge, HitNode, HitTree, ProjectivePose},
    keyboard::{FocusNode, FocusOrder},
    links::Link,
    scroll::ScrollPosition,
    widgets::Kind,
};
use crate::{
    layout::{
        page::{PageLayout, TextSpot},
        tree::{Kind as Element, NIL, Tree, bit},
    },
    model::{TableRange, Value},
    session::{EvaluatedProperty, Session},
    values::{Error, Result, Values},
};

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
    nodes: Vec<HitNode>,
    poses: Vec<ProjectivePose>,
    revision: u64,
    targets: Vec<Target>,
    cursors: Vec<String>,
    tooltips: Vec<String>,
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
    read: Option<(u64, [u64; 3])>,
    scrolls: Vec<Scrolled>,
    paths: Vec<Ridden>,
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
    let frame = tree.n(e).frame;
    let horizontal = tree.n(e).kind == Element::HScroll;
    let offset = tree.offset(e);
    node.scroll_offset = Some(Point {
        x: offset.x,
        y: offset.y,
    });
    let viewport = if horizontal { frame.width } else { frame.height };
    let insets = if horizontal {
        [0.; 2]
    } else {
        tree.scroll(e)
            .map_or([0.; 2], |s| [s.inset_top, s.inset_bottom])
    };
    target.insets = insets;
    target.scroll = Some(ScrollPosition {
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
    });
}

fn read_properties(
    values: Values<'_>,
    props: &[EvaluatedProperty],
    kind: Element,
    node: &mut HitNode,
    focus: &mut FocusNode,
    target: &mut Target,
    cursors: &mut Vec<String>,
    tooltips: &mut Vec<String>,
) -> Result<f64> {
    let control = &mut target.control;
    let mut z = 0.;
    let mut has_background = false;
    let mut border_width = 0.;
    let mut shadow = 0.;
    let mut has_effects = false;
    let color = |value| -> Result<bool> {
        Ok(
            matches!(value,Value::String(id) if crate::builtins::color::Color::parse(values.string(id)?).is_some()),
        )
    };
    for p in props {
        let v = p.value;
        match p.key {
            17 => {
                has_background = match v {
                    Value::Null => false,
                    Value::String(id) => !values.string(id)?.is_empty(),
                    _ => true,
                };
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
            97 | 164 | 182 => has_effects |= values.truth(v)?,
            115 => target.hover_color = color(v)?,
            116 => {
                target.press_feedback |= values.double(v).is_some_and(|v| v.is_finite() && v < 1.)
            }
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
            171 => target.scrub_hover = p.action.is_some(),
            174 => {
                z = super::swift_max(
                    -1000.,
                    super::swift_min(1000., values.double(v).unwrap_or_default()),
                )
            }
            181 => {
                let text = values.text(v)?;
                if text.is_empty() {
                    target.cursor = None;
                } else {
                    cursors.push(text);
                    target.cursor = Some((cursors.len() - 1) as u32);
                }
            }
            184 => target.on_drop = p.action.is_some(),
            185 => target.on_drop_hover = p.action.is_some(),
            186 => target.drop_kinds = super::drops::DropKinds::read(values, v)?,
            188 => control.vertical = values.truth(v)?,
            189 => {
                let text = values.text(v)?;
                if text.is_empty() {
                    target.tooltip = None;
                } else {
                    tooltips.push(text);
                    target.tooltip = Some((tooltips.len() - 1) as u32);
                }
            }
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
                let (start, end) = match v {
                    Value::Bool(yes) => (yes, yes),
                    Value::String(id) => match values.string(id)? {
                        "none" | "off" | "false" => (false, false),
                        "top" | "leading" => (true, false),
                        "bottom" | "trailing" => (false, true),
                        _ => (true, true),
                    },
                    _ => (true, true),
                };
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
            238 => target.yields_to_controls = values.truth(v)?,
            246 => target.scroller_insets = crate::layout::page::insets(values, v)?,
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
            278 => node.round_hit = matches!(v,Value::String(s) if values.string(s)? == "circle"),
            284 => target.checks_window = v == Value::Null || values.truth(v)?,
            289 => target.hover_point = values.truth(v)?,
            _ => (),
        }
    }
    control.mirrored = target.rtl
        && (control.mirrored
            || matches!(control.kind, Kind::Toggle | Kind::StepSlider)
            || control.kind == Kind::Slider && !control.vertical);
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

impl ControlPage {
    pub fn sync(&mut self, session: &Session<'_>, page: &mut PageLayout) -> Result<()> {
        page.follow_page();
        if (self.keeps(session, page) || self.is_untouched(session, page))
            && self.follow_scrolls(&page.layout.tree)
        {
            self.follow_paths(page);
            self.follow_values(session)?;
            self.revision = session.revision();
            self.read = Some((self.revision, page.shape()));
            self.ready = true;
            return Ok(());
        }
        self.ready = false;
        self.has_text_actions = false;
        self.read = None;
        let instances = session.instances();
        self.by_element.clear();
        self.by_element.resize(page.layout.tree.nodes.len(), NIL);
        self.nodes.clear();
        self.poses.clear();
        self.paths.clear();
        self.focus.clear();
        self.targets.clear();
        self.cursors.clear();
        self.tooltips.clear();
        self.sliders.clear();
        self.choices.clear();
        self.logical.clear();
        self.edges.clear();
        self.z.clear();
        self.rows.clear();
        self.scrolls.clear();
        let tree = &page.layout.tree;
        if page.element(instances.len()).is_some() || page.element(0) != Some(page.root()) {
            return Err(Error::InvalidReference);
        }
        let mut swallows = false;
        let mut swipes = false;
        let mut scroll_handlers = false;
        let mut reveal_rows = false;
        let mut reveal_drags = false;
        let mut has_text_actions = false;
        let mut hover_questions = 0u8;
        let occluder = super::links::occluder(session)?;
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
            let mut focus = FocusNode::default();
            let mut target = Target {
                identity: item.identity,
                rtl: n.has(bit::RTL),
                mirrored_coordinates: n.has(bit::MIRRORED),
                is_scroll_control: matches!(
                    n.kind,
                    Element::List | Element::HList | Element::Scroll | Element::HScroll
                ),
                is_media: n.kind == Element::Media,
                is_color_picker: n.kind == Element::ColorPicker,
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
                &mut self.cursors,
                &mut self.tooltips,
            )?);
            target.takes_text = n.kind == Element::Text && !target.control.disabled
                || super::links::is_occluder(session.values(), props, occluder)?;
            target.is_text = n.kind == Element::Text;
            has_text_actions |= target.on_text_action.is_some();
            if let Some(parent) = item.parent {
                target.control.busy |= self.targets[parent as usize].control.busy;
            }
            let pose = page.pose(e);
            let effects = (!node.transparent).then(|| page.effects.get(&e)).flatten();
            let own_matrix = effects.and_then(|fx| fx.matrix().map(|m| **m));
            let look = effects
                .and_then(|fx| fx.tilt().map(std::sync::Arc::as_ref))
                .map(|tilt| {
                    let unit = effects
                        .and_then(|fx| fx.anchor)
                        .map_or([0.5; 2], |a| a.unit(n.has(bit::RTL)));
                    page.tilts
                        .look(e, tilt, [n.frame.width, n.frame.height], page.layout.scale.max(1.), unit)
                });
            if look.as_ref().is_some_and(|look| !look.is_visible) {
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
                    tree.style(e).padding,
                    pose,
                    own_matrix,
                    leaning,
                )?);
            }
            if effects.is_some_and(|fx| fx.scroll_path().is_some()) {
                let own = node.pose.and_then(|at| self.poses.get(at as usize).copied());
                let slot = self.poses.len() as u32;
                node.pose = Some(slot);
                self.paths.push(Ridden { slot, element: e, own });
                self.poses.push(super::pose::on_path(page.path_shift(e), n.frame, own));
            }
            if let Some(face) = page.resting_cube_side(e) {
                node.pose = Some(self.poses.len() as u32);
                self.poses.push(super::pose::cube_side(face, n.frame));
            }
            match target.control.kind {
                Kind::Toggle => target.toggled = super::tracking::current(session, props) != 0.,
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
            swipes |= target.on_swipe.is_some();
            scroll_handlers |= target.on_scroll.is_some();
            reveal_rows |= target.reveal_sides != 0;
            reveal_drags |= target.reveal_drag;
            hover_questions |= target.hover_mask();
            self.targets.push(target);
            self.rows.push(item.row_index.unwrap_or(n.row));
        }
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
                if !sorted {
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
            root.has_swipe_handlers = Some(swipes || reveal_rows);
            root.has_reveal_rows = reveal_rows;
            root.has_reveal_drags = reveal_drags;
            root.has_scroll_handlers = Some(scroll_handlers);
            root.hover_questions = Some(hover_questions);
        }
        self.has_text_actions = has_text_actions;
        self.read = Some((session.revision(), page.shape()));
        self.ready = true;
        Ok(())
    }

    pub(crate) fn keeps(&self, session: &Session<'_>, page: &PageLayout) -> bool {
        self.ready && self.read == Some((session.revision(), page.shape())) && page.tilts.is_empty()
    }

    pub(crate) fn is_untouched(&self, session: &Session<'_>, page: &PageLayout) -> bool {
        page.tilts.is_empty()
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
        let read = (&self.targets, &self.cursors, &self.tooltips, &self.sliders, &self.choices, &self.z, &self.rows);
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
            self.poses[path.slot as usize] = super::pose::on_path(page.path_shift(path.element), frame, path.own);
        }
    }

    fn follow_scrolls(&mut self, tree: &Tree) -> bool {
        self.scrolls.iter().all(|scroll| {
            let at = scroll.instance as usize;
            let (node, target) = (&mut self.nodes[at], &mut self.targets[at]);
            read_scroll(tree, scroll.element, node, target);
            scroll.page == attached(tree, scroll.element)
        })
    }

    pub fn step<'a>(
        &mut self,
        controls: &'a mut Controls,
        actions: &mut Actions,
        session: &mut Session<'_>,
        page: &mut PageLayout,
        inputs: &[TimedInput<'_>],
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
        mut link: impl FnMut(TextSpot, &Session<'_>) -> Option<String>,
    ) -> Result<&'a [Change]> {
        if self.revision != session.revision() {
            return Err(Error::InvalidReference);
        }
        let reduces = self.reduces_motion;
        self.row_dirty = false;
        let mut scene = self.scene().ok_or(Error::InvalidReference)?;
        let mut dirty = false;
        controls.open_rows.clear();
        controls.open_rows.extend(page.swiped_rows());
        let charts = !page.charts.is_empty();
        let has_overlays = !page.row_flights.is_empty() || page.tabs.element().is_some();
        let mut failure = None;
        controls.batch_with(&mut scene, inputs, |walk, scene, input, links, changes| {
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
            links.route(&input.event, changes, |point, pressing| {
                let hit = super::links::text_at(scene, walk, point, pressing)?;
                match page.text_spot(session, hit.instance, hit.point) {
                    Ok(spot) => Some(Link {
                        text: scene.targets[hit.instance as usize].identity,
                        instance: hit.instance,
                        target: link(spot?, session)?,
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
            super::charts::click(page, session, &scene, controls.changes_mut())?;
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
        let captured = controls.capture_instances(session.instances());
        actions.links = controls.links.opened();
        actions.dispatch(session, scene.targets, controls.changes(), tap)?;
        session.report_tabs(page)?;
        self.row_dirty = dirty;
        if self.revision != session.revision() {
            self.ready = false;
            controls.rebind_instances(captured, session.instances());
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
        let parent = self
            .nodes
            .get(row as usize)
            .and_then(|n| n.parent)
            .ok_or(Error::InvalidReference)?;
        let node = &mut self.nodes[parent as usize];
        let start = node.children.start as usize;
        let end = start + node.children.count as usize;
        let edges = &mut self.edges[start..end];
        let index = edges
            .iter()
            .position(|e| e.child == row)
            .ok_or(Error::InvalidReference)?;
        edges[index].pinned_shift = Some(shift);
        edges[index..].rotate_left(1);
        node.children.count -= 1;
        node.pinned_children.start = (end - 1) as u32;
        node.pinned_children.count += 1;
        self.read = None;
        Ok(())
    }

    pub fn scene(&mut self) -> Option<Scene<'_>> {
        self.ready.then_some(Scene {
            tree: HitTree {
                nodes: &mut self.nodes,
                edges: &self.edges,
                poses: &self.poses,
                lazy: &[],
                offsets: &[],
                grid_starts: &[],
                row_edges: &[],
                content_poses: &[],
            },
            targets: &mut self.targets,
            sliders: &mut self.sliders,
            choices: &self.choices,
            scale: self.scale.max(1.),
            focus_order: self.order.items(),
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
        if !self.ready {
            return false;
        }
        let tree = HitTree {
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        };
        let mut walk = super::hit::HitWalk::default();
        walk.foreground_hit(&tree, 0, point, |i| tree.nodes[i as usize].above_natives)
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
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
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

    fn translation_offset(&self, node: &HitNode) -> (f64, f64) {
        let Some(pi) = node.pose else {
            return (0., 0.);
        };
        let Some(pose) = self.poses.get(pi as usize) else {
            return (0., 0.);
        };
        if pose.is_translation() {
            (pose.tx, pose.ty)
        } else {
            (0., 0.)
        }
    }

    fn pinned_shift_for(&self, parent: u32, child: u32) -> f64 {
        let Some(pnode) = self.nodes.get(parent as usize) else {
            return 0.;
        };
        pnode
            .pinned_children
            .slice(&self.edges)
            .into_iter()
            .flatten()
            .find(|e| e.child == child)
            .and_then(|e| e.pinned_shift)
            .unwrap_or(0.)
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
        let Some(node) = self.nodes.get(instance as usize) else {
            return crate::model::Frame::default();
        };
        let (dx, dy) = self.translation_offset(node);
        let mut x = node.frame.x + dx;
        let mut y = node.frame.y + dy;
        let width = node.frame.width;
        let height = node.frame.height;
        let mut child = instance;
        let mut current = node.parent;
        let mut steps = self.nodes.len();
        while let Some(parent) = current {
            if steps == 0 {
                break;
            }
            steps -= 1;
            let Some(pnode) = self.nodes.get(parent as usize) else {
                break;
            };
            y += self.pinned_shift_for(parent, child);
            if !pnode.transparent {
                if let Some(scroll) = pnode.scroll_offset {
                    x -= scroll.x;
                    y -= scroll.y;
                }
                let (pdx, pdy) = self.translation_offset(pnode);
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

    fn posed(&self, node: &HitNode, frame: crate::model::Frame) -> crate::model::Frame {
        match node.pose.and_then(|pose| self.poses.get(pose as usize)) {
            Some(pose) => pose.bounds(frame),
            None => frame,
        }
    }

    pub fn drawn_frame(&self, instance: u32) -> Option<crate::model::Frame> {
        let node = self.nodes.get(instance as usize)?;
        let mut frame = self.posed(node, node.frame);
        let mut child = instance;
        while let Some(parent) = self.nodes[child as usize].parent {
            let node = self.nodes.get(parent as usize)?;
            frame.y += self.pinned_shift_for(parent, child);
            if !node.transparent {
                let scroll = node.scroll_offset.unwrap_or_default();
                frame.x += node.frame.x - scroll.x;
                frame.y += node.frame.y - scroll.y;
                frame = self.posed(node, frame);
            }
            child = parent;
        }
        Some(frame)
    }

    pub fn answers(&self, instance: u32) -> bool {
        self.targets
            .get(instance as usize)
            .is_some_and(|target| target.control.interactive())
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
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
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

    pub fn tooltip_for_identity(
        &self,
        identity: crate::identity::InstanceId,
    ) -> Option<(&str, crate::model::Frame)> {
        let (index, target) = self
            .targets
            .iter()
            .enumerate()
            .find(|(_, t)| t.identity == identity)?;
        let index = index as u32;
        if target.control.busy || !self.is_visible_instance(index) {
            return None;
        }
        let text = self.tooltip_text(index);
        (!text.is_empty()).then_some((text, self.absolute_frame(index)))
    }

    pub fn tooltip_regions(&self, clip: crate::model::Frame) -> Vec<super::tooltip::TooltipRegion> {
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
                let (dx, dy) = self.translation_offset(node);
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
                let scroll = node.scroll_offset.unwrap_or_default();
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
                            edge.pinned_shift.unwrap_or(0.),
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

    fn text_action_handler_for_instance(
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
            nodes: &mut self.nodes,
            edges: &self.edges,
            poses: &self.poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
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
}
