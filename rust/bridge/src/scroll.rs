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
