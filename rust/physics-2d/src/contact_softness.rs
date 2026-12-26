use crate::math::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactSoftness {
    pub bias_rate: f32,
    pub mass_scale: f32,
    pub impulse_scale: f32,
}

impl ContactSoftness {
    pub const RIGID: Self = Self { bias_rate: 0.0, mass_scale: 1.0, impulse_scale: 0.0 };

    #[inline]
    pub fn new(hertz: f32, zeta: f32, h: f32) -> Self {
        if hertz == 0.0 {
            return Self::RIGID;
        }
        let omega = 2.0 * PI * hertz;
        let a1 = 2.0 * zeta + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self { bias_rate: omega / a1, mass_scale: a2 * a3, impulse_scale: a3 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_frequency_and_zero_step() {
        assert_eq!(ContactSoftness::new(-0.0, f32::NAN, 0.0), ContactSoftness::RIGID);
        let soft = ContactSoftness::new(1.0, 1.0, 0.0);
        assert_eq!(soft.bias_rate.to_bits(), 0x4049_0fda);
        assert_eq!((soft.mass_scale, soft.impulse_scale), (0.0, 1.0));
    }
}
