fn prefix_end(len: usize, holds: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, len);
    while low < high {
        let middle = low + (high - low) / 2;
        if holds(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameGrid {
    pub origin: f64,
    pub period: f64,
    pub callback_window: f64,
    pub start_offset: f64,
    pub known: Vec<f64>,
    pub link_times: Vec<f64>,
    live: bool,
}

fn sorted(mut values: Vec<f64>) -> Vec<f64> {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values
}

impl FrameGrid {
    pub fn new(origin: f64, period: f64) -> Self {
        Self {
            origin,
            period,
            callback_window: 0.001,
            start_offset: 0.0,
            known: Vec::new(),
            link_times: Vec::new(),
            live: false,
        }
    }

    pub fn from_targets(targets: &[f64]) -> Option<Self> {
        if targets.iter().any(|t| t.is_nan()) {
            return None;
        }
        let ts = sorted(targets.to_vec());
        if ts.len() < 2 {
            return None;
        }
        let steps = sorted(
            ts.windows(2)
                .map(|w| w[1] - w[0])
                .filter(|&d| d > 1e-4)
                .collect(),
        );
        if steps.is_empty() {
            return None;
        }
        let median = steps[steps.len() / 2];
        let steady: Vec<f64> = steps
            .into_iter()
            .filter(|d| (d - median).abs() < 0.25 * median)
            .collect();
        let mut p = steady.iter().fold(0.0, |a, d| a + d) / steady.len().max(1) as f64;
        let k: Vec<f64> = ts.iter().map(|t| ((t - ts[0]) / p).round()).collect();
        let n = ts.len() as f64;
        let sk = k.iter().fold(0.0, |a, v| a + v);
        let st = ts.iter().fold(0.0, |a, v| a + v);
        let skk = k.iter().fold(0.0, |a, v| a + v * v);
        let skt = k.iter().zip(&ts).fold(0.0, |a, (k, t)| a + k * t);
        let den = n * skk - sk * sk;
        if den > 0.0 {
            p = (n * skt - sk * st) / den;
        }
        Some(Self {
            origin: (st - p * sk) / n,
            period: p,
            known: ts,
            ..Self::new(0.0, 0.0)
        })
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    pub fn with_samples(mut self, known: &[f64], link_times: &[f64], live: bool) -> Self {
        self.known = known.to_vec();
        self.link_times = link_times.to_vec();
        self.live = live;
        self
    }

    fn known_index(&self, x: f64) -> Option<usize> {
        self.times().index_of(x)
    }

    pub fn link_steps(&self, from: f64, to: f64, rate: f64) -> Option<i64> {
        self.times().steps_between(self.known_index(from)?, self.known_index(to)?, rate)
    }
}

#[derive(Clone, Copy)]
pub struct FrameTimes<'a> {
    pub origin: f64,
    pub period: f64,
    pub callback_window: f64,
    pub start_offset: f64,
    pub known: &'a [f64],
    pub link_times: &'a [f64],
    pub live: bool,
}

impl FrameTimes<'_> {
    fn index_of(&self, x: f64) -> Option<usize> {
        let tolerance = crate::swift_min(5e-4, self.period / 4.0);
        let lo = prefix_end(self.known.len(), |i| self.known[i] < x - tolerance);
        (lo < self.known.len() && (self.known[lo] - x).abs() < tolerance).then_some(lo)
    }

    pub fn link_steps(&self, from: f64, to: f64, rate: f64) -> Option<i64> {
        self.steps_between(self.index_of(from)?, self.index_of(to)?, rate)
    }

    fn steps_between(&self, a: usize, b: usize, rate: f64) -> Option<i64> {
        if self.link_times.len() != self.known.len() {
            return None;
        }
        Some(((self.link_times[b] - self.link_times[a]) * rate).floor() as i64)
    }

    pub fn target(&self, t: f64, frames: i64) -> f64 {
        let j = ((t - self.callback_window - self.origin) / self.period).ceil() + 1.0;
        let mut t0 = self.origin + (j + frames as f64) * self.period;
        if !self.known.is_empty() {
            let lo = prefix_end(self.known.len(), |i| self.known[i] < t0);
            let predicted = t0;
            for i in [lo as i64 - 1, lo as i64] {
                if i >= 0
                    && (i as usize) < self.known.len()
                    && (self.known[i as usize] - t0).abs() < self.period / 2.0
                {
                    t0 = self.known[i as usize];
                }
            }
            if self.live && t0 == predicted && lo < self.known.len() {
                t0 = self.known[lo];
            }
        }
        t0 + self.start_offset
    }

    pub fn delivered(&self, target: f64) -> bool {
        self.live && self.known.last().is_some_and(|&last| target <= last + 1e-6)
    }
}

impl FrameGrid {
    pub fn times(&self) -> FrameTimes<'_> {
        FrameTimes {
            origin: self.origin,
            period: self.period,
            callback_window: self.callback_window,
            start_offset: self.start_offset,
            known: &self.known,
            link_times: &self.link_times,
            live: self.live,
        }
    }

    pub fn target(&self, t: f64, frames: i64) -> f64 {
        self.times().target(t, frames)
    }

    pub fn delivered(&self, target: f64) -> bool {
        self.times().delivered(target)
    }

    pub fn frame_after(&self, t: f64) -> f64 {
        let lo = prefix_end(self.known.len(), |i| self.known[i] <= t + 1e-6);
        if lo < self.known.len() && (lo > 0 || self.known[lo] - t < 1.5 * self.period) {
            return self.known[lo];
        }
        if self.live {
            return f64::INFINITY;
        }
        if self
            .known
            .last()
            .is_some_and(|&last| lo == self.known.len() && (last - t).abs() < 1e-6)
        {
            return t + self.period;
        }
        self.origin + (((t + 1e-6 - self.origin) / self.period).floor() + 1.0) * self.period
    }

    pub fn frame_before(&self, t: f64) -> f64 {
        let lo = prefix_end(self.known.len(), |i| self.known[i] <= t);
        if lo > 0 && (lo < self.known.len() || t - self.known[lo - 1] < self.period) {
            return self.known[lo - 1];
        }
        self.origin + ((t - self.origin) / self.period).floor() * self.period
    }

    pub fn note_frame(&mut self, target: f64, timestamp: f64, period: Option<f64>, limit: usize) {
        if self.link_times.len() != self.known.len() {
            self.known.clear();
            self.link_times.clear();
        }
        self.live = true;
        if let Some(p) = period.filter(|&p| p > 0.0) {
            self.origin = target;
            self.period = p;
        }
        while self.known.last().is_some_and(|&last| target <= last + 1e-6) {
            self.known.pop();
            self.link_times.pop();
        }
        self.known.push(target);
        self.link_times.push(timestamp);
        if self.known.len() > limit {
            let excess = self.known.len() - limit;
            self.known.drain(..excess);
            self.link_times.drain(..excess);
        }
    }

    pub fn delivered_target(&self, t: f64, frames: i64) -> f64 {
        let u0 = self.origin
            + (((t - self.callback_window - self.origin) / self.period).ceil() + 1.0) * self.period;
        let lo = prefix_end(self.known.len(), |i| self.known[i] < u0 - self.period / 4.0);
        if lo >= self.known.len() || self.known[lo] - u0 >= self.period / 2.0 {
            return self.target(t, frames);
        }
        let at = lo as i64 + frames;
        if let Some(&known) = usize::try_from(at).ok().and_then(|i| self.known.get(i)) {
            return known + self.start_offset;
        }
        self.known[self.known.len() - 1]
            + (at - self.known.len() as i64 + 1) as f64 * self.period
            + self.start_offset
    }

    pub fn last_target(&self, not_after: f64) -> Option<f64> {
        let lo = prefix_end(self.known.len(), |i| self.known[i] <= not_after);
        (lo > 0).then(|| self.known[lo - 1])
    }
}
