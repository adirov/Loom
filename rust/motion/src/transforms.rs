use crate::number::{max, min};
use crate::{Point, Rect, Size};

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Affine(pub [f64; 6]);
impl Affine {
    pub const IDENTITY: Self = Self([1., 0., 0., 1., 0., 0.]);
    #[inline]
    pub fn rotation(angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        Self([c, s, -s, c, 0., 0.])
    }
    pub fn apply(self, p: Point) -> Point {
        let [a, b, c, d, x, y] = self.0;
        Point { x: a * p.x + c * p.y + x, y: b * p.x + d * p.y + y }
    }
    pub fn size(self, s: Size) -> Size {
        let [a, b, c, d, _, _] = self.0;
        Size { width: a * s.width + c * s.height, height: b * s.width + d * s.height }
    }
    pub fn rect(self, r: Rect) -> Rect {
        if self == Self::IDENTITY || r.is_null() {
            return r;
        }
        let Point { x, y } = r.origin;
        let Size { width: w, height: h } = r.size;
        bounds(
            [Point { x, y }, Point { x: x + w, y }, Point { x, y: y + h }, Point { x: x + w, y: y + h }]
                .map(|p| self.apply(p)),
        )
    }
    #[inline]
    pub fn concat(self, t: Self) -> Self {
        let [a, b, c, d, x, y] = self.0;
        let [e, f, g, h, u, v] = t.0;
        Self([a * e + b * g, a * f + b * h, c * e + d * g, c * f + d * h, x * e + y * g + u, x * f + y * h + v])
    }
    #[inline]
    pub fn translated(self, x: f64, y: f64) -> Self {
        Self([1., 0., 0., 1., x, y]).concat(self)
    }
    pub fn scaled(self, x: f64, y: f64) -> Self {
        Self([x, 0., 0., y, 0., 0.]).concat(self)
    }
    pub fn rotated(self, angle: f64) -> Self {
        Self::rotation(angle).concat(self)
    }
    pub fn inverted(self) -> Self {
        let [a, b, c, d, x, y] = self.0;
        let det = a * d - b * c;
        if !det.is_normal() {
            let largest = [b, c, d].into_iter().fold(a.abs(), |v, n| max(v, n.abs()));
            if !largest.is_finite() || largest == 0. {
                return self;
            }
            let bits = largest.to_bits();
            let scale = f64::from_bits(if largest.is_normal() {
                bits & (0x7ff << 52)
            } else {
                1 << (63 - bits.leading_zeros())
            });
            let [a, b, c, d] = [a, b, c, d].map(|v| v / scale);
            let det = a * d - b * c;
            if det == 0. || !det.is_finite() {
                return self;
            }
            let [ia, ib, ic, id] = [d, -b, -c, a].map(|v| v / det / scale);
            return Self([ia, ib, ic, id, -(ia * x + ic * y), -(ib * x + id * y)]);
        }
        let [ia, ib, ic, id] = [d, -b, -c, a].map(|v| v / det);
        let offset = |n: f64, i: f64, j: f64| {
            if !n.is_finite() && x.is_finite() && y.is_finite() {
                let r = -(i * x + j * y);
                if r.is_finite() {
                    return r;
                }
            }
            n / det
        };
        Self([ia, ib, ic, id, offset(c * y - d * x, ia, ic), offset(b * x - a * y, ib, id)])
    }
}
pub fn bounds([a, b, c, d]: [Point; 4]) -> Rect {
    let mut lo = a;
    let mut hi = a;
    for p in [b, c, d] {
        lo.x = min(lo.x, p.x);
        lo.y = min(lo.y, p.y);
        hi.x = max(hi.x, p.x);
        hi.y = max(hi.y, p.y)
    }
    Rect::new(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y)
}
impl Rect {
    pub const NULL: Self = Self::new(f64::INFINITY, f64::INFINITY, 0., 0.);
    pub fn empty(self) -> bool {
        self.is_null() || self.size.width == 0. || self.size.height == 0.
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.min_x() && p.x < self.max_x() && p.y >= self.min_y() && p.y < self.max_y()
    }
    pub fn inset(self, x: f64, y: f64) -> Self {
        if !self.is_null() && self.width() >= 2. * x && self.height() >= 2. * y {
            Self::new(self.min_x() + x, self.min_y() + y, self.width() - 2. * x, self.height() - 2. * y)
        } else {
            Self::NULL
        }
    }
    pub fn offset(self, x: f64, y: f64) -> Self {
        Self::new(self.origin.x + x, self.origin.y + y, self.size.width, self.size.height)
    }
    pub fn box_of(self, place: impl Fn(Point) -> Point) -> Self {
        if self.is_null() {
            return self;
        }
        let (x, y, r, b) = (self.min_x(), self.min_y(), self.max_x(), self.max_y());
        bounds([Point { x, y }, Point { x, y: b }, Point { x: r, y }, Point { x: r, y: b }].map(place))
    }
}
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Matrix(pub [f64; 16]);
impl Matrix {
    pub const IDENTITY: Self = Self([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]);
    pub fn affine(Affine([a, b, c, d, x, y]): Affine) -> Self {
        Self([a, b, 0., 0., c, d, 0., 0., 0., 0., 1., 0., x, y, 0., 1.])
    }
    #[inline]
    pub fn rotation(angle: f64, axis: [f64; 3]) -> Self {
        let scale = axis.into_iter().map(f64::abs).fold(0., max);
        if scale == 0. || !axis.into_iter().all(f64::is_finite) {
            return Self::IDENTITY;
        }
        let unit = axis.map(|v| v / scale);
        let [x, y, z] = unit;
        let length = (x * x + y * y + z * z).sqrt();
        let [x, y, z] = unit.map(|v| v / length);
        let (s, c) = angle.sin_cos();
        let r = 1. - c;
        Self([
            x * x * r + c,
            x * y * r + z * s,
            x * z * r - y * s,
            0.,
            x * y * r - z * s,
            y * y * r + c,
            y * z * r + x * s,
            0.,
            x * z * r + y * s,
            y * z * r - x * s,
            z * z * r + c,
            0.,
            0.,
            0.,
            0.,
            1.,
        ])
    }
    pub fn interpolated(self, b: Self, k: f64) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + (b.0[i] - self.0[i]) * k))
    }
    #[inline]
    pub fn concat(self, other: Self) -> Self {
        let a = self.0;
        let b = other.0;
        Self(std::array::from_fn(|i| {
            let r = i / 4 * 4;
            let c = i % 4;
            a[r] * b[c] + a[r + 1] * b[c + 4] + a[r + 2] * b[c + 8] + a[r + 3] * b[c + 12]
        }))
    }
    #[inline]
    pub fn translated(mut self, x: f64, y: f64, z: f64) -> Self {
        let m = &mut self.0;
        for i in 0..4 {
            let delta = x * m[i] + y * m[i + 4] + z * m[i + 8];
            m[i + 12] += delta;
        }
        self
    }
    pub fn scaled(mut self, x: f64, y: f64, z: f64) -> Self {
        for (row, factor) in self.0.chunks_exact_mut(4).zip([x, y, z]) {
            for v in row {
                *v *= factor
            }
        }
        self
    }
    pub fn rotated(self, angle: f64, axis: [f64; 3]) -> Self {
        Self::rotation(angle, axis).concat(self)
    }
    pub fn scaled_about(self, factor: f64, pivot: Point) -> Self {
        Matrix::IDENTITY
            .translated(pivot.x, pivot.y, 0.)
            .scaled(factor, factor, 1.)
            .translated(-pivot.x, -pivot.y, 0.)
            .concat(self)
    }
    #[inline]
    pub fn anchored(self, anchor: Point, z: f64, r: Rect) -> Self {
        let x = r.origin.x + anchor.x * r.size.width;
        let y = r.origin.y + anchor.y * r.size.height;
        Self::IDENTITY.translated(-x, -y, -z).concat(self).concat(Self::IDENTITY.translated(x, y, z))
    }
    pub fn flattened(self, p: Point) -> Affine {
        let [a, b, _, u, c, d, _, v, _, _, _, _, x, y, _, z] = self.0;
        let w = u * p.x + v * p.y + z;
        if (u != 0. || v != 0. || z != 1.) && w > 1e-9 {
            let x = (a * p.x + c * p.y + x) / w;
            let y = (b * p.x + d * p.y + y) / w;
            let (a, b, c, d) = ((a - x * u) / w, (b - y * u) / w, (c - x * v) / w, (d - y * v) / w);
            Affine([a, b, c, d, x - a * p.x - c * p.y, y - b * p.x - d * p.y])
        } else {
            Affine([a, b, c, d, x, y])
        }
    }
    pub fn faces_away(self) -> bool {
        let [a, b, c, _, d, e, f, _, g, h, i, ..] = self.0;
        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        (a * e - b * d) * if det < 0. { -1. } else { 1. } < 0.
    }
    pub fn only_scales_and_moves(self) -> bool {
        let mut m = self.0;
        for i in [0, 5, 12, 13] {
            m[i] = Self::IDENTITY.0[i]
        }
        Self(m) == Self::IDENTITY
    }
    pub fn only_moves(self) -> bool {
        self.only_scales_and_moves() && self.0[0] == 1. && self.0[5] == 1.
    }
    pub fn countermove(mut self, flipped: bool) -> Option<Self> {
        if !self.only_moves() {
            return None;
        }
        self.0[12] = -self.0[12];
        if !flipped {
            self.0[13] = -self.0[13]
        }
        Some(self)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PixelPivot {
    pub point: Point,
}

impl PixelPivot {
    pub fn new(size: Size, scale: f64, anchor: Point) -> Self {
        Self {
            point: Point {
                x: (size.width / 2. * scale).floor() / scale - size.width * anchor.x,
                y: (size.height / 2. * scale).floor() / scale - size.height * anchor.y,
            },
        }
    }

    pub fn scaled(self, factor: f64) -> Matrix {
        Matrix::IDENTITY.scaled_about(factor, self.point)
    }
}
#[derive(Debug, Copy, Clone)]
pub struct ViewTurn {
    pub degrees: f64,
    sine: f64,
    cosine: f64,
}
impl ViewTurn {
    pub fn new(degrees: f64) -> Option<Self> {
        if !degrees.is_finite() || degrees % 360. == 0. {
            return None;
        }
        let q = degrees / 90.;
        let (sine, cosine) = if q == q.round() {
            match ((q % 4.) as i32).rem_euclid(4) {
                0 => (0., 1.),
                1 => (1., 0.),
                2 => (0., -1.),
                _ => (-1., 0.),
            }
        } else {
            (degrees * std::f64::consts::PI / 180.).sin_cos()
        };
        Some(Self { degrees, sine, cosine })
    }
    pub fn apply(self, p: Point, c: Point) -> Point {
        let x = p.x - c.x;
        let y = p.y - c.y;
        Point { x: c.x + x * self.cosine - y * self.sine, y: c.y + x * self.sine + y * self.cosine }
    }
    pub fn undo(self, p: Point, c: Point) -> Point {
        Self { sine: -self.sine, ..self }.apply(p, c)
    }
    pub fn transform(self, c: Point) -> Affine {
        let o = self.apply(Point::default(), c);
        Affine([self.cosine, self.sine, -self.sine, self.cosine, o.x, o.y])
    }
}
