pub use super::movement::Drive;
pub use super::links::{Attachment, Tie, connect};
use super::{Body, BodyDef, Config, Fields, Geometry, PI, Result, Shape, ShapeDef, V2, flag};
use crate::{model::Value, values::Values};

impl Body {
    pub(super) fn definition(&self, position: V2, angle: f32, scale: f32) -> BodyDef {
        BodyDef {
            angle,
            linear_velocity: self.velocity / scale,
            angular_velocity: self.spin,
            linear_damping: self.linear,
            angular_damping: self.angular,
            gravity_scale: self.gravity,
            fixed_rotation: self.fixed || self.platformer.is_some(),
            bullet: self.bullet,
            ..BodyDef::new(self.kind, position)
        }
    }
    pub(super) fn shape(&self, sides: (u32, u32), events: bool) -> ShapeDef {
        ShapeDef {
            density: self.density,
            friction: self.friction,
            restitution: self.restitution,
            rolling_resistance: self.rolling,
            sensor: self.sensor,
            one_way: self.one_way,
            events: self.events && events,
            category: sides.0,
            mask: sides.1,
            ..ShapeDef::default()
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Placement {
    pub width: f64,
    pub height: f64,
    pub corner: f64,
    pub rotation: f32,
    pub scale: f32,
    pub x: f32,
    pub y: f32,
    pub category: u32,
    pub mask: u32,
    pub circle: bool,
}

pub struct Plan {
    pub collider: Collider,
    pub body: BodyDef,
    pub shape: ShapeDef,
    pub geometry: Geometry,
    pub platformer: bool,
    pub drag: bool,
    pub break_impulse: f32,
}

pub fn body(values: Values<'_>, record: Value, place: Placement) -> Result<Plan> {
    let fields = Fields { values, record };
    let body = Body::read(&fields)?;
    let position = V2::new(place.x, place.y) / place.scale;
    let sides = if body.collide {
        (place.category, place.mask)
    } else {
        (0x4000_0000, 0)
    };
    Ok(Plan {
        collider: Collider {
            kind: match body.shape {
                None => 0,
                Some(Shape::Box) => 1,
                Some(Shape::Circle) => 2,
                Some(Shape::Capsule) => 3,
                Some(Shape::Rounded) => 4,
            },
            radius: body.radius.unwrap_or(-1.),
            sensor: body.sensor,
            one_way: !body.sensor && flag(&fields, "oneWay", false)?,
        },
        body: body.definition(position, place.rotation * PI / 180., place.scale),
        geometry: body.geometry(
            [place.width, place.height],
            place.scale,
            place.circle,
            place.corner,
        ),
        shape: body.shape(sides, true),
        platformer: body.platformer.is_some(),
        drag: body.drag,
        break_impulse: body.break_impulse,
    })
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Limits {
    pub cap: usize,
    pub bodies: usize,
    pub fps: f64,
    pub steps: f64,
    pub game_bodies: usize,
    pub game_fps: f64,
    pub game_steps: f64,
    pub limited: bool,
    pub games: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Settings {
    pub seed: u64,
    pub display: f64,
    pub count: usize,
    pub substeps: usize,
    pub scale: f32,
    pub gx: f32,
    pub gy: f32,
    pub inertia: f32,
    pub hz: f32,
    pub bounds: bool,
    pub paused: bool,
    pub animations: bool,
    pub continuous: bool,
}

pub fn settings(values: Values<'_>, record: Value, limit: Limits) -> Result<Settings> {
    let fields = Fields { values, record };
    let c = Config::read(&fields)?;
    let requested = fields
        .input("hz")?
        .double()
        .filter(|h| h.is_finite())
        .map(|h| h.clamp(30., 240.));
    let mut settings = Settings {
        seed: c.seed,
        display: requested.unwrap_or_default(),
        count: c.limit.min(limit.cap),
        substeps: c.substeps as usize,
        scale: c.scale,
        gx: c.gravity.x,
        gy: c.gravity.y,
        inertia: c.inertia,
        hz: requested.unwrap_or(120.) as f32,
        bounds: c.bounds,
        paused: c.paused,
        animations: flag(&fields, "pauseAnimations", false)?,
        continuous: c.continuous && limit.games && limit.limited,
    };
    if limit.limited {
        settings.count = settings.count.min(limit.bodies);
        let (fps, steps) = if settings.continuous {
            settings.count = settings.count.min(limit.game_bodies);
            (limit.game_fps, limit.game_steps)
        } else {
            (limit.fps, limit.steps)
        };
        settings.hz = settings.hz.min(steps as f32);
        settings.display = requested.map_or(fps, |r| r.min(fps));
        settings.substeps = settings.substeps.min(4);
    }
    Ok(settings)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Collider {
    pub radius: f32,
    pub kind: u8,
    pub sensor: bool,
    pub one_way: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Outline {
    pub x: f32,
    pub y: f32,
    pub rounded: f32,
    pub valid: bool,
}

impl Collider {
    pub fn outline(self, size: [f64; 2], scale: f32, circle: bool, corner: f64) -> Option<Outline> {
        let shape = match self.kind {
            0 => None,
            1 => Some(Shape::Box),
            2 => Some(Shape::Circle),
            3 => Some(Shape::Capsule),
            4 => Some(Shape::Rounded),
            _ => return None,
        };
        let geometry = Body::solid(
            shape,
            (self.radius >= 0.).then_some(self.radius),
            size,
            scale,
            circle,
            corner,
        );
        let mut outline = Outline {
            valid: true,
            ..Outline::default()
        };
        if let Geometry::Circle { radius, .. } = geometry {
            outline.rounded = radius * scale;
        } else {
            let hull = geometry.hull()?;
            for point in hull.points() {
                outline.x = outline.x.max((point.x * scale).abs());
                outline.y = outline.y.max((point.y * scale).abs());
            }
            outline.rounded = hull.radius * scale;
        }
        Some(outline)
    }
}
