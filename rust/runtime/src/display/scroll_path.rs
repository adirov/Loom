use std::collections::HashMap;

use super::{affine::Affine, effects::Fields};
use crate::{
    identity::InstanceId,
    layout::{
        page::PageLayout,
        tree::{NIL, bit},
    },
    model::{Frame, Value},
    values::Result,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollPath {
    offset: f64,
    stops: Vec<f64>,
    places: Vec<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PathShift {
    pub is_mirrored: bool,
    pinned: bool,
    pub scale: f64,
    pub shift: [f64; 2],
    pub opacity: Option<f64>,
}

impl PathShift {
    pub fn corner(&self, frame: Frame) -> [f64; 2] {
        [if self.is_mirrored { frame.x + frame.width } else { frame.x }, frame.y]
    }

    pub fn scaled(&self, frame: Frame) -> Option<Affine> {
        let [x, y] = self.corner(frame);
        (self.scale != 1.).then(|| Affine::moved(-x, -y).then(Affine::scaled(self.scale, self.scale)).then(Affine::moved(x, y)))
    }

    pub fn moved(&self, pose: Option<Affine>) -> Option<Affine> {
        joined(pose, (self.pinned || self.shift != [0.; 2]).then(|| Affine::moved(self.shift[0], self.shift[1])))
    }

    pub fn around(&self, pose: Option<Affine>, frame: Frame) -> Option<Affine> {
        joined(self.scaled(frame), self.moved(pose))
    }
}

pub(super) fn joined(first: Option<Affine>, next: Option<Affine>) -> Option<Affine> {
    match (first, next) {
        (Some(first), Some(next)) => Some(first.then(next)),
        (one, other) => one.or(other),
    }
}

fn numbers(fields: &Fields<'_>, name: &str) -> Result<Option<Vec<f64>>> {
    let Some(list) = fields.list(name)? else { return Ok(None) };
    Ok(list.iter().map(|&value| fields.values.double(value).filter(|n| n.is_finite())).collect())
}

impl ScrollPath {
    pub(super) fn still() -> Self {
        Self { offset: 0., stops: vec![0.], places: vec![Place { x: 0., y: 0., scale: 1., opacity: 1. }] }
    }

    pub(super) fn read(fields: &Fields<'_>) -> Result<Option<Self>> {
        let offset = fields.find("offset")?.and_then(|value| fields.values.double(value)).filter(|n| n.is_finite());
        let (Some(offset), Some(stops)) = (offset, numbers(fields, "at")?) else { return Ok(None) };
        if stops.is_empty() || !stops.is_sorted_by(|a, b| a < b) {
            return Ok(None);
        }
        let mut places = vec![Place { x: 0., y: 0., scale: 1., opacity: 1. }; stops.len()];
        let channels: [(&str, fn(&mut Place) -> &mut f64); 4] = [
            ("x", |place| &mut place.x),
            ("y", |place| &mut place.y),
            ("scale", |place| &mut place.scale),
            ("opacity", |place| &mut place.opacity),
        ];
        for (name, channel) in channels {
            if fields.find(name)?.is_none_or(|value| value == Value::Null) {
                continue;
            }
            let Some(list) = numbers(fields, name)?.filter(|list| list.len() == stops.len()) else { return Ok(None) };
            for (place, value) in places.iter_mut().zip(list) {
                *channel(place) = value;
            }
        }
        Ok(Some(Self { offset, stops, places }))
    }

    pub fn from_samples(offset: f64, samples: &[f64]) -> Option<Self> {
        if samples.is_empty() || samples.len() % 5 != 0 || !offset.is_finite() || !samples.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut stops = Vec::with_capacity(samples.len() / 5);
        let mut places = Vec::with_capacity(stops.capacity());
        for point in samples.chunks_exact(5) {
            if stops.last().is_some_and(|last| *last >= point[0]) { return None; }
            stops.push(point[0]);
            places.push(Place { x: point[1], y: point[2], scale: point[3], opacity: point[4] });
        }
        Some(Self { offset, stops, places })
    }

    pub fn sample(&self, offset: f64) -> [f64; 4] {
        let p = self.place(offset);
        [p.x, p.y, p.scale, p.opacity]
    }

    pub fn ride(&self, offsets: &[f64], mut emit: impl FnMut(usize, [f64; 4])) -> (bool, bool, bool) {
        let base = self.place(self.offset);
        let (mut moves, mut scales, mut fades) = (false, false, false);
        let mut last = None;
        let mut current = offsets.first().map(|&y| self.place(y));
        for (index, _) in offsets.iter().enumerate() {
            let Some(shown) = current else { break };
            let next = offsets.get(index + 1).map(|&y| self.place(y));
            if current != last || current != next {
                let change = Self::shift(base, shown, false);
                moves |= shown != base;
                scales |= change.scale != 1.;
                fades |= change.opacity.is_some();
                emit(index, [change.shift[0], change.shift[1], change.scale, shown.opacity]);
            }
            last = current;
            current = next;
        }
        (moves, scales, fades)
    }

    fn place(&self, offset: f64) -> Place {
        let next = self.stops.partition_point(|&stop| stop <= offset);
        let Some(&to) = self.places.get(next) else { return self.places[self.places.len() - 1] };
        if next == 0 {
            return to;
        }
        let from = self.places[next - 1];
        let part = (offset - self.stops[next - 1]) / (self.stops[next] - self.stops[next - 1]);
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Place {
            x: mix(from.x, to.x),
            y: mix(from.y, to.y),
            scale: mix(from.scale, to.scale),
            opacity: mix(from.opacity, to.opacity),
        }
    }

    fn change(&self, offset: f64, is_mirrored: bool) -> Option<PathShift> {
        let (base, shown) = (self.place(self.offset), self.place(offset));
        if shown == base {
            return None;
        }
        Some(Self::shift(base, shown, is_mirrored))
    }

    fn shift(base: Place, shown: Place, is_mirrored: bool) -> PathShift {
        let across = shown.x - base.x;
        PathShift {
            is_mirrored,
            pinned: false,
            scale: if base.scale > 0. { shown.scale / base.scale } else { 1. },
            shift: [if is_mirrored { -across } else { across }, shown.y - base.y],
            opacity: (shown.opacity != base.opacity).then_some(shown.opacity),
        }
    }
}

impl PageLayout {
    pub(crate) fn follow_other_page(&mut self, offset: Option<Option<f64>>) -> bool {
        if self.other_page_offset == offset {
            return false;
        }
        self.other_page_offset = offset;
        let elements = self.effects.scroll_paths();
        elements.iter().for_each(|&e| self.repaint(e));
        !elements.is_empty()
    }

    pub(crate) fn follow_page(&mut self) {
        if let Some(offset) = self.other_page_offset {
            self.page_offset = offset;
            return;
        }
        let root = Some(self.root()).filter(|&root| root != NIL && self.effects.has_scroll_paths());
        self.page_offset = root.and_then(|root| self.first_scroll(root)).map(|e| self.layout.tree.offset(e).y);
    }

    pub(crate) fn place_pins(&mut self, pins: &HashMap<InstanceId, f64>) -> bool {
        if self.pin_shifts == *pins {
            return false;
        }
        let mut old = std::mem::take(&mut self.pin_shifts);
        for (&id, &shift) in pins {
            if old.get(&id) != Some(&shift)
                && let Some(e) = self.live(id)
            {
                self.repaint(e);
            }
        }
        for &id in old.keys() {
            if !pins.contains_key(&id)
                && let Some(e) = self.live(id)
            {
                self.repaint(e);
            }
        }
        old.clone_from(pins);
        self.pin_shifts = old;
        true
    }

    pub(crate) fn path_shift(&self, e: u32) -> Option<PathShift> {
        let path = self.scroll_shift(e);
        if self.pin_shifts.is_empty() {
            return path;
        }
        let Some(&down) = self.pin_shifts.get(&self.identity(e)) else { return path };
        let mut pin = path.unwrap_or(PathShift { is_mirrored: false, pinned: false, scale: 1., shift: [0.; 2], opacity: None });
        pin.pinned = true;
        pin.shift[1] += down;
        Some(pin)
    }

    pub(crate) fn scroll_shift(&self, e: u32) -> Option<PathShift> {
        let path = self.effects.get(&e)?.scroll_path()?;
        path.change(self.page_offset?, self.layout.tree.n(e).has(bit::MIRRORED))
    }

    pub fn mounted_scroll_path(&self, e: u32) -> Option<(f64, Option<f64>)> {
        self.scroll_shift(e).map(|path| (path.scale, path.opacity))
    }

    pub fn scroll_path_transform(&self, e: u32) -> Option<(Frame, [f64; 2], f64, bool)> {
        let root = Some(self.root()).filter(|&root| root != NIL && self.effects.has_scroll_paths())?;
        let path = self.effects.get(&e)?.scroll_path()?;
        let offset = self.first_scroll(root).map(|s| self.layout.tree.offset(s).y)?;
        let shift = path.change(offset, self.layout.tree.n(e).has(bit::MIRRORED))?;
        Some((self.layout.tree.n(e).frame, shift.shift, shift.scale, shift.is_mirrored))
    }
}
