use crate::{FAILED_ANSWER, LoomBridgeAnswer, find, keep, with};
use loom_runtime::{
    display::camera_2d::{CameraState, host_camera, world_size},
    session::packet::value,
};
use std::sync::Mutex;

type State = Mutex<CameraState>;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub size: [f64; 2],
    pub target: [f64; 2],
    pub velocity: [f32; 2],
    pub has_target: bool,
}

impl Frame {
    fn position(self) -> Option<[f64; 2]> {
        self.has_target.then_some(self.target)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Motion {
    moving: bool,
    started: bool,
}

impl Motion {
    fn read(c: &CameraState) -> Self {
        Self {
            moving: c.moving(),
            started: c.rig().started(),
        }
    }
}

#[repr(C)]
pub struct Profile {
    state: LoomBridgeAnswer,
    fixed: [f32; 2],
    bounds: [f32; 4],
    dead_zone: [f32; 2],
    look_ahead: [f32; 2],
    smoothing: f32,
    lead_smoothing: f32,
    shake: f32,
    decay: f32,
    zoom: f32,
    has_fixed: bool,
    bounded: bool,
    motion: Motion,
}

impl Profile {
    pub fn failed() -> Self {
        Self {
            state: FAILED_ANSWER,
            fixed: [0.; 2],
            bounds: [0.; 4],
            dead_zone: [0.; 2],
            look_ahead: [0.; 2],
            smoothing: 0.,
            lead_smoothing: 0.,
            shake: 0.,
            decay: 0.,
            zoom: 1.,
            has_fixed: false,
            bounded: false,
            motion: Motion::default(),
        }
    }
}

pub fn open(
    previous: u64,
    input: &[u8],
    size: [f64; 2],
    frame: Frame,
    seed: u64,
    paused: bool,
) -> Option<Profile> {
    let mut state = if previous == 0 {
        CameraState::default()
    } else {
        find::<State>(previous)?.lock().ok()?.clone()
    };
    value(input, |v, r| {
        host_camera(
            v,
            r,
            &mut state,
            world_size(size),
            frame.size,
            seed,
            paused,
            frame.position(),
        )
        .ok()
    })??
    .then_some(())?;
    let camera = state.camera()?;
    let rig = state.rig();
    let [x, y, _] = rig.dead_zone;
    let [a, b, _] = rig.look_ahead;
    Some(Profile {
        fixed: camera.fixed.unwrap_or_default(),
        bounds: camera.bounds.unwrap_or_default(),
        dead_zone: [x, y],
        look_ahead: [a, b],
        smoothing: rig.smoothing,
        lead_smoothing: rig.look_ahead_smoothing,
        shake: rig.shake_amplitude[0],
        decay: rig.shake_decay,
        zoom: camera.zoom,
        has_fixed: camera.fixed.is_some(),
        bounded: camera.bounds.is_some(),
        motion: Motion::read(&state),
        state: keep(|_| 1, || Some(Mutex::new(state))),
    })
}

pub fn update<T: Default>(id: u64, body: impl FnOnce(&mut CameraState) -> T) -> T {
    with(id, |state: &State| {
        state.lock().ok().map(|mut camera| body(&mut camera))
    })
    .flatten()
    .unwrap_or_default()
}

pub fn step(id: u64, frame: Frame, dt: f32) -> Motion {
    update(id, |c| {
        c.step(dt, frame.size, frame.position(), frame.velocity);
        Motion::read(c)
    })
}

pub fn resize(id: u64, frame: Frame, paused: bool) -> Motion {
    update(id, |c| {
        c.resize(frame.size, frame.position(), paused);
        Motion::read(c)
    })
}

pub fn shake(id: u64, amount: f32) -> Motion {
    update(id, |c| {
        c.shake(amount);
        Motion::read(c)
    })
}

#[repr(C)]
#[derive(Default)]
pub struct Point {
    x: f64,
    y: f64,
    valid: bool,
}
impl From<[f64; 2]> for Point {
    fn from([x, y]: [f64; 2]) -> Self {
        Self { x, y, valid: true }
    }
}

pub fn show(id: u64, frame: Frame, alpha: f32, scale: f64) -> Point {
    update(id, |c| {
        c.show(alpha, frame.size, frame.position(), scale)
            .map(|v| v.center.into())
            .unwrap_or_default()
    })
}

pub fn size(width: f64, height: f64) -> Point {
    world_size([width, height])
        .map(Point::from)
        .unwrap_or_default()
}

pub fn measure(id: u64, point: [f64; 2], scale: f64) -> Point {
    update(id, |c| {
        let Some(camera) = c.camera() else {
            return Point::default();
        };
        if scale > 0. {
            camera.snapped(point, scale).into()
        } else {
            let [x, y, _] = camera.half(point);
            [x as f64, y as f64].into()
        }
    })
}
