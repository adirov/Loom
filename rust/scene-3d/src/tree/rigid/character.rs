use super::*;
use loom_physics::world_types::{QueryShape, ShapeCastHit};

pub(crate) const BIT: u32 = 0x1000_0000;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Settings {
    pub step: f32,
    pub slope_cos: f32,
    pub jump: f32,
}

pub(super) struct Character {
    radius: f32,
    half_height: f32,
    offset: V3,
    last: Option<V3>,
    ground: Option<i32>,
    step: f32,
    slope_cos: f32,
    jump: f32,
    vy: f32,
    pub walk: V3,
    pub route: Option<crate::game::Agent>,
}

const SKIN: f32 = 0.02;

impl Character {
    pub(super) fn new(spec: Spec, offset: V3, half: V, limits: BodyLimits) -> Option<Self> {
        let settings = spec.character?;
        let radius = half[0].max(half[2]).clamp(0.02, limits.max_extent);
        Some(Self {
            radius,
            half_height: (half[1].min(limits.max_extent) - radius).max(0.),
            offset,
            last: None,
            ground: None,
            step: settings.step.clamp(0., radius * 4.),
            slope_cos: settings.slope_cos,
            jump: 0.,
            vy: 0.,
            walk: V3::ZERO,
            route: None,
        })
    }

    pub(super) fn in_motion(&self) -> bool {
        self.ground.is_none() || self.jump > 0. || self.walk != V3::ZERO
    }

    pub(super) fn jump(&mut self, speed: f32) {
        self.jump = speed.clamp(0., 100.);
    }

    fn advance(p: &mut V3, delta: V3, hit: ShapeCastHit) {
        let length = delta.len();
        if length > 1e-9 {
            *p = *p + delta * (hit.fraction - SKIN / length).max(0.);
        }
    }

    fn step_up(&self, p: V3, d: V3, cast: &impl Fn(V3, V3) -> Option<ShapeCastHit>) -> Option<V3> {
        let up = V3::new(0., self.step, 0.);
        let lift = cast(p, up).map_or(self.step, |h| h.fraction * self.step - SKIN);
        if lift <= SKIN {
            return None;
        }
        let mut ahead = p + V3::new(0., lift, 0.);
        let flat = V3::new(d.x, 0., d.z);
        let length = flat.len();
        if length <= 1e-6 {
            return None;
        }
        let flat = flat * (self.radius.max(length) / length);
        if let Some(hit) = cast(ahead, flat) {
            if hit.fraction <= 0.05 {
                return None;
            }
            Self::advance(&mut ahead, flat, hit);
        } else {
            ahead = ahead + flat;
        }
        let down = V3::new(0., -lift - SKIN, 0.);
        let floor = cast(ahead, down)?;
        if floor.normal.y < self.slope_cos {
            return None;
        }
        Self::advance(&mut ahead, down, floor);
        Some(ahead)
    }

    pub(super) fn step(&mut self, world: &mut World, body: i32, spec: Spec, h: f32) -> bool {
        let start = world.position(body);
        let mut arrived = false;
        if let Some(route) = &mut self.route {
            if let Some(v) = route.velocity(h, start.to_array()) {
                self.walk = V3::from_array(v);
            } else {
                self.walk = V3::ZERO;
                self.route = None;
                arrived = true;
            }
        }
        let shape = QueryShape::Capsule {
            half_height: self.half_height,
            radius: self.radius,
        };
        let q = world.rotation(body);
        let offset = rotate(
            Quat::from_axis_angle(2. * q.y.atan2(q.w), V3::new(0., 1., 0.)),
            self.offset,
        );
        let swing = offset - self.last.replace(offset).unwrap_or(offset);
        let cast = |from, delta| {
            world.shape_cast_filtered(
                shape,
                Transform::new(from + offset, Quat::IDENTITY),
                delta,
                spec.shape.mask & !BIT,
                true,
                body,
            )
        };
        let carry = self
            .ground
            .filter(|&b| world.is_valid(b))
            .map_or(V3::ZERO, |b| world.linear_velocity(b));
        if self.jump > 0. && self.ground.is_some() {
            self.vy = self.jump;
            self.ground = None;
        }
        self.jump = 0.;
        self.vy = if self.ground.is_some() {
            0.
        } else {
            (self.vy + world.def.gravity.y * spec.body.gravity_scale * h).max(-200.)
        };
        let motion = V3::new(self.walk.x + carry.x, 0., self.walk.z + carry.z) * h;
        let mut delta = motion + swing;
        let mut p = start - swing;
        for _ in 0..3 {
            if delta.len_sq() <= 1e-12 {
                break;
            }
            let Some(hit) = cast(p, delta) else {
                p = p + delta;
                break;
            };
            let walkable = hit.normal.y >= self.slope_cos;
            if !walkable
                && self.ground.is_some()
                && self.step > 0.
                && motion != V3::ZERO
                && let Some(next) = self.step_up(p, delta, &cast)
            {
                p = next;
                break;
            }
            let before = p;
            Self::advance(&mut p, delta, hit);
            let rest = delta - (p - before);
            let mut normal = hit.normal;
            if !walkable {
                normal.y = 0.;
                if normal.len() <= 1e-6 {
                    break;
                }
                normal = normal.normalize();
            }
            delta = rest - normal * rest.dot(normal).min(0.);
            if !walkable {
                delta.y = 0.;
            }
        }
        let lift = if self.vy > 0. {
            0.
        } else {
            (carry.y * h).max(0.)
        };
        let dy = (self.vy + carry.y) * h - lift;
        let vertical = V3::new(0., dy, 0.);
        let snap = if self.ground.is_some() {
            self.step * 0.5 + SKIN
        } else {
            SKIN
        };
        let down = V3::new(0., dy - snap - SKIN, 0.);
        if dy <= 0.
            && let Some(hit) = cast(p, down)
            && hit.normal.y >= self.slope_cos
        {
            Self::advance(&mut p, down, hit);
            if Some(hit.body) == self.ground && lift > 0. {
                let up = V3::new(0., lift, 0.);
                if let Some(roof) = cast(p, up) {
                    Self::advance(&mut p, up, roof);
                } else {
                    p = p + up;
                }
            }
            self.ground = Some(hit.body);
            self.vy = 0.;
        } else {
            if let Some(hit) = cast(p, vertical) {
                Self::advance(&mut p, vertical, hit);
                if dy > 0. {
                    self.vy = 0.;
                }
            } else {
                p = p + vertical;
            }
            self.ground = None;
        }
        let velocity = (p - start) * (1. / h);
        if velocity != world.linear_velocity(body) {
            world.set_linear_velocity(body, velocity);
        }
        if velocity.len_sq() > 0. {
            world.wake(body);
        }
        arrived
    }
}
