use crate::{LoomBridgeAnswer, REFUSED_ANSWER, find, keep, with};
use loom_motion::{
    AxisMode, Edges, GestureVelocity, GlideFrames, GlidePlan, GlideSamples, Phase, RubberBand,
    ScrollEvent, TrackpadGesture,
};
use loom_runtime::controls::{
    Point, chain::{Router as Chain, Target}, wheel::Axis as ChainAxis,
    scroll::{Scroller, ScrollerPress},
    stretch::{self, Strip},
};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ChainState {
    last: f64, timeout: f64, owner: isize, axis: u8, timed: bool, claimed: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ChainTarget {
    offset: f64, limit: f64, consumed: f64, horizontal: bool, redirects: bool, mirrored: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct ChainResult {
    next: ChainState, remaining: f64, horizontal: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct ShortChain {
    result: ChainResult, first: ChainTarget, second: ChainTarget,
}

impl From<Chain> for ChainState {
    fn from(chain: Chain) -> Self {
        let last = chain.last_event();
        Self {
            last: last.unwrap_or_default(), timed: last.is_some(), timeout: chain.timeout(),
            owner: chain.owner.map_or(-1, |id| id.0 as isize),
            axis: match chain.axis { Some(ChainAxis::Horizontal) => 1, Some(ChainAxis::Vertical) => 2, None => 0 },
            claimed: last.is_some_and(|t| chain.claimed(t)),
        }
    }
}

impl ChainState {
    pub fn begin(timeout: f64, claim: bool, time: f64) -> Self {
        let mut chain = Chain::new(timeout);
        if claim { chain.claim(time); }
        chain.into()
    }

    fn restore(self) -> Chain {
        let owner = (self.owner >= 0).then_some(InstanceId(self.owner as u64));
        let axis = match self.axis { 1 => Some(ChainAxis::Horizontal), 2 => Some(ChainAxis::Vertical), _ => None };
        Chain::resume(self.timeout, self.timed.then_some(self.last), axis, owner, self.claimed)
    }

    pub fn status(self, time: f64) -> u8 {
        let chain = self.restore();
        u8::from(chain.locked(time)) | u8::from(chain.claimed(time)) << 1 | u8::from(chain.owned(InstanceId(0), time)) << 2
    }

    pub fn short(self, first: ChainTarget, second: ChainTarget, count: usize, dx: f64, dy: f64, precise: bool, time: f64) -> ShortChain {
        let mut pair = [first, second];
        let result = self.route(&mut pair[..count.min(2)], dx, dy, precise, time);
        ShortChain { result, first: pair[0], second: pair[1] }
    }

    pub fn route(self, rows: &mut [ChainTarget], dx: f64, dy: f64, precise: bool, time: f64) -> ChainResult {
        let mut chain = self.restore();
        let heap;
        let targets: &[Target] = match rows {
            [] => &[],
            [first] => &[first.target(0)],
            [first, second] => &[first.target(0), second.target(1)],
            _ => {
                heap = rows.iter().enumerate().map(|(i, row)| row.target(i)).collect::<Vec<_>>();
                &heap
            }
        };
        let (axis, remaining) = chain.route(targets, Point { x: dx, y: dy }, precise, time, |step| {
            let row = &mut rows[step.instance as usize];
            row.offset = step.offset;
            row.consumed = step.consumed;
        });
        ChainResult { next: chain.into(), remaining, horizontal: axis == ChainAxis::Horizontal }
    }
}

impl ChainTarget {
    fn target(self, i: usize) -> Target {
        let axis = if self.horizontal { ChainAxis::Horizontal } else { ChainAxis::Vertical };
        let mut target = Target::new(InstanceId(i as u64), i as u32, axis, self.offset, self.limit);
        target.redirects = self.redirects;
        target.mirrored = self.mirrored;
        target
    }
}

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
            let last = if end == f64::INFINITY { start } else { end };
            let count = (last - start) / frames.period();
            if !start.is_finite()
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

#[repr(C)]
pub struct BendView {
    a: f64, b: f64, c: f64, d: f64, tx: f64, ty: f64,
    width: f64, height: f64, scale: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct BendPlan {
    head: ControlRect, edge: ControlRect, source: ControlRect, fade: f32, pub valid: bool,
}

impl BendView {
    pub fn plan(self, input: &[f64], geometry: &mut [f32]) -> Option<BendPlan> {
        use loom_render::{clip::RoundedRect, geometry::{Affine, Edges as ClipEdges}, list::BoxShape, scroll_bend::ScrollBend};
        let (rows, tail) = input.as_chunks::<8>();
        if !tail.is_empty() || !self.scale.is_finite() || self.scale <= 0. { return None; }
        let clips = rows.iter().map(|&[left, top, right, bottom, tl, tr, br, bl]| RoundedRect {
            rect: ClipEdges { left, top, right, bottom }, radii: [tl, tr, br, bl], smooth: false,
        }).collect::<Vec<_>>();
        let transform = Affine { a: self.a, b: self.b, c: self.c, d: self.d, tx: self.tx, ty: self.ty };
        let frame = Frame { x: 0., y: 0., width: self.width, height: self.height };
        let bend = ScrollBend::new(transform, BoxShape { frame, ..Default::default() }, &clips, self.scale)?;
        if geometry.len() != bend.geometry.len() || !bend.geometry.iter().all(|n| n.is_finite()) || !bend.fade.is_finite() { return None; }
        if ![bend.head, bend.edge, bend.source].iter().all(|r| [r.x, r.y, r.x + r.width, r.y + r.height].into_iter().all(|n| (n as f32).is_finite())) { return None; }
        geometry.copy_from_slice(&bend.geometry);
        Some(BendPlan { head: bend.head.into(), edge: bend.edge.into(), source: bend.source.into(), fade: bend.fade, valid: true })
    }
}

impl From<Frame> for ControlRect {
    fn from(r: Frame) -> Self {
        Self { x: r.x, y: r.y, width: r.width, height: r.height }
    }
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
    fn a_glide_without_an_end_keeps_its_start_and_its_rest() {
        let plan = glide(f64::INFINITY, 500., 3000., TRACK, 2., 10., 1. / 120.);
        let keys = samples(plan.plan.id, 10., plan.finish);
        let frames = find::<GlideSamples>(keys.id).unwrap();
        assert_eq!(frames.times, [10., f64::INFINITY]);
        assert_eq!(frames.offsets.last(), Some(&plan.rest));
        assert!(free(keys.id) && free(plan.plan.id));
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

pub use loom_runtime::controls::scroll::WheelRoll;

#[repr(C)]
#[derive(Default)]
pub struct RollStep {
    roll: WheelRoll,
    offset: f64,
    continues: bool,
}

impl RollStep {
    pub fn add(roll: WheelRoll, distance: f64, now: f64) -> Self {
        let joined = roll.joined(distance);
        Self { roll: joined.unwrap_or_else(|| WheelRoll::started(distance, now)), continues: joined.is_some(), offset: 0. }
    }

    pub fn advance(roll: WheelRoll, view: Viewport, now: f64, scale: f64) -> Self {
        let mut position = view.position();
        let next = roll.advance(&mut position, now, scale);
        Self { roll: next.unwrap_or_default(), continues: next.is_some(), offset: position.value }
    }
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
        Scroller::radius(width, hover, self.radius)
    }
    pub fn insets(self, top: f64, bottom: f64, chrome_top: f64, chrome_bottom: f64) -> ControlRect {
        let extra = [self.top, self.bottom].map(|v| (!v.is_nan()).then_some(v));
        let [x, y] = Scroller::track_insets([top, bottom], [chrome_top, chrome_bottom], extra);
        ControlRect { x, y, ..Default::default() }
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
        let (y, height) = bar.knob(self.offset, scale);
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

pub use loom_runtime::display::{PinBounds, PinPlacement};

#[repr(C)]
#[derive(Default)]
pub struct PinRange {
    pub first: usize,
    pub end: usize,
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

#[derive(Default)]
#[repr(C)]
pub struct WheelMotion {
    reset: bool,
    defer: bool,
    acquire: bool,
    release: bool,
    prime: bool,
    mark: bool,
    frames: bool,
}
impl WheelPolicy {
    pub fn motion(
        self,
        same: bool,
        ended: bool,
        direct: bool,
        can_defer: bool,
        holds: bool,
        tracking: bool,
        gliding: bool,
        primed: bool,
    ) -> WheelMotion {
        let reset = self.may_begin || self.began || !same || ended;
        let defer = !self.may_begin && (self.defer_start || self.defer_change && !direct);
        let tracking = if self.may_begin {
            can_defer && holds
        } else {
            (self.began || tracking) && (!self.lifted || defer)
        };
        WheelMotion {
            reset,
            defer,
            acquire: self.touch_down && !self.lifted,
            release: !defer && !self.may_begin && self.lifted,
            prime: self.may_begin && tracking,
            mark: !self.may_begin && !defer && tracking && !primed,
            frames: defer || can_defer && (tracking || !self.may_begin && gliding),
        }
    }
}

#[derive(Default)]
#[repr(C)]
pub struct WheelMove {
    start: f64,
    settle: bool,
    report: bool,
}
pub fn wheel_move(value: f64, limit: f64, delta: f64) -> WheelMove {
    let start = loom_motion::clamped(value, limit);
    WheelMove {
        start,
        settle: value != start,
        report: loom_motion::clamped(start + delta, limit) != start,
    }
}
pub fn release_bounce(value: f64, limit: f64, velocity: f64) -> f64 {
    let held = loom_motion::clamped(value, limit);
    if value != held {
        held
    } else if velocity != 0. {
        f64::INFINITY
    } else {
        f64::NAN
    }
}
pub use loom_runtime::controls::stretch::bounce_speed;

#[cfg(test)]
mod wheel_action_tests {
    use super::*;
    #[test]
    fn touch_defers_until_frames_and_releases_on_lift() {
        let motion = |phase: Phase, direct| {
            WheelPolicy::event(phase.0, 0, true, true, true)
                .motion(true, false, direct, true, true, true, false, true)
        };
        let down = motion(Phase::BEGAN, false);
        assert!(down.reset && down.defer && down.frames && down.acquire);
        assert!(!motion(Phase::CHANGED, true).defer);
        let up = motion(Phase::ENDED, false);
        assert!(up.release && !up.reset && !up.defer);
    }
    #[test]
    fn wheel_at_an_edge_recovers_before_requesting_the_next_delta() {
        let step = wheel_move(-15., 80., -1.);
        assert_eq!(step.start, 0.);
        assert!(step.settle && !step.report);
        assert!(wheel_move(-15., 80., 1.).report);
        assert_eq!(release_bounce(108., 80., 0.), 80.);
        assert!(release_bounce(60., 80., 0.).is_nan());
    }
}

pub fn stretches(edges: ScrollEdges, scroll: bool, offset: f64, delta: f64) -> bool {
    scroll
        && (if delta > 0. {
            offset <= 0.
        } else {
            offset >= edges.limit
        })
        && stretch::reaches(edges.into(), offset - delta)
}

use loom_runtime::layout::page::PageLayout;

pub fn pin_survivor(positions: &[f64], grid: bool) -> isize {
    let mut valid = positions
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, y)| !y.is_nan());
    let choice = if grid || positions.len() == 1 {
        valid.next()
    } else {
        PageLayout::stable_row(&valid.collect::<Vec<_>>(), &mut Vec::new())
    };
    choice.map_or(-1, |(index, _)| index as isize)
}
pub fn pin_window(
    offset: f64,
    top: f64,
    rtl: bool,
    width: f64,
    height: f64,
    across: bool,
) -> ControlRect {
    let first = (if rtl { -offset } else { offset }) - top;
    let last = first + if across { width } else { height };
    ControlRect {
        x: first,
        y: last,
        ..Default::default()
    }
}

pub fn stay(
    plan: Option<&GlidePlan>,
    from: f64,
    velocity: f64,
    top: f64,
    bottom: f64,
    height: f64,
    now: f64,
) -> f64 {
    let forward = plan.map_or(velocity >= 0., |p| p.rest() >= p.anchor());
    let time = |offset: f64| {
        if let Some(plan) = plan {
            return plan.time_reaching(offset).max(now);
        }
        let distance = if forward {
            offset - from
        } else {
            from - offset
        };
        if distance <= 0. {
            now
        } else if velocity == 0. {
            f64::INFINITY
        } else {
            now + distance / velocity.abs()
        }
    };
    let above = top - height;
    let (enters, leaves) = if forward {
        (time(above), time(bottom))
    } else {
        (time(bottom), time(above))
    };
    if leaves.is_finite() {
        leaves - enters
    } else {
        f64::INFINITY
    }
}

fn crossed(times: &[f64], offsets: &[f64], origin: f64, kinks: &[f64]) -> Option<GlideSamples> {
    let count = times.len().min(offsets.len());
    if count > 1_048_576 || kinks.len() > 1_048_576 {
        return None;
    }
    let mut sorted = kinks
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .collect::<Vec<_>>();
    sorted.sort_by(f64::total_cmp);
    let mut result = GlideSamples::default();
    result.times.reserve(count);
    result.offsets.reserve(count);
    for i in 0..count {
        let track = origin + offsets[i];
        if i > 0 && !sorted.is_empty() {
            let prev = origin + offsets[i - 1];
            let low = sorted.partition_point(|&v| v <= prev.min(track));
            let high = sorted.partition_point(|&v| v < prev.max(track));
            if high > low {
                if high - low + result.times.len() > 1_048_576 {
                    return None;
                }
                for at in low..high {
                    let kink = sorted[if prev < track {
                        at
                    } else {
                        low + (high - 1 - at)
                    }];
                    let p = (kink - prev) / (track - prev);
                    result
                        .times
                        .push(times[i - 1] + (times[i] - times[i - 1]) * p);
                    result.offsets.push(prev + (track - prev) * p);
                }
            }
        }
        result.times.push(times[i]);
        result.offsets.push(track);
    }
    Some(result)
}
pub fn follow(times: &[f64], offsets: &[f64], origin: f64, kinks: &[f64]) -> LoomBridgeAnswer {
    keep(
        |s: &GlideSamples| s.times.len(),
        || crossed(times, offsets, origin, kinks),
    )
}
pub fn course(id: u64, from: f64, v: f64, top: f64, bottom: f64, height: f64, now: f64) -> f64 {
    if id == 0 {
        return stay(None, from, v, top, bottom, height, now);
    }
    with::<GlidePlan, _>(id, |plan| {
        stay(Some(plan), from, v, top, bottom, height, now)
    })
    .unwrap_or(f64::INFINITY)
}

#[cfg(test)]
mod anchor_tests {
    use super::*;
    #[test]
    fn offset_crossings_follow_backwards_and_forwards_in_order() {
        let result = crossed(&[1., 2., 3.], &[10., 0., 10.], 5., &[7., 13., 7., 5., 15.]).unwrap();
        assert_eq!(result.offsets, [15., 13., 7., 7., 5., 7., 7., 13., 15.]);
        assert_eq!(result.times, [1., 1.2, 1.8, 1.8, 2., 2.2, 2.2, 2.8, 3.]);
    }
    #[test]
    fn order_preserves_the_earliest_surviving_anchor() {
        assert_eq!(pin_survivor(&[50., f64::NAN, 5., 8., 8.], false), 2);
        assert_eq!(pin_survivor(&[50., f64::NAN, 5., 8., 8.], true), 0);
        assert_eq!(pin_survivor(&[f64::NAN], false), -1);
        assert_eq!(stay(None, 50., -10., 30., 55., 5., 0.), 2.5);
    }
}

#[derive(Default, Copy, Clone)]
#[repr(C)]
pub struct Slide {
    pub distance: f64,
    pub action: u8,
}
impl Slide {
    pub fn step(
        distance: f64,
        missing: bool,
        moved: bool,
        vertical: bool,
        bounce: f64,
        scale: f64,
    ) -> Self {
        let invalid = Self {
            action: 2,
            ..Self::default()
        };
        if missing || !distance.is_finite() {
            return invalid;
        }
        if distance.abs() <= 0.01 {
            return Self::default();
        }
        if moved || !vertical {
            return invalid;
        }
        let distance = if bounce == 0. {
            distance
        } else {
            align_bounce(distance, scale)
        };
        Self {
            distance,
            action: 1,
        }
    }
}
pub fn align_bounce(distance: f64, scale: f64) -> f64 {
    if scale > 0. && scale.is_finite() {
        (distance * scale).round() / scale
    } else {
        distance
    }
}
pub fn slide_delta(
    current: f64,
    offset_x: f64,
    offset_y: f64,
    horizontal: bool,
    anchor: f64,
    top: f64,
    leading: f64,
) -> f64 {
    if anchor.is_finite() {
        anchor - (top + leading - current)
    } else {
        current - if horizontal { offset_x } else { offset_y }
    }
}
pub fn slide_request(distance: f64, bounce: f64) -> f64 {
    let by = distance - bounce;
    if by.abs() > 0.01 { by } else { 0. }
}
#[cfg(test)]
mod slide_tests {
    use super::*;
    #[test]
    fn the_page_only_slides_one_vertical_scroller() {
        assert_eq!(Slide::step(0.01, false, true, false, 0., 2.).action, 0);
        assert_eq!(Slide::step(0., true, false, true, 0., 2.).action, 2);
        assert_eq!(Slide::step(1., false, true, true, 0., 2.).action, 2);
        assert_eq!(Slide::step(1., false, false, false, 0., 2.).action, 2);
        let step = Slide::step(-1.25, false, false, true, -0.1, 2.);
        assert_eq!((step.action, step.distance), (1, -1.5));
        assert_eq!(slide_delta(80., 3., 4., false, 27., 75., 2.), 30.);
        assert_eq!(slide_delta(80., 3., 4., true, f64::NAN, 0., 0.), 77.);
        assert_eq!(slide_request(3., 3.005), 0.);
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Batch {
    amount: f64,
    flush: bool,
    wait: bool,
    step: bool,
}
pub fn batch(queued: f64, same: bool, dy: f64, deferred: bool, offset: f64, limit: f64) -> Batch {
    let flush = !deferred || !same;
    let amount = if flush {
        dy
    } else if reversed(queued, dy) {
        wheel_queue(queued, dy, offset, limit)
    } else {
        queued + dy
    };
    Batch {
        amount,
        flush,
        wait: deferred,
        step: !deferred && dy != 0.,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct KnobPress {
    grab: f64,
    offset: f64,
    holds: bool,
    scroll: bool,
    animate: bool,
}
impl Knob {
    pub fn down(self, point: f64, top: f64, scale: f64, jumps: bool, page: f64) -> KnobPress {
        let scale = scale.max(1.);
        let knob = self.frame(true, scale);
        let result = press(point, knob.y + top, knob.height, jumps, page);
        let offset = if !result.holds {
            self.offset + result.amount
        } else if result.moves {
            self.drag(point - top, result.amount, scale)
        } else {
            self.offset
        };
        KnobPress {
            grab: result.amount,
            offset,
            holds: result.holds,
            scroll: result.moves || !result.holds,
            animate: !result.holds,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Activity {
    pub notify: bool,
    pub schedule: bool,
    pub delay: f64,
}
pub fn activity(phase: u8, live: bool, handles: bool, same: bool, rest: f64) -> Activity {
    match phase {
        0 if handles && !live => Activity {
            notify: !same,
            schedule: true,
            delay: rest,
        },
        1 => Activity {
            notify: !live,
            ..Default::default()
        },
        2 => Activity {
            notify: live,
            ..Default::default()
        },
        3 if live => Activity {
            schedule: true,
            delay: 0.05,
            ..Default::default()
        },
        _ => Activity::default(),
    }
}
#[cfg(test)]
mod batch_tests {
    use super::*;
    #[test]
    fn grabbing_paging_and_jumping_use_the_displayed_knob() {
        let knob = Knob {
            bar: ScrollBar {
                start: 0.,
                track: 200.,
                visible: 200.,
                content: 800.,
            },
            style: IndicatorStyle {
                width: 3.,
                expanded: 8.,
                inset: 0.,
                radius: 2.,
                top: 0.,
                bottom: 0.,
                styled: true,
            },
            width: 500.,
            normal: 3.,
            hover: 8.,
            offset: 200.,
        };
        let frame = knob.frame(true, 2.);
        let grab = knob.down(frame.y + 10. + frame.height * 0.5, 10., 2., false, 180.);
        assert!(grab.holds && !grab.scroll && (grab.grab - 0.5).abs() < 1e-7);
        let page = knob.down(200., 10., 2., false, 180.);
        assert!(page.scroll && page.animate && !page.holds);
        assert_eq!(page.offset, 380.);
        let jump = knob.down(200., 10., 2., true, 180.);
        assert!(jump.holds && jump.scroll && !jump.animate);
        assert_eq!(jump.offset, knob.drag(190., jump.grab, 2.));
    }
    #[test]
    fn coalescing_keeps_the_reversed_distance_at_edges() {
        let turn = batch(38., true, -8., true, 92., 100.);
        assert_eq!(turn.amount, 0.);
        assert!(turn.wait && !turn.flush && !turn.step);
        assert_eq!(batch(20., true, 4., true, 90., 100.).amount, 24.);
        assert!(batch(5., false, 0., true, 0., 5.).flush);
        assert!(batch(0., false, 9., false, 0., 5.).step);
    }
    #[test]
    fn only_the_first_wheel_event_reports_the_start() {
        assert!(activity(0, false, true, false, 0.2).notify);
        let next = activity(0, false, true, true, 0.2);
        assert!(!next.notify && next.schedule && next.delay == 0.2);
        assert!(!activity(0, true, true, false, 0.2).schedule);
        assert!(!activity(1, true, true, false, 0.).notify);
        assert!(activity(2, true, true, false, 0.).notify);
        assert!(!activity(3, false, true, false, 0.).schedule);
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Drift {
    moved: f64,
    base: f64,
    translate: bool,
}
pub fn drift(
    owned: bool,
    same: bool,
    setting: bool,
    base: f64,
    current: f64,
    previous: f64,
    delta: f64,
    explicit: bool,
    limit: f64,
    last_limit: f64,
) -> Drift {
    let moved = if explicit { delta } else { current - previous };
    let translate = owned && same && !setting && (moved.abs() > 1e-6 || limit != last_limit);
    Drift {
        moved,
        base: if translate { base + moved } else { base },
        translate,
    }
}
pub fn sample_glide(current: f64, last: f64, track: f64, tracked: bool, limit: f64) -> GlideTick {
    let offset = if tracked {
        track + (current - last)
    } else {
        current
    };
    GlideTick::new(offset, false, current, limit, false)
}
pub fn settle_after_stop(offset: f64, limit: f64, touch: bool) -> f64 {
    if touch {
        f64::NAN
    } else {
        release_bounce(offset, limit, 0.)
    }
}
#[cfg(test)]
mod drift_tests {
    use super::*;
    #[test]
    fn moving_content_and_changing_extent_request_one_rebase() {
        let changed = drift(true, true, false, 40., 120., 100., 0., false, 800., 800.);
        assert!(changed.translate && changed.moved == 20. && changed.base == 60.);
        assert!(drift(true, true, false, 40., 100., 100., 0., false, 820., 800.).translate);
        assert!(!drift(true, true, true, 40., 120., 100., 0., false, 820., 800.).translate);
        assert!(!drift(true, false, false, 40., 120., 100., 0., false, 820., 800.).translate);
        let nested = drift(true, true, false, 40., 120., 100., 4., true, 820., 800.);
        assert_eq!(nested.base, 44.);
    }
    #[test]
    fn catch_uses_the_live_origin_unless_a_presentation_track_exists() {
        let positioned = sample_glide(125., 100., 90., true, 500.);
        assert!(positioned.position && !positioned.elastic && positioned.offset == 115.);
        let live = sample_glide(125., 100., 0., false, 500.);
        assert!(!live.position && live.offset == 125.);
        assert_eq!(settle_after_stop(525., 500., false), 500.);
        assert!(settle_after_stop(525., 500., true).is_nan());
        assert!(settle_after_stop(125., 500., false).is_nan());
    }
}

#[repr(C)]
#[derive(Default)]
pub struct LiveFlight {
    value: f64,
    remaining: f64,
    active: bool,
}
pub fn displayed(old: f64, residual: f64, start: f64, duration: f64, now: f64) -> LiveFlight {
    let remaining = NavigationPlan::remaining(Some(start + duration), now, 0.);
    let active = remaining > 0. && residual.is_finite();
    LiveFlight {
        value: if active { old - residual } else { old },
        remaining: remaining.max(0.),
        active,
    }
}
pub fn jump_displacement(
    old: f64,
    presented: f64,
    target: f64,
    viewport: f64,
    furthest: f64,
    replacing: bool,
    settled: f64,
    scale: f64,
) -> f64 {
    let plan = NavigationPlan::new(Jump {
        old,
        presented,
        target,
        viewport,
        furthest,
        replacing,
        content: -old,
        duration: 0.,
        now: 0.,
    });
    let far = plan.is_far_after_settling(presented, settled, viewport);
    NavigationPlan::displacement(plan.start(far), -target, scale)
}
#[cfg(test)]
mod navigation_live {
    use super::*;
    #[test]
    fn the_next_jump_begins_at_the_visible_position() {
        let p = displayed(300., 25., 9., 2., 10.);
        assert!(p.active && p.value == 275. && p.remaining == 1.);
        assert_eq!(
            jump_displacement(300., p.value, 325., 200., 1200., true, 325., 2.),
            50.
        );
        assert_eq!(
            jump_displacement(300., p.value, 1125., 200., 1200., true, 1125., 2.),
            200.
        );
        assert_eq!(jump_displacement(300., 300., 700., 200., 700., false, 700., 2.), 400.);
        assert_eq!(jump_displacement(700., 700., 300., 200., 700., false, 300., 2.), -400.);
        let expired = displayed(300., 25., 9., 2., 11.);
        assert!(!expired.active && expired.value == 300. && expired.remaining == 0.);
    }
}

pub fn request(
    id: &str,
    kind: u8,
    anchor: &str,
    number: f64,
    animated: bool,
) -> Option<request::ScrollRequest> {
    use request::Aim;
    let value = if number.is_finite() { number } else { 0. };
    let aim = match kind {
        0 => Aim::Anchor(Anchor::named(anchor), value),
        1 => Aim::Reveal(value),
        2 if number.is_finite() => Aim::Offset(number),
        3 if number.is_finite() => Aim::By(number),
        4 => Aim::Centered(if value > 0. { value } else { 1. }),
        5 | 6 => Aim::Minimal {
            top: kind == 5,
            previous: value,
        },
        _ => return None,
    };
    Some(request::ScrollRequest {
        id: id.to_owned(),
        aim,
        animated,
    })
}
#[cfg(test)]
mod action_tests {
    use super::*;
    #[test]
    fn direct_actions_keep_the_same_defaults_as_document_effects() {
        let aim = |kind, value| request("entry", kind, "end", value, true).map(|r| r.aim);
        assert_eq!(
            aim(0, f64::NAN),
            Some(request::Aim::Anchor(Anchor::End, 0.))
        );
        assert_eq!(aim(1, 10.), Some(request::Aim::Reveal(10.)));
        assert_eq!(aim(2, 25.), Some(request::Aim::Offset(25.)));
        assert_eq!(aim(3, -5.), Some(request::Aim::By(-5.)));
        assert_eq!(aim(3, f64::INFINITY), None);
        assert_eq!(aim(4, 2.), Some(request::Aim::Centered(2.)));
        assert_eq!(
            aim(5, 12.),
            Some(request::Aim::Minimal {
                top: true,
                previous: 12.
            })
        );
        assert_eq!(
            aim(6, 5.),
            Some(request::Aim::Minimal {
                top: false,
                previous: 5.
            })
        );
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct PathFrame {
    time: f64,
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct PathRun {
    count: usize,
    scales: bool,
    fades: bool,
}

pub fn path_at(stops: &[f64], at: f64) -> Option<PathFrame> {
    let [x, y, scale, opacity] =
        loom_runtime::display::ScrollPath::from_samples(0., stops)?.sample(at);
    Some(PathFrame {
        time: 0.,
        x,
        y,
        scale,
        opacity,
    })
}

pub fn path_run(
    stops: &[f64],
    base: f64,
    times: &[f64],
    offsets: &[f64],
    out: &mut [PathFrame],
) -> Option<PathRun> {
    if times.len() != offsets.len() || out.len() != times.len() || times.len() < 2 {
        return None;
    }
    let path = loom_runtime::display::ScrollPath::from_samples(base, stops)?;
    let mut count = 0;
    let (moves, scales, fades) = path.ride(offsets, |index, [x, y, scale, opacity]| {
        out[count] = PathFrame {
            time: times[index],
            x,
            y,
            scale,
            opacity,
        };
        count += 1;
    });
    Some(PathRun {
        count: if moves { count } else { 0 },
        scales,
        fades,
    })
}

#[test]
fn path_tracks_keep_plateau_edges_and_rebase_the_scale() {
    let stops = [0., 0., 1., 2., 1., 10., 20., 3., 3., 0.];
    let mut frames = [PathFrame::default(); 6];
    let times = [0., 1., 2., 3., 4., 5.];
    let path = path_run(&stops, 0., &times, &[0., 0., 0., 5., 10., 10.], &mut frames).unwrap();
    assert!(path.fades && path.scales);
    assert_eq!(path.count, 5);
    assert_eq!(frames[1].time, 2.);
    assert_eq!(
        (frames[2].x, frames[2].y, frames[2].scale, frames[2].opacity),
        (10., 1., 1.25, 0.5)
    );
    assert_eq!(
        path_run(&stops, 0., &times, &[0.; 6], &mut frames)
            .unwrap()
            .count,
        0
    );
    assert!(path_at(&stops[..9], 5.).is_none());
    assert!(path_at(&[0.; 10], 5.).is_none());
}

pub fn live_event(
    phase: u8,
    vertical: bool,
    follows: bool,
    current: bool,
    offset: f64,
    previous: f64,
) -> u8 {
    if !vertical || !follows {
        return 0;
    }
    match phase {
        1 => 1,
        2 if current && previous != offset => 2,
        3 if current => 3,
        _ => 0,
    }
}

#[test]
fn live_events_follow_only_the_claimed_vertical_list() {
    let event = |phase, current, offset| live_event(phase, true, true, current, offset, 20.);
    assert_eq!(event(1, false, 20.), 1);
    assert_eq!(event(2, true, 20.), 0);
    assert_eq!(event(2, true, 21.), 2);
    assert_eq!(event(2, false, 21.), 0);
    assert_eq!(event(3, false, 21.), 0);
    assert_eq!(event(3, true, 21.), 3);
    assert_eq!(live_event(1, false, true, true, 0., 0.), 0);
    assert_eq!(live_event(1, true, false, true, 0., 0.), 0);
}

use loom_runtime::{
    controls::segments_wheel::{Route as SegmentRoute, SegmentsWheel, WheelEvent},
    identity::InstanceId,
};

enum Horizontal {
    Strip(stretch::StripWheel),
    Segments(SegmentsWheel),
}

#[repr(C)]
#[derive(Default)]
pub struct TurnInput {
    x: f64,
    y: f64,
    offset: f64,
    limit: f64,
    phase: u64,
    momentum: u64,
    precise: bool,
    shift: bool,
    present: bool,
    rendered: bool,
    horizontal: bool,
    passes: bool,
    rtl: bool,
    pager: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct TurnStep {
    x: f64,
    y: f64,
    shift: bool,
    target: bool,
    keep: bool,
    clear: bool,
    hold: bool,
    release: bool,
    reset: bool,
    scroll: bool,
    check: bool,
}

const LATCHED: InstanceId = InstanceId(1);

pub fn router(segments: bool) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            Some(Mutex::new(if segments {
                Horizontal::Segments(Default::default())
            } else {
                Horizontal::Strip(Default::default())
            }))
        },
    )
}

pub fn lookup(id: u64, phase: u64, momentum: u64, present: bool) -> Option<bool> {
    let handle = find::<Mutex<Horizontal>>(id)?;
    let mut state = handle.lock().ok()?;
    let (phase, momentum) = (EventPhase(phase), EventPhase(momentum));
    Some(match &mut *state {
        Horizontal::Strip(s) => s.needs_target(phase, momentum),
        Horizontal::Segments(s) => {
            if !present {
                s.forget(LATCHED)
            }
            s.needs_target(phase, momentum)
        }
    })
}

pub fn turn(id: u64, t: TurnInput) -> Option<TurnStep> {
    let handle = find::<Mutex<Horizontal>>(id)?;
    let mut state = handle.lock().ok()?;
    let mut out = TurnStep::default();
    let e = WheelEvent {
        token: 1,
        delta: Point { x: t.x, y: t.y },
        phase: EventPhase(t.phase),
        momentum: EventPhase(t.momentum),
        shift: t.shift,
    };
    match &mut *state {
        Horizontal::Strip(s) => {
            let mut earlier = Vec::new();
            let available = t.present.then_some(Strip {
                offset: t.offset,
                furthest: t.limit,
                horizontal_only: t.horizontal,
                passes_wheel: t.passes,
                rtl: t.rtl,
                pager: t.pager,
                rendered: t.rendered,
            });
            out.target = s
                .route(
                    e,
                    t.precise,
                    &mut earlier,
                    || available.map(|_| LATCHED),
                    |_| available,
                )
                .is_some();
            out.keep = s.has_target();
            out.hold = out.target && !s.buffered().is_empty();
            out.clear = s.buffered().is_empty() || (out.hold && s.buffered().len() == 1);
            out.release = !earlier.is_empty();
            out.reset = stretch::StripWheel::starts(e.phase) || out.release;
        }
        Horizontal::Segments(s) => {
            let r = s.route(
                e,
                || t.present.then_some((LATCHED, t.limit)),
                |_, delta, shift| {
                    out.scroll = true;
                    out.x = delta.x;
                    out.y = delta.y;
                    out.shift = shift;
                    true
                },
            );
            out.target = r == SegmentRoute::Consumed;
            out.check = out.scroll && t.phase == 0 && t.momentum == 0;
            out.release = matches!(r, SegmentRoute::Pass(held) if !held.is_empty());
            out.keep = s.target.is_some();
            out.hold = out.keep && out.target && !out.scroll && !s.held().is_empty();
            out.clear = !out.hold || s.held().len() == 1;
        }
    }
    Some(out)
}

#[test]
fn undecided_horizontal_routes_release_the_native_events_on_a_vertical_move() {
    for segments in [true, false] {
        let id = router(segments).id;
        let phase = EventPhase::BEGAN.0;
        assert_eq!(lookup(id, phase, 0, false), Some(true));
        let send = |phase, y| {
            turn(
                id,
                TurnInput {
                    phase,
                    y,
                    precise: true,
                    limit: 40.,
                    horizontal: true,
                    rendered: true,
                    present: true,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let start = send(phase, 0.);
        assert!(start.target && start.hold && start.clear && start.keep);
        assert_eq!(lookup(id, 4, 0, true), Some(false));
        assert!(!send(4, 0.).clear);
        let end = send(4, 9.);
        assert!(end.release && end.clear && !end.hold && !end.target);
        assert!(crate::free(id));
    }
}

use loom_runtime::controls::swipe_wheel::{RevealHost, RevealRow, SwipeWheel, WheelState};

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct RevealState {
    kind: u8,
    translation: f64,
    skip: bool,
}

impl From<RevealState> for WheelState<()> {
    fn from(state: RevealState) -> Self {
        match state.kind {
            1 => Self::Waiting(()),
            2 => Self::Tracking {
                translation: state.translation,
                skip_change: state.skip,
            },
            3 => Self::SuppressingMomentum,
            _ => Self::Idle,
        }
    }
}

impl From<WheelState<()>> for RevealState {
    fn from(state: WheelState<()>) -> Self {
        let kind = match state {
            WheelState::Idle => 0,
            WheelState::Waiting(()) => 1,
            WheelState::Tracking {
                translation,
                skip_change,
            } => {
                return Self {
                    kind: 2,
                    translation,
                    skip: skip_change,
                };
            }
            WheelState::SuppressingMomentum => 3,
        };
        Self {
            kind,
            ..Default::default()
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct RevealInput {
    state: RevealState,
    phase: u64,
    momentum: u64,
    dx: f64,
    dy: f64,
    horizontal: bool,
    inverted: bool,
    pointed: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct RevealDecision {
    state: RevealState,
    translation: f64,
    direction: f64,
    check: f64,
    hit: bool,
    close_first: bool,
    replace: bool,
    close: bool,
    keep: bool,
    hold: bool,
    replay: bool,
    update: bool,
    end: bool,
    cancel: bool,
    claim: bool,
    used: bool,
}

struct RevealWheelHost {
    request: RevealInput,
    active: bool,
    open: bool,
    same: bool,
    row: Option<RevealRow>,
    plan: RevealDecision,
}

fn sideways(p: Point) -> bool {
    p.y == 0. && p.x != 0.
}

impl RevealHost for RevealWheelHost {
    type Held = ();
    fn horizontal_start(&self) -> bool {
        self.request.horizontal
    }
    fn sideways(&self, p: Point) -> bool {
        sideways(p)
    }
    fn inverted(&self) -> bool {
        self.request.inverted
    }
    fn active(&self) -> bool {
        self.active
    }
    fn open(&self) -> bool {
        self.open
    }
    fn revealed(&self) -> Option<InstanceId> {
        self.row.filter(|_| self.same).map(|r| r.instance)
    }
    fn hit(&mut self, _: Point) -> Option<RevealRow> {
        self.row
    }
    fn direction_allowed(&mut self, d: f64) -> bool {
        self.plan.check = d;
        true
    }
    fn held(&mut self, _: Point, _: Point) {
        self.plan.hold = true;
    }
    fn begin(&mut self, _: RevealRow, d: f64) -> bool {
        self.plan.direction = d;
        true
    }
    fn started(&mut self) {}
    fn update(&mut self, t: f64) {
        self.plan.translation = t;
        self.plan.update = true;
    }
    fn end(&mut self, t: f64, cancelled: bool) {
        self.plan.translation = t;
        self.plan.end = true;
        self.plan.cancel = cancelled;
    }
    fn claim(&mut self) {
        self.plan.claim = true;
    }
    fn close(&mut self) {
        self.plan.close = true;
    }
    fn replay(&mut self, _: ()) {
        self.plan.replay = true;
    }
}

pub fn probe_reveal(r: RevealInput) -> RevealDecision {
    let phase = EventPhase(r.phase);
    let mut plan = RevealDecision::default();
    if r.momentum == 0 {
        plan.replace = phase == EventPhase::BEGAN;
        plan.close_first = phase == EventPhase::BEGAN && WheelState::<()>::from(r.state).tracking();
        plan.hit = r.pointed
            && match phase {
                EventPhase::MAY_BEGIN => !r.horizontal,
                EventPhase::BEGAN => !r.horizontal || sideways(Point { x: r.dx, y: r.dy }),
                _ => false,
            };
    }
    plan
}

pub fn reveal_turn(
    r: RevealInput,
    present: bool,
    rtl: bool,
    same: bool,
    active: bool,
    open: bool,
) -> RevealDecision {
    let phase = EventPhase(r.phase);
    let initial = r.momentum == 0 && phase == EventPhase::BEGAN;
    let row = present.then_some(RevealRow {
        instance: InstanceId(1),
        rtl,
    });
    let state = if initial {
        WheelState::Idle
    } else {
        r.state.into()
    };
    let mut wheel = SwipeWheel {
        state,
        candidate: row,
    };
    let mut host = RevealWheelHost {
        request: r,
        active,
        open,
        same,
        row,
        plan: Default::default(),
    };
    let consumed = wheel.route(
        &mut host,
        phase,
        EventPhase(r.momentum),
        r.pointed.then_some(Point { x: 0., y: 0. }),
        Point { x: r.dx, y: r.dy },
    );
    host.plan.used = consumed;
    host.plan.keep = wheel.candidate.is_some();
    host.plan.state = wheel.state.into();
    host.plan
}

#[test]
fn reveal_holds_the_initial_event_and_replays_it_only_on_vertical_motion() {
    let mut input = RevealInput {
        phase: EventPhase::BEGAN.0,
        pointed: true,
        inverted: true,
        ..Default::default()
    };
    let turn = |r| reveal_turn(r, true, true, false, false, false);
    assert!(probe_reveal(input).hit);
    let held = turn(input);
    assert!(held.used && held.hold && held.keep);
    input.state = held.state;
    input.phase = EventPhase::CHANGED.0;
    input.dy = 4.;
    let vertical = turn(input);
    assert!(vertical.replay && !vertical.used && !vertical.keep);
    input.dx = 9.;
    let left = turn(input);
    assert!(left.claim && left.update && left.used && !left.replay && !left.keep);
    assert_eq!(
        (left.check, left.direction, left.translation),
        (-1., 1., 9.)
    );
    input.state = left.state;
    input.phase = EventPhase::CANCELLED.0;
    let end = turn(input);
    assert!(end.end && end.cancel && end.used);
    input.state = end.state;
    input.momentum = EventPhase::ENDED.0;
    let suppressed = turn(input);
    assert!(suppressed.used);
    assert_eq!(suppressed.state.kind, 0);
}

use loom_motion::{SwipeMotion, SwipeParameters, SwipeSpring, SwipeState};

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SwipeConfig {
    width: f64,
    button_width: f64,
    spacing: f64,
    edge: f64,
    side: f64,
    count: usize,
    destructive: bool,
    scale: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct SwipeInfo {
    state: u8,
    armed: bool,
    rest: bool,
    open: bool,
    expanded: bool,
    count: usize,
}

#[repr(C)]
#[derive(Default)]
pub struct SwipeSample {
    value: f64,
    velocity: f64,
    target: f64,
    response: f64,
    damping: f64,
}

pub fn swipe_open(id: u64) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let next = if id == 0 {
                SwipeMotion::default()
            } else {
                find::<Mutex<SwipeMotion>>(id)?.lock().ok()?.clone()
            };
            Some(Mutex::new(next))
        },
    )
}

fn swipe_apply<T>(id: u64, apply: impl FnOnce(&mut SwipeMotion) -> T) -> Option<T> {
    let object = find::<Mutex<SwipeMotion>>(id)?;
    let mut motion = object.lock().ok()?;
    Some(apply(&mut motion))
}

pub fn swipe_configure(id: u64, p: SwipeConfig) -> bool {
    if p.count > 16384 {
        return false;
    }
    swipe_apply(id, |motion| {
        motion.configure(SwipeParameters {
            width: p.width,
            button_width: p.button_width,
            spacing: p.spacing,
            edge_inset: p.edge,
            side_inset: p.side,
            count: p.count,
            is_destructive: p.destructive,
            display_scale: p.scale,
        })
    })
    .is_some()
}

pub fn swipe_command(
    id: u64,
    action: u8,
    a: f64,
    b: f64,
    c: f64,
    flag: bool,
    second: bool,
) -> bool {
    swipe_apply(id, |motion| {
        match action {
            0 => motion.begin(a),
            1 => motion.change(a, b, c, flag),
            2 => return motion.end(a, b, flag, second),
            3 => motion.settle(a, b, flag, second),
            4 => motion.snap_to_targets(),
            5 => motion.advance(a),
            6 => motion.reset(),
            _ => return false,
        }
        true
    })
    .unwrap_or(false)
}

pub fn swipe_info(id: u64) -> SwipeInfo {
    swipe_apply(id, |motion| SwipeInfo {
        state: match motion.state() {
            SwipeState::Closed => 0,
            SwipeState::Dragging => 1,
            SwipeState::Settling { open: false } => 2,
            SwipeState::Settling { open: true } => 3,
            SwipeState::Open => 4,
            SwipeState::Filling => 5,
        },
        armed: motion.is_armed(),
        rest: motion.is_at_rest(),
        open: motion.wants_open(),
        expanded: motion.is_expanded(),
        count: motion.buttons().len(),
    })
    .unwrap_or_default()
}

pub fn swipe_sample(id: u64, index: usize, track: u8) -> SwipeSample {
    swipe_apply(id, |motion| {
        let s: &SwipeSpring = match track {
            0 => motion.body(),
            1 => motion.surface(),
            2 => motion.surface_opacity(),
            3 => motion.expansion(),
            4 => &motion.buttons().get(index)?.scale,
            5 => &motion.buttons().get(index)?.opacity,
            _ => return None,
        };
        Some(SwipeSample {
            value: s.value,
            velocity: s.velocity,
            target: s.target,
            response: s.response,
            damping: s.damping,
        })
    })
    .flatten()
    .unwrap_or_default()
}

#[test]
fn simulated_swipe_frames_do_not_mutate_the_current_drag() {
    let id = swipe_open(0).id;
    let mut config = SwipeConfig {
        width: 320.,
        button_width: 50.,
        edge: 10.,
        spacing: 10.,
        count: 3,
        scale: 2.,
        ..Default::default()
    };
    assert!(swipe_configure(id, config));
    assert!(swipe_command(id, 0, 0., 0., 0., false, false));
    assert!(swipe_command(id, 1, 120., 50., 400., false, false));
    let position = swipe_sample(id, 0, 0).value;
    let simulation = swipe_open(id).id;
    assert_eq!(swipe_info(simulation).count, 3);
    assert_eq!(swipe_sample(simulation, 0, 0).value, position);
    assert!(swipe_command(simulation, 3, 0., 0., 0., false, false));
    assert_eq!(swipe_sample(simulation, 0, 0).value, 0.);
    assert_eq!(swipe_info(id).state, 1);
    assert_eq!(swipe_sample(id, 0, 0).value, position);
    config.count = usize::MAX;
    assert!(!swipe_configure(id, config));
    assert!(crate::free(simulation) && crate::free(id));
}

pub fn swipe_parameters(id: u64) -> SwipeConfig {
    swipe_apply(id, |motion| {
        let p = motion.parameters();
        SwipeConfig {
            width: p.width,
            button_width: p.button_width,
            spacing: p.spacing,
            edge: p.edge_inset,
            side: p.side_inset,
            count: p.count,
            destructive: p.is_destructive,
            scale: p.display_scale,
        }
    })
    .unwrap_or_default()
}

use loom_motion::{ButtonLabel, Size as SwipeSize, SwipeIcon, SwipeLayout, SwipeMetrics};

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SwipeLabel {
    title_w: f64,
    title_h: f64,
    icon_w: f64,
    icon_h: f64,
    offset: f64,
    icon: u8,
    fits: u8,
}

#[derive(Default)]
#[repr(C)]
pub struct SwipePlacement {
    scale: f64,
    shape_w: f64,
    shape_h: f64,
    slot: f64,
    title: f64,
    icon: f64,
    radius: f64,
    expansion: f64,
    spacing: f64,
    edge: f64,
    direction: f64,
    width: f64,
    height: f64,
    pixels: f64,
}

#[derive(Default)]
#[repr(C)]
pub struct SwipeHeader {
    offset: f64,
    strip: ControlRect,
    distance: f64,
    opacity: f64,
}

#[derive(Default)]
#[repr(C)]
pub struct SwipeButtonFrame {
    slot: ControlRect,
    opacity: f64,
    scale: f64,
    background: ControlRect,
    radius: f64,
    icon: ControlRect,
    title: ControlRect,
    title_opacity: f64,
}

pub fn swipe_layout(p: SwipePlacement, labels: &[SwipeLabel]) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            if labels.len() > 16384 || !p.pixels.is_finite() || p.pixels <= 0. {
                return None;
            }
            let metrics = SwipeMetrics {
                scale: p.scale,
                shape: SwipeSize {
                    width: p.shape_w,
                    height: p.shape_h,
                },
                slot_width: p.slot,
                title_width: p.title,
                icon_side: p.icon,
                corner_radius: p.radius,
                expanded_icon_inset: p.expansion,
                spacing: p.spacing,
                edge_inset: p.edge,
            };
            let buttons = labels
                .iter()
                .map(|b| ButtonLabel {
                    title: SwipeSize {
                        width: b.title_w,
                        height: b.title_h,
                    },
                    icon: (b.icon != 0).then_some(SwipeIcon {
                        size: SwipeSize {
                            width: b.icon_w,
                            height: b.icon_h,
                        },
                        offset: b.offset,
                        fits: b.fits != 0,
                    }),
                })
                .collect();
            Some(SwipeLayout {
                metrics,
                buttons,
                direction: p.direction,
                size: SwipeSize {
                    width: p.width,
                    height: p.height,
                },
                scale: p.pixels,
            })
        },
    )
}

pub fn swipe_header(layout: u64, motion: u64) -> Option<SwipeHeader> {
    let layout = find::<SwipeLayout>(layout)?;
    swipe_apply(motion, |m| {
        let h = layout.header(m);
        SwipeHeader {
            offset: h.offset,
            strip: h.strip.into(),
            distance: h.distance,
            opacity: h.surface_opacity,
        }
    })
}

pub fn swipe_button(
    layout: u64,
    motion: u64,
    index: usize,
    distance: f64,
) -> Option<SwipeButtonFrame> {
    let layout = find::<SwipeLayout>(layout)?;
    if index >= layout.buttons.len() {
        return None;
    }
    swipe_apply(motion, |m| {
        let b = layout.button_frame(m, index, distance);
        SwipeButtonFrame {
            slot: b.slot.into(),
            opacity: b.opacity,
            scale: b.scale,
            background: b.background.into(),
            radius: b.radius,
            icon: b.icon.into(),
            title: b.title.into(),
            title_opacity: b.title_opacity,
        }
    })
}

pub fn swipe_icon(layout: u64, motion: u64, index: usize, playing: bool) -> Option<bool> {
    let layout = find::<SwipeLayout>(layout)?;
    swipe_apply(motion, |m| {
        loom_motion::icon_plays_in(m, index, &layout, playing)
    })
}

#[test]
fn right_edge_swipe_places_the_strip_and_buttons_on_the_motion_grid() {
    let motion = swipe_open(0).id;
    let layout = swipe_layout(
        SwipePlacement {
            scale: 1.,
            shape_w: 50.,
            shape_h: 40.,
            slot: 50.,
            title: 50.,
            icon: 32.,
            radius: 12.,
            expansion: 4.,
            spacing: 10.,
            edge: 10.,
            direction: -1.,
            width: 300.,
            height: 68.,
            pixels: 2.,
        },
        &[SwipeLabel {
            title_w: 35.,
            title_h: 12.,
            ..Default::default()
        }; 2],
    )
    .id;
    assert!(swipe_configure(
        motion,
        SwipeConfig {
            width: 300.,
            button_width: 50.,
            spacing: 10.,
            edge: 10.,
            side: 0.,
            count: 2,
            destructive: false,
            scale: 2.
        }
    ));
    assert!(swipe_command(motion, 3, 130., 0., 0., false, false));
    let h = swipe_header(layout, motion).unwrap();
    assert_eq!((h.strip.x, h.strip.width, h.offset), (170., 130., -130.));
    let a = swipe_button(layout, motion, 0, h.distance).unwrap();
    let b = swipe_button(layout, motion, 1, h.distance).unwrap();
    assert!(a.slot.x < b.slot.x);
    assert!(swipe_button(layout, motion, 2, h.distance).is_none());
    assert!(crate::free(layout) && crate::free(motion));
}

pub fn autoscroll(rendered: bool, limit: f64, y: f64, top: f64, height: f64) -> f64 {
    if !rendered || !(limit > 0.) || !y.is_finite() {
        return 0.;
    }
    loom_runtime::controls::reorder::Mode::default().autoscroll(
        Point { x: 0., y },
        loom_runtime::model::Frame {
            x: 0.,
            y: top,
            width: 0.,
            height,
        },
    )
}

pub fn frame_end(
    active: bool,
    queued: bool,
    dirty: bool,
    tracking: bool,
    gliding: bool,
    rendered: bool,
    elapsed: f64,
    gesture: f64,
    idle: f64,
) -> u8 {
    if !active && !queued && !dirty && elapsed > if tracking || gliding { gesture } else { idle } {
        2
    } else {
        u8::from(tracking && rendered)
    }
}

#[test]
fn autoscroll_requires_a_visible_surface_with_room() {
    let step = |visible, limit, y| autoscroll(visible, limit, y, 20., 40.);
    assert_eq!(step(true, 10., 2.), -18.);
    assert_eq!(step(true, 10., 64.), 4.);
    assert_eq!(step(true, 10., 60.), 0.);
    assert_eq!(step(false, 10., 64.), 0.);
    assert_eq!(step(true, 0., 2.), 0.);
}

#[test]
fn held_frame_survives_input_and_stops_at_rest() {
    let step = |queued, tracking, elapsed| {
        frame_end(
            false, queued, false, tracking, false, true, elapsed, 0.5, 0.1,
        )
    };
    assert_eq!(step(false, true, 0.2), 1);
    assert_eq!(step(false, true, 0.6), 2);
    assert_eq!(step(true, false, 0.6), 0);
    assert_eq!(step(false, false, 0.2), 2);
}

pub fn wake_offset(current: f64, limit: f64, distance: f64, shown: f64) -> f64 {
    let next = loom_motion::clamped(current - distance + shown, limit);
    if (current - next).abs() > 0.01 {
        next
    } else {
        f64::NAN
    }
}

#[test]
fn waking_a_host_keeps_the_shown_offset_inside_the_new_bounds() {
    assert_eq!(wake_offset(83., 120., 17., -6.), 60.);
    assert_eq!(wake_offset(83., 40., 17., 0.), 40.);
    assert_eq!(wake_offset(0., 10., 0., 8.), 8.);
    assert!(wake_offset(4., 10., 0.001, 0.).is_nan());
}

#[repr(C)]
#[derive(Default)]
pub struct ViewSwipe {
    distance: f64,
    direction: i32,
    probe: bool,
    keep: bool,
    consumed: bool,
}

pub fn view_swipe(
    phase: u64,
    dx: f64,
    dy: f64,
    distance: f64,
    active: bool,
    enabled: bool,
    rtl: bool,
) -> ViewSwipe {
    let mut step = ViewSwipe {
        distance,
        keep: active,
        ..Default::default()
    };
    match phase {
        1 => {
            step.distance = 0.;
            step.probe = !(dy.abs() > dx.abs());
            step.keep = false;
            step.consumed = dy == 0.;
        }
        4 if active => {
            step.keep = distance != 0. || !(dy.abs() > dx.abs());
            if step.keep {
                step.distance += dx;
                step.consumed = step.distance != 0.;
            }
        }
        8 if active => {
            step.direction =
                loom_runtime::controls::swipe::view_direction(distance, enabled, rtl).unwrap_or(0);
            step.distance = 0.;
            step.keep = false;
            step.consumed = true;
        }
        16 => return ViewSwipe::default(),
        _ => {}
    }
    step
}

#[test]
fn view_swipe_waits_for_changes_and_rechecks_the_target_on_lift() {
    let step = |phase, x, y, distance| view_swipe(phase, x, y, distance, true, true, false);
    assert!(!step(1, 0., 1., 0.).probe);
    assert!(step(1, 0., 0., 0.).probe);
    assert!(!step(4, 1., 2., 0.).keep);
    assert_eq!(step(4, 1., 2., 50.).distance, 51.);
    assert_eq!(step(8, 0., 0., 50.).direction, 0);
    assert_eq!(step(8, 0., 0., 51.).direction, -1);
    assert_eq!(view_swipe(8, 0., 0., 51., true, true, true).direction, 1);
    assert_eq!(view_swipe(8, 0., 0., 51., true, false, true).direction, 0);
    assert!(!step(16, 0., 0., 51.).consumed);
}
