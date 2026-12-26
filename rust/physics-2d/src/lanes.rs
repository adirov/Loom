use crate::math::{max, min};
use std::array::from_fn;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

pub const LANES: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct I4(pub [i32; LANES]);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(16))]
pub struct F4(pub [f32; LANES]);

impl F4 {
    pub const ZERO: Self = Self::splat(0.0);
    pub const ONE: Self = Self::splat(1.0);

    #[inline]
    pub const fn splat(x: f32) -> Self {
        Self([x; LANES])
    }

    #[inline]
    pub fn min(self, rhs: Self) -> Self {
        Self(from_fn(|i| min(self.0[i], rhs.0[i])))
    }

    #[inline]
    pub fn max(self, rhs: Self) -> Self {
        Self(from_fn(|i| max(self.0[i], rhs.0[i])))
    }

    #[inline]
    pub fn clamp(self, lo: Self, hi: Self) -> Self {
        self.max(lo).min(hi)
    }
}

impl Add for F4 {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self(from_fn(|i| self.0[i] + rhs.0[i]))
    }
}

impl Sub for F4 {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(from_fn(|i| self.0[i] - rhs.0[i]))
    }
}

impl Neg for F4 {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        Self::ZERO - self
    }
}

impl Mul for F4 {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self(from_fn(|i| self.0[i] * rhs.0[i]))
    }
}

impl Div for F4 {
    type Output = Self;

    #[inline]
    fn div(self, rhs: Self) -> Self {
        Self(from_fn(|i| self.0[i] / rhs.0[i]))
    }
}

impl AddAssign for F4 {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl SubAssign for F4 {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

#[inline]
pub fn step(edge: F4, x: F4) -> F4 {
    F4(from_fn(|i| if x.0[i] < edge.0[i] { 0.0 } else { 1.0 }))
}

#[inline]
pub fn mad(a: F4, b: F4, c: F4) -> F4 {
    #[cfg(all(target_arch = "x86_64", not(target_feature = "fma")))]
    {
        let sum: [f64; LANES] = from_fn(|i| f64::from(a.0[i]) * f64::from(b.0[i]) + f64::from(c.0[i]));
        let low = sum.map(|x| (x * f64::from_bits(0x3fef_ffff_ffff_ffff)) as f32);
        let high = sum.map(|x| (x * f64::from_bits(0x3ff0_0000_0000_0001)) as f32);
        if low.map(f32::to_bits) == high.map(f32::to_bits) {
            return F4(high);
        }
    }
    F4(from_fn(|i| a.0[i].mul_add(b.0[i], c.0[i])))
}

#[inline]
pub fn nmad(a: F4, b: F4, c: F4) -> F4 {
    mad(-a, b, c)
}

#[inline]
pub fn transpose(rows: [F4; LANES]) -> [F4; LANES] {
    from_fn(|i| F4(from_fn(|j| rows[j].0[i])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpose_preserves_flag_bits() {
        assert_eq!(size_of::<F4>(), 16);
        assert_eq!(align_of::<F4>(), 16);
        assert_eq!(align_of::<I4>(), 16);
        let rows = from_fn(|i| F4([i as f32, 2.0, -1.0, f32::from_bits(0x7fc0_0000 | i as u32)]));
        let cols = transpose(rows);
        assert_eq!(cols[0], F4([0.0, 1.0, 2.0, 3.0]));
        assert_eq!(transpose(cols)[3].0[3].to_bits(), 0x7fc0_0003);
    }

    #[test]
    fn product_rounds_once() {
        let a = F4::splat(1.0 + f32::EPSILON);
        let b = F4::splat(1.0 - f32::EPSILON);
        assert_eq!(a * b, F4::ONE);
        let residual = F4::splat(f32::EPSILON * f32::EPSILON);
        assert_eq!(mad(a, b, -F4::ONE), -residual);
        assert_eq!(nmad(a, b, F4::ONE), residual);
    }

    #[test]
    fn simd_negation_subtracts_from_positive_zero() {
        let a = F4([0.0, -0.0, 1.0, -1.0]);
        assert_eq!((-a).0.map(f32::to_bits), [0, 0, 0xbf80_0000, 0x3f80_0000]);
    }

    #[test]
    fn step_takes_the_upper_branch_on_ties_and_nan() {
        assert_eq!(step(F4::ZERO, F4([-0.0, -1.0, f32::NAN, 2.0])), F4([1.0, 0.0, 1.0, 1.0]));
    }
}
