use super::{
    choice::{ChoiceInput, Effects, Steps},
    pickers::ColorTouch,
    segments::Touch,
    Point,
    gesture::{DragGesture, DragReport, FingerDrag, FingerEvent, FingerStep, Reach},
    hit::{Hit, HitTree, HitWalk, NativeCover},
    keyboard::{FocusOrder, KeyResult, focused_key, scroll_step},
    links::LinkPress,
    pointer::PointerPress,
    scroll::{ScrollPosition, Scroller, ScrollerPress},
    scroll_bar::BarHits,
    tooltip::TooltipState,
    tracking::{SliderInput, Tracking},
    wheel::{Phase, ScrollOutcome, ScrollRoute},
    widgets::{Control, Kind},
};
use crate::{display::ThumbLook, identity::InstanceId, model::ActionId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextContentType {
    Username,
    Password,
    OneTimeCode,
}

impl TextContentType {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "username" => Some(Self::Username),
            "password" => Some(Self::Password),
            "oneTimeCode" => Some(Self::OneTimeCode),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Username => "username",
            Self::Password => "password",
            Self::OneTimeCode => "oneTimeCode",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MorphRadius {
    Auto,
    Fixed(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSelectionMode {
    Standard,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectableTextTarget {
    pub target: InstanceId,
    pub instance: u32,
    pub local: super::Point,
    pub select_whole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookTarget {
    pub target: InstanceId,
    pub instance: u32,
    pub local: super::Point,
    pub action: ActionId,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub identity: crate::identity::InstanceId,
    pub scroll_policy: super::stretch::Policy,
    pub control: Control,
    pub toggled: bool,
    pub chosen: Option<bool>,
    pub switch: Point,
    pub scrub_hover: bool,
    pub checks_window: bool,
    pub table_row_activation: bool,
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
    pub blocks_paging: bool,
    pub blocks_paging_in_tree: bool,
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
    pub on_look: Option<ActionId>,
    pub on_drop: bool,
    pub on_drop_hover: bool,
    pub drop_kinds: super::drops::DropKinds,
    pub is_media: bool,
    pub is_picker: bool,
    pub is_shut_field: bool,
    pub is_cursor_field: bool,
    pub takes_press_first: bool,
    pub takes_text: bool,
    pub is_text: bool,
    pub selectable: bool,
    pub select_whole: bool,
    pub role_none: bool,
    pub cursor: Option<u32>,
    pub tooltip: Option<u32>,
    pub allow: Option<u32>,
    pub embed_state: Option<u32>,
    pub content_type: Option<TextContentType>,
    pub morph_radius: Option<MorphRadius>,
    pub corner_radius: f64,
    pub glass_radius: Option<f64>,
    pub drag_threshold: Option<f64>,
    pub yields_to_controls: bool,
    pub declines_focus: bool,
    pub move_disabled: bool,
    pub row_descends: bool,
    pub is_scroll_control: bool,
    pub scroll: Option<ScrollPosition>,
    pub tokens: Option<ScrollPosition>,
    pub insets: [f64; 2],
    pub scroller_insets: [f64; 2],
    pub scroller_reach: f64,
    pub hides_indicators: bool,
    pub covers: bool,
}

impl Target {
    pub(crate) fn takes_press(&self) -> bool {
        match self.control.kind {
            Kind::Field => !self.is_shut_field,
            _ => self.is_picker || self.control.interactive(),
        }
    }

    fn keeps_press(&self) -> bool {
        self.takes_press_first || self.control.kind == Kind::Field
    }

    fn keeps_drag(&self) -> bool {
        use Kind::{ChartPreview, Segments, Slider, StepSlider, Toggle};
        self.keeps_press() || matches!(self.control.kind, ChartPreview | Segments | Slider | StepSlider | Toggle)
    }

    fn picks_color(&self) -> bool {
        self.is_picker && self.control.kind != Kind::Field && !self.control.disabled && !self.control.busy
    }

    pub fn is_pointer_control(&self) -> bool {
        self.is_scroll_control
            || self.control.interactive()
            || self.on_press.is_some()
            || self.control.kind == Kind::Field
    }

    pub fn morph_corner_radius(&self, layer_radius: f64, width: f64, height: f64) -> f64 {
        let limit = super::swift_max(0.0, super::swift_min(width, height) / 2.0);
        match self.morph_radius {
            None => layer_radius,
            Some(MorphRadius::Fixed(fixed)) => super::swift_max(0.0, super::swift_min(fixed, limit)),
            Some(MorphRadius::Auto) => {
                let mut radius = layer_radius;
                if radius <= 0.0 {
                    radius = self.corner_radius;
                }
                if radius <= 0.0
                    && let Some(glass) = self.glass_radius
                {
                    radius = glass;
                }
                super::swift_max(0.0, super::swift_min(radius, limit))
            }
        }
    }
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

#[derive(Default)]
pub struct PointerLook {
    pub held: bool,
    pub changed: bool,
    pub color: Option<InstanceId>,
    pub content: Option<InstanceId>,
    pub tooltip: Option<(InstanceId, u32)>,
}

pub struct Scene<'a> {
    pub sliders: &'a mut [SliderInput],
    pub choices: &'a [ChoiceInput],
    pub scale: f64,
    pub tree: HitTree<'a>,
    pub targets: &'a mut [Target],
    pub focus_order: &'a [u32],
    pub focus_left_out: &'a [(u32, u32)],
    pub root: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeysScroll {
    pub middle: Point,
    pub first: Option<u32>,
}

const WHEEL_LINE: f64 = 40.;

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
    HostPress { missed: &'a [u64], keeps_focus: bool },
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
    Leave,
    HoldShift,
    KeepPage,
    ForgetScrub,
    RepeatsKey,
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
    HoverAction { point: Option<Point>, slide: Option<(u32, f64)> },
    LeaveLook,
    LeaveHover(Point),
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
    WheelRules {
        rolls: bool,
        embedded: bool,
    },
    LiftSpeed {
        velocity: Point,
    },
    /// Whether the window lets a list stretch past its end (`LoomView.scrollElasticity`).
    HostBounces(bool),
    /// Whether the host ends a scroll that no lift ends once the wheel has been quiet (`Screen.endsScrollAtRest`).
    HostRests(bool),
    /// A pull that a host above this page left unclaimed, to stretch the list under `point`.
    StretchEdge {
        point: Point,
        delta: f64,
        vertical: bool,
    },
    DropSwipe,
    SwipeRules {
        late: bool,
        refused: [bool; 2],
    },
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

impl Input<'_> {
    fn closes_tooltip(&self) -> bool {
        matches!(
            self,
            Self::Field(_)
                | Self::Press { .. }
                | Self::ClickPress { .. }
                | Self::DragBegin { .. }
                | Self::PressHandlerBegin { .. }
                | Self::Wheel { .. }
                | Self::Traverse { .. }
                | Self::Key(_)
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TimedInput<'a> {
    pub time: f64,
    pub event: Input<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    ScrollByKey {
        instance: u32,
        step: f64,
        glides: bool,
    },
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
    TouchColor {
        instance: u32,
        touch: ColorTouch,
    },
    TouchTitles {
        instance: u32,
        touch: Touch,
    },
    ChooseToken {
        instance: u32,
        token: Option<super::token_input::TokenKey>,
    },
    RemoveToken {
        instance: u32,
        id: Option<i64>,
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
        toggle: u32,
        side: bool,
        local: Point,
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
    Uncover {
        instance: u32,
        size: [f64; 2],
    },
    Hover {
        instance: u32,
        action: ActionId,
        inside: bool,
        local: Option<Point>,
    },
    LeaveHovered,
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
    pub(crate) switch_choices: Vec<super::widgets::ToggleChoice>,
    dynamics: super::stretch::Dynamics,
    pub(super) edge: Option<super::edge::Edge>,
    scrub: super::seek::ScrubState,
    steps: Steps,
    pub(crate) reduces_motion: bool,
    pub(crate) reduces_transparency: bool,
    pub(super) walk: HitWalk,
    press: Option<Press>,
    pub(super) links: LinkPress,
    hover: Option<u32>,
    pub(crate) keeps_hovered: bool,
    pub(crate) looks_again: bool,
    rests_at: Option<Point>,
    hover_is_removed: bool,
    hover_point: Point,
    hover_color: Option<u32>,
    hover_content: Option<u32>,
    press_look: Option<u32>,
    press_point: Option<(u32, Point)>,
    scroll: ScrollRoute,
    pub(super) wheel_router: super::chain::Router,
    wheel_chain: Vec<super::chain::Target>,
    wheel_owner: Option<u32>,
    wheel_field: Option<crate::identity::InstanceId>,
    pub(crate) editor_wheel: Option<super::chain::Target>,
    rolls_wheel: bool,
    wheel_in_child: bool,
    pub(super) lift_speed: Point,
    pub(super) host_stops_bounce: bool,
    pub(super) host_rests: bool,
    late_swipe: bool,
    refused_swipes: [bool; 2],
    drops_swipe: bool,
    wheel_roll: Option<(u32, super::scroll::WheelRoll)>,
    title_wheel: super::segments_wheel::TitleWheel,
    wheel_lifted: bool,
    pub(super) wheel_pulled: bool,
    wheel_phased: bool,
    host_wheel: bool,
    handler_glide: Option<Point>,
    pub(super) glide: Option<super::edge::Glide>,
    view_swipe: Option<(u32, f64)>,
    row_swipe: Option<super::reveal::Gesture>,
    pub(super) open_rows: Vec<(crate::identity::InstanceId, bool, [super::swipe::Resume; 2])>,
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
    pub(crate) tips: Option<TooltipState>,
    pub(crate) bars: super::scroll_bar::Bars,
    pub(super) bar_scale: f64,
    bar_time: f64,
    bars_are_frozen: bool,
    holds_shift: bool,
    keeps_page: bool,
    repeats_key: bool,
    pointer: Option<Point>,
    pub(crate) keys_scroll: KeysScroll,
    pub(super) changes: Vec<Change>,
}

impl Target {
    pub(super) fn hover_mask(&self) -> u8 {
        u8::from(self.on_hover.is_some())
            | (u8::from(self.hover_color) << 1)
            | (u8::from(self.state_content) << 2)
            | (u8::from(self.scrub_hover) << 3)
            | (u8::from(self.tooltip.is_some()) << 6)
    }
}

pub(super) fn pressed(walk: &mut HitWalk, scene: &Scene<'_>, p: Point) -> Option<Hit> {
    let mut cover = NativeCover::new(scene.tree.nodes.iter().any(|node| node.above_natives));
    let mut selectable = false;
    let mut control = None;
    let first = walk.first(&scene.tree, scene.root, p, |hit| {
        let Some(t) = scene.targets.get(hit.instance as usize) else {
            return false;
        };
        if cover.hides(scene.tree.nodes, scene.targets, hit.instance, |_| true) {
            return false;
        }
        if control.is_none() && t.takes_press() && (!selectable || t.keeps_press()) {
            control = Some(hit);
        }
        selectable |= t.is_text && t.selectable;
        t.takes_press_first
    });
    let is_free = |hit: &Hit| !scene.targets[hit.instance as usize].control.busy;
    first.filter(is_free).or(control.filter(is_free))
}

impl Scene<'_> {
    fn slider_hit(&self, hit: Hit) -> Option<(usize, Point)> {
        let index = self.sliders.binary_search_by_key(&hit.instance, |s| s.instance).ok()?;
        let control = self.targets[hit.instance as usize].control;
        Some((index, mirrored(self, hit.instance, control, hit.point)))
    }

    pub(crate) fn slide(&mut self, by: Option<(u32, f64)>) -> Option<(u32, Point)> {
        let (scroll, distance) = by?;
        let offset = self.tree.nodes.get_mut(scroll as usize)?.scroll_offset.as_mut()?;
        let place = *offset;
        offset.y += distance;
        Some((scroll, place))
    }

    pub(crate) fn put_back(&mut self, place: Option<(u32, Point)>) {
        if let Some((scroll, place)) = place {
            self.tree.nodes[scroll as usize].scroll_offset = Some(place);
        }
    }

    pub(super) fn set_scroll_offset(
        &mut self,
        instance: u32,
        position: ScrollPosition,
    ) -> Option<(u32, Option<Point>)> {
        if self.targets[instance as usize].tokens.is_some() {
            return None;
        }
        let node = self.tree.nodes.get_mut(instance as usize)?;
        let before = node.scroll_offset;
        let offset = node.scroll_offset.get_or_insert_default();
        if position.horizontal {
            offset.x = position.value;
        } else {
            offset.y = position.value;
        }
        Some((instance, before))
    }
}

impl Controls {
    pub fn settling(&self) -> impl Iterator<Item = u32> + '_ {
        self.dynamics.settling()
    }

    pub fn hovered(&self) -> Option<u32> {
        self.hover
    }

    pub(crate) fn presses(&self) -> bool {
        self.press.is_some()
    }

    pub(crate) fn hold_deadline(&self) -> Option<f64> {
        self.press.as_ref()?.due
    }

    pub fn press_look(&self) -> Option<u32> {
        self.press_look
    }

    pub(crate) fn take_press_point(&mut self) -> Option<(u32, Point)> {
        self.press_point.take()
    }

    pub(crate) fn take_text_action(&mut self) -> Option<Box<super::text_actions::TextActionHit>> {
        self.links.tapped.take()
    }

    pub(crate) fn check_press_target(&mut self, window: bool, topmost: bool) {
        if let Some(press) = &mut self.press {
            press.state.checks_window_hit |= window;
            press.state.checks_topmost = topmost;
        }
    }

    pub(crate) fn window_press(&self) -> Option<u32> {
        let press = self.press.as_ref()?;
        press.state.checks_window_hit.then_some(press.instance)
    }

    pub(crate) fn presses_link(&self) -> bool {
        self.links.takes_press()
    }

    fn set_press_look(&mut self, id: Option<u32>) {
        if self.press_look != id {
            self.press_look = id;
            self.changes.push(Change::PressLook(id));
        }
    }

    pub(crate) fn ask_for_hover(&mut self) {
        if self.hover_is_removed {
            self.changes.push(Change::SearchHoverAgain);
        }
    }

    pub fn needs_hover_search(&self) -> bool {
        self.hover.is_none() && self.changes.contains(&Change::SearchHoverAgain)
    }

    pub(crate) fn report(&mut self, changes: Vec<Change>) {
        self.changes = changes;
    }

    pub(crate) fn drags(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.active)
    }

    pub(crate) fn forget_drag(&mut self) {
        self.drag = None;
    }

    pub(crate) fn holds_link(&self) -> bool {
        self.links.takes_press()
    }

    pub(super) fn changes_mut(&mut self) -> &mut [Change] {
        &mut self.changes
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    fn switch_below(&mut self, scene: &Scene<'_>, point: Point, owner: u32) -> Option<(u32, Point)> {
        let found = self.hit(scene, point, |_, t| t.control.kind == Kind::Toggle && !t.control.disabled)?;
        let mut id = found.instance;
        while id != owner {
            id = scene.tree.nodes.get(id as usize)?.parent.filter(|p| *p < id)?;
        }
        Some((found.instance, found.point))
    }

    pub fn kept_side(&self, id: crate::identity::InstanceId) -> Option<bool> {
        self.switch_choices.iter().find(|choice| choice.id == id).map(|choice| choice.side)
    }

    pub fn held_switch(&self) -> Option<(u32, Option<(bool, f64)>)> {
        let Tracking::Switch(drag, toggle) = self.press.as_ref()?.tracking else {
            return None;
        };
        Some((toggle, drag.dragged.then_some((drag.side, drag.offset))))
    }

    pub(crate) fn hit(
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

    fn drag_hit(&mut self, scene: &Scene<'_>, point: Point) -> Option<Hit> {
        let hit = self.hit(scene, point, |_, t| t.on_drag.is_some() && !t.control.disabled)?;
        (!self.yields(scene, hit.instance, point, false)).then_some(hit)
    }

    pub(crate) fn finger_reach(&mut self, scene: &Scene<'_>, point: Point, in_scroll: bool, session: &crate::session::Session<'_>) -> Reach {
        let control = pressed(&mut self.walk, scene, point).and_then(|hit| {
            let at = hit.instance as usize;
            Some((crate::layout::tree::Kind::from_code(session.instances()[at].kind)?, scene.targets[at].control.disabled))
        });
        let mut targets = super::gesture::Targets { control, ..Default::default() };
        if let Some(hit) = self.drag_hit(scene, point) {
            targets.draggable = true;
            targets.long_press = scene.targets[hit.instance as usize].control.long_press.is_some();
            targets.scrolling = in_scroll || self.hit(scene, point, |_, t| {
                t.scroll.is_some_and(|s| s.furthest > 0.) && !(t.scroll_policy.pager && t.control.disabled)
            }).is_some();
            targets.menu = !targets.long_press && !targets.scrolling
                && self.hit(scene, point, |_, t| t.on_menu.is_some() && !t.control.disabled).is_some();
        }
        targets.reach()
    }

    pub(crate) fn menu_hit(&mut self, scene: &Scene<'_>, point: Point) -> Option<Hit> {
        let hit = self.hit(scene, point, |_, t| t.on_menu.is_some() && !t.control.disabled)?;
        (!self.yields(scene, hit.instance, point, false)).then_some(hit)
    }

    pub fn batch<'a>(
        &'a mut self,
        scene: &mut Scene<'_>,
        events: &[TimedInput<'_>],
    ) -> &'a [Change] {
        self.batch_with(scene, events, |_, _, _, _, _, _| false)
    }

    pub(super) fn batch_with(
        &mut self,
        scene: &mut Scene<'_>,
        events: &[TimedInput<'_>],
        mut intercept: impl FnMut(&mut HitWalk, &Scene<'_>, &TimedInput<'_>, &mut LinkPress, &mut Vec<Change>, bool) -> bool,
    ) -> &[Change] {
        self.changes.clear();
        self.holds_shift = false;
        self.keeps_page = false;
        self.repeats_key = false;
        self.links.begin_batch();
        self.pending_field = None;
        self.bar_time = events.first().map_or(self.bar_time, |input| input.time);
        self.follow_steps(scene, events);
        let mut missed = Vec::new();
        let mut keeps_focus = false;
        let mut is_held = false;
        for (position, input) in events.iter().enumerate() {
            is_held |= matches!(input.event, Input::MovePress { .. });
            let input = &mut input.clone();
            if let Input::Wheel {
                phase, momentum, ..
            } = input.event
            {
                self.begin_wheel(phase, momentum);
            }
            let rolls = matches!(input.event, Input::Wheel { .. });
            self.links.follow(&input.event);
            if matches!(input.event, Input::CancelScroll)
                || matches!(input.event, Input::Press { .. } | Input::ClickPress { .. })
                    && (self.wheel_lifted || self.wheel_owner.is_none())
            {
                self.stop_glide();
            }
            self.bar_time = input.time;
            self.aim_bar(scene, input.event, is_held);
            if let Some(tips) = &mut self.tips {
                match input.event {
                    Input::ContextMenu { .. } => tips.leave_for_menu(),
                    event if event.closes_tooltip() => tips.dismiss(),
                    _ => (),
                }
            }
            if (self.edge.is_some() || self.wheel_pulled) && self.follow_edge(scene, input) {
                continue;
            }
            if !rolls && intercept(&mut self.walk, scene, input, &mut self.links, &mut self.changes, keeps_focus) {
                continue;
            }
            if self.follow_bar(scene, input.event) {
                if let Input::Release { point, cancelled, .. } = input.event {
                    self.show_bar(scene, Some(point));
                    if !cancelled {
                        self.hover(scene, point, None, true, true, input.time);
                    }
                }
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
                    if let Some(hit) = self.menu_hit(scene, point) {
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
                    if self.press_bar(scene, point, input.time) {
                        continue;
                    }
                    let clicks = if let Input::ClickPress { clicks, .. } = input.event {
                        if let Some(id) = self.focus
                            && scene
                                .targets
                                .get(id as usize)
                                .is_some_and(|t| t.control.kind != Kind::Field)
                            && !keeps_focus && !scene.declines_focus_at(&mut self.walk, point)
                        {
                            self.set_focus(None);
                        }
                        clicks
                    } else {
                        1
                    };
                    if !self.links.uncovers()
                        && let Some(hit) = pressed(&mut self.walk, scene, point)
                        && let t = scene.targets[hit.instance as usize]
                        && t.takes_press()
                    {
                        if clicks > 1 && t.table_row_activation && !t.keeps_press() {
                            continue;
                        }
                        let state = PointerPress::new(t.control, point, t.checks_window);
                        if t.is_picker {
                            if t.picks_color() {
                                let instance = hit.instance;
                                self.changes.push(Change::TouchColor { instance, touch: ColorTouch::Press(hit.point) });
                                self.press = Some(Press { tracking: Tracking::Color, instance, state, due: None });
                            }
                            continue;
                        }
                        let switch = match t.control.kind {
                            Kind::Toggle if !t.control.disabled => Some((hit.instance, hit.point)),
                            Kind::Toggle => None,
                            _ => self.switch_below(scene, point, hit.instance),
                        };
                        let tracking = match t.control.kind {
                            _ if switch.is_some() => {
                                let Some((toggle, at)) = switch else { continue };
                                let below = scene.targets[toggle as usize];
                                if toggle != hit.instance {
                                    self.drag = None;
                                }
                                let shown = below.chosen.unwrap_or(below.toggled);
                                let drag = super::widgets::ToggleDrag::new(at, shown, below.toggled);
                                Tracking::Switch(drag, toggle)
                            }
                            Kind::Slider => {
                                let Some((index, p)) = scene.slider_hit(hit) else {
                                    continue;
                                };
                                if matches!(input.event, Input::ClickPress { clicks: 1, .. }) {
                                    self.move_scrub_hover(scene, t.scrub_hover.then_some((index, p)));
                                }
                                let Some(slide) = scene.sliders[index].press(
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
                                        if self.steps.press(t.identity, c, p, self.effects(), input.time) {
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
                            due: t
                                .control
                                .hold_delay(0.35)
                                .filter(|_| t.control.kind != Kind::Field && !self.links.takes_press())
                                .map(|delay| input.time + delay),
                        });
                        if t.press_feedback || t.state_content && !t.control.disabled {
                            self.press_point = Some((hit.instance, hit.point));
                            self.set_press_look(Some(hit.instance));
                        }
                        if state.activates_on_press
                            && t.control.can_activate()
                            && !matches!(t.control.kind, Kind::Field | Kind::Segments | Kind::ChartPreview | Kind::ChartLegend)
                        {
                            self.changes.push(Change::Activate {
                                instance: hit.instance,
                                local: Some(hit.point),
                            });
                        }
                    }
                }
                Input::MovePress { point, threshold } => {
                    let effects = self.effects();
                    if let Some(id) = self.press.as_ref().map(|p| p.instance)
                        && let Some(t) = scene.targets.get(id as usize)
                        && (t.press_feedback || t.state_content)
                    {
                        let shown = (!t.control.disabled || t.press_feedback && t.control.kind != Kind::Button)
                            && self.hit(scene, point, |i, _| i == id).is_some();
                        self.set_press_look(shown.then_some(id));
                    }
                    if let Some(press) = &mut self.press {
                        let threshold = self.drag.as_ref()
                            .and_then(|drag| scene.targets.get(drag.instance as usize)?.drag_threshold)
                            .unwrap_or(threshold);
                        press.state.travel.move_to(point, threshold);
                        let id = press.instance;
                        if let Some(&t) = scene.targets.get(id as usize)
                            && !matches!(press.tracking, Tracking::None)
                            && let Some(mut p) =
                                self.walk.local_point(&scene.tree, scene.root, id, point)
                        {
                            let frame = scene.tree.nodes[id as usize].frame;
                            let choice = ChoiceInput::find(scene.choices, id);
                            if let Tracking::Switch(_, toggle) = press.tracking {
                                if let Some(&below) = scene.targets.get(toggle as usize)
                                    && let Some(p) = self.walk.local_point(&scene.tree, scene.root, toggle, point)
                                {
                                    press.tracking.toggle(below, p, &mut self.changes);
                                }
                            } else if let Tracking::Titles(titles) = &mut press.tracking {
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
                                    self.steps.drag(t.identity, choice, p, effects, input.time);
                                }
                            } else if let Tracking::Color = press.tracking {
                                if t.picks_color() {
                                    self.changes.push(Change::TouchColor { instance: id, touch: ColorTouch::Drag(p) });
                                }
                            } else if let Tracking::Slider(slide) = &mut press.tracking {
                                if t.control.mirrored {
                                    p.x = frame.width - p.x;
                                }
                                if let Some(slider) = SliderInput::find(scene.sliders, id) {
                                    slide.moved(slider, p, &mut self.scrub, &mut self.changes);
                                }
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
                        let still = if press.state.checks_window_hit {
                            window_hit && press.state.travel.allows_window_hold(point)
                                && (!press.state.checks_topmost || pressed(&mut self.walk, scene, point).is_some_and(|h| h.instance == press.instance))
                        } else {
                            press.state.travel.allows_long_press(point)
                        };
                        if still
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
                    if let Tracking::Color = press.tracking {
                        let touch = if cancelled || !t.picks_color() || self.walk.local_point(&scene.tree, scene.root, id, point).is_none() {
                            ColorTouch::Cancel
                        } else {
                            ColorTouch::Release
                        };
                        self.changes.push(Change::TouchColor { instance: id, touch });
                        continue;
                    }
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
                            let choice = ChoiceInput::find(scene.choices, id);
                            self.steps.release(t.identity, choice, self.effects(), input.time);
                        }
                        continue;
                    }
                    if let Tracking::Switch(d, toggle) = &press.tracking
                        && d.dragged
                    {
                        self.changes.push(Change::EndSwitchPreview { instance: *toggle });
                    }
                    let activated = if t.table_row_activation { c.tap_on_press } else { press.state.activates_on_press };
                    if cancelled
                        || self.links.takes_press()
                        || press.state.held
                        || activated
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
                        && let Tracking::Switch(_, toggle) = press.tracking
                        && let Some(&below) = scene.targets.get(toggle as usize)
                        && press.tracking.release_toggle(
                            id,
                            c,
                            below,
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
                    if press.state.checks_topmost && pressed(&mut self.walk, scene, point).is_none_or(|hit| hit.instance != id) {
                        continue;
                    }
                    let local = if press.state.checks_window_hit {
                        window_local
                    } else {
                        self.hit(scene, point, |id, _| id == press.instance)
                            .map(|h| h.point)
                    };
                    if let Some(local) = local {
                        let change = match press.tracking {
                            Tracking::Switch(_, toggle) if toggle != id => {
                                let switch = scene.targets[toggle as usize];
                                Change::Turn {
                                    instance: id,
                                    toggle,
                                    side: !switch.chosen.unwrap_or(switch.toggled),
                                    local,
                                }
                            }
                            _ => Change::Activate {
                                instance: id,
                                local: Some(local),
                            },
                        };
                        self.changes.push(change);
                    }
                }
                Input::ReportSteps | Input::Leave => {
                    let Self { steps, changes, .. } = self;
                    let until = if matches!(input.event, Input::Leave) { f64::INFINITY } else { input.time };
                    steps.report(until, |id, index| {
                        if let Some(at) = scene.targets.iter().position(|t| t.identity == id) {
                            let instance = at as u32;
                            changes.push(Change::Pick { instance, index });
                        }
                    });
                }
                Input::DragBegin { point } => {
                    self.drag = None;
                    if let Some(hit) = self.drag_hit(scene, point)
                        && !pressed(&mut self.walk, scene, point).is_some_and(|p| scene.targets[p.instance as usize].keeps_drag())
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
                        if let Some(press) = &mut self.press {
                            press.due = None;
                            if matches!(press.tracking, Tracking::None) {
                                self.press = None;
                                self.set_press_look(None);
                            }
                        }
                    }
                    if ended {
                        self.drag = None;
                    }
                }
                Input::HostPress { missed: ids, keeps_focus: keep } => {
                    keeps_focus = keep;
                    if ids.is_empty() { continue }
                    for (i, target) in scene.targets.iter().enumerate() {
                        if ids.binary_search(&target.identity.0).is_ok()
                            && let Some(node) = scene.tree.nodes.get_mut(i)
                            && !node.hidden
                        {
                            missed.push(i);
                            node.hidden = true;
                        }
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
                        && !pressed(&mut self.walk, scene, point).is_some_and(|hit| scene.targets[hit.instance as usize].keeps_press())
                        && let Some(hit) = self.hit(scene, point, |_, t| {
                        t.on_press.is_some() && !t.control.disabled
                    }) && !self.yields(scene, hit.instance, point, false)
                        && let Some(action) = scene.targets[hit.instance as usize].on_press
                    {
                        let local =
                            self.walk
                                .press_point(scene, hit.instance, point, Some(hit.point));
                        self.press_handler = Some((hit.instance, point));
                        self.changes.push(Change::PressHandler {
                            instance: hit.instance,
                            action,
                            pressed: true,
                            local,
                        });
                    }
                }
                Input::PressHandlerEnd { point } => self.end_press_handler(scene, point),
                Input::DoubleTap { point, clicks } => {
                    let pressed = self.press.as_ref().and_then(|press| scene.targets.get(press.instance as usize));
                    if clicks == 2
                        && !self.drag.as_ref().is_some_and(|drag| drag.active)
                        && !self.press.as_ref().is_some_and(|press| press.state.travel.is_drag)
                        && !pressed.is_some_and(|t| t.control.keeps_double_click())
                        && scene.bar_at(&mut self.walk, point).is_none()
                        && let Some(hit) = self.hit(scene, point, |_, t| {
                            t.picks_color() || t.on_double_tap.is_some() && !t.control.disabled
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
                    self.title_wheel = Default::default();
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
                Input::ForgetScrub => self.scrub.clear_active(),
                Input::CancelPress => {
                    self.drag = None;
                    self.cancel_tracking(scene);
                }
                Input::Hover {
                    point,
                    leave_local,
                    content_changed,
                } => {
                    if !is_held && !content_changed && self.press.is_some() {
                        self.cancel_tracking(scene);
                    }
                    let relights = content_changed || !is_held || self.presses_view(scene);
                    self.hover(scene, point, leave_local, content_changed, relights, input.time);
                }
                Input::HoverAction { point, slide } => {
                    self.leave_removed();
                    let place = scene.slide(slide);
                    let hit = point.and_then(|p| self.hover_targets(scene, p, 1).targets[0]);
                    self.hover_action(scene, hit.map(|h| Hit { instance: h.instance, point: h.local }), None, point, false);
                    scene.put_back(place);
                }
                Input::LeaveHover(point) => {
                    self.leave_removed();
                    self.hover_action(scene, None, None, Some(point), false);
                }
                Input::LeaveLook => {
                    self.set_press_look(None);
                    if let Some(tips) = &mut self.tips {
                        tips.aim(None, None, input.time);
                    }
                    if self.hover_color.take().is_some() {
                        self.changes.push(Change::HoverColor(None));
                    }
                    if self.hover_content.take().is_some() {
                        self.changes.push(Change::HoverContent(None));
                    }
                    self.scrub_hover(scene, None);
                }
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
                        let scrolled = self.bars.scrolled;
                        scene.reveal_focus(id, |scene, instance, delta| {
                            if let Some(s) = scene.targets[instance as usize].scroll.as_mut()
                                && s.move_by(delta)
                            {
                                let state = *s;
                                self.dynamics.forget(instance);
                                self.publish_scroll(scene, instance, state);
                            }
                        });
                        self.bars.scrolled = scrolled;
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
                    let phased = phase != Phase::None || momentum != Phase::None && self.glide.is_none();
                    let lifts = !std::mem::replace(&mut self.wheel_phased, phased)
                        && precise
                        && phase == Phase::Ended
                        && (dx, dy) == (0., 0.);
                    if momentum == Phase::None {
                        if phase == Phase::Cancelled && self.glide.is_some() {
                            self.stop_glide();
                        } else if !lifts {
                            self.glide = (!phased).then(Default::default);
                        }
                    } else if self.glide.is_some() {
                        if let Some(field) = self.turned_field(scene) {
                            self.turn_tokens(scene, field, -dy, momentum);
                        } else {
                            self.glide(scene, point, Point { x: dx, y: dy }, input.time);
                        }
                        continue;
                    }
                    if precise {
                        self.wheel_roll = None;
                    }
                    if precise
                        && momentum == Phase::None
                        && (self.continue_row_swipe(dx, inverted, phase, input.time)
                            || self.continue_view_swipe(scene, dx, phase, input.time))
                    {
                        continue;
                    }
                    if self.drops_swipe && precise && momentum == Phase::None {
                        if phase == Phase::None && self.wheel_router.locked(input.time) {
                            self.wheel_router.claim(input.time);
                            self.changes.push(Change::Consumed);
                            continue;
                        }
                        self.drops_swipe = false;
                    }
                    let field = if momentum == Phase::None {
                        self.tokens_under(scene, point, dx, dy)
                    } else {
                        self.turned_field(scene)
                    };
                    if field.is_none() && self.wheel_blocked(scene, point) {
                        self.changes.push(Change::Consumed);
                        continue;
                    }
                    let mut route = std::mem::take(&mut self.scroll);
                    let (target, resolved, owner, _) = route.bindings();
                    let implicit = self.host_wheel && precise && phase == Phase::None && momentum == Phase::None;
                    if momentum == Phase::None && let Some(last) = self.handler_glide.take()
                        && let ScrollOutcome::Deliver { instance, phase, momentum } = route.route(Phase::None, Phase::Ended, || None)
                        && let Some(action) = scene.targets.get(instance as usize).and_then(|t| t.on_scroll)
                        && let Some(local) = self.walk.local_point(&scene.tree, scene.root, instance, last)
                    {
                        self.changes.push(Change::Wheel {
                            instance, action, delta: Point::default(), local, phase, momentum,
                            time: input.time, precise: true, modifiers, inverted,
                        });
                    }
                    if implicit && resolved && target.is_none() && self.wheel_handler(scene, point).is_some()
                        && self.hit(scene, point, |_, t| t.scroll.is_some()).is_none()
                    {
                        self.scroll = route;
                        continue;
                    }
                    let handler_phase = if !implicit { phase } else if resolved { Phase::Changed } else { Phase::Began };
                    let handler_momentum = if self.host_wheel && owner.is_some() && momentum == Phase::Changed {
                        if self.handler_glide.replace(point).is_some() { momentum } else { Phase::Began }
                    } else {
                        self.handler_glide = None;
                        momentum
                    };
                    let outcome = route.route(handler_phase, handler_momentum, || {
                        if field.is_some() { None } else { self.wheel_handler(scene, point) }
                    });
                    self.scroll = route;
                    if momentum == Phase::None && (dx != 0. || dy != 0.) {
                        let taken = field.filter(|_| matches!(outcome, ScrollOutcome::Pass));
                        self.wheel_field = taken.map(|field| scene.targets[field as usize].identity);
                    }
                    match outcome {
                        ScrollOutcome::Pass => {
                            if phase == Phase::Cancelled || momentum == Phase::Cancelled {
                                self.title_wheel = Default::default();
                                self.wheel_router.reset();
                                self.wheel_owner = None;
                                self.wheel_field = None;
                            } else if lifts {
                                self.lift_wheel(scene, point, input.time);
                                if self.reduces_motion {
                                    self.stop_glide();
                                }
                                self.release_edge(scene, input.time);
                            } else {
                                if let Some(field) = field {
                                    let lines = if precise { 1. } else { WHEEL_LINE };
                                    self.turn_tokens(scene, field, -dy * lines, momentum);
                                    continue;
                                }
                                if intercept(&mut self.walk, scene, input, &mut self.links, &mut self.changes, keeps_focus) {
                                    continue;
                                }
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
                                let event = super::segments_wheel::WheelEvent {
                                    phase: phase.flags(),
                                    momentum: momentum.flags(),
                                    delta: Point { x: dx, y: dy },
                                    ..Default::default()
                                };
                                let Some(delta) =
                                    self.wheel_titles(scene, point, event, precise, input.time)
                                else {
                                    self.changes.push(Change::Consumed);
                                    continue;
                                };
                                self.wheel_containers(
                                    scene,
                                    point,
                                    delta,
                                    precise,
                                    momentum == Phase::None,
                                    input.time,
                                );
                                if phase == Phase::Ended {
                                    self.release_edge(scene, input.time);
                                }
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
                                self.glide = None;
                                if self.host_wheel { self.changes.push(Change::Consumed); }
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
                Input::HoldShift | Input::KeepPage | Input::RepeatsKey => {}
                Input::DropSwipe => {
                    let router = std::mem::take(&mut self.wheel_router);
                    self.drops_swipe = self.row_swipe.is_some() || self.view_swipe.is_some();
                    self.continue_row_swipe(0., true, Phase::Cancelled, input.time);
                    self.view_swipe = None;
                    self.wheel_router = router;
                }
                Input::SwipeRules { late, refused } => {
                    (self.late_swipe, self.refused_swipes) = (late, refused);
                }
                Input::LiftSpeed { velocity } => self.lift_speed = velocity,
                Input::HostBounces(bounces) => {
                    self.host_stops_bounce = !bounces;
                    if !bounces {
                        self.drop_edge(scene);
                    }
                }
                Input::HostRests(rests) => {
                    self.host_wheel = true;
                    self.host_rests = rests;
                }
                Input::StretchEdge { point, delta, vertical } => {
                    use super::wheel::Axis;
                    let along = if vertical { Axis::Vertical } else { Axis::Horizontal };
                    self.stretch_edge(scene, point, delta, along, None, input.time);
                }
                Input::WheelRules { rolls, embedded } => {
                    self.rolls_wheel = rolls;
                    self.wheel_in_child = embedded;
                    if !rolls {
                        self.wheel_roll = None;
                    }
                }
                Input::WheelFrame => {
                    self.roll_wheel(scene, input.time);
                    if self.wheel_roll.is_some() || self.edge.is_some() {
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
                    let next = FocusOrder::step(scene.focus_order, scene.focus_left_out, self.focus, forward);
                    self.set_focus(next);
                    if let Some(target) = next.and_then(|id| scene.targets.get(id as usize))
                        && target.control.kind == Kind::Field
                    {
                        self.pending_field.get_or_insert(position);
                    }
                }
                Input::Key(key) => {
                    if key == "escape"
                        && self
                            .press
                            .as_ref()
                            .is_some_and(|press| matches!(&press.tracking, Tracking::Switch(..)))
                    {
                        self.cancel_tracking(scene);
                        self.press = None;
                        self.changes.push(Change::Consumed);
                        continue;
                    }
                    let focused = self.focus.and_then(|at| Some((at, *scene.targets.get(at as usize)?)));
                    match focused {
                        None => self.scroll_by_key(scene, key),
                        Some((instance, t)) => match focused_key(key, t.control) {
                            KeyResult::Select(right) => {
                                if let Some(index) = ChoiceInput::find(scene.choices, instance).and_then(|choice| choice.neighbour(right)) {
                                    self.changes.push(Change::TouchTitles { instance, touch: Touch::Reveal(index) });
                                    self.changes.push(Change::Pick { instance, index });
                                } else {
                                    self.changes.push(Change::Consumed);
                                }
                            }
                            KeyResult::Pass if t.control.kind == Kind::Field => (),
                            KeyResult::Pass => self.scroll_by_key(scene, key),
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
                    self.edge.take_if(|edge| edge.instance == id);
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
        for i in missed { scene.tree.nodes[i].hidden = false; }
        self.follow_bar(scene, Input::ReportSteps);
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

    pub(crate) fn pinch_handler(&mut self, scene: &Scene<'_>, kind: Pinch, point: Point) -> Option<u32> {
        self.hit(scene, point, |_, t| {
            kind.action(t).is_some() && !t.control.disabled
        })
        .filter(|h| !self.yields(scene, h.instance, point, false))
        .map(|h| h.instance)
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
                .or_else(|| self.pinch_handler(scene, kind, point));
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
        !self.steps.is_empty() || self.edge.is_some() || self.holds_bar()
    }

    pub(crate) fn step_thumb(&self, id: InstanceId) -> Option<&super::step_slider::StepSlider> {
        self.steps.thumb(id)
    }

    pub(crate) fn step_wake(&self, time: f64) -> Option<f64> {
        self.steps.wake(time)
    }

    pub fn steps_move(&self, time: f64) -> bool {
        self.edge.is_some() || self.step_wake(time).is_some_and(|wait| wait <= crate::display::FRAME)
    }

    pub fn thumbs(&mut self, time: f64) -> Vec<(InstanceId, ThumbLook)> {
        self.steps.looks(time)
    }

    fn effects(&self) -> Effects {
        Effects {
            calm: self.reduces_motion,
            glass: !self.reduces_transparency,
        }
    }

    pub fn held_titles(&self) -> Option<u32> {
        let press = self.press.as_ref()?;
        matches!(press.tracking, Tracking::Titles(_)).then_some(press.instance)
    }

    pub(crate) fn follow_steps(&mut self, scene: &Scene<'_>, events: &[TimedInput<'_>]) {
        if let Some(event) = events.first() {
            let effects = self.effects();
            self.steps.follow(event.time, effects, |id, pressed| {
                let at = scene.targets.iter().position(|t| t.identity == id)?;
                let control = scene.targets[at].control;
                if control.disabled || pressed && control.busy {
                    return None;
                }
                ChoiceInput::find(scene.choices, at as u32)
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

    fn wheel_titles(
        &mut self,
        scene: &Scene<'_>,
        point: Point,
        event: super::segments_wheel::WheelEvent,
        precise: bool,
        time: f64,
    ) -> Option<Point> {
        if scene.choices.is_empty() || precise && self.wheel_router.locked(time) {
            return Some(event.delta);
        }
        let mut wheel = std::mem::take(&mut self.title_wheel);
        let mut find = || {
            let hit = self.hit(scene, point, |id, t| {
                t.control.kind == Kind::Segments
                    && ChoiceInput::find(scene.choices, id).is_some_and(|c| c.overflow() > 0.)
            })?;
            let overflow = ChoiceInput::find(scene.choices, hit.instance)?.overflow();
            Some((scene.targets[hit.instance as usize].identity, overflow))
        };
        let mut scrolled = None;
        let scroll = |id, distance| scrolled = Some((id, distance));
        let left = if precise && event.phase.0 == 0 && event.momentum.0 == 0 {
            match find() {
                Some((id, _)) => wheel.turn(id, event.delta, time, self.wheel_router.timeout(), scroll),
                None => Some(event.delta),
            }
        } else {
            wheel.route(event, find, scroll)
        };
        self.title_wheel = wheel;
        if let Some((id, distance)) = scrolled {
            self.scroll_titles(scene, id, distance * if precise { 1. } else { WHEEL_LINE });
        }
        left
    }

    pub(super) fn scroll_titles(&mut self, scene: &Scene<'_>, id: crate::identity::InstanceId, distance: f64) {
        if let Some(at) = scene.targets.iter().position(|t| t.identity == id) {
            self.changes.push(Change::TouchTitles {
                instance: at as u32,
                touch: Touch::Scroll(distance),
            });
            if let Some(glide) = &mut self.glide {
                glide.owner = Some(id);
            }
        }
    }

    fn lift_wheel(&mut self, scene: &mut Scene<'_>, point: Point, time: f64) {
        let mut scrolled = None;
        let left = self.title_wheel.finish(|id, distance| scrolled = Some((id, distance)));
        if let Some((id, distance)) = scrolled {
            self.scroll_titles(scene, id, distance);
        }
        if let Some(delta) = left {
            self.wheel_containers(scene, point, delta, true, true, time);
        }
    }

    fn cancel_tracking(&mut self, scene: &mut Scene<'_>) {
        self.set_press_look(None);
        self.steps.cancel();
        if let Some(Press {
            tracking: Tracking::Switch(d, toggle),
            ..
        }) = &self.press
            && d.dragged
        {
            self.changes.push(Change::EndSwitchPreview {
                instance: *toggle,
            });
        }
        if let Some(Press { instance, tracking: Tracking::Color, .. }) = self.press {
            self.changes.push(Change::TouchColor { instance, touch: ColorTouch::Cancel });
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

    fn begin_wheel(&mut self, phase: Phase, momentum: Phase) {
        if phase == Phase::Began || self.wheel_lifted && momentum == Phase::None {
            self.wheel_router.reset();
            self.wheel_owner = None;
        }
        if momentum == Phase::None {
            self.wheel_lifted = phase == Phase::Ended;
        }
    }

    pub(crate) fn pressed_bar(&self) -> Option<u32> {
        self.press.as_ref().filter(|_| self.holds_bar()).map(|press| press.instance)
    }

    pub(crate) fn holds_thumb(&self) -> bool {
        matches!(&self.press, Some(p) if matches!(p.tracking, Tracking::Bar(Some(_), _)))
    }

    fn holds_bar(&self) -> bool {
        matches!(&self.press, Some(p) if matches!(p.tracking, Tracking::Bar(..)))
    }

    fn aim_bar(&mut self, scene: &Scene<'_>, event: Input<'_>, is_held: bool) {
        let is_key = matches!(event, Input::Key(_));
        self.holds_shift &= is_key || matches!(event, Input::Press { .. } | Input::ClickPress { .. } | Input::RepeatsKey);
        self.repeats_key &= is_key || matches!(event, Input::HoldShift);
        self.rests_at = match event {
            Input::Hover { point, content_changed, .. } if !is_held => Some(point).filter(|_| !content_changed || self.rests_at.is_some()),
            Input::Release { point, .. } => self.pointer.map(|_| point),
            Input::Press { .. } | Input::ClickPress { .. } | Input::MovePress { .. } | Input::DragMove { .. } => None,
            Input::Leave | Input::LeaveLook => None,
            _ => self.rests_at,
        };
        match event {
            Input::MovePress { .. } | Input::DragMove { .. } => self.bars_are_frozen = !self.holds_bar(),
            Input::Release { .. } | Input::CancelPress => self.bars_are_frozen = false,
            Input::Hover { point, content_changed, .. } => {
                self.bars_are_frozen &= content_changed || is_held;
                if !content_changed && !is_held && self.holds_bar() {
                    self.press = None;
                }
                self.pointer = Some(point);
                self.show_bar(scene, Some(point));
            }
            Input::Leave => {
                self.pointer = None;
                self.show_bar(scene, None);
            }
            Input::HoldShift => self.holds_shift = true,
            Input::KeepPage => self.keeps_page = true,
            Input::RepeatsKey => self.repeats_key = true,
            _ => {}
        }
    }

    fn scroll_by_key(&mut self, scene: &Scene<'_>, key: &str) {
        let back = std::mem::take(&mut self.holds_shift);
        let glides = !std::mem::take(&mut self.repeats_key) && !matches!(key, "up" | "down");
        let KeysScroll { middle, first } = self.keys_scroll;
        let scrolled = |id: u32| {
            let scroll = scene.targets.get(id as usize)?.scroll?;
            (!scroll.horizontal && scroll.furthest > 0.).then_some(scroll)
        };
        let point = self.pointer.unwrap_or(middle);
        let under = self.walk.first(&scene.tree, scene.root, point, |hit| scrolled(hit.instance).is_some());
        if let Some(instance) = under.map(|hit| hit.instance).or(first)
            && let Some(scroll) = scrolled(instance)
            && let Some(step) = scroll_step(key, back, scroll.page_length, true)
        {
            self.dynamics.forget(instance);
            if glides {
                self.wheel_roll = None;
            }
            self.bars.scrolled = Some((scene.targets[instance as usize].identity, self.bar_time));
            self.changes.extend([Change::ScrollByKey { instance, step, glides }, Change::Consumed]);
        }
    }

    fn show_bar(&mut self, scene: &Scene<'_>, point: Option<Point>) {
        if !self.holds_bar() {
            let point = point.filter(|_| !self.bars_are_frozen);
            let found = point.and_then(|point| scene.bar_at(&mut self.walk, point));
            self.bars.show(found.map(|bar| scene.targets[bar.0 as usize].identity), self.bar_time);
        }
    }

    fn press_bar(&mut self, scene: &mut Scene<'_>, point: Point, time: f64) -> bool {
        let Some((instance, y, mut s, bar)) = scene.bar_at(&mut self.walk, point) else {
            return false;
        };
        let (knob, length) = bar.knob(s.value, self.bar_scale);
        let grab = match Scroller::press(y, knob, length, std::mem::take(&mut self.holds_shift), s.page_length) {
            ScrollerPress::Holds { grab, moves } => {
                if moves {
                    s.settle(bar.offset(y, grab, length));
                }
                Some(grab)
            }
            ScrollerPress::Pages(distance) => {
                if !std::mem::take(&mut self.keeps_page) {
                    s.move_by(distance);
                }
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
        self.bars.shown = Some(scene.targets[instance as usize].identity);
        self.move_scroll(scene, instance, s);
        self.hover(scene, point, None, false, true, time);
        true
    }

    pub(super) fn move_scroll(&mut self, scene: &mut Scene<'_>, instance: u32, s: ScrollPosition) {
        self.dynamics.forget(instance);
        let target = &mut scene.targets[instance as usize];
        *(if target.tokens.is_some() { &mut target.tokens } else { &mut target.scroll }) = Some(s);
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
            Input::ReportSteps | Input::Leave => (),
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
                let (knob, length) = bar.knob(s.value, self.bar_scale);
                let offset = bar.offset(p.y, grab, length);
                let aligned = s.value == s.clamp(s.value) && (knob + grab * length - p.y).abs() <= 1e-6;
                if !aligned && (offset - s.value).abs() > 0.01 {
                    s.settle(offset);
                    self.move_scroll(scene, id, s);
                }
            } else {
                *held = None;
            }
        }
        !matches!(event, Input::ReportSteps | Input::Leave)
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
                .press_point(scene, instance, point.unwrap_or(start), None);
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

    pub(crate) fn wheel_axis(&self) -> Option<super::wheel::Axis> {
        self.wheel_router.axis
    }

    pub(crate) fn wheel_handler(&mut self, scene: &Scene<'_>, point: Point) -> Option<u32> {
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
    }

    pub(crate) fn wheel_blocked(&mut self, scene: &Scene<'_>, point: Point) -> bool {
        self.swallower(scene, point).is_some()
    }

    fn swallower(&mut self, scene: &Scene<'_>, point: Point) -> Option<u32> {
        if !scene.targets.get(scene.root as usize).is_some_and(|t| t.swallows_in_tree) {
            return None;
        }
        let hit = self.hit(scene, point, |_, _| true).filter(|hit| !scene.targets[hit.instance as usize].control.busy)?;
        scene.above(hit.instance).find(|&at| scene.targets[at as usize].swallows_scroll)
    }

    /// True when the topmost drawn view under `point` is a view flagged with
    /// `blocksPaging`, or sits inside one. A swipe that starts there must not page a `Pager`.
    pub(crate) fn paging_blocked(&mut self, scene: &Scene<'_>, point: Point) -> bool {
        if !scene.targets.get(scene.root as usize).is_some_and(|t| t.blocks_paging_in_tree) {
            return false;
        }
        self.hit(scene, point, |_, _| true)
            .is_some_and(|hit| scene.above(hit.instance).any(|at| scene.targets[at as usize].blocks_paging))
    }

    fn tokens_under(&mut self, scene: &Scene<'_>, point: Point, dx: f64, dy: f64) -> Option<u32> {
        let turns = dy != 0. && dy.abs() >= dx.abs();
        if !turns || scene.targets.iter().all(|t| t.tokens.is_none()) {
            return None;
        }
        let (mut is_covered, mut has_handler) = (false, false);
        let found = self.walk.first(&scene.tree, scene.root, point, |hit| {
            let Some(t) = scene.targets.get(hit.instance as usize) else { return false };
            if t.is_cursor_field {
                return true;
            }
            is_covered |= t.scroll.is_some();
            if t.on_scroll.is_some() && !t.control.disabled && !std::mem::replace(&mut has_handler, true) {
                is_covered |= !t.control.busy;
            }
            is_covered
        })?;
        let field = found.instance;
        let target = &scene.targets[field as usize];
        if is_covered || target.tokens.is_none() || target.control.busy {
            return None;
        }
        self.swallower(scene, point).is_none_or(|swallower| scene.above(field).any(|at| at == swallower)).then_some(field)
    }

    fn turned_field(&mut self, scene: &Scene<'_>) -> Option<u32> {
        let id = self.wheel_field?;
        let at = scene.targets.iter().position(|t| t.identity == id && t.tokens.is_some() && !t.control.busy);
        if at.is_none() {
            self.wheel_field = None;
        }
        at.map(|at| at as u32)
    }

    fn turn_tokens(&mut self, scene: &mut Scene<'_>, field: u32, distance: f64, momentum: Phase) {
        let Some(mut s) = scene.targets[field as usize].tokens else { return };
        if momentum == Phase::None {
            self.wheel_router.reset();
            self.wheel_owner = None;
        }
        let wanted = s.value + distance;
        if s.move_by(distance) {
            self.move_scroll(scene, field, s);
            if momentum != Phase::None && wanted == s.value {
                self.changes.push(Change::Consumed);
            }
        } else if momentum == Phase::None {
            self.changes.push(Change::Consumed);
        }
    }

    pub(crate) fn swipe_hit(&mut self, scene: &Scene<'_>, point: Point, row: bool, titles: bool) -> Option<Hit> {
        if !row {
            return self.hit(scene, point, |_, t| t.on_swipe.is_some() && !t.control.disabled);
        }
        let root = scene.targets.get(scene.root as usize)?;
        if !root.has_reveal_rows { return None; }
        let accepts_drag = root.has_reveal_drags && self.hit(scene, point, |id, t| {
            t.scroll.is_some_and(|s| s.horizontal && s.furthest > 1.) && !t.scroll_policy.pager
                || titles
                    && t.control.kind == Kind::Segments
                    && ChoiceInput::find(scene.choices, id).is_some_and(|c| c.overflow() > 0.)
        }).is_none();
        scene.reveal_hit(&mut self.walk, point, accepts_drag)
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
        if !self.late_swipe
            && let Some(hit) = self.swipe_hit(scene, point, true, true)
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
            let open = self.open_rows.iter().find(|(id, ..)| *id == t.identity);
            let refused = self.refused_swipes[usize::from(leading)] && !open.is_some_and(|(_, active, _)| *active);
            let offers = t.reveal_sides & (if leading { 1 } else { 2 }) != 0;
            use super::swipe::Resume;
            if !refused && match open.map_or(Resume::Ended, |(.., resumes)| resumes[usize::from(turned > 0.)]) {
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
            if !refused && !t.reveal_drag {
                self.passed_row = Some(start);
            }
        }
        let Some(hit) = self.swipe_hit(scene, point, false, true) else {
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

    pub(crate) fn held_swipe(&self) -> Option<super::swipe::Held> {
        use super::swipe::{Held, HeldKind};
        let samples = self.row_stream.samples.all();
        Some(match (self.row_swipe, self.view_swipe) {
            (Some(g), _) if self.streaming_row => {
                Held { kind: HeldKind::Drag, instance: g.instance, moved: g.translation, samples: samples.to_vec() }
            }
            (Some(g), _) => Held { kind: HeldKind::Row, instance: g.instance, moved: g.translation, samples: Vec::new() },
            (None, Some((instance, moved))) => Held { kind: HeldKind::View, instance, moved, samples: Vec::new() },
            (None, None) => return None,
        })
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
                && let Some(action) = t.on_swipe
                && let Some(direction) = super::swipe::view_direction(distance, !t.control.disabled, t.rtl)
            {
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
        pulls: bool,
        time: f64,
    ) {
        use super::wheel::Axis;
        if !precise || !self.wheel_router.locked(time) {
            self.wheel_owner = None;
        }
        if self.wheel_owner.is_some_and(|id| {
            let nodes = &scene.tree.nodes;
            scene
                .targets
                .get(id as usize)
                .is_none_or(|t| t.control.busy || t.scroll.is_none_or(|s| s.furthest <= 0.))
                || std::iter::successors(Some(id), |&child| {
                    nodes.get(child as usize)?.parent.filter(|&p| p < child)
                })
                .any(|at| nodes.get(at as usize).is_none_or(|node| node.hidden))
        }) {
            self.wheel_owner = None;
            self.wheel_router.reset();
        }
        let mut target = self.wheel_owner.or_else(|| {
            self.hit(scene, point, |_, t| t.scroll.is_some())
                .map(|h| h.instance)
        });
        self.wheel_chain.clear();
        if self.wheel_owner.is_none() && let Some(editor) = self.editor_wheel
            && self.hit(scene, point, |_, t| t.scroll.is_some() || t.is_cursor_field)
                .is_some_and(|hit| hit.instance == editor.instance && scene.targets[hit.instance as usize].identity == editor.id)
        {
            self.wheel_chain.push(editor);
        }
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
        let unit = if precise { 1. } else { WHEEL_LINE };
        let pixels = Point {
            x: delta.x * unit,
            y: delta.y * unit,
        };
        let mut router = std::mem::take(&mut self.wheel_router);
        let chain = std::mem::take(&mut self.wheel_chain);
        let before = self.changes.len();
        let rolls = !precise && self.rolls_wheel && !self.reduces_motion;
        let mut turned = None;
        let mut moved = None;
        let (axis, left) = router.route(&chain, pixels, precise, time, |step| {
            if let Some(editor) = &mut self.editor_wheel && step.instance == editor.instance {
                editor.offset = step.offset;
                self.changes.push(Change::Consumed);
                return;
            }
            let mut place = (step.instance, step.offset);
            let target = &scene.targets[step.instance as usize];
            if rolls && target.scroll.is_some_and(|s| !s.horizontal) {
                let Some(earlier) = turned.replace(place) else {
                    return;
                };
                place = earlier;
            }
            let (instance, offset) = place;
            moved = Some(instance);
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
                .filter(|t| self.editor_wheel.is_none_or(|editor| editor.id != t.id))
                .map(|t| t.instance);
        }
        if let Some((instance, offset)) = turned {
            let target = &mut scene.targets[instance as usize];
            let distance = target.scroll.as_mut().map_or(0., |s| {
                s.settle(s.clamp(s.value));
                offset - s.value
            });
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
        if pulls {
            let owner = turned.map(|(instance, _)| instance).or(moved).or_else(|| {
                let id = router.owner?;
                chain.iter().find(|t| t.id == id).map(|t| t.instance)
            });
            if let Some(glide) = &mut self.glide {
                glide.owner = owner.map(|id| scene.targets[id as usize].identity);
            }
            if precise && !self.wheel_in_child
                && (axis == Axis::Vertical || delta.x.abs() > delta.y.abs())
            {
                self.stretch_edge(scene, point, -left, axis, owner, time);
            }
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
        if !s.horizontal {
            self.bars.scrolled = Some((scene.targets[instance as usize].identity, self.bar_time));
        }
        scene.set_scroll_offset(instance, s);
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

    fn point_in_left_view(&mut self, scene: &Scene<'_>, p: Point) -> Option<Point> {
        let old = self.hover.filter(|_| !self.holds_bar())?;
        let hears_point = scene
            .targets
            .get(old as usize)
            .is_some_and(|t| t.hover_point);
        (hears_point && (self.bars_are_frozen || scene.bar_at(&mut self.walk, p).is_none()))
            .then(|| self.walk.point_inside(&scene.tree, scene.root, old, p))
            .flatten()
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
        self.move_scrub_hover(scene, hit.and_then(|h| scene.slider_hit(h)));
    }

    fn move_scrub_hover(&mut self, scene: &Scene<'_>, hit: Option<(usize, Point)>) {
        let next = hit.map(|(index, local)| {
            let slider = scene.sliders[index];
            (slider.scrubber, slider.hover_value(local))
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

    fn presses_view(&self, scene: &Scene<'_>) -> bool {
        self.press.as_ref().is_some_and(|press| {
            let is_slid = matches!(press.tracking, Tracking::Slider(_) | Tracking::Steps);
            !is_slid && scene.targets.get(press.instance as usize).is_some_and(|t| t.control.kind != Kind::ChartPreview)
        })
    }

    pub(crate) fn resting_pointer(&self) -> Option<Point> {
        match &self.tips {
            _ if !self.is_free() => None,
            Some(tips) => tips.pointer(),
            None => self.rests_at.filter(|_| self.looks_again),
        }
    }

    fn is_free(&self) -> bool {
        self.press.is_none() && self.drag.as_ref().is_none_or(|drag| !drag.active)
    }

    pub(crate) fn look_again(&mut self, scene: &Scene<'_>, p: Point, time: f64) -> bool {
        let old = (self.hover_color, self.hover_content);
        self.look(scene, p, true, time);
        old != (self.hover_color, self.hover_content)
    }

    fn hover_targets(&mut self, scene: &Scene<'_>, p: Point, questions: u8) -> super::pointer::HoverTargets {
        use super::pointer::{HoverCandidate, HoverTargets};
        let mut targets = HoverTargets::new(questions);
        let mut bar = BarHits::default();
        if !targets.complete() && !self.holds_bar() {
            self.walk.first(&scene.tree, scene.root, p, |hit| {
                let bar_checked = self.bars_are_frozen || bar.take(scene.targets, hit);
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
                        tooltip: t.tooltip.is_some(),
                        ..Default::default()
                    });
                }
                bar_checked && targets.complete()
            });
        }
        if scene.bar(&bar).is_some() {
            return HoverTargets::new(0);
        }
        targets.drop_busy();
        targets
    }

    pub(crate) fn pointer_look(&mut self, scene: &Scene<'_>, point: Point) -> PointerLook {
        if !self.is_free() {
            return PointerLook { held: true, ..Default::default() };
        }
        let questions = scene.targets[scene.root as usize].hover_questions.unwrap_or(u8::MAX);
        let [action, color, content, scrub, _, _, tip] = self.hover_targets(scene, point, questions).targets;
        let identity = |hit: super::pointer::HoverCandidate| scene.targets[hit.instance as usize].identity;
        let changed = self.hover_changed(scene, action)
            || color.map(|h| h.instance) != self.hover_color
            || content.map(|h| h.instance) != self.hover_content
            || scrub.is_some() || self.scrub.has_hover();
        PointerLook {
            held: false,
            changed,
            color: color.map(identity),
            content: content.map(identity),
            tooltip: tip.map(|h| (identity(h), h.instance)),
        }
    }

    fn hover_changed(&self, scene: &Scene<'_>, next: Option<super::pointer::HoverCandidate>) -> bool {
        self.hover_is_removed || next.map(|h| h.instance) != self.hover
            || next.is_some_and(|h| scene.targets[h.instance as usize].hover_point && h.local != self.hover_point)
    }

    pub(crate) fn hears_hover(&self, scene: &Scene<'_>) -> bool {
        self.hover.is_some()
            || self.hover_is_removed
            || scene.targets.get(scene.root as usize).and_then(|t| t.hover_questions).unwrap_or(u8::MAX) & 1 != 0
    }

    pub(crate) fn hover_moves(&mut self, scene: &mut Scene<'_>, p: Point, slide: Option<(u32, f64)>) -> bool {
        if self.hover_is_removed {
            return true;
        }
        let place = scene.slide(slide);
        let next = self.hover_targets(scene, p, 1).targets[0];
        scene.put_back(place);
        self.hover_changed(scene, next)
    }

    fn leave_removed(&mut self) {
        if std::mem::take(&mut self.hover_is_removed) {
            self.changes.push(Change::LeaveHovered);
        }
    }

    fn look(&mut self, scene: &Scene<'_>, p: Point, relights: bool, time: f64) -> [Option<Hit>; 7] {
        let questions = scene
            .targets
            .get(scene.root as usize)
            .and_then(|t| t.hover_questions)
            .unwrap_or(u8::MAX);
        let asks_tips = self.tips.is_some() && self.is_free();
        let targets = self.hover_targets(scene, p, if asks_tips { questions } else { questions & !64 });
        let hits = targets.targets.map(|target| {
            target.map(|h| Hit {
                instance: h.instance,
                point: h.local,
            })
        });
        if let Some(tips) = &mut self.tips {
            let target = hits[6].map(|h| scene.targets[h.instance as usize].identity);
            tips.aim(target, Some(p), time);
        }
        let color = hits[1].map(|h| h.instance);
        if relights && color != self.hover_color {
            self.hover_color = color;
            self.changes.push(Change::HoverColor(color));
        }
        let content_target = hits[2].map(|h| h.instance);
        if relights && content_target != self.hover_content {
            self.hover_content = content_target;
            self.changes.push(Change::HoverContent(content_target));
        }
        hits
    }

    fn hover(&mut self, scene: &Scene<'_>, p: Point, leave: Option<Point>, content: bool, relights: bool, time: f64) {
        self.leave_removed();
        let [hit, _, _, scrubbed, ..] = self.look(scene, p, relights, time);
        self.scrub_hover(scene, scrubbed);
        self.hover_action(scene, hit, leave, Some(p), content);
    }

    fn hover_action(&mut self, scene: &Scene<'_>, hit: Option<Hit>, leave: Option<Point>, p: Option<Point>, content: bool) {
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
        let leave = leave.or_else(|| self.point_in_left_view(scene, p?));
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
    ids: [Option<crate::identity::InstanceId>; 18],
}

impl CapturedInstances {
    pub fn pointed(&self) -> crate::layout::Pointed {
        let [pressed, colored, content, ..] = self.ids;
        crate::layout::Pointed { pressed, colored, content }
    }

    pub fn focused(&self) -> Option<crate::identity::InstanceId> {
        self.ids[3]
    }

    pub fn focus(&self, instances: &[crate::session::Instance]) -> Option<u32> {
        let focus = self.focused()?;
        instances.iter().position(|instance| instance.identity == focus).map(|index| index as u32)
    }
}

impl Controls {
    pub fn pointed(&self, instances: &[crate::session::Instance]) -> crate::layout::Pointed {
        let [pressed, colored, content] = [self.press_look, self.hover_color, self.hover_content]
            .map(|index| instances.get(index? as usize).map(|instance| instance.identity));
        crate::layout::Pointed { pressed, colored, content }
    }

    pub fn focused(&self, instances: &[crate::session::Instance]) -> Option<crate::identity::InstanceId> {
        instances.get(self.focus? as usize).map(|instance| instance.identity)
    }

    pub(crate) fn tracks_instances(&self) -> bool {
        self.press.is_some() || self.press_handler.is_some() || self.drag.is_some()
            || self.focus.is_some() || self.hover.is_some() || self.hover_color.is_some()
            || self.hover_content.is_some() || self.pinches.iter().any(|p| p.instance.is_some())
    }

    pub(crate) fn capture(&self, session: &mut crate::session::Session<'_>) -> CapturedInstances {
        if self.keeps_hovered {
            session.hold_hovered(self.hover, self.hover_point);
        }
        session.hold_focused(self.focus);
        self.capture_instances(session.instances())
    }

    pub(crate) fn rebind(&mut self, captured: CapturedInstances, session: &mut crate::session::Session<'_>) {
        let hovered = self.hover.is_some();
        self.rebind_instances(captured, session.instances());
        if let Some(Press { instance, tracking: Tracking::Titles(titles), .. }) = &mut self.press {
            let steps = session.instances().get(*instance as usize)
                .and_then(|i| i.properties.slice(session.properties()))
                .and_then(|props| props.iter().rev().find(|p| p.key == crate::layout::page::STEPS && p.action.is_none()));
            let count = match steps.map(|p| p.value) {
                Some(crate::model::Value::List(items)) => items.count as usize,
                _ => 0,
            };
            titles.follow_title_count(count);
            if !titles.tracking() {
                self.press = None;
            }
        }
        if let Some(Press { instance, tracking: Tracking::Color, .. }) = self.press
            && !crate::access::can_adjust(session, instance).unwrap_or(false)
        {
            self.press = None;
        }
        if self.keeps_hovered && hovered && self.hover.is_none() {
            self.hover_is_removed = true;
            session.lose_hovered();
        }
    }

    pub(crate) fn held_instances(&self) -> [Option<u32>; 18] {
        let (scroll, momentum) = self.scroll.indices();
        [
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
            self.edge.as_ref().map(|edge| edge.instance),
            self.held_switch().map(|(toggle, _)| toggle),
        ]
    }

    pub fn capture_instances(&self, instances: &[crate::session::Instance]) -> CapturedInstances {
        CapturedInstances {
            ids: self.held_instances().map(|id| {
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
        let mut indices = [None; 18];
        let mut pending = [(0usize, crate::identity::InstanceId(0)); 18];
        let mut pending_len = 0usize;
        for (i, id) in captured.ids.iter().enumerate() {
            if let Some(id) = *id {
                pending[pending_len] = (i, id);
                pending_len += 1;
            }
        }
        if pending_len != 0 {
            for (index, instance) in instances.iter().enumerate() {
                let mut at = 0;
                while at < pending_len {
                    if pending[at].1 == instance.identity {
                        indices[pending[at].0] = u32::try_from(index).ok();
                        pending_len -= 1;
                        pending[at] = pending[pending_len];
                    } else {
                        at += 1;
                    }
                }
                if pending_len == 0 {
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
            edge,
            toggle,
        ] = indices;
        self.wheel_roll = self.wheel_roll.zip(wheel_roll).map(|((_, r), id)| (id, r));
        self.edge = self.edge.take().zip(edge).map(|(mut held, id)| {
            held.instance = id;
            held
        });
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
            if let Tracking::Switch(_, held) = &mut p.tracking {
                if let Some(toggle) = toggle {
                    *held = toggle;
                } else {
                    p.tracking = Tracking::None;
                }
            }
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
