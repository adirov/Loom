use std::mem::take;

use crate::collision::{LINEAR_SLOP, Poly, Vertices};
use crate::contacting::Contacting;
use crate::distance::distance;
use crate::math::{Aabb, Transform, dot, even_rotation, length, max, relative_angle, rotate};
use crate::physics_world::body_flags::BULLET;
use crate::support::ContactView;
use crate::types::{BodySim, shape_flags};
use crate::world::{World, should_collide};

struct Sweep<'a> {
    work: &'a Contacting,
    view: ContactView<'a>,
    body: i32,
    from: Transform,
    to: Transform,
}

impl Sweep<'_> {
    fn bounds(&self) -> Option<Aabb> {
        let mut bounds: Option<Aabb> = None;
        self.each_solid(|id| {
            let bodies = &self.view.bodies;
            let swept = bodies.shape_aabb(id, self.from).union(bodies.shape_aabb(id, self.to));
            bounds = Some(bounds.map_or(swept, |b| b.union(swept)));
        });
        bounds
    }

    fn each_solid(&self, mut visit: impl FnMut(i32)) {
        let mut id = self.sim().first_shape;
        while id != -1 {
            let shape = &self.view.bodies.shapes[id as usize];
            if !shape.has(shape_flags::SENSOR) {
                visit(id);
            }
            id = shape.next;
        }
    }

    fn sim(&self) -> &BodySim {
        &self.view.bodies.sims[self.body as usize]
    }

    fn passes_one_way(&self, shape: i32, other: i32, other_xf: Transform) -> bool {
        let bodies = &self.view.bodies;
        bodies.shapes[other as usize].has(shape_flags::ONE_WAY)
            && (self.to.p.y < self.from.p.y
                || bodies.shape_aabb(shape, self.from).upper.y
                    > bodies.shape_aabb(other, other_xf).lower.y + 2.0 * LINEAR_SLOP)
    }

    fn hit(&self, other: i32, least: &mut f32) {
        let bodies = &self.view.bodies;
        let obstacle = &bodies.shapes[other as usize];
        if obstacle.body == self.body || obstacle.has(shape_flags::SENSOR) {
            return;
        }
        let owner = &bodies.sims[obstacle.body as usize];
        if owner.is_dynamic() && bodies.states[obstacle.body as usize].flags() & BULLET != 0 {
            return;
        }
        let other_xf = owner.transform();
        let polygon = bodies.polygon(other);
        self.each_solid(|id| {
            if !should_collide(&bodies.shapes[id as usize], obstacle, bodies.sims, &self.work.joints)
                || self.passes_one_way(id, other, other_xf)
            {
                return;
            }
            let blocker = polygon.v.transformed(other_xf);
            let t = time_of_impact(
                &bodies.polygon(id),
                self.sim(),
                &blocker,
                (polygon.count, polygon.radius),
                *least,
            );
            let covered = || {
                let Contacting { static_tree, pairs, .. } = self.work;
                owner.is_static() && self.view.is_behind_touched_face(other, id, static_tree, pairs, self.from)
            };
            if t < *least && !covered() {
                *least = t;
            }
        });
    }
}

fn time_of_impact(
    shape: &Poly,
    sim: &BodySim,
    obstacle: &Vertices,
    (obstacle_count, obstacle_radius): (usize, f32),
    t_max: f32,
) -> f32 {
    let target = LINEAR_SLOP;
    let tolerance = 0.25 * LINEAR_SLOP;
    let path = sim.c - sim.c0;
    let extent = (0..shape.count).fold(0.0, |e, i| max(e, length(shape.v.get(i) - sim.local_center)));
    let turning = relative_angle(sim.q, sim.q0).abs() * (extent + shape.radius);
    let bound = length(path) + turning;
    if bound <= 1e-9 || bound.is_nan() {
        return 1.0;
    }
    let (mut t, mut size, mut core) = (0.0, 1.0, shape.v);
    for _ in 0..30 {
        let q = even_rotation(sim.q0, sim.q, t);
        let c = sim.c0 + path * t;
        let xf = Transform { p: c - rotate(q, sim.local_center), q };
        let (own, other, apart) = distance(&core.transformed(xf), shape.count, obstacle, obstacle_count);
        let d = apart - shape.radius * size - obstacle_radius;
        if d <= target + tolerance {
            if t > 0.0 {
                return t;
            }
            if size < 0.02 {
                return 1.0;
            }
            size *= 0.7;
            core = shape.v.shrunk(size, shape.count);
            continue;
        }
        let approach = if size == 1.0 { bound } else { max(0.0, dot(path, other - own)) / apart + turning };
        t += (d - target) / approach;
        if t >= t_max {
            return 1.0;
        }
    }
    t
}

impl Contacting {
    pub fn sweep(&self, body: i32, visit_dynamic: bool) -> f32 {
        let sim = &self.sims[body as usize];
        let sweep = Sweep {
            work: self,
            view: ContactView { bodies: self.bodies(), contacts: &self.contacts },
            body,
            from: sim.earlier_transform(),
            to: sim.transform(),
        };
        let mut least = 1.0;
        if let Some(bounds) = sweep.bounds() {
            self.static_tree.visit(bounds, |id| sweep.hit(id, &mut least));
            if visit_dynamic && self.states[body as usize].flags() & BULLET != 0 {
                self.dynamic_tree.visit(bounds, |id| sweep.hit(id, &mut least));
            }
        }
        least
    }
}

impl World {
    pub(crate) fn continuous(&mut self) {
        self.sweep_fast();
        let fast = take(&mut self.fast);
        for (k, &body) in fast.iter().enumerate() {
            let t = self.contacting.work.swept(k);
            if t < 1.0 {
                let s = &mut self.sims[body as usize];
                s.q = even_rotation(s.q0, s.q, t);
                s.c = s.c0 + (s.c - s.c0) * t;
            }
            self.update_body_aabbs(body, 0.0);
        }
        self.fast = fast;
    }
}
