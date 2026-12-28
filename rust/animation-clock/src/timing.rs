use crate::{residual, swift};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Default,
}

impl Preset {
    pub fn named(name: &str) -> Self {
        match name {
            "linear" => Self::Linear,
            "easeIn" => Self::EaseIn,
            "easeOut" => Self::EaseOut,
            "easeInOut" => Self::EaseInOut,
            _ => Self::Default,
        }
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
pub enum Kind {
    Timing(Preset),
    Spring {
        mass: f64,
        stiffness: f64,
        damping: f64,
        spring_duration: f64,
    },
    Bezier(f64, f64, f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub kind: Kind,
    pub duration: f64,
    pub delay: f64,
    finite: bool,
}

const SETTLING_STEP: f64 = 0.1;
const SETTLED_CRITICAL_PHASE: f64 = 9.233413476451;

impl Timing {
    pub const MAXIMUM_RESPONSE: f64 = 3600.0;
    pub const MAXIMUM_MASS: f64 = 10_000.0;

    pub fn new(kind: Kind, duration: f64, delay: f64) -> Self {
        Self {
            kind,
            duration,
            delay,
            finite: true,
        }
    }

    pub fn from_parts(kind: Kind, duration: f64, delay: f64, finite: bool) -> Self {
        Self { kind, duration, delay, finite }
    }

    pub fn spring(response: f64, bounce: f64, delay: f64) -> Self {
        let r = swift::min(Self::MAXIMUM_RESPONSE, swift::max(0.05, response));
        let natural = 2.0 * std::f64::consts::PI / r;
        let stiffness = natural * natural;
        let ratio = 1.0 - swift::min(0.95, swift::max(-1.0, bounce));
        let damping = 2.0 * ratio * stiffness.sqrt();
        let duration = Self::settling(1.0, stiffness, damping);
        let kind = Kind::Spring {
            mass: 1.0,
            stiffness,
            damping,
            spring_duration: 0.0,
        };
        let mut timing = Self::new(kind, duration, swift::max(0.0, delay));
        timing.finite = response.is_finite() && bounce.is_finite() && delay.is_finite();
        timing
    }

    pub fn settling(mass: f64, stiffness: f64, damping: f64) -> f64 {
        let omega = (stiffness / mass).sqrt();
        let zeta = damping / (2.0 * (stiffness * mass).sqrt());
        let decay = if zeta < 1.0 {
            zeta * omega
        } else {
            omega / (zeta + swift::max(0.0, zeta * zeta - 1.0).sqrt())
        };
        if decay.is_nan() || decay <= 0.0 {
            return 2.0;
        }
        swift::min(4.0, swift::max(0.1, 1000f64.ln() / decay))
    }

    pub fn settling_duration(mass: f64, stiffness: f64, damping: f64) -> f64 {
        let natural = (stiffness / mass).sqrt();
        let ratio = damping / (2.0 * (stiffness * mass).sqrt());
        let rest = 0.001;
        if ratio.is_nan() || ratio <= 0.0 {
            return f32::MAX as f64;
        }
        if ratio < 1.0 {
            return (((1.0 + ratio / (1.0 - ratio * ratio).sqrt()) / rest).ln()) / (ratio * natural);
        }
        let steps = SETTLED_CRITICAL_PHASE / (natural * SETTLING_STEP);
        steps.ceil() * SETTLING_STEP
    }

    pub fn playing_duration(&self) -> f64 {
        match self.kind {
            Kind::Spring {
                mass,
                stiffness,
                damping,
                spring_duration,
            } if spring_duration == 0.0 && self.duration > 0.0 => {
                Self::settling_duration(mass, stiffness, damping)
            }
            _ => self.duration,
        }
    }

    pub fn is_playable(&self) -> bool {
        let sum = self.delay + self.duration;
        let finite = self.finite && sum.is_finite();
        if !finite || self.delay < 0.0 {
            return false;
        }
        match self.kind {
            Kind::Timing(_) => true,
            Kind::Bezier(a, b, c, d) => {
                (0.0..=1.0).contains(&a) && b.is_finite() && (0.0..=1.0).contains(&c) && d.is_finite()
            }
            Kind::Spring {
                mass,
                stiffness,
                damping,
                spring_duration,
            } => {
                mass.is_finite()
                    && stiffness.is_finite()
                    && damping.is_finite()
                    && spring_duration.is_finite()
                    && mass > 0.0
                    && stiffness > 0.0
                    && damping >= 0.0
                    && spring_duration >= 0.0
            }
        }
    }

    pub fn is_linear(&self) -> bool {
        self.kind == Kind::Timing(Preset::Linear)
    }

    #[inline(always)]
    pub fn progress(&self, elapsed: f64) -> f64 {
        self.playback().progress(elapsed)
    }

    #[inline]
    pub(crate) fn playback(&self) -> Playback {
        let curve = match self.kind {
            Kind::Timing(preset) => Curve::Timing(preset),
            Kind::Bezier(a, b, c, d) => Curve::Bezier([a, b, c, d]),
            Kind::Spring { mass, stiffness, damping, spring_duration } => {
                let m = swift::max(0.001, mass);
                let omega = (swift::max(0.0, stiffness) / m).sqrt();
                let zeta = damping / (2.0 * swift::max(0.0001, stiffness * m).sqrt());
                Curve::Spring { omega, zeta, spring_duration }
            }
        };
        Playback { curve, delay: self.delay, duration: self.duration }
    }
}

#[derive(Debug)]
enum Curve {
    Timing(Preset),
    Bezier([f64; 4]),
    Spring { omega: f64, zeta: f64, spring_duration: f64 },
}

#[derive(Debug)]
pub(crate) struct Playback {
    curve: Curve,
    delay: f64,
    duration: f64,
}

impl Playback {
    #[inline(always)]
    pub(crate) fn progress(&self, elapsed: f64) -> f64 {
        let t = elapsed - self.delay;
        if t.is_nan() || t <= 0.0 {
            return 0.0;
        }
        if !(self.duration > 0.0 && t < self.duration) {
            return 1.0;
        }
        let x = t / self.duration;
        match self.curve {
            Curve::Timing(Preset::Linear) => x,
            Curve::Timing(preset) => {
                let [a, b, c, d] = preset.control_points();
                bezier(a, b, c, d, x)
            }
            Curve::Bezier([a, b, c, d]) => bezier(a, b, c, d, x),
            Curve::Spring { omega, zeta, spring_duration } => {
                let time = if spring_duration > 0.0 { x * spring_duration } else { t };
                1.0 - residual::remaining(omega, zeta, 0.0, time)
            }
        }
    }
}

#[inline]
pub fn bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let coord = |t: f64, a: f64, b: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi, mut t) = (0.0, 1.0, x);
    for _ in 0..24 {
        let error = coord(t, x1, x2) - x;
        if error == 0.0 {
            break;
        }
        if error < 0.0 {
            lo = t;
        } else {
            hi = t;
        }
        let u = 1.0 - t;
        let slope = 3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        let next = t - error / slope;
        if next > lo && next < hi {
            let step = (next - t).abs();
            t = next;
            if step < 1e-8 {
                break;
            }
        } else {
            t = (lo + hi) / 2.0;
        }
    }
    coord(t, y1, y2)
}

pub fn snapping_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let coord =
        |t: f64, a: f64, b: f64| (((1.0 - 3.0 * b + 3.0 * a) * t + (3.0 * b - 6.0 * a)) * t + 3.0 * a) * t;
    let mut t = x;
    for _ in 0..4 {
        let slope = 3.0 * (1.0 - 3.0 * x2 + 3.0 * x1) * t * t + 2.0 * (3.0 * x2 - 6.0 * x1) * t + 3.0 * x1;
        if slope == 0.0 {
            break;
        }
        t -= (coord(t, x1, x2) - x) / slope;
    }
    let value = coord(t, y1, y2);
    if value >= 0.997 { 1.0 } else { value }
}
