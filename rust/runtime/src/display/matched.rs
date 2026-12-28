use super::motion::{Lengths, Pace, Radii, Track};
use super::{Affine, Grid, Stage};
use crate::{hashing::Map, layout::box_model::Size, model::Frame};
use loom_motion::{
    Curve, Rect,
    layer_motion::{MatchedPlace, MatchedViews},
};
use std::sync::Arc;

struct Travel {
    center: Track<[f64; 2]>,
    size: Track<Lengths<2>>,
    radii: Option<Radii>,
    began: f64,
    curve: Curve,
}

fn spread(Frame { x, y, width, height }: Frame) -> ([f64; 2], Lengths<2>) {
    ([x + width / 2., y + height / 2.], Lengths([width, height]))
}

impl Travel {
    fn new(from: Frame, to: Frame, radii: Option<Radii>, curve: Curve, began: f64) -> Self {
        let ((from, old), (to, new)) = (spread(from), spread(to));
        Self {
            center: Track::departing(from, to, curve, began),
            size: Track::departing(old, new, curve, began),
            radii,
            began,
            curve,
        }
    }

    fn displacement(&self, now: f64) -> [f64; 2] {
        let point = self.center.value(now);
        std::array::from_fn(|i| point[i] - self.center.target()[i])
    }

    fn runs(&mut self, now: f64) -> bool {
        let moves = self.center.settle(now) | self.size.settle(now);
        moves || now - self.began < self.curve.playing_duration()
    }

    fn aim(&mut self, to: Frame, curve: Option<Curve>, now: f64) -> Frame {
        let pace = curve.map(|curve| Pace::new(curve, now));
        let (center, size) = spread(to);
        let [x, y] = self.center.aim(center, pace, true, now);
        let Lengths([width, height]) = self.size.aim(size, pace, true, now);
        Frame { x: x - width / 2., y: y - height / 2., width, height }
    }
}

#[derive(Default)]
pub(crate) struct Matches {
    pub(super) matches_views: bool,
    pub(super) hosted: bool,
    pub(crate) time: f64,
    ids: Map<u32, Arc<str>>,
    shown: Map<u32, Frame>,
    radii: Map<u32, Radii>,
    left: MatchedViews,
    leaving: Vec<u32>,
    taken: Vec<(u32, u32)>,
    moving: Map<u32, Travel>,
    sampled: Map<u32, Affine>,
    clock: Option<(Size, Grid, f64)>,
}

impl Matches {
    pub fn set_matches_views(&mut self, matches_views: bool) {
        self.matches_views = matches_views;
    }

    pub fn name(&mut self, e: u32, id: &str) {
        if id.is_empty() && self.ids.is_empty() {
            return;
        }
        if self.ids.get(&e).map_or("", |old| old.as_ref()) == id {
            return;
        }
        if id.is_empty() {
            self.ids.remove(&e);
            self.forget(e);
        } else {
            self.ids.insert(e, id.into());
        }
    }

    fn native(&self, e: u32) -> Option<&Travel> {
        self.moving.get(&e).filter(|t| self.hosted && !t.size.runs())
    }

    pub(super) fn playback(&self, e: u32) -> Option<super::Loop> {
        let travel = self.native(e)?;
        let interval = travel.center.interval()?;
        let mut tracks = super::finite::Tracks { entrance: true, ..Default::default() };
        tracks.pose(interval, 1., |time| {
            let [x, y] = travel.displacement(time);
            [1., 1., x, y]
        });
        Some(tracks.play(super::LoopPart::Turn))
    }

    pub(super) fn needs_frames(&self) -> bool {
        self.moving.keys().any(|&e| self.native(e).is_none())
    }

    pub(super) fn cleanup(&self) -> Option<f64> {
        self.moving.keys().filter_map(|&e| {
            let t = self.native(e)?;
            Some(t.center.interval().map_or(t.began + t.curve.playing_duration(), |span| span[1]))
        }).reduce(f64::min)
    }

    pub(crate) fn projected(&self) -> impl Iterator<Item = (u32, [f64; 2])> + '_ {
        self.moving.keys().filter_map(|&e| Some((e, self.native(e)?.displacement(self.time))))
    }

    pub fn forget(&mut self, e: u32) {
        let mut shown = self.shown.remove(&e);
        if let (Some(frame), Some(t)) = (&mut shown, self.native(e)) {
            let [dx, dy] = t.displacement(self.time);
            frame.x += dx;
            frame.y += dy;
        }
        if !self.ids.is_empty() {
            if let (Some(id), Some(f)) = (self.ids.remove(&e), shown) {
                self.leaving.push(e);
                self.left.add_left(
                    &id,
                    u64::from(e),
                    MatchedPlace {
                        frame: Rect::new(f.x, f.y, f.width, f.height),
                        corner: 0.,
                        retiring: None,
                    },
                );
            }
        }
        if !self.moving.is_empty() {
            self.moving.remove(&e);
        }
        if !self.sampled.is_empty() {
            self.sampled.remove(&e);
        }
        if shown.is_none() && !self.radii.is_empty() {
            self.radii.remove(&e);
        }
    }

    pub fn begin(&mut self, stage: Stage, size: Size, grid: Grid) {
        self.time = stage.time;
        self.taken.clear();
        if stage.reduces_motion
            || stage.rests
            || self
                .clock
                .is_none_or(|(old, g, t)| old != size || g != grid || t > stage.time)
        {
            self.shown.clear();
            self.radii.clear();
            self.left.clear();
            self.leaving.clear();
            self.moving.clear();
            self.sampled.clear();
        }
        self.moving.retain(|e, travel| {
            if travel.runs(stage.time) {
                true
            } else {
                self.sampled.remove(e);
                false
            }
        });
        self.clock = (!stage.reduces_motion && !stage.rests).then_some((size, grid, stage.time));
    }

    pub fn end(&mut self) {
        for e in self.leaving.drain(..) {
            if !self.shown.contains_key(&e) {
                self.radii.remove(&e);
            }
        }
        self.left.clear();
    }
    pub fn taker(&self, e: u32) -> Option<u32> {
        self.taken.iter().find(|(old, _)| *old == e).map(|&(_, new)| new)
    }
    pub fn moving(&self) -> bool {
        !self.moving.is_empty()
    }
    #[inline(always)]
    pub fn named(&self, e: u32) -> bool {
        self.clock.is_some() && !self.ids.is_empty() && self.ids.contains_key(&e)
    }
    pub fn names(&self) -> impl Iterator<Item = u32> {
        self.ids.keys().copied()
    }
    pub(super) fn note(&mut self, e: u32, frame: Frame, radii: Radii) {
        if self.named(e) {
            self.shown.insert(e, frame);
            self.radii.insert(e, radii);
        }
    }
    pub(super) fn take_radii(&mut self, e: u32, rest: Radii) -> Option<Track<Radii>> {
        let travel = self.moving.get_mut(&e)?;
        Some(Track::departing(travel.radii.take()?, rest, travel.curve, travel.began))
    }
    pub fn watches(&self) -> bool {
        self.clock.is_some() && !self.ids.is_empty()
    }
    #[inline(always)]
    pub fn arriving_frame(&self, e: u32) -> Option<Frame> {
        if self.sampled.is_empty() {
            return None;
        }
        self.sampled.get(&e)?;
        if self.native(e).is_some() { return None; }
        self.shown.get(&e).copied()
    }

    pub(super) fn arriving_corners(&self, e: u32) -> Option<Radii> {
        self.arriving_frame(e)?;
        self.radii.get(&e).copied()
    }

    #[inline(always)]
    pub(super) fn has_transforms(&self) -> bool {
        !self.sampled.is_empty()
    }

    #[inline(always)]
    pub fn transform(&self, e: u32) -> Option<Affine> {
        if self.sampled.is_empty() {
            return None;
        }
        self.sampled.get(&e).copied()
    }

    pub fn sample(&mut self, e: u32, origin: [f64; 2], slack: [f64; 2], lean: [f64; 2], own: Frame, curve: Option<Curve>) -> bool {
        let frame = Frame { x: origin[0] + own.x, y: origin[1] + own.y, ..own };
        let Some((_, _, now)) = self.clock else {
            return false;
        };
        let Some(id) = self.ids.get(&e) else { return false };
        let mut arrives = false;
        if !self.shown.contains_key(&e)
            && let Some(curve) = curve
            && let Some(old) = self.left.take(id, |_| false)
        {
            arrives = true;
            let mut radii = None;
            let left = &self.left;
            if let Some(at) = self.leaving.iter().position(|&old| left.is_taken(u64::from(old))) {
                let old = self.leaving.swap_remove(at);
                radii = self.radii.remove(&old);
                self.taken.push((old, e));
            }
            let r = old.frame;
            let from = Frame {
                x: r.origin.x - lean[0],
                y: r.origin.y - lean[1],
                width: r.size.width,
                height: r.size.height,
            };
            let painted = Frame { x: frame.x + slack[0], y: frame.y + slack[1], ..frame };
            if painted != from || radii.is_some() {
                let from = Frame { x: from.x - origin[0] - slack[0], y: from.y - origin[1] - slack[1], ..from };
                self.moving.insert(e, Travel::new(from, own, radii, curve, now));
            }
        }
        let mut shown = frame;
        if let Some(travel) = self.moving.get_mut(&e) {
            let place = travel.aim(own, curve, now);
            if !travel.runs(now) {
                self.moving.remove(&e);
                self.sampled.remove(&e);
            } else {
                shown = Frame { x: origin[0] + place.x, y: origin[1] + place.y, ..place };
                self.sampled.insert(
                    e,
                    Affine::moved(-frame.x, -frame.y)
                        .then(Affine::scaled(
                            if frame.width > 0. { shown.width / frame.width } else { 1. },
                            if frame.height > 0. { shown.height / frame.height } else { 1. },
                        ))
                        .then(Affine::moved(shown.x, shown.y)),
                );
            }
        }
        self.shown.insert(e, shown);
        arrives
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arriving_view_moves_with_the_row_that_holds_it() {
        let mut matched = Matches::default();
        let size = Size { width: 400., height: 200. };
        let place = Frame { x: 20., y: 10., width: 36., height: 36. };
        let curve = Some(Curve::named("linear", 1., 0.));
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], place, curve);
        matched.end();
        matched.forget(1);
        matched.name(2, "pill");
        for (row, left) in [(60., 20.), (100., 60.)] {
            matched.begin(Stage::at(1.), size, Grid::default());
            matched.sample(2, [row - 20., 0.], [0.; 2], [0.; 2], place, curve);
            assert_eq!(matched.arriving_frame(2), Some(Frame { x: left, ..place }));
            matched.end();
        }
    }

    #[test]
    fn a_view_whose_place_changes_in_flight_goes_on_from_where_it_is() {
        let mut matched = Matches::default();
        let size = Size { width: 400., height: 200. };
        let place = |x| Frame { x, y: 10., width: 36., height: 36. };
        let curve = Some(Curve::named("linear", 1., 0.));
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], place(20.), curve);
        matched.end();
        matched.forget(1);
        matched.name(2, "pill");
        for (time, target, left) in
            [(1., 100., 0.), (1.5, 100., 50.), (1.5, 200., 50.), (2., 200., 125.), (2.25, 30., 162.5), (3., 30., 63.125)]
        {
            matched.begin(Stage::at(time), size, Grid::default());
            matched.sample(2, [0.; 2], [0.; 2], [20., 0.], place(target), curve);
            assert_eq!(matched.arriving_frame(2), Some(place(left)), "{time}");
            matched.end();
        }
        matched.begin(Stage::at(3.25), size, Grid::default());
        assert!(!matched.moving());
    }

    #[test]
    fn a_replacement_in_the_same_place_departs_from_the_corners_left() {
        let mut matched = Matches::default();
        let size = Size { width: 400., height: 200. };
        let place = Frame { x: 20., y: 10., width: 36., height: 36. };
        let curve = Some(Curve::named("linear", 1., 0.));
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], place, curve);
        let corners = |radius: f64| Radii { values: [radius; 4], smooth: false };
        matched.note(1, place, corners(18.));
        matched.end();
        assert!(matched.take_radii(1, corners(18.)).is_none());
        matched.forget(1);
        matched.name(1, "pill");
        matched.begin(Stage::at(1.), size, Grid::default());
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], place, curve);
        let mut radii = matched.take_radii(1, corners(10.)).unwrap();
        for (time, radius) in [(1., 18.), (1.5, 14.)] {
            matched.begin(Stage::at(time), size, Grid::default());
            matched.sample(1, [0.; 2], [0.; 2], [0.; 2], place, curve);
            assert_eq!(radii.value(time), corners(radius));
            matched.note(1, place, radii.value(time));
            assert_eq!(matched.arriving_corners(1), Some(corners(radius)));
            matched.end();
        }
        matched.begin(Stage::at(2.), size, Grid::default());
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], place, curve);
        assert_eq!(matched.arriving_corners(1), None);
        assert!(matched.take_radii(1, corners(10.)).is_none() && !radii.settle(2.));
    }

    #[test]
    fn interrupted_replacement_departs_from_the_visible_frame() {
        let mut matched = Matches::default();
        let size = Size {
            width: 400.,
            height: 200.,
        };
        let start = Frame {
            x: 20.,
            y: 10.,
            width: 10.,
            height: 10.,
        };
        let end = Frame {
            x: 140.,
            width: 30.,
            ..start
        };
        let curve = Some(Curve::named("linear", 1., 0.));
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], start, curve);
        matched.end();
        matched.forget(1);
        matched.name(2, "pill");
        matched.begin(Stage::at(1.), size, Grid::default());
        matched.sample(2, [0.; 2], [0.; 2], [0.; 2], end, curve);
        let bounds = |m: &Matches, e, f| m.transform(e).unwrap().bounds(f);
        assert_eq!(bounds(&matched, 2, end), start);
        matched.end();
        assert!(matched.taker(1) == Some(2) && matched.taker(2).is_none());
        matched.begin(Stage::at(1.5), size, Grid::default());
        matched.sample(2, [0.; 2], [0.; 2], [0.; 2], end, curve);
        let middle = bounds(&matched, 2, end);
        assert_eq!(
            middle,
            Frame {
                x: 80.,
                width: 20.,
                ..start
            }
        );
        assert_eq!(matched.arriving_frame(2), Some(middle));
        assert!(matched.taker(1).is_none());
        matched.name(2, "bar");
        matched.sample(2, [0.; 2], [0.; 2], [0.; 2], end, curve);
        assert_eq!(bounds(&matched, 2, end), middle);
        matched.forget(2);
        matched.name(3, "bar");
        matched.sample(3, [0.; 2], [0.; 2], [0.; 2], start, curve);
        assert_eq!(bounds(&matched, 3, start), middle);
        matched.end();
        matched.begin(Stage::at(3.), size, Grid::default());
        assert!(!matched.moving());
        assert!(matched.transform(3).is_none());
        assert!(matched.arriving_frame(3).is_none());
    }

    #[test]
    fn a_view_that_arrives_without_a_size_shrinks_from_the_place_left() {
        let size = Size { width: 400., height: 200. };
        let left = Frame { x: 20., y: 10., width: 40., height: 40. };
        let empty = Frame { x: 60., width: 0., ..left };
        let curve = Some(Curve::named("linear", 1., 0.));
        let mut matched = Matches::default();
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, [0.; 2], [0.; 2], [0.; 2], left, curve);
        matched.end();
        matched.forget(1);
        matched.name(2, "pill");
        for (time, x, width) in [(1., 20., 40.), (1.5, 40., 20.)] {
            matched.begin(Stage::at(time), size, Grid::default());
            matched.sample(2, [0.; 2], [0.; 2], [0.; 2], empty, curve);
            assert_eq!(matched.arriving_frame(2), Some(Frame { x, width, ..left }));
            assert_eq!(matched.transform(2).unwrap().bounds(empty).x, x);
            matched.end();
        }
        matched.begin(Stage::at(2.), size, Grid::default());
        matched.sample(2, [0.; 2], [0.; 2], [0.; 2], empty, curve);
        assert!(matched.arriving_frame(2).is_none());
    }
}
