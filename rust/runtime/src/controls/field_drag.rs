use super::{Point, field_geometry::Placement, field_spot::contains, field_viewport::FieldViewport, text_drag::SCROLL_INTERVAL};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldHold {
    pub view: Option<[f64; 2]>,
    pub pressed: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct FieldRoom {
    pub view: [f64; 2],
    pub asked: Option<[f64; 2]>,
    pub placement: Placement,
}

#[derive(Debug, Default)]
pub struct FieldDrag {
    hold: FieldHold,
    is_held: bool,
    pub(crate) paragraph: Option<std::ops::Range<usize>>,
    pointer: Option<Point>,
    scrolls_at: Option<f64>,
}

impl FieldDrag {
    pub fn press(&mut self, view: Option<[f64; 2]>, is_held: bool, now: f64) {
        *self = Self { hold: FieldHold { view, pressed: Some(now) }, is_held, ..Self::default() };
    }

    pub fn release(&mut self) {
        self.paragraph = None;
        (self.is_held, self.scrolls_at) = (false, None);
    }

    pub fn show_caret(&mut self) {
        self.hold = FieldHold::default();
    }

    pub fn is_held(&self) -> bool {
        self.is_held
    }

    pub fn hold(&self) -> FieldHold {
        self.hold
    }

    pub fn scrolls_at(&self) -> Option<f64> {
        self.scrolls_at
    }

    pub fn take_scroll(&mut self, now: f64) -> Option<Point> {
        self.scrolls_at.take_if(|at| *at <= now)?;
        self.pointer
    }

    pub fn pull(&mut self, room: Option<FieldRoom>, multiline: bool, point: Point, now: f64) -> Point {
        (self.pointer, self.scrolls_at) = (Some(point), None);
        let Some(room) = room else { return point };
        let mut placement = room.placement;
        let area = placement.area;
        let [shift, scroll] = self.hold.view.filter(|_| self.hold.view != room.asked).unwrap_or(room.view);
        let mut viewport = FieldViewport::default();
        (viewport.shift, viewport.scroll) = (shift, scroll);
        let shown = Point {
            x: point.x.min(area.x + area.width).max(area.x),
            y: point.y.min(area.y + area.height).max(area.y),
        };
        let by = Point { x: point.x - shown.x, y: point.y - shown.y };
        let scrolls = viewport.pull(&mut placement, multiline, by);
        self.scrolls_at = scrolls.then_some(now + SCROLL_INTERVAL);
        let view = [viewport.shift, viewport.scroll.min(placement.overflow)];
        self.hold.view = (scrolls || !contains(area, point)).then_some(view);
        Point {
            x: if view[0] == shift { point.x } else { shown.x } + view[0] - room.view[0],
            y: shown.y + view[1] - room.view[1],
        }
    }
}

#[cfg(test)]
#[path = "field_drag_tests.rs"]
mod tests;
