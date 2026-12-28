use crate::{HALF_NORMAL_MIN, HALF_STEP, Point, Rect, half_round, swift_max, swift_min};

pub const NORMAL_SIGMA_PIXELS: f64 = 3.2;
pub const THRESHOLD: f32 = 0.5;
pub const SEGMENT_LIMIT: usize = 2048;
pub const COORDINATE_LIMIT: f64 = 1e6;
pub const WORK_LIMIT: i64 = 200_000_000;
pub const ELEMENT_LIMIT: usize = 1 << 15;
pub const ANALYSIS_SEGMENT_LIMIT: usize = 1 << 14;
pub const INTERSECTION_LIMIT: usize = 1000;
pub const PAIR_LIMIT: usize = 1_000_000;
pub const CACHED_FIELDS: usize = 16;
pub const CACHED_FIELD_PIXELS: usize = 1 << 24;

const MARGIN_TABLE: [(f64, f64); 9] = [
    (0.0, 8.890357668551713),
    (1.0 / 6.0, 8.890357668551713),
    (31.0 / 96.0, 13.50482282025848),
    (0.375, 15.20403615531149),
    (50.0 / 96.0, 20.28562952656624),
    (53.39189147949219 / 96.0, 21.53216791375664),
    (0.6875, 26.2473000454228),
    (86.0 / 96.0, 33.9567669781506),
    (1.0, 37.90279930729474),
];

const DARK_MARGIN_TABLE: [(f64, f64); 22] = [
    (79.397, 8.890357668551713),
    (80.0, 9.108050347595269),
    (84.0, 10.55233872163963),
    (86.0, 11.28155120366447),
    (90.0, 12.75407376036804),
    (95.0, 14.62043122145985),
    (100.0, 16.51394288682274),
    (104.0, 18.04720109831908),
    (108.0, 19.5959636229923),
    (112.0, 21.15945097432702),
    (118.0, 23.53071199123908),
    (122.0, 25.12794171889977),
    (126.0, 26.73757728463126),
    (130.0, 28.35906798674353),
    (134.0, 29.99190449532945),
    (138.0, 31.6356164888688),
    (142.0, 33.28976861216415),
    (146.0, 34.8158951514297),
    (150.0, 36.24367288349053),
    (154.0, 37.67537878239997),
    (157.0, 38.75173620680967),
    (160.0, 39.83030308810147),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

pub fn margin(m: f64, dark: bool) -> f64 {
    if dark {
        interpolate(m, &DARK_MARGIN_TABLE)
    } else {
        interpolate(
            swift_min(swift_max((m - 64.0) / 96.0, 0.0), 1.0),
            &MARGIN_TABLE,
        )
    }
}

fn interpolate(x: f64, table: &[(f64, f64)]) -> f64 {
    if x <= table[0].0 {
        return table[0].1;
    }
    for pair in table.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if x <= b.0 {
            return a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0);
        }
    }
    table[table.len() - 1].1
}

fn grown(bounds: Rect, by: f64) -> Rect {
    let x0 = (bounds.x - by).floor();
    let y0 = (bounds.y - by).floor();
    let x1 = (bounds.max_x() + by).ceil();
    let y1 = (bounds.max_y() + by).ceil();
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

pub fn image_rect(bounds: Rect, dark: bool) -> Rect {
    grown(bounds, margin(swift_min(bounds.width, bounds.height), dark))
}

pub fn group_clamp(m: f64, spacing: f64, dark: bool) -> f64 {
    swift_max(margin(m, dark), spacing) + 4.0
}

pub fn group_image_rect(bounds: Rect, m: f64, spacing: f64, dark: bool) -> Rect {
    grown(bounds, group_clamp(m, spacing, dark) - 4.0)
}

pub fn usable(values: &[f64]) -> bool {
    values.iter().all(|v| v.abs() <= COORDINATE_LIMIT)
}

pub fn pixel_size(width: f64, height: f64, scale: f64) -> Option<(usize, usize)> {
    let w = (width * scale).round();
    let h = (height * scale).round();
    (w > 2.0 && h > 2.0 && w <= 4096.0 && h <= 4096.0).then_some((w as usize, h as usize))
}

pub fn affordable(width: i64, height: i64, segments: i64) -> bool {
    width
        .checked_mul(height)
        .and_then(|area| area.checked_mul(segments))
        .is_some_and(|work| work <= WORK_LIMIT)
}

pub fn jumps(width: i64, height: i64) -> Vec<i64> {
    let largest = width.max(height);
    let mut jump = 1i64;
    while jump.saturating_mul(2) < largest {
        jump *= 2;
    }
    std::iter::successors(Some(jump), |j| Some(j / 2))
        .take_while(|&j| j >= 1)
        .collect()
}

pub fn half_bits(x: f32) -> u16 {
    if x.is_nan() {
        return 0x7e00;
    }
    let r = half_round(x);
    if r == 0.0 {
        return if r.is_sign_negative() { 0x8000 } else { 0 };
    }
    if r.is_infinite() {
        return if r < 0.0 { 0xfc00 } else { 0x7c00 };
    }
    let sign: u16 = if r < 0.0 { 0x8000 } else { 0 };
    let a = r.abs();
    if a < HALF_NORMAL_MIN {
        return sign | (a / HALF_STEP).round() as u16;
    }
    let bits = a.to_bits();
    let exponent = ((bits >> 23) as u16) - 112;
    let mantissa = ((bits & 0x7f_ffff) >> 13) as u16;
    sign | (exponent << 10) | mantissa
}

pub fn halves(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|&x| half_bits(x).to_le_bytes())
        .collect()
}

pub fn fillable(steps: &[Step], scale: f64) -> bool {
    segments(steps, 0.5 / scale, ANALYSIS_SEGMENT_LIMIT)
        .is_some_and(|s| intersections(&s, INTERSECTION_LIMIT).is_some())
}

fn overlaps(s: &[f32]) -> [f32; 2] {
    let mut first = [f32::INFINITY; 2];
    let mut last = [f32::NEG_INFINITY; 2];
    let mut total = [0.0f32; 2];
    for segment in s.as_chunks::<4>().0 {
        for axis in 0..2 {
            let (a, b) = (segment[axis], segment[axis + 2]);
            let (low, high) = (if b < a { b } else { a }, if b >= a { b } else { a });
            first[axis] = if low < first[axis] { low } else { first[axis] };
            last[axis] = if high >= last[axis] { high } else { last[axis] };
            total[axis] = total[axis] + high - low;
        }
    }
    std::array::from_fn(|axis| {
        if last[axis] > first[axis] {
            total[axis] / (last[axis] - first[axis])
        } else {
            f32::INFINITY
        }
    })
}

#[derive(Clone, Copy)]
struct Span {
    low: f32,
    high: f32,
    left: f32,
    right: f32,
    from: [f32; 2],
    reach: [f32; 2],
}

fn sort_by_low(spans: &mut Vec<Span>) {
    if spans.len() < 512 || spans.len() > u16::MAX as usize {
        spans.sort_by(|a, b| a.low.total_cmp(&b.low));
        return;
    }
    let key = |value: f32| {
        let bits = value.to_bits();
        if bits >> 31 == 1 {
            !bits
        } else {
            bits | 0x8000_0000
        }
    };
    let mut order: Vec<(u32, u32)> = spans
        .iter()
        .enumerate()
        .map(|(i, span)| (key(span.low), i as u32))
        .collect();
    let mut next = vec![(0u32, 0u32); spans.len()];
    for shift in [0, 11, 22] {
        let mut counts = [0u16; 2049];
        for &(key, _) in &order {
            counts[(key >> shift & 2047) as usize + 1] += 1;
        }
        for digit in 0..2048 {
            counts[digit + 1] += counts[digit];
        }
        for &item in &order {
            let slot = &mut counts[(item.0 >> shift & 2047) as usize];
            next[*slot as usize] = item;
            *slot += 1;
        }
        std::mem::swap(&mut order, &mut next);
    }
    *spans = order.iter().map(|&(_, i)| spans[i as usize]).collect();
}

pub fn intersections(s: &[f32], limit: usize) -> Option<usize> {
    let [across, down] = overlaps(s);
    let axis = if across < down { 0 } else { 1 };
    let mut spans: Vec<Span> = s
        .as_chunks::<4>()
        .0
        .iter()
        .map(|segment| {
            let (a, b) = (segment[axis], segment[axis + 2]);
            let (c, d) = (segment[1 - axis], segment[3 - axis]);
            Span {
                low: if b < a { b } else { a },
                high: if b >= a { b } else { a },
                left: if d < c { d } else { c },
                right: if d >= c { d } else { c },
                from: [segment[0], segment[1]],
                reach: [segment[2] - segment[0], segment[3] - segment[1]],
            }
        })
        .collect();
    sort_by_low(&mut spans);
    let lows: Vec<f32> = spans.iter().map(|span| span.low).collect();
    let mut pairs = 0usize;
    for (k, a) in spans.iter().enumerate() {
        pairs += lows[k + 1..].partition_point(|&low| low <= a.high);
        if pairs > PAIR_LIMIT {
            return None;
        }
    }
    if pairs > GRID_PAIRS {
        return grid_count(&spans, &lows, limit);
    }
    sweep_count(&spans, &lows, limit)
}

const GRID_PAIRS: usize = 20_000;

fn crosses(a: &Span, b: &Span) -> bool {
    if b.left > a.right || b.right < a.left {
        return false;
    }
    let (r, side, start) = (a.reach, b.reach, a.from);
    let d = r[0] * side[1] - r[1] * side[0];
    if d == 0.0 {
        return false;
    }
    let q = (b.from[0] - start[0], b.from[1] - start[1]);
    let t = (q.0 * side[1] - q.1 * side[0]) / d;
    let u = (q.0 * r[1] - q.1 * r[0]) / d;
    t > 1e-4 && t < 1.0 - 1e-4 && u > 1e-4 && u < 1.0 - 1e-4
}

fn grid_count(spans: &[Span], lows: &[f32], limit: usize) -> Option<usize> {
    let count = spans.len();
    let side = ((count as f64).sqrt() as usize / 3).clamp(1, 256);
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
    for span in spans {
        low = low.min(span.low);
        high = high.max(span.high);
        left = left.min(span.left);
        right = right.max(span.right);
    }
    let scale = |from: f32, to: f32| {
        if to > from {
            side as f32 / (to - from)
        } else {
            0.0
        }
    };
    let (across, down) = (scale(low, high), scale(left, right));
    let cell = |value: f32, from: f32, factor: f32| {
        (((value - from) * factor) as usize).min(side - 1) as u16
    };
    let ranges: Vec<[u16; 4]> = spans
        .iter()
        .map(|s| {
            [
                cell(s.low, low, across),
                cell(s.high, low, across),
                cell(s.left, left, down),
                cell(s.right, left, down),
            ]
        })
        .collect();
    let mut starts = vec![0u32; side * side + 1];
    for r in &ranges {
        for y in r[2]..=r[3] {
            for x in r[0]..=r[1] {
                starts[y as usize * side + x as usize + 1] += 1;
            }
        }
    }
    for i in 0..side * side {
        starts[i + 1] += starts[i];
    }
    if starts[side * side] as usize > 32 * count {
        return sweep_count(spans, lows, limit);
    }
    let mut filled = starts.clone();
    let mut members = vec![0u32; starts[side * side] as usize];
    for (p, r) in ranges.iter().enumerate() {
        for y in r[2]..=r[3] {
            for x in r[0]..=r[1] {
                let slot = &mut filled[y as usize * side + x as usize];
                members[*slot as usize] = p as u32;
                *slot += 1;
            }
        }
    }
    let mut found = 0usize;
    for y in 0..side {
        for x in 0..side {
            let at = y * side + x;
            let list = &members[starts[at] as usize..starts[at + 1] as usize];
            for (n, &i) in list.iter().enumerate() {
                let a = &spans[i as usize];
                let first = ranges[i as usize][2];
                for &j in &list[n + 1..] {
                    let b = &spans[j as usize];
                    if b.low > a.high {
                        break;
                    }
                    let r = &ranges[j as usize];
                    if r[0] as usize != x || first.max(r[2]) as usize != y || !crosses(a, b) {
                        continue;
                    }
                    found += 1;
                    if found > limit {
                        return None;
                    }
                }
            }
        }
    }
    Some(found)
}

fn sweep_count(spans: &[Span], lows: &[f32], limit: usize) -> Option<usize> {
    let mut found = 0usize;
    for (k, a) in spans.iter().enumerate() {
        let end = k + 1 + lows[k + 1..].partition_point(|&low| low <= a.high);
        for b in &spans[k + 1..end] {
            if crosses(a, b) {
                found += 1;
                if found > limit {
                    return None;
                }
            }
        }
    }
    Some(found)
}

struct Outline {
    tolerance: f64,
    limit: usize,
    segments: Vec<f32>,
    at: Option<Point>,
    start: Point,
}

fn within(p: Point) -> bool {
    p.x.abs() <= COORDINATE_LIMIT && p.y.abs() <= COORDINATE_LIMIT
}

fn bend(a: Point, b: Point, c: Point) -> f64 {
    (a.x - 2.0 * b.x + c.x).hypot(a.y - 2.0 * b.y + c.y)
}

fn mix(weights: &[f64], points: &[Point]) -> Point {
    let sum = |axis: fn(&Point) -> f64| {
        let mut parts = weights.iter().zip(points).map(|(w, p)| w * axis(p));
        let first = parts.next().unwrap_or(0.0);
        parts.fold(first, |total, part| total + part)
    };
    Point::new(sum(|p| p.x), sum(|p| p.y))
}

impl Outline {
    fn move_to(&mut self, p: Point) -> bool {
        if !self.close() || !within(p) {
            return false;
        }
        self.start = p;
        self.at = Some(p);
        true
    }

    fn close(&mut self) -> bool {
        self.at.is_none() || self.line_to(self.start)
    }

    fn line_to(&mut self, p: Point) -> bool {
        if !within(p) || self.segments.len() >= self.limit * 4 {
            return false;
        }
        if let Some(from) = self.at.filter(|&from| from != p) {
            self.segments
                .extend([from.x as f32, from.y as f32, p.x as f32, p.y as f32]);
        }
        self.at = Some(p);
        true
    }

    fn pieces(&self, deviation: f64) -> Option<usize> {
        let count = (deviation / self.tolerance).sqrt().ceil();
        (count <= self.limit as f64).then(|| (count as usize).max(1))
    }

    fn quad(&mut self, b: Point, c: Point) -> bool {
        let Some(a) = self.at else { return true };
        if !within(b) || !within(c) {
            return false;
        }
        let Some(n) = self.pieces(bend(a, b, c) / 4.0) else {
            return false;
        };
        (1..=n).all(|i| {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            self.line_to(mix(&[u * u, 2.0 * u * t, t * t], &[a, b, c]))
        })
    }

    fn cubic(&mut self, b: Point, c: Point, d: Point) -> bool {
        let Some(a) = self.at else { return true };
        if !within(b) || !within(c) || !within(d) {
            return false;
        }
        let Some(n) = self.pieces(bend(a, b, c).max(bend(b, c, d)) * 0.75) else {
            return false;
        };
        (1..=n).all(|i| {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            self.line_to(mix(
                &[u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t],
                &[a, b, c, d],
            ))
        })
    }
}

pub fn segments(steps: &[Step], tolerance: f64, limit: usize) -> Option<Vec<f32>> {
    let mut outline = Outline {
        tolerance,
        limit,
        segments: Vec::new(),
        at: None,
        start: Point::default(),
    };
    for &step in steps {
        let drawn = match step {
            Step::Move(p) => outline.move_to(p),
            Step::Line(p) => outline.at.is_none() || outline.line_to(p),
            Step::Quad(b, c) => outline.quad(b, c),
            Step::Cubic(b, c, d) => outline.cubic(b, c, d),
            Step::Close => outline.close(),
        };
        if !drawn {
            return None;
        }
    }
    (outline.close() && !outline.segments.is_empty()).then_some(outline.segments)
}
