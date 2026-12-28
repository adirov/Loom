use core::ops::{Add, Div, Mul, Neg, Sub};

use crate::math::{F4, Quat, Transform, V3, transpose4};
use crate::shapes::{
    Edge, GeometryRows, HullBuilder, LANES, MAX_POLY_FACES, MAX_POLY_VERTICES, PolyData,
};

#[inline(always)]
pub fn lane_min(a: F4, b: F4) -> F4 {
    a.min(b)
}

#[inline(always)]
pub fn lane_max(a: F4, b: F4) -> F4 {
    a.max(b)
}

#[inline(always)]
pub fn lowest_f4(v: F4) -> f32 {
    v.0[0].min(v.0[1]).min(v.0[2].min(v.0[3]))
}

#[inline(always)]
pub fn highest_f4(v: F4) -> f32 {
    v.0[0].max(v.0[1]).max(v.0[2].max(v.0[3]))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3W {
    pub x: F4,
    pub y: F4,
    pub z: F4,
}

impl V3W {
    pub const ZERO: Self = Self {
        x: F4::ZERO,
        y: F4::ZERO,
        z: F4::ZERO,
    };

    #[inline(always)]
    pub const fn new(x: F4, y: F4, z: F4) -> Self {
        Self { x, y, z }
    }

    #[inline(always)]
    pub const fn splat_f4(v: F4) -> Self {
        Self { x: v, y: v, z: v }
    }

    #[inline(always)]
    pub const fn splat_v3(v: V3) -> Self {
        Self {
            x: F4::splat(v.x),
            y: F4::splat(v.y),
            z: F4::splat(v.z),
        }
    }

    #[inline(always)]
    pub const fn lane(self, lane: usize) -> V3 {
        V3::new(self.x.0[lane], self.y.0[lane], self.z.0[lane])
    }

    #[inline(always)]
    pub fn set_lane(&mut self, lane: usize, v: V3) {
        self.x.0[lane] = v.x;
        self.y.0[lane] = v.y;
        self.z.0[lane] = v.z;
    }

    #[inline(always)]
    pub fn dot(self, b: Self) -> F4 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }

    #[inline(always)]
    pub fn cross(self, b: Self) -> Self {
        Self {
            x: self.y * b.z - self.z * b.y,
            y: self.z * b.x - self.x * b.z,
            z: self.x * b.y - self.y * b.x,
        }
    }
}

impl Add for V3W {
    type Output = Self;
    #[inline(always)]
    fn add(self, b: Self) -> Self {
        Self {
            x: self.x + b.x,
            y: self.y + b.y,
            z: self.z + b.z,
        }
    }
}

impl Sub for V3W {
    type Output = Self;
    #[inline(always)]
    fn sub(self, b: Self) -> Self {
        Self {
            x: self.x - b.x,
            y: self.y - b.y,
            z: self.z - b.z,
        }
    }
}

impl Neg for V3W {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self {
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }
}

impl Mul<V3W> for F4 {
    type Output = V3W;
    #[inline(always)]
    fn mul(self, v: V3W) -> V3W {
        V3W {
            x: self * v.x,
            y: self * v.y,
            z: self * v.z,
        }
    }
}

impl Mul<F4> for V3W {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: F4) -> Self {
        Self {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }
}

impl Div<F4> for V3W {
    type Output = Self;
    #[inline(always)]
    fn div(self, s: F4) -> Self {
        Self {
            x: self.x / s,
            y: self.y / s,
            z: self.z / s,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuatW {
    pub v: V3W,
    pub w: F4,
}

impl QuatW {
    #[inline(always)]
    pub const fn new(v: V3W, w: F4) -> Self {
        Self { v, w }
    }

    #[inline(always)]
    pub const fn from_quat(q: Quat) -> Self {
        Self {
            v: V3W::splat_v3(q.imag()),
            w: F4::splat(q.real()),
        }
    }

    #[inline(always)]
    pub const fn from_rows(rows: (F4, F4, F4, F4)) -> Self {
        Self {
            v: V3W::new(rows.0, rows.1, rows.2),
            w: rows.3,
        }
    }

    #[inline(always)]
    pub fn set(&mut self, lane: usize, q: Quat) {
        self.v.set_lane(lane, q.imag());
        self.w.0[lane] = q.real();
    }

    #[inline(always)]
    pub fn conjugate(self) -> Self {
        Self {
            v: -self.v,
            w: self.w,
        }
    }

    #[inline(always)]
    pub fn rotate(self, p: V3W) -> V3W {
        let t = F4::splat(2.0) * self.v.cross(p);
        p + self.w * t + self.v.cross(t)
    }
}

impl Mul for QuatW {
    type Output = Self;
    #[inline(always)]
    fn mul(self, b: Self) -> Self {
        Self {
            v: self.w * b.v + b.w * self.v + self.v.cross(b.v),
            w: self.w * b.w - self.v.dot(b.v),
        }
    }
}

#[derive(Clone, Debug)]
pub struct HullLanes {
    corners: [V3W; MAX_POLY_VERTICES / LANES],
    count: usize,
    used: usize,
}

impl Default for HullLanes {
    fn default() -> Self {
        Self::new()
    }
}

impl HullLanes {
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            corners: [V3W::ZERO; MAX_POLY_VERTICES / LANES],
            count: 0,
            used: 0,
        }
    }

    #[inline(always)]
    fn gather(verts: &[V3], first: usize, last: usize) -> V3W {
        let (x, y, z, _) = transpose4(
            F4::from_v3(verts[first], 0.0),
            F4::from_v3(verts[(first + 1).min(last)], 0.0),
            F4::from_v3(verts[(first + 2).min(last)], 0.0),
            F4::from_v3(verts[(first + 3).min(last)], 0.0),
        );
        V3W::new(x, y, z)
    }

    pub fn load(&mut self, verts: &[V3]) {
        let vertices = verts.len();
        if vertices == 0 {
            self.count = 0;
            self.used = 0;
            return;
        }
        self.count = vertices.div_ceil(LANES);
        self.used = vertices;
        for k in 0..self.count {
            self.corners[k] = Self::gather(verts, k * LANES, vertices - 1);
        }
    }

    pub fn load_transformed(&mut self, verts: &[V3], xf: Transform, out: &mut [V3]) {
        let vertices = verts.len();
        if vertices == 0 {
            self.count = 0;
            self.used = 0;
            return;
        }
        self.count = vertices.div_ceil(LANES);
        self.used = vertices;
        let q = QuatW::from_quat(xf.q);
        let p = V3W::splat_v3(xf.p);
        for k in 0..self.count {
            let moved = p + q.rotate(Self::gather(verts, k * LANES, vertices - 1));
            let first = k * LANES;
            self.corners[k] = moved;
            let limit = LANES.min(vertices - first);
            for lane in 0..limit {
                out[first + lane] = moved.lane(lane);
            }
        }
    }

    pub fn bounds(&self, xf: Transform, direction: V3) -> (V3, V3, f32, f32) {
        let q = QuatW::from_quat(xf.q);
        let p = V3W::splat_v3(xf.p);
        let dir = V3W::splat_v3(direction);
        let mut low = V3W::splat_f4(F4::splat(f32::INFINITY));
        let mut high = -low;
        let mut near = low.x;
        let mut far = high.x;
        for k in 0..self.count {
            let moved = p + q.rotate(self.corners[k]);
            let along = moved.dot(dir);
            low = V3W::new(
                lane_min(low.x, moved.x),
                lane_min(low.y, moved.y),
                lane_min(low.z, moved.z),
            );
            high = V3W::new(
                lane_max(high.x, moved.x),
                lane_max(high.y, moved.y),
                lane_max(high.z, moved.z),
            );
            near = lane_min(near, along);
            far = lane_max(far, along);
        }
        (
            V3::new(lowest_f4(low.x), lowest_f4(low.y), lowest_f4(low.z)),
            V3::new(highest_f4(high.x), highest_f4(high.y), highest_f4(high.z)),
            lowest_f4(near),
            highest_f4(far),
        )
    }

    pub fn corner(&self, n: V3, height: f32) -> V3 {
        let n = V3W::splat_v3(n);
        for k in 0..self.count {
            let x = n.dot(self.corners[k]);
            for lane in 0..LANES {
                if x.0[lane] == height {
                    return self.corners[k].lane(lane);
                }
            }
        }
        self.corners[0].lane(0)
    }

    pub fn sides(&self, normal: V3, offset: f32, tolerance: f32) -> (bool, bool) {
        let n = V3W::splat_v3(normal);
        let off = F4::splat(offset);
        let mut above = false;
        let mut below = false;
        for k in 0..self.count {
            if above && below {
                break;
            }
            let s = n.dot(self.corners[k]) - off;
            for lane in 0..LANES {
                if s.0[lane] > tolerance {
                    above = true;
                }
                if s.0[lane] < -tolerance {
                    below = true;
                }
            }
        }
        (above, below)
    }

    pub fn flattest(&self, a: V3, axis: V3, normal: V3, tolerance: f32) -> usize {
        self.flattest_wide(
            V3W::splat_v3(a),
            V3W::splat_v3(axis.cross(normal)),
            V3W::splat_v3(normal),
            tolerance,
        )
    }

    #[inline(never)]
    fn flattest_wide(&self, hub: V3W, x: V3W, y: V3W, tolerance: f32) -> usize {
        let nearest = 0.9 * tolerance;
        let zero = F4::ZERO;
        let mut best_val = -2.0f32;
        let mut place = 0usize;
        for k in 0..self.count {
            let d = self.corners[k] - hub;
            let along = d.dot(x);
            let below = d.dot(y);
            let size = lane_max(along, zero - along) + lane_max(zero - below, zero);
            let mut turn = [0.0f32; LANES];
            let mut improved = false;
            for (lane, slot) in turn.iter_mut().enumerate() {
                let t = if size.0[lane] <= nearest {
                    best_val
                } else {
                    along.0[lane] / size.0[lane]
                };
                *slot = t;
                if t > best_val {
                    improved = true;
                }
            }
            if !improved {
                continue;
            }
            best_val = highest_f4(F4(turn));
            for (lane, &t) in turn.iter().enumerate() {
                if t == best_val {
                    place = k * LANES + lane;
                }
            }
        }
        place.min(self.used - 1)
    }

    pub fn thin(&self, pts: &[V3], height: f32, triples: &mut Vec<usize>) {
        let mut arms = self.corners;
        let mut spans = [F4::ZERO; MAX_POLY_VERTICES / LANES];
        let slack = 4.0 * height * height;
        for i in 0..self.used {
            let hub = V3W::splat_v3(pts[i]);
            for k in (i / LANES)..self.count {
                arms[k] = self.corners[k] - hub;
                spans[k] = arms[k].dot(arms[k]);
            }
            for k in (i - i % LANES)..=i {
                spans[k / LANES].0[k % LANES] = f32::INFINITY;
            }
            let j_end = self.used.saturating_sub(1);
            for j in (i + 1)..j_end {
                spans[j / LANES].0[j % LANES] = f32::INFINITY;
                let edge = V3W::splat_v3(pts[j]) - hub;
                let length = (pts[j] - pts[i]).len_sq();
                let part_val = (1.0 - 2e-6) * length - slack;
                let least_val = -slack * length;
                let part = F4::splat(part_val);
                let least = F4::splat(least_val);
                let mut most = least;
                for k in ((j + 1) / LANES)..self.count {
                    let along = edge.dot(arms[k]);
                    most = lane_max(most, along * along - spans[k] * part);
                }
                if most.0.iter().all(|&m| m <= least_val) {
                    continue;
                }
                let diff_ij = pts[j] - pts[i];
                for k in (j + 1)..self.used {
                    let along = diff_ij.dot(pts[k] - pts[i]);
                    if along * along - spans[k / LANES].0[k % LANES] * part_val > least_val {
                        triples.push((i << 12) | (j << 6) | k);
                    }
                }
            }
        }
    }

    pub fn corners_below(
        &self,
        n: V3,
        offset: f32,
        depth: f32,
        tolerance: f32,
    ) -> Option<(u64, u64)> {
        let n = V3W::splat_v3(n);
        let off = F4::splat(offset);
        let mut close_mask = 0u64;
        let mut level_mask = 0u64;
        for k in 0..self.count {
            let below = off - n.dot(self.corners[k]);
            for lane in 0..LANES {
                if below.0[lane] < -tolerance {
                    return None;
                }
            }
            for lane in 0..LANES {
                let idx = k * LANES + lane;
                if below.0[lane] < depth && idx < self.used {
                    let bit = 1u64 << idx;
                    close_mask |= bit;
                    if below.0[lane].abs() <= 0.05 * tolerance {
                        level_mask |= bit;
                    }
                }
            }
        }
        Some((close_mask, level_mask))
    }

    pub fn lowest_verts(verts: &[V3], n: V3) -> f32 {
        let vertices = verts.len();
        let n = V3W::splat_v3(n);
        let mut low = F4::splat(f32::INFINITY);
        let mut k = 0;
        while k < vertices {
            low = lane_min(low, n.dot(Self::gather(verts, k, vertices - 1)));
            k += LANES;
        }
        lowest_f4(low)
    }

    pub fn lowest_verts_transformed(verts: &[V3], xf: Transform, n: V3) -> f32 {
        let vertices = verts.len();
        let q = QuatW::from_quat(xf.q);
        let p = V3W::splat_v3(xf.p);
        let n = V3W::splat_v3(n);
        let mut low = F4::splat(f32::INFINITY);
        let mut k = 0;
        while k < vertices {
            low = lane_min(
                low,
                n.dot(p + q.rotate(Self::gather(verts, k, vertices - 1))),
            );
            k += LANES;
        }
        lowest_f4(low)
    }

    #[inline(always)]
    pub fn lowest(&self, n: V3) -> f32 {
        self.lowest_wide(V3W::splat_v3(n))
    }

    pub fn widest(&self, planes: &[F4], toward: V3) -> (f32, usize) {
        let height = |plane: F4, v: V3| plane.xyz().dot(v) - plane.0[3];
        let nearest = self.corner(toward, self.lowest(toward));
        let mut most = f32::NEG_INFINITY;
        let mut likely = 0usize;
        for (f, &plane) in planes.iter().enumerate() {
            let above = height(plane, nearest);
            if above > most {
                most = above;
                likely = f;
            }
        }
        let Some(plane) = planes.get(likely) else {
            return (f32::NEG_INFINITY, 0);
        };
        let least = self.lowest(plane.xyz()) - plane.0[3];
        let mut widest = f32::NEG_INFINITY;
        let mut face = 0usize;
        for (f, &plane) in planes.iter().enumerate() {
            if height(plane, nearest) < least {
                continue;
            }
            let s = if f == likely {
                least
            } else {
                self.lowest(plane.xyz()) - plane.0[3]
            };
            if s > widest {
                widest = s;
                face = f;
            }
        }
        (widest, face)
    }

    #[inline(always)]
    pub fn interval(&self, n: V3) -> (f32, f32) {
        self.interval_wide(V3W::splat_v3(n))
    }

    #[inline(always)]
    pub fn gap(&self, other: &HullLanes, axis: V3) -> f32 {
        let n = V3W::splat_v3(axis);
        let mut high = F4::splat(f32::NEG_INFINITY);
        let mut low = F4::splat(f32::INFINITY);
        for c in &self.corners[..self.count] {
            high = lane_max(high, n.dot(*c));
        }
        for c in &other.corners[..other.count] {
            low = lane_min(low, n.dot(*c));
        }
        lowest_f4(low) - highest_f4(high)
    }

    #[inline(always)]
    fn lowest_wide(&self, n: V3W) -> f32 {
        let mut low = F4::splat(f32::INFINITY);
        for c in &self.corners[..self.count] {
            low = lane_min(low, n.dot(*c));
        }
        lowest_f4(low)
    }

    #[inline(always)]
    fn interval_wide(&self, n: V3W) -> (f32, f32) {
        let mut low = F4::splat(f32::INFINITY);
        let mut high = F4::splat(f32::NEG_INFINITY);
        for c in &self.corners[..self.count] {
            let x = n.dot(*c);
            low = lane_min(low, x);
            high = lane_max(high, x);
        }
        (lowest_f4(low), highest_f4(high))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SweepEdge {
    pub along: V3W,
    pub slack: F4,
    pub index: usize,
}

#[derive(Clone, Debug)]
pub struct HullSweep {
    pub points: Vec<V3W>,
    pub edges: Vec<SweepEdge>,
    pub center: V3W,
    pub point_count: usize,
    pub edge_count: usize,
}

impl Default for HullSweep {
    fn default() -> Self {
        Self::new()
    }
}

impl HullSweep {
    pub fn new() -> Self {
        Self {
            points: vec![V3W::ZERO; MAX_POLY_VERTICES],
            edges: vec![SweepEdge::default(); 4 * MAX_POLY_VERTICES],
            center: V3W::ZERO,
            point_count: 0,
            edge_count: 0,
        }
    }

    pub fn load(&mut self, hull: &PolyData, rows: GeometryRows<'_>) {
        let verts = &rows.verts[hull.v_start as usize..];
        let edges = &rows.edges[hull.e_start as usize..];
        self.point_count = hull.v_count as usize;
        self.edge_count = if hull.is_box {
            3
        } else {
            hull.e_count as usize
        };
        self.center = V3W::splat_v3(hull.centroid());
        for (slot, &v) in self.points.iter_mut().zip(verts.iter()).take(self.point_count) {
            *slot = V3W::splat_v3(v);
        }
        for k in 0..self.edge_count {
            let i = if hull.is_box {
                HullBuilder::BOX_EDGE_DIRECTIONS[k]
            } else {
                k
            };
            let d = verts[edges[i].v2 as usize] - verts[edges[i].v1 as usize];
            self.edges[k] = SweepEdge {
                along: V3W::splat_v3(d),
                slack: F4::splat(1e-5 * d.len()),
                index: i,
            };
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TriangleLanes {
    pub corners: V3W,
    pub sides: V3W,
    pub lengths: F4,
    pub p: V3W,
    pub q: V3W,
    pub r: V3W,
}

impl TriangleLanes {
    #[inline(always)]
    pub fn new(a: V3, b: V3, c: V3) -> Self {
        let (x, y, z, _) = transpose4(
            F4::from_v3(a, 0.0),
            F4::from_v3(b, 0.0),
            F4::from_v3(c, 0.0),
            F4::from_v3(a, 0.0),
        );
        let (tx, ty, tz, _) = transpose4(
            F4::from_v3(b, 0.0),
            F4::from_v3(c, 0.0),
            F4::from_v3(a, 0.0),
            F4::from_v3(b, 0.0),
        );
        let corners = V3W::new(x, y, z);
        let sides = V3W::new(tx, ty, tz) - corners;
        let lengths = sides.dot(sides).sqrt();
        Self {
            corners,
            sides,
            lengths,
            p: V3W::splat_v3(a),
            q: V3W::splat_v3(b),
            r: V3W::splat_v3(c),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EdgeArcs {
    pub start: V3W,
    pub end: V3W,
    pub cross: V3W,
}

impl EdgeArcs {
    #[inline(always)]
    pub fn apart(self, other: Self) -> F4 {
        let c = other.start.dot(self.cross);
        let d = other.end.dot(self.cross);
        let a = self.start.dot(other.cross);
        let b = self.end.dot(other.cross);
        lane_max(lane_max(c * d, a * b), -(c * b))
    }
}

const EDGE_WORDS: usize = 4 * MAX_POLY_VERTICES / 64;

type EdgeSet = [u64; EDGE_WORDS];

#[inline(always)]
fn behind(height: f32) -> u64 {
    (height.to_bits() as i32 >> 31) as i64 as u64
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rim {
    pub start: V3,
    pub along: V3,
    pub moment: V3,
    pub length: f32,
}

#[derive(Clone, Debug)]
pub struct HullRims {
    normals: [V3W; MAX_POLY_FACES / LANES],
    rims: [[[[u64; LANES]; 2]; EDGE_WORDS]; MAX_POLY_FACES / LANES],
    circles: [V3W; MAX_POLY_VERTICES],
    behind: [EdgeSet; MAX_POLY_FACES],
    pub edges: [Rim; 4 * MAX_POLY_VERTICES],
    groups: usize,
    words: usize,
}

impl Default for HullRims {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl HullRims {
    #[inline]
    pub fn new() -> Self {
        Self {
            normals: [V3W::ZERO; MAX_POLY_FACES / LANES],
            rims: [[[[0; LANES]; 2]; EDGE_WORDS]; MAX_POLY_FACES / LANES],
            circles: [V3W::ZERO; MAX_POLY_VERTICES],
            behind: [[0; EDGE_WORDS]; MAX_POLY_FACES],
            edges: [Rim::default(); 4 * MAX_POLY_VERTICES],
            groups: 0,
            words: 0,
        }
    }

    pub fn load(&mut self, verts: &[V3], planes: &[F4], edges: &[Edge], others: &[F4]) {
        self.groups = planes.len().div_ceil(LANES);
        self.words = edges.len().div_ceil(64);
        for (group, faces) in planes.chunks(LANES).enumerate() {
            let face = |lane: usize| faces.get(lane).copied().unwrap_or(F4::ZERO);
            let (x, y, z, _) = transpose4(face(0), face(1), face(2), face(3));
            self.normals[group] = V3W::new(x, y, z);
            self.rims[group] = [[[0; LANES]; 2]; EDGE_WORDS];
        }
        for (i, (rim, edge)) in self.edges.iter_mut().zip(edges).enumerate() {
            let start = verts[edge.v1 as usize];
            let along = verts[edge.v2 as usize] - start;
            *rim = Rim {
                start,
                along,
                moment: along.cross(start),
                length: along.len(),
            };
            for (side, f) in [edge.f1 as usize, edge.f2 as usize].into_iter().enumerate() {
                self.rims[f / LANES][i / 64][side][f % LANES] |= 1 << (i % 64);
            }
        }
        for (circles, some) in self.circles.iter_mut().zip(edges.chunks(LANES)) {
            let circle = |lane: usize| {
                some.get(lane).map_or(F4::ZERO, |edge| {
                    let first = planes[edge.f1 as usize].xyz();
                    F4::from_v3(planes[edge.f2 as usize].xyz().cross(first), 0.0)
                })
            };
            let (x, y, z, _) = transpose4(circle(0), circle(1), circle(2), circle(3));
            *circles = V3W::new(x, y, z);
        }
        let circles = &self.circles[..edges.len().div_ceil(LANES)];
        for (set, normal) in self.behind.iter_mut().zip(others) {
            let normal = V3W::splat_v3(normal.xyz());
            for (word, circles) in set.iter_mut().zip(circles.chunks(64 / LANES)) {
                let mut bits = [1u64, 2, 4, 8];
                let mut found = [0u64; LANES];
                for circle in circles {
                    let height = circle.dot(normal);
                    for lane in 0..LANES {
                        found[lane] |= behind(height.0[lane]) & bits[lane];
                        bits[lane] <<= LANES;
                    }
                }
                let [a, b, c, d] = found;
                *word = a | b | c | d;
            }
        }
    }

    #[inline(always)]
    pub fn crossing(&self, circle: V3, f1: usize, f2: usize) -> EdgeSet {
        let circle = V3W::splat_v3(circle);
        let mut one = [[0u64; LANES]; EDGE_WORDS];
        let mut two = one;
        for (normal, rims) in self.normals[..self.groups].iter().zip(&self.rims) {
            let height = normal.dot(circle);
            for (word, [first, second]) in rims[..self.words].iter().enumerate() {
                for lane in 0..LANES {
                    let below = behind(height.0[lane]);
                    one[word][lane] |= below & first[lane];
                    two[word][lane] |= below & second[lane];
                }
            }
        }
        let mut found = [0; EDGE_WORDS];
        for (word, found) in found[..self.words].iter_mut().enumerate() {
            let [a, b, c, d] = one[word];
            let one = a | b | c | d;
            let [a, b, c, d] = two[word];
            let two = a | b | c | d;
            let (first, second) = (self.behind[f1][word], self.behind[f2][word]);
            *found = (one ^ two) & (one ^ second) & (first ^ second);
        }
        found
    }
}
