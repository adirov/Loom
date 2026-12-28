use crate::number::{max, min};
use crate::{Point, Rect, Size};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InterfaceScale {
    pub factor: f64,
    pub backing: f64,
}
impl InterfaceScale {
    pub fn new(percent: i64, backing: f64, display: Size) -> Self {
        let automatic = min(display.width / 1440., display.height / 900.);
        let choice = if percent == 0 {
            [2., 1.75, 1.5, 1.25, 1.1].into_iter().find(|v| automatic >= *v).unwrap_or(1.)
        } else {
            percent as f64 / 100.
        };
        Self {
            factor: min(2., max(0.5, choice)),
            backing: if backing.is_finite() && backing > 0. { backing } else { 1. },
        }
    }
    pub fn density(self) -> f64 {
        self.backing * self.factor
    }
    pub fn pixel(self) -> f64 {
        1. / self.density()
    }
    pub fn stroke(self, width: f64) -> f64 {
        if width.is_nan() || width <= 0. {
            0.
        } else if width <= 1. / self.backing {
            self.pixel()
        } else if self.factor == 1. {
            width
        } else {
            (width * self.density()).round() / self.density()
        }
    }
    pub fn divider(self, mut r: Rect, slot: Size, vertical: bool) -> Rect {
        let (ink, slot) = if vertical { (&mut r.size.width, slot.width) } else { (&mut r.size.height, slot.height) };
        if slot > 0. && (slot * self.density() < 1. || *ink > 0. && slot <= 1. / self.backing) {
            *ink = self.pixel()
        } else if *ink > 0. {
            *ink = max(1., (*ink * self.density() - 0.501).ceil()) / self.density()
        }
        r
    }
    pub fn viewport(self, s: Size) -> Size {
        Size { width: s.width / self.factor, height: s.height / self.factor }
    }
    pub fn points(self, n: f64) -> f64 {
        (n * self.density()).round() / self.backing
    }
}
pub const DEFAULT_PERCENT: i64 = 100;
pub fn clamped_minimum(m: Size, f: Size, limit: Size, v: Size) -> Size {
    let side = |a, b, c, d| min(min(min(a, b), c), if d > 0. { d } else { a });
    Size {
        width: side(m.width, f.width, limit.width, v.width),
        height: side(m.height, f.height, limit.height, v.height),
    }
}
#[derive(Debug, PartialEq)]
pub struct Resize {
    pub bounds: Option<Size>,
    pub subviews_from: Option<Size>,
}
pub struct WindowScaleState {
    pub metrics: InterfaceScale,
    applying: bool,
    viewport: Size,
    minimum: Option<Size>,
    applied: Option<Size>,
}
impl WindowScaleState {
    pub fn new(backing: f64) -> Self {
        Self {
            metrics: InterfaceScale::new(DEFAULT_PERCENT, backing, Size::default()),
            applying: false,
            viewport: Size::default(),
            minimum: None,
            applied: None,
        }
    }
    pub fn follows_resize(&self) -> bool {
        !self.applying && self.metrics.factor != 1.
    }
    pub fn set_minimum(&mut self, size: Size) {
        self.minimum = Some(size)
    }
    pub fn take_minimum(&mut self, frame: Size, maximum: Size, available: Size) -> Option<Size> {
        let size = clamped_minimum(self.minimum?, frame, maximum, available);
        if self.applied == Some(size) {
            return None;
        }
        self.applied = Some(size);
        Some(size)
    }
    pub fn begin(&mut self, next: InterfaceScale) -> Option<InterfaceScale> {
        if self.applying {
            return None;
        }
        self.applying = true;
        Some(std::mem::replace(&mut self.metrics, next))
    }
    pub fn end(&mut self) {
        self.applying = false
    }
    pub fn resize(&mut self, root: Size, bounds: Size, autoresize: bool, old: Option<Size>) -> Resize {
        let previous = old.unwrap_or(self.viewport);
        let size = self.metrics.viewport(root);
        self.viewport = size;
        let from = Size {
            width: root.width + previous.width - size.width,
            height: root.height + previous.height - size.height,
        };
        Resize {
            bounds: (bounds != size).then_some(size),
            subviews_from: (autoresize && previous != size).then_some(from),
        }
    }
    pub fn needs_another_pass(&self, root: Size) -> bool {
        self.metrics.factor != 1. && self.viewport != self.metrics.viewport(root)
    }
}
pub fn floor_to_screen_pixels(scale: f64, v: f64) -> f64 {
    (v * scale).floor() / scale
}
pub fn floor_pixels(v: f64, scale: f64) -> f64 {
    floor_to_screen_pixels(max(1., scale), v)
}
pub fn content_frame(f: Rect, m: f64) -> Rect {
    Rect::new(f.min_x() / m, f.min_y() / m, f.width() / m, f.height() / m)
}
pub fn should_refocus(a: Size, b: Size) -> bool {
    (a.width - b.width).abs() > 1. || (a.height - b.height).abs() > 1.
}
pub fn magnified_size(s: Size, m: f64, scale: f64) -> Size {
    Size { width: floor_pixels(s.width * m, scale), height: floor_pixels(s.height * m, scale) }
}
pub fn centered(container: Size, content: Size) -> Rect {
    Rect::new(
        ((container.width - content.width) / 2.).round(),
        ((container.height - content.height) / 2.).round(),
        content.width,
        content.height,
    )
}
pub fn smart_delta(container: Size, magnified: Size, current: f64) -> f64 {
    if current > 1. {
        1. - current
    } else {
        min(max((container.width / magnified.width).floor(), (container.height / magnified.height).floor()), 2.)
    }
}
pub fn clamped_magnify(current: f64, delta: f64, lo: f64, hi: f64) -> f64 {
    min(max(lo, current + delta), hi)
}
pub fn clamped_origin(mut p: Point, c: Size, s: Size, scale: f64, x: bool, y: bool) -> Point {
    let bound = |v, a, b| floor_pixels(max(min(0., v), v + (a - (v + b))), scale);
    if x {
        p.x = bound(p.x, c.width, s.width)
    }
    if y {
        p.y = bound(p.y, c.height, s.height)
    }
    p
}
pub fn zoomed_origin(location: Point, past: Rect, container: Size, next: Size, scale: f64) -> Point {
    let focused = centered(container, next).origin;
    if !past.contains(location) {
        return focused;
    }
    let mut p = past.origin;
    if next.width < container.width {
        p.x = focused.x
    } else {
        p.x -= (next.width - past.width()) * ((location.x - past.min_x()) / past.width());
        p = clamped_origin(p, container, next, scale, true, false)
    }
    if next.height < container.height {
        p.y = focused.y
    } else {
        p.y -= (next.height - past.height()) * ((location.y - past.min_y()) / past.height());
        p = clamped_origin(p, container, next, scale, false, true)
    }
    p
}
pub fn wheel(current: f64, delta_y: f64, inverted: bool, precise: bool) -> f64 {
    let delta = if inverted { -delta_y } else { delta_y };
    let next = current * (delta * if precise { 0.01 } else { 0.15 }).exp();
    if (current - 1.) * (next - 1.) < 0. || (next - 1.).abs() < min(0.01, (current - 1.).abs()) { 1. } else { next }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenScale {
    pub backing: f64,
}
impl Default for ScreenScale {
    fn default() -> Self {
        Self { backing: 2. }
    }
}
impl ScreenScale {
    pub fn pixel(self) -> f64 {
        1. / self.backing
    }
    pub fn supports_transparent_font_drawing(self, system_support: bool) -> bool {
        system_support || self.backing > 1.
    }
    pub fn scroll_inverted(preference: Option<bool>) -> bool {
        preference.unwrap_or(true)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WindowScale {
    percent: i64,
}
impl Default for WindowScale {
    fn default() -> Self {
        Self { percent: DEFAULT_PERCENT }
    }
}
impl WindowScale {
    pub fn percent(self) -> i64 {
        self.percent
    }
    pub fn set(&mut self, value: i64) -> Option<i64> {
        if value == self.percent {
            return None;
        }
        self.percent = value;
        Some(value)
    }
}
