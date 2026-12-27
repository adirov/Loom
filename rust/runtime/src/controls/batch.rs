use super::{
    choice::{ChoiceInput, Steps},
    segments::Touch,
    Point,
    gesture::{DragGesture, DragReport, FingerDrag, FingerEvent, FingerStep, Reach},
    hit::{Hit, HitTree, HitWalk},
    keyboard::{FocusOrder, KeyResult, focused_key},
    links::LinkPress,
    pointer::PointerPress,
    scroll::{ScrollPosition, Scroller, ScrollerPress},
    tracking::{SliderInput, Tracking},
    wheel::{Phase, ScrollOutcome, ScrollRoute},
    widgets::{Control, Kind},
};
use crate::{identity::InstanceId, model::ActionId};

#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub identity: crate::identity::InstanceId,
    pub scroll_policy: super::stretch::Policy,
    pub control: Control,
    pub toggled: bool,
    pub scrub_hover: bool,
    pub checks_window: bool,
    pub rtl: bool,
    pub mirrored_coordinates: bool,
    pub on_menu: Option<ActionId>,
    pub on_text_action: Option<ActionId>,
    pub on_hover: Option<ActionId>,
    pub hover_point: bool,
    pub hover_color: bool,
    pub state_content: bool,
    pub press_feedback: bool,
    pub swallows_scroll: bool,
    pub swallows_in_tree: bool,
    pub hover_questions: Option<u8>,
    pub on_scroll: Option<ActionId>,
    pub on_swipe: Option<ActionId>,
    pub reveal_edge: Option<f64>,
    pub reveal_drag: bool,
    pub reveal_sides: u8,
    pub has_reveal_rows: bool,
    pub has_reveal_drags: bool,
    pub has_swipe_handlers: Option<bool>,
    pub has_scroll_handlers: Option<bool>,
    pub on_drag: Option<ActionId>,
    pub on_press: Option<ActionId>,
    pub on_double_tap: Option<ActionId>,
    pub on_magnify: Option<ActionId>,
    pub on_rotate: Option<ActionId>,
    pub on_drop: bool,
    pub on_drop_hover: bool,
    pub drop_kinds: super::drops::DropKinds,
    pub is_media: bool,
    pub is_color_picker: bool,
    pub is_cursor_field: bool,
    pub takes_press_first: bool,
    pub takes_text: bool,
    pub is_text: bool,
    pub role_none: bool,
    pub cursor: Option<u32>,
    pub tooltip: Option<u32>,
    pub drag_threshold: Option<f64>,
    pub yields_to_controls: bool,
    pub is_scroll_control: bool,
    pub scroll: Option<ScrollPosition>,
    pub insets: [f64; 2],
    pub scroller_insets: [f64; 2],
    pub hides_indicators: bool,
    pub covers: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pinch {
    Magnify,
    Rotate,
}

fn mirrored(scene: &Scene<'_>, instance: u32, control: Control, mut p: Point) -> Point {
    if control.mirrored {
        p.x = scene.tree.nodes[instance as usize].frame.width - p.x;
    }
    p
}

impl Pinch {
    fn action(self, t: &Target) -> Option<ActionId> {
        match self {
            Self::Magnify => t.on_magnify,
            Self::Rotate => t.on_rotate,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct PinchTarget {
    resolved: bool,
    instance: Option<u32>,
}

pub struct Scene<'a> {
    pub sliders: &'a mut [SliderInput],
    pub choices: &'a [ChoiceInput],
    pub scale: f64,
    pub tree: HitTree<'a>,
    pub targets: &'a mut [Target],
    pub focus_order: &'a [u32],
    pub root: u32,
}

#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    Field(super::field_display::FieldUpdate<'a>),
    RevealOption(super::reveal::Choice),
    Pick {
        instance: u32,
        index: usize,
    },
    ContextMenu {
        point: Point,
        segments: Option<(u32, f64, &'a [crate::model::Frame])>,
    },
    Press {
        point: Point,
    },
    ClickPress {
        point: Point,
        clicks: u32,
    },
    MovePress {
        point: Point,
        threshold: f64,
    },
    CheckHold {
        point: Point,
        window_hit: bool,
        shown: bool,
    },
    Release {
        point: Point,
        window_local: Option<Point>,
        cancelled: bool,
    },
    CancelPress,
    ReportSteps,
    DragBegin {
        point: Point,
    },
    DragMove {
        point: Point,
        threshold: f64,
        modifiers: u32,
    },
    DragEnd {
        point: Point,
        threshold: f64,
        modifiers: u32,
    },
    PressHandlerBegin {
        point: Point,
        replacing: bool,
    },
    PressHandlerEnd {
        point: Option<Point>,
    },
    CancelScroll,
    DoubleTap {
        point: Point,
        clicks: u32,
    },
    Pinch {
        kind: Pinch,
        point: Point,
        phase: Phase,
        amount: f64,
    },
    CancelPinches,

    Hover {
        point: Point,
        leave_local: Option<Point>,
        content_changed: bool,
    },
    Finger {
        event: FingerEvent,
        point: Point,
        reach: Reach,
    },
    Wheel {
        point: Point,
        dx: f64,
        dy: f64,
        phase: Phase,
        momentum: Phase,
        precise: bool,
        modifiers: u32,
        inverted: bool,
    },
    RollsWheel(bool),
    WheelFrame,
    ScrollMotion {
        instance: u32,
        motion: super::stretch::Motion,
        bounces: bool,
    },
    TurnPage {
        instance: u32,
        direction: super::scroll::PageDirection,
    },
    ScrollBy {
        instance: u32,
        distance: f64,
    },
    RevealFocus,
    Focus(Option<u32>),
    Traverse {
        forward: bool,
    },
    Key(&'a str),
    Detached(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct TimedInput<'a> {
    pub time: f64,
    pub event: Input<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    SwipeDrag {
        instance: u32,
        report: super::swipe::Report,
    },
    RowSwipe(super::reveal::Gesture),
    RevealOption(super::reveal::Choice),
    Swipe {
        instance: u32,
        action: ActionId,
        direction: i32,
    },
    Pick {
        instance: u32,
        index: usize,
    },
    TouchTitles {
        instance: u32,
        touch: Touch,
    },
    ContextMenu {
        instance: u32,
        action: ActionId,
        local: Point,
        window: Point,
        segment: Option<usize>,
    },
    Slider {
        instance: u32,
        value: f64,
    },
    ChartRange {
        instance: u32,
        range: [f64; 2],
    },
    ChartSeries {
        instance: u32,
        visible: [u64; 4],
    },
    ChartZoom {
        instance: u32,
        x: f64,
        index: usize,
    },
    ChartZoomOut {
        instance: u32,
    },
    Scrub {
        instance: u32,
        action: ActionId,
        phase: super::tracking::Phase,
        value: Option<f64>,
    },
    Preview {
        instance: u32,
        fraction: Option<f64>,
    },
    EndSwitchPreview {
        instance: u32,
    },
    SwitchPreview {
        instance: u32,
        side: bool,
        offset: f64,
    },
    Turn {
        instance: u32,
        side: bool,
        center: Point,
    },
    Focus(Option<u32>),
    DoubleTap {
        instance: u32,
        action: ActionId,
        local: Point,
    },
    Pinch {
        kind: Pinch,
        instance: u32,
        action: ActionId,
        amount: f64,
        local: Point,
        ended: bool,
        cancelled: bool,
    },
    Activate {
        instance: u32,
        local: Option<Point>,
    },
    Adjust {
        instance: u32,
        direction: i32,
    },
    Hold {
        instance: u32,
        action: ActionId,
    },
    OpenLink {
        instance: u32,
        link: u32,
    },
    Hover {
        instance: u32,
        action: ActionId,
        inside: bool,
        local: Option<Point>,
    },
    SearchHoverAgain,
    HoverColor(Option<u32>),
    HoverContent(Option<u32>),
    PressLook(Option<u32>),
    Finger(FingerStep),
    Scroll {
        instance: u32,
        offset: f64,
        sticks_to_bottom: bool,
    },
    Wheel {
        instance: u32,
        action: ActionId,
        delta: Point,
        local: Point,
        phase: Phase,
        momentum: Phase,
        time: f64,
        precise: bool,
        modifiers: u32,
        inverted: bool,
    },
    Consumed,
    Drag {
        instance: u32,
        action: ActionId,
        report: DragReport,
    },
    PressHandler {
        instance: u32,
        action: ActionId,
        pressed: bool,
        local: Point,
    },
}

struct Press {
    tracking: Tracking,
    instance: u32,
    state: PointerPress,
    due: Option<f64>,
}

#[derive(Default)]
pub struct Controls {
    dynamics: super::stretch::Dynamics,
    scrub: super::seek::ScrubState,
    steps: Steps,
    pub(crate) reduces_motion: bool,
    walk: HitWalk,
    press: Option<Press>,
    pub(super) links: LinkPress,
    hover: Option<u32>,
    hover_point: Point,
    hover_color: Option<u32>,
    hover_content: Option<u32>,
    press_look: Option<u32>,
    scroll: ScrollRoute,
    wheel_router: super::chain::Router,
    wheel_chain: Vec<super::chain::Target>,
    wheel_owner: Option<u32>,
    rolls_wheel: bool,
    wheel_roll: Option<(u32, super::scroll::WheelRoll)>,
    view_swipe: Option<(u32, f64)>,
    row_swipe: Option<super::reveal::Gesture>,
    pub(super) open_rows: Vec<(crate::identity::InstanceId, [super::swipe::Resume; 2])>,
    pub(super) passed_row: Option<super::reveal::Gesture>,
    streaming_row: bool,
    row_stream: super::swipe::Stream,
    scroll_point: Point,
    pinch_point: Point,
    pinches: [PinchTarget; 2],
    drag: Option<DragGesture>,
    press_handler: Option<(u32, Point)>,
    finger: FingerDrag,
    pub focus: Option<u32>,
    pub(crate) focus_is_removed: bool,
    pub(crate) pending_field: Option<usize>,
    changes: Vec<Change>,
}

impl Target {
    pub(super) fn hover_mask(&self) -> u8 {
        u8::from(self.on_hover.is_some())
            | (u8::from(self.hover_color) << 1)
            | (u8::from(self.state_content) << 2)
            | (u8::from(self.scrub_hover) << 3)
    }
}

impl Controls {
    pub fn settling(&self) -> impl Iterator<Item = u32> + '_ {
        self.dynamics.settling()
    }

    pub fn hovered(&self) -> Option<u32> {
        self.hover
    }

    pub fn press_look(&self) -> Option<u32> {
        self.press_look
    }

    fn set_press_look(&mut self, id: Option<u32>) {
        if self.press_look != id {
            self.press_look = id;
            self.changes.push(Change::PressLook(id));
        }
    }

    pub fn needs_hover_search(&self) -> bool {
        self.hover.is_none() && self.changes.contains(&Change::SearchHoverAgain)
    }

    pub(super) fn changes_mut(&mut self) -> &mut [Change] {
        &mut self.changes
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    fn hit(
        &mut self,
        scene: &Scene<'_>,
        p: Point,
        check: impl Fn(u32, &Target) -> bool,
    ) -> Option<Hit> {
        self.walk
            .first(&scene.tree, scene.root, p, |h| {
                scene
                    .targets
                    .get(h.instance as usize)
                    .is_some_and(|t| check(h.instance, t))
            })
            .filter(|h| !scene.targets[h.instance as usize].control.busy)
    }

    pub fn batch<'a>(
        &'a mut self,
        scene: &mut Scene<'_>,
        events: &[TimedInput<'_>],
    ) -> &'a [Change] {
        self.batch_with(scene, events, |_, _, _, _, _| false)
    }

    pub(super) fn batch_with(
        &mut self,
        scene: &mut Scene<'_>,
        events: &[TimedInput<'_>],
        mut intercept: impl FnMut(&mut HitWalk, &Scene<'_>, &TimedInput<'_>, &mut LinkPress, &mut Vec<Change>) -> bool,
    ) -> &[Change] {
        self.changes.clear();
        self.links.begin_batch();
        self.pending_field = None;
        self.follow_steps(scene, events);
        for (position, input) in events.iter().enumerate() {
            let swiping = self.view_swipe.is_some()
                && matches!(input.event, Input::Wheel { phase, .. } if phase != Phase::Began);
            self.links.follow(&input.event);
            if !swiping && intercept(&mut self.walk, scene, input, &mut self.links, &mut self.changes) {
                continue;
            }
            if self.follow_bar(scene, input.event) {
                continue;
            }
            match input.event {
                Input::Field(update) => {
                    if let Some(id) = self.focus
                        && let Some(target) = scene.targets.get(id as usize)
                        && target.identity == update.identity
                        && target.control.kind == Kind::Field
                        && !target.control.disabled
                    {
                        self.pending_field = Some(position);
                    }
                }
                Input::RevealOption(choice) => {
                    if let Some(t) = scene.targets.get(choice.instance as usize)
                        && t.identity == choice.identity
                        && !t.control.busy
                        && !t.control.disabled
                        && t.reveal_edge.is_some()
                    {
                        self.changes.push(Change::RevealOption(choice));
                    }
                }
                Input::Pick { instance, index } => {
                    if let Some(t) = scene.targets.get(instance as usize)
                        && matches!(t.control.kind, Kind::Segments | Kind::StepSlider)
                        && !t.control.disabled
                        && !t.control.busy
                    {
                        self.changes.push(Change::Pick { instance, index });
                    }
                }
                Input::ContextMenu { point, segments } => {
                    if let Some(hit) = self.hit(scene, point, |_, t| {
                        t.on_menu.is_some() && !t.control.disabled
                    }) && !self.yields(scene, hit.instance, point, false)
                    {
                        let t = scene.targets[hit.instance as usize];
                        if let Some(action) = t.on_menu {
                            let segment = segments
                                .filter(|(id, _, _)| {
                                    *id == hit.instance && t.control.kind == Kind::Segments
                                })
                                .and_then(|(_, x, slots)| {
                                    slots.iter().position(|f| x >= f.x && x < f.x + f.width)
                                });
                            self.changes.push(Change::ContextMenu {
                                instance: hit.instance,
                                action,
                                local: hit.point,
                                window: point,
                                segment,
                            });
                        }
                    }
                }
                Input::Press { point } | Input::ClickPress { point, .. } => {
                    self.cancel_tracking(scene);
                    if self.press_bar(scene, point) {
                        continue;
                    }
                    let clicks = if let Input::ClickPress { clicks, .. } = input.event {
                        clicks
                    } else {
                        1
                    };
                    if let Some(hit) = self.hit(scene, point, |_, t| t.control.interactive()) {
                        let t = scene.targets[hit.instance as usize];
                        let state = PointerPress::new(t.control, point, t.checks_window);
                        let tracking = match t.control.kind {
                            Kind::Toggle if !t.control.disabled => Tracking::Switch(
                                super::widgets::ToggleDrag::new(hit.point, t.toggled, t.toggled),
                            ),
                            Kind::Slider => {
                                let Some(slider) = SliderInput::find(scene.sliders, hit.instance)
                                else {
                                    continue;
                                };
                                let mut p = hit.point;
                                if t.control.mirrored {
                                    p.x = scene.tree.nodes[hit.instance as usize].frame.width - p.x;
                                }
                                let Some(slide) = slider.press(
                                    p,
                                    clicks,
                                    scene.scale,
                                    &mut self.scrub,
                                    &mut self.changes,
                                ) else {
                                    continue;
                                };
                                Tracking::Slider(slide)
                            }
                            Kind::Segments | Kind::StepSlider
                                if !t.control.disabled && !t.control.busy =>
                            {
                                let choice = ChoiceInput::find(scene.choices, hit.instance);
                                let p = mirrored(scene, hit.instance, t.control, hit.point);
                                match choice {
                                    Some(c) if t.control.kind == Kind::StepSlider => {
                                        if self.steps.press(t.identity, c, p, self.reduces_motion, input.time) {
                                            Tracking::Steps
                                        } else {
                                            Tracking::None
                                        }
                                    }
                                    Some(c) if state.activates_on_press => {
                                        if let Some(index) = c.title(p) {
                                            let instance = hit.instance;
                                            self.changes.push(Change::Pick { instance, index });
                                        }
                                        Tracking::None
                                    }
                                    Some(c) => c.press(p).map_or(Tracking::None, |titles| {
                                        let (instance, touch) = (hit.instance, Touch::Press(p));
                                        self.changes.push(Change::TouchTitles { instance, touch });
                                        Tracking::Titles(Box::new(titles))
                                    }),
                                    None => Tracking::None,
                                }
                            }
                            _ => Tracking::None,
                        };
                        self.press = Some(Press {
                            tracking,
                            instance: hit.instance,
                            state,
                            due: t.control.hold_delay(0.35).filter(|_| !self.links.takes_press()).map(|delay| input.time + delay),
                        });
                        if (t.press_feedback || t.state_content) && !t.control.disabled {
                            self.set_press_look(Some(hit.instance));
                        }
                        if state.activates_on_press
                            && t.control.can_activate()
                            && !matches!(t.control.kind, Kind::Segments | Kind::ChartPreview | Kind::ChartLegend)
                        {
                            self.changes.push(Change::Activate {
                                instance: hit.instance,
                                local: Some(hit.point),
                            });
                        }
                    }
                }
                Input::MovePress { point, threshold } => {
                    if let Some(id) = self.press.as_ref().map(|p| p.instance)
                        && let Some(t) = scene.targets.get(id as usize)
                        && (t.press_feedback || t.state_content)
                    {
                        let shown = !t.control.disabled
                            && self.hit(scene, point, |i, _| i == id).is_some();
                        self.set_press_look(shown.then_some(id));
                    }
                    if let Some(press) = &mut self.press {
                        press.state.travel.move_to(point, threshold);
                        let id = press.instance;
                        if let Some(&t) = scene.targets.get(id as usize)
                            && !matches!(press.tracking, Tracking::None)
                            && let Some(mut p) =
                                self.walk.local_point(&scene.tree, scene.root, id, point)
                        {
                            let frame = scene.tree.nodes[id as usize].frame;
                            let choice = ChoiceInput::find(scene.choices, id);
                            if let Tracking::Titles(titles) = &mut press.tracking {
                                let p = mirrored(scene, id, t.control, p);
                                if !press.state.held
                                    && let Some(choice) = choice
                                {
                                    choice.drag(titles, p);
                                    let (instance, touch) = (id, Touch::Drag(p));
                                    self.changes.push(Change::TouchTitles { instance, touch });
                                }
                            } else if let Tracking::Steps = press.tracking {
                                let p = mirrored(scene, id, t.control, p);
                                if let Some(choice) = choice {
                                    self.steps.drag(t.identity, choice, p);
                                }
                            } else if let Tracking::Slider(slide) = &mut press.tracking {
                                if t.control.mirrored {
                                    p.x = frame.width - p.x;
                                }
                                if let Some(slider) = SliderInput::find(scene.sliders, id) {
                                    slide.moved(slider, p, &mut self.scrub, &mut self.changes);
                                }
                            } else {
                                press.tracking.toggle(
                                    id,
                                    t,
                                    Point {
                                        x: frame.width,
                                        y: frame.height,
                                    },
                                    p,
                                    &mut self.changes,
                                );
                            }
                        }
                    }
                }
                Input::CheckHold {
                    point,
                    window_hit,
                    shown,
                } => {
                    if let Some(press) = &mut self.press
                        && press.due.is_some_and(|time| input.time >= time)
                    {
                        press.due = None;
                        if press.state.travel.allows_long_press(point)
                            && (!press.state.checks_window_hit || window_hit)
                            && let Some(t) = scene.targets.get(press.instance as usize)
                            && let Some(action) = press.state.hold(t.control, shown)
                        {
                            if t.control.delay.is_some()
                                && let Some(drag) = self.drag.as_mut()
                            {
                                let mut id = press.instance;
                                loop {
                                    if id == drag.instance {
                                        drag.active = true;
                                        break;
                                    }
                                    let Some(parent) = scene
                                        .tree
                                        .nodes
                                        .get(id as usize)
                                        .and_then(|n| n.parent)
                                        .filter(|p| *p < id)
                                    else {
                                        break;
                                    };
                                    id = parent;
                                }
                            }
                            self.changes.push(Change::Hold {
                                instance: press.instance,
                                action,
                            });
                        }
                    }
                }
                Input::Release {
                    point,
                    window_local,
                    cancelled,
                } => {
                    self.set_press_look(None);
                    let Some(press) = self.press.take() else {
                        continue;
                    };
                    let Some(t) = scene.targets.get(press.instance as usize) else {
                        continue;
                    };
                    let c = t.control;
                    let id = press.instance;
                    if let Tracking::Slider(slide) = press.tracking {
                        if let Some(slider) = SliderInput::find(scene.sliders, id) {
                            let local = if cancelled {
                                None
                            } else {
                                self.walk
                                    .local_point(&scene.tree, scene.root, id, point)
                                    .map(|mut p| {
                                        if c.mirrored {
                                            p.x = scene.tree.nodes[id as usize].frame.width - p.x;
                                        }
                                        p
                                    })
                            };
                            slide.finish(slider, local, &mut self.scrub, &mut self.changes);
                        }
                        continue;
                    }
                    if let Tracking::Steps = press.tracking {
                        if cancelled || c.busy || c.disabled {
                            self.steps.cancel();
                        } else {
                            self.steps.release(t.identity, self.reduces_motion, input.time);
                        }
                        continue;
                    }
                    if matches!(&press.tracking,Tracking::Switch(d) if d.dragged) {
                        self.changes.push(Change::EndSwitchPreview { instance: id });
                    }
                    if cancelled
                        || self.links.takes_press()
                        || press.state.held
                        || press.state.activates_on_press
                        || !c.can_activate()
                    {
                        continue;
                    }
                    if let Tracking::Titles(mut titles) = press.tracking {
                        if let Some(choice) = ChoiceInput::find(scene.choices, id)
                            && let Some(p) =
                                self.walk.local_point(&scene.tree, scene.root, id, point)
                        {
                            choice.follow(&mut titles);
                            let p = mirrored(scene, id, c, p);
                            let (instance, touch) = (id, Touch::Release(p));
                            self.changes.push(Change::TouchTitles { instance, touch });
                            if let Some(pick) = titles.release(p).0 {
                                let index = pick.index;
                                self.changes.push(Change::Pick { instance, index });
                            }
                        }
                        continue;
                    }
                    if let Some(node) = scene.tree.nodes.get(id as usize)
                        && press.tracking.release_toggle(
                            id,
                            *t,
                            Point {
                                x: node.frame.width,
                                y: node.frame.height,
                            },
                            &mut self.changes,
                        )
                    {
                        continue;
                    }
                    if matches!(
                        c.kind,
                        Kind::Field
                            | Kind::Segments
                            | Kind::Slider
                            | Kind::StepSlider
                            | Kind::ChartPreview
                            | Kind::ChartLegend
                    ) {
                        continue;
                    }
                    if press.state.travel.is_drag
                        && (c.kind != Kind::Toggle || c.disabled)
                    {
                        continue;
                    }
                    let local = if press.state.checks_window_hit {
                        window_local
                    } else {
                        self.hit(scene, point, |id, _| id == press.instance)
                            .map(|h| h.point)
                    };
                    if local.is_some() {
                        self.changes.push(Change::Activate {
                            instance: press.instance,
                            local,
                        });
                    }
                }
                Input::ReportSteps => {
                    let Self { steps, changes, .. } = self;
                    steps.report(input.time, |id, index| {
                        if let Some(at) = scene.targets.iter().position(|t| t.identity == id) {
                            let instance = at as u32;
                            changes.push(Change::Pick { instance, index });
                        }
                    });
                }
                Input::DragBegin { point } => {
                    self.drag = None;
                    if let Some(hit) = self.hit(scene, point, |_, t| {
                        t.on_drag.is_some() && !t.control.disabled
                    }) && !self.yields(scene, hit.instance, point, false)
                    {
                        self.drag = Some(DragGesture::new(
                            hit.instance,
                            point,
                            hit.point,
                            Some(input.time),
                        ));
                    }
                }
                Input::DragMove {
                    point,
                    threshold,
                    modifiers,
                }
                | Input::DragEnd {
                    point,
                    threshold,
                    modifiers,
                } => {
                    let ended = matches!(input.event, Input::DragEnd { .. });
                    if let Some(drag) = &mut self.drag
                        && let Some(t) = scene.targets.get(drag.instance as usize)
                        && let Some(node) = scene.tree.nodes.get(drag.instance as usize)
                        && let Some(action) = t.on_drag
                        && let Some(report) = drag.sample(
                            point,
                            t.drag_threshold.unwrap_or(threshold),
                            ended,
                            input.time,
                            node.frame.width,
                            t.rtl,
                            modifiers,
                        )
                    {
                        self.changes.push(Change::Drag {
                            instance: drag.instance,
                            action,
                            report,
                        });
                        if !ended && let Some(press) = &mut self.press {
                            press.due = None;
                        }
                    }
                    if ended {
                        self.drag = None;
                    }
                }
                Input::PressHandlerBegin { point, replacing } => {
                    if self.press_handler.is_some() && !replacing {
                        continue;
                    }
                    if replacing {
                        self.end_press_handler(scene, None);
                    }
                    if scene.bar_at(&mut self.walk, point).is_none()
                        && let Some(hit) = self.hit(scene, point, |_, t| {
                        t.on_press.is_some() && !t.control.disabled
                    }) && !self.yields(scene, hit.instance, point, false)
                        && let Some(action) = scene.targets[hit.instance as usize].on_press
                    {
                        self.press_handler = Some((hit.instance, point));
                        self.changes.push(Change::PressHandler {
                            instance: hit.instance,
                            action,
                            pressed: true,
                            local: hit.point,
                        });
                    }
                }
                Input::PressHandlerEnd { point } => self.end_press_handler(scene, point),
                Input::DoubleTap { point, clicks } => {
                    if clicks == 2
                        && scene.bar_at(&mut self.walk, point).is_none()
                        && let Some(hit) = self.hit(scene, point, |_, t| {
                            t.on_double_tap.is_some() && !t.control.disabled
                        })
                        && let Some(action) = scene.targets[hit.instance as usize].on_double_tap
                    {
                        self.changes.push(Change::DoubleTap {
                            instance: hit.instance,
                            action,
                            local: hit.point,
                        });
                    }
                }
                Input::Pinch {
                    kind,
                    point,
                    phase,
                    amount,
                } => self.pinch(scene, kind, point, phase, amount),
                Input::CancelPinches => {
                    self.pinch(
                        scene,
                        Pinch::Magnify,
                        self.pinch_point,
                        Phase::Cancelled,
                        0.,
                    );
                    self.pinch(scene, Pinch::Rotate, self.pinch_point, Phase::Cancelled, 0.);
                }
                Input::CancelScroll => {
                    self.continue_row_swipe(0., true, Phase::Cancelled, input.time);
                    self.view_swipe = None;
                    self.wheel_router.reset();
                    self.wheel_owner = None;
                    if let Some(instance) = self.scroll.cancel()
                        && let Some(t) = scene.targets.get(instance as usize)
                        && !t.control.disabled
                        && let Some(action) = t.on_scroll
                        && let Some(local) = self.logical_local(scene, instance, self.scroll_point)
                    {
                        self.changes.push(Change::Wheel {
                            instance,
                            action,
                            delta: Point {
                                x: if t.rtl { -0. } else { 0. },
                                y: 0.,
                            },
                            local,
                            phase: Phase::Cancelled,
                            momentum: Phase::None,
                            time: input.time,
                            precise: true,
                            modifiers: 0,
                            inverted: false,
                        });
                    }
                }
                Input::CancelPress => self.cancel_tracking(scene),
                Input::Hover {
                    point,
                    leave_local,
                    content_changed,
                } => self.hover(scene, point, leave_local, content_changed),
                Input::Finger {
                    event,
                    point,
                    reach,
                } => self.finger.follow(
                    event,
                    point,
                    |_| reach,
                    |s| self.changes.push(Change::Finger(s)),
                ),
                Input::TurnPage { instance, .. }
                | Input::ScrollBy { instance, .. }
                | Input::ScrollMotion { instance, .. } => {
                    let Some(target) = scene.targets.get_mut(instance as usize) else {
                        continue;
                    };
                    let moved = match input.event {
                        Input::TurnPage { direction, .. } => {
                            let Some(scroll) = target.scroll.as_mut() else {
                                continue;
                            };
                            let Some(step) = scroll.turning(direction, Some(0.)) else {
                                continue;
                            };
                            self.dynamics.forget(instance);
                            scroll.move_by(step)
                        }
                        Input::ScrollBy { distance, .. } => {
                            self.dynamics.forget(instance);
                            target.scroll.as_mut().is_some_and(|s| s.move_by(distance))
                        }
                        Input::ScrollMotion {
                            motion, bounces, ..
                        } => self.dynamics.advance(
                            instance,
                            target,
                            motion,
                            input.time,
                            scene.scale,
                            bounces,
                        ),
                        _ => unreachable!(),
                    };
                    if moved && let Some(s) = target.scroll {
                        self.publish_scroll(scene, instance, s);
                    }
                }
                Input::RevealFocus => {
                    if let Some(id) = self.focus {
                        scene.reveal_focus(id, |scene, instance, delta| {
                            if let Some(s) = scene.targets[instance as usize].scroll.as_mut()
                                && s.move_by(delta)
                            {
                                let state = *s;
                                self.dynamics.forget(instance);
                                self.publish_scroll(scene, instance, state);
                            }
                        });
                    }
                }
                Input::Wheel {
                    point,
                    dx,
                    dy,
                    phase,
                    momentum,
                    precise,
                    modifiers,
                    inverted,
                } => {
                    self.scroll_point = point;
                    if precise {
                        self.wheel_roll = None;
                    }
                    if phase == Phase::Began {
                        self.wheel_router.reset();
                        self.wheel_owner = None;
                    }
                    if precise
                        && momentum == Phase::None
                        && (self.continue_row_swipe(dx, inverted, phase, input.time)
                            || self.continue_view_swipe(scene, dx, phase, input.time))
                    {
                        continue;
                    }
                    if scene
                        .targets
                        .get(scene.root as usize)
                        .is_some_and(|t| t.swallows_in_tree)
                        && self.wheel_blocked(scene, point)
                    {
                        self.changes.push(Change::Consumed);
                        continue;
                    }
                    let mut route = std::mem::take(&mut self.scroll);
                    let outcome = route.route(phase, momentum, || {
                        if scene
                            .targets
                            .get(scene.root as usize)
                            .is_some_and(|t| t.has_scroll_handlers == Some(false))
                        {
                            return None;
                        }
                        self.hit(scene, point, |_, t| {
                            t.on_scroll.is_some() && !t.control.disabled
                        })
                        .filter(|h| !self.yields(scene, h.instance, point, true))
                        .map(|h| h.instance)
                    });
                    self.scroll = route;
                    match outcome {
                        ScrollOutcome::Pass => {
                            if phase == Phase::Cancelled || momentum == Phase::Cancelled {
                                self.wheel_router.reset();
                                self.wheel_owner = None;
                            } else {
                                if precise
                                    && momentum == Phase::None
                                    && !matches!(phase, Phase::Ended | Phase::MayBegin)
                                    && dx.abs() > dy.abs()
                                    && self
                                        .begin_wheel_swipe(scene, point, dx, inverted, input.time)
                                {
                                    continue;
                                }
                                if self.wheel_slider(scene, point, dy) {
                                    continue;
                                }
                                self.wheel_containers(
                                    scene,
                                    point,
                                    Point { x: dx, y: dy },
                                    precise,
                                    input.time,
                                );
                            }
                        }
                        ScrollOutcome::Swallow => self.changes.push(Change::Consumed),
                        ScrollOutcome::Deliver {
                            instance,
                            phase,
                            momentum,
                        } => {
                            if let Some(t) = scene.targets.get(instance as usize)
                                && !t.control.disabled
                                && let Some(action) = t.on_scroll
                            {
                                let Some(mut local) =
                                    self.walk
                                        .local_point(&scene.tree, scene.root, instance, point)
                                else {
                                    continue;
                                };
                                if t.rtl && !t.mirrored_coordinates {
                                    local.x =
                                        scene.tree.nodes[instance as usize].frame.width - local.x;
                                }
                                self.changes.push(Change::Wheel {
                                    instance,
                                    action,
                                    delta: Point {
                                        x: if t.rtl { -dx } else { dx },
                                        y: dy,
                                    },
                                    local,
                                    phase,
                                    momentum,
                                    time: input.time,
                                    precise,
                                    modifiers,
                                    inverted,
                                });
                            }
                        }
                    }
                }
                Input::RollsWheel(rolls) => {
                    self.rolls_wheel = rolls;
                    if !rolls {
                        self.wheel_roll = None;
                    }
                }
                Input::WheelFrame => {
                    self.roll_wheel(scene, input.time);
                    if self.wheel_roll.is_some() {
                        self.changes.push(Change::Consumed);
                    }
                }
                Input::Focus(next) => {
                    let target = next.and_then(|i| scene.targets.get(i as usize));
                    let disabled =
                        target.is_some_and(|t| t.control.disabled && t.control.kind == Kind::Field);
                    use super::focus::{Request, request};
                    match request(next.filter(|_| target.is_some()), false, disabled) {
                        Request::Focus(id) => self.set_focus(Some(id)),
                        Request::Clear => self.set_focus(None),
                        Request::Ignore => (),
                    }
                }
                Input::Traverse { forward } => {
                    self.set_focus(FocusOrder::next(scene.focus_order, self.focus, forward))
                }
                Input::Key(key) => {
                    if let Some(instance) = self.focus
                        && let Some(t) = scene.targets.get(instance as usize)
                    {
                        match focused_key(key, t.control) {
                            KeyResult::Pass => (),
                            KeyResult::Clear => self.set_focus(None),
                            KeyResult::Consume => self.changes.push(Change::Consumed),
                            KeyResult::Activate => self.changes.push(Change::Activate {
                                instance,
                                local: None,
                            }),
                            KeyResult::Adjust(direction) => {
                                let change = self.adjust(instance, t.identity, direction);
                                self.changes.extend(change);
                            }
                        }
                    }
                }
                Input::Detached(id) => {
                    if self.row_swipe.is_some_and(|g| g.instance == id) {
                        self.continue_row_swipe(0., true, Phase::Cancelled, input.time);
                    }
                    self.scroll.forget(id);
                    if self.view_swipe.is_some_and(|(i, _)| i == id) {
                        self.view_swipe = None;
                        self.wheel_router.reset();
                    }
                    self.dynamics.forget(id);
                    for pinch in &mut self.pinches {
                        if pinch.instance == Some(id) {
                            pinch.instance = None;
                        }
                    }
                    if self.drag.as_ref().is_some_and(|d| d.instance == id) {
                        self.drag = None;
                    }
                    if self
                        .press_handler
                        .is_some_and(|(instance, _)| instance == id)
                    {
                        self.press_handler = None;
                    }
                    if self
                        .press
                        .as_ref()
                        .is_some_and(|press| press.instance == id)
                    {
                        self.press = None;
                    }
                    if self.press_look == Some(id) {
                        self.set_press_look(None);
                    }
                    if self.hover_content == Some(id) {
                        self.hover_content = None;
                        self.changes.push(Change::HoverContent(None));
                    }
                    if self.hover_color == Some(id) {
                        self.hover_color = None;
                        self.changes.push(Change::HoverColor(None));
                    }
                    if self.wheel_roll.is_some_and(|(at, _)| at == id) {
                        self.wheel_roll = None;
                    }
                    if self.wheel_owner == Some(id) {
                        self.wheel_owner = None;
                        self.wheel_router.reset();
                    }
                    if self.hover == Some(id) {
                        self.hover = None;
                    }
                    if self.focus == Some(id) {
                        self.set_focus(None);
                    }
                }
            }
        }
        &self.changes
    }

    fn active_pointer(&self, scene: &Scene<'_>, handles: impl Fn(&Target) -> bool) -> Option<u32> {
        [
            self.drag.as_ref().map(|d| d.instance),
            self.press_handler.map(|p| p.0),
        ]
        .into_iter()
        .flatten()
        .find(|&id| {
            scene
                .targets
                .get(id as usize)
                .is_some_and(|t| !t.control.disabled && !t.control.busy && handles(t))
        })
    }

    pub fn monitors_pinches(&self, scene: &Scene<'_>, in_window: bool) -> bool {
        in_window
            && (self.pinches.iter().any(|p| p.instance.is_some())
                || self
                    .active_pointer(scene, |t| t.on_magnify.is_some() || t.on_rotate.is_some())
                    .is_some())
    }

    fn pinch(&mut self, scene: &Scene<'_>, kind: Pinch, point: Point, phase: Phase, amount: f64) {
        if !self.pinches.iter().any(|p| p.resolved)
            && !scene
                .targets
                .iter()
                .any(|t| t.on_magnify.is_some() || t.on_rotate.is_some())
        {
            return;
        }
        self.pinch_point = point;
        let index = kind as usize;
        let ended = matches!(phase, Phase::Ended | Phase::Cancelled);
        if phase == Phase::Began || phase == Phase::None && !self.pinches[index].resolved {
            let instance = self
                .active_pointer(scene, |t| kind.action(t).is_some())
                .or_else(|| {
                    self.hit(scene, point, |_, t| {
                        kind.action(t).is_some() && !t.control.disabled
                    })
                    .filter(|h| !self.yields(scene, h.instance, point, false))
                    .map(|h| h.instance)
                });
            self.pinches[index] = PinchTarget {
                resolved: true,
                instance,
            };
        }
        let target = self.pinches[index];
        if ended {
            self.pinches[index] = PinchTarget::default();
        }
        if let Some(instance) = target.instance
            && let Some(t) = scene.targets.get(instance as usize)
            && let Some(action) = kind.action(t)
            && let Some(local) = self.logical_local(scene, instance, point)
        {
            self.changes.push(Change::Pinch {
                kind,
                instance,
                action,
                amount,
                local,
                ended,
                cancelled: phase == Phase::Cancelled,
            });
        }
    }

    pub fn adjust(&mut self, instance: u32, id: InstanceId, direction: i32) -> Option<Change> {
        let Some(next) = self.steps.step(id, direction) else {
            return Some(Change::Adjust {
                instance,
                direction,
            });
        };
        next.map(|index| Change::Pick { instance, index })
    }

    pub fn follows_frames(&self) -> bool {
        !self.steps.is_empty() || self.holds_bar()
    }

    pub fn steps_move(&self, time: f64) -> bool {
        self.steps.moving(time)
    }

    pub fn thumbs(&self, time: f64) -> Vec<(InstanceId, f64)> {
        self.steps.places(time)
    }

    pub fn held_titles(&self) -> Option<u32> {
        let press = self.press.as_ref()?;
        matches!(press.tracking, Tracking::Titles(_)).then_some(press.instance)
    }

    fn follow_steps(&mut self, scene: &Scene<'_>, events: &[TimedInput<'_>]) {
        if let Some(event) = events.first() {
            self.steps.follow(event.time, |id, pressed| {
                let at = scene.targets.iter().position(|t| t.identity == id)?;
                let control = scene.targets[at].control;
                if control.disabled || pressed && control.busy {
                    return None;
                }
                let choice = ChoiceInput::find(scene.choices, at as u32)?;
                Some((choice.current, choice.steps()))
            });
        }
    }

    fn wheel_slider(&mut self, scene: &mut Scene<'_>, point: Point, dy: f64) -> bool {
        if !scene.sliders.iter().any(SliderInput::is_vertical) {
            return false;
        }
        let Some(hit) = self.hit(scene, point, |_, t| {
            t.control.kind == Kind::Slider && t.control.vertical && t.control.interactive()
        }) else {
            return false;
        };
        if scene.targets[hit.instance as usize].control.busy {
            return false;
        }
        if let Some(slider) = SliderInput::find(scene.sliders, hit.instance) {
            slider.nudge(dy, &mut self.changes);
        }
        self.changes.push(Change::Consumed);
        true
    }

    fn cancel_tracking(&mut self, scene: &mut Scene<'_>) {
        self.set_press_look(None);
        self.steps.cancel();
        if let Some(Press {
            instance,
            tracking: Tracking::Switch(d),
            ..
        }) = &self.press
            && d.dragged
        {
            self.changes.push(Change::EndSwitchPreview {
                instance: *instance,
            });
        }
        if let Some(Press {
            instance,
            tracking: Tracking::Slider(slide),
            ..
        }) = self.press.take()
            && let Some(slider) = SliderInput::find(scene.sliders, instance)
        {
            slide.finish(slider, None, &mut self.scrub, &mut self.changes);
        }
    }

    fn holds_bar(&self) -> bool {
        matches!(&self.press, Some(p) if matches!(p.tracking, Tracking::Bar(..)))
    }

    fn press_bar(&mut self, scene: &mut Scene<'_>, point: Point) -> bool {
        let Some((instance, y, mut s, bar)) = scene.bar_at(&mut self.walk, point) else {
            return false;
        };
        let length = bar.length(s.value);
        let knob = bar.position(s.value, length);
        let grab = match Scroller::press(y, knob, length, false, s.page_length) {
            ScrollerPress::Holds { grab, .. } => Some(grab),
            ScrollerPress::Pages(distance) => {
                s.move_by(distance);
                None
            }
        };
        let control = scene.targets[instance as usize].control;
        self.press = Some(Press {
            tracking: Tracking::Bar(grab, point),
            instance,
            state: PointerPress::new(control, point, false),
            due: None,
        });
        self.drag = None;
        self.move_bar(scene, instance, s);
        self.hover(scene, point, None, false);
        true
    }

    fn move_bar(&mut self, scene: &mut Scene<'_>, instance: u32, s: ScrollPosition) {
        self.dynamics.forget(instance);
        scene.targets[instance as usize].scroll = Some(s);
        self.publish_scroll(scene, instance, s);
    }

    fn follow_bar(&mut self, scene: &mut Scene<'_>, event: Input<'_>) -> bool {
        let Some(Press {
            tracking: Tracking::Bar(held, pointer),
            instance,
            ..
        }) = &mut self.press
        else {
            return false;
        };
        match event {
            Input::MovePress { point, .. } => *pointer = point,
            Input::ReportSteps => (),
            Input::Release { .. } => {
                self.press = None;
                return true;
            }
            Input::DragBegin { .. }
            | Input::PressHandlerBegin { .. }
            | Input::DoubleTap { .. }
            | Input::ContextMenu { .. } => return true,
            _ => return false,
        }
        if let Some(grab) = *held {
            let (id, point) = (*instance, *pointer);
            let local = self.walk.local_point(&scene.tree, scene.root, id, point);
            if let Some(((mut s, bar), p)) = scene.scroller(id).zip(local) {
                let offset = bar.offset(p.y, grab, bar.length(s.value));
                if (offset - s.value).abs() > 0.01 {
                    s.settle(offset);
                    self.move_bar(scene, id, s);
                }
            } else {
                *held = None;
            }
        }
        !matches!(event, Input::ReportSteps)
    }

    fn end_press_handler(&mut self, scene: &Scene<'_>, point: Option<Point>) {
        let Some((instance, start)) = self.press_handler.take() else {
            return;
        };
        if let Some(action) = scene
            .targets
            .get(instance as usize)
            .and_then(|t| t.on_press)
        {
            let local = self
                .walk
                .local_point(&scene.tree, scene.root, instance, point.unwrap_or(start))
                .unwrap_or_default();
            self.changes.push(Change::PressHandler {
                instance,
                action,
                pressed: false,
                local,
            });
        }
    }

    fn logical_local(&mut self, scene: &Scene<'_>, instance: u32, point: Point) -> Option<Point> {
        let mut local = self
            .walk
            .local_point(&scene.tree, scene.root, instance, point)?;
        let t = scene.targets.get(instance as usize)?;
        if t.rtl && !t.mirrored_coordinates {
            local.x = scene.tree.nodes.get(instance as usize)?.frame.width - local.x;
        }
        Some(local)
    }

    fn yields(
        &mut self,
        scene: &Scene<'_>,
        instance: u32,
        point: Point,
        scroll_only: bool,
    ) -> bool {
        if !scene.targets[instance as usize].yields_to_controls {
            return false;
        }
        let within = |mut id: u32| {
            loop {
                if id == instance {
                    return true;
                }
                let Some(parent) = scene
                    .tree
                    .nodes
                    .get(id as usize)
                    .and_then(|n| n.parent)
                    .filter(|p| *p < id)
                else {
                    return false;
                };
                id = parent;
            }
        };
        self.hit(scene, point, |id, t| {
            within(id)
                || t.is_scroll_control
                || !scroll_only
                    && (t.control.interactive()
                        || t.on_press.is_some()
                        || t.control.kind == Kind::Field)
        })
        .is_some_and(|h| !within(h.instance))
    }

    fn wheel_blocked(&mut self, scene: &Scene<'_>, point: Point) -> bool {
        let Some(hit) = self.hit(scene, point, |_, _| true) else {
            return false;
        };
        let mut id = Some(hit.instance);
        while let Some(i) = id {
            if scene.targets[i as usize].swallows_scroll {
                return true;
            }
            id = scene.tree.nodes[i as usize].parent.filter(|p| *p < i);
        }
        false
    }

    fn begin_wheel_swipe(
        &mut self,
        scene: &Scene<'_>,
        point: Point,
        dx: f64,
        inverted: bool,
        time: f64,
    ) -> bool {
        if self.wheel_router.locked(time)
            || scene
                .targets
                .get(scene.root as usize)
                .is_none_or(|t| t.has_swipe_handlers == Some(false))
        {
            return false;
        }
        let root = &scene.targets[scene.root as usize];
        let accepts_drag = root.has_reveal_drags
            && self
                .hit(scene, point, |_, t| {
                    t.scroll.is_some_and(|s| s.horizontal && s.furthest > 1.)
                        && !t.scroll_policy.pager
                })
                .is_none();
        if root.has_reveal_rows
            && let Some(hit) = scene.reveal_hit(&mut self.walk, point, accepts_drag)
        {
            let t = &scene.targets[hit.instance as usize];
            let turned = if inverted { dx } else { -dx };
            let leading = (turned > 0.) != t.rtl;
            let start = super::reveal::Gesture {
                instance: hit.instance,
                identity: t.identity,
                rtl: t.rtl,
                phase: Phase::Began,
                time,
                direction: if turned > 0. { 1. } else { -1. },
                translation: 0.,
            };
            let open = self.open_rows.iter().find(|(id, _)| *id == t.identity);
            let offers = t.reveal_sides & (if leading { 1 } else { 2 }) != 0;
            use super::swipe::Resume;
            if match open.map_or(Resume::Ended, |(_, resumes)| resumes[usize::from(turned > 0.)]) {
                Resume::Refused => false,
                Resume::Continues => true,
                Resume::Ended => offers,
            } {
                self.streaming_row = t.reveal_drag;
                if self.streaming_row {
                    self.passed_row = Some(start);
                    self.row_stream.samples.clear();
                    self.row_stream.width = scene.tree.nodes[hit.instance as usize].frame.width;
                    let report = self.row_stream.begin(time, t.rtl);
                    self.changes.push(Change::SwipeDrag {
                        instance: hit.instance,
                        report,
                    });
                } else {
                    self.changes.push(Change::RowSwipe(start));
                }
                self.row_swipe = Some(start);
                self.wheel_owner = None;
                return self.continue_row_swipe(dx, inverted, Phase::Changed, time);
            }
            if !t.reveal_drag {
                self.passed_row = Some(start);
            }
        }
        let Some(hit) = self.hit(scene, point, |_, t| {
            t.on_swipe.is_some() && !t.control.disabled
        }) else {
            return false;
        };
        self.view_swipe = Some((hit.instance, dx));
        self.wheel_owner = None;
        self.wheel_router.claim(time);
        self.changes.push(Change::Consumed);
        true
    }

    fn continue_row_swipe(&mut self, dx: f64, inverted: bool, phase: Phase, time: f64) -> bool {
        let Some(mut g) = self.row_swipe else {
            return false;
        };
        g.time = time;
        if matches!(phase, Phase::Ended | Phase::Cancelled) {
            g.phase = phase;
            self.row_swipe = None;
            self.wheel_router.reset();
            self.scroll.cancel();
        } else {
            g.translation += if inverted { dx } else { -dx };
            g.phase = Phase::Changed;
            self.row_swipe = Some(g);
            self.wheel_router.claim(time);
        }
        if self.streaming_row {
            let report = if matches!(phase, Phase::Ended | Phase::Cancelled) {
                self.streaming_row = false;
                self.row_stream
                    .finish(None, None, phase == Phase::Cancelled, time, g.rtl)
            } else {
                self.row_stream
                    .change(g.translation, false, None, time, g.rtl)
            };
            self.changes.push(Change::SwipeDrag {
                instance: g.instance,
                report,
            });
        } else {
            self.changes.push(Change::RowSwipe(g));
        }
        true
    }

    fn continue_view_swipe(&mut self, scene: &Scene<'_>, dx: f64, phase: Phase, time: f64) -> bool {
        let Some((instance, distance)) = self.view_swipe else {
            return false;
        };
        if matches!(phase, Phase::Ended | Phase::Cancelled) {
            self.view_swipe = None;
            self.wheel_router.reset();
            self.scroll.cancel();
            if let Some(t) = scene.targets.get(instance as usize)
                && phase == Phase::Ended
                && distance.abs() > 50.
                && !t.control.disabled
                && let Some(action) = t.on_swipe
            {
                let direction = if (distance > 0.) != t.rtl { -1 } else { 1 };
                self.changes.push(Change::Swipe {
                    instance,
                    action,
                    direction,
                });
                return true;
            }
        } else {
            self.view_swipe = Some((instance, distance + dx));
            self.wheel_router.claim(time);
        }
        self.changes.push(Change::Consumed);
        true
    }

    fn wheel_containers(
        &mut self,
        scene: &mut Scene<'_>,
        point: Point,
        delta: Point,
        precise: bool,
        time: f64,
    ) {
        use super::wheel::Axis;
        if !precise || !self.wheel_router.locked(time) {
            self.wheel_owner = None;
        }
        if self.wheel_owner.is_some_and(|id| {
            scene
                .targets
                .get(id as usize)
                .is_none_or(|t| t.control.busy || t.scroll.is_none_or(|s| s.furthest <= 0.))
        }) {
            self.wheel_owner = None;
            self.wheel_router.reset();
        }
        let mut target = self.wheel_owner.or_else(|| {
            self.hit(scene, point, |_, t| t.scroll.is_some())
                .map(|h| h.instance)
        });
        self.wheel_chain.clear();
        while let Some(id) = target {
            let t = &scene.targets[id as usize];
            if let Some(s) = t.scroll
                && !t.scroll_policy.pager
            {
                let axis = if s.horizontal {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                };
                let mut entry =
                    super::chain::Target::new(t.identity, id, axis, s.value, s.furthest);
                if s.horizontal {
                    let strip = t.scroll_policy.strip(s, t.rtl);
                    entry.redirects = !strip.horizontal_only
                        || !precise && strip.passing_distance(delta.y).is_some();
                    entry.mirrored = !precise && t.rtl;
                }
                self.wheel_chain.push(entry);
            }
            target = scene.tree.nodes[id as usize].parent.filter(|p| *p < id);
        }
        let unit = if precise { 1. } else { 40. };
        let pixels = Point {
            x: delta.x * unit,
            y: delta.y * unit,
        };
        let mut router = std::mem::take(&mut self.wheel_router);
        let chain = std::mem::take(&mut self.wheel_chain);
        let before = self.changes.len();
        let rolls = !precise && self.rolls_wheel && !self.reduces_motion;
        let mut turned = None;
        let (axis, left) = router.route(&chain, pixels, precise, time, |step| {
            let mut place = (step.instance, step.offset);
            let target = &scene.targets[step.instance as usize];
            if rolls && target.scroll.is_some_and(|s| !s.horizontal) {
                let Some(earlier) = turned.replace(place) else {
                    return;
                };
                place = earlier;
            }
            let (instance, offset) = place;
            if let Some(s) = scene.targets[instance as usize].scroll.as_mut() {
                s.settle(offset);
                let state = *s;
                self.dynamics.forget(instance);
                self.publish_scroll(scene, instance, state);
            }
        });
        if precise && self.wheel_owner.is_none() && router.axis == Some(axis) {
            self.wheel_owner = chain
                .iter()
                .find(|t| t.axis == axis && t.limit > 0.)
                .map(|t| t.instance);
        }
        if let Some((instance, offset)) = turned {
            let target = &scene.targets[instance as usize];
            let distance = offset - target.scroll.map_or(offset, |s| s.value);
            let joined = self
                .wheel_roll
                .filter(|(at, _)| *at == instance)
                .and_then(|(_, roll)| roll.joined(distance));
            if let Some(roll) = joined {
                self.wheel_roll = Some((instance, roll));
            } else {
                let roll = super::scroll::WheelRoll::started(distance, time);
                self.wheel_roll = Some((instance, roll));
                self.roll_wheel(scene, time);
            }
            if self.changes.len() == before {
                self.changes.push(Change::Consumed);
            }
        }
        if self.wheel_owner.is_some() && left == 0. && self.changes.len() == before {
            self.changes.push(Change::Consumed);
        }
        self.wheel_router = router;
        self.wheel_chain = chain;
    }

    fn roll_wheel(&mut self, scene: &mut Scene<'_>, time: f64) {
        let Some((instance, roll)) = self.wheel_roll.take() else {
            return;
        };
        let scale = scene.scale;
        let Some(s) = scene
            .targets
            .get_mut(instance as usize)
            .and_then(|t| t.scroll.as_mut())
        else {
            return;
        };
        let before = s.value;
        self.wheel_roll = roll.advance(s, time, scale).map(|roll| (instance, roll));
        let state = *s;
        if state.value != before {
            self.dynamics.forget(instance);
            self.publish_scroll(scene, instance, state);
        }
    }

    fn publish_scroll(&mut self, scene: &mut Scene<'_>, instance: u32, s: ScrollPosition) {
        if let Some(node) = scene.tree.nodes.get_mut(instance as usize) {
            let offset = node.scroll_offset.get_or_insert_default();
            if s.horizontal {
                offset.x = s.value;
            } else {
                offset.y = s.value;
            }
        }
        self.changes.push(Change::Scroll {
            instance,
            offset: s.value,
            sticks_to_bottom: s.sticks_to_bottom,
        });
    }

    pub(crate) fn set_focus(&mut self, next: Option<u32>) {
        if self.focus != next {
            self.pending_field = None;
            self.focus = next;
            self.changes.push(Change::Focus(next));
        }
    }

    fn emit_hover(&mut self, scene: &Scene<'_>, id: u32, inside: bool, p: Option<Point>) -> bool {
        let Some(t) = scene.targets.get(id as usize) else {
            return false;
        };
        let Some(action) = t.on_hover else {
            return false;
        };
        let local = if t.hover_point {
            if let Some(p) = p {
                self.hover_point = p;
            }
            Some(self.hover_point)
        } else {
            None
        };
        self.changes.push(Change::Hover {
            instance: id,
            action,
            inside,
            local,
        });
        true
    }

    fn scrub_hover(&mut self, scene: &Scene<'_>, hit: Option<Hit>) {
        if scene.sliders.is_empty()
            || self
                .press
                .as_ref()
                .is_some_and(|p| matches!(p.tracking, Tracking::Slider(_)))
        {
            return;
        }
        let next = hit.and_then(|h| {
            let index = scene
                .sliders
                .binary_search_by_key(&h.instance, |s| s.instance)
                .ok()?;
            let slider = scene.sliders[index];
            let mut local = h.point;
            if scene.targets[h.instance as usize].control.mirrored {
                local.x = scene.tree.nodes[h.instance as usize].frame.width - local.x;
            }
            Some((slider.scrubber, slider.hover_value(local)))
        });
        let find = |id| scene.sliders.iter().find(|s| s.scrubber.id == id);
        self.scrub.move_hover(
            next.map(|n| n.0),
            next.map(|n| n.1),
            |id| find(id).map(|s| s.scrubber),
            |change| {
                if let Some(slider) = find(change.id) {
                    self.changes.push(Change::Scrub {
                        instance: slider.instance,
                        action: change.action,
                        phase: super::tracking::Phase::Hover,
                        value: change.value,
                    });
                }
            },
        );
    }

    fn hover(&mut self, scene: &Scene<'_>, p: Point, leave: Option<Point>, content: bool) {
        use super::pointer::{HoverCandidate, HoverTargets};
        let questions = scene
            .targets
            .get(scene.root as usize)
            .and_then(|t| t.hover_questions)
            .unwrap_or(u8::MAX);
        let mut targets = HoverTargets::new(questions);
        if !targets.complete() && !self.holds_bar() {
            self.walk.first(&scene.tree, scene.root, p, |hit| {
                if let Some(t) = scene.targets.get(hit.instance as usize) {
                    targets.take(HoverCandidate {
                        instance: hit.instance,
                        local: hit.point,
                        busy: t.control.busy,
                        disabled: t.control.disabled,
                        action: t.on_hover.is_some(),
                        color: t.hover_color,
                        content: t.state_content,
                        scrub: t.scrub_hover && t.control.kind == Kind::Slider,
                        ..Default::default()
                    });
                }
                targets.complete()
            });
        }
        targets.drop_busy();
        let hit_for = |index: usize| {
            targets.targets[index].map(|h| Hit {
                instance: h.instance,
                point: h.local,
            })
        };
        let color = hit_for(1).map(|h| h.instance);
        if color != self.hover_color {
            self.hover_color = color;
            self.changes.push(Change::HoverColor(color));
        }
        let content_target = hit_for(2).map(|h| h.instance);
        if content_target != self.hover_content {
            self.hover_content = content_target;
            self.changes.push(Change::HoverContent(content_target));
        }
        self.scrub_hover(scene, hit_for(3));
        let hit = hit_for(0);
        let next = hit.map(|h| h.instance);
        if self.hover == next {
            if let Some(h) = hit
                && scene.targets[h.instance as usize].hover_point
                && (!content || h.point != self.hover_point)
            {
                self.emit_hover(scene, h.instance, true, Some(h.point));
            }
            return;
        }
        if let Some(old) = self.hover
            && self.emit_hover(scene, old, false, leave)
            && content
        {
            self.hover = None;
            self.changes.push(Change::SearchHoverAgain);
            return;
        }
        self.hover = next;
        if let Some(h) = hit {
            self.emit_hover(scene, h.instance, true, Some(h.point));
        }
    }
}

#[derive(Default)]
pub struct CapturedInstances {
    ids: [Option<crate::identity::InstanceId>; 16],
}

impl CapturedInstances {
    pub fn pointed(&self) -> crate::layout::Pointed {
        let [pressed, colored, content, ..] = self.ids;
        crate::layout::Pointed { pressed, colored, content }
    }
}

impl Controls {
    pub fn pointed(&self, instances: &[crate::session::Instance]) -> crate::layout::Pointed {
        let [pressed, colored, content] = [self.press_look, self.hover_color, self.hover_content]
            .map(|index| instances.get(index? as usize).map(|instance| instance.identity));
        crate::layout::Pointed { pressed, colored, content }
    }

    pub fn capture_instances(&self, instances: &[crate::session::Instance]) -> CapturedInstances {
        let (scroll, momentum) = self.scroll.indices();
        let active = [
            self.press_look,
            self.hover_color,
            self.hover_content,
            self.focus,
            self.hover,
            self.press.as_ref().map(|p| p.instance),
            self.drag.as_ref().map(|d| d.instance),
            self.press_handler.map(|p| p.0),
            scroll,
            momentum,
            self.pinches[0].instance,
            self.pinches[1].instance,
            self.wheel_owner,
            self.view_swipe.map(|v| v.0),
            self.row_swipe.map(|v| v.instance),
            self.wheel_roll.map(|v| v.0),
        ];
        CapturedInstances {
            ids: active.map(|id| {
                id.and_then(|i| instances.get(i as usize))
                    .map(|i| i.identity)
            }),
        }
    }

    pub fn rebind_instances(
        &mut self,
        captured: CapturedInstances,
        instances: &[crate::session::Instance],
    ) {
        let mut indices = [None; 16];
        let mut unresolved = captured.ids.iter().filter(|i| i.is_some()).count();
        if unresolved != 0 {
            for (index, instance) in instances.iter().enumerate() {
                for (i, id) in captured.ids.iter().enumerate() {
                    if *id == Some(instance.identity) && indices[i].is_none() {
                        indices[i] = u32::try_from(index).ok();
                        unresolved -= 1;
                    }
                }
                if unresolved == 0 {
                    break;
                }
            }
        }
        let [
            press_look,
            color,
            hover_content,
            focus,
            hover,
            press,
            drag,
            handler,
            scroll,
            momentum,
            magnify,
            rotate,
            wheel_owner,
            view_swipe,
            row_swipe,
            wheel_roll,
        ] = indices;
        self.wheel_roll = self.wheel_roll.zip(wheel_roll).map(|((_, r), id)| (id, r));
        if self.row_swipe.is_some() && row_swipe.is_none() {
            self.wheel_router.reset();
        }
        self.row_swipe = self.row_swipe.zip(row_swipe).map(|(mut g, id)| {
            g.instance = id;
            g
        });
        if self.view_swipe.is_some() && view_swipe.is_none() {
            self.wheel_router.reset();
        }
        self.view_swipe = self.view_swipe.zip(view_swipe).map(|((_, d), id)| (id, d));
        self.hover_content = hover_content;
        self.press_look = press_look;
        self.wheel_owner = wheel_owner;
        self.hover_color = color;
        self.pinches[0].instance = magnify;
        self.pinches[1].instance = rotate;
        self.focus_is_removed |= self.focus.is_some() && focus.is_none();
        self.focus = focus;
        self.hover = hover;
        if let Some((p, id)) = self.press.as_mut().zip(press) {
            p.instance = id;
        } else {
            self.press = None;
        }
        if let Some((d, id)) = self.drag.as_mut().zip(drag) {
            d.instance = id;
        } else {
            self.drag = None;
        }
        self.press_handler = self
            .press_handler
            .zip(handler)
            .map(|((_, point), id)| (id, point));
        self.scroll.rebind(scroll, momentum);
        self.dynamics.rebind(instances);
    }
}

#[cfg(test)]
#[path = "pinch_tests.rs"]
mod pinch_tests;
