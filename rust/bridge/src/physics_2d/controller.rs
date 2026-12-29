use super::{BoxCast, Kept, V2, World};
use crate::{LoomBridgeAnswer, keep, with, with_pair};
use loom_game::{CastHit, PlatformerInput, PlatformerMode};
use loom_runtime::{
    display::platformer::{BodyFilter, Controller, ControllerPhysics, held_input},
    model::Value,
    session::packet::value,
};
use std::{cell::RefCell, sync::Mutex};

struct Physics<'a>(RefCell<&'a mut World>);

fn pair(v: V2) -> [f32; 2] {
    [v.x, v.y]
}
fn vector([x, y]: [f32; 2]) -> V2 {
    V2::new(x, y)
}

impl ControllerPhysics for Physics<'_> {
    fn position(&self, id: i32) -> [f32; 2] {
        pair(self.0.borrow().position(id))
    }
    fn gravity(&self) -> f32 {
        self.0.borrow().def().gravity.y
    }
    fn cast(
        &self,
        filter: BodyFilter,
        half: [f32; 2],
        from: [f32; 2],
        by: [f32; 2],
        one_way: bool,
    ) -> Option<CastHit> {
        let hit = self.0.borrow_mut().cast_box(&BoxCast {
            half_size: vector(half),
            radius: 0.,
            from: vector(from),
            translation: vector(by),
            ignore: filter.id,
            category: filter.category,
            mask: filter.mask,
            one_way,
            skips_separating: true,
        })?;
        Some(CastHit {
            body: hit.body,
            fraction: hit.fraction,
            normal: pair(hit.normal),
            velocity: pair(hit.velocity),
            one_way: hit.one_way,
        })
    }
    fn move_body(&mut self, id: i32, velocity: [f32; 2], wake: bool) {
        let w = self.0.get_mut();
        w.set_linear_velocity(id, vector(velocity));
        if wake {
            w.wake(id);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Input {
    walk: f32,
    jump: bool,
    down: bool,
}
impl From<Input> for PlatformerInput {
    fn from(i: Input) -> Self {
        Self {
            walk: i.walk,
            jump: i.jump,
            down: i.down,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct State {
    facing: f32,
    landing_speed: f32,
    mode: u8,
    grounded: bool,
    landed: bool,
    jumped: bool,
}
fn mode(value: PlatformerMode) -> u8 {
    match value {
        PlatformerMode::Idle => 0,
        PlatformerMode::Run => 1,
        PlatformerMode::Jump => 2,
        PlatformerMode::Fall => 3,
    }
}
impl From<&Controller> for State {
    fn from(c: &Controller) -> Self {
        let s = &c.state;
        Self {
            facing: s.facing,
            landing_speed: s.landing_speed,
            mode: mode(s.mode),
            grounded: s.grounded,
            landed: s.landed,
            jumped: s.jumped,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Record {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    coyote: f64,
    wall: i64,
    facing: i32,
    grounded: bool,
}

pub fn keys(input: &[u8]) -> Option<Input> {
    value(input, |v, a| {
        let Value::List(id) = a else { return None };
        let keys = v
            .list(id)
            .ok()?
            .iter()
            .filter_map(|k| {
                let Value::String(id) = k else { return None };
                Some(v.string(*id).ok()?.to_owned())
            })
            .collect();
        let i = held_input(&keys);
        Some(Input {
            walk: i.walk,
            jump: i.jump,
            down: i.down,
        })
    })?
}

#[repr(C)]
pub struct Setup {
    width: f64,
    height: f64,
    x: f32,
    y: f32,
    scale: f32,
    body: i32,
    category: u32,
    mask: u32,
}

#[repr(C)]
pub struct Opened {
    handle: LoomBridgeAnswer,
    state: State,
    keys: bool,
}
impl Opened {
    pub fn failed() -> Self {
        Self {
            handle: crate::FAILED_ANSWER,
            state: State::default(),
            keys: false,
        }
    }
}

pub fn open(s: Setup, spec: &[u8]) -> Option<Opened> {
    let control = value(spec, |v, r| {
        let Value::Record(id) = r else { return None };
        let (names, values) = v.record(id).ok()?;
        let field = |key: &str| {
            let i = names.iter().position(|k| v.string(*k) == Ok(key))?;
            values.get(i).copied()
        };
        Controller::new(
            BodyFilter {
                id: s.body,
                category: s.category,
                mask: s.mask,
            },
            [s.width, s.height],
            s.scale,
            [s.x, s.y],
            field("keys").and_then(|k| v.truth(k).ok()).unwrap_or(true),
            |key| v.double(field(key)?),
        )
    })??;
    let state = State::from(&control);
    let keys = control.keys;
    let handle = keep(|_| 0, || Some(Mutex::new(control)));
    Some(Opened {
        handle,
        state,
        keys,
    })
}

fn update<T>(id: u64, work: impl FnOnce(&mut Controller) -> T) -> Option<T> {
    with::<Mutex<Controller>, _>(id, |value| {
        let mut control = value.lock().ok()?;
        Some(work(&mut control))
    })?
}

pub fn step(id: u64, world: u64, dt: f32, keys: bool, input: Input, held: Input) -> Option<State> {
    with_pair::<Kept, Mutex<Controller>, _>(world, id, |physics, activity| {
        let mut world = physics.lock().ok()?;
        let mut control = activity.lock().ok()?;
        let c = &mut *control;
        c.keys = keys;
        c.input = input.into();
        c.input.walk = c.input.walk.clamp(-1., 1.);
        c.step(dt, held.into(), &mut Physics(RefCell::new(&mut world)));
        Some(State::from(&*c))
    })?
}
pub fn velocity(id: u64, x: f32, y: f32, scale: f32, add: bool) -> Option<State> {
    update(id, |c| {
        c.set_velocity([x, y], scale, add);
        State::from(&*c)
    })
}
pub fn record(id: u64, x: f32, y: f32, scale: f32) -> Option<Record> {
    update(id, |c| {
        let r = c.record([x, y], scale);
        Record {
            x: r.position[0],
            y: r.position[1],
            vx: r.velocity[0],
            vy: r.velocity[1],
            coyote: r.coyote,
            wall: r.wall,
            facing: r.facing,
            grounded: r.grounded,
        }
    })
}

#[cfg(test)]
mod tests;
