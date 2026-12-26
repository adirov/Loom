use std::ops::{Add, Div, Mul, Neg, Sub};

use crate::collision::{LINEAR_SLOP, Poly, Vertices};
use crate::geometry::MAX_POLYGON_VERTICES;
use crate::math::{Transform, V2};

#[derive(Clone, Copy, Debug, Default)]
struct CastVector {
    x: f64,
    y: f64,
}

impl CastVector {
    fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    fn cross(self, other: Self) -> f64 {
        self.x * other.y - self.y * other.x
    }

    fn first_half(self) -> bool {
        self.y > 0.0 || (self.y == 0.0 && self.x >= 0.0)
    }
}

impl From<V2> for CastVector {
    fn from(v: V2) -> Self {
        Self { x: v.x as f64, y: v.y as f64 }
    }
}

impl From<CastVector> for V2 {
    fn from(v: CastVector) -> Self {
        Self::new(v.x as f32, v.y as f32)
    }
}

impl Add for CastVector {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self { x: self.x + rhs.x, y: self.y + rhs.y }
    }
}

impl Sub for CastVector {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self { x: self.x - rhs.x, y: self.y - rhs.y }
    }
}

impl Neg for CastVector {
    type Output = Self;

    fn neg(self) -> Self {
        Self::default() - self
    }
}

impl Mul<f64> for CastVector {
    type Output = Self;

    fn mul(self, rhs: f64) -> Self {
        Self { x: self.x * rhs, y: self.y * rhs }
    }
}

impl Div<f64> for CastVector {
    type Output = Self;

    fn div(self, rhs: f64) -> Self {
        Self { x: self.x / rhs, y: self.y / rhs }
    }
}

#[derive(Clone, Copy, Debug)]
struct CastBoundary {
    vertices: Vertices,
    count: usize,
    index: usize,
    remaining: usize,
}

impl CastBoundary {
    fn new(vertices: Vertices, count: usize) -> Self {
        let count = if count <= MAX_POLYGON_VERTICES { count } else { 0 };
        let remaining = if count > 1 { count } else { 0 };
        let mut index = 0;
        for i in 1..count {
            let a = vertices.get(i);
            let b = vertices.get(index);
            if a.y < b.y || (a.y == b.y && a.x < b.x) {
                index = i;
            }
        }
        Self { vertices, count, index, remaining }
    }

    fn point(&self) -> CastVector {
        self.vertices.get(self.index).into()
    }

    fn edge(&self) -> CastVector {
        CastVector::from(self.vertices.get((self.index + 1) % self.count)) - self.point()
    }

    fn precedes(&self, other: &Self) -> bool {
        if self.remaining == 0 {
            return false;
        }
        if other.remaining == 0 {
            return true;
        }
        let a = self.edge();
        let b = other.edge();
        if a.first_half() != b.first_half() { a.first_half() } else { a.cross(b) >= 0.0 }
    }

    fn advance(&mut self) {
        self.index = (self.index + 1) % self.count;
        self.remaining -= 1;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShapeCast {
    reflected: CastBoundary,
    origin: CastVector,
    radius: f64,
    motion: CastVector,
    speed_squared: f64,
}

impl ShapeCast {
    pub fn new(vertices: &Vertices, count: usize, radius: f32, from: V2, translation: V2) -> Self {
        let reflected = Vertices { x: vertices.x.map(|x| 0.0 - x), y: vertices.y.map(|y| 0.0 - y) };
        let motion = CastVector::from(translation);
        Self {
            reflected: CastBoundary::new(reflected, count),
            origin: from.into(),
            radius: radius.into(),
            motion,
            speed_squared: motion.dot(motion),
        }
    }

    pub fn hit(&self, obstacle: &Poly, transform: Transform, limit: f32) -> Option<(f32, V2)> {
        let mut a = CastBoundary::new(obstacle.v.rotated(transform.q), obstacle.count);
        let mut b = self.reflected;
        if a.count == 0 || b.count == 0 {
            return None;
        }
        let offset = CastVector::from(transform.p) - self.origin;
        let r = self.radius + obstacle.radius as f64;
        let mut best = limit as f64;
        let mut normal = CastVector::default();
        let mut inside = true;
        let mut has_edge = false;
        let mut closest = CastVector::default();
        let mut closest_face_normal = None;
        let mut distance_squared = f64::INFINITY;
        let mut p = offset + a.point() + b.point();
        loop {
            let lateral = self.motion.cross(p);
            let discriminant = r * r * self.speed_squared - lateral * lateral;
            if discriminant >= 0.0 {
                let t = (self.motion.dot(p) - discriminant.sqrt()) / self.speed_squared;
                if t >= 0.0 && t < best {
                    best = t;
                    normal = if r > 0.0 { (self.motion * t - p) / r } else { -self.motion / self.speed_squared.sqrt() };
                }
            }
            let vertex_distance = p.dot(p);
            if vertex_distance < distance_squared {
                closest = p;
                closest_face_normal = None;
                distance_squared = vertex_distance;
            }
            if a.remaining + b.remaining == 0 {
                break;
            }
            if a.precedes(&b) {
                a.advance();
            } else {
                b.advance();
            }
            let next = offset + a.point() + b.point();
            let edge = next - p;
            let length_squared = edge.dot(edge);
            if length_squared > 0.0 {
                has_edge = true;
                let outward = CastVector { x: edge.y, y: -edge.x } / length_squared.sqrt();
                let plane = outward.dot(p);
                if plane <= 0.0 {
                    inside = false;
                }
                let projection = -p.dot(edge);
                if projection >= 0.0 && projection <= length_squared && plane * plane < distance_squared {
                    closest = outward * plane;
                    closest_face_normal = Some(outward);
                    distance_squared = plane * plane;
                }
                let speed = outward.dot(self.motion);
                if speed < 0.0 {
                    let t = (plane + r) / speed;
                    if t >= 0.0 && t < best {
                        let along = (self.motion * t - p).dot(edge);
                        if along >= 0.0 && along <= length_squared {
                            best = t;
                            normal = outward;
                        }
                    }
                }
            }
            p = next;
            if a.remaining + b.remaining == 0 {
                break;
            }
        }
        let initial_reach = r + LINEAR_SLOP as f64;
        let touching = distance_squared <= initial_reach * initial_reach;
        if touching && let Some(n) = closest_face_normal {
            return Some((0.0, n.into()));
        }
        if (inside && has_edge) || touching {
            let n = if (!inside || !has_edge) && distance_squared > 1e-12 {
                -closest / distance_squared.sqrt()
            } else {
                -self.motion / self.speed_squared.sqrt()
            };
            return Some((0.0, n.into()));
        }
        let fraction = best as f32;
        (fraction < limit).then(|| (fraction, normal.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Geometry;

    #[test]
    fn circles_use_combined_radius_and_strict_limit() {
        let c = Geometry::circle(0.5).hull().unwrap().poly();
        let cast = ShapeCast::new(&c.v, c.count, c.radius, V2::new(-3.0, 0.0), V2::new(4.0, 0.0));
        let xf = Transform::IDENTITY;
        assert_eq!(cast.hit(&c, xf, 1.0), Some((0.5, V2::new(-1.0, 0.0))));
        assert_eq!(cast.hit(&c, xf, 0.5), None);
        assert_eq!(cast.hit(&c, Transform { p: V2::new(0.0, 2.0), ..xf }, 1.0), None);
    }

    #[test]
    fn reflected_noncentral_shape_hits_face() {
        let v = Vertices::from_points(&[V2::ZERO, V2::new(2.0, 0.0)]);
        let cast = ShapeCast::new(&v, 2, 0.5, V2::new(-5.5, 0.0), V2::new(8.0, 0.0));
        let box_shape = Geometry::rectangle(2.0, 2.0).hull().unwrap().poly();
        assert_eq!(cast.hit(&box_shape, Transform::IDENTITY, 1.0), Some((0.25, V2::new(-1.0, 0.0))));
    }

    #[test]
    fn initial_touch_uses_face_but_deep_overlap_opposes_motion() {
        let box_shape = Geometry::rectangle(2.0, 2.0).hull().unwrap().poly();
        let motion = V2::new(1.0, 0.0);
        let cast = |p| ShapeCast::new(&Vertices::default(), 1, 0.0, p, motion);
        let hit = cast(V2::new(0.0, 1.004)).hit(&box_shape, Transform::IDENTITY, 0.0);
        assert_eq!(hit, Some((0.0, V2::new(0.0, 1.0))));
        assert_eq!(cast(V2::ZERO).hit(&box_shape, Transform::IDENTITY, 1.0), Some((0.0, -motion)));
    }
}
