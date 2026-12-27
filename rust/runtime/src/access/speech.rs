use super::{actions::holds, key, time_fields::word};
use crate::session::Session;
use crate::values::Result;
use std::collections::VecDeque;

const MOST_LINES: usize = 8;
const LINE_NUMBERS: u32 = 1000;
const DELAY: f64 = 0.25;
const STAYS: f64 = 2.;

struct Line {
    part: u32,
    text: String,
    ends: Option<f64>,
}

#[derive(Default)]
pub struct Announcements {
    lines: VecDeque<Line>,
    last: u32,
}

impl Announcements {
    pub fn add(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.last = self.last % LINE_NUMBERS + 1;
        if self.lines.len() == MOST_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(Line { part: u32::MAX - self.last, text: text.into(), ends: None });
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    pub fn lines_at(&mut self, time: f64) -> impl Iterator<Item = (u32, &str)> {
        self.lines.retain(|line| line.ends.is_none_or(|end| time < end));
        for line in &mut self.lines {
            line.ends = Some(line.ends.map_or(time + STAYS, |end| end.min(time + STAYS)));
        }
        self.lines.iter().map(|line| (line.part, line.text.as_str()))
    }

    pub fn next(&self) -> Option<f64> {
        self.lines.iter().filter_map(|line| line.ends).min_by(f64::total_cmp)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusyWord {
    Loading,
    Done,
}

impl BusyWord {
    pub fn name(self) -> &'static str {
        match self {
            Self::Loading => "Loading",
            Self::Done => "Done",
        }
    }
}

#[derive(Default)]
pub struct BusySpeech {
    is_busy: bool,
    is_spoken: bool,
    starts: Option<f64>,
    ends: Option<f64>,
    word: Option<BusyWord>,
    frame: Option<u32>,
}

impl BusySpeech {
    pub fn word(&self) -> Option<BusyWord> {
        self.word
    }

    pub fn next(&self) -> Option<f64> {
        self.starts.into_iter().chain(self.ends).min_by(f64::total_cmp)
    }

    pub fn follow(&mut self, frame: u32) {
        if self.frame.is_some_and(|last| frame.wrapping_sub(last) > 1) {
            *self = Self::default();
        }
        self.frame = Some(frame);
    }

    pub fn update(&mut self, is_busy: bool, is_covered: bool, time: f64) {
        if self.is_busy != is_busy {
            self.is_busy = is_busy;
            self.starts = is_busy.then_some(time + DELAY);
            if !is_busy && std::mem::take(&mut self.is_spoken) {
                self.word = (!is_covered).then_some(BusyWord::Done);
                self.ends = (!is_covered).then_some(time + STAYS);
            }
        }
        if self.starts.is_some_and(|start| start <= time) {
            self.is_spoken = true;
            (self.word, self.starts, self.ends) = (Some(BusyWord::Loading), None, None);
        }
        if self.ends.is_some_and(|end| end <= time) {
            (self.word, self.ends) = (None, None);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speech {
    pub lines: Vec<(u32, String)>,
    pub next: Option<f64>,
}

#[derive(Default)]
pub(crate) struct PageSpeech {
    pub said: Announcements,
    busy: BusySpeech,
    can_wait: Option<bool>,
    is_busy: Option<(u64, bool)>,
}

impl PageSpeech {
    fn can_wait(&mut self, session: &Session<'_>) -> bool {
        *self.can_wait.get_or_insert_with(|| session.document().tree.properties.iter().any(|property| property.key == key::BUSY))
    }

    pub fn is_busy(&mut self, session: &Session<'_>) -> Result<bool> {
        if !self.can_wait(session) {
            return Ok(false);
        }
        if let Some((revision, is_busy)) = self.is_busy
            && revision == session.revision()
        {
            return Ok(is_busy);
        }
        let is_busy = shows_busy(session)?;
        self.is_busy = Some((session.revision(), is_busy));
        Ok(is_busy)
    }

    pub fn told(&mut self, session: &Session<'_>, frame: u32, time: f64, is_covered: bool) -> Result<Speech> {
        let mut lines = Vec::new();
        if self.can_wait(session) {
            let is_busy = self.is_busy(session)?;
            self.busy.follow(frame);
            self.busy.update(is_busy, is_covered, time);
            lines.extend(self.busy.word().map(|said| (u32::MAX, word(session, said.name()))));
        }
        lines.extend(self.said.lines_at(time).map(|(part, text)| (part, text.to_owned())));
        let next = self.busy.next().into_iter().chain(self.said.next()).min_by(f64::total_cmp);
        Ok(Speech { lines, next })
    }
}

fn shows_busy(session: &Session<'_>) -> Result<bool> {
    let instances = session.instances();
    'busy: for instance in 0..instances.len() as u32 {
        if !holds(session, instance, key::BUSY)? {
            continue;
        }
        let mut at = Some(instance);
        while let Some(instance) = at {
            if holds(session, instance, key::HIDDEN)? {
                continue 'busy;
            }
            at = instances[instance as usize].parent;
        }
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_announcement_is_told_for_two_seconds_and_only_the_newest_are_kept() {
        let mut told = Announcements::default();
        let at = |told: &mut Announcements, time: f64| -> Vec<(u32, String)> {
            told.lines_at(time).map(|(part, text)| (part, text.to_owned())).collect()
        };
        assert_eq!((at(&mut told, 0.), told.next()), (vec![], None));
        told.add("");
        told.add("Ann");
        let first = at(&mut told, 5.);
        assert_eq!((first.len(), first[0].1.as_str(), told.next()), (1, "Ann", Some(7.)));
        told.add("Ann");
        let both = at(&mut told, 6.);
        assert_eq!((both.len(), &both[0], told.next()), (2, &first[0], Some(7.)));
        assert_ne!(both[0].0, both[1].0);
        assert_eq!([7., 8.].map(|time| at(&mut told, time).len()), [1, 0]);
        (0..20).for_each(|i| told.add(&i.to_string()));
        assert_eq!(at(&mut told, 9.).into_iter().map(|line| line.1).collect::<Vec<_>>(), (12..20).map(|i| i.to_string()).collect::<Vec<_>>());
        told.clear();
        assert_eq!((at(&mut told, 9.), told.next()), (vec![], None));
    }

    #[test]
    fn only_a_wait_that_lasts_is_told_and_then_its_end() {
        let mut busy = BusySpeech::default();
        let mut told = |steps: &[(bool, bool, f64)]| -> Vec<_> {
            steps.iter().map(|&(is_busy, is_covered, time)| {
                busy.update(is_busy, is_covered, time);
                (busy.word(), busy.next())
            }).collect()
        };
        let (loading, done) = (Some(BusyWord::Loading), Some(BusyWord::Done));
        assert_eq!(told(&[(false, false, 0.), (true, false, 1.), (true, false, 1.2), (false, false, 1.24)]), [(None, None), (None, Some(1.25)), (None, Some(1.25)), (None, None)]);
        assert_eq!(told(&[(true, false, 2.), (true, false, 2.25), (true, false, 9.)]), [(None, Some(2.25)), (loading, None), (loading, None)]);
        assert_eq!(told(&[(false, false, 10.), (true, false, 11.), (true, false, 11.25)]), [(done, Some(12.)), (done, Some(11.25)), (loading, None)]);
        assert_eq!(told(&[(false, true, 12.), (true, false, 13.), (true, false, 14.), (false, false, 15.), (false, false, 17.)]), [(None, None), (None, Some(13.25)), (loading, None), (done, Some(17.)), (None, None)]);
    }

    #[test]
    fn a_page_that_was_away_begins_anew() {
        let mut busy = BusySpeech::default();
        for (frame, word) in [(u32::MAX - 1, None), (u32::MAX, Some(BusyWord::Loading)), (0, Some(BusyWord::Loading)), (2, None)] {
            busy.follow(frame);
            busy.update(true, false, if frame == u32::MAX - 1 { 0. } else { 1. });
            assert_eq!(busy.word(), word, "{frame}");
        }
    }
}
