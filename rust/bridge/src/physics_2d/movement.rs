use super::{BodyType, Kept, V2};
use loom_runtime::display::physics_plans::Drive;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Motion {
    body: i32,
    steps: u32,
    x: f32,
    y: f32,
    speed: f32,
    acceleration: f32,
    facing: f32,
    horizontal: u8,
    active: u8,
    gliding: u8,
    arrived: u8,
}

impl Motion {
    fn drive(self) -> Option<Drive> {
        if self.active == 0 {
            return None;
        }
        let point = V2::new(self.x, self.y);
        Some(if self.gliding != 0 {
            Drive::Glide {
                destination: point,
                steps: self.steps.max(1),
            }
        } else {
            Drive::Steer {
                target: point,
                horizontal: self.horizontal != 0,
                speed: self.speed,
                acceleration: self.acceleration,
            }
        })
    }

    fn planned(body: i32, drive: Drive) -> Self {
        let mut m = Self {
            body,
            active: 1,
            ..Self::default()
        };
        match drive {
            Drive::Glide { destination, steps } => {
                m.steps = steps;
                m.gliding = 1;
                m.x = destination.x;
                m.y = destination.y;
            }
            Drive::Steer {
                target,
                horizontal,
                speed,
                acceleration,
            } => {
                m.x = target.x;
                m.y = target.y;
                m.horizontal = u8::from(horizontal);
                m.speed = speed;
                m.acceleration = acceleration;
            }
        }
        m
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Plan {
    body: i32,
    scale: f32,
    hz: f32,
    x: f32,
    y: f32,
    speed: f32,
    acceleration: f32,
    horizontal: bool,
    glide: bool,
    automatic: bool,
}

pub fn plan(id: u64, old: Motion, p: Plan) -> Option<Motion> {
    crate::with(id, |kept: &Kept| {
        let mut world = kept.lock().ok()?;
        if !world.is_valid(p.body)
            || !p.scale.is_finite()
            || p.scale <= 0.
            || p.x.abs() > 100_000.
            || !p.x.is_finite()
        {
            return None;
        }
        let b = p.body;
        if p.glide {
            if world.body_type(b) != BodyType::Kinematic || p.y.abs() > 100_000. || p.horizontal {
                return None;
            }
            return Some(Motion::planned(
                b,
                Drive::glide(&mut world, b, p.scale, p.hz, p.x, p.y, p.speed),
            ));
        }
        if world.body_type(b) == BodyType::Static {
            return None;
        }
        let speed = p.speed.clamp(0., 2000.);
        let acceleration = if p.automatic {
            speed * 4.
        } else {
            p.acceleration
        }
        .clamp(1., 20_000.);
        let drive = Drive::steer(
            &mut world,
            b,
            p.scale,
            p.x,
            (!p.horizontal).then_some(p.y),
            speed,
            acceleration,
            old.drive(),
        );
        Some(drive.map_or_else(Motion::default, |d| Motion::planned(b, d)))
    })?
}

pub fn advance(
    id: u64,
    entries: &mut [Motion],
    scale: f32,
    step: f32,
    gliding: bool,
) -> Option<bool> {
    crate::with(id, |kept: &Kept| {
        let mut world = kept.lock().ok()?;
        let mut changed = false;
        for m in entries {
            if (m.gliding != 0) != gliding {
                continue;
            }
            let Some(mut drive) = m.drive() else {
                continue;
            };
            if let Some(facing) = drive.advance(&mut world, m.body, scale, step, gliding) {
                if let Drive::Glide { steps, .. } = drive {
                    m.steps = steps;
                } else {
                    m.facing = facing;
                    changed = true;
                }
            } else {
                m.arrived = 1;
                m.active = 0;
                changed = true;
            }
        }
        Some(changed)
    })?
}
