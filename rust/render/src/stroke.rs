use crate::{list::Error, path::coordinate_count};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{BuildHasher, Hasher},
};

type Point = [f64; 2];

#[cfg(test)]
thread_local! {
    static MEASUREMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn mix(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[derive(Clone, Copy)]
struct Edge {
    start: Point,
    end: Point,
    controls: Option<[Point; 2]>,
}

impl Edge {
    fn split(self, t: f64) -> (Self, Self) {
        let Some([a, b]) = self.controls else {
            let p = mix(self.start, self.end, t);
            return (Self { end: p, ..self }, Self { start: p, ..self });
        };
        let l = mix(self.start, a, t);
        let m = mix(a, b, t);
        let r = mix(b, self.end, t);
        let u = mix(l, m, t);
        let v = mix(m, r, t);
        let p = mix(u, v, t);
        (
            Self {
                end: p,
                controls: Some([l, u]),
                ..self
            },
            Self {
                start: p,
                controls: Some([v, r]),
                ..self
            },
        )
    }
    fn length(&self, depth: u8) -> f64 {
        #[cfg(test)]
        MEASUREMENTS.set(MEASUREMENTS.get() + 1);
        let distance = |a: Point, b: Point| (a[0] - b[0]).hypot(a[1] - b[1]);
        let chord = distance(self.start, self.end);
        let Some([a, b]) = self.controls else {
            return chord;
        };
        let polygon = distance(self.start, a) + distance(a, b) + distance(b, self.end);
        if depth == 10 || polygon - chord <= polygon * 0.0001 {
            return (polygon + chord) / 2.;
        }
        let (left, right) = self.split(0.5);
        left.length(depth + 1) + right.length(depth + 1)
    }
}

struct Segment {
    edge: Edge,
    length: f64,
    moved: bool,
    close: bool,
    cuts: Option<usize>,
}

struct CurveCuts {
    halves: Vec<f64>,
    recent: [[f64; 2]; 32],
    next: usize,
}

impl CurveCuts {
    const INITIAL: usize = 64;
    const REFINED: usize = 512;
}

impl Segment {
    fn parameter(&mut self, distance: f64, cache: &mut Vec<CurveCuts>) -> f64 {
        if distance <= 0. {
            return 0.;
        }
        if distance >= self.length {
            return 1.;
        }
        if self.edge.controls.is_none() {
            return distance / self.length;
        }
        let index = *self.cuts.get_or_insert_with(|| {
            cache.push(CurveCuts {
                halves: vec![-1.; CurveCuts::INITIAL],
                recent: [[0.; 2]; 32],
                next: 0,
            });
            cache.len() - 1
        });
        let cuts = &mut cache[index];
        if let Some(&[_, t]) = cuts.recent.iter().find(|pair| pair[0] == distance) {
            return t;
        }
        let mut curve = self.edge;
        let mut remaining = distance;
        let (mut t, mut step, mut place) = (0., 1., 1);
        for _ in 0..18 {
            step /= 2.;
            let (left, right) = curve.split(0.5);
            let first = if let Some(half) = cuts.halves.get_mut(place) {
                if *half < 0. {
                    *half = left.length(0)
                }
                *half
            } else {
                left.length(0)
            };
            place *= 2;
            if remaining < first {
                curve = left
            } else {
                remaining -= first;
                curve = right;
                place += 1;
                t += step
            }
        }
        let result = t + step / 2.;
        cuts.recent[cuts.next % cuts.recent.len()] = [distance, result];
        cuts.next = cuts.next.wrapping_add(1);
        result
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Trim<'a> {
    pub start: f64,
    pub end: f64,
    pub dash: &'a [f64],
    pub phase: f64,
    pub scale: f64,
}

impl Trim<'_> {
    pub fn is_shifted(self) -> bool {
        self.dash.len() <= 32
            && self.dash.iter().all(|d| d.is_finite() && *d >= 0.)
            && Dash::shifted(self).is_some()
    }
}

impl Default for Trim<'_> {
    fn default() -> Self {
        Self {
            start: 0.,
            end: 1.,
            dash: &[],
            phase: 0.,
            scale: 1.,
        }
    }
}

#[derive(Clone, Copy)]
struct Dash<'a> {
    pattern: &'a [f64],
    index: usize,
    remaining: f64,
    scale: f64,
}
impl<'a> Dash<'a> {
    fn shifted(trim: Trim<'a>) -> Option<Self> {
        if trim.phase == 0. || trim.scale <= 0. || trim.dash.is_empty() {
            return None;
        }
        let n = trim.dash.len();
        let mut cycle = 0.;
        for i in 0..if n.is_multiple_of(2) { n } else { 2 * n } {
            cycle += trim.dash[i % n] * trim.scale;
        }
        if !cycle.is_finite() || cycle <= 0. {
            return None;
        }
        let mut offset = trim.phase * trim.scale % cycle;
        if !offset.is_finite() || offset == 0. {
            return None;
        }
        if offset < 0. {
            offset += cycle
        }
        let mut this = Self {
            pattern: trim.dash,
            index: 0,
            remaining: trim.dash[0] * trim.scale,
            scale: trim.scale,
        };
        while offset >= this.remaining {
            offset -= this.remaining;
            this.advance();
        }
        this.remaining -= offset;
        Some(this)
    }
    fn advance(&mut self) {
        loop {
            self.index += 1;
            self.remaining = self.pattern[self.index % self.pattern.len()] * self.scale;
            if self.remaining > 0. {
                break;
            }
        }
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Stroke {
    pub verbs: Vec<u8>,
    pub points: Vec<f32>,
    pub dashes: Vec<f32>,
}
impl Stroke {
    fn point(&mut self, p: Point) {
        self.points.extend(p.map(|v| v as f32))
    }
    fn draw(
        &mut self,
        part: &mut Segment,
        cuts: &mut Vec<CurveCuts>,
        offset: f64,
        range: [f64; 2],
        moved: bool,
    ) {
        let [lower, upper] = range;
        let t0 = if lower > offset {
            part.parameter(lower - offset, cuts)
        } else {
            0.
        };
        let t1 = if upper < offset + part.length {
            part.parameter(upper - offset, cuts)
        } else {
            1.
        };
        let mut edge = part.edge;
        if t1 < 1. {
            edge = edge.split(t1).0
        }
        if t0 > 0. {
            edge = edge.split(t0 / t1).1
        }
        if moved {
            self.verbs.push(0);
            self.point(edge.start)
        }
        if let Some([a, b]) = edge.controls {
            self.verbs.push(3);
            self.point(a);
            self.point(b)
        } else {
            self.verbs.push(1)
        }
        self.point(edge.end)
    }
}

struct Outline {
    verbs: Vec<u8>,
    points: Vec<f32>,
    segments: Vec<Segment>,
    length: f64,
    cuts: Vec<CurveCuts>,
}
impl Outline {
    fn new(verbs: &[u8], points: &[f32]) -> Self {
        let mut out = Self {
            verbs: verbs.to_vec(),
            points: points.to_vec(),
            segments: Vec::with_capacity(verbs.len()),
            length: 0.,
            cuts: vec![],
        };
        let (mut last, mut first, mut moved) = ([0.; 2], [0.; 2], true);
        let mut pairs = points.chunks_exact(2);
        let mut point = || {
            let pair = pairs.next().unwrap();
            [f64::from(pair[0]), f64::from(pair[1])]
        };
        for &verb in verbs {
            let (end, controls) = match verb {
                0 => {
                    first = point();
                    last = first;
                    moved = true;
                    continue;
                }
                1 => (point(), None),
                2 => {
                    let control = point();
                    let to = point();
                    (
                        to,
                        Some([mix(last, control, 2. / 3.), mix(to, control, 2. / 3.)]),
                    )
                }
                3 => {
                    let controls = [point(), point()];
                    (point(), Some(controls))
                }
                _ => (first, None),
            };
            let edge = Edge {
                start: last,
                end,
                controls,
            };
            last = end;
            let close = verb == 4;
            let length = edge.length(0);
            if length > 0. || close && !moved {
                out.length += length;
                out.segments.push(Segment {
                    edge,
                    length,
                    moved,
                    close,
                    cuts: None,
                });
                moved = close;
            }
        }
        out
    }
    fn emit(&mut self, out: &mut Stroke, trim: Trim<'_>, dash: Option<Dash<'_>>) -> bool {
        let mut cursor = dash;
        let mut needs_move = true;
        let mut budget = 32768;
        let mut lower = self.length * trim.start;
        let mut upper = self.length * trim.end;
        let (mut offset, mut start) = (0., 0.);
        for part in &mut self.segments {
            if part.moved {
                start = offset;
                cursor = dash;
                needs_move = true;
            }
            let next = offset + part.length;
            let tolerance = 4. * (next.next_up() - next);
            if (lower - next).abs() <= tolerance {
                lower = next
            }
            if (upper - next).abs() <= tolerance {
                upper = next
            }
            if dash.is_none() && part.close && start >= lower && next <= upper {
                out.verbs.push(4)
            } else if next > lower && offset < upper && part.length > 0. {
                if let Some(pattern) = &mut cursor {
                    let mut position = offset.max(lower);
                    let limit = next.min(upper);
                    while position < limit {
                        let amount = pattern.remaining.min(limit - position);
                        let end = position + amount;
                        if budget == 0 || end <= position {
                            return false;
                        }
                        budget -= 1;
                        let draw = pattern.index.is_multiple_of(2);
                        if draw {
                            out.draw(part, &mut self.cuts, offset, [position, end], needs_move)
                        }
                        needs_move = !draw;
                        if amount >= pattern.remaining {
                            pattern.advance()
                        } else {
                            pattern.remaining -= amount
                        }
                        position = end;
                    }
                } else {
                    out.draw(
                        part,
                        &mut self.cuts,
                        offset,
                        [lower, upper],
                        part.moved || offset <= lower,
                    );
                }
            }
            offset = next;
            if offset > upper {
                break;
            }
        }
        true
    }
}

#[derive(Default)]
pub struct StrokeOutlines {
    known: HashMap<u64, Outline>,
    last: Option<u64>,
    refined: usize,
    cost: usize,
    verbs: usize,
}

thread_local! {
    static CACHED_OUTLINES: RefCell<StrokeOutlines> = RefCell::new(StrokeOutlines::default());
}

impl StrokeOutlines {
    pub const CAPACITY: usize = 4096;
    const REFINED_LIMIT: usize = 64;
    pub fn with_cached<R>(f: impl FnOnce(&mut Self) -> R) -> R {
        CACHED_OUTLINES.with(|cell| {
            if let Ok(mut cache) = cell.try_borrow_mut() {
                f(&mut cache)
            } else {
                let mut fallback = Self::default();
                f(&mut fallback)
            }
        })
    }
    pub fn count(&self) -> usize {
        self.known.len()
    }
    pub fn trace(
        &mut self,
        verbs: &[u8],
        points: &[f32],
        trim: Trim<'_>,
        out: &mut Stroke,
    ) -> Result<bool, Error> {
        self.trace_path(verbs, points, false, trim, out)
    }

    pub fn trace_part(
        &mut self,
        verbs: &[u8],
        points: &[f32],
        trim: Trim<'_>,
        out: &mut Stroke,
    ) -> Result<bool, Error> {
        self.trace_path(verbs, points, true, trim, out)
    }

    fn trace_path(
        &mut self,
        verbs: &[u8],
        points: &[f32],
        trailing_points: bool,
        mut trim: Trim<'_>,
        out: &mut Stroke,
    ) -> Result<bool, Error> {
        out.verbs.clear();
        out.points.clear();
        out.dashes.clear();
        if verbs.len() > 1 << 16 || trim.dash.len() > 32 {
            return Err(Error::Limit);
        }
        let cached = self.last.and_then(|key| {
            let last = self.known.get(&key)?;
            let len = last.points.len();
            (verbs == last.verbs && points.get(..len)? == last.points).then_some((key, len))
        });
        let n = match cached {
            Some((_, len)) => len,
            None => coordinate_count(verbs)?,
        };
        if !trailing_points && n != points.len() {
            return Err(Error::Index);
        }
        let points = points.get(..n).ok_or(Error::Index)?;
        if cached.is_none() && !points.iter().all(|p| p.is_finite())
            || !trim.dash.iter().all(|d| d.is_finite() && *d >= 0.)
            || ![trim.start, trim.end, trim.phase, trim.scale]
                .iter()
                .all(|v| v.is_finite())
        {
            return Err(Error::Geometry);
        }
        trim.start = trim.start.clamp(0., 1.);
        trim.end = trim.end.clamp(0., 1.);
        if trim.start >= trim.end {
            return Ok(true);
        }
        let mut shifted = Dash::shifted(trim);
        let mut complete = true;
        if trim.start == 0. && trim.end == 1. && shifted.is_none() {
            out.verbs.extend_from_slice(verbs);
            out.points.extend_from_slice(points);
        } else {
            let key = cached.map(|(key, _)| key).unwrap_or_else(|| {
                let mut h = self.known.hasher().build_hasher();
                h.write(verbs);
                for &p in points {
                    h.write_u32(p.to_bits())
                }
                h.finish()
            });
            self.last = Some(key);
            let mut temporary;
            let (outline, kept) = if let Some(saved) = self
                .known
                .get_mut(&key)
                .filter(|s| cached.is_some() || s.verbs == verbs && s.points == points)
            {
                (saved, true)
            } else {
                temporary = Outline::new(verbs, points);
                let room = temporary.segments.len() + 1;
                if room > Self::CAPACITY || verbs.len() > Self::CAPACITY * 4 {
                    (&mut temporary, false)
                } else {
                    if self.cost + room > Self::CAPACITY
                        || self.verbs + verbs.len() > Self::CAPACITY * 4
                    {
                        self.known.clear();
                        self.cost = 0;
                        self.refined = 0;
                        self.verbs = 0;
                    }
                    self.cost += room;
                    self.verbs += verbs.len();
                    self.known.insert(key, temporary);
                    (self.known.get_mut(&key).unwrap(), true)
                }
            };
            complete = outline.emit(out, trim, shifted);
            if !complete {
                shifted = None;
                out.verbs.clear();
                out.points.clear();
                outline.emit(out, trim, None);
            } else if kept && shifted.is_some() {
                for cuts in &mut outline.cuts {
                    if self.refined >= Self::REFINED_LIMIT {
                        break;
                    }
                    if cuts.next >= cuts.recent.len() && cuts.halves.len() == CurveCuts::INITIAL {
                        cuts.halves.resize(CurveCuts::REFINED, -1.);
                        self.refined += 1;
                    }
                }
            }
        }
        if shifted.is_none() {
            out.dashes
                .extend(trim.dash.iter().map(|&v| (v * trim.scale) as f32));
        }
        Ok(complete)
    }
}

#[test]
fn repeated_cuts_do_not_measure_the_curve_again() {
    let mut outlines = StrokeOutlines::default();
    let mut stroke = Stroke::default();
    let mut draw = || {
        for i in 1..=30 {
            let trim = Trim { start: f64::from(i) / 100., end: 0.8, ..Default::default() };
            outlines.trace(&[0, 3], &[0., 0., 0., 20., 20., 20., 20., 0.], trim, &mut stroke).unwrap();
        }
    };
    draw();
    assert!(MEASUREMENTS.replace(0) > 0);
    draw();
    assert_eq!(MEASUREMENTS.get(), 0);
}

#[test]
fn dense_curves_reuse_distances_with_a_bounded_budget() {
    let mut outlines = StrokeOutlines::default();
    let mut path = Stroke::default();
    let trim = Trim { dash: &[1.], phase: 0.5, ..Default::default() };
    let points = [0., 0., 0., 100., 100., 100., 100., 0.];
    let mut draw = |points: &[f32]| {
        assert!(outlines.trace(&[0, 3], points, trim, &mut path).unwrap());
        std::mem::take(&mut path.points)
    };
    MEASUREMENTS.set(0);
    let first = draw(&points);
    let cold = MEASUREMENTS.replace(0);
    assert_eq!(first, draw(&points));
    assert!(MEASUREMENTS.replace(0) < cold);
    for i in 1..=StrokeOutlines::REFINED_LIMIT {
        let mut next = points;
        next[0] = i as f32;
        draw(&next);
    }
    assert_eq!(outlines.refined, StrokeOutlines::REFINED_LIMIT);
}
