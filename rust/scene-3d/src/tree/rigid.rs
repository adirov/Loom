pub(crate) mod character;
pub(crate) mod constraints;
pub(crate) mod vehicle;
use super::*;
use loom_game::FixedClock;
use loom_physics::{
    deformables::ParticleCollider,
    limits::Limits as BodyLimits,
    math::{M3, Quat, Transform, V3, inv_rotate, rotate},
    shapes::Geometry,
    world::World,
    world_types::{BodyDef, BodyType, ShapeDef, WorldDef},
};
use std::collections::HashMap;
use vehicle::{Suspension, Vehicle, WheelSpec};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Form {
    Box,
    Sphere,
    Capsule,
    Cylinder,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Spec {
    pub character: Option<character::Settings>,
    pub drag: bool,
    pub suspension: Option<Suspension>,
    pub mass: Option<f32>,
    pub inertia: Option<V3>,
    pub body: BodyDef,
    pub shape: ShapeDef,
    pub form: Form,
    pub explicit_form: Option<Form>,
    pub pose: Pose,
    pub size: V,
}

struct Live {
    id: Id,
    key: u64,
    handle: i32,
    spec: Spec,
    character: Option<character::Character>,
    driven: bool,
    base: Transform,
}

#[derive(Default)]
pub(crate) struct Reports {
    pub collisions: Vec<(Id, Id, f32)>,
    pub sensors: Vec<(Id, Id)>,
    pub arrivals: Vec<Id>,
    pub settled: bool,
}

impl Reports {
    fn collect(&mut self, world: &World, live: &[Live]) {
        let owner = |h| live.iter().find(|b| b.handle == h).map(|b| b.id);
        for event in world.begin_contact_events().iter().take(16 - self.collisions.len()) {
            if let (Some(a), Some(b)) = (owner(event.body_a), owner(event.body_b)) {
                self.collisions.push((a, b, event.speed));
            }
        }
        for event in world.sensor_begin_events().iter().take(16 - self.sensors.len()) {
            if let (Some(a), Some(b)) = (owner(event.body_a), owner(event.body_b)) {
                self.sensors.push(if world.is_sensor(event.shape_a) { (a, b) } else { (b, a) });
            }
        }
    }
}

struct Grab {
    handle: i32,
    depth: f32,
    anchor: V3,
    target: V3,
}

impl Grab {
    fn apply(&self, world: &mut World) {
        let pose = world.transform(self.handle);
        let point = pose.p + rotate(pose.q, self.anchor);
        let a = (self.target - point) * 320. - world.linear_velocity(self.handle) * 28.;
        let magnitude = a.len();
        if magnitude > 0.001 {
            let factor = (700. / magnitude).min(1.) * world.mass(self.handle);
            world.apply_force(self.handle, a * factor, Some(point));
        }
    }
}

#[derive(Default)]
pub(crate) struct Bodies {
    grab: Option<Grab>,
    pub reports: Reports,
    pub contacts: bool,
    pub specs: HashMap<u64, Spec>,
    pub forms: HashMap<u64, Form>,
    pub constraints: constraints::Constraints,
    pub wheels: HashMap<u64, WheelSpec>,
    vehicles: std::collections::BTreeMap<i32, Vehicle>,
    old_wheels: Vec<Id>,
    pub gravity: V,
    world: Option<Box<World>>,
    live: Vec<Live>,
    handles: HashMap<u64, i32>,
    clock: Option<FixedClock>,
    tick_every: i64,
    tick_time: Option<f64>,
    stepped: bool,
}

pub(crate) fn rotation(world: Matrix) -> Quat {
    let [x, y, z, w] = loom_terrain_particles::rig_math::rotation(world);
    Quat::new(x, y, z, w)
}

fn interpolated_pose(world: &World, handle: i32, alpha: f32) -> Transform {
    #[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
    if let Some(body) = world.sims.get(handle as usize) {
        let components = |q: Quat| [q.x, q.y, q.z, q.w];
        let [x, y, z, w] =
            crate::apple_math::interpolate_rotation(components(body.q0), components(body.q), alpha);
        let q = Quat::new(x, y, z, w);
        let center = body.c0 + (body.c - body.c0) * alpha;
        return Transform::new(center - loom_physics::math::rotate(q, body.local_center), q);
    }
    world.interpolated_transform(handle, alpha)
}

fn matrix(pose: Transform, size: V) -> Matrix {
    let mut m = IDENTITY;
    #[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
    let axes = crate::apple_math::rotation_axes([pose.q.x, pose.q.y, pose.q.z, pose.q.w]);
    #[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
    let axes = loom_physics::math::M3::from_quat(pose.q)
        .cols
        .map(V3::to_array);
    for ((col, axis), s) in m.iter_mut().zip(axes).zip(size) {
        col[..3].copy_from_slice(&scale(axis, s));
    }
    m[3][..3].copy_from_slice(&pose.p.to_array());
    m
}

impl Form {
    fn geometry(self, h: V, limits: BodyLimits) -> Geometry {
        let [x, y, z] = h.map(|a| a.min(limits.max_extent));
        match self {
            Form::Box => Geometry::Box {
                half_extents: V3::new(x, y, z),
            },
            Form::Sphere => Geometry::Sphere {
                radius: ((x + y + z) / 3.).max(0.005),
            },
            Form::Capsule => Geometry::Capsule {
                radius: x.max(z),
                half_height: (y - x.max(z)).max(0.),
            },
            Form::Cylinder => {
                let count = (limits.max_hull_points / 2).clamp(6, 16);
                let mut points = Vec::with_capacity(count * 2);
                for i in 0..count {
                    let angle = i as f32 / count as f32 * 2. * PI;
                    for b in [-y, y] {
                        points.push(V3::new(angle.cos() * x, b, angle.sin() * z));
                    }
                }
                Geometry::Hull { points }
            }
        }
    }
}

impl Trust {
    pub(crate) fn body_limits(self) -> BodyLimits {
        match self {
            Trust::App => BodyLimits::APP,
            Trust::User => BodyLimits::USER,
            Trust::Untrusted => BodyLimits::UNTRUSTED,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct BodyState {
    pub position: V,
    pub center: V,
    pub rotation: V4,
    pub velocity: V,
    pub spin: V,
    pub forward: V,
    pub up: V,
    pub right: V,
    pub mass: f32,
    pub awake: bool,
}

impl Snapshot<'_> {
    pub fn has_bodies(&self) -> bool {
        !self.data.bodies.live.is_empty()
    }

    pub(crate) fn fixed_time(&self) -> f64 {
        let bodies = &self.data.bodies;
        bodies
            .tick_time
            .unwrap_or_else(|| bodies.clock.as_ref().map_or(0., FixedClock::time))
    }
    pub(crate) fn shape_cast(
        &self,
        radius: f32,
        start: V3,
        end: V3,
        mask: u32,
    ) -> Option<(Id, f32, V3)> {
        use loom_physics::world_types::QueryShape;
        let bodies = &self.data.bodies;
        let d = end - start;
        if d.len() <= 0. || d.len() >= 10_000. {
            return None;
        }
        let shape = QueryShape::Sphere {
            radius: radius.clamp(0.001, 100.),
        };
        let hit = bodies.world.as_ref()?.shape_cast(
            shape,
            Transform::new(start, Quat::IDENTITY),
            d,
            mask,
        )?;
        let owner = bodies.live.iter().find(|item| item.handle == hit.body)?;
        Some((owner.id, hit.fraction, hit.normal))
    }
    pub(crate) fn contacts(&self, id: Id, mut push: impl FnMut(Option<Id>, V, V, f32)) {
        let bodies = &self.data.bodies;
        let Some(world) = bodies.world.as_ref() else {
            return;
        };
        let Some(&handle) = self.key(id).and_then(|key| bodies.handles.get(&key)) else {
            return;
        };
        let mut count = 0;
        world.visit_touching(handle, |other, normal, point, impulse| {
            if count < 16 {
                let target = bodies
                    .live
                    .iter()
                    .find(|item| item.handle == other)
                    .map(|item| item.id);
                push(target, normal.to_array(), point.to_array(), impulse);
                count += 1;
            }
        })
    }

    pub(crate) fn raycast(&self, start: V3, end: V3, mask: u32) -> Option<(Id, f32, V3)> {
        let bodies = &self.data.bodies;
        let hit = bodies.world.as_ref()?.ray_cast_closest(start, end, mask)?;
        let owner = bodies.live.iter().find(|item| item.handle == hit.body)?;
        (hit.fraction < 1.).then_some((owner.id, hit.fraction, hit.normal))
    }

    pub(crate) fn body(&self, id: Id) -> Option<BodyState> {
        let bodies = &self.data.bodies;
        let world = bodies.world.as_ref()?;
        let &handle = bodies.handles.get(&self.key(id)?)?;
        if !world.is_valid(handle) {
            return None;
        }
        let q = world.rotation(handle);
        let axis = |v| loom_physics::math::rotate(q, V3::from_array(v)).to_array();
        Some(BodyState {
            position: world.position(handle).to_array(),
            center: world.center(handle).to_array(),
            rotation: [q.x, q.y, q.z, q.w],
            velocity: world.linear_velocity(handle).to_array(),
            spin: world.angular_velocity(handle).to_array(),
            forward: axis([0., 0., -1.]),
            up: axis([0., 1., 0.]),
            right: axis([1., 0., 0.]),
            mass: world.mass(handle),
            awake: world.is_awake(handle),
        })
    }
}

impl Scene {
    pub(crate) fn fixed_timing(&mut self, scale: f64, rate: f64) {
        let scale = if self.trust == Trust::Untrusted {
            scale.min(1.)
        } else {
            scale
        };
        let cap = self.limits.ticks;
        let rate = if cap > 0 { rate.min(cap as f64) } else { rate };
        let bodies = &mut self.data.bodies;
        let clock = bodies.clock.get_or_insert_with(|| FixedClock::new(60, 4));
        clock.set_time_scale(scale);
        clock.set_max_steps((4 * clock.time_scale().ceil() as i64).clamp(4, 16));
        bodies.tick_every = FixedClock::ticks_every(clock.hz(), rate);
    }

    pub fn fixed_steps(
        &mut self,
        elapsed: f64,
    ) -> impl Iterator<Item = Option<(f64, f64)>> + use<> {
        let bodies = &mut self.data.bodies;
        let clock = bodies.clock.get_or_insert_with(|| FixedClock::new(60, 4));
        let count = clock.advance(elapsed);
        bodies.stepped = true;
        let every = bodies.tick_every.max(1);
        let interval = every.min(clock.hz()) as f64 / clock.hz() as f64;
        let end = clock.steps();
        let time = clock.time();
        let dt = clock.dt();
        (end - count..end).map(move |index| {
            (index % every == 0).then_some((time - (end - index - 1) as f64 * dt, interval))
        })
    }

    pub fn set_tick_time(&mut self, time: Option<f64>) {
        self.data.bodies.tick_time = time;
    }

    pub fn step_physics(&mut self) {
        let bodies = &mut self.data.bodies;
        if let (Some(world), Some(clock)) = (&mut bodies.world, &bodies.clock) {
            Bodies::step(world, &mut bodies.live, &mut bodies.reports, bodies.grab.as_ref(), &mut bodies.vehicles, clock.dt() as f32);
            bodies.reports.collect(world, &bodies.live);
        }
    }

    pub(crate) fn reset_bodies(&mut self) {
        let d = &mut self.data;
        for item in std::mem::take(&mut d.bodies.live) {
            if d.driven.remove(&item.id).is_some()
                && let Some(i) = d.resolve(item.id)
            {
                d.queue(i);
            }
        }
        for v in std::mem::take(&mut d.bodies.vehicles).into_values() {
            for id in v.ids() {
                if d.driven.remove(&id).is_some()
                    && let Some(i) = d.resolve(id)
                {
                    d.queue(i);
                }
            }
        }
        d.physics_awake = false;
        d.bodies.reports = Reports::default();
        d.bodies.constraints.reset();
        d.bodies.handles.clear();
        d.bodies.world = None;
        d.bodies.grab = None;
        if let Some(clock) = &mut d.bodies.clock {
            clock.reset();
        }
    }
}

impl Bodies {
    pub(crate) fn pointer(&mut self, phase: u32, ray: Option<(V, V)>) -> bool {
        if phase >= 2 { return self.grab.take().is_some(); }
        let (Some((o, d)), Some(world)) = (ray, self.world.as_mut()) else { return false };
        let (o, d) = (V3::from_array(o), V3::from_array(d));
        if phase == 0 {
            self.grab = None;
            let Some(hit) = world.ray_cast_closest(o, o + d * 10000., u32::MAX) else { return false };
            if !self.live.iter().any(|b| b.handle == hit.body && b.spec.drag) { return false; }
            let pose = world.transform(hit.body);
            self.grab = Some(Grab {
                handle: hit.body, depth: hit.fraction * 10000.,
                anchor: inv_rotate(pose.q, hit.point - pose.p), target: hit.point,
            });
            world.wake(hit.body);
        } else if let Some(grab) = &mut self.grab {
            grab.target = o + d * grab.depth;
        } else { return false; }
        true
    }

    pub(crate) fn navigate(&mut self, key: u64, navigation: &mut Navigation, to: V, speed: f32) -> bool {
        let Some(item) = self.live.iter_mut().find(|item| item.key == key) else { return false };
        let (Some(c), Some(world)) = (&mut item.character, &mut self.world) else { return false };
        let from = world.position(item.handle).to_array();
        c.walk = V3::ZERO;
        c.route = navigation.path(from, to).map(|path| crate::game::Agent::new(item.handle as u32, path, speed));
        world.wake(item.handle);
        true
    }

    pub(crate) fn jump(&mut self, key: u64, speed: Option<f32>) -> bool {
        let Some(item) = self.live.iter_mut().find(|item| item.key == key) else { return false };
        let (Some(c), Some(settings), Some(world)) = (&mut item.character, item.spec.character, &mut self.world) else { return false };
        c.jump(speed.unwrap_or(settings.jump));
        world.wake(item.handle);
        true
    }

    pub(crate) fn wake(&mut self) {
        if let Some(world) = self.world.as_mut() {
            for item in &self.live {
                world.wake(item.handle);
            }
        }
    }

    pub(crate) fn command(&mut self, key: u64, name: &str, v: V, point: Option<V>) -> bool {
        let Some(world) = self.world.as_mut() else {
            return false;
        };
        let Some(&handle) = self.handles.get(&key) else {
            return false;
        };
        if name == "g3d.walk" {
            let Some(c) = self.live.iter_mut().find(|b| b.handle == handle).and_then(|b| b.character.as_mut()) else { return false };
            c.walk = V3::new(v[0].clamp(-100., 100.), 0., v[2].clamp(-100., 100.));
            c.route = None;
            world.wake(handle);
            return true;
        }
        if name == "g3d.drive" {
            let Some(vehicle) = self.vehicles.get_mut(&handle) else {
                return false;
            };
            vehicle.drive(v);
            world.wake(handle);
            return true;
        }
        let v = V3::from_array(v);
        match name {
            "g3d.force" => world.apply_force(handle, v, point.map(V3::from_array)),
            "g3d.applyImpulse" => world.apply_linear_impulse(handle, v, point.map(V3::from_array)),
            "g3d.torque" => world.apply_torque(handle, v),
            "g3d.angularImpulse" => world.apply_angular_impulse(handle, v),
            "g3d.setSpin" => world.set_angular_velocity(handle, v),
            "g3d.push" => world.set_linear_velocity(handle, world.linear_velocity(handle) + v),
            "g3d.impulse" => world.apply_linear_impulse(handle, v, None),
            "g3d.setVelocity" => world.set_linear_velocity(handle, v),
            "g3d.spin" => {
                world.set_angular_velocity(handle, world.angular_velocity(handle) + v * (PI / 180.))
            }
            "g3d.place" => {
                world.set_transform(handle, v, world.rotation(handle));
                world.set_linear_velocity(handle, V3::ZERO);
                world.set_angular_velocity(handle, V3::ZERO);
            }
            _ => return false,
        }
        world.wake(handle);
        true
    }

    pub(super) fn present(&self) -> bool {
        !self.specs.is_empty() || !self.live.is_empty()
    }
    pub(super) fn colliders(&self) -> Vec<ParticleCollider> {
        let Some(world) = self.world.as_ref() else {
            return Vec::new();
        };
        world
            .particle_colliders(64, false)
            .into_iter()
            .filter(|s| !s.sensor)
            .map(|s| ParticleCollider {
                center: s.pose.p,
                half: s.half,
                rotation: s.pose.q,
                rounded: s.radius,
                category: s.category,
                mask: s.mask,
                one_way: false,
                is_3d: true,
            })
            .collect()
    }

    fn insert(
        world: &mut World,
        spec: Spec,
        t: &Tables,
        specs: &HashMap<u64, Spec>,
        forms: &HashMap<u64, Form>,
        index: usize,
        placed: Placed,
    ) -> Option<(i32, Option<character::Character>)> {
        let node = t.nodes[index];
        let mut def = spec.body;
        def.position = V3::from_array(xyz(placed.world[3]));
        def.rotation = rotation(placed.world);
        if let Some(bounds) = node.shape {
            let axes: [f32; 3] =
                std::array::from_fn(|i| length(xyz(placed.world[i])) * node.size[i].abs());
            if !axes.iter().all(|s| s.is_finite() && *s > 1e-6) {
                return None;
            }
            let mut shape = spec.shape;
            let mut center = mul(scale(add(bounds.lo, bounds.hi), 0.5), axes);
            let mut half = mul(scale(sub(bounds.hi, bounds.lo), 0.5), axes);
            for i in 0..3 {
                if half[i] < 0.05 {
                    center[i] -= 0.05 - half[i];
                    half[i] = 0.05;
                }
            }
            shape.position = V3::from_array(center);
            let geometry = spec.form.geometry(half, world.def.limits);
            let handle = world.create_body(def);
            if handle < 0 {
                return None;
            }
            if world.add_shape(handle, &geometry, shape) < 0 {
                world.destroy_body(handle);
                return None;
            }
            if spec.mass.is_some() || spec.inertia.is_some() {
                world.set_mass(handle, spec.mass, spec.inertia);
            }
            return Some((handle, character::Character::new(spec, shape.position, half, world.def.limits)));
        }
        let pose = Transform::new(def.position, def.rotation);
        let mut parts: Vec<(V3, [f32; 3], Quat, Form)> = Vec::new();
        let mut stack = Vec::new();
        let mut child = t.links[index].first;
        while child != NONE {
            stack.push((child, placed.world));
            child = t.links[child].next;
        }
        while let Some((d, parent_world)) = stack.pop() {
            if !t.links[d].alive {
                continue;
            }
            let d_node = t.nodes[d];
            let d_world = if t.links[d].queued {
                multiply(parent_world, d_node.pose.matrix())
            } else {
                t.placed[d].world
            };
            let mut next = t.links[d].first;
            while next != NONE {
                stack.push((next, d_world));
                next = t.links[next].next;
            }
            if t.keys[d].is_some_and(|k| specs.contains_key(&k)) {
                continue;
            }
            let Some(bounds) = d_node.shape else {
                continue;
            };
            let cols = [0, 1, 2].map(|a| {
                inv_rotate(
                    pose.q,
                    V3::from_array(scale(xyz(d_world[a]), d_node.size[a])),
                )
            });
            let lens = cols.map(V3::len);
            if !lens.iter().all(|s| s.is_finite() && *s > 1e-6) {
                continue;
            }
            let mut rel = IDENTITY;
            for a in 0..3 {
                rel[a][..3].copy_from_slice(&(cols[a] / lens[a]).to_array());
            }
            let rot = rotation(rel);
            let mid = scale(add(bounds.lo, bounds.hi), 0.5);
            let mut center = pose.inv_apply(V3::from_array(xyz(d_world[3])))
                + cols[0] * mid[0]
                + cols[1] * mid[1]
                + cols[2] * mid[2];
            let mut half = [0, 1, 2].map(|a| (bounds.hi[a] - bounds.lo[a]) * 0.5 * lens[a]);
            for a in 0..3 {
                if half[a] < 0.05 {
                    let axis = rotate(
                        rot,
                        V3::new(
                            f32::from(u8::from(a == 0)),
                            f32::from(u8::from(a == 1)),
                            f32::from(u8::from(a == 2)),
                        ),
                    );
                    center = center - axis * (0.05 - half[a]);
                    half[a] = 0.05;
                }
            }
            let form = t.keys[d]
                .and_then(|k| forms.get(&k).copied())
                .unwrap_or(Form::Box);
            parts.push((center, half, rot, form));
        }
        if let Some(explicit) = spec.explicit_form
            && !parts.is_empty()
        {
            if parts.len() == 1 {
                parts[0].3 = explicit;
            } else {
                let mut lo = V3::new(f32::MAX, f32::MAX, f32::MAX);
                let mut hi = V3::new(-f32::MAX, -f32::MAX, -f32::MAX);
                for &(center, half, rot, _) in &parts {
                    let r = M3::from_quat(rot).cols;
                    let extent = V3::new(
                        r[0].x.abs() * half[0] + r[1].x.abs() * half[1] + r[2].x.abs() * half[2],
                        r[0].y.abs() * half[0] + r[1].y.abs() * half[1] + r[2].y.abs() * half[2],
                        r[0].z.abs() * half[0] + r[1].z.abs() * half[1] + r[2].z.abs() * half[2],
                    );
                    lo = lo.min(center - extent);
                    hi = hi.max(center + extent);
                }
                parts.clear();
                parts.push(((lo + hi) * 0.5, ((hi - lo) * 0.5).to_array(), Quat::IDENTITY, explicit));
            }
        }
        let handle = world.create_body(def);
        if handle < 0 {
            return None;
        }
        let added = if parts.len() > 1 {
            let shapes: Vec<_> = parts
                .iter()
                .map(|&(center, half, rot, form)| {
                    let mut shape = spec.shape;
                    shape.position = center;
                    shape.rotation = rot;
                    (form.geometry(half, world.def.limits), shape)
                })
                .collect();
            world
                .add_shapes(handle, &shapes)
                .into_iter()
                .filter(|&id| id >= 0)
                .count()
        } else if let Some(&(center, half, rot, form)) = parts.first() {
            let mut shape = spec.shape;
            shape.position = center;
            shape.rotation = rot;
            usize::from(world.add_shape(handle, &form.geometry(half, world.def.limits), shape) >= 0)
        } else {
            0
        };
        if added == 0 {
            let mut shape = spec.shape;
            shape.position = V3::ZERO;
            shape.rotation = Quat::IDENTITY;
            let fallback = Geometry::Box {
                half_extents: V3::new(0.05, 0.05, 0.05),
            };
            if world.add_shape(handle, &fallback, shape) < 0 {
                world.destroy_body(handle);
                return None;
            }
        }
        if spec.mass.is_some() || spec.inertia.is_some() {
            world.set_mass(handle, spec.mass, spec.inertia);
        }
        let character = parts.first().and_then(|&(offset, half, _, _)| character::Character::new(spec, offset, half, world.def.limits));
        Some((handle, character))
    }

    fn step(world: &mut World, live: &mut [Live], reports: &mut Reports, grab: Option<&Grab>, vehicles: &mut std::collections::BTreeMap<i32, Vehicle>, dt: f32) {
        if let Some(grab) = grab { grab.apply(world); }
        for vehicle in vehicles.values_mut() {
            vehicle.step(world, dt)
        }
        for item in live {
            if let Some(c) = &mut item.character && c.step(world, item.handle, item.spec, dt) && reports.arrivals.len() < 16 {
                reports.arrivals.push(item.id);
            }
        }
        world.step(dt, 4);
    }

    pub(super) fn advance(&mut self, t: &mut Tables, trust: Trust, dt: f32, time: f32) {
        let stepped = std::mem::take(&mut self.stepped);
        if self.specs.is_empty() && self.live.is_empty() {
            return;
        }
        let gravity = V3::from_array(self.gravity);
        let world = self.world.get_or_insert_with(|| {
            let mut def = WorldDef::new(gravity);
            def.limits = trust.body_limits();
            def.workers = 1;
            Box::new(World::new(def))
        });
        if world.def.gravity != gravity {
            world.def.gravity = gravity;
            for item in &self.live {
                world.wake(item.handle);
            }
        }
        self.old_wheels
            .extend(self.vehicles.values().flat_map(Vehicle::ids));
        self.live.retain(|item| {
            if self.specs.get(&item.key) == Some(&item.spec)
                && t.resolve(item.id).is_some_and(|i| t.placed[i].shown || item.spec.shape.is_sensor)
            {
                return true;
            }
            self.vehicles.remove(&item.handle);
            self.handles.remove(&item.key);
            if self.grab.as_ref().is_some_and(|g| g.handle == item.handle) { self.grab = None; }
            world.destroy_body(item.handle);
            if t.driven.remove(&item.id).is_some()
                && let Some(i) = t.resolve(item.id)
            {
                t.queue(i);
            }
            false
        });
        self.constraints.prune(world, &self.handles);
        if self.live.len() < self.specs.len() {
            for i in 0..t.keys.len() {
                let Some(key) = t.keys[i] else { continue };
                let Some(&spec) = self.specs.get(&key) else {
                    continue;
                };
                if !t.links[i].alive || (!t.placed[i].shown && !spec.shape.is_sensor) || self.handles.contains_key(&key) {
                    continue;
                }
                let mut placed = t.placed[i];
                if t.links[i].queued {
                    let local = t.nodes[i].pose.matrix();
                    let parent = t.links[i].parent;
                    placed.world = if parent == NONE {
                        local
                    } else {
                        multiply(t.placed[parent].world, local)
                    };
                }
                if spec.character.is_some() && self.live.iter().filter(|item| item.character.is_some()).count() >= 16 { continue; }
                let Some((handle, character)) =
                    Self::insert(world, spec, t, &self.specs, &self.forms, i, placed)
                else {
                    continue;
                };
                let driven = match spec.body.body_type {
                    BodyType::Dynamic => true,
                    BodyType::Kinematic => {
                        character.is_some() || spec.body.linear_velocity != V3::ZERO
                            || spec.body.angular_velocity != V3::ZERO
                    }
                    BodyType::Static => false,
                };
                self.handles.insert(key, handle);
                if let Some(spec) = spec.suspension
                    && self.vehicles.len() < 8
                {
                    self.vehicles
                        .insert(handle, Vehicle::new(key, handle, spec));
                }
                self.live.push(Live {
                    base: world.transform(handle),
                    id: t.id(i),
                    key,
                    handle,
                    spec,
                    character,
                    driven,
                });
            }
        }
        self.constraints.connect(world, &self.handles, &self.live);
        if !self.vehicles.is_empty() {
            for item in &self.live {
                if let Some(v) = self.vehicles.get_mut(&item.handle) {
                    v.attach(t, &self.wheels, world.def.limits, item.base);
                }
            }
        }
        for id in self.old_wheels.drain(..) {
            if !self.vehicles.values().any(|v| v.ids().any(|i| i == id))
                && t.driven.remove(&id).is_some()
                && let Some(i) = t.resolve(id)
            {
                t.queue(i)
            }
        }
        let clock = self.clock.get_or_insert_with(|| FixedClock::new(60, 4));
        if !stepped {
            for _ in 0..clock.advance(f64::from(dt)) {
                Self::step(world, &mut self.live, &mut self.reports, self.grab.as_ref(), &mut self.vehicles, clock.dt() as f32);
                self.reports.collect(world, &self.live);
            }
        }
        let was_awake = t.physics_awake;
        t.physics_awake = self.grab.is_some();
        for item in &self.live {
            if !item.driven {
                continue;
            }
            let awake = item.character.as_ref().map_or_else(|| world.is_awake(item.handle), |c| {
                c.route.is_some() || world.linear_velocity(item.handle) != V3::ZERO || c.in_motion()
            });
            let xf = interpolated_pose(world, item.handle, if awake { clock.alpha() } else { 1. });
            if dt > 0.
                && let Some(v) = self.vehicles.get(&item.handle)
            {
                v.draw(t, xf);
            }
            let transform = matrix(xf, item.spec.pose.scale);
            t.physics_awake |= awake;
            if t.driven.insert(item.id, transform) != Some(transform) {
                t.queue(item.id.index as usize);
            }
        }
        self.reports.settled |= was_awake && !t.physics_awake;
        if !t.roots.is_empty() {
            let before = t.changed.len();
            t.update(time);
            for &i in &t.changed[..before] {
                t.links[i].marked = true;
            }
            let mut n = before;
            for i in before..t.changed.len() {
                let index = t.changed[i];
                if !t.links[index].marked {
                    t.changed[n] = index;
                    n += 1;
                }
            }
            t.changed.truncate(n);
            for &i in &t.changed[..before] {
                t.links[i].marked = false;
            }
        }
    }
}
