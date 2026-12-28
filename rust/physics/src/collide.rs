use core::mem::swap;

use crate::distance::{closest_on_segment, closest_segment_segment, p3_distance_default};
use crate::heightfield::{HeightSamples, HeightfieldPatch};
use crate::heightfield_collision::heightfield_manifold;
use crate::hull_lanes::{
    EdgeArcs, HullLanes, HullRims, HullSweep, TriangleLanes, V3W, lane_max, lane_min, lowest_f4,
};
use crate::math::{
    F4, LINEAR_SLOP, SPECULATIVE_DISTANCE, Transform, V3, any_perpendicular, inv_rotate, rotate,
};
use crate::shapes::{
    Edge, Face, GeometryRows, MAX_POLY_FACES, MAX_POLY_VERTICES, PolyData, PolyView, Proxy,
    ShapeKind,
};
use crate::world_types::{Manifold, ManifoldPoint, SatCache, ShapeData};

const TRIANGLE_FACES: [Face; 2] = [
    Face { first: 0, count: 3 },
    Face { first: 3, count: 3 },
];

const TRIANGLE_FACE_VERTS: [i32; 6] = [0, 1, 2, 0, 2, 1];

const TRIANGLE_EDGES: [Edge; 3] = [
    Edge {
        v1: 0,
        v2: 1,
        f1: 0,
        f2: 1,
    },
    Edge {
        v1: 1,
        v2: 2,
        f1: 0,
        f2: 1,
    },
    Edge {
        v1: 2,
        v2: 0,
        f1: 0,
        f2: 1,
    },
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipVertex {
    pub p: V3,
    pub key: u32,
    pub sep: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocalPoint {
    pub p: V3,
    pub separation: f32,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocalManifold {
    pub normal: V3,
    pub points: [LocalPoint; 4],
    pub count: usize,
}

impl LocalManifold {
    #[inline(always)]
    pub fn add(&mut self, p: V3, separation: f32, id: u32) {
        if self.count >= 4 {
            return;
        }
        self.points[self.count] = LocalPoint { p, separation, id };
        self.count += 1;
    }

    #[inline(always)]
    pub fn lowest(&self) -> f32 {
        let mut s = f32::INFINITY;
        for i in 0..self.count {
            s = s.min(self.points[i].separation);
        }
        s
    }

    #[inline(always)]
    pub fn point(&self, i: usize) -> LocalPoint {
        self.points[i.min(3)]
    }

    #[inline(always)]
    pub fn set_point(&mut self, i: usize, p: LocalPoint) {
        self.points[i.min(3)] = p;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainManifold {
    pub best: LocalManifold,
    pub deepest: f32,
    pub count: usize,
}

impl Default for TerrainManifold {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

impl TerrainManifold {
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            best: LocalManifold {
                normal: V3::ZERO,
                points: [LocalPoint {
                    p: V3::ZERO,
                    separation: 0.0,
                    id: 0,
                }; 4],
                count: 0,
            },
            deepest: f32::INFINITY,
            count: 0,
        }
    }

    #[inline(always)]
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    pub fn add(&mut self, m: &LocalManifold, key: u32, round: bool, points: &mut [ClipVertex]) {
        for i in 0..m.count {
            let p = m.point(i);
            let id = (key << 21) | ((p.id ^ (p.id >> 11)) & 0x1F_FFFF);
            let aligned = self.best.normal.dot(m.normal) > 0.95;
            if p.separation < self.deepest {
                self.deepest = p.separation;
                self.best.normal = m.normal;
                if !aligned {
                    self.count = 0;
                }
                if round {
                    self.best.count = 0;
                    self.best.add(p.p, p.separation, id);
                }
            } else if !aligned {
                continue;
            }
            if !round {
                if self.count >= 32 {
                    self.reduce_points(points);
                }
                if self.count >= 32 {
                    continue;
                }
                points[self.count] = ClipVertex {
                    p: p.p,
                    key: id,
                    sep: p.separation,
                };
                self.count += 1;
            }
        }
    }

    fn reduce_points(&mut self, points: &mut [ClipVertex]) {
        let mut m = LocalManifold::default();
        Collide::reduce(&points[..self.count], self.best.normal, &mut m);
        self.count = m.count;
        for i in 0..self.count {
            let p = m.point(i);
            points[i] = ClipVertex {
                p: p.p,
                key: p.id,
                sep: p.separation,
            };
        }
    }
}

#[derive(Clone, Debug)]
pub struct Scratch {
    pub verts: Vec<V3>,
    pub planes: Vec<F4>,
    pub clip_a: Vec<ClipVertex>,
    pub clip_b: Vec<ClipVertex>,
    pub terrain_points: Vec<ClipVertex>,
    pub rims: Box<HullRims>,
    pub lanes_a: HullLanes,
    pub lanes_b: HullLanes,
    pub sweep: HullSweep,
    pub triangle: TriangleLanes,
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

impl Scratch {
    pub fn new() -> Self {
        Self {
            verts: vec![V3::ZERO; MAX_POLY_VERTICES],
            planes: vec![F4::ZERO; MAX_POLY_FACES],
            clip_a: vec![ClipVertex::default(); 4 * MAX_POLY_VERTICES],
            clip_b: vec![ClipVertex::default(); 4 * MAX_POLY_VERTICES],
            terrain_points: vec![ClipVertex::default(); 32],
            rims: Box::default(),
            lanes_a: HullLanes::new(),
            lanes_b: HullLanes::new(),
            sweep: HullSweep::new(),
            triangle: TriangleLanes::default(),
        }
    }

    pub fn load(&mut self, hull: &PolyData, rows: GeometryRows<'_>) {
        let start = hull.v_start as usize;
        let count = hull.v_count as usize;
        self.lanes_a.load(&rows.verts[start..start + count]);
        self.sweep.load(hull, rows);
    }

    #[inline(always)]
    pub fn transform_triangle(&mut self, a: V3, b: V3, c: V3, front: F4, xf: Transform) {
        self.verts[0] = xf.apply(a);
        self.verts[1] = xf.apply(b);
        self.verts[2] = xf.apply(c);
        self.planes[0] = Collide::transform_plane(front, xf);
        self.planes[1] = Collide::transform_plane(-front, xf);
        self.triangle = TriangleLanes::new(self.verts[0], self.verts[1], self.verts[2]);
    }
}

pub struct Collide;

impl Collide {
    pub fn spheres(r_a: f32, c_b: V3, r_b: f32) -> LocalManifold {
        let mut m = LocalManifold::default();
        let d = c_b.len();
        let sep = d - r_a - r_b;
        if !(sep <= SPECULATIVE_DISTANCE) {
            return m;
        }
        let n = if d > 1e-9 {
            c_b / d
        } else {
            V3::new(0.0, 1.0, 0.0)
        };
        m.normal = n;
        let p_a = n * r_a;
        let p_b = c_b - n * r_b;
        m.add((p_a + p_b) * 0.5, sep, 0);
        m
    }

    pub fn sphere_segment(r_a: f32, s0: V3, s1: V3, r_b: f32) -> LocalManifold {
        let q = closest_on_segment(V3::ZERO, s0, s1);
        Self::spheres(r_a, q, r_b)
    }

    pub fn segments(
        a0: V3,
        a1: V3,
        r_a: f32,
        b0: V3,
        b1: V3,
        r_b: f32,
    ) -> LocalManifold {
        let mut m = LocalManifold::default();
        let d_a = a1 - a0;
        let d_b = b1 - b0;
        let l_a = d_a.len();
        let l_b = d_b.len();
        let (s, t) = closest_segment_segment(a0, a1, b0, b1);
        let pa = a0 + d_a * s;
        let pb = b0 + d_b * t;
        let delta = pb - pa;
        let d = delta.len();
        let sep = d - r_a - r_b;
        if !(sep <= SPECULATIVE_DISTANCE) {
            return m;
        }
        m.normal = if d > 1e-9 {
            delta / d
        } else {
            any_perpendicular(if l_a > 1e-6 {
                d_a / l_a
            } else {
                V3::new(1.0, 0.0, 0.0)
            })
        };
        if l_a > 1e-6 && l_b > 1e-6 {
            let u_a = d_a / l_a;
            let u_b = d_b / l_b;
            if u_a.dot(u_b).abs() > 0.995 {
                let reference = u_a;
                let mut t0 = (b0 - a0).dot(reference);
                let mut t1 = (b1 - a0).dot(reference);
                if t0 > t1 {
                    swap(&mut t0, &mut t1);
                }
                let lo = t0.max(0.0);
                let hi = t1.min(l_a);
                if hi - lo > 1e-3 {
                    for k in 0..2 {
                        let t = if k == 0 { lo } else { hi };
                        let pa_k = a0 + reference * t;
                        let pb_k = Self::closest_on_line(pa_k, b0, u_b);
                        let delta_k = pb_k - pa_k;
                        if delta_k.len() - r_a - r_b > SPECULATIVE_DISTANCE {
                            break;
                        }
                        let qa = pa_k + m.normal * r_a;
                        let qb = pb_k - m.normal * r_b;
                        m.add((qa + qb) * 0.5, delta_k.dot(m.normal) - r_a - r_b, k as u32);
                    }
                    if m.count == 2 {
                        return m;
                    }
                    m.count = 0;
                }
            }
        }
        let n = m.normal;
        m.add((pa + n * r_a + pb - n * r_b) * 0.5, sep, 0);
        m
    }

    #[inline(always)]
    pub fn closest_on_line(p: V3, a: V3, u: V3) -> V3 {
        a + u * (p - a).dot(u)
    }

    #[inline(always)]
    pub fn sphere_poly(
        r_a: f32,
        proxy: &Proxy<'_>,
        xf: Transform,
        face_count: usize,
        plane: impl Fn(usize) -> F4,
    ) -> LocalManifold {
        let mut m = LocalManifold::default();
        let out = p3_distance_default(&Proxy::point(V3::ZERO, r_a), proxy, xf);
        if !out.overlap && out.distance > 1e-5 - r_a {
            if !(out.distance <= SPECULATIVE_DISTANCE) {
                return m;
            }
            m.normal = out.normal;
            m.add((out.point_a + out.point_b) * 0.5, out.distance, 0);
            return m;
        }
        let c = xf.inv_apply(V3::ZERO);
        let mut best = f32::NEG_INFINITY;
        let mut best_face = 0usize;
        for f in 0..face_count {
            let p = plane(f);
            let s = p.0[0] * c.x + p.0[1] * c.y + p.0[2] * c.z - p.0[3];
            if s > best {
                best = s;
                best_face = f;
            }
        }
        let pl = plane(best_face);
        let n_b = rotate(xf.q, pl.xyz());
        m.normal = -n_b;
        let sep = best - r_a;
        let on_b = -n_b * best;
        m.add((on_b - n_b * r_a) * 0.5, sep, best_face as u32);
        m
    }

    #[inline(always)]
    fn transform_planes(planes: &[F4], count: usize, xf: Transform, out: &mut [F4]) {
        for f in 0..count {
            out[f] = Self::transform_plane(planes[f], xf);
        }
    }

    #[inline(always)]
    pub fn transform_plane(p: F4, xf: Transform) -> F4 {
        let n = rotate(xf.q, p.xyz());
        F4::new(n.x, n.y, n.z, p.0[3] + n.dot(xf.p))
    }

    #[inline(always)]
    pub fn triangle_poly_view(centroid: V3) -> PolyView<'static> {
        PolyView {
            verts: &[],
            planes: &[],
            faces: &TRIANGLE_FACES,
            face_verts: &TRIANGLE_FACE_VERTS,
            edges: &TRIANGLE_EDGES,
            v_count: 3,
            f_count: 2,
            e_count: 3,
            flat: true,
            centroid,
        }
    }

    #[inline(always)]
    pub fn segment_poly(
        s0: V3,
        s1: V3,
        r_a: f32,
        b: PolyView<'_>,
        xf: Transform,
        scratch: &mut Scratch,
        terrain: bool,
    ) -> LocalManifold {
        let mut m = LocalManifold::default();
        if !terrain {
            scratch.lanes_b.load_transformed(b.verts, xf, &mut scratch.verts);
        }
        let proxy = if terrain {
            Proxy::triangle(scratch.verts[0], scratch.verts[1], scratch.verts[2])
        } else {
            Proxy::from_verts(&scratch.verts[..b.v_count], b.v_count, 0.0, 1.0, V3::ZERO)
        };
        let out = p3_distance_default(&Proxy::segment(s0, s1, 0.0), &proxy, Transform::IDENTITY);
        let separate = !out.overlap && out.distance > 1e-5;
        if separate && !(out.distance - r_a <= SPECULATIVE_DISTANCE) {
            return m;
        }
        if !terrain {
            Self::transform_planes(b.planes, b.f_count, xf, &mut scratch.planes);
        }
        let mut use_face: i32 = -1;
        if separate {
            let sep = out.distance - r_a;
            let normal = out.normal;
            let mut best_dot: f32 = 0.98;
            for f in 0..b.f_count {
                let p = scratch.planes[f];
                let d = -(p.0[0] * normal.x + p.0[1] * normal.y + p.0[2] * normal.z);
                if d > best_dot {
                    best_dot = d;
                    use_face = f as i32;
                }
            }
            if use_face < 0 {
                m.normal = normal;
                m.add(
                    out.point_a + normal * r_a + (out.point_b - out.point_a - normal * r_a) * 0.5,
                    sep,
                    0,
                );
                return m;
            }
        } else {
            let mut best_sep = f32::NEG_INFINITY;
            for f in 0..b.f_count {
                let p = scratch.planes[f];
                let n = p.xyz();
                let s = n.dot(s0).min(n.dot(s1)) - p.0[3];
                if s > best_sep {
                    best_sep = s;
                    use_face = f as i32;
                }
            }
            let seg = s1 - s0;
            let mut edge_axis = V3::ZERO;
            let mut edge_sep = f32::NEG_INFINITY;
            let mut edge_index: i32 = -1;
            for e in 0..b.e_count {
                let ed = b.edges[e];
                let va = scratch.verts[ed.v1 as usize];
                let vb = scratch.verts[ed.v2 as usize];
                let mut axis = seg.cross(vb - va);
                let l = axis.len();
                if l < 1e-6 {
                    continue;
                }
                axis /= l;
                if axis.dot(va - (s0 + s1) * 0.5) < 0.0 {
                    axis = -axis;
                }
                let min_b = if terrain {
                    lowest_f4(V3W::splat_v3(axis).dot(scratch.triangle.corners))
                } else {
                    scratch.lanes_b.lowest(axis)
                };
                let s = min_b - axis.dot(s0).max(axis.dot(s1));
                if s > edge_sep {
                    edge_sep = s;
                    edge_axis = axis;
                    edge_index = e as i32;
                }
            }
            if edge_index >= 0 && edge_sep > best_sep + 0.1 * LINEAR_SLOP {
                let ed = b.edges[edge_index as usize];
                let va = scratch.verts[ed.v1 as usize];
                let vb = scratch.verts[ed.v2 as usize];
                let (s, t) = closest_segment_segment(s0, s1, va, vb);
                let pa = s0 + seg * s;
                let pb = va + (vb - va) * t;
                let sep = edge_sep - r_a;
                if !(sep <= SPECULATIVE_DISTANCE) {
                    return m;
                }
                m.normal = edge_axis;
                m.add(
                    (pa + edge_axis * r_a + pb) * 0.5,
                    sep,
                    0x100 | (edge_index as u32),
                );
                return m;
            }
            if !(best_sep - r_a <= SPECULATIVE_DISTANCE) {
                return m;
            }
        }
        if use_face < 0 {
            return m;
        }
        Self::clip_segment_to_face(
            s0,
            s1,
            r_a,
            b,
            &scratch.verts,
            scratch.planes[use_face as usize],
            use_face as usize,
        )
    }

    #[inline(never)]
    fn clip_segment_to_face(
        s0: V3,
        s1: V3,
        r_a: f32,
        b: PolyView<'_>,
        bv: &[V3],
        plane: F4,
        use_face: usize,
    ) -> LocalManifold {
        let mut m = LocalManifold::default();
        let fn_n = plane.xyz();
        let face = b.faces[use_face];
        let fc = face.count as usize;
        let ff = face.first as usize;
        let mut t0: f32 = 0.0;
        let mut t1: f32 = 1.0;
        let seg = s1 - s0;
        let mut clipped = false;
        for k in 0..fc {
            let va = bv[b.face_verts[ff + k] as usize];
            let vb = bv[b.face_verts[ff + (k + 1) % fc] as usize];
            let side = (vb - va).cross(fn_n);
            let l = side.len();
            if l < 1e-9 {
                continue;
            }
            let sn = side / l;
            let d0 = sn.dot(s0 - va);
            let dd = sn.dot(seg);
            if dd.abs() < 1e-9 {
                if d0 > 0.0 {
                    clipped = true;
                    break;
                }
                continue;
            }
            let t = -d0 / dd;
            if dd > 0.0 {
                t1 = t1.min(t);
            } else {
                t0 = t0.max(t);
            }
            if t0 > t1 {
                clipped = true;
                break;
            }
        }
        if clipped {
            let pa = if s0.dot(fn_n) < s1.dot(fn_n) { s0 } else { s1 };
            let sep = pa.dot(fn_n) - plane.0[3] - r_a;
            if !(sep <= SPECULATIVE_DISTANCE) {
                return m;
            }
            m.normal = -fn_n;
            m.add(pa - fn_n * (r_a + sep * 0.5), sep, 0x200);
            return m;
        }
        m.normal = -fn_n;
        for k in 0..2 {
            let t = if k == 0 { t0 } else { t1 };
            let p = s0 + seg * t;
            let dist = p.dot(fn_n) - plane.0[3];
            let sep = dist - r_a;
            if sep > SPECULATIVE_DISTANCE {
                continue;
            }
            m.add(
                p - fn_n * (r_a + sep * 0.5),
                sep,
                (k as u32) | ((use_face as u32) << 4),
            );
        }
        if m.count == 0 {
            return m;
        }
        if m.count == 2 && (t1 - t0).abs() < 1e-4 {
            m.count = 1;
        }
        m
    }

    pub fn supporting_edge(edges: &[Edge], count: usize, verts: &[V3], direction: V3) -> usize {
        let mut best = f32::NEG_INFINITY;
        let mut edge = 0usize;
        for (i, e) in edges.iter().enumerate().take(count) {
            let s = direction.dot(verts[e.v1 as usize] + verts[e.v2 as usize]);
            if s > best {
                best = s;
                edge = i;
            }
        }
        edge
    }

    #[inline(always)]
    pub fn edge_contact(
        a: PolyView<'_>,
        bv: &[V3],
        b: PolyView<'_>,
        axis_edge_a: usize,
        axis_edge_b: usize,
        axis: V3,
        sep: f32,
        m: &mut LocalManifold,
    ) -> bool {
        let gauss = !a.flat && !b.flat;
        let edge_a = if gauss {
            axis_edge_a
        } else {
            Self::supporting_edge(a.edges, a.e_count, a.verts, axis)
        };
        let edge_b = if gauss {
            axis_edge_b
        } else {
            Self::supporting_edge(b.edges, b.e_count, bv, -axis)
        };
        let ea = a.edges[edge_a];
        let eb = b.edges[edge_b];
        let pa = a.verts[ea.v1 as usize];
        let qa = a.verts[ea.v2 as usize];
        let pb = bv[eb.v1 as usize];
        let qb = bv[eb.v2 as usize];
        let (s, t) = closest_segment_segment(pa, qa, pb, qb);
        let x = pa + (qa - pa) * s;
        let y = pb + (qb - pb) * t;
        m.normal = axis;
        m.add(
            (x + y) * 0.5,
            sep,
            0x8000_0000 | ((edge_a as u32) << 12) | (edge_b as u32),
        );
        (y - x - axis * sep).len_sq() < LINEAR_SLOP * LINEAR_SLOP
    }

    fn spans(edge: Edge, planes: &[F4], axis: V3) -> bool {
        let p = planes[edge.f1 as usize];
        let q = planes[edge.f2 as usize];
        let first = p.xyz();
        let second = q.xyz();
        let along = first.cross(second);
        first.cross(axis).dot(along) > 0.0 && axis.cross(second).dot(along) > 0.0
    }

    pub fn edge_separation(
        a: &PolyData,
        b: &PolyData,
        rows: GeometryRows<'_>,
        xf: Transform,
        i: usize,
        j: usize,
    ) -> (f32, V3) {
        let av = &rows.verts[a.v_start as usize..(a.v_start + a.v_count) as usize];
        let bv = &rows.verts[b.v_start as usize..(b.v_start + b.v_count) as usize];
        let ea = rows.edges[a.e_start as usize + i];
        let eb = rows.edges[b.e_start as usize + j];
        let pa = av[ea.v1 as usize];
        let pb = xf.apply(bv[eb.v1 as usize]);
        let mut axis = (av[ea.v2 as usize] - pa).cross(xf.apply(bv[eb.v2 as usize]) - pb);
        let l = axis.len();
        if l < 1e-9 {
            return (f32::NEG_INFINITY, V3::new(0.0, 1.0, 0.0));
        }
        axis /= l;
        if !a.flat && !b.flat {
            if axis.dot(pa - a.centroid()) < 0.0 {
                axis = -axis;
            }
            let gap = axis.dot(pb - pa);
            if gap <= SPECULATIVE_DISTANCE {
                return (gap, axis);
            }
            return (
                axis.dot(xf.p)
                    + HullLanes::lowest_verts(bv, inv_rotate(xf.q, axis))
                    + HullLanes::lowest_verts(av, -axis),
                axis,
            );
        }
        let mut max_a = f32::NEG_INFINITY;
        let mut min_a = f32::INFINITY;
        let mut max_b = f32::NEG_INFINITY;
        let mut min_b = f32::INFINITY;
        for &v in av {
            let x = axis.dot(v);
            max_a = max_a.max(x);
            min_a = min_a.min(x);
        }
        for &v in bv {
            let x = axis.dot(xf.apply(v));
            max_b = max_b.max(x);
            min_b = min_b.min(x);
        }
        let s = min_b - max_a;
        let sn = min_a - max_b;
        if sn > s || (sn == s && axis.dot(xf.apply(b.centroid()) - a.centroid()) < 0.0) {
            return (sn, -axis);
        }
        (s, axis)
    }

    #[inline(never)]
    fn gap(
        a: &PolyData,
        b: &PolyData,
        rows: GeometryRows<'_>,
        xf: Transform,
        cache: &SatCache,
    ) -> f32 {
        let i = cache.index_a;
        let j = cache.index_b;
        match cache.feature {
            1 if i >= 0 && (i as i32) < a.f_count => {
                let plane = rows.planes[a.plane_start as usize + i as usize];
                let bv = &rows.verts[b.v_start as usize..(b.v_start + b.v_count) as usize];
                HullLanes::lowest_verts_transformed(bv, xf, plane.xyz()) - plane.0[3]
            }
            2 if i >= 0 && (i as i32) < b.f_count => {
                let plane = Self::transform_plane(rows.planes[b.plane_start as usize + i as usize], xf);
                let av = &rows.verts[a.v_start as usize..(a.v_start + a.v_count) as usize];
                HullLanes::lowest_verts(av, plane.xyz()) - plane.0[3]
            }
            3 if i >= 0
                && j >= 0
                && (i as i32) < a.e_count
                && (j as i32) < b.e_count =>
            {
                Self::edge_separation(a, b, rows, xf, i as usize, j as usize).0
            }
            _ => f32::NEG_INFINITY,
        }
    }

    #[inline(always)]
    fn poly_view_for_edge<'a>(
        d: &PolyData,
        faces: &'a [Face],
        face_verts: &'a [i32],
        edges: &'a [Edge],
    ) -> PolyView<'a> {
        PolyView {
            verts: &[],
            planes: &[],
            faces,
            face_verts,
            edges,
            v_count: d.v_count as usize,
            f_count: d.f_count as usize,
            e_count: d.e_count as usize,
            flat: d.flat,
            centroid: d.centroid(),
        }
    }

    pub fn polys(
        a: &PolyData,
        b: &PolyData,
        rows: GeometryRows<'_>,
        xf: Transform,
        scratch: &mut Scratch,
        cache: &mut SatCache,
        terrain: bool,
    ) -> LocalManifold {
        let mut m = LocalManifold::default();
        let last = if cache.feature == 0 {
            f32::NEG_INFINITY
        } else {
            Self::gap(a, b, rows, xf, cache)
        };
        if last > SPECULATIVE_DISTANCE {
            return m;
        }
        let av = &rows.verts[a.v_start as usize..(a.v_start + a.v_count) as usize];
        let ap = &rows.planes[a.plane_start as usize..(a.plane_start + a.f_count) as usize];
        let a_faces = &rows.faces[a.face_start as usize..(a.face_start + a.f_count) as usize];
        let a_edges = &rows.edges[a.e_start as usize..(a.e_start + a.e_count) as usize];
        let (b_faces, b_face_verts, b_edges): (&[Face], &[i32], &[Edge]) = if terrain {
            (&TRIANGLE_FACES, &TRIANGLE_FACE_VERTS, &TRIANGLE_EDGES)
        } else {
            (
                &rows.faces[b.face_start as usize..(b.face_start + b.f_count) as usize],
                rows.face_verts,
                &rows.edges[b.e_start as usize..(b.e_start + b.e_count) as usize],
            )
        };
        if !terrain {
            let corners = &rows.verts[b.v_start as usize..(b.v_start + b.v_count) as usize];
            let count = b.v_count as usize;
            if b.flat {
                for k in 0..count {
                    scratch.verts[k] = xf.apply(corners[k]);
                }
                scratch.lanes_b.load(&scratch.verts[..count]);
            } else {
                scratch.lanes_b.load_transformed(corners, xf, &mut scratch.verts);
            }
            Self::transform_planes(
                &rows.planes[b.plane_start as usize..(b.plane_start + b.f_count) as usize],
                b.f_count as usize,
                xf,
                &mut scratch.planes,
            );
        }
        let cached = *cache;
        if cached.feature != 0
            && cached.pose.q.dot(xf.q).abs() > 0.99996
            && (cached.pose.p - xf.p).len_sq() < 4e-4
        {
            let i = cached.index_a;
            let j = cached.index_b;
            match cached.feature {
                1 if i >= 0 && (i as i32) < a.f_count => {
                    let fi = i as usize;
                    Self::clip_faces(
                        av,
                        a_faces,
                        rows.face_verts,
                        ap[fi],
                        fi,
                        last,
                        &scratch.verts,
                        b_faces,
                        b_face_verts,
                        &scratch.planes,
                        b.f_count as usize,
                        false,
                        &mut scratch.clip_a,
                        &mut scratch.clip_b,
                        &mut m,
                    );
                    m.normal = ap[fi].xyz();
                    return m;
                }
                2 if i >= 0 && (i as i32) < b.f_count => {
                    let fi = i as usize;
                    Self::clip_faces(
                        &scratch.verts,
                        b_faces,
                        b_face_verts,
                        scratch.planes[fi],
                        fi,
                        last,
                        av,
                        a_faces,
                        rows.face_verts,
                        ap,
                        a.f_count as usize,
                        true,
                        &mut scratch.clip_a,
                        &mut scratch.clip_b,
                        &mut m,
                    );
                    m.normal = -scratch.planes[fi].xyz();
                    return m;
                }
                3 if i >= 0
                    && j >= 0
                    && (i as i32) < a.e_count
                    && (j as i32) < b.e_count =>
                {
                    let ei = i as usize;
                    let ej = j as usize;
                    let (sep, axis) = Self::edge_separation(a, b, rows, xf, ei, ej);
                    let mut contact = LocalManifold::default();
                    let outermost = a.flat
                        || b.flat
                        || (Self::spans(a_edges[ei], ap, axis)
                            && Self::spans(b_edges[ej], &scratch.planes, -axis));
                    if outermost
                        && Self::edge_contact(
                            rows.view(a),
                            &scratch.verts,
                            Self::poly_view_for_edge(b, b_faces, b_face_verts, b_edges),
                            ei,
                            ej,
                            axis,
                            sep,
                            &mut contact,
                        )
                    {
                        return contact;
                    }
                }
                _ => {}
            }
        }
        cache.pose = xf;
        if !terrain {
            scratch.lanes_a.load(av);
        }
        let toward = xf.apply(b.centroid()) - a.centroid();
        let mut face_a_sep = f32::NEG_INFINITY;
        let mut face_a = 0usize;
        if terrain {
            for (f, &plane) in ap.iter().enumerate() {
                let n = plane.xyz();
                let s = lowest_f4(V3W::splat_v3(n).dot(scratch.triangle.corners)) - plane.0[3];
                if s > SPECULATIVE_DISTANCE {
                    return m;
                }
                if s > face_a_sep {
                    face_a_sep = s;
                    face_a = f;
                }
            }
        } else {
            (face_a_sep, face_a) = scratch.lanes_b.widest(ap, toward);
            if face_a_sep > SPECULATIVE_DISTANCE {
                cache.feature = 1;
                cache.index_a = face_a as i16;
                cache.index_b = 0;
                return m;
            }
        }
        let mut face_b_sep;
        let mut face_b = 0usize;
        let mut near = V3::ZERO;
        let mut far = V3::ZERO;
        if b.flat {
            let plane = scratch.planes[0];
            let n = plane.xyz();
            let (lo, hi) = scratch.lanes_a.interval(n);
            face_b_sep = lo - plane.0[3];
            let back = -hi - scratch.planes[1].0[3];
            if back > face_b_sep {
                face_b_sep = back;
                face_b = 1;
            }
            if face_b_sep <= SPECULATIVE_DISTANCE {
                near = scratch.lanes_a.corner(n, if face_b == 0 { lo } else { hi });
                far = scratch.lanes_a.corner(n, if face_b == 0 { hi } else { lo });
            }
        } else {
            (face_b_sep, face_b) = scratch
                .lanes_a
                .widest(&scratch.planes[..b.f_count as usize], -toward);
        }
        if face_b_sep > SPECULATIVE_DISTANCE {
            cache.feature = 2;
            cache.index_a = face_b as i16;
            cache.index_b = 0;
            return m;
        }
        let mut edge = (f32::NEG_INFINITY, V3::ZERO, -1i32, -1i32);
        if !b.flat {
            edge = Self::gauss_edges(
                a,
                b,
                rows,
                &scratch.verts,
                &scratch.planes,
                face_a_sep.max(face_b_sep),
                &scratch.lanes_a,
                &scratch.lanes_b,
                &mut scratch.rims,
            );
        } else if !Self::triangle_contains_contact(
            near,
            far,
            scratch.verts[0],
            scratch.verts[1],
            scratch.verts[2],
            scratch.planes[face_b],
            face_b_sep,
        ) {
            if !terrain {
                scratch.sweep.load(a, rows);
                scratch.triangle =
                    TriangleLanes::new(scratch.verts[0], scratch.verts[1], scratch.verts[2]);
            }
            edge = Self::triangle_edges(
                scratch.verts[0],
                scratch.verts[1],
                scratch.verts[2],
                xf.apply(b.centroid()),
                a,
                face_a_sep.max(face_b_sep),
                &scratch.triangle,
                &scratch.sweep,
            );
        }
        if edge.0 > SPECULATIVE_DISTANCE {
            cache.feature = 3;
            cache.index_a = edge.2 as i16;
            cache.index_b = edge.3 as i16;
            return m;
        }
        let tol = 0.1 * LINEAR_SLOP;
        let face_sep = face_a_sep.max(face_b_sep);
        if edge.2 >= 0 && edge.0 > face_sep + tol && edge.0 > 1.05 * face_sep + tol {
            cache.feature = 3;
            cache.index_a = edge.2 as i16;
            cache.index_b = edge.3 as i16;
            let _ = Self::edge_contact(
                rows.view(a),
                &scratch.verts,
                Self::poly_view_for_edge(b, b_faces, b_face_verts, b_edges),
                edge.2 as usize,
                edge.3 as usize,
                edge.1,
                edge.0,
                &mut m,
            );
            return m;
        }
        if face_b_sep > face_a_sep + tol && face_b_sep > 1.02 * face_a_sep + tol {
            cache.feature = 2;
            cache.index_a = face_b as i16;
            cache.index_b = 0;
            let plane = scratch.planes[face_b];
            Self::clip_faces(
                &scratch.verts,
                b_faces,
                b_face_verts,
                plane,
                face_b,
                face_b_sep,
                av,
                a_faces,
                rows.face_verts,
                ap,
                a.f_count as usize,
                true,
                &mut scratch.clip_a,
                &mut scratch.clip_b,
                &mut m,
            );
            m.normal = -plane.xyz();
        } else {
            cache.feature = 1;
            cache.index_a = face_a as i16;
            cache.index_b = 0;
            let plane = ap[face_a];
            Self::clip_faces(
                av,
                a_faces,
                rows.face_verts,
                plane,
                face_a,
                face_a_sep,
                &scratch.verts,
                b_faces,
                b_face_verts,
                &scratch.planes,
                b.f_count as usize,
                false,
                &mut scratch.clip_a,
                &mut scratch.clip_b,
                &mut m,
            );
            m.normal = plane.xyz();
        }
        m
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn gauss_edges(
        a: &PolyData,
        b: &PolyData,
        rows: GeometryRows<'_>,
        bv: &[V3],
        bp: &[F4],
        face_sep: f32,
        hull_a: &HullLanes,
        hull_b: &HullLanes,
        rims: &mut HullRims,
    ) -> (f32, V3, i32, i32) {
        if b.e_count <= 0 {
            return (face_sep, V3::ZERO, -1, -1);
        }
        let av = &rows.verts[a.v_start as usize..(a.v_start + a.v_count) as usize];
        let ap = &rows.planes[a.plane_start as usize..(a.plane_start + a.f_count) as usize];
        let ae = &rows.edges[a.e_start as usize..(a.e_start + a.e_count) as usize];
        let be = &rows.edges[b.e_start as usize..(b.e_start + b.e_count) as usize];
        let c_a = a.centroid();
        rims.load(bv, &bp[..b.f_count as usize], be, ap);
        let span = |far: f32, v: &V3| {
            let v = v.abs();
            far.max(v.x + v.y + v.z)
        };
        let far = bv[..b.v_count as usize].iter().fold(av.iter().fold(0.0, span), span);
        let spare = 1e-5 * far;
        let mut best = face_sep;
        let mut normal = V3::ZERO;
        let mut edge_a: i32 = -1;
        let mut edge_b: i32 = -1;
        for (i, &ea) in ae.iter().enumerate() {
            let first = ap[ea.f1 as usize].xyz();
            let second = ap[ea.f2 as usize].xyz();
            let pa = av[ea.v1 as usize];
            let da = av[ea.v2 as usize] - pa;
            let length = da.len();
            let turn = pa.cross(da);
            let side = (pa - c_a).cross(da);
            let circle = second.cross(first);
            let found = rims.crossing(circle, ea.f1 as usize, ea.f2 as usize);
            for (word, mut rest) in found.into_iter().enumerate() {
                while rest != 0 {
                    let j = word * 64 + rest.trailing_zeros() as usize;
                    rest &= rest - 1;
                    let rim = &rims.edges[j];
                    let k = length * rim.length;
                    let out = side.dot(rim.along);
                    let rise = da.dot(rim.moment) - turn.dot(rim.along);
                    let above = if out > 0.0 { rise } else { -rise };
                    if above < -(spare + 0.0f32.max(-best)) * k && out.abs() > spare * k {
                        continue;
                    }
                    let pb = rim.start;
                    let mut axis = da.cross(rim.along);
                    let l = axis.len();
                    if l < 1e-5 * length * rim.length + 1e-9 {
                        continue;
                    }
                    axis /= l;
                    if axis.dot(pa - c_a) < 0.0 {
                        axis = -axis;
                    }
                    if axis.dot(pb - pa) <= best {
                        continue;
                    }
                    let s = hull_a.gap(hull_b, axis);
                    if s > best && Self::arcs_cross([first, second], be[j], bp) {
                        best = s;
                        normal = axis;
                        edge_a = i as i32;
                        edge_b = j as i32;
                        if s > SPECULATIVE_DISTANCE {
                            return (best, normal, edge_a, edge_b);
                        }
                    }
                }
            }
        }
        (best, normal, edge_a, edge_b)
    }

    fn arcs_cross(first: [V3; 2], edge: Edge, planes: &[F4]) -> bool {
        let arc = |[start, end]: [V3; 2]| EdgeArcs {
            start: V3W::splat_v3(start),
            end: V3W::splat_v3(end),
            cross: V3W::splat_v3(end.cross(start)),
        };
        let second = [edge.f1, edge.f2].map(|f| -planes[f as usize].xyz());
        arc(first).apart(arc(second)).0[0] < 0.0
    }

    pub fn triangle_contains_contact(
        near: V3,
        opposite: V3,
        a: V3,
        b: V3,
        c: V3,
        plane: F4,
        separation: f32,
    ) -> bool {
        let n = plane.xyz();
        let mut far = opposite;
        let low = n.dot(near);
        let high = n.dot(far);
        let depth = 0.0f32.max(-separation);
        let clearance = depth
            + 0.0001
            + (n.dot(a) - plane.0[3])
                .abs()
                .max((n.dot(b) - plane.0[3]).abs().max((n.dot(c) - plane.0[3]).abs()));
        if low < plane.0[3] && high > low {
            far = near
                + (far - near)
                    * 1.0f32.min(0.0f32.max((plane.0[3] + clearance - low) / (high - low)));
        } else {
            far = near;
        }
        let face = (b - a).cross(c - a);
        let inside = |p: V3, q: V3| -> bool {
            let inward = face.cross(q - p);
            inward.dot(near - p).min(inward.dot(far - p)) > clearance * inward.len()
        };
        inside(a, b) && inside(b, c) && inside(c, a)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn triangle_edges(
        p: V3,
        q: V3,
        r: V3,
        center: V3,
        geometry: &PolyData,
        face_sep: f32,
        triangle: &TriangleLanes,
        hull: &HullSweep,
    ) -> (f32, V3, i32, i32) {
        let delta = center - geometry.centroid();
        let mut best = f32::NEG_INFINITY;
        let mut normal = V3::ZERO;
        let mut edge: i32 = -1;
        let mut side: i32 = -1;
        let threshold =
            SPECULATIVE_DISTANCE.min(face_sep.max(1.05 * face_sep) + 0.1 * LINEAR_SLOP);
        let radius = geometry.interior_radius()
            - 1e-4
                * (1.0
                    + center.len()
                    + p.len()
                    + q.len()
                    + r.len()
                    + geometry.interior_radius());
        let hull_edges = &hull.edges[..hull.edge_count];
        let hull_points = &hull.points[..hull.point_count];
        let neg_inf = F4::splat(f32::NEG_INFINITY);
        let rad_v = F4::splat(radius);
        let eps = F4::splat(1e-9);
        for &along in hull_edges {
            let across = along.along.cross(triangle.sides);
            let l = across.dot(across).sqrt();
            let min_len = triangle.lengths * along.slack + eps;
            let div = F4::select_ge(l, min_len, l, F4::ONE);
            let axis = V3W::new(across.x / div, across.y / div, across.z / div);
            let p0 = axis.dot(triangle.p);
            let p1 = axis.dot(triangle.q);
            let p2 = axis.dot(triangle.r);
            let lo_b = lane_min(p0, lane_min(p1, p2));
            let hi_b = lane_max(p0, lane_max(p1, p2));
            let origin = axis.dot(hull.center);
            let bound = lane_max(lo_b - origin, origin - hi_b) - rad_v;
            let cut = best.max(threshold);
            if !(bound.0[0] > cut
                || bound.0[1] > cut
                || bound.0[2] > cut
                || bound.0[3] > cut)
            {
                continue;
            }
            let mut lo = axis.dot(hull_points[0]);
            let mut hi = lo;
            for &pt in &hull_points[1..] {
                let v = axis.dot(pt);
                lo = lane_min(lo, v);
                hi = lane_max(hi, v);
            }
            let positive = lo_b - hi;
            let negative = lo - hi_b;
            let separation = F4::select_ge(l, min_len, lane_max(positive, negative), neg_inf);
            if separation.0[0] > best
                || separation.0[1] > best
                || separation.0[2] > best
                || separation.0[3] > best
            {
                for j in 0..3 {
                    if separation.0[j] > best {
                        best = separation.0[j];
                        edge = along.index as i32;
                        side = j as i32;
                        normal = axis.lane(j);
                        if negative.0[j] > positive.0[j]
                            || (negative.0[j] == positive.0[j] && normal.dot(delta) < 0.0)
                        {
                            normal = -normal;
                        }
                        if best > SPECULATIVE_DISTANCE {
                            return (best, normal, edge, side);
                        }
                    }
                }
            }
        }
        (best, normal, edge, side)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn clip_faces(
        ref_verts: &[V3],
        ref_faces: &[Face],
        ref_face_verts: &[i32],
        ref_plane: F4,
        ref_face: usize,
        deepest: f32,
        inc_verts: &[V3],
        inc_faces: &[Face],
        inc_face_verts: &[i32],
        inc_planes: &[F4],
        inc_f_count: usize,
        flip: bool,
        input: &mut Vec<ClipVertex>,
        output: &mut Vec<ClipVertex>,
        m: &mut LocalManifold,
    ) {
        let rn = ref_plane.xyz();
        let mut inc = 0usize;
        let mut min_dot = f32::INFINITY;
        for (f, &p) in inc_planes.iter().enumerate().take(inc_f_count) {
            let d = p.0[0] * rn.x + p.0[1] * rn.y + p.0[2] * rn.z;
            if d < min_dot {
                min_dot = d;
                inc = f;
            }
        }
        Self::clip(
            ref_verts,
            ref_faces,
            ref_face_verts,
            ref_plane,
            ref_face,
            inc_verts,
            inc_faces[inc],
            inc_face_verts,
            flip,
            input,
            output,
            m,
        );
        if deepest > 0.0 || m.lowest() <= deepest + LINEAR_SLOP {
            return;
        }
        let mut corner: i32 = 0;
        let mut low = f32::INFINITY;
        for face in inc_faces.iter().take(inc_f_count) {
            let first = face.first as usize;
            let count = face.count as usize;
            for k in 0..count {
                let vi = inc_face_verts[first + k];
                let s = rn.dot(inc_verts[vi as usize]) - ref_plane.0[3];
                if s < low {
                    low = s;
                    corner = vi;
                }
            }
        }
        min_dot = f32::INFINITY;
        for f in 0..inc_f_count {
            let face = inc_faces[f];
            let d = inc_planes[f].xyz().dot(rn);
            let first = face.first as usize;
            let count = face.count as usize;
            if d < min_dot && inc_face_verts[first..first + count].contains(&corner) {
                min_dot = d;
                inc = f;
            }
        }
        let mut again = LocalManifold::default();
        Self::clip(
            ref_verts,
            ref_faces,
            ref_face_verts,
            ref_plane,
            ref_face,
            inc_verts,
            inc_faces[inc],
            inc_face_verts,
            flip,
            input,
            output,
            &mut again,
        );
        if again.lowest() < m.lowest() {
            *m = again;
        }
        if m.count == 0 && low < -LINEAR_SLOP {
            m.add(
                inc_verts[corner as usize] - rn * (0.5 * low),
                low,
                (if flip { 0x4000_0000 } else { 0 })
                    | (((ref_face & 0xFF) as u32) << 21)
                    | (corner as u32),
            );
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn clip(
        ref_verts: &[V3],
        ref_faces: &[Face],
        ref_face_verts: &[i32],
        ref_plane: F4,
        ref_face: usize,
        inc_verts: &[V3],
        iface: Face,
        inc_face_verts: &[i32],
        flip: bool,
        input: &mut Vec<ClipVertex>,
        output: &mut Vec<ClipVertex>,
        m: &mut LocalManifold,
    ) {
        let rn = ref_plane.xyz();
        let mut n = iface.count as usize;
        let ifirst = iface.first as usize;
        for k in 0..n {
            let vi = inc_face_verts[ifirst + k];
            input[k] = ClipVertex {
                p: inc_verts[vi as usize],
                key: vi as u32,
                sep: 0.0,
            };
        }
        let rface = ref_faces[ref_face];
        let rc = rface.count as usize;
        let rfirst = rface.first as usize;
        for k in 0..rc {
            let a = ref_verts[ref_face_verts[rfirst + k] as usize];
            let b = ref_verts[ref_face_verts[rfirst + (k + 1) % rc] as usize];
            let side = (b - a).cross(rn);
            let sl = side.len();
            if sl < 1e-9 {
                continue;
            }
            let sn = side / sl;
            let sd = sn.dot(a);
            let mut out = 0usize;
            if n == 0 {
                break;
            }
            if n > 2 * MAX_POLY_VERTICES {
                return;
            }
            let mut prev = input[n - 1];
            let mut prev_d = sn.dot(prev.p) - sd;
            for &cur in input.iter().take(n) {
                let cur_d = sn.dot(cur.p) - sd;
                if prev_d <= 0.0 && cur_d <= 0.0 {
                    output[out] = cur;
                    out += 1;
                } else if prev_d <= 0.0 && cur_d > 0.0 {
                    let t = prev_d / (prev_d - cur_d);
                    output[out] = ClipVertex {
                        p: prev.p + (cur.p - prev.p) * t,
                        key: 0x40 | ((k as u32) << 7) | ((prev.key & 0x7F) << 14),
                        sep: 0.0,
                    };
                    out += 1;
                } else if prev_d > 0.0 && cur_d <= 0.0 {
                    let t = prev_d / (prev_d - cur_d);
                    output[out] = ClipVertex {
                        p: prev.p + (cur.p - prev.p) * t,
                        key: 0x80 | ((k as u32) << 7) | ((cur.key & 0x7F) << 14),
                        sep: 0.0,
                    };
                    out += 1;
                    output[out] = cur;
                    out += 1;
                }
                prev = cur;
                prev_d = cur_d;
            }
            swap(input, output);
            n = out;
        }
        let base: u32 =
            (if flip { 0x4000_0000 } else { 0 }) | (((ref_face & 0xFF) as u32) << 21);
        if n <= 4 {
            for &vertex in input.iter().take(n) {
                let separation = rn.dot(vertex.p) - ref_plane.0[3];
                if separation <= SPECULATIVE_DISTANCE {
                    m.add(
                        vertex.p - rn * (0.5 * separation),
                        separation,
                        base | vertex.key,
                    );
                }
            }
            return;
        }
        let mut kept = 0usize;
        for &vertex in input.iter().take(n) {
            let p = vertex.p;
            let s = rn.dot(p) - ref_plane.0[3];
            if s <= SPECULATIVE_DISTANCE {
                output[kept] = ClipVertex {
                    p: p - rn * (0.5 * s),
                    key: base | vertex.key,
                    sep: s,
                };
                kept += 1;
            }
        }
        Self::reduce(&output[..kept], rn, m);
    }

    pub fn reduce(pts: &[ClipVertex], normal: V3, m: &mut LocalManifold) {
        let n = pts.len();
        if n <= 4 {
            for pt in pts {
                m.add(pt.p, pt.sep, pt.key);
            }
            return;
        }
        let mut i0 = 0usize;
        for i in 1..n {
            if pts[i].sep < pts[i0].sep {
                i0 = i;
            }
        }
        let a = pts[i0].p;
        let mut i1: i32 = -1;
        let mut best: f32 = -1.0;
        for (i, pt) in pts.iter().enumerate() {
            if i == i0 {
                continue;
            }
            let d = (pt.p - a).len_sq();
            if d > best {
                best = d;
                i1 = i as i32;
            }
        }
        if i1 < 0 {
            return;
        }
        let i1 = i1 as usize;
        let b = pts[i1].p;
        let mut i2: i32 = -1;
        best = -1.0;
        let mut orient: f32 = 1.0;
        for (i, pt) in pts.iter().enumerate() {
            if i == i0 || i == i1 {
                continue;
            }
            let area = (b - a).cross(pt.p - a).dot(normal);
            if area.abs() > best {
                best = area.abs();
                i2 = i as i32;
                orient = if area >= 0.0 { 1.0 } else { -1.0 };
            }
        }
        m.add(pts[i0].p, pts[i0].sep, pts[i0].key);
        m.add(pts[i1].p, pts[i1].sep, pts[i1].key);
        if i2 < 0 {
            return;
        }
        let i2 = i2 as usize;
        let c = pts[i2].p;
        m.add(c, pts[i2].sep, pts[i2].key);
        let mut i3: i32 = -1;
        best = 0.0;
        for (i, pt) in pts.iter().enumerate() {
            if i == i0 || i == i1 || i == i2 {
                continue;
            }
            let p = pt.p;
            let e1 = (b - a).cross(p - a).dot(normal) * orient;
            let e2 = (c - b).cross(p - b).dot(normal) * orient;
            let e3 = (a - c).cross(p - c).dot(normal) * orient;
            let worst = e1.min(e2.min(e3));
            if worst < best {
                best = worst;
                i3 = i as i32;
            }
        }
        if i3 >= 0 {
            let idx = i3 as usize;
            m.add(pts[idx].p, pts[idx].sep, pts[idx].key);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn local_manifold(
        sa: &ShapeData,
        xf_a: Transform,
        sb: &ShapeData,
        xf_b: Transform,
        polys: &[PolyData],
        rows: GeometryRows<'_>,
        heightfield: Option<(&HeightfieldPatch, &HeightSamples)>,
        scratch: &mut Scratch,
        cache: &mut SatCache,
    ) -> LocalManifold {
        let xf = xf_a.inv_mul(xf_b);
        match (sa.kind, sb.kind) {
            (_, ShapeKind::Heightfield) => {
                let Some((patch, samples)) = heightfield else {
                    return LocalManifold::default();
                };
                heightfield_manifold(sa, patch, samples, polys, rows, xf_a, xf_b, scratch)
            }
            (ShapeKind::Sphere, ShapeKind::Sphere) => Self::spheres(sa.radius, xf.p, sb.radius),
            (ShapeKind::Sphere, ShapeKind::Capsule) => {
                let axis = rotate(xf.q, V3::new(0.0, sb.half_height, 0.0));
                Self::sphere_segment(sa.radius, xf.p + axis, xf.p - axis, sb.radius)
            }
            (ShapeKind::Sphere, ShapeKind::Poly) | (ShapeKind::Sphere, ShapeKind::Triangle) => {
                let hull = rows.view(&polys[sb.poly as usize]);
                let proxy = Proxy::from_verts(hull.verts, hull.v_count, 0.0, 1.0, V3::ZERO);
                Self::sphere_poly(sa.radius, &proxy, xf, hull.f_count, |f| hull.planes[f])
            }
            (ShapeKind::Capsule, ShapeKind::Capsule) => {
                let axis = rotate(xf.q, V3::new(0.0, sb.half_height, 0.0));
                let ha = V3::new(0.0, sa.half_height, 0.0);
                Self::segments(ha, -ha, sa.radius, xf.p + axis, xf.p - axis, sb.radius)
            }
            (ShapeKind::Capsule, ShapeKind::Poly) | (ShapeKind::Capsule, ShapeKind::Triangle) => {
                let ha = V3::new(0.0, sa.half_height, 0.0);
                Self::segment_poly(
                    ha,
                    -ha,
                    sa.radius,
                    rows.view(&polys[sb.poly as usize]),
                    xf,
                    scratch,
                    false,
                )
            }
            (ShapeKind::Poly, ShapeKind::Poly) | (ShapeKind::Poly, ShapeKind::Triangle) => {
                Self::polys(
                    &polys[sa.poly as usize],
                    &polys[sb.poly as usize],
                    rows,
                    xf,
                    scratch,
                    cache,
                    false,
                )
            }
            _ => LocalManifold::default(),
        }
    }

    pub fn compute_contact_manifold(
        lm: &LocalManifold,
        xf_a: Transform,
        center_a: V3,
        center_b: V3,
        old: &Manifold,
    ) -> Manifold {
        let mut m = Manifold::default();
        m.count = lm.count as i32;
        if lm.count > 0 {
            m.normal = rotate(xf_a.q, lm.normal);
            let mut matched = false;
            for k in 0..lm.count {
                let lp = lm.point(k);
                let wp = xf_a.apply(lp.p);
                let mut mp = ManifoldPoint {
                    anchor_a: wp - center_a,
                    anchor_b: wp - center_b,
                    separation: lp.separation,
                    normal_impulse: 0.0,
                    max_normal_impulse: 0.0,
                    id: lp.id,
                };
                let mut best: f32 = 0.0025;
                let mut hit: i32 = -1;
                for o in 0..(old.count as usize) {
                    let op = old.point(o);
                    if op.id == lp.id {
                        hit = o as i32;
                        break;
                    }
                    let d = (op.anchor_a - mp.anchor_a).len_sq();
                    if d < best {
                        best = d;
                        hit = o as i32;
                    }
                }
                if hit >= 0 {
                    mp.normal_impulse = old.point(hit as usize).normal_impulse;
                    matched = true;
                }
                m.set_point(k, mp);
            }
            if matched && old.count > 0 {
                let f = old.friction_impulse;
                m.friction_impulse = f - m.normal * f.dot(m.normal);
                m.twist_impulse = old.twist_impulse;
            }
        }
        m
    }
}

#[allow(clippy::too_many_arguments)]
pub fn local_manifold(
    sa: &ShapeData,
    xf_a: Transform,
    sb: &ShapeData,
    xf_b: Transform,
    polys: &[PolyData],
    rows: GeometryRows<'_>,
    heightfield: Option<(&HeightfieldPatch, &HeightSamples)>,
    scratch: &mut Scratch,
    cache: &mut SatCache,
) -> LocalManifold {
    Collide::local_manifold(
        sa,
        xf_a,
        sb,
        xf_b,
        polys,
        rows,
        heightfield,
        scratch,
        cache,
    )
}

pub fn compute_contact_manifold(
    lm: &LocalManifold,
    xf_a: Transform,
    center_a: V3,
    center_b: V3,
    old: &Manifold,
) -> Manifold {
    Collide::compute_contact_manifold(lm, xf_a, center_a, center_b, old)
}
