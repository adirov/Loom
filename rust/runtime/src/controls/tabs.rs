use super::{Point, swift_max, swift_min};
use crate::model::Frame;

pub struct TabLayout<'a> {
    pub width: f64,
    pub rtl: bool,
    pub leading_frames: &'a [Frame],
    pub item_frames: &'a [Frame],
}

pub fn center(frame: Frame) -> f64 {
    super::frame_midpoint(frame.x, frame.width)
}

impl TabLayout<'_> {
    pub fn position(&self, x: f64) -> f64 {
        let x = if self.rtl { self.width - x } else { x };
        for (index, pair) in self.leading_frames.windows(2).enumerate() {
            let left = center(pair[0]);
            let right = center(pair[1]);
            if x < right {
                return index as f64
                    + swift_min(1., swift_max(0., (x - left) / swift_max(1., right - left)));
            }
        }
        self.leading_frames.len().saturating_sub(1) as f64
    }

    pub fn overshoot(&self, x: f64) -> f64 {
        let Some((&first, &last)) = self.item_frames.first().zip(self.item_frames.last()) else {
            return 0.;
        };
        let (left, right) = if self.rtl {
            (last, first)
        } else {
            (first, last)
        };
        if x < center(left) {
            return swift_max(x, swift_min(center(left), left.width / 2.)) - center(left);
        }
        if x > center(right) {
            swift_min(x, swift_max(center(right), self.width - right.width / 2.)) - center(right)
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TabGesture {
    pub start: Point,
    pub center: f64,
    pub source: usize,
    pub pressed_at: f64,
    pub held_position: Option<f64>,
    pub reorders: bool,
    pub position: f64,
    pub overshoot: f64,
    pub destination: usize,
    pub dragging: bool,
}

pub fn reordered_index(i: usize, source: usize, destination: usize, count: usize) -> usize {
    if i < count && source < count && destination < count {
        moved_index(i, source, destination)
    } else {
        i
    }
}

fn moved_index(i: usize, source: usize, destination: usize) -> usize {
    if i == source {
        destination
    } else if source < i && i <= destination {
        i - 1
    } else if destination <= i && i < source {
        i + 1
    } else {
        i
    }
}

impl TabGesture {
    pub fn new(
        start: Point,
        center: f64,
        source: usize,
        pressed_at: f64,
        held_position: Option<f64>,
    ) -> Self {
        Self {
            start,
            center,
            source,
            pressed_at,
            held_position,
            reorders: false,
            position: source as f64,
            overshoot: 0.,
            destination: source,
            dragging: false,
        }
    }

    pub fn drag(
        &mut self,
        point: Point,
        clock: f64,
        layout: &TabLayout<'_>,
        can_reorder: bool,
    ) -> Option<(bool, bool)> {
        let delta = point.x - self.start.x;
        if !(self.dragging || delta.abs() >= 3.) {
            return None;
        }
        let started = !self.dragging;
        if started {
            self.reorders = can_reorder && clock > self.pressed_at + 0.25;
        }
        let x = self.center + delta;
        let next = layout.position(x);
        if self.reorders {
            let direction = if next >= self.destination as f64 {
                1.
            } else {
                -1.
            };
            let target = layout
                .position(x - direction * if layout.rtl { -1. } else { 1. } * 4.)
                .round() as usize;
            if (target as f64 - self.destination as f64) * direction > 0. {
                self.destination = target;
            }
        }
        let changed = self.position != next;
        self.position = next;
        self.overshoot = layout.overshoot(x);
        self.dragging = true;
        Some((started, changed))
    }

    pub fn nearest(self, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        (self.position.round() as usize).min(count - 1)
    }

    pub fn slot(self, i: usize) -> usize {
        if self.reorders && self.dragging && self.source != i {
            self.moved_index(i)
        } else {
            i
        }
    }

    pub fn moved_index(self, i: usize) -> usize {
        moved_index(i, self.source, self.destination)
    }

    pub fn followed_position(self, i: usize) -> Option<f64> {
        if i != self.source {
            None
        } else if self.reorders && self.dragging {
            Some(self.position)
        } else {
            self.held_position
        }
    }
}

use crate::{
    model::Value,
    values::{Result, Values},
};

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub rtl: bool,
    pub overlap: f64,
}
#[derive(Default)]
pub struct Frames {
    geometry: Geometry,
    leading: Vec<Frame>,
    items: Vec<Frame>,
}

fn pixel_floor(scale: f64, v: f64) -> f64 {
    (v * scale).floor() / scale
}
impl Frames {
    pub fn update(&mut self, mut geometry: Geometry, count: usize) -> bool {
        geometry.scale = swift_max(1., geometry.scale);
        if self.geometry == geometry && self.items.len() == count {
            return false;
        }
        self.geometry = geometry;
        let Geometry {
            width,
            height,
            scale,
            rtl,
            overlap,
        } = geometry;
        self.leading.clear();
        self.items.clear();
        let inner = swift_max(0., width - 8. - overlap);
        for i in 0..count {
            let left = pixel_floor(scale, 4. + inner * i as f64 / count as f64);
            let right = pixel_floor(scale, 4. + inner * (i + 1) as f64 / count as f64 + overlap);
            let mut f = Frame {
                x: left,
                y: 4.,
                width: right - left,
                height: swift_max(0., height - 8.),
            };
            self.leading.push(f);
            if rtl {
                f.x = width - (f.x + f.width)
            }
            self.items.push(f);
        }
        true
    }
    pub fn layout(&self) -> TabLayout<'_> {
        TabLayout {
            width: self.geometry.width,
            rtl: self.geometry.rtl,
            leading_frames: &self.leading,
            item_frames: &self.items,
        }
    }
    pub fn item_center(
        &self,
        index: usize,
        width: f64,
        gesture: Option<TabGesture>,
    ) -> Option<f64> {
        if let Some(position) = gesture.and_then(|g| g.followed_position(index)) {
            return Some(center(
                self.layout().selection_frame(position, false, false),
            ));
        }
        let slot = gesture.map_or(index, |g| g.slot(index));
        Some(
            pixel_floor(
                self.geometry.scale,
                center(*self.items.get(slot)?) - width / 2.,
            ) + width / 2.,
        )
    }
    pub fn keeps_reorder(&self, p: Point) -> bool {
        p.x >= -16.
            && p.x < self.geometry.width + 16.
            && p.y >= -20.
            && p.y < self.geometry.height + 20.
    }
}
pub fn lifted(mut frame: Frame, native: bool) -> Frame {
    let dx = if native { 10. } else { 8. };
    frame.x -= dx;
    frame.y -= 8.;
    frame.width += dx * 2.;
    frame.height += 16.;
    frame
}
pub fn stretched(mut frame: Frame, scale: Point, translation: Point) -> Frame {
    frame.x += translation.x / swift_max(0.001, scale.x) / 3.;
    frame.y += translation.y / swift_max(0.001, scale.y) / 3.;
    frame
}
impl TabLayout<'_> {
    pub fn index(&self, x: f64) -> Option<usize> {
        let (first, rest) = self.item_frames.split_first()?;
        let mut best = (center(*first) - x).abs();
        let mut at = 0;
        for (i, &frame) in rest.iter().enumerate() {
            let d = (center(frame) - x).abs();
            if d < best {
                best = d;
                at = i + 1
            }
        }
        Some(at)
    }
    pub fn selection_frame(&self, position: f64, lift: bool, native: bool) -> Frame {
        let Some(last) = self.item_frames.len().checked_sub(1) else {
            return Frame::default();
        };
        let position = swift_min(last as f64, swift_max(0., position));
        let lower = position.floor() as usize;
        let t = position - lower as f64;
        let first = self.item_frames[lower];
        let second = self.item_frames[(lower + 1).min(last)];
        let frame = Frame {
            x: first.x + (second.x - first.x) * t,
            width: first.width + (second.width - first.width) * t,
            ..first
        };
        if lift { lifted(frame, native) } else { frame }
    }
    pub fn over(&self, item: Frame, index: usize, offset: f64) -> Frame {
        let width = self.item_frames.get(index).map_or(item.width, |f| f.width);
        Frame {
            x: center(item) + offset - width / 2.,
            width,
            ..item
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub selected: i64,
    pub reorder: bool,
    pub hidden: bool,
}
impl Settings {
    pub fn read(values: Values<'_>, value: Value) -> Result<Self> {
        let mut out = Self::default();
        if let Value::Record(r) = value {
            let (keys, items) = values.record(r)?;
            for (&k, &v) in keys.iter().zip(items) {
                match values.string(k)? {
                    "selected" => out.selected = values.integer(v).unwrap_or(0),
                    "reorder" => out.reorder = values.truth(v)?,
                    "hidden" => out.hidden = values.truth(v)?,
                    _ => (),
                }
            }
        }
        Ok(out)
    }
    fn clamped(self, count: usize) -> usize {
        (self.selected.max(0) as usize).min(count.saturating_sub(1))
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub selects: bool,
    pub rebuilds: bool,
    pub cancels: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    None,
    Still,
    Selects(bool),
    Reorders(bool),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Selected(usize),
    Repeated(usize),
}

#[derive(Default)]
pub struct State {
    pub elastic: bool,
    pub glass: bool,
    keys: Vec<u64>,
    ids: Vec<String>,
    size: Point,
    selected: usize,
    reorder: bool,
    gesture: Option<TabGesture>,
    preview: Option<usize>,
}

impl State {
    pub(super) fn keys(&self) -> &[u64] {
        &self.keys
    }
    pub(super) fn ids(&self) -> &[String] {
        &self.ids
    }
    pub fn size(&self) -> Point {
        self.size
    }
    pub fn count(&self) -> usize {
        self.keys.len()
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn allows_reordering(&self) -> bool {
        self.reorder
    }
    pub fn gesture(&self) -> Option<TabGesture> {
        self.gesture
    }
    pub fn preview(&self) -> Option<usize> {
        self.preview
    }
    pub fn stretches(&self) -> bool {
        self.elastic && (!self.reorder || self.glass && self.reordering().is_none())
    }
    pub fn reordering(&self) -> Option<TabGesture> {
        self.gesture.filter(|g| g.reorders && g.dragging)
    }
    pub fn selecting(&self) -> Option<TabGesture> {
        self.gesture.filter(|g| !g.reorders)
    }
    pub fn shown(&self) -> f64 {
        self.selecting()
            .map_or(self.selected as f64, |g| g.position)
    }
    pub fn change(
        &self,
        settings: Settings,
        size: Point,
        keys: &[u64],
        ids: &[&str],
        group_changed: bool,
    ) -> Change {
        let selects = settings.clamped(keys.len()) != self.selected;
        let reordered = keys != self.keys;
        let rebuilds = size != self.size
            || reordered
                && (keys.iter().any(|k| !self.keys.contains(k))
                    || self.keys.iter().any(|k| !keys.contains(k)));
        let interrupts =
            self.stretches() && !self.reorder && (selects || reordered || ids != self.ids);
        Change {
            selects,
            rebuilds,
            cancels: settings.hidden
                || rebuilds
                || group_changed
                || interrupts
                || settings.reorder != self.reorder,
        }
    }
    pub fn apply(&mut self, settings: Settings, size: Point, keys: &[u64], ids: &[&str]) {
        self.size = size;
        if self.keys != keys {
            self.keys.clear();
            self.keys.extend_from_slice(keys)
        }
        if self.ids != ids {
            self.ids.resize_with(ids.len(), String::new);
            for (id, &s) in self.ids.iter_mut().zip(ids) {
                if id != s {
                    id.clear();
                    id.push_str(s)
                }
            }
        }
        self.reorder = settings.reorder;
        self.selected = settings.clamped(keys.len());
    }
    pub fn remove_items(&mut self) {
        self.keys.clear();
        self.ids.clear()
    }
    pub fn press(
        &mut self,
        index: usize,
        at: Point,
        center: f64,
        resting: f64,
        timestamp: f64,
        layout: &TabLayout<'_>,
    ) {
        let held = (center != resting).then(|| layout.position(center));
        self.gesture = Some(TabGesture::new(at, center, index, timestamp, held));
    }
    pub fn drag(&mut self, p: Point, timestamp: f64, layout: &TabLayout<'_>) -> Drag {
        let can = self.reorder && self.count() > 1;
        let Some(g) = &mut self.gesture else {
            return Drag::None;
        };
        let Some((started, changed)) = g.drag(p, timestamp, layout, can) else {
            return Drag::Still;
        };
        if g.reorders {
            Drag::Reorders(started)
        } else {
            Drag::Selects(changed)
        }
    }
    pub fn end(&mut self) -> Option<TabGesture> {
        self.gesture.take()
    }
    pub fn choose(&mut self, g: TabGesture) -> Choice {
        let next = g.nearest(self.count());
        if next == self.selected {
            return Choice::Repeated(next);
        }
        self.selected = next;
        Choice::Selected(next)
    }
    pub fn reorder(&mut self, g: TabGesture) {
        self.selected = reordered_index(self.selected, g.source, g.destination, self.count());
    }
    pub fn update_preview(&mut self) -> Option<isize> {
        let next = self.selecting().map(|g| g.nearest(self.count()));
        if self.preview == next {
            return None;
        }
        self.preview = next;
        Some(next.map_or(-1, |i| i as isize))
    }
    pub fn item_scale(&self, index: usize, native: bool, reduced: bool) -> f64 {
        if !native
            && !reduced
            && self
                .selecting()
                .is_some_and(|g| g.nearest(self.count()) == index)
        {
            1.15
        } else {
            1.
        }
    }
}
#[cfg(test)]
#[path = "tab_tests.rs"]
mod tests;
