use super::{Fields, InstanceId, Result, ShapeDef, Simulation, Simulations, V2, World, flag};
use loom_game::CastHit;
use loom_physics_2d::box_cast::BoxCast;
use loom_scene_2d::{BodyFilter, Controller, ControllerPhysics, ControllerRecord};
use std::cell::RefCell;

const OPTIONS: [&str; 13] = [
    "speed",
    "acceleration",
    "airControl",
    "coyote",
    "buffer",
    "airJumps",
    "snap",
    "maxFall",
    "lowJumpGravity",
    "fallGravity",
    "slope",
    "gravityScale",
    "jumpHeight",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spec {
    keys: bool,
    values: [Option<f32>; OPTIONS.len()],
}

impl Spec {
    pub(super) fn read(f: &Fields<'_>) -> Result<Self> {
        let mut values = [None; OPTIONS.len()];
        for (slot, key) in values.iter_mut().zip(OPTIONS) {
            *slot = f
                .input(key)?
                .double()
                .filter(|v| v.is_finite())
                .map(|v| v as f32);
        }
        Ok(Self {
            keys: flag(f, "keys", true)?,
            values,
        })
    }
}

fn pair(v: V2) -> [f32; 2] {
    [v.x, v.y]
}

fn vector([x, y]: [f32; 2]) -> V2 {
    V2::new(x, y)
}

struct Space<'a> {
    world: RefCell<&'a mut World>,
    gravity: f32,
}

impl ControllerPhysics for Space<'_> {
    fn position(&self, id: i32) -> [f32; 2] {
        pair(self.world.borrow().position(id))
    }

    fn gravity(&self) -> f32 {
        self.gravity
    }

    fn cast(
        &self,
        filter: BodyFilter,
        half: [f32; 2],
        from: [f32; 2],
        by: [f32; 2],
        one_way: bool,
    ) -> Option<CastHit> {
        let hit = self.world.borrow_mut().cast_box(&BoxCast {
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
            fraction: hit.fraction,
            normal: pair(hit.normal),
            body: hit.body,
            velocity: pair(hit.velocity),
            one_way: hit.one_way,
        })
    }

    fn move_body(&mut self, id: i32, velocity: [f32; 2], wake: bool) {
        let world = self.world.get_mut();
        world.set_linear_velocity(id, vector(velocity));
        if wake {
            world.wake(id);
        }
    }
}

impl Simulation {
    pub(super) fn attach_controller(
        &mut self,
        spec: Spec,
        id: i32,
        size: [f64; 2],
        shape: &ShapeDef,
    ) {
        let filter = BodyFilter {
            id,
            category: shape.category,
            mask: shape.mask,
        };
        if let Some(controller) = Controller::new(
            filter,
            size,
            self.config.scale,
            pair(self.world.position(id)),
            spec.keys,
            |key| {
                let i = OPTIONS.iter().position(|&k| k == key)?;
                spec.values[i].map(f64::from)
            },
        ) {
            self.controllers.set(controller);
        }
    }

    pub(super) fn step_controllers(&mut self) {
        let mut space = Space {
            gravity: self.world.def().gravity.y,
            world: RefCell::new(&mut self.world),
        };
        for controller in self.controllers.iter_mut() {
            controller.step(self.clock.dt() as f32, self.held, &mut space);
        }
    }
}

impl Simulations {
    pub(in crate::display::scene) fn sprite_motion(
        &self,
        id: InstanceId,
    ) -> Option<(f64, &'static str, bool)> {
        self.worlds.values().find_map(|sim| {
            let body = sim.members.get(&id)?.id;
            let state = &sim.controllers.get(body)?.state;
            Some((sim.clock.time(), state.mode.name(), state.facing < 0.))
        })
    }

    pub(in crate::display::scene) fn controller(
        &self,
        world: InstanceId,
        id: InstanceId,
    ) -> Option<i32> {
        let sim = self.worlds.get(&world)?;
        let body = sim.members.get(&id)?.id;
        sim.controllers.get(body).map(|_| body)
    }

    pub(in crate::display::scene) fn controller_record(
        &self,
        world: InstanceId,
        body: i32,
    ) -> Option<ControllerRecord> {
        let sim = self.worlds.get(&world)?;
        let c = sim.controllers.get(body)?;
        Some(c.record(pair(sim.world.position(body)), sim.config.scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Frame, Trust};
    use loom_physics_2d::types::BodyType;

    #[test]
    fn controller_reports_initial_state_then_falls_and_detaches() {
        use super::super::{Body, Config, Sides};
        let config = Config {
            gravity: V2::new(0., 1000.),
            seed: 1,
            pairs: Default::default(),
            layers: Default::default(),
            scale: 50.,
            bounds: false,
            paused: false, continuous: false, inertia: 0.,
            hz: 120,
            substeps: 4,
            tick_hz: 30.,
            time_scale: 1.,
            limit: 10,
        };
        let body = Body {
            kind: BodyType::Kinematic,
            drag: false,
            break_impulse: 0.,
            platformer: Some(Spec {
                keys: true,
                values: [None; OPTIONS.len()],
            }),
            shape: None,
            radius: None,
            velocity: V2::ZERO,
            spin: 0.,
            angular: 0.,
            linear: 0.,
            fixed: true,
            gravity: 1.,
            density: 1.,
            friction: 0.6,
            restitution: 0.,
            rolling: 0.,
            bullet: false,
            sensor: false,
            events: true,
            one_way: false,
            collide: true,
            sides: Sides::all(),
        };
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 16.,
            height: 16.,
        };
        let world = InstanceId(1);
        let hero = InstanceId(2);
        let mut sims = Simulations::default();
        let sample = |sims: &mut Simulations, time| {
            sims.begin(world, frame, config.clone(), Trust::App, time);
            let item = super::super::Item {
                body: body.clone(),
                links: None,
                name: crate::layout::tree::NIL,
                label: None,
                circle: false,
                corner: 0.,
                size: [frame.width, frame.height],
                layout: [0.; 2],
            };
            sims.place(world, hero, item, V2::new(1., 2.), 0.).unwrap();
            sims.finish();
            let body = sims.controller(world, hero).unwrap();
            sims.controller_record(world, body).unwrap()
        };
        let initial = sample(&mut sims, 0.);
        assert_eq!(initial.state, "fall");
        assert_eq!(initial.position, [50., 100.]);
        assert_eq!(initial.velocity, [0.; 2]);
        let falling = sample(&mut sims, 1. / 30.);
        assert!(!falling.grounded);
        assert!(falling.velocity[1] > 0.);
        assert!(falling.position[1] > 100.);
        assert_eq!(sample(&mut sims, 1. / 30.), falling);
        sims.begin(world, frame, config, Trust::App, 1. / 30.);
        sims.finish();
        assert_eq!(sims.controller(world, hero), None);
    }
}
