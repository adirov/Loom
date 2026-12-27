use crate::number::{max, min};
use crate::{Point, Rect, Size};
pub const INSET: f64 = 20.;
pub const MARGIN: f64 = 4.;
pub const TOP_OVERLAP: f64 = 40.;
pub const TOP_DROP: f64 = 25.;
pub const SHADOW_INSET: f64 = 40.;
pub fn fit(at: f64, length: f64, limit: f64, margin: f64) -> f64 {
    max(
        margin,
        if at + length <= limit - margin {
            at
        } else if at - length >= margin {
            at - length
        } else {
            limit - length - margin
        },
    )
}
pub fn root_frame(trigger: Point, button: Option<Rect>, size: Size, bottom: bool, rtl: bool) -> Rect {
    let origin = button.map_or(trigger, |r| Point { x: r.min_x(), y: r.min_y() - 5. });
    let x = if rtl { button.map_or(trigger.x, |r| r.max_x()) + 18. - size.width } else { origin.x - 18. };
    let mut y = origin.y - size.height + INSET;
    if bottom {
        y += size.height - 2. * INSET
    }
    Rect::new(x, y, size.width, size.height)
}
pub fn submenu_frame(item: Rect, item_size: Size, size: Size, rtl: bool) -> Rect {
    let x = if rtl { item.min_x() + 25. - size.width } else { item.min_x() + item_size.width - 5. - INSET };
    Rect::new(x, item.max_y() + item_size.height - size.height, size.width, size.height)
}
pub fn adjusted(mut r: Rect, v: Rect, full: bool, parent: Option<Rect>, rtl: bool) -> Rect {
    if r.min_y() < v.min_y() {
        r.origin.y = v.min_y()
    } else if r.max_y() > v.max_y() && !full {
        r.origin.y = v.max_y() - r.height()
    }
    if r.min_x() < v.min_x() {
        r.origin.x = if let Some(p) = parent {
            p.max_x() - 2. * INSET
        } else if rtl {
            r.min_x() + r.width() - 2. * INSET
        } else {
            v.min_x() + 2. * INSET
        }
    } else if r.max_x() > v.max_x() {
        r.origin.x = if let Some(p) = parent {
            p.min_x() - r.width() + 2. * INSET + 5.
        } else {
            r.min_x() - r.width() + 2. * INSET
        }
    }
    r
}
fn clamp(x: f64, limit: f64) -> f64 {
    min(max(x, 0.), limit)
}
pub fn anchor(r: Rect, cursor: Point, button: Option<Rect>) -> Point {
    let panel = r.inset(INSET, INSET);
    let source = button
        .map_or(cursor, |b| Point { x: b.mid_x(), y: if panel.mid_y() <= b.mid_y() { b.min_y() } else { b.max_y() } });
    Point { x: clamp(source.x - panel.min_x(), panel.width()), y: clamp(source.y - panel.min_y(), panel.height()) }
}
pub fn submenu_anchor(r: Rect, item: Rect, panel: Rect) -> Point {
    Point {
        x: if r.mid_x() >= item.mid_x() { 0. } else { panel.width() },
        y: clamp(item.mid_y() - r.min_y() - panel.min_y(), panel.height()),
    }
}
pub fn top_panel_frame(menu: Rect, size: Size, extra: f64, outer: bool) -> Rect {
    Rect::new(
        menu.max_x() - size.width + TOP_OVERLAP - if outer { 0. } else { INSET },
        menu.max_y() - TOP_DROP - extra,
        size.width,
        size.height + extra,
    )
}
pub fn top_panel_anchor(menu: Rect, frame: Rect, cursor: Point) -> Point {
    Point {
        x: clamp(cursor.x - frame.min_x(), frame.width()),
        y: if frame.min_y() >= menu.max_y() - TOP_OVERLAP { 0. } else { frame.height() },
    }
}
pub fn appearance_origin(a: Point, b: Rect, p: Point, flipped: bool) -> Point {
    Point {
        x: clamp(a.x, b.width()) - b.width() * p.x,
        y: clamp(if flipped { b.height() - a.y } else { a.y }, b.height()) - b.height() * p.y,
    }
}
pub fn resized_frame(f: Rect, s: Size) -> Rect {
    Rect { origin: Point { x: f.min_x(), y: f.max_y() - s.height - 2. * INSET }, size: surface_size(s) }
}
pub fn constrained(mut r: Rect, v: Rect, top: bool) -> Rect {
    if r.width() > v.width() {
        r.size.width = v.width()
    }
    if r.max_x() > v.max_x() {
        r.origin.x = v.max_x() - r.width()
    }
    if r.min_x() < v.min_x() {
        r.origin.x = v.min_x()
    }
    if !top && r.min_y() < v.min_y() {
        r.origin.y = v.min_y()
    }
    if r.max_y() > v.max_y() {
        r.origin.y = v.max_y() - r.height()
    }
    r
}
pub fn surface_size(s: Size) -> Size {
    Size { width: s.width + 2. * INSET, height: s.height + 2. * INSET }
}
pub fn panel_frame(s: Size) -> Rect {
    Rect::new(INSET, INSET, max(0., s.width - 2. * INSET), max(0., s.height - 2. * INSET))
}
pub fn top_panel_content_frame(f: Rect, s: Size, extra: f64, flipped: bool) -> Rect {
    Rect::new(
        ((f.width() - s.width) / 2.).floor(),
        if flipped { f.height() - extra - s.height } else { extra },
        s.width,
        s.height,
    )
}
pub fn host_frame(frames: &[Rect]) -> Option<Rect> {
    let b = frames
        .iter()
        .copied()
        .filter(|r| !r.is_null())
        .reduce(|a, b| {
            let x = min(a.min_x(), b.min_x());
            let y = min(a.min_y(), b.min_y());
            Rect::new(x, y, max(a.max_x(), b.max_x()) - x, max(a.max_y(), b.max_y()) - y)
        })?
        .inset(-SHADOW_INSET, -SHADOW_INSET);
    let x = b.min_x().floor();
    let y = b.min_y().floor();
    Some(Rect::new(x, y, b.max_x().ceil() - x, b.max_y().ceil() - y))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelLayout {
    pub shape: Rect,
    pub backdrop: Rect,
    pub effect: Rect,
    pub content_host: Rect,
    pub content: Rect,
}
impl PanelLayout {
    pub fn new(bounds: Rect, body: Option<Rect>, collapsed: Option<Rect>, clips: bool, hosts: bool) -> Self {
        let body = body.unwrap_or(bounds);
        let shape = collapsed.unwrap_or(bounds);
        let backdrop = collapsed.unwrap_or(body);
        let content_host = Rect { origin: Point::default(), size: backdrop.size };
        Self {
            shape,
            backdrop,
            content_host,
            effect: if clips { content_host } else { backdrop },
            content: if hosts { body.moved(-backdrop.min_x(), -backdrop.min_y()) } else { body },
        }
    }
    pub fn hairline(self) -> Rect {
        self.shape.inset(-0.5, -0.5)
    }
    pub fn corner(radius: f64, rect: Rect) -> f64 {
        min(min(radius, rect.width() / 2.), rect.height() / 2.)
    }
}
#[derive(Debug, PartialEq)]
pub enum Hit {
    Panel,
    Content,
    Siblings,
}
pub fn hit(
    point: Point,
    body: Option<Rect>,
    backdrop: Option<Rect>,
    glass: bool,
    revealed: impl FnOnce() -> bool,
) -> Hit {
    let collapsed = if glass || body == backdrop { None } else { backdrop };
    if collapsed.is_some_and(|r| !r.contains(point)) {
        Hit::Panel
    } else if revealed() {
        Hit::Content
    } else if collapsed.is_none() {
        Hit::Siblings
    } else {
        Hit::Panel
    }
}
