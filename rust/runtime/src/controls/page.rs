use super::{
    Point,
    actions::{Actions, Tap},
    batch::{Change, Controls, Scene, Target, TimedInput},
    choice::ChoiceInput,
    hit::{HitEdge, HitNode, HitTree, ProjectivePose},
    keyboard::{FocusNode, FocusOrder},
    scroll::ScrollPosition,
    widgets::Kind,
};
use crate::{
    layout::{
        page::PageLayout,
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
    node: &mut HitNode,
    focus: &mut FocusNode,
    target: &mut Target,
) -> Result<f64> {
    let control = &mut target.control;
    let mut z = 0.;
    let color = |value| -> Result<bool> {
        Ok(
            matches!(value,Value::String(id) if crate::builtins::color::Color::parse(values.string(id)?).is_some()),
        )
    };
    for p in props {
        let v = p.value;
        match p.key {
            35 => control.tap = p.action.is_some(),
            36 => control.change = p.action.is_some(),
            37 => control.binding = p.binding.is_some(),
            41 => node.hidden = values.truth(v)?,
            42 => node.escapes_frame &= !values.truth(v)?,
            58 => control.disabled = values.truth(v)?,
            61 => target.on_menu = p.action,
            62 => control.tap_on_press = values.truth(v)?,
            69 => focus.silent = matches!(v, Value::String(s) if values.string(s)? == "none"),
            74 => target.on_drag = p.action,
            59 | 288 => target.press_feedback |= color(v)?,
            81 => {
                target.press_feedback |= values.double(v).is_some_and(|v| v.is_finite() && v != 1.)
            }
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
            188 => control.vertical = values.truth(v)?,
            200 => target.on_double_tap = p.action,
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
            227 => {
                target.scroll_policy.horizontal_only = values.truth(v)?;
                target.scroll_policy.passes_wheel =
                    matches!(v,Value::String(id) if values.string(id)?=="pass");
            }
            232 => target.on_magnify = p.action,
            233 => target.on_rotate = p.action,
            234 => target.on_press = p.action,
            235 => target.on_scroll = p.action,
            243 => target.swallows_scroll = values.truth(v)?,
            238 => target.yields_to_controls = values.truth(v)?,
            253 => {
                target.drag_threshold = values
                    .double(v)
                    .filter(|v| v.is_finite())
                    .map(|v| v.max(0.))
            }
            254 => focus.skips_tab = v != Value::Null && !values.truth(v)?,
            258 => control.mirrored = values.truth(v)?,
            259 => control.busy = values.truth(v)?,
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
        self.read = None;
        let instances = session.instances();
        self.by_element.clear();
        self.by_element.resize(page.layout.tree.nodes.len(), NIL);
        self.nodes.clear();
        self.poses.clear();
        self.paths.clear();
        self.focus.clear();
        self.targets.clear();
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
        let mut hover_questions = 0u8;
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
            let props = item
                .properties
                .slice(session.properties())
                .ok_or(Error::InvalidReference)?;
            self.z.push(read_properties(
                session.values(),
                props,
                &mut node,
                &mut focus,
                &mut target,
            )?);
            if let Some(parent) = item.parent {
                target.control.busy |= self.targets[parent as usize].control.busy;
            }
            let pose = page.pose(e);
            let effects = (!node.transparent).then(|| page.effects.get(&e)).flatten();
            let own_matrix = effects.and_then(|fx| fx.matrix.as_deref()).copied();
            let look = effects
                .and_then(|fx| fx.tilt.as_deref())
                .map(|tilt| {
                    page.tilts
                        .look(e, tilt, [n.frame.width, n.frame.height], page.layout.scale.max(1.))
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
            if effects.is_some_and(|fx| fx.scroll_path.is_some()) {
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
        let read = (&self.targets, &self.sliders, &self.choices, &self.z, &self.rows);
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
    ) -> Result<&'a [Change]> {
        if self.revision != session.revision() {
            return Err(Error::InvalidReference);
        }
        let reduces = self.reduces_motion;
        self.row_dirty = false;
        let mut scene = self.scene().ok_or(Error::InvalidReference)?;
        let mut dirty = false;
        if page.row_flights.is_empty() && page.tabs.element().is_none() {
            controls.batch(&mut scene, inputs);
        } else {
            let mut failure = None;
            controls.batch_with(&mut scene, inputs, |walk, scene, input, changes| {
                if failure.is_some() {
                    return true;
                }
                if super::tab_press::route(page, scene, walk, input, changes) {
                    dirty = true;
                    return true;
                }
                match super::row_press::route(page, session, scene, walk, input, reduces, changes) {
                    Ok((handled, changed)) => {
                        dirty |= changed;
                        handled
                    }
                    Err(error) => {
                        failure = Some(error);
                        true
                    }
                }
            });
            if let Some(error) = failure {
                return Err(error);
            }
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
        actions.dispatch(session, scene.targets, controls.changes(), tap)?;
        session.report_tabs(page)?;
        self.row_dirty = dirty;
        if self.revision != session.revision() {
            for flight in &mut page.row_flights {
                flight.controls().0.updated();
            }
            self.ready = false;
            controls.rebind_instances(captured, session.instances());
        }
        Ok(controls.changes())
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
        assert!(page.track_row(start, &session, &mut Measure, true).unwrap());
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
        let last = display.drawing().unwrap().commands.last().unwrap();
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
