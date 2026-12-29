use super::{Blended, Pace, Track};
use crate::model::Frame;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sides {
    rects: [[f64; 4]; 4],
    count: usize,
}

impl Sides {
    fn new(insets: [f64; 4], size: [f64; 2]) -> Self {
        Self::placed(insets, insets, size)
    }

    fn placed(insets: [f64; 4], [top, trailing, bottom, leading]: [f64; 4], [width, height]: [f64; 2]) -> Self {
        let middle = (height - top - bottom).max(0.);
        let mut sides = Self::default();
        for (side, rect) in [
            (0, [0., 0., width, top]),
            (2, [0., height - bottom, width, bottom]),
            (3, [0., top, leading, middle]),
            (1, [width - trailing, top, trailing, middle]),
        ] {
            if insets[side] > 0. {
                sides.rects[sides.count] = rect;
                sides.count += 1;
            }
        }
        sides
    }

    fn resting(insets: [f64; 4], size: [f64; 2]) -> Self {
        let ([top, trailing, bottom, leading], [width, height]) = (insets, size);
        let (top, leading) = (top.min(height), leading.min(width));
        Self::placed(insets, [top, trailing.min(width - leading), bottom.min(height - top), leading], size)
    }

    pub fn inside(&self, bounds: Frame) -> impl Iterator<Item = Frame> + '_ {
        let cut = self.cut([bounds.width, bounds.height]).filter(|&side| is_seen(side));
        cut.map(move |[x, y, width, height]| Frame { x: bounds.x + x, y: bounds.y + y, width, height })
    }

    fn cut(&self, [width, height]: [f64; 2]) -> impl Iterator<Item = [f64; 4]> + '_ {
        self.rects[..self.count].iter().map(move |&[x, y, w, h]| {
            let (left, top) = (x.max(0.), y.max(0.));
            [left, top, ((x + w).min(width) - left).max(0.), ((y + h).min(height) - top).max(0.)]
        })
    }
}

fn is_seen([_, _, width, height]: [f64; 4]) -> bool {
    width > 0. && height > 0.
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlidSides {
    changes: [[f64; 4]; 4],
    count: usize,
    rests: bool,
}

impl SlidSides {
    fn between(before: Sides, old: [f64; 2], after: Sides, new: [f64; 2]) -> Self {
        let mut slid = Self::default();
        for (from, to) in before.cut(old).zip(after.cut(new)).filter(|&(from, _)| is_seen(from)) {
            slid.changes[slid.count] = std::array::from_fn(|at| to[at] - from[at]);
            slid.count += 1;
        }
        slid
    }

    pub fn rests(&self) -> bool {
        self.rests
    }

    pub fn scaled(self, [across, down]: [f64; 2]) -> Self {
        Self { changes: self.changes.map(|[x, y, width, height]| [x * across, y * down, width * across, height * down]), ..self }
    }

    pub fn get(&self, side: usize) -> Option<[f64; 4]> {
        self.changes[..self.count].get(side).copied()
    }
}

impl Blended for Sides {
    fn blended(self, to: Self, by: f64) -> Self {
        let rects = std::array::from_fn(|at| self.rects[at].blended(to.rects[at], by));
        Self { rects, count: to.count }
    }
}

#[derive(Clone, Debug)]
pub(super) struct MovingSides {
    track: Track<Sides>,
    insets: [f64; 4],
    pub shown: Option<Sides>,
}

impl MovingSides {
    pub fn new(sides: [f64; 4], size: [f64; 2]) -> Self {
        Self { track: Track::new(Sides::new(sides, size)), insets: sides, shown: None }
    }

    pub fn runs(&self) -> bool {
        self.track.runs()
    }

    pub fn starts(&self, now: f64) -> bool {
        self.track.start.as_deref().is_some_and(|(_, pace)| pace.start == now)
    }

    pub fn change(&self, start: f64, old: [f64; 2], now: f64, new: [f64; 2]) -> SlidSides {
        let rests = |time| self.track.start.as_deref().is_none_or(|(_, pace)| pace.is_over(time, 0.));
        let [before, after] = [(start, old), (now, new)].map(|(time, size)| {
            if rests(time) { Sides::resting(self.insets, size) } else { self.track.value(time) }
        });
        SlidSides { rests: rests(now), ..SlidSides::between(before, old, after, new) }
    }

    pub fn drawn(&self, size: [f64; 2]) -> Sides {
        self.shown.unwrap_or_else(|| Sides::resting(self.insets, size))
    }

    pub fn move_on(&mut self, by: f64) {
        self.track.move_on(by);
    }

    pub fn look(&mut self, now: f64) {
        self.shown = self.runs().then(|| self.track.value(now));
    }

    pub fn aim(&mut self, sides: [f64; 4], size: [f64; 2], pace: Option<Pace>, keeps: bool, now: f64, tail: f64) {
        self.insets = sides;
        let next = Sides::new(sides, size);
        let morphs = next.count == self.track.target.count;
        let shown = self.track.aim_after(next, pace.filter(|_| morphs), keeps && morphs, now, tail);
        self.shown = self.runs().then_some(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_move_from_where_they_were_and_jump_when_a_side_comes_or_goes() {
        let pace = Some(Pace::new(loom_motion::Curve::named("linear", 1., 0.), 1.));
        let mut sides = MovingSides::new([0., 0., 6., 4.], [80., 90.]);
        sides.aim([0., 0., 6., 4.], [200., 40.], pace, false, 1., 0.);
        sides.look(1.5);
        let bounds = Frame { x: 10., y: 20., width: 140., height: 65. };
        let drawn: Vec<_> = sides.shown.unwrap().inside(bounds).collect();
        assert_eq!(drawn, [
            Frame { x: 10., y: 79., width: 140., height: 6. },
            Frame { x: 10., y: 20., width: 4., height: 59. },
        ]);
        sides.aim([2., 0., 6., 4.], [200., 40.], pace, true, 1.5, 0.);
        assert!(!sides.runs() && sides.shown.is_none());
    }
}
