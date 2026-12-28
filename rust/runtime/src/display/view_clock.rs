use super::motion::FRAME;
use super::timing::MotionLimits;
use crate::hashing::Map;
use crate::layout::page::PageLayout;
use crate::layout::tree::{NIL, Tree};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewTiming {
    pub speed: f64,
    pub begin: f64,
}

impl Default for ViewTiming {
    fn default() -> Self {
        Self { speed: 1., begin: 0. }
    }
}

impl ViewTiming {
    pub fn limited(self, limits: &MotionLimits) -> Self {
        Self { speed: self.speed.clamp(0., 100.), begin: self.begin.max(0.).min(limits.duration) }
    }
}

#[derive(Clone, Copy, Debug)]
struct ViewClock {
    timing: ViewTiming,
    local: f64,
    anchor: f64,
    hold: f64,
    paint: u32,
}

impl ViewClock {
    fn new(timing: ViewTiming, time: f64, paint: u32) -> Self {
        Self { timing, local: time, anchor: time, hold: timing.begin, paint }
    }

    fn time(&self, time: f64) -> f64 {
        let passed = time - self.anchor;
        self.local + if passed <= 0. { passed } else { (passed - self.hold).max(0.) } * self.timing.speed
    }

    fn follow(&mut self, timing: ViewTiming, time: f64) -> bool {
        if timing == self.timing {
            return false;
        }
        self.local = self.time(time);
        self.hold = if timing.begin == self.timing.begin {
            (self.hold - (time - self.anchor).max(0.)).max(0.)
        } else {
            timing.begin
        };
        (self.anchor, self.timing) = (time, timing);
        true
    }
}

fn up(tree: &Tree, e: u32) -> impl Iterator<Item = u32> + '_ {
    std::iter::successors(Some(e), |&at| Some(tree.n(at).parent).filter(|&parent| parent != NIL))
}

#[derive(Default)]
pub(crate) struct ViewClocks(Map<u32, ViewClock>);

impl ViewClocks {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn holds(&self, e: u32) -> bool {
        !self.0.is_empty() && self.0.contains_key(&e)
    }

    pub fn begin(&mut self, paint: u32, tree: &Tree, unseen: impl Iterator<Item = u32>) {
        if self.0.values().all(|clock| clock.paint == paint) {
            return;
        }
        for e in unseen {
            for at in up(tree, e) {
                if let Some(clock) = self.0.get_mut(&at) {
                    clock.paint = paint;
                }
            }
        }
        self.0.retain(|_, clock| clock.paint == paint);
    }

    pub fn forget(&mut self, e: u32) {
        if !self.0.is_empty() {
            self.0.remove(&e);
        }
    }

    #[inline]
    pub fn local(&self, tree: &Tree, e: u32, time: f64) -> f64 {
        if self.0.is_empty() { time } else { self.inner(tree, e, time) }
    }

    #[cold]
    fn inner(&self, tree: &Tree, e: u32, time: f64) -> f64 {
        if e == NIL {
            return time;
        }
        let outer = self.inner(tree, tree.n(e).parent, time);
        self.0.get(&e).map_or(outer, |clock| clock.time(outer))
    }

    #[inline]
    pub fn above(&self, tree: &Tree, e: u32) -> bool {
        !self.0.is_empty() && self.is_under_one(tree, e)
    }

    #[cold]
    fn is_under_one(&self, tree: &Tree, e: u32) -> bool {
        up(tree, e).any(|at| self.0.contains_key(&at))
    }

    pub fn between(&self, tree: &Tree, inner: u32, e: u32) -> bool {
        !self.0.is_empty() && (self.0.contains_key(&e) || up(tree, inner).take_while(|&at| at != e).any(|at| self.0.contains_key(&at)))
    }

    pub fn leap(&mut self, tree: &Tree, e: u32, by: f64) {
        if let Some(clock) = self.0.get_mut(&e) {
            clock.local += by;
            return;
        }
        let inside = |inner: u32| up(tree, inner).skip(1).find(|&at| at == e || self.0.contains_key(&at)) == Some(e);
        let next: Vec<_> = self.0.keys().copied().filter(|&inner| inside(inner)).collect();
        for inner in next {
            self.0.get_mut(&inner).unwrap().anchor -= by;
        }
    }

    pub fn stands(&self, tree: &Tree, e: u32) -> bool {
        !self.0.is_empty()
            && up(tree, e).any(|at| self.0.get(&at).is_some_and(|clock| clock.timing.speed <= 0.))
    }
}

impl ViewClocks {
    pub(super) fn paced(&self, tree: &Tree, e: u32, wake: Option<f64>) -> Option<f64> {
        if self.above(tree, e) { wake.filter(|_| !self.stands(tree, e)).map(|_| FRAME) } else { wake }
    }
}

impl PageLayout {
    pub(super) fn follow_timing(&mut self, e: u32) {
        let timing = self.effects.get(&e).and_then(|effects| effects.timing());
        let Some(timing) = timing.or_else(|| self.movers.clocks.holds(e).then(ViewTiming::default)) else { return };
        let Some(time) = self.movers.time else { return };
        let (tree, limits) = (&self.layout.tree, &self.limits);
        let (now, paint) = (self.movers.clocks.local(tree, tree.n(e).parent, time), self.movers.paint);
        let timing = timing.limited(limits);
        let clock = self.movers.clocks.0.entry(e).or_insert_with(|| ViewClock::new(timing, now, paint));
        clock.paint = paint;
        if clock.follow(timing, now) {
            self.text_paths.stir(&self.movers.clocks, tree);
            self.text_rolls.stir(&self.movers.clocks, tree);
        }
    }

    pub(super) fn clocked(&self, e: u32) -> Option<f64> {
        self.movers.time.map(|time| self.movers.clocks.local(&self.layout.tree, e, time))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_goes_on_from_where_it_is_when_its_timing_changes() {
        let half = ViewTiming { speed: 0.5, ..Default::default() };
        let mut clock = ViewClock::new(half, 10., 0);
        assert_eq!([9., 10., 12.].map(|t| clock.time(t)), [9.5, 10., 11.]);
        clock.follow(ViewTiming { speed: 2., begin: 0. }, 12.);
        assert_eq!([12., 13.].map(|t| clock.time(t)), [11., 13.]);
        clock.follow(ViewTiming { speed: 0., begin: 0. }, 13.);
        assert_eq!(clock.time(50.), 13.);
    }

    #[test]
    fn a_begin_time_holds_the_clock_and_keeps_what_is_left_of_the_hold() {
        let mut clock = ViewClock::new(ViewTiming { begin: 2., ..Default::default() }, 10., 0);
        assert_eq!([11., 12., 13.].map(|t| clock.time(t)), [10., 10., 11.]);
        clock.follow(ViewTiming { speed: 2., begin: 2. }, 11.);
        assert_eq!([12., 13.].map(|t| clock.time(t)), [10., 12.]);
        clock.follow(ViewTiming { speed: 2., begin: 1. }, 13.);
        assert_eq!([14., 15.].map(|t| clock.time(t)), [12., 14.]);
    }

    #[test]
    fn a_leap_shortens_the_hold_of_a_clock_inside_and_moves_a_clock_of_its_own() {
        let mut tree = Tree::default();
        let [outer, inner] = [0; 2].map(|_| tree.create(crate::layout::tree::Kind::ZStack, Default::default()));
        tree.set_children(outer, &[inner]);
        let mut clocks = ViewClocks::default();
        clocks.0.insert(inner, ViewClock::new(ViewTiming { begin: 2., speed: 2. }, 10., 0));
        clocks.leap(&tree, outer, 0.5);
        assert_eq!([11., 11.5, 12.].map(|t| clocks.local(&tree, inner, t)), [10., 10., 11.]);
        clocks.leap(&tree, inner, 3.);
        assert_eq!(clocks.local(&tree, inner, 12.), 14.);
    }
}
