mod menu;
mod morph;
mod types;

use crate::number::{max, min};
use crate::{Point, Rect, Size};
pub use types::*;

pub fn unit(x: f64) -> f64 {
    min(1., max(0., x))
}

impl Spring {
    pub fn scaled(mut self, factor: f64) -> Self {
        self.response *= factor;
        self
    }

    pub fn step(self, mut v: Value, delta: f64) -> Value {
        if delta <= 0. || (v.target == v.value && v.velocity == 0.) {
            return v;
        }
        if self.response > 0. {
            let damping = min(1., max(0., self.damping_ratio));
            let spring = crate::Spring {
                response: self.response,
                damping: if damping < 0.9999 { damping } else { 1. },
            };
            let (offset, velocity) = spring.step(delta).apply(v.value - v.target, v.velocity);
            v.value = v.target + offset;
            v.velocity = velocity;
        } else {
            v.value = v.target;
            v.velocity = 0.;
        }
        v
    }

    pub fn unit(self, time: f64) -> f64 {
        self.step(
            Value {
                target: 1.,
                ..Value::default()
            },
            time,
        )
        .value
    }
}

impl Value {
    fn new(value: f64) -> Self {
        Self {
            value,
            target: value,
            ..Self::default()
        }
    }
    fn at_rest(&self) -> bool {
        (self.value - self.target).abs() < 1e-3 && self.velocity.abs() < 1e-2
    }
    fn place(&mut self, value: f64) {
        *self = Self::new(value);
    }
    fn move_to(&mut self, target: f64, spring: Spring) {
        self.target = target;
        self.spring = spring;
    }
    fn advance(&mut self, delta: f64) {
        *self = self.spring.step(*self, delta);
    }
}

impl Channel {
    fn reset(&mut self) {
        self.count = 0;
    }
    fn move_to(&mut self, time: f64, target: f64, spring: Spring, delay: f64) {
        if delay <= 0. {
            self.current.move_to(target, spring);
        } else {
            let next = Change {
                at: time + delay,
                target,
                spring,
            };
            if self.count == 0 {
                self.changes[0] = next;
            } else if self.changes[0].at > next.at {
                self.changes[1] = self.changes[0];
                self.changes[0] = next;
            } else {
                self.changes[1] = next;
            }
            self.count += 1;
        }
    }
    fn at_rest(&self) -> bool {
        self.count == 0 && self.current.at_rest()
    }
    fn advance(&mut self, mut time: f64, end: f64) {
        while self.count > 0 && self.changes[0].at <= end {
            let next = self.changes[0];
            self.current.advance(next.at - time);
            time = next.at;
            self.current.move_to(next.target, next.spring);
            self.changes[0] = self.changes[1];
            self.count -= 1;
        }
        self.current.advance(end - time);
    }
}

impl Shape {
    pub fn rect(self) -> Rect {
        Rect::new(
            self.center.x - self.size.width / 2.,
            self.center.y - self.size.height / 2.,
            self.size.width,
            self.size.height,
        )
    }
    pub fn content(self, height: f64, lens: f64) -> Point {
        Point {
            x: self.center.x,
            y: self.center.y + (height * self.scale - self.size.height) / 2. * lens,
        }
    }
}
