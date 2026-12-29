use crate::curve::{Curve, CurveKind, Preset};
use crate::number::{max, min};

const SETTLE: f64 = 9.23;
const TOLERANCE: f64 = 0.5;
const TRAIL: f64 = 0.05;

pub const REVEAL_DURATION: f64 = 0.35;

pub fn slide_curve(duration: f64) -> Curve {
    let kind = CurveKind::Spring { mass: 3.0, stiffness: 1000.0, damping: 500.0, spring_duration: 0.5 };
    Curve::new(kind, duration, 0.0)
}

pub fn clamped(offset: f64, furthest: f64) -> f64 {
    min(max(0.0, offset), furthest)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub old: f64,
    pub presented: f64,
    pub target: f64,
    pub viewport: f64,
    pub furthest: f64,
    pub replacing: bool,
    pub content: f64,
    pub duration: f64,
    pub now: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavigationPlan {
    pub origin: f64,
    pub far: bool,
    pub settle_may_near: bool,
    pub resets_residuals: bool,
    pub far_from: f64,
    pub near_from: f64,
    pub trail_from: f64,
    pub trail_until: f64,
    pub to_bottom: bool,
}

impl NavigationPlan {
    pub fn continuous_distance(viewport: f64) -> f64 {
        viewport * 2.
    }

    pub fn new(jump: Jump) -> Self {
        let Jump { presented, target, viewport, furthest, replacing, .. } = jump;
        let distance = (presented - target).abs();
        let origin = if replacing { presented } else { jump.old };
        let far = distance > viewport;
        let to_bottom = target >= furthest - TOLERANCE;
        let continuous = distance <= Self::continuous_distance(viewport);
        let settle_may_near = far && to_bottom && continuous;
        let start = if presented < target { target - viewport } else { target + viewport };
        let far_from = clamped(if far && continuous { presented } else { start }, furthest);
        Self {
            origin,
            far,
            settle_may_near,
            resets_residuals: replacing || (far && !settle_may_near),
            far_from,
            near_from: if replacing { -presented } else { jump.content },
            trail_from: if far && !settle_may_near { far_from } else { origin },
            trail_until: jump.now + jump.duration + TRAIL,
            to_bottom,
        }
    }

    pub fn spring(duration: f64) -> Curve {
        let omega = SETTLE / max(0.05, duration);
        let kind = CurveKind::Spring {
            mass: 1.0,
            stiffness: omega * omega,
            damping: 2.0 * omega,
            spring_duration: 0.0,
        };
        Curve::new(kind, duration, 0.0)
    }

    pub fn ignores_overscroll(animated: bool, overscroll: f64, offset: f64, target: f64, furthest: f64) -> bool {
        !animated && overscroll != 0.0 && Self::is_settled(clamped(offset, furthest), target)
    }

    pub fn is_settled(offset: f64, target: f64) -> bool {
        (offset - target).abs() <= TOLERANCE
    }

    pub fn is_far_after_settling(&self, presented: f64, settled: f64, viewport: f64) -> bool {
        if self.settle_may_near { (presented - settled).abs() > viewport } else { self.far }
    }

    pub fn start(&self, far: bool) -> f64 {
        if far { -self.far_from } else { self.near_from }
    }

    pub fn displacement(from: f64, to: f64, scale: f64) -> f64 {
        let scale = max(1.0, scale);
        ((from * scale).round() - (to * scale).round()) / scale
    }

    pub fn remaining(deadline: Option<f64>, now: f64, duration: f64) -> f64 {
        deadline.map_or(duration, |end| end - now)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub to: f64,
    pub shown: f64,
    to_bottom: bool,
    way: f64,
    curve: Curve,
    start: f64,
}

impl Flight {
    pub fn new(from: f64, to: f64, shown: f64, to_bottom: bool, curve: Curve, start: f64) -> Self {
        Self { to, shown, to_bottom, way: from - to, curve, start }
    }

    pub fn end(&self) -> f64 {
        max(0.0, self.start + self.curve.duration)
    }

    pub fn start(&self) -> f64 { self.start }

    pub fn curve(&self) -> Curve { self.curve }

    pub fn residual(&self, time: f64) -> f64 {
        if time >= self.end() { return 0.0; }
        -self.way * (1.0 - self.curve.progress(time - self.start))
    }

    pub fn place(&self, time: f64) -> f64 {
        self.to - self.residual(time)
    }

    pub fn goes_to_bottom(&self) -> bool {
        self.to_bottom
    }

    pub fn follow(&mut self, position: f64, furthest: f64, aim: Option<f64>, now: f64) {
        let shift = position - self.shown;
        let next = if self.to_bottom && aim.is_none() {
            furthest
        } else {
            clamped(aim.unwrap_or(self.to + shift), furthest)
        };
        self.shown += shift;
        let slack = if aim.is_none() { 0.01 } else { TOLERANCE };
        if (next - self.to - shift).abs() > slack {
            let start = min(now, self.end());
            let way = self.shown - next;
            self.way = if way.abs() > 0.01 { way } else { 0.0 };
            self.curve = Curve::new(CurveKind::Preset(Preset::EaseOut), self.end() - start, 0.0);
            self.start = start;
        }
        self.to = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump(old: f64, presented: f64, target: f64) -> Jump {
        Jump {
            old,
            presented,
            target,
            viewport: 200.0,
            furthest: 1000.0,
            replacing: false,
            content: -presented,
            duration: 0.35,
            now: 0.0,
        }
    }

    #[test]
    fn a_far_jump_starts_one_screen_away_and_a_near_end_may_settle() {
        assert!(NavigationPlan::ignores_overscroll(false, -12.0, 0.2, 0.0, 100.0));
        assert!(!NavigationPlan::ignores_overscroll(true, -12.0, 0.2, 0.0, 100.0));

        let far = NavigationPlan::new(Jump { now: 10.0, ..jump(0.0, 10.0, 500.0) });
        assert!(far.far && !far.settle_may_near && far.resets_residuals);
        assert_eq!((far.far_from, far.trail_from), (300.0, 300.0));
        assert!((far.trail_until - 10.4).abs() < 1e-9);
        assert_eq!(far.start(true), -300.0);

        let across = NavigationPlan::new(jump(600., 600., 200.));
        assert_eq!(across.start(true), -600.);
        let settle = NavigationPlan::new(Jump { now: 5.0, ..jump(650.0, 650.0, 1000.0) });
        assert!(settle.far && settle.settle_may_near && !settle.resets_residuals && settle.to_bottom);
        assert!(!settle.is_far_after_settling(650.0, 800.0, 200.0));
        assert!(settle.is_far_after_settling(650.0, 900.0, 200.0));

        let replacing =
            NavigationPlan::new(Jump { replacing: true, content: -100.0, now: 2.0, ..jump(100.0, 140.0, 160.0) });
        assert!(!replacing.far && replacing.resets_residuals);
        assert_eq!((replacing.origin, replacing.near_from), (140.0, -140.0));

        assert!((NavigationPlan::displacement(-10.2, -20.8, 2.0) - 11.0).abs() < 1e-9);
        assert!((NavigationPlan::remaining(Some(12.5), 12.1, 0.35) - 0.4).abs() < 1e-9);
        assert!((NavigationPlan::remaining(None, 12.1, 0.35) - 0.35).abs() < 1e-9);
    }

    #[test]
    fn reveal_lands_exactly_at_its_deadline_on_a_wall_clock() {
        let flight = Flight::new(80., 240., 80., false, slide_curve(0.35), 1_800_000_000.);
        assert_eq!(flight.residual(flight.start()), 160.);
        assert_eq!(flight.residual(flight.end()), 0.);
        assert_eq!(flight.place(flight.end()), 240.);
    }

    #[test]
    fn a_flight_moves_with_its_page_and_bends_to_a_new_end() {
        let curve = NavigationPlan::spring(REVEAL_DURATION);
        let mut flight = Flight::new(100.0, 400.0, 100.0, false, curve, 1.0);
        assert_eq!((flight.place(1.0), flight.place(2.0)), (100.0, 400.0));
        let half = flight.place(1.1);
        flight.shown = half;
        flight.follow(half + 50.0, 1000.0, None, 1.1);
        assert_eq!(flight.to, 450.0);
        assert!((flight.place(1.1) - half - 50.0).abs() < 1e-9);
        flight.follow(half + 50.0, 1000.0, Some(200.0), 1.1);
        assert_eq!((flight.to, flight.end()), (200.0, 1.35));
        assert!((flight.place(1.1) - half - 50.0).abs() < 1e-9);
        assert_eq!(flight.place(1.35), 200.0);
    }
}
