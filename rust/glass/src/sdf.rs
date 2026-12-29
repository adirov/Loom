use crate::{Point, Rect, swift_max, swift_min};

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

pub const MARGIN_TABLE: [(f64, f64); 9] = [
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

pub const DARK_MARGIN_TABLE: [(f64, f64); 22] = [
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
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let abs = bits & 0x7fff_ffff;
    if abs < 0x3880_0000 {
        return sign | ((f32::from_bits(abs) + 0.5).to_bits() - 0x3f00_0000) as u16;
    }
    if abs >= 0x477f_f000 {
        return if abs > 0x7f80_0000 { 0x7e00 } else { sign | 0x7c00 };
    }
    let rounded = abs + 0x0fff + ((abs >> 13) & 1);
    sign | ((rounded - 0x3800_0000) >> 13) as u16
}

pub fn halves(values: &[f32]) -> Vec<u8> {
    let mut out = vec![0u8; values.len() * 2];
    halves_into(values, &mut out);
    out
}

pub fn halves_into(values: &[f32], out: &mut [u8]) -> bool {
    if values.len().checked_mul(2) != Some(out.len()) {
        return false;
    }
    for (&x, dst) in values.iter().zip(out.chunks_exact_mut(2)) {
        dst.copy_from_slice(&half_bits(x).to_le_bytes());
    }
    true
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

const GROUP: usize = 4;
const LANE_MAX: u16 = 0x7fff;
const EMPTY: Bounds = Bounds([0; 4]);

#[derive(Clone, Copy)]
struct Bounds([u16; 4]);

impl Bounds {
    fn new([x, y]: [u16; 2], [z, w]: [u16; 2]) -> Self {
        Self([x.max(z), y.max(w), LANE_MAX - x.min(z), LANE_MAX - y.min(w)])
    }

    fn union(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i].max(other.0[i])))
    }

    fn packed(self) -> u64 {
        u64::from(self.0[0])
            | (u64::from(self.0[1]) << 16)
            | (u64::from(self.0[2]) << 32)
            | (u64::from(self.0[3]) << 48)
    }

    fn meets(self, other: Self) -> bool {
        const SIGN_BITS: u64 = 0x8000_8000_8000_8000;
        let opposite = other.packed().rotate_left(32) ^ !SIGN_BITS;
        self.packed().wrapping_sub(opposite) & SIGN_BITS == 0
    }
}

fn within_pair_limit(groups: &[Bounds], axis: usize) -> bool {
    const BINS: usize = 256;
    let mut starts = [0usize; BINS];
    let mut ends = [0usize; BINS];
    for g in groups {
        starts[usize::from((LANE_MAX - g.0[2 + axis]) >> 7)] += GROUP;
        ends[usize::from(g.0[axis] >> 7)] += GROUP;
    }
    let mut active = 0;
    let mut pairs = 0;
    for (n, m) in starts.into_iter().zip(ends) {
        pairs += active * n + (n * n - n) / 2;
        active += n;
        active -= m;
    }
    pairs <= PAIR_LIMIT
}

fn candidates(left: &[Bounds; 4], right: &[Bounds; 4]) -> u32 {
    let mut hits = [0u32; 4];
    for (i, &a) in left.iter().enumerate() {
        for j in 0..4 {
            hits[j] |= u32::from(a.meets(right[j])) << (i * 4 + j);
        }
    }
    hits.into_iter().sum()
}

#[inline(always)]
fn overlapping_children(
    nodes: &[[Bounds; 4]],
    i: usize,
    j: usize,
    leaf: bool,
) -> impl Iterator<Item = (usize, usize)> {
    const UPPER_TRIANGLE: u32 = 0b1000_1100_1110_1111;
    const ADJACENT_ENDS: u32 = 1 << 12;
    let mut mask = if leaf && i == j {
        let [a, b, c, d] = nodes[i];
        (u32::from(a.meets(c)) << 2) | (u32::from(a.meets(d)) << 3) | (u32::from(b.meets(d)) << 7)
    } else {
        let mask = candidates(&nodes[i], &nodes[j]);
        if i == j {
            mask & UPPER_TRIANGLE
        } else if leaf && i + 1 == j {
            mask & !ADJACENT_ENDS
        } else {
            mask
        }
    };
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let bit = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some((4 * i + bit / 4, 4 * j + bit % 4))
    })
}

fn count_crossings(
    s: &[[f32; 4]],
    leaves: &[[Bounds; 4]],
    groups: &[[Bounds; 4]],
    nodes: &[[Bounds; 4]],
    blocks: &[Bounds],
    limit: usize,
) -> Option<usize> {
    let mut found = 0;
    for (p, a) in blocks.iter().enumerate() {
        for (q, &b) in blocks.iter().enumerate().skip(p) {
            if !a.meets(b) {
                continue;
            }
            for (i, j) in overlapping_children(nodes, p, q, false) {
                for (u, v) in overlapping_children(groups, i, j, false) {
                    for (x, y) in overlapping_children(leaves, u, v, true) {
                        if segment_crosses(s[x], s[y]) {
                            found += 1;
                            if found > limit {
                                return None;
                            }
                        }
                    }
                }
            }
        }
    }
    Some(found)
}

fn parent_layer(children: &[Bounds]) -> Vec<Bounds> {
    let mut layer = Vec::with_capacity(children.len().div_ceil(16) * 4);
    layer.extend(
        children
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[a, b, c, d]| a.union(b).union(c.union(d))),
    );
    layer.resize(layer.len().next_multiple_of(4), EMPTY);
    layer
}

fn segment_crosses([x, y, z, w]: [f32; 4], [p, q, r, t]: [f32; 4]) -> bool {
    if x.min(z) > p.max(r) || x.max(z) < p.min(r) || y.min(w) > q.max(t) || y.max(w) < q.min(t) {
        return false;
    }
    proper_crossing([x, y], [z - x, w - y], [p, q], [r - p, t - q])
}

pub fn intersections(s: &[f32], limit: usize) -> Option<usize> {
    let segments = s.as_chunks::<4>().0;
    if !(128..=ANALYSIS_SEGMENT_LIMIT).contains(&segments.len())
        || !segments
            .windows(2)
            .all(|p| (p[0][2] == p[1][0]) & (p[0][3] == p[1][1]))
    {
        return sorted_count(s, limit);
    }
    let extent = f32::from_bits(s.iter().fold(0u32, |acc, v| acc.max(v.abs().to_bits())));
    if !extent.is_finite() {
        return sorted_count(s, limit);
    }

    const CENTER: f32 = 16384.0;
    let factor = (CENTER - 2.0) / extent.max(1e-30);
    let point = |x: f32, y: f32| [(x * factor + CENTER) as u16, (y * factor + CENTER) as u16];
    let mut prev = point(segments[0][0], segments[0][1]);
    let mut leaves = Vec::with_capacity(segments.len().next_multiple_of(GROUP));
    leaves.extend(segments.iter().map(|&[_, _, x, y]| {
        let next = point(x, y);
        let bounds = Bounds::new(prev, next);
        prev = next;
        bounds
    }));
    leaves.resize(segments.len().next_multiple_of(GROUP), EMPTY);
    let groups = parent_layer(&leaves);
    let unpadded = &groups[..segments.len().div_ceil(GROUP)];
    if segments.len() * (segments.len() - 1) / 2 > PAIR_LIMIT
        && (!within_pair_limit(unpadded, 0) || !within_pair_limit(unpadded, 1))
    {
        return sorted_count(s, limit);
    }
    let nodes = parent_layer(&groups);
    let blocks = parent_layer(&nodes);
    count_crossings(
        segments,
        leaves.as_chunks().0,
        groups.as_chunks().0,
        nodes.as_chunks().0,
        &blocks[..segments.len().div_ceil(64)],
        limit,
    )
}

fn sorted_count(s: &[f32], limit: usize) -> Option<usize> {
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
    proper_crossing(a.from, a.reach, b.from, b.reach)
}

fn proper_crossing(start: [f32; 2], r: [f32; 2], other: [f32; 2], side: [f32; 2]) -> bool {
    let d = r[0] * side[1] - r[1] * side[0];
    if d == 0.0 {
        return false;
    }
    let q = (other[0] - start[0], other[1] - start[1]);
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

    fn emit(&mut self, mut from: Point, n: usize, point: impl Fn(f64) -> Point) -> bool {
        let start = self.segments.len();
        let remaining = self.limit - start / 4;
        if n >= remaining || n > ANALYSIS_SEGMENT_LIMIT {
            return (1..=n).all(|i| self.line_to(point(i as f64 / n as f64)));
        }
        self.segments.resize(start + n * 4, 0.0);
        let mut ok = true;
        let mut written = 0;
        for i in 1..=n {
            let p = point(i as f64 / n as f64);
            ok &= (p.x.abs() <= COORDINATE_LIMIT) & (p.y.abs() <= COORDINATE_LIMIT);
            let len = start + written;
            self.segments[len..len + 4].copy_from_slice(&[
                from.x as f32,
                from.y as f32,
                p.x as f32,
                p.y as f32,
            ]);
            written += 4 * usize::from(from != p);
            from = p;
        }
        self.segments.truncate(start + written);
        self.at = Some(from);
        ok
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
        self.emit(a, n, |t| {
            let u = 1.0 - t;
            mix(&[u * u, 2.0 * u * t, t * t], &[a, b, c])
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
        self.emit(a, n, |t| {
            let u = 1.0 - t;
            mix(
                &[u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t],
                &[a, b, c, d],
            )
        })
    }
}

pub fn segments(steps: &[Step], tolerance: f64, limit: usize) -> Option<Vec<f32>> {
    let capacity = steps.len().min(ANALYSIS_SEGMENT_LIMIT / 8) * 8;
    let mut outline = Outline {
        tolerance,
        limit,
        segments: Vec::with_capacity(capacity.min(limit) * 4),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_crossings_match_sweep_for_partial_groups() {
        let mut path = Vec::new();
        let mut from = [0.0, 0.0];
        for i in 1..192 {
            let to = [(i * 17 % 61) as f32, (i * i % 79) as f32];
            path.extend([from[0], from[1], to[0], to[1]]);
            from = to;
            if i >= 128 {
                let expected = sorted_count(&path, usize::MAX).unwrap();
                assert_eq!(intersections(&path, expected), Some(expected));
                assert_eq!(intersections(&path, expected - 1), None);
            }
        }
    }

    #[test]
    fn dense_paths_keep_the_exact_pair_limit() {
        let mut path = [0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0].repeat(707);
        assert_eq!(intersections(&path, 0), Some(0));
        path.extend([0.0, 0.0, 1.0, 1.0]);
        assert_eq!(intersections(&path, 0), None);
    }
}
