use crate::stroke::Segment;
use crate::swift;
use crate::timing::{Playback, Timing};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    PositionX,
    PositionY,
    Opacity,
}

impl Property {
    fn index(self) -> usize {
        self as usize
    }

    fn constrained(self, value: f64) -> f64 {
        if self == Self::Opacity { swift::min(1.0, swift::max(0.0, value)) } else { value }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerId {
    index: u32,
    generation: u32,
}

impl LayerId {
    pub fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }

    pub fn index(self) -> u32 {
        self.index
    }

    pub fn generation(self) -> u32 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerState {
    pub position_x: f64,
    pub position_y: f64,
    pub opacity: f64,
}

impl Default for LayerState {
    fn default() -> Self {
        Self { position_x: 0.0, position_y: 0.0, opacity: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    pub time: f64,
    pub value: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frames {
    pub keyframes: Vec<Keyframe>,
    pub segments: Option<Vec<Segment>>,
}

impl Frames {
    fn is_valid(&self) -> bool {
        if self.segments.as_ref().is_some_and(|segments| segments.len() != self.keyframes.len() + 1) {
            return false;
        }
        let mut last = 0.0;
        for frame in &self.keyframes {
            if !(frame.time > last && frame.time < 1.0 && frame.value.is_finite()) {
                return false;
            }
            last = frame.time;
        }
        true
    }

    fn segment(&self, at: usize) -> Segment {
        self.segments.as_ref().map_or(Segment::Linear, |segments| segments[at])
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    pub layer: LayerId,
    pub property: Property,
    pub destination: f64,
    pub timing: Option<Timing>,
    pub frames: Option<Arc<Frames>>,
    pub token: Option<u64>,
}

impl Change {
    fn is_valid(&self) -> bool {
        self.destination.is_finite()
            && self.timing.is_none_or(|timing| timing.is_playable())
            && self.frames.as_ref().is_none_or(|frames| frames.is_valid())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Update {
    pub layer: LayerId,
    pub property: Property,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Completion {
    pub token: u64,
    pub finished: bool,
}

#[derive(Debug, Default)]
pub struct Output {
    pub updates: Vec<Update>,
    pub models: Vec<Update>,
    pub completions: Vec<Completion>,
}

impl Output {
    pub fn clear(&mut self) {
        self.updates.clear();
        self.models.clear();
        self.completions.clear();
    }
}

#[derive(Clone, Copy, Debug)]
struct Layer {
    model: [f64; 3],
    presentation: [f64; 3],
    attached: bool,
    generation: u32,
}

const NONE: u32 = u32::MAX;

#[derive(Debug)]
struct Track {
    timing: Playback,
    start: f64,
    end: f64,
    from: f64,
    to: f64,
    token: Option<u64>,
    frames: Option<Arc<Frames>>,
    hint: u32,
    layer: u32,
    property: Property,
    group: u64,
}

impl Track {
    fn slot(&self) -> usize {
        self.layer as usize * 3 + self.property.index()
    }

    #[inline(always)]
    fn value(&mut self, fraction: f64) -> f64 {
        let value = match &self.frames {
            None => self.from * (1.0 - fraction) + self.to * fraction,
            Some(frames) => interpolate(frames, &mut self.hint, (self.from, self.to), fraction),
        };
        if value.is_finite() { self.property.constrained(value) } else { self.from }
    }
}

fn interpolate(frames: &Frames, hint: &mut u32, (from, to): (f64, f64), fraction: f64) -> f64 {
    let keys = &frames.keyframes;
    let low = if fraction.is_nan() { searched(keys, fraction) } else { located(keys, fraction, *hint as usize) };
    *hint = low as u32;
    let a = if low == 0 { Keyframe { time: 0.0, value: from } } else { keys[low - 1] };
    let b = if low == keys.len() { Keyframe { time: 1.0, value: to } } else { keys[low] };
    let t = frames.segment(low).progress(fraction, a.time, b.time);
    a.value * (1.0 - t) + b.value * t
}

#[derive(Debug, Default)]
pub struct Timeline {
    layers: Vec<Layer>,
    time: f64,
    tracks: Vec<Track>,
    last: Vec<u32>,
    starts: Vec<f64>,
    touched: Vec<u32>,
    valid: Vec<bool>,
    free: Vec<u32>,
    groups: u64,
}

#[inline(always)]
fn present(layers: &mut [Layer], layer: usize, property: Property, value: f64, out: &mut Output) {
    let shown = &mut layers[layer].presentation[property.index()];
    if value != *shown {
        *shown = value;
        let id = LayerId { index: layer as u32, generation: layers[layer].generation };
        out.updates.push(Update { layer: id, property, value });
    }
}

#[inline]
fn finish(token: Option<u64>, finished: bool, out: &mut Output) {
    if let Some(token) = token {
        out.completions.push(Completion { token, finished });
    }
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_animations(&self) -> bool {
        !self.tracks.is_empty()
    }

    pub fn running(&self) -> usize {
        self.tracks.len()
    }

    pub fn make_layer(&mut self, state: LayerState) -> LayerId {
        let sane = |value: f64, fallback: f64| if value.is_finite() { value } else { fallback };
        let opacity = if state.opacity.is_finite() { Property::Opacity.constrained(state.opacity) } else { 1.0 };
        let values = [sane(state.position_x, 0.0), sane(state.position_y, 0.0), opacity];
        let Some(index) = self.free.pop() else {
            self.layers.push(Layer { model: values, presentation: values, attached: true, generation: 0 });
            return LayerId { index: self.layers.len() as u32 - 1, generation: 0 };
        };
        let layer = &mut self.layers[index as usize];
        (layer.model, layer.presentation, layer.attached) = (values, values, true);
        LayerId { index, generation: layer.generation }
    }

    fn resolve(&self, layer: LayerId) -> Option<usize> {
        let found = self.layers.get(layer.index as usize)?;
        (found.attached && found.generation == layer.generation).then_some(layer.index as usize)
    }

    pub fn model(&self, layer: LayerId, property: Property) -> Option<f64> {
        Some(self.layers[self.resolve(layer)?].model[property.index()])
    }

    pub fn presentation(&self, layer: LayerId, property: Property) -> Option<f64> {
        Some(self.layers[self.resolve(layer)?].presentation[property.index()])
    }

    pub fn is_attached(&self, layer: LayerId) -> bool {
        self.resolve(layer).is_some()
    }

    pub fn remove(&mut self, layer: LayerId, out: &mut Output) {
        let Some(index) = self.resolve(layer) else { return };
        let found = &mut self.layers[index];
        found.attached = false;
        found.generation = found.generation.wrapping_add(1);
        self.free.push(index as u32);
        self.tracks.retain(|track| {
            let gone = track.layer as usize == index;
            if gone {
                finish(track.token, false, out);
            }
            !gone
        });
    }

    pub fn footprint(&self) -> usize {
        use std::mem::size_of;
        self.layers.capacity() * size_of::<Layer>()
            + self.tracks.capacity() * size_of::<Track>()
            + self.last.capacity() * size_of::<u32>()
            + self.starts.capacity() * size_of::<f64>()
            + self.touched.capacity() * size_of::<u32>()
            + self.valid.capacity()
            + self.free.capacity() * size_of::<u32>()
    }

    #[inline]
    pub fn advance(&mut self, timestamp: f64, out: &mut Output) {
        self.commit(timestamp, &[], out);
    }

    #[inline]
    pub fn commit(&mut self, timestamp: f64, changes: &[Change], out: &mut Output) {
        if !timestamp.is_finite() {
            for change in changes {
                finish(change.token, false, out);
            }
            return;
        }
        self.time = swift::max(self.time, timestamp);
        match changes {
            [] => {
                if !self.tracks.is_empty() {
                    settle_tracks(&mut self.tracks, &mut self.layers, self.time, out, |_, _| false);
                }
            }
            [change] => {
                let valid = self.resolve(change.layer).is_some() && change.is_valid();
                let start = if self.tracks.is_empty() {
                    None
                } else {
                    let slot = valid.then(|| change.layer.index as usize * 3 + change.property.index());
                    self.settle_one(slot, out)
                };
                if valid {
                    self.apply(change, start, &mut None, out);
                } else {
                    finish(change.token, false, out);
                }
            }
            _ => self.commit_batch(changes, out),
        }
    }

    fn commit_batch(&mut self, changes: &[Change], out: &mut Output) {
        let has_tracks = !self.tracks.is_empty();
        self.prepare(changes, has_tracks);
        if has_tracks {
            self.settle_batch(out);
        }
        let mut grouped = None;
        for (index, change) in changes.iter().enumerate() {
            let Some(layer) = self.resolve(change.layer) else {
                finish(change.token, false, out);
                continue;
            };
            let slot = layer * 3 + change.property.index();
            if self.last[slot] != index as u32 || !self.valid[index] {
                finish(change.token, false, out);
                continue;
            }
            let start = (has_tracks && !self.starts[slot].is_nan()).then(|| self.starts[slot]);
            self.apply(change, start, &mut grouped, out);
        }
        for slot in self.touched.drain(..) {
            self.last[slot as usize] = NONE;
            if has_tracks {
                self.starts[slot as usize] = f64::NAN;
            }
        }
    }

    #[inline(always)]
    fn apply(&mut self, change: &Change, start: Option<f64>, grouped: &mut Option<Timing>, out: &mut Output) {
        let now = self.time;
        let layer = change.layer.index as usize;
        let from = start.unwrap_or_else(|| self.layers[layer].presentation[change.property.index()]);
        let to = change.property.constrained(change.destination);
        self.layers[layer].model[change.property.index()] = to;
        out.models.push(Update { layer: change.layer, property: change.property, value: to });
        match change.timing {
            Some(timing) if timing.duration > 0.0 && (change.frames.as_ref().is_some_and(|frames| !frames.keyframes.is_empty()) || from != to) => {
                let end = (now + (timing.delay + timing.duration)).next_down().next_down();
                if *grouped != Some(timing) {
                    self.groups += 1;
                    *grouped = Some(timing);
                }
                self.tracks.push(Track {
                    timing: timing.playback(),
                    start: now,
                    end,
                    from,
                    to,
                    token: change.token,
                    frames: change.frames.clone(),
                    hint: 0,
                    layer: layer as u32,
                    property: change.property,
                    group: self.groups - 1,
                });
                if start.is_some() {
                    present(&mut self.layers, layer, change.property, from, out);
                }
            }
            _ => {
                present(&mut self.layers, layer, change.property, to, out);
                finish(change.token, true, out);
            }
        }
    }

    fn prepare(&mut self, changes: &[Change], needs_starts: bool) {
        let slots = self.layers.len() * 3;
        if self.last.len() < slots {
            self.last.resize(slots, NONE);
        }
        if needs_starts && self.starts.len() < slots {
            self.starts.resize(slots, f64::NAN);
        }
        self.valid.clear();
        self.valid.extend(changes.iter().map(Change::is_valid));
        for (index, change) in changes.iter().enumerate() {
            let Some(layer) = self.resolve(change.layer) else { continue };
            let slot = layer * 3 + change.property.index();
            if self.last[slot] == NONE {
                self.touched.push(slot as u32);
            }
            self.last[slot] = index as u32;
        }
    }

    fn settle_one(&mut self, replacing: Option<usize>, out: &mut Output) -> Option<f64> {
        let mut start = None;
        settle_tracks(&mut self.tracks, &mut self.layers, self.time, out, |track, value| {
            if replacing == Some(track.slot()) {
                start = Some(value);
                return true;
            }
            false
        });
        start
    }

    fn settle_batch(&mut self, out: &mut Output) {
        settle_tracks(&mut self.tracks, &mut self.layers, self.time, out, |track, value| {
            let slot = track.slot();
            let index = self.last[slot];
            if index == NONE || !self.valid[index as usize] {
                return false;
            }
            self.starts[slot] = value;
            true
        });
    }
}

#[inline(never)]
fn settle_tracks(tracks: &mut Vec<Track>, layers: &mut [Layer], now: f64, out: &mut Output, mut replace: impl FnMut(&Track, f64) -> bool) {
    let (mut known, mut fraction) = (u64::MAX, 0.0);
    let mut kept = 0;
    for read in 0..tracks.len() {
        let track = &mut tracks[read];
        let done = now > track.start && now >= track.end;
        let value = if done {
            track.to
        } else {
            if known != track.group {
                fraction = track.timing.progress(now - track.start);
                known = track.group;
            }
            track.value(fraction)
        };
        if replace(track, value) {
            finish(track.token, done, out);
            continue;
        }
        present(layers, track.layer as usize, track.property, value, out);
        if done {
            finish(track.token, true, out);
        } else {
            if kept != read {
                tracks.swap(kept, read);
            }
            kept += 1;
        }
    }
    tracks.truncate(kept);
    if tracks.capacity() > 1024 && tracks.len() < tracks.capacity() / 4 {
        tracks.shrink_to(tracks.len() * 2);
    }
}

fn located(frames: &[Keyframe], fraction: f64, hint: usize) -> usize {
    let fits = |at: usize| (at == 0 || frames[at - 1].time < fraction) && (at == frames.len() || frames[at].time >= fraction);
    [hint, hint + 1].into_iter().find(|&at| at <= frames.len() && fits(at)).unwrap_or_else(|| frames.partition_point(|frame| frame.time < fraction))
}

fn searched(frames: &[Keyframe], fraction: f64) -> usize {
    let (mut low, mut high) = (0, frames.len());
    while high - low > 8 {
        let mid = low + (high - low) / 2;
        if fraction <= frames[mid].time {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    while low < high && frames[low].time < fraction {
        low += 1;
    }
    low
}
