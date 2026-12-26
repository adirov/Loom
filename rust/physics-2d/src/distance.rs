use crate::collision::Vertices;
use crate::geometry::MAX_POLYGON_VERTICES;
use crate::math::{V2, cross, dot, left_perp, length, length_squared, right_perp};

#[inline]
pub fn support(vertices: &Vertices, count: usize, direction: V2) -> usize {
    let mut best = 0;
    let mut value = dot(vertices.get(0), direction);
    for i in 1..count.min(MAX_POLYGON_VERTICES) {
        let projection = dot(vertices.get(i), direction);
        if projection > value {
            value = projection;
            best = i;
        }
    }
    best
}

#[derive(Clone, Copy, Debug, Default)]
struct SimplexVertex {
    a: V2,
    b: V2,
    w: V2,
    weight: f32,
    indices: (usize, usize),
}

impl SimplexVertex {
    fn new(a: V2, b: V2, weight: f32, indices: (usize, usize)) -> Self {
        Self { a, b, w: b - a, weight, indices }
    }
}

pub fn distance(a: &Vertices, ac: usize, b: &Vertices, bc: usize) -> (V2, V2, f32) {
    let mut s0 = SimplexVertex::new(a.get(0), b.get(0), 1.0, (0, 0));
    let mut s1 = SimplexVertex::default();
    let mut s2 = SimplexVertex::default();
    let mut count = 1;
    for _ in 0..20 {
        let saved_count = count;
        let saved = [s0.indices, s1.indices, s2.indices];
        count = match count {
            2 => solve2(&mut s0, &mut s1),
            3 => solve3(&mut s0, &mut s1, &mut s2),
            _ => 1,
        };
        if count == 3 {
            break;
        }
        let d = if count == 1 {
            -s0.w
        } else {
            let edge = s1.w - s0.w;
            if cross(edge, -s0.w) > 0.0 { left_perp(edge) } else { right_perp(edge) }
        };
        if length_squared(d) < f32::EPSILON * f32::EPSILON {
            break;
        }
        let ia = support(a, ac, -d);
        let ib = support(b, bc, d);
        if saved[..saved_count].contains(&(ia, ib)) {
            break;
        }
        let next = SimplexVertex::new(a.get(ia), b.get(ib), 0.0, (ia, ib));
        if count == 1 {
            s1 = next;
        } else {
            s2 = next;
        }
        count += 1;
    }
    let (pa, pb) = match count {
        1 => (s0.a, s0.b),
        2 => (s0.weight * s0.a + s1.weight * s1.a, s0.weight * s0.b + s1.weight * s1.b),
        _ => {
            let point = s0.weight * s0.a + s1.weight * s1.a + s2.weight * s2.a;
            (point, point)
        }
    };
    (pa, pb, length(pb - pa))
}

#[inline]
fn solve2(s0: &mut SimplexVertex, s1: &mut SimplexVertex) -> usize {
    let e12 = s1.w - s0.w;
    let d12_2 = -dot(s0.w, e12);
    if d12_2 <= 0.0 {
        s0.weight = 1.0;
        return 1;
    }
    let d12_1 = dot(s1.w, e12);
    if d12_1 <= 0.0 {
        s1.weight = 1.0;
        *s0 = *s1;
        return 1;
    }
    let inv = 1.0 / (d12_1 + d12_2);
    s0.weight = d12_1 * inv;
    s1.weight = d12_2 * inv;
    2
}

#[inline]
fn solve3(s0: &mut SimplexVertex, s1: &mut SimplexVertex, s2: &mut SimplexVertex) -> usize {
    let (w1, w2, w3) = (s0.w, s1.w, s2.w);
    let e12 = w2 - w1;
    let d12_1 = dot(w2, e12);
    let d12_2 = -dot(w1, e12);
    let e13 = w3 - w1;
    let d13_1 = dot(w3, e13);
    let d13_2 = -dot(w1, e13);
    let e23 = w3 - w2;
    let d23_1 = dot(w3, e23);
    let d23_2 = -dot(w2, e23);
    let n123 = cross(e12, e13);
    let d123_1 = n123 * cross(w2, w3);
    let d123_2 = n123 * cross(w3, w1);
    let d123_3 = n123 * cross(w1, w2);
    if d12_2 <= 0.0 && d13_2 <= 0.0 {
        s0.weight = 1.0;
        return 1;
    }
    if d12_1 > 0.0 && d12_2 > 0.0 && d123_3 <= 0.0 {
        let inv = 1.0 / (d12_1 + d12_2);
        s0.weight = d12_1 * inv;
        s1.weight = d12_2 * inv;
        return 2;
    }
    if d13_1 > 0.0 && d13_2 > 0.0 && d123_2 <= 0.0 {
        let inv = 1.0 / (d13_1 + d13_2);
        s0.weight = d13_1 * inv;
        s2.weight = d13_2 * inv;
        *s1 = *s2;
        return 2;
    }
    if d12_1 <= 0.0 && d23_2 <= 0.0 {
        s1.weight = 1.0;
        *s0 = *s1;
        return 1;
    }
    if d13_1 <= 0.0 && d23_1 <= 0.0 {
        s2.weight = 1.0;
        *s0 = *s2;
        return 1;
    }
    if d23_1 > 0.0 && d23_2 > 0.0 && d123_1 <= 0.0 {
        let inv = 1.0 / (d23_1 + d23_2);
        s1.weight = d23_1 * inv;
        s2.weight = d23_2 * inv;
        *s0 = *s2;
        return 2;
    }
    let inv = 1.0 / (d123_1 + d123_2 + d123_3);
    s0.weight = d123_1 * inv;
    s1.weight = d123_2 * inv;
    s2.weight = d123_3 * inv;
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_keeps_first_extreme_vertex() {
        let v = Vertices::from_points(&[V2::ZERO, V2::new(2.0, 1.0), V2::new(2.0, 3.0)]);
        assert_eq!(support(&v, 3, V2::new(1.0, 0.0)), 1);
        assert_eq!(support(&v, 3, V2::new(0.0, 1.0)), 2);
        assert_eq!(support(&v, 3, V2::new(f32::NAN, 1.0)), 0);
    }

    #[test]
    fn separated_segment_and_point_have_ordered_witnesses() {
        let a = Vertices::from_points(&[V2::new(-1.0, 2.0), V2::new(3.0, 2.0)]);
        let b = Vertices::from_points(&[V2::ZERO]);
        let near = V2::new(0.0, 2.0);
        assert_eq!(distance(&a, 2, &b, 1), (near, V2::ZERO, 2.0));
        assert_eq!(distance(&b, 1, &a, 2), (V2::ZERO, near, 2.0));
    }

    #[test]
    fn interior_point_has_coincident_witnesses() {
        let triangle = Vertices::from_points(&[V2::new(-2.0, -1.0), V2::new(2.0, -1.0), V2::new(0.0, 1.0)]);
        let point = Vertices::from_points(&[V2::ZERO]);
        assert_eq!(distance(&triangle, 3, &point, 1), (V2::ZERO, V2::ZERO, 0.0));
    }
}
