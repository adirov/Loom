use crate::{LoomBridgeAnswer, REFUSED_ANSWER, find, keep, with};
use loom_motion::{
    AxisMode, Edges, GestureVelocity, GlideFrames, GlidePlan, GlideSamples, Phase, RubberBand,
    ScrollEvent, TrackpadGesture,
};
use loom_runtime::controls::{
    Point,
    scroll::{Scroller, ScrollerPress},
    stretch::{self, Strip},
};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScrollEdges {
    limit: f64,
    length: f64,
    top: bool,
    bottom: bool,
}

impl From<ScrollEdges> for Edges {
    fn from(e: ScrollEdges) -> Self {
        stretch::edges(e.limit, e.length, e.top, e.bottom, false, true)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WheelSample {
    x: f64,
    y: f64,
    raw_x: f64,
    raw_y: f64,
    time: f64,
    phase: u64,
    momentum: u64,
    count: i64,
}

impl From<WheelSample> for ScrollEvent {
    fn from(s: WheelSample) -> Self {
        Self {
            accelerated: [s.x, s.y],
            unaccelerated: [s.raw_x, s.raw_y],
            timestamp: s.time,
            phase: Phase(s.phase),
            momentum_phase: Phase(s.momentum),
            scroll_count: s.count,
        }
    }
}

#[repr(C)]
pub struct WheelStep {
    pub origin: f64,
    pub velocity: f64,
    pub by: f64,
    pub place: bool,
}

impl WheelStep {
    pub fn stationary(origin: f64) -> Self {
        Self {
            origin,
            velocity: 0.,
            by: 0.,
            place: false,
        }
    }
}

type Gesture = Mutex<TrackpadGesture>;

pub fn trackpad(edges: ScrollEdges, origin: f64, scale: f64, e: WheelSample) -> LoomBridgeAnswer {
    let monitor = GestureVelocity::new([e.raw_x, e.raw_y], e.time, AxisMode::PerEvent);
    let mut band = RubberBand::new(Edges::from(edges).geometry(), origin);
    band.points_per_pixel = 1. / scale.max(1.);
    keep(
        |_| 0,
        || Some(Gesture::new(TrackpadGesture::new(monitor, band))),
    )
}

pub fn observe<T: Default>(id: u64, read: impl FnOnce(&TrackpadGesture) -> T) -> T {
    find::<Gesture>(id)
        .and_then(|handle| handle.lock().ok().map(|gesture| read(&gesture)))
        .unwrap_or_default()
}

pub fn receive(id: u64, event: WheelSample, momentum: bool) {
    if let Some(handle) = find::<Gesture>(id)
        && let Ok(mut gesture) = handle.lock()
    {
        if momentum {
            gesture.observe_momentum(&event.into())
        } else {
            gesture.receive(&event.into())
        }
    }
}

pub fn step(id: u64, edges: ScrollEdges, origin: f64, lift: bool) -> Option<WheelStep> {
    let handle = find::<Gesture>(id)?;
    let mut gesture = handle.lock().ok()?;
    let track = Edges::from(edges);
    gesture.geometry = track.geometry();
    if (gesture.origin() - origin).abs() > 1e-6 {
        gesture.move_origin(origin);
    }
    let (position, velocity) = if lift {
        gesture.lift()
    } else {
        let tick = gesture.synchronize();
        (tick.origin, tick.release_velocity)
    };
    let held = stretch::held(track, position);
    if held != position {
        gesture.move_origin(held);
    }
    Some(WheelStep {
        origin: held,
        velocity,
        by: held - origin,
        place: stretch::stretches(track, origin) || stretch::stretches(track, held),
    })
}

pub fn freezes(id: u64, shown: f64) -> bool {
    find::<Gesture>(id).is_some_and(|handle| {
        handle
            .lock()
            .is_ok_and(|g| g.momentum_end_freezes_glide(shown))
    })
}

pub fn distance(
    x: f64,
    y: f64,
    precise: bool,
    strip: bool,
    offset: f64,
    furthest: f64,
    horizontal_only: bool,
    passes_wheel: bool,
    rtl: bool,
    pager: bool,
) -> f64 {
    stretch::wheel_distance(
        Point { x, y },
        precise,
        strip.then_some(Strip {
            offset,
            furthest,
            horizontal_only,
            passes_wheel,
            rtl,
            pager,
            rendered: true,
        }),
    )
}

#[repr(C)]
pub struct GlideResult {
    plan: LoomBridgeAnswer,
    anchor: f64,
    velocity: f64,
    finish: f64,
    rest: f64,
    bounce: f64,
}

impl GlideResult {
    pub const MISSING: Self = Self {
        plan: REFUSED_ANSWER,
        anchor: 0.,
        velocity: 0.,
        finish: 0.,
        rest: 0.,
        bounce: f64::NAN,
    };

    pub fn new(plan: GlidePlan) -> Self {
        Self {
            plan: keep(|_| 0, || Some(plan)),
            anchor: plan.anchor(),
            velocity: plan.momentum().input().velocity,
            finish: plan.finish(),
            rest: plan.rest(),
            bounce: plan.bounce_time().unwrap_or(f64::NAN),
        }
    }
}

pub fn glide(
    time: f64,
    anchor: f64,
    velocity: f64,
    edges: ScrollEdges,
    scale: f64,
    phase: f64,
    period: f64,
) -> GlideResult {
    GlideResult::new(GlidePlan::new(
        time,
        anchor,
        velocity,
        edges.into(),
        scale,
        Some(GlideFrames::new(phase, period)),
    ))
}

pub fn translate(id: u64, delta: f64, limit: f64) -> GlideResult {
    with::<GlidePlan, _>(id, |plan| plan.translated(delta, limit))
        .map_or(GlideResult::MISSING, GlideResult::new)
}

pub fn samples(id: u64, start: f64, limit: f64) -> LoomBridgeAnswer {
    keep(
        |s: &GlideSamples| s.times.len(),
        || {
            let plan = find::<GlidePlan>(id)?;
            let end = plan.finish().min(limit).max(start);
            let frames = plan.frames();
            let count = (end - start) / frames.period();
            if !start.is_finite()
                || !end.is_finite()
                || !count.is_finite()
                || count > 65_536.
                || !((start.abs() + frames.phase().abs()) / frames.period() < 1e15)
            {
                return None;
            }
            let mut result = GlideSamples::default();
            plan.samples(start, Some(limit), &mut result);
            Some(result)
        },
    )
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScrollBar {
    start: f64,
    track: f64,
    visible: f64,
    content: f64,
}
impl From<ScrollBar> for Scroller {
    fn from(b: ScrollBar) -> Self {
        Self {
            start: b.start,
            track: b.track,
            visible: b.visible,
            content: b.content,
        }
    }
}

#[repr(C)]
pub struct ScrollPress {
    pub amount: f64,
    pub holds: bool,
    pub moves: bool,
}
pub fn press(point: f64, knob: f64, length: f64, jumps: bool, page: f64) -> ScrollPress {
    match Scroller::press(point, knob, length, jumps, page) {
        ScrollerPress::Holds { grab, moves } => ScrollPress {
            amount: grab,
            holds: true,
            moves,
        },
        ScrollerPress::Pages(amount) => ScrollPress {
            amount,
            holds: false,
            moves: false,
        },
    }
}

use loom_motion::{Jump, NavigationPlan};
use loom_runtime::{
    layout::{
        box_model::Size,
        request::{self, Anchor, Seen},
        tree,
    },
    model::Frame,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ControlRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<ControlRect> for Frame {
    fn from(r: ControlRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct JumpPlan {
    origin: f64,
    far_from: f64,
    near_from: f64,
    trail_from: f64,
    trail_until: f64,
    far: bool,
    may_near: bool,
    reset: bool,
    bottom: bool,
}

pub fn jump(
    old: f64,
    presented: f64,
    target: f64,
    viewport: f64,
    furthest: f64,
    replacing: bool,
    content: f64,
    duration: f64,
    now: f64,
) -> JumpPlan {
    let plan = NavigationPlan::new(Jump {
        old,
        presented,
        target,
        viewport,
        furthest,
        replacing,
        content,
        duration,
        now,
    });
    JumpPlan {
        origin: plan.origin,
        far_from: plan.far_from,
        near_from: plan.near_from,
        trail_from: plan.trail_from,
        trail_until: plan.trail_until,
        far: plan.far,
        may_near: plan.settle_may_near,
        reset: plan.resets_residuals,
        bottom: plan.to_bottom,
    }
}

fn seen(view: ControlRect, content: ControlRect, top: f64, bottom: f64) -> Seen {
    Seen {
        viewport: view.into(),
        offset: tree::Point {
            x: content.x,
            y: content.y,
        },
        size: Size {
            width: content.width,
            height: content.height,
        },
        insets: [top, bottom],
    }
}

pub fn reveal(
    row: ControlRect,
    view: ControlRect,
    current: f64,
    top: f64,
    bottom: f64,
    gap: f64,
) -> f64 {
    request::row_offset(
        row.into(),
        seen(view, ControlRect { y: current, ..view }, top, bottom),
        gap,
    )
    .unwrap_or(f64::NAN)
}

pub fn anchor(name: &[u8]) -> u32 {
    match Anchor::named(std::str::from_utf8(name).unwrap_or_default()) {
        Anchor::Nearest => 0,
        Anchor::Start => 1,
        Anchor::Center => 2,
        Anchor::End => 3,
    }
}

pub fn target(
    row: ControlRect,
    view: ControlRect,
    content: ControlRect,
    top: f64,
    bottom: f64,
    horizontal: bool,
    rtl: bool,
    pager: bool,
    anchor: u32,
    offset: f64,
) -> f64 {
    let anchor = match anchor {
        1 => Anchor::Start,
        2 => Anchor::Center,
        3 => Anchor::End,
        _ => Anchor::Nearest,
    };
    request::element_offset(
        row.into(),
        seen(view, content, top, bottom),
        horizontal,
        horizontal && rtl && !pager,
        anchor,
        offset,
    )
    .unwrap_or(f64::NAN)
}

use loom_runtime::controls::{
    stretch::{Stretch, Tick},
    swipe_wheel::EventPhase,
};

#[repr(C)]
pub struct StretchTick {
    track: ScrollEdges,
    offset: f64,
    delta: f64,
    scale: f64,
    now: f64,
    timestamp: f64,
    phase: u64,
    action: u8,
}

#[repr(C)]
pub struct StretchStep {
    state: LoomBridgeAnswer,
    offset: f64,
}

impl StretchStep {
    pub const EMPTY: Self = Self {
        state: REFUSED_ANSWER,
        offset: f64::NAN,
    };
}

pub fn advance(id: u64, input: StretchTick) -> StretchStep {
    let mut state = with::<Stretch, _>(id, Clone::clone).unwrap_or_default();
    let StretchTick {
        track,
        offset,
        delta,
        scale,
        now,
        timestamp,
        phase,
        action,
    } = input;
    let track = track.into();
    let mut output = offset;
    match action {
        0 => {
            output = state.offset(
                Tick {
                    phase: EventPhase(phase),
                    delta,
                    timestamp,
                    now,
                },
                offset,
                track,
                scale,
            )
        }
        1 => output = state.pull(offset, delta, track, scale),
        2 => state.release(offset, track, scale, now),
        3 => state.settle(offset, delta, track, scale, now),
        4 => state.follow(track, delta),
        5 => output = state.settled_offset(now).unwrap_or(f64::NAN),
        _ => return StretchStep::EMPTY,
    }
    StretchStep {
        state: keep(|_: &Stretch| 0, || Some(state)),
        offset: output,
    }
}

pub fn settling(id: u64) -> bool {
    with::<Stretch, _>(id, |s| s.settling.is_some()).unwrap_or(false)
}

#[repr(C)]
pub struct StretchPlan {
    glide: GlideResult,
    edges: ScrollEdges,
    time: f64,
    scale: f64,
}

impl StretchPlan {
    pub const EMPTY: Self = Self {
        glide: GlideResult::MISSING,
        edges: ScrollEdges {
            limit: 0.,
            length: 0.,
            top: false,
            bottom: false,
        },
        time: 0.,
        scale: 1.,
    };
}

pub fn snapshot(id: u64) -> StretchPlan {
    let Some(plan) = with::<Stretch, _>(id, |s| s.settling).flatten() else {
        return StretchPlan::EMPTY;
    };
    let e = plan.edges();
    StretchPlan {
        edges: ScrollEdges {
            limit: e.furthest,
            length: e.length,
            top: e.bounces_at_start,
            bottom: e.bounces_at_end,
        },
        time: plan.anchor_time(),
        scale: 1. / plan.momentum().input().tolerance,
        glide: GlideResult::new(plan),
    }
}

pub fn blend(from: f64, begin: f64, duration: f64, now: f64) -> f64 {
    loom_runtime::controls::track::TrackingBlend {
        from,
        begin,
        duration,
    }
    .remaining(now)
}

pub fn frame(target: f64, now: f64, period: f64) -> f64 {
    let step = if period > 0. { period } else { 1. / 60. };
    if target < now {
        target + ((now - target) / step).ceil() * step
    } else {
        target
    }
}

pub fn reach(travel: f64, speed: f64, interval: f64, remaining: f64, forward: bool) -> f64 {
    let reach = travel.max(speed * interval).min(remaining);
    if reach <= 1. {
        0.
    } else if forward {
        reach
    } else {
        -reach
    }
}

#[repr(C)]
pub struct Rebase {
    steady: u8,
    bouncing: u8,
}

pub fn rebase(old: f64, new: f64, rest: f64, next: f64, moved: f64, lazy: bool) -> Rebase {
    let changed = old.is_nan() != new.is_nan() || (new - old).abs() > 1e-9;
    if changed || (next - (rest + moved)).abs() > 0.001 {
        let sooner = !new.is_nan() && (old.is_nan() || new < old);
        Rebase {
            steady: if sooner { 2 } else { 3 },
            bouncing: 1,
        }
    } else if !lazy && moved != moved.round() {
        Rebase {
            steady: 4,
            bouncing: 0,
        }
    } else {
        Rebase::NONE
    }
}

impl Rebase {
    pub const NONE: Self = Self {
        steady: 0,
        bouncing: 0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free;

    const TRACK: ScrollEdges = ScrollEdges {
        limit: 2000.,
        length: 500.,
        top: true,
        bottom: true,
    };
    fn wheel(delta: f64, time: f64, phase: Phase) -> WheelSample {
        WheelSample {
            x: 0.,
            y: delta,
            raw_x: 0.,
            raw_y: delta,
            time,
            phase: phase.0,
            momentum: 0,
            count: 0,
        }
    }

    #[test]
    fn coalesced_gesture_lift_and_rebased_glide() {
        let id = trackpad(TRACK, 100., 2., wheel(-5., 1., Phase::BEGAN)).id;
        receive(id, wheel(-11., 1.01, Phase::CHANGED), false);
        let moved = step(id, TRACK, 100., false).unwrap();
        assert!(moved.origin > 100.);
        receive(id, wheel(0., 1.02, Phase::ENDED), false);
        let released = step(id, TRACK, moved.origin, true).unwrap();
        assert!(released.velocity > 0.);
        assert!(free(id));
        assert!(step(id, TRACK, 100., true).is_none());
        let glide = glide(
            1.02,
            released.origin,
            released.velocity,
            TRACK,
            2.,
            1.,
            1. / 120.,
        );
        assert!(glide.finish > 1.02 && glide.rest > released.origin);
        let next = translate(glide.plan.id, 30., 2030.);
        assert!((next.rest - glide.rest - 30.).abs() < 0.001);
        let keys = samples(next.plan.id, 1.02, next.finish);
        let frames = find::<GlideSamples>(keys.id).unwrap();
        assert_eq!(frames.times.len(), keys.length);
        assert_eq!(frames.offsets.last(), Some(&next.rest));
        assert!(free(keys.id) && free(glide.plan.id) && free(next.plan.id));
    }

    #[test]
    fn gesture_rubber_bands_only_on_elastic_edges() {
        for top in [true, false] {
            let edges = ScrollEdges { top, ..TRACK };
            let id = trackpad(edges, 0., 2., wheel(40., 0., Phase::BEGAN)).id;
            let held = step(id, edges, 0., false).unwrap();
            assert_eq!(held.origin < 0., top);
            assert!(held.origin > -40.);
            assert!(free(id));
        }
    }

    #[test]
    fn invalid_sampling_cannot_spin_or_allocate_unbounded_tracks() {
        let plan = glide(0., 120., 3000., TRACK, 2., 0., 1e-30);
        for start in [0., f64::NAN, f64::MAX] {
            assert_eq!(samples(plan.plan.id, start, plan.finish), REFUSED_ANSWER);
        }
        assert!(free(plan.plan.id));
    }

    #[test]
    fn reveal_and_mirrored_scroll_are_relative_to_the_viewport() {
        let view = ControlRect {
            x: 10.,
            y: 20.,
            width: 200.,
            height: 300.,
        };
        let row = ControlRect {
            x: 70.,
            y: 270.,
            width: 30.,
            height: 40.,
        };
        assert!(reveal(row, view, 120., 0., 0., 8.).is_nan());
        assert_eq!(reveal(row, view, 120., 5., 20., 8.), 357.);
        assert_eq!(
            target(
                row,
                view,
                ControlRect { x: 200., ..view },
                0.,
                0.,
                true,
                true,
                false,
                anchor(b"leading"),
                5.
            ),
            85.
        );
        assert_eq!(
            target(
                row,
                view,
                ControlRect { x: 200., ..view },
                0.,
                0.,
                true,
                true,
                true,
                anchor(b"leading"),
                5.
            ),
            265.
        );
    }
}

use loom_runtime::controls::scroll::{PageDirection, ScrollPosition};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Viewport {
    value: f64,
    limit: f64,
    length: f64,
    leading: f64,
    trailing: f64,
    horizontal: bool,
}

impl Viewport {
    pub fn position(self) -> ScrollPosition {
        ScrollPosition {
            value: self.value,
            furthest: self.limit,
            viewport: self.length,
            page_length: ScrollPosition::page_step(
                self.length,
                if self.horizontal {
                    [0., 0.]
                } else {
                    [self.leading, self.trailing]
                },
            ),
            horizontal: self.horizontal,
            sticks_to_bottom: false,
        }
    }

    pub fn turn(self, direction: u8) -> f64 {
        let page = match direction {
            0 => PageDirection::Left,
            1 => PageDirection::Right,
            2 => PageDirection::Up,
            _ => PageDirection::Down,
        };
        self.position().turning(page, None).unwrap_or(f64::NAN)
    }

    pub fn motion(self, delta: f64) -> f64 {
        let mut position = self.position();
        if position.move_by(delta) {
            position.value
        } else {
            f64::NAN
        }
    }
}

#[repr(C)]
pub struct GlideTick {
    offset: f64,
    done: bool,
    elastic: bool,
    position: bool,
}

impl GlideTick {
    pub fn at(plan: &GlidePlan, time: f64, current: f64, limit: f64, prepare: bool) -> Self {
        let done = time >= plan.finish();
        let offset = if done { plan.rest() } else { plan.offset(time) };
        Self::new(offset, done, current, limit, prepare && !done)
    }
    pub fn new(offset: f64, done: bool, current: f64, limit: f64, prepare: bool) -> Self {
        let elastic = offset < 0. || offset > limit;
        Self {
            offset,
            done,
            elastic,
            position: prepare || current != offset || elastic,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct WheelPolicy {
    clear_touch: bool,
    momentum: bool,
    momentum_ended: bool,
    gesture: bool,
    deferred: bool,
    lifted: bool,
    touch_down: bool,
    may_begin: bool,
    began: bool,
    defer_start: bool,
    defer_change: bool,
}

impl WheelPolicy {
    pub fn event(phase: u64, momentum: u64, precise: bool, can_defer: bool, hold: bool) -> Self {
        let contains = |flags: u64, mask: Phase| flags & mask.0 != 0;
        let ended = |flags| contains(flags, Phase::ENDED) || contains(flags, Phase::CANCELLED);
        let may_begin = contains(phase, Phase::MAY_BEGIN);
        let began = contains(phase, Phase::BEGAN);
        let phase = Phase(phase);
        let defer_start = phase == Phase::BEGAN && can_defer && hold;
        let defer_change = phase == Phase::CHANGED && can_defer;
        Self {
            clear_touch: phase == Phase::NONE && momentum == 0,
            momentum: phase == Phase::NONE && momentum != 0,
            momentum_ended: ended(momentum),
            gesture: precise && phase != Phase::NONE,
            deferred: defer_change
                || (can_defer && phase == Phase::NONE)
                || (precise && defer_start),
            lifted: ended(phase.0),
            touch_down: may_begin || began,
            may_begin,
            began,
            defer_start,
            defer_change,
        }
    }
}

pub fn steps_directly(period: f64, divisor: f64, elapsed: f64) -> bool {
    let native = if period > 0. {
        period / divisor.max(1.)
    } else {
        1. / 120.
    };
    elapsed >= native * 0.75
}

pub fn wheel_queue(queued: f64, dy: f64, offset: f64, limit: f64) -> f64 {
    let start = loom_motion::clamped(offset, limit);
    queued.max(-start).min(limit - start) + dy
}

pub fn reversed(queued: f64, dy: f64) -> bool {
    (queued < 0. && dy > 0.) || (queued > 0. && dy < 0.)
}
pub fn caught(value: f64, limit: f64, residual: f64) -> ControlRect {
    let viewport = Viewport {
        value,
        limit,
        length: 0.,
        leading: 0.,
        trailing: 0.,
        horizontal: false,
    };
    let caught = viewport.position().caught(residual);
    ControlRect {
        x: caught.offset,
        y: caught.overshoot.unwrap_or(f64::NAN),
        ..Default::default()
    }
}

pub fn glide_value(sample: f64, translation: f64, position: f64, lead: f64) -> f64 {
    let offset = if sample.is_nan() {
        -position
    } else {
        translation + sample
    };
    if lead.is_nan() {
        offset
    } else {
        lead - offset - position
    }
}
impl From<JumpPlan> for NavigationPlan {
    fn from(plan: JumpPlan) -> Self {
        Self {
            origin: plan.origin,
            far: plan.far,
            settle_may_near: plan.may_near,
            resets_residuals: plan.reset,
            far_from: plan.far_from,
            near_from: plan.near_from,
            trail_from: plan.trail_from,
            trail_until: plan.trail_until,
            to_bottom: plan.bottom,
        }
    }
}
pub fn spring_parameters(duration: f64, settle: f64) -> ControlRect {
    let omega = settle / duration.max(0.05);
    ControlRect {
        x: omega * omega,
        y: 2. * omega,
        ..Default::default()
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IndicatorStyle {
    width: f64,
    expanded: f64,
    inset: f64,
    radius: f64,
    top: f64,
    bottom: f64,
    styled: bool,
}
fn value_or(value: f64, fallback: f64) -> f64 {
    if value.is_nan() { fallback } else { value }
}
impl IndicatorStyle {
    pub fn width(self, hover: bool) -> f64 {
        let width = value_or(self.width, Scroller::WIDTH);
        if hover {
            value_or(self.expanded, Scroller::HOVER_WIDTH.max(width))
        } else {
            width
        }
    }
    pub fn inset(self) -> f64 {
        value_or(self.inset, Scroller::INSET)
    }
    pub fn radius(self, width: f64, hover: bool) -> f64 {
        if hover {
            width / 2.
        } else {
            value_or(self.radius, width / 2.).min(width / 2.)
        }
    }
    pub fn insets(self, top: f64, bottom: f64, chrome_top: f64, chrome_bottom: f64) -> ControlRect {
        let inset = |scroll: f64, chrome: f64, extra: f64| {
            if extra.is_nan() {
                scroll
            } else {
                scroll.max(chrome) + extra
            }
        };
        ControlRect {
            x: inset(top, chrome_top, self.top),
            y: inset(bottom, chrome_bottom, self.bottom),
            ..Default::default()
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Track {
    top: f64,
    length: f64,
    start: f64,
    track: f64,
    needed: bool,
}
pub fn indicator_track(
    style: IndicatorStyle,
    height: f64,
    content: f64,
    top: f64,
    bottom: f64,
    chrome_top: f64,
    chrome_bottom: f64,
    margin: f64,
    minimum: f64,
) -> Track {
    let insets = style.insets(top, bottom, chrome_top, chrome_bottom);
    let (top, bottom) = if style.styled {
        (insets.x, insets.y)
    } else {
        (top.max(0.), bottom.max(0.))
    };
    let length = height - top - bottom;
    let start = top + margin;
    let track = if minimum > 0. {
        minimum.max(length - margin * 2.)
    } else {
        length - margin * 2.
    };
    let bar = Scroller {
        start,
        track,
        visible: height,
        content,
    };
    Track {
        top,
        length,
        start,
        track,
        needed: (minimum > 0. || length > margin * 2.) && bar.needed(),
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Knob {
    bar: ScrollBar,
    style: IndicatorStyle,
    width: f64,
    normal: f64,
    hover: f64,
    offset: f64,
}
impl Knob {
    pub fn frame(self, expanded: bool, scale: f64) -> ControlRect {
        let bar = Scroller::from(self.bar);
        let rounded = |value: f64| {
            if scale.is_nan() {
                value
            } else {
                (value * scale).round() / scale
            }
        };
        let height = rounded(bar.length(self.offset));
        let y = rounded(bar.position(self.offset, height));
        let width = value_or(
            if expanded { self.hover } else { self.normal },
            self.style.width(expanded),
        );
        ControlRect {
            x: self.width - self.style.inset() - width,
            y,
            width,
            height,
        }
    }
    pub fn contains(self, x: f64, y: f64, top: f64, length: f64) -> bool {
        let edge = self.width - Scroller::REACH;
        let left = if self.style.styled {
            edge.min(self.frame(false, f64::NAN).x)
                .min(self.frame(true, f64::NAN).x)
        } else {
            edge
        };
        x >= left && x <= self.width && y >= top && y < top + length
    }
    pub fn drag(self, y: f64, grab: f64, scale: f64) -> f64 {
        Scroller::from(self.bar).offset(y, grab, self.frame(false, scale).height)
    }
}

use loom_runtime::controls::wheel::{Phase as RoutePhase, ScrollOutcome, ScrollRoute};

#[repr(C)]
#[derive(Default)]
pub struct WheelRoute {
    target: u8,
    momentum: u8,
    delivery: u8,
    phase: u8,
    inertia: u8,
    resolved: bool,
    claims: bool,
    needs_hit: bool,
}

pub fn route(
    phase: u64,
    momentum: u64,
    target: bool,
    resolved: bool,
    coasting: bool,
    claims: bool,
    hit: i8,
) -> WheelRoute {
    let mut state =
        ScrollRoute::from_bindings(target.then_some(1), resolved, coasting.then_some(2), claims);
    let phase = RoutePhase::from_flags(phase);
    let momentum = RoutePhase::from_flags(momentum);
    if hit < 0 && state.needs_hit(phase, momentum) {
        return WheelRoute {
            needs_hit: true,
            ..Default::default()
        };
    }
    let outcome = state.route(phase, momentum, || (hit > 0).then_some(3));
    let (target, resolved, coasting, claims) = state.bindings();
    let code = |phase| match phase {
        RoutePhase::None => 0,
        RoutePhase::Began => 1,
        RoutePhase::Ended => 3,
        RoutePhase::Cancelled => 4,
        _ => 2,
    };
    let (delivery, phase, inertia) = match outcome {
        ScrollOutcome::Pass => (0, 0, 0),
        ScrollOutcome::Swallow => (4, 0, 0),
        ScrollOutcome::Deliver {
            instance,
            phase,
            momentum,
        } => (instance as u8, code(phase), code(momentum)),
    };
    WheelRoute {
        target: target.unwrap_or_default() as u8,
        momentum: coasting.unwrap_or_default() as u8,
        delivery,
        phase,
        inertia,
        resolved,
        claims,
        needs_hit: false,
    }
}

pub fn destination(
    to: f64,
    shown: f64,
    position: f64,
    limit: f64,
    bottom: bool,
    aim: f64,
    explicit: bool,
) -> f64 {
    if bottom && !explicit {
        limit
    } else {
        loom_motion::clamped(
            if explicit {
                aim
            } else {
                to + (position - shown)
            },
            limit,
        )
    }
}

#[repr(C)]
#[derive(Default)]
pub struct ScrollDecision {
    pub move_by: f64,
    pub wait: bool,
    pub fly: bool,
    pub cancel: bool,
}

pub fn decision(target: f64, old: f64, animated: bool, duration: f64) -> ScrollDecision {
    let active = animated && duration > 0.;
    ScrollDecision {
        move_by: target - old,
        wait: active && target == old,
        fly: active && target != old,
        cancel: !animated || duration <= 0.,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Pin {
    edge: bool,
    populated: bool,
}

pub fn pin(
    held: bool,
    bottom: bool,
    sticky: bool,
    rtl: bool,
    value: f64,
    limit: f64,
    height: f64,
    lead: f64,
    top: f64,
    end: f64,
    padding: f64,
) -> Pin {
    let edge = !held
        && if bottom {
            sticky
        } else if rtl {
            value >= limit - 0.5
        } else {
            value <= 0.5
        };
    Pin {
        edge,
        populated: height - lead > top + end + padding + 0.5,
    }
}

pub fn pin_target(
    value: f64,
    before: f64,
    after: f64,
    elastic: bool,
    rtl: bool,
    old: f64,
    new: f64,
) -> f64 {
    let next = value + if rtl { old - new } else { new - old };
    if elastic && (value < 0. || value > before + 0.5) {
        next
    } else {
        loom_motion::clamped(next, after)
    }
}

#[cfg(test)]
mod wheel_route_tests {
    use super::*;
    #[test]
    fn resolution_is_lazy_and_lost_momentum_is_swallowed() {
        assert!(!route(32, 0, false, false, false, false, -1).needs_hit);
        assert!(route(1, 0, false, false, false, false, -1).needs_hit);
        let begin = route(1, 0, false, false, false, false, 1);
        assert!(begin.resolved);
        assert_eq!((begin.delivery, begin.target, begin.phase), (3, 3, 1));
        let end = route(8, 0, true, true, false, false, -1);
        assert_eq!((end.delivery, end.momentum, end.phase), (1, 1, 3));
        assert!(!end.resolved && end.claims);
        assert_eq!(route(0, 4, false, false, true, true, -1).delivery, 2);
        let gone = route(0, 8, false, false, false, true, -1);
        assert_eq!(gone.delivery, 4);
        assert!(!gone.claims);
    }

    #[test]
    fn row_pins_follow_the_visible_edge_and_keep_overscroll() {
        assert!(pin(false, false, false, true, 199.5, 200., 40., 0., 0., 0., 0.).edge);
        assert_eq!(pin_target(199., 200., 200., false, true, 10., 1.), 200.);
        assert_eq!(pin_target(-8., 200., 200., true, false, 10., 1.), -17.);
        assert_eq!(destination(199., 100., 93., 202., true, 0., false), 202.);
        assert_eq!(destination(199., 100., 93., 202., true, 41., true), 41.);
    }
}
