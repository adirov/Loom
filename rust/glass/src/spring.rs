use crate::{swift_max, swift_min};
use std::f64::consts::TAU;

const STEP_LIMIT: i64 = 10_000;
const STEP: f64 = 0.0005;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Spring {
    pub response: f64,
    pub damping_fraction: f64,
}

impl Spring {
    pub const LIFT: Spring = Spring::new(0.2377, 1.050);
    pub const DROP: Spring = Spring::new(0.2378, 1.049);
    pub const MOVE: Spring = Spring::new(0.3397, 1.030);
    pub const FLEX_PRESS: Spring = Spring::new(0.235, 0.644);
    pub const PLATTER_PRESS: Spring = Spring::new(0.13, 0.56);
    pub const GLOW_RELEASE: Spring = Spring::new(0.50, 0.98);

    pub const fn new(response: f64, damping_fraction: f64) -> Self {
        Self {
            response,
            damping_fraction,
        }
    }

    pub fn flex(width: f64) -> Self {
        let damping = if width <= 100.0 {
            0.6458
        } else {
            swift_min(0.6155, 0.5432 + 0.00295 * (width - 135.5))
        };
        Self::new(0.2436, damping)
    }

    pub fn omega0(&self) -> f64 {
        TAU / self.response
    }

    pub fn stiffness(&self) -> f64 {
        self.omega0() * self.omega0()
    }

    pub fn damping(&self) -> f64 {
        2.0 * self.damping_fraction * self.omega0()
    }

    pub fn settle_time(&self, d0: f64, v0: f64, eps: f64) -> f64 {
        let w0 = self.omega0();
        let z = self.damping_fraction;
        if z < 1.0 - 1e-9 {
            let root = (1.0 - z * z).sqrt();
            let wd = w0 * root;
            let b = (v0 + z * w0 * d0) / wd;
            let size = if eps.is_normal() {
                d0.hypot(b)
            } else {
                d0.abs() + b.abs()
            };
            let rate = z * w0;
            let limit = Self::last_step(eps, size, rate);
            let decay = -rate;
            let eval = |k: i64| {
                let t = swift_max(0.0, k as f64 * STEP);
                let (s, c) = (wd * t).sin_cos();
                ((decay * t).exp() * (d0 * c + b * s)).abs()
            };
            let mut last = limit;
            if eps.is_normal()
                && last > 8
                && wd.is_finite()
                && wd > 0.0
                && decay.is_finite()
                && decay < 0.0
                && b.is_finite()
                && d0.is_finite()
            {
                let phi = b.atan2(d0);
                let delta = (z / root).atan();
                let inv_pi = std::f64::consts::FRAC_1_PI;
                let pi = std::f64::consts::PI;
                let half_pi = std::f64::consts::FRAC_PI_2;
                let mut guard = 0usize;
                while last > 8 && guard < 16 && eval(last) < eps {
                    guard += 1;
                    let tau = last as f64 * STEP;
                    let phase = wd * tau - phi;
                    let shifted = phase + delta;
                    let m = (shifted * inv_pi).floor();
                    let in_period = shifted - m * pi;
                    let zero_offset = half_pi + delta;
                    if in_period > 1e-6 && in_period < zero_offset - 1e-6 {
                        let peak_tau = (m * pi - delta + phi) / wd;
                        let k_peak = ((peak_tau / STEP).ceil() as i64).clamp(0, last - 1);
                        if k_peak + 4 < last {
                            if eval(k_peak) >= eps {
                                let mut lo = k_peak;
                                let mut hi = last;
                                while lo + 1 < hi {
                                    let mid = lo + (hi - lo) / 2;
                                    if eval(mid) >= eps {
                                        lo = mid;
                                    } else {
                                        hi = mid;
                                    }
                                }
                                last = (lo + 2).min(limit);
                                break;
                            }
                            last = k_peak;
                            continue;
                        }
                    } else if in_period > zero_offset + 1e-6 && in_period < pi - 1e-6 {
                        let zero_tau = (m * pi + half_pi + phi) / wd;
                        let k_zero = ((zero_tau / STEP).ceil() as i64).clamp(0, last - 1);
                        if k_zero + 2 < last {
                            last = k_zero;
                            continue;
                        }
                    }
                    last -= 1;
                }
            }
            return Self::settle_from(eps, last, |tau| {
                let t = swift_max(0.0, tau);
                let (s, c) = (wd * t).sin_cos();
                ((decay * t).exp() * (d0 * c + b * s)).abs()
            });
        }
        if (z - 1.0).abs() <= 1e-9 {
            let b = v0 + w0 * d0;
            let size = d0.abs() + b.abs() / w0;
            let limit = Self::last_step(eps, size, w0 / 2.0);
            return Self::settle_from(eps, limit, |tau| {
                let t = swift_max(0.0, tau);
                ((-w0 * t).exp() * (d0 + b * t)).abs()
            });
        }
        let s = (z * z - 1.0).sqrt();
        let (r1, r2) = (-w0 * (z - s), -w0 * (z + s));
        let c2 = (v0 - r1 * d0) / (r2 - r1);
        let c1 = d0 - c2;
        let size = if eps.is_normal() && c1.is_sign_positive() != c2.is_sign_positive() {
            c1.abs().max(c2.abs())
        } else {
            c1.abs() + c2.abs()
        };
        let limit = Self::last_step(eps, size, -r1);
        Self::settle_from(eps, limit, |tau| {
            let t = swift_max(0.0, tau);
            (c1 * (r1 * t).exp() + c2 * (r2 * t).exp()).abs()
        })
    }

    fn settle_from(eps: f64, limit: i64, remaining: impl Fn(f64) -> f64) -> f64 {
        let mut last = limit;
        while last >= 0
            && remaining(last as f64 * STEP)
                .partial_cmp(&eps)
                .is_none_or(|order| order.is_lt())
        {
            last -= 1;
        }
        (last + 1) as f64 * STEP
    }

    fn last_step(eps: f64, size: f64, rate: f64) -> i64 {
        let time = (size * 1.001 / eps).ln() / rate;
        if eps > 0.0 && rate > 0.0 && time < STEP_LIMIT as f64 * STEP {
            STEP_LIMIT.min((swift_max(0.0, time) / STEP) as i64 + 2)
        } else {
            STEP_LIMIT
        }
    }

    #[inline]
    pub fn evaluate(&self, d0: f64, v0: f64, tau: f64) -> (f64, f64) {
        let t = swift_max(0.0, tau);
        let w0 = self.omega0();
        let z = self.damping_fraction;
        if z < 1.0 - 1e-9 {
            let wd = w0 * (1.0 - z * z).sqrt();
            let b = (v0 + z * w0 * d0) / wd;
            let e = (-z * w0 * t).exp();
            let (s, c) = (wd * t).sin_cos();
            let pos = d0 * c + b * s;
            let d = e * pos;
            let v = e * ((-z * w0) * pos + (-d0 * wd * s + b * wd * c));
            return (d, v);
        }
        if (z - 1.0).abs() <= 1e-9 {
            let e = (-w0 * t).exp();
            let b = v0 + w0 * d0;
            return (e * (d0 + b * t), e * (b - w0 * (d0 + b * t)));
        }
        let s = (z * z - 1.0).sqrt();
        let (r1, r2) = (-w0 * (z - s), -w0 * (z + s));
        let c2 = (v0 - r1 * d0) / (r2 - r1);
        let c1 = d0 - c2;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct SpringValue {
    target: f64,
    spring: Spring,
    pub start_time: f64,
    start_value: f64,
    start_velocity: f64,
    direct: bool,
    pub quantum: f64,
    pub end_age: f64,
}

impl SpringValue {
    pub fn new(value: f64, spring: Spring) -> Self {
        Self {
            target: value,
            spring,
            start_time: 0.0,
            start_value: value,
            start_velocity: 0.0,
            direct: false,
            quantum: 0.0,
            end_age: f64::INFINITY,
        }
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn spring(&self) -> Spring {
        self.spring
    }

    pub fn start_value(&self) -> f64 {
        self.start_value
    }

    pub fn start_velocity(&self) -> f64 {
        self.start_velocity
    }

    pub fn is_direct(&self) -> bool {
        self.direct
    }

    fn settled(&self, t: f64) -> bool {
        self.end_age.is_finite() && self.elapsed(t) >= self.end_age
    }

    fn elapsed(&self, t: f64) -> f64 {
        let tau = t - self.start_time;
        if self.quantum > 0.0 {
            ((tau / self.quantum).floor() + 0.5) * self.quantum
        } else {
            tau
        }
    }

    fn quantized(&self, t: f64, steps: Option<i64>) -> Option<f64> {
        steps
            .filter(|_| self.quantum > 0.0 && !self.direct && t > self.start_time)
            .map(|n| (n as f64 + 0.5) * self.quantum)
    }

    #[inline]
    fn sample(&self, t: f64) -> (f64, f64) {
        if self.direct {
            return (self.target, self.start_velocity);
        }
        if t <= self.start_time {
            return (self.start_value, self.start_velocity);
        }
        let age = self.elapsed(t);
        if self.end_age.is_finite() && age >= self.end_age {
            return (self.target, 0.0);
        }
        self.sample_at_age(age)
    }

    #[inline]
    fn sample_at_age(&self, age: f64) -> (f64, f64) {
        let (d, v) = self
            .spring
            .evaluate(self.start_value - self.target, self.start_velocity, age);
        (self.target + d, v)
    }

    #[inline]
    pub fn value(&self, t: f64) -> f64 {
        self.sample(t).0
    }

    #[inline]
    pub fn value_at_step(&self, t: f64, steps: Option<i64>) -> f64 {
        let Some(age) = self.quantized(t, steps) else {
            return self.value(t);
        };
        if self.end_age.is_finite() && age >= self.end_age {
            self.target
        } else {
            self.sample_at_age(age).0
        }
    }

    pub fn raw_value(&self, t: f64) -> f64 {
        if self.direct || t <= self.start_time {
            return if self.direct {
                self.target
            } else {
                self.start_value
            };
        }
        self.sample_at_age(self.elapsed(t)).0
    }

    pub fn raw_value_at_step(&self, t: f64, steps: Option<i64>) -> f64 {
        self.quantized(t, steps)
            .map_or_else(|| self.raw_value(t), |age| self.sample_at_age(age).0)
    }

    pub fn ended(&self, t: f64) -> bool {
        !self.direct && self.settled(t)
    }

    pub fn ended_at_step(&self, t: f64, steps: Option<i64>) -> bool {
        self.quantized(t, steps).map_or_else(
            || self.ended(t),
            |age| self.end_age.is_finite() && age >= self.end_age,
        )
    }

    #[inline]
    pub fn velocity(&self, t: f64) -> f64 {
        self.sample(t).1
    }

    pub fn retarget(&mut self, target: f64, spring: Spring, t: f64, quantum: f64) {
        let (x, v) =
            if self.quantum > 0.0 && !self.direct && t > self.start_time && !self.settled(t) {
                self.sample_at_age(t - self.start_time)
            } else {
                self.sample(t)
            };
        self.target = target;
        self.spring = spring;
        self.start_time = t;
        self.start_value = x;
        self.start_velocity = v;
        self.direct = false;
        self.quantum = quantum;
        self.end_age = f64::INFINITY;
    }

    pub(crate) fn clear_direct(&mut self) {
        self.direct = false;
    }

    pub fn end(&mut self, age: f64) {
        self.end_age = age;
    }

    pub fn settle_time(&self, eps: f64) -> f64 {
        self.spring
            .settle_time(self.start_value - self.target, self.start_velocity, eps)
    }

    pub fn displacement(&self, tau: f64) -> f64 {
        if self.direct {
            0.0
        } else {
            self.spring
                .evaluate(self.start_value - self.target, self.start_velocity, tau)
                .0
        }
    }

    pub fn set(&mut self, x: f64, velocity: f64, t: f64) {
        self.target = x;
        self.start_value = x;
        self.start_time = t;
        self.start_velocity = velocity;
        self.direct = true;
        self.end_age = f64::INFINITY;
    }

    pub fn is_settled(&self, t: f64, eps: f64) -> bool {
        if self.direct {
            return true;
        }
        let (value, velocity) = self.sample(t);
        (value - self.target).abs() < eps && velocity.abs() < eps * 10.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settling_matches_the_last_sample_at_or_above_the_threshold() {
        for spring in [
            Spring::FLEX_PRESS,
            Spring::GLOW_RELEASE,
            Spring::MOVE,
            Spring::LIFT,
        ] {
            for (d, v) in [(9.0, 0.1), (-2.0, 0.0), (0.0, -7.0), (1.0, -30.0)] {
                for eps in [1e-3, 0.28, spring.evaluate(d, v, 211.0 * STEP).0.abs()] {
                    let last = (0..=STEP_LIMIT)
                        .rev()
                        .find(|&k| spring.evaluate(d, v, k as f64 * STEP).0.abs() >= eps);
                    let expected = last.map_or(0.0, |k| (k + 1) as f64 * STEP);
                    assert_eq!(spring.settle_time(d, v, eps).to_bits(), expected.to_bits());
                }
            }
        }
    }

    #[test]
    fn settling_matches_a_full_scan_across_damping_regimes() {
        for spring in [
            Spring::LIFT,
            Spring::DROP,
            Spring::MOVE,
            Spring::FLEX_PRESS,
            Spring::GLOW_RELEASE,
            crate::press::GLOW_FOLLOW,
            Spring::new(0.3, 0.02),
            Spring::new(0.3, 1.0 + 1e-8),
            Spring::new(0.3, 1.0 - 1e-8),
            Spring::new(0.3, 6.0),
            Spring::new(8.0, 0.5),
            Spring::new(0.3, 0.0),
        ] {
            for (d, v) in [(40.0, 0.0), (-3.0, 900.0), (0.0, -250.0), (0.1, 0.1)] {
                for eps in [6.1e-4, 0.265, 50.0] {
                    let mut end = 0;
                    for i in 0..=10_000 {
                        if spring.evaluate(d, v, f64::from(i) * 0.0005).0.abs() >= eps {
                            end = i + 1;
                        }
                    }
                    assert_eq!(spring.settle_time(d, v, eps), f64::from(end) * 0.0005);
                }
            }
        }
    }

    #[test]
    fn zero_tolerance_never_settles() {
        assert_eq!(Spring::MOVE.settle_time(1.0, 0.0, 0.0), 10_001.0 * 0.0005);
        assert_eq!(Spring::MOVE.settle_time(0.0, 0.0, 0.1), 0.0);
    }

    #[test]
    fn settling_checks_every_step_that_can_count() {
        let distance = |t| if t < 1.0 { 1.0 } else { 0.0 };
        assert_eq!(Spring::settle_from(0.5, STEP_LIMIT, distance), 1.0);
        assert_eq!(Spring::settle_from(0.5, STEP_LIMIT, |_| 0.0), 0.0);
    }

    #[test]
    fn retarget_uses_continuous_motion_until_the_quantized_end() {
        let mut value = SpringValue::new(0.0, Spring::LIFT);
        value.retarget(10.0, Spring::MOVE, 0.0, 0.01);
        let mut ended = value;
        let (d, v) = Spring::MOVE.evaluate(-10.0, 0.0, 0.021);
        value.retarget(5.0, Spring::DROP, 0.021, 0.0);
        assert_eq!(value.start_value().to_bits(), (10.0 + d).to_bits());
        assert_eq!(value.start_velocity().to_bits(), v.to_bits());
        ended.end(0.024);
        ended.retarget(5.0, Spring::DROP, 0.021, 0.0);
        assert_eq!((ended.start_value(), ended.start_velocity()), (10.0, 0.0));
    }
}
