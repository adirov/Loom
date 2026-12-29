use crate::geometry::{Point, Rect};
use crate::number::most;

pub const MAX_VERTICES: usize = 12;
pub const MAX_POLYGON: usize = 19;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Planar {
    pub m11: f64,
    pub m12: f64,
    pub m14: f64,
    pub m21: f64,
    pub m22: f64,
    pub m24: f64,
    pub m41: f64,
    pub m42: f64,
    pub m44: f64,
}

struct MaskTransform {
    shift: Point,
    anchor: Point,
    inverse: [[f64; 3]; 3],
    quad: Option<[Point; 4]>,
}

impl MaskTransform {
    fn new(matrix: &Planar, bounds: &Rect, anchor: Point) -> Self {
        let shift = [anchor[0] - bounds.min_x(), anchor[1] - bounds.min_y()];
        let Planar { m11: m00, m12: m01, m14: m02, m21: m10, m22: m11, m24: m12, m41: m20, m42: m21, m44: m22 } =
            *matrix;
        let c00 = m11 * m22 - m12 * m21;
        let c01 = m12 * m20 - m10 * m22;
        let c02 = m10 * m21 - m11 * m20;
        let determinant = m00 * c00 + m01 * c01 + m02 * c02;
        if determinant.is_nan() || determinant.abs() <= 1e-12 {
            return Self { shift, anchor, inverse: [[0.0; 3]; 3], quad: None };
        }
        let inverse = [
            [c00, m02 * m21 - m01 * m22, m01 * m12 - m02 * m11],
            [c01, m00 * m22 - m02 * m20, m02 * m10 - m00 * m12],
            [c02, m01 * m20 - m00 * m21, m00 * m11 - m01 * m10],
        ]
        .map(|row| row.map(|value| value / determinant));
        let forward = |point: Point| {
            let (x, y) = (point[0] - anchor[0], point[1] - anchor[1]);
            let w = x * matrix.m14 + y * matrix.m24 + matrix.m44;
            (w > 1e-6).then(|| {
                [
                    shift[0] + (x * matrix.m11 + y * matrix.m21 + matrix.m41) / w,
                    shift[1] + (x * matrix.m12 + y * matrix.m22 + matrix.m42) / w,
                ]
            })
        };
        let quad = |grow: f64| {
            let bounds = bounds.inset(-grow);
            let (left, top, right, bottom) = (bounds.min_x(), bounds.min_y(), bounds.max_x(), bounds.max_y());
            Some([forward([left, top])?, forward([right, top])?, forward([right, bottom])?, forward([left, bottom])?])
        };
        let quad = quad(most(bounds.width.abs(), bounds.height.abs())).or_else(|| quad(0.0));
        Self { shift, anchor, inverse, quad }
    }

    fn backward(&self, point: Point) -> Point {
        let (x, y) = (point[0] - self.shift[0], point[1] - self.shift[1]);
        let [across, down, w] = std::array::from_fn(|column| {
            x * self.inverse[0][column] + y * self.inverse[1][column] + self.inverse[2][column]
        });
        if w.abs() > 1e-9 { [self.anchor[0] + across / w, self.anchor[1] + down / w] } else { self.anchor }
    }

    fn polygon_points(&self, rect: &Rect) -> ([Point; MAX_POLYGON], usize) {
        let Some(quad) = &self.quad else {
            return ([[0.0; 2]; MAX_POLYGON], 0);
        };
        let (mut points, count) = clip_points(quad, rect);
        for point in &mut points[..count] {
            *point = self.backward(*point);
        }
        (points, count)
    }

    fn padded(&self, rect: &Rect, origin: Point) -> [Point; MAX_VERTICES] {
        let mut out = [[0.0; 2]; MAX_VERTICES];
        let Some(quad) = &self.quad else {
            return out;
        };
        let (clipped, count) = clip_points(quad, rect);
        let take = count.min(MAX_VERTICES);
        if take == 0 {
            return out;
        }
        let mut last = [0.0; 2];
        for i in 0..take {
            let point = self.backward(clipped[i]);
            last = [point[0] - origin[0], point[1] - origin[1]];
            out[i] = last;
        }
        out[take..].fill(last);
        out
    }
}

impl Planar {
    pub const IDENTITY: Self =
        Self { m11: 1.0, m12: 0.0, m14: 0.0, m21: 0.0, m22: 1.0, m24: 0.0, m41: 0.0, m42: 0.0, m44: 1.0 };

    pub fn conjugated(&self, pivot: Point, scale: Point) -> Self {
        let [px, py] = pivot;
        let [sx, sy] = scale.map(|scale| if scale == 0.0 { 1.0 } else { scale });
        let (m11, m12, m14) = (self.m11, self.m12 * (sy / sx), self.m14 / sx);
        let (m21, m22, m24) = (self.m21 * (sx / sy), self.m22, self.m24 / sy);
        let m41 = self.m41 * sx - px * m11 - py * m21;
        let m42 = self.m42 * sy - px * m12 - py * m22;
        let m44 = self.m44 - px * m14 - py * m24;
        Self {
            m11: m11 + m14 * px,
            m12: m12 + m14 * py,
            m14,
            m21: m21 + m24 * px,
            m22: m22 + m24 * py,
            m24,
            m41: m41 + m44 * px,
            m42: m42 + m44 * py,
            m44,
        }
    }

    pub fn polygon_points(&self, rect: &Rect, bounds: &Rect, anchor: Point) -> ([Point; MAX_POLYGON], usize) {
        MaskTransform::new(self, bounds, anchor).polygon_points(rect)
    }
}

pub fn mask_frames_with(
    rects: &[Rect],
    bounds: &Rect,
    anchor: Point,
    matrices: &[Planar],
    origin: Point,
    output_len: usize,
    mut emit: impl FnMut(usize, Point),
) -> bool {
    if rects.is_empty() {
        return output_len == 0;
    }
    let Some(expected) = rects.len().checked_mul(MAX_VERTICES) else {
        return false;
    };
    if output_len != expected || (matrices.len() != rects.len() && matrices.len() != 1) {
        return false;
    }
    let mut write = |frame: usize, points: [Point; MAX_VERTICES]| {
        let base = frame * MAX_VERTICES;
        for (offset, point) in points.into_iter().enumerate() {
            emit(base + offset, point);
        }
    };
    if matrices.len() == 1 {
        let transform = MaskTransform::new(&matrices[0], bounds, anchor);
        for (frame, rect) in rects.iter().enumerate() {
            write(frame, transform.padded(rect, origin));
        }
    } else {
        for (frame, (rect, matrix)) in rects.iter().zip(matrices).enumerate() {
            write(frame, MaskTransform::new(matrix, bounds, anchor).padded(rect, origin));
        }
    }
    true
}

fn clip_points(quad: &[Point; 4], rect: &Rect) -> ([Point; MAX_POLYGON], usize) {
    let (left, top, right, bottom) = (rect.min_x(), rect.min_y(), rect.max_x(), rect.max_y());
    let (first, count) = cut::<6>(quad, |point| point[0] - left);
    let (second, count) = cut::<9>(&first[..count], |point| right - point[0]);
    let (third, count) = cut::<13>(&second[..count], |point| point[1] - top);
    cut::<MAX_POLYGON>(&third[..count], |point| bottom - point[1])
}

fn cut<const ROOM: usize>(polygon: &[Point], inside: impl Fn(&Point) -> f64) -> ([Point; ROOM], usize) {
    let (mut out, mut count) = ([[0.0; 2]; ROOM], 0);
    let Some(mut previous) = polygon.last() else { return (out, 0) };
    let mut before = inside(previous);
    for current in polygon {
        let now = inside(current);
        if if now >= 0.0 { before < 0.0 } else { before >= 0.0 } {
            let part = before / (before - now);
            out[count] = std::array::from_fn(|axis| previous[axis] + (current[axis] - previous[axis]) * part);
            count += 1;
        }
        if now >= 0.0 {
            out[count] = *current;
            count += 1;
        }
        (previous, before) = (current, now);
    }
    (out, count)
}

pub fn pad_with(
    limit: usize,
    mut at: impl FnMut(usize) -> Option<Point>,
    origin: Point,
    mut emit: impl FnMut(usize, Point),
) {
    let mut last = [0.0; 2];
    for place in 0..limit {
        if let Some(point) = at(place) {
            last = [point[0] - origin[0], point[1] - origin[1]];
        }
        emit(place, last);
    }
}
