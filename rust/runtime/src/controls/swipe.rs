use super::{Point, gesture::SwipeSamples, swift_max, swift_min};
use crate::{model::Frame, session::Input};
use loom_motion::{SwipeMotion, SwipeParameters, SwipeState};

pub const FRAME_RATE: f64 = 120.;
pub const FILL_HOLD: f64 = 0.3;
pub const UPDATE_TIMEOUT: f64 = 0.5;

impl Motion for SwipeMotion {
    type Parameters = SwipeParameters;
    fn configure(&mut self, p: SwipeParameters) -> f64 {
        self.configure(p);
        p.open_distance()
    }
    fn open_or_opening(&self) -> bool {
        matches!(
            self.state(),
            SwipeState::Open | SwipeState::Settling { open: true }
        )
    }
    fn filling(&self) -> bool {
        self.state() == SwipeState::Filling
    }
    fn armed(&self) -> bool {
        self.is_armed()
    }
    fn at_rest(&self) -> bool {
        self.is_at_rest()
    }
    fn body(&self) -> (f64, f64) {
        (
            SwipeMotion::body(self).value,
            SwipeMotion::body(self).velocity,
        )
    }
    fn advance(&mut self, dt: f64) {
        self.advance(dt)
    }
    fn begin(&mut self) {
        SwipeMotion::begin(self, 0.)
    }
    fn change(&mut self, t: f64, v: f64, e: f64, r: bool) {
        self.change(t, v, e, r)
    }
    fn end(&mut self, t: f64, v: f64, c: bool, a: bool) -> bool {
        self.end(t, v, c, a)
    }
    fn settle(&mut self, t: f64, v: f64, a: bool, f: bool) {
        self.settle(t, v, a, f)
    }
}
pub trait Motion {
    type Parameters;
    fn configure(&mut self, parameters: Self::Parameters) -> f64;
    fn open_or_opening(&self) -> bool;
    fn filling(&self) -> bool;
    fn armed(&self) -> bool;
    fn at_rest(&self) -> bool;
    fn body(&self) -> (f64, f64);
    fn advance(&mut self, dt: f64);
    fn begin(&mut self);
    fn change(&mut self, translation: f64, velocity: f64, commit_edge: f64, reduce_motion: bool);
    fn end(&mut self, translation: f64, velocity: f64, cancelled: bool, animated: bool) -> bool;
    fn settle(&mut self, target: f64, velocity: f64, animated: bool, filling: bool);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resume {
    Refused,
    Ended,
    Continues,
}

pub struct Run<M = SwipeMotion> {
    pub direction: f64,
    pub time: f64,
    pub motion: M,
    pub rest: Option<(M, f64)>,
    pub awaits_update: bool,
    pub samples: SwipeSamples,
}

impl<M: Motion> Run<M> {
    pub fn new(direction: f64, time: f64, motion: M) -> Self {
        Self {
            motion,
            time,
            direction: if direction > 0. { 1. } else { -1. },
            rest: None,
            awaits_update: false,
            samples: SwipeSamples::default(),
        }
    }

    pub fn idle_delay(&self) -> f64 {
        swift_min(
            1. / 30.,
            swift_max(
                1.5 / FRAME_RATE,
                1.5 * self.samples.last_interval().unwrap_or(1. / 60.),
            ),
        )
    }

    pub fn configure(&mut self, params: M::Parameters, animated: bool) {
        let distance = self.motion.configure(params);
        if self.motion.open_or_opening() {
            self.motion
                .settle(distance, self.motion.body().1, animated, false);
        }
    }

    pub fn catch_up(&mut self, now: f64) {
        let mut reached = self.time;
        if let Some((motion, time)) = self.rest.take()
            && now >= time
        {
            self.motion = motion;
            reached = time;
        }
        while now - reached > 0.000001 && !self.motion.at_rest() {
            let step = swift_min(1. / FRAME_RATE, now - reached);
            if reached + step <= reached {
                break;
            }
            self.motion.advance(step);
            reached += step;
        }
        self.time = now;
    }

    pub fn resume(&mut self, direction: f64, now: f64) -> Resume {
        if self.motion.filling() || self.awaits_update {
            return Resume::Refused;
        }
        self.catch_up(now);
        self.resumes(direction)
    }

    pub fn resumes(&self, direction: f64) -> Resume {
        if self.motion.filling() || self.awaits_update {
            return Resume::Refused;
        }
        let (value, speed) = self.motion.body();
        if value.abs() >= 0.1 || speed.abs() >= 5. || (direction > 0.) == (self.direction > 0.) {
            Resume::Continues
        } else {
            Resume::Ended
        }
    }

    pub fn begin(&mut self) {
        self.motion.begin();
        self.samples.clear();
    }

    pub fn drag(
        &mut self,
        translation: f64,
        velocity: Option<f64>,
        sampled: f64,
        now: f64,
        reduce_motion: bool,
    ) -> bool {
        self.catch_up(now);
        self.samples.add(translation, sampled);
        let speed = velocity.unwrap_or_else(|| self.samples.velocity(sampled));
        let armed = self.motion.armed();
        self.motion.change(
            translation * self.direction,
            speed * self.direction,
            f64::MAX,
            reduce_motion,
        );
        armed != self.motion.armed()
    }

    pub fn lift(
        &mut self,
        translation: f64,
        velocity: Option<f64>,
        sampled: f64,
        now: f64,
        cancelled: bool,
        animated: bool,
    ) -> bool {
        self.catch_up(now);
        let speed = velocity.unwrap_or_else(|| self.samples.velocity(sampled));
        self.samples.clear();
        self.motion.end(
            translation * self.direction,
            speed * self.direction,
            cancelled,
            animated,
        )
    }

    pub fn close(&mut self, now: f64, animated: bool) {
        self.catch_up(now);
        self.awaits_update = false;
        let speed = if self.motion.filling() {
            0.
        } else {
            self.motion.body().1
        };
        self.motion.settle(0., speed, animated, false);
    }

    pub fn fill(&mut self, width: f64, now: f64, animated: bool) {
        self.catch_up(now);
        self.motion
            .settle(width + 74., self.motion.body().1, animated, true);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Report {
    pub phase: &'static str,
    pub progress: f64,
    pub translation: f64,
    pub velocity: f64,
}

impl Report {
    pub fn new(
        phase: &'static str,
        translation: f64,
        velocity: f64,
        width: f64,
        rtl: bool,
    ) -> Self {
        let sign = if rtl { -1. } else { 1. };
        let progress = if width > 0. {
            swift_min(1., swift_max(-1., translation * sign / width))
        } else {
            0.
        };
        Self {
            phase,
            progress,
            translation: translation * sign,
            velocity: velocity * sign,
        }
    }

    pub fn fields(self) -> [(&'static str, Input<'static>); 4] {
        [
            ("phase", Input::Text(self.phase)),
            ("progress", Input::Double(self.progress)),
            ("translation", Input::Double(self.translation)),
            ("velocity", Input::Double(self.velocity)),
        ]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeldKind {
    Row,
    Drag,
    View,
}

#[derive(Clone, Debug)]
pub struct Held {
    pub kind: HeldKind,
    pub instance: u32,
    pub moved: f64,
    pub samples: Vec<(f64, f64)>,
}

#[derive(Default)]
pub struct Stream {
    pub samples: SwipeSamples,
    pub width: f64,
}

impl Stream {
    pub fn begin(&mut self, time: f64, rtl: bool) -> Report {
        self.samples.add(0., time);
        Report::new("began", 0., 0., self.width, rtl)
    }
    pub fn change(
        &mut self,
        distance: f64,
        relative: bool,
        speed: Option<f64>,
        time: f64,
        rtl: bool,
    ) -> Report {
        let x = if relative {
            self.samples.translation() + distance
        } else {
            distance
        };
        self.samples.add(x, time);
        Report::new(
            "changed",
            x,
            speed.unwrap_or_else(|| self.samples.velocity(time)),
            self.width,
            rtl,
        )
    }
    pub fn finish(
        &self,
        translation: Option<f64>,
        speed: Option<f64>,
        cancelled: bool,
        time: f64,
        rtl: bool,
    ) -> Report {
        Report::new(
            if cancelled { "cancelled" } else { "ended" },
            translation.unwrap_or_else(|| self.samples.translation()),
            speed.unwrap_or_else(|| self.samples.velocity(time)),
            self.width,
            rtl,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    Drag,
    Up,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Highlight(usize, bool),
    Deliver(usize),
    Close,
}

#[derive(Clone, Copy, Default)]
pub struct Buttons {
    pub pressed: Option<usize>,
    pub count: usize,
    pub options: usize,
    pub active: bool,
    pub tracking: bool,
}

impl Buttons {
    pub fn handle(
        &mut self,
        press: Press,
        hit: Option<usize>,
        inside: bool,
        mut emit: impl FnMut(Effect),
    ) -> bool {
        match press {
            Press::Down => {
                if !self.active || self.tracking {
                    return false;
                }
                if let Some(i) = hit {
                    self.pressed = Some(i);
                    emit(Effect::Highlight(i, true));
                } else {
                    emit(Effect::Close);
                    return inside;
                }
            }
            Press::Drag => {
                let Some(i) = self.pressed.filter(|i| *i < self.count) else {
                    return false;
                };
                emit(Effect::Highlight(i, hit == Some(i)));
            }
            Press::Up => {
                let Some(i) = self.pressed.take() else {
                    return false;
                };
                for b in 0..self.count {
                    emit(Effect::Highlight(b, false));
                }
                if hit == Some(i) && i < self.options {
                    emit(Effect::Deliver(i));
                }
            }
        }
        true
    }
}

pub fn drawing_order(direction: f64, count: usize) -> impl DoubleEndedIterator<Item = usize> {
    (0..count).map(move |i| if direction > 0. { count - i - 1 } else { i })
}

pub fn button(
    direction: f64,
    count: usize,
    point: Point,
    mut shown: impl FnMut(usize) -> (Frame, f64, f64),
) -> Option<usize> {
    drawing_order(direction, count).rfind(|&i| {
        let (f, opacity, scale) = shown(i);
        opacity > 0.1
            && scale > 0.3
            && point.x >= f.x
            && point.x < f.x + f.width
            && point.y >= f.y
            && point.y < f.y + f.height
    })
}

pub fn edge_claims(edge: Option<f64>, place: impl FnOnce() -> (f64, f64)) -> bool {
    let Some(edge) = edge.filter(|&e| e > 0.) else {
        return true;
    };
    let (x, width) = place();
    x <= edge || x >= width - edge
}

#[cfg(test)]
#[path = "swipe_tests.rs"]
mod tests;

pub fn view_direction(distance: f64, enabled: bool, rtl: bool) -> Option<i32> {
    (enabled && distance.abs() > 50.).then_some(if (distance > 0.) != rtl { -1 } else { 1 })
}
