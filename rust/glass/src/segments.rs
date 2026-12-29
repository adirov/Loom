use crate::rect_ops;
use crate::{Point, Rect, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentSize {
    ExtraLarge,
    Large,
    Regular,
}

impl SegmentSize {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_lowercase().as_str() {
            "xl" | "extralarge" | "x-large" | "unified" => Some(Self::ExtraLarge),
            "l" | "large" | "expanded" => Some(Self::Large),
            "r" | "regular" | "compact" | "unifiedcompact" => Some(Self::Regular),
            _ => None,
        }
    }

    pub fn height(self) -> f64 {
        match self {
            Self::ExtraLarge => 36.0,
            Self::Large => 28.0,
            Self::Regular => 24.0,
        }
    }

    pub fn pill_inset(self) -> f64 {
        if self == Self::ExtraLarge { 4.0 } else { 2.0 }
    }

    pub fn label_padding(self) -> f64 {
        match self {
            Self::ExtraLarge => 7.0,
            Self::Large => 6.0,
            Self::Regular => 5.0,
        }
    }

    pub fn pill_gap(self) -> f64 {
        5.0
    }

    pub fn pill_height(self) -> f64 {
        self.height() - 2.0 * self.pill_inset()
    }

    pub fn lift_outset_x(self) -> f64 {
        match self {
            Self::ExtraLarge => 10.0,
            Self::Large => 8.0,
            Self::Regular => 7.0,
        }
    }

    pub fn lift_outset_y(self) -> f64 {
        (self.pill_height() * 1.5 + 2.0 - self.pill_height()) / 2.0
    }

    pub fn displacement_height(self) -> f64 {
        0.75 * self.height()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SegmentedLayout {
    pub size: SegmentSize,
    pub text_widths: Vec<f64>,
    pub advances: Vec<f64>,
    pub pill_frames: Vec<Rect>,
    pub control_size: Size,
}

impl SegmentedLayout {
    pub const FONT_SIZE: f64 = 13.0;

    pub fn new(advances: &[f64], size: SegmentSize) -> Self {
        let mut text_widths = Vec::with_capacity(advances.len());
        let mut pill_frames = Vec::with_capacity(advances.len());
        let mut x = size.pill_inset();
        for &advance in advances {
            let pill = size.pill(x, advance);
            text_widths.push(pill.text_width);
            pill_frames.push(pill.frame);
            x = pill.next;
        }
        let width = size.control_width(x, advances.is_empty());
        Self {
            size,
            text_widths,
            advances: advances.to_vec(),
            pill_frames,
            control_size: Size::new(width, size.height()),
        }
    }

    pub fn count(&self) -> usize {
        self.pill_frames.len()
    }

    pub fn pressed_frame(&self, i: usize, selected: usize) -> Rect {
        self.size.pressed_frame(
            self.pill_frames[i],
            i as isize,
            selected as isize,
            self.count(),
        )
    }

    pub fn lifted(&self, r: Rect) -> Rect {
        self.size.lifted(r)
    }

    pub fn segment_at(&self, x: f64) -> usize {
        let mut best = 0;
        let mut nearest = f64::INFINITY;
        for (i, f) in self.pill_frames.iter().enumerate() {
            let d = Self::distance(*f, x);
            if d < nearest {
                nearest = d;
                best = i;
            }
        }
        best
    }

    pub fn distance(f: Rect, x: f64) -> f64 {
        if x < rect_ops::min_x(f) {
            rect_ops::min_x(f) - x
        } else if x > rect_ops::max_x(f) {
            x - rect_ops::max_x(f)
        } else {
            0.0
        }
    }

    pub fn clone_anchor(&self, i: usize) -> Point {
        self.size.clone_anchor(self.slot_frame(i))
    }

    pub fn slot_frame(&self, i: usize) -> Rect {
        let prior = i.checked_sub(1).map(|p| self.pill_frames[p]);
        let current = (i + 1 != self.count()).then(|| self.pill_frames[i]);
        self.size.slot_frame(prior, current, self.control_size.width)
    }

    pub fn label_text_box(&self, i: usize) -> Rect {
        self.size
            .label_text_box(self.pill_frames[i], self.text_widths[i])
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SegmentPill {
    pub frame: Rect,
    pub text_width: f64,
    pub next: f64,
}

impl SegmentSize {
    pub fn pill(self, x: f64, advance: f64) -> SegmentPill {
        let text_width = (advance * 2.0).ceil() / 2.0 + 2.0;
        let width = crate::swift_max(self.pill_height(), text_width + 2.0 * self.label_padding());
        SegmentPill {
            frame: Rect::new(x, self.pill_inset(), width, self.pill_height()),
            text_width,
            next: x + (width + self.pill_gap()),
        }
    }

    pub fn control_width(self, x: f64, empty: bool) -> f64 {
        if empty {
            2.0 * self.pill_inset()
        } else {
            x - self.pill_gap() + self.pill_inset()
        }
    }

    pub fn pressed_frame(self, mut r: Rect, i: isize, selected: isize, count: usize) -> Rect {
        if i == selected {
            return r;
        }
        let (mut left, mut right) = (rect_ops::min_x(r), rect_ops::max_x(r));
        if self != SegmentSize::ExtraLarge {
            if i == 0 {
                left += 1.0;
            } else if selected == 0 {
                left -= 1.0;
            }
            return Rect::new(left, rect_ops::min_y(r), right - left, rect_ops::height(r));
        }
        if i == 0 {
            left -= 1.0;
        } else if selected == 0 {
            left += 1.0;
        }
        if i == count as isize - 1 {
            right += 2.0;
        } else if selected == count as isize - 1 {
            right -= 2.0;
        }
        r.x = left;
        r.width = right - left;
        r
    }

    pub fn lifted(self, r: Rect) -> Rect {
        rect_ops::inset(r, -self.lift_outset_x(), -self.lift_outset_y())
    }

    pub fn clone_anchor(self, slot: Rect) -> Point {
        Point::new(rect_ops::mid_x(slot), self.height() / 2.0)
    }

    pub fn slot_frame(self, prior: Option<Rect>, current: Option<Rect>, width: f64) -> Rect {
        let x0 = prior.map_or(0.0, |p| rect_ops::max_x(p) + 2.0);
        let x1 = current.map_or(width, |p| rect_ops::max_x(p) + 2.0);
        let height = if self == Self::Regular {
            25.0
        } else {
            self.height()
        };
        Rect::new(x0, 0.0, x1 - x0, height)
    }

    pub fn label_text_box(self, f: Rect, w: f64) -> Rect {
        let x = rect_ops::min_x(f) + ((rect_ops::width(f) - w) / 2.0 * 2.0).round() / 2.0;
        let top = ((self.height() - 13.0) / 2.0).ceil();
        Rect::new(x, top, w, 13.0)
    }
}
