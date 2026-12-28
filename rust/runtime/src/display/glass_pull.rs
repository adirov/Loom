use super::motion::{Blended, FRAME};
use crate::controls::{Point, tab_feedback::{Spring, Stretch}};
use loom_motion::Curve;
use std::collections::HashMap;

const REST: [f64; 4] = [1., 1., 0., 0.];
const UNSEEN_WAY: f64 = 0.05;

struct Pull {
    glass: u32,
    size: [f64; 2],
    start: Option<Point>,
    from: [f64; 4],
    to: [f64; 4],
    curve: Curve,
    began: f64,
    length: f64,
}

impl Pull {
    fn moves(&self, now: f64) -> bool {
        now - self.began < self.length
    }

    fn pose(&self, now: f64) -> [f64; 4] {
        if self.moves(now) { self.from.blended(self.to, self.curve.progress(now - self.began)) } else { self.to }
    }

    fn turn(&mut self, to: [f64; 4], spring: Option<Spring>, now: f64) {
        self.from = self.pose(now);
        (self.to, self.began, self.length) = (to, now, 0.);
        let Some(spring) = spring.filter(|_| self.from != to) else { return };
        self.curve = spring.curve();
        let way = |scale: usize| (self.from[scale] - to[scale]).abs() * self.size[scale] + (self.from[scale + 2] - to[scale + 2]).abs();
        let way = way(0).max(way(1));
        let mut length = self.curve.duration;
        while length > 0. && way * (1. - self.curve.progress(length - FRAME)).abs() <= UNSEEN_WAY {
            length -= FRAME;
        }
        self.length = length.max(0.);
    }
}

#[derive(Default)]
pub(super) struct GlassPulls {
    direct: Vec<Pull>,
    // Already sampled by the host for the frame it reports to the app.
    pub(super) forwarded: HashMap<u32, [f64; 4]>,
}

impl GlassPulls {
    pub fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.forwarded.is_empty()
    }

    pub fn elements(&self) -> impl Iterator<Item = u32> {
        self.direct.iter().map(|pull| pull.glass).chain(self.forwarded.keys().copied())
    }

    pub fn holds(&self) -> bool {
        self.direct.iter().any(|pull| pull.start.is_some())
    }

    pub fn forget(&mut self, glass: u32) {
        self.direct.retain(|pull| pull.glass != glass);
        self.forwarded.remove(&glass);
    }

    pub fn press(&mut self, glass: u32, size: [f64; 2], start: Point, now: f64) {
        self.release(now);
        let at = self.direct.iter().position(|pull| pull.glass == glass).unwrap_or_else(|| {
            let curve = Spring::Lift.curve();
            self.direct.push(Pull { glass, size, start: None, from: REST, to: REST, curve, began: now, length: 0. });
            self.direct.len() - 1
        });
        let pull = &mut self.direct[at];
        (pull.start, pull.size) = (Some(start), size);
        pull.turn(stretched(size, Point::default()), Some(Spring::Lift), now);
    }

    pub fn drag(&mut self, point: Point, now: f64) {
        for pull in &mut self.direct {
            if let Some(start) = pull.start {
                let to = stretched(pull.size, Point { x: point.x - start.x, y: point.y - start.y });
                pull.turn(to, None, now);
            }
        }
    }

    pub fn release(&mut self, now: f64) {
        for pull in &mut self.direct {
            if pull.start.take().is_some() {
                pull.turn(REST, Some(Spring::Drop), now);
            }
        }
    }

    pub fn settle(&mut self, now: f64) {
        self.direct.retain(|pull| pull.to != REST || pull.moves(now));
    }

    pub fn look(&self, glass: u32, now: f64) -> Option<([f64; 4], bool)> {
        if let Some(&pose) = self.forwarded.get(&glass) {
            return Some((pose, false));
        }
        self.direct.iter().find(|pull| pull.glass == glass).map(|pull| (pull.pose(now), pull.moves(now)))
    }
}

fn stretched([x, y]: [f64; 2], delta: Point) -> [f64; 4] {
    let Stretch { scale, translation } = Stretch::tracking(Point { x, y }, delta, 4.);
    [scale.x, scale.y, translation.x, translation.y]
}
