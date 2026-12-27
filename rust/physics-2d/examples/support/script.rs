use std::path::{Path, PathBuf};
use std::{env, fs, io};

use loom_physics_2d::Kernels;
use loom_physics_2d::admission::WorldDef;
use loom_physics_2d::geometry::Geometry;
use loom_physics_2d::joints::{JointDef, JointType};
use loom_physics_2d::math::V2;
use loom_physics_2d::types::{BodyDef, BodyType, ShapeDef};

const JOINTS: [JointType; 7] = [
    JointType::Distance,
    JointType::Revolute,
    JointType::Weld,
    JointType::Mouse,
    JointType::Motor,
    JointType::Prismatic,
    JointType::Wheel,
];

pub fn kernels() -> Kernels {
    if env::var_os("PORTABLE").is_some() { Kernels::default() } else { loom_bridge::physics_2d_kernels() }
}

pub struct Input<'a> {
    pub words: &'a [u32],
    pub failed: bool,
}

pub fn invalid(offset: usize) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("bad record at word {offset}"))
}

pub fn words() -> io::Result<(Vec<u32>, PathBuf)> {
    let paths: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [script, result] = &paths[..] else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "two paths expected: SCRIPT RESULT"));
    };
    let script = fs::read(script)?;
    let (words, rest) = script.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the script is not whole words"));
    }
    Ok((words.iter().copied().map(u32::from_le_bytes).collect(), result.clone()))
}

pub fn write(path: &Path, words: &[u32]) -> io::Result<()> {
    let bytes: Vec<u8> = words.iter().copied().flat_map(u32::to_le_bytes).collect();
    fs::write(path, bytes)
}

pub fn records(words: &[u32], mut run: impl FnMut(u32, &mut Input<'_>) -> bool) -> io::Result<()> {
    let mut offset = 0;
    while let Some(&op) = words.get(offset) {
        let size = *words.get(offset + 1).ok_or_else(|| invalid(offset))? as usize;
        let body = words.get(offset + 2..offset + 2 + size).ok_or_else(|| invalid(offset))?;
        let mut input = Input { words: body, failed: false };
        if !run(op, &mut input) || input.failed || !input.words.is_empty() {
            return Err(invalid(offset));
        }
        offset += 2 + size;
    }
    Ok(())
}

impl Input<'_> {
    pub fn u32(&mut self) -> u32 {
        if let Some((&word, tail)) = self.words.split_first() {
            self.words = tail;
            word
        } else {
            self.failed = true;
            0
        }
    }

    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }

    pub fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }

    pub fn bool(&mut self) -> bool {
        self.u32() != 0
    }

    pub fn v2(&mut self) -> V2 {
        V2::new(self.f32(), self.f32())
    }

    pub fn reference(&mut self, ids: &[i32]) -> i32 {
        let handle = self.i32();
        ids.get(handle as usize).copied().unwrap_or(handle)
    }

    pub fn settings(&mut self) -> WorldDef {
        WorldDef {
            gravity: self.v2(),
            contact_hertz: self.f32(),
            contact_damping_ratio: self.f32(),
            joint_hertz: self.f32(),
            joint_damping_ratio: self.f32(),
            contact_push_max_velocity: self.f32(),
            restitution_threshold: self.f32(),
            max_linear_speed: self.f32(),
            sleep_threshold: self.f32(),
            time_to_sleep: self.f32(),
            max_bodies: self.i32() as isize,
            workers: self.i32() as isize,
            enable_sleep: self.bool(),
            enable_continuous: self.bool(),
        }
    }

    pub fn body(&mut self) -> BodyDef {
        let kind = match self.u32() {
            0 => BodyType::Static,
            1 => BodyType::Kinematic,
            2 => BodyType::Dynamic,
            _ => {
                self.failed = true;
                BodyType::Static
            }
        };
        BodyDef {
            kind,
            position: self.v2(),
            angle: self.f32(),
            linear_velocity: self.v2(),
            angular_velocity: self.f32(),
            linear_damping: self.f32(),
            angular_damping: self.f32(),
            gravity_scale: self.f32(),
            bullet: self.bool(),
            fixed_rotation: self.bool(),
            awake: self.bool(),
            sleep_enabled: self.bool(),
            user_data: self.i32(),
        }
    }

    pub fn shape(&mut self) -> ShapeDef {
        ShapeDef {
            density: self.f32(),
            friction: self.f32(),
            restitution: self.f32(),
            rolling_resistance: self.f32(),
            sensor: self.bool(),
            one_way: self.bool(),
            events: self.bool(),
            category: self.u32(),
            mask: self.u32(),
            user_data: self.i32(),
        }
    }

    pub fn geometry(&mut self) -> Geometry {
        let kind = self.u32();
        let radius = self.f32();
        match kind {
            0 => Geometry::Circle { center: self.v2(), radius },
            1 => Geometry::Capsule { a: self.v2(), b: self.v2(), radius },
            2 => Geometry::Box {
                half_width: self.f32(),
                half_height: self.f32(),
                center: self.v2(),
                angle: self.f32(),
                radius,
            },
            3 => {
                let count = (self.u32() as usize).min(self.words.len() / 2 + 1);
                Geometry::Polygon { points: (0..count).map(|_| self.v2()).collect(), radius }
            }
            4 => Geometry::Segment { a: self.v2(), b: self.v2() },
            _ => {
                self.failed = true;
                Geometry::Circle { center: V2::ZERO, radius }
            }
        }
    }

    pub fn joint(&mut self, bodies: &[i32]) -> JointDef {
        let kind = JOINTS.get(self.u32() as usize).copied();
        self.failed |= kind.is_none();
        JointDef {
            kind: kind.unwrap_or_default(),
            body_a: self.reference(bodies),
            body_b: self.reference(bodies),
            local_anchor_a: self.v2(),
            local_anchor_b: self.v2(),
            reference_angle: self.f32(),
            collide_connected: self.bool(),
            length: self.f32(),
            min_length: self.f32(),
            max_length: self.f32(),
            enable_spring: self.bool(),
            hertz: self.f32(),
            damping_ratio: self.f32(),
            enable_limit: self.bool(),
            lower: self.f32(),
            upper: self.f32(),
            enable_motor: self.bool(),
            motor_speed: self.f32(),
            max_motor_torque: self.f32(),
            max_force: self.f32(),
            max_torque: self.f32(),
            target: self.v2(),
            linear_offset: self.v2(),
            angular_offset: self.f32(),
            linear_hertz: self.f32(),
            angular_hertz: self.f32(),
            local_axis_a: self.v2(),
        }
    }
}
