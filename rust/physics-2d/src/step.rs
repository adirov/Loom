use std::mem::{replace, swap, take};
use std::sync::PoisonError;
use std::time::Instant;

use crate::body_islands::{BodyIslands, IslandWorld};
use crate::collision::{AABB_MARGIN, SPECULATIVE_DISTANCE};
use crate::contact_softness::ContactSoftness;
use crate::crew::Shift;
use crate::joint_plan::JointPlan;
use crate::joint_rows::JointStage;
use crate::joints::{Joint, JointType};
use crate::math::{Transform, V2, length, length_squared, max, min, mul_rot, normalize, rotate, vmax, vmin};
use crate::physics_buffer::clear_tight;
use crate::physics_world::body_flags::{ALIVE, AWAKE, BULLET, DYNAMIC, KINEMATIC, SLEEP_ENABLED};
use crate::physics_world::contact_flags::{LEFT_OUT, SENSOR, TOUCHING};
use crate::physics_world::IslandState;
use crate::shared_state::SharedState;
use crate::solver::{Kernels, Restitution, Solve};
use crate::solving::{BODIES, MANY_BODIES, MANY_CONTACTS, Settings, Solving};
use crate::types::{BodySim, Contact, shape_flags};
use crate::world::{Bodies, World};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Profile {
    pub pairs: f64,
    pub collide: f64,
    pub solve: f64,
    pub finalize: f64,
    pub continuous: f64,
    pub sleep: f64,
}

impl Profile {
    pub fn total(&self) -> f64 {
        self.pairs + self.collide + self.solve + self.finalize + self.continuous + self.sleep
    }
}

struct Clock(Option<Instant>);

impl Clock {
    fn lap(&mut self) -> f64 {
        self.0.as_mut().map_or(0.0, |last| {
            let now = Instant::now();
            now.duration_since(replace(last, now)).as_secs_f64() * 1e3
        })
    }
}

const RESTS: u8 = 1;
const MOVED: u8 = 2;
const FAST: u8 = 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct End {
    c: V2,
    q: V2,
    how: u8,
}

impl World {
    pub fn step(&mut self, dt: f32, substeps: i32) {
        clear_tight(&mut self.begin_events);
        clear_tight(&mut self.end_events);
        clear_tight(&mut self.sensor_begin_events);
        clear_tight(&mut self.sensor_end_events);
        if !(1e-7..=1.0).contains(&dt) {
            return;
        }
        self.step_count += 1;
        let mut clock = Clock(self.profiling.then(Instant::now));
        let mut profile = Profile::default();
        self.update_pairs();
        profile.pairs = clock.lap();
        self.collide(dt);
        profile.collide = clock.lap();
        self.profile = profile;
        let states = &self.states;
        self.awake.list(states.len(), |i| states[i].flags() & (AWAKE | ALIVE) == AWAKE | ALIVE);
        self.awake_body_count = self.awake.len();
        if self.awake.is_empty() {
            return;
        }
        if self.def.enable_sleep {
            self.islands.make_room(self.states.len());
        }
        self.solve(dt, substeps.clamp(1, 16));
        self.mark_pushed();
        profile.solve = clock.lap();
        let longest_rest = self.finalize(dt);
        profile.finalize = clock.lap();
        if !self.fast.is_empty() {
            self.continuous();
        }
        profile.continuous = clock.lap();
        if self.def.enable_sleep && !(longest_rest < self.def.time_to_sleep && self.all_stay_awake()) {
            self.sleep_islands();
        }
        profile.sleep = clock.lap();
        self.profile = profile;
    }

    pub fn set_profiling(&mut self, profiling: bool) {
        self.profiling = profiling;
    }

    pub fn set_kernels(&mut self, kernels: Kernels) {
        Shift::work_mut(&mut self.solving).settings.kernels = kernels;
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    pub fn step_count(&self) -> usize {
        self.step_count
    }

    fn solve(&mut self, dt: f32, substeps: i32) {
        let def = self.def;
        let h = dt / substeps as f32;
        let contact_hertz = min(def.contact_hertz, 0.25 * substeps as f32 / dt);
        let soft = ContactSoftness::new(contact_hertz, def.contact_damping_ratio, h);
        let static_soft = ContactSoftness::new(2.0 * contact_hertz, def.contact_damping_ratio, h);
        let joint_soft = ContactSoftness::new(2.0 * def.contact_hertz, def.joint_damping_ratio, h);
        let many = self.contacts.len() > MANY_CONTACTS || self.awake.len() > MANY_BODIES;
        self.prepare_joints(h, joint_soft);
        self.color_contacts();
        self.joint_plan.save(&self.joints, &self.states);
        let solving = Shift::work_mut(&mut self.solving);
        let inv_h = 1.0 / h;
        solving.settings = Settings {
            def,
            dt,
            h,
            push: Solve::push(inv_h, def.contact_push_max_velocity, soft, static_soft),
            relax: Solve::relax(inv_h),
            restitution: Restitution { threshold: def.restitution_threshold },
            kernels: solving.settings.kernels,
        };
        let workers = if many { def.workers as usize } else { 1 };
        let parts = self.lend_to_solver().most_parts();
        let solving = Shift::work_mut(&mut self.solving);
        if workers == 1 && solving.settings.kernels.run.is_none() && self.active_joints.is_empty() {
            solving.solve_alone(substeps);
        } else {
            Shift::run(&mut self.solving, workers, parts, |shift| {
                let (joints, plan) = (&mut self.joints[..], &mut self.joint_plan);
                shift.solve(joints, plan, substeps);
                if plan.needs_the_first_order(&shift.work.states) {
                    plan.go_back(self.active_joints.as_slice(), joints, (&shift.work.sims, &shift.work.states));
                    shift.solve(joints, plan, substeps);
                }
                shift.end();
            });
        }
        self.lend_to_solver();
        self.joint_plan.store(&mut self.joints);
        Shift::work_mut(&mut self.solving).store(&mut self.contacts);
    }

    fn lend_to_solver(&mut self) -> &mut Solving {
        let solving = Shift::work_mut(&mut self.solving);
        swap(&mut solving.states, &mut self.states);
        swap(&mut solving.sims, &mut self.sims);
        swap(&mut solving.shapes, &mut self.shapes);
        swap(&mut solving.polygons, &mut self.polygons);
        swap(&mut solving.contacts, &mut self.contacts);
        swap(&mut solving.awake, &mut self.awake);
        solving
    }

    fn color_contacts(&mut self) {
        let mask = TOUCHING | SENSOR | LEFT_OUT;
        Shift::work_mut(&mut self.solving).color(&mut self.contacts, &self.states, &mut self.solved_contacts, mask);
    }

    fn finalize(&mut self, dt: f32) -> f32 {
        let mut longest_rest = 0.0;
        self.fast.clear();
        let awake = take(&mut self.awake);
        let mut groups = take(&mut Shift::work_mut(&mut self.solving).groups);
        for (bodies, group) in awake.as_slice().chunks(BODIES).zip(&mut groups) {
            let ends = &group.get_mut().unwrap_or_else(PoisonError::into_inner).ends;
            for (&body, &End { c, q, how }) in bodies.iter().zip(ends) {
                self.changes.mark(body);
                let sim = &mut self.sims[body as usize];
                sim.c0 = replace(&mut sim.c, c);
                sim.q0 = replace(&mut sim.q, q);
                sim.force = V2::ZERO;
                sim.torque = 0.0;
                sim.sleep_time = if how & RESTS != 0 { sim.sleep_time + dt } else { 0.0 };
                longest_rest = max(longest_rest, sim.sleep_time);
                if how & FAST != 0 {
                    self.fast.push(body);
                } else if how & MOVED != 0 {
                    self.update_body_aabbs(body, dt);
                }
            }
        }
        Shift::work_mut(&mut self.solving).groups = groups;
        self.awake = awake;
        longest_rest
    }

    pub(crate) fn update_body_aabbs(&mut self, body: i32, dt: f32) {
        let sim = &self.sims[body as usize];
        let xf = sim.transform();
        let d = 2.0 * dt * self.states[body as usize].v();
        let mut id = sim.first_shape;
        while id != -1 {
            let bodies = Bodies {
                states: &self.states,
                sims: &self.sims,
                shapes: &self.shapes,
                polygons: &self.polygons,
            };
            let bounds = bodies.shape_aabb(id, xf);
            let shape = &mut self.shapes[id as usize];
            if !shape.fat.contains(bounds.inflated(SPECULATIVE_DISTANCE)) {
                let mut fat = bounds.inflated(AABB_MARGIN);
                fat.lower += vmin(d, V2::ZERO);
                fat.upper += vmax(d, V2::ZERO);
                shape.fat = fat;
                self.dynamic_tree.enlarge(shape.proxy, fat);
                if !shape.has(shape_flags::MOVED) {
                    shape.flags |= shape_flags::MOVED;
                    self.moves.push(id);
                }
            }
            id = shape.next;
        }
    }

    fn island_world(&mut self) -> (&mut BodyIslands, IslandWorld<'_, SharedState, BodySim, Contact, Joint>) {
        let world = IslandWorld {
            awake: &mut self.awake,
            states: &mut self.states,
            sims: &mut self.sims,
            contacts: self.contacts.list(),
            solved_contacts: &mut self.solved_contacts,
            contact_mask: TOUCHING | SENSOR,
            joints: &self.joints,
            active_joints: &mut self.active_joints,
        };
        (&mut self.islands, world)
    }

    fn mark_pushed(&mut self) {
        let contacts = self.solved_contacts.as_slice().iter().map(|&i| {
            let contact = &self.contacts[i as usize];
            (contact.body_a, contact.body_b)
        });
        let joints = self.active_joints.as_slice().iter().map(|&i| {
            let joint = &self.joints[i as usize];
            (joint.body_a, joint.body_b)
        });
        for (a, b) in contacts.chain(joints) {
            self.changes.mark(a);
            self.changes.mark(b);
        }
    }

    fn mark_listed(&mut self) {
        self.awake.as_slice().iter().for_each(|&body| self.changes.mark(body));
    }

    pub fn sleep_islands(&mut self) {
        self.mark_listed();
        let time_to_sleep = self.def.time_to_sleep;
        let (islands, world) = self.island_world();
        let platform = |body: i32, states: &mut [SharedState], _: &mut [BodySim]| states[body as usize].stop();
        self.awake_body_count = islands.sleep_world(world, time_to_sleep, platform, keep_driven_awake);
        self.mark_listed();
    }

    fn all_stay_awake(&mut self) -> bool {
        let count = self.island_world().1.count_if_all_stay_awake(keep_driven_awake);
        self.awake_body_count = count.unwrap_or(self.awake_body_count);
        count.is_some()
    }
}

fn keep_driven_awake(j: &Joint, states: &[SharedState], sims: &mut [BodySim]) -> (i32, i32) {
    let driven = j.is_driven();
    if driven || matches!(j.kind, JointType::Mouse | JointType::Motor) {
        sims[j.body_b as usize].sleep_time = 0.0;
    }
    if driven && states[j.body_a as usize].flags() & DYNAMIC != 0 {
        sims[j.body_a as usize].sleep_time = 0.0;
    }
    (j.body_a, j.body_b)
}

impl Bodies<'_> {
    pub fn end(&self, i: usize, Settings { def, dt, .. }: &Settings) -> End {
        let (state, sim) = (self.states[i].load(), &self.sims[i]);
        let (v, w) = (state.v, state.w);
        let (c, q) = (sim.c + state.dp, normalize(mul_rot(state.dq, sim.q)));
        let threshold = def.sleep_threshold * def.sleep_threshold;
        let travels =
            state.flags & KINEMATIC != 0 && ((v != V2::ZERO && c != sim.c) || (w != 0.0 && q != normalize(sim.q)));
        let swing = w * w * sim.max_extent * sim.max_extent;
        let moves = travels || state.flags & SLEEP_ENABLED == 0 || length_squared(v) > threshold || swing > threshold;
        let how = if moves { 0 } else { RESTS };
        if def.enable_continuous && state.flags & DYNAMIC != 0 {
            let most = length(v) * dt + w.abs() * dt * sim.max_extent;
            if sim.min_extent * 0.5 < most || (state.flags & BULLET != 0 && sim.min_extent < most) {
                return End { c, q, how: how | FAST };
            }
        }
        let xf = Transform { p: c - rotate(q, sim.local_center), q };
        let mut shape = sim.first_shape;
        while shape != -1 {
            let s = &self.shapes[shape as usize];
            if !s.fat.contains(self.shape_aabb(shape, xf).inflated(SPECULATIVE_DISTANCE)) {
                return End { c, q, how: how | MOVED };
            }
            shape = s.next;
        }
        End { c, q, how }
    }
}

impl Shift<Solving> {
    fn solve(&self, joints: &mut [Joint], plan: &mut JointPlan, substeps: i32) {
        let shared = &self.work.states[..];
        self.begin();
        self.prepare();
        let run = self.work.settings.kernels.joints;
        for _ in 0..substeps {
            self.integrate_velocities();
            run(JointStage::WarmStart, plan, joints, shared);
            self.warm_start();
            run(JointStage::Solve(true), plan, joints, shared);
            self.push();
            self.integrate_places();
            run(JointStage::Solve(false), plan, joints, shared);
            self.relax();
        }
        self.restitution();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    use crate::admission::WorldDef;
    use crate::geometry::Geometry;
    use crate::lanes::F4;
    use crate::math::V2;
    use crate::shared_state::SharedState;
    use crate::solver::{self, Kernels, Part, Stage};
    use crate::types::{BodyDef, BodyType, ShapeDef};
    use crate::world::World;

    static RUNS: AtomicUsize = AtomicUsize::new(0);

    fn counted(stage: Stage, part: &mut Part, states: &[SharedState]) {
        RUNS.fetch_add(1, Relaxed);
        solver::run::<F4>(stage, part, states);
    }

    fn pile(kernels: Kernels) -> Vec<u32> {
        let mut world = World::new(WorldDef::default());
        world.set_kernels(kernels);
        let floor = world.create_body(&BodyDef::new(BodyType::Static, V2::new(0.0, -0.5)));
        let ground = ShapeDef { friction: 0.8, ..ShapeDef::default() };
        world.add_shape(floor, &Geometry::rectangle(48.0, 1.0), &ground);
        for side in [-1.0, 1.0] {
            let center = V2::new(side * 3.45, 15.0);
            let wall = Geometry::Box { half_width: 0.2, half_height: 15.0, center, angle: 0.0, radius: 0.0 };
            world.add_shape(floor, &wall, &ShapeDef::default());
        }
        let shape = ShapeDef { friction: 0.7, rolling_resistance: 0.015, ..ShapeDef::default() };
        let bodies: Vec<i32> = (0..48)
            .map(|i| {
                let (row, column) = (i / 6, i % 6);
                let lean = if row % 2 == 0 { 0.08 } else { -0.08 };
                let at = V2::new(
                    ((f64::from(column) - 2.5) * 1.01 + lean) as f32,
                    (0.55 + f64::from(row) * 1.01 + f64::from(column % 3) * 0.16 + f64::from(row) * 0.14) as f32,
                );
                let angle = (f64::from(column % 5 - 2) * 0.065) as f32;
                let body = world.create_body(&BodyDef { angle, ..BodyDef::new(BodyType::Dynamic, at) });
                world.add_shape(body, &Geometry::rectangle(0.98, 0.98), &shape);
                body
            })
            .collect();
        let mut seen = Vec::new();
        for step in 0..360 {
            if step == 180 {
                let top = bodies[47];
                let at = world.position(top) + V2::new(0.2, 0.0);
                world.apply_linear_impulse(top, V2::new(1.6, 2.2), Some(at));
            }
            world.step(1.0 / 60.0, 4);
            for &body in &bodies {
                seen.extend([world.position(body).x, world.position(body).y, world.angle(body)].map(f32::to_bits));
            }
        }
        seen
    }

    #[test]
    fn one_worker_uses_the_chosen_kernels_and_both_ways_give_the_same_bits() {
        let alone = pile(Kernels::default());
        assert_eq!(RUNS.load(Relaxed), 0);
        let chosen = pile(Kernels { run: Some(counted), ..Kernels::default() });
        assert!(RUNS.load(Relaxed) > 0);
        assert_eq!(chosen, alone);
    }
}
