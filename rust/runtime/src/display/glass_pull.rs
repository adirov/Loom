use super::motion::{Blended, FRAME};
use crate::controls::{Point, tab_feedback::{Spring, Stretch}};
use loom_motion::Curve;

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
pub(super) struct GlassPulls(Vec<Pull>);

impl GlassPulls {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn elements(&self) -> impl Iterator<Item = u32> {
        self.0.iter().map(|pull| pull.glass)
    }

    pub fn holds(&self) -> bool {
        self.0.iter().any(|pull| pull.start.is_some())
    }

    pub fn forget(&mut self, glass: u32) {
        self.0.retain(|pull| pull.glass != glass);
    }

    pub fn press(&mut self, glass: u32, size: [f64; 2], start: Point, now: f64) {
        self.release(now);
        let at = self.0.iter().position(|pull| pull.glass == glass).unwrap_or_else(|| {
            let curve = Spring::Lift.curve();
            self.0.push(Pull { glass, size, start: None, from: REST, to: REST, curve, began: now, length: 0. });
            self.0.len() - 1
        });
        let pull = &mut self.0[at];
        (pull.start, pull.size) = (Some(start), size);
        pull.turn(stretched(size, Point::default()), Some(Spring::Lift), now);
    }

    pub fn drag(&mut self, point: Point, now: f64) {
        for pull in &mut self.0 {
            if let Some(start) = pull.start {
                let to = stretched(pull.size, Point { x: point.x - start.x, y: point.y - start.y });
                pull.turn(to, None, now);
            }
        }
    }

    pub fn release(&mut self, now: f64) {
        for pull in &mut self.0 {
            if pull.start.take().is_some() {
                pull.turn(REST, Some(Spring::Drop), now);
            }
        }
    }

    pub fn settle(&mut self, now: f64) {
        self.0.retain(|pull| pull.to != REST || pull.moves(now));
    }

    pub fn look(&self, glass: u32, now: f64) -> Option<([f64; 4], bool)> {
        self.0.iter().find(|pull| pull.glass == glass).map(|pull| (pull.pose(now), pull.moves(now)))
    }
}

fn stretched([x, y]: [f64; 2], delta: Point) -> [f64; 4] {
    let Stretch { scale, translation } = Stretch::tracking(Point { x, y }, delta, 4.);
    [scale.x, scale.y, translation.x, translation.y]
}
