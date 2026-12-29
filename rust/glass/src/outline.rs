use crate::rect_ops::{self, glass_box, offset_by};
use crate::sdf::Step;
use crate::{Point, Rect, swift_max, swift_min};

const BOUNDS_PIECES: usize = 256;
const OUTLINE_PIECES: usize = 24;
const SAMPLES: usize = 4;
const MAX_SIDE: usize = 4096;
const EDGE_LIMIT: f64 = 1e100;
const SORT_RUN: usize = 64;

#[derive(Clone, Copy, Debug)]
struct Edge {
    a: Point,
    b: Point,
    low_y: f64,
    high_y: f64,
    turn: i32,
}

#[derive(Clone, Copy)]
struct Crossing {
    x: f64,
    turn: i32,
}

#[derive(Clone, Debug)]
pub struct Fit {
    pub steps: Vec<Step>,
    pub bounds: Rect,
}

#[derive(Clone, Debug)]
pub struct Outline {
    pub steps: Vec<Step>,
    pub box_rect: [f64; 4],
    pub rect: [f64; 4],
    edges: Vec<Edge>,
    area: Rect,
    scale: f64,
    given: Option<Vec<u8>>,
}

fn mix(weights: &[f64], points: &[Point]) -> Point {
    let (mut x, mut y) = (weights[0] * points[0].x, weights[0] * points[0].y);
    for (w, p) in weights.iter().zip(points).skip(1) {
        x += w * p.x;
        y += w * p.y;
    }
    Point::new(x, y)
}

#[derive(Default)]
struct Extent {
    low: Point,
    high: Point,
    has_point: bool,
}

impl Extent {
    fn include(&mut self, p: Point) {
        if !self.has_point {
            (self.low, self.high, self.has_point) = (p, p, true);
            return;
        }
        self.low = Point::new(swift_min(self.low.x, p.x), swift_min(self.low.y, p.y));
        self.high = Point::new(swift_max(self.high.x, p.x), swift_max(self.high.y, p.y));
    }

    fn holds(&self, c_min: Point, c_max: Point) -> bool {
        let (low, high) = (self.low, self.high);
        let finite = [
            low.x, high.x, low.y, high.y, c_min.x, c_max.x, c_min.y, c_max.y,
        ]
        .iter()
        .all(|v| v.is_finite());
        if !self.has_point || !finite {
            return false;
        }
        let abs_x = swift_max(c_min.x.abs(), c_max.x.abs());
        let abs_y = swift_max(c_min.y.abs(), c_max.y.abs());
        if abs_x > EDGE_LIMIT || abs_y > EDGE_LIMIT {
            return false;
        }
        c_min.x - abs_x * 1e-13 > low.x
            && c_max.x + abs_x * 1e-13 < high.x
            && c_min.y - abs_y * 1e-13 > low.y
            && c_max.y + abs_y * 1e-13 < high.y
    }

    fn include_curve<const N: usize>(
        &mut self,
        points: [Point; N],
        weights: impl Iterator<Item = [f64; 4]>,
    ) {
        let mut c_min = points[0];
        let mut c_max = points[0];
        for p in &points[1..] {
            c_min = Point::new(swift_min(c_min.x, p.x), swift_min(c_min.y, p.y));
            c_max = Point::new(swift_max(c_max.x, p.x), swift_max(c_max.y, p.y));
        }
        if self.holds(c_min, c_max) {
            return;
        }
        for w in weights {
            self.include(mix(&w[..N], &points));
        }
    }
}

fn point_bounds(steps: &[Step]) -> Option<Rect> {
    let mut extent = Extent::default();
    let mut ring_has_point = false;
    let mut last = Point::default();
    let mut start = Point::default();
    let curve = |cubic: bool| {
        (1..=BOUNDS_PIECES).map(move |i| {
            let t = i as f64 * (1.0 / BOUNDS_PIECES as f64);
            let u = 1.0 - t;
            if cubic {
                [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
            } else {
                [u * u, 2.0 * u * t, t * t, 0.0]
            }
        })
    };
    for step in steps {
        if !matches!(step, Step::Move(_) | Step::Close) && !ring_has_point {
            extent.include(last);
            ring_has_point = true;
        }
        match *step {
            Step::Move(p) => (start, last, ring_has_point) = (p, p, false),
            Step::Line(p) => {
                last = p;
                extent.include(p);
            }
            Step::Quad(a, b) => {
                extent.include_curve([last, a, b], curve(false));
                last = b;
            }
            Step::Cubic(a, b, c) => {
                extent.include_curve([last, a, b, c], curve(true));
                last = c;
            }
            Step::Close => (ring_has_point, last) = (false, start),
        }
    }
    extent.has_point.then(|| {
        Rect::new(
            extent.low.x,
            extent.low.y,
            extent.high.x - extent.low.x,
            extent.high.y - extent.low.y,
        )
    })
}

pub fn bounds(steps: &[Step]) -> Option<Rect> {
    point_bounds(steps)
}

pub fn fit(steps: &[Step], into: Rect, frame: Option<&[Step]>) -> Option<Fit> {
    let source = point_bounds(steps)?;
    let (sw, sh) = (rect_ops::width(source), rect_ops::height(source));
    let (tw, th) = (rect_ops::width(into), rect_ops::height(into));
    if !(sw > 0.0 && sh > 0.0 && tw > 0.0 && th > 0.0) {
        return None;
    }
    let k = swift_min(tw / sw, th / sh);
    let dx = rect_ops::min_x(into) + (tw - sw * k) / 2.0 - rect_ops::min_x(source) * k;
    let dy = rect_ops::min_y(into) + (th - sh * k) / 2.0 - rect_ops::min_y(source) * k;
    let visible = match frame {
        Some(frame) => point_bounds(frame)?,
        None => source,
    };
    let map = |p: Point| Point::new(p.x * k + dx, p.y * k + dy);
    let steps = frame.unwrap_or(steps).iter().map(|step| match *step {
        Step::Move(a) => Step::Move(map(a)),
        Step::Line(a) => Step::Line(map(a)),
        Step::Quad(a, b) => Step::Quad(map(a), map(b)),
        Step::Cubic(a, b, c) => Step::Cubic(map(a), map(b), map(c)),
        Step::Close => Step::Close,
    });
    let steps = steps.collect();
    let bounds = Rect::new(
        rect_ops::min_x(visible) * k + dx,
        rect_ops::min_y(visible) * k + dy,
        rect_ops::width(visible) * k,
        rect_ops::height(visible) * k,
    );
    Some(Fit { steps, bounds })
}

pub fn outline(steps: &[Step], box_rect: Rect, rect: Rect, origin: Point, scale: f64) -> Outline {
    let shift = |p: Point| Point::new(p.x - origin.x, p.y - origin.y);
    let moved = steps
        .iter()
        .map(|step| match *step {
            Step::Move(a) => Step::Move(shift(a)),
            Step::Line(a) => Step::Line(shift(a)),
            Step::Quad(a, b) => Step::Quad(shift(a), shift(b)),
            Step::Cubic(a, b, c) => Step::Cubic(shift(a), shift(b), shift(c)),
            Step::Close => Step::Close,
        })
        .collect();
    let offset = |r: Rect| glass_box(offset_by(r, -origin.x, -origin.y));
    Outline {
        steps: moved,
        box_rect: offset(box_rect),
        rect: offset(rect),
        edges: build_edges(steps),
        area: rect,
        scale,
        given: None,
    }
}

impl Outline {
    pub fn covered(
        steps: Vec<Step>,
        box_rect: [f64; 4],
        rect: [f64; 4],
        coverage: Vec<u8>,
    ) -> Self {
        Self {
            steps,
            box_rect,
            rect,
            edges: Vec::new(),
            area: Rect::new(rect[0], rect[1], rect[2], rect[3]),
            scale: 1.0,
            given: Some(coverage),
        }
    }

    pub fn coverage(&self, width: usize, height: usize) -> Option<Vec<u8>> {
        match &self.given {
            Some(given) => Some(given.clone()),
            None => rasterize(&self.edges, self.area, self.scale, width, height),
        }
    }
}

pub fn coverage(
    rings: &[Vec<Point>],
    rect: Rect,
    scale: f64,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let mut edges = Vec::with_capacity(rings.iter().map(Vec::len).sum());
    for ring in rings.iter().filter(|ring| !ring.is_empty()) {
        let first = ring[0];
        let mut a = first;
        for i in 1..=ring.len() {
            let b = ring.get(i).copied().unwrap_or(first);
            add_edge(&mut edges, a, b);
            a = b;
        }
    }
    rasterize(&edges, rect, scale, width, height)
}

fn add_edge(edges: &mut Vec<Edge>, a: Point, b: Point) {
    if a.y != b.y {
        edges.push(Edge {
            a,
            b,
            low_y: swift_min(a.y, b.y),
            high_y: swift_max(a.y, b.y),
            turn: if b.y > a.y { 1 } else { -1 },
        });
    }
}

fn weights(pieces: usize, cubic: bool) -> impl Iterator<Item = [f64; 4]> {
    (1..=pieces).map(move |i| {
        let t = i as f64 / pieces as f64;
        let u = 1.0 - t;
        if cubic {
            [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
        } else {
            [u * u, 2.0 * u * t, t * t, 0.0]
        }
    })
}

fn build_edges(steps: &[Step]) -> Vec<Edge> {
    let mut edges = Vec::with_capacity(steps.len() * 2);
    let (mut last, mut start, mut ring_first, mut ring_last) = (
        Point::default(),
        Point::default(),
        Point::default(),
        Point::default(),
    );
    let (mut ring_has_start, mut ring_has_segment) = (false, false);
    let finish = |edges: &mut Vec<Edge>,
                  ring_last: Point,
                  ring_first: Point,
                  ring_has_start: &mut bool,
                  ring_has_segment: &mut bool| {
        if *ring_has_segment {
            add_edge(edges, ring_last, ring_first);
        }
        *ring_has_start = false;
        *ring_has_segment = false;
    };
    for step in steps {
        if !matches!(step, Step::Move(_) | Step::Close) && !ring_has_start {
            (ring_first, ring_last, ring_has_start) = (last, last, true);
        }
        match *step {
            Step::Move(a) => {
                finish(
                    &mut edges,
                    ring_last,
                    ring_first,
                    &mut ring_has_start,
                    &mut ring_has_segment,
                );
                (start, last, ring_first, ring_last, ring_has_start) = (a, a, a, a, true);
            }
            Step::Line(p) => {
                add_edge(&mut edges, ring_last, p);
                (ring_last, ring_has_segment, last) = (p, true, p);
            }
            Step::Quad(a, b) => {
                let from = last;
                for [w0, w1, w2, _] in weights(OUTLINE_PIECES, false) {
                    let pt = mix(&[w0, w1, w2], &[from, a, b]);
                    add_edge(&mut edges, ring_last, pt);
                    ring_last = pt;
                }
                (ring_has_segment, last) = (true, b);
            }
            Step::Cubic(a, b, c) => {
                let from = last;
                for [w0, w1, w2, w3] in weights(OUTLINE_PIECES, true) {
                    let pt = mix(&[w0, w1, w2, w3], &[from, a, b, c]);
                    add_edge(&mut edges, ring_last, pt);
                    ring_last = pt;
                }
                (ring_has_segment, last) = (true, c);
            }
            Step::Close => {
                finish(
                    &mut edges,
                    ring_last,
                    ring_first,
                    &mut ring_has_start,
                    &mut ring_has_segment,
                );
                last = start;
            }
        }
    }
    finish(
        &mut edges,
        ring_last,
        ring_first,
        &mut ring_has_start,
        &mut ring_has_segment,
    );
    edges
}

fn insertion_sort(crossings: &mut [Crossing]) {
    for i in 1..crossings.len() {
        let mut j = i;
        while j > 0 && crossings[j].x < crossings[j - 1].x {
            crossings.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn rasterize(
    source: &[Edge],
    rect: Rect,
    scale: f64,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let mut out = vec![0u8; width * height];
    if source.is_empty() {
        return Some(out);
    }
    let (rect_min_x, rect_max_y) = (rect_ops::min_x(rect), rect_ops::max_y(rect));
    let width_double = width as f64;
    let bounded = scale > 0.0
        && scale.is_finite()
        && scale <= 1e50
        && rect_min_x.is_finite()
        && rect_max_y.is_finite()
        && rect_min_x.abs() <= EDGE_LIMIT
        && rect_max_y.abs() <= EDGE_LIMIT
        && source.iter().all(|e| {
            e.a.x.abs() <= EDGE_LIMIT
                && e.b.x.abs() <= EDGE_LIMIT
                && e.a.y.abs() <= EDGE_LIMIT
                && e.b.y.abs() <= EDGE_LIMIT
        });
    let mut edges = source.to_vec();
    let mut active: Vec<Edge> = Vec::new();
    let mut cursor = edges.len();
    if bounded {
        edges.sort_by(|a, b| b.high_y.total_cmp(&a.high_y));
        cursor = 0;
        active.reserve(edges.len().min(64));
    } else {
        active.clone_from(&edges);
    }
    let mut row = vec![0.0f64; width];
    let mut crossings: Vec<Crossing> = Vec::with_capacity(edges.len().min(64));
    for j in 0..height {
        let (mut dirty_min, mut dirty_max) = (width, 0);
        for s in 0..SAMPLES {
            let y = rect_max_y - (j as f64 + (s as f64 + 0.5) / SAMPLES as f64) / scale;
            while cursor < edges.len() && edges[cursor].high_y > y {
                active.push(edges[cursor]);
                cursor += 1;
            }
            if active.is_empty() {
                continue;
            }
            crossings.clear();
            let mut i = 0;
            while i < active.len() {
                let e = active[i];
                if bounded && e.low_y > y {
                    active.swap_remove(i);
                    continue;
                }
                if (e.a.y <= y) != (e.b.y <= y) {
                    crossings.push(Crossing {
                        x: (e.a.x + (y - e.a.y) / (e.b.y - e.a.y) * (e.b.x - e.a.x) - rect_min_x)
                            * scale,
                        turn: e.turn,
                    });
                }
                i += 1;
            }
            let count = crossings.len();
            if count < 2 {
                continue;
            }
            if count == 2 {
                if crossings[1].x < crossings[0].x {
                    crossings.swap(0, 1);
                }
            } else if count < SORT_RUN {
                insertion_sort(&mut crossings);
            } else {
                crossings
                    .sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            }
            let mut winding = 0;
            for k in 0..count - 1 {
                winding += crossings[k].turn;
                if winding == 0 {
                    continue;
                }
                let from = swift_max(0.0, crossings[k].x);
                let to = swift_min(width_double, crossings[k + 1].x);
                if to <= from {
                    continue;
                }
                let first = from as usize;
                let last = width.min(to.ceil() as usize);
                if first >= last {
                    continue;
                }
                dirty_min = dirty_min.min(first);
                dirty_max = dirty_max.max(last);
                if last == first + 1 {
                    row[first] += to - from;
                } else {
                    row[first] += (first + 1) as f64 - from;
                    for cell in &mut row[first + 1..last - 1] {
                        *cell += 1.0;
                    }
                    row[last - 1] += to - (last - 1) as f64;
                }
            }
        }
        if dirty_min < dirty_max {
            let base = j * width;
            for x in dirty_min..dirty_max {
                out[base + x] = swift_max(
                    0.0,
                    swift_min(255.0, (row[x] * 255.0 / SAMPLES as f64).round()),
                ) as u8;
                row[x] = 0.0;
            }
        }
        if bounded && active.is_empty() && cursor == edges.len() {
            break;
        }
    }
    Some(out)
}
