use super::{Input, Output};
use loom_physics_2d::collision::{collide, max_separation};
use loom_physics_2d::distance::{distance, support};
use loom_physics_2d::shape_cast::ShapeCast;

pub fn run(input: &mut Input, out: &mut Output) {
    let hull_a = input.geometry().hull();
    let hull_b = input.geometry().hull();
    let xf_a = input.transform();
    let xf_b = input.transform();
    let translation = input.v2();
    let limit = input.f32();
    let shrink = input.f32();
    let probe = input.v2();
    let (Some(hull_a), Some(hull_b)) = (hull_a, hull_b) else {
        out.bool(false);
        return;
    };
    out.bool(true);
    let a = hull_a.poly();
    let b = hull_b.poly();
    let m = collide(&a, xf_a, &b, xf_b);
    out.i32(m.count);
    out.v2(m.normal);
    for p in [m.p0, m.p1] {
        out.v2(p.anchor_a);
        out.v2(p.anchor_b);
        out.f32(p.separation);
        out.f32(p.normal_impulse);
        out.f32(p.tangent_impulse);
        out.f32(p.max_normal_impulse);
        out.u32(p.id.into());
    }
    let va = a.v.transformed(xf_a);
    let vb = b.v.transformed(xf_b);
    let (pa, pb, d) = distance(&va, a.count, &vb, b.count);
    out.v2(pa);
    out.v2(pb);
    out.f32(d);
    out.u32(support(&va, a.count, probe) as u32);
    out.u32(support(&vb, b.count, -probe) as u32);
    let (edge_a, sep_a) = max_separation(&va, &a.n.rotated(xf_a.q), a.count, &vb, b.count);
    let (edge_b, sep_b) = max_separation(&vb, &b.n.rotated(xf_b.q), b.count, &va, a.count);
    out.u32(edge_a as u32);
    out.f32(sep_a);
    out.u32(edge_b as u32);
    out.f32(sep_b);
    let rotated = a.v.rotated(xf_a.q);
    let shrunk = a.v.shrunk(shrink, a.count);
    for i in 0..va.x.len() {
        out.v2(va.get(i));
        out.v2(rotated.get(i));
        out.v2(shrunk.get(i));
    }
    out.bool(va.encloses(probe, a.count));
    let cast = ShapeCast::new(&rotated, a.count, a.radius, xf_a.p, translation);
    let hit = cast.hit(&b, xf_b, limit);
    out.bool(hit.is_some());
    if let Some((fraction, normal)) = hit {
        out.f32(fraction);
        out.v2(normal);
    }
}
