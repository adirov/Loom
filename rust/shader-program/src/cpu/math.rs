use super::*;
use crate::{Binary as B, Intrinsic as I, Scalar as S, Unary as U};

#[derive(Clone, Copy, Debug)]
pub(super) enum Kernel {
    Copy,
    RemainderMask(u32),
    Unary(U, S),
    Binary(B, S),
    Convert(S, S),
    Intrinsic(I, S),
    Slope(I),
    Select,
}

#[inline]
fn least(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}
#[inline]
fn most(a: f32, b: f32) -> f32 {
    if b >= a { b } else { a }
}
#[inline]
fn clamp(a: f32, b: f32, c: f32) -> f32 {
    least(most(a, b), c)
}
#[inline]
fn flag(b: bool) -> f32 {
    b as u8 as f32
}
#[inline]
fn signed(x: f32) -> i32 {
    x.to_bits() as i32
}
#[inline]
fn bits(x: i32) -> f32 {
    f32::from_bits(x as u32)
}

#[inline(always)]
pub(super) fn floor(x: f32) -> f32 {
    if cfg!(target_arch = "aarch64") {
        return x.floor();
    }
    const WHOLE: f32 = 8388608.;
    let near = ((x.abs() + WHOLE) - WHOLE).copysign(x);
    let down = near - if near > x { 1. } else { 0. };
    if x.abs() < WHOLE { down } else { x }
}

#[inline]
fn first_nan(x: f32, value: f32) -> f32 {
    if x.is_nan() { f32::from_bits(x.to_bits() | 0x400000) } else { value }
}

impl Kernel {
    pub(super) fn active_only(self) -> bool {
        use I::*;
        matches!(
            self,
            Self::Convert(S::Float, S::Int | S::Uint)
                | Self::Convert(S::Uint, S::Float)
                | Self::RemainderMask(_)
                | Self::Binary(B::Divide | B::Remainder, S::Int | S::Uint)
                | Self::Intrinsic(
                    Exp | Exp2 | Log | Log2 | Sin | Cos | Tan | Asin | Acos | Atan | Sinh | Cosh | Tanh | Pow | Atan2,
                    _
                )
        )
    }

    pub(super) fn masked<const N: usize>(self, r: &mut [Lanes<N>], dst: usize, [a, b, c]: [usize; 3], active: u32) {
        match self {
            Self::Select => {
                let taken = flags(r[a]) & active;
                if taken == 0 || taken == active {
                    r[dst] = r[if taken == 0 { c } else { b }]
                }
            }
            Self::Binary(B::And, _) if flags(r[a]) & active == 0 => r[dst] = [0.; N],
            Self::Binary(B::Or, _) if flags(r[a]) & active == active => r[dst] = [1.; N],
            _ if self.active_only() => {
                for (i, v) in r[dst].iter_mut().enumerate() {
                    if active & (1 << i) == 0 {
                        *v = 0.;
                    }
                }
            }
            _ => {}
        }
    }

    #[inline(always)]
    pub(super) fn run<const N: usize>(self, r: &mut [Lanes<N>], dst: usize, [a, b, c]: [usize; 3]) {
        use Kernel::*;
        macro_rules! one {
            ($f:expr) => {{
                let x = r[a];
                r[dst] = std::array::from_fn(|i| ($f)(x[i]));
            }};
        }
        macro_rules! two {
            ($f:expr) => {{
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| ($f)(x[i], y[i]));
            }};
        }
        macro_rules! three {
            ($f:expr) => {{
                let (x, y, z) = (r[a], r[b], r[c]);
                r[dst] = std::array::from_fn(|i| ($f)(x[i], y[i], z[i]));
            }};
        }
        macro_rules! int {
            ($f:expr) => {
                two!(|x, y| bits(($f)(signed(x), signed(y))))
            };
        }
        macro_rules! uint {
            ($f:expr) => {
                two!(|x: f32, y: f32| f32::from_bits(($f)(x.to_bits(), y.to_bits())))
            };
        }
        macro_rules! cmp {($op:tt,$s:ident)=>{match $s{
            S::Int=>two!(|x,y|flag(signed(x) $op signed(y))),
            S::Uint=>two!(|x:f32,y:f32|flag(x.to_bits() $op y.to_bits())),
            _=>two!(|x,y|flag(x $op y))
        }}}
        match self {
            Copy => r[dst] = r[a],
            Slope(k) => {
                let (x, half) = (r[a], N / 2);
                r[dst] = std::array::from_fn(|i| {
                    let across = x[i | 1] - x[i & !1];
                    let down = x[i % half + half] - x[i % half];
                    match k {
                        I::Dfdx => across,
                        I::Dfdy => down,
                        _ => across.abs() + down.abs(),
                    }
                });
            }
            Select => three!(|x, y, z| if x != 0. { y } else { z }),
            Unary(U::Negate, S::Float) => one!(|x: f32| -x),
            Unary(U::Negate, _) => one!(|x| bits(signed(x).wrapping_neg())),
            Unary(U::Not, _) => one!(|x| flag(x == 0.)),
            Unary(U::BitNot, _) => one!(|x| bits(!signed(x))),
            Convert(S::Float, S::Int) => one!(|x: f32| bits(if x > 2147483520. { 2147483520 } else { x as i32 })),
            Convert(S::Float, S::Uint) => {
                one!(|x: f32| f32::from_bits(if x > 4294967040. { 4294967040 } else { x as u32 }))
            }
            Convert(S::Int, S::Float) => one!(|x| signed(x) as f32),
            Convert(S::Uint, S::Float) => one!(|x: f32| x.to_bits() as f32),
            Convert(_, _) => r[dst] = r[a],
            Binary(B::Add, S::Float) => two!(|x, y| first_nan(x, x + y)),
            Binary(B::Subtract, S::Float) => two!(|x, y| x - y),
            Binary(B::Multiply, S::Float) => two!(|x, y| first_nan(x, x * y)),
            Binary(B::Divide, S::Float) => two!(|x, y| x / y),
            Binary(B::Add, _) => int!(i32::wrapping_add),
            Binary(B::Subtract, _) => int!(i32::wrapping_sub),
            Binary(B::Multiply, _) => int!(i32::wrapping_mul),
            Binary(B::Divide, S::Int) => int!(|x: i32, y| x.checked_div(y).unwrap_or(x)),
            Binary(B::Divide, _) => uint!(|x: u32, y| x.checked_div(y).unwrap_or(x)),
            RemainderMask(mask) => one!(|x: f32| {
                let sign = (signed(x) >> 31) as u32 & mask;
                f32::from_bits(((x.to_bits().wrapping_add(sign)) & mask).wrapping_sub(sign))
            }),
            Binary(B::Remainder, S::Int) => int!(|x: i32, y| x.checked_rem(y).unwrap_or(0)),
            Binary(B::Remainder, _) => uint!(|x: u32, y| x.checked_rem(y).unwrap_or(0)),
            Binary(B::Less, s) => cmp!(<,s),
            Binary(B::LessEqual, s) => cmp!(<=,s),
            Binary(B::Greater, s) => cmp!(>,s),
            Binary(B::GreaterEqual, s) => cmp!(>=,s),
            Binary(B::Equal, s) => cmp!(==,s),
            Binary(B::NotEqual, s) => cmp!(!=,s),
            Binary(B::And, _) => two!(|x, y| flag(x != 0. && y != 0.)),
            Binary(B::Or, _) => two!(|x, y| flag(x != 0. || y != 0.)),
            Binary(B::BitAnd, _) => int!(|x, y| x & y),
            Binary(B::BitOr, _) => int!(|x, y| x | y),
            Binary(B::BitXor, _) => int!(|x, y| x ^ y),
            Binary(B::ShiftLeft, _) => uint!(u32::wrapping_shl),
            Binary(B::ShiftRight, S::Int) => int!(|x: i32, y| x.wrapping_shr(y as u32)),
            Binary(B::ShiftRight, _) => uint!(u32::wrapping_shr),
            Intrinsic(k, s) => match (k, s) {
                (I::Abs, S::Int) => one!(|x| bits(signed(x).wrapping_abs())),
                (I::Abs, S::Uint) => r[dst] = r[a],
                (I::Abs, _) => one!(f32::abs),
                (I::Min, S::Int) => int!(i32::min),
                (I::Min, S::Uint) => uint!(u32::min),
                (I::Min, _) => two!(least),
                (I::Max, S::Int) => int!(i32::max),
                (I::Max, S::Uint) => uint!(u32::max),
                (I::Max, _) => two!(most),
                (I::Clamp, S::Int) => three!(|x, y, z| bits(signed(x).max(signed(y)).min(signed(z)))),
                (I::Clamp, S::Uint) => {
                    three!(|x: f32, y: f32, z: f32| f32::from_bits(x.to_bits().max(y.to_bits()).min(z.to_bits())))
                }
                (I::Clamp, _) => three!(clamp),
                (I::Sign, _) => one!(|x| if x > 0. {
                    1.
                } else if x < 0. {
                    -1.
                } else {
                    0.
                }),
                (I::Floor, _) => one!(floor),
                (I::Ceil, _) => one!(f32::ceil),
                (I::Round, _) => one!(f32::round),
                (I::Trunc, _) => one!(f32::trunc),
                (I::Fract, _) => one!(|x: f32| x - floor(x)),
                (I::Sqrt, _) => one!(f32::sqrt),
                (I::Rsqrt, _) => one!(|x: f32| 1. / x.sqrt()),
                (I::Exp, _) => one!(f32::exp),
                (I::Exp2, _) => one!(f32::exp2),
                (I::Log, _) => one!(f32::ln),
                (I::Log2, _) => one!(f32::log2),
                (I::Sin, _) => one!(f32::sin),
                (I::Cos, _) => one!(f32::cos),
                (I::Tan, _) => one!(f32::tan),
                (I::Asin, _) => one!(f32::asin),
                (I::Acos, _) => one!(f32::acos),
                (I::Atan, _) => one!(f32::atan),
                (I::Sinh, _) => one!(f32::sinh),
                (I::Cosh, _) => one!(f32::cosh),
                (I::Tanh, _) => one!(f32::tanh),
                (I::Saturate, _) => one!(|x| clamp(x, 0., 1.)),
                (I::Radians, _) => one!(|x| x * 0.017453292),
                (I::Degrees, _) => one!(|x| x * 57.29578),
                (I::Fwidth | I::Dfdx | I::Dfdy, _) => r[dst] = [0.; N],
                (I::Pow, _) => two!(f32::powf),
                (I::Atan2, _) => two!(f32::atan2),
                (I::Fmod, _) => two!(|x: f32, y: f32| x - y * (x / y).trunc()),
                (I::Mod, _) => two!(|x: f32, y: f32| x - y * floor(x / y)),
                (I::Step, _) => two!(|x, y| if y < x { 0. } else { 1. }),
                (I::Mix, _) => three!(|x, y, z| x + (y - x) * z),
                (I::Fma, _) => three!(|x, y, z| x * y + z),
                (I::Smoothstep, _) => three!(|x, y, z| {
                    let t = clamp((z - x) / (y - x), 0., 1.);
                    t * t * (3. - 2. * t)
                }),
                _ => {}
            },
        }
    }
}

pub(super) fn product<const N: usize>(
    r: &mut [Lanes<N>],
    dst: usize,
    a: usize,
    b: usize,
    size: usize,
    rows: usize,
    cols: usize,
) {
    for col in 0..cols {
        for row in 0..rows {
            let mut sum = [0.; N];
            for k in 0..size {
                let x = r[a + k * rows + row];
                let y = r[b + col * size + k];
                for i in 0..N {
                    sum[i] += x[i] * y[i]
                }
            }
            r[dst + col * rows + row] = sum;
        }
    }
}

pub(super) fn geometry<const N: usize>(r: &mut [Lanes<N>], dst: usize, k: I, [a, b, c]: [usize; 3], n: usize) {
    if k == I::Transpose {
        for col in 0..n {
            for row in 0..n {
                r[dst + row * n + col] = r[a + col * n + row]
            }
        }
        return;
    }
    if k == I::Determinant {
        r[dst] = std::array::from_fn(|lane| determinant(|i| r[a + i][lane], n));
        return;
    }
    if k == I::Cross {
        for j in 0..3 {
            let x = (j + 1) % 3;
            let y = (j + 2) % 3;
            r[dst + j] = std::array::from_fn(|i| r[a + x][i] * r[b + y][i] - r[a + y][i] * r[b + x][i]);
        }
        return;
    }
    let mut dot = [0.; N];
    let (x, y) = match k {
        I::Length | I::Normalize => (a, a),
        I::Reflect | I::Refract => (b, a),
        I::Faceforward => (c, b),
        _ => (a, b),
    };
    for j in 0..n {
        let x = r[x + j];
        let y = r[y + j];
        for i in 0..N {
            let product = if k == I::Distance {
                let d = x[i] - y[i];
                d * d
            } else {
                x[i] * y[i]
            };
            dot[i] += product;
        }
    }
    match k {
        I::Length | I::Distance => r[dst] = dot.map(f32::sqrt),
        I::Dot => r[dst] = dot,
        I::Refract => {
            for (i, &d) in dot.iter().enumerate() {
                let eta = r[c][i];
                let kk = 1. - eta * eta * (1. - d * d);
                for j in 0..n {
                    r[dst + j][i] = if kk < 0. { 0. } else { eta * r[a + j][i] - (eta * d + kk.sqrt()) * r[b + j][i] }
                }
            }
        }
        I::Reflect => {
            for j in 0..n {
                r[dst + j] = std::array::from_fn(|i| r[a + j][i] - (2. * dot[i]) * r[b + j][i])
            }
        }
        _ => {
            let scale =
                if k == I::Normalize { dot.map(|x| 1. / x.sqrt()) } else { dot.map(|x| if x < 0. { 1. } else { -1. }) };
            for j in 0..n {
                r[dst + j] = std::array::from_fn(|i| r[a + j][i] * scale[i])
            }
        }
    }
}

fn determinant(v: impl Fn(usize) -> f32, n: usize) -> f32 {
    let minor = |p, x, y, z| {
        let q = p + n;
        let r = q + n;
        let one = v(q + y) * v(r + z) - v(r + y) * v(q + z);
        let two = v(p + y) * v(r + z) - v(r + y) * v(p + z);
        let three = v(p + y) * v(q + z) - v(q + y) * v(p + z);
        v(p + x) * one - v(q + x) * two + v(r + x) * three
    };
    match n {
        2 => v(0) * v(3) - v(2) * v(1),
        3 => minor(0, 0, 1, 2),
        _ => {
            0. + v(0) * minor(4, 1, 2, 3)
                + -v(1) * minor(4, 0, 2, 3)
                + v(2) * minor(4, 0, 1, 3)
                + -v(3) * minor(4, 0, 1, 2)
        }
    }
}
