use crate::media_clock::{MediaClock, MediaEvent, MediaShown, MediaSource, MediaTimeline};
use std::collections::{HashMap, HashSet, VecDeque};

#[path = "reel.rs"]
mod reel;
pub use reel::Reel;

pub const MAX_FRAME_SIDE: u32 = 16_384;
pub const MAX_FRAME_BYTES: usize = 256 << 20;
pub const MAX_ROW_BYTES: usize = MAX_FRAME_SIDE as usize * 4 + 4096;
pub const MAX_BATCH_FRAMES: usize = 4;
pub const MAX_BATCH_STEP: usize = 2;
pub const MAX_FRAME_INDEX: usize = 100_000;
pub const FRAME_RATES: std::ops::RangeInclusive<u32> = 1..=240;
pub const SHOWN_RATE: u32 = 60;
pub const STORE_BYTES: usize = 64 << 20;
pub const MAX_KEY_BYTES: usize = 4096;
const BATCH_BYTES: usize = 1 << 20;
const KEEP_SECONDS: f64 = 2.;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FrameKey {
    pub key: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameAsk {
    Open { key: String },
    Frames { request: u64, frame: FrameKey, first: usize, count: usize, step: usize },
    Close { key: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    pub rate: u32,
    pub tintable: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FramePixels {
    pub row_bytes: usize,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameShown {
    pub index: Option<usize>,
    pub moves: bool,
    pub identical_frames: bool,
    pub tintable: bool,
    pub events: Vec<MediaEvent>,
}

enum SourceState {
    Opening,
    Ready(FrameInfo, MediaTimeline),
    Failed,
}

struct Source {
    state: SourceState,
    used: f64,
}

#[derive(Clone, Copy)]
struct Batch {
    request: u64,
    first: usize,
    count: usize,
    step: usize,
}

struct Pictures<P> {
    frames: HashMap<usize, (P, usize)>,
    asked: Option<Batch>,
    latest: Option<usize>,
    on_screen: Option<usize>,
    failed: bool,
    tintable: bool,
    loops: bool,
    identical_frames: bool,
    total: usize,
    used: f64,
}

impl<P> Default for Pictures<P> {
    fn default() -> Self {
        Self { frames: HashMap::new(), asked: None, latest: None, on_screen: None, failed: false, tintable: false, loops: false, identical_frames: false, total: 0, used: 0. }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ClockId {
    Shared(String),
    Own(u64, u64),
}

#[derive(Default)]
struct Clock {
    clock: MediaClock,
    at: f64,
    shown: Option<MediaShown>,
}

struct Element {
    clock: ClockId,
    frame: FrameKey,
    picture: Option<(FrameKey, usize)>,
    index: Option<usize>,
    ahead: Vec<usize>,
    turn: u64,
    told: Option<String>,
    has_failed: bool,
}

pub struct FrameStore<P = FramePixels> {
    sources: HashMap<String, Source>,
    pictures: HashMap<FrameKey, Pictures<P>>,
    clocks: HashMap<ClockId, Clock>,
    elements: HashMap<(u64, u64), Element>,
    asks: VecDeque<FrameAsk>,
    request: u64,
    bytes: usize,
    turns: HashMap<u64, u64>,
    refused: HashMap<(u64, u64), (String, u64)>,
    now: f64,
    is_active: bool,
    is_reduced: bool,
    playing: HashMap<(u64, u64), reel::Playing>,
}

impl<P> Default for FrameStore<P> {
    fn default() -> Self {
        Self {
            sources: HashMap::new(),
            pictures: HashMap::new(),
            clocks: HashMap::new(),
            elements: HashMap::new(),
            asks: VecDeque::new(),
            request: 0,
            bytes: 0,
            turns: HashMap::new(),
            refused: HashMap::new(),
            now: 0.,
            is_active: false,
            is_reduced: false,
            playing: HashMap::new(),
        }
    }
}

pub fn frame_key(name: &str) -> Option<&str> {
    let mut parts = name.strip_prefix("frames:")?.split(':');
    let key = parts.next().filter(|key| !key.is_empty())?;
    parts.next().filter(|mode| ["loop", "once", "still"].contains(mode))?;
    let is_option = |part: &str| {
        ["tint", "paused", "keep"].contains(&part)
            || part.split_once('=').is_some_and(|(name, _)| ["count", "end", "from", "to", "rate", "play", "at"].contains(&name))
    };
    parts.all(is_option).then_some(key)
}

fn end_frame(source: &MediaSource<'_>, (first, last): (usize, usize)) -> usize {
    if source.has("end=first") { first } else { last }
}

fn is_over(source: &MediaSource<'_>, (first, last): (usize, usize), rate: u32, elapsed: f64) -> bool {
    !source.repeats() && elapsed >= (last - first + 1) as f64 / f64::from(rate) * f64::from(source.passes())
}

fn batch_capacity(frame: &FrameKey) -> usize {
    let bytes = frame.width as usize * 4 * frame.height as usize;
    MAX_BATCH_FRAMES.min((BATCH_BYTES / bytes).max(1))
}

fn upcoming(from: usize, step: usize, (first, last): (usize, usize), repeats: bool, count: usize) -> Vec<usize> {
    let mut list = vec![from];
    let mut index = from;
    while list.len() < count {
        index += step;
        if index > last {
            if !repeats {
                break;
            }
            index = first;
        }
        if list.contains(&index) {
            break;
        }
        list.push(index);
    }
    list
}

impl FrameStore {
    pub fn deliver(&mut self, request: u64, row_bytes: usize, bytes: &[u8]) -> bool {
        self.deliver_with(request, row_bytes, bytes, |_, bytes| Some(FramePixels { row_bytes, bytes: bytes.to_vec() }))
    }
}

impl<P> FrameStore<P> {
    pub fn begin(&mut self, owner: u64, now: f64, is_active: bool, is_reduced: bool) {
        *self.turns.entry(owner).or_default() += 1;
        (self.now, self.is_active, self.is_reduced) = (now, is_active, is_reduced);
    }

    pub fn show(&mut self, owner: u64, element: u64, name: &str, width: u32, height: u32) -> FrameShown {
        let mut shown = FrameShown { index: None, moves: false, identical_frames: false, tintable: false, events: Vec::new() };
        let Some(source) = MediaSource::read(name) else { return shown };
        let Some(key) = frame_key(name).filter(|key| key.len() <= MAX_KEY_BYTES) else {
            let turn = self.turns.get(&owner).copied().unwrap_or(0);
            if self.refused.insert((owner, element), (name.to_owned(), turn)).is_none_or(|(before, _)| before != name) {
                shown.events.push(MediaEvent::Failed);
            }
            return shown;
        };
        self.refused.remove(&(owner, element));
        if !(1..=MAX_FRAME_SIDE).contains(&width)
            || !(1..=MAX_FRAME_SIDE).contains(&height)
            || width as usize * 4 * height as usize > MAX_FRAME_BYTES
        {
            return shown;
        }
        let frame = FrameKey { key: key.to_owned(), width, height };
        let (now, turn) = (self.now, self.turns.get(&owner).copied().unwrap_or(0));
        let element = (owner, element);
        let asks = &mut self.asks;
        let opened = self.sources.entry(frame.key.clone()).or_insert_with(|| {
            asks.push_back(FrameAsk::Open { key: frame.key.clone() });
            Source { state: SourceState::Opening, used: now }
        });
        opened.used = now;
        let pictures = self.pictures.entry(frame.clone()).or_default();
        pictures.used = now;
        shown.tintable = pictures.tintable;
        let id = if source.repeats() { ClockId::Shared(name.to_owned()) } else { ClockId::Own(owner, element.1) };
        if matches!(id, ClockId::Own(..)) && self.elements.get(&element).is_some_and(|known| known.frame.key != frame.key) {
            self.clocks.remove(&id);
        }
        let previous = self.elements.get(&element).filter(|known| known.frame == frame && known.clock == id);
        let mut index = previous.and_then(|known| known.index);
        let mut told = self.elements.get(&element).and_then(|known| known.told.clone());
        let mut has_failed = self.elements.get(&element).is_some_and(|known| known.has_failed && known.frame.key == frame.key);
        let mut ahead = Vec::new();
        let mut total = None;
        if let SourceState::Ready(info, timeline) = &opened.state
            && let Some(range @ (first, _)) = source.range(info.frames)
        {
            total = Some(info.frames);
            (pictures.tintable, shown.tintable) = (info.tintable, info.tintable);
            pictures.identical_frames &= pictures.total == info.frames;
            (pictures.loops, pictures.total) = (pictures.loops || source.repeats(), info.frames);
            let holds = self.is_reduced && source.repeats();
            let every = info.rate.div_ceil(source.rate().map_or(SHOWN_RATE, |rate| rate.clamp(1, SHOWN_RATE))).max(1) as usize;
            let waits = !self.clocks.contains_key(&id) && !pictures.frames.contains_key(&first);
            let (wanted, plays) = if waits {
                let resting = source.resting(range);
                let stands = resting.is_some() || ["paused", "manual"].iter().any(|flag| source.has(flag));
                (resting.unwrap_or(first), self.is_active && !holds && !stands && info.frames > 1)
            } else {
                let clock = self.clocks.entry(id.clone()).or_default();
                let media = match &clock.shown {
                    Some(media) if clock.at == now => media.clone(),
                    _ => {
                        let media = clock.clock.show(&source, timeline, now, self.is_active);
                        (clock.at, clock.shown) = (now, Some(media.clone()));
                        media
                    }
                };
                shown.events = media.events;
                shown.events.retain(|event| !matches!(event, MediaEvent::Loaded { .. }));
                let is_done = is_over(&source, range, info.rate, clock.clock.elapsed(now)) || source.resting(range).is_some();
                let wanted = match () {
                    _ if holds => first,
                    _ if is_done => media.frame,
                    _ => first + (media.frame - first) / every * every,
                };
                (wanted, media.moves && !holds)
            };
            let capacity = if plays { batch_capacity(&frame) } else { 1 };
            let depth = if plays { capacity + capacity / 2 + 1 } else { 1 };
            ahead = upcoming(wanted, every, range, source.repeats(), depth);
            let end = end_frame(&source, range);
            if plays && !source.repeats() && ahead.len() < depth && !ahead.contains(&end) {
                ahead.push(end);
            }
            if pictures.frames.contains_key(&wanted) {
                (index, shown.moves) = (Some(wanted), plays);
                shown.identical_frames = source.repeats() && pictures.identical_frames && pictures.frames.len() == info.frames;
            } else {
                let shared = pictures.latest.filter(|latest| pictures.frames.contains_key(latest)).or(pictures.on_screen);
                index = index.filter(|own| pictures.frames.contains_key(own)).or(shared.filter(|_| source.repeats()));
            }
            let ready = ahead.iter().take_while(|at| pictures.frames.contains_key(at)).count();
            if !pictures.failed && pictures.asked.is_none() && ready <= capacity.div_ceil(2) && ready < ahead.len() {
                let start = ahead[ready];
                let step = every.min(MAX_BATCH_STEP);
                let count = if every > MAX_BATCH_STEP { 1 } else { capacity.min((range.1 - start) / step + 1) };
                let count = (0..count).take_while(|number| !pictures.frames.contains_key(&(start + number * step))).count();
                self.request += 1;
                pictures.asked = Some(Batch { request: self.request, first: start, count, step });
                asks.push_back(FrameAsk::Frames {
                    request: self.request,
                    frame: frame.clone(),
                    first: start,
                    count,
                    step,
                });
            }
        }
        if total.is_none() {
            let starts = |at: &usize| source.repeats() || source.has("still") || source.has("last") || *at == 0;
            index = pictures.on_screen.filter(|at| pictures.frames.contains_key(at) && starts(at));
        }
        pictures.on_screen = index.or(pictures.on_screen);
        let is_gone = matches!(opened.state, SourceState::Failed) || pictures.failed && pictures.frames.is_empty();
        let is_broken = matches!(opened.state, SourceState::Failed) || pictures.failed;
        let picture = index.map(|index| (frame.clone(), index)).or_else(|| {
            let (old, at) = self.elements.get(&element)?.picture.clone()?;
            let is_there = self.pictures.get(&old).is_some_and(|pictures| pictures.frames.contains_key(&at));
            ((old.key == frame.key || source.has("keep") && !is_gone) && is_there).then_some((old, at))
        });
        shown.index = picture.as_ref().map(|picture| picture.1);
        if let Some((old, _)) = &picture {
            shown.tintable = self.pictures.get(old).is_some_and(|pictures| pictures.tintable);
        }
        if !is_broken && picture.as_ref().is_some_and(|picture| picture.0 == frame) {
            has_failed = false;
        }
        if let Some(frames) = total
            && picture.as_ref().is_some_and(|picture| picture.0.key == frame.key)
            && told.as_deref() != Some(&frame.key)
            && !has_failed
        {
            shown.events.insert(0, MediaEvent::Loaded { frames });
            told = Some(frame.key.clone());
        }
        if is_broken && !has_failed {
            shown.events.push(MediaEvent::Failed);
            has_failed = true;
        }
        if is_broken {
            shown.events.retain(|event| !matches!(event, MediaEvent::Ended { .. }));
        }
        self.elements.insert(element, Element { clock: id, frame, picture, index, ahead, turn, told, has_failed });
        shown
    }

    pub fn end(&mut self, owner: u64) {
        let turn = self.turns.get(&owner).copied().unwrap_or(0);
        self.elements.retain(|&(of, _), element| of != owner || element.turn == turn);
        self.refused.retain(|&(of, _), &mut (_, shown)| of != owner || shown == turn);
        self.sweep();
    }

    pub fn close(&mut self, owner: u64) {
        self.turns.remove(&owner);
        self.refused.retain(|&(of, _), _| of != owner);
        self.elements.retain(|&(of, _), _| of != owner);
        self.sweep();
    }

    pub fn age(&mut self, now: f64) {
        self.now = now;
        self.sweep();
    }

    fn sweep(&mut self) {
        let now = self.now;
        let seen: HashSet<&ClockId> = self.elements.values().map(|element| &element.clock).collect();
        let mut held: HashSet<(&FrameKey, usize)> = HashSet::new();
        let mut frames: HashSet<&FrameKey> = HashSet::new();
        for element in self.elements.values() {
            frames.insert(&element.frame);
            held.extend(element.ahead.iter().map(|&index| (&element.frame, index)));
            if let Some((frame, index)) = &element.picture {
                frames.insert(frame);
                held.insert((frame, *index));
            }
        }
        let keys: HashSet<&str> = frames.iter().map(|frame| frame.key.as_str()).collect();
        for (key, source) in &mut self.sources {
            if keys.contains(key.as_str()) {
                source.used = now;
            }
        }
        let wanted: HashSet<&FrameKey> = self.elements.values().map(|element| &element.frame).collect();
        let mut unsent: HashSet<String> = HashSet::new();
        self.asks.retain(|ask| match ask {
            FrameAsk::Open { key } => {
                let keeps = keys.contains(key.as_str());
                if !keeps {
                    unsent.insert(key.clone());
                }
                keeps
            }
            FrameAsk::Frames { request, frame, .. } => {
                let keeps = wanted.contains(frame);
                if !keeps
                    && let Some(pictures) = self.pictures.get_mut(frame)
                {
                    pictures.asked = pictures.asked.filter(|batch| batch.request != *request);
                }
                keeps
            }
            FrameAsk::Close { .. } => true,
        });
        let sources = &self.sources;
        self.clocks.retain(|id, clock| {
            if !seen.contains(id) {
                clock.clock.leave_sight(clock.at);
            }
            match id {
                ClockId::Own(..) => seen.contains(id),
                ClockId::Shared(name) => frame_key(name)
                    .and_then(|key| sources.get(key))
                    .is_some_and(|source| now - source.used <= KEEP_SECONDS),
            }
        });
        let bytes = &mut self.bytes;
        self.pictures.retain(|frame, pictures| {
            let is_seen = frames.contains(frame);
            if is_seen {
                pictures.used = now;
            } else {
                (pictures.failed, pictures.asked) = (false, None);
            }
            pictures.frames.retain(|&index, (_, size)| {
                let keeps = pictures.loops
                    || if is_seen {
                        held.contains(&(frame, index))
                    } else {
                        pictures.on_screen.or(pictures.latest) == Some(index)
                    };
                if !keeps {
                    *bytes -= *size;
                }
                keeps
            });
            is_seen || !pictures.frames.is_empty()
        });
        let drawn: HashSet<&str> =
            self.pictures.iter().filter(|(_, p)| !p.frames.is_empty()).map(|(frame, _)| frame.key.as_str()).collect();
        let asks = &mut self.asks;
        self.sources.retain(|key, source| {
            let is_failed = matches!(source.state, SourceState::Failed);
            let waits = drawn.contains(key.as_str()) && now - source.used <= KEEP_SECONDS;
            let is_kept = keys.contains(key.as_str()) || !is_failed && waits;
            if !is_kept && !is_failed && !unsent.contains(key) {
                asks.push_back(FrameAsk::Close { key: key.clone() });
            }
            is_kept
        });
    }

    pub fn retain_pixels(&mut self, is_alive: impl Fn(&P) -> bool) {
        for pictures in self.pictures.values_mut() {
            let bytes = &mut self.bytes;
            let previous_count = pictures.frames.len();
            pictures.frames.retain(|_, (picture, size)| {
                let keeps = is_alive(picture);
                if !keeps {
                    *bytes -= *size;
                }
                keeps
            });
            pictures.identical_frames &= pictures.frames.len() == previous_count;
            pictures.on_screen = pictures.on_screen.filter(|index| pictures.frames.contains_key(index));
        }
    }

    pub fn opened(&mut self, key: &str, info: FrameInfo) {
        let Some(source) = self.sources.get_mut(key).filter(|source| matches!(source.state, SourceState::Opening))
        else {
            return;
        };
        let is_valid = (1..=MAX_FRAME_SIDE).contains(&info.width)
            && (1..=MAX_FRAME_SIDE).contains(&info.height)
            && (1..=MAX_FRAME_INDEX + 1).contains(&info.frames)
            && FRAME_RATES.contains(&info.rate);
        source.state = if is_valid {
            let rate = f64::from(info.rate);
            let starts = (0..info.frames).map(|frame| frame as f64 / rate).collect();
            SourceState::Ready(info, MediaTimeline { starts, duration: info.frames as f64 / rate })
        } else {
            SourceState::Failed
        };
    }

    pub fn open_failed(&mut self, key: &str) {
        if let Some(source) = self.sources.get_mut(key) {
            source.state = SourceState::Failed;
        }
    }

    pub fn info(&self, key: &str) -> Option<FrameInfo> {
        match self.sources.get(key)?.state {
            SourceState::Ready(info, _) => Some(info),
            _ => None,
        }
    }

    pub fn deliver_with(&mut self, request: u64, row_bytes: usize, bytes: &[u8], make: impl FnMut(&FrameKey, &[u8]) -> Option<P>) -> bool {
        self.deliver_counted(request, row_bytes, bytes, false, make)
    }

    pub fn deliver_tight(&mut self, request: u64, row_bytes: usize, bytes: &[u8], make: impl FnMut(&FrameKey, &[u8]) -> Option<P>) -> bool {
        self.deliver_counted(request, row_bytes, bytes, true, make)
    }

    fn deliver_counted(
        &mut self,
        request: u64,
        row_bytes: usize,
        bytes: &[u8],
        is_tight: bool,
        mut make: impl FnMut(&FrameKey, &[u8]) -> Option<P>,
    ) -> bool {
        let Some((frame, batch, compares_frames)) = self.pictures.iter_mut().find_map(|(frame, pictures)| {
            let batch = pictures.asked.filter(|batch| batch.request == request)?;
            pictures.asked = None;
            pictures.identical_frames = false;
            let compares_frames = pictures.loops && batch.first == 0 && batch.step == 1 && batch.count > 1 && batch.count == pictures.total;
            Some((frame.clone(), batch, compares_frames))
        }) else {
            return false;
        };
        let visible_row = frame.width as usize * 4;
        let size = row_bytes.saturating_mul(frame.height as usize);
        let fits = row_bytes >= visible_row
            && row_bytes <= MAX_ROW_BYTES
            && row_bytes.is_multiple_of(4)
            && size <= MAX_FRAME_BYTES
            && Some(bytes.len()) == size.checked_mul(batch.count);
        if !fits {
            if let Some(pictures) = self.pictures.get_mut(&frame) {
                pictures.failed = true;
            }
            return false;
        }
        let kept = if is_tight { visible_row * frame.height as usize } else { size };
        for (number, pixels) in bytes.chunks_exact(size).enumerate() {
            if self.bytes + kept > STORE_BYTES {
                self.make_room(kept * (batch.count - number));
            }
            let Some(pictures) = self.pictures.get_mut(&frame) else { return false };
            if self.bytes + kept > STORE_BYTES && number > 0 {
                break;
            }
            let index = batch.first + number * batch.step;
            let Some(made) = make(&frame, pixels) else {
                pictures.failed = true;
                return false;
            };
            self.bytes += kept;
            if let Some((_, old)) = pictures.frames.insert(index, (made, kept)) {
                self.bytes -= old;
            }
            if number == 0 {
                pictures.latest = Some(index);
            }
            if compares_frames && number + 1 == batch.count {
                let first = &bytes[..size];
                pictures.identical_frames = bytes.chunks_exact(size).skip(1).all(|pixels| {
                    if row_bytes == visible_row { return pixels == first; }
                    pixels.chunks_exact(row_bytes).zip(first.chunks_exact(row_bytes)).all(|(a, b)| a[..visible_row] == b[..visible_row])
                });
            }
        }
        true
    }

    fn make_room(&mut self, needed: usize) {
        self.drop_hidden(needed, true);
        self.drop_later(needed);
        self.drop_hidden(needed, false);
    }

    fn drop_hidden(&mut self, needed: usize, keeps_last: bool) {
        if self.bytes + needed <= STORE_BYTES {
            return;
        }
        let now = self.now;
        let mut hidden: Vec<_> =
            self.pictures.values_mut().filter(|pictures| pictures.used < now && !pictures.frames.is_empty()).collect();
        hidden.sort_by(|a, b| a.used.total_cmp(&b.used));
        for pictures in hidden {
            let last = if keeps_last { pictures.on_screen.or(pictures.latest) } else { None };
            let bytes = &mut self.bytes;
            pictures.frames.retain(|&index, (_, size)| {
                let keeps = *bytes + needed <= STORE_BYTES || last == Some(index);
                if !keeps {
                    *bytes -= *size;
                }
                keeps
            });
        }
    }

    fn drop_later(&mut self, needed: usize) {
        if self.bytes + needed <= STORE_BYTES {
            return;
        }
        let mut held: HashSet<(&FrameKey, usize)> = HashSet::new();
        let mut at: HashMap<&FrameKey, usize> = HashMap::new();
        for element in self.elements.values() {
            held.extend(element.ahead.iter().map(|&index| (&element.frame, index)));
            if let Some((frame, index)) = &element.picture {
                held.insert((frame, *index));
            }
            if let Some(&wanted) = element.ahead.first() {
                at.insert(&element.frame, wanted);
            }
        }
        let mut later: Vec<(usize, FrameKey, usize)> = Vec::new();
        for (frame, pictures) in &self.pictures {
            let Some(&from) = at.get(frame) else { continue };
            for &index in pictures.frames.keys().filter(|&&index| !held.contains(&(frame, index))) {
                let away = (index + pictures.total - from) % pictures.total.max(1);
                later.push((away, frame.clone(), index));
            }
        }
        later.sort_unstable_by_key(|&(away, ..)| std::cmp::Reverse(away));
        for (_, frame, index) in later {
            if self.bytes + needed <= STORE_BYTES {
                return;
            }
            if let Some((_, size)) = self.pictures.get_mut(&frame).and_then(|pictures| pictures.frames.remove(&index)) {
                self.bytes -= size;
            }
        }
    }

    pub fn frames_failed(&mut self, request: u64) {
        if let Some(pictures) =
            self.pictures.values_mut().find(|p| p.asked.is_some_and(|batch| batch.request == request))
        {
            (pictures.asked, pictures.failed) = (None, true);
        }
    }

    pub fn pixels(&self, owner: u64, element: u64) -> Option<&P> {
        let element = self.elements.get(&(owner, element))?;
        let (frame, index) = element.picture.as_ref()?;
        self.pictures.get(frame)?.frames.get(index).map(|(pixels, _)| pixels)
    }

    pub fn take_ask(&mut self) -> Option<FrameAsk> {
        self.asks.pop_front()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "frames:a:loop";

    struct Host {
        store: FrameStore,
        info: FrameInfo,
        log: Vec<String>,
        waiting: VecDeque<(u64, FrameKey, usize, usize, usize)>,
    }

    impl Host {
        fn new(frames: usize, rate: u32) -> Self {
            Self {
                store: FrameStore::default(),
                info: FrameInfo { width: 8, height: 8, frames, rate, tintable: false },
                log: Vec::new(),
                waiting: VecDeque::new(),
            }
        }

        fn draw(&mut self, now: f64, active: bool, reduced: bool, elements: &[(u64, &str)]) -> Vec<Option<usize>> {
            self.store.begin(0, now, active, reduced);
            let shown = elements.iter().map(|&(element, name)| self.store.show(0, element, name, 8, 8).index).collect();
            self.store.end(0);
            while let Some(ask) = self.store.take_ask() {
                match ask {
                    FrameAsk::Open { key } => self.log.push(format!("open {key}")),
                    FrameAsk::Close { key } => self.log.push(format!("close {key}")),
                    FrameAsk::Frames { request, frame, first, count, step } => {
                        self.log.push(format!("{first}+{count}/{step}"));
                        self.waiting.push_back((request, frame, first, count, step));
                    }
                }
            }
            shown
        }

        fn see(&mut self, now: f64, elements: &[(u64, &str)]) -> Vec<Option<usize>> {
            self.draw(now, true, false, elements)
        }

        fn open(&mut self) {
            self.store.opened("a", self.info);
        }

        fn answer(&mut self) -> bool {
            let Some((request, frame, first, count, step)) = self.waiting.pop_front() else { return false };
            let size = (frame.width * 4 * frame.height) as usize;
            let bytes: Vec<u8> = (0..count).flat_map(|number| vec![(first + number * step) as u8; size]).collect();
            self.store.deliver(request, frame.width as usize * 4, &bytes)
        }

        fn log(&mut self) -> Vec<String> {
            std::mem::take(&mut self.log)
        }

        fn started(frames: usize, rate: u32, name: &str) -> Self {
            let mut host = Self::new(frames, rate);
            host.see(0., &[(1, name)]);
            host.open();
            host.log();
            host
        }
    }

    #[test]
    fn equal_pictures_open_once_ask_one_batch_and_keep_one_copy() {
        let mut host = Host::new(30, 30);
        let many: Vec<(u64, &str)> = (0..500).map(|element| (element, LOOP)).collect();
        host.see(0., &many);
        assert_eq!(host.log(), ["open a"]);
        host.open();
        host.see(0.001, &many);
        assert_eq!(host.log(), ["0+4/1"]);
        host.see(0.002, &many);
        assert!(host.log().is_empty());
        assert!(host.answer());
        assert_eq!(host.see(0.003, &many), vec![Some(0); 500]);
        assert_eq!(host.store.bytes(), 4 * 256);
        assert_eq!(host.store.pixels(0, 499).map(|pixels| pixels.bytes[0]), Some(0));
    }

    #[test]
    fn frames_are_asked_ahead_so_none_is_late() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        for tick in 1..90 {
            let shown = host.see(tick as f64 / 30. + 0.002, &[(1, LOOP)]);
            assert_eq!(shown, [Some(tick % 30)], "tick {tick}");
            host.answer();
            assert!(host.store.bytes() <= 30 * 256, "{}", host.store.bytes());
        }
    }

    #[test]
    fn repeating_pictures_share_one_phase() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.071, &[(1, LOOP)]);
        assert_eq!(host.see(0.072, &[(1, LOOP), (2, LOOP)]), [Some(2), Some(2)]);
        host.answer();
        assert_eq!(host.see(0.105, &[(1, LOOP), (2, LOOP)]), [Some(3), Some(3)]);
    }

    #[test]
    fn a_picture_that_plays_once_starts_when_it_appears() {
        let once = "frames:a:once";
        let mut host = Host::started(30, 30, once);
        host.see(0.001, &[(1, once)]);
        host.answer();
        host.see(0.001, &[(1, once)]);
        host.see(0.072, &[(1, once), (2, once)]);
        host.answer();
        let shown = host.see(0.11, &[(1, once), (2, once)]);
        assert_eq!(shown, [Some(3), Some(1)]);
        host.answer();
        host.see(5., &[(1, once), (2, once)]);
        host.answer();
        assert_eq!(host.see(5.1, &[(1, once), (2, once)]), [Some(29), Some(29)]);
    }

    #[test]
    fn a_picture_off_screen_waits_and_is_closed_later() {
        let mut host = Host::started(300, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.035, &[(1, LOOP)]);
        host.see(0.04, &[]);
        assert_eq!(host.store.bytes(), 1024);
        host.see(1.5, &[]);
        host.log();
        assert_eq!(host.see(1.9, &[(1, LOOP)]), [Some(1)]);
        assert!(host.log().is_empty());
        host.see(5., &[]);
        assert_eq!(host.log(), ["close a"]);
        assert_eq!(host.store.bytes(), 1024);
    }

    #[test]
    fn an_inactive_window_and_reduced_motion_hold_the_picture() {
        for (active, reduced) in [(false, false), (true, true)] {
            let mut host = Host::started(30, 30, LOOP);
            host.draw(0.001, active, reduced, &[(1, LOOP)]);
            assert_eq!(host.log(), ["0+1/1"]);
            host.answer();
            for now in [0.5, 1.1, 7.3] {
                assert_eq!(host.draw(now, active, reduced, &[(1, LOOP)]), [Some(0)]);
            }
            assert!(host.log().is_empty());
        }
    }

    #[test]
    fn a_fast_source_is_shown_at_sixty_frames_a_second() {
        for (rate, ask) in [(60, "0+4/1"), (120, "0+4/2"), (240, "0+1/2")] {
            let mut host = Host::started(480, rate, LOOP);
            host.see(0.001, &[(1, LOOP)]);
            assert_eq!(host.log(), [ask], "{rate}");
        }
    }

    #[test]
    fn a_slow_source_has_one_batch_in_flight_and_the_last_frame_stays() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.071, &[(1, LOOP)]);
        host.log();
        for now in [0.3, 0.5, 0.7] {
            assert_eq!(host.see(now, &[(1, LOOP)]), [Some(2)]);
        }
        assert!(host.log().is_empty());
        assert_eq!(host.waiting.len(), 1);
    }

    #[test]
    fn a_failed_key_is_asked_again_only_when_it_comes_on_screen_anew() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        let (request, ..) = host.waiting[0];
        host.store.frames_failed(request);
        host.log();
        for tick in 1..50 {
            host.see(f64::from(tick) * 0.02, &[(1, LOOP)]);
        }
        assert!(host.log().is_empty());
        host.see(1.1, &[]);
        host.see(1.2, &[(1, LOOP)]);
        assert_eq!(host.log(), ["close a", "open a"]);

        let mut host = Host::new(30, 30);
        host.see(0., &[(1, LOOP)]);
        host.store.open_failed("a");
        host.log();
        for tick in 1..50 {
            host.see(f64::from(tick) * 0.02, &[(1, LOOP)]);
        }
        assert!(host.log().is_empty());
        host.see(1.1, &[]);
        host.see(1.2, &[(1, LOOP)]);
        assert_eq!(host.log(), ["open a"]);
    }

    #[test]
    fn late_answers_and_wrong_sizes_are_refused() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        assert!(!host.store.deliver(99, 32, &[0; 1024]));
        let (request, ..) = host.waiting[0];
        host.see(0.002, &[]);
        assert!(!host.store.deliver(request, 32, &[0; 1024]));
        for (row, length) in [(28, 896), (33, 1056), (32, 1023), (32, 256), (MAX_ROW_BYTES + 4, 1024)] {
            let mut host = Host::started(30, 30, LOOP);
            host.see(0.001, &[(1, LOOP)]);
            let (request, ..) = host.waiting[0];
            assert!(!host.store.deliver(request, row, &vec![0; length]), "{row} {length}");
            assert_eq!(host.store.bytes(), 0);
        }
    }

    #[test]
    fn pages_share_a_source_and_one_page_does_not_hide_another() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.002, &[(1, LOOP)]);
        host.answer();
        for now in [1., 3., 6.] {
            host.store.begin(5, now, true, false);
            host.store.show(5, 1, LOOP, 8, 8);
            host.store.end(5);
        }
        assert!(host.store.bytes() > 0);
        while host.store.take_ask().is_some() {}
        host.store.close(5);
        host.store.close(0);
        assert_eq!(host.store.take_ask(), None);
        host.log();
        host.see(20., &[]);
        assert_eq!(host.log(), ["close a"]);
        assert_eq!(host.store.bytes(), 1024);
    }

    #[test]
    fn a_loop_not_shown_in_a_later_pass_keeps_its_frames_while_there_is_room() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        assert_eq!(host.see(0.002, &[(1, LOOP)]), [Some(0)]);
        host.see(0.002, &[]);
        assert_eq!(host.store.bytes(), 1024);
    }

    #[test]
    fn a_source_outside_the_limits_counts_as_failed() {
        let good = FrameInfo { width: 8, height: 8, frames: 1, rate: 1, tintable: false };
        for info in [
            FrameInfo { width: 0, ..good },
            FrameInfo { height: MAX_FRAME_SIDE + 1, ..good },
            FrameInfo { frames: 0, ..good },
            FrameInfo { frames: MAX_FRAME_INDEX + 2, ..good },
            FrameInfo { rate: 0, ..good },
            FrameInfo { rate: 241, ..good },
        ] {
            let mut host = Host::new(1, 1);
            host.see(0., &[(1, LOOP)]);
            host.store.opened("a", info);
            host.see(0.1, &[(1, LOOP)]);
            assert_eq!(host.log(), ["open a"], "{info:?}");
            assert_eq!(host.store.info("a"), None);
        }
        let mut store: FrameStore = FrameStore::default();
        store.begin(0, 0., true, false);
        for (width, height) in [(0, 8), (8, MAX_FRAME_SIDE + 1), (MAX_FRAME_SIDE, MAX_FRAME_SIDE)] {
            store.show(0, 1, LOOP, width, height);
        }
        assert_eq!(store.take_ask(), None);
    }

    fn draw(store: &mut FrameStore, now: f64, keys: &[(u64, u32)]) -> Vec<Option<usize>> {
        store.begin(0, now, true, false);
        let shown = keys
            .iter()
            .map(|&(key, side)| store.show(0, key, &format!("frames:k{key}:loop"), side, side).index)
            .collect();
        store.end(0);
        while let Some(ask) = store.take_ask() {
            match ask {
                FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 1, height: 1, frames: 30, rate: 30, tintable: false }),
                FrameAsk::Frames { request, frame, count, .. } => {
                    let row = frame.width as usize * 4;
                    assert!(store.deliver(request, row, &vec![0; row * frame.height as usize * count]));
                }
                FrameAsk::Close { .. } => {}
            }
        }
        shown
    }

    #[test]
    fn a_full_store_drops_hidden_pictures_first_and_then_frames_ahead() {
        let mut store: FrameStore = FrameStore::default();
        let (big, frame) = (1024, 4 << 20);
        for key in 0..17_u32 {
            for tick in 0..2 {
                draw(&mut store, f64::from(key * 2 + tick) * 0.001, &[(u64::from(key), big)]);
            }
        }
        assert_eq!(store.bytes(), STORE_BYTES);
        assert_eq!(draw(&mut store, 0.1, &[(1, big)]), [Some(0)]);
        assert_eq!(draw(&mut store, 0.101, &[(0, big)]), [None]);
        let all: Vec<_> = (20..40_u64).map(|key| (key, big)).collect();
        for tick in 0..3 {
            draw(&mut store, 0.2 + f64::from(tick) * 0.001, &all);
        }
        assert_eq!(store.bytes(), 40 * frame);
        let mut more = all.clone();
        more.push((40, 256));
        for tick in 0..3 {
            draw(&mut store, 0.21 + f64::from(tick) * 0.001, &more);
        }
        assert_eq!(store.bytes(), 40 * frame + 2 * 256 * 256 * 4);
    }

    fn pass(store: &mut FrameStore, now: f64, shown: &[(u64, &str, u32)]) -> Vec<FrameShown> {
        store.begin(0, now, true, false);
        let answers = shown.iter().map(|&(element, name, side)| store.show(0, element, name, side, side)).collect();
        store.end(0);
        answers
    }

    fn answer(store: &mut FrameStore) {
        while let Some(ask) = store.take_ask() {
            if let FrameAsk::Frames { request, frame, count, .. } = ask {
                let row = frame.width as usize * 4;
                store.deliver(request, row, &vec![0; row * frame.height as usize * count]);
            }
        }
    }

    #[test]
    fn a_picture_starts_with_its_first_pixels_and_tells_loaded_with_them() {
        let once = "frames:a:once";
        let mut store: FrameStore = FrameStore::default();
        pass(&mut store, 0., &[(1, once, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 60, rate: 60, tintable: false });
        let shown = pass(&mut store, 0.1, &[(1, once, 8)]).remove(0);
        assert_eq!((shown.index, shown.events), (None, vec![]));
        pass(&mut store, 0.4, &[(1, once, 8)]);
        answer(&mut store);
        let shown = pass(&mut store, 0.41, &[(1, once, 8)]).remove(0);
        assert_eq!((shown.index, shown.events), (Some(0), vec![MediaEvent::Loaded { frames: 60 }]));
    }

    #[test]
    fn a_big_picture_is_asked_one_frame_ahead() {
        let mut store: FrameStore = FrameStore::default();
        let big = [(1, "frames:a:loop", 600)];
        pass(&mut store, 0., &big);
        store.opened("a", FrameInfo { width: 600, height: 600, frames: 60, rate: 60, tintable: false });
        pass(&mut store, 0.001, &big);
        answer(&mut store);
        pass(&mut store, 0.002, &big);
        answer(&mut store);
        for tick in 1..30 {
            let shown = pass(&mut store, 0.002 + (f64::from(tick) + 0.5) / 60., &big).remove(0);
            assert_eq!(shown.index, Some(tick as usize), "tick {tick}");
            answer(&mut store);
        }
        assert!(store.bytes() <= 31 * 600 * 600 * 4, "{}", store.bytes());
    }

    #[test]
    fn a_late_copy_never_shows_the_frame_of_another() {
        let once = "frames:a:once";
        let mut store: FrameStore = FrameStore::default();
        pass(&mut store, 0., &[(0, once, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 90, rate: 30, tintable: false });
        let mut before: [Option<(f64, usize)>; 8] = [None; 8];
        for tick in 1..150 {
            let now = f64::from(tick) / 30. + 0.001;
            let copies: Vec<_> = (0..(tick / 12 + 1).min(8) as u64).map(|element| (element, once, 8)).collect();
            for (copy, shown) in pass(&mut store, now, &copies).into_iter().enumerate() {
                let Some(index) = shown.index else { continue };
                let (start, last) = *before[copy].get_or_insert((now, index));
                assert!(index >= last && index as f64 <= (now - start) * 30. + 1., "copy {copy} tick {tick}: {last} {index}");
                before[copy] = Some((start, index));
            }
            if tick % 3 == 0 {
                answer(&mut store);
            }
        }
    }

    #[test]
    fn a_new_size_shows_the_old_picture_until_its_pixels_are_there() {
        let mut store: FrameStore = FrameStore::default();
        let name = "frames:a:loop";
        pass(&mut store, 0., &[(1, name, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 1, rate: 30, tintable: false });
        pass(&mut store, 0.001, &[(1, name, 8)]);
        answer(&mut store);
        pass(&mut store, 0.002, &[(1, name, 8)]);
        for now in [0.003, 0.004] {
            let shown = pass(&mut store, now, &[(1, name, 16)]).remove(0);
            assert_eq!((shown.index, shown.moves), (Some(0), false));
            assert_eq!(store.pixels(0, 1).map(|pixels| pixels.bytes.len()), Some(8 * 8 * 4));
        }
        answer(&mut store);
        pass(&mut store, 0.005, &[(1, name, 16)]);
        assert_eq!(store.pixels(0, 1).map(|pixels| pixels.bytes.len()), Some(16 * 16 * 4));
        assert_eq!(pass(&mut store, 0.006, &[(1, "frames:b:loop", 16)]).remove(0).index, None);
    }

    fn asked(store: &mut FrameStore) -> Vec<String> {
        std::iter::from_fn(|| store.take_ask())
            .map(|ask| match ask {
                FrameAsk::Open { key } => format!("open {key}"),
                FrameAsk::Frames { frame, .. } => format!("frames {}", frame.key),
                FrameAsk::Close { key } => format!("close {key}"),
            })
            .collect()
    }

    #[test]
    fn what_has_left_is_neither_asked_for_nor_kept_open() {
        let mut store: FrameStore = FrameStore::default();
        let info = FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false };
        for (step, key) in ["a", "b", "c"].into_iter().enumerate() {
            pass(&mut store, step as f64 * 0.001, &[(step as u64, &format!("frames:{key}:loop"), 8)]);
        }
        assert_eq!(asked(&mut store), ["open c"]);
        store.opened("c", info);
        pass(&mut store, 0.01, &[(2, "frames:c:loop", 8)]);
        let Some(FrameAsk::Frames { request, .. }) = store.take_ask() else { panic!() };
        pass(&mut store, 0.02, &[(3, "frames:d:loop", 8)]);
        assert_eq!(asked(&mut store), ["open d", "close c"]);
        assert!(!store.deliver(request, 32, &[0; 1024]));
        store.opened("d", info);
        pass(&mut store, 0.03, &[(3, "frames:d:loop", 8)]);
        pass(&mut store, 0.04, &[]);
        assert_eq!(asked(&mut store), ["close d"]);
    }

    #[test]
    fn the_last_frame_stays_after_the_source_is_closed() {
        let mut store: FrameStore = FrameStore::default();
        let name = "frames:a:loop";
        pass(&mut store, 0., &[(1, name, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false });
        pass(&mut store, 0.001, &[(1, name, 8)]);
        answer(&mut store);
        pass(&mut store, 0.002, &[(1, name, 8)]);
        pass(&mut store, 0.003, &[]);
        asked(&mut store);
        pass(&mut store, 60., &[]);
        assert_eq!((asked(&mut store), store.bytes()), (vec!["close a".to_owned()], 1024));
        let shown = pass(&mut store, 600., &[(2, name, 8)]).remove(0);
        assert_eq!((shown.index, store.pixels(0, 2).is_some()), (Some(0), true));
        assert_eq!(asked(&mut store), ["open a"]);
    }

    #[test]
    fn a_rate_asked_by_the_page_limits_the_frames_asked_and_shown() {
        for (name, ask, later) in [("frames:a:loop", "0+4/1", 6), ("frames:a:loop:rate=30", "0+4/2", 6), ("frames:a:loop:rate=20", "0+1/2", 6)] {
            let mut host = Host::started(600, 60, name);
            host.see(0.001, &[(1, name)]);
            assert_eq!(host.log(), [ask], "{name}");
            host.answer();
            host.see(0.002, &[(1, name)]);
            while host.answer() {}
            let shown = host.see(0.002 + 6.5 / 60., &[(1, name)]);
            while host.answer() {}
            let every = 60 / name.rsplit_once('=').map_or(60, |(_, rate)| rate.parse().unwrap());
            let shown = host.see(0.002 + 6.5 / 60., &[(1, name)]).into_iter().next().flatten().or(shown[0]);
            assert_eq!(shown.map(|index| index % every), Some(0), "{name} {later}");
        }
    }

    #[test]
    fn an_ask_that_is_dropped_before_it_leaves_is_made_again() {
        let mut store: FrameStore = FrameStore::default();
        let name = "frames:a:loop";
        pass(&mut store, 0., &[(1, name, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false });
        pass(&mut store, 0.001, &[(1, name, 8)]);
        answer(&mut store);
        pass(&mut store, 0.002, &[(1, name, 8)]);
        pass(&mut store, 0.102, &[(1, name, 8)]);
        pass(&mut store, 0.103, &[(1, name, 16)]);
        while store.take_ask().is_some() {}
        pass(&mut store, 0.104, &[(1, name, 8)]);
        let widths: Vec<_> = std::iter::from_fn(|| store.take_ask())
            .filter_map(|ask| match ask {
                FrameAsk::Frames { frame, .. } => Some(frame.width),
                _ => None,
            })
            .collect();
        assert_eq!(widths, [8]);
    }

    #[test]
    fn a_name_is_read_by_one_rule_and_a_key_that_is_too_long_fails() {
        for name in ["frames:a:loop", "frames:a b.c[d=1]:once:count=2:end=first", "frames:a:still:tint:from=1", "frames:a:loop:rate=30:play=7:paused"] {
            assert!(frame_key(name).is_some(), "{name}");
        }
        for name in ["frames:account:12:loop", "frames:a", "frames:a:12", "frames:a:loop:b", "frames::loop", "gif:a:loop"] {
            assert_eq!(frame_key(name), None, "{name}");
        }
        let long = format!("frames:{}:loop", "k".repeat(MAX_KEY_BYTES + 1));
        let mut store: FrameStore = FrameStore::default();
        for now in [0., 0.1] {
            assert_eq!(pass(&mut store, now, &[(1, &long, 8)]).remove(0).index, None);
        }
        assert_eq!(store.take_ask(), None);
    }

    #[test]
    fn pictures_not_started_ask_for_one_frame_and_then_cost_nothing() {
        let names: Vec<_> = (0..100).map(|number| format!("frames:k{number}:once:end=first:play=0")).collect();
        let ended = "frames:end:still:end=last".to_owned();
        let shown: Vec<_> = names.iter().chain([&ended]).enumerate().map(|(element, name)| (element as u64, name.as_str(), 8)).collect();
        let mut store: FrameStore = FrameStore::default();
        let mut asked = Vec::new();
        for step in 0..40 {
            let answers = pass(&mut store, f64::from(step) / 30., &shown);
            if step > 2 {
                assert!(answers.iter().all(|shown| !shown.moves && shown.events.is_empty()), "{step}");
                assert_eq!(store.take_ask(), None, "{step}");
                assert_eq!((answers[0].index, answers[100].index), (Some(0), Some(29)));
            }
            while let Some(ask) = store.take_ask() {
                match ask {
                    FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false }),
                    FrameAsk::Frames { request, first, count, .. } => {
                        asked.push((first, count));
                        store.deliver(request, 32, &vec![0; 256 * count]);
                    }
                    FrameAsk::Close { .. } => {}
                }
            }
        }
        assert_eq!(asked.len(), 101, "{asked:?}");
        assert!(asked.iter().all(|&(_, count)| count == 1), "{asked:?}");
        let started = names[0].replace("play=0", "play=1");
        let answers = pass(&mut store, 2., &[(0, &started, 8)]);
        assert!(answers[0].moves, "{answers:?}");
    }

    fn play(mix: &[(usize, u32, usize)]) -> (usize, usize, usize) {
        let pictures: Vec<_> = mix
            .iter()
            .flat_map(|&(number, side, frames)| std::iter::repeat_n((side, frames), number))
            .enumerate()
            .map(|(element, (side, frames))| (element as u64, format!("frames:k{element}:loop"), side, frames))
            .collect();
        let frames: HashMap<String, usize> = pictures.iter().map(|p| (format!("k{}", p.0), p.3)).collect();
        let round = pictures.iter().map(|p| p.3).max().unwrap();
        let mut store: FrameStore<()> = FrameStore::default();
        let (mut first, mut later, mut most) = (0, 0, 0);
        let mut last = vec![0; pictures.len()];
        for step in 0..round * 10 {
            store.begin(0, step as f64 / 30. + if step > 2 { 0.016 } else { 0.001 }, true, false);
            for (element, name, side, count) in &pictures {
                let shown = store.show(0, *element, name, *side, *side).index;
                let before = std::mem::replace(&mut last[*element as usize], shown.unwrap_or(0));
                assert!(step < 3 || shown == Some((before + 1) % count), "{name} at {step}: {before} then {shown:?}");
            }
            store.end(0);
            while let Some(ask) = store.take_ask() {
                match ask {
                    FrameAsk::Open { key } => {
                        let info = FrameInfo { width: 8, height: 8, frames: frames[&key], rate: 30, tintable: false };
                        store.opened(&key, info);
                    }
                    FrameAsk::Frames { request, frame, count, .. } => {
                        *if step < round { &mut first } else { &mut later } += count;
                        let row = frame.width as usize * 4;
                        let bytes = vec![0; row * frame.height as usize * count];
                        store.deliver_with(request, row, &bytes, |_, _| Some(()));
                    }
                    FrameAsk::Close { .. } => {}
                }
            }
            most = most.max(store.bytes());
        }
        (first, later, most)
    }

    #[test]
    fn a_loop_that_fits_is_asked_once_and_one_that_does_not_never_makes_the_screen_wait() {
        for mix in [&[(1, 240, 180)][..], &[(100, 40, 60)][..], &[(2, 240, 180), (60, 40, 90)][..]] {
            let (first, later, most) = play(mix);
            println!("{mix:?}: {first} frames asked in the first round, {later} in the nine after it, {most} bytes at most");
            assert!(most <= STORE_BYTES, "{mix:?}: {most}");
            let all: usize = mix.iter().map(|&(number, side, frames)| number * frames * side as usize * side as usize * 4).sum();
            if all <= STORE_BYTES {
                assert_eq!(later, 0, "{mix:?}");
            } else {
                assert!(later < first * 9, "{mix:?}: {later} of {first}");
            }
        }
    }

    fn step(store: &mut FrameStore, now: f64, name: &str, late: &[&str], refused: &[&str], log: &mut Vec<String>) -> (Option<String>, Option<usize>, Vec<MediaEvent>) {
        let shown = pass(store, now, &[(1, name, 8)]).remove(0);
        let key = store.elements.get(&(0, 1)).and_then(|element| element.picture.as_ref()).map(|picture| picture.0.key.clone());
        assert_eq!(key.is_some(), shown.index.is_some());
        let mut waiting = VecDeque::new();
        while let Some(ask) = store.take_ask() {
            match ask {
                FrameAsk::Open { key } if refused.contains(&key.as_str()) => store.open_failed(&key),
                FrameAsk::Open { key } if !late.contains(&key.as_str()) => {
                    store.opened(&key, FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false })
                }
                FrameAsk::Open { key } => waiting.push_back(FrameAsk::Open { key }),
                FrameAsk::Frames { request, frame, count, .. } => {
                    store.deliver(request, 32, &vec![0; 8 * frame.height as usize * 4 * count]);
                }
                FrameAsk::Close { key } => log.push(format!("close {key} at {now}")),
            }
        }
        store.asks.append(&mut waiting);
        (key, shown.index, shown.events)
    }

    #[test]
    fn a_changed_key_keeps_the_old_picture_until_the_new_one_has_its_first_frame() {
        for mode in ["loop", "once", "still"] {
            let mut store: FrameStore = FrameStore::default();
            let mut log = Vec::new();
            let [a, b, c] = ["a", "b", "c"].map(|key| format!("frames:{key}:{mode}:keep"));
            for tick in 0..5 {
                step(&mut store, f64::from(tick) / 30., &a, &[], &[], &mut log);
            }
            let old = step(&mut store, 0.2, &a, &[], &[], &mut log);
            assert_eq!(old.0.as_deref(), Some("a"), "{mode}");
            for (now, name) in [(0.3, &b), (0.4, &c), (5., &c)] {
                let shown = step(&mut store, now, name, &["b", "c"], &[], &mut log);
                assert_eq!((shown.0.as_deref(), shown.1, shown.2), (Some("a"), old.1, vec![]), "{mode} at {now}");
            }
            assert!(!log.iter().any(|line| line.starts_with("close a")), "{mode}: {log:?}");
            store.opened("c", FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false });
            step(&mut store, 9., &c, &[], &[], &mut log);
            let new = step(&mut store, 9.1, &c, &[], &[], &mut log);
            assert_eq!((new.0.as_deref(), new.1), (Some("c"), Some(0)), "{mode}");
            assert_eq!(new.2, [MediaEvent::Loaded { frames: 30 }], "{mode}");
            for now in [10.9, 11.2, 12.] {
                step(&mut store, now, &c, &[], &[], &mut log);
            }
            let closed: Vec<_> = log.iter().filter(|line| line.starts_with("close a")).collect();
            assert_eq!(closed, ["close a at 11.2"], "{mode}");
        }
    }

    #[test]
    fn a_key_that_cannot_be_opened_is_told_once_and_the_old_picture_goes() {
        let mut store: FrameStore = FrameStore::default();
        let mut log = Vec::new();
        for tick in 0..5 {
            step(&mut store, f64::from(tick) / 30., "frames:a:loop", &[], &[], &mut log);
        }
        let mut told = Vec::new();
        for tick in 5..12 {
            let shown = step(&mut store, f64::from(tick) / 30., "frames:no:loop:keep", &[], &["no"], &mut log);
            assert_eq!(shown.0.as_deref(), (tick == 5).then_some("a"), "{tick}");
            told.extend(shown.2);
        }
        assert_eq!(told, [MediaEvent::Failed]);
        for name in ["frames:account:12:loop", "frames:late:loop"] {
            let told: Vec<_> = (20..30).flat_map(|tick| step(&mut store, f64::from(tick) / 30., name, &["late"], &[], &mut log).2).collect();
            assert_eq!(told.len(), usize::from(name.contains("account")), "{name}: {told:?}");
        }
    }

    #[test]
    fn a_changed_key_drops_the_old_picture_at_once_unless_the_name_keeps_it() {
        let mut store: FrameStore = FrameStore::default();
        let mut log = Vec::new();
        for tick in 0..5 {
            step(&mut store, f64::from(tick) / 30., "frames:a:loop", &[], &[], &mut log);
        }
        let shown = step(&mut store, 0.2, "frames:b:loop", &["b"], &[], &mut log);
        assert_eq!((shown.0, shown.1), (None, None));
        let shown = step(&mut store, 0.3, "frames:b:loop:keep", &["b"], &[], &mut log);
        assert_eq!((shown.0, shown.1), (None, None));
    }

    #[test]
    fn a_refused_name_is_told_again_after_a_good_one_and_forgotten_with_its_element() {
        let mut store: FrameStore = FrameStore::default();
        let (bad, good) = ("frames:account:12:loop", "frames:a:loop");
        let told: Vec<_> = [bad, bad, good, bad, bad]
            .iter()
            .enumerate()
            .map(|(tick, name)| pass(&mut store, tick as f64, &[(1, name, 8)]).remove(0).events.len())
            .collect();
        assert_eq!(told, [1, 0, 0, 1, 0]);
        pass(&mut store, 6., &[]);
        assert!(store.refused.is_empty());
    }
}
