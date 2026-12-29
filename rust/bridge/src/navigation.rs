use crate::scroll::ControlRect;
use loom_motion::pages::{PageMetrics, StageGeometry, SwipePhase, SwipeTracker};
use loom_runtime::controls::{
    Point,
    reorder::{Drag, Mode},
};

#[repr(C)]
pub struct Stage {
    width: f64,
    exit_x: f64,
    leading: f64,
    trailing: f64,
    depth: f64,
}
impl From<Stage> for StageGeometry {
    fn from(s: Stage) -> Self {
        Self {
            width: s.width,
            exit_x: s.exit_x,
            leading: s.leading,
            trailing: s.trailing,
            depth: s.depth,
        }
    }
}
#[repr(C)]
pub struct Route {
    keep: f64,
    inset: f64,
    full: bool,
}
impl From<Route> for PageMetrics {
    fn from(r: Route) -> Self {
        Self {
            keep_left: r.keep,
            inset_left: r.inset,
            full_slide: r.full,
            ..Self::default()
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Positions {
    start: f64,
    end: f64,
    origin: f64,
    target: f64,
}

pub fn transition(
    stage: Stage,
    push: bool,
    incoming: Route,
    outgoing: Route,
    from: f64,
    interactive: f64,
    shift: f64,
) -> Positions {
    let p = StageGeometry::from(stage).transition(
        push,
        incoming.into(),
        outgoing.into(),
        from,
        optional(interactive),
        optional(shift),
    );
    Positions {
        start: p.incoming_from,
        end: p.incoming_to,
        origin: p.outgoing_from,
        target: p.outgoing_to,
    }
}

fn optional(n: f64) -> Option<f64> {
    (!n.is_nan()).then_some(n)
}
fn stage(width: f64, depth: f64) -> StageGeometry {
    StageGeometry {
        depth,
        ..StageGeometry::new(width)
    }
}
pub fn retreat(width: f64, depth: f64, full: bool, shift: f64) -> f64 {
    stage(width, depth).retreat(full, optional(shift))
}
#[repr(C)]
#[derive(Default)]
pub struct PositionsAtSwipe {
    active: f64,
    previous: f64,
    opacity: f32,
}

pub fn swipe(
    width: f64,
    depth: f64,
    delta: f64,
    active: f64,
    previous: f64,
    full: bool,
) -> PositionsAtSwipe {
    let frame = stage(width, depth).swipe(delta, active, previous, full);
    PositionsAtSwipe {
        active: frame.active_x,
        previous: frame.previous_x,
        opacity: frame.active_opacity,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sample {
    distance: f64,
    velocity: f64,
    time: f64,
    back: bool,
    moved: bool,
}
impl Sample {
    pub fn tracker(self) -> SwipeTracker {
        let mut tracker = SwipeTracker::new(if self.back { 1. } else { -1. }, self.time);
        if self.moved {
            tracker.phase = SwipePhase::Changed;
        }
        tracker.velocity = self.velocity;
        tracker.distance = self.distance;
        tracker
    }

    pub fn track(self, delta: f64, time: f64) -> Self {
        let mut t = self.tracker();
        t.track(delta, time);
        Self {
            distance: t.distance,
            velocity: t.velocity,
            time,
            back: self.back,
            moved: t.moved(),
        }
    }
}

pub use loom_runtime::layout::request::center;

#[repr(C)]
pub struct DragInput {
    top: f64,
    bottom: f64,
    x: f64,
    y: f64,
    horizontal: bool,
    hold: bool,
    grid: bool,
}
impl DragInput {
    fn drag(self) -> Option<Drag> {
        let mode = Mode {
            horizontal: self.horizontal,
            hold: self.hold,
            grid: self.grid,
            lazy: false,
        };
        let size = self.bottom - self.top;
        Drag::new(
            0,
            0..=0,
            Point {
                x: self.x,
                y: self.y,
            },
            loom_runtime::model::Frame {
                x: self.top,
                y: self.top,
                width: size,
                height: size,
            },
            mode,
        )
    }
    pub fn lift(self, x: f64, y: f64) -> bool {
        self.drag()
            .is_some_and(|mut drag| drag.starts_lift(Point { x, y }))
    }
    pub fn finish(self, x: f64, y: f64) -> bool {
        self.drag().is_some_and(|mut drag| {
            drag.starts_lift(Point { x, y });
            drag.finish_hold()
        })
    }
    pub fn position(
        self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        cx: f64,
        cy: f64,
        start: f64,
    ) -> ControlRect {
        let mut drag = self.drag().unwrap();
        drag.lift(Point { x: ox, y: oy });
        let p = drag.position(Point { x, y }, Point { x: cx, y: cy }, optional(start));
        ControlRect {
            x: p.x,
            y: p.y,
            ..Default::default()
        }
    }
    pub fn scroll(self, x: f64, y: f64, frame: ControlRect) -> f64 {
        self.drag()
            .map_or(0., |drag| drag.autoscroll(Point { x, y }, frame.into()))
    }
}

impl DragInput {
    pub fn springs(self, followed: bool) -> bool {
        !followed && self.drag().is_some_and(|mut d| d.springs())
    }
}

pub fn reorder_offset(index: isize, delta: isize, low: isize, high: isize) -> isize {
    let (Ok(i), Ok(lo), Ok(hi)) = (
        usize::try_from(index),
        usize::try_from(low),
        usize::try_from(high),
    ) else {
        return -1;
    };
    loom_runtime::controls::reorder::offset(i, delta, &(lo..=hi)).map_or(-1, |i| i as isize)
}

use loom_motion::pages::{Direction, Scroll};

#[repr(C)]
#[derive(Default)]
pub struct Stack {
    replace: bool,
    animate: bool,
    abort: bool,
    remove: bool,
}

pub fn push(
    animated: bool,
    depth: isize,
    clear: bool,
    empty: bool,
    immediate: bool,
    always: bool,
    primary: bool,
    main: bool,
) -> Stack {
    let replace = clear || primary;
    let instant = replace && !always && (depth == 2 || (main && immediate));
    Stack {
        replace,
        animate: animated && depth > 0 && !(replace && main && empty) && !instant,
        ..Default::default()
    }
}

pub fn change(
    attached: bool,
    motion: bool,
    push: bool,
    swiping: bool,
    remove: bool,
    inset: f64,
) -> Stack {
    let animate = attached && motion;
    Stack {
        animate,
        abort: attached && (!animate || (push && swiping)),
        remove: remove || inset > 0.,
        ..Default::default()
    }
}

pub fn target(
    close: bool,
    empty: bool,
    index: isize,
    specified: bool,
    depth: isize,
    locked: bool,
    at_root: bool,
) -> isize {
    let valid = depth > 1 && specified;
    let root = if close {
        depth > 1 && !locked
    } else if empty {
        !at_root
    } else {
        valid && index < 0 && !at_root
    };
    if root {
        -2
    } else if valid && index >= 0 && index < depth {
        index
    } else {
        -1
    }
}

pub fn removal(root: bool, index: isize, specified: bool, depth: isize, opens: bool) -> u8 {
    if root || !specified {
        0
    } else if !opens || depth.checked_sub(1) != Some(index) {
        1
    } else if depth < 2 {
        2
    } else {
        3
    }
}

pub fn departure(in_stack: bool, animated: bool, left: f64, previous: f64, known: bool) -> u8 {
    if !in_stack {
        0
    } else if !animated || left == 0. {
        1
    } else if !known {
        3
    } else if previous > 0. {
        1
    } else {
        2
    }
}

#[repr(C)]
#[derive(Default)]
pub struct KeyRoute {
    consumes: bool,
    forwards: bool,
    pops: bool,
}

pub fn key_route(locked: bool, covered: bool, depth: isize) -> KeyRoute {
    KeyRoute {
        consumes: locked,
        forwards: !locked && covered,
        pops: depth > 1,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct PageFrame {
    rect: ControlRect,
    offset: f64,
    keep: f64,
}

#[repr(C)]
pub struct Layout {
    width: f64,
    height: f64,
    host: f64,
    inset: f64,
    overflow: f64,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    requested: f64,
    reserve: f64,
    bar: f64,
    behind: bool,
    absorbs: bool,
    full: bool,
    resize: bool,
    show: bool,
    swipe: bool,
    update: bool,
    tied: bool,
}

impl Layout {
    pub fn frame(self) -> PageFrame {
        let inset = if self.behind {
            0.
        } else {
            self.inset + if self.absorbs { self.overflow } else { 0. }
        };
        let offset = if self.behind {
            self.inset + self.overflow
        } else if self.absorbs {
            0.
        } else {
            self.overflow
        };
        let split = self.show || self.resize;
        let keep = if split && self.width != self.requested {
            self.requested
        } else {
            0.
        };
        let x = if self.swipe && self.full {
            -self.host
        } else {
            keep
        };
        let reserve = if (split || self.update)
            && (if self.resize { self.width } else { self.host }) != self.requested
        {
            self.reserve
        } else {
            0.
        };
        let y = inset + self.top;
        let rect = if self.tied {
            ControlRect {
                x: 0.,
                y: self.inset + self.bar,
                width: self.width,
                height: self.height - self.inset - self.bar,
            }
        } else {
            ControlRect {
                x: x + self.left,
                y: y + reserve,
                width: (self.width - keep - self.left - self.right).max(0.),
                height: (self.height - y - self.bottom - if self.resize { 0. } else { reserve })
                    .max(0.),
            }
        };
        PageFrame { rect, offset, keep }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Columns {
    leading: f64,
    trailing: f64,
    header_x: f64,
    width: f64,
}

pub fn columns(
    width: f64,
    leading: f64,
    trailing: f64,
    stake: f64,
    rtl: bool,
    own: f64,
    host: f64,
    reserved: bool,
    hosted: bool,
) -> Columns {
    let keep = if width == stake { 0. } else { stake };
    let left = if !rtl || reserved || !hosted {
        leading
    } else {
        (leading - (host - trailing).max(0.)).max(0.)
    };
    let right = if rtl {
        trailing
    } else if reserved {
        own
    } else if hosted {
        0.
    } else {
        trailing
    };
    Columns {
        leading: left,
        trailing: right,
        header_x: leading + if rtl { 0. } else { keep },
        width: (width - keep - leading - trailing).max(0.),
    }
}

pub fn initial(bounds: ControlRect, left: f64, top: f64) -> ControlRect {
    ControlRect {
        x: bounds.x + left,
        y: bounds.y + top,
        width: (bounds.width - 2. * left).max(0.),
        height: (bounds.height - 2. * top).max(0.),
    }
}

#[repr(C)]
#[derive(Default)]
pub struct SwipeUpdate {
    distance: f64,
    velocity: f64,
    time: f64,
    phase: u8,
    back: bool,
}

pub fn advance(
    sample: Sample,
    phase: u8,
    event: u64,
    x: f64,
    y: f64,
    time: f64,
    inverted: bool,
    rtl: bool,
    width: f64,
    flings: bool,
) -> SwipeUpdate {
    let input = Scroll {
        phase: loom_motion::Phase(event),
        x,
        y,
        time,
    };
    let next = if phase == 0 {
        SwipeTracker::begin(input, inverted, rtl)
    } else {
        let mut tracker = sample.tracker();
        tracker.phase = read_phase(phase);
        tracker.advanced(
            (event != u64::MAX).then_some(input),
            inverted,
            rtl,
            width,
            flings,
        )
    };
    let Some(t) = next else {
        return SwipeUpdate::default();
    };
    let phase = write_phase(t.phase);
    SwipeUpdate {
        distance: t.distance,
        velocity: t.velocity,
        time: if phase <= 2 { time } else { sample.time },
        phase,
        back: t.direction == Direction::Back,
    }
}

#[cfg(test)]
pub(super) mod replay;

#[cfg(test)]
mod route_tests {
    use super::*;
    #[test]
    fn motion_respects_stack_depth_and_does_not_query_unused_insets() {
        assert!(!push(true, 2, true, false, true, false, false, false).animate);
        assert!(push(true, 2, true, false, true, true, false, false).animate);
        assert!(change(true, true, true, true, false, 0.).abort);
        assert_eq!(departure(false, true, 1., 0., false), 0);
        assert_eq!(departure(true, true, 1., 0., false), 3);
        assert_eq!(departure(true, true, 1., 0., true), 2);
        assert_eq!(target(false, false, -1, true, 2, false, false), -2);
        assert_eq!(target(true, false, 0, false, 2, true, false), -1);
    }
}

use loom_motion::pages::{self, Staging, SwipeBackPlan};
#[repr(C)]
#[derive(Default)]
pub struct FadePlan {
    incoming: f32,
    outgoing: f32,
    alpha: f32,
    duration: f64,
    enter: bool,
}
pub fn staging(push: bool, interactive: bool, duration: f64) -> FadePlan {
    let s = Staging::new(push, interactive, duration);
    FadePlan {
        incoming: s.incoming_backdrop.unwrap_or(-1.),
        outgoing: s.outgoing_backdrop.unwrap_or(-1.),
        alpha: s.fade.1,
        duration: s.fade.2,
        enter: s.fade.0 == pages::Page::Incoming,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct BackPlan {
    active: f64,
    previous: f64,
    covers: bool,
}
pub fn back(stage: Stage, active: Route, previous: Route, shift: f64) -> BackPlan {
    let inset = previous.inset;
    let plan = SwipeBackPlan::new(
        stage.into(),
        active.into(),
        previous.into(),
        (!shift.is_nan()).then_some(shift),
    );
    BackPlan {
        active: plan.active_rest_x,
        previous: plan.previous_rest_x() - inset,
        covers: plan.covers_previous,
    }
}

pub fn frame_step(current: ControlRect, target: ControlRect, animated: bool, layer: bool) -> u8 {
    match pages::frame_step(current.menu_rect(), target.menu_rect(), animated, layer) {
        pages::Step::Keep => 0,
        pages::Step::Place => 1,
        pages::Step::Animate => 2,
    }
}

pub fn frame_change(y: f64, shown: ControlRect, placed_y: f64, placed: ControlRect) -> u8 {
    let (slide, grow) = pages::frame_change(y, shown.menu_rect(), placed_y, placed.menu_rect());
    u8::from(slide.is_some()) | (u8::from(grow.is_some()) << 1)
}

pub fn stage_change(
    model: f64,
    target: f64,
    running: bool,
    from: f64,
    duration: f64,
    animated: bool,
) -> u8 {
    match pages::change(model, target, running, || Some(from), duration, animated) {
        pages::StageChange::Keep => 0,
        pages::StageChange::Stop => 1,
        pages::StageChange::Run(..) => 2,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Header {
    reserved: f64,
    bottom: f64,
    top: f64,
    overflow: f64,
}
pub fn header(reserved: f64, bottom: f64, height: f64, real: f64) -> Header {
    let mut rows = pages::HeaderRows::default();
    rows.add(reserved, bottom);
    let top = rows.add(height, real);
    Header {
        reserved: reserved + height,
        bottom: top + real,
        top,
        overflow: rows.overflow(),
    }
}

use loom_motion::modal::{Corners, Landing};
pub fn corners(bl: bool, br: bool, tr: bool, tl: bool, rounded: f64, square: f64) -> ControlRect {
    let radii = Corners {
        bottom_left: bl,
        bottom_right: br,
        top_right: tr,
        top_left: tl,
    }
    .radii(rounded, square);
    ControlRect {
        x: radii.bottom_left,
        y: radii.bottom_right,
        width: radii.top_right,
        height: radii.top_left,
    }
}
pub fn landing(frame: ControlRect, viewport: ControlRect, area: f64, x: f64, y: f64) -> f64 {
    let frame = frame.menu_rect();
    let viewport = viewport.menu_rect();
    if area.is_nan() {
        Landing::new(frame, viewport).area
    } else {
        Landing {
            frame,
            viewport,
            area,
        }
        .coverage(loom_motion::Point { x, y })
    }
}

use loom_runtime::controls::reorder::{self, Fate};
use loom_runtime::model::Frame;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct RowRange {
    low: isize,
    high: isize,
}
pub const NO_RANGE: RowRange = RowRange { low: -1, high: -1 };
pub fn row_range(
    index: isize,
    count: isize,
    reach: isize,
    first: isize,
    rows: &[u8],
    headers: Option<&[usize]>,
) -> RowRange {
    let (Ok(index), Ok(count), Ok(first)) = (
        usize::try_from(index),
        usize::try_from(count),
        usize::try_from(first),
    ) else {
        return NO_RANGE;
    };
    reorder::movable_range(index, count, reach.max(0) as usize, headers, |i| match rows
        .get(i.checked_sub(first)?)?
    {
        0 => None,
        2 => Some(true),
        _ => Some(false),
    })
    .map_or(NO_RANGE, |r| RowRange {
        low: *r.start() as isize,
        high: *r.end() as isize,
    })
}
#[repr(C)]
#[derive(Default)]
pub struct RowHit {
    pub index: isize,
    x: f64,
    y: f64,
}
pub const NO_HIT: RowHit = RowHit {
    index: -1,
    x: 0.,
    y: 0.,
};
pub fn row_target(
    x: f64,
    y: f64,
    mirror: f64,
    leading: f64,
    top: f64,
    horizontal: bool,
    grid: bool,
    lazy: bool,
    hole: isize,
    slots: &[ControlRect],
) -> RowHit {
    let mode = Mode {
        horizontal,
        grid,
        lazy,
        ..Mode::default()
    };
    let slots = slots.iter().copied().map(Frame::from).collect::<Vec<_>>();
    let mut inner = Point::default();
    let index = mode.target(
        Point { x, y },
        mirror.is_finite().then_some(mirror),
        Point { x: leading, y: top },
        &slots,
        hole.max(0) as usize,
        |p| {
            inner = p;
            None
        },
    );
    RowHit {
        index: index.map_or(-1, |i| i as isize),
        x: inner.x,
        y: inner.y,
    }
}
pub fn next_row(index: isize, hole: isize, low: isize, high: isize, lazy: bool) -> isize {
    if low < 0 || high < low {
        return hole;
    }
    let Some(drag) = Drag::new(
        hole as usize,
        low as usize..=high as usize,
        Point::default(),
        Frame::default(),
        Mode {
            lazy,
            ..Mode::default()
        },
    ) else {
        return hole;
    };
    let mut probe = None;
    let target = drag.destination(index, |next| {
        probe = Some(next);
        false
    });
    probe.map_or(target as isize, |next| !(next as isize))
}
pub fn row_fate(busy: bool, current: bool, phase: u8) -> u8 {
    let Some(mut drag) = Drag::new(
        0,
        0..=0,
        Point::default(),
        Frame::default(),
        Mode::default(),
    ) else {
        return 0;
    };
    match phase {
        1 => drag.lift(Point::default()),
        2 => drag.land(),
        _ => {}
    }
    match drag.fate(busy, current) {
        Fate::Continue => 0,
        Fate::Revert => 1,
        Fate::End => 2,
    }
}
pub fn lift_extent(slots: &[ControlRect]) -> ControlRect {
    let mut result = None;
    for r in slots {
        if r.x == f64::INFINITY || r.y == f64::INFINITY {
            continue;
        }
        let (x, y, end, bottom) = (
            r.x.min(r.x + r.width),
            r.y.min(r.y + r.height),
            r.x.max(r.x + r.width),
            r.y.max(r.y + r.height),
        );
        result = Some(result.map_or(
            (x, y, end, bottom),
            |(l, t, right, b): (f64, f64, f64, f64)| {
                (x.min(l), y.min(t), end.max(right), bottom.max(b))
            },
        ));
    }
    result.map_or(
        ControlRect {
            x: f64::INFINITY,
            y: f64::INFINITY,
            ..ControlRect::default()
        },
        |(x, y, r, b)| ControlRect {
            x,
            y,
            width: r - x,
            height: b - y,
        },
    )
}

#[cfg(test)]
mod row_tests {
    use super::*;

    #[test]
    fn loaded_rows_end_at_sections_or_disabled_neighbors() {
        let range = row_range(45, 100, 2, 44, &[2, 2, 1], Some(&[40, 60]));
        assert_eq!((range.low, range.high), (41, 45));
        let range = row_range(45, 100, 2, 44, &[1, 2, 2], Some(&[40, 60]));
        assert_eq!((range.low, range.high), (45, 59));
        assert_eq!(row_range(40, 100, 2, 40, &[2], Some(&[40])).low, -1);
        assert_eq!(row_range(0, 2, 1, 0, &[0, 2], None).low, -1);
    }

    #[test]
    fn lazy_drop_requests_the_neighbor_before_advancing() {
        assert_eq!(next_row(1, 6, 3, 9, true), !5);
        assert_eq!(next_row(1, 3, 3, 9, true), 3);
        assert_eq!(next_row(12, 5, 3, 9, true), !6);
        assert_eq!(next_row(12, 5, 3, 9, false), 9);
        let hit = row_target(20., 32., 100., 3., 5., false, false, true, 0, &[]);
        assert_eq!((hit.x, hit.y), (77., 27.));
    }
}

use loom_runtime::{controls::reorder as rows, layout::tree::Kind};

pub fn row_direction(kind: u8) -> bool {
    Kind::from_code(kind).is_some_and(rows::horizontal)
}
pub fn descendant(kind: u8) -> bool {
    Kind::from_code(kind).is_some_and(rows::descends)
}

#[repr(C)]
#[derive(Default)]
pub struct DragState {
    active: bool,
    landing: bool,
    drop_row: bool,
    moved: bool,
    drag: u8,
    release: u8,
    cancel: u8,
}
pub fn drag_state(phase: u8, from: isize, hole: isize) -> DragState {
    DragState {
        active: phase != 0,
        landing: phase == 2,
        drop_row: phase == 1,
        moved: hole != from,
        drag: match phase {
            0 => 1,
            1 => 2,
            _ => 0,
        },
        release: match phase {
            1 => 1,
            2 => 2,
            _ => 0,
        },
        cancel: match (phase, from == hole) {
            (0, _) => 0,
            (_, true) => 1,
            _ => 2,
        },
    }
}
pub fn row_slot(slot: ControlRect, frame: ControlRect, mirror: f64) -> ControlRect {
    let mut next = frame;
    if mirror.is_finite() {
        next.x = mirror - (frame.x + frame.width);
    }
    lift_extent(&[slot, next])
}
pub fn row_empty(slot: ControlRect, end: f64, horizontal: bool) -> ControlRect {
    if slot.x == f64::INFINITY || slot.y == f64::INFINITY {
        ControlRect {
            x: if horizontal { end } else { 0. },
            y: if horizontal { 0. } else { end },
            ..Default::default()
        }
    } else {
        slot
    }
}
#[cfg(test)]
mod drag_tests {
    use super::*;
    #[test]
    fn horizontal_rows_and_mirrored_empty_slots() {
        assert!(row_direction(Kind::HList as u8));
        assert!(!row_direction(Kind::VStack as u8));
        assert!(descendant(Kind::Group as u8));
        let missing = ControlRect {
            x: f64::INFINITY,
            y: f64::INFINITY,
            ..Default::default()
        };
        assert_eq!(row_empty(missing, 18., true).x, 18.);
        let frame = ControlRect {
            x: 5.,
            y: 3.,
            width: 9.,
            height: 15.,
        };
        let slot = row_slot(missing, frame, 55.);
        assert_eq!((slot.x, slot.width), (41., 9.));
        let union = row_slot(slot, frame, f64::NAN);
        assert_eq!((union.x, union.width), (5., 45.));
    }
}

fn read_phase(phase: u8) -> SwipePhase {
    match phase {
        1 => SwipePhase::Began,
        2 => SwipePhase::Changed,
        3 => SwipePhase::Committed,
        _ => SwipePhase::Cancelled,
    }
}

fn write_phase(phase: SwipePhase) -> u8 {
    match phase {
        SwipePhase::Began => 1,
        SwipePhase::Changed => 2,
        SwipePhase::Committed => 3,
        SwipePhase::Cancelled => 4,
    }
}

pub fn backward(delta: f64, time: f64) -> bool {
    SwipeTracker::new(delta, time).direction == Direction::Back
}

pub fn moved(phase: u8) -> bool {
    read_phase(phase) != SwipePhase::Began
}

pub fn settle(sample: Sample, phase: u8, distance: f64) -> f64 {
    let mut tracker = sample.tracker();
    tracker.phase = read_phase(phase);
    tracker.settle(distance);
    tracker.distance
}

pub fn end(sample: Sample, phase: u8, width: f64, time: f64, cancelled: bool, flings: bool) -> u8 {
    let mut tracker = sample.tracker();
    tracker.phase = read_phase(phase);
    write_phase(tracker.ending(width, time, cancelled, flings).phase)
}

pub fn navigate(back: bool, phase: u8, previous: u8, answer: bool) -> u8 {
    const MOVING: u8 = 1;
    const COVERED: u8 = 2;
    const CLAIMED: u8 = 3;
    const ANNOUNCE: u8 = 4;
    const AVAILABLE: u8 = 5;
    const BEGIN: u8 = 6;
    const TRACK: u8 = 7;
    const UNLOCK: u8 = 8;
    const RETURN: u8 = 9;
    const OPEN: u8 = 10;
    const ABORT: u8 = 11;
    const SETTLE: u8 = 12;
    use SwipePhase::*;
    if !back {
        return 0;
    }
    match (read_phase(phase), previous, answer) {
        (Began, 0, _) => MOVING,
        (_, 0, _) => ANNOUNCE,
        (Began, MOVING, false) => COVERED,
        (Began, COVERED, false) => CLAIMED,
        (Began, CLAIMED, false) => ANNOUNCE,
        (Began, ANNOUNCE, _) => AVAILABLE,
        (Began, AVAILABLE, true) => BEGIN,
        (Changed, ANNOUNCE, _) => TRACK,
        (Committed, ANNOUNCE, _) => UNLOCK,
        (Committed, UNLOCK, _) => COVERED,
        (Committed, COVERED, false) => RETURN,
        (Committed, COVERED | RETURN, _) => OPEN,
        (Committed, OPEN, true) => ABORT,
        (Cancelled, ANNOUNCE, _) => SETTLE,
        _ => 0,
    }
}

#[test]
fn swipe_queries_observe_the_stage_after_callbacks() {
    let steps = |phase, positive: &[u8]| {
        let mut seen = vec![];
        let mut step = 0;
        loop {
            step = navigate(true, phase, step, positive.contains(&step));
            if step == 0 {
                break;
            }
            seen.push(step);
            assert!(seen.len() < 8);
        }
        seen
    };
    assert_eq!(navigate(false, 1, 0, false), 0);
    assert_eq!(steps(1, &[1]), [1]);
    assert_eq!(steps(1, &[3]), [1, 2, 3]);
    assert_eq!(steps(1, &[5]), [1, 2, 3, 4, 5, 6]);
    assert_eq!(steps(2, &[]), [4, 7]);
    assert_eq!(steps(3, &[2, 10]), [4, 8, 2, 10, 11]);
    assert_eq!(steps(3, &[]), [4, 8, 2, 9, 10]);
    assert_eq!(steps(4, &[]), [4, 12]);
}

#[repr(C)]
#[derive(Default)]
pub struct RevealEdge {
    value: f64,
    possible: bool,
}

pub fn minimal(
    row: f64,
    height: f64,
    viewport: f64,
    offset: f64,
    content: f64,
    top: f64,
    bottom: f64,
    limit: f64,
    start: bool,
    previous: f64,
) -> RevealEdge {
    let (value, possible) = loom_runtime::layout::request::minimal(
        row, height, viewport, offset, content, top, bottom, limit, start, previous,
    );
    RevealEdge { value, possible }
}

pub fn launch(shown: f64, target: f64, viewport: f64, limit: f64) -> RevealEdge {
    let near = (shown - target).abs() <= viewport;
    let start = if shown < target {
        target - viewport
    } else {
        target + viewport
    };
    RevealEdge {
        value: if near {
            shown
        } else {
            loom_motion::clamped(start, limit)
        },
        possible: near,
    }
}

pub fn pending(minimal: bool, same: bool, matching: bool, waiting: bool, answer: u8) -> u8 {
    if !matching || minimal && !same {
        return 0;
    }
    if !minimal {
        return 1;
    }
    match answer {
        0 => 2,
        1 if !waiting => 3,
        4 => 4,
        _ => 5,
    }
}

#[test]
fn pending_reveals_do_not_retry_missing_rows_or_confuse_replacements() {
    assert_eq!(pending(false, false, true, false, 0), 1);
    assert_eq!(pending(true, false, true, false, 0), 0);
    assert_eq!(pending(true, true, true, false, 0), 2);
    assert_eq!(pending(true, true, true, false, 1), 3);
    assert_eq!(pending(true, true, true, true, 1), 5);
    assert_eq!(pending(true, true, true, true, 4), 4);
}

pub fn row_content(page: u64, instance: u32, slide: crate::page::Slide) -> Option<ControlRect> {
    let viewport = crate::page::scroll_frame(page, instance, slide)?;
    crate::page::with_page_snapshot(page, |snapshot| {
        let index = snapshot.layout.element(instance as usize)?;
        let tree = &snapshot.layout.layout.tree;
        let kind = tree.n(index).kind;
        use loom_runtime::layout::tree::Kind;
        if !matches!(kind, Kind::Scroll | Kind::HScroll) {
            return None;
        }
        let offset = tree.offset(index);
        let slid = slide.scroll().filter(|slide| slide.instance == instance).map_or(0., |slide| slide.distance);
        Some(ControlRect {
            x: viewport.x - offset.x,
            y: viewport.y - offset.y - slid,
            width: viewport.width,
            height: viewport.height,
        })
    })?
}

#[test]
fn landing_ignores_new_drags_and_consumes_the_release() {
    let hold = drag_state(0, 3, 3);
    assert_eq!((hold.drag, hold.release, hold.cancel), (1, 0, 0));
    let lifted = drag_state(1, 3, 4);
    assert_eq!((lifted.drag, lifted.release, lifted.cancel), (2, 1, 2));
    let landed = drag_state(2, 3, 3);
    assert_eq!((landed.drag, landed.release, landed.cancel), (0, 2, 1));
}

#[test]
fn reveal_launch_uses_the_presented_position_or_one_viewport_from_the_target() {
    for (shown, target, height, limit, expected, near) in [
        (330., 410., 100., 500., 330., true),
        (0., 410., 100., 500., 310., false),
        (250., 100., 200., 500., 250., true),
        (0., 400., 200., 500., 200., false),
        (700., 100., 200., 500., 300., false),
        (780., 910., 200., 1800., 780., true),
        (100., 910., 200., 1800., 710., false),
        (1700., 910., 200., 1800., 1110., false),
        (1110., 910., 200., 1800., 1110., true),
    ] {
        let result = launch(shown, target, height, limit);
        assert_eq!((result.value, result.possible), (expected, near));
    }
}
