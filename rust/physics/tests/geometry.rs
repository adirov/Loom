use std::collections::{HashMap, HashSet};

use loom_physics::distance::{
    Simplex, SimplexVertex, closest_on_segment, closest_segment_segment, p3_distance_default,
};
use loom_physics::heightfield::{HeightSamples, HeightfieldPatch, PATCH_SIDE};
use loom_physics::hull_lanes::{EdgeArcs, HullLanes, HullSweep, TriangleLanes, V3W};
use loom_physics::hull_wrap::HullWrap;
use loom_physics::math::{Aabb, F4, M3, Quat, Transform, V3, tangent_basis};
use loom_physics::shapes::{
    Edge, Geometry, GeometryRows, HullBuild, HullBuilder, MAX_POLY_VERTICES, Mass, PolyData, Proxy,
    ShapeKind,
};

struct Random {
    state: u64,
}

impl Random {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> f32 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.state >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn vector(&mut self, scale: f32) -> V3 {
        V3::new(
            self.range(-scale, scale),
            self.range(-scale, scale),
            self.range(-scale, scale),
        )
    }

    fn unit(&mut self) -> V3 {
        (self.vector(1.0) + V3::new(0.0, 0.001, 0.0)).norm_or_zero()
    }

    fn turn(&mut self) -> Quat {
        let angle = self.range(-3.0, 3.0);
        let axis = self.unit();
        Quat::from_axis_angle(angle, axis)
    }
}

struct FuzzRandom {
    state: u64,
}

impl FuzzRandom {
    fn new(seed: u64) -> Self {
        Self {
            state: seed
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(0x2545_F491_4F6C_DD1D),
        }
    }

    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn int_range(&mut self, lo: i32, hi: i32) -> i32 {
        let span = (hi - lo) as u64 + 1;
        lo + (self.next() % span) as i32
    }
}

struct ReferenceHull {
    verts: Vec<V3>,
    faces: Vec<Vec<i32>>,
    planes: Vec<F4>,
    edges: Vec<Edge>,
}

impl ReferenceHull {
    fn is_closed(&self) -> bool {
        self.verts.len() + self.faces.len() == self.edges.len() + 2
            && Self::every_edge_has_two_sides(&self.faces)
    }

    fn every_edge_has_two_sides(faces: &[Vec<i32>]) -> bool {
        let mut sides: HashMap<(i32, i32), usize> = HashMap::new();
        for corners in faces {
            let n = corners.len();
            for i in 0..n {
                let a = corners[i];
                let b = corners[(i + 1) % n];
                *sides.entry((a, b)).or_insert(0) += 1;
            }
        }
        sides
            .iter()
            .all(|(&(a, b), &count)| count == 1 && sides.get(&(b, a)) == Some(&1))
    }

    fn from_topology(verts: Vec<V3>, faces: Vec<Vec<i32>>) -> Self {
        let planes: Vec<F4> = faces
            .iter()
            .map(|f| {
                let mut c = V3::ZERO;
                for &idx in f {
                    c += verts[idx as usize];
                }
                c /= f.len() as f32;
                let mut normal = V3::ZERO;
                for i in 0..f.len() {
                    let a = verts[f[i] as usize] - c;
                    let b = verts[f[(i + 1) % f.len()] as usize] - c;
                    normal += a.cross(b);
                }
                normal = normal.norm_or_zero();
                F4::from_v3(normal, normal.dot(c))
            })
            .collect();
        let mut edges: Vec<Edge> = Vec::new();
        for (fi, f) in faces.iter().enumerate() {
            for i in 0..f.len() {
                let a = f[i];
                let b = f[(i + 1) % f.len()];
                if let Some(e) = edges
                    .iter_mut()
                    .find(|e| (e.v1, e.v2) == (a, b) || (e.v1, e.v2) == (b, a))
                {
                    e.f2 = fi as i32;
                } else {
                    edges.push(Edge {
                        v1: a,
                        v2: b,
                        f1: fi as i32,
                        f2: fi as i32,
                    });
                }
            }
        }
        Self {
            verts,
            faces,
            planes,
            edges,
        }
    }

    fn build(input: &[V3]) -> Option<Self> {
        let mut pts: Vec<V3> = Vec::new();
        for &p in input {
            if !pts.iter().any(|&q| (q - p).len_sq() < 1e-8) {
                pts.push(p);
            }
        }
        if pts.len() < 4 {
            return None;
        }
        let lo = pts.iter().copied().fold(pts[0], |a, b| a.min(b));
        let hi = pts.iter().copied().fold(pts[0], |a, b| a.max(b));
        let scale = (hi - lo).len().max(1e-3);
        let eps = 1e-4 * scale;
        let least = 1e-6 * scale * scale;
        let mut lanes = HullLanes::new();
        lanes.load(&pts);
        let mut sides: Vec<(V3, f32, Vec<usize>)> = Vec::new();
        let n = pts.len();
        for i in 0..n {
            for j in (i + 1)..n {
                for k in (j + 1)..n {
                    let mut normal = (pts[j] - pts[i]).cross(pts[k] - pts[i]);
                    let l = normal.len();
                    if l < least {
                        continue;
                    }
                    normal /= l;
                    let mut d = normal.dot(pts[i]);
                    let (above, below) = lanes.sides(normal, d, eps);
                    if above && below {
                        continue;
                    }
                    if above {
                        normal = -normal;
                        d = -d;
                    }
                    if sides
                        .iter()
                        .any(|s| s.0.dot(normal) > 1.0 - 1e-5 && (s.1 - d).abs() < eps)
                    {
                        continue;
                    }
                    let on: Vec<usize> = (0..n)
                        .filter(|&m| (normal.dot(pts[m]) - d).abs() <= eps)
                        .collect();
                    sides.push((normal, d, on));
                }
            }
        }
        if sides.len() < 4 || !sides.iter().all(|s| s.2.len() > 2) {
            return None;
        }
        let loops: Vec<Vec<usize>> = sides
            .iter()
            .map(|side| {
                let mut c = V3::ZERO;
                for &m in &side.2 {
                    c += pts[m];
                }
                c /= side.2.len() as f32;
                let (t1, t2) = tangent_basis(side.0);
                let mut angles: Vec<(f32, usize)> = side
                    .2
                    .iter()
                    .map(|&m| {
                        let d = pts[m] - c;
                        (d.dot(t2).atan2(d.dot(t1)), m)
                    })
                    .collect();
                angles.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut lp: Vec<usize> = angles.into_iter().map(|x| x.1).collect();
                while lp.len() > 3 {
                    let remove_idx = (0..lp.len()).find(|&i| {
                        let a = pts[lp[(i + lp.len() - 1) % lp.len()]];
                        let b = pts[lp[i]];
                        let c = pts[lp[(i + 1) % lp.len()]];
                        (b - a).cross(c - b).dot(side.0) < least
                    });
                    if let Some(idx) = remove_idx {
                        lp.remove(idx);
                    } else {
                        break;
                    }
                }
                lp
            })
            .collect();
        let kept: HashSet<usize> = loops.iter().flatten().copied().collect();
        let mut order: Vec<usize> = Vec::new();
        for side in &sides {
            for &m in &side.2 {
                if kept.contains(&m) && !order.contains(&m) {
                    order.push(m);
                }
            }
        }
        let verts: Vec<V3> = order.iter().map(|&m| pts[m]).collect();
        let faces: Vec<Vec<i32>> = loops
            .iter()
            .map(|lp| {
                lp.iter()
                    .map(|m| order.iter().position(|x| x == m).unwrap() as i32)
                    .collect()
            })
            .collect();
        Some(Self::from_topology(verts, faces))
    }
}

fn ring(count: usize, y: f32, radius: f32) -> Vec<V3> {
    (0..count)
        .map(|i| {
            let angle = (i as f32) / (count as f32) * 2.0 * core::f32::consts::PI;
            V3::new(angle.cos() * radius, y, angle.sin() * radius)
        })
        .collect()
}

fn grid(x: usize, y: usize, z: usize) -> Vec<V3> {
    (0..(x * y * z))
        .map(|i| V3::new((i % x) as f32, (i / x % y) as f32, (i / x / y) as f32))
        .collect()
}

fn hull_face_loops(hull: &HullBuild) -> Vec<Vec<i32>> {
    hull.faces
        .iter()
        .map(|f| hull.face_verts[f.first as usize..(f.first + f.count) as usize].to_vec())
        .collect()
}

fn check_closed(hull: &HullBuild, points: &[V3], name: &str) {
    assert!(
        ReferenceHull::every_edge_has_two_sides(&hull_face_loops(hull)),
        "{name}: an edge without two sides"
    );
    assert_eq!(
        hull.verts.len() + hull.faces.len(),
        hull.edges.len() + 2,
        "{name}"
    );
    let lo = points.iter().copied().fold(points[0], |a, b| a.min(b));
    let hi = points.iter().copied().fold(points[0], |a, b| a.max(b));
    let size = (hi - lo).len();
    let far = points.iter().map(|p| p.len()).fold(0.0f32, f32::max);
    let slack = (1.2e-4 * size).max(1e-4) + 1e-6 * far;
    for plane in &hull.planes {
        let n = plane.xyz();
        let max_dot = points
            .iter()
            .map(|p| p.dot(n))
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(max_dot - plane.0[3] < slack, "{name}: a corner above a side");
    }
    let dirs = [
        V3::new(1.0, 0.0, 0.0),
        V3::new(0.0, 1.0, 0.0),
        V3::new(0.0, 0.0, 1.0),
        V3::new(1.0, 1.0, 1.0),
        V3::new(1.0, -1.0, 0.0),
        V3::new(-1.0, 2.0, 3.0),
    ];
    for d in dirs {
        let u = d.norm_or_zero();
        for axis in [u, -u] {
            let max_in = points
                .iter()
                .map(|p| p.dot(axis))
                .fold(f32::NEG_INFINITY, f32::max);
            let max_out = hull
                .verts
                .iter()
                .map(|p| p.dot(axis))
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(max_in - max_out < slack, "{name}: lost a corner");
        }
    }
}

fn check_matches_reference(hull: &HullBuild, expected: &ReferenceHull, name: &str) {
    assert_eq!(hull.verts, expected.verts, "{name}: verts");
    assert_eq!(hull_face_loops(hull), expected.faces, "{name}: faces");
    assert_eq!(hull.planes, expected.planes, "{name}: planes");
    let h_edges: Vec<[i32; 4]> = hull
        .edges
        .iter()
        .map(|e| [e.v1, e.v2, e.f1, e.f2])
        .collect();
    let e_edges: Vec<[i32; 4]> = expected
        .edges
        .iter()
        .map(|e| [e.v1, e.v2, e.f1, e.f2])
        .collect();
    assert_eq!(h_edges, e_edges, "{name}: edges");
}

fn check_hull(points: &[V3], name: &str) {
    let expected = ReferenceHull::build(points);
    let hull = HullBuilder::hull(points);
    match (expected, hull) {
        (Some(ref exp), Some(ref h)) if exp.is_closed() => check_matches_reference(h, exp, name),
        (exp, h) => {
            assert_eq!(exp.is_none(), h.is_none(), "{name}");
            if let Some(ref h) = h {
                check_closed(h, points, name);
            }
        }
    }
}

fn wraps(points: &[V3]) -> bool {
    let lo = points.iter().copied().fold(points[0], |a, b| a.min(b));
    let hi = points.iter().copied().fold(points[0], |a, b| a.max(b));
    let scale = (hi - lo).len();
    let mut lanes = HullLanes::new();
    lanes.load(points);
    HullWrap::new(points, &lanes, 5e-3 * scale, 1e-4 * scale).is_some()
}

fn tetra_solid(points: &[V3], faces: &[Vec<i32>]) -> (f32, V3) {
    let (mut volume, mut moment) = (0.0f32, V3::ZERO);
    for face in faces {
        for i in 1..(face.len() - 1) {
            let [a, b, c] = [face[0], face[i], face[i + 1]].map(|index| points[index as usize]);
            let part = a.dot(b.cross(c)) / 6.0;
            volume += part;
            moment += (a + b + c) * (part / 4.0);
        }
    }
    (volume, moment * (1.0 / volume))
}

fn tetra_inertia(points: &[V3], faces: &[Vec<i32>], center: V3) -> [f64; 6] {
    let mut sums = [0.0f64; 6];
    let pairs = [(0, 0), (1, 1), (2, 2), (0, 1), (1, 2), (2, 0)];
    for face in faces {
        for i in 1..(face.len() - 1) {
            let corners = [
                points[face[0] as usize] - center,
                points[face[i] as usize] - center,
                points[face[i + 1] as usize] - center,
            ];
            let sum = corners[0] + corners[1] + corners[2];
            let volume = (corners[0].dot(corners[1].cross(corners[2])) as f64) / 6.0;
            for (slot, &(a, b)) in pairs.iter().enumerate() {
                let mut products = (sum.axis(a) as f64) * (sum.axis(b) as f64);
                for c in corners {
                    products += (c.axis(a) as f64) * (c.axis(b) as f64);
                }
                sums[slot] += volume / 20.0 * products;
            }
        }
    }
    [
        sums[1] + sums[2],
        sums[0] + sums[2],
        sums[0] + sums[1],
        -sums[3],
        -sums[4],
        -sums[5],
    ]
}

fn assert_approx(actual: f32, expected: f32, tol: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: actual={actual} expected={expected} diff={} tol={tol}",
        (actual - expected).abs()
    );
}

#[test]
fn round_and_random_hulls_match_trying_every_triple() {
    let mut random = Random::new(0xB01D);
    for count in [4, 5, 9, 12, 13, 14, 16, 17, 21, 24, 32, 40] {
        let ball: Vec<V3> = (0..count).map(|_| random.unit()).collect();
        let cloud: Vec<V3> = (0..count).map(|_| random.vector(1.0)).collect();
        check_hull(&ball, &format!("ball of {count}"));
        check_hull(&cloud, &format!("cloud of {count}"));
        let flat: Vec<V3> = ball
            .iter()
            .map(|&p| p * V3::new(3.0, 0.2, 1.0) + V3::new(20.0, -7.0, 11.0))
            .collect();
        check_hull(&flat, &format!("flattened ball of {count} far away"));
        if count > 12 {
            assert!(wraps(&ball));
            assert!(wraps(&cloud));
        }
    }
}

#[test]
fn flat_faces_with_many_corners_match_trying_every_triple() {
    let turn = Quat::from_axis_angle(0.7, V3::new(1.0, 2.0, -1.0).norm_or_zero());
    let mut cylinder = ring(16, -0.5, 1.0);
    cylinder.extend(ring(16, 0.5, 1.0));
    let mut cone = ring(20, 0.0, 1.0);
    cone.push(V3::new(0.0, 2.0, 0.0));
    let mut frustum = ring(9, 0.0, 1.0);
    frustum.extend(ring(9, 1.0, 0.4));
    let mut plate = grid(6, 1, 6);
    plate.push(V3::new(2.0, 1.0, 2.0));
    let cases = [
        ("cylinder", cylinder),
        ("cone", cone),
        ("frustum", frustum),
        ("grid", grid(3, 3, 3)),
        ("plate", plate),
        ("bar", grid(8, 2, 2)),
    ];
    for (name, points) in cases {
        let turned: Vec<V3> = points.iter().map(|&p| turn.act(p)).collect();
        assert!(wraps(&points), "{name}");
        assert!(wraps(&turned), "{name} turned");
        check_hull(&points, name);
        let reversed: Vec<V3> = points.iter().copied().rev().collect();
        check_hull(&reversed, &format!("{name} in reverse"));
        check_hull(&turned, &format!("{name} turned"));
        let moved: Vec<V3> = points
            .iter()
            .map(|&p| turn.act(p) * 40.0 + V3::new(90.0, -30.0, 5.0))
            .collect();
        check_hull(&moved, &format!("{name} large and moved"));
    }
}

#[test]
fn nearly_flat_and_nearly_straight_points_match_trying_every_triple() {
    let mut random = Random::new(0xB01D);
    for power in 2..=7 {
        let noise = 10.0f32.powi(-power);
        let sheet: Vec<V3> = (0..20)
            .map(|_| random.vector(1.0) * V3::new(1.0, noise, 1.0))
            .collect();
        check_hull(&sheet, &format!("sheet of thickness {noise}"));
        let mut cyl = ring(10, -1.0, 1.0);
        cyl.extend(ring(10, 1.0, 1.0));
        for points in [grid(3, 3, 3), cyl, grid(9, 2, 2)] {
            let noisy: Vec<V3> = points.iter().map(|&p| p + random.vector(noise)).collect();
            check_hull(&noisy, &format!("{} points moved by {noise}", points.len()));
        }
        let ends: Vec<V3> = (0..5).map(|_| random.vector(1.0)).collect();
        let between: Vec<V3> = (0..16)
            .map(|i| {
                let a = ends[i % 5];
                let b = ends[(i + 1 + (i / 5) % 3) % 5];
                let along = random.range(0.0, 1.0);
                a + (b - a) * along + random.vector(noise)
            })
            .collect();
        let mut line_pts = ends;
        line_pts.extend(between);
        check_hull(&line_pts, &format!("points on lines moved by {noise}"));
        if power > 5 {
            assert!(wraps(&line_pts));
        }
        let pairs: Vec<V3> = (0..9)
            .flat_map(|_| {
                let p = random.unit();
                [p, p + random.vector(noise)]
            })
            .collect();
        check_hull(&pairs, &format!("pairs {noise} apart"));
    }
}

#[test]
fn tilted_plane_of_thin_triangle_is_still_tried() {
    let points = [
        V3::new(-0.7693053, 1.440249, -0.5777996),
        V3::new(1.1930364, 1.0642532, -0.6663551),
        V3::new(-1.1535668, -0.41298538, -1.2242248),
        V3::new(0.8087748, -0.7889811, -1.3127803),
        V3::new(-0.8087748, 0.7889811, 1.3127803),
        V3::new(1.1535668, 0.41298538, 1.2242248),
        V3::new(-1.1930364, -1.0642532, 0.6663551),
        V3::new(0.7693053, -1.440249, 0.5777996),
        V3::new(-0.4178582, -0.76914185, -0.59059656),
        V3::new(-0.9741647, -0.45466593, -1.1380924),
        V3::new(-0.38465264, 0.7201245, -0.2888998),
        V3::new(0.32350993, -0.3155924, -0.5251121),
        V3::new(0.34607005, 0.12389564, 0.36726746),
    ];
    assert!(wraps(&points));
    check_hull(&points, "two points almost on one line with a corner");
}

#[test]
fn refused_inputs_stay_refused() {
    let flat_ring = ring(20, 0.0, 1.0);
    let line: Vec<V3> = (0..20).map(|i| V3::new(i as f32, 0.0, 0.0)).collect();
    let dup = vec![V3::new(1.0, 2.0, 3.0); 20];
    let tri = vec![V3::ZERO, V3::new(1.0, 0.0, 0.0), V3::new(0.0, 1.0, 0.0)];
    for points in [&flat_ring, &line, &dup, &tri] {
        assert!(HullBuilder::hull(points).is_none());
    }
    let thin = [
        V3::new(0.8138575, 0.43661752, 0.46636945),
        V3::new(0.9028322, 0.37104517, 0.09464868),
        V3::new(0.5166333, -0.077797316, -0.33074248),
        V3::new(0.2620123, -0.17126632, 0.28931075),
        V3::new(0.82400215, 0.27944052, 0.007819909),
        V3::new(0.872901, 0.3362599, 0.06168251),
        V3::new(0.6444799, 0.07079546, -0.1899223),
        V3::new(0.40384024, -0.11919972, -0.056052737),
    ];
    assert!(HullBuilder::hull(&thin).is_none());
    assert!(ReferenceHull::build(&thin).is_none());
}

#[test]
fn every_hull_is_closed() {
    let mut random = Random::new(0xB01D);
    let mut rebuilt = 0usize;
    let far_rot = Quat::from_axis_angle(0.7, V3::new(1.0, 2.0, -1.0).norm_or_zero());
    for size in [0.01f32, 1.0, 100.0] {
        for case in 0..9 {
            for _ in 0..40 {
                let raw: Vec<V3> = match case {
                    0 => (0..16).map(|_| random.unit()).collect(),
                    1 => (0..64).map(|_| random.unit()).collect(),
                    2 => (0..20).map(|_| random.vector(1.0)).collect(),
                    3 => (0..20)
                        .map(|_| random.vector(1.0) * V3::new(1.0, 1e-3, 1.0))
                        .collect(),
                    4 => (0..16)
                        .map(|_| random.vector(1.0) * V3::new(1.0, 3e-3, 3e-3))
                        .collect(),
                    5 => grid(2, 2, 2)
                        .into_iter()
                        .map(|p| p + random.vector(1e-3))
                        .collect(),
                    6 => grid(3, 3, 3)
                        .into_iter()
                        .map(|p| p + random.vector(1e-4))
                        .collect(),
                    7 => {
                        let mut pts = ring(16, -1.0, 1.0);
                        pts.extend(ring(16, 1.0, 1.0));
                        pts.into_iter().map(|p| p + random.vector(1e-4)).collect()
                    }
                    _ => grid(2, 2, 2)
                        .into_iter()
                        .map(|p| far_rot.act(p) + V3::new(700.0, -300.0, 500.0))
                        .collect(),
                };
                let points: Vec<V3> = raw.into_iter().map(|p| p * size).collect();
                let name = format!("case {case}, size {size}");
                let hull = HullBuilder::hull(&points);
                if let Some(ref h) = hull {
                    check_closed(h, &points, &name);
                }
                if points.len() > 20 {
                    assert!(hull.is_some(), "{name}");
                    continue;
                }
                let expected = ReferenceHull::build(&points);
                assert_eq!(expected.is_none(), hull.is_none(), "{name}: refused");
                if let Some(ref exp) = expected
                    && !exp.is_closed()
                {
                    rebuilt += 1;
                }
            }
        }
    }
    assert!(rebuilt > 100, "rebuilt={rebuilt}");
    for _ in 0..20 {
        let sheet: Vec<V3> = (0..40)
            .map(|_| random.vector(1.0) * V3::new(1.0, 1e-7, 1.0))
            .collect();
        check_hull(&sheet, "sheet flat to a ten-millionth");
    }
}

#[test]
fn boxes_share_one_topology() {
    let mut random = Random::new(0xB01D);
    let rv = random.vector(1.0);
    let rounded_v = V3::new(rv.x.ceil(), rv.y.ceil(), rv.z.ceil()) + V3::splat(2.0);
    let unit_verts = [
        V3::new(-1.0, -1.0, -1.0),
        V3::new(1.0, -1.0, -1.0),
        V3::new(1.0, 1.0, -1.0),
        V3::new(-1.0, 1.0, -1.0),
        V3::new(-1.0, -1.0, 1.0),
        V3::new(1.0, -1.0, 1.0),
        V3::new(1.0, 1.0, 1.0),
        V3::new(-1.0, 1.0, 1.0),
    ];
    let faces = vec![
        vec![1, 2, 6, 5],
        vec![0, 4, 7, 3],
        vec![3, 7, 6, 2],
        vec![0, 1, 5, 4],
        vec![4, 5, 6, 7],
        vec![0, 3, 2, 1],
    ];
    for half in [V3::splat(0.5), V3::new(2.0, 0.1, 7.0), rounded_v] {
        let verts: Vec<V3> = unit_verts.iter().map(|&v| v * half).collect();
        let expected = ReferenceHull::from_topology(verts, faces.clone());
        check_matches_reference(&HullBuilder::from_box(half), &expected, "box");
    }
}

#[test]
fn box_sat_uses_first_edge_of_each_parallel_family() {
    let box_hull = HullBuilder::from_box(V3::new(2.0, 3.0, 4.0));
    let mut seen: Vec<V3> = Vec::new();
    let mut representatives: Vec<usize> = Vec::new();
    for (i, e) in box_hull.edges.iter().enumerate() {
        let dir = (box_hull.verts[e.v2 as usize] - box_hull.verts[e.v1 as usize]).abs();
        if !seen.contains(&dir) {
            seen.push(dir);
            representatives.push(i);
        }
    }
    assert_eq!(representatives, HullBuilder::BOX_EDGE_DIRECTIONS.to_vec());
}

#[test]
fn mass_and_inertia_match_sum_over_tetrahedra() {
    let mut random = Random::new(0xB01D);
    let mut frustum = ring(12, -0.4, 1.0);
    frustum.extend(ring(7, 0.6, 0.5));
    let ellipsoid: Vec<V3> = (0..20)
        .map(|_| random.unit() * V3::new(1.0, 0.3, 2.0))
        .collect();
    let shifted_grid: Vec<V3> = grid(3, 2, 4)
        .into_iter()
        .map(|p| p * V3::new(0.5, 1.0, 0.3) + V3::new(2.0, 0.0, -1.0))
        .collect();
    let pairs = [(0, 0), (1, 1), (2, 2), (0, 1), (1, 2), (2, 0)];
    for points in [frustum, ellipsoid, shifted_grid] {
        let hull = HullBuilder::hull(&points).unwrap();
        let expected = ReferenceHull::build(&points).unwrap();
        let mass = HullBuilder::mass_build(&hull, 2.0);
        let (volume, middle) = tetra_solid(&expected.verts, &expected.faces);
        assert_approx(mass.mass, volume * 2.0, 1e-4 * volume * 2.0, "mass");
        assert_approx((mass.center - middle).len(), 0.0, 1e-4, "center distance");
        for axis in 0..3 {
            assert_approx(mass.center.axis(axis), middle.axis(axis), 1e-4, "center");
        }
        let tensor: Vec<f32> = tetra_inertia(&expected.verts, &expected.faces, mass.center)
            .into_iter()
            .map(|v| (v * 2.0) as f32)
            .collect();
        let size = tensor[0] + tensor[1] + tensor[2];
        for (&value, &(a, b)) in tensor.iter().zip(pairs.iter()) {
            assert_approx(mass.inertia.cols[a].axis(b), value, 1e-4 * size, "I_ab");
            assert_approx(mass.inertia.cols[b].axis(a), value, 1e-4 * size, "I_ba");
        }
    }
}

#[test]
fn hull_builder_mass_matches_box() {
    let h = V3::new(0.5, 1.0, 1.5);
    let mut pts = Vec::new();
    for x in [-h.x, h.x] {
        for y in [-h.y, h.y] {
            for z in [-h.z, h.z] {
                pts.push(V3::new(x, y, z));
            }
        }
    }
    let hull = HullBuilder::hull(&pts).unwrap();
    assert_eq!(hull.verts.len(), 8);
    assert_eq!(hull.faces.len(), 6);
    assert_eq!(hull.edges.len(), 12);
    let m = HullBuilder::mass_build(&hull, 2.0);
    let b = Mass::from_box(h, 2.0);
    assert_approx(m.mass, b.mass, 1e-3, "box mass");
    for k in 0..3 {
        assert_approx(
            m.inertia.cols[k].axis(k),
            b.inertia.cols[k].axis(k),
            1e-3,
            "box inertia diag",
        );
    }
}

#[test]
fn hull_holds_all_its_points() {
    let mut random = Random::new(0x5EED);
    for count in [4, 5, 9, 23, MAX_POLY_VERTICES] {
        let points: Vec<V3> = (0..count)
            .map(|_| random.unit() * V3::new(1.0, 0.5, 2.0))
            .collect();
        let hull = HullBuilder::hull(&points).unwrap();
        assert_eq!(hull.verts.len() + hull.faces.len(), hull.edges.len() + 2);
        for plane in &hull.planes {
            let n = plane.xyz();
            for &p in &points {
                assert!(n.dot(p) - plane.0[3] < 1e-3);
            }
        }
    }
}

#[test]
fn lanes_measure_every_vertex() {
    let mut random = Random::new(0x5EED);
    let span = |axis: V3, points: &[V3]| -> (f32, f32) {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &p in points {
            let h = axis.dot(p);
            lo = lo.min(h);
            hi = hi.max(h);
        }
        (lo, hi)
    };
    for count in 3..=MAX_POLY_VERTICES {
        let points: Vec<V3> = (0..count).map(|_| random.vector(2.0)).collect();
        let xf = Transform::new(random.vector(3.0), random.turn());
        let mut fixed = HullLanes::new();
        let mut moved = HullLanes::new();
        let mut out = vec![V3::ZERO; MAX_POLY_VERTICES];
        fixed.load(&points);
        moved.load_transformed(&points, xf, &mut out);
        let there: Vec<V3> = points.iter().map(|&p| xf.apply(p)).collect();
        for (&a, &b) in there.iter().zip(out.iter()) {
            assert!((a - b).len() < 1e-5);
        }
        let mut axes: Vec<V3> = points.iter().map(|p| p.norm_or_zero()).collect();
        axes.extend(points.iter().map(|p| -p.norm_or_zero()));
        for axis in axes {
            let here = span(axis, &points);
            let away = span(axis, &there);
            let measured = fixed.interval(axis);
            assert_approx(measured.0, here.0, 1e-5, "interval low");
            assert_approx(measured.1, here.1, 1e-5, "interval high");
            assert_approx(fixed.lowest(axis), here.0, 1e-5, "fixed lowest");
            assert_approx(moved.lowest(axis), away.0, 1e-5, "moved lowest");
            assert_approx(
                HullLanes::lowest_verts(&points, axis),
                here.0,
                1e-5,
                "static lowest",
            );
            assert_approx(
                HullLanes::lowest_verts_transformed(&points, xf, axis),
                away.0,
                1e-5,
                "static lowest xf",
            );
            assert_approx(
                axis.dot(fixed.corner(axis, measured.1)),
                here.1,
                1e-5,
                "corner at high",
            );
            let middle = (here.0 + here.1) * 0.5;
            assert_eq!(fixed.sides(axis, middle, 1e-3), (true, true));
            assert_eq!(fixed.sides(axis, here.1, 1e-3), (false, true));
            assert_eq!(fixed.sides(axis, here.0, 1e-3), (true, false));
            assert_approx(fixed.gap(&moved, axis), away.0 - here.1, 1e-4, "gap");
        }
        let axis = random.unit();
        let (lower, upper, near, far) = fixed.bounds(xf, axis);
        let away = span(axis, &there);
        assert_approx(near, away.0, 1e-5, "bounds near");
        assert_approx(far, away.1, 1e-5, "bounds far");
        let lo = there.iter().copied().fold(there[0], |a, b| a.min(b));
        let hi = there.iter().copied().fold(there[0], |a, b| a.max(b));
        assert!((lower - lo).len() < 1e-5);
        assert!((upper - hi).len() < 1e-5);
    }
}

#[test]
fn hull_sweep_triangle_lanes_and_edge_arcs() {
    let box_hull = HullBuilder::from_box(V3::new(0.5, 1.0, 1.5));
    let poly = PolyData {
        v_start: 0,
        v_count: box_hull.verts.len() as i32,
        plane_start: 0,
        f_count: box_hull.faces.len() as i32,
        face_start: 0,
        e_start: 0,
        e_count: box_hull.edges.len() as i32,
        flat: false,
        is_box: true,
        center_and_radius: F4::new(0.0, 0.0, 0.0, 0.5),
    };
    let rows = GeometryRows {
        verts: &box_hull.verts,
        planes: &box_hull.planes,
        faces: &box_hull.faces,
        face_verts: &box_hull.face_verts,
        edges: &box_hull.edges,
    };
    let view = rows.view(&poly);
    assert_eq!(view.v_count, 8);
    assert_eq!(view.f_count, 6);
    assert_eq!(view.e_count, 12);
    assert_eq!(view.centroid, V3::ZERO);

    let mut sweep = HullSweep::new();
    sweep.load(&poly, rows);
    assert_eq!(sweep.point_count, 8);
    assert_eq!(sweep.edge_count, 3);
    assert_eq!(sweep.edges[0].index, HullBuilder::BOX_EDGE_DIRECTIONS[0]);
    assert_eq!(sweep.edges[1].index, HullBuilder::BOX_EDGE_DIRECTIONS[1]);
    assert_eq!(sweep.edges[2].index, HullBuilder::BOX_EDGE_DIRECTIONS[2]);

    let tri = TriangleLanes::new(
        V3::new(0.0, 0.0, 0.0),
        V3::new(3.0, 0.0, 0.0),
        V3::new(0.0, 4.0, 0.0),
    );
    assert_approx(tri.lengths.0[0], 3.0, 1e-5, "tri edge 0");
    assert_approx(tri.lengths.0[1], 5.0, 1e-5, "tri edge 1");
    assert_approx(tri.lengths.0[2], 4.0, 1e-5, "tri edge 2");

    let arc_a = EdgeArcs {
        start: V3W::splat_v3(V3::new(1.0, 0.0, 0.0)),
        end: V3W::splat_v3(V3::new(0.0, 1.0, 0.0)),
        cross: V3W::splat_v3(V3::new(0.0, 0.0, 1.0)),
    };
    let arc_b = EdgeArcs {
        start: V3W::splat_v3(V3::new(0.0, 0.0, 1.0)),
        end: V3W::splat_v3(V3::new(0.0, 0.0, 1.0)),
        cross: V3W::splat_v3(V3::new(1.0, 0.0, 0.0)),
    };
    assert!(arc_a.apart(arc_b).0[0] > 0.0);
}

#[test]
fn segment_over_the_middle_of_a_large_plate() {
    let segment = Proxy::segment(
        V3::new(0.0, 0.1, 0.18926),
        V3::new(0.0, 0.22932, -0.18926),
        0.0,
    );
    let plate = Proxy::from_box(V3::new(50.0, 0.05, 50.0));
    let result = p3_distance_default(&segment, &plate, Transform::IDENTITY);
    assert_approx(result.distance, 0.05, 0.001, "dist");
    assert_approx(result.point_a.y, 0.1, 0.001, "pointA.y");
    assert_approx(result.point_b.y, 0.05, 0.001, "pointB.y");
}

#[test]
fn segments_over_plate_diagonals_at_several_scales() {
    let mut random = FuzzRandom::new(0x3262);
    for half_size in [5.0f32, 50.0, 100.0] {
        let plate = Proxy::from_box(V3::new(half_size, 0.05, half_size));
        for _ in 0..256 {
            let first = V3::new(
                random.int_range(-10, 10) as f32 / 10_000.0,
                random.int_range(60, 400) as f32 / 1000.0,
                random.int_range(-400, 400) as f32 / 1000.0,
            );
            let second = V3::new(
                random.int_range(-10, 10) as f32 / 10_000.0,
                random.int_range(60, 400) as f32 / 1000.0,
                random.int_range(-400, 400) as f32 / 1000.0,
            );
            let segment = Proxy::segment(first, second, 0.0);
            let result = p3_distance_default(&segment, &plate, Transform::IDENTITY);
            assert_approx(
                result.distance,
                first.y.min(second.y) - 0.05,
                0.001,
                "plate diagonal dist",
            );
            assert_approx(result.point_b.y, 0.05, 0.001, "plate diagonal pointB.y");
            assert!(!result.overlap);
        }
    }
}

#[test]
fn plate_distance_for_reversed_endpoints_and_proxy_order() {
    let first = V3::new(0.0, 0.1, 0.18926);
    let second = V3::new(0.0, 0.22932, -0.18926);
    let plate = Proxy::from_box(V3::new(50.0, 0.05, 50.0));
    for (a, b) in [(first, second), (second, first)] {
        let segment = Proxy::segment(a, b, 0.02);
        for result in [
            p3_distance_default(&segment, &plate, Transform::IDENTITY),
            p3_distance_default(&plate, &segment, Transform::IDENTITY),
        ] {
            assert_approx(result.distance, 0.03, 0.001, "reversed dist");
            assert!(!result.overlap);
        }
    }
}

#[test]
fn simplex_only_knows_the_vertices_it_still_holds() {
    let mut simplex = Simplex::new();
    for (i, id) in [3i32, 5, 7].into_iter().enumerate() {
        simplex.set(
            i,
            SimplexVertex {
                w_a: V3::ZERO,
                w_b: V3::ZERO,
                w: V3::ZERO,
                a: 0.0,
                i_a: id,
                i_b: id + 1,
            },
        );
    }
    simplex.count = 2;
    let supports = simplex.supports();
    assert!(supports.contains(3, 4));
    assert!(supports.contains(5, 6));
    assert!(!supports.contains(3, 6));
    assert!(!supports.contains(7, 8));
}

#[test]
fn triangle_proxy_keeps_vertex_order_on_support_ties() {
    let a = V3::new(1.0, 0.0, 0.0);
    let b = V3::new(0.0, 1.0, 0.0);
    let c = V3::new(0.0, 0.0, 1.0);
    let proxy = Proxy::triangle(a, b, c);
    let verts: Vec<V3> = (0..proxy.count()).map(|i| proxy.vertex(i)).collect();
    assert_eq!(verts, vec![a, b, c]);
    assert_eq!(proxy.support(c), 2);
    assert_eq!(proxy.support(b + c), 1);
    assert_eq!(proxy.support(a + c), 0);
    assert_eq!(proxy.support(V3::ZERO), 0);
}

#[test]
fn proxy_bounds_and_closest_segment_helpers() {
    let proxy = Proxy::point(V3::new(1.0, 2.0, 3.0), 0.5);
    let bounds = proxy.bounds(Transform::new(V3::new(10.0, 0.0, 0.0), Quat::IDENTITY));
    assert_eq!(bounds.lower, V3::new(10.5, 1.5, 2.5));
    assert_eq!(bounds.upper, V3::new(11.5, 2.5, 3.5));

    let (s, t) = closest_segment_segment(
        V3::new(0.0, 0.0, 0.0),
        V3::new(2.0, 0.0, 0.0),
        V3::new(1.0, 1.0, -1.0),
        V3::new(1.0, 1.0, 1.0),
    );
    assert_approx(s, 0.5, 1e-5, "seg-seg s");
    assert_approx(t, 0.5, 1e-5, "seg-seg t");

    let closest = closest_on_segment(
        V3::new(1.0, 5.0, 0.0),
        V3::new(0.0, 0.0, 0.0),
        V3::new(4.0, 0.0, 0.0),
    );
    assert_eq!(closest, V3::new(1.0, 0.0, 0.0));
}

#[test]
fn mass_primitives_and_geometry_properties() {
    let sphere_geom = Geometry::Sphere { radius: 1.0 };
    let mesh_geom = Geometry::Mesh {
        vertices: vec![],
        indices: vec![],
    };
    assert!(sphere_geom.is_solid());
    assert!(!mesh_geom.is_solid());
    assert_eq!(ShapeKind::Heightfield as u8, 4);

    let sm = Mass::sphere(2.0, 1.5);
    assert_approx(
        sm.mass,
        1.5 * 4.0 / 3.0 * core::f32::consts::PI * 8.0,
        1e-4,
        "sphere mass",
    );
    assert_approx(
        sm.inertia.cols[0].x,
        0.4 * sm.mass * 4.0,
        1e-4,
        "sphere inertia",
    );

    let cm = Mass::capsule(1.0, 0.5, 2.0);
    assert!(cm.mass > 0.0);
    assert_approx(cm.inertia.cols[0].x, cm.inertia.cols[2].z, 1e-5, "capsule ix == iz");
    assert!(cm.inertia.cols[0].x > cm.inertia.cols[1].y);

    let shifted = Mass::shift(M3::ZERO, 3.0, V3::new(0.0, 2.0, 0.0));
    assert_approx(shifted.cols[0].x, 12.0, 1e-5, "parallel axis xx");
    assert_approx(shifted.cols[1].y, 0.0, 1e-5, "parallel axis yy");
    assert_approx(shifted.cols[2].z, 12.0, 1e-5, "parallel axis zz");

    let xf = Transform::new(
        V3::new(1.0, 2.0, 3.0),
        Quat::from_axis_angle(core::f32::consts::FRAC_PI_2, V3::new(0.0, 0.0, 1.0)),
    );
    let tm = Mass::transformed(Mass::from_box(V3::new(1.0, 2.0, 3.0), 1.0), xf);
    assert_eq!(tm.center, V3::new(1.0, 2.0, 3.0));
    let orig = Mass::from_box(V3::new(1.0, 2.0, 3.0), 1.0);
    assert_approx(tm.inertia.cols[0].x, orig.inertia.cols[1].y, 1e-3, "rot inertia x");
    assert_approx(tm.inertia.cols[1].y, orig.inertia.cols[0].x, 1e-3, "rot inertia y");
}

#[test]
fn heightfield_bounds_raycast_and_refit() {
    let mut samples = HeightSamples::new(vec![2.0; 16], 4, 4, 0.0);
    let mut patches = samples.patches(V3::new(1.0, 1.0, 1.0), None);
    assert_eq!(patches.len(), 1);
    let aabb = patches[0].bounds();
    assert_approx(aabb.lower.x, 0.0, 1e-3, "lower.x");
    assert_approx(aabb.upper.x, 3.0, 1e-3, "upper.x");
    assert_approx(aabb.lower.y, 2.0, 1e-3, "lower.y");
    assert_approx(aabb.upper.y, 2.0, 1e-3, "upper.y");

    let (fraction, normal) = patches[0]
        .ray_cast(&samples, V3::new(1.5, 10.0, 1.5), V3::new(1.5, -5.0, 1.5), 1.0)
        .unwrap();
    let hit_y = 10.0 + (fraction as f32) * (-15.0);
    assert_approx(hit_y, 2.0, 1e-3, "hit.y");
    assert_approx(normal.y, 1.0, 1e-3, "normal.y");

    samples.set_height(5.0, 5);
    patches[0].refit(&samples, None);
    assert_approx(patches[0].bounds().upper.y, 5.0, 1e-3, "updated upper.y");
}

#[test]
fn prepared_height_ranges_match_refits_at_signed_scale_and_tile_edges() {
    let heights: Vec<f32> = (0..(34i32 * 40))
        .map(|index| {
            let sample = (index * 31) % 113 - 56;
            (sample as f32) / 5.0
        })
        .collect();
    let samples = HeightSamples::new(heights, 34, 40, 0.37);
    let ranges = samples.patch_height_ranges();
    assert_eq!(ranges.len(), 4);
    let cell = V3::new(-0.1, -2.0, 1.5);
    let mut patches = samples.patches(cell, Some(&ranges));
    assert_eq!(patches.len(), 4);
    for patch in &mut patches {
        let before = patch.bounds();
        patch.refit(&samples, None);
        assert_eq!(before, patch.bounds());
    }
}

#[test]
fn heightfield_casts_across_tiles_and_along_outer_edges() {
    let columns = 36usize;
    let rows = 37usize;
    let heights: Vec<f32> = (0..(rows * columns))
        .map(|i| ((i % columns) as f32) * 0.25)
        .collect();
    let samples = HeightSamples::new(heights, columns, rows, 0.0);
    let patches = samples.patches(V3::splat(1.0), None);
    assert_eq!(patches.len(), 4);

    let ray_all = |from: V3, to: V3| -> Option<(f64, V3)> {
        let mut best: Option<(f64, V3)> = None;
        for patch in &patches {
            let limit = best.map_or(1.0, |b| b.0);
            if let Some(hit) = patch.ray_cast(&samples, from, to, limit) {
                best = Some(hit);
            }
        }
        best
    };

    for x in [0usize, 32, columns - 1] {
        for z in [0usize, 32, rows - 1] {
            let p = V3::new(x as f32, (x as f32) * 0.25, z as f32);
            let dy = V3::new(0.0, 10.0, 0.0);
            let (fraction, _) = ray_all(p + dy, p - dy).unwrap();
            let hit_y = (p.y + 10.0) + (fraction as f32) * (-20.0);
            assert_approx(hit_y, p.y, 1e-4, "outer edge hit");
        }
    }

    let direction = V3::new(32.0, -8.0, 32.0);
    let center = V3::new(17.0, 4.25, 17.0);
    let from = center - direction * 0.5;
    let (fraction, normal) = ray_all(from, from + direction).unwrap();
    assert_approx(fraction as f32, 0.5, 1e-4, "diagonal fraction");
    let expected_normal = V3::new(-0.25, 1.0, 0.0).normalize();
    assert!(normal.dot(expected_normal) > 0.999);
}

#[test]
fn heightfield_visits_only_swept_cells_and_bounds_each_pair() {
    let side = PATCH_SIDE;
    let samples = HeightSamples::new(vec![0.0; (side + 1) * (side + 1)], side + 1, side + 1, 0.0);
    let mut patch = HeightfieldPatch::new(0..side, 0..side, V3::splat(1.0));
    patch.refit(&samples, None);

    let mut ids = HashSet::new();
    let big = Aabb::new(V3::splat(-1_000.0), V3::splat(1_000.0));
    patch.visit(&samples, big, V3::ZERO, |a, b, c, id| {
        assert!(ids.insert(id));
        assert_eq!(patch.triangle(&samples, id), (a, b, c));
    });
    assert_eq!(ids.len(), 2 * side * side);

    ids.clear();
    let start = Aabb::new(V3::new(0.0, -1.0, 0.0), V3::new(0.1, 1.0, 0.1));
    patch.visit(
        &samples,
        start,
        V3::new(side as f32, 0.0, side as f32),
        |_, _, _, id| {
            ids.insert(id);
        },
    );
    assert!(ids.contains(&0));
    assert!(ids.contains(&((2 * side * side - 1) as u32)));
    assert!(ids.len() <= 6 * side);
}

#[test]
fn heightfield_sanitizes_invalid_inputs_and_quantizes_elevation() {
    let bad = HeightSamples::new(vec![1.0; 3], 2, 2, 0.0);
    assert_eq!(bad.columns, 0);
    assert_eq!(bad.rows, 0);
    assert!(bad.patch_height_ranges().is_empty());

    let mut samples = HeightSamples::new(vec![f32::NAN, 0.5, 1.5, -1.5], 2, 2, 1.0);
    assert_eq!(samples.heights[0], 0.0);
    assert_eq!(samples.elevation(0.5), 1.0);
    assert_eq!(samples.elevation(1.5), 2.0);
    assert_eq!(samples.elevation(-1.5), -2.0);
    samples.set_height(f32::INFINITY, 1);
    assert_eq!(samples.heights[1], 0.5);
}
