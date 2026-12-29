use crate::number::{max, min, unit};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Default,
}

impl Preset {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "linear" => Self::Linear,
            "easeIn" => Self::EaseIn,
            "easeOut" => Self::EaseOut,
            "easeInOut" => Self::EaseInOut,
            "default" => Self::Default,
            _ => return None,
        })
    }

    pub fn control_points(self) -> [f64; 4] {
        match self {
            Self::Linear => [0.0, 0.0, 1.0, 1.0],
            Self::EaseIn => [0.42, 0.0, 1.0, 1.0],
            Self::EaseOut => [0.0, 0.0, 0.58, 1.0],
            Self::EaseInOut => [0.42, 0.0, 0.58, 1.0],
            Self::Default => [0.25, 0.1, 0.25, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Timing {
    Preset(Preset),
    Bezier([f64; 4]),
}

impl Timing {
    pub const LINEAR: Self = Self::Preset(Preset::Linear);

    pub fn named(name: &str) -> Self {
        Self::Preset(Preset::named(name).unwrap_or(Preset::Linear))
    }

    pub fn control_points(self) -> [f64; 4] {
        match self {
            Self::Preset(preset) => preset.control_points(),
            Self::Bezier(points) => points,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimingCurve([f64; 4]);

impl TimingCurve {
    pub const fn new(points: [f64; 4]) -> Self {
        Self(points)
    }

    pub fn value(&self, progress: f64) -> f64 {
        let x = unit(progress);
        let [x1, y1, x2, y2] = self.0;
        if x == 0.0 || x == 1.0 || (x1 == y1 && x2 == y2) {
            return x;
        }
        bezier(self.0, x)
    }
}

pub fn bezier([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let weights = |t: f64| {
        let u = 1.0 - t;
        (3.0 * u * u * t, 3.0 * u * t * t, t * t * t)
    };
    let (mut low, mut high, mut t) = (0.0, 1.0, x);
    for _ in 0..24 {
        let (first, second, last) = weights(t);
        let error = first * x1 + second * x2 + last - x;
        if error == 0.0 {
            break;
        }
        if error < 0.0 {
            low = t;
        } else {
            high = t;
        }
        let u = 1.0 - t;
        let slope = 3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        let next = t - error / slope;
        if next > low && next < high {
            let step = (next - t).abs();
            t = next;
            if step < 1e-8 {
                break;
            }
        } else {
            t = (low + high) / 2.0;
        }
    }
    let (first, second, last) = weights(t);
    first * y1 + second * y2 + last
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveKind {
    Preset(Preset),
    Bezier([f64; 4]),
    Spring { mass: f64, stiffness: f64, damping: f64, spring_duration: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub kind: CurveKind,
    pub duration: f64,
    pub delay: f64,
}

impl Curve {
    pub const fn new(kind: CurveKind, duration: f64, delay: f64) -> Self {
        Self { kind, duration, delay }
    }

    pub fn named(name: &str, duration: f64, delay: f64) -> Self {
        Self::new(CurveKind::Preset(Preset::named(name).unwrap_or(Preset::Default)), duration, delay)
    }

    pub fn spring(response: f64, bounce: f64, delay: f64) -> Self {
        let turn = TAU / min(3600.0, max(0.05, response));
        let stiffness = turn * turn;
        let ratio = 1.0 - min(0.95, max(-1.0, bounce));
        let damping = 2.0 * ratio * stiffness.sqrt();
        let kind = CurveKind::Spring { mass: 1.0, stiffness, damping, spring_duration: 0.0 };
        Self::new(kind, settling(1.0, stiffness, damping), max(0.0, delay))
    }

    pub fn stiff(mass: f64, stiffness: f64, damping: f64, delay: f64) -> Self {
        let kind = CurveKind::Spring { mass, stiffness, damping, spring_duration: 0.0 };
        Self::new(kind, settling(mass, stiffness, damping), delay)
    }

    pub fn playing_duration(&self) -> f64 {
        let CurveKind::Spring { mass, stiffness, damping, spring_duration: 0.0 } = self.kind else {
            return self.duration;
        };
        if !(self.duration > 0.0) {
            return self.duration;
        }
        let natural = (stiffness / mass).sqrt();
        let ratio = damping / (2.0 * (stiffness * mass).sqrt());
        if !(ratio > 0.0) {
            f64::from(f32::MAX)
        } else if ratio < 1.0 {
            ((1.0 + ratio / (1.0 - ratio * ratio).sqrt()) / 0.001).ln() / (ratio * natural)
        } else {
            (9.233413476451 / (natural * 0.1)).ceil() * 0.1
        }
    }

    pub fn progress(&self, elapsed: f64) -> f64 {
        let time = elapsed - self.delay;
        if time.is_nan() || time <= 0.0 {
            return 0.0;
        }
        if self.duration.is_nan() || self.duration <= 0.0 || time >= self.duration {
            return 1.0;
        }
        let x = time / self.duration;
        match self.kind {
            CurveKind::Preset(Preset::Linear) => x,
            CurveKind::Preset(preset) => bezier(preset.control_points(), x),
            CurveKind::Bezier(points) => bezier(points, x),
            CurveKind::Spring { mass, stiffness, damping, spring_duration } => {
                let time = if spring_duration > 0.0 { x * spring_duration } else { time };
                let mass = max(0.001, mass);
                let omega = (max(0.0, stiffness) / mass).sqrt();
                let ratio = damping / (2.0 * max(0.0001, stiffness * mass).sqrt());
                1.0 - spring_remaining(omega, ratio, time)
            }
        }
    }
}

fn settling(mass: f64, stiffness: f64, damping: f64) -> f64 {
    let omega = (stiffness / mass).sqrt();
    let ratio = damping / (2.0 * (stiffness * mass).sqrt());
    let decay = if ratio < 1.0 { ratio * omega } else { omega / (ratio + max(0.0, ratio * ratio - 1.0).sqrt()) };
    if decay > 0.0 { min(4.0, max(0.1, 1000_f64.ln() / decay)) } else { 2.0 }
}

pub(crate) fn settle(limit: f64, step: f64, mut settled: impl FnMut(f64) -> bool) -> f64 {
    let mut time = limit;
    while time > 0.0 && settled(time) {
        time -= step;
    }
    min(limit, max(0.0, time + step))
}

pub(crate) fn spring_remaining(omega: f64, damping: f64, time: f64) -> f64 {
    spring_response(omega, damping, time).0
}

pub(crate) fn spring_response(omega: f64, damping: f64, time: f64) -> (f64, f64) {
    if damping.is_nan() || damping >= 1.0 {
        let decay = (-omega * time).exp();
        return (decay * (1.0 + omega * time), time * decay);
    }
    let turn = omega * (1.0 - damping * damping).sqrt();
    let (sine, cosine) = (turn * time).sin_cos();
    let decay = (-damping * omega * time).exp();
    (decay * (cosine + damping * omega / turn * sine), decay * sine / turn)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringCurve {
    omega: f64,
    damping: f64,
    fall: f64,
    turn: f64,
    lean: f64,
}

impl SpringCurve {
    pub fn new(omega: f64, damping: f64) -> Self {
        let omega = if omega.is_finite() { max(0.0, omega) } else { 0.0 };
        let damping = if damping.is_finite() { max(0.0, damping) } else { 1.0 };
        let turn = omega * (1.0 - damping * damping).sqrt();
        Self { omega, damping, fall: -damping * omega, turn, lean: damping * omega / turn }
    }

    pub fn duration(mass: f64, stiffness: f64, damping: f64) -> f64 {
        let ratio = damping / (2.0 * (mass * stiffness).sqrt());
        (1000.0 * (1.0 + ratio / (1.0 - ratio * ratio).sqrt())).ln() * 2.0 * mass / damping
    }

    pub fn settling_in(mass: f64, stiffness: f64, damping: f64, duration: f64) -> Self {
        let ratio = damping / (2.0 * (mass * stiffness).sqrt());
        let settling = Self::duration(mass, stiffness, damping);
        Self::new((stiffness / mass).sqrt() * settling / duration, ratio)
    }

    pub fn omega(&self) -> f64 {
        self.omega
    }

    pub fn damping(&self) -> f64 {
        self.damping
    }

    pub fn remaining(&self, time: f64) -> f64 {
        if !time.is_finite() {
            return 0.0;
        }
        if self.omega <= 0.0 {
            return 1.0;
        }
        if self.damping >= 1.0 {
            return (-self.omega * time).exp() * (1.0 + self.omega * time);
        }
        let (sine, cosine) = (self.turn * time).sin_cos();
        (self.fall * time).exp() * (cosine + self.lean * sine)
    }

    pub fn impulse_peak(&self) -> (f64, f64) {
        if !(self.damping < 1.0 && self.turn > 0.0) {
            return (0.0, 0.0);
        }
        let peak = (self.turn / (self.damping * self.omega)).atan() / self.turn;
        (peak, (self.turn * peak).sin())
    }

    pub fn impulse_at(&self, time: f64, (peak, scale): (f64, f64)) -> f64 {
        if !time.is_finite() || scale == 0.0 { return 0.0; }
        (self.fall * (time - peak)).exp() * (self.turn * time).sin() / scale
    }

    pub fn impulse(&self, time: f64) -> f64 {
        self.impulse_at(time, self.impulse_peak())
    }

    pub fn settling_time(&self, distance: f64, tolerance: f64, rate: f64, limit: f64) -> f64 {
        let distance = distance.abs();
        let given = [distance, tolerance, rate, limit].iter().all(|n| n.is_finite());
        if !given || rate <= 0.0 || limit <= 0.0 || distance <= tolerance {
            return 0.0;
        }
        let step = 1.0 / max(1.0, min(1000.0, rate));
        settle(min(limit, 60.0), step, |time| distance * self.remaining(time).abs() <= tolerance)
    }
}
