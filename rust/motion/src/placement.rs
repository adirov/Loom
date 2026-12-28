use crate::number::{max, min};
use crate::{Point, Rect, Size, modal::intersection, transforms::ViewTurn};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gravity {
    Resize,
    Aspect,
    Fill,
    Center,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
pub fn placed(mut s: Size, g: Gravity, b: Rect) -> Rect {
    use Gravity::*;
    if matches!(g, Aspect | Fill) {
        let x = b.width() / s.width;
        let y = b.height() / s.height;
        let ratio = if g == Aspect { min(x, y) } else { max(x, y) };
        s.width *= ratio;
        s.height *= ratio
    }
    let x = match g {
        Left | TopLeft | BottomLeft => b.min_x(),
        Right | TopRight | BottomRight => b.max_x() - s.width,
        _ => b.mid_x() - s.width / 2.,
    };
    let y = match g {
        Top | TopLeft | TopRight => b.max_y() - s.height,
        Bottom | BottomLeft | BottomRight => b.min_y(),
        _ => b.mid_y() - s.height / 2.,
    };
    Rect::new(x, y, s.width, s.height)
}
pub fn natural_size(pixels: Size, r: Rect, scale: f64) -> Size {
    let d = max(0.01, scale);
    Size { width: pixels.width * r.width() / d, height: pixels.height * r.height() / d }
}
pub fn area(
    drawing: Option<(Size, Gravity)>,
    fills: bool,
    pixels: Size,
    r: Rect,
    scale: f64,
    gravity: Gravity,
    bounds: Rect,
) -> Option<Rect> {
    if let Some((s, g)) = drawing {
        return Some(placed(s, g, bounds));
    }
    if fills {
        return None;
    }
    let n = natural_size(pixels, r, scale);
    (n.width > 0. && n.height > 0.).then(|| placed(n, gravity, bounds))
}
pub fn clips(masks: bool, radius: f64, b: Rect, c: Rect) -> bool {
    masks
        && (radius > 0.
            || !(c.min_x() >= b.min_x() && c.min_y() >= b.min_y() && c.max_x() <= b.max_x() && c.max_y() <= b.max_y()))
}

pub fn ripple_radius(point: Point, bounds: Rect) -> f64 {
    let corners = [
        Point { x: bounds.min_x(), y: bounds.min_y() },
        Point { x: bounds.max_x(), y: bounds.min_y() },
        Point { x: bounds.min_x(), y: bounds.max_y() },
        Point { x: bounds.max_x(), y: bounds.max_y() },
    ];
    corners
        .into_iter()
        .map(|corner| (corner.x - point.x).hypot(corner.y - point.y))
        .fold(0.0, f64::max)
}

pub fn ripple_frame(point: Point, bounds: Rect) -> Option<Rect> {
    if !(bounds.width() > 0.0 && bounds.height() > 0.0) {
        return None;
    }
    let radius = ripple_radius(point, bounds).max(1.0);
    Some(Rect::new(point.x - radius, point.y - radius, radius * 2.0, radius * 2.0))
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeSpan {
    pub start: f64,
    pub end: f64,
}
impl StrikeSpan {
    pub fn new(start: f64, end: f64, line_end: f64, width: impl FnOnce() -> f64) -> Self {
        let start = start.floor();
        let end = end.ceil();
        Self { start, end: if start > 0. && end == 0. && line_end > 0. { width().ceil() } else { end } }
    }
    pub fn rect(self, p: Point, cap: f64) -> Rect {
        Rect::new(p.x + min(self.start, self.end), p.y - cap / 2., (self.end - self.start).abs(), 1.)
    }
}
#[derive(Default)]
pub struct TextFillTracker {
    painted: Option<Vec<Rect>>,
}
impl TextFillTracker {
    pub const LIMIT: usize = 128;
    pub fn new(empty: bool) -> Self {
        Self { painted: empty.then(Vec::new) }
    }
    pub fn tracking(&self) -> bool {
        self.painted.is_some()
    }
    pub fn intersects(a: Rect, b: Rect) -> bool {
        !a.empty()
            && !b.empty()
            && a.origin.x + max(0., a.size.width) > b.min_x()
            && b.origin.x + max(0., b.size.width) > a.min_x()
            && a.origin.y + max(0., a.size.height) > b.min_y()
            && b.origin.y + max(0., b.size.height) > a.min_y()
    }
    pub fn take_empty(&mut self, r: Rect) -> bool {
        let Some(known) = &mut self.painted else { return false };
        if known.len() >= Self::LIMIT {
            self.painted = None;
            return false;
        }
        let empty = !known.iter().any(|&v| Self::intersects(v, r));
        known.push(r);
        empty
    }
    pub fn note(&mut self, r: Rect) {
        self.take_empty(r);
    }
}
pub fn prefix_end(mut lo: i64, mut hi: i64, mut holds: impl FnMut(i64) -> bool) -> i64 {
    while lo < hi {
        let mid = lo + ((hi as i128 - lo as i128) / 2) as i64;
        if holds(mid) { lo = mid + 1 } else { hi = mid }
    }
    lo
}
#[derive(Clone, Copy, Debug)]
pub struct ClipLag {
    offset: Point,
    growth: Size,
}
impl ClipLag {
    pub fn new(a: Rect, b: Rect) -> Self {
        Self {
            offset: Point { x: a.min_x() - b.min_x(), y: a.min_y() - b.min_y() },
            growth: Size { width: a.width() - b.width(), height: a.height() - b.height() },
        }
    }
    pub fn shown(self, r: Rect, t: f64) -> Rect {
        Rect::new(
            r.min_x() + self.offset.x * t,
            r.min_y() + self.offset.y * t,
            max(0., r.width() + self.growth.width * t),
            max(0., r.height() + self.growth.height * t),
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedClip {
    pub rect: Rect,
    pub corners: [f64; 4],
    pub continuous: bool,
}
impl RoundedClip {
    pub fn cuts(self, f: Rect) -> bool {
        let r = self.rect;
        let Some(v) = intersection(f, r) else { return false };
        let (l, h, t, b) = (v.min_x() - r.min_x(), r.max_x() - v.max_x(), v.min_y() - r.min_y(), r.max_y() - v.max_y());
        self.corners.into_iter().zip([(l, t), (h, t), (l, b), (h, b)]).any(|(radius, (x, y))| {
            let reach = if self.continuous { radius * 1.53 } else { radius };
            let dx = reach - x;
            let dy = reach - y;
            dx > 0. && dy > 0. && (self.continuous || dx * dx + dy * dy > radius * radius + 0.01)
        })
    }
    pub fn radius(self, f: Rect) -> Option<f64> {
        let r = self.rect;
        let gaps = [r.min_x() - f.min_x(), r.min_y() - f.min_y(), r.width() - f.width(), r.height() - f.height()];
        (gaps.iter().all(|x| x.abs() < 0.5) && self.corners == [self.corners[0]; 4]).then_some(self.corners[0])
    }
    pub fn placed(self, o: Point, s: Size) -> Self {
        let r = self.rect;
        let rect = Rect::new(
            o.x + r.min_x() * s.width,
            o.y + r.min_y() * s.height,
            r.width() * s.width,
            r.height() * s.height,
        );
        let factor = min(s.width, s.height);
        Self { rect, corners: self.corners.map(|v| v * factor), ..self }
    }
    pub fn moved(self, rect: Rect) -> Self {
        let limit = min(rect.size.width, rect.size.height) / 2.;
        Self { rect, corners: self.corners.map(|v| max(0., min(v, limit))), ..self }
    }
    pub fn turned(self, turn: ViewTurn, c: Point) -> Option<Self> {
        if turn.degrees % 90. != 0. {
            return None;
        }
        let corners = [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)].map(|(x, y)| {
            let p = turn.undo(Point { x, y }, Point::default());
            self.corners[(p.y >= 0.) as usize * 2 + (p.x >= 0.) as usize]
        });
        Some(Self { rect: self.rect.box_of(|p| turn.apply(p, c)), corners, ..self })
    }
}
