use std::ops::{Add, Div, Mul, Sub};
use std::sync::LazyLock;

pub(crate) fn unit(v: u8) -> f32 {
    let x = v as f32;
    x * (1. / 256.) + x * (1. / 65280.)
}

const fn table(weight: f32) -> [f32; 256] {
    let mut result = [0.; 256];
    let mut i = 0;
    while i < 256 {
        result[i] = i as f32 / 255. * weight;
        i += 1;
    }
    result
}

pub(crate) static UNIT: [f32; 256] = table(1.);
static R: [f32; 256] = table(0.2126);
static G: [f32; 256] = table(0.7152);
static B: [f32; 256] = table(0.0722);

pub(crate) fn luma([r, g, b, _]: [u8; 4]) -> f32 {
    R[r as usize] + G[g as usize] + B[b as usize]
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub(crate) struct Rgb(pub f32, pub f32, pub f32);

impl Add for Rgb {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for Rgb {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl Mul<f32> for Rgb {
    type Output = Self;
    fn mul(self, t: f32) -> Self {
        Self(self.0 * t, self.1 * t, self.2 * t)
    }
}
impl Div<f32> for Rgb {
    type Output = Self;
    fn div(self, t: f32) -> Self {
        Self(self.0 / t, self.1 / t, self.2 / t)
    }
}

pub(crate) fn linear_channel(x: f32) -> f32 {
    if x > 0. { x.powf(2.2) } else { 0. }
}

impl Rgb {
    pub const ZERO: Self = Self(0., 0., 0.);

    pub fn packed(word: u32) -> Self {
        let [r, g, b, _] = word.to_le_bytes();
        Self(UNIT[r as usize], UNIT[g as usize], UNIT[b as usize])
    }
    pub fn mix(self, other: Self, t: f32) -> Self {
        self + (other - self) * t
    }
    pub fn chroma(self, scale: f32) -> Self {
        Self(self.0, self.1 * scale, self.2 * scale)
    }

    pub fn linear(self) -> Self {
        let r = linear_channel(self.0);
        if self.0 == self.1 && self.1 == self.2 {
            Self(r, r, r)
        } else {
            Self(r, linear_channel(self.1), linear_channel(self.2))
        }
    }

    pub fn lab(self) -> Self {
        let Self(r, g, b) = self;
        if self == Self::ZERO {
            return self;
        }
        let l = cube_root(0.41222146 * r + 0.53633255 * g + 0.051445995 * b);
        let m = cube_root(0.2119035 * r + 0.6806995 * g + 0.10739696 * b);
        let s = cube_root(0.08830246 * r + 0.28171885 * g + 0.6299787 * b);
        Self(
            0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
            1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
            0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
        )
    }
    pub fn lab_to_linear(self) -> Self {
        let Self(x, y, z) = self;
        let l = x + 0.39633778 * y + 0.21580376 * z;
        let m = x - 0.105561346 * y - 0.06385417 * z;
        let s = x - 0.08948418 * y - 1.2914855 * z;
        let (l, m, s) = (l * l * l, m * m * m, s * s * s);
        Self(
            (4.0767417 * l - 3.3077116 * m + 0.23096994 * s).max(0.),
            (-1.268438 * l + 2.6097574 * m - 0.34131938 * s).max(0.),
            (-0.0041960863 * l - 0.7034186 * m + 1.7076147 * s).max(0.),
        )
    }
    pub fn shifted(self, strength: f32) -> Self {
        use std::f32::consts::{PI, TAU};
        let t = ((self.0 - 0.5) * 2.4).clamp(-1., 1.);
        if strength.is_nan() || strength <= 0. || t == 0. {
            return self;
        }
        let own = (self.1 * self.1 + self.2 * self.2).sqrt();
        let gray = (1. - own * 500.).max(0.);
        let chroma = own + t.abs() * strength * 0.025;
        let mut hue = self.2.atan2(self.1);
        let mut delta = (if t > 0. { 1.4835 } else { 4.6251 }) - hue;
        delta -= TAU * ((delta + PI) / TAU).floor();
        hue += delta * gray.max(t.abs() * strength * 0.55);
        Self(self.0, chroma * hue.cos(), chroma * hue.sin())
    }
}

fn cube_root(x: f32) -> f32 {
    if x == 0. || !x.is_finite() {
        return x;
    }
    let v = f64::from(x.abs());
    let mut root = f64::from_bits(v.to_bits() / 3 + (682 << 52) - (1 << 47));
    for _ in 0..2 {
        let cube = root * root * root;
        root *= (cube + v + v) / (cube + cube + v);
    }
    (root as f32).copysign(x)
}

pub(crate) fn byte(x: f32) -> u8 {
    if x > 0. { (x.min(1.) * 255. + 8388608.).to_bits() as u8 } else { 0 }
}

const FIRST: u32 = 96 << 23;

#[derive(Clone, Copy)]
struct Bucket {
    value: u8,
    last: u16,
}

pub(crate) struct Display {
    buckets: Box<[Bucket; 4096]>,
}

pub(crate) static DISPLAY: LazyLock<Display> = LazyLock::new(|| {
    let encode = |x: f32| byte(x.powf(1. / 2.2));
    let thresholds: [u32; 255] = std::array::from_fn(|k| {
        let (mut lo, mut hi) = (0, 1f32.to_bits());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if encode(f32::from_bits(mid)) > k as u8 { hi = mid } else { lo = mid + 1 }
        }
        lo
    });
    let mut value = 0;
    let buckets = (0..4096).map(|i| {
        let start = FIRST + ((i as u32) << 16);
        while value < 255 && thresholds[value] <= start {
            value += 1;
        }
        let end = start | 0xffff;
        let last = thresholds.get(value).map_or(end, |&next| (next - 1).min(end));
        Bucket { value: value as u8, last: last as u16 }
    }).collect::<Vec<_>>().try_into().unwrap_or_else(|_| unreachable!());
    Display { buckets }
});

pub fn display_byte(x: f32) -> u8 {
    DISPLAY.lookup(x)
}

impl Display {
    fn lookup(&self, x: f32) -> u8 {
        let bits = x.max(f32::from_bits(FIRST)).min(1.).to_bits();
        let b = self.buckets[((bits >> 16) & 4095) as usize];
        b.value + u8::from(bits as u16 > b.last)
    }
    pub fn rgb(&self, c: Rgb) -> [u8; 3] {
        [self.lookup(c.0), self.lookup(c.1), self.lookup(c.2)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_neutral_gray_takes_the_hue_of_its_lightness() {
        for (lightness, target) in [(0.2, 4.6251f32), (0.8, 1.4835f32)] {
            for [a, b] in [[0., 0.], [1e-7, 0.], [0., -1e-7], [-1e-7, 1e-7]] {
                let Rgb(light, a, b) = Rgb(lightness, a, b).shifted(1.);
                assert_eq!(light, lightness);
                let chroma = a.hypot(b);
                assert!((a / chroma - target.cos()).abs() < 0.0004);
                assert!((b / chroma - target.sin()).abs() < 0.0004);
            }
        }
    }

    #[test]
    fn cube_root_is_the_nearest_number_on_every_system() {
        for x in (1..f32::INFINITY.to_bits()).step_by(997).map(f32::from_bits) {
            let nearest = f64::from(x).cbrt() as f32;
            assert_eq!(cube_root(x), nearest, "{x:e}");
            assert_eq!(cube_root(-x), -nearest, "{x:e}");
        }
        for x in [0., -0., f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(cube_root(x).to_bits(), x.to_bits());
        }
        assert!(cube_root(f32::NAN).is_nan());
    }

    #[test]
    fn display_matches_both_sides_of_every_transition() {
        for (i, b) in DISPLAY.buckets.iter().enumerate() {
            let start = FIRST + ((i as u32) << 16);
            if start > 1f32.to_bits() {
                break;
            }
            for bits in [start, start | b.last as u32, (start | b.last as u32) + 1, start | 0xffff] {
                let x = f32::from_bits(bits);
                assert_eq!(DISPLAY.lookup(x), byte(x.powf(1. / 2.2)), "{x:e}");
            }
        }
    }

    #[test]
    fn display_matches_gamma_at_every_bucket_boundary() {
        assert_eq!(DISPLAY.lookup(f32::NAN), 0);
        assert_eq!(byte(f32::from_bits(0x7fc00081)), 0);
        for i in 0..=4096 {
            let x = i as f32 / 4096.;
            for v in [x.next_down(), x, x.next_up()] {
                assert_eq!(DISPLAY.lookup(v), byte(v.max(0.).powf(1. / 2.2)));
            }
        }
    }
}
