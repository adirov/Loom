use crate::curve::{Preset, SpringCurve, TimingCurve};
use crate::geometry::{Point, Size};
use crate::number::{max, unit};
use std::sync::LazyLock;

pub const PRESS_DURATION: f64 = 0.3;
pub const RIPPLE_GROWTH: f64 = 0.65;
pub const RIPPLE_FADE: f64 = 0.2;

static PRESS_SPRING: LazyLock<SpringCurve> = LazyLock::new(|| {
    let [mass, stiffness, damping] = PressScale::SPRING;
    SpringCurve::settling_in(mass, stiffness, damping, PRESS_DURATION)
});
const RIPPLE_CURVE: TimingCurve = TimingCurve::new([0.22, 1.0, 0.36, 1.0]);

pub fn press_remaining(elapsed: f64) -> f64 {
    if elapsed < PRESS_DURATION { PRESS_SPRING.remaining(max(0.0, elapsed)) } else { 0.0 }
}

pub fn fade_duration(pressed: bool) -> f64 {
    if pressed { 0.05 } else { 0.2 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressTransform {
    pub scale: f64,
    pub tx: f64,
    pub ty: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressScale {
    pub from: f64,
    pub to: f64,
}

impl PressScale {
    pub const SPRING: [f64; 3] = [5.0, 900.0, 88.0];

    pub fn new(scale: f64, pressed: bool, is_down: bool, current: Option<f64>, still: bool) -> Option<Self> {
        if pressed == is_down {
            return None;
        }
        let to = if pressed { scale } else { 1.0 };
        let from = match (still, pressed) {
            (true, _) => to,
            (false, true) => current.unwrap_or(1.0),
            (false, false) => scale,
        };
        Some(Self { from, to })
    }

    pub fn is_moving(&self, elapsed: f64) -> bool {
        self.from != self.to && elapsed < PRESS_DURATION
    }

    pub fn value(&self, elapsed: f64) -> f64 {
        if self.is_moving(elapsed) { self.to + (self.from - self.to) * press_remaining(elapsed) } else { self.to }
    }

    pub fn transforms(&self, size: Size, anchor: Point, backing_scale: f64) -> [PressTransform; 2] {
        let pivot = |length: f64| (length / 2.0 * backing_scale).floor() / backing_scale;
        let x = pivot(size.width) - size.width * anchor.x;
        let y = pivot(size.height) - size.height * anchor.y;
        [self.from, self.to].map(|scale| PressTransform { scale, tx: x * (1.0 - scale), ty: y * (1.0 - scale) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressFade {
    pub from: f64,
    pub to: f64,
    pub start: f64,
}

impl PressFade {
    pub fn duration(&self) -> f64 {
        fade_duration(self.to < 1.0)
    }

    pub fn is_running(&self, time: f64, instant: bool) -> bool {
        !instant && time - self.start < self.duration()
    }

    pub fn opacity(&self, time: f64, instant: bool) -> f64 {
        if !self.is_running(time, instant) {
            return self.to;
        }
        let curve = TimingCurve::new(Preset::Default.control_points());
        self.from + (self.to - self.from) * curve.value((time - self.start) / self.duration())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RippleWave {
    pub reach: f64,
    pub start: f64,
    pub end: Option<f64>,
}

impl RippleWave {
    pub fn radius(&self, time: f64) -> f64 {
        self.reach * RIPPLE_CURVE.value((time - self.start) / RIPPLE_GROWTH)
    }

    pub fn opacity(&self, time: f64) -> f64 {
        self.end.map_or(1.0, |end| 1.0 - unit((time - end) / RIPPLE_FADE))
    }

    pub fn is_moving(&self, time: f64) -> bool {
        self.end.is_some() || time - self.start < RIPPLE_GROWTH
    }
}
