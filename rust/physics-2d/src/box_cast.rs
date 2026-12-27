use std::mem::take;

use crate::admission::{valid, valid_vector};
use crate::collision::{LINEAR_SLOP, Vertices};
use crate::math::{Aabb, Transform, V2, dot, length, vmax, vmin};
use crate::shape_cast::ShapeCast;
use crate::types::shape_flags;
use crate::world::World;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxCast {
    pub half_size: V2,
    pub radius: f32,
    pub from: V2,
    pub translation: V2,
    pub ignore: i32,
    pub category: u32,
    pub mask: u32,
    pub one_way: bool,
    pub skips_separating: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CastHit {
    pub fraction: f32,
    pub normal: V2,
    pub body: i32,
    pub velocity: V2,
    pub one_way: bool,
}

impl BoxCast {
    fn is_valid(&self) -> bool {
        valid_vector(self.from)
            && valid_vector(self.translation)
            && length(self.translation) > 1e-9
            && valid_vector(self.half_size)
            && self.half_size.x >= 0.0
            && self.half_size.y >= 0.0
            && valid(self.radius)
            && self.radius >= 0.0
    }

    fn reach(&self) -> V2 {
        self.half_size + V2::splat(self.radius)
    }

    fn corners(&self) -> (Vertices, usize) {
        let V2 { x, y } = self.half_size;
        if x == 0.0 || y == 0.0 {
            let count = if self.half_size == V2::ZERO { 1 } else { 2 };
            return (Vertices::from_points(&[-self.half_size, self.half_size]), count);
        }
        (Vertices::from_points(&[-self.half_size, V2::new(x, -y), self.half_size, V2::new(-x, y)]), 4)
    }

    fn sinks_onto(&self, normal: V2, bounds: Aabb, radius: f32) -> bool {
        let half = self.half_size.x;
        normal.y <= -0.5
            && dot(self.translation, normal) < 0.0
            && self.from.y + self.reach().y <= bounds.lower.y
            && self.from.x + half > bounds.lower.x + radius
            && self.from.x - half < bounds.upper.x - radius
    }

    fn slope(&self, corners: &Vertices, count: usize, position: V2, radius: f32) -> Option<V2> {
        let double = |v: V2| (v.x as f64, v.y as f64);
        let ((from_x, from_y), (at_x, at_y)) = (double(self.from), double(position));
        let (half_x, half_y) = double(self.half_size);
        let reach = self.radius as f64 + radius as f64;
        let longest = self.translation.x.abs().max(self.translation.y.abs());
        let tolerance = longest.next_up() - longest;
        let mut nearest = LINEAR_SLOP as f64;
        let mut result = None;
        for i in 0..count {
            let ((x, y), (next_x, next_y)) = (double(corners.get(i)), double(corners.get((i + 1) % count)));
            let (edge_x, edge_y) = (next_x - x, next_y - y);
            if edge_x <= 0.0 || edge_y == 0.0 {
                continue;
            }
            let length_squared = edge_x * edge_x + edge_y * edge_y;
            let length = length_squared.sqrt();
            let normal = V2::new((edge_y / length) as f32, (-edge_x / length) as f32);
            if !(normal.y <= -0.5 && dot(self.translation, normal) < -tolerance) {
                continue;
            }
            let side = if edge_y > 0.0 { -half_x } else { half_x };
            let (corner_x, corner_y) = (from_x - at_x - x + side, from_y - at_y - y + half_y);
            let separation = (corner_x * edge_y + corner_y * -edge_x - reach * length) / length;
            let along = corner_x * edge_x + corner_y * edge_y;
            if (0.0..=nearest).contains(&separation) && along > 0.0 && along < length_squared {
                nearest = separation;
                result = Some(normal);
            }
        }
        result
    }
}

impl World {
    pub fn cast_box(&mut self, cast: &BoxCast) -> Option<CastHit> {
        if !cast.is_valid() {
            return None;
        }
        let (from, to) = (cast.from, cast.from + cast.translation);
        let area = Aabb { lower: vmin(from, to) - cast.reach(), upper: vmax(from, to) + cast.reach() };
        let mut found = take(&mut self.query_results);
        found.clear();
        self.static_tree.query(area, &mut found);
        self.dynamic_tree.query(area, &mut found);
        let (corners, count) = cast.corners();
        let shape_cast = ShapeCast::new(&corners, count, cast.radius, from, cast.translation);
        let mut best: Option<CastHit> = None;
        for &id in found.as_slice() {
            let limit = best.map_or(1.0, |hit| hit.fraction);
            if let Some(hit) = self.meet(cast, &shape_cast, id, limit) {
                best = Some(hit);
                if hit.fraction == 0.0 {
                    break;
                }
            }
        }
        self.query_results = found;
        best
    }

    fn meet(&self, cast: &BoxCast, shape_cast: &ShapeCast, id: i32, limit: f32) -> Option<CastHit> {
        let shape = &self.shapes[id as usize];
        let is_met = shape.body != cast.ignore
            && !shape.has(shape_flags::SENSOR)
            && shape.category & cast.mask != 0
            && cast.category & shape.mask != 0;
        let one_way = shape.has(shape_flags::ONE_WAY);
        if !is_met || (one_way && !cast.one_way) {
            return None;
        }
        let (sim, polygon) = (&self.sims[shape.body as usize], self.bodies().polygon(id));
        let transform = sim.transform();
        let (fraction, mut normal) = shape_cast.hit(&polygon, transform, limit)?;
        if one_way && fraction == 0.0 {
            if cast.translation.y <= 0.0 {
                return None;
            }
            let turned = polygon.v.transformed(Transform { p: V2::ZERO, q: transform.q });
            let count = if polygon.count > 1 { polygon.count } else { 0 };
            normal = match cast.slope(&turned, count, transform.p, polygon.radius) {
                Some(slope) => slope,
                None if cast.sinks_onto(normal, self.bodies().shape_aabb(id, transform), polygon.radius) => {
                    V2::new(0.0, -1.0)
                }
                None => return None,
            };
        } else if one_way && normal.y > -0.5 {
            return None;
        }
        let approach = dot(cast.translation, normal);
        if cast.skips_separating && fraction == 0.0 && approach >= -1e-5 * length(cast.translation) {
            return None;
        }
        let velocity = if sim.is_static() { V2::ZERO } else { self.states[shape.body as usize].v };
        Some(CastHit { fraction, normal, body: shape.body, velocity, one_way })
    }
}
