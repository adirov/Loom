use super::Point;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub axis: Axis,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WheelAxis {
    pub axis: Option<Axis>,
    travel: Point,
    held: Point,
}

impl WheelAxis {
    #[inline]
    pub fn advance(&mut self, dx: f64, dy: f64, ended: bool) -> Option<Move> {
        if let Some(axis) = self.axis {
            return Some(Move {
                axis,
                distance: if axis == Axis::Horizontal { dx } else { dy },
            });
        }
        self.travel.x += dx.abs();
        self.travel.y += dy.abs();
        self.held.x += dx;
        self.held.y += dy;
        let travel = if self.travel.y >= self.travel.x {
            self.travel.y
        } else {
            self.travel.x
        };
        if !(travel >= 4.0 || ended) {
            return None;
        }
        let movement = if self.travel.x > self.travel.y {
            Move {
                axis: Axis::Horizontal,
                distance: self.held.x,
            }
        } else {
            Move {
                axis: Axis::Vertical,
                distance: self.held.y,
            }
        };
        self.axis = Some(movement.axis);
        Some(movement)
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis::*, *};

    #[test]
    fn waits_for_four_points_and_delivers_whole_distance() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(-2., 1., false), None);
        assert_eq!(wheel.advance(-1.5, 0., false), None);
        assert_eq!(
            wheel.advance(-0.5, 0., false),
            Some(Move {
                axis: Horizontal,
                distance: -4.
            })
        );
        assert_eq!(
            wheel.advance(1., -80., false),
            Some(Move {
                axis: Horizontal,
                distance: 1.
            })
        );
    }

    #[test]
    fn travel_counts_both_ways_and_ties_are_vertical() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(3., 0., false), None);
        assert_eq!(
            wheel.advance(-3., 5., false),
            Some(Move {
                axis: Horizontal,
                distance: 0.
            })
        );
        assert_eq!(
            WheelAxis::default().advance(9., -9., false),
            Some(Move {
                axis: Vertical,
                distance: -9.
            })
        );
    }

    #[test]
    fn end_decides_short_gesture() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(1., 0., false), None);
        assert_eq!(
            wheel.advance(1., 0., true),
            Some(Move {
                axis: Horizontal,
                distance: 2.
            })
        );
        assert_eq!(
            WheelAxis::default().advance(0., 0., true).unwrap().axis,
            Vertical
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    None,
    MayBegin,
    Began,
    Changed,
    Ended,
    Cancelled,
}

impl Phase {
    pub fn from_flags(flags: u64) -> Self {
        match flags {
            0 => Self::None,
            1 => Self::Began,
            8 => Self::Ended,
            16 => Self::Cancelled,
            32 => Self::MayBegin,
            _ => Self::Changed,
        }
    }

    fn ends(self) -> bool {
        matches!(self, Self::Ended | Self::Cancelled)
    }

    fn delivered(self) -> Self {
        if self == Self::MayBegin {
            Self::Changed
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollOutcome {
    Pass,
    Swallow,
    Deliver {
        instance: u32,
        phase: Phase,
        momentum: Phase,
    },
}

#[derive(Clone, Copy, Default, Debug)]
pub struct ScrollRoute {
    target: Option<u32>,
    resolved: bool,
    momentum_target: Option<u32>,
    claims_momentum: bool,
}

impl ScrollRoute {
    pub fn from_bindings(target: Option<u32>, resolved: bool, momentum_target: Option<u32>, claims_momentum: bool) -> Self {
        Self { target, resolved, momentum_target, claims_momentum }
    }

    pub fn bindings(self) -> (Option<u32>, bool, Option<u32>, bool) {
        (self.target, self.resolved, self.momentum_target, self.claims_momentum)
    }

    pub fn needs_hit(self, phase: Phase, momentum: Phase) -> bool {
        momentum == Phase::None && (phase == Phase::None ||
            (phase != Phase::MayBegin && !phase.ends() && (phase == Phase::Began || !self.resolved)))
    }

    pub fn forget(&mut self, instance: u32) {
        if self.target == Some(instance) {
            self.target = None;
        }
        if self.momentum_target == Some(instance) {
            self.momentum_target = None;
        }
    }

    pub fn cancel(&mut self) -> Option<u32> {
        std::mem::take(self).target
    }

    pub fn route(
        &mut self,
        phase: Phase,
        momentum: Phase,
        hit: impl FnOnce() -> Option<u32>,
    ) -> ScrollOutcome {
        if momentum != Phase::None {
            if !self.claims_momentum {
                return ScrollOutcome::Pass;
            }
            let target = self.momentum_target;
            if momentum.ends() {
                self.claims_momentum = false;
                self.momentum_target = None;
            }
            return target.map_or(ScrollOutcome::Swallow, |instance| ScrollOutcome::Deliver {
                instance,
                phase: Phase::None,
                momentum: momentum.delivered(),
            });
        }
        if phase == Phase::MayBegin {
            return ScrollOutcome::Pass;
        }
        let target = if phase == Phase::None {
            hit()
        } else {
            if self.needs_hit(phase, momentum) {
                self.resolved = true;
                self.claims_momentum = false;
                self.momentum_target = None;
                self.target = hit();
            }
            let target = self.target;
            if phase.ends() {
                self.target = None;
                self.resolved = false;
                self.claims_momentum = phase == Phase::Ended && target.is_some();
                self.momentum_target = target.filter(|_| self.claims_momentum);
            }
            target
        };
        target.map_or(ScrollOutcome::Pass, |instance| ScrollOutcome::Deliver {
            instance,
            phase,
            momentum: Phase::None,
        })
    }
}

impl ScrollRoute {
    pub(super) fn indices(self) -> (Option<u32>, Option<u32>) {
        (self.target, self.momentum_target)
    }
    pub(super) fn rebind(&mut self, target: Option<u32>, momentum: Option<u32>) {
        self.target = target;
        self.momentum_target = momentum;
    }
}
