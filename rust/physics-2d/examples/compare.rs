#![forbid(unsafe_code)]

use std::{env, fs, io};

use loom_physics_2d::admission::{WorldDef, valid, valid_vector};
use loom_physics_2d::collision::segment_distance;
use loom_physics_2d::contact_softness::ContactSoftness;
use loom_physics_2d::geometry::{Geometry, convex_hull};
use loom_physics_2d::lanes::{F4, mad, nmad, step, transpose};
use loom_physics_2d::math::*;

#[path = "support/pair.rs"]
mod pair;
#[path = "support/workers.rs"]
mod workers;

struct Input<'a> {
    words: &'a [u32],
    failed: bool,
}

impl Input<'_> {
    fn u32(&mut self) -> u32 {
        if let Some((&word, tail)) = self.words.split_first() {
            self.words = tail;
            word
        } else {
            self.failed = true;
            0
        }
    }

    fn i32(&mut self) -> i32 {
        self.u32() as i32
    }

    fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }

    fn v2(&mut self) -> V2 {
        V2::new(self.f32(), self.f32())
    }

    fn fw(&mut self) -> F4 {
        F4(std::array::from_fn(|_| self.f32()))
    }

    fn transform(&mut self) -> Transform {
        Transform { p: self.v2(), q: rotation(self.f32()) }
    }

    fn geometry(&mut self) -> Geometry {
        let kind = self.u32();
        let radius = self.f32();
        match kind {
            0 => Geometry::Circle { center: self.v2(), radius },
            1 => Geometry::Capsule { a: self.v2(), b: self.v2(), radius },
            2 => Geometry::Box {
                half_width: self.f32(),
                half_height: self.f32(),
                center: self.v2(),
                angle: self.f32(),
                radius,
            },
            3 => {
                let count = (self.u32() as usize).min(self.words.len() / 2);
                Geometry::Polygon { points: (0..count).map(|_| self.v2()).collect(), radius }
            }
            _ => Geometry::Segment { a: self.v2(), b: self.v2() },
        }
    }
}

#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
}

impl Output {
    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn i32(&mut self, value: i32) {
        self.u32(value as u32);
    }

    fn bool(&mut self, value: bool) {
        self.u32(u32::from(value));
    }

    fn f32(&mut self, value: f32) {
        self.u32(if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() });
    }

    fn v2(&mut self, v: V2) {
        self.f32(v.x);
        self.f32(v.y);
    }

    fn fw(&mut self, v: F4) {
        for f in v.0 {
            self.f32(f);
        }
    }

    fn aabb(&mut self, b: Aabb) {
        self.v2(b.lower);
        self.v2(b.upper);
    }
}

fn run_math(input: &mut Input, out: &mut Output) {
    let (a, b, c, d) = (input.v2(), input.v2(), input.v2(), input.v2());
    let t = input.f32();
    out.f32(min(a.x, b.x));
    out.f32(max(a.x, b.x));
    out.v2(vmin(a, b));
    out.v2(vmax(a, b));
    out.f32(dot(a, b));
    out.f32(cross(a, b));
    out.v2(cross_sv(t, a));
    out.v2(cross_vs(a, t));
    out.f32(length_squared(a));
    out.f32(length(a));
    out.v2(left_perp(a));
    out.v2(right_perp(a));
    out.v2(normalize(a));
    out.v2(rotate(a, b));
    out.v2(inv_rotate(a, b));
    out.v2(mul_rot(a, b));
    out.v2(inv_mul_rot(a, b));
    out.v2(rotation(t));
    out.f32(angle(a));
    out.v2(integrate_rotation(a, t));
    out.f32(relative_angle(b, a));
    out.v2(nlerp_rotation(a, b, t));
    out.v2(even_rotation(a, b, t));
    let x = Transform { p: c, q: a };
    let y = Transform { p: d, q: b };
    out.f32(x.angle());
    out.v2(x.apply(d));
    out.v2(x.inv_apply(d));
    let z = inv_mul_transforms(x, y);
    out.v2(z.p);
    out.v2(z.q);
    let bounds = Aabb { lower: a, upper: b };
    let other = Aabb { lower: c, upper: d };
    out.bool(bounds.overlaps(other));
    out.bool(bounds.contains(other));
    out.aabb(bounds.union(other));
    out.f32(bounds.cost());
    out.aabb(bounds.inflated(t));
    let sd = segment_distance(a, b, c, d);
    out.v2(sd.c1);
    out.v2(sd.c2);
    out.f32(sd.f1);
    out.f32(sd.f2);
    out.f32(sd.distance_squared);
}

fn run_lanes(input: &mut Input, out: &mut Output) {
    let (a, b, c, d) = (input.fw(), input.fw(), input.fw(), input.fw());
    out.fw(a + b);
    out.fw(a - b);
    out.fw(a * b);
    out.fw(a / b);
    out.fw(-a);
    out.fw(a.min(b));
    out.fw(a.max(b));
    out.fw(step(a, b));
    out.fw(a.clamp(b, c));
    out.fw(mad(a, b, c));
    out.fw(nmad(a, b, c));
    for column in transpose([a, b, c, d]) {
        out.fw(column);
    }
    let soft = ContactSoftness::new(a.0[0], b.0[0], c.0[0]);
    out.f32(soft.bias_rate);
    out.f32(soft.mass_scale);
    out.f32(soft.impulse_scale);
}

fn run_admission(input: &mut Input, out: &mut Output) {
    let gravity = input.v2();
    out.bool(valid(gravity.x));
    out.bool(valid_vector(gravity));
    let v = WorldDef {
        gravity,
        contact_hertz: input.f32(),
        contact_damping_ratio: input.f32(),
        joint_hertz: input.f32(),
        joint_damping_ratio: input.f32(),
        contact_push_max_velocity: input.f32(),
        restitution_threshold: input.f32(),
        max_linear_speed: input.f32(),
        sleep_threshold: input.f32(),
        time_to_sleep: input.f32(),
        max_bodies: input.i32() as isize,
        workers: input.i32() as isize,
        enable_sleep: input.u32() != 0,
        enable_continuous: input.u32() != 0,
    }
    .validated();
    out.v2(v.gravity);
    out.f32(v.contact_hertz);
    out.f32(v.contact_damping_ratio);
    out.f32(v.joint_hertz);
    out.f32(v.joint_damping_ratio);
    out.f32(v.contact_push_max_velocity);
    out.f32(v.restitution_threshold);
    out.f32(v.max_linear_speed);
    out.f32(v.sleep_threshold);
    out.f32(v.time_to_sleep);
    out.i32(v.max_bodies as i32);
    out.i32(v.workers as i32);
    out.bool(v.enable_sleep);
    out.bool(v.enable_continuous);
}

fn run_geometry(input: &mut Input, out: &mut Output) {
    let g = input.geometry();
    let density = input.f32();
    let local = input.v2();
    if let Geometry::Polygon { points, .. } = &g {
        let raw = convex_hull(points);
        out.u32(raw.len() as u32);
        for p in raw {
            out.v2(p);
        }
    }
    let hull = g.hull();
    out.bool(hull.is_some());
    if let Some(h) = hull {
        out.u32(h.points().len() as u32);
        out.f32(h.radius);
        out.v2(h.centroid);
        let mass = h.mass(density);
        out.f32(mass.mass);
        out.v2(mass.center);
        out.f32(mass.inertia);
        let (min, max) = h.extents(local);
        out.f32(min);
        out.f32(max);
        for (&p, &n) in h.points().iter().zip(h.normals()) {
            out.v2(p);
            out.v2(n);
        }
    }
}

fn main() -> io::Result<()> {
    let mut paths = env::args_os().skip(1);
    let source = paths.next().ok_or_else(|| io::Error::other("missing input path"))?;
    let target = paths.next().ok_or_else(|| io::Error::other("missing output path"))?;
    let data = fs::read(source)?;
    let (chunks, trailing) = data.as_chunks::<4>();
    if !trailing.is_empty() {
        return Err(io::Error::other("partial word"));
    }
    let words: Vec<u32> = chunks.iter().copied().map(u32::from_le_bytes).collect();
    let mut records = words.as_slice();
    let mut output = Output::default();
    while let [tag, size, rest @ ..] = records {
        let (payload, tail) = rest.split_at_checked(*size as usize).ok_or_else(|| io::Error::other("short record"))?;
        records = tail;
        let mut input = Input { words: payload, failed: false };
        let start = output.bytes.len();
        output.u32(0);
        match *tag {
            1 => run_math(&mut input, &mut output),
            2 => run_lanes(&mut input, &mut output),
            3 => run_admission(&mut input, &mut output),
            4 => run_geometry(&mut input, &mut output),
            5 => pair::run(&mut input, &mut output),
            10..=13 => workers::run(*tag, &mut input, &mut output),
            _ => return Err(io::Error::other("unknown comparison tag")),
        }
        if input.failed || !input.words.is_empty() {
            return Err(io::Error::other("incorrect record length"));
        }
        let size = ((output.bytes.len() - start) / 4 - 1) as u32;
        output.bytes[start..start + 4].copy_from_slice(&size.to_le_bytes());
    }
    if !records.is_empty() {
        return Err(io::Error::other("partial record header"));
    }
    fs::write(target, output.bytes)
}
