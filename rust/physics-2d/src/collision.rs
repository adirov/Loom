use crate::geometry::MAX_POLYGON_VERTICES;
use crate::lanes::F4;
use crate::math::{
    Transform, V2, cross, dot, inv_mul_transforms, left_perp, length, length_squared, max, min, normalize, rotate,
};

pub const LINEAR_SLOP: f32 = 0.005;
pub const SPECULATIVE_DISTANCE: f32 = 4.0 * LINEAR_SLOP;
pub const FLUSH_TOLERANCE: f32 = 0.1 * LINEAR_SLOP;
pub const SINKING_IN_ONE_STEP: f32 = LINEAR_SLOP;
pub const AABB_MARGIN: f32 = 0.1;

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertices {
    pub x: [f32; MAX_POLYGON_VERTICES],
    pub y: [f32; MAX_POLYGON_VERTICES],
}

impl Vertices {
    pub fn from_points(points: &[V2]) -> Self {
        let mut vertices = Self::default();
        for (i, &p) in points.iter().take(MAX_POLYGON_VERTICES).enumerate() {
            vertices.set(i, p);
        }
        vertices
    }

    #[inline]
    pub fn get(&self, i: usize) -> V2 {
        if i < MAX_POLYGON_VERTICES { V2::new(self.x[i], self.y[i]) } else { V2::ZERO }
    }

    #[inline]
    pub fn set(&mut self, i: usize, p: V2) {
        if i < MAX_POLYGON_VERTICES {
            self.x[i] = p.x;
            self.y[i] = p.y;
        }
    }

    #[inline]
    pub fn rotated(&self, q: V2) -> Self {
        Self {
            x: std::array::from_fn(|i| q.x * self.x[i] - q.y * self.y[i]),
            y: std::array::from_fn(|i| q.y * self.x[i] + q.x * self.y[i]),
        }
    }

    #[inline]
    pub fn transformed(&self, xf: Transform) -> Self {
        let r = self.rotated(xf.q);
        Self { x: r.x.map(|x| xf.p.x + x), y: r.y.map(|y| xf.p.y + y) }
    }

    pub fn shrunk(&self, size: f32, count: usize) -> Self {
        let count = count.min(MAX_POLYGON_VERTICES);
        let sum = (0..count).fold(V2::ZERO, |sum, i| sum + self.get(i));
        let middle = sum / count as f32 * (1.0 - size);
        Self { x: self.x.map(|x| middle.x + size * x), y: self.y.map(|y| middle.y + size * y) }
    }

    pub fn encloses(&self, p: V2, count: usize) -> bool {
        (3..=MAX_POLYGON_VERTICES).contains(&count)
            && (0..count).all(|i| {
                let v = self.get(i);
                cross(self.get((i + 1) % count) - v, p - v) >= 0.0
            })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Poly {
    pub v: Vertices,
    pub n: Vertices,
    pub count: usize,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ManifoldPoint {
    pub anchor_a: V2,
    pub anchor_b: V2,
    pub separation: f32,
    pub normal_impulse: f32,
    pub tangent_impulse: f32,
    pub max_normal_impulse: f32,
    pub id: u16,
}

impl ManifoldPoint {
    #[inline]
    pub fn world_point(&self) -> V2 {
        self.anchor_a
    }

    #[inline]
    pub fn set_world_point(&mut self, p: V2) {
        self.anchor_a = p;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Manifold {
    pub normal: V2,
    pub p0: ManifoldPoint,
    pub p1: ManifoldPoint,
    pub count: i32,
}

impl Manifold {
    fn single(normal: V2, point: V2, separation: f32, id: u16) -> Self {
        let p0 = ManifoldPoint { anchor_a: point, separation, id, ..Default::default() };
        Self { normal, p0, count: 1, ..Default::default() }
    }
}

#[inline]
pub fn make_id(a: usize, b: usize) -> u16 {
    u16::from_be_bytes([a as u8, b as u8])
}

#[inline]
pub fn collide(a: &Poly, xf_a: Transform, b: &Poly, xf_b: Transform) -> Manifold {
    match (a.count, b.count) {
        (1, 1) => circles(a, xf_a, b, xf_b),
        (1, _) => polygon_circle(b, xf_b, a, xf_a),
        (_, 1) => polygon_circle(a, xf_a, b, xf_b),
        _ => polygons(a, xf_a, b, xf_b),
    }
}

#[inline]
pub fn circles(a: &Poly, xf_a: Transform, b: &Poly, xf_b: Transform) -> Manifold {
    let ca = xf_a.apply(a.v.get(0));
    let cb = xf_b.apply(b.v.get(0));
    let d = cb - ca;
    let dist = length(d);
    let sep = dist - a.radius - b.radius;
    if !(sep <= SPECULATIVE_DISTANCE) {
        return Manifold::default();
    }
    let normal = if dist > 1e-9 { d / dist } else { V2::new(0.0, 1.0) };
    let pa = ca + a.radius * normal;
    let pb = cb - b.radius * normal;
    Manifold::single(normal, (pa + pb) * 0.5, sep, 0)
}

#[inline]
pub fn polygon_circle(a: &Poly, xf_a: Transform, b: &Poly, xf_b: Transform) -> Manifold {
    if !(1..=MAX_POLYGON_VERTICES).contains(&a.count) {
        return Manifold::default();
    }
    let c = xf_a.inv_apply(xf_b.apply(b.v.get(0)));
    let mut sep = f32::NEG_INFINITY;
    let mut edge = 0;
    for i in 0..a.count {
        let s = dot(a.n.get(i), c - a.v.get(i));
        if s > sep {
            sep = s;
            edge = i;
        }
    }
    if !(sep - a.radius - b.radius <= SPECULATIVE_DISTANCE) {
        return Manifold::default();
    }
    let v1 = a.v.get(edge);
    let v2 = a.v.get(if edge + 1 < a.count { edge + 1 } else { 0 });
    let u1 = dot(c - v1, v2 - v1);
    let u2 = dot(c - v2, v1 - v2);
    let (normal, ca) = if (u1 < 0.0 || u2 < 0.0) && sep > 1e-6 {
        let corner = if u1 < 0.0 { v1 } else { v2 };
        let normal = normalize(c - corner);
        let corner_sep = dot(c - corner, normal);
        if !(corner_sep - a.radius - b.radius <= SPECULATIVE_DISTANCE) {
            return Manifold::default();
        }
        (normal, corner + a.radius * normal)
    } else {
        let normal = a.n.get(edge);
        (normal, c + (a.radius - dot(c - v1, normal)) * normal)
    };
    let cb = c - b.radius * normal;
    Manifold::single(rotate(xf_a.q, normal), xf_a.apply((ca + cb) * 0.5), dot(cb - ca, normal), 0)
}

#[inline]
fn low_half(values: &[f32; MAX_POLYGON_VERTICES]) -> F4 {
    F4([values[0], values[1], values[2], values[3]])
}

#[inline]
pub fn max_separation(v1: &Vertices, n1: &Vertices, c1: usize, v2: &Vertices, c2: usize) -> (usize, f32) {
    let mut best = 0;
    let mut max_sep = f32::NEG_INFINITY;
    if matches!(c1, 2 | 4) && matches!(c2, 2 | 4) {
        let x = low_half(&v1.x);
        let y = low_half(&v1.y);
        let nx = low_half(&n1.x);
        let ny = low_half(&n1.y);
        let project = |j: usize| nx * (F4::splat(v2.x[j]) - x) + ny * (F4::splat(v2.y[j]) - y);
        let mut sep = project(0).min(project(1));
        if c2 == 4 {
            sep = sep.min(project(2).min(project(3)));
        }
        max_sep = sep.0[0];
        for i in 1..c1 {
            if sep.0[i] > max_sep {
                max_sep = sep.0[i];
                best = i;
            }
        }
    } else {
        for i in 0..c1.min(MAX_POLYGON_VERTICES) {
            let normal = n1.get(i);
            let p = v1.get(i);
            let mut sep = f32::INFINITY;
            for j in 0..c2.min(MAX_POLYGON_VERTICES) {
                sep = min(sep, dot(normal, v2.get(j) - p));
            }
            if sep > max_sep {
                max_sep = sep;
                best = i;
            }
        }
    }
    (best, max_sep)
}

struct Edge {
    start: V2,
    end: V2,
    first: usize,
    second: usize,
    radius: f32,
}

impl Edge {
    fn new(poly: &Poly, first: usize) -> Self {
        let second = if first + 1 < poly.count { first + 1 } else { 0 };
        Self { start: poly.v.get(first), end: poly.v.get(second), first, second, radius: poly.radius }
    }

    fn corner(&self, fraction: f32) -> Option<(usize, V2)> {
        if fraction == 0.0 {
            Some((self.first, self.start))
        } else if fraction == 1.0 {
            Some((self.second, self.end))
        } else {
            None
        }
    }
}

#[inline]
pub fn polygons(a: &Poly, xf_a: Transform, b: &Poly, xf_b: Transform) -> Manifold {
    let xf = inv_mul_transforms(xf_a, xf_b);
    let local_b = Poly { v: b.v.transformed(xf), n: b.n.rotated(xf.q), ..*b };
    polygons_local(a, &local_b, xf_a)
}

pub fn polygons_local(a: &Poly, b: &Poly, xf_a: Transform) -> Manifold {
    if !(1..=MAX_POLYGON_VERTICES).contains(&a.count) || !(1..=MAX_POLYGON_VERTICES).contains(&b.count) {
        return Manifold::default();
    }
    let (edge_a, sep_a) = max_separation(&a.v, &a.n, a.count, &b.v, b.count);
    let radius = a.radius + b.radius;
    if sep_a > SPECULATIVE_DISTANCE + radius {
        return Manifold::default();
    }
    let (edge_b, sep_b) = max_separation(&b.v, &b.n, b.count, &a.v, a.count);
    if sep_b > SPECULATIVE_DISTANCE + radius {
        return Manifold::default();
    }
    let flip = sep_b > FLUSH_TOLERANCE + sep_a;
    let (reference, incident, edge1) = if flip { (b, a, edge_b) } else { (a, b, edge_a) };
    let ref_normal = reference.n.get(edge1);
    let mut edge2 = 0;
    let mut min_dot = f32::INFINITY;
    for i in 0..incident.count {
        let d = dot(ref_normal, incident.n.get(i));
        if d < min_dot {
            min_dot = d;
            edge2 = i;
        }
    }
    let e1 = Edge::new(reference, edge1);
    let e2 = Edge::new(incident, edge2);
    if max(sep_a, sep_b) > FLUSH_TOLERANCE && radius > 0.0 {
        let r = segment_distance(e1.start, e1.end, e2.start, e2.end);
        if let (Some((i, p1)), Some((j, p2))) = (e1.corner(r.f1), e2.corner(r.f2)) {
            let dist = r.distance_squared.sqrt();
            if dist > SPECULATIVE_DISTANCE + radius {
                return Manifold::default();
            }
            let mut normal = normalize(p2 - p1);
            if length_squared(normal) == 0.0 {
                normal = ref_normal;
            }
            let ca = p1 + e1.radius * normal;
            let cb = p2 - e2.radius * normal;
            if flip {
                normal = -normal;
            }
            let id = if flip { make_id(j, i) } else { make_id(i, j) };
            return Manifold::single(rotate(xf_a.q, normal), xf_a.apply((ca + cb) * 0.5), dist - radius, id);
        }
    }
    clip(e1, e2, ref_normal, flip, xf_a)
}

fn clip(e1: Edge, e2: Edge, normal: V2, flip: bool, xf_a: Transform) -> Manifold {
    let tangent = left_perp(normal);
    let upper1 = dot(e1.end - e1.start, tangent);
    let upper2 = dot(e2.start - e1.start, tangent);
    let lower2 = dot(e2.end - e1.start, tangent);
    let mut lower = if lower2 < 0.0 && upper2 - lower2 > f32::EPSILON {
        e2.end + (e2.start - e2.end) * ((0.0 - lower2) / (upper2 - lower2))
    } else {
        e2.end
    };
    let mut upper = if upper2 > upper1 && upper2 - lower2 > f32::EPSILON {
        e2.end + (e2.start - e2.end) * ((upper1 - lower2) / (upper2 - lower2))
    } else {
        e2.start
    };
    let sep_lower = dot(lower - e1.start, normal);
    let sep_upper = dot(upper - e1.start, normal);
    lower += 0.5 * (e1.radius - e2.radius - sep_lower) * normal;
    upper += 0.5 * (e1.radius - e2.radius - sep_upper) * normal;
    let radius = e1.radius + e2.radius;
    let world_normal = rotate(xf_a.q, if flip { -normal } else { normal });
    let mut manifold = Manifold { normal: world_normal, ..Default::default() };
    let candidates = if flip {
        [
            (upper, sep_upper - radius, make_id(e2.first, e1.second)),
            (lower, sep_lower - radius, make_id(e2.second, e1.first)),
        ]
    } else {
        [
            (lower, sep_lower - radius, make_id(e1.first, e2.second)),
            (upper, sep_upper - radius, make_id(e1.second, e2.first)),
        ]
    };
    for (point, separation, id) in candidates {
        if separation <= SPECULATIVE_DISTANCE {
            let p = if manifold.count == 0 { &mut manifold.p0 } else { &mut manifold.p1 };
            p.anchor_a = xf_a.apply(point);
            p.separation = separation;
            p.id = id;
            manifold.count += 1;
        }
    }
    manifold
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SegmentDistance {
    pub c1: V2,
    pub c2: V2,
    pub f1: f32,
    pub f2: f32,
    pub distance_squared: f32,
}

#[inline]
pub fn segment_distance(p1: V2, q1: V2, p2: V2, q2: V2) -> SegmentDistance {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let dd1 = dot(d1, d1);
    let dd2 = dot(d2, d2);
    let rd1 = dot(r, d1);
    let rd2 = dot(d2, r);
    let eps = f32::EPSILON * f32::EPSILON;
    let mut f1 = 0.0;
    let mut f2 = 0.0;
    let clamp = |t: f32| min(max(t, 0.0), 1.0);
    if dd1 < eps || dd2 < eps {
        if dd1 >= eps {
            f1 = clamp(-rd1 / dd1);
        } else if dd2 >= eps {
            f2 = clamp(rd2 / dd2);
        }
    } else {
        let d12 = dot(d1, d2);
        let denom = dd1 * dd2 - d12 * d12;
        if denom != 0.0 {
            f1 = clamp((d12 * rd2 - rd1 * dd2) / denom);
        }
        f2 = (rd2 + d12 * f1) / dd2;
        if f2 < 0.0 {
            f2 = 0.0;
            f1 = clamp(-rd1 / dd1);
        } else if f2 > 1.0 {
            f2 = 1.0;
            f1 = clamp((d12 - rd1) / dd1);
        }
    }
    let c1 = p1 + f1 * d1;
    let c2 = p2 + f2 * d2;
    SegmentDistance { c1, c2, f1, f2, distance_squared: length_squared(c1 - c2) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Geometry;

    fn at(x: f32, y: f32) -> Transform {
        Transform { p: V2::new(x, y), ..Transform::IDENTITY }
    }

    #[test]
    fn vertex_rows_transform_all_lanes_and_shrink_about_the_mean() {
        assert_eq!(align_of::<Vertices>(), 16);
        assert_eq!(size_of::<Vertices>(), 64);
        let v = Vertices::from_points(&[V2::ZERO, V2::new(6.0, 0.0), V2::new(0.0, 3.0)]);
        assert!(v.encloses(V2::new(3.0, 1.5), 3));
        assert!(!v.encloses(V2::new(3.0, 1.6), 3));
        assert!(!v.encloses(V2::ZERO, 2));
        let shrunk = v.shrunk(0.5, 3);
        assert_eq!(shrunk.get(0), V2::new(1.0, 0.5));
        assert_eq!(shrunk.get(2), V2::new(1.0, 2.0));
        let xf = Transform { p: V2::new(4.0, 5.0), q: V2::new(0.0, 1.0) };
        let world = v.transformed(xf);
        assert_eq!(world.get(1), V2::new(4.0, 11.0));
        assert_eq!(world.get(7), xf.p);
    }

    #[test]
    fn invalid_counts_reject_shapes_and_bound_vertex_queries() {
        use crate::distance::{distance, support};
        use crate::shape_cast::ShapeCast;

        let b = Geometry::rectangle(2.0, 2.0).hull().unwrap().poly();
        let invalid = Poly { count: usize::MAX, ..b };
        let xf = Transform::IDENTITY;
        let v = &b.v;
        let count = invalid.count;
        let capacity = MAX_POLYGON_VERTICES;
        assert_eq!(collide(&invalid, xf, &b, xf), Manifold::default());
        assert_eq!(polygon_circle(&invalid, xf, &b, xf), Manifold::default());
        assert_eq!(v.get(usize::MAX), V2::ZERO);
        assert!(!v.encloses(V2::ZERO, count));
        assert_eq!(v.shrunk(0.5, count), v.shrunk(0.5, capacity));
        assert_eq!(support(v, count, xf.q), support(v, capacity, xf.q));
        let far = v.transformed(at(10.0, 0.0));
        assert_eq!(distance(v, count, &far, count), distance(v, capacity, &far, capacity));
        let sep = max_separation(v, &b.n, count, v, count);
        assert_eq!(sep, max_separation(v, &b.n, capacity, v, capacity));
        let cast = |n| ShapeCast::new(v, n, 0.0, V2::ZERO, xf.q);
        assert_eq!(cast(count).hit(&b, xf, 1.0), None);
        assert_eq!(cast(b.count).hit(&invalid, xf, 1.0), None);
    }

    #[test]
    fn circles_include_speculative_contacts_and_handle_coincident_centers() {
        let c = Geometry::circle(1.0).hull().unwrap().poly();
        let xf = Transform::IDENTITY;
        let m = collide(&c, xf, &c, xf);
        assert_eq!(m.count, 1);
        assert_eq!(m.normal, V2::new(0.0, 1.0));
        assert_eq!(m.p0.separation, -2.0);
        assert_eq!(m.p0.world_point(), V2::ZERO);
        assert_eq!(collide(&c, xf, &c, at(2.015625, 0.0)).p0.separation, 0.015625);
        assert_eq!(collide(&c, xf, &c, at(2.03125, 0.0)).count, 0);
        assert_eq!(collide(&c, xf, &c, at(f32::NAN, 0.0)), Manifold::default());
    }

    #[test]
    fn circle_is_second_for_box_face_and_corner_contacts() {
        let b = Geometry::rectangle(2.0, 2.0).hull().unwrap().poly();
        let c = Geometry::circle(0.5).hull().unwrap().poly();
        let xf = Transform::IDENTITY;
        let m = collide(&c, at(0.0, 1.25), &b, xf);
        assert_eq!(m, collide(&b, xf, &c, at(0.0, 1.25)));
        assert_eq!(m.normal, V2::new(0.0, 1.0));
        assert_eq!(m.p0.separation, -0.25);
        assert_eq!(m.p0.world_point(), V2::new(0.0, 0.875));
        assert_eq!(collide(&b, xf, &c, at(1.5, 1.5)).count, 0);
        assert_eq!(collide(&b, xf, &c, at(1.1875, 1.25)).normal, V2::new(0.6, 0.8));
    }

    #[test]
    fn collinear_circle_beyond_segment_keeps_first_face() {
        let line = Geometry::Segment { a: V2::new(-1.0, 0.0), b: V2::new(1.0, 0.0) };
        let segment = line.hull().unwrap().poly();
        let circle = Geometry::circle(0.5).hull().unwrap().poly();
        let m = collide(&segment, Transform::IDENTITY, &circle, at(2.0, 0.0));
        assert_eq!(m.count, 1);
        assert_eq!(m.normal, V2::new(0.0, -1.0));
        assert_eq!(m.p0.separation, -0.5);
    }

    #[test]
    fn clipped_box_contacts_keep_feature_ids_in_tangent_order() {
        let b = Geometry::rectangle(2.0, 2.0).hull().unwrap().poly();
        let m = collide(&b, Transform::IDENTITY, &b, at(1.75, 0.0));
        assert_eq!(m.count, 2);
        assert_eq!(m.normal, V2::new(1.0, 0.0));
        assert_eq!(m.p0.world_point(), V2::new(0.875, -1.0));
        assert_eq!(m.p1.world_point(), V2::new(0.875, 1.0));
        assert_eq!((m.p0.id, m.p1.id), (0x0100, 0x0203));
        assert_eq!((m.p0.separation, m.p1.separation), (-0.25, -0.25));
    }

    #[test]
    fn rounded_boxes_choose_corner_pair_without_clipping() {
        let mut b = Geometry::rectangle(2.0, 2.0).hull().unwrap().poly();
        b.radius = 0.25;
        let m = collide(&b, Transform::IDENTITY, &b, at(2.1875, 2.25));
        assert_eq!(m.count, 1);
        assert_eq!(m.normal, V2::new(0.6, 0.8));
        assert_eq!(m.p0.id, 0x0200);
        assert_eq!(m.p0.separation, -0.1875);
    }

    #[test]
    fn segment_parameters_cover_crossing_degenerate_and_parallel_inputs() {
        let start = V2::new(-2.0, 0.0);
        let end = V2::new(2.0, 0.0);
        let above = V2::new(0.0, 3.0);
        let crossing = segment_distance(start, end, above, -above);
        assert_eq!((crossing.f1, crossing.f2, crossing.distance_squared), (0.5, 0.5, 0.0));
        let point = segment_distance(above, above, start, end);
        assert_eq!((point.c1, point.c2, point.distance_squared), (above, V2::ZERO, 9.0));
        let parallel = segment_distance(start, end, above, end + above);
        assert_eq!((parallel.f1, parallel.f2, parallel.distance_squared), (0.5, 0.0, 9.0));
    }
}
