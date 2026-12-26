use crate::math::{V2, max, min};

pub const MAX_MAGNITUDE: f32 = 1e12;
pub const MAX_SHAPES: usize = 1 << 22;
pub const MAX_CONTACTS: usize = 1 << 22;
pub const MAX_JOINTS: usize = 1 << 20;
pub const MAX_GEOMETRY_ROWS: usize = 1 << 24;
pub const MAX_WORKERS: isize = 64;

#[inline]
pub fn valid(x: f32) -> bool {
    x.abs() <= MAX_MAGNITUDE
}

#[inline]
pub fn valid_vector(v: V2) -> bool {
    valid(v.x) && valid(v.y)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldDef {
    pub gravity: V2,
    pub contact_hertz: f32,
    pub contact_damping_ratio: f32,
    pub joint_hertz: f32,
    pub joint_damping_ratio: f32,
    pub contact_push_max_velocity: f32,
    pub restitution_threshold: f32,
    pub max_linear_speed: f32,
    pub sleep_threshold: f32,
    pub time_to_sleep: f32,
    pub enable_sleep: bool,
    pub enable_continuous: bool,
    pub max_bodies: isize,
    pub workers: isize,
}

impl Default for WorldDef {
    fn default() -> Self {
        Self {
            gravity: V2::new(0.0, -10.0),
            contact_hertz: 30.0,
            contact_damping_ratio: 10.0,
            joint_hertz: 60.0,
            joint_damping_ratio: 2.0,
            contact_push_max_velocity: 3.0,
            restitution_threshold: 1.0,
            max_linear_speed: 400.0,
            sleep_threshold: 0.05,
            time_to_sleep: 0.5,
            enable_sleep: true,
            enable_continuous: true,
            max_bodies: 1 << 20,
            workers: 4,
        }
    }
}

impl WorldDef {
    pub fn validated(mut self) -> Self {
        fn number(value: f32, fallback: f32, upper: f32) -> f32 {
            if valid(value) { min(max(value, 0.0), upper) } else { fallback }
        }

        let base = Self::default();
        if !valid_vector(self.gravity) {
            self.gravity = base.gravity;
        }
        self.contact_hertz = number(self.contact_hertz, base.contact_hertz, 1000.0);
        self.contact_damping_ratio = number(self.contact_damping_ratio, base.contact_damping_ratio, 1000.0);
        self.joint_hertz = number(self.joint_hertz, base.joint_hertz, 1000.0);
        self.joint_damping_ratio = number(self.joint_damping_ratio, base.joint_damping_ratio, 1000.0);
        self.contact_push_max_velocity = number(self.contact_push_max_velocity, base.contact_push_max_velocity, 1e6);
        self.restitution_threshold = number(self.restitution_threshold, base.restitution_threshold, 1e6);
        self.max_linear_speed = number(self.max_linear_speed, base.max_linear_speed, 1e6);
        self.sleep_threshold = number(self.sleep_threshold, base.sleep_threshold, 1e6);
        self.time_to_sleep = number(self.time_to_sleep, base.time_to_sleep, 1e6);
        self.max_bodies = self.max_bodies.clamp(0, base.max_bodies);
        self.workers = self.workers.clamp(1, MAX_WORKERS);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_apply_to_each_component() {
        let next = f32::from_bits(MAX_MAGNITUDE.to_bits() + 1);
        assert!(valid_vector(V2::new(-MAX_MAGNITUDE, MAX_MAGNITUDE)));
        for invalid in [next, -next, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            assert!(!valid(invalid));
            assert!(!valid_vector(V2::new(0.0, invalid)));
            assert!(!valid_vector(V2::new(invalid, 0.0)));
        }
    }

    #[test]
    fn invalid_values_fall_back_and_valid_values_saturate() {
        let input = WorldDef {
            gravity: V2::new(20.0, f32::NAN),
            contact_hertz: f32::INFINITY,
            contact_damping_ratio: MAX_MAGNITUDE,
            joint_hertz: -4.0,
            restitution_threshold: 3.0e20,
            time_to_sleep: 1e7,
            workers: isize::MAX,
            max_bodies: isize::MIN,
            enable_sleep: false,
            ..WorldDef::default()
        };
        let expected = WorldDef {
            contact_damping_ratio: 1000.0,
            joint_hertz: 0.0,
            time_to_sleep: 1e6,
            workers: 64,
            max_bodies: 0,
            enable_sleep: false,
            ..WorldDef::default()
        };
        assert_eq!(input.validated(), expected);
        assert_eq!(expected.validated(), expected);
        let opposite = WorldDef { max_bodies: isize::MAX, workers: isize::MIN, ..input }.validated();
        assert_eq!(opposite.max_bodies, 1 << 20);
        assert_eq!(opposite.workers, 1);
    }
}
