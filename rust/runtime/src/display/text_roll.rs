use super::{Loop, LoopPart, Stage, finite::Tracks, effects::Fields, timing::timing, view_clock::ViewClocks};
use crate::{hashing::Map, layout::{page::PageLayout, tree::Tree}, values::Result};
use loom_motion::{ContentPose, RollingDigit, Timing, TimingCurve};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spec {
    pending: bool,
    at: f64,
    duration: f64,
    delay: f64,
    turns: u32,
    curve: Timing,
}

impl Spec {
    pub(super) fn read(fields: &Fields<'_>) -> Result<Self> {
        let known = |name| Ok(fields.input(name)?.double().filter(|v| v.is_finite()));
        let number = |name, usual: f64, most| known(name).map(|v| v.unwrap_or(usual).clamp(0., most));
        Ok(Self {
            pending: fields.input("pending")?.truthy(),
            at: number("at", 0., f64::MAX)?,
            duration: number("duration", 0.42, 10.)?,
            delay: number("delay", 0., 10.)?,
            turns: number("turns", 2., 5.)? as u32,
            curve: fields
                .find("curve")?
                .and_then(|curve| timing(fields.values, curve))
                .unwrap_or(Timing::Bezier([0.25, 0., 0.2, 1.])),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRoll {
    pub turns: u32,
    pub at: Option<f64>,
    pub progress: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct RollTiming {
    pub start: f64,
    duration: f64,
    curve: [f64; 4],
}

impl RollTiming {
    fn positions(self, steps: u32) -> Vec<(f64, f64)> {
        if steps == 0 { return Vec::new(); }
        let last = f64::from(steps);
        let [a, b, c, d] = self.curve;
        let inverse = TimingCurve::new([b, a, d, c]);
        let mut keys: Vec<_> = (0..=steps).map(|step| {
            let position = f64::from(step);
            (inverse.value(position / last), position)
        }).collect();
        if a != b || c != d {
            let mut samples = Tracks::default();
            let curve = TimingCurve::new(self.curve);
            samples.scalar(0, 0., 1., 255., |time| curve.value(time) * last);
            keys.extend(samples.rows[1..].iter().map(|row| (row[1], row[2])));
            keys.sort_by(|a, b| a.0.total_cmp(&b.0));
            keys.dedup_by(|a, b| a.0 == b.0);
        }
        keys
    }

    pub fn layers(self, digit: RollingDigit, transform: impl Fn(ContentPose) -> [f64; 4]) -> Vec<Loop> {
        if digit.steps == 0 || digit.steps > 59 { return Vec::new(); }
        let keys = self.positions(digit.steps);
        (0..=digit.steps).map(|step| {
            let first = keys.partition_point(|&(_, pos)| pos < f64::from(step) - 1.);
            let end = keys.partition_point(|&(_, pos)| pos <= f64::from(step) + 1.);
            let before = (first > 0).then_some(keys[0]);
            let after = (end < keys.len()).then_some(keys[keys.len() - 1]);
            let count = end - first + usize::from(first > 0) + usize::from(end < keys.len());
            let mut tracks = Tracks { end: self.start + self.duration, ..Tracks::default() };
            let stride = count + 1;
            tracks.rows.resize(4 * stride, [0.; 7]);
            for (i, path) in [0., 1., 5., 6.].into_iter().enumerate() {
                tracks.rows[i * stride] = [7., path, count as f64, self.start, self.duration, 0., 1.];
            }
            let frames = before.into_iter().chain(keys[first..end].iter().copied()).chain(after);
            for (j, (time, position)) in frames.enumerate() {
                let values = transform(RollingDigit::pose(step, position));
                for (i, value) in values.into_iter().enumerate() {
                    tracks.rows[i * stride + j + 1] = [8., time, value, 0., 0., 1., 1.];
                }
            }
            tracks.play(LoopPart::Turn)
        }).collect()
    }
}

struct Run {
    start: f64,
    timing: RollTiming,
}

#[derive(Default)]
struct Track {
    spec: Option<Spec>,
    played: f64,
    run: Option<Run>,
    shown: Option<TextRoll>,
    native: bool,
}

impl Track {
    fn at(&mut self, now: f64, media_offset: f64, local: impl Fn(f64) -> f64) -> Option<TextRoll> {
        let Some(spec) = self.spec.as_ref().filter(|spec| !spec.pending && spec.at > 0.) else {
            self.native = false;
            self.run = None;
            let pending = self.spec.as_ref().filter(|spec| spec.pending)?;
            return Some(TextRoll { turns: pending.turns, at: None, progress: 0. });
        };
        if spec.at != self.played {
            self.native = false;
            self.played = spec.at;
            let start = spec.at + spec.delay;
            self.run = (start + spec.duration > now + media_offset).then(|| Run {
                start: local(start - media_offset),
                timing: RollTiming { start, duration: spec.duration, curve: spec.curve.control_points() },
            });
        }
        let now = local(now);
        let run = self.run.as_ref().filter(|run| now < run.start + run.timing.duration)?;
        if self.native { return self.shown; }
        let progress = if now < run.start { 0. } else { TimingCurve::new(run.timing.curve).value((now - run.start) / run.timing.duration) };
        Some(TextRoll { turns: spec.turns, at: Some(spec.at), progress })
    }
}

#[derive(Default)]
pub(crate) struct TextRolls {
    tracks: Map<u32, Track>,
    pub(super) moving: bool,
}

impl TextRolls {
    pub(crate) fn update(&mut self, element: u32, spec: Option<&Spec>) {
        if spec.is_some() {
            let track = self.tracks.entry(element).or_default();
            if track.spec.as_ref() != spec { track.native = false; }
            track.spec = spec.cloned();
        } else if !self.tracks.is_empty() && let Some(track) = self.tracks.get_mut(&element) {
            track.spec = None;
        }
    }

    pub(crate) fn forget(&mut self, element: u32) {
        if !self.tracks.is_empty() {
            self.tracks.remove(&element);
        }
    }

    pub(super) fn move_on(&mut self, by: f64, moves: impl Fn(u32) -> bool) {
        for (&e, track) in &mut self.tracks {
            if let Some(run) = track.run.as_mut().filter(|_| moves(e)) {
                run.start -= by;
                run.timing.start -= by;
                track.native = false;
            }
        }
    }

    pub(super) fn tick(&mut self, stage: Stage, clocks: &ViewClocks, tree: &Tree) -> bool {
        let mut changed = false;
        for (&element, track) in &mut self.tracks {
            if track.native && clocks.above(tree, element) { track.native = false; }
            let shown = track.at(stage.time, stage.media_offset, |time| clocks.local(tree, element, time));
            changed |= shown != track.shown;
            track.shown = shown;
        }
        self.stir(clocks, tree);
        changed
    }

    pub(super) fn stir(&mut self, clocks: &ViewClocks, tree: &Tree) {
        self.moving = self.tracks.iter().any(|(&e, track)| {
            !track.native && track.shown.is_some_and(|roll| roll.at.is_some()) && !clocks.stands(tree, e)
        });
    }

    pub(super) fn cleanup(&self, clocks: &ViewClocks, tree: &Tree) -> Option<f64> {
        self.tracks.iter().filter_map(|(&e, track)| {
            track.shown?.at?;
            if clocks.above(tree, e) { return None; }
            let run = track.run.as_ref()?;
            Some(run.start + run.timing.duration)
        }).reduce(f64::min)
    }
}

impl PageLayout {
    pub(crate) fn presented_rolls(&mut self, elements: &[u32]) {
        if self.text_rolls.tracks.is_empty() { return; }
        for (&element, track) in &mut self.text_rolls.tracks {
            track.native = elements.contains(&element);
        }
        self.text_rolls.stir(&self.movers.clocks, &self.layout.tree);
    }

    pub fn roll_timing(&self, element: u32) -> Option<RollTiming> {
        if !self.native_loops || self.movers.clocks.above(&self.layout.tree, element) { return None; }
        let track = self.text_rolls.tracks.get(&element)?;
        track.shown?.at?;
        let timing = track.run.as_ref()?.timing;
        (timing.duration > 0. && timing.curve.iter().all(|v| (0.0..=1.0).contains(v))).then_some(timing)
    }

    pub fn text_roll(&self, element: u32) -> Option<TextRoll> {
        self.text_rolls.tracks.get(&element)?.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(at: f64, delay: f64, pending: bool) -> Spec {
        Spec { pending, at, duration: 2., delay, turns: 2, curve: Timing::LINEAR }
    }

    #[test]
    fn a_roll_waits_for_its_delay_and_plays_each_start_once() {
        let mut rolls = TextRolls::default();
        let mut shown = |spec: Option<Spec>, now: f64, media_offset: f64| {
            rolls.update(3, spec.as_ref());
            let changed = rolls.tick(Stage { media_offset, ..Stage::at(now) }, &ViewClocks::default(), &Tree::default());
            (rolls.tracks[&3].shown.map(|roll| (roll.at, roll.progress)), changed, rolls.moving)
        };
        let first = Some(spec(10., 1., false));
        assert_eq!(shown(first.clone(), 10., 0.), (Some((Some(10.), 0.)), true, true));
        assert_eq!(shown(first.clone(), 11., 0.), (Some((Some(10.), 0.)), false, true));
        assert_eq!(shown(first.clone(), 11.5, 0.), (Some((Some(10.), 0.25)), true, true));
        assert_eq!(shown(first.clone(), 13., 0.), (None, true, false));
        assert_eq!(shown(Some(spec(10., 0., true)), 13., 0.), (Some((None, 0.)), true, false));
        assert_eq!(shown(first.clone(), 11.5, 0.), (None, true, false));
        assert_eq!(shown(Some(spec(14., 0., false)), 15., 0.), (Some((Some(14.), 0.5)), true, true));
        assert_eq!(shown(None, 15., 0.), (None, true, false));
        assert_eq!(shown(Some(spec(14., 0., false)), 15., 0.), (None, false, false));
        assert_eq!(shown(Some(spec(5., 0., false)), 15., 0.), (None, false, false));
        assert_eq!(shown(Some(spec(0., 0., false)), 15., 0.), (None, false, false));
        assert_eq!(shown(Some(spec(100., 0., false)), 1.5, 99.), (Some((Some(100.), 0.25)), true, true));
        rolls.forget(3);
        assert!(!rolls.tick(Stage::at(1.6), &ViewClocks::default(), &Tree::default()) && !rolls.moving);
    }

    #[test]
    fn a_roll_goes_on_from_where_its_clock_is_moved_to() {
        let mut rolls = TextRolls::default();
        for element in [3, 4] {
            rolls.update(element, Some(&spec(10., 0., false)));
        }
        let mut progress = |now: f64, by: f64| {
            rolls.move_on(by, |element| element == 3);
            rolls.tick(Stage::at(now), &ViewClocks::default(), &Tree::default());
            [3, 4].map(|element| rolls.tracks[&element].shown.map(|roll| roll.progress))
        };
        assert_eq!(progress(10.5, 0.), [Some(0.25), Some(0.25)]);
        assert_eq!(progress(10.5, 1.), [Some(0.75), Some(0.25)]);
        assert_eq!(progress(11., 0.), [None, Some(0.5)]);
        assert_eq!(progress(11., -0.5), [Some(0.75), Some(0.5)]);
    }

    #[test]
    fn prepared_roll_follows_each_step_of_the_eased_digit() {
        let timing = RollTiming { start: 3., duration: 0.5, curve: [0.25, 0., 0.2, 1.] };
        let digit = RollingDigit { byte: 0, steps: 59 };
        let layers = timing.layers(digit, |p| [p.opacity, p.scale, 0., p.offset]);
        assert_eq!(layers.len(), 60);
        for (step, layer) in layers.iter().enumerate() {
            let rows = layer.rows(LoopPart::Turn);
            let opacity = &rows[1..=rows[0][2] as usize];
            assert_eq!(opacity[0][1], 0.);
            assert_eq!(opacity.last().unwrap()[1], 1.);
            assert!(opacity.windows(2).all(|w| w[0][1] < w[1][1]));
            for i in 1..997 {
                let t = f64::from(i) / 997.;
                let pos = TimingCurve::new(timing.curve).value(t) * f64::from(digit.steps);
                let right = opacity.partition_point(|key| key[1] < t);
                let (a, b) = (opacity[right - 1], opacity[right]);
                let value = a[2] + (b[2] - a[2]) * ((t - a[1]) / (b[1] - a[1]));
                assert!((value - RollingDigit::pose(step as u32, pos).opacity).abs() < 0.001);
            }
        }
    }
}
