use super::{Stage, effects::Fields, timing::timing};
use crate::{hashing::Map, layout::page::PageLayout, values::Result};
use loom_motion::{Timing, TimingCurve};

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

struct Run {
    start: f64,
    duration: f64,
    curve: TimingCurve,
}

#[derive(Default)]
struct Track {
    spec: Option<Spec>,
    played: f64,
    run: Option<Run>,
    shown: Option<TextRoll>,
}

impl Track {
    fn at(&mut self, now: f64, media_offset: f64) -> Option<TextRoll> {
        let Some(spec) = self.spec.as_ref().filter(|spec| !spec.pending && spec.at > 0.) else {
            self.run = None;
            let pending = self.spec.as_ref().filter(|spec| spec.pending)?;
            return Some(TextRoll { turns: pending.turns, at: None, progress: 0. });
        };
        if spec.at != self.played {
            self.played = spec.at;
            let start = spec.at + spec.delay;
            self.run = (start + spec.duration > now + media_offset).then(|| Run {
                start: start - media_offset,
                duration: spec.duration,
                curve: TimingCurve::new(spec.curve.control_points()),
            });
        }
        let run = self.run.as_ref().filter(|run| now < run.start + run.duration)?;
        let progress = if now < run.start { 0. } else { run.curve.value((now - run.start) / run.duration) };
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
            self.tracks.entry(element).or_default().spec = spec.cloned();
        } else if let Some(track) = self.tracks.get_mut(&element) {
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
            }
        }
    }

    pub(super) fn tick(&mut self, stage: Stage) -> bool {
        let mut changed = false;
        self.moving = false;
        for track in self.tracks.values_mut() {
            let shown = track.at(stage.time, stage.media_offset);
            changed |= shown != track.shown;
            self.moving |= shown.is_some_and(|roll| roll.at.is_some());
            track.shown = shown;
        }
        changed
    }
}

impl PageLayout {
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
            let changed = rolls.tick(Stage { media_offset, ..Stage::at(now) });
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
        assert!(!rolls.tick(Stage::at(1.6)) && !rolls.moving);
    }

    #[test]
    fn a_roll_goes_on_from_where_its_clock_is_moved_to() {
        let mut rolls = TextRolls::default();
        for element in [3, 4] {
            rolls.update(element, Some(&spec(10., 0., false)));
        }
        let mut progress = |now: f64, by: f64| {
            rolls.move_on(by, |element| element == 3);
            rolls.tick(Stage::at(now));
            [3, 4].map(|element| rolls.tracks[&element].shown.map(|roll| roll.progress))
        };
        assert_eq!(progress(10.5, 0.), [Some(0.25), Some(0.25)]);
        assert_eq!(progress(10.5, 1.), [Some(0.75), Some(0.25)]);
        assert_eq!(progress(11., 0.), [None, Some(0.5)]);
        assert_eq!(progress(11., -0.5), [Some(0.75), Some(0.5)]);
    }
}
