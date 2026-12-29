use super::Geometry;
use loom_runtime::{display::physics_plans, session::packet::value};
pub use physics_plans::{Collider, Limits, Outline, Placement, Settings};

#[repr(C)]
#[derive(Default)]
pub struct Plan {
    collider: Collider,
    x: f32,
    y: f32,
    angle: f32,
    vx: f32,
    vy: f32,
    spin: f32,
    linear: f32,
    angular: f32,
    gravity: f32,
    density: f32,
    friction: f32,
    restitution: f32,
    rolling: f32,
    break_impulse: f32,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    radius: f32,
    category: u32,
    mask: u32,
    kind: u8,
    geometry: u8,
    platformer: bool,
    drag: bool,
    fixed_rotation: bool,
    bullet: bool,
    one_way: bool,
    events: bool,
}

pub fn settings(input: &[u8], limits: Limits) -> Option<Settings> {
    value(input, |v, r| physics_plans::settings(v, r, limits).ok())?
}

pub fn plan(input: &[u8], place: Placement) -> Option<Plan> {
    let p = value(input, |v, r| physics_plans::body(v, r, place).ok())??;
    let body = p.body;
    let shape = p.shape;
    let (geometry, ax, ay, bx, by, radius) = match p.geometry {
        Geometry::Box {
            half_width,
            half_height,
            radius,
            ..
        } => (0, half_width, half_height, 0., 0., radius),
        Geometry::Circle { radius, .. } => (1, 0., 0., 0., 0., radius),
        Geometry::Capsule { a, b, radius } => (2, a.x, a.y, b.x, b.y, radius),
        _ => return None,
    };
    Some(Plan {
        collider: p.collider,
        x: body.position.x,
        y: body.position.y,
        angle: body.angle,
        vx: body.linear_velocity.x,
        vy: body.linear_velocity.y,
        spin: body.angular_velocity,
        linear: body.linear_damping,
        angular: body.angular_damping,
        gravity: body.gravity_scale,
        density: shape.density,
        friction: shape.friction,
        restitution: shape.restitution,
        rolling: shape.rolling_resistance,
        break_impulse: p.break_impulse,
        ax,
        ay,
        bx,
        by,
        radius,
        category: shape.category,
        mask: shape.mask,
        kind: body.kind as u8,
        geometry,
        platformer: p.platformer,
        drag: p.drag,
        fixed_rotation: body.fixed_rotation,
        bullet: body.bullet,
        one_way: shape.one_way,
        events: shape.events,
    })
}
