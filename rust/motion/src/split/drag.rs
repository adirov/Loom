use super::{Mode, Point, Rect, Split, Step, max};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drag {
    pub begins: bool,
    pub grab: Point,
    pub moved: Point,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dragged {
    pub is_held: bool,
    pub resizes: bool,
    pub point: Point,
}

#[derive(Debug, Default)]
pub(super) struct Handle {
    pub drawn: Rect,
    origin: Option<Point>,
    start: Option<Point>,
    is_accepted: bool,
}

impl Handle {
    pub fn is_down(&self) -> bool {
        self.origin.is_some()
    }

    fn accepts(&mut self, point: Point, threshold: f64) -> bool {
        let start = *self.start.get_or_insert(point);
        self.is_accepted |= (start.x - point.x).abs() > threshold || (start.y - point.y).abs() > threshold;
        self.is_accepted
    }
}

impl Split {
    pub fn handle(&self) -> Rect {
        self.columns.handle
    }

    pub fn resize_point(&self, point: Point) -> Point {
        if !self.list_on_right() {
            return point;
        }
        let accessory = self.accessory_width(self.mode == Mode::Minimized);
        Point { x: self.host.size.width - point.x + self.fixed_leading_width() - accessory, y: point.y }
    }

    pub fn drag(&mut self, drag: Drag, is_allowed: bool) -> Dragged {
        let frame = self.columns.handle;
        if drag.begins {
            if self.slide.is_none() {
                self.push(Step::EndResize);
            }
            self.handle.origin = Some(Point { x: frame.min_x() + drag.grab.x, y: frame.min_y() + drag.grab.y });
        }
        let Some(origin) = self.handle.origin.filter(|_| is_allowed) else {
            return Dragged::default();
        };
        let point = Point { x: origin.x + drag.moved.x, y: origin.y + drag.moved.y };
        let resizes = self.handle.accepts(point, frame.width() / 2.);
        if resizes {
            self.push(Step::BeginResize);
        }
        Dragged { is_held: true, resizes, point: self.resize_point(point) }
    }

    pub fn folds_at(&self, x: f64) -> Option<bool> {
        let (open, collapsed) = (self.accessory_width(false), self.accessory_width(true));
        let edge = self.tokens.collapse_width + max(open, collapsed);
        if self.mode != Mode::Minimized {
            return (x <= edge).then_some(true);
        }
        let is_steady = self.accessory.is_none_or(|accessory| !accessory.trails && open == collapsed);
        let returns_at_edge = !self.host.list_trails && !self.host.right_to_left && is_steady;
        (x > edge || (returns_at_edge && x == edge)).then_some(false)
    }

    pub fn release(&mut self) -> bool {
        let was_down = self.handle.is_down();
        if was_down {
            self.handle = Handle { drawn: self.handle.drawn, ..Handle::default() };
            if self.slide.is_none() {
                self.push(Step::EndResize);
            }
        }
        was_down
    }
}
