use super::{Blended, Pace, Track};
use crate::model::Frame;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sides {
    rects: [[f64; 4]; 4],
    count: usize,
}

impl Sides {
    fn new([top, trailing, bottom, leading]: [f64; 4], [width, height]: [f64; 2]) -> Self {
        let middle = (height - top - bottom).max(0.);
        let mut sides = Self::default();
        for (size, rect) in [
            (top, [0., 0., width, top]),
            (bottom, [0., height - bottom, width, bottom]),
            (leading, [0., top, leading, middle]),
            (trailing, [width - trailing, top, trailing, middle]),
        ] {
            if size > 0. {
                sides.rects[sides.count] = rect;
                sides.count += 1;
            }
        }
        sides
    }

    pub fn inside(&self, bounds: Frame) -> impl Iterator<Item = Frame> + '_ {
        self.rects[..self.count].iter().filter_map(move |&[x, y, width, height]| {
            let (left, top) = (x.max(0.), y.max(0.));
            let (right, bottom) = ((x + width).min(bounds.width), (y + height).min(bounds.height));
            (right > left && bottom > top)
                .then(|| Frame { x: bounds.x + left, y: bounds.y + top, width: right - left, height: bottom - top })
        })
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
    pub shown: Option<Sides>,
}

impl MovingSides {
    pub fn new(sides: [f64; 4], size: [f64; 2]) -> Self {
        Self { track: Track::new(Sides::new(sides, size)), shown: None }
    }

    pub fn runs(&self) -> bool {
        self.track.runs()
    }

    pub fn move_on(&mut self, by: f64) {
        self.track.move_on(by);
    }

    pub fn look(&mut self, now: f64) {
        self.shown = self.runs().then(|| self.track.value(now));
    }

    pub fn aim(&mut self, sides: [f64; 4], size: [f64; 2], pace: Option<Pace>, keeps: bool, now: f64, tail: f64) {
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
