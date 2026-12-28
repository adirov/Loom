use super::{Point, segments_wheel::WheelEvent, swift_max, swift_min, swipe_wheel::EventPhase};
use crate::identity::InstanceId;
use loom_motion::{Edges, GlidePlan, RubberBand};

pub fn edges(
    furthest: f64,
    length: f64,
    elastic_start: bool,
    elastic_end: bool,
    mirrored: bool,
    bounces: bool,
) -> Edges {
    Edges {
        furthest,
        length,
        bounces_at_start: bounces && if mirrored { elastic_end } else { elastic_start },
        bounces_at_end: bounces && if mirrored { elastic_start } else { elastic_end },
    }
}
pub fn stretches(track: Edges, offset: f64) -> bool {
    offset < 0. || offset > track.furthest
}
pub fn held(track: Edges, offset: f64) -> f64 {
    let low = if track.bounces_at_start {
        f64::NEG_INFINITY
    } else {
        0.
    };
    let high = if track.bounces_at_end {
        f64::INFINITY
    } else {
        track.furthest
    };
    swift_min(swift_max(offset, low), high)
}
pub fn reaches(track: Edges, offset: f64) -> bool {
    stretches(track, offset) && held(track, offset) == offset
}

#[derive(Clone, Default)]
pub struct Stretch {
    band: Option<RubberBand>,
    timestamp: Option<f64>,
    pub settling: Option<GlidePlan>,
}

#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub phase: EventPhase,
    pub delta: f64,
    pub timestamp: f64,
    pub now: f64,
}

impl Stretch {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn offset(&mut self, event: Tick, offset: f64, track: Edges, scale: f64) -> f64 {
        let elapsed = swift_min(
            swift_max(
                event.timestamp - self.timestamp.unwrap_or(event.timestamp),
                1. / 240.,
            ),
            1. / 30.,
        );
        self.timestamp = Some(event.timestamp);
        let phase = event.phase.0;
        if phase & (EventPhase::BEGAN.0 | EventPhase::MAY_BEGIN.0) != 0 {
            self.settling = None;
            self.band = None;
        }
        if self.settling.is_some() {
            return offset;
        }
        if phase == 0 {
            let next = offset - event.delta;
            if event.delta == 0. || !reaches(track, next) {
                return held(track, next);
            }
            self.settle(offset, -event.delta / elapsed, track, scale, event.now);
            return offset;
        }
        let moved = if event.delta == 0. {
            offset
        } else {
            self.pull(offset, event.delta, track, scale)
        };
        if phase & (EventPhase::ENDED.0 | EventPhase::CANCELLED.0) != 0 {
            self.release(moved, track, scale, event.now);
        }
        moved
    }
    pub fn pull(&mut self, offset: f64, delta: f64, track: Edges, scale: f64) -> f64 {
        self.settling = None;
        let geometry = track.geometry();
        let model = self.band.get_or_insert_with(|| {
            let mut band = RubberBand::new(geometry, offset);
            band.points_per_pixel = 1. / swift_max(1., scale);
            band
        });
        model.geometry = geometry;
        if (model.position() - offset).abs() > 1e-6 {
            model.set_position(offset);
        }
        model.add_delta(delta, 0.);
        held(track, model.position())
    }
    pub fn release(&mut self, offset: f64, track: Edges, scale: f64, now: f64) {
        self.band = None;
        if self.settling.is_none() && stretches(track, offset) {
            self.settle(offset, 0., track, scale, now);
        }
    }
    pub fn settle(&mut self, offset: f64, velocity: f64, track: Edges, scale: f64, now: f64) {
        self.band = None;
        self.settling = Some(GlidePlan::new(now, offset, velocity, track, scale, None));
    }
    pub fn follow(&mut self, track: Edges, stretched: f64) {
        if let Some(plan) = &self.settling
            && track.furthest != plan.edges().furthest
        {
            self.settling = (stretched != 0.).then(|| {
                plan.translated(
                    if stretched > 0. {
                        track.furthest - plan.edges().furthest
                    } else {
                        0.
                    },
                    track.furthest,
                )
            });
        }
    }
    pub fn settled_offset(&mut self, now: f64) -> Option<f64> {
        let plan = self.settling.as_ref()?;
        let value = plan.offset(now);
        if now >= plan.finish() {
            self.settling = None;
        }
        Some(value)
    }
}

pub fn bounce_speed(delta: f64, now: f64, last: f64) -> f64 {
    let dt = if last.is_nan() {
        1. / 60.
    } else {
        (now - last).clamp(1. / 240., 0.1)
    };
    -delta / dt
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Strip {
    pub offset: f64,
    pub furthest: f64,
    pub horizontal_only: bool,
    pub passes_wheel: bool,
    pub rtl: bool,
    pub pager: bool,
    pub rendered: bool,
}

impl Strip {
    pub fn leading(&self, offset: f64) -> f64 {
        if self.rtl && !self.pager {
            self.furthest - offset
        } else {
            offset
        }
    }
    pub fn plain_distance(&self, y: f64) -> f64 {
        if self.rtl && !self.pager { y } else { -y }
    }
    pub fn passing_distance(&self, y: f64) -> Option<f64> {
        if !self.passes_wheel || y == 0. {
            return None;
        }
        let distance = self.plain_distance(y);
        (swift_min(self.furthest, swift_max(0., self.offset + distance)) != self.offset)
            .then_some(distance)
    }
}

#[derive(Default)]
pub struct StripWheel {
    target: Option<InstanceId>,
    latched: bool,
    undecided: bool,
    buffered: Vec<u64>,
}

fn horizontal(delta: Point) -> bool {
    delta.x.abs() > delta.y.abs()
}

impl StripWheel {
    pub fn needs_target(&self, phase: EventPhase, momentum: EventPhase) -> bool {
        !self.latched || (phase.0 == 0 && momentum.0 == 0) || Self::starts(phase)
    }
    pub fn starts(phase: EventPhase) -> bool {
        phase.0 & (EventPhase::BEGAN.0 | EventPhase::MAY_BEGIN.0) != 0
    }
    pub fn has_target(&self) -> bool {
        self.target.is_some()
    }
    pub fn buffered(&self) -> &[u64] {
        &self.buffered
    }
    pub fn reset(&mut self) {
        self.latched = false;
        self.undecided = false;
        self.target = None;
        self.buffered.clear();
    }

    fn decide(&mut self, e: WheelEvent, released: &mut Vec<u64>) -> Option<InstanceId> {
        let id = self.target?;
        if !self.undecided {
            return Some(id);
        }
        if e.delta.x == 0. && e.delta.y == 0. {
            self.buffered.push(e.token);
            return Some(id);
        }
        self.undecided = false;
        if !horizontal(e.delta) {
            self.target = None;
            std::mem::swap(&mut self.buffered, released);
            self.buffered.clear();
            return None;
        }
        self.buffered.clear();
        Some(id)
    }
    pub fn route(
        &mut self,
        e: WheelEvent,
        precise: bool,
        released: &mut Vec<u64>,
        find: impl FnOnce() -> Option<InstanceId>,
        read: impl Fn(InstanceId) -> Option<Strip>,
    ) -> Option<InstanceId> {
        let phase = e.phase.0;
        if Self::starts(e.phase) {
            let continues =
                self.undecided && phase & EventPhase::BEGAN.0 != 0 && !self.buffered.is_empty();
            self.latched = true;
            self.target = find();
            self.undecided = self
                .target
                .and_then(&read)
                .is_some_and(|s| s.horizontal_only);
            if !continues || !self.undecided {
                self.buffered.clear();
            }
            released.clear();
            return self.decide(e, released);
        }
        if phase == 0 && e.momentum.0 == 0 {
            self.reset();
        }
        if !self.latched {
            let id = find()?;
            let strip = read(id)?;
            return (!strip.horizontal_only
                || horizontal(e.delta)
                || (!precise && phase == 0 && strip.passing_distance(e.delta.y).is_some()))
            .then_some(id);
        }
        if self.target.is_some_and(|id| read(id).is_none()) {
            self.target = None;
        }
        let target = self.decide(e, released);
        if e.momentum.0 & EventPhase::ENDED.0 != 0 || phase & EventPhase::CANCELLED.0 != 0 {
            self.reset();
        }
        target.filter(|&id| read(id).is_some_and(|s| s.rendered && s.furthest > 0.))
    }
}

pub fn wheel_distance(delta: Point, precise: bool, strip: Option<Strip>) -> f64 {
    let mut d = delta.y;
    if let Some(s) = strip {
        if !precise
            && d.abs() >= delta.x.abs()
            && let Some(distance) = s.passing_distance(d)
        {
            return distance * 12.;
        }
        if s.horizontal_only || s.pager || d == 0. {
            d = delta.x;
        } else if !precise {
            return s.plain_distance(d) * 12.;
        }
    }
    -(if precise {
        d
    } else {
        d * if strip.is_some() { 12. } else { 24. }
    })
}

pub fn overscroll(offset: f64, furthest: f64) -> f64 {
    offset - swift_min(swift_max(0., offset), furthest)
}

#[cfg(test)]
#[path = "stretch_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    Wheel {
        delta: Point,
        precise: bool,
        phase: EventPhase,
        timestamp: f64,
    },
    Pull(f64),
    Release,
    Glide(f64),
    Frame,
    Cancel,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Policy {
    pub horizontal_only: bool,
    pub passes_wheel: bool,
    pub pager: bool,
    pub elastic_start: bool,
    pub elastic_end: bool,
}

impl Policy {
    pub fn strip(self, s: super::scroll::ScrollPosition, rtl: bool) -> Strip {
        Strip {
            offset: s.value,
            furthest: s.furthest,
            horizontal_only: self.horizontal_only,
            passes_wheel: self.passes_wheel,
            pager: self.pager,
            rtl,
            rendered: true,
        }
    }
}

struct Active {
    id: InstanceId,
    instance: u32,
    state: Stretch,
}

#[derive(Default)]
pub(super) struct Dynamics {
    active: Vec<Active>,
}

impl Dynamics {
    pub fn forget(&mut self, instance: u32) {
        self.active.retain(|run| run.instance != instance);
    }

    pub fn rebind(&mut self, instances: &[crate::session::Instance]) {
        self.active.retain_mut(|run| {
            if instances
                .get(run.instance as usize)
                .is_some_and(|i| i.identity == run.id)
            {
                return true;
            }
            if let Some(index) = instances.iter().position(|i| i.identity == run.id) {
                run.instance = index as u32;
                return true;
            }
            false
        });
    }

    pub fn settling(&self) -> impl Iterator<Item = u32> + '_ {
        self.active
            .iter()
            .filter_map(|a| a.state.settling.is_some().then_some(a.instance))
    }

    pub fn advance(
        &mut self,
        instance: u32,
        target: &mut super::batch::Target,
        motion: Motion,
        now: f64,
        scale: f64,
        bounces: bool,
    ) -> bool {
        let Some(s) = target.scroll.as_mut() else {
            return false;
        };
        let p = target.scroll_policy;
        let track = edges(
            s.furthest,
            s.viewport,
            p.elastic_start,
            p.elastic_end,
            s.horizontal && target.rtl,
            bounces,
        );
        let index = self.active.iter().position(|run| run.instance == instance);
        if matches!(motion, Motion::Cancel) {
            self.forget(instance);
            return false;
        }
        let index = if let Some(index) = index {
            index
        } else {
            if matches!(motion, Motion::Frame | Motion::Release) {
                return false;
            }
            self.active.push(Active {
                id: target.identity,
                instance,
                state: Stretch::default(),
            });
            self.active.len() - 1
        };
        let run = &mut self.active[index].state;
        let from = s.value;
        if let Some(plan) = &run.settling {
            run.follow(track, overscroll(from, plan.edges().furthest));
        }
        let offset = match motion {
            Motion::Wheel {
                delta,
                precise,
                phase,
                timestamp,
            } => {
                let strip = s.horizontal.then(|| p.strip(*s, target.rtl));
                let distance = wheel_distance(delta, precise, strip);
                run.offset(
                    Tick {
                        delta: -distance,
                        phase,
                        timestamp,
                        now,
                    },
                    from,
                    track,
                    scale,
                )
            }
            Motion::Pull(delta) => run.pull(from, delta, track, scale),
            Motion::Release => {
                run.release(from, track, scale, now);
                from
            }
            Motion::Glide(velocity) => {
                run.settle(from, velocity, track, scale, now);
                from
            }
            Motion::Frame => run.settled_offset(now).unwrap_or(from),
            Motion::Cancel => unreachable!(),
        };
        if run.band.is_none() && run.settling.is_none() {
            self.active.swap_remove(index);
        }
        if offset == from || !offset.is_finite() {
            return false;
        }
        s.value = offset;
        if !s.horizontal {
            s.sticks_to_bottom = offset >= s.furthest - 0.5;
        }
        true
    }
}
