use crate::curve::{Timing, bezier};
use crate::number::{max, min, unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Blur,
    DashPhase,
    LineWidth,
    Trim,
    Other,
}

impl Property {
    pub fn named(name: &str) -> Self {
        match name {
            "blur" => Self::Blur,
            "lineDashPhase" => Self::DashPhase,
            "lineWidth" => Self::LineWidth,
            "strokeStart" | "strokeEnd" => Self::Trim,
            _ => Self::Other,
        }
    }

    pub fn played(self, value: f64, maximum_blur: f64) -> f64 {
        match self {
            Self::Blur => min(maximum_blur, max(0.0, value)),
            Self::LineWidth => max(0.0, value),
            Self::Trim => unit(value),
            Self::DashPhase | Self::Other => value,
        }
    }
}

pub fn folds_offset(name: &str, values: usize, matrices: Option<usize>) -> bool {
    matches!(name, "x" | "y") && matrices == Some(values)
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyframeOptions {
    pub times: Option<Vec<f64>>,
    pub duration: f64,
    pub repeat_count: f32,
    pub autoreverse: bool,
    pub delay: f64,
    pub timing: Timing,
    pub curves: Vec<Timing>,
    pub since: Option<f64>,
    pub is_global: bool,
    pub offset: f64,
}

impl Default for KeyframeOptions {
    fn default() -> Self {
        Self {
            times: None,
            duration: 1.0,
            repeat_count: 0.0,
            autoreverse: false,
            delay: 0.0,
            timing: Timing::LINEAR,
            curves: Vec::new(),
            since: None,
            is_global: false,
            offset: 0.0,
        }
    }
}

type KeyCurve = Option<[f64; 4]>;

fn key_curve(timing: Timing) -> KeyCurve {
    let points = timing.control_points().map(|value| f64::from(value as f32));
    (points != [0.0, 0.0, 1.0, 1.0]).then_some(points)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub from: usize,
    pub to: usize,
    pub fraction: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segments {
    keys: Vec<f64>,
    curves: Vec<KeyCurve>,
    is_ordered: bool,
}

impl Segments {
    pub fn new(count: usize, options: &KeyframeOptions, own: Option<Timing>) -> Self {
        let keys = match &options.times {
            Some(times) if times.len() == count => times.clone(),
            _ => {
                let last = count.saturating_sub(1).max(1) as f64;
                (0..count).map(|index| index as f64 / last).collect()
            }
        };
        let curves = match own {
            Some(timing) => vec![key_curve(timing)],
            None if options.curves.is_empty() => vec![key_curve(options.timing)],
            None => options.curves.iter().copied().map(key_curve).collect(),
        };
        let is_ordered = keys.is_sorted();
        Self { keys, curves, is_ordered }
    }

    pub fn keys(&self) -> &[f64] {
        &self.keys
    }

    pub fn sample(&self, progress: f64) -> Option<Segment> {
        self.sample_as(progress, progress, |key| key)
    }

    pub fn sample_warped(&self, warp: &KeyframeWarp) -> Option<Segment> {
        self.sample_as(warp.progress, warp.shown, |key| warp.map(key))
    }

    fn sample_as(&self, progress: f64, shown: f64, map: impl Fn(f64) -> f64) -> Option<Segment> {
        let (first, last) = (*self.keys.first()?, *self.keys.last()?);
        if progress.is_nan() || first.is_nan() || progress < first {
            return Some(Segment { from: 0, to: 0, fraction: 0.0 });
        }
        let end = self.keys.len() - 1;
        if last.is_nan() || progress >= last {
            return Some(Segment { from: end, to: end, fraction: 0.0 });
        }
        let index = self.index(progress);
        let (start, stop) = (map(self.keys[index]), map(self.keys[index + 1]));
        let mut fraction = if stop > start { (shown - start) / (stop - start) } else { 1.0 };
        if let Some(points) = self.curves[index.min(self.curves.len() - 1)] {
            fraction = bezier(points, fraction);
        }
        Some(Segment { from: index, to: index + 1, fraction })
    }

    fn index(&self, progress: f64) -> usize {
        let inner = &self.keys[1..self.keys.len() - 1];
        if self.is_ordered && inner.len() > 16 {
            return inner.partition_point(|key| progress >= *key);
        }
        inner.iter().position(|key| key.is_nan() || progress < *key).unwrap_or(inner.len())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Track<'a> {
    pub values: &'a [f64],
    pub segments: &'a Segments,
}

impl Track<'_> {
    pub fn value(&self, progress: f64) -> f64 {
        self.value_in(self.segments.sample(progress))
    }

    pub fn warped_value(&self, warp: &KeyframeWarp) -> f64 {
        self.value_in(self.segments.sample_warped(warp))
    }

    pub fn value_in(&self, segment: Option<Segment>) -> f64 {
        let Some((segment, end)) = segment.and_then(|segment| Some((segment, *self.values.get(segment.to)?))) else {
            return self.values.last().copied().unwrap_or(0.0);
        };
        let start = self.values[segment.from];
        if segment.from == segment.to { start } else { start + (end - start) * segment.fraction }
    }

    pub fn rest(&self, progress: f64) -> Option<f64> {
        let keys = self.segments.keys();
        if self.values.len() != keys.len() || keys.is_empty() {
            return None;
        }
        let held = keys.iter().rposition(|key| *key <= progress).unwrap_or(0);
        let value = self.values[held];
        match self.values[held + 1..].iter().position(|next| *next != value) {
            Some(unchanged) => Some(keys[held + unchanged]).filter(|key| *key > progress),
            None => Some(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyframeClock {
    start: f64,
    duration: f64,
    offset: f64,
    cycle: f64,
    total: f64,
}

impl KeyframeClock {
    pub fn starting(options: &KeyframeOptions, start: f64) -> Self {
        let duration = max(0.001, options.duration);
        let cycle = duration * if options.autoreverse { 2.0 } else { 1.0 };
        let repeats = if options.repeat_count >= 1.0 { options.repeat_count } else { 1.0 };
        let total = if repeats == f32::INFINITY { f64::INFINITY } else { cycle * f64::from(repeats) };
        Self { start, duration, offset: options.offset, cycle, total }
    }

    pub fn new(options: &KeyframeOptions, now: f64, media_offset: f64, local: impl Fn(f64) -> f64) -> Self {
        let begin = options.since.map_or(now, |since| since - media_offset);
        let mut clock = Self::starting(options, local(begin) + options.delay);
        if options.is_global && options.since.is_none() {
            let begin = now + options.delay;
            clock.start = local(begin) - begin % clock.cycle;
        }
        clock
    }

    pub fn move_on(&mut self, by: f64) {
        self.start -= by;
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn end(&self) -> f64 {
        self.start - self.offset + self.total
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        now - self.start + self.offset
    }

    pub fn progress(&self, now: f64) -> Option<f64> {
        let elapsed = self.elapsed(now);
        if elapsed.is_nan() || self.total.is_nan() || elapsed >= self.total {
            return None;
        }
        if elapsed <= 0.0 {
            return Some(0.0);
        }
        let phase = elapsed % self.cycle / self.duration;
        Some(if phase > 1.0 { 2.0 - phase } else { phase })
    }

    pub fn wait(&self, progress: f64, now: f64) -> Option<f64> {
        if self.cycle != self.duration {
            return None;
        }
        let elapsed = self.elapsed(now);
        let passed = if elapsed <= 0.0 { elapsed } else { elapsed % self.cycle };
        Some(min(progress * self.duration - passed, self.total - elapsed))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyframeTimeline {
    pub from: f64,
    pub to: f64,
    pub duration: f64,
    pub curve: Timing,
}

#[derive(Clone, Copy, Debug)]
pub struct KeyframeWarp {
    progress: f64,
    shown: f64,
    from: f64,
    span: f64,
    duration: f64,
    shape: Shape,
}

#[derive(Clone, Copy, Debug)]
enum Shape {
    Straight,
    Smooth,
    Cubic([f64; 4]),
}

impl KeyframeWarp {
    pub fn new(timeline: &KeyframeTimeline, since: f64, duration: f64, now: f64) -> Option<Self> {
        let shown = (now - since) / timeline.duration;
        if shown >= 1.0 {
            return None;
        }
        let shape = Shape::new(timeline.curve);
        let span = timeline.to - timeline.from;
        let progress = if shown < 0.0 {
            f64::NEG_INFINITY
        } else {
            (timeline.from + span * shape.forward(unit(shown))) / duration
        };
        Some(Self { progress, shown: max(0.0, shown), from: timeline.from, span, duration, shape })
    }

    pub fn progress(&self) -> f64 {
        self.progress
    }

    fn map(&self, key: f64) -> f64 {
        self.shape.inverse(unit((key * self.duration - self.from) / self.span))
    }
}

impl Shape {
    fn new(timing: Timing) -> Self {
        let points = match timing {
            Timing::Bezier(points) => points,
            Timing::Preset(_) => match key_curve(timing) {
                Some(points) => points,
                None => return Self::Straight,
            },
        };
        let [x1, y1, x2, y2] = points;
        let is_smooth = (x1 - 1.0 / 3.0).abs() < 1e-5
            && y1.abs() < 1e-9
            && (x2 - 2.0 / 3.0).abs() < 1e-5
            && (y2 - 1.0).abs() < 1e-9;
        if is_smooth { Self::Smooth } else { Self::Cubic(points) }
    }

    fn forward(&self, x: f64) -> f64 {
        match *self {
            Self::Straight => x,
            Self::Smooth => x * x * (3.0 - 2.0 * x),
            Self::Cubic([x1, y1, x2, y2]) => cubic(y1, y2, solve(x, x1, x2)),
        }
    }

    fn inverse(&self, y: f64) -> f64 {
        if y <= 0.0 {
            return 0.0;
        }
        if y >= 1.0 {
            return 1.0;
        }
        match *self {
            Self::Straight => y,
            Self::Smooth => {
                let k = 1.0 - 2.0 * y;
                0.5 - (k.atan2(max(0.0, 1.0 - k * k).sqrt()) / 3.0).sin()
            }
            Self::Cubic([x1, y1, x2, y2]) => cubic(x1, x2, solve(y, y1, y2)),
        }
    }
}

fn cubic(a: f64, b: f64, s: f64) -> f64 {
    3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s
}

fn solve(target: f64, a: f64, b: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..52 {
        let middle = (low + high) / 2.0;
        if cubic(a, b, middle) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}
