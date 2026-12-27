#![deny(unsafe_code)]

use std::io;

use loom_physics_2d::box_cast::BoxCast;
use loom_physics_2d::collision::{Manifold, ManifoldPoint};
use loom_physics_2d::math::{Transform, V2, rotation};
use loom_physics_2d::types::{Contact, ContactEvent};
use loom_physics_2d::world::World;

#[path = "support/script.rs"]
mod script;

use script::Input;

#[derive(Default)]
struct Output {
    words: Vec<u32>,
}

impl Output {
    fn u32(&mut self, value: u32) {
        self.words.push(value);
    }

    fn i32(&mut self, value: i32) {
        self.u32(value as u32);
    }

    fn count(&mut self, value: usize) {
        self.u32(value as u32);
    }

    fn bool(&mut self, value: bool) {
        self.u32(u32::from(value));
    }

    fn f32(&mut self, value: f32) {
        self.u32(if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() });
    }

    fn v2(&mut self, value: V2) {
        self.f32(value.x);
        self.f32(value.y);
    }

    fn body(&mut self, world: &World, id: i32) {
        self.i32(id);
        self.u32(world.body_type(id) as u32);
        self.i32(world.user_data(id));
        self.count(world.shape_count(id));
        self.v2(world.position(id));
        self.f32(world.angle(id));
        self.v2(world.center(id));
        self.v2(world.linear_velocity(id));
        self.f32(world.angular_velocity(id));
        self.bool(world.is_awake(id));
        self.v2(world.transform(id).q);
        self.f32(world.mass(id));
        self.f32(world.inertia(id));
    }

    fn point(&mut self, p: &ManifoldPoint) {
        self.u32(u32::from(p.id));
        self.v2(p.anchor_a);
        self.v2(p.anchor_b);
        self.f32(p.separation);
        self.f32(p.normal_impulse);
        self.f32(p.tangent_impulse);
        self.f32(p.max_normal_impulse);
    }

    fn contact(&mut self, c: &Contact, m: &Manifold) {
        self.i32(c.shape_a);
        self.i32(c.shape_b);
        self.i32(c.body_a);
        self.i32(c.body_b);
        self.u32(u32::from(c.flags));
        self.u32(u32::from(c.color));
        self.i32(m.count);
        self.v2(m.normal);
        self.point(&m.p0);
        self.point(&m.p1);
    }

    fn joints(&mut self, world: &World) {
        for (i, j) in world.joints().iter().enumerate() {
            let id = i as i32;
            let Some(kind) = world.joint_type(id) else { continue };
            self.i32(id);
            self.u32(kind as u32);
            self.i32(j.body_a);
            self.i32(j.body_b);
            self.f32(world.joint_impulse(id));
            self.v2(world.joint_reaction_force(id));
            self.v2(j.linear_impulse);
            self.f32(j.angular_impulse);
            self.f32(j.spring_impulse);
            self.f32(j.motor_impulse);
            self.f32(j.lower_impulse);
            self.f32(j.upper_impulse);
        }
    }

    fn events(&mut self, world: &World, list: &[ContactEvent]) {
        self.count(list.len());
        for e in list {
            self.i32(e.shape_a);
            self.i32(e.shape_b);
            self.i32(e.body_a);
            self.i32(e.body_b);
            self.v2(e.point);
            self.f32(e.speed);
            self.f32(world.contact_impulse(e.shape_a, e.shape_b));
        }
    }

    fn snapshot(&mut self, world: &World) {
        self.count(world.body_count());
        self.count(world.awake_body_count());
        self.count(world.contacts().len());
        self.count(world.joint_count());
        self.count(world.step_count());
        self.bool(world.is_sleeping());
        let stats = world.solver_stats();
        self.count(stats.touching);
        self.count(stats.one_point);
        self.count(stats.bundles);
        self.count(stats.bundle_lanes);
        for id in 0..world.body_slots() as i32 {
            if world.is_valid(id) {
                self.body(world, id);
            }
        }
        for (i, contact) in world.contacts().iter().enumerate() {
            self.contact(contact, &world.contacts().manifold(i));
        }
        self.joints(world);
        self.events(world, world.contact_begin_events());
        self.events(world, world.contact_end_events());
        self.events(world, world.sensor_begin_events());
        self.events(world, world.sensor_end_events());
        let start = self.words.len();
        self.u32(0);
        world.visit_contact_impulses(|a, b, impulse| {
            self.i32(a);
            self.i32(b);
            self.f32(impulse);
        });
        self.words[start] = ((self.words.len() - start - 1) / 3) as u32;
    }
}

fn box_cast(input: &mut Input<'_>, bodies: &[i32]) -> BoxCast {
    BoxCast {
        half_size: input.v2(),
        radius: input.f32(),
        from: input.v2(),
        translation: input.v2(),
        ignore: input.reference(bodies),
        category: input.u32(),
        mask: input.u32(),
        one_way: input.bool(),
        skips_separating: input.bool(),
    }
}

#[derive(Default)]
struct Scene {
    world: World,
    bodies: Vec<i32>,
    shapes: Vec<i32>,
    joints: Vec<i32>,
}

impl Scene {
    fn build(&mut self, op: u32, input: &mut Input<'_>, out: &mut Output) -> bool {
        match op {
            0 => {
                *self = Self { world: World::new(input.settings()), ..Self::default() };
                self.world.set_kernels(script::kernels());
            }
            1 => {
                let id = self.world.create_body(&input.body());
                self.bodies.push(id);
                out.i32(id);
            }
            2 => {
                let body = input.reference(&self.bodies);
                let def = input.shape();
                let id = self.world.add_shape(body, &input.geometry(), &def);
                self.shapes.push(id);
                out.i32(id);
                out.i32(self.world.shape_body(id));
                out.bool(self.world.is_sensor(id));
                out.i32(self.world.shape_user_data(id));
            }
            3 => {
                let id = self.world.create_joint(&input.joint(&self.bodies));
                self.joints.push(id);
                out.i32(id);
            }
            4 => {
                let id = self.world.ground_body();
                self.bodies.push(id);
                out.i32(id);
            }
            5 => {
                let id = input.reference(&self.bodies);
                self.world.destroy_body(id);
                out.bool(self.world.is_valid(id));
            }
            6 => {
                let id = input.reference(&self.shapes);
                let owner = self.world.shape_body(id);
                if self.world.shape_count(owner) == 1 {
                    self.world.destroy_body(owner);
                }
                out.i32(self.world.shape_body(id));
            }
            7 => {
                let id = input.reference(&self.joints);
                self.world.destroy_joint(id);
                out.bool(self.world.is_joint_alive(id));
            }
            17 => self.world.set_gravity(input.v2()),
            28 => self.world.configure(input.settings()),
            _ => return false,
        }
        true
    }

    fn act(&mut self, op: u32, input: &mut Input<'_>) -> bool {
        if (18..=20).contains(&op) {
            let joint = input.reference(&self.joints);
            match op {
                18 => self.world.set_joint_target(joint, input.v2()),
                19 => self.world.set_joint_anchor_a(joint, input.v2()),
                _ => self.world.set_motor_speed(joint, input.f32()),
            }
            return true;
        }
        if !(8..=16).contains(&op) && op != 29 {
            return false;
        }
        let body = input.reference(&self.bodies);
        match op {
            8 => self.world.set_linear_velocity(body, input.v2()),
            9 => self.world.set_angular_velocity(body, input.f32()),
            10 => self.world.set_transform(body, input.v2(), input.f32()),
            11 | 13 => {
                let vector = input.v2();
                let at_point = input.bool();
                let point = Some(input.v2()).filter(|_| at_point);
                if op == 11 {
                    self.world.apply_linear_impulse(body, vector, point);
                } else {
                    self.world.apply_force(body, vector, point);
                }
            }
            12 => self.world.apply_angular_impulse(body, input.f32()),
            14 => self.world.apply_torque(body, input.f32()),
            15 => self.world.wake(body),
            29 => self.world.restart_turns(body, input.f32()),
            _ => self.world.sleep(body),
        }
        true
    }

    fn observe(&mut self, op: u32, input: &mut Input<'_>, out: &mut Output) -> bool {
        match op {
            21 => {
                self.world.step(input.f32(), input.i32());
                out.snapshot(&self.world);
            }
            22 => out.snapshot(&self.world),
            23 => {
                let hit = self.world.ray_cast_closest(input.v2(), input.v2(), input.u32());
                out.bool(hit.is_some());
                if let Some(hit) = hit {
                    out.i32(hit.shape);
                    out.i32(hit.body);
                    out.v2(hit.point);
                    out.v2(hit.normal);
                    out.f32(hit.fraction);
                }
            }
            24 => out.i32(self.world.query_point(input.v2(), input.u32()).unwrap_or(-1)),
            25 => {
                let ids = self.world.region(input.v2(), input.v2(), input.i32());
                out.count(ids.len());
                ids.into_iter().for_each(|id| out.i32(id));
            }
            26 => {
                let geometry = input.geometry();
                let from = Transform { p: input.v2(), q: rotation(input.f32()) };
                let hit = self.world.shape_cast(&geometry, from, input.v2(), input.u32());
                out.bool(hit.is_some());
                if let Some((body, fraction)) = hit {
                    out.i32(body);
                    out.f32(fraction);
                }
            }
            27 => {
                let xf = self.world.interpolated_transform(input.reference(&self.bodies), input.f32());
                out.v2(xf.p);
                out.v2(xf.q);
            }
            30 => {
                let hit = self.world.cast_box(&box_cast(input, &self.bodies));
                out.bool(hit.is_some());
                if let Some(hit) = hit {
                    out.f32(hit.fraction);
                    out.v2(hit.normal);
                    out.i32(hit.body);
                    out.v2(hit.velocity);
                    out.bool(hit.one_way);
                }
            }
            _ => return false,
        }
        true
    }
}

fn main() -> io::Result<()> {
    let (words, result) = script::words()?;
    let mut scene = Scene::default();
    let mut out = Output::default();
    script::records(&words, |op, input| {
        let start = out.words.len();
        out.u32(0);
        let known = scene.build(op, input, &mut out) || scene.act(op, input) || scene.observe(op, input, &mut out);
        out.words[start] = (out.words.len() - start - 1) as u32;
        known
    })?;
    script::write(&result, &out.words)
}
