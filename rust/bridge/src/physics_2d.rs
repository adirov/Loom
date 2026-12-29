use std::{io::Write, mem::take, sync::Mutex};

use loom_physics_2d::{
    Kernels,
    admission::WorldDef,
    box_cast::BoxCast,
    geometry::Geometry,
    joints::{JointDef, JointType},
    math::{Transform, V2},
    types::{BodyDef, BodySim, BodyState, BodyType, ContactEvent, ShapeDef},
    world::World,
};

use crate::{LoomBridgeAnswer, bytes, find, keep};

const STATUS: usize = 11;

type Kept = Mutex<World>;

pub(crate) mod controller;
pub(crate) mod camera;
pub(crate) mod links;
pub(crate) mod movement;
pub(crate) mod pixels;
pub(crate) mod plans;

mod command {
    pub const CONFIGURE: u32 = 0;
    pub const CREATE_BODY: u32 = 1;
    pub const ADD_SHAPE: u32 = 2;
    pub const CREATE_JOINT: u32 = 3;
    pub const GROUND: u32 = 4;
    pub const DESTROY_BODY: u32 = 5;
    pub const DESTROY_JOINT: u32 = 6;
    pub const STEP: u32 = 7;
    pub const SET_LINEAR_VELOCITY: u32 = 8;
    pub const SET_ANGULAR_VELOCITY: u32 = 9;
    pub const SET_TRANSFORM: u32 = 10;
    pub const APPLY_IMPULSE: u32 = 11;
    pub const APPLY_ANGULAR_IMPULSE: u32 = 12;
    pub const APPLY_FORCE: u32 = 13;
    pub const APPLY_TORQUE: u32 = 14;
    pub const WAKE: u32 = 15;
    pub const SLEEP: u32 = 16;
    pub const RESTART_TURNS: u32 = 17;
    pub const SET_TARGET: u32 = 18;
    pub const SET_ANCHOR: u32 = 19;
    pub const SET_MOTOR_SPEED: u32 = 20;
    pub const SET_ISLAND: u32 = 21;
    pub const EVENTS: u32 = 22;
    pub const RAY: u32 = 23;
    pub const POINT: u32 = 24;
    pub const REGION: u32 = 25;
    pub const SHAPE_CAST: u32 = 26;
    pub const BOX_CAST: u32 = 27;
    pub const CONTACT_IMPULSE: u32 = 28;
    pub const CONTACT_IMPULSES: u32 = 29;
    pub const SHAPE: u32 = 30;
    pub const BODY: u32 = 31;
    pub const JOINT: u32 = 32;
    pub const JOINT_IMPULSE: u32 = 33;
    pub const JOINT_FORCE: u32 = 34;
    pub const OUTLINE: u32 = 35;
    pub const PROFILE: u32 = 36;
    pub const COUNTS: u32 = 37;
    pub const SET_PROFILING: u32 = 38;
    pub const UPDATE_PAIRS: u32 = 39;
    pub const SLEEP_ISLANDS: u32 = 40;
    pub const ISLAND: u32 = 41;
}

mod list {
    pub const REFUSAL: u32 = 0;
    pub const MEMORY: u32 = 1;
    pub const CONTACTS: u32 = 2;
    pub const JOINTS: u32 = 3;
    pub const SLEEP_TIMES: u32 = 4;
    pub const AWAKE: u32 = 5;
    pub const FAST: u32 = 6;
    pub const SOLVED_CONTACTS: u32 = 7;
}

const JOINTS: [JointType; 7] = [
    JointType::Distance,
    JointType::Revolute,
    JointType::Weld,
    JointType::Mouse,
    JointType::Motor,
    JointType::Prismatic,
    JointType::Wheel,
];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomPhysicsBody {
    origin: [f32; 2],
    turn: [f32; 2],
    center: [f32; 2],
    center_before: [f32; 2],
    turn_before: [f32; 2],
    local_center: [f32; 2],
    velocity: [f32; 2],
    spin: f32,
    mass: f32,
    inertia: f32,
    flags: u32,
}

impl LoomPhysicsBody {
    fn new(sim: &BodySim, state: &BodyState) -> Self {
        let point = |v: V2| [v.x, v.y];
        Self {
            origin: point(sim.origin()),
            turn: point(sim.q),
            center: point(sim.c),
            center_before: point(sim.c0),
            turn_before: point(sim.q0),
            local_center: point(sim.local_center),
            velocity: point(state.v),
            spin: state.w,
            mass: sim.mass,
            inertia: sim.inertia,
            flags: state.flags,
        }
    }
}

pub(crate) fn open(kernels: Kernels) -> LoomBridgeAnswer {
    keep(
        |_: &Kept| 0,
        || {
            let mut world = World::default();
            world.set_kernels(kernels);
            Some(Mutex::new(world))
        },
    )
}

pub(crate) fn run(id: u64, commands: &[u32], answer: &mut [u32]) -> bool {
    let Some((status, room)) = answer.split_first_chunk_mut() else {
        return false;
    };
    let kept = find::<Kept>(id);
    let Some(mut world) = kept.as_ref().and_then(|kept| kept.lock().ok()) else {
        return false;
    };
    let mut turn = Turn {
        world: &mut world,
        input: Input(commands),
        output: Output(room),
    };
    let is_done = turn.follow_all();
    if is_done {
        *status = turn.status();
    }
    is_done
}

pub(crate) fn bodies(id: u64, commands: &[u32], bodies: &mut [LoomPhysicsBody]) -> bool {
    let kept = find::<Kept>(id);
    let Some(mut world) = kept.as_ref().and_then(|kept| kept.lock().ok()) else {
        return false;
    };
    let mut turn = Turn {
        world: &mut world,
        input: Input(commands),
        output: Output(&mut []),
    };
    let is_whole = turn.follow_all() && bodies.len() == world.body_slots();
    if is_whole {
        world.take_changes(|body, sim, state| bodies[body] = LoomPhysicsBody::new(sim, state));
    }
    is_whole
}

pub(crate) fn list(id: u64, what: u32) -> LoomBridgeAnswer {
    bytes(|| {
        let kept = find::<Kept>(id)?;
        let world = kept.lock().ok()?;
        let mut list = Vec::new();
        let mut add = |numbers: &[i32]| {
            list.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
        };
        match what {
            list::REFUSAL => list.extend(world.last_admission_error().unwrap_or_default().bytes()),
            list::MEMORY => {
                for (name, size) in world.memory_report() {
                    writeln!(list, "{name} {size}").ok()?;
                }
            }
            list::CONTACTS => {
                for contact in world.contacts().iter() {
                    add(&[contact.flags.into(), contact.body_a, contact.body_b]);
                }
            }
            list::JOINTS => {
                for joint in world.joints() {
                    let kind = if joint.alive { joint.kind as i32 } else { -1 };
                    add(&[kind, joint.body_a, joint.body_b]);
                }
            }
            list::SLEEP_TIMES => {
                for sim in world.sims() {
                    add(&[sim.sleep_time.to_bits().cast_signed()]);
                }
            }
            list::AWAKE => add(world.awake_bodies()),
            list::FAST => add(world.fast_bodies()),
            list::SOLVED_CONTACTS => add(world.solved_contacts()),
            _ => return None,
        }
        Some(list)
    })
}

struct Input<'a>(&'a [u32]);

impl Input<'_> {
    fn word(&mut self) -> Option<u32> {
        self.0.split_off_first().copied()
    }

    fn id(&mut self) -> Option<i32> {
        self.word().map(u32::cast_signed)
    }

    fn number(&mut self) -> Option<f32> {
        self.word().map(f32::from_bits)
    }

    fn vector(&mut self) -> Option<V2> {
        Some(V2::new(self.number()?, self.number()?))
    }

    fn point(&mut self) -> Option<Option<V2>> {
        Some(match self.word()? {
            0 => None,
            _ => Some(self.vector()?),
        })
    }

    fn settings(&mut self) -> Option<WorldDef> {
        let flags = self.word()?;
        Some(WorldDef {
            gravity: self.vector()?,
            contact_hertz: self.number()?,
            contact_damping_ratio: self.number()?,
            joint_hertz: self.number()?,
            joint_damping_ratio: self.number()?,
            contact_push_max_velocity: self.number()?,
            restitution_threshold: self.number()?,
            max_linear_speed: self.number()?,
            sleep_threshold: self.number()?,
            time_to_sleep: self.number()?,
            max_bodies: self.id()? as isize,
            workers: self.id()? as isize,
            enable_sleep: flags & 1 != 0,
            enable_continuous: flags & 2 != 0,
        })
    }

    fn body(&mut self) -> Option<BodyDef> {
        let flags = self.word()?;
        Some(BodyDef {
            kind: match self.word()? {
                0 => BodyType::Static,
                1 => BodyType::Kinematic,
                2 => BodyType::Dynamic,
                _ => return None,
            },
            position: self.vector()?,
            angle: self.number()?,
            linear_velocity: self.vector()?,
            angular_velocity: self.number()?,
            linear_damping: self.number()?,
            angular_damping: self.number()?,
            gravity_scale: self.number()?,
            user_data: self.id()?,
            bullet: flags & 1 != 0,
            fixed_rotation: flags & 2 != 0,
            awake: flags & 4 != 0,
            sleep_enabled: flags & 8 != 0,
        })
    }

    fn shape(&mut self) -> Option<ShapeDef> {
        let flags = self.word()?;
        Some(ShapeDef {
            density: self.number()?,
            friction: self.number()?,
            restitution: self.number()?,
            rolling_resistance: self.number()?,
            category: self.word()?,
            mask: self.word()?,
            user_data: self.id()?,
            sensor: flags & 1 != 0,
            one_way: flags & 2 != 0,
            events: flags & 4 != 0,
        })
    }

    fn geometry(&mut self) -> Option<Geometry> {
        let (kind, radius) = (self.word()?, self.number()?);
        Some(match kind {
            0 => Geometry::Circle {
                center: self.vector()?,
                radius,
            },
            1 => Geometry::Capsule {
                a: self.vector()?,
                b: self.vector()?,
                radius,
            },
            2 => Geometry::Box {
                half_width: self.number()?,
                half_height: self.number()?,
                center: self.vector()?,
                angle: self.number()?,
                radius,
            },
            3 => {
                let count = self.word()? as usize;
                let points = self.0.split_off(..count.checked_mul(2)?)?;
                let point = |&[x, y]: &[u32; 2]| V2::new(f32::from_bits(x), f32::from_bits(y));
                Geometry::Polygon {
                    points: points.as_chunks().0.iter().map(point).collect(),
                    radius,
                }
            }
            4 => Geometry::Segment {
                a: self.vector()?,
                b: self.vector()?,
            },
            _ => return None,
        })
    }

    fn joint(&mut self) -> Option<JointDef> {
        let flags = self.word()?;
        Some(JointDef {
            kind: *JOINTS.get(self.word()? as usize)?,
            body_a: self.id()?,
            body_b: self.id()?,
            local_anchor_a: self.vector()?,
            local_anchor_b: self.vector()?,
            reference_angle: self.number()?,
            length: self.number()?,
            min_length: self.number()?,
            max_length: self.number()?,
            hertz: self.number()?,
            damping_ratio: self.number()?,
            lower: self.number()?,
            upper: self.number()?,
            motor_speed: self.number()?,
            max_motor_torque: self.number()?,
            max_force: self.number()?,
            max_torque: self.number()?,
            target: self.vector()?,
            linear_offset: self.vector()?,
            angular_offset: self.number()?,
            linear_hertz: self.number()?,
            angular_hertz: self.number()?,
            local_axis_a: self.vector()?,
            collide_connected: flags & 1 != 0,
            enable_spring: flags & 2 != 0,
            enable_limit: flags & 4 != 0,
            enable_motor: flags & 8 != 0,
        })
    }

    fn box_cast(&mut self) -> Option<BoxCast> {
        let flags = self.word()?;
        Some(BoxCast {
            half_size: self.vector()?,
            radius: self.number()?,
            from: self.vector()?,
            translation: self.vector()?,
            ignore: self.id()?,
            category: self.word()?,
            mask: self.word()?,
            one_way: flags & 1 != 0,
            skips_separating: flags & 2 != 0,
        })
    }
}

struct Output<'a>(&'a mut [u32]);

impl Output<'_> {
    fn word(&mut self, word: u32) -> Option<()> {
        *self.0.split_off_first_mut()? = word;
        Some(())
    }

    fn id(&mut self, id: i32) -> Option<()> {
        self.word(id.cast_unsigned())
    }

    fn numbers<const N: usize>(&mut self, numbers: [f32; N]) -> Option<()> {
        *self.0.split_off_mut(..N)?.first_chunk_mut()? = numbers.map(f32::to_bits);
        Some(())
    }

    fn vector(&mut self, v: V2) -> Option<()> {
        self.numbers([v.x, v.y])
    }

    fn settings(&mut self, def: &WorldDef) -> Option<()> {
        self.word(u32::from(def.enable_sleep) | u32::from(def.enable_continuous) << 1)?;
        self.vector(def.gravity)?;
        self.numbers([
            def.contact_hertz,
            def.contact_damping_ratio,
            def.joint_hertz,
            def.joint_damping_ratio,
            def.contact_push_max_velocity,
            def.restitution_threshold,
            def.max_linear_speed,
            def.sleep_threshold,
            def.time_to_sleep,
        ])?;
        self.word(def.max_bodies as u32)?;
        self.word(def.workers as u32)
    }

    fn events(&mut self, events: &[ContactEvent]) {
        let (rows, _) = take(&mut self.0).as_chunks_mut::<7>();
        for (row, event) in rows.iter_mut().zip(events) {
            let ids = [event.shape_a, event.shape_b, event.body_a, event.body_b];
            let numbers = [event.point.x, event.point.y, event.speed];
            row[..4].copy_from_slice(&ids.map(i32::cast_unsigned));
            row[4..].copy_from_slice(&numbers.map(f32::to_bits));
        }
    }

    fn impulses(&mut self, world: &World) -> Option<()> {
        let (count, room) = take(&mut self.0).split_first_mut()?;
        let mut rows = room.as_chunks_mut().0.iter_mut();
        *count = 0;
        world.visit_contact_impulses(|a, b, impulse| {
            if let Some(row) = rows.next() {
                *row = [a.cast_unsigned(), b.cast_unsigned(), impulse.to_bits()];
                *count += 1;
            }
        });
        Some(())
    }
}

struct Turn<'a> {
    world: &'a mut World,
    input: Input<'a>,
    output: Output<'a>,
}

impl Turn<'_> {
    fn status(&self) -> [u32; STATUS] {
        [
            self.world.body_slots(),
            self.world.body_count(),
            self.world.awake_body_count(),
            self.world.is_sleeping().into(),
            self.world.step_count(),
            self.world.contacts().len(),
            self.world.joint_count(),
            self.world.contact_begin_events().len(),
            self.world.contact_end_events().len(),
            self.world.sensor_begin_events().len(),
            self.world.sensor_end_events().len(),
        ]
        .map(|count| count as u32)
    }

    fn follow_all(&mut self) -> bool {
        while !self.input.0.is_empty() {
            if self.follow().is_none() {
                return false;
            }
        }
        true
    }

    fn follow(&mut self) -> Option<()> {
        let Self {
            world,
            input,
            output,
        } = self;
        match input.word()? {
            command::CONFIGURE => {
                world.configure(input.settings()?);
                output.settings(world.def())?;
            }
            command::CREATE_BODY => output.id(world.create_body(&input.body()?))?,
            command::ADD_SHAPE => {
                let (body, shape) = (input.id()?, input.shape()?);
                output.id(world.add_shape(body, &input.geometry()?, &shape))?;
            }
            command::CREATE_JOINT => output.id(world.create_joint(&input.joint()?))?,
            command::GROUND => output.id(world.ground_body())?,
            command::DESTROY_BODY => world.destroy_body(input.id()?),
            command::DESTROY_JOINT => world.destroy_joint(input.id()?),
            command::STEP => world.step(input.number()?, input.id()?),
            command::SET_LINEAR_VELOCITY => world.set_linear_velocity(input.id()?, input.vector()?),
            command::SET_ANGULAR_VELOCITY => {
                world.set_angular_velocity(input.id()?, input.number()?);
            }
            command::SET_TRANSFORM => {
                world.set_transform(input.id()?, input.vector()?, input.number()?);
            }
            command::APPLY_IMPULSE => {
                world.apply_linear_impulse(input.id()?, input.vector()?, input.point()?);
            }
            command::APPLY_ANGULAR_IMPULSE => {
                world.apply_angular_impulse(input.id()?, input.number()?);
            }
            command::APPLY_FORCE => {
                world.apply_force(input.id()?, input.vector()?, input.point()?);
            }
            command::APPLY_TORQUE => world.apply_torque(input.id()?, input.number()?),
            command::WAKE => world.wake(input.id()?),
            command::SLEEP => world.sleep(input.id()?),
            command::RESTART_TURNS => world.restart_turns(input.id()?, input.number()?),
            command::SET_TARGET => world.set_joint_target(input.id()?, input.vector()?),
            command::SET_ANCHOR => world.set_joint_anchor_a(input.id()?, input.vector()?),
            command::SET_MOTOR_SPEED => world.set_motor_speed(input.id()?, input.number()?),
            command::SET_PROFILING => world.set_profiling(input.word()? != 0),
            command::UPDATE_PAIRS => world.update_pairs(),
            command::SLEEP_ISLANDS => world.sleep_islands(),
            command::SET_ISLAND => world.set_island_parent(input.id()?, input.id()?),
            question => self.ask(question)?,
        }
        Some(())
    }

    fn ask(&mut self, question: u32) -> Option<()> {
        let Self {
            world,
            input,
            output,
        } = self;
        match question {
            command::EVENTS => output.events(match input.word()? {
                0 => world.contact_begin_events(),
                1 => world.contact_end_events(),
                2 => world.sensor_begin_events(),
                3 => world.sensor_end_events(),
                _ => return None,
            }),
            command::RAY => {
                let (from, to) = (input.vector()?, input.vector()?);
                if let Some(hit) = world.ray_cast_closest(from, to, input.word()?) {
                    output.word(1)?;
                    output.id(hit.shape)?;
                    output.id(hit.body)?;
                    output.vector(hit.point)?;
                    output.vector(hit.normal)?;
                    output.numbers([hit.fraction])?;
                } else {
                    output.word(0)?;
                }
            }
            command::POINT => {
                let body = world.query_point(input.vector()?, input.word()?);
                output.id(body.unwrap_or(-1))?;
            }
            command::REGION => {
                let bodies = world.region(input.vector()?, input.vector()?, input.id()?);
                output.word(bodies.len() as u32)?;
                bodies.into_iter().try_for_each(|body| output.id(body))?;
            }
            command::SHAPE_CAST => {
                let from = Transform {
                    p: input.vector()?,
                    q: input.vector()?,
                };
                let (translation, mask) = (input.vector()?, input.word()?);
                let hit = world.shape_cast(&input.geometry()?, from, translation, mask);
                if let Some((body, fraction)) = hit {
                    output.word(1)?;
                    output.id(body)?;
                    output.numbers([fraction])?;
                } else {
                    output.word(0)?;
                }
            }
            command::BOX_CAST => {
                if let Some(hit) = world.cast_box(&input.box_cast()?) {
                    output.word(1)?;
                    output.id(hit.body)?;
                    output.word(hit.one_way.into())?;
                    output.numbers([hit.fraction])?;
                    output.vector(hit.normal)?;
                    output.vector(hit.velocity)?;
                } else {
                    output.word(0)?;
                }
            }
            command::CONTACT_IMPULSE => {
                output.numbers([world.contact_impulse(input.id()?, input.id()?)])?;
            }
            command::CONTACT_IMPULSES => output.impulses(world)?,
            command::SHAPE => {
                let shape = input.id()?;
                output.id(world.shape_body(shape))?;
                output.id(world.shape_user_data(shape))?;
                output.word(world.is_sensor(shape).into())?;
            }
            command::BODY => {
                let body = input.id()?;
                output.id(world.user_data(body))?;
                output.word(world.shape_count(body) as u32)?;
            }
            command::JOINT => {
                let kind = world.joint_type(input.id()?);
                output.id(kind.map_or(-1, |kind| kind as i32))?;
            }
            command::JOINT_IMPULSE => output.numbers([world.joint_impulse(input.id()?)])?,
            command::JOINT_FORCE => output.vector(world.joint_reaction_force(input.id()?))?,
            command::OUTLINE => {
                if let Some(hull) = input.geometry()?.hull() {
                    output.word(hull.points().len() as u32)?;
                    output.numbers([hull.radius])?;
                    hull.points()
                        .iter()
                        .try_for_each(|&point| output.vector(point))?;
                } else {
                    output.word(0)?;
                }
            }
            command::PROFILE => {
                let times = world.profile();
                output.numbers(
                    [
                        times.pairs,
                        times.collide,
                        times.solve,
                        times.finalize,
                        times.continuous,
                        times.sleep,
                        times.total(),
                    ]
                    .map(|time| time as f32),
                )?;
            }
            command::COUNTS => {
                let stats = world.solver_stats();
                [
                    stats.touching,
                    stats.one_point,
                    stats.bundles,
                    stats.bundle_lanes,
                    world.geometry_rows(),
                ]
                .into_iter()
                .try_for_each(|count| output.word(count as u32))?;
            }
            command::ISLAND => output.id(world.island_parent(input.id()?))?,
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DONE, REFUSED};

    fn floats<const N: usize>(numbers: [f32; N]) -> [u32; N] {
        numbers.map(f32::to_bits)
    }

    fn body(kind: u32, y: f32) -> Vec<u32> {
        let mut words = vec![command::CREATE_BODY, 12, kind];
        words.extend(floats([0.0, y, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]));
        words.push(7);
        words
    }

    fn circle(body: u32) -> Vec<u32> {
        let mut words = vec![command::ADD_SHAPE, body, 4];
        words.extend(floats([1.0, 0.6, 0.0, 0.0]));
        words.extend([1, u32::MAX, 9, 0]);
        words.extend(floats([0.5, 0.0, 0.0]));
        words
    }

    fn ask(id: u64, commands: &[u32], length: usize) -> Option<Vec<u32>> {
        let mut answer = vec![0; STATUS + length];
        run(id, commands, &mut answer).then_some(answer)
    }

    #[test]
    fn a_ball_falls_onto_another_one() {
        let id = open(Kernels::default()).id;
        assert_eq!(ask(id, &body(0, 0.0), 1).unwrap()[STATUS], 0);
        assert_eq!(ask(id, &circle(0), 1).unwrap()[STATUS], 0);
        assert_eq!(ask(id, &[body(2, 1.5), circle(1)].concat(), 2).unwrap()[STATUS..], [1, 1]);
        let step = [command::STEP, (1.0_f32 / 60.0).to_bits(), 4];
        let mut ray = vec![command::RAY];
        ray.extend(floats([0.0, 5.0, 0.0, -5.0]));
        ray.push(u32::MAX);
        let answer = ask(id, &step.repeat(25), 0).unwrap();
        assert_eq!(answer, [2, 2, 1, 0, 25, 1, 0, 0, 0, 0, 0]);
        let mut rows = [LoomPhysicsBody::default(); 2];
        assert!(!bodies(id, &[], &mut rows[..1]));
        assert!(!bodies(id, &ray, &mut rows));
        assert!(bodies(id, &[], &mut rows));
        assert!((rows[1].center[1] - 1.0).abs() < 0.01);
        assert_eq!(rows[1].flags & 3, 3);
        let known = rows;
        rows[0].mass = 5.0;
        assert!(bodies(id, &[command::SLEEP, 1], &mut rows));
        assert_eq!((rows[0].mass, rows[1].center), (5.0, known[1].center));
        assert_eq!((rows[1].velocity, rows[1].flags & 2), ([0.0; 2], 0));
        let hit = &ask(id, &ray, 8).unwrap()[STATUS..];
        assert_eq!(hit[..3], [1, 1, 1]);
        assert!((f32::from_bits(hit[4]) - 1.5).abs() < 0.01);
        assert_eq!(list(id, list::CONTACTS).length, 12);
        assert!(crate::free(id));
    }

    #[test]
    fn many_questions_share_an_answer_that_held_other_words() {
        let id = open(Kernels::default()).id;
        let fall = [command::STEP, (1.0_f32 / 60.0).to_bits(), 4].repeat(40);
        let mut joint = vec![command::CREATE_JOINT, 0, JointType::Weld as u32, 0, 1];
        joint.extend([0; 25]);
        let world = [
            body(0, 0.0),
            circle(0),
            body(2, 0.9),
            circle(1),
            body(2, 3.0),
            circle(2),
        ];
        assert!(ask(id, &[world.concat(), joint, fall].concat(), 7).is_some());
        let question = |commands: &[u32], length: usize| {
            let mut answer = vec![u32::MAX; STATUS + length];
            assert!(run(id, commands, &mut answer));
            answer.split_off(STATUS)
        };
        let joints = [
            [command::JOINT_IMPULSE, 0],
            [command::JOINT_IMPULSE, 5],
            [command::JOINT_IMPULSE, 0],
        ];
        let pull = question(&joints[0], 1)[0];
        assert!(f32::from_bits(pull) > 0.0);
        assert_eq!(question(joints.as_flattened(), 3), [pull, 0, pull]);
        assert_eq!(
            question(&[command::JOINT, 0, command::JOINT, 5], 2),
            [2, u32::MAX]
        );
        let contacts = question(&[command::CONTACT_IMPULSES], 7);
        let push = question(&[command::CONTACT_IMPULSE, 1, 2], 1)[0];
        assert!(f32::from_bits(push) > 0.0);
        assert_eq!(contacts[0], 2);
        assert!(contacts[1..].chunks(3).any(|row| row[2] == push));
        let mut nowhere = vec![command::RAY];
        nowhere.extend(floats([50.0, 5.0, 50.0, -5.0]));
        nowhere.push(u32::MAX);
        assert_eq!(question(&nowhere, 8)[0], 0);
        assert!(crate::free(id));
    }

    #[test]
    fn broken_commands_are_refused_and_the_world_goes_on() {
        let id = open(Kernels::default()).id;
        let whole = body(2, 0.0);
        for length in 1..whole.len() {
            assert_eq!(ask(id, &whole[..length], 1), None);
        }
        assert_eq!(ask(id, &whole, 0), None);
        assert_eq!(ask(id, &[command::ISLAND + 1], 9), None);
        assert_eq!(ask(id, &body(3, 0.0), 1), None);
        assert_eq!(ask(id, &[command::OUTLINE, 3, 0, u32::MAX, 0], 9), None);
        assert_eq!(ask(id, &[command::EVENTS, 4], 7), None);
        assert!(!run(id, &[], &mut [0; STATUS - 1]));
        assert_eq!(ask(id, &whole, 1).unwrap()[STATUS], 1);
        assert_eq!(list(id, 99).state, REFUSED);
        assert_eq!(list(id, list::REFUSAL).state, DONE);
        assert!(crate::free(id));
        assert_eq!(ask(id, &[], 0), None);
    }

    #[test]
    fn ids_that_name_nothing_change_nothing() {
        let id = open(Kernels::default()).id;
        let empty = ask(id, &[], 0);
        for word in [u32::MAX, i32::MAX.cast_unsigned(), i32::MIN.cast_unsigned(), 0] {
            for command in command::DESTROY_BODY..=command::ISLAND {
                let commands = [&[command, word], &[0; 40][..]].concat();
                for count in 1..commands.len() {
                    ask(id, &commands[..count], 64);
                }
            }
        }
        let after = ask(id, &[], 0).unwrap();
        assert_eq!(after[..4], empty.unwrap()[..4]);
        assert!(crate::free(id));
    }
}
