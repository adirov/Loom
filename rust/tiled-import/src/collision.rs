use crate::{
    Result,
    json::{Fields, Object},
};

type Point = [f64; 2];
type Vertex = [f32; 2];

fn cross(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn between(a: Point, b: Point, c: Point) -> bool {
    (0..2).all(|i| a[i].min(c[i]) <= b[i] && b[i] <= a[i].max(c[i]))
}
fn clip(mut ring: Vec<Point>) -> Vec<Point> {
    for axis in 0..2 {
        for boundary in [0.0, 1.0] {
            let Some(mut previous) = ring.last().copied() else {
                return ring;
            };
            let inside = |p: Point| {
                if boundary == 0.0 {
                    p[axis] >= 0.0
                } else {
                    p[axis] <= 1.0
                }
            };
            let input = std::mem::take(&mut ring);
            for current in input {
                if inside(previous) != inside(current) {
                    let t = (boundary - previous[axis]) / (current[axis] - previous[axis]);
                    let mut cut =
                        std::array::from_fn(|i| previous[i] + (current[i] - previous[i]) * t);
                    cut[axis] = boundary;
                    ring.push(cut);
                }
                if inside(current) {
                    ring.push(current)
                }
                previous = current;
            }
        }
    }
    ring
}
fn simplify(mut points: Vec<Point>) -> Vec<Point> {
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let mut i = 0;
    while points.len() >= 3 && i < points.len() {
        let n = points.len();
        let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        if cross(a, b, c) == 0.0 && between(a, b, c) {
            points.remove(i);
            i = i.saturating_sub(1);
        } else {
            i += 1
        }
    }
    points
}
fn validate(r: &[Point]) -> Result<()> {
    for (i, &a) in r.iter().enumerate() {
        let b = r[(i + 1) % r.len()];
        for (j, &c) in r.iter().enumerate() {
            if j == i || j == (i + 1) % r.len() {
                continue;
            }
            let d = r[(j + 1) % r.len()];
            let touches = cross(a, b, c) == 0.0 && between(a, c, b);
            let crosses = j > i
                && cross(a, b, c) * cross(a, b, d) < 0.0
                && cross(c, d, a) * cross(c, d, b) < 0.0;
            if touches || crosses {
                return Err("collision polygon intersects itself".into());
            }
        }
    }
    Ok(())
}
fn convex(r: &[Point]) -> bool {
    (0..r.len()).all(|i| cross(r[i], r[(i + 1) % r.len()], r[(i + 2) % r.len()]) > 0.0)
}
fn ear(r: &[Point], i: usize) -> bool {
    let (a, b, c) = (r[(i + r.len() - 1) % r.len()], r[i], r[(i + 1) % r.len()]);
    cross(a, b, c) > 0.0
        && r.iter().all(|&p| {
            p == a
                || p == b
                || p == c
                || cross(a, b, p) < 0.0
                || cross(b, c, p) < 0.0
                || cross(c, a, p) < 0.0
        })
}
fn merge(a: &[Point], b: &[Point]) -> Option<Vec<Point>> {
    for i in 0..a.len() {
        let Some(j) = b.iter().position(|&p| p == a[(i + 1) % a.len()]) else {
            continue;
        };
        if b[(j + 1) % b.len()] != a[i] {
            continue;
        }
        let left = (1..a.len()).map(|k| a[(i + k) % a.len()]);
        let right = (1..b.len()).map(|k| b[(j + k) % b.len()]);
        let joined = simplify(left.chain(right).collect());
        if convex(&joined) {
            return Some(joined);
        }
    }
    None
}
fn narrow(p: Point) -> Vertex {
    p.map(|v| v as f32)
}
fn widen(p: Vertex) -> Point {
    p.map(f64::from)
}
fn polygons(points: Vec<Point>, transform: impl Fn(Point) -> Point) -> Result<Vec<Vec<Vertex>>> {
    let mut ring = simplify(points);
    if ring.len() < 3 {
        return Ok(Vec::new());
    }
    if ring.len() > 50 {
        return Err("collision polygon has more than 50 corners; simplify it".into());
    }
    validate(&ring)?;
    let area = (0..ring.len())
        .map(|i| cross([0.0; 2], ring[i], ring[(i + 1) % ring.len()]))
        .sum::<f64>();
    if area < 0.0 {
        ring.reverse()
    }
    let mut pieces = Vec::new();
    while ring.len() >= 3 && !convex(&ring) {
        let n = ring.len();
        let i = (0..n)
            .find(|&i| ear(&ring, i))
            .ok_or("cannot decompose collision polygon")?;
        pieces.push(vec![ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]]);
        ring.remove(i);
        ring = simplify(ring);
    }
    if ring.len() >= 3 {
        pieces.push(ring);
    }
    let mut result = Vec::new();
    while let Some(mut piece) = pieces.pop() {
        let mut index = 0;
        while index < pieces.len() {
            if let Some(joined) = merge(&piece, &pieces[index]) {
                piece = joined;
                pieces.remove(index);
                index = 0;
            } else {
                index += 1
            }
        }
        let cut = clip(piece.into_iter().map(&transform).collect());
        let clipped = simplify(cut.into_iter().map(narrow).map(widen).collect());
        if clipped.len() < 3 {
            continue;
        }
        if !convex(&clipped) {
            return Err("collision polygon loses precision at tile scale".into());
        }
        let mut start = 1;
        while start < clipped.len() - 1 {
            let end = (start + 6).min(clipped.len() - 1);
            result.push(
                std::iter::once(clipped[0])
                    .chain(clipped[start..=end].iter().copied())
                    .map(narrow)
                    .collect(),
            );
            start = end;
        }
    }
    Ok(result)
}
fn hull(mut points: Vec<Vertex>, max: usize) -> Vec<Vertex> {
    if points.len() < 3 {
        return Vec::new();
    }
    points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut hull: Vec<Vertex> = Vec::with_capacity(2 * points.len());
    for reverse in [false, true] {
        let minimum = if reverse { hull.len() + 1 } else { 2 };
        for i in usize::from(reverse)..points.len() {
            let p = points[if reverse { points.len() - 1 - i } else { i }];
            while hull.len() >= minimum {
                let n = hull.len();
                let (a, b) = (hull[n - 2], hull[n - 1]);
                if (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 1e-7 {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        }
    }
    hull.pop();
    if hull.len() < 3 {
        return Vec::new();
    }
    while hull.len() > max {
        let mut shortest = 0;
        let mut best = f32::INFINITY;
        for (i, p) in hull.iter().enumerate() {
            let q = hull[(i + 1) % hull.len()];
            let x = q[0] - p[0];
            let y = q[1] - p[1];
            let length = x * x + y * y;
            if length < best {
                shortest = i;
                best = length
            }
        }
        hull.remove((shortest + 1) % hull.len());
    }
    hull
}
fn point(o: &Object<'_>) -> Result<Point> {
    Ok([o.float("x", 0.0)? as f64, o.float("y", 0.0)? as f64])
}
pub(super) fn shapes(o: &Object<'_>, scale: Point, preserve: bool) -> Result<Vec<Vec<Vertex>>> {
    let origin = point(o)?;
    let is_point = o.boolean("point")?.unwrap_or(false);
    let ellipse = o.boolean("ellipse")?.unwrap_or(false);
    let points = if o.field("polygon").is_some() {
        let entries = o.list("polygon")?;
        if entries.len() > 256 {
            return Err("collision polygon has more than 256 points".into());
        }
        entries
            .iter()
            .map(|e| point(e.as_object("polygon point must be an object")?))
            .collect::<Result<Vec<_>>>()?
    } else if is_point || o.contains_key("polyline") || o.contains_key("text") {
        return Ok(Vec::new());
    } else {
        let w = o.float("width", 0.0)? as f64;
        let h = o.float("height", 0.0)? as f64;
        if w <= 0.0 || h <= 0.0 {
            return Ok(Vec::new());
        }
        if ellipse {
            (0..8)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / 8.0;
                    [w / 2.0 + w / 2.0 * a.cos(), h / 2.0 + h / 2.0 * a.sin()]
                })
                .collect()
        } else {
            vec![[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
        }
    };
    let rotation = o.float("rotation", 0.0)? as f64 % 360.0;
    let angle = rotation * std::f64::consts::PI / 180.0;
    let c = if matches!(rotation.abs(), 90.0 | 270.0) {
        0.0
    } else {
        angle.cos()
    };
    let s = if rotation.abs() == 180.0 {
        0.0
    } else {
        angle.sin()
    };
    let transform = |[x, y]: Point| {
        [
            (origin[0] + (c * x - s * y)) * scale[0],
            (origin[1] + (s * x + c * y)) * scale[1],
        ]
    };
    if preserve || ellipse {
        return polygons(points, transform);
    }
    let mut normalized = points
        .into_iter()
        .map(transform)
        .map(narrow)
        .collect::<Vec<_>>();
    if normalized
        .iter()
        .flatten()
        .any(|v| !(0.0..=1.0).contains(v))
    {
        let count = normalized.len();
        let outline = hull(normalized, count);
        normalized = clip(outline.into_iter().map(widen).collect())
            .into_iter()
            .map(narrow)
            .collect();
    }
    let polygon = hull(normalized, 8);
    Ok(if polygon.len() >= 3 {
        vec![polygon]
    } else {
        Vec::new()
    })
}
