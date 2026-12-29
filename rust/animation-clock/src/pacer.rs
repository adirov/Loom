use crate::swift;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    None,
    Projected,
    Hot,
    Late,
    Probe,
}

const LOWEST: i64 = 5;
const LATE_WINDOW: i64 = 64;
const LATE_FRAMES: i64 = 32;
const LATE_SHARE: i64 = 8;
const MISSED_GAP: f64 = 1.5;
const HOT_LOAD: f64 = 0.8;
const HOT_WINDOW: u64 = 0xFFFF_FFFF;
const HOT_FRAMES: i64 = 4;
const WARMUP: f64 = 0.125;
const WARMUP_FRAMES: i64 = 4;
const LEVEL_GAIN: f64 = 0.3;
const TREND_GAIN: f64 = 0.1;
const PEAK_DECAY: f64 = 0.9;
const OUTLIER: f64 = 2.0;
const JUMP: f64 = 0.25;
const LONGEST_FRAME: f64 = 0.25;
const HORIZON: f64 = 0.15;
const HEADROOM_MARGIN: f64 = 0.18;
const PROJECTION_FLOOR: f64 = 0.5;
const PROJECTED_FRAMES: i64 = 4;
const DWELL: f64 = 1.0;
const DESCENT: f64 = 0.25;
const RECOVERY_SECONDS: f64 = 2.0;
const LONGEST_RECOVERY: f64 = 8.0;
const RELAPSE: f64 = 4.0;
const RECOVERY_FRAMES: i64 = 30;
const RECOVERY_LOAD: f64 = 0.55;
const RECOVERY_WARM_SHARE: i64 = 10;
const PROBE_FRAMES: i64 = 16;
const STALE_HISTORY: f64 = 1.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramePacer {
    pub divisor: i64,
    pub transitions: i64,
    pub reason: u8,
    pub recovery_delay: f64,
    pub level: f64,
    pub trend: f64,
    pub peak: f64,
    late: u64,
    missed: u64,
    overrun: u64,
    overdue: u64,
    hot: u64,
    observed: i64,
    projected_run: i64,
    last: f64,
    changed_at: f64,
    stepped_up: u8,
    warm_since: f64,
    recovery_since: f64,
    recovery_count: i64,
    recovery_warm: i64,
    probe: i64,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self {
            divisor: 1,
            transitions: 0,
            reason: Reason::None as u8,
            recovery_delay: RECOVERY_SECONDS,
            level: 0.0,
            trend: 0.0,
            peak: 0.0,
            late: 0,
            missed: 0,
            overrun: 0,
            overdue: 0,
            hot: 0,
            observed: 0,
            projected_run: 0,
            last: 0.0,
            changed_at: f64::NEG_INFINITY,
            stepped_up: 0,
            warm_since: 0.0,
            recovery_since: 0.0,
            recovery_count: 0,
            recovery_warm: 0,
            probe: 0,
        }
    }
}

impl FramePacer {
    pub const LOWEST: i64 = LOWEST;

    pub fn halved(&self) -> bool {
        self.divisor > 1
    }

    pub fn late_frames(&self) -> i64 {
        self.late.count_ones() as i64
    }

    pub fn missed_frames(&self) -> i64 {
        self.missed.count_ones() as i64
    }

    pub fn overrun_frames(&self) -> i64 {
        self.overrun.count_ones() as i64
    }

    pub fn overdue_frames(&self) -> i64 {
        self.overdue.count_ones() as i64
    }

    pub fn hot_frames(&self) -> i64 {
        (self.hot & HOT_WINDOW).count_ones() as i64
    }

    pub fn observed_frames(&self) -> i64 {
        self.observed
    }

    pub fn probing(&self) -> bool {
        self.probe > 0
    }

    pub fn resume(&mut self, now: f64) {
        if now - self.last > STALE_HISTORY {
            self.forget();
        }
        self.last = 0.0;
    }

    pub fn frame(&mut self, timestamp: f64, period: f64, end: f64, work: f64, native_period: f64) -> bool {
        let gap = if self.last > 0.0 { timestamp - self.last } else { 0.0 };
        self.last = timestamp;
        let missed = gap > period * MISSED_GAP;
        let overrun = work > period;
        let overdue = end > timestamp + period;
        let is_late = missed | overrun | overdue;
        let is_hot = work > period * HOT_LOAD;
        let pressure = (self.late | self.hot != 0) | is_late | is_hot;
        if pressure {
            self.late = self.late << 1 | u64::from(is_late);
            self.missed = self.missed << 1 | u64::from(missed);
            self.overrun = self.overrun << 1 | u64::from(overrun);
            self.overdue = self.overdue << 1 | u64::from(!missed & (work <= period) & overdue);
            self.hot = self.hot << 1 | u64::from(is_hot);
        }
        if self.observed == 0 {
            self.warm_since = timestamp;
        }
        if self.observed < LATE_WINDOW {
            self.observed += 1;
        }
        let y = swift::min(work, period * OUTLIER);
        let sample = swift::min(work, LONGEST_FRAME);
        if self.observed == 1 && self.level == 0.0 {
            self.level = y;
            self.trend = 0.0;
            self.peak = sample;
        } else if (y - self.level - self.trend).abs() > period * JUMP {
            self.level = y;
            self.trend = 0.0;
            self.peak = swift::max(sample, self.peak * PEAK_DECAY);
        } else {
            let previous = self.level;
            self.level = previous + self.trend + LEVEL_GAIN * (y - previous - self.trend);
            self.trend += TREND_GAIN * (self.level - previous - self.trend);
            self.peak = swift::max(sample, self.peak * PEAK_DECAY);
        }
        if self.probe > 0 {
            self.probe -= 1;
            if is_late || is_hot {
                return self.step(self.divisor + 1, timestamp, Reason::Probe);
            }
        }
        let floor = period * PROJECTION_FLOOR;
        let short = work > floor && self.level > floor
            && self.level + swift::max(0.0, self.trend) * (HORIZON / period) > period * (1.0 - HEADROOM_MARGIN);
        self.projected_run = if short { self.projected_run + 1 } else { 0 };
        let warm = self.observed >= WARMUP_FRAMES && timestamp - self.warm_since >= WARMUP;
        let wait = if self.stepped_up != 0 { DWELL } else { DESCENT };
        if (pressure | short) && self.divisor < LOWEST && warm && timestamp - self.changed_at >= wait {
            let late_share = self.observed >= LATE_FRAMES && self.late_frames() * LATE_SHARE >= self.observed;
            let why = if self.projected_run >= PROJECTED_FRAMES {
                Some(Reason::Projected)
            } else if self.hot_frames() >= HOT_FRAMES {
                Some(Reason::Hot)
            } else if late_share {
                Some(Reason::Late)
            } else {
                None
            };
            if let Some(why) = why {
                let target = self.fitting(self.peak, native_period);
                return self.step(target, timestamp, why);
            }
        }
        if self.divisor > 1 { self.recover(timestamp, missed, work, native_period) } else { false }
    }

    pub fn fitting(&self, demand: f64, native_period: f64) -> i64 {
        let mut k = self.divisor + 1;
        while k < LOWEST && demand > k as f64 * native_period * (1.0 - HEADROOM_MARGIN) {
            k += 1;
        }
        k
    }

    fn recover(&mut self, timestamp: f64, missed: bool, work: f64, native_period: f64) -> bool {
        let budget = (self.divisor - 1) as f64 * native_period;
        if missed || work > budget {
            self.restart_recovery(timestamp);
            return false;
        }
        self.recovery_count += 1;
        if work > budget * RECOVERY_LOAD {
            self.recovery_warm += 1;
        }
        let waited = timestamp - self.recovery_since >= self.recovery_delay && timestamp - self.changed_at >= DWELL;
        if !waited || self.recovery_count < RECOVERY_FRAMES {
            return false;
        }
        if self.recovery_warm * RECOVERY_WARM_SHARE > self.recovery_count {
            self.restart_recovery(timestamp);
            return false;
        }
        self.divisor -= 1;
        self.transitions += 1;
        self.reason = Reason::None as u8;
        self.changed_at = timestamp;
        self.stepped_up = 1;
        self.forget();
        self.last = 0.0;
        self.probe = PROBE_FRAMES;
        self.restart_recovery(timestamp);
        true
    }

    fn step(&mut self, target: i64, timestamp: f64, why: Reason) -> bool {
        if self.stepped_up != 0 {
            let relapsed = timestamp - self.changed_at < RELAPSE;
            self.recovery_delay = if relapsed {
                swift::min(LONGEST_RECOVERY, self.recovery_delay * 2.0)
            } else {
                RECOVERY_SECONDS
            };
        }
        self.divisor = LOWEST.min((self.divisor + 1).max(target));
        self.transitions += 1;
        self.reason = why as u8;
        self.changed_at = timestamp;
        self.stepped_up = 0;
        self.probe = 0;
        self.late = 0;
        self.missed = 0;
        self.overrun = 0;
        self.overdue = 0;
        self.hot = 0;
        self.observed = 0;
        self.trend = 0.0;
        self.projected_run = 0;
        self.last = 0.0;
        self.restart_recovery(timestamp);
        true
    }

    fn forget(&mut self) {
        self.late = 0;
        self.missed = 0;
        self.overrun = 0;
        self.overdue = 0;
        self.hot = 0;
        self.observed = 0;
        self.level = 0.0;
        self.trend = 0.0;
        self.peak = 0.0;
        self.projected_run = 0;
    }

    fn restart_recovery(&mut self, timestamp: f64) {
        self.recovery_since = timestamp;
        self.recovery_count = 0;
        self.recovery_warm = 0;
    }
}
