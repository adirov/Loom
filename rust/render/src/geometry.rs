use crate::Frame;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    pub fn is_finite(self) -> bool {
        [self.a, self.b, self.c, self.d, self.tx, self.ty]
            .iter()
            .all(|&v| (v as f32).is_finite())
    }

    pub fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }

    pub fn then(self, next: Self) -> Self {
        Self {
            a: self.a * next.a + self.b * next.c,
            b: self.a * next.b + self.b * next.d,
            c: self.c * next.a + self.d * next.c,
            d: self.c * next.b + self.d * next.d,
            tx: self.tx * next.a + self.ty * next.c + next.tx,
            ty: self.tx * next.b + self.ty * next.d + next.ty,
        }
    }

    #[inline]
    pub fn bounds(self, frame: Frame) -> Frame {
        let x_end = frame.x + frame.width;
        let y_end = frame.y + frame.height;
        let (left, right) = if frame.width < 0.0 {
            (x_end, frame.x)
        } else {
            (frame.x, x_end)
        };
        let (top, bottom) = if frame.height < 0.0 {
            (y_end, frame.y)
        } else {
            (frame.y, y_end)
        };
        let (left, top, right, bottom) =
            if self.b == 0.0 && self.c == 0.0 && self.a >= 0.0 && self.d >= 0.0 {
                (
                    self.a * left + self.tx,
                    self.d * top + self.ty,
                    self.a * right + self.tx,
                    self.d * bottom + self.ty,
                )
            } else {
                let p = self.apply(left, top);
                let q = self.apply(right, top);
                let u = self.apply(left, bottom);
                let v = self.apply(right, bottom);
                (
                    p.0.min(q.0).min(u.0).min(v.0),
                    p.1.min(q.1).min(u.1).min(v.1),
                    p.0.max(q.0).max(u.0).max(v.0),
                    p.1.max(q.1).max(u.1).max(v.1),
                )
            };
        Frame {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Edges {
    #[inline]
    pub fn device(self, scale: f64, exact: bool) -> Self {
        #[inline(always)]
        fn fast_ceil(x: f64) -> f64 {
            if x < 0.0 {
                -0.0
            } else if x < 4_503_599_627_370_496.0 {
                let t = x as i64 as f64;
                t + f64::from(x > t)
            } else {
                x.ceil()
            }
        }
        #[inline(always)]
        fn fast_floor(x: f64) -> f64 {
            if x == 0.0 {
                x
            } else if x.abs() < 4_503_599_627_370_496.0 {
                let t = x as i64 as f64;
                t - f64::from(x < t)
            } else {
                x.floor()
            }
        }
        #[inline(always)]
        fn rounded(value: f64) -> f64 {
            let nearest = fast_ceil((value.abs() - 1.0 / 256.0).abs() - 0.5);
            if value < 0.0 { -nearest } else { nearest }
        }
        let axis = |start: f64, end: f64| {
            let low = f64::from(start as f32 * scale as f32);
            let high = f64::from(end as f32 * scale as f32);
            if exact {
                return (low, low.max(high));
            }
            let from = rounded(low);
            let to = rounded(high);
            if from == to && (0.49..1.).contains(&(high - low)) {
                let lo = fast_floor(low);
                (lo, lo + 1.0)
            } else {
                (from, from.max(to))
            }
        };
        let (left, right) = axis(self.left, self.right);
        let (top, bottom) = axis(self.top, self.bottom);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

impl Affine {
    pub fn inverse(self) -> Option<Self> {
        let k = self.a * self.d - self.b * self.c;
        if !k.is_finite() || k.abs() <= 1e-12 {
            return None;
        }
        Some(Self {
            a: self.d / k,
            b: -self.b / k,
            c: -self.c / k,
            d: self.a / k,
            tx: (self.c * self.ty - self.d * self.tx) / k,
            ty: (self.b * self.tx - self.a * self.ty) / k,
        })
    }

    pub fn straight(self) -> bool {
        self.b.abs() < 1e-9 && self.c.abs() < 1e-9 && self.a > 0. && self.d > 0.
    }

    pub fn magnitude(self) -> f64 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
}

pub struct GradientPlacement {
    pub area: Frame,
    pub center: [f32; 2],
    pub radius: [f32; 2],
    pub local: [f32; 6],
    pub size: [f32; 2],
    pub corners: [f32; 4],
    pub clip: [f32; 4],
    pub transformed: bool,
    pub opacity: f32,
}

impl crate::list::GradientPicture {
    pub fn placement(self, transform: Affine, opacity: f64) -> Option<GradientPlacement> {
        self.clipped_placement(transform, opacity, &[], 1.)
    }

    pub fn clipped_placement(
        self,
        transform: Affine,
        opacity: f64,
        clips: &[crate::clip::RoundedRect],
        scale: f64,
    ) -> Option<GradientPlacement> {
        let frame = self.shape.frame;
        if frame.width <= 0. || frame.height <= 0. {
            return None;
        }
        let transformed = !transform.straight();
        let magnitude = transform.magnitude();
        let shaped = crate::list::BoxShape {
            frame: transform.bounds(frame),
            radii: if transformed {
                [0.; 4]
            } else {
                self.shape
                    .radii
                    .map(|v| (f64::from(v) * magnitude) as f32)
            },
            smooth: self.shape.smooth,
        }
        .clipped(clips, scale);
        let area = shaped.frame;
        if area.width <= 0. || area.height <= 0. {
            return None;
        }
        let local = Affine {
            a: area.width,
            d: area.height,
            tx: area.x,
            ty: area.y,
            ..Affine::IDENTITY
        }
        .then(transform.inverse()?)
        .then(Affine {
            tx: -frame.x,
            ty: -frame.y,
            ..Affine::IDENTITY
        })
        .then(Affine {
            a: 1. / frame.width,
            d: 1. / frame.height,
            ..Affine::IDENTITY
        });
        let steady = |v: f64| ((v * 1_048_576.).round() / 1_048_576. + 0.) as f32;
        let corners = if transformed { self.shape.radii } else { [0.; 4] };
        Some(GradientPlacement {
            area,
            center: self.center.map(steady),
            radius: self
                .radius
                .map(|r| r.map(|v| steady(v).max(1. / 1_048_576.)))
                .unwrap_or([0.; 2]),
            local: [local.a, local.b, local.c, local.d, local.tx, local.ty].map(steady),
            size: [frame.width as f32, frame.height as f32],
            corners,
            clip: shaped.radii,
            transformed,
            opacity: if self.radius.is_some() {
                opacity as f32
            } else {
                1.
            },
        })
    }
}

impl crate::list::BoxShape {
    pub fn transformed(mut self, transform: Affine) -> Self {
        let scale = transform.magnitude();
        self.frame = transform.bounds(self.frame);
        self.radii = self.radii.map(|r| (f64::from(r) * scale) as f32);
        self
    }
}

impl crate::list::Quad {
    pub fn transformed(mut self, transform: Affine) -> Self {
        self.shape = self.shape.transformed(transform);
        self.border = (f64::from(self.border) * transform.magnitude()) as f32;
        self
    }
}

impl crate::list::Shadow {
    pub fn transformed(mut self, transform: Affine) -> Self {
        let scale = transform.magnitude();
        self.shape = self.shape.transformed(transform);
        self.offset = self.offset.map(|v| (f64::from(v) * scale) as f32);
        self.blur = (f64::from(self.blur) * scale) as f32;
        self.spread = (f64::from(self.spread) * scale) as f32;
        self
    }
}

impl crate::list::Layer {
    pub fn transformed(self, transform: Affine) -> Self {
        let scale = transform.magnitude();
        match self {
            Self::Composite(bounds) => Self::Composite(transform.bounds(bounds)),
            Self::Cut { bounds, mode } => Self::Cut { bounds: transform.bounds(bounds), mode },
            Self::Mask { bounds, content } => Self::Mask { bounds: transform.bounds(bounds), content },
            Self::Clip(frame) => Self::Clip(transform.bounds(frame)),
            Self::RoundedClip(shape) => Self::RoundedClip(shape.transformed(transform)),
            Self::Transform(t) => Self::Transform(t.then(transform)),
            Self::Place(t) => Self::Place(t.then(transform)),
            Self::Blur(sigma) => Self::Blur((f64::from(sigma) * scale) as f32),
            Self::ContentShadow { offset, sigma, color } => {
                let [dx, dy] = offset.map(f64::from);
                Self::ContentShadow {
                    offset: [
                        (dx * transform.a + dy * transform.c) as f32,
                        (dx * transform.b + dy * transform.d) as f32,
                    ],
                    sigma: (f64::from(sigma) * scale) as f32,
                    color,
                }
            }
            layer => layer,
        }
    }
}

impl crate::list::Picture {
    pub fn transformed(mut self, transform: Affine) -> Self {
        let scale = transform.magnitude();
        self.shape.frame = transform.bounds(self.shape.frame);
        self.image = transform.bounds(self.image);
        self.shape.radii = self.shape.radii.map(|r| (f64::from(r) * scale) as f32);
        self.grows = self.grows.max((1. / scale).max(1.) as f32);
        self
    }
}

impl Affine {
    pub fn snapped(self, x: f64, y: f64, scale: f64) -> (f64, f64) {
        if self.straight()
            && scale > 0.
            && let Some(back) = self.inverse()
        {
            let (x, y) = self.apply(x, y);
            back.apply((x * scale).round() / scale, (y * scale).round() / scale)
        } else {
            (x, y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_device(edges: Edges, scale: f64) -> Edges {
        fn rounded(value: f64) -> f64 {
            let nearest = ((value.abs() - 1.0 / 256.0).abs() - 0.5).ceil();
            if value < 0.0 { -nearest } else { nearest }
        }
        let axis = |start: f64, end: f64| {
            let low = f64::from(start as f32 * scale as f32);
            let high = f64::from(end as f32 * scale as f32);
            let from = rounded(low);
            let to = rounded(high);
            if from == to && (0.49..1.).contains(&(high - low)) {
                (low.floor(), low.floor() + 1.0)
            } else {
                (from, from.max(to))
            }
        };
        let (left, right) = axis(edges.left, edges.right);
        let (top, bottom) = axis(edges.top, edges.bottom);
        Edges { left, top, right, bottom }
    }

    #[test]
    fn edges_device_matches_ceil_reference() {
        let samples = [
            -100.75, -10.50390625, -0.50390625, -0.5, -0.25, -0.0, 0.0, 0.00390625, 0.25,
            0.499, 0.5, 0.50390625, 0.504, 1.0, 14.37, 84.89202, 1023.5, 1e16,
        ];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for &a in &samples {
                for delta in [0.0, 0.55, 10.0 / 9.0, 12.3] {
                    let edges = Edges { left: a, top: a - 0.3, right: a + delta, bottom: a + delta + 0.1 };
                    let got = edges.device(scale, false);
                    let want = reference_device(edges, scale);
                    assert_eq!(
                        [got.left.to_bits(), got.top.to_bits(), got.right.to_bits(), got.bottom.to_bits()],
                        [want.left.to_bits(), want.top.to_bits(), want.right.to_bits(), want.bottom.to_bits()],
                        "scale={scale} a={a} delta={delta}"
                    );
                }
            }
        }
    }
}
