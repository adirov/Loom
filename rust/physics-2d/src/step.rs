use std::mem::{swap, take};
use std::time::Instant;

use crate::body_islands::IslandWorld;
use crate::collision::{AABB_MARGIN, SPECULATIVE_DISTANCE};
use crate::contact_softness::ContactSoftness;
use crate::crew::Shift;
use crate::joint_plan::JointPlan;
use crate::joint_rows::JointStage;
use crate::joints::{Joint, JointType};
use crate::math::{PI, V2, length, length_squared, min, mul_rot, normalize, vmax, vmin};
use crate::physics_buffer::clear_tight;
use crate::physics_world::body_flags::{ALIVE, AWAKE, BULLET, DYNAMIC, KINEMATIC, SLEEP_ENABLED};
use crate::physics_world::contact_flags::{LEFT_OUT, SENSOR, TOUCHING};
use crate::physics_world::{IslandSim, IslandState};
use crate::shared_state::SharedState;
use crate::solver::{Kernels, Restitution, Solve};
use crate::solving::{MANY_CONTACTS, Settings, Solving, VelocityStep};
use crate::types::{BodyState, shape_flags};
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
            now.duration_since(std::mem::replace(last, now)).as_secs_f64() * 1e3
        })
    }
}

const MOVED: u8 = 1;
const FAST: u8 = 2;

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
        self.awake.list(states.len(), |i| states[i].flags & (AWAKE | ALIVE) == AWAKE | ALIVE);
        self.awake_body_count = self.awake.len();
        if self.awake.is_empty() {
            return;
        }
        self.solve(dt, substeps.clamp(1, 16));
        profile.solve = clock.lap();
        self.finalize(dt);
        profile.finalize = clock.lap();
        if !self.fast.is_empty() {
            self.continuous();
        }
        profile.continuous = clock.lap();
        if self.def.enable_sleep {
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
        let many = self.contacts.len() > MANY_CONTACTS && def.workers > 1;
        self.plan_velocities(h);
        self.prepare_joints(h, joint_soft);
        self.color_contacts();
        self.joint_plan.save(&self.joints);
        let solving = Shift::work_mut(&mut self.solving);
        let inv_h = 1.0 / h;
        solving.settings = Settings {
            h,
            max_linear: def.max_linear_speed,
            max_angular: 0.25 * PI * inv_h,
            push: Solve::push(inv_h, def.contact_push_max_velocity, soft, static_soft),
            relax: Solve::relax(inv_h),
            restitution: Restitution { threshold: def.restitution_threshold },
            kernels: solving.settings.kernels,
        };
        solving.states.resize_with(self.states.len(), SharedState::default);
        swap(&mut solving.sims, &mut self.sims);
        swap(&mut solving.contacts, &mut self.contacts);
        swap(&mut solving.awake, &mut self.awake);
        let workers = if many { def.workers as usize } else { 1 };
        let parts = solving.most_parts();
        Shift::run(&mut self.solving, workers, parts, |shift| {
            let (states, joints, plan) = (&self.states[..], &mut self.joints[..], &mut self.joint_plan);
            shift.solve(states, joints, plan, substeps);
            if plan.needs_the_first_order(&shift.work.states) {
                plan.go_back(self.active_joints.as_slice(), joints, &shift.work.sims);
                shift.solve(states, joints, plan, substeps);
            }
        });
        let solving = Shift::work_mut(&mut self.solving);
        swap(&mut solving.sims, &mut self.sims);
        swap(&mut solving.contacts, &mut self.contacts);
        swap(&mut solving.awake, &mut self.awake);
        self.states.iter_mut().zip(&solving.states).for_each(|(state, shared)| *state = shared.load());
        self.joint_plan.store(&mut self.joints);
        solving.store(&mut self.contacts);
    }

    fn plan_velocities(&mut self, h: f32) {
        let gravity = self.def.gravity;
        let steps = &mut Shift::work_mut(&mut self.solving).velocity_steps;
        steps.clear();
        steps.reserve_exact(self.awake.len());
        for &i in self.awake.as_slice() {
            let s = &mut self.sims[i as usize];
            steps.push(VelocityStep {
                linear: h * s.inv_mass * (s.mass * s.gravity_scale * gravity + s.force),
                angular: h * s.inv_i * s.torque,
                linear_damping: 1.0 / (1.0 + h * s.linear_damping),
                angular_damping: 1.0 / (1.0 + h * s.angular_damping),
            });
            s.c0 = s.c;
            s.q0 = s.q;
            let state = &mut self.states[i as usize];
            state.dp = V2::ZERO;
            state.dq = V2::new(1.0, 0.0);
        }
    }

    fn color_contacts(&mut self) {
        let mask = TOUCHING | SENSOR | LEFT_OUT;
        Shift::work_mut(&mut self.solving).color(&mut self.contacts, &self.states, &mut self.solved_contacts, mask);
    }

    fn finalize(&mut self, dt: f32) {
        let mut sims = take(&mut self.sims);
        let mut results = take(&mut self.results);
        results.clear();
        for &i in self.awake.as_slice() {
            let i = i as usize;
            let state = &self.states[i];
            let sim = &mut sims[i];
            sim.c = sim.c0 + state.dp;
            sim.q = normalize(mul_rot(state.dq, sim.q0));
            sim.force = V2::ZERO;
            sim.torque = 0.0;
            let (v, w) = (state.v, state.w);
            let threshold = self.def.sleep_threshold * self.def.sleep_threshold;
            let travels = state.flags & KINEMATIC != 0
                && ((v != V2::ZERO && sim.c != sim.c0) || (w != 0.0 && sim.q != normalize(sim.q0)));
            let swing = w * w * sim.max_extent * sim.max_extent;
            if travels || state.flags & SLEEP_ENABLED == 0 || length_squared(v) > threshold || swing > threshold {
                sim.sleep_time = 0.0;
            } else {
                sim.sleep_time += dt;
            }
            if self.def.enable_continuous && state.flags & DYNAMIC != 0 {
                let most = length(v) * dt + w.abs() * dt * sim.max_extent;
                if sim.min_extent * 0.5 < most || (state.flags & BULLET != 0 && sim.min_extent < most) {
                    results.push(FAST);
                    continue;
                }
            }
            let xf = sim.transform();
            let mut shape = sim.first_shape;
            let mut moved = 0;
            while shape != -1 {
                let s = &self.shapes[shape as usize];
                let bounds = self.bodies().shape_aabb(shape, xf);
                if !s.fat.contains(bounds.inflated(SPECULATIVE_DISTANCE)) {
                    moved = MOVED;
                    break;
                }
                shape = s.next;
            }
            results.push(moved);
        }
        self.sims = sims;
        self.fast.clear();
        for (k, &result) in results.iter().enumerate() {
            let body = self.awake.as_slice()[k];
            match result {
                FAST => self.fast.push(body),
                MOVED => self.update_body_aabbs(body, dt),
                _ => {}
            }
        }
        self.results = results;
    }

    pub(crate) fn update_body_aabbs(&mut self, body: i32, dt: f32) {
        let sim = &self.sims[body as usize];
        let xf = sim.transform();
        let d = 2.0 * dt * self.states[body as usize].v;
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

    pub fn sleep_islands(&mut self) {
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
        self.awake_body_count = self.islands.sleep_world(
            world,
            self.def.time_to_sleep,
            |body, states, _| states[body as usize].stop(),
            |j, states, sims| {
                let driven = j.is_driven();
                if driven || matches!(j.kind, JointType::Mouse | JointType::Motor) {
                    sims[j.body_b as usize].set_sleep_time(0.0);
                }
                if driven && states[j.body_a as usize].flags & DYNAMIC != 0 {
                    sims[j.body_a as usize].set_sleep_time(0.0);
                }
                (j.body_a, j.body_b)
            },
        );
    }
}

impl Shift<Solving> {
    fn solve(&self, states: &[BodyState], joints: &mut [Joint], plan: &mut JointPlan, substeps: i32) {
        let shared = &self.work.states[..];
        shared.iter().zip(states).for_each(|(shared, state)| shared.store(state));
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
