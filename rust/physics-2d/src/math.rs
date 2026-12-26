use std::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Sub, SubAssign};

pub const PI: f32 = f32::from_bits(0x4049_0fda);

#[inline]
pub fn min(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

#[inline]
pub fn max(a: f32, b: f32) -> f32 {
    if a <= b { b } else { a }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(8))]
pub struct V2 {
    pub x: f32,
    pub y: f32,
}

impl V2 {
    pub const ZERO: Self = Self::new(0.0, 0.0);

    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub const fn splat(value: f32) -> Self {
        Self::new(value, value)
    }
}

impl Add for V2 {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for V2 {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Neg for V2 {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        Self::ZERO - self
    }
}

impl Mul<f32> for V2 {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Mul<V2> for f32 {
    type Output = V2;

    #[inline]
    fn mul(self, rhs: V2) -> V2 {
        V2::new(self * rhs.x, self * rhs.y)
    }
}

impl Div<f32> for V2 {
    type Output = Self;

    #[inline]
    fn div(self, rhs: f32) -> Self {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

impl AddAssign for V2 {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl SubAssign for V2 {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl MulAssign<f32> for V2 {
    #[inline]
    fn mul_assign(&mut self, rhs: f32) {
        *self = *self * rhs;
    }
}

impl DivAssign<f32> for V2 {
    #[inline]
    fn div_assign(&mut self, rhs: f32) {
        *self = *self / rhs;
    }
}

#[inline]
pub fn vmin(a: V2, b: V2) -> V2 {
    V2::new(min(a.x, b.x), min(a.y, b.y))
}

#[inline]
pub fn vmax(a: V2, b: V2) -> V2 {
    V2::new(max(a.x, b.x), max(a.y, b.y))
}

#[inline]
pub fn dot(a: V2, b: V2) -> f32 {
    a.x * b.x + a.y * b.y
}

#[inline]
pub fn cross(a: V2, b: V2) -> f32 {
    a.x * b.y - a.y * b.x
}

#[inline]
pub fn cross_sv(s: f32, v: V2) -> V2 {
    V2::new(-s * v.y, s * v.x)
}

#[inline]
pub fn cross_vs(v: V2, s: f32) -> V2 {
    V2::new(s * v.y, -s * v.x)
}

#[inline]
pub fn length_squared(v: V2) -> f32 {
    dot(v, v)
}

#[inline]
pub fn length(v: V2) -> f32 {
    length_squared(v).sqrt()
}

#[inline]
pub fn left_perp(v: V2) -> V2 {
    V2::new(-v.y, v.x)
}

#[inline]
pub fn right_perp(v: V2) -> V2 {
    V2::new(v.y, -v.x)
}

#[inline]
pub fn normalize(v: V2) -> V2 {
    let len = length(v);
    if len < 1e-12 { V2::ZERO } else { v / len }
}

#[inline]
pub fn rotate(q: V2, v: V2) -> V2 {
    V2::new(q.x * v.x - q.y * v.y, q.y * v.x + q.x * v.y)
}

#[inline]
pub fn inv_rotate(q: V2, v: V2) -> V2 {
    V2::new(q.x * v.x + q.y * v.y, -q.y * v.x + q.x * v.y)
}

pub use rotate as mul_rot;

#[inline]
pub fn inv_mul_rot(q: V2, r: V2) -> V2 {
    V2::new(q.x * r.x + q.y * r.y, q.x * r.y - q.y * r.x)
}

#[inline]
pub fn rotation(angle: f32) -> V2 {
    V2::new(angle.cos(), angle.sin())
}

#[inline]
pub fn angle(q: V2) -> f32 {
    q.y.atan2(q.x)
}

#[inline]
pub fn integrate_rotation(q: V2, a: f32) -> V2 {
    let q2 = V2::new(q.x - a * q.y, q.y + a * q.x);
    let m = length(q2);
    if m > 0.0 { q2 / m } else { V2::new(1.0, 0.0) }
}

#[inline]
pub fn relative_angle(b: V2, a: V2) -> f32 {
    let s = b.y * a.x - b.x * a.y;
    let c = b.x * a.x + b.y * a.y;
    s.atan2(c)
}

#[inline]
pub fn nlerp_rotation(a: V2, b: V2, t: f32) -> V2 {
    normalize(a + (b - a) * t)
}

#[inline]
pub fn even_rotation(a: V2, b: V2, t: f32) -> V2 {
    mul_rot(a, rotation(relative_angle(b, a) * t))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub p: V2,
    pub q: V2,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self { p: V2::ZERO, q: V2::new(1.0, 0.0) };

    #[inline]
    pub fn angle(self) -> f32 {
        angle(self.q)
    }

    #[inline]
    pub fn apply(self, v: V2) -> V2 {
        self.p + rotate(self.q, v)
    }

    #[inline]
    pub fn inv_apply(self, v: V2) -> V2 {
        inv_rotate(self.q, v - self.p)
    }
}

#[inline]
pub fn inv_mul_transforms(a: Transform, b: Transform) -> Transform {
    Transform { p: inv_rotate(a.q, b.p - a.p), q: inv_mul_rot(a.q, b.q) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aabb {
    pub lower: V2,
    pub upper: V2,
}

impl Aabb {
    #[inline]
    pub fn overlaps(self, b: Self) -> bool {
        !(b.lower.x > self.upper.x || b.lower.y > self.upper.y || self.lower.x > b.upper.x || self.lower.y > b.upper.y)
    }

    #[inline]
    pub fn contains(self, b: Self) -> bool {
        self.lower.x <= b.lower.x && self.lower.y <= b.lower.y && b.upper.x <= self.upper.x && b.upper.y <= self.upper.y
    }

    #[inline]
    pub fn union(self, b: Self) -> Self {
        Self { lower: vmin(self.lower, b.lower), upper: vmax(self.upper, b.upper) }
    }

    #[inline]
    pub fn cost(self) -> f32 {
        2.0 * ((self.upper.x - self.lower.x) + (self.upper.y - self.lower.y))
    }

    #[inline]
    pub fn inflated(self, margin: f32) -> Self {
        Self { lower: self.lower - V2::splat(margin), upper: self.upper + V2::splat(margin) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_extrema_preserve_swift_ties() {
        assert_eq!(min(-0.0, 0.0).to_bits(), (-0.0f32).to_bits());
        assert_eq!(max(-0.0, 0.0).to_bits(), 0);
        assert_eq!(min(1.0, f32::NAN), 1.0);
        assert_eq!(max(1.0, f32::NAN), 1.0);
        assert!(min(f32::NAN, 1.0).is_nan());
        assert!(max(f32::NAN, 1.0).is_nan());
    }

    #[test]
    fn degenerate_rotations_have_distinct_fallbacks() {
        assert_eq!(normalize(V2::new(1e-14, 0.0)), V2::ZERO);
        assert_eq!(integrate_rotation(V2::ZERO, 0.0), Transform::IDENTITY.q);
        assert_eq!(nlerp_rotation(V2::new(1.0, 0.0), V2::new(-1.0, 0.0), 0.5), V2::ZERO);
        assert_eq!(rotation(-0.0).y.to_bits(), 0x8000_0000);
    }

    #[test]
    fn relative_transform_preserves_local_coordinates() {
        let a = Transform { p: V2::new(5.0, 9.0), q: V2::new(0.0, 1.0) };
        let b = Transform { p: V2::new(3.0, 1.0), q: V2::new(-1.0, 0.0) };
        let v = V2::new(10.0, -2.0);
        assert_eq!(a.inv_apply(a.apply(v)), v);
        assert_eq!(inv_mul_transforms(a, b).apply(v), a.inv_apply(b.apply(v)));
        assert_eq!(cross_sv(3.0, v), -cross_vs(v, 3.0));
    }

    #[test]
    fn touching_and_unordered_boxes() {
        let a = Aabb { lower: V2::ZERO, upper: V2::splat(2.0) };
        let b = Aabb { lower: a.upper, upper: V2::splat(3.0) };
        assert!(a.overlaps(b));
        assert!(!a.contains(b));
        assert!(a.inflated(1.0).contains(b));
        assert_eq!(a.union(b).cost(), 12.0);
        let nan = Aabb { lower: V2::splat(f32::NAN), upper: b.upper };
        assert!(a.overlaps(nan));
        assert!(!a.inflated(2.0).contains(nan));
    }
}
