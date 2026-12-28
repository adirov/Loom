use std::{
    mem,
    time::{Duration, Instant},
};

pub const USUAL_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const SHORTEST_INTERVAL: Duration = Duration::from_millis(2);
const LONGEST_INTERVAL: Duration = Duration::from_millis(50);
const REMEMBERED: u128 = 8;
const PATIENCE: Duration = Duration::from_secs(1);
const WITHOUT_SIGNAL: u32 = 4;
const TOO_LATE: Duration = Duration::from_millis(3);

#[derive(Debug)]
pub struct Pacing {
    interval: Duration,
    is_told: bool,
    signal: Option<Instant>,
    asked: Option<Instant>,
    moved: Option<Instant>,
    worked: Option<Instant>,
    shown: Option<Instant>,
}

impl Default for Pacing {
    fn default() -> Self {
        Self { interval: USUAL_INTERVAL, is_told: false, signal: None, asked: None, moved: None, worked: None, shown: None }
    }
}

impl Pacing {
    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn ask(&mut self, now: Instant) -> bool {
        let is_new = self.asked.is_none_or(|asked| now.saturating_duration_since(asked) > PATIENCE);
        if is_new {
            self.asked = Some(now);
        }
        is_new
    }

    pub fn signal(&mut self, at: Instant) -> bool {
        let (last, asked) = (self.signal.replace(at), self.asked.take());
        let (Some(last), Some(asked)) = (last, asked) else { return false };
        let gap = at.saturating_duration_since(last);
        let is_next = asked < last + gap * 2 / 5;
        let is_other = gap.abs_diff(self.interval) > self.interval / 50;
        let is_change = !self.is_told && is_other && (is_next || gap < self.interval) && (SHORTEST_INTERVAL..=LONGEST_INTERVAL).contains(&gap);
        if is_change {
            self.interval = gap;
        }
        is_change
    }

    pub fn told(&mut self, interval: Duration) -> bool {
        self.is_told = true;
        mem::replace(&mut self.interval, interval) != interval
    }

    pub fn moved(&mut self, now: Instant) {
        self.moved = Some(now);
    }

    pub fn left(&mut self) {
        self.moved = None;
    }

    pub fn worked(&mut self, now: Instant) {
        self.worked = Some(now);
    }

    fn refresh(&self, now: Instant) -> Option<Instant> {
        let signal = self.signal?;
        let refreshes = now.saturating_duration_since(signal).as_nanos() / self.interval.as_nanos();
        (refreshes < REMEMBERED).then(|| signal + self.interval * refreshes as u32)
    }

    fn start(&self, refresh: Instant) -> Instant {
        let awaits_move = self.moved.is_some_and(|moved| moved < refresh && refresh - moved < self.interval * 2);
        if awaits_move { refresh + self.interval / 4 } else { refresh }
    }

    fn plan(&self, now: Instant) -> Option<(Instant, Instant)> {
        let refresh = self.refresh(now);
        let start = refresh.map_or(now, |refresh| self.start(refresh));
        let refresh = refresh.unwrap_or(now);
        self.shown.is_none_or(|shown| refresh >= shown + self.interval * 3 / 4).then_some((refresh, start))
    }

    fn worked_out(&self, now: Instant) -> Option<Instant> {
        let refresh = self.refresh(now).filter(|_| self.is_told)? + self.interval;
        let is_too_late = self.asked.is_some_and(|asked| asked < refresh && refresh - asked < TOO_LATE);
        is_too_late.then(|| self.start(refresh))
    }

    pub fn next(&self, now: Instant) -> Instant {
        let latest = self.shown.map_or(now, |shown| shown + self.interval * WITHOUT_SIGNAL);
        self.plan(now).map(|(_, start)| start).or_else(|| self.worked_out(now)).unwrap_or(latest)
    }

    pub fn show(&mut self, now: Instant) -> Option<Instant> {
        let (refresh, _) = self.plan(now).filter(|(_, start)| *start <= now)?;
        self.shown = Some(refresh);
        self.worked.max(Some(refresh))
    }
}
