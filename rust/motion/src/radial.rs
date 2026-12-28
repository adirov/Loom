use crate::geometry::Point;
use crate::number::{max, min};
use crate::ring::{Fetching, FlowMeasure, RingCurve, RingMotion, RingTrack};
use std::f64::consts::{FRAC_PI_2, PI};
use std::ops::Deref;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialProgressSegment {
    pub from: Point,
    pub to: Point,
}

impl RadialProgressSegment {
    pub fn interpolated(self, other: Self, t: f64) -> Self {
        let lerp = |a: Point, b: Point| Point { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
        Self { from: lerp(self.from, other.from), to: lerp(self.to, other.to) }
    }

    pub fn length(self) -> f64 {
        (self.to.x - self.from.x).hypot(self.to.y - self.from.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialProgressGlyphGeometry {
    pub stem: RadialProgressSegment,
    pub first: RadialProgressSegment,
    pub second: RadialProgressSegment,
    pub line_width: f64,
}

impl RadialProgressGlyphGeometry {
    pub const RING_GAP: f64 = 1.;

    pub fn arrow(diameter: f64) -> Self {
        let factor = diameter / 50.;
        let head = 15. * factor;
        let length = 18. * factor;
        let offset = factor;
        let center = diameter / 2.;
        let tip = Point { x: center, y: center + length / 2. + offset };
        Self {
            stem: RadialProgressSegment {
                from: Point { x: center, y: center - length / 2. + offset },
                to: Point { x: center, y: center + length / 2. - 1. + offset },
            },
            first: RadialProgressSegment {
                from: Point { x: center - head / 2., y: center + length / 2. - head / 2. + offset },
                to: tip,
            },
            second: RadialProgressSegment {
                from: Point { x: center + head / 2., y: center + length / 2. - head / 2. + offset },
                to: tip,
            },
            line_width: if diameter < 24. { 1.3 } else { 2. },
        }
    }

    pub fn ring_path_diameter(diameter: f64, line_width: f64, twist: bool) -> f64 {
        if twist { diameter - line_width - line_width * line_width } else { diameter - line_width }
    }

    pub fn ring_inner_radius(diameter: f64, line_width: f64, twist: bool) -> f64 {
        Self::ring_path_diameter(diameter, line_width, twist) / 2. - line_width / 2.
    }

    pub fn ring_center(diameter: f64, scale: f64) -> Point {
        Point { x: diameter / 2., y: (diameter / 2. * scale).floor() / scale }
    }

    pub fn cross(diameter: f64, ring_inner_radius: f64) -> Self {
        let line_width = 2.;
        let size = (if diameter < 40. { 9.0_f64 } else { 14.0_f64 })
            .min((ring_inner_radius - line_width / 2. - Self::RING_GAP).max(0.) * 2.0_f64.sqrt());
        let center = Point { x: diameter / 2., y: diameter / 2. };
        Self {
            stem: RadialProgressSegment { from: center, to: center },
            first: RadialProgressSegment {
                from: Point { x: center.x - size / 2., y: center.y - size / 2. },
                to: Point { x: center.x + size / 2., y: center.y + size / 2. },
            },
            second: RadialProgressSegment {
                from: Point { x: center.x + size / 2., y: center.y - size / 2. },
                to: Point { x: center.x - size / 2., y: center.y + size / 2. },
            },
            line_width,
        }
    }

    pub fn morph(diameter: f64, ring_inner_radius: f64, value: f64) -> Self {
        let arrow = Self::arrow(diameter);
        let cross = Self::cross(diameter, ring_inner_radius);
        Self {
            stem: arrow.stem.interpolated(cross.stem, value),
            first: arrow.first.interpolated(cross.first, value),
            second: arrow.second.interpolated(cross.second, value),
            line_width: arrow.line_width + (cross.line_width - arrow.line_width) * value,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Glyph {
    #[default]
    None,
    Remote,
    Fetching,
    Impossible,
    Play,
    Success,
    Icon(u32),
}

impl Glyph {
    pub fn named(name: &str, icon: Option<u32>) -> Self {
        match name {
            "remote" | "download" => Self::Remote,
            "fetching" | "loading" | "cancel" => Self::Fetching,
            "impossible" | "impossibleFetching" => Self::Impossible,
            "play" => Self::Play,
            "success" | "done" | "check" => Self::Success,
            "icon" => icon.map_or(Self::None, Self::Icon),
            _ => Self::None,
        }
    }

    pub fn from_number(number: f64) -> Option<Self> {
        let known = [Self::None, Self::Remote, Self::Fetching, Self::Impossible, Self::Play, Self::Success];
        let whole = number as u32;
        if f64::from(whole) != number {
            return None;
        }
        Some(known.get(whole as usize).copied().unwrap_or_else(|| Self::Icon(whole - known.len() as u32)))
    }

    pub fn number(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Remote => 1.0,
            Self::Fetching => 2.0,
            Self::Impossible => 3.0,
            Self::Play => 4.0,
            Self::Success => 5.0,
            Self::Icon(index) => 6.0 + f64::from(index),
        }
    }

    pub fn is_fetching(self) -> bool {
        matches!(self, Self::Fetching | Self::Impossible)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RadialState {
    pub glyph: Glyph,
    pub progress: f64,
    pub force: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct RadialProgress {
    pub diameter: f64,
    pub line_width: f64,
    pub twist: bool,
    pub clockwise: bool,
    pub has_cancel_icon: bool,
    pub finishes_ring_fade: bool,
    pub scale: f64,
    state: RadialState,
    ring: RingMotion,
    morph: f64,
    morph_track: Option<RingTrack>,
    swap_from: Option<Glyph>,
    swap_from_morph: Option<f64>,
    swap_track: Option<RingTrack>,
    swap_scales: bool,
    flow_value: f64,
    flow_track: Option<RingTrack>,
    flow: Option<FlowMeasure>,
    is_rotating: bool,
    rotation_begin: f64,
    rotation_from: f64,
    rotation_phase: f64,
    rotation_start: Option<f64>,
}

impl Default for RadialProgress {
    fn default() -> Self {
        Self {
            diameter: 40.0,
            line_width: 2.0,
            twist: true,
            clockwise: true,
            has_cancel_icon: false,
            finishes_ring_fade: false,
            scale: 2.0,
            state: RadialState::default(),
            ring: RingMotion::default(),
            morph: 0.0,
            morph_track: None,
            swap_from: None,
            swap_from_morph: None,
            swap_track: None,
            swap_scales: true,
            flow_value: 0.0,
            flow_track: None,
            flow: None,
            is_rotating: false,
            rotation_begin: 0.0,
            rotation_from: 0.0,
            rotation_phase: 0.0,
            rotation_start: None,
        }
    }
}

const MORPH_DURATION: f64 = 0.3;
const SWAP_DURATION: f64 = 0.22;
const FLOW_DURATION: f64 = 0.4;
const ROTATION_SPEED: f64 = PI;

fn track(from: f64, to: f64, start: f64, duration: f64, curve: RingCurve) -> Option<RingTrack> {
    Some(RingTrack { from, to, start, delay: 0.0, duration, curve })
}

fn split(value: Option<f64>) -> [f64; 2] {
    [f64::from(value.is_some()), value.unwrap_or(0.0)]
}

fn joined([is_some, value]: [f64; 2]) -> Option<f64> {
    (is_some != 0.0).then_some(value)
}

impl RadialProgress {
    pub const NUMBERS: usize = 32 + 5 * RingTrack::NUMBERS;

    #[inline]
    pub fn from_numbers(numbers: &[f64; Self::NUMBERS]) -> Option<Self> {
        let (head, tracks) = numbers.split_first_chunk::<32>()?;
        let ([progress_track, alpha_track, morph_track, swap_track, flow_track], []) = tracks.as_chunks() else {
            return None;
        };
        let &[diameter, line_width, twist, clockwise, has_cancel_icon, finishes_ring_fade, scale, ref rest @ ..] = head;
        let &[glyph, progress, force, alpha, shown, target, morph, swap_from, ref rest @ ..] = rest;
        let &[has_swap_morph, swap_morph, swap_scales, flow_value, ref rest @ ..] = rest;
        let &[has_flow, flow_diameter, radius, stem_length, entry_distance, entry_angle, ref rest @ ..] = rest;
        let &[is_rotating, rotation_begin, rotation_from, rotation_phase, has_start, start, _] = rest;
        let ring = RingMotion::restored(
            [alpha, shown, target],
            RingTrack::from_numbers(progress_track)?,
            RingTrack::from_numbers(alpha_track)?,
        );
        let flow = FlowMeasure { diameter: flow_diameter, radius, stem_length, entry_distance, entry_angle };
        Some(Self {
            diameter,
            line_width,
            twist: twist != 0.0,
            clockwise: clockwise != 0.0,
            has_cancel_icon: has_cancel_icon != 0.0,
            finishes_ring_fade: finishes_ring_fade != 0.0,
            scale,
            state: RadialState { glyph: Glyph::from_number(glyph)?, progress, force: force != 0.0 },
            ring,
            morph,
            morph_track: RingTrack::from_numbers(morph_track)?,
            swap_from: if swap_from == -1.0 { None } else { Some(Glyph::from_number(swap_from)?) },
            swap_from_morph: joined([has_swap_morph, swap_morph]),
            swap_track: RingTrack::from_numbers(swap_track)?,
            swap_scales: swap_scales != 0.0,
            flow_value,
            flow_track: RingTrack::from_numbers(flow_track)?,
            flow: (has_flow != 0.0).then_some(flow),
            is_rotating: is_rotating != 0.0,
            rotation_begin,
            rotation_from,
            rotation_phase,
            rotation_start: joined([has_start, start]),
        })
    }

    pub fn numbers(&self) -> [f64; Self::NUMBERS] {
        let mut numbers = [0.0; Self::NUMBERS];
        let (head, tracks) = numbers.split_at_mut(32);
        let [has_swap_morph, swap_morph] = split(self.swap_from_morph);
        let [has_start, start] = split(self.rotation_start);
        let none = FlowMeasure { diameter: 0.0, radius: 0.0, stem_length: 0.0, entry_distance: 0.0, entry_angle: 0.0 };
        let flow = self.flow.unwrap_or(none);
        head.copy_from_slice(&[
            self.diameter,
            self.line_width,
            f64::from(self.twist),
            f64::from(self.clockwise),
            f64::from(self.has_cancel_icon),
            f64::from(self.finishes_ring_fade),
            self.scale,
            self.state.glyph.number(),
            self.state.progress,
            f64::from(self.state.force),
            self.ring.alpha(),
            self.ring.shown_progress(),
            self.ring.target_progress,
            self.morph,
            self.swap_from.map_or(-1.0, Glyph::number),
            has_swap_morph,
            swap_morph,
            f64::from(self.swap_scales),
            self.flow_value,
            f64::from(self.flow.is_some()),
            flow.diameter,
            flow.radius,
            flow.stem_length,
            flow.entry_distance,
            flow.entry_angle,
            f64::from(self.is_rotating),
            self.rotation_begin,
            self.rotation_from,
            self.rotation_phase,
            has_start,
            start,
            self.horizon(),
        ]);
        let shown = [
            self.ring.progress_track(),
            self.ring.alpha_track(),
            self.morph_track(),
            self.swap_track(),
            self.flow_track(),
        ];
        for (place, track) in tracks.as_chunks_mut().0.iter_mut().zip(shown) {
            *place = RingTrack::numbers(track);
        }
        numbers
    }

    pub fn state(&self) -> &RadialState {
        &self.state
    }

    pub fn ring(&self) -> &RingMotion {
        &self.ring
    }

    pub fn morph(&self) -> f64 {
        self.morph
    }

    pub fn morph_track(&self) -> Option<&RingTrack> {
        self.morph_track.as_ref()
    }

    pub fn swap_track(&self) -> Option<&RingTrack> {
        self.swap_track.as_ref()
    }

    pub fn flow_track(&self) -> Option<&RingTrack> {
        self.flow_track.as_ref()
    }

    pub fn flow_value(&self) -> f64 {
        self.flow_value
    }

    pub fn is_rotating(&self) -> bool {
        self.is_rotating
    }

    pub fn rotation_start(&self) -> Option<f64> {
        self.rotation_start
    }

    fn ring_diameter(&self) -> f64 {
        let width = self.line_width;
        if self.twist { self.diameter - width - width * width } else { self.diameter - width }
    }

    pub fn inner_radius(&self) -> f64 {
        self.ring_diameter() / 2.0 - self.line_width / 2.0
    }

    pub fn ring_radius(&self) -> f64 {
        self.ring_diameter() / 2.0
    }

    pub fn ring_center(&self) -> Point {
        Point { x: self.diameter / 2.0, y: (self.diameter / 2.0 * self.scale).floor() / self.scale }
    }

    pub fn flow(&mut self) -> FlowMeasure {
        let radius = self.ring_radius();
        match self.flow {
            Some(flow) if flow.diameter == self.diameter && flow.radius == radius => flow,
            _ => *self.flow.insert(FlowMeasure::new(self.diameter, self.ring_center(), radius)),
        }
    }

    fn morph_value(&self, glyph: Glyph) -> Option<f64> {
        match glyph {
            Glyph::Remote if !self.has_cancel_icon => Some(0.0),
            Glyph::Fetching if !self.has_cancel_icon => Some(1.0),
            _ => None,
        }
    }

    pub fn can_flow(&self) -> bool {
        self.diameter >= 24.0 && !self.has_cancel_icon && self.clockwise
    }

    pub fn is_flowing(&self) -> bool {
        self.flow_track.is_some() || self.flow_value > 0.0
    }

    fn is_flowing_in(&self) -> bool {
        self.flow_track.is_some_and(|track| track.to >= 1.0)
    }

    pub fn is_animating(&self) -> bool {
        self.ring.is_animating() || self.morph_track.is_some() || self.swap_track.is_some() || self.flow_track.is_some()
    }

    pub fn set(&mut self, state: RadialState, animated: bool, time: f64, reduce_motion: bool) {
        let previous = self.state.glyph;
        let glyph = state.glyph;
        self.state = state;
        self.advance(time);
        let changes = previous != glyph;
        let animated = animated && changes;
        let moves = animated && !reduce_motion;
        self.change_flow(previous, glyph, moves, changes, time);
        self.change_glyph(previous, glyph, animated, moves, changes, time);
        if glyph.is_fetching() {
            let target = if self.twist { max(state.progress, 0.05) } else { state.progress };
            if glyph == Glyph::Fetching && self.is_flowing_in() {
                self.ring.target_progress = target;
                return;
            }
            let change = Fetching {
                force: state.force,
                entering: !previous.is_fetching(),
                clockwise: self.clockwise,
                animated,
                keeps_fade: !self.finishes_ring_fade,
            };
            self.ring.set_fetching(target, &change, time);
            self.start_rotation(time);
        } else if self.ring.set_idle(glyph == Glyph::Remote, animated, time) {
            self.stop_rotation();
        }
    }

    fn change_flow(&mut self, previous: Glyph, glyph: Glyph, moves: bool, changes: bool, time: f64) {
        let is_resting_arrow = previous == Glyph::Remote
            && self.morph_track.is_none()
            && self.swap_track.is_none()
            && self.morph == 0.0
            && self.ring.alpha() == 0.0;
        let value = self.flow_value;
        if moves && self.can_flow() && glyph == Glyph::Fetching && (self.is_flowing() || is_resting_arrow) {
            let flow = self.flow();
            let slope = ROTATION_SPEED * flow.radius * FLOW_DURATION / max(1.0, flow.entry_distance);
            let curve = if value == 0.0 { RingCurve::Hermite(1.2, min(2.0, slope)) } else { RingCurve::EaseOut };
            self.flow_track = track(value, 1.0, time, FLOW_DURATION * max(0.35, 1.0 - value), curve);
        } else if moves && self.is_flowing() && glyph == Glyph::Remote {
            self.flow_track = track(value, 0.0, time, FLOW_DURATION * max(0.35, value), RingCurve::EaseOut);
        } else if changes {
            self.flow_track = None;
            self.flow_value = 0.0;
        }
    }

    fn change_glyph(&mut self, previous: Glyph, glyph: Glyph, animated: bool, moves: bool, changes: bool, time: f64) {
        if !changes {
            return;
        }
        let morph = self.morph_value(glyph);
        let can_morph = self.swap_track.is_none() && self.morph_value(previous).is_some();
        if let Some(to) = morph.filter(|_| moves && can_morph) {
            let duration = MORPH_DURATION * max(0.35, (to - self.morph).abs());
            self.morph_track = track(self.morph, to, time, duration, RingCurve::EaseOut);
            return;
        }
        self.swap_from_morph = (animated && can_morph).then_some(self.morph);
        self.swap_from = animated.then_some(previous);
        self.swap_track = if animated { track(0.0, 1.0, time, SWAP_DURATION, RingCurve::EaseOut) } else { None };
        if animated {
            self.swap_scales = moves;
        }
        self.morph_track = None;
        self.morph = morph.unwrap_or(if glyph.is_fetching() { 1.0 } else { 0.0 });
    }

    pub fn start_rotation(&mut self, time: f64) {
        self.rotation_start.get_or_insert(time);
        if self.twist && !self.is_rotating {
            self.is_rotating = true;
            self.rotation_begin = time;
            self.rotation_from = self.rotation_phase;
        }
    }

    pub fn stop_rotation(&mut self) {
        self.rotation_start = None;
        self.rotation_phase = 0.0;
        self.is_rotating = false;
    }

    fn complete_flow(&mut self, time: f64) {
        let flow = self.flow();
        self.flow_value = 0.0;
        self.ring.complete_flow(flow.handoff_progress(), time);
        self.stop_rotation();
        self.rotation_phase = flow.entry_angle + FRAC_PI_2;
        self.start_rotation(time);
    }

    pub fn advance(&mut self, time: f64) {
        if let Some(track) = self.flow_track {
            self.flow_value = track.value(time);
            if track.is_finished(time) {
                self.flow_track = None;
                self.flow_value = 0.0;
                if track.to >= 1.0 && self.state.glyph == Glyph::Fetching {
                    self.complete_flow(track.end());
                }
            }
        }
        if self.ring.advance(time).is_some() {
            self.stop_rotation();
        }
        if let Some(track) = self.morph_track {
            self.morph = track.value(time);
            if track.is_finished(time) {
                self.morph_track = None;
            }
        }
        if self.swap_track.is_some_and(|track| track.is_finished(time)) {
            self.swap_track = None;
            self.swap_from = None;
            self.swap_from_morph = None;
        }
    }

    fn ends(&self) -> [Option<f64>; 5] {
        let tracks = [
            self.ring.progress_track(),
            self.ring.alpha_track(),
            self.morph_track(),
            self.swap_track(),
            self.flow_track(),
        ];
        tracks.map(|track| track.map(RingTrack::end))
    }

    pub fn horizon(&self) -> f64 {
        let [progress, alpha, morph, swap, flow] = self.ends();
        let ends = [progress, alpha, morph, swap, flow.map(|end| end + 0.3)];
        ends.into_iter().flatten().reduce(|last, end| if last < end { end } else { last }).unwrap_or(0.0)
    }

    pub fn frame(&self, time: f64) -> Frame {
        let mut model = *self;
        model.advance(time);
        Frame::new(&model, time)
    }

    pub fn frames(&self, time: f64) -> Frames {
        let mut ends = [0.0; 6];
        let mut count = 0;
        for end in self.ends().into_iter().flatten().chain([self.horizon()]).filter(|end| *end > time) {
            let place = ends[..count].partition_point(|known| *known < end);
            if place == count || ends[place] != end {
                ends.copy_within(place..count, place + 1);
                ends[place] = end;
                count += 1;
            }
        }
        let mut model = *self;
        let mut list = [Frame::new(&model, time); 7];
        for (frame, end) in list[1..].iter_mut().zip(&ends[..count]) {
            model.advance(*end);
            *frame = Frame::new(&model, *end);
        }
        Frames { list, count: count + 1 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Frames {
    list: [Frame; 7],
    count: usize,
}

impl Deref for Frames {
    type Target = [Frame];

    fn deref(&self) -> &[Frame] {
        &self.list[..self.count]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spin {
    pub begin: f64,
    pub from: f64,
    pub duration: f64,
}

impl Spin {
    pub const TURN: f64 = 2.0 * PI / ROTATION_SPEED;

    pub fn new(frames: &[Frame]) -> Option<Self> {
        let last = frames.iter().rposition(|frame| frame.is_rotating)?;
        let Frame { rotation_begin: begin, rotation_from: from, .. } = frames[last];
        let duration = frames.get(last + 1).map_or(f64::INFINITY, |next| max(0.0, next.time - begin));
        Some(Self { begin, from, duration })
    }

    pub fn angle(&self, time: f64) -> f64 {
        let elapsed = time - self.begin;
        if elapsed >= 0.0 && elapsed < self.duration {
            self.from + elapsed % Self::TURN / Self::TURN * 2.0 * PI
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpinChange {
    Keep,
    Stop,
    Turn(Spin),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpinState {
    shown: Option<Spin>,
}

impl SpinState {
    pub fn shown(&self) -> Option<Spin> {
        self.shown
    }

    pub fn change(&mut self, next: Option<Spin>, is_turning: bool) -> SpinChange {
        if next == self.shown && (next.is_none() || is_turning) {
            return SpinChange::Keep;
        }
        self.shown = next;
        next.map_or(SpinChange::Stop, SpinChange::Turn)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingKey {
    pub alpha: f64,
    pub progress: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RingPicture {
    Arc { ring: RingKey, opacity: f64 },
    Cut(RingKey),
    Uncut,
    Unchanged,
}

impl RingPicture {
    pub fn new(ring: RingKey, cutout: bool, masked: bool, resting: bool) -> Self {
        if !cutout {
            let fades = ring.alpha > 0.0 && ring.alpha < 1.0;
            return if fades {
                Self::Arc { ring: RingKey { alpha: 1.0, ..ring }, opacity: ring.alpha }
            } else {
                Self::Arc { ring, opacity: 1.0 }
            };
        }
        if ring.alpha > 0.0 || masked && !resting {
            Self::Cut(ring)
        } else if resting {
            Self::Uncut
        } else {
            Self::Unchanged
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Content {
    Glyph(Glyph),
    Morph { value: f64, stem: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyKey {
    pub content: Content,
    pub alpha: f64,
    pub scale: f64,
    pub old: Option<Content>,
    pub old_alpha: f64,
    pub old_scale: f64,
    pub flow: Option<f64>,
}

impl Content {
    fn numbers(content: Option<Self>) -> [f64; 2] {
        match content {
            Some(Self::Glyph(glyph)) => [glyph.number(), 0.0],
            Some(Self::Morph { value, stem: false }) => [-1.0, value],
            Some(Self::Morph { value, stem: true }) => [-2.0, value],
            None => [-3.0, 0.0],
        }
    }
}

impl BodyKey {
    fn numbers(&self) -> [f64; 10] {
        let [content, value] = Content::numbers(Some(self.content));
        let [old, old_value] = Content::numbers(self.old);
        let [has_flow, flow] = split(self.flow);
        [content, value, self.alpha, self.scale, old, old_value, self.old_alpha, self.old_scale, has_flow, flow]
    }

    const fn single(content: Content, alpha: f64, scale: f64) -> Self {
        Self { content, alpha, scale, old: None, old_alpha: 0.0, old_scale: 1.0, flow: None }
    }

    pub fn resting(&self) -> Self {
        if self.alpha < 1.0 || self.scale != 1.0 {
            let empty = Self::single(Content::Glyph(Glyph::None), 0.0, 1.0);
            return Self { old: Some(self.content), old_alpha: self.alpha, old_scale: self.scale, ..empty };
        }
        Self::single(self.content, 1.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub time: f64,
    pub ring_alpha: f64,
    pub progress: f64,
    pub body: BodyKey,
    pub is_rotating: bool,
    pub rotation_begin: f64,
    pub rotation_from: f64,
}

impl Frame {
    pub const NUMBERS: usize = 27;

    pub fn numbers(&self) -> [f64; Self::NUMBERS] {
        let ring = self.ring();
        let mut numbers = [0.0; Self::NUMBERS];
        numbers[..7].copy_from_slice(&[
            1.0,
            self.time,
            f64::from(self.is_rotating),
            self.rotation_begin,
            self.rotation_from,
            ring.alpha,
            ring.progress,
        ]);
        numbers[7..17].copy_from_slice(&self.body.numbers());
        numbers[17..].copy_from_slice(&self.shown_body().numbers());
        numbers
    }

    pub fn new(model: &RadialProgress, time: f64) -> Self {
        let glyph = Content::Glyph(model.state.glyph);
        let body = if let (Some(from), Some(track)) = (model.swap_from, model.swap_track) {
            let t = track.value(time);
            let old = model.swap_from_morph.map_or(Content::Glyph(from), |value| Content::Morph { value, stem: true });
            let (scale, old_scale) = if model.swap_scales { (0.6 + 0.4 * t, 1.0 - 0.4 * t) } else { (1.0, 1.0) };
            BodyKey { content: glyph, alpha: t, scale, old: Some(old), old_alpha: 1.0 - t, old_scale, flow: None }
        } else if model.is_flowing() {
            let content = Content::Morph { value: model.morph, stem: false };
            BodyKey { flow: Some(model.flow_value), ..BodyKey::single(content, 1.0, 1.0) }
        } else if model.morph_track.is_some() {
            BodyKey::single(Content::Morph { value: model.morph, stem: true }, 1.0, 1.0)
        } else {
            BodyKey::single(glyph, 1.0, 1.0)
        };
        Self {
            time,
            ring_alpha: model.ring.alpha(),
            progress: model.ring.shown_progress(),
            body,
            is_rotating: model.is_rotating,
            rotation_begin: model.rotation_begin,
            rotation_from: model.rotation_from,
        }
    }

    pub fn shown_body(&self) -> BodyKey {
        let body = &self.body;
        match body.old {
            Some(old) if body.alpha <= 0.001 => BodyKey::single(old, body.old_alpha, body.old_scale).resting(),
            Some(_) if body.old_alpha <= 0.001 => BodyKey::single(body.content, body.alpha, body.scale).resting(),
            _ => *body,
        }
    }

    pub fn ring(&self) -> RingKey {
        if self.ring_alpha > 0.001 {
            RingKey { alpha: min(1.0, self.ring_alpha), progress: self.progress }
        } else {
            RingKey { alpha: 0.0, progress: 0.0 }
        }
    }
}
