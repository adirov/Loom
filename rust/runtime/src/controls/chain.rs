use super::{Point, wheel::Axis};
use crate::identity::InstanceId;

#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub id: InstanceId,
    pub instance: u32,
    pub axis: Axis,
    pub offset: f64,
    pub limit: f64,
    pub redirects: bool,
    pub mirrored: bool,
}

pub(super) fn finite(value: f64) -> f64 {
    if value.is_finite() { value } else { 0. }
}

impl Target {
    pub fn new(id: InstanceId, instance: u32, axis: Axis, offset: f64, limit: f64) -> Self {
        Self {
            id,
            instance,
            axis,
            offset: finite(offset).max(0.),
            limit: finite(limit).max(0.),
            redirects: false,
            mirrored: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub instance: u32,
    pub axis: Axis,
    pub offset: f64,
    pub consumed: f64,
}

#[derive(Debug)]
pub struct Router {
    pub axis: Option<Axis>,
    pub owner: Option<InstanceId>,
    last: Option<f64>,
    timeout: f64,
    claimed: bool,
}

impl Default for Router {
    fn default() -> Self {
        Self::new(Self::TIMEOUT)
    }
}
impl Router {
    pub const TIMEOUT: f64 = 0.25;
    pub fn new(timeout: f64) -> Self {
        Self {
            axis: None,
            owner: None,
            last: None,
            timeout: if timeout.is_finite() && timeout > 0. {
                timeout
            } else {
                Self::TIMEOUT
            },
            claimed: false,
        }
    }
    pub fn reset(&mut self) {
        self.axis = None;
        self.owner = None;
        self.last = None;
        self.claimed = false;
    }
    fn continues(&self, time: f64) -> bool {
        time.is_finite()
            && self
                .last
                .is_some_and(|last| time >= last && time - last <= self.timeout)
    }
    pub fn timeout(&self) -> f64 {
        self.timeout
    }
    pub fn locked(&self, time: f64) -> bool {
        self.axis.is_some() && self.continues(time)
    }
    pub fn claimed(&self, time: f64) -> bool {
        self.claimed && self.continues(time)
    }
    pub fn owned(&self, id: InstanceId, time: f64) -> bool {
        self.owner == Some(id) && self.continues(time)
    }
    pub fn hold(&mut self, axis: Axis, id: InstanceId, time: f64) {
        self.axis = Some(axis);
        self.owner = Some(id);
        self.last = Some(time);
    }
    pub fn claim(&mut self, time: f64) {
        self.axis = Some(Axis::Horizontal);
        self.owner = None;
        self.last = Some(time);
        self.claimed = true;
    }

    pub fn route(
        &mut self,
        chain: &[Target],
        delta: Point,
        precise: bool,
        time: f64,
        mut apply: impl FnMut(Step),
    ) -> (Axis, f64) {
        let dx = finite(delta.x);
        let dy = finite(delta.y);
        if !precise || !self.continues(time) {
            self.reset();
        }
        self.claimed = false;
        if time.is_finite() {
            self.last = Some(time);
        }
        let mut start = self.owner.and_then(|id| {
            chain
                .iter()
                .position(|t| t.id == id && (t.axis == Axis::Vertical || t.limit > 0.))
        });
        let first = |axis| chain.iter().position(|t| t.axis == axis && t.limit > 0.);
        if start.is_none() {
            if self.axis == Some(Axis::Horizontal) && self.owner.is_some() {
                self.axis = None;
            }
            self.owner = None;
            start = self.axis.and_then(first);
        }
        let axis = if let Some(axis) = self.axis
            && start.is_some()
        {
            axis
        } else {
            let strip = first(Axis::Horizontal);
            let axis = if strip.is_some_and(|i| chain[i].redirects) || dx.abs() > dy.abs() {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
            start = if axis == Axis::Horizontal {
                strip
            } else {
                first(axis)
            };
            self.axis = (precise && start.is_some()).then_some(axis);
            axis
        };
        let mut remaining = if axis == Axis::Horizontal { -dx } else { -dy };
        let Some(start) = start else {
            return (axis, remaining);
        };
        let redirect = chain[start].redirects;
        if redirect && dy != 0. {
            remaining = if chain[start].mirrored { dy } else { -dy };
        }
        // A precise wheel over nested vertical lists stays with the inner list
        // at its edge instead of bubbling into an ancestor with the same axis.
        let clamp_nested_vertical = precise
            && axis == Axis::Vertical
            && chain[start..]
                .iter()
                .skip(1)
                .any(|target| target.axis == Axis::Vertical);
        for t in chain[start..].iter().filter(|t| t.axis == axis) {
            if remaining.abs() <= 1e-6 {
                break;
            }
            let before = t.offset.clamp(0., t.limit);
            let offset = (before + remaining).clamp(0., t.limit);
            let consumed = offset - before;
            if consumed.abs() > 1e-6 {
                apply(Step {
                    instance: t.instance,
                    axis,
                    offset,
                    consumed,
                });
                remaining -= consumed;
                if precise && self.owner.is_none() {
                    self.owner = Some(t.id);
                }
            }
            if redirect || clamp_nested_vertical {
                remaining = 0.;
                break;
            }
        }
        (
            axis,
            if remaining.abs() <= 1e-6 {
                0.
            } else {
                remaining
            },
        )
    }

    pub fn page_offset(offset: f64, limit: f64, viewport: f64, direction: f64) -> f64 {
        if ![offset, limit, viewport, direction]
            .iter()
            .all(|v| v.is_finite())
        {
            return 0.;
        }
        let step = viewport.max(0.) * 0.9 * if direction >= 0. { 1. } else { -1. };
        (offset + step).clamp(0., limit.max(0.))
    }
}

#[cfg(test)]
#[path = "chain_tests.rs"]
mod tests;
