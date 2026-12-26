pub mod body_flags {
    pub const ALIVE: u32 = 1;
    pub const AWAKE: u32 = 2;
    pub const BULLET: u32 = 4;
    pub const FIXED_ROTATION: u32 = 8;
    pub const SLEEP_ENABLED: u32 = 32;
    pub const DYNAMIC: u32 = 64;
    pub const KINEMATIC: u32 = 128;
}

pub mod contact_flags {
    pub const TOUCHING: u8 = 1;
    pub const SENSOR: u8 = 2;
    pub const EVENTS: u8 = 4;
    pub const LEFT_OUT: u8 = 8;
}

pub trait IslandState {
    fn flags(&self) -> u32;
    fn set_flags(&mut self, flags: u32);
    fn is_moving(&self) -> bool;
    fn stop(&mut self);
}

pub trait IslandSim {
    fn sleep_time(&self) -> f32;
    fn set_sleep_time(&mut self, time: f32);
}

pub trait PhysicsContact {
    fn bodies(&self) -> (i32, i32);
    fn flags(&self) -> u8;
    fn color(&self) -> u8;
    fn set_color(&mut self, color: u8);
}

pub trait PhysicsJoint {
    fn alive(&self) -> bool;
}
