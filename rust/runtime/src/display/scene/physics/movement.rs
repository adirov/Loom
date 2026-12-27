use super::{BodyType, Simulation, V2};
use loom_physics_2d::math::{PI, length};
use std::sync::Arc;

pub(super) enum Drive {
    Glide { destination: V2, steps: u32 },
    Steer { target: V2, horizontal: bool, speed: f32, acceleration: f32 },
}

impl Simulation {
    pub(super) fn fling(&mut self, body: i32, toss: bool, power: f32, spin: f32) {
        self.drives.remove(&body);
        let mut random = || loom_scene_2d::particle_random(&mut self.confetti.seed);
        let scale = self.config.scale;
        let (velocity, angular) = if toss {
            (
                V2::new((random() - 0.5) * 600., -700. - random() * 400.) / scale,
                (random() - 0.5) * 12.,
            )
        } else {
            (
                self.world.linear_velocity(body)
                    + V2::new((random() - 0.5) * 0.4 * power, -(0.55 + 0.45 * random()) * power) / scale,
                self.world.angular_velocity(body) + (random() - 0.5) * 2. * spin * PI / 180.,
            )
        };
        self.world.set_linear_velocity(body, velocity);
        self.world.set_angular_velocity(body, angular);
    }

    pub(super) fn shake(&mut self, strength: f32) {
        let mut bodies = self.members.values().filter(|m| m.body.kind == BodyType::Dynamic)
            .map(|m| (m.order, m.id)).collect::<Vec<_>>();
        bodies.sort_unstable();
        for (_, b) in bodies {
            let angle = loom_scene_2d::particle_random(&mut self.confetti.seed) * 2. * PI;
            let v = self.world.linear_velocity(b) +
                V2::new(angle.cos(), angle.sin() - 0.5) * strength / self.config.scale;
            self.world.set_linear_velocity(b, v);
        }
    }

    pub(super) fn glide(&mut self, b: i32, x: f32, y: f32, seconds: f32) {
        if !self.members.values().any(|m| m.id == b && m.body.kind == BodyType::Kinematic && m.body.platformer.is_none()) {
            return;
        }
        let destination = V2::new(x, y) / self.config.scale;
        let delta = destination - self.world.position(b);
        let duration = seconds.min(60.).max(length(delta) * self.config.scale / 20_000.);
        let hz = self.config.hz as f32;
        let steps = ((duration * hz).ceil() as u32).max(1);
        self.drives.insert(b, Drive::Glide { destination, steps });
        self.world.set_linear_velocity(b, delta * (hz / steps as f32));
    }

    pub(super) fn steer(&mut self, b: i32, x: f32, y: Option<f32>, speed: f32, acceleration: f32) {
        if !self.members.values().any(|m| m.id == b && m.body.kind != BodyType::Static) { return; }
        let horizontal = y.is_none();
        let previous = self.drives.remove(&b);
        if matches!(previous, Some(Drive::Glide { .. })) {
            self.world.set_linear_velocity(b, V2::ZERO);
        }
        if speed <= 0. {
            if previous.is_some() {
                let vy = if horizontal { self.world.linear_velocity(b).y } else { 0. };
                self.world.set_linear_velocity(b, V2::new(0., vy));
            }
            return;
        }
        let scale = self.config.scale;
        self.drives.insert(b, Drive::Steer {
            target: V2::new(x, y.unwrap_or(0.).clamp(-100_000., 100_000.)) / scale,
            horizontal,
            speed: speed / scale,
            acceleration: acceleration / scale,
        });
        self.world.wake(b);
    }

    pub(super) fn drive(&mut self, after: bool) {
        if self.drives.is_empty() { return; }
        let scale = self.config.scale;
        let arrival = 1.5 / scale;
        let step = self.clock.dt() as f32;
        self.drives.retain(|&body, drive| {
            let world = &mut self.world;
            match *drive {
                Drive::Glide { destination, ref mut steps } if after => {
                    *steps -= 1;
                    if *steps != 0 { return true; }
                    world.set_linear_velocity(body, V2::ZERO);
                    if world.position(body) != destination {
                        world.set_transform(body, destination, world.angle(body));
                    }
                }
                Drive::Steer { mut target, horizontal, speed, acceleration } if !after => {
                    let p = world.position(body);
                    let v = world.linear_velocity(body);
                    if horizontal { target.y = p.y; }
                    let delta = target - p;
                    let distance = length(delta);
                    if distance > arrival {
                        let braking = (speed * speed / (2. * acceleration)).max(arrival);
                        let wanted = delta / distance * speed.min(speed * distance / braking);
                        let mut change = wanted - if horizontal { V2::new(v.x, wanted.y) } else { v };
                        let most = acceleration * step;
                        let size = length(change);
                        if size > most { change = change / size * most; }
                        world.set_linear_velocity(body, v + change);
                        world.wake(body);
                        return true;
                    }
                    world.set_linear_velocity(body, V2::new(0., if horizontal { v.y } else { 0. }));
                }
                _ => return true,
            }
            if self.heard.has("arrive") && self.arrivals.len() < 16 {
                let name = self.members.values().find(|m| m.id == body).and_then(|m| m.label.clone()).unwrap_or_else(|| Arc::from(""));
                self.arrivals.push(name);
            }
            false
        });
    }
}
