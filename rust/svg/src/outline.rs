use std::collections::HashSet;
use std::f64::consts::PI;

use crate::geometry::{Rect, Transform};
use crate::vector::{Content, Node, Verb};

pub(crate) type Point = (f64, f64);

pub(crate) struct Vertex {
    pub x: f64,
    pub y: f64,
    pub angle: f64,
}

fn read(points: &[f32]) -> ([Point; 3], usize) {
    let mut out = [(0.0, 0.0); 3];
    for (slot, pair) in out.iter_mut().zip(points.as_chunks::<2>().0) {
        *slot = (f64::from(pair[0]), f64::from(pair[1]));
    }
    (out, points.len() / 2)
}

fn point_at(corners: &[Point], t: f64) -> Point {
    let mut points = [(0.0, 0.0); 4];
    points[..corners.len()].copy_from_slice(corners);
    for length in (1..corners.len()).rev() {
        for i in 0..length {
            let (a, b) = (points[i], points[i + 1]);
            points[i] = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        }
    }
    points[0]
}

fn roots(slopes: &[f64]) -> ([f64; 3], usize) {
    if slopes.len() != 3 {
        return ([slopes[0] / (slopes[0] - slopes[1]), 0.0, 0.0], 1);
    }
    let bend = slopes[2] - 2.0 * slopes[1] + slopes[0];
    let half = slopes[1] - slopes[0];
    let root = crate::geometry::max(0.0, half * half - bend * slopes[0]).sqrt();
    (
        [
            (root - half) / bend,
            (-root - half) / bend,
            -slopes[0] / (2.0 * half),
        ],
        3,
    )
}

fn bisector(incoming: f64, outgoing: f64) -> f64 {
    let mid = (incoming + outgoing) / 2.0;
    if (outgoing - incoming).abs() <= PI {
        mid
    } else if mid > 0.0 {
        mid - PI
    } else {
        mid + PI
    }
}

fn is_simple_line(line: &[Point]) -> bool {
    let mut corners: Vec<Point> = Vec::new();
    for &point in line {
        if corners.last() != Some(&point) {
            corners.push(point);
        }
    }
    while corners.len() > 1 && corners.first() == corners.last() {
        corners.pop();
    }
    if corners.len() <= 3 {
        return true;
    }
    let side = |a: Point, b: Point, p: Point| {
        let along = (b.0 - a.0, b.1 - a.1);
        let to = (p.0 - a.0, p.1 - a.1);
        along.0 * to.1 - along.1 * to.0
    };
    let overlap = |a: Point, b: Point, p: Point, q: Point| {
        a.0.min(b.0) <= p.0.max(q.0)
            && p.0.min(q.0) <= a.0.max(b.0)
            && a.1.min(b.1) <= p.1.max(q.1)
            && p.1.min(q.1) <= a.1.max(b.1)
    };
    for i in 0..corners.len() - 2 {
        for j in i + 2..corners.len() {
            if i == 0 && j >= corners.len() - 1 {
                continue;
            }
            let (a, b, p, q) = (
                corners[i],
                corners[i + 1],
                corners[j],
                corners[(j + 1) % corners.len()],
            );
            if overlap(a, b, p, q)
                && side(a, b, p) * side(a, b, q) <= 0.0
                && side(p, q, a) * side(p, q, b) <= 0.0
            {
                return false;
            }
        }
    }
    true
}

impl Content {
    pub(crate) fn transform(&self, index: i32) -> Transform {
        let stored = usize::try_from(index)
            .ok()
            .and_then(|i| self.transforms.get(i * 6..i * 6 + 6));
        match stored {
            Some(t) => Transform::new(
                t[0].into(),
                t[1].into(),
                t[2].into(),
                t[3].into(),
                t[4].into(),
                t[5].into(),
            ),
            None => Transform::IDENTITY,
        }
    }

    pub(crate) fn outline_box(&self, node: &Node, transform: Transform) -> Rect {
        let mut low = [f64::INFINITY; 2];
        let mut high = [-f64::INFINITY; 2];
        let mut add = |point: Point| {
            for (axis, value) in [point.0, point.1].into_iter().enumerate() {
                if value < low[axis] {
                    low[axis] = value;
                }
                if value > high[axis] {
                    high[axis] = value;
                }
            }
        };
        let mut start = (0.0, 0.0);
        let mut last = start;
        self.steps(node, |verb, points| {
            let from = last;
            let (mut p, count) = read(points);
            for point in &mut p[..count] {
                *point = transform.point(point.0, point.1);
            }
            last = if count > 0 { p[count - 1] } else { start };
            if verb == Verb::Move {
                start = last;
            }
            add(last);
            if !matches!(verb, Verb::Quad | Verb::Cubic) {
                return;
            }
            let corners = [from, p[0], p[1], p[2]];
            let corners = &corners[..count + 1];
            for axis in 0..2 {
                let at = |p: Point| if axis == 0 { p.0 } else { p.1 };
                let mut slopes = [0.0; 3];
                for (slot, pair) in slopes.iter_mut().zip(corners.windows(2)) {
                    *slot = at(pair[1]) - at(pair[0]);
                }
                let (found, number) = roots(&slopes[..count]);
                for &t in &found[..number] {
                    if t > 0.0 && t < 1.0 {
                        add(point_at(corners, t));
                    }
                }
            }
        });
        if low[0] <= high[0] && low[1] <= high[1] {
            Rect::new(low[0], low[1], high[0] - low[0], high[1] - low[1])
        } else {
            Rect::ZERO
        }
    }

    pub(crate) fn outline_length(&self, node: &Node) -> f64 {
        let mut total = 0.0;
        let mut start = (0.0, 0.0);
        let mut last = start;
        let distance = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
        self.steps(node, |verb, points| {
            let (p, count) = read(points);
            let origin = last;
            last = if count > 0 { p[count - 1] } else { start };
            match verb {
                Verb::Move => start = last,
                Verb::Line | Verb::Close => total += distance(origin, last),
                Verb::Quad | Verb::Cubic => {
                    let mut from = origin;
                    for step in 1..=64 {
                        let t = f64::from(step) / 64.0;
                        let u = 1.0 - t;
                        let blend = |a: Point, b: Point| (u * a.0 + t * b.0, u * a.1 + t * b.1);
                        let first = blend(origin, p[0]);
                        let second = blend(p[0], p[1]);
                        let mut to = blend(first, second);
                        if verb == Verb::Cubic {
                            to = blend(to, blend(second, blend(p[1], p[2])));
                        }
                        total += distance(from, to);
                        from = to;
                    }
                }
            }
        });
        total
    }

    fn polygons(&self, node: &Node, limit: usize) -> Option<Vec<Vec<Point>>> {
        let mut lines: Vec<Vec<Point>> = Vec::new();
        let mut count = 0;
        self.steps(node, |verb, points| {
            let steps = if matches!(verb, Verb::Quad | Verb::Cubic) {
                8
            } else {
                1
            };
            count += steps;
            if count > limit {
                return;
            }
            let (p, length) = read(points);
            if verb == Verb::Move {
                lines.push(p[..length].to_vec());
                return;
            }
            let Some(line) = lines.last_mut() else { return };
            let Some(&from) = line.last() else { return };
            let Some(&last) = p[..length].last().or(Some(&from)) else {
                return;
            };
            if verb == Verb::Close {
                return;
            }
            for step in 1..=steps {
                let t = step as f64 / 8.0;
                line.push(match verb {
                    Verb::Quad => point_at(&[from, p[0], last], t),
                    Verb::Cubic => point_at(&[from, p[0], p[1], last], t),
                    _ => last,
                });
            }
        });
        (count <= limit).then_some(lines)
    }

    pub(crate) fn is_simple(&self, node: &Node) -> bool {
        let Some(lines) = self.polygons(node, 256) else {
            return false;
        };
        let boxes: Vec<(Point, Point)> = lines
            .iter()
            .map(|line| {
                line.iter()
                    .fold((line[0], line[0]), |(mut low, mut high), &p| {
                        if p.0 < low.0 {
                            low.0 = p.0;
                        }
                        if p.1 < low.1 {
                            low.1 = p.1;
                        }
                        if p.0 > high.0 {
                            high.0 = p.0;
                        }
                        if p.1 > high.1 {
                            high.1 = p.1;
                        }
                        (low, high)
                    })
            })
            .collect();
        for (i, a) in boxes.iter().enumerate() {
            if boxes[i + 1..]
                .iter()
                .any(|b| a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1)
            {
                return false;
            }
        }
        lines.iter().all(|line| is_simple_line(line))
    }

    pub(crate) fn marker_vertices(&self, node: &Node, skipping: &HashSet<usize>) -> Vec<Vertex> {
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut index = node.verb_start as usize;
        let mut subpath = 0;
        let mut pending = 0;
        let mut current = (0.0, 0.0);
        let mut departure: Option<f64> = None;
        let mut arrival = 0.0;
        self.steps(node, |verb, points| {
            let at = index;
            index += 1;
            let (p, count) = read(points);
            if verb == Verb::Move || subpath == vertices.len() {
                if verb == Verb::Move {
                    current = p[0];
                }
                subpath = vertices.len();
                pending = subpath;
                arrival = 0.0;
                vertices.push(Vertex {
                    x: current.0,
                    y: current.1,
                    angle: 0.0,
                });
                if verb == Verb::Move {
                    return;
                }
            }
            let mut advance = |point: Point| {
                if point == current {
                    return;
                }
                arrival = (point.1 - current.1).atan2(point.0 - current.0);
                departure.get_or_insert(arrival);
                current = point;
            };
            if verb == Verb::Close {
                advance((vertices[subpath].x, vertices[subpath].y));
            } else {
                p[..count].iter().for_each(|&point| advance(point));
            }
            if skipping.contains(&at) {
                return;
            }
            if let Some(leaving) = departure {
                let last = vertices.len() - 1;
                let incoming = if pending == subpath {
                    leaving
                } else {
                    vertices[pending].angle
                };
                let mid = bisector(incoming, leaving);
                for vertex in vertices.iter_mut().take(last + 1).skip(pending) {
                    vertex.angle = mid;
                }
                if pending < last {
                    vertices[pending].angle = incoming;
                    vertices[last].angle = leaving;
                }
                pending = vertices.len();
            }
            departure = None;
            vertices.push(Vertex {
                x: current.0,
                y: current.1,
                angle: arrival,
            });
            if verb == Verb::Close {
                let join = bisector(arrival, vertices[subpath].angle);
                vertices[subpath].angle = join;
                if let Some(end) = vertices.last_mut() {
                    end.angle = join;
                }
                subpath = vertices.len();
            }
        });
        vertices
    }
}

#[cfg(test)]
mod tests {
    use super::is_simple_line;

    #[test]
    fn disjoint_collinear_edges_remain_simple() {
        // U-shaped contour: M0 0 H10 V5 H20 V0 H30 V20 H0 Z
        let u_shape = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 5.0),
            (20.0, 5.0),
            (20.0, 0.0),
            (30.0, 0.0),
            (30.0, 20.0),
            (0.0, 20.0),
            (0.0, 0.0),
        ];
        assert!(is_simple_line(&u_shape));

        // Overlapping collinear edges are still rejected.
        let overlapping = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 5.0),
            (10.0, 5.0),
            (10.0, 0.0),
            (30.0, 0.0),
            (30.0, 20.0),
            (0.0, 20.0),
            (0.0, 0.0),
        ];
        assert!(!is_simple_line(&overlapping));

        // Crossing bowtie is still rejected.
        let bowtie = [(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0), (0.0, 0.0)];
        assert!(!is_simple_line(&bowtie));
    }
}
