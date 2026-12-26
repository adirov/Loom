use std::cmp::Ordering;

use crate::admission::{valid, valid_vector};
use crate::collision::{Poly, Vertices};
use crate::math::{PI, V2, cross, dot, length, length_squared, max, min, normalize, right_perp, rotate, rotation};

pub const MAX_POLYGON_VERTICES: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Circle { center: V2, radius: f32 },
    Capsule { a: V2, b: V2, radius: f32 },
    Box { half_width: f32, half_height: f32, center: V2, angle: f32, radius: f32 },
    Polygon { points: Vec<V2>, radius: f32 },
    Segment { a: V2, b: V2 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hull {
    points: [V2; MAX_POLYGON_VERTICES],
    normals: [V2; MAX_POLYGON_VERTICES],
    count: usize,
    pub radius: f32,
    pub centroid: V2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mass {
    pub mass: f32,
    pub center: V2,
    pub inertia: f32,
}

impl Geometry {
    pub fn rectangle(width: f32, height: f32) -> Self {
        Self::Box { half_width: width / 2.0, half_height: height / 2.0, center: V2::ZERO, angle: 0.0, radius: 0.0 }
    }

    pub fn circle(radius: f32) -> Self {
        Self::Circle { center: V2::ZERO, radius }
    }

    pub fn hull(&self) -> Option<Hull> {
        match *self {
            Self::Circle { center, radius } => {
                if radius > 0.0 && valid(radius) && valid_vector(center) {
                    Some(Hull::circle(center, radius))
                } else {
                    None
                }
            }
            Self::Capsule { a, b, radius } => segment_hull(a, b, radius),
            Self::Segment { a, b } => segment_hull(a, b, 0.0),
            Self::Box { half_width: w, half_height: h, center, angle, radius } => {
                let dimensions = w > 0.0 && h > 0.0 && valid(w) && valid(h);
                if !dimensions || !valid_vector(center) || !valid(angle) || !valid(radius) {
                    return None;
                }
                let q = rotation(angle);
                let corners = [V2::new(-w, -h), V2::new(w, -h), V2::new(w, h), V2::new(-w, h)];
                let axes = [V2::new(0.0, -1.0), V2::new(1.0, 0.0), V2::new(0.0, 1.0), V2::new(-1.0, 0.0)];
                let points = corners.map(|v| center + rotate(q, v));
                let normals = axes.map(|v| rotate(q, v));
                Some(Hull::new(&points, &normals, max(0.0, radius), center))
            }
            Self::Polygon { ref points, radius } => {
                if points.len() > 256 || !points.iter().copied().all(valid_vector) || !valid(radius) {
                    return None;
                }
                let vertices = convex_hull(points);
                let n = vertices.len();
                if n == 2 {
                    return segment_hull(vertices[0], vertices[1], radius);
                }
                if n < 3 {
                    return None;
                }
                let mut normals = [V2::ZERO; MAX_POLYGON_VERTICES];
                for i in 0..n {
                    let edge = vertices[(i + 1) % n] - vertices[i];
                    normals[i] = normalize(right_perp(edge));
                }
                Some(Hull::new(&vertices, &normals[..n], max(0.0, radius), centroid(&vertices)))
            }
        }
    }
}

pub fn segment_hull(a: V2, b: V2, radius: f32) -> Option<Hull> {
    if !valid_vector(a) || !valid_vector(b) || radius < 0.0 || !valid(radius) {
        return None;
    }
    let d = b - a;
    if length_squared(d) <= 1e-10 {
        return (radius > 0.0).then(|| Hull::circle(a, radius));
    }
    let n = normalize(right_perp(d));
    Some(Hull::new(&[a, b], &[n, -n], radius, (a + b) * 0.5))
}

pub fn centroid(vertices: &[V2]) -> V2 {
    let Some((&origin, rest)) = vertices.split_first() else {
        return V2::ZERO;
    };
    let mut center = V2::ZERO;
    let mut area = 0.0;
    for edge in rest.windows(2) {
        let e1 = edge[0] - origin;
        let e2 = edge[1] - origin;
        let triangle = 0.5 * cross(e1, e2);
        center += triangle * (e1 + e2) / 3.0;
        area += triangle;
    }
    if area > 0.0 { origin + center / area } else { origin }
}

fn append_chain(hull: &mut Vec<V2>, points: impl Iterator<Item = V2>) {
    let start = hull.len();
    for p in points {
        while hull.len() >= start + 2 {
            let a = hull[hull.len() - 2];
            let b = hull[hull.len() - 1];
            if cross(b - a, p - a) <= 1e-9 {
                hull.pop();
            } else {
                break;
            }
        }
        hull.push(p);
    }
    hull.pop();
}

pub fn convex_hull(input: &[V2]) -> Vec<V2> {
    let mut points: Vec<_> = input.iter().copied().filter(|v| v.x.is_finite() && v.y.is_finite()).collect();
    if points.len() < 3 {
        return points;
    }
    points.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap_or(Ordering::Equal));
    let mut hull = Vec::with_capacity(points.len());
    append_chain(&mut hull, points.iter().copied());
    append_chain(&mut hull, points.iter().rev().copied());
    while hull.len() > MAX_POLYGON_VERTICES {
        let mut best = 0;
        let mut best_area = f32::INFINITY;
        let n = hull.len();
        for i in 0..n {
            let a = hull[(i + n - 1) % n];
            let b = hull[i];
            let c = hull[(i + 1) % n];
            let area = cross(b - a, c - a).abs();
            if area < best_area {
                best_area = area;
                best = i;
            }
        }
        hull.remove(best);
    }
    hull
}

impl Hull {
    fn new(points: &[V2], normals: &[V2], radius: f32, centroid: V2) -> Self {
        let count = points.len();
        let mut hull = Self {
            points: [V2::ZERO; MAX_POLYGON_VERTICES],
            normals: [V2::ZERO; MAX_POLYGON_VERTICES],
            count,
            radius,
            centroid,
        };
        hull.points[..count].copy_from_slice(points);
        hull.normals[..count].copy_from_slice(normals);
        hull
    }

    fn circle(center: V2, radius: f32) -> Self {
        Self::new(&[center], &[V2::new(0.0, 1.0)], radius, center)
    }

    pub fn points(&self) -> &[V2] {
        &self.points[..self.count]
    }

    pub fn normals(&self) -> &[V2] {
        &self.normals[..self.count]
    }

    pub fn poly(&self) -> Poly {
        Poly {
            v: Vertices::from_points(self.points()),
            n: Vertices::from_points(self.normals()),
            count: self.count,
            radius: self.radius,
        }
    }

    pub fn mass(&self, density: f32) -> Mass {
        let r = self.radius;
        if self.count == 1 {
            let rr = r * r;
            let mass = density * PI * rr;
            let center = self.points[0];
            return Mass { mass, center, inertia: mass * (0.5 * rr + dot(center, center)) };
        }
        if self.count == 2 {
            let [a, b, ..] = self.points;
            let len = length(b - a);
            let box_mass = density * (2.0 * r * len);
            let circle_mass = density * PI * r * r;
            let mass = box_mass + circle_mass;
            let center = (a + b) * 0.5;
            let lc = 4.0 * r / (3.0 * PI);
            let half = 0.5 * len;
            let circle_inertia = circle_mass * (0.5 * r * r + half * half + 2.0 * half * lc);
            let box_inertia = box_mass * (4.0 * r * r + len * len) / 12.0;
            let inertia = circle_inertia + box_inertia + mass * dot(center, center);
            return Mass { mass, center, inertia };
        }
        let mut vertices = self.points;
        let n = self.count;
        if r > 0.0 {
            let scale = 2.0_f32.sqrt() * r;
            for (i, p) in vertices[..n].iter_mut().enumerate() {
                let previous = self.normals[(i + n - 1) % n];
                *p += scale * normalize(previous + self.normals[i]);
            }
        }
        let mut center = V2::ZERO;
        let mut area = 0.0;
        let mut moment = 0.0;
        let origin = vertices[0];
        for edge in vertices[1..n].windows(2) {
            let e1 = edge[0] - origin;
            let e2 = edge[1] - origin;
            let d = cross(e1, e2);
            let triangle = 0.5 * d;
            area += triangle;
            center += triangle / 3.0 * (e1 + e2);
            let int_x2 = e1.x * e1.x + e2.x * e1.x + e2.x * e2.x;
            let int_y2 = e1.y * e1.y + e2.y * e1.y + e2.y * e2.y;
            moment += (0.25 / 3.0 * d) * (int_x2 + int_y2);
        }
        if !(area > 0.0) {
            return Mass { mass: 0.0, center: self.centroid, inertia: 0.0 };
        }
        let mass = density * area;
        center /= area;
        let absolute = origin + center;
        let centroid_inertia = density * moment - mass * dot(center, center);
        Mass { mass, center: absolute, inertia: centroid_inertia + mass * dot(absolute, absolute) }
    }

    pub fn extents(&self, local_center: V2) -> (f32, f32) {
        let mut outer = 0.0;
        for &p in self.points() {
            outer = max(outer, length(p - local_center));
        }
        let r = self.radius;
        if self.count <= 2 {
            return (if r > 0.0 { r } else { 0.0 }, outer + r);
        }
        let mut inner = f32::INFINITY;
        for i in 0..self.count {
            inner = min(inner, dot(self.normals[i], self.points[i] - self.centroid));
        }
        (inner + r, outer + r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hull_builder_enforces_input_limits_before_reduction() {
        assert!(Geometry::circle(0.0).hull().is_none());
        assert!(Geometry::circle(f32::INFINITY).hull().is_none());
        assert!(Geometry::rectangle(0.0, 3.0).hull().is_none());
        assert!(Geometry::rectangle(2.0, f32::NAN).hull().is_none());
        let points = vec![V2::new(1.0, 0.0), V2::new(f32::NAN, 0.0), V2::ZERO];
        assert_eq!(convex_hull(&points), [V2::new(1.0, 0.0), V2::ZERO]);
        assert!(Geometry::Polygon { points, radius: 1.0 }.hull().is_none());
        let repeated = |n| Geometry::Polygon { points: vec![V2::ZERO; n], radius: 1.0 };
        assert!(repeated(257).hull().is_none());
        assert_eq!(repeated(256).hull(), Geometry::circle(1.0).hull());
        assert!(repeated(1).hull().is_none());
    }

    #[test]
    fn tiny_segments_use_the_first_endpoint() {
        let a = V2::new(3.0, 0.0);
        let b = V2::new(3.0, 1e-6);
        assert!(Geometry::Segment { a, b }.hull().is_none());
        assert_eq!(segment_hull(a, b, 0.5), Geometry::Circle { center: a, radius: 0.5 }.hull());
        let near_line = vec![a, V2::new(2.0, 1e-10), V2::ZERO];
        assert_eq!(convex_hull(&near_line), [V2::ZERO, a]);
        assert!(Geometry::Polygon { points: near_line, radius: -0.5 }.hull().is_none());
    }

    #[test]
    fn reduction_removes_the_first_smallest_triangle_at_each_step() {
        let parabola = |x: i32| V2::new(x as f32, (x * x) as f32);
        let input: Vec<_> = (0..10).rev().map(parabola).collect();
        assert_eq!(convex_hull(&input), [0, 2, 4, 5, 6, 7, 8, 9].map(parabola));
    }

    #[test]
    fn polygon_winding_and_normals_survive_packing() {
        let a = V2::new(0.0, 0.0);
        let b = V2::new(6.0, 0.0);
        let c = V2::new(0.0, 6.0);
        let points = vec![b, a, c, b, V2::new(1.0, 1.0), a];
        let hull = Geometry::Polygon { points, radius: -1.0 }.hull().unwrap();
        assert_eq!(hull.points(), &[a, b, c]);
        assert_eq!(hull.centroid, V2::new(2.0, 2.0));
        assert_eq!(hull.normals()[0], V2::new(0.0, -1.0));
        assert_eq!(hull.normals()[2], V2::new(-1.0, 0.0));
        let poly = hull.poly();
        assert_eq!(poly.count, 3);
        assert_eq!(poly.radius.to_bits(), 0);
        for i in 0..poly.count {
            assert_eq!(poly.v.get(i), hull.points()[i]);
            assert_eq!(poly.n.get(i), hull.normals()[i]);
        }
        assert_eq!(poly.v.get(3), V2::ZERO);
    }

    #[test]
    fn mass_includes_the_parallel_axis_term() {
        let center = V2::new(1.0, 2.0);
        let shape = Geometry::Box { half_width: 3.0, half_height: 3.0, center, angle: 0.0, radius: 0.0 };
        let square = shape.hull().unwrap();
        assert_eq!(square.mass(1.0), Mass { mass: 36.0, center, inertia: 396.0 });
        assert_eq!(square.extents(center), (3.0, 18.0_f32.sqrt()));
        let center = V2::new(3.0, 4.0);
        let disk = Geometry::Circle { center, radius: 2.0 }.hull().unwrap();
        let mass = 4.0 * PI;
        assert_eq!(disk.mass(1.0), Mass { mass, center, inertia: mass * 27.0 });
        assert_eq!(disk.extents(V2::ZERO), (2.0, 7.0));
        let capsule = segment_hull(V2::new(-3.0, 0.0), V2::new(3.0, 0.0), 1.0).unwrap();
        assert_eq!(capsule.mass(1.0).mass, 12.0 + PI);
        assert_eq!(capsule.extents(V2::ZERO), (1.0, 4.0));
    }
}
