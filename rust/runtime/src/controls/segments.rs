use super::{
    Point, swift_max, swift_min,
    widgets::{SegmentSelection, SelectionChange},
};
use crate::model::{Frame, StringId};
use loom_motion::{Curve, slide_curve};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compact {
    pub height: f64,
    pub minimum: f64,
    pub inset: f64,
    pub selection: f64,
    pub spring: f64,
    pub font: f32,
    pub rtl: bool,
}

impl Compact {
    pub fn read(values: [f64; 7]) -> Option<Self> {
        let [height, font, minimum, inset, selection, spring, rtl] = values;
        let sized = |v: f64, least: f64| v.is_finite() && v >= least && v <= 1000.;
        let fits = sized(height, 1.) && sized(font, 1.) && sized(minimum, 0.) && sized(inset, 0.);
        (fits && sized(selection, 0.) && selection * 2. < height && sized(spring, 0.)).then_some(Self {
            height,
            minimum,
            inset,
            selection,
            spring,
            font: font as f32,
            rtl: rtl != 0.,
        })
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Style {
    pub size: Point,
    pub compact: bool,
    pub custom: Option<Compact>,
    pub overlapping: bool,
    pub rtl: bool,
    pub fills_height: bool,
}

#[derive(Default)]
pub struct Layout {
    pub style: Style,
    labels: Vec<f64>,
    widths: Vec<f64>,
    scratch: Vec<f64>,
    pub maximum: f64,
}

impl Style {
    pub fn label_frame(self, size: Point, slot: Frame, scale: f64) -> Frame {
        let scale = if self.custom.is_some() { 1. } else { scale };
        Frame {
            x: slot.x + pixel((slot.width - size.x) / 2., scale),
            y: pixel((self.size.y - size.y) / 2., scale),
            width: size.x,
            height: size.y,
        }
    }
    pub fn text_frame(self, size: Point, label: Point, scale: f64) -> Frame {
        Frame {
            x: if self.rtl { label.x - size.x } else { 0. },
            y: pixel((label.y - size.y) / 2., scale),
            width: size.x,
            height: size.y,
        }
    }
    pub fn icon_frame(self, index: usize, text_width: f64, label: Point, scale: f64) -> Frame {
        let x = text_width + 2. + index as f64 * 19.;
        Frame {
            x: if self.rtl { label.x - x - 18. } else { x },
            y: pixel((label.y - 18.) / 2., scale),
            width: 18.,
            height: 18.,
        }
    }
    fn inset(self) -> f64 {
        if self.custom.is_none() { 3. } else { 0. }
    }
    fn available(self) -> f64 {
        swift_max(0., self.size.x - self.inset() * 2.)
    }
    pub fn height(self) -> f64 {
        if self.fills_height {
            return self.size.y;
        }
        let natural = self
            .custom
            .map_or(if self.compact { 30. } else { 40. }, |c| c.height);
        if self.size.y > 0. {
            swift_min(natural, self.size.y)
        } else {
            natural
        }
    }
    fn contains(self, p: Point, reach: f64) -> bool {
        p.x >= -reach && p.y >= -reach && p.x < self.size.x + reach && p.y < self.size.y + reach
    }
}

impl Layout {
    pub fn set(&mut self, style: Style, labels: &[f64]) {
        if self.style == style && self.labels == labels {
            return;
        }
        self.style = style;
        self.labels.clear();
        self.labels.extend_from_slice(labels);
        self.widths.clear();
        let space = style.available();
        if style.overlapping {
            self.widths.extend(labels.iter().map(|w| w + 24.));
            self.maximum = 0.;
            return;
        }
        if let Some(c) = style.custom {
            self.widths.extend(
                labels
                    .iter()
                    .map(|w| swift_max(c.minimum, w.ceil() + c.inset * 2.)),
            );
        } else {
            self.widths.extend(labels.iter().map(|w| w + 32.));
            fit_widths(&mut self.widths, space, 6., &mut self.scratch);
        }
        self.maximum = swift_max(0., self.widths.iter().fold(0., |a, b| a + b) - space);
    }

    pub fn count(&self) -> usize {
        self.widths.len()
    }

    pub fn slots(&self, offset: f64) -> impl Iterator<Item = Frame> + '_ {
        let style = self.style;
        let inset = if style.overlapping { 0. } else { style.inset() };
        let mut start = if style.overlapping {
            0.
        } else {
            inset - offset
        };
        self.widths.iter().map(move |&width| {
            let x = if !style.rtl {
                start
            } else if style.overlapping {
                style.size.x - (start + width)
            } else {
                style.size.x - start - width
            };
            start += width;
            if style.overlapping {
                start -= 8.;
            }
            Frame {
                x,
                y: inset,
                width,
                height: style.height() - inset * 2.,
            }
        })
    }

    pub fn hit(&self, x: f64, slots: &[Frame]) -> Option<usize> {
        if self.style.custom.is_some() {
            return slots.iter().position(|s| x >= s.x && x < s.x + s.width);
        }
        if self.style.overlapping {
            return slots
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (center(a) - x).abs().total_cmp(&(center(b) - x).abs()))
                .map(|(i, _)| i);
        }
        slots
            .iter()
            .position(|s| {
                if self.style.rtl {
                    x >= s.x
                } else {
                    x < s.x + s.width
                }
            })
            .or_else(|| slots.len().checked_sub(1))
    }

    pub(crate) fn pill(&self, offset: f64, position: f64) -> Option<Frame> {
        let slot = self.selection(offset, position)?;
        let inset = match self.style.custom {
            Some(compact) => compact.selection,
            None if self.style.overlapping => 3.,
            None => return Some(slot),
        };
        Some(Frame {
            x: slot.x + inset,
            y: slot.y + inset,
            width: slot.width - inset * 2.,
            height: slot.height - inset * 2.,
        })
    }

    pub(crate) fn selection(&self, offset: f64, position: f64) -> Option<Frame> {
        let last = self.count().checked_sub(1)?;
        let clamped = swift_min(swift_max(position, 0.), last as f64);
        let lower = clamped.floor() as usize;
        let mut slots = self.slots(offset);
        let a = slots.nth(lower)?;
        let b = slots.next().unwrap_or(a);
        let progress = clamped - lower as f64;
        Some(Frame {
            x: a.x + (b.x - a.x) * progress,
            width: a.width + (b.width - a.width) * progress,
            ..a
        })
    }
}

pub fn fit_widths(widths: &mut [f64], space: f64, allowance: f64, scratch: &mut Vec<f64>) -> bool {
    let count = widths.len();
    let total = widths.iter().fold(0., |a, b| a + b);
    if count == 0 {
        return true;
    }
    if total > space + allowance {
        return false;
    }
    if total > space {
        let reduce = (total - space) / count as f64;
        for w in widths.iter_mut() {
            *w -= reduce;
        }
    } else {
        scratch.clear();
        scratch.extend_from_slice(widths);
        scratch.sort_unstable_by(|a, b| b.total_cmp(a));
        let mut remaining = space;
        let mut common = space;
        for (i, &width) in scratch.iter().enumerate() {
            common = remaining / (count - i) as f64;
            if width <= common {
                break;
            }
            remaining -= width;
        }
        for w in widths.iter_mut() {
            *w = swift_max(*w, common);
        }
    }
    let mut exact: f64 = 0.;
    let mut edge = 0.;
    for (i, w) in widths.iter_mut().enumerate() {
        exact += *w;
        let next = if i + 1 == count { space } else { exact.round() };
        *w = next - edge;
        edge = next;
    }
    true
}

pub fn selection_in(slots: &[Frame], position: f64) -> Option<Frame> {
    let last = slots.len().checked_sub(1)?;
    let clamped = swift_min(swift_max(position, 0.), last as f64);
    let lower = clamped.floor() as usize;
    let a = *slots.get(lower)?;
    let b = slots.get(lower + 1).copied().unwrap_or(a);
    let progress = clamped - lower as f64;
    Some(Frame {
        x: a.x + (b.x - a.x) * progress,
        width: a.width + (b.width - a.width) * progress,
        ..a
    })
}

fn pixel(value: f64, scale: f64) -> f64 {
    let scale = swift_max(1., scale);
    (value * scale).floor() / scale
}

fn center(f: &Frame) -> f64 {
    super::frame_midpoint(f.x, f.width)
}

pub fn position(x: f64, slots: &[Frame]) -> f64 {
    let direction = if slots.first().map_or(0., center) > slots.last().map_or(0., center) {
        -1.
    } else {
        1.
    };
    let x = x * direction;
    for (i, pair) in slots.windows(2).enumerate() {
        let high = center(&pair[1]) * direction;
        if x < high {
            let low = center(&pair[0]) * direction;
            return i as f64 + swift_max(0., x - low) / (high - low);
        }
    }
    slots.len().saturating_sub(1) as f64
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    None,
    Layout,
    Selection(f64, bool),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Press(Point),
    Drag(Point),
    Release(Point),
    Scroll(f64),
    Reveal(usize),
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transition {
    Immediate,
    Spring(f64),
    EaseOut(f64),
}
impl Transition {
    pub fn curve(self) -> Option<Curve> {
        match self {
            Self::Immediate => None,
            Self::Spring(duration) => Some(slide_curve(duration)),
            Self::EaseOut(duration) => Some(Curve::named("easeOut", duration, 0.)),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub index: usize,
    pub changed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movement {
    pub transition: Transition,
    pub fades_labels: bool,
}

struct Press {
    start: Point,
    index: usize,
    title_count: usize,
    offset: f64,
    can_scroll: bool,
    position: f64,
    moved: bool,
}

pub struct Segments {
    pub layout: Layout,
    pub choice: SegmentSelection,
    pub lifted: bool,
    pub scroll_offset: f64,
    pub position: Option<f64>,
    pub highlighted: Option<i64>,
    settles_at: f64,
    viewport: f64,
    tracking: Option<Press>,
    pressed_slots: Vec<Frame>,
    options: Option<u64>,
}

impl Default for Segments {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            choice: SegmentSelection::default(),
            lifted: false,
            scroll_offset: 0.,
            position: None,
            highlighted: None,
            settles_at: 0.,
            viewport: -1.,
            tracking: None,
            pressed_slots: Vec::new(),
            options: None,
        }
    }
}

impl Segments {
    pub fn reset(&mut self) {
        self.pressed_slots.clear();
        *self = Self {
            layout: std::mem::take(&mut self.layout),
            pressed_slots: std::mem::take(&mut self.pressed_slots),
            highlighted: self.highlighted,
            ..Default::default()
        };
    }
    pub fn tracking(&self) -> bool {
        self.tracking.is_some()
    }
    pub(super) fn follow_title_count(&mut self, count: usize) {
        self.follow(self.options, self.layout.style.overlapping, self.choice.index, count);
    }
    pub fn drop_tracking(&mut self) {
        self.tracking = None;
    }
    pub fn request(&mut self, id: Option<StringId>) {
        self.choice.requested_id = id;
    }
    pub fn selected(&self, id: StringId, index: usize) -> bool {
        self.choice
            .requested_id
            .map_or(self.choice.index == Some(index), |v| id == v)
    }

    pub fn follow(
        &mut self,
        steps: Option<u64>,
        overlapping: bool,
        index: Option<usize>,
        count: usize,
    ) -> (bool, Change) {
        let next = if overlapping { steps } else { None };
        let old = std::mem::replace(&mut self.options, next);
        if old != next || overlapping && self.tracking() && self.choice.index != index {
            self.choice.requested_id = None;
            return (true, self.cancel());
        }
        if let Some(press) = &mut self.tracking {
            if count < press.title_count {
                self.choice.followed_position = None;
                return (false, self.cancel());
            }
            press.title_count = count;
        }
        (false, Change::None)
    }

    pub fn apply(
        &mut self,
        index: Option<usize>,
        pos: Option<f64>,
        count: usize,
        resets: bool,
        clears: bool,
    ) -> Change {
        if self.tracking() {
            if index.is_some() || clears {
                self.choice.index = index;
            }
            return Change::Layout;
        }
        match self.choice.update(
            index,
            pos,
            self.position,
            count,
            self.layout.style.overlapping || clears,
            resets,
        ) {
            SelectionChange::Keep => Change::Layout,
            SelectionChange::Clear => {
                self.position = None;
                Change::Layout
            }
            SelectionChange::Move { target, animated } => {
                self.reveal(target);
                Change::Selection(target, animated)
            }
        }
    }

    pub fn reveal(&mut self, position: f64) {
        let style = self.layout.style;
        if style.overlapping {
            return;
        }
        let Some(slot) = self.layout.selection(self.scroll_offset, position) else {
            return;
        };
        let width = style.size.x;
        let inset = style.inset();
        let leading = if style.rtl {
            width - (slot.x + slot.width)
        } else {
            slot.x
        };
        if leading < inset || slot.width > style.available() {
            self.scroll_offset += leading - inset;
        } else if leading + slot.width > width - inset {
            self.scroll_offset += leading + slot.width - width + inset;
        }
    }

    pub fn scroll(&mut self, offset: f64) -> Change {
        let offset = swift_min(swift_max(0., offset), self.layout.maximum);
        if offset == self.scroll_offset {
            return Change::None;
        }
        self.scroll_offset = offset;
        Change::Layout
    }

    pub fn wheel(&mut self, x: f64, y: f64, shift: bool) -> Option<Change> {
        let delta = if shift && x == 0. { y } else { x };
        if !(self.layout.maximum > 0. && delta != 0. && delta.abs() >= y.abs()) {
            return None;
        }
        Some(self.scroll(self.scroll_offset - delta * if self.layout.style.rtl { -1. } else { 1. }))
    }

    pub fn fit_viewport(&mut self) -> f64 {
        if self.viewport != self.layout.style.size.x
            && let Some(i) = self.choice.index
            && i < self.layout.count()
        {
            self.reveal(i as f64);
        }
        self.viewport = self.layout.style.size.x;
        let max = self.layout.maximum;
        self.scroll_offset = swift_min(swift_max(0., self.scroll_offset), max);
        max
    }

    pub fn select(
        &mut self,
        position: f64,
        animated: bool,
        now: f64,
        reduce_motion: bool,
    ) -> Movement {
        let style = self.layout.style;
        let compact = style.custom.is_some();
        let springs = animated && (!style.overlapping && !compact || !reduce_motion);
        let moved = self.tracking.as_ref().is_some_and(|t| t.moved);
        let transition = if springs {
            let duration = style.custom.map_or(0.4, |s| s.spring);
            self.settles_at = now + duration;
            Transition::Spring(duration)
        } else if compact && moved && self.settles_at > now && !reduce_motion {
            Transition::EaseOut(0.1)
        } else {
            Transition::Immediate
        };
        self.position = Some(position);
        Movement {
            transition,
            fades_labels: springs || moved,
        }
    }

    pub fn keeps_settling(&self, now: f64) -> bool {
        self.layout.style.custom.is_some() && self.settles_at > now
    }

    pub fn highlight(&mut self) -> Option<(Option<i64>, Option<i64>)> {
        self.layout.style.custom?;
        let index = self
            .position
            .map(f64::round)
            .filter(|v| *v >= i64::MIN as f64 && *v < -(i64::MIN as f64))
            .map(|v| v as i64);
        if index == self.highlighted {
            return None;
        }
        Some((std::mem::replace(&mut self.highlighted, index), index))
    }

    pub fn press(&mut self, p: Point) -> bool {
        if self.layout.count() == 0
            || (self.tracking()
                && self.layout.style.custom.is_some()
                && !self
                    .layout
                    .slots(self.scroll_offset)
                    .any(|s| p.x >= s.x && p.x < s.x + s.width))
        {
            return false;
        }
        self.pressed_slots.clear();
        self.pressed_slots
            .extend(self.layout.slots(self.scroll_offset));
        let Some(index) = self.layout.hit(p.x, &self.pressed_slots) else {
            return false;
        };
        self.tracking = Some(Press {
            start: p,
            index,
            title_count: self.pressed_slots.len(),
            offset: self.scroll_offset,
            can_scroll: self.layout.maximum > 0.,
            position: index as f64,
            moved: false,
        });
        true
    }

    pub fn touch(&mut self, touch: Touch) -> Change {
        match touch {
            Touch::Press(p) if self.press(p) => self.lift(false),
            Touch::Press(_) => Change::None,
            Touch::Drag(p) => self.drag(p),
            Touch::Release(p) => self.release(p).1,
            Touch::Scroll(distance) => self.wheel(distance, 0., false).unwrap_or(Change::None),
            Touch::Reveal(index) if self.layout.maximum > 0. => {
                self.reveal(index as f64);
                Change::Layout
            }
            Touch::Reveal(_) => Change::None,
            Touch::Cancel => self.cancel(),
        }
    }

    pub fn lift(&mut self, permitted: bool) -> Change {
        let Some(t) = self.tracking.as_ref() else {
            return Change::None;
        };
        self.lifted = !t.can_scroll && permitted;
        if t.can_scroll || Some(t.index) == self.choice.index && !self.lifted {
            return Change::None;
        }
        Change::Selection(t.index as f64, true)
    }

    pub fn drag(&mut self, p: Point) -> Change {
        let Some(t) = self.tracking.as_mut() else {
            return Change::None;
        };
        let style = self.layout.style;
        let outside = style.custom.is_some() && !style.contains(p, 24.);
        t.moved |= (p.x - t.start.x).abs() > 2. || outside;
        if outside && !t.can_scroll {
            let previous = t.position;
            if let Some(i) = self.choice.index {
                t.position = i as f64;
            }
            return if t.position == previous {
                Change::None
            } else {
                Change::Selection(t.position, true)
            };
        }
        if !t.moved {
            return Change::None;
        }
        if t.can_scroll {
            let offset = t.offset + (t.start.x - p.x) * if style.rtl { -1. } else { 1. };
            return self.scroll(offset);
        }
        let Some(slot) = self.pressed_slots.get(t.index) else {
            return Change::None;
        };
        t.position = position(center(slot) + p.x - t.start.x, &self.pressed_slots);
        Change::Selection(t.position, false)
    }

    pub fn release(&mut self, p: Point) -> (Option<Pick>, Change) {
        let Some(t) = self.tracking.take() else {
            return (None, Change::None);
        };
        if t.can_scroll && t.moved {
            return (None, Change::None);
        }
        self.lifted = false;
        let x = t.position.round();
        if !(x >= 0. && x < self.pressed_slots.len() as f64) {
            return (None, Change::None);
        }
        let index = x as usize;
        let style = self.layout.style;
        let accepts = if style.custom.is_some() {
            style.contains(p, 24.)
        } else {
            style.overlapping || t.moved || style.contains(p, 0.)
        };
        if !accepts {
            return (None, self.restore());
        }
        let changed = Some(index) != self.choice.index;
        if !style.overlapping {
            self.choice.index = Some(index);
        }
        if index < self.layout.count() {
            self.reveal(index as f64);
        }
        let pick = (!(style.overlapping && t.moved && !changed)).then_some(Pick { index, changed });
        (pick, Change::Selection(index as f64, true))
    }

    pub fn cancel(&mut self) -> Change {
        if self.tracking.take().is_none() {
            return Change::None;
        }
        self.lifted = false;
        self.restore()
    }

    fn restore(&mut self) -> Change {
        if let Some(i) = self.choice.index {
            Change::Selection(i as f64, true)
        } else {
            self.position = None;
            Change::Layout
        }
    }
}

#[cfg(test)]
#[path = "segment_tests.rs"]
mod tests;
