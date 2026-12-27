use std::mem::take;
use std::sync::Arc;

use crate::admission::{MAX_GEOMETRY_ROWS, MAX_SHAPES, WorldDef, valid, valid_vector};
use crate::body_islands::BodyIslands;
use crate::box_tree::BoxTree;
use crate::changes::Changes;
use crate::collision::{AABB_MARGIN, Poly, SPECULATIVE_DISTANCE};
use crate::contacting::Contacting;
use crate::crew::Shift;
use crate::geometry::{Geometry, Hull, MAX_POLYGON_VERTICES};
use crate::joint_plan::JointPlan;
use crate::joints::Joint;
use crate::lanes::LANES;
use crate::math::{
    Aabb, Transform, V2, angle, cross, cross_sv, dot, length_squared, max, min, nlerp_rotation, rotate, rotation,
};
use crate::pair_map::PairMap;
use crate::physics_buffer::{PhysicsBuffer, push_tight};
use crate::physics_world::body_flags::{ALIVE, AWAKE, BULLET, DYNAMIC, FIXED_ROTATION, KINEMATIC, SLEEP_ENABLED};
use crate::physics_world::{IslandState, contact_flags};
use crate::polygons::Polygons;
use crate::shape_bounds::{bounds, shape_aabb};
use crate::shared_state::SharedState;
use crate::solving::Solving;
use crate::step::Profile;
use crate::touches::Contacts;
use crate::types::{BodyDef, BodySim, BodyState, BodyType, ContactEvent, Shape, ShapeDef, shape_flags};

#[derive(Clone, Copy, Debug)]
pub(crate) struct StaticContact {
    pub contact: i32,
    pub previous: i32,
}

#[derive(Debug, Default)]
pub struct World {
    pub(crate) def: WorldDef,
    pub(crate) states: Vec<SharedState>,
    pub(crate) sims: Vec<BodySim>,
    pub(crate) free_bodies: Vec<i32>,
    pub(crate) shapes: Vec<Shape>,
    pub(crate) polygons: Polygons,
    pub(crate) free_shapes: Vec<i32>,
    pub(crate) geometry_rows: usize,
    pub(crate) contacts: Contacts,
    pub(crate) pairs: PairMap,
    pub(crate) static_tree: BoxTree,
    pub(crate) dynamic_tree: BoxTree,
    pub(crate) moves: Vec<i32>,
    pub(crate) contacting: Arc<Shift<Contacting>>,
    pub(crate) found_pairs: Vec<(i32, i32)>,
    pub(crate) query_results: PhysicsBuffer<i32>,
    pub(crate) awake: PhysicsBuffer<i32>,
    pub(crate) fast: Vec<i32>,
    pub(crate) solving: Arc<Shift<Solving>>,
    pub(crate) solved_contacts: PhysicsBuffer<i32>,
    pub(crate) results: Vec<u8>,
    pub(crate) static_contacts: Vec<StaticContact>,
    pub(crate) last_static_contact: Vec<i32>,
    pub(crate) joints: Vec<Joint>,
    pub(crate) free_joints: Vec<i32>,
    pub(crate) active_joints: PhysicsBuffer<i32>,
    pub(crate) joint_plan: JointPlan,
    pub(crate) islands: BodyIslands,
    pub(crate) begin_events: Vec<ContactEvent>,
    pub(crate) end_events: Vec<ContactEvent>,
    pub(crate) sensor_begin_events: Vec<ContactEvent>,
    pub(crate) sensor_end_events: Vec<ContactEvent>,
    pub(crate) ground: Option<i32>,
    pub(crate) body_count: usize,
    pub(crate) awake_body_count: usize,
    pub(crate) step_count: usize,
    pub(crate) profiling: bool,
    pub(crate) profile: Profile,
    pub(crate) changes: Changes,
    last_admission_error: Option<&'static str>,
}

#[derive(Clone, Copy)]
pub(crate) struct Bodies<'a> {
    pub states: &'a [SharedState],
    pub sims: &'a [BodySim],
    pub shapes: &'a [Shape],
    pub polygons: &'a Polygons,
}

impl Bodies<'_> {
    #[inline]
    pub fn shape_aabb(&self, shape: i32, xf: Transform) -> Aabb {
        let corners = self.polygons.first(shape);
        let s = &self.shapes[shape as usize];
        if s.count as usize > LANES {
            return self.large_aabb(shape, xf);
        }
        bounds(s, |i| corners.corner(i), xf)
    }

    #[cold]
    fn large_aabb(&self, id: i32, xf: Transform) -> Aabb {
        shape_aabb(&self.shapes[id as usize], &self.polygon(id), xf)
    }

    #[inline]
    pub fn polygon(&self, shape: i32) -> Poly {
        self.polygons.get(shape, &self.shapes[shape as usize])
    }

    #[inline]
    pub fn sim_of(&self, shape: i32) -> &BodySim {
        &self.sims[self.shapes[shape as usize].body as usize]
    }
}

pub(crate) fn should_collide(a: &Shape, b: &Shape, sims: &[BodySim], joints: &[Joint]) -> bool {
    if a.body == b.body || a.category & b.mask == 0 || b.category & a.mask == 0 {
        return false;
    }
    if a.flags & b.flags & shape_flags::SENSOR != 0 {
        return false;
    }
    let (sa, sb) = (&sims[a.body as usize], &sims[b.body as usize]);
    if !sa.is_dynamic() && !sb.is_dynamic() {
        let sensor = (a.flags | b.flags) & shape_flags::SENSOR != 0;
        if !sensor || (sa.kind != BodyType::Kinematic && sb.kind != BodyType::Kinematic) {
            return false;
        }
    }
    let mut joint = sa.first_joint;
    while joint != -1 {
        let j = &joints[joint as usize];
        if !j.collide_connected && j.connects(a.body, b.body) {
            return false;
        }
        joint = j.next(a.body);
    }
    true
}

impl World {
    pub fn new(def: WorldDef) -> Self {
        Self { def: def.validated(), ..Self::default() }
    }

    pub fn def(&self) -> &WorldDef {
        &self.def
    }

    pub fn configure(&mut self, def: WorldDef) {
        self.def = def.validated();
    }

    pub fn set_gravity(&mut self, gravity: V2) {
        self.configure(WorldDef { gravity, ..self.def });
    }

    pub(crate) fn bodies(&self) -> Bodies<'_> {
        Bodies { states: &self.states, sims: &self.sims, shapes: &self.shapes, polygons: &self.polygons }
    }

    #[cold]
    pub(crate) fn reject(&mut self, error: &'static str) -> i32 {
        self.last_admission_error = Some(error);
        -1
    }

    pub fn last_admission_error(&self) -> Option<&'static str> {
        self.last_admission_error
    }

    pub fn create_body(&mut self, d: &BodyDef) -> i32 {
        self.insert_body(d, false)
    }

    pub(crate) fn insert_body(&mut self, d: &BodyDef, is_ground: bool) -> i32 {
        let occupied = self.body_count - usize::from(self.ground.is_some());
        let numbers =
            [d.angle, d.angular_velocity, d.linear_damping, d.angular_damping, d.gravity_scale];
        if !(is_ground || (occupied as isize) < self.def.max_bodies)
            || !valid_vector(d.position)
            || !valid_vector(d.linear_velocity)
            || !numbers.into_iter().all(valid)
        {
            return self.reject("Invalid body definition or body limit reached");
        }
        let moving = d.kind != BodyType::Static;
        let mut flags = ALIVE;
        for (set, flag) in [
            (d.kind == BodyType::Dynamic, DYNAMIC),
            (d.kind == BodyType::Kinematic, KINEMATIC),
            (moving && d.awake, AWAKE),
            (d.bullet, BULLET),
            (d.fixed_rotation, FIXED_ROTATION),
            (d.sleep_enabled, SLEEP_ENABLED),
        ] {
            if set {
                flags |= flag;
            }
        }
        let q = rotation(d.angle);
        let mut sim = BodySim {
            c: d.position,
            q,
            c0: d.position,
            q0: q,
            linear_damping: max(0.0, d.linear_damping),
            angular_damping: max(0.0, d.angular_damping),
            gravity_scale: d.gravity_scale,
            kind: d.kind,
            user_data: d.user_data,
            ..BodySim::default()
        };
        let mut state = BodyState { flags, ..BodyState::default() };
        if moving {
            state.v = d.linear_velocity;
            state.w = if d.fixed_rotation { 0.0 } else { d.angular_velocity };
        }
        let id = if let Some(recycled) = self.free_bodies.pop() {
            let i = recycled as usize;
            sim.generation = self.sims[i].generation.wrapping_add(1);
            self.sims[i] = sim;
            self.states[i] = state.into();
            recycled
        } else {
            push_tight(&mut self.sims, sim);
            push_tight(&mut self.states, state.into());
            self.sims.len() as i32 - 1
        };
        self.changes.make_room(self.sims.len());
        self.changes.mark(id);
        self.body_count += 1;
        self.awake_body_count += usize::from(flags & AWAKE != 0);
        id
    }

    pub fn is_valid(&self, body: i32) -> bool {
        self.states.get(body as usize).is_some_and(|s| s.flags() & ALIVE != 0)
    }

    pub fn destroy_body(&mut self, body: i32) {
        if !self.is_valid(body) || Some(body) == self.ground {
            return;
        }
        let i = body as usize;
        let mut joint = self.sims[i].first_joint;
        while joint != -1 {
            let next = self.joints[joint as usize].next(body);
            self.destroy_joint(joint);
            joint = next;
        }
        for k in (0..self.contacts.len()).rev() {
            let c = self.contacts[k];
            if c.body_a == body || c.body_b == body {
                if c.flags & contact_flags::TOUCHING != 0 {
                    self.wake(if c.body_a == body { c.body_b } else { c.body_a });
                }
                self.destroy_contact(k);
            }
        }
        let mut id = self.sims[i].first_shape;
        while id != -1 {
            let shape = &mut self.shapes[id as usize];
            let tree = if shape.in_static_tree { &mut self.static_tree } else { &mut self.dynamic_tree };
            tree.remove(shape.proxy);
            self.geometry_rows -= shape.count as usize;
            self.polygons.free(shape);
            shape.flags &= shape_flags::MOVED;
            self.free_shapes.push(id);
            id = shape.next;
        }
        self.sims[i].first_shape = -1;
        if self.states[i].flags() & AWAKE != 0 {
            self.awake_body_count = self.awake_body_count.saturating_sub(1);
        }
        self.states[i].set_flags(0);
        self.changes.mark(body);
        self.free_bodies.push(body);
        self.body_count -= 1;
    }

    fn sim(&self, body: i32) -> Option<&BodySim> {
        self.sims.get(body as usize)
    }

    pub fn body_slots(&self) -> usize {
        self.sims.len()
    }

    pub fn body_count(&self) -> usize {
        self.body_count
    }

    pub fn awake_body_count(&self) -> usize {
        self.awake_body_count
    }

    pub fn body_type(&self, body: i32) -> BodyType {
        self.sim(body).map_or(BodyType::Static, |s| s.kind)
    }

    pub fn user_data(&self, body: i32) -> i32 {
        self.sim(body).map_or(0, |s| s.user_data)
    }

    pub fn transform(&self, body: i32) -> Transform {
        self.sim(body).map_or(Transform::IDENTITY, BodySim::transform)
    }

    pub fn position(&self, body: i32) -> V2 {
        self.sim(body).map_or(V2::ZERO, BodySim::origin)
    }

    pub fn center(&self, body: i32) -> V2 {
        self.sim(body).map_or(V2::ZERO, |s| s.c)
    }

    pub fn angle(&self, body: i32) -> f32 {
        self.sim(body).map_or(0.0, |s| angle(s.q))
    }

    pub fn mass(&self, body: i32) -> f32 {
        self.sim(body).map_or(0.0, |s| s.mass)
    }

    pub fn inertia(&self, body: i32) -> f32 {
        self.sim(body).map_or(0.0, |s| s.inertia)
    }

    pub fn linear_velocity(&self, body: i32) -> V2 {
        self.states.get(body as usize).map_or(V2::ZERO, SharedState::v)
    }

    pub fn angular_velocity(&self, body: i32) -> f32 {
        self.states.get(body as usize).map_or(0.0, SharedState::w)
    }

    #[inline]
    pub fn is_awake(&self, body: i32) -> bool {
        self.states.get(body as usize).is_some_and(|s| s.flags() & AWAKE != 0)
    }

    pub fn is_sleeping(&self) -> bool {
        self.awake_body_count == 0 && self.moves.is_empty()
    }

    pub fn interpolated_transform(&self, body: i32, alpha: f32) -> Transform {
        let Some(s) = self.sim(body) else { return Transform::IDENTITY };
        if !self.is_awake(body) || alpha >= 1.0 || alpha.is_nan() {
            return s.transform();
        }
        let alpha = max(0.0, alpha);
        let q = nlerp_rotation(s.q0, s.q, alpha);
        let c = s.c0 + (s.c - s.c0) * alpha;
        Transform { p: c - rotate(q, s.local_center), q }
    }

    fn is_movable(&self, body: i32) -> bool {
        self.is_valid(body) && !self.sims[body as usize].is_static()
    }

    fn is_dynamic(&self, body: i32) -> bool {
        self.is_valid(body) && self.sims[body as usize].is_dynamic()
    }

    pub fn set_linear_velocity(&mut self, body: i32, v: V2) {
        self.changes.mark(body);
        if !self.is_movable(body) || !valid_vector(v) {
            return;
        }
        let moving = length_squared(v) > 0.0;
        self.wake_on_motion(body, moving);
        let state = &self.states[body as usize];
        state.set_velocity(v, state.w());
        if moving {
            self.wake(body);
        }
    }

    pub fn set_angular_velocity(&mut self, body: i32, w: f32) {
        self.changes.mark(body);
        if !self.is_movable(body) || !valid(w) || self.states[body as usize].flags() & FIXED_ROTATION != 0 {
            return;
        }
        self.wake_on_motion(body, w != 0.0);
        let state = &self.states[body as usize];
        state.set_velocity(state.v(), w);
        if w != 0.0 {
            self.wake(body);
        }
    }

    pub fn apply_linear_impulse(&mut self, body: i32, impulse: V2, point: Option<V2>) {
        self.changes.mark(body);
        if !self.is_dynamic(body) || !valid_vector(impulse) || !point.is_none_or(valid_vector) {
            return;
        }
        let (state, sim) = (&self.states[body as usize], &self.sims[body as usize]);
        let turn = point.map_or(state.w(), |p| state.w() + sim.inv_i * cross(p - sim.c, impulse));
        state.set_velocity(state.v() + sim.inv_mass * impulse, turn);
        self.wake(body);
    }

    pub fn apply_angular_impulse(&mut self, body: i32, impulse: f32) {
        self.changes.mark(body);
        if self.is_dynamic(body) && valid(impulse) {
            let state = &self.states[body as usize];
            state.set_velocity(state.v(), state.w() + self.sims[body as usize].inv_i * impulse);
            self.wake(body);
        }
    }

    pub fn apply_force(&mut self, body: i32, force: V2, point: Option<V2>) {
        self.changes.mark(body);
        if !self.is_dynamic(body) || !valid_vector(force) || !point.is_none_or(valid_vector) {
            return;
        }
        let sim = &mut self.sims[body as usize];
        sim.force += force;
        if let Some(p) = point {
            sim.torque += cross(p - sim.c, force);
        }
        self.wake(body);
    }

    pub fn apply_torque(&mut self, body: i32, torque: f32) {
        self.changes.mark(body);
        if self.is_dynamic(body) && valid(torque) {
            self.sims[body as usize].torque += torque;
            self.wake(body);
        }
    }

    pub fn set_transform(&mut self, body: i32, position: V2, angle: f32) {
        self.changes.mark(body);
        if !self.is_valid(body) || !valid_vector(position) || !valid(angle) {
            return;
        }
        let q = rotation(angle);
        let sim = &self.sims[body as usize];
        let c = position + rotate(q, sim.local_center);
        let moved = sim.c != c || sim.q != q;
        if moved {
            self.wake_dependents(body);
        }
        let sim = &mut self.sims[body as usize];
        (sim.c, sim.q, sim.c0, sim.q0) = (c, q, c, q);
        let xf = sim.transform();
        let is_static = sim.is_static();
        let margin = if is_static { 0.0 } else { AABB_MARGIN };
        let mut id = sim.first_shape;
        while id != -1 {
            let fat = self.bodies().shape_aabb(id, xf).inflated(margin);
            let shape = &mut self.shapes[id as usize];
            shape.fat = fat;
            let tree = if shape.in_static_tree { &mut self.static_tree } else { &mut self.dynamic_tree };
            tree.move_leaf(shape.proxy, shape.fat);
            let next = shape.next;
            self.mark_moved(id);
            id = next;
        }
        if moved {
            self.wake_dependents(body);
        }
        if !is_static {
            self.wake(body);
        }
    }

    fn wake_on_motion(&mut self, body: i32, moving: bool) {
        let state = &self.states[body as usize];
        let resting = state.v() == V2::ZERO && state.w() == 0.0;
        if moving && resting && self.sims[body as usize].kind == BodyType::Kinematic {
            self.wake_dependents(body);
        }
    }

    fn wake_dependents(&mut self, body: i32) {
        let sim = self.sims[body as usize];
        let mut joint = sim.first_joint;
        while joint != -1 {
            let link = &self.joints[joint as usize];
            let (other, next) = (link.other(body), link.next(body));
            self.wake(other);
            joint = next;
        }
        let mut id = sim.first_shape;
        while id != -1 {
            let shape = &self.shapes[id as usize];
            let next = shape.next;
            if !shape.has(shape_flags::SENSOR) {
                self.wake_overlaps(id, SPECULATIVE_DISTANCE, shape_flags::SENSOR);
            } else if sim.is_static() {
                self.wake_overlaps(id, 0.0, 0);
            }
            id = next;
        }
    }

    fn wake_overlaps(&mut self, shape: i32, margin: f32, skipped: u8) {
        let mut found = take(&mut self.query_results);
        found.clear();
        let world = self.bodies();
        let own = &self.shapes[shape as usize];
        let bounds = world.shape_aabb(shape, world.sim_of(shape).transform());
        let bounds = if margin > 0.0 { bounds.inflated(margin) } else { bounds };
        self.dynamic_tree.visit(bounds, |id| {
            let other = &self.shapes[id as usize];
            if !other.has(skipped)
                && should_collide(own, other, &self.sims, &self.joints)
                && bounds.overlaps(world.shape_aabb(id, world.sim_of(id).transform()))
            {
                found.push(other.body);
            }
        });
        for &body in found.as_slice() {
            self.wake(body);
        }
        self.query_results = found;
    }

    pub fn wake(&mut self, body: i32) {
        self.changes.mark(body);
        if !self.is_movable(body) {
            return;
        }
        let state = &mut self.states[body as usize];
        let flags = state.flags();
        if flags & AWAKE == 0 {
            state.set_flags(flags | AWAKE);
            self.awake_body_count += 1;
        }
        self.sims[body as usize].sleep_time = 0.0;
    }

    pub fn sleep(&mut self, body: i32) {
        self.changes.mark(body);
        if !self.is_movable(body) {
            return;
        }
        let state = &mut self.states[body as usize];
        if state.flags() & AWAKE != 0 {
            self.awake_body_count = self.awake_body_count.saturating_sub(1);
        }
        state.stop();
    }

    pub fn add_shape(&mut self, body: i32, geometry: &Geometry, d: &ShapeDef) -> i32 {
        let hull = if self.is_valid(body)
            && (!self.free_shapes.is_empty() || self.shapes.len() < MAX_SHAPES)
            && self.geometry_rows <= MAX_GEOMETRY_ROWS - MAX_POLYGON_VERTICES
            && [d.density, d.friction, d.restitution, d.rolling_resistance].into_iter().all(valid)
        {
            geometry.hull()
        } else {
            None
        };
        let Some(hull) = hull else { return self.reject("Invalid shape geometry, reference or capacity") };
        let polygon = hull.poly();
        self.geometry_rows += polygon.count;
        let mut flags = shape_flags::ALIVE;
        for (set, flag) in
            [(d.sensor, shape_flags::SENSOR), (d.one_way, shape_flags::ONE_WAY), (d.events, shape_flags::EVENTS)]
        {
            if set {
                flags |= flag;
            }
        }
        let sim = &mut self.sims[body as usize];
        let is_static = sim.is_static();
        let margin = if is_static { 0.0 } else { AABB_MARGIN };
        let mut shape = Shape {
            body,
            next: sim.first_shape,
            count: polygon.count as i32,
            radius: hull.radius,
            density: max(0.0, d.density),
            friction: max(0.0, d.friction),
            restitution: max(0.0, d.restitution),
            rolling_resistance: max(0.0, d.rolling_resistance),
            category: d.category,
            mask: d.mask,
            flags,
            in_static_tree: is_static,
            proxy: -1,
            fat: Aabb::default(),
            centroid: hull.centroid,
            user_data: d.user_data,
            rest: -1,
        };
        shape.fat = shape_aabb(&shape, &polygon, sim.transform()).inflated(margin);
        let id = if let Some(recycled) = self.free_shapes.pop() {
            shape.flags |= self.shapes[recycled as usize].flags & shape_flags::MOVED;
            self.polygons.put(recycled as usize, &mut shape, &polygon);
            self.shapes[recycled as usize] = shape;
            recycled
        } else {
            self.polygons.put(self.shapes.len(), &mut shape, &polygon);
            push_tight(&mut self.shapes, shape);
            self.shapes.len() as i32 - 1
        };
        sim.first_shape = id;
        let tree = if is_static { &mut self.static_tree } else { &mut self.dynamic_tree };
        self.shapes[id as usize].proxy = tree.insert(shape.fat, id);
        self.mark_moved(id);
        if is_static || d.sensor {
            self.wake_overlaps(id, 0.0, 0);
        }
        if !is_static {
            self.update_mass(body);
        }
        id
    }

    fn live_shape(&self, shape: i32) -> Option<&Shape> {
        self.shapes.get(shape as usize).filter(|s| s.has(shape_flags::ALIVE))
    }

    pub fn is_live_shape(&self, shape: i32) -> bool {
        self.live_shape(shape).is_some()
    }

    pub fn shape_user_data(&self, shape: i32) -> i32 {
        self.live_shape(shape).map_or(0, |s| s.user_data)
    }

    pub fn is_sensor(&self, shape: i32) -> bool {
        self.live_shape(shape).is_some_and(|s| s.has(shape_flags::SENSOR))
    }

    pub fn shape_body(&self, shape: i32) -> i32 {
        self.live_shape(shape).map_or(-1, |s| s.body)
    }

    pub fn enable_contact_events(&mut self, body: i32) {
        if !self.is_valid(body) { return; }
        let mut id = self.sims[body as usize].first_shape;
        while id != -1 {
            let shape = &mut self.shapes[id as usize];
            shape.flags |= shape_flags::EVENTS;
            id = shape.next;
        }
    }

    pub fn shape_count(&self, body: i32) -> usize {
        if !self.is_valid(body) {
            return 0;
        }
        let mut count = 0;
        let mut id = self.sims[body as usize].first_shape;
        while id != -1 {
            count += 1;
            id = self.shapes[id as usize].next;
        }
        count
    }

    #[inline]
    pub(crate) fn mark_moved(&mut self, id: i32) {
        let shape = &mut self.shapes[id as usize];
        if !shape.has(shape_flags::MOVED) {
            shape.flags |= shape_flags::MOVED;
            self.moves.push(id);
        }
    }

    fn hull(&self, id: i32) -> Hull {
        Hull::from_poly(&self.bodies().polygon(id), self.shapes[id as usize].centroid)
    }

    fn update_mass(&mut self, body: i32) {
        self.changes.mark(body);
        let (mut mass, mut inertia, mut center) = (0.0, 0.0, V2::ZERO);
        let first = self.sims[body as usize].first_shape;
        let mut id = first;
        while id != -1 {
            let shape = &self.shapes[id as usize];
            if shape.density > 0.0 {
                let m = self.hull(id).mass(shape.density);
                mass += m.mass;
                center += m.mass * m.center;
                inertia += m.inertia;
            }
            id = shape.next;
        }
        let mut sim = self.sims[body as usize];
        let state = &self.states[body as usize];
        let old_center = sim.c;
        (sim.inertia, sim.inv_i) = (0.0, 0.0);
        if sim.is_dynamic() && mass.is_finite() && mass >= f32::MIN_POSITIVE {
            center /= mass;
            sim.mass = mass;
            sim.inv_mass = 1.0 / mass;
            let about_center = inertia - mass * dot(center, center);
            if about_center.is_finite() && about_center >= f32::MIN_POSITIVE && state.flags() & FIXED_ROTATION == 0 {
                sim.inertia = about_center;
                sim.inv_i = 1.0 / about_center;
            }
        } else {
            center = V2::ZERO;
            sim.mass = if sim.is_dynamic() { 1.0 } else { 0.0 };
            sim.inv_mass = sim.mass;
        }
        let origin = sim.origin();
        sim.local_center = center;
        sim.c = origin + rotate(sim.q, center);
        sim.c0 = sim.c;
        state.set_velocity(state.v() + cross_sv(state.w(), sim.c - old_center), state.w());
        let (mut least, mut most) = (f32::INFINITY, 0.0);
        id = first;
        while id != -1 {
            let (shape_least, shape_most) = self.hull(id).extents(center);
            least = min(least, shape_least);
            most = max(most, shape_most);
            id = self.shapes[id as usize].next;
        }
        sim.min_extent = if least.is_finite() { least } else { 0.0 };
        sim.max_extent = most;
        self.sims[body as usize] = sim;
    }
}
