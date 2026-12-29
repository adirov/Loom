use loom_game::{CastHit, PlatformerInput, PlatformerState, PlatformerTuning, PlatformerWorld};
use std::collections::BTreeSet;

pub fn held_input(keys: &BTreeSet<String>) -> PlatformerInput {
    let has = |choices: &[&str]| choices.iter().any(|k| keys.contains(*k));
    PlatformerInput {
        walk: i32::from(has(&["right", "d"])) as f32 - i32::from(has(&["left", "a"])) as f32,
        jump: has(&["space", "up", "w"]),
        down: has(&["down", "s"]),
    }
}
pub trait ControllerPhysics {
    fn position(&self, id: i32) -> [f32; 2];
    fn gravity(&self) -> f32;
    fn cast(
        &self,
        filter: BodyFilter,
        half: [f32; 2],
        from: [f32; 2],
        by: [f32; 2],
        one_way: bool,
    ) -> Option<CastHit>;
    fn move_body(&mut self, id: i32, velocity: [f32; 2], wake: bool);
}
#[derive(Clone, Copy)]
pub struct BodyFilter {
    pub id: i32,
    pub category: u32,
    pub mask: u32,
}
struct Casts<'a, W> {
    world: &'a W,
    filter: BodyFilter,
}
impl<W: ControllerPhysics> PlatformerWorld for Casts<'_, W> {
    fn cast(&self, half: [f32; 2], from: [f32; 2], by: [f32; 2], one_way: bool) -> Option<CastHit> {
        self.world.cast(self.filter, half, from, by, one_way)
    }
}
pub struct Controller {
    pub filter: BodyFilter,
    pub tuning: PlatformerTuning,
    pub state: PlatformerState,
    pub keys: bool,
    pub input: PlatformerInput,
    pub half: [f32; 2],
    pub gravity_scale: f32,
    pub jump_height: f32,
}
impl Controller {
    pub fn new(
        filter: BodyFilter,
        size: [f64; 2],
        scale: f32,
        position: [f32; 2],
        keys: bool,
        option: impl Fn(&str) -> Option<f64>,
    ) -> Option<Self> {
        if !(scale.is_finite() && scale > 0.) {
            return None;
        }
        let get = |name: &str, d: f32, l: f32, h: f32| {
            option(name)
                .filter(|v| v.is_finite())
                .map_or(d, |x| (x as f32).clamp(l, h))
        };
        let acceleration = get("acceleration", 2400., 0., 200000.) / scale;
        let mut tuning = PlatformerTuning {
            speed: get("speed", 220., 0., 20000.) / scale,
            acceleration,
            deceleration: acceleration * 1.2,
            air_acceleration: acceleration * get("airControl", 0.65, 0., 1.),
            coyote_time: get("coyote", 0.1, 0., 1.),
            jump_buffer: get("buffer", 0.12, 0., 1.),
            air_jumps: get("airJumps", 0., 0., 8.) as i64,
            snap: get("snap", 8., 0., 200.) / scale,
            max_fall_speed: get("maxFall", 1200., 1., 20000.) / scale,
            low_jump_gravity: get("lowJumpGravity", 2.6, 1., 10.),
            fall_gravity: get("fallGravity", 1.7, 0.1, 10.),
            skin: 0.01,
            ..Default::default()
        };
        tuning.set_slope_degrees(get("slope", 50., 0., 89.));
        Some(Self {
            filter,
            tuning,
            state: PlatformerState::new(position),
            keys,
            input: PlatformerInput::default(),
            half: size.map(|v| (v as f32 / (2. * scale) - 0.005).max(0.01)),
            gravity_scale: get("gravityScale", 1., -100., 100.),
            jump_height: get("jumpHeight", 80., 0., 20000.) / scale,
        })
    }
    pub fn step(&mut self, dt: f32, held: PlatformerInput, world: &mut impl ControllerPhysics) {
        if !(dt.is_finite() && dt > 0.) {
            return;
        }
        let mut input = self.input;
        if self.keys {
            input.walk = (input.walk + held.walk).clamp(-1., 1.);
            input.jump |= held.jump;
            input.down |= held.down;
        }
        let g = world.gravity() * self.gravity_scale;
        let mut tuning = self.tuning.clone();
        tuning.jump_speed = (2. * g.max(0.) * self.jump_height).sqrt();
        let start = world.position(self.filter.id);
        self.state.position = start;
        self.state.step(
            input,
            &tuning,
            g,
            self.half,
            dt,
            &Casts {
                world,
                filter: self.filter,
            },
        );
        let v = std::array::from_fn(|i| (self.state.position[i] - start[i]) / dt);
        world.move_body(self.filter.id, v, v != [0.; 2]);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControllerRecord {
    pub position: [f64; 2],
    pub velocity: [f64; 2],
    pub grounded: bool,
    pub state: &'static str,
    pub facing: i32,
    pub wall: i64,
    pub coyote: f64,
}
impl Controller {
    pub fn record(&self, position: [f32; 2], scale: f32) -> ControllerRecord {
        let coords = |p: [f32; 2]| p.map(|x| ((x * scale) as f64 * 10.).round() / 10.);
        ControllerRecord {
            position: coords(position),
            velocity: coords(self.state.velocity),
            grounded: self.state.grounded,
            state: self.state.mode.name(),
            facing: if self.state.facing < 0. { -1 } else { 1 },
            wall: self.state.wall as i64,
            coyote: (self.state.coyote as f64 * 1000.).round() / 1000.,
        }
    }
    pub fn set_velocity(&mut self, v: [f32; 2], scale: f32, add: bool) -> bool {
        if !v.iter().all(|v| v.is_finite()) || !scale.is_finite() || scale <= 0. {
            return false;
        }
        for (speed, input) in self.state.velocity.iter_mut().zip(v) {
            let n = input.clamp(-20000., 20000.) / scale;
            *speed = if add { *speed + n } else { n }
        }
        if self.state.velocity[1] < 0. {
            self.state.grounded = false
        }
        true
    }
}
#[derive(Default)]
pub struct Controllers {
    order: Vec<Controller>,
    indices: std::collections::HashMap<i32, usize>,
}
impl Controllers {
    pub fn set(&mut self, c: Controller) {
        let i = self.indices.entry(c.filter.id).or_insert(self.order.len());
        if *i == self.order.len() {
            self.order.push(c)
        } else {
            self.order[*i] = c
        }
    }
    pub fn get(&self, id: i32) -> Option<&Controller> {
        self.order.get(*self.indices.get(&id)?)
    }
    pub fn get_mut(&mut self, id: i32) -> Option<&mut Controller> {
        self.order.get_mut(*self.indices.get(&id)?)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Controller> {
        self.order.iter()
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Controller> {
        self.order.iter_mut()
    }
    pub fn remove(&mut self, id: i32) -> Option<Controller> {
        let i = self.indices.remove(&id)?;
        let c = self.order.remove(i);
        for (k, shifted) in self.order[i..].iter().enumerate() {
            self.indices.insert(shifted.filter.id, i + k);
        }
        Some(c)
    }
}
