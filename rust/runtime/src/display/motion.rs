use super::affine::Affine;
use super::depth::Depth;
use super::effects::Effects;
use super::keyframes::{Channel, Keyframes, Playing, Settling, TextReveal};
use super::letters::{Moment, ShownLetters, Timeline};
use super::list::Grid;
use super::shader::Shader;
use super::shader_glide::ShaderGlide;
use super::theme::{Ink, Rgba, Theme};
use super::scene::is_plain;
use super::update::{Updates, is_inside_row, is_near};
use crate::hashing::Map;
use crate::identity::InstanceId;
use crate::layout::page::PageLayout;
use crate::layout::style::flag;
use crate::layout::tree::{Kind, NIL, Tree, bit};
use crate::model::Frame;
use loom_motion::{Curve, CurveKind, KeyframeOptions, Timing};
use loom_motion::transforms::Matrix;
use std::collections::hash_map::Entry;
use std::ops::Range;
use std::sync::Arc;

pub(crate) const FRAME: f64 = 1.0 / 60.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motions {
    pub duration: f64,
    pub curve: Option<Curve>,
    pub color: Option<Box<Curve>>,
    pub keyframes: Option<Arc<Keyframes>>,
    pub has_own_text: bool,
    pub scrub: Option<f64>,
}

impl Motions {
    pub(crate) fn moves(&self) -> Option<Curve> {
        let plain = || Curve::named("default", self.duration, 0.0);
        (self.duration > 0.0).then(|| self.curve.unwrap_or_else(plain))
    }
}

fn blend(from: f64, to: f64, by: f64) -> f64 {
    from + (to - from) * by
}

pub(crate) fn nearest_turn(angle: f64) -> f64 {
    let rest = angle % 360.0;
    let half = rest.abs() * 2.0;
    let is_odd = (angle / 360.0).trunc() % 2.0 != 0.0;
    if half > 360.0 || half == 360.0 && is_odd { rest - 360.0_f64.copysign(rest) } else { rest }
}

pub(crate) trait Blended: Clone + PartialEq {
    fn blended(self, to: Self, by: f64) -> Self;
}

impl Blended for f64 {
    fn blended(self, to: Self, by: f64) -> Self {
        blend(self, to, by)
    }
}

impl<const N: usize> Blended for [f64; N] {
    fn blended(self, to: Self, by: f64) -> Self {
        std::array::from_fn(|at| blend(self[at], to[at], by))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lengths<const N: usize>(pub [f64; N]);

impl<const N: usize> Blended for Lengths<N> {
    fn blended(self, to: Self, by: f64) -> Self {
        Self(self.0.blended(to.0, by).map(|length| length.max(0.0)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Radii {
    pub values: [f64; 4],
    pub smooth: bool,
}

impl Blended for Radii {
    fn blended(self, to: Self, by: f64) -> Self {
        Self { values: Lengths(self.values).blended(Lengths(to.values), by).0, smooth: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub scale: [f64; 2],
    pub angle: f64,
    pub offset: [f64; 2],
}

impl Turn {
    pub const STILL: Self = Self { scale: [1.0; 2], angle: 0.0, offset: [0.0; 2] };

    pub(super) fn linear(self) -> Affine {
        Affine::turned(self.angle.to_radians()).then(Affine::scaled(self.scale[0], self.scale[1]))
    }
}

impl Blended for Turn {
    fn blended(self, to: Self, by: f64) -> Self {
        Self {
            scale: self.scale.blended(to.scale, by),
            angle: self.angle + nearest_turn(to.angle - self.angle) * by,
            offset: self.offset.blended(to.offset, by),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tone {
    pub ink: Ink,
    pub color: Option<Rgba>,
    pub has_state: bool,
}

impl Tone {
    pub const NONE: Self = Self { ink: Ink::NONE, color: None, has_state: false };

    fn is_none(self) -> bool {
        self.ink == Ink::NONE && self.color.is_none() && !self.has_state
    }
}

impl PartialEq for Tone {
    fn eq(&self, other: &Self) -> bool {
        self.ink == other.ink
    }
}

impl Blended for Tone {
    fn blended(self, to: Self, by: f64) -> Self {
        let hidden = |color: Rgba| [color[0], color[1], color[2], 0.0];
        let Some(mut from) = self.color.or(to.color.map(hidden)) else { return to };
        let Some(mut end) = to.color.or(self.color.map(hidden)) else { return to };
        if from[3] == 0.0 {
            from = hidden(end);
        }
        if end[3] == 0.0 {
            end = hidden(from);
        }
        Self { ink: to.ink, color: Some(from.blended(end, by.clamp(0.0, 1.0))), has_state: to.has_state }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownShadow {
    pub ink: Ink,
    pub opacity: f64,
    pub radius: f64,
    pub offset: [f64; 2],
    pub follows_content: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub frame: Frame,
    pub opacity: f64,
    pub turn: Turn,
    pub radii: [f64; 4],
    pub smooth_corners: bool,
    pub fill: Tone,
    pub border: f64,
    pub edge: Tone,
    pub shadow: Option<ShownShadow>,
    pub blur: Option<f64>,
    pub spacing: Option<f64>,
    pub trim: Option<[f64; 2]>,
    pub line_width: Option<f64>,
    pub phase: Option<f64>,
    pub shadow_opacity: Option<f64>,
    pub window: Option<super::rect_mask::Window>,
    pub reveal: Option<TextReveal>,
}

impl Shown {
    pub(super) fn corners(self) -> Radii {
        Radii { values: self.radii, smooth: self.smooth_corners }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pace {
    curve: Curve,
    start: f64,
}

impl Pace {
    pub fn new(mut curve: Curve, start: f64) -> Self {
        let playing = curve.playing_duration();
        if playing < f64::from(f32::MAX) {
            curve.duration = playing;
        }
        Self { curve, start }
    }

    fn move_on(&mut self, by: f64) {
        self.start -= by;
    }

    fn is_over(&self, now: f64, tail: f64) -> bool {
        now - self.start >= self.curve.delay + self.curve.duration + tail
    }

    fn progress(&self, now: f64) -> f64 {
        self.curve.progress(now - self.start)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Track<T> {
    target: T,
    start: Option<Box<(T, Pace)>>,
}

impl<T: Blended> Track<T> {
    pub fn new(target: T) -> Self {
        Self { target, start: None }
    }

    pub fn departing(from: T, target: T, curve: Curve, began: f64) -> Self {
        Self { start: (from != target).then(|| Box::new((from, Pace::new(curve, began)))), target }
    }

    pub fn value(&self, now: f64) -> T {
        let Some((from, pace)) = self.start.as_deref() else { return self.target.clone() };
        from.clone().blended(self.target.clone(), pace.progress(now))
    }

    pub fn aim(&mut self, target: T, pace: Option<Pace>, keeps: bool, now: f64) -> T {
        self.aim_after(target, pace, keeps, now, 0.0)
    }

    #[inline(always)]
    pub fn aim_after(
        &mut self,
        target: T,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
        tail: f64,
    ) -> T {
        if self.start.is_none() && (target == self.target || pace.is_none()) {
            self.target = target.clone();
            return target;
        }
        self.aim_after_slow(target, pace, keeps, now, tail)
    }

    fn aim_after_slow(
        &mut self,
        target: T,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
        tail: f64,
    ) -> T {
        let restarts = target != self.target;
        self.turn_to(target, restarts, pace, keeps, now, tail)
    }

    fn turn_to(
        &mut self,
        target: T,
        restarts: bool,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
        tail: f64,
    ) -> T {
        let Some(slot) = self.start.as_deref() else {
            if restarts && let Some(pace) = pace {
                let from = std::mem::replace(&mut self.target, target);
                self.start = Some(Box::new((from, pace)));
                return self.value(now);
            }
            self.target = target.clone();
            return target;
        };
        if slot.1.is_over(now, tail) {
            if restarts && let Some(pace) = pace {
                let from = std::mem::replace(&mut self.target, target);
                if let Some(boxed) = &mut self.start {
                    **boxed = (from, pace);
                }
                return self.value(now);
            }
            self.start = None;
            self.target = target.clone();
            return target;
        }
        if restarts {
            if let Some(pace) = pace {
                let from = self.value(now);
                if let Some(boxed) = &mut self.start {
                    **boxed = (from, pace);
                }
            } else if !keeps {
                self.start = None;
            }
        }
        self.target = target;
        self.value(now)
    }

    pub(super) fn interval(&self) -> Option<[f64; 2]> {
        self.start.as_deref().map(|(_, pace)| [pace.start, pace.start + pace.curve.playing_duration()])
    }

    pub fn target(&self) -> &T {
        &self.target
    }

    #[inline(always)]
    pub fn runs(&self) -> bool {
        self.start.is_some()
    }

    pub fn move_on(&mut self, by: f64) {
        if let Some((_, pace)) = self.start.as_deref_mut() {
            pace.move_on(by);
        }
    }

    pub fn settle(&mut self, now: f64) -> bool {
        self.aim(self.target.clone(), None, true, now);
        self.runs()
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FlatTrack<T: Copy> {
    pub(super) target: T,
    pub(super) start: Option<(T, Pace)>,
}

impl<T: Copy + Blended> FlatTrack<T> {
    #[inline(always)]
    pub(super) fn new(target: T) -> Self {
        Self { target, start: None }
    }

    #[inline(always)]
    pub(super) fn from_track(track: &Track<T>) -> Self {
        Self { target: track.target, start: track.start.as_deref().copied() }
    }

    #[inline(always)]
    pub(super) fn value(&self, now: f64) -> T {
        let Some((from, pace)) = self.start else { return self.target };
        from.blended(self.target, pace.progress(now))
    }

    #[inline(always)]
    pub(super) fn runs(&self) -> bool {
        self.start.is_some()
    }
}

#[derive(Clone)]
pub struct ExitColor {
    track: Track<Tone>,
    initial: f64,
}

fn initial([.., alpha]: Rgba) -> f64 {
    (alpha * 255.0).round() / 255.0
}

fn faded([red, green, blue, now]: Rgba, initial: f64, alpha: f64) -> Rgba {
    [red, green, blue, now / initial * alpha]
}

impl ExitColor {
    pub(super) fn capture(track: Track<Tone>, drawn: Rgba, time: f64) -> Option<Self> {
        let color = track.value(time).color?;
        let initial = initial(color);
        (color == drawn && initial > 0.0).then_some(Self { track, initial })
    }

    pub fn at(&self, time: f64, alpha: f64) -> Rgba {
        faded(self.track.value(time).color.unwrap_or_default(), self.initial, alpha)
    }
}

#[derive(Clone, Debug)]
struct MovingShadow {
    plan: Option<ShownShadow>,
    opacity: Track<f64>,
    radius: Track<f64>,
    offset: Track<[f64; 2]>,
}

impl MovingShadow {
    fn new(plan: Option<ShownShadow>) -> Self {
        Self {
            plan,
            opacity: Track::new(plan.map_or(0.0, |plan| plan.opacity)),
            radius: Track::new(plan.map_or(0.0, |plan| plan.radius)),
            offset: Track::new(plan.map_or([0.0; 2], |plan| plan.offset)),
        }
    }

    fn runs(&self) -> bool {
        self.opacity.runs() || self.radius.runs() || self.offset.runs()
    }

    fn move_on(&mut self, by: f64) {
        self.opacity.move_on(by);
        self.radius.move_on(by);
        self.offset.move_on(by);
    }

    fn value(&self, now: f64) -> Option<ShownShadow> {
        let mut shown = self.plan?;
        shown.offset = self.offset.value(now);
        shown.radius = self.radius.value(now).max(0.0);
        shown.opacity = f64::from((self.opacity.value(now) as f32).clamp(0.0, 1.0));
        Some(shown)
    }

    fn aim(
        &mut self,
        next: Option<ShownShadow>,
        dress: Option<Pace>,
        fading: Option<Pace>,
        keeps: bool,
        now: f64,
        tail: f64,
    ) -> Option<ShownShadow> {
        if self.plan.is_none() && next.is_none() {
            return None;
        }
        let strength =
            self.opacity
                .aim_after(next.map_or(0.0, |next| next.opacity), fading, keeps, now, tail);
        let kept = if self.opacity.runs() { self.plan } else { None };
        let Some(mut shown) = next.or(kept) else {
            *self = Self::new(None);
            return None;
        };
        let glide = self.plan.and(dress);
        self.plan = Some(shown);
        shown.offset = self.offset.aim_after(shown.offset, glide, keeps, now, tail);
        shown.radius = self.radius.aim_after(shown.radius, glide, keeps, now, tail).max(0.0);
        shown.opacity = f64::from((strength as f32).clamp(0.0, 1.0));
        Some(shown)
    }
}

#[path = "path_motion.rs"]
pub(super) mod path_motion;
#[path = "moving_sides.rs"]
mod moving_sides;
use moving_sides::{GlideSides, MotionSides};
pub use moving_sides::SlidSides;
pub(super) use moving_sides::Sides;

#[path = "implicit.rs"]
mod implicit;

#[derive(Clone, Debug)]
struct DressTracks {
    turn: Track<Turn>,
    edge: Track<Tone>,
    border: Track<f64>,
    blur: Track<f64>,
    spacing: Track<f64>,
    trim: Track<[f64; 2]>,
}

impl DressTracks {
    fn default_resting() -> Self {
        Self {
            turn: Track::new(Turn::STILL),
            edge: Track::new(Tone::NONE),
            border: Track::new(0.0),
            blur: Track::new(0.0),
            spacing: Track::new(0.0),
            trim: Track::new(WHOLE),
        }
    }

    #[inline(always)]
    fn is_needed(turn: Turn, border: f64, edge: Tone, blur: f64, spacing: f64, trim: [f64; 2]) -> bool {
        turn != Turn::STILL
            || border != 0.0
            || !edge.is_none()
            || blur != 0.0
            || spacing != 0.0
            || trim != WHOLE
    }

    #[inline]
    fn is_resting_default(&self) -> bool {
        !self.runs()
            && !Self::is_needed(
                self.turn.target,
                self.border.target,
                self.edge.target,
                self.blur.target,
                self.spacing.target,
                self.trim.target,
            )
    }

    #[inline(always)]
    fn runs(&self) -> bool {
        self.trim.runs() || self.runs_besides_trim()
    }

    #[inline(always)]
    fn runs_besides_trim(&self) -> bool {
        self.turn.runs()
            || self.border.runs()
            || self.edge.runs()
            || self.blur.runs()
            || self.spacing.runs()
    }
}

#[derive(Default)]
struct KeyedMotion {
    playing: Option<Playing>,
    settling: Option<Settling>,
    looped: Option<super::Loop>,
    trim_loop: Option<super::Loop>,
    playback: Option<Box<implicit::Playback>>,
    keyed_path: Option<Arc<str>>,
    mask_progress: Option<f64>,
    shade_progress: Option<f64>,
    angle_progress: Option<f64>,
    letters: Option<Box<ShownLetters>>,
    landed: Option<Arc<Keyframes>>,
    matrix: Option<Option<Box<Matrix>>>,
    moves_mask: bool,
    settled: bool,
    goes_on: bool,
}

impl KeyedMotion {
    fn is_empty(&self) -> bool {
        self.playing.is_none()
            && self.settling.is_none()
            && self.looped.is_none()
            && self.trim_loop.is_none()
            && self.playback.is_none()
            && self.keyed_path.is_none()
            && self.mask_progress.is_none()
            && self.shade_progress.is_none()
            && self.angle_progress.is_none()
            && self.letters.is_none()
            && self.landed.is_none()
            && self.matrix.is_none()
            && !self.moves_mask
            && !self.settled
    }
}

pub(crate) struct Motion {
    pub(super) picture_size: [f64; 2],
    anchor: [f64; 2],
    center: Track<[f64; 2]>,
    size: Track<Lengths<2>>,
    opacity: Track<f64>,
    radii: Track<Radii>,
    fill: Track<Tone>,
    shown: Option<Box<Shown>>,
    shadow: Option<Box<MovingShadow>>,
    dress: Option<Box<DressTracks>>,
    keyed: Option<Box<KeyedMotion>>,
    depth: Option<Box<Track<Depth>>>,
    path: Option<Box<path_motion::Outline>>,
    sides: Option<MotionSides>,
    shader: Option<Box<ShaderGlide>>,
    pub(super) followed: Option<Box<(Arc<super::Effects>, Arc<super::Effects>)>>,
    paint: u32,
    pub lent: bool,
    unseen: bool,
    lands: bool,
}

const WHOLE: [f64; 2] = [0.0, 1.0];

impl Track<[f64; 2]> {
    fn stroke_loop(&self) -> Option<super::Loop> {
        let &(from, pace) = self.start.as_deref()?;
        let (index, channel) = match (from[0] != self.target[0], from[1] != self.target[1]) {
            (true, false) => (0, Channel::StrokeStart),
            (false, true) => (1, Channel::StrokeEnd),
            _ => return None,
        };
        let Curve { duration, delay, kind } = pace.curve;
        let timing = match kind {
            CurveKind::Preset(name) => Timing::Preset(name),
            CurveKind::Bezier(points) => Timing::Bezier(points),
            CurveKind::Spring { .. } => return None,
        };
        let options = KeyframeOptions { duration, timing, ..Default::default() };
        Some(super::Loop::tween(channel, [from[index], self.target[index]], pace.start + delay, options))
    }

    fn carry(&mut self, to: [f64; 2]) {
        if let Some((from, _)) = self.start.as_deref_mut() {
            for axis in 0..2 {
                from[axis] += to[axis] - self.target[axis];
            }
        }
        self.target = to;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Uneven {
    Straight,
    Mirrored,
    Turned,
}

struct Lean {
    end: usize,
    element: u32,
    origin: Option<[f64; 2]>,
    whole: Affine,
    is_known: bool,
}

fn around(tree: &Tree, e: u32, mut turns: &[Lean]) -> Affine {
    while let Some((last, rest)) = turns.split_last() && last.element == e {
        turns = rest;
    }
    let mut parent = if turns.is_empty() { NIL } else { tree.n(e).parent };
    while parent != NIL {
        if let Some(turn) = turns.iter().rev().find(|turn| turn.element == parent) {
            return turn.whole;
        }
        parent = tree.n(parent).parent;
    }
    Affine::moved(0., 0.)
}

#[derive(Clone)]
struct Keyed {
    playing: Playing,
    flips: bool,
    mirrored: bool,
    moves_anchor: bool,
    way: Option<Uneven>,
    trim: FlatTrack<[f64; 2]>,
    phase: f64,
    shade: f64,
}

#[derive(Clone, Copy)]
struct GlideDress {
    turn: FlatTrack<Turn>,
    border: FlatTrack<f64>,
    edge: FlatTrack<Tone>,
    blur: FlatTrack<f64>,
}

#[derive(Clone, Copy)]
struct Glide {
    is_owner: bool,
    center: FlatTrack<[f64; 2]>,
    size: FlatTrack<Lengths<2>>,
    radii: FlatTrack<Radii>,
    dress: u32,
    shows: [bool; 3],
    within: Affine,
    anchor: [f64; 2],
    pivot: Option<[f64; 2]>,
    sides: u32,
    keyed: u32,
}

impl Glide {
    #[inline]
    fn keyed<'a>(&self, keyed: &'a [Keyed], now: f64) -> Option<(&'a Keyed, f64)> {
        let keyed = keyed.get(self.keyed as usize)?;
        Some((keyed, keyed.playing.progress(now)?))
    }

    #[inline]
    fn dress<'a>(&self, dresses: &'a [GlideDress]) -> Option<&'a GlideDress> {
        dresses.get(self.dress as usize)
    }

    fn turn(&self, dresses: &[GlideDress], keyed: &[Keyed], now: f64) -> Turn {
        let mut turn = self.dress(dresses).map_or(Turn::STILL, |dress| dress.turn.value(now));
        if let Some((keyed, progress)) = self.keyed(keyed, now) {
            keyframe_turn(&mut turn, |channel| keyed.playing.value(channel, progress), keyed.flips, keyed.mirrored);
        }
        turn
    }

    fn frame(&self, keyed: &[Keyed], now: f64) -> ([f64; 2], [f64; 2]) {
        let (center, Lengths(size)) = (self.center.value(now), self.size.value(now));
        let Some((keyed, progress)) = self.keyed(keyed, now) else { return (center, size) };
        let [(x, width), (y, height)] = [Channel::Width, Channel::Height].map(|channel| {
            let axis = usize::from(channel == Channel::Height);
            let shown = keyed.playing.value(channel, progress);
            held(center[axis] - size[axis] / 2., size[axis], shown, self.anchor[axis], keyed.moves_anchor)
        });
        ([x + width / 2., y + height / 2.], [width, height])
    }

    fn radii(&self, keyed: &[Keyed], now: f64) -> [f64; 4] {
        let keyed = self.keyed(keyed, now).and_then(|(keyed, progress)| keyed.playing.value(Channel::CornerRadius, progress));
        keyed.map_or_else(|| self.radii.value(now).values, |radius| [radius.max(0.); 4])
    }

    fn way(&self, dresses: &[GlideDress], playing: &Playing, flips: bool) -> Option<Uneven> {
        let (mut scale, mut scale_x, mut scale_y, mut rotation) = (None, None, None, None);
        for (channel, values, segments) in playing.source.tracks() {
            match channel {
                Channel::Scale if scale.is_none() => scale = Some((values, segments)),
                Channel::ScaleX if scale_x.is_none() => scale_x = Some((values, segments)),
                Channel::ScaleY if scale_y.is_none() => scale_y = Some((values, segments)),
                Channel::Rotation if rotation.is_none() => rotation = Some((values, segments)),
                _ => {}
            }
        }
        let turn = self.dress(dresses).map(|dress| &dress.turn);
        let turn_target = turn.map_or(Turn::STILL, |turn| turn.target);
        let turn_start = turn.and_then(|turn| turn.start.as_ref());
        if rotation.is_none() && scale_x.is_none() && scale_y.is_none() && turn_start.is_none() {
            let sx = if flips { -turn_target.scale[0] } else { turn_target.scale[0] };
            let sy = turn_target.scale[1];
            match scale {
                Some((keys, _)) if !keys.is_empty() => {
                    let x0 = keys[0];
                    if !turn_target.angle.is_nan()
                        && keys.iter().all(|&v| v * x0 >= 0.)
                        && (!playing.ends() || (sx * x0 == sy * x0 && sx * x0 >= 0. && sy * x0 >= 0.))
                    {
                        return None;
                    }
                }
                _ => {
                    if !sx.is_nan() && !sy.is_nan() && !turn_target.angle.is_nan() {
                        return None;
                    }
                }
            }
        }
        let poses = [turn_start.map_or(turn_target, |(from, _)| *from), turn_target];
        let ends = playing.ends();
        let shown = |track: Option<(_, _)>, own: [f64; 2]| {
            let keys: &[f64] = track.map_or(&[], |(values, _)| values);
            keys.iter().copied().chain(own.into_iter().filter(move |_| keys.is_empty() || ends))
        };
        let (across, down) = (scale_x.or(scale), scale_y.or(scale));
        let xs = || shown(across, poses.map(|pose| if flips { -pose.scale[0] } else { pose.scale[0] }));
        let ys = || shown(down, poses.map(|pose| pose.scale[1]));
        let angles = || shown(rotation, poses.map(|pose| pose.angle));
        let [x0, y0, angle] = [xs().next(), ys().next(), angles().next()].map(Option::unwrap_or_default);
        let is_even = across == down && xs().zip(ys()).all(|(x, y)| x * y0 == y * x0 && x * x0 >= 0. && y * y0 >= 0.);
        let is_straight = angles().all(|value| value == angle);
        if is_straight && (is_even || xs().all(|x| x == x0) && ys().all(|y| y == y0)) {
            return None;
        }
        Some(if !is_straight || angle != 0. || self.within.b != 0. || self.within.c != 0. {
            Uneven::Turned
        } else if xs().chain(ys()).any(|side| side <= 0.) {
            Uneven::Mirrored
        } else {
            Uneven::Straight
        })
    }

    fn line(&self, keyed: &[Keyed], now: f64) -> Option<([f64; 2], f64)> {
        let keyed = keyed.get(self.keyed as usize).filter(|keyed| keyed.playing.moves_line())?;
        let value = |channel| keyed.playing.value(channel, keyed.playing.progress(now)?);
        let [start, end] = keyed.trim.value(now);
        Some(([value(Channel::StrokeStart).unwrap_or(start), value(Channel::StrokeEnd).unwrap_or(end)], value(Channel::DashPhase).unwrap_or(keyed.phase)))
    }

    fn shade(&self, keyed: &[Keyed], start: f64, now: f64) -> Option<f64> {
        let keyed = keyed.get(self.keyed as usize).filter(|keyed| keyed.playing.has_channel(Channel::ShadowOpacity))?;
        let value = |time| keyed.playing.value(Channel::ShadowOpacity, keyed.playing.progress(time)?);
        let [old, new] = [start, now].map(|time| value(time).unwrap_or(keyed.shade).clamp(0., 1.));
        (old > 0.).then(|| new / old)
    }

    fn scales(&self, keyed: &[Keyed]) -> bool {
        self.pivot.is_some() && keyed.get(self.keyed as usize).is_some_and(|keyed| keyed.playing.has_channel(Channel::Scale))
    }

    fn blurred(&self, dresses: &[GlideDress], start: f64, now: f64) -> f64 {
        let Some(dress) = self.dress(dresses) else { return 0. };
        let [old, new] = [start, now].map(|time| dress.blur.value(time).max(0.));
        new - old
    }

    fn edged(&self, dresses: &[GlideDress], start: f64, now: f64) -> SlidEdge {
        let Some(dress) = self.dress(dresses) else { return SlidEdge::default() };
        let [old, new] = [start, now].map(|time| dress.border.value(time).max(0.));
        let color = dress.edge.runs().then(|| [start, now].map(|time| dress.edge.value(time).color));
        SlidEdge { growth: new - old, colors: color.and_then(|[old, new]| Some([old?, new?])) }
    }

    fn turned(&self, dresses: &[GlideDress], keyed: &[Keyed], start: f64, now: f64) -> Option<Affine> {
        let pivot = self.pivot?;
        let [old, new] = [start, now].map(|time| self.turn(dresses, keyed, time));
        if (old.scale, old.angle) == (new.scale, new.angle) {
            return None;
        }
        let by = self.carried(dresses, keyed, start, now);
        let [x, y] = [pivot[0] + by.tx, pivot[1] + by.ty];
        let turn = self.within.inverse()?.then(old.linear().inverse()?).then(new.linear()).then(self.within);
        Some(Affine::moved(-x, -y).then(turn).then(Affine::moved(x, y)))
    }

    fn unevenly(&self, dresses: &[GlideDress], keyed: &[Keyed]) -> Option<Uneven> {
        if let Some(keyed) = keyed.get(self.keyed as usize) {
            return keyed.way.filter(|_| self.pivot.is_some());
        }
        let dress = self.dress(dresses)?;
        let (from, to) = (dress.turn.start?.0, dress.turn.target);
        let ([left, up], [right, down]) = (from.scale, to.scale);
        if self.pivot.is_none() || from.angle == to.angle && left * down == up * right && left * right >= 0. && up * down >= 0. {
            return None;
        }
        Some(if from.angle != 0. || to.angle != 0. || self.within.b != 0. || self.within.c != 0. {
            Uneven::Turned
        } else if [left, up, right, down].iter().any(|side| *side <= 0.) {
            Uneven::Mirrored
        } else {
            Uneven::Straight
        })
    }

    fn carried(&self, dresses: &[GlideDress], keyed: &[Keyed], start: f64, now: f64) -> Affine {
        let [old, new] = [start, now].map(|time| {
            let (([x, y], [width, height]), offset) = (self.frame(keyed, time), self.turn(dresses, keyed, time).offset);
            let [u, v] = self.anchor;
            let [across, down] = [0, 1].map(|axis| if self.shows[axis] { offset[axis] } else { 0. });
            [x + (u - 0.5) * width + across, y + (v - 0.5) * height + down]
        });
        Affine::moved(new[0] - old[0], new[1] - old[1]).then(self.within)
    }

    fn reframed(&self, dresses: &[GlideDress], keyed: &[Keyed], frame: Frame, start: f64, now: f64) -> Frame {
        let Slid { by: [x, y], growth: [width, height], .. } = self.since(keyed, start, now);
        let by = self.carried(dresses, keyed, start, now);
        Frame { x: frame.x + x + by.tx, y: frame.y + y + by.ty, width: frame.width + width, height: frame.height + height }
    }

    fn since(&self, keyed: &[Keyed], start: f64, now: f64) -> Slid {
        let [(_, old), (_, new)] = [start, now].map(|time| self.frame(keyed, time));
        let growth = [0, 1].map(|axis| new[axis] - old[axis]);
        let radii = [start, if self.shows[2] { now } else { start }].map(|time| self.radii(keyed, time));
        Slid { by: [0, 1].map(|axis| -self.anchor[axis] * growth[axis]), growth, radii: Some(radii), ..Default::default() }
    }

    fn placed(&self, dresses: &[GlideDress], keyed: &[Keyed], slid: Slid, start: f64, now: f64) -> Slid {
        let by = self.carried(dresses, keyed, start, now);
        let own = if self.pivot.is_some() { self.turn(dresses, keyed, start).linear() } else { Affine::moved(0., 0.) };
        let Affine { a, b, c, d, .. } = own.then(self.within);
        let ([x, y], [width, height]) = (slid.by, slid.growth);
        if [a, b, c, d] == [1., 0., 0., 1.] {
            return Slid { by: [x + by.tx, y + by.ty], ..slid };
        }
        let (across, down) = (a.hypot(b), c.hypot(d));
        let scale = (across * down).sqrt();
        Slid {
            by: [x * a + y * c + by.tx, x * b + y * d + by.ty],
            growth: [width * across, height * down],
            radii: slid.radii.map(|radii| radii.map(|corners| corners.map(|radius| radius * scale))),
            sides: slid.sides.map(|sides| sides.scaled([across, down])),
            turn: slid.turn,
            edge: slid.edge.map(|edge| edge.scaled(scale)),
            blur: slid.blur * scale,
        }
    }

    fn sides_since(&self, sides: &[GlideSides], keyed: &[Keyed], start: f64, now: f64) -> Option<SlidSides> {
        let glide_sides = sides.get(self.sides as usize)?;
        let [(_, old), (_, new)] = [start, now].map(|time| self.frame(keyed, time));
        Some(glide_sides.change(start, old, now, new))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slid {
    pub by: [f64; 2],
    pub growth: [f64; 2],
    pub radii: Option<[[f64; 4]; 2]>,
    pub sides: Option<SlidSides>,
    pub turn: Option<Affine>,
    pub edge: Option<SlidEdge>,
    pub blur: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlidEdge {
    pub growth: f64,
    pub colors: Option<[Rgba; 2]>,
}

impl SlidEdge {
    pub fn scaled(self, by: f64) -> Self {
        Self { growth: self.growth * by, ..self }
    }

    pub fn color(&self, alpha: f64) -> Option<Rgba> {
        let [old, new] = self.colors?;
        let initial = initial(old);
        (initial > 0.).then(|| faded(new, initial, alpha))
    }
}

#[derive(Clone, Copy)]
enum Side {
    One(usize),
    All,
}

struct Part {
    at: u32,
    element: u32,
    own: u32,
    side: Option<Side>,
    look: PartLook,
    shadow: u32,
    above: [u32; 2],
}

fn softens(commands: &[super::Command]) -> bool {
    use super::{Effect, Step};
    let Some(&super::Command { element, step: Step::Group { end: last, .. }, .. }) = commands.first() else { return false };
    commands.iter().take_while(|command| command.element == element).find_map(|command| match command.step {
        Step::Group { effect: Effect::Blur(_), end } if end == last => Some(true),
        Step::Group { effect: Effect::Transform(_) | Effect::Project { .. } | Effect::Mix(_) | Effect::Opacity(_), end } if end == last => None,
        _ => Some(false),
    }) == Some(true)
}

#[derive(Clone, Copy, PartialEq)]
enum PartLook {
    Plain,
    Edge,
    Blur,
}

const STILL: u32 = u32::MAX;

#[derive(Default)]
pub struct ExitSlides {
    glides: Vec<(u32, Glide)>,
    dresses: Vec<GlideDress>,
    keyed: Vec<Keyed>,
    sides: Vec<GlideSides>,
    shadows: Vec<(FlatTrack<[f64; 2]>, f64)>,
    above: Vec<u32>,
    parts: Vec<Part>,
    is_turned: bool,
    has_lines: bool,
}

#[derive(Default)]
pub(super) struct SlideScratch {
    turns: Vec<Lean>,
    origin_round: u32,
    origins: Vec<(u32, [f64; 2])>,
    origin_chain: Vec<u32>,
}

impl SlideScratch {
    pub(super) fn begin_origins(&mut self, len: usize) {
        if self.origin_round == u32::MAX {
            self.origin_round = 0;
            self.origins.clear();
        }
        self.origin_round += 1;
        if self.origins.len() < len {
            self.origins.resize(len, (0, [0., 0.]));
        }
    }

    #[inline]
    fn content_origin(&mut self, page: &PageLayout, element: u32) -> [f64; 2] {
        if element == NIL {
            return [0., 0.];
        }
        let round = self.origin_round;
        if round != 0
            && let Some(&(seen, cached)) = self.origins.get(element as usize)
            && seen == round
        {
            return cached;
        }
        self.content_origin_miss(page, element)
    }

    fn content_origin_miss(&mut self, page: &PageLayout, element: u32) -> [f64; 2] {
        let round = self.origin_round;
        if round == 0 {
            return page.content_origin(element, false);
        }
        let tree = &page.layout.tree;
        self.origin_chain.clear();
        let mut at = element;
        let mut base = [0., 0.];
        while at != NIL {
            if let Some(&(seen, cached)) = self.origins.get(at as usize) && seen == round {
                base = cached;
                break;
            }
            self.origin_chain.push(at);
            let node = tree.n(at);
            if !node.kind.transparent() && page.matching.arriving_frame(at).is_some() {
                break;
            }
            at = node.parent;
        }
        for &node_id in self.origin_chain.iter().rev() {
            let (delta, stops) = page.content_origin_step(node_id, false);
            if stops {
                base = delta;
            } else {
                base[0] += delta[0];
                base[1] += delta[1];
            }
            if let Some(slot) = self.origins.get_mut(node_id as usize) {
                *slot = (round, base);
            }
        }
        base
    }
}

const EXIT_OPACITY: u8 = 1 << 0;
const EXIT_SCALE: u8 = 1 << 1;
const EXIT_FILL: u8 = 1 << 2;

impl ExitSlides {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn places(&self, parts: Range<usize>) -> impl Iterator<Item = (usize, usize)> {
        parts.clone().zip(&self.parts[parts]).map(|(index, part)| (index, part.at as usize))
    }

    pub fn find(&self, parts: Range<usize>, at: usize) -> Option<usize> {
        let found = self.parts[parts.clone()].binary_search_by_key(&at, |part| part.at as usize).ok()?;
        Some(parts.start + found)
    }

    pub fn shadow_offset(&self, part: usize, now: f64) -> Option<[f64; 2]> {
        let (offset, scale) = self.shadows.get(self.parts[part].shadow as usize)?;
        Some(offset.value(now).map(|side| side * scale))
    }

    fn around(&self, part: usize) -> impl Iterator<Item = &Glide> {
        let Part { own, above: [first, last], .. } = self.parts[part];
        let above = &self.above[first as usize..last as usize];
        std::iter::once(own).chain(above.iter().copied()).filter_map(|at| Some(&self.glides.get(at as usize)?.1))
    }

    pub fn unevenly(&self, part: usize) -> Option<Uneven> {
        self.around(part).filter_map(|glide| glide.unevenly(&self.dresses, &self.keyed)).max()
    }

    pub fn scales(&self, part: usize) -> bool {
        self.glides.get(self.parts[part].own as usize).is_some_and(|(_, own)| own.scales(&self.keyed))
    }

    pub fn owner_scales(&self, part: usize) -> bool {
        self.around(part).any(|glide| glide.is_owner && glide.scales(&self.keyed))
    }

    pub fn owner_frame(&self, part: usize, frame: Frame, since: f64, now: f64) -> Frame {
        self.around(part)
            .find(|glide| glide.is_owner)
            .map_or(frame, |owner| owner.reframed(&self.dresses, &self.keyed, frame, since, now))
    }

    pub fn line(&self, part: usize, now: f64) -> Option<([f64; 2], f64)> {
        self.glides.get(self.parts[part].own as usize)?.1.line(&self.keyed, now)
    }

    pub fn shade(&self, part: usize, since: f64, now: f64) -> Option<f64> {
        self.glides.get(self.parts[part].own as usize)?.1.shade(&self.keyed, since, now)
    }

    pub fn has_lines(&self) -> bool {
        self.has_lines
    }

    pub fn at(&self, part: usize, since: f64, now: f64) -> Slid {
        self.moved(part, since, now, true)
    }

    pub fn moved(&self, part: usize, since: f64, now: f64, bends: bool) -> Slid {
        let Part { own, side, look, above: [first, last], .. } = self.parts[part];
        let dresses = &self.dresses;
        let keyed = &self.keyed;
        let glide = self.glides.get(own as usize).map(|(_, own)| own);
        let turned = |glide: &Glide| if bends || glide.unevenly(dresses, keyed).is_none() { glide.turned(dresses, keyed, since, now) } else { None };
        let mut slid = glide.map_or_else(Slid::default, |own| own.since(keyed, since, now));
        if let Some(side) = side && let Some(sides) = glide.and_then(|own| own.sides_since(&self.sides, keyed, since, now)) {
            match side {
                Side::One(at) => {
                    let [x, y, width, height] = sides.get(at).unwrap_or_default();
                    slid = Slid { by: [slid.by[0] + x, slid.by[1] + y], growth: [width, height], radii: Some([[0.; 4]; 2]), ..Default::default() };
                }
                Side::All => slid.sides = Some(sides),
            }
        }
        slid.edge = glide.filter(|_| look == PartLook::Edge).map(|own| own.edged(dresses, since, now));
        slid.blur = glide.filter(|_| look == PartLook::Blur).map_or(0., |own| own.blurred(dresses, since, now));
        slid = glide.map_or(slid, |own| own.placed(dresses, keyed, slid, since, now));
        slid.turn = glide.and_then(turned);
        for &glide in &self.above[first as usize..last as usize] {
            let glide = &self.glides[glide as usize].1;
            let above = glide.placed(dresses, keyed, glide.since(keyed, since, now), since, now);
            match &mut slid.turn {
                Some(turn) => *turn = turn.then(Affine::moved(above.by[0], above.by[1])),
                None => slid.by = std::array::from_fn(|axis| slid.by[axis] + above.by[axis]),
            }
            if let Some(next) = turned(glide) {
                slid.turn = Some(slid.turn.map_or(next, |turn| turn.then(next)));
            }
        }
        slid
    }

    pub(super) fn fits(&self, commands: &[super::Command]) -> bool {
        self.parts.iter().all(|part| commands[part.at as usize].element == part.element)
    }

    pub(super) fn clear(&mut self) {
        self.glides.clear();
        self.dresses.clear();
        self.keyed.clear();
        self.sides.clear();
        self.shadows.clear();
        self.above.clear();
        self.parts.clear();
        (self.is_turned, self.has_lines) = (false, false);
    }

    pub(super) fn is_turned(&self) -> bool {
        self.is_turned
    }

    pub(super) fn capture(
        &mut self,
        page: &PageLayout,
        (commands, origins): (&[super::Command], &[(usize, [f64; 2])]),
        steps: Range<usize>,
        (owner, is_carried): (u32, bool),
        is_gliding: impl Fn(u32) -> bool,
        scratch: &mut SlideScratch,
    ) -> Range<usize> {
        let (first, from) = (self.parts.len(), self.glides.len());
        let (mut last, mut under) = (NIL, None);
        let (mut own, mut above) = (STILL, [0; 2]);
        let (mut drawn, steps_end) = (0, steps.end);
        scratch.turns.clear();
        let mut known_after: usize = 0;
        let has_origins = !origins.is_empty();
        for at in steps {
            while scratch.turns.last().is_some_and(|turn| turn.end <= at) {
                scratch.turns.pop();
            }
            if let super::Step::Group { effect, end } = commands[at].step {
                match effect {
                    super::Effect::Transform(t) => {
                        let origin = if has_origins {
                            origins.binary_search_by_key(&at, |&(at, _)| at).ok().map(|index| origins[index].1)
                        } else {
                            None
                        };
                        let whole = scratch.turns.last().map_or(t, |outer| t.then(outer.whole));
                        scratch.turns.push(Lean { end: end as usize, element: commands[at].element, origin, whole, is_known: known_after <= at });
                    }
                    super::Effect::Replicate { .. } | super::Effect::Replica { .. } | super::Effect::Project { .. } => {
                        known_after = known_after.max(end as usize);
                    }
                    _ => {}
                }
            }
            let element = commands[at].element;
            if last != element {
                last = element;
                drawn = 0;
                let parent = if element == owner { NIL } else { page.layout.tree.n(element).parent };
                if under != Some(parent) {
                    under = Some(parent);
                    let start = self.above.len() as u32;
                    let mut e = parent;
                    while e != NIL {
                        if is_gliding(e) {
                            let glide = self.glide(page, from, (e, owner), is_carried, known_after <= at, scratch);
                            if glide != STILL {
                                self.above.push(glide);
                            }
                        }
                        e = if e == owner { NIL } else { page.layout.tree.n(e).parent };
                    }
                    above = [start, self.above.len() as u32];
                }
                own = if is_gliding(element) {
                    self.glide(page, from, (element, owner), is_carried, known_after <= at, scratch)
                } else {
                    STILL
                };
            }
            if own != STILL || above[0] < above[1] {
                let side = if own == STILL { None } else { page.movers.side_of(element, &commands[at..steps_end], drawn) };
                drawn += usize::from(matches!(side, Some(Side::One(_))));
                let has_border = |width: f64| page.movers.motions.get(&element).and_then(|motion| motion.shown.as_deref()).is_some_and(|shown| shown.border == width);
                let look = match commands[at].step {
                    _ if side.is_some() => PartLook::Edge,
                    super::Step::Border { stroke, .. } if has_border(stroke.width) => PartLook::Edge,
                    super::Step::Group { .. } if softens(&commands[at..steps_end]) => PartLook::Blur,
                    _ => PartLook::Plain,
                };
                let shadow = match commands[at].step {
                    super::Step::Shadow { offset, radius, .. } if own != STILL => page.movers.motions.get(&element)
                        .filter(|motion| motion.shifts_shadow() && motion.shown.as_deref().and_then(|shown| shown.shadow)
                            .is_some_and(|plan| plan.offset == offset && plan.radius == radius))
                        .and_then(|motion| {
                            let scale = scratch.turns.last().map_or(1., |turn| (turn.whole.a * turn.whole.d).abs().sqrt());
                            let offset = FlatTrack::from_track(&motion.shadow.as_deref()?.offset);
                            self.shadows.push((offset, scale));
                            Some(self.shadows.len() as u32 - 1)
                        })
                        .unwrap_or(STILL),
                    _ => STILL,
                };
                self.parts.push(Part { at: at as u32, element, own, side, look, shadow, above });
            }
        }
        first..self.parts.len()
    }

    fn glide(&mut self, page: &PageLayout, from: usize, (e, owner): (u32, u32), is_carried: bool, is_known: bool, scratch: &mut SlideScratch) -> u32 {
        if let Some(at) = self.glides[from..].iter().rposition(|(known, _)| *known == e) {
            return (from + at) as u32;
        }
        let motion = page.movers.motions.get(&e).filter(|motion| motion.paint == page.movers.paint && motion.glides());
        let Some(motion) = motion else { return STILL };
        if page.movers.clocks.above(&page.layout.tree, e) {
            return STILL;
        }
        let dress = if let Some(dress) = motion.dress.as_deref() {
            self.dresses.push(GlideDress {
                turn: FlatTrack::from_track(&dress.turn),
                border: FlatTrack::from_track(&dress.border),
                edge: FlatTrack::from_track(&dress.edge),
                blur: if motion.softens() { FlatTrack::from_track(&dress.blur) } else { FlatTrack::new(0.0) },
            });
            self.dresses.len() as u32 - 1
        } else {
            STILL
        };
        let sides = if let Some(sides) = &motion.sides {
            self.sides.push(sides.to_glide());
            self.sides.len() as u32 - 1
        } else {
            STILL
        };
        let playing = motion.playing().filter(|_| motion.goes_on() && is_known);
        let whole = around(&page.layout.tree, e, &scratch.turns);
        let mut glide = Glide {
            is_owner: e == owner,
            center: FlatTrack::from_track(&motion.center),
            size: FlatTrack::from_track(&motion.size),
            radii: FlatTrack::from_track(&motion.radii),
            dress,
            shows: if playing.is_some() { [true; 3] } else { motion.shows() },
            within: Affine { tx: 0., ty: 0., ..whole },
            anchor: motion.anchor,
            pivot: None,
            sides,
            keyed: STILL,
        };
        let own = scratch.turns.iter().find(|turn| turn.element == e).map(|turn| (turn.origin, turn.is_known, turn.whole));
        if (motion.is_free() || playing.is_some())
            && let Some(Frame { x: left, y: top, width, height }) = motion.shown.as_deref().map(|shown| shown.frame)
            && let Some([x, y]) = match own {
                Some((origin, is_known, _)) => origin.filter(|_| is_known),
                None if playing.is_some() => {
                    let [x, y] = scratch.content_origin(page, page.layout.tree.n(e).parent);
                    Some([x + left, y + top])
                }
                None => None,
            }
        {
            let place = Affine::moved(x + motion.anchor[0] * width, y + motion.anchor[1] * height).then(own.map_or(whole, |(_, _, whole)| whole));
            glide.pivot = Some([place.tx, place.ty]);
        }
        if let Some(playing) = playing {
            let node = page.layout.tree.n(e);
            let effects = page.effects.get(&e).map(Arc::as_ref);
            let is_right_to_left = node.has(bit::RTL);
            let flips = is_right_to_left && !page.poses.is_empty() && page.poses.get(&e).is_some_and(|pose| pose.flips);
            let mirrored = node.has(bit::MIRRORED);
            let moves_anchor = effects.and_then(|effects| effects.anchor).is_none();
            let line = effects.map(Effects::line);
            let trim = motion.dress.as_deref().map_or_else(
                || FlatTrack::new(line.and_then(|line| line.trim).unwrap_or(WHOLE)),
                |dress| FlatTrack::from_track(&dress.trim),
            );
            let phase = line.map_or(0., |line| line.phase);
            let shade = motion.shadow.as_deref().and_then(|shadow| shadow.plan).map_or(0., |plan| plan.opacity);
            self.has_lines |= playing.moves_line();
            let way = glide.way(&self.dresses, playing, flips);
            self.keyed.push(Keyed { playing: playing.clone(), flips, mirrored, moves_anchor, way, trim, phase, shade });
            glide.keyed = self.keyed.len() as u32 - 1;
        }
        if !self.is_turned {
            self.is_turned = motion.leans() || scratch.turns.last().is_some_and(|Lean { whole: Affine { a, b, c, d, .. }, .. }| [*a, *b, *c, *d] != [1., 0., 0., 1.]);
        }
        if is_carried && e == owner {
            glide.center = FlatTrack::new(glide.center.target);
        }
        self.glides.push((e, glide));
        self.glides.len() as u32 - 1
    }
}

impl Motion {
    fn keyed_mut(&mut self) -> &mut KeyedMotion {
        self.keyed.get_or_insert_with(Default::default)
    }

    fn trim_keyed(&mut self) {
        if self.keyed.as_deref().is_some_and(KeyedMotion::is_empty) {
            self.keyed = None;
        }
    }

    fn settling(&self) -> Option<Settling> {
        self.keyed.as_deref()?.settling
    }

    fn looped(&self) -> Option<&super::Loop> {
        self.keyed.as_deref()?.looped.as_ref()
    }

    fn trim_loop(&self) -> Option<&super::Loop> {
        self.keyed.as_deref()?.trim_loop.as_ref()
    }

    fn playback(&self) -> Option<&implicit::Playback> {
        self.keyed.as_deref()?.playback.as_deref()
    }

    fn moves_mask(&self) -> bool {
        self.keyed.as_deref().is_some_and(|keyed| keyed.moves_mask)
    }

    #[inline]
    fn trim_runs(&self) -> bool {
        self.dress.as_deref().is_some_and(|dress| dress.trim.runs())
    }

    fn starts(&self, now: f64) -> bool {
        fn starts<T>(track: &Track<T>, now: f64) -> bool {
            track.start.as_deref().is_some_and(|(_, pace)| pace.start == now)
        }
        starts(&self.center, now)
            || starts(&self.size, now)
            || starts(&self.radii, now)
            || self.dress.as_deref().is_some_and(|dress| {
                (self.shifts() || self.leans()) && starts(&dress.turn, now)
                    || starts(&dress.border, now)
                    || starts(&dress.edge, now)
                    || starts(&dress.blur, now)
            })
            || self.shifts_shadow() && self.shadow.as_deref().is_some_and(|shadow| starts(&shadow.offset, now))
            || self.sides.as_ref().is_some_and(|sides| sides.starts(now))
    }

    fn glides(&self) -> bool {
        self.center.runs()
            || self.size.runs()
            || self.radii.runs()
            || self.dress.as_deref().is_some_and(|dress| {
                self.shifts() || self.leans() || dress.border.runs() || dress.edge.runs()
            })
            || self.softens()
            || self.shifts_shadow()
            || self.goes_on()
            || self.sides.as_ref().is_some_and(|sides| sides.runs())
    }

    fn goes_on(&self) -> bool {
        self.keyed.as_deref().is_some_and(|keyed| keyed.goes_on)
    }

    fn shifts_shadow(&self) -> bool {
        self.shadow.as_deref().is_some_and(|shadow| {
            shadow.offset.runs() && shadow.plan.is_some_and(|plan| !plan.follows_content)
        })
    }

    fn shifts(&self) -> bool {
        let Some(dress) = self.dress.as_deref() else { return false };
        let Some((from, _)) = dress.turn.start.as_deref() else { return false };
        let (from, to) = (from.offset, dress.turn.target.offset);
        if from == to {
            return false;
        }
        self.shows().into_iter().zip(from.into_iter().zip(to)).any(|(is_shown, (from, to))| is_shown && from != to)
    }

    fn softens(&self) -> bool {
        self.dress.as_deref().is_some_and(|dress| dress.blur.runs())
            && !self.playing().is_some_and(|playing| playing.has_channel(Channel::Blur))
    }

    fn leans(&self) -> bool {
        self.goes_on() && !self.is_free()
            || self.is_free() && self.dress.as_deref().is_some_and(|dress| {
                dress.turn.start.as_deref().is_some_and(|(from, _)| {
                    (from.scale, from.angle) != (dress.turn.target.scale, dress.turn.target.angle)
                })
            })
    }

    fn is_free(&self) -> bool {
        const TURNS_MASK: u32 =
            Channel::Scale.bit() | Channel::ScaleX.bit() | Channel::ScaleY.bit() | Channel::Rotation.bit();
        self.keyed.as_deref().is_none_or(|keyed| {
            keyed.settling.is_none() && keyed.playing.as_ref().is_none_or(|playing| !playing.has_any_mask(TURNS_MASK))
        })
    }

    fn shows(&self) -> [bool; 3] {
        let Some(keyed) = self.keyed.as_deref() else { return [true; 3] };
        let playing = keyed.playing.as_ref();
        [Channel::X, Channel::Y, Channel::CornerRadius].map(|driven| {
            keyed.settling.is_none() && playing.is_none_or(|playing| !playing.has_channel(driven))
        })
    }

    fn origin(&self) -> [f64; 2] {
        let ([x, y], Lengths([width, height])) = (self.center.target, self.size.target);
        [x - width / 2.0, y - height / 2.0]
    }

    pub fn new(shown: &Shown, traits: &Traits<'_>) -> Self {
        let Frame { x, y, width, height } = shown.frame;
        Self {
            picture_size: [width, height],
            anchor: traits.anchor,
            center: Track::new([x + width / 2.0, y + height / 2.0]),
            size: Track::new(Lengths([width, height])),
            opacity: Track::new(shown.opacity),
            radii: Track::new(shown.corners()),
            fill: Track::new(shown.fill),
            shown: None,
            shadow: shown.shadow.map(|plan| Box::new(MovingShadow::new(Some(plan)))),
            dress: DressTracks::is_needed(shown.turn, shown.border, shown.edge, traits.blur, traits.spacing, traits.trim).then(|| {
                Box::new(DressTracks {
                    turn: Track::new(shown.turn),
                    edge: Track::new(shown.edge),
                    border: Track::new(shown.border),
                    blur: Track::new(traits.blur),
                    spacing: Track::new(traits.spacing),
                    trim: Track::new(traits.trim),
                })
            }),
            keyed: None,
            depth: traits.depth.map(|depth| Box::new(Track::new(*depth))),
            path: traits.path.map(path_motion::Outline::new),
            sides: traits.sides.map(MotionSides::still),
            shader: traits.shader.map(|shader| Box::new(ShaderGlide::new(shader))),
            followed: None,
            paint: 0,
            lent: false,
            unseen: false,
            lands: false,
        }
    }

    pub fn stamp(&mut self, paint: u32) -> bool {
        std::mem::replace(&mut self.paint, paint) != paint
    }

    fn repeating(&self) -> Option<&Arc<Keyframes>> {
        let keys = &self.playing()?.source;
        keys.repeats().then_some(keys)
    }

    pub(super) fn has_running_tracks(&self) -> bool {
        self.runs() || self.settling().is_some()
    }

    fn rests(&self, now: f64) -> bool {
        !self.lent
            && !self.unseen
            && !self.runs()
            && self.shader.is_none()
            && self.keyed.as_deref().is_none_or(|keyed| {
                keyed.settling.is_none()
                    && keyed.letters.is_none()
                    && keyed.matrix.is_none()
                    && (keyed.looped.is_some() || keyed.playing.as_ref().is_none_or(|playing| playing.is_past(now)))
            })
    }

    pub(super) fn playing(&self) -> Option<&Playing> {
        self.keyed.as_deref()?.playing.as_ref()
    }

    pub fn rests_at(&self, model: &Shown, traits: &Traits<'_>) -> bool {
        let Frame { x, y, width, height } = model.frame;
        let dress_rests = match self.dress.as_deref() {
            Some(dress) => {
                dress.turn.target == model.turn
                    && dress.border.target == model.border
                    && (dress.edge.target, dress.edge.target.color) == (model.edge, model.edge.color)
                    && dress.blur.target == traits.blur
                    && dress.spacing.target == traits.spacing
                    && dress.trim.target == traits.trim
            }
            None => {
                model.turn == Turn::STILL
                    && model.border == 0.0
                    && (model.edge, model.edge.color) == (Tone::NONE, None)
                    && traits.blur == 0.0
                    && traits.spacing == 0.0
                    && traits.trim == WHOLE
            }
        };
        !(self.runs() || self.settling().is_some())
            && self.center.target == [x + width / 2.0, y + height / 2.0]
            && self.size.target == Lengths([width, height])
            && self.opacity.target == model.opacity
            && self.anchor == traits.anchor
            && self.depth.as_ref().map(|depth| &depth.target) == traits.depth
            && self.radii.target == model.corners()
            && (self.fill.target, self.fill.target.color) == (model.fill, model.fill.color)
            && dress_rests
            && self.shadow.as_deref().and_then(|shadow| shadow.plan) == model.shadow
    }

    #[inline(always)]
    fn runs(&self) -> bool {
        self.trim_runs() || self.runs_besides_trim()
    }

    #[inline(always)]
    fn runs_aimed(&self) -> bool {
        self.center.runs()
            || self.size.runs()
            || self.opacity.runs()
            || self.radii.runs()
            || self.fill.runs()
            || self.depth.as_ref().is_some_and(|depth| depth.runs())
            || self.dress.as_deref().is_some_and(DressTracks::runs)
            || self.shadow.as_deref().is_some_and(MovingShadow::runs)
    }

    #[inline(always)]
    fn runs_besides_trim(&self) -> bool {
        self.center.runs()
            || self.size.runs()
            || self.opacity.runs()
            || self.depth.as_ref().is_some_and(|depth| depth.runs())
            || self.radii.runs()
            || self.fill.runs()
            || self.dress.as_deref().is_some_and(DressTracks::runs_besides_trim)
            || self.path.as_ref().is_some_and(|path| path.running())
            || self.sides.as_ref().is_some_and(|sides| sides.runs())
            || self.shader.as_ref().is_some_and(|shader| shader.runs())
            || self.shadow.as_deref().is_some_and(MovingShadow::runs)
    }

    fn move_on(&mut self, by: f64) {
        self.center.move_on(by);
        self.size.move_on(by);
        self.opacity.move_on(by);
        if let Some(depth) = &mut self.depth {
            depth.move_on(by);
        }
        self.radii.move_on(by);
        self.fill.move_on(by);
        if let Some(dress) = &mut self.dress {
            dress.turn.move_on(by);
            dress.border.move_on(by);
            dress.edge.move_on(by);
            dress.blur.move_on(by);
            dress.spacing.move_on(by);
            dress.trim.move_on(by);
        }
        if let Some(shadow) = &mut self.shadow {
            shadow.move_on(by);
        }
        if let Some(path) = &mut self.path {
            path.move_on(by);
        }
        if let Some(sides) = &mut self.sides {
            sides.move_on(by);
        }
        if let Some(shader) = &mut self.shader {
            shader.move_on(by);
        }
        if let Some(keyed) = self.keyed.as_deref_mut() {
            if let Some(playing) = &mut keyed.playing {
                playing.move_on(by);
            }
            if let Some(settling) = &mut keyed.settling {
                settling.since -= by;
            }
        }
    }

    pub(super) fn follow(&mut self, base: &Arc<super::Effects>, shown: &Shown) -> Arc<super::Effects> {
        let mut own = self.followed_base(base, shown);
        if let (Some(glide), Some(shader)) = (&self.shader, Arc::make_mut(&mut own).shader_mut()) {
            glide.dress(shader);
        }
        own
    }

    fn followed_base(&mut self, base: &Arc<super::Effects>, shown: &Shown) -> Arc<super::Effects> {
        if let Some((known, own)) = self.followed.as_deref_mut()
            && Arc::ptr_eq(known, base)
            && let Some(effects) = Arc::get_mut(own)
        {
            effects.follow(base, shown);
            return Arc::clone(own);
        }
        let own = base.following(shown);
        if let Some(slot) = &mut self.followed {
            **slot = (Arc::clone(base), Arc::clone(&own));
        } else {
            self.followed = Some(Box::new((Arc::clone(base), Arc::clone(&own))));
        }
        own
    }

    fn look_in_place(&self, shown: &mut Shown, now: f64) {
        if self.size.runs() || self.center.runs() {
            let [width, height] = self.size.value(now).0;
            let center = self.center.value(now);
            shown.frame = Frame { x: center[0] - width / 2.0, y: center[1] - height / 2.0, width, height };
        }
        shown.opacity = self.opacity.value(now).clamp(0.0, 1.0);
        let Radii { values, smooth } = self.radii.value(now);
        (shown.radii, shown.smooth_corners) = (values, smooth);
        shown.fill = self.fill.value(now);
        if let Some(dress) = self.dress.as_deref() {
            shown.turn = dress.turn.value(now);
            shown.border = dress.border.value(now).max(0.0);
            shown.edge = dress.edge.value(now);
            if dress.blur.runs() {
                shown.blur = Some(dress.blur.value(now).max(0.0));
            }
            if dress.spacing.runs() {
                shown.spacing = Some(dress.spacing.value(now).max(0.0));
            }
            if dress.trim.runs() {
                shown.trim = Some(dress.trim.value(now));
            }
        } else {
            shown.turn = Turn::STILL;
            shown.border = 0.0;
            shown.edge = Tone::NONE;
        }
        shown.shadow = self.shadow.as_deref().and_then(|shadow| shadow.value(now));
    }

    fn aim_in_place(&mut self, shown: &mut Shown, traits: AimTraits<'_>, by: &Paces, now: f64, tail: f64) {
        let Paces { slide, dress: move_by, tint: color_by, fill: fill_by, keeps } = *by;
        let Frame { x, y, width, height } = shown.frame;
        if !self.runs_aimed() {
            if slide.is_none() && move_by.is_none() && color_by.is_none() && fill_by.is_none() {
                self.size.target = Lengths([width, height]);
                self.center.target = [x + width / 2.0, y + height / 2.0];
                self.opacity.target = shown.opacity;
                self.anchor = traits.anchor;
                match (&mut self.depth, traits.depth) {
                    (Some(track), Some(depth)) => track.target = *depth,
                    (track, depth) => *track = depth.map(|depth| Box::new(Track::new(*depth))),
                }
                self.radii.target = shown.corners();
                self.fill.target = shown.fill;
                if DressTracks::is_needed(shown.turn, shown.border, shown.edge, traits.blur, traits.spacing, traits.trim) {
                    let dress = self.dress.get_or_insert_with(|| Box::new(DressTracks::default_resting()));
                    dress.turn.target = shown.turn;
                    dress.border.target = shown.border;
                    dress.edge.target = shown.edge;
                    dress.blur.target = traits.blur;
                    dress.spacing.target = traits.spacing;
                    dress.trim.target = traits.trim;
                } else if self.dress.is_some() {
                    self.dress = None;
                }
                match (&mut self.shadow, shown.shadow) {
                    (None, None) => {}
                    (Some(shadow), Some(plan)) if shadow.plan == Some(plan) => {}
                    (Some(shadow), Some(plan)) => **shadow = MovingShadow::new(Some(plan)),
                    (slot, plan) => *slot = plan.map(|plan| Box::new(MovingShadow::new(Some(plan)))),
                }
                shown.opacity = shown.opacity.clamp(0.0, 1.0);
                shown.border = shown.border.max(0.0);
                if let Some(s) = &mut shown.shadow {
                    s.radius = s.radius.max(0.0);
                    s.opacity = f64::from((s.opacity as f32).clamp(0.0, 1.0));
                }
                shown.trim = None;
                return;
            }
            if self.size.target.0 == [width, height]
                && self.center.target == [x + width / 2.0, y + height / 2.0]
                && self.opacity.target == shown.opacity
                && self.anchor == traits.anchor
                && self.depth.is_none()
                && traits.depth.is_none()
                && self.radii.target == shown.corners()
                && self.fill.target == shown.fill
                && self.shadow.is_none()
                && shown.shadow.is_none()
            {
                let dress_unchanged = match self.dress.as_deref_mut() {
                    None => !DressTracks::is_needed(shown.turn, shown.border, shown.edge, traits.blur, traits.spacing, traits.trim),
                    Some(dress) => {
                        if dress.turn.target == shown.turn
                            && dress.border.target == shown.border
                            && dress.edge.target == shown.edge
                            && dress.blur.target == traits.blur
                            && dress.spacing.target == traits.spacing
                            && dress.trim.target == traits.trim
                            && DressTracks::is_needed(shown.turn, shown.border, shown.edge, traits.blur, traits.spacing, traits.trim)
                        {
                            dress.edge.target = shown.edge;
                            true
                        } else {
                            false
                        }
                    }
                };
                if dress_unchanged {
                    self.fill.target = shown.fill;
                    shown.opacity = shown.opacity.clamp(0.0, 1.0);
                    shown.border = if self.dress.is_some() { shown.border.max(0.0) } else { 0.0 };
                    shown.trim = None;
                    return;
                }
            }
        }
        let size = self.size.aim_after(Lengths([width, height]), slide, keeps, now, tail).0;
        let center = self.center.aim_after([x + width / 2.0, y + height / 2.0], slide, keeps, now, tail);
        if self.size.runs() || self.center.runs() {
            let [width, height] = size;
            shown.frame = Frame { x: center[0] - width / 2.0, y: center[1] - height / 2.0, width, height };
        }
        shown.opacity = self.opacity.aim_after(shown.opacity, move_by, keeps, now, tail).clamp(0.0, 1.0);
        shown.turn = self.lean(shown.turn, traits.anchor, traits.depth, move_by, keeps, now, tail);
        let Radii { values, smooth } = self.radii.aim_after(shown.corners(), move_by, keeps, now, tail);
        (shown.radii, shown.smooth_corners) = (values, smooth);
        shown.fill = self.fill.aim_after(shown.fill, fill_by, keeps, now, tail);
        if self.dress.is_some()
            || DressTracks::is_needed(Turn::STILL, shown.border, shown.edge, traits.blur, traits.spacing, traits.trim)
        {
            let dress = self.dress.get_or_insert_with(|| Box::new(DressTracks::default_resting()));
            shown.border = dress.border.aim_after(shown.border, move_by, keeps, now, tail).max(0.0);
            shown.edge = dress.edge.aim_after(shown.edge, color_by, keeps, now, tail);
            let blur = dress.blur.aim_after(traits.blur, move_by, keeps, now, tail);
            if dress.blur.runs() {
                shown.blur = Some(blur.max(0.0));
            }
            let spacing = dress.spacing.aim_after(traits.spacing, move_by, keeps, now, tail);
            if dress.spacing.runs() {
                shown.spacing = Some(spacing.max(0.0));
            }
            let trim = dress.trim.aim_after(traits.trim, move_by, keeps, now, tail);
            shown.trim = dress.trim.runs().then_some(trim);
            if dress.is_resting_default() {
                self.dress = None;
            }
        } else {
            shown.border = 0.0;
            shown.trim = None;
        }
        shown.shadow = if self.shadow.is_some() || shown.shadow.is_some() {
            let shadow = self.shadow.get_or_insert_with(|| Box::new(MovingShadow::new(None)));
            let result = shadow.aim(shown.shadow, move_by, color_by, keeps, now, tail);
            if shadow.plan.is_none() && !shadow.runs() {
                self.shadow = None;
            }
            result
        } else {
            None
        };
    }

    fn lean(
        &mut self,
        turn: Turn,
        anchor: [f64; 2],
        depth: Option<&Depth>,
        pace: Option<Pace>,
        keeps: bool,
        now: f64,
        tail: f64,
    ) -> Turn {
        let current_turn = self.dress.as_deref().map_or(Turn::STILL, |dress| dress.turn.target);
        let mut restarts = turn != current_turn || anchor != self.anchor;
        self.anchor = anchor;
        if depth.is_some() || self.depth.is_some() {
            let depth = depth.copied().unwrap_or_default();
            let track = self.depth.get_or_insert_with(|| Box::new(Track::new(Depth::default())));
            restarts |= depth != track.target;
            track.turn_to(depth, restarts, pace, keeps, now, tail);
            if depth == Depth::default() && !track.runs() {
                self.depth = None;
            }
        }
        if self.dress.is_some() || turn != Turn::STILL || (restarts && pace.is_some()) {
            let dress = self.dress.get_or_insert_with(|| Box::new(DressTracks::default_resting()));
            dress.turn.turn_to(turn, restarts, pace, keeps, now, tail)
        } else {
            turn
        }
    }
}

#[derive(Clone, Copy)]
struct AimTraits<'a> {
    anchor: [f64; 2],
    blur: f64,
    spacing: f64,
    trim: [f64; 2],
    depth: Option<&'a Depth>,
}

pub(crate) struct Moved {
    pub active: bool,
    pub wake: Option<f64>,
    pub rests: bool,
    pub only_repeats: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PauseLoops {
    #[default]
    FollowWindow,
    None,
    All,
    Below(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub time: f64,
    pub media_offset: f64,
    pub reduces_motion: bool,
    pub rests: bool,
    pub is_tracking: bool,
    pub active: bool,
    pub pause_loops: PauseLoops,
}

impl Stage {
    pub fn at(time: f64) -> Self {
        Self {
            time,
            media_offset: 0.0,
            reduces_motion: false,
            rests: false,
            is_tracking: false,
            active: true,
            pause_loops: PauseLoops::FollowWindow,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Paces {
    slide: Option<Pace>,
    dress: Option<Pace>,
    tint: Option<Pace>,
    fill: Option<Pace>,
    keeps: bool,
}

impl Paces {
    pub fn of(curve: Option<Curve>, now: f64) -> Option<Pace> {
        curve.map(|curve| Pace::new(curve, now))
    }
}

#[derive(Default)]
pub(crate) struct Movers {
    pub(crate) projected_elements: Vec<u32>,
    pub(crate) read_time: f64,
    pub motions: Map<u32, Motion>,
    motion_bits: Vec<u64>,
    left_bits: Vec<u64>,
    pub paint: u32,
    pub(super) painted: usize,
    pub(super) runs: usize,
    pub(super) glides: bool,
    pub(super) fades: bool,
    pub(super) is_turned: bool,
    exit_channels: u8,
    size: [f64; 2],
    grid: Grid,
    pub is_still: bool,
    is_rescaled: bool,
    pub is_settled: bool,
    pub lending: bool,
    pub time: Option<f64>,
    pub media_offset: f64,
    lettered: bool,
    pub lag: f64,
    pub tail: f64,
    pub is_calm: bool,
    pub is_active: bool,
    pub pause_loops: PauseLoops,
    pub hands_loops: bool,
    pub(super) restless: usize,
    pub begins_loops: bool,
    pub shows_exits: bool,
    pub updates: Updates,
    pub naps: super::Naps,
    pub clocks: super::view_clock::ViewClocks,
    pub is_timed: bool,
    is_followed: bool,
}

impl Movers {
    #[inline(always)]
    pub(super) fn has_exit_opacity(&self) -> bool {
        self.exit_channels & EXIT_OPACITY != 0
    }

    #[inline(always)]
    pub(super) fn has_exit_scale(&self) -> bool {
        self.exit_channels & EXIT_SCALE != 0
    }

    #[inline(always)]
    pub(super) fn has_exit_fill(&self) -> bool {
        self.exit_channels & EXIT_FILL != 0
    }

    #[inline]
    fn set_bit(bits: &mut Vec<u64>, e: u32) {
        let word = (e as usize) >> 6;
        if word >= bits.len() {
            bits.resize(word + 1, 0);
        }
        bits[word] |= 1u64 << (e & 63);
    }

    #[inline]
    fn clear_bit(bits: &mut [u64], e: u32) {
        if let Some(word) = bits.get_mut((e as usize) >> 6) {
            *word &= !(1u64 << (e & 63));
        }
    }

    #[inline(always)]
    fn has_bit(bits: &[u64], e: u32) -> bool {
        bits.get((e as usize) >> 6).is_some_and(|&word| (word & (1u64 << (e & 63))) != 0)
    }

    #[inline]
    fn trim_bits(bits: &mut Vec<u64>, empty: bool) {
        if empty {
            bits.clear();
            if bits.capacity() > 512 {
                bits.shrink_to_fit();
            }
        }
    }

    #[inline(always)]
    fn has_left(&self, e: u32) -> bool {
        Self::has_bit(&self.left_bits, e)
    }

    pub(crate) fn note_left(&mut self, e: u32, frame: Frame) {
        self.updates.note_left(e, frame);
        Self::set_bit(&mut self.left_bits, e);
    }

    pub(crate) fn end_updates(&mut self) {
        Self::trim_bits(&mut self.left_bits, true);
        self.updates.end();
    }

    pub fn loops(&self) -> Option<f64> {
        self.time.filter(|_| !self.is_calm)
    }

    pub fn move_on(&mut self, by: f64, mut moves: impl FnMut(u32) -> bool) {
        for (&e, motion) in &mut self.motions {
            if moves(e) {
                motion.move_on(by);
            }
        }
        self.updates.move_on(by, moves);
    }

    pub fn begin(&mut self, size: [f64; 2], grid: Grid, effects: &super::EffectTable, tree: &mut Tree) {
        if self.painted < self.motions.len() {
            let paint = self.paint;
            let motion_bits = &mut self.motion_bits;
            self.motions.retain(|&e, motion| {
                let stays = !motion.unseen && (motion.paint == paint || motion.repeating().is_some_and(|keys| {
                    effects.get(&e).and_then(|fx| fx.motions.as_ref()?.keyframes.as_ref()) == Some(keys)
                }));
                if !stays {
                    Self::clear_bit(motion_bits, e);
                    if motion.lent || motion.unseen {
                        tree.forget_reach(e);
                    }
                }
                stays
            });
            Self::trim_bits(&mut self.motion_bits, self.motions.is_empty());
        }
        if !self.clocks.is_empty() {
            let unseen = self.motions.iter().filter(|(_, motion)| motion.paint != self.paint).map(|(&e, _)| e);
            self.clocks.begin(self.paint, tree, unseen);
        }
        self.updates.begin();
        if self.lending {
            self.lending = !self.updates.is_left_empty() || self.motions.values().any(|motion| motion.lent);
        }
        self.is_followed = self.lending || self.is_timed;
        self.painted = 0;
        self.restless = 0;
        self.runs = 0;
        self.glides = false;
        self.fades = false;
        self.is_turned = false;
        self.exit_channels = 0;
        self.lettered = false;
        self.paint = self.paint.wrapping_add(1);
        self.is_rescaled = grid != self.grid;
        self.is_still = size != self.size || self.is_rescaled;
        self.is_settled = !self.lending && self.updates.is_quiet();
        self.size = size;
        self.grid = grid;
    }

    pub fn keyed_path(&self, e: u32) -> Option<&Arc<str>> {
        self.motions.get(&e).filter(|m| m.paint == self.paint)?.keyed.as_deref()?.keyed_path.as_ref()
    }

    pub fn apply_mask(&self, e: u32, mask: &mut super::MaskOperand) {
        let super::MaskOperand::Path { data, stroke, trim, .. } = mask else { return };
        let Some(keyed) = self.motions.get(&e).filter(|m| m.paint == self.paint).and_then(|m| m.keyed.as_deref()) else { return };
        if let Some(path) = &keyed.keyed_path {
            *data = path.clone();
        }
        if let (Some(playing), Some(u)) = (&keyed.playing, keyed.mask_progress) {
            *trim = Some([
                playing.value(Channel::StrokeStart, u).unwrap_or(0.),
                playing.value(Channel::StrokeEnd, u).unwrap_or(1.),
            ]);
            if let Some(width) = playing.value(Channel::LineWidth, u) {
                *stroke = width.max(0.);
            }
        }
    }

    pub fn keyed_stops(&self, e: u32, shades: &super::effects::Shades, theme: &Theme, into: &mut Vec<(f64, Rgba)>) -> Option<()> {
        let keyed = self.motions.get(&e).filter(|m| m.paint == self.paint)?.keyed.as_deref()?;
        keyed.playing.as_ref()?.stops(keyed.shade_progress?, shades, theme, into)
    }

    pub fn keyed_angle(&self, e: u32) -> Option<f64> {
        let keyed = self.motions.get(&e).filter(|m| m.paint == self.paint)?.keyed.as_deref()?;
        let angle = keyed.playing.as_ref()?.value(Channel::StartAngle, keyed.angle_progress?)?;
        angle.is_finite().then(|| super::effects::turned(angle))
    }

    pub fn matrix<'a>(&'a self, e: u32, effects: Option<&'a Effects>) -> Option<&'a Matrix> {
        let moving = self.motions.get(&e).filter(|m| m.paint == self.paint).and_then(|m| m.keyed.as_deref()?.matrix.as_ref());
        moving.map_or_else(|| effects.and_then(|effects| effects.matrix().map(Arc::as_ref)), |matrix| matrix.as_deref())
    }

    pub fn bends(&self, e: u32, effects: Option<&Effects>) -> bool {
        let has_matrix = |depth: &Depth| depth.matrix.is_some();
        effects.and_then(Effects::depth).is_some_and(has_matrix)
            || self.motions.get(&e).is_some_and(|motion| {
                motion.depth.as_ref().and_then(|depth| depth.start.as_deref()).is_some_and(|(from, _)| has_matrix(from))
                    || motion.playing().is_some_and(|playing| playing.source.turns())
            })
    }

    pub fn letters(&self, e: u32) -> Option<&ShownLetters> {
        if !self.lettered {
            return None;
        }
        self.motions.get(&e).filter(|m| m.paint == self.paint)?.keyed.as_deref()?.letters.as_deref()
    }

    pub(super) fn glides_shader(&self, e: u32) -> bool {
        self.motions.get(&e).and_then(|motion| motion.shader.as_ref()).is_some_and(|shader| shader.runs())
    }

    pub(super) fn leave_shader(&mut self, e: u32) {
        if !self.has_motion(e) {
            return;
        }
        if let Some(shader) = self.motions.get_mut(&e).and_then(|motion| motion.shader.as_mut()) {
            shader.is_unseen = true;
        }
    }

    pub(super) fn moves_blur(&self, e: u32) -> bool {
        self.motions.get(&e).is_some_and(|motion| motion.paint == self.paint && motion.softens())
    }

    pub fn moving_sides(&self, e: u32) -> Option<Sides> {
        self.motions.get(&e).filter(|m| m.paint == self.paint)?.sides.as_ref()?.shown()
    }

    fn side_of(&self, e: u32, commands: &[super::Command], drawn: usize) -> Option<Side> {
        let Frame { width, height, .. } = self.shown(e)?.frame;
        let sides = self.motions.get(&e)?.sides.as_ref()?.drawn([width, height]);
        let is_near = |frame: &Frame, size: [f64; 2]| (frame.width - size[0]).abs() < 1e-6 && (frame.height - size[1]).abs() < 1e-6;
        match &commands[0].step {
            super::Step::Fill { .. } => {
                let side = sides.inside(Frame { x: 0., y: 0., width, height }).nth(drawn)?;
                let is_side = |command: &super::Command| {
                    matches!(&command.step, super::Step::Fill { shell, .. } if command.element == e && is_near(&shell.frame, [side.width, side.height]))
                };
                let is_below = is_near(&side, [width, height]) && commands[1..].iter().any(is_side);
                (is_side(&commands[0]) && !is_below).then_some(Side::One(drawn))
            }
            super::Step::Path { frame, fits: false, fill: Some(_), stroke: None, .. } => {
                (is_near(frame, [width, height]) && self.moving_sides(e).is_some() && self.shown_path(e).is_none()).then_some(Side::All)
            }
            _ => None,
        }
    }

    pub(super) fn opacity_track(&self, tree: &Tree, e: u32) -> Option<Track<f64>> {
        if !self.has_motion(e) {
            return None;
        }
        let motion = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?;
        let is_driven = motion.settling().is_some() || motion.playing().is_some_and(|playing| playing.has_channel(Channel::Opacity));
        (motion.opacity.runs() && !is_driven && !self.clocks.above(tree, e)).then(|| motion.opacity.clone())
    }

    pub fn shown_path(&self, e: u32) -> Option<&Arc<str>> {
        self.motions.get(&e).filter(|m| m.paint == self.paint)?.path.as_ref()?.shown.as_ref()
    }

    #[inline]
    pub(super) fn channel_track_ref(&self, tree: &Tree, e: u32, channel: Channel) -> Option<&Playing> {
        if !self.has_motion(e) {
            return None;
        }
        let motion = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?;
        let playing = motion.playing()?;
        (playing.has_channel(channel) && !self.clocks.above(tree, e)).then_some(playing)
    }

    #[inline]
    pub(super) fn channel_track(&self, tree: &Tree, e: u32, channel: Channel) -> Option<Playing> {
        self.channel_track_ref(tree, e, channel).cloned()
    }

    pub(super) fn keyed_opacity(&self, tree: &Tree, e: u32, time: f64) -> Option<f64> {
        self.motions.get(&e).filter(|motion| motion.settling().is_none())?;
        let playing = self.channel_track_ref(tree, e, Channel::Opacity).filter(|playing| !playing.source.is_timed())?;
        playing.value(Channel::Opacity, playing.progress(time)?)
    }

    #[inline]
    pub(super) fn moving_center(&self, tree: &Tree, e: u32) -> Option<Track<[f64; 2]>> {
        if !self.has_motion(e) {
            return None;
        }
        let motion = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?;
        (motion.center.runs() && !self.clocks.above(tree, e)).then(|| motion.center.clone())
    }

    pub(super) fn exit_geometry(&self, tree: &Tree, e: u32, traits: &Traits<'_>) -> Option<ExitGeometry> {
        const REJECT_MASK: u32 = Channel::Rotation.bit() | Channel::Width.bit() | Channel::Height.bit();
        const KEYED_MASK: u32 = Channel::X.bit() | Channel::Y.bit() | Channel::ScaleX.bit() | Channel::ScaleY.bit();
        let motion = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?;
        let straight = |turn: Turn| turn.angle == 0. && turn.scale.into_iter().all(|v| v.is_finite() && v > 0.);
        let turn_ok = motion.dress.as_deref().is_none_or(|dress| {
            straight(dress.turn.target) && dress.turn.start.as_deref().is_none_or(|(turn, _)| straight(*turn))
        });
        if self.lag != 0. || self.tail != 0. || self.clocks.above(tree, e) || motion.settling().is_some()
            || !turn_ok
            || motion.depth.as_ref().is_some_and(|depth| depth.runs())
        {
            return None;
        }
        let playing = motion.playing();
        if playing.is_some_and(|track| {
            track.source.is_sampled || track.source.follows_timeline() || track.source.turns()
                || track.has_any_mask(REJECT_MASK)
        }) {
            return None;
        }
        let keyed = playing.is_some_and(|track| track.has_any_mask(KEYED_MASK));
        let turn_runs = motion.dress.as_deref().is_some_and(|dress| dress.turn.runs());
        (keyed || motion.size.runs() || motion.center.runs() || turn_runs).then(|| ExitGeometry {
            center: motion.center.clone(),
            size: motion.size.clone(),
            turn: motion.dress.as_deref().map_or_else(|| Track::new(Turn::STILL), |dress| dress.turn.clone()),
            playing: playing.cloned(),
            flips: traits.flips,
            mirrored: traits.is_mirrored,
        })
    }

    #[inline]
    pub(super) fn fill_track(&self, tree: &Tree, e: u32) -> Option<Track<Tone>> {
        if !self.has_motion(e) {
            return None;
        }
        let motion = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?;
        (motion.fill.runs() && !self.clocks.above(tree, e)).then(|| motion.fill.clone())
    }

    pub(super) fn gliding(&self) -> impl Iterator<Item = u32> {
        let glides = |motion: &Motion| motion.paint == self.paint && motion.glides();
        self.motions.iter().filter(move |(_, motion)| glides(motion)).map(|(&e, _)| e)
    }

    pub fn displaces(&self, e: u32) -> bool {
        // The host can finish its row change after layout, before the first frame starts the tracks.
        self.lending && (self.has_left(e) || self.moves(e))
    }

    pub fn moves(&self, e: u32) -> bool {
        self.motions
            .get(&e)
            .filter(|motion| motion.paint == self.paint)
            .is_some_and(|motion| {
                motion.center.runs()
                    || motion.size.runs()
                    || motion.dress.as_deref().is_some_and(|dress| dress.turn.runs())
            })
    }

    #[inline]
    pub(super) fn shown_pose(&self, e: u32) -> Option<(Frame, Turn)> {
        if !self.projected_elements.is_empty()
            && let Some(shown) = self.projected(e)
        {
            return Some((shown.frame, shown.turn));
        }
        if !self.has_motion(e) {
            return None;
        }
        let shown = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?.shown.as_deref()?;
        Some((shown.frame, shown.turn))
    }

    #[inline]
    pub(super) fn has_exit_geometry(&self, e: u32) -> bool {
        const KEYED_MASK: u32 = Channel::X.bit() | Channel::Y.bit() | Channel::ScaleX.bit() | Channel::ScaleY.bit();
        if !self.has_motion(e) {
            return false;
        }
        let Some(motion) = self.motions.get(&e).filter(|motion| motion.paint == self.paint) else {
            return false;
        };
        if motion.size.runs()
            || motion.center.runs()
            || motion.dress.as_deref().is_some_and(|dress| dress.turn.runs())
        {
            return true;
        }
        motion.playing().is_some_and(|track| track.has_any_mask(KEYED_MASK))
    }

    pub fn shown(&self, e: u32) -> Option<Shown> {
        self.projected(e).or_else(|| self.motions.get(&e).filter(|motion| motion.paint == self.paint)?.shown.as_deref().copied())
    }

    pub(super) fn playback(&self, e: u32) -> Option<&implicit::Playback> {
        self.motions.get(&e).filter(|motion| motion.paint == self.paint)?.playback()
    }

    pub(super) fn looped(&self, e: u32) -> Option<&super::Loop> {
        self.motions.get(&e).filter(|motion| motion.paint == self.paint)?.looped()
    }

    pub(super) fn trim_end(&self, e: u32) -> Option<f64> {
        let motion = self.motions.get(&e)?;
        motion.trim_loop()?;
        Some(motion.dress.as_deref()?.trim.interval()?[1])
    }

    pub(super) fn shadow_loop(&self, e: u32) -> Option<&super::Loop> {
        self.playback(e).and_then(|plan| plan.shadow.as_ref())
            .or_else(|| self.looped(e).filter(|track| track.has(super::LoopPart::Shadow)))
    }

    pub(super) fn line_loop(&self, e: u32) -> Option<&super::Loop> {
        let motion = self.motions.get(&e).filter(|motion| motion.paint == self.paint)?;
        motion.trim_loop().or_else(|| motion.looped().filter(|known| known.has(super::LoopPart::Line)))
    }

    pub fn add(&mut self, e: u32, model: &Shown, traits: &Traits<'_>, lent: bool) {
        let mut motion = Motion::new(model, traits);
        motion.lent = lent;
        motion.paint = self.paint;
        Self::set_bit(&mut self.motion_bits, e);
        if self.motions.insert(e, motion).is_none_or(|old| old.paint != self.paint || old.unseen) {
            self.painted += 1;
        }
    }

    pub(super) fn may_rest(&self) -> bool {
        self.time.is_some() && !self.lending && self.clocks.is_empty() && self.updates.is_quiet()
    }

    pub(super) fn visit(&mut self, e: u32, is_free: bool) {
        let now = self.time.unwrap_or(f64::NEG_INFINITY);
        self.restless += usize::from(!is_free || self.motions.get(&e).is_none_or(|motion| !motion.rests(now)));
    }

    #[inline(always)]
    pub(crate) fn covers(&self, element: u32) -> bool {
        self.lending && (Self::has_bit(&self.motion_bits, element) || Self::has_bit(&self.left_bits, element))
    }

    #[inline(always)]
    pub(crate) fn has_motion(&self, element: u32) -> bool {
        Self::has_bit(&self.motion_bits, element)
    }

    pub(super) fn moves_now(&self, e: u32) -> bool {
        let now = self.time.unwrap_or(f64::NEG_INFINITY);
        self.covers(e) || self.motions.get(&e).is_some_and(|motion| !motion.rests(now))
    }

    pub(super) fn leave_unseen(&mut self, e: u32) {
        if let Some(motion) = self.motions.get_mut(&e).filter(|motion| motion.paint == self.paint && !motion.unseen) {
            motion.unseen = true;
            self.painted -= 1;
        }
    }

    pub fn follows(&self, e: u32) -> bool {
        self.is_followed && (self.covers(e) || self.clocks.holds(e))
    }

    fn land(&mut self, e: u32) {
        self.updates.remove_left(e);
        Self::clear_bit(&mut self.left_bits, e);
        if let Some(motion) = self.motions.get_mut(&e) {
            motion.lands = true;
        }
        Self::trim_bits(&mut self.left_bits, self.updates.is_left_empty());
    }

    pub fn forget(&mut self, e: u32) {
        self.updates.forget(e);
        Self::clear_bit(&mut self.left_bits, e);
        Self::trim_bits(&mut self.left_bits, self.updates.is_left_empty());
        self.clocks.forget(e);
        self.drop(e);
    }

    fn drop(&mut self, e: u32) {
        if !self.motions.is_empty() && let Some(motion) = self.motions.remove(&e) {
            Self::clear_bit(&mut self.motion_bits, e);
            if motion.paint == self.paint && !motion.unseen {
                self.painted -= 1;
            }
            Self::trim_bits(&mut self.motion_bits, self.motions.is_empty());
        }
    }
}

pub(super) struct ExitGeometry {
    center: Track<[f64; 2]>,
    size: Track<Lengths<2>>,
    turn: Track<Turn>,
    playing: Option<Playing>,
    flips: bool,
    mirrored: bool,
}

impl ExitGeometry {
    pub fn at(&self, time: f64) -> (Frame, Turn) {
        let [x, y] = self.center.value(time);
        let [width, height] = self.size.value(time).0;
        let frame = Frame { x: x - width / 2.0, y: y - height / 2.0, width, height };
        let mut turn = self.turn.value(time);
        if let Some(track) = &self.playing
            && let Some(progress) = track.progress(time)
        {
            keyframe_turn(&mut turn, |channel| track.value(channel, progress), self.flips, self.mirrored);
        }
        (frame, turn)
    }
}

pub(crate) struct Traits<'a> {
    path: Option<&'a Arc<str>>,
    sides: Option<[f64; 4]>,
    shader: Option<&'a Shader>,
    pub is_shape: bool,
    pub is_path: bool,
    pub is_svg: bool,
    pub is_line: bool,
    pub has_dash: bool,
    pub has_conic: bool,
    pub is_text_revealable: bool,
    pub is_mirrored: bool,
    pub flips: bool,
    pub anchor: [f64; 2],
    pub moves_anchor: bool,
    pub blur: f64,
    pub spacing: f64,
    pub trim: [f64; 2],
    depth: Option<&'a Depth>,
}

impl Traits<'_> {
    fn sees(&self, channel: Channel, has_shadow: bool) -> bool {
        match channel {
            Channel::ShadowOpacity => has_shadow,
            Channel::DashPhase => self.is_svg || self.is_line && self.has_dash,
            Channel::StartAngle => self.has_conic,
            channel if channel.is_line() => self.is_line,
            _ => true,
        }
    }
}

fn held(origin: f64, length: f64, shown: Option<f64>, anchor: f64, moves_anchor: bool) -> (f64, f64) {
    let Some(shown) = shown else { return (origin, length) };
    let shown = shown.max(0.0);
    let shift = if moves_anchor { (shown - length) * anchor } else { 0.0 };
    (origin + (length - shown) * anchor + shift, shown)
}

fn keyframe_turn(turn: &mut Turn, sample: impl Fn(Channel) -> Option<f64>, flips: bool, mirrored: bool) {
    if let Some(angle) = sample(Channel::Rotation) {
        turn.angle = angle;
    }
    let scale = sample(Channel::Scale);
    if let Some(across) = sample(Channel::ScaleX).or(scale) {
        turn.scale[0] = if flips { -across } else { across };
    }
    if let Some(down) = sample(Channel::ScaleY).or(scale) {
        turn.scale[1] = down;
    }
    if let Some(across) = sample(Channel::X) {
        turn.offset[0] = if mirrored { -across } else { across };
    }
    if let Some(down) = sample(Channel::Y) {
        turn.offset[1] = down;
    }
}

#[test]
fn exiting_keyframe_scale_matches_the_live_sample() {
    use super::paint::Pose;

    let mut page = PageLayout::default();
    let element = page.layout.tree.create_default(Kind::ZStack);
    page.paints.push(Default::default());
    page.poses.insert(element, Pose { scale: [1., 2., 3.], ..Default::default() });
    let traits = page.traits_with(element, Kind::ZStack, None);
    let mut shown = page.model(
        element,
        Kind::ZStack,
        &page.paints[element as usize],
        Effects::empty(),
        Frame { width: 100., height: 100., ..Default::default() },
    );
    let mut movers = Movers::default();
    movers.add(element, &shown, &traits, false);
    let options = KeyframeOptions { duration: 2., repeat_count: 3., ..Default::default() };
    let playing = Playing::tween(Channel::ScaleX, [1., 0.], 10., options);
    let time = 11.;
    let progress = playing.progress(time).unwrap();
    assert!(play_sample(&playing, &traits, &mut shown, &page.theme, 1., progress));
    movers.motions.get_mut(&element).unwrap().keyed_mut().playing = Some(playing);
    let exit = movers.exit_geometry(&page.layout.tree, element, &traits).unwrap();
    assert_eq!(exit.at(time).1.scale, shown.turn.scale);
}

#[test]
fn exiting_keyframe_scale_remains_flipped_in_rtl() {
    let mut flipped = Turn { scale: [2., 3.], angle: 0., offset: [0., 0.] };
    keyframe_turn(
        &mut flipped,
        |channel| match channel {
            Channel::Scale => Some(0.5),
            _ => None,
        },
        true,
        false,
    );
    assert_eq!(flipped.scale, [-0.5, 0.5]);
}

pub(super) fn play_sample(
    playing: &Playing,
    traits: &Traits<'_>,
    shown: &mut Shown,
    theme: &Theme,
    blur_limit: f64,
    progress: f64,
) -> bool {
    play(playing, traits, shown, theme, blur_limit, progress)
}

fn play(playing: &Playing, traits: &Traits<'_>, shown: &mut Shown, theme: &Theme, blur_limit: f64, progress: f64) -> bool {
    let has_shadow = shown.shadow.is_some();
    let is_sampled = playing.source.is_sampled;
    let has_colors = playing.has_colors(traits.is_shape);
    let mut dash_phase = None;
    let mut shadow_opacity = None;
    let mut stroke_start = None;
    let mut stroke_end = None;
    let mut scale = None;
    let mut scale_x = None;
    let mut scale_y = None;
    let mut width = None;
    let mut height = None;
    let seen_any = playing.visit_values(
        progress,
        |channel| {
            !(is_sampled && matches!(channel, Channel::Opacity | Channel::X | Channel::Y))
                && traits.sees(channel, has_shadow)
        },
        |channel, value| match channel {
            Channel::LineWidth => {
                if traits.is_line {
                    if traits.is_path {
                        shown.border = value.max(0.0);
                    } else {
                        shown.line_width = Some(value.max(0.0));
                    }
                }
            }
            Channel::DashPhase => dash_phase = Some(value),
            Channel::StrokeStart => stroke_start = Some(value),
            Channel::StrokeEnd => stroke_end = Some(value),
            Channel::Blur => shown.blur = Some(value.clamp(0.0, blur_limit)),
            Channel::ShadowOpacity => shadow_opacity = Some(value),
            Channel::Rotation => shown.turn.angle = value,
            Channel::Scale => scale = Some(value),
            Channel::ScaleX => scale_x = Some(value),
            Channel::ScaleY => scale_y = Some(value),
            Channel::X => shown.turn.offset[0] = if traits.is_mirrored { -value } else { value },
            Channel::Y => shown.turn.offset[1] = value,
            Channel::Width => width = Some(value),
            Channel::Height => height = Some(value),
            Channel::CornerRadius => shown.radii = [value.max(0.0); 4],
            Channel::StartAngle => {}
            Channel::Opacity => shown.opacity = value.clamp(0.0, 1.0),
        },
    );
    if shown.window.is_none() && !has_colors && !playing.source.turns() && !seen_any {
        return false;
    }
    if traits.is_line {
        shown.phase = dash_phase;
        if stroke_start.is_some() || stroke_end.is_some() {
            let base = if traits.is_path || traits.is_svg { traits.trim } else { WHOLE };
            let [from, to] = shown.trim.unwrap_or(base);
            shown.trim = Some([stroke_start.unwrap_or(from), stroke_end.unwrap_or(to)]);
        }
    }
    shown.shadow_opacity = shadow_opacity.map(|value| value.clamp(0.0, 1.0));
    if let Some(across) = scale_x.or(scale) {
        shown.turn.scale[0] = if traits.flips { -across } else { across };
    }
    if let Some(down) = scale_y.or(scale) {
        shown.turn.scale[1] = down;
    }
    playing.slide_with_matrix(&mut shown.turn, progress);
    if width.is_some() || height.is_some() {
        let Frame { x, y, .. } = shown.frame;
        let (x, across) = held(x, shown.frame.width, width, traits.anchor[0], traits.moves_anchor);
        let (y, down) = held(y, shown.frame.height, height, traits.anchor[1], traits.moves_anchor);
        shown.frame = Frame { x, y, width: across, height: down };
    }
    if has_colors && let Some(color) = playing.color(traits.is_shape, progress, theme) {
        shown.fill.color = Some(color);
    }
    true
}

fn glide(playing: &Playing, traits: &Traits<'_>, shown: &mut Shown, moment: Moment) -> bool {
    let [opacity, across, down] = [Channel::Opacity, Channel::X, Channel::Y].map(|channel| playing.sampled(channel, moment));
    if let Some(opacity) = opacity {
        shown.opacity = opacity.clamp(0.0, 1.0);
    }
    if let Some(across) = across {
        shown.turn.offset[0] = if traits.is_mirrored { -across } else { across };
    }
    if let Some(down) = down {
        shown.turn.offset[1] = down;
    }
    opacity.is_some() || across.is_some() || down.is_some()
}

fn settle(settling: &Settling, shown: &mut Shown, now: f64) -> bool {
    let Some(share) = settling.share(now) else { return false };
    if settling.moves(Channel::Opacity) {
        shown.opacity = blend(settling.opacity, shown.opacity, share);
    }
    for (axis, channel) in [Channel::X, Channel::Y].into_iter().enumerate() {
        if settling.moves(channel) {
            shown.turn.offset[axis] = blend(settling.offset[axis], shown.turn.offset[axis], share);
        }
    }
    if settling.moves(Channel::Rotation) {
        shown.turn.angle = blend(nearest_turn(settling.angle), nearest_turn(shown.turn.angle), share);
    }
    for (axis, channel) in [Channel::ScaleX, Channel::ScaleY].into_iter().enumerate() {
        if settling.moves(Channel::Scale) || settling.moves(channel) {
            shown.turn.scale[axis] = blend(settling.scale[axis], shown.turn.scale[axis], share);
        }
    }
    true
}

fn placed_sides_of(tree: &Tree, poses: &Map<u32, super::paint::Pose>, e: u32, [top, trailing, bottom, leading]: [f64; 4]) -> [f64; 4] {
    let swaps = tree.n(e).has(bit::RTL) && (poses.is_empty() || !poses.get(&e).is_some_and(|pose| pose.flips));
    if swaps { [top, leading, bottom, trailing] } else { [top, trailing, bottom, leading] }
}

fn traits_of<'a>(
    tree: &Tree,
    paints: &[super::paint::Paint],
    poses: &Map<u32, super::paint::Pose>,
    pictures: usize,
    e: u32,
    kind: Kind,
    effects: Option<&'a Effects>,
) -> Traits<'a> {
    let node = tree.n(e);
    let paint = &paints[e as usize];
    let is_path = effects.is_some_and(|effects| effects.path().is_some());
    let is_svg = kind == Kind::Svg && (paint.vector as usize) < pictures;
    let is_right_to_left = node.has(bit::RTL);
    let anchor = effects.and_then(|effects| effects.anchor);
    let line = effects.map(Effects::line);
    let has_dash = line.is_some_and(|line| !line.dash.is_empty());
    Traits {
        path: effects.and_then(Effects::path),
        sides: effects.and_then(Effects::sides).map(|sides| placed_sides_of(tree, poses, e, sides)),
        shader: effects.and_then(Effects::shader).filter(|shader| shader.can_glide()),
        is_shape: matches!(kind, Kind::Rect | Kind::Circle | Kind::Divider) || is_path,
        is_path,
        is_svg,
        is_line: is_path || is_svg || paint.border > 0.0 && effects.is_some_and(|effects| effects.strokes_border(kind)),
        has_dash,
        has_conic: effects
            .and_then(|effects| effects.gradient.as_ref())
            .is_some_and(|gradient| matches!(gradient.shape, super::effects::Shape::Conic { .. })),
        is_text_revealable: kind == Kind::Text
            && !tree.style(e).has(flag::COUNTER)
            && effects.and_then(Effects::mask).is_none(),
        is_mirrored: node.has(bit::MIRRORED),
        flips: is_right_to_left && !poses.is_empty() && poses.get(&e).is_some_and(|pose| pose.flips),
        anchor: anchor.map_or([0.5; 2], |anchor| anchor.unit(is_right_to_left)),
        moves_anchor: anchor.is_none(),
        blur: effects.map_or(0.0, |effects| effects.blur),
        spacing: effects.and_then(Effects::glass_group).unwrap_or(0.0),
        trim: line.and_then(|line| line.trim).unwrap_or(WHOLE),
        depth: effects.and_then(Effects::depth),
    }
}

fn in_mask_of(tree: &Tree, paints: &[super::paint::Paint], mut e: u32) -> bool {
    while e != NIL {
        if paints[e as usize].masks {
            return true;
        }
        e = tree.n(e).parent;
    }
    false
}

fn timeline_of(tree: &Tree, effects: &super::EffectTable, e: u32) -> Option<Timeline> {
    let mut at = tree.n(e).parent;
    while at != NIL {
        let timeline = effects
            .get(&at)
            .and_then(|fx| fx.motions.as_ref()?.keyframes.as_ref()?.timeline.as_deref().copied());
        if timeline.is_some() {
            return timeline;
        }
        at = tree.n(at).parent;
    }
    None
}

fn is_carried_of(tree: &Tree, carriers: &[u32], e: u32) -> bool {
    if carriers.is_empty() {
        return false;
    }
    let mut at = tree.n(e).parent;
    while at != NIL && !matches!(tree.n(at).kind, Kind::Scroll | Kind::HScroll) {
        if carriers.contains(&at) {
            return true;
        }
        at = tree.n(at).parent;
    }
    false
}

fn is_hollow_of(
    poses: &Map<u32, super::paint::Pose>,
    e: u32,
    kind: Kind,
    paint: &super::paint::Paint,
    effects: &Effects,
    has_fill: bool,
) -> bool {
    let is_frame = matches!(
        kind,
        Kind::VStack
            | Kind::HStack
            | Kind::ZStack
            | Kind::Spacer
            | Kind::Button
            | Kind::List
            | Kind::HList
            | Kind::Grid
            | Kind::Wrap
            | Kind::Fits
            | Kind::Rect
            | Kind::Circle
    );
    is_frame
        && !has_fill
        && effects.only_motions()
        && paint.opacity == 1.0
        && !(paint.border > 0.0)
        && !paint.clips
        && (poses.is_empty() || !poses.contains_key(&e))
}

impl PageLayout {

    pub fn letters(&self, e: u32) -> Option<&ShownLetters> {
        self.movers.letters(e)
    }

    pub fn only_drives_control(&self, e: u32) -> bool {
        self.effects.get(&e).and_then(|fx| fx.motions.as_ref()?.keyframes.as_ref()).is_some_and(|keys| keys.only_drives_control())
    }

    pub(crate) fn traits(&self, e: u32, kind: Kind) -> Traits<'_> {
        self.traits_with(e, kind, self.effects.get(&e).map(Arc::as_ref))
    }

    pub(crate) fn traits_with<'a>(&self, e: u32, kind: Kind, effects: Option<&'a Effects>) -> Traits<'a> {
        traits_of(&self.layout.tree, &self.paints, &self.poses, self.pictures, e, kind, effects)
    }

    pub(crate) fn moving_with(
        &mut self,
        e: u32,
        kind: Kind,
        fx_opt: Option<&Effects>,
        shown: &mut Shown,
        stage: &Stage,
    ) -> Moved {
        let motions = fx_opt.and_then(|effects| effects.motions.as_ref());
        let owns = motions.is_some();
        if !owns && !self.movers.covers(e) {
            return Moved { active: false, wake: None, rests: false, only_repeats: false };
        }
        if stage.rests && motions.and_then(|motions| motions.scrub).is_none() {
            let now = self.movers.time.unwrap_or(f64::NEG_INFINITY);
            let rests = self.movers.motions.get(&e).is_some_and(|motion| motion.rests(now));
            return Moved { active: false, wake: None, rests, only_repeats: false };
        }
        self.advance_with(e, kind, fx_opt, shown, stage)
    }

    pub(crate) fn pauses_loops(&self, e: u32) -> bool {
        if self.native_loops {
            return false;
        }
        match self.movers.pause_loops {
            PauseLoops::FollowWindow => !self.movers.is_active,
            PauseLoops::None => false,
            PauseLoops::All => true,
            PauseLoops::Below(root) => root != NIL && (e == root || self.is_inside(e, root)),
        }
    }

    fn has_paused_loop_ancestor(&self, mut e: u32) -> bool {
        while e != NIL {
            if self.movers.motions.get(&e).and_then(Motion::playing).is_some_and(Playing::is_paused) {
                return true;
            }
            e = self.layout.tree.n(e).parent;
        }
        false
    }

    fn advance_with(
        &mut self,
        e: u32,
        kind: Kind,
        fx_opt: Option<&Effects>,
        shown: &mut Shown,
        stage: &Stage,
    ) -> Moved {
        let now = stage.time;
        let (lag, tail) = (self.movers.lag, self.movers.tail);
        let played = self.movers.clocks.local(&self.layout.tree, e, now - lag);
        let local_now = if lag == 0.0 { played } else { self.movers.clocks.local(&self.layout.tree, e, now) };
        let pauses = self.pauses_loops(e);
        let is_paused = if pauses {
            if let Some(playing) = self.movers.motions.get_mut(&e).and_then(|m| m.keyed.as_deref_mut()?.playing.as_mut())
                && !playing.is_paused()
            {
                playing.follow(true, local_now);
            }
            self.has_paused_loop_ancestor(e)
        } else {
            false
        };
        let track_time = if is_paused { f64::INFINITY } else { played };
        let trail = if tail == 0.0 || is_paused {
            0.0
        } else {
            (played - self.movers.clocks.local(&self.layout.tree, e, now - tail)).max(0.0)
        };
        let lands = self.movers.is_still || stage.is_tracking || is_paused;
        let limits = self.limits;
        let blur_limit = limits.blur;
        let effects = fx_opt.unwrap_or(Effects::empty());
        static EMPTY_MOTIONS: Motions = Motions {
            duration: 0.0,
            curve: None,
            color: None,
            keyframes: None,
            has_own_text: false,
            scrub: None,
        };
        let owns = effects.motions.is_some();
        let motions = effects.motions.as_ref().unwrap_or(&EMPTY_MOTIONS);

        let (is_new, mut entry) = match self.movers.motions.entry(e) {
            Entry::Occupied(entry) => (false, entry),
            Entry::Vacant(vacant) => {
                drop(vacant);
                let left = if self.movers.has_left(e) {
                    self.movers.updates.left_frame(e)
                } else {
                    None
                };
                let is_new = left.is_none();
                let previous = left.map(|old| self.model(e, kind, &self.paints[e as usize], effects, old));
                let traits = traits_of(&self.layout.tree, &self.paints, &self.poses, self.pictures, e, kind, fx_opt);
                self.movers.add(e, previous.as_ref().unwrap_or(shown), &traits, previous.is_some());
                match self.movers.motions.entry(e) {
                    Entry::Occupied(entry) => (is_new, entry),
                    Entry::Vacant(_) => {
                        return Moved { active: false, wake: None, rests: false, only_repeats: false };
                    }
                }
            }
        };

        let motion = entry.get_mut();
        if !pauses
            && let Some(playing) = motion.keyed.as_deref_mut().and_then(|k| k.playing.as_mut())
            && playing.is_paused()
        {
            playing.follow(false, local_now);
        }

        let update = self.movers.updates.now;
        let paint = self.movers.paint;
        let mut full_traits: Option<Traits<'_>> = None;

        if motion.paint != paint {
            self.movers.painted += 1;
            if !is_new && motion.paint != paint.wrapping_sub(1) {
                let restarts = in_mask_of(&self.layout.tree, &self.paints, e);
                let lands = motion.lands;
                let keyed = motion.keyed.take().and_then(|mut old| {
                    let playing = old.playing.take().filter(|_| !restarts);
                    let moves_mask = old.moves_mask;
                    let landed = old.landed.take();
                    *old = KeyedMotion { playing, moves_mask, landed, ..Default::default() };
                    (!old.is_empty()).then_some(old)
                });
                let traits = full_traits.get_or_insert_with(|| {
                    traits_of(&self.layout.tree, &self.paints, &self.poses, self.pictures, e, kind, fx_opt)
                });
                *motion = Motion { lands, keyed, ..Motion::new(shown, traits) };
            }
        }
        if (motion.lands || self.movers.is_rescaled) && lag == 0.0 {
            let traits = full_traits.get_or_insert_with(|| {
                traits_of(&self.layout.tree, &self.paints, &self.poses, self.pictures, e, kind, fx_opt)
            });
            let keyed = if motion.lands {
                motions.keyframes.clone().map(|landed| Box::new(KeyedMotion { landed: Some(landed), ..Default::default() }))
            } else {
                motion.keyed.take()
            };
            *motion = Motion { keyed, ..Motion::new(shown, traits) };
        }
        motion.paint = paint;

        let mut is_turned = is_new;
        if lag == 0.0
            && self.matching.moving()
            && let Some(radii) = self.matching.take_radii(e, shown.corners())
        {
            (motion.radii, motion.lent) = (radii, motions.moves().is_none());
            if is_new {
                let Radii { values, smooth } = motion.radii.value(track_time);
                (shown.radii, shown.smooth_corners) = (values, smooth);
            }
        }
        if !is_new {
            if lag != 0.0 {
                motion.look_in_place(shown, track_time);
                if let Some(path) = motion.path.as_mut() {
                    path.look(track_time);
                }
                if let Some(sides) = motion.sides.as_mut() {
                    sides.look(track_time);
                }
                if let Some(shader) = motion.shader.as_mut() {
                    shader.look(track_time);
                }
            } else {
                let own = motions.moves();
                let curve = own.or(update.map(|update| limits.curve(update.curve))).filter(|_| !lands);
                if owns {
                    motion.lent = own.is_none() && (curve.is_some() || motion.lent && motion.runs());
                }
                let scrolled = self.movers.updates.scrolled;
                let Frame { x, y, width, height } = shown.frame;
                let center = [x + width / 2.0, y + height / 2.0];
                if motion.center.target != center {
                    let is_reordered = self
                        .row_drag
                        .as_deref()
                        .and_then(|drag| drag.shown())
                        .is_some_and(|drag| self.layout.tree.host(e) == Some(drag.container));
                    if is_reordered
                        || scrolled.moved
                            && matches!(self.layout.tree.host_kind(e), Some(Kind::List | Kind::HList))
                    {
                        motion.center.carry(center);
                    }
                }
                if scrolled.carry != [0.0; 2]
                    && !is_near(motion.origin(), [x, y])
                    && !is_carried_of(&self.layout.tree, &self.movers.updates.carriers, e)
                {
                    let carried = [0, 1].map(|axis| motion.center.target[axis] + scrolled.carry[axis]);
                    motion.center.carry(if is_near(carried, center) { center } else { carried });
                    self.movers.updates.carriers.push(e);
                }
                let stands = curve.is_some()
                    && self.movers.lending
                    && motion.lent
                    && !motion.runs()
                    && is_near(motion.origin(), [x, y])
                    && is_hollow_of(
                        &self.poses,
                        e,
                        kind,
                        &self.paints[e as usize],
                        effects,
                        shown.fill.color.is_some(),
                    );
                let is_rigid = self.movers.updates.rigid_rows
                    && curve.is_some()
                    && motions.duration <= 0.0
                    && is_inside_row(&self.layout.tree, e);
                let dresses = own.is_some() || update.is_some_and(|update| !update.only_moves);
                let pace = Paces::of(curve.filter(|_| !stands || dresses), track_time);
                let dress = pace.filter(|_| dresses);
                let tint = Paces::of(motions.color.as_deref().copied().filter(|_| !lands), track_time).or(dress);
                let has_state = shown.fill.has_state || motion.fill.target.has_state;
                let fill = if has_state {
                    let eases = motions.duration > 0.0 && !self.movers.is_still && !is_paused;
                    Paces::of(eases.then(|| Curve::named("easeOut", motions.duration, 0.0)), track_time)
                } else {
                    tint
                };
                let by = Paces {
                    slide: pace.filter(|_| !stands && !is_rigid),
                    dress,
                    tint,
                    fill,
                    keeps: motion.lent && !lands,
                };
                let turn_offset = motion.dress.as_deref().map_or(Turn::STILL.offset, |dress| dress.turn.target.offset);
                is_turned = by.keeps
                    && by.slide.is_none()
                    && (motion.center.target != center
                        || motion.size.target.0 != [width, height]
                        || motion.radii.target.values != shown.radii
                        || turn_offset != shown.turn.offset);
                let anchor = fx_opt
                    .and_then(|fx| fx.anchor)
                    .map_or([0.5; 2], |anchor| anchor.unit(self.layout.tree.n(e).has(bit::RTL)));
                let aim_traits = AimTraits {
                    anchor,
                    blur: fx_opt.map_or(0.0, |fx| fx.blur),
                    spacing: fx_opt.and_then(Effects::glass_group).unwrap_or(0.0),
                    trim: fx_opt.and_then(|fx| fx.line().trim).unwrap_or(WHOLE),
                    depth: fx_opt.and_then(Effects::depth),
                };
                let prev_size = motion.size.target.0;
                motion.aim_in_place(shown, aim_traits, &by, track_time, trail);
                if let Some(data) = fx_opt.and_then(Effects::path) {
                    let path = motion.path.get_or_insert_with(|| path_motion::Outline::new(data));
                    path.aim_after(data, !effects.original_size, shown.frame, by.dress, by.keeps, track_time, trail);
                } else if motion.path.is_some() {
                    motion.path = None;
                }
                let raw_sides = fx_opt.and_then(Effects::sides);
                if raw_sides.is_some() || motion.sides.is_some() {
                    let sides = raw_sides
                        .map(|sides| placed_sides_of(&self.layout.tree, &self.poses, e, sides))
                        .unwrap_or_default();
                    let size = [width, height];
                    match &mut motion.sides {
                        Some(moving) => moving.aim(sides, prev_size, size, by.dress, by.keeps, track_time, trail),
                        None => {
                            let mut moving = MotionSides::still([0.; 4]);
                            moving.aim(sides, size, size, by.dress, by.keeps, track_time, trail);
                            motion.sides = Some(moving);
                        }
                    }
                }
                if let Some(shader) = fx_opt.and_then(Effects::shader).filter(|shader| shader.can_glide()) {
                    let glide = motion.shader.get_or_insert_with(|| Box::new(ShaderGlide::new(shader)));
                    glide.aim(shader, by.dress, stage.reduces_motion, track_time, trail);
                } else if motion.shader.is_some() {
                    motion.shader = None;
                }
            }
        }

        if let Some(shader) = motion.shader.as_mut() {
            shader.is_stopped = self.movers.clocks.stands(&self.layout.tree, e);
        }
        let went_on = motion.goes_on();
        if let Some(keyed) = motion.keyed.as_deref_mut() {
            keyed.trim_loop = None;
            keyed.goes_on &= lag != 0.0;
        }
        let moving = motion.runs_besides_trim();
        let runs = moving || motion.trim_runs();
        let mut wake = runs.then_some(FRAME);
        if moving {
            self.movers.fades |= motion.opacity.runs();
            if motion.fill.runs() {
                self.movers.exit_channels |= EXIT_FILL;
            }
            if motion.glides() {
                self.movers.glides = true;
                self.movers.is_turned |= is_turned || motion.starts(track_time);
            }
            let depth = motion.depth.as_ref().filter(|depth| depth.runs()).map(|depth| depth.value(track_time));
            if let Some(depth) = depth {
                motion.keyed_mut().matrix = Some(depth.whole().map(Box::new));
            } else if let Some(keyed) = motion.keyed.as_deref_mut() {
                keyed.matrix = None;
            }
        } else if let Some(keyed) = motion.keyed.as_deref_mut()
            && keyed.matrix.is_some()
        {
            keyed.matrix = None;
        }
        let looped = if let Some(keyed) = motion.keyed.as_deref_mut() {
            if keyed.keyed_path.is_some() {
                keyed.keyed_path = None;
            }
            keyed.mask_progress = None;
            keyed.shade_progress = None;
            keyed.angle_progress = None;
            keyed.looped.take()
        } else {
            None
        };

        let active = if stage.reduces_motion {
            if let Some(keyed) = motion.keyed.as_deref_mut() {
                (keyed.playing, keyed.settling, keyed.settled, keyed.letters) = (None, None, false, None);
                keyed.moves_mask = false;
            }
            if lag == 0.0 && tail == 0.0 {
                self.movers.naps.visit(e);
            }
            wake.is_some()
        } else {
            let aimed = motion.settling().map(|settling| {
                let saved = *shown;
                if !settle(&settling, shown, track_time)
                    && let Some(keyed) = motion.keyed.as_deref_mut()
                {
                    keyed.settling = None;
                }
                saved
            });
            let next = motions.keyframes.as_ref();
            let repeats = |old: &Arc<Keyframes>, next: &Arc<Keyframes>| Arc::ptr_eq(old, next) || **old == **next;
            if let Some(keyed) = motion.keyed.as_deref_mut()
                && keyed.landed.is_some()
            {
                keyed.landed = keyed.landed.take().filter(|old| next.is_some_and(|next| repeats(old, next)));
            }
            let is_landed = motion.keyed.as_deref().is_some_and(|keyed| keyed.landed.is_some());
            let is_same = is_landed
                || match (motion.playing(), next) {
                    (Some(old), Some(next)) => repeats(&old.source, next),
                    (None, None) => true,
                    _ => false,
                };
            let moves_mask = matches!(effects.mask(), Some(super::MaskOperand::Path { .. }))
                && next.is_some_and(|keys| keys.moves_shape());
            if !is_same || moves_mask && !motion.moves_mask() && !is_landed {
                if moves_mask {
                    motion.keyed_mut().moves_mask = true;
                } else if let Some(keyed) = motion.keyed.as_deref_mut() {
                    keyed.moves_mask = false;
                }
                let traits = full_traits.get_or_insert_with(|| {
                    traits_of(&self.layout.tree, &self.paints, &self.poses, self.pictures, e, kind, fx_opt)
                });
                if let Some(old) = motion.keyed.as_deref_mut().and_then(|keyed| keyed.playing.take()) {
                    let mut left = *shown;
                    let progress = motions.scrub.or_else(|| old.progress(played));
                    let plays = progress.is_some_and(|u| play(&old, traits, &mut left, &self.theme, blur_limit, u));
                    let settling = Settling::leaving(&old.source, played).filter(|_| plays && !lands);
                    let next_settling = settling.map(|settling| Settling {
                        opacity: left.opacity,
                        scale: left.turn.scale,
                        angle: left.turn.angle,
                        offset: left.turn.offset,
                        ..settling
                    });
                    if let Some(saved) = aimed {
                        *shown = saved;
                    }
                    if let Some(settling) = next_settling {
                        settle(&settling, shown, track_time);
                        motion.keyed_mut().settling = Some(settling);
                    } else if let Some(keyed) = motion.keyed.as_deref_mut() {
                        keyed.settling = None;
                    }
                }
                if let Some(next) = next {
                    let has_dash = traits.is_svg || effects.line().dash_set;
                    let mut playing = Playing::new(
                        next,
                        moves_mask || traits.is_line,
                        has_dash,
                        now,
                        stage.media_offset,
                        |time| self.movers.clocks.local(&self.layout.tree, e, time),
                    );
                    playing.follow(pauses, local_now);
                    motion.keyed_mut().playing = Some(playing);
                    is_turned = true;
                } else if let Some(keyed) = motion.keyed.as_deref_mut() {
                    keyed.playing = None;
                }
            }
            if let Some(keyed) = motion.keyed.as_deref_mut()
                && keyed.letters.is_some()
            {
                keyed.letters = None;
            }
            let mut is_scrubbed = false;
            let mut keeps_shown = false;
            if let Some(keyed) = motion.keyed.as_deref_mut()
                && let Some(playing) = &mut keyed.playing
            {
                let traits = full_traits.get_or_insert_with(|| {
                    traits_of(&self.layout.tree, &self.paints, &self.poses, self.pictures, e, kind, fx_opt)
                });
                if self.movers.hands_loops && motions.scrub.is_none() && keyed.settling.is_none() {
                    let border = traits.is_line
                        && !traits.is_svg
                        && effects.strokes_border(kind)
                        && playing.source.path.is_none();
                    let has_line = (traits.is_path && is_plain(kind) || keyed.moves_mask || border)
                        && effects.glass().is_none();
                    let begins = self.movers.begins_loops
                        || self.movers.updates.scrolled.inside
                        || playing.source.shades()
                        || playing.source.shades_angle()
                        || playing.source.moves_shape()
                        || !is_same && !self.entrances.moves() && playing.has_channel(Channel::Rotation);
                    keyed.looped = super::Loop::of(
                        playing,
                        shown.turn,
                        has_line,
                        traits.is_mirrored,
                        lag,
                        looped,
                        played,
                        begins,
                    )
                    .filter(|_| !traits.flips);
                    keeps_shown = keyed.looped.is_some();
                    if let Some(trim) = motion.dress.as_deref().map(|dress| &dress.trim).filter(|trim| trim.runs())
                        && has_line
                        && traits.is_path
                        && !keyed.moves_mask
                        && lag == 0.
                        && tail == 0.
                        && keyed.looped.as_ref().is_some_and(|track| !track.has(super::LoopPart::Line))
                        && let Some(stroke) = trim.stroke_loop().or_else(|| trim.sampled_trim())
                    {
                        keyed.trim_loop = Some(stroke);
                        shown.trim = None;
                        wake = moving.then_some(FRAME);
                    }
                }
                let progress = motions.scrub.or_else(|| playing.progress(played)).filter(|_| keyed.looped.is_none());
                if playing.source.is_timed() {
                    let timeline = if motions.scrub.is_none() && playing.source.follows_timeline() {
                        timeline_of(&self.layout.tree, &self.effects, e)
                    } else {
                        None
                    };
                    let moment = playing.moment(timeline, progress, now - lag);
                    let glides = playing.source.is_sampled
                        && moment.is_some_and(|moment| glide(playing, traits, shown, moment));
                    let letters = playing.letters(
                        progress,
                        moment,
                        motions.has_own_text || motions.scrub.is_some(),
                        shown.opacity,
                    );
                    if letters.as_ref().is_some_and(|letters| !letters.copies.is_empty()) {
                        shown.opacity = 1.0;
                    }
                    if glides || letters.is_some() {
                        is_scrubbed = motions.scrub.is_some();
                        if playing.is_paused() {
                            keeps_shown = true;
                        } else if !is_scrubbed {
                            let next = playing.next_letter(progress, played).filter(|_| wake.is_none() && lag == 0.0);
                            wake = Some(next.unwrap_or(0.0).max(FRAME));
                        }
                    }
                    self.movers.lettered |= letters.is_some();
                    keyed.letters = letters.map(Box::new);
                }
                shown.window = playing.window(progress, [shown.frame.width, shown.frame.height]);
                if traits.is_text_revealable && shown.window.is_none() {
                    shown.reveal = playing.reveal(progress);
                }
                if playing.source.path.is_some()
                    && (traits.is_path || matches!(effects.mask(), Some(super::MaskOperand::Path { .. })))
                {
                    keyed.keyed_path = progress.and_then(|u| playing.source.path.as_ref()?.sample(u));
                }
                const MASK_CHANNELS: u32 =
                    Channel::StrokeStart.bit() | Channel::StrokeEnd.bit() | Channel::LineWidth.bit();
                if playing.has_any_mask(MASK_CHANNELS)
                    && matches!(effects.mask(), Some(super::MaskOperand::Path { stroke, .. }) if *stroke > 0.)
                {
                    keyed.mask_progress = progress;
                }
                keyed.shade_progress = progress.filter(|_| effects.gradient.is_some() && playing.source.shades());
                keyed.angle_progress = progress.filter(|_| traits.has_conic && playing.source.shades_angle());
                if playing.source.turns()
                    && let Some(matrix) = progress.and_then(|u| playing.matrix(u))
                {
                    let own = keyed
                        .matrix
                        .as_ref()
                        .map_or(effects.matrix().map(Arc::as_ref), |own| own.as_deref());
                    keyed.matrix = Some(Some(Box::new(own.map_or(matrix, |own| matrix.concat(*own)))));
                }
                let has_shadow = shown.shadow.is_some();
                if lag == 0.0 {
                    keyed.goes_on = progress.is_some() && motions.scrub.is_none() && keyed.settling.is_none() && !playing.is_paused() && playing.moves();
                }
                if let Some(progress) = progress
                    && (play(playing, traits, shown, &self.theme, blur_limit, progress)
                        || keyed.keyed_path.is_some()
                        || keyed.mask_progress.is_some()
                        || keyed.shade_progress.is_some()
                        || keyed.angle_progress.is_some()
                        || shown.reveal.is_some())
                {
                    is_scrubbed = motions.scrub.is_some();
                    if playing.is_still() || playing.is_paused() {
                        keeps_shown = true;
                    } else if !is_scrubbed && wake.is_none() && lag == 0.0 {
                        let rest = playing.rest_at(played, progress, |channel| traits.sees(channel, has_shadow));
                        wake = Some(rest.unwrap_or(0.0).max(FRAME));
                    } else if !is_scrubbed {
                        wake = Some(FRAME);
                    }
                }
            }
            if motion.settling().is_some() {
                wake = Some(FRAME);
            }
            if lag == 0.0 && (motion.goes_on() || went_on) {
                self.movers.glides |= motion.goes_on();
                self.movers.is_turned |= is_turned || !motion.goes_on() || !went_on;
            }
            if lag == 0.0 && tail == 0.0 {
                self.movers.naps.visit(e);
            }
            if moving && motion.center.runs() && self.row_moves.is_lifted(e) {
                shown.fill = self.row_moves.backs_lifted(shown.fill);
            }
            wake.is_some() || is_scrubbed || keeps_shown || shown.window.is_some() || shown.reveal.is_some()
        };

        if self.movers.is_timed && active {
            wake = self.movers.clocks.paced(&self.layout.tree, e, wake);
        }
        if !active && !owns {
            let removed = entry.remove();
            if removed.paint == self.movers.paint && !removed.unseen {
                self.movers.painted -= 1;
            }
            Movers::clear_bit(&mut self.movers.motion_bits, e);
            Movers::trim_bits(&mut self.movers.motion_bits, self.movers.motions.is_empty());
            self.layout.tree.forget_reach(e);
            return Moved { active: false, wake: None, rests: false, only_repeats: false };
        }
        if lag == 0.0 {
            if let Some(keyed) = motion.keyed.as_deref_mut()
                && keyed.playback.is_some()
            {
                keyed.playback = None;
            }
            if active {
                if let Some(slot) = &mut motion.shown {
                    **slot = *shown;
                } else {
                    motion.shown = Some(Box::new(*shown));
                }
            } else if motion.shown.is_some() {
                motion.shown = None;
            }
        }
        motion.trim_keyed();
        if let Some(playing) = motion.playing() {
            if playing.has_channel(Channel::Opacity) {
                self.movers.exit_channels |= EXIT_OPACITY;
            }
            if playing.has_channel(Channel::Scale) {
                self.movers.exit_channels |= EXIT_SCALE;
            }
            self.movers.runs += 1;
        } else {
            self.movers.runs += usize::from(runs);
        }
        let rest_now = self.movers.time.unwrap_or(f64::NEG_INFINITY);
        let rests = !motion.lent
            && !motion.unseen
            && !runs
            && motion.shader.is_none()
            && motion.keyed.as_deref().is_none_or(|keyed| {
                keyed.settling.is_none()
                    && keyed.letters.is_none()
                    && keyed.matrix.is_none()
                    && (keyed.looped.is_some() || keyed.playing.as_ref().is_none_or(|playing| playing.is_past(rest_now)))
            });
        let only_repeats = wake.is_some() && !runs && motion.settling().is_none() && motion.repeating().is_some();
        Moved { active, wake, rests, only_repeats }
    }

    pub(crate) fn land_motions(&mut self, ids: impl IntoIterator<Item = InstanceId>) -> bool {
        self.ensure_by_identity();
        let mut lands = false;
        for id in ids {
            let Some(e) = self.live(id) else { continue };
            self.movers.land(e);
            self.entrances.land(e);
            self.layout.tree.forget_reach(e);
            self.repaint(e);
            lands = true;
        }
        lands
    }

    pub(crate) fn begin_motion(&mut self, size: [f64; 2], grid: Grid) {
        self.movers.projected_elements.clear();
        self.movers.begin(size, grid, &self.effects, &mut self.layout.tree);
    }
}

#[test]
fn a_recycled_motion_releases_its_path_and_forgets_the_previous_element() {
    let mut page = PageLayout::default();
    let first = page.layout.tree.create_default(Kind::Circle);
    let next = page.layout.tree.create_default(Kind::Circle);
    for e in [first, next] {
        page.paints.push(Default::default());
        page.layout.tree.put(e, Frame { x: 0.0, y: 0.0, width: 40.0, height: 20.0 });
    }
    page.record(first, false);
    let path: Arc<str> = Arc::from("M0 0L40 20");
    page.movers.motions.get_mut(&first).unwrap().keyed_mut().keyed_path = Some(path.clone());
    page.movers.forget(first);
    assert_eq!(Arc::strong_count(&path), 1);
    assert_eq!(page.movers.painted, 0);
    page.record(next, true);
    assert_eq!(page.movers.painted, 1);
    assert!(!page.movers.motions[&next].lent);
    assert!(page.movers.keyed_path(next).is_none());
}

#[test]
fn resting_tone_track_still_updates_resolved_color_on_theme_change() {
    let day = Tone { ink: Ink::NONE, color: Some([1.0, 1.0, 1.0, 1.0]), has_state: false };
    let night = Tone { ink: Ink::NONE, color: Some([0.1, 0.1, 0.1, 1.0]), has_state: false };
    let mut track = Track::new(day);
    let shown = track.aim_after(night, Some(Pace::new(Curve::named("easeOut", 0.2, 0.0), 1.0)), false, 1.0, 0.0);
    assert!(!track.runs());
    assert_eq!(shown.color, night.color);
    assert_eq!(track.target().color, night.color);
}

#[test]
fn moving_with_tracks_active_and_settled_shown_state_in_place() {
    let mut page = PageLayout::default();
    let e = page.layout.tree.create_default(Kind::Rect);
    page.paints.push(Default::default());
    page.layout.tree.put(e, Frame { x: 0.0, y: 0.0, width: 40.0, height: 20.0 });
    let mut fx = Effects::default();
    fx.motions = Some(Motions { duration: 0.2, ..Default::default() });
    let fx = Arc::new(fx);
    page.effects.insert(e, Arc::clone(&fx));
    page.movers.time = Some(1.0);
    page.movers.paint = 1;

    let mut shown = page.model(e, Kind::Rect, &page.paints[e as usize], &fx, Frame { x: 0.0, y: 0.0, width: 40.0, height: 20.0 });
    let first = page.moving_with(e, Kind::Rect, Some(&fx), &mut shown, &Stage::at(1.0));
    assert!(!first.active);
    assert!(first.rests);
    assert!(page.movers.shown(e).is_none());

    page.movers.time = Some(1.05);
    page.movers.paint = 2;
    let mut moved_frame = page.model(e, Kind::Rect, &page.paints[e as usize], &fx, Frame { x: 0.0, y: 100.0, width: 40.0, height: 20.0 });
    let active = page.moving_with(e, Kind::Rect, Some(&fx), &mut moved_frame, &Stage::at(1.05));
    assert!(active.active);
    assert!(!active.rests);
    assert!(active.wake.is_some());
    assert!(page.movers.shown(e).is_some());

    page.movers.time = Some(2.0);
    page.movers.paint = 3;
    let mut settled_frame = page.model(e, Kind::Rect, &page.paints[e as usize], &fx, Frame { x: 0.0, y: 100.0, width: 40.0, height: 20.0 });
    let settled = page.moving_with(e, Kind::Rect, Some(&fx), &mut settled_frame, &Stage::at(2.0));
    assert!(!settled.active);
    assert!(settled.rests);
    assert!(settled.wake.is_none());
    assert!(page.movers.shown(e).is_none());
}

#[test]
fn motion_stays_compact_and_frees_optional_state_at_rest() {
    assert!(std::mem::size_of::<Motion>() <= 320, "Motion size is {}", std::mem::size_of::<Motion>());

    let mut page = PageLayout::default();
    let e = page.layout.tree.create_default(Kind::Rect);
    page.paints.push(Default::default());
    let frame = Frame { x: 0.0, y: 0.0, width: 40.0, height: 20.0 };
    page.layout.tree.put(e, frame);
    let traits = page.traits_with(e, Kind::Rect, None);
    let base = page.model(e, Kind::Rect, &page.paints[e as usize], Effects::empty(), frame);
    let mut motion = Motion::new(&base, &traits);
    assert!(motion.shown.is_none());
    assert!(motion.shadow.is_none());
    assert!(motion.dress.is_none());
    assert!(motion.keyed.is_none());
    assert!(motion.followed.is_none());
    assert!(motion.center.start.is_none());
    assert!(motion.size.start.is_none());
    assert!(motion.opacity.start.is_none());
    assert!(motion.radii.start.is_none());
    assert!(motion.fill.start.is_none());

    let pace = Pace::new(Curve::named("linear", 0.2, 0.0), 1.0);
    let by = Paces { slide: Some(pace), dress: Some(pace), tint: Some(pace), fill: Some(pace), keeps: false };
    let default_traits = AimTraits { anchor: [0.5; 2], blur: 0.0, spacing: 0.0, trim: WHOLE, depth: None };
    let shadow = ShownShadow { ink: Ink::NONE, opacity: 0.5, radius: 4.0, offset: [0.0, 2.0], follows_content: false };

    let mut active = Shown {
        frame: Frame { x: 20.0, ..frame },
        turn: Turn { offset: [10.0, 0.0], ..Turn::STILL },
        border: 2.0,
        shadow: Some(shadow),
        ..base
    };
    motion.aim_in_place(&mut active, AimTraits { blur: 6.0, ..default_traits }, &by, 1.0, 0.0);
    assert!(motion.center.start.is_some());
    assert!(motion.dress.is_some());
    assert!(motion.dress.as_deref().unwrap().turn.start.is_some());
    assert!(motion.dress.as_deref().unwrap().border.start.is_some());
    assert!(motion.dress.as_deref().unwrap().blur.start.is_some());
    assert!(motion.shadow.is_some());

    let mut back = base;
    let back_pace = Pace::new(Curve::named("linear", 0.2, 0.0), 1.5);
    let back_by = Paces { slide: Some(back_pace), dress: Some(back_pace), tint: Some(back_pace), fill: Some(back_pace), keeps: false };
    motion.aim_in_place(&mut back, default_traits, &back_by, 1.5, 0.0);
    assert!(motion.dress.is_some());
    assert!(motion.shadow.is_some());

    let mut settled = base;
    motion.aim_in_place(&mut settled, default_traits, &back_by, 2.0, 0.0);
    assert!(motion.center.start.is_none());
    assert!(motion.dress.is_none());
    assert!(motion.shadow.is_none());

    let mut tone_only = Shown {
        edge: Tone { ink: Ink::NONE, color: Some([1.0, 0.0, 0.0, 1.0]), has_state: false },
        ..base
    };
    let still_by = Paces { slide: None, dress: None, tint: None, fill: None, keeps: false };
    motion.aim_in_place(&mut tone_only, default_traits, &still_by, 2.5, 0.0);
    assert!(motion.dress.is_some());
    assert_eq!(motion.dress.as_deref().unwrap().edge.target.color, Some([1.0, 0.0, 0.0, 1.0]));

    let mut cleared = base;
    motion.aim_in_place(&mut cleared, default_traits, &still_by, 3.0, 0.0);
    assert!(motion.dress.is_none());
}

#[test]
fn movers_flags_match_motions_and_left_across_lifecycle() {
    let mut page = PageLayout::default();
    let frame = Frame { x: 1.0, y: 2.0, width: 30.0, height: 20.0 };
    let shown = Shown {
        frame,
        opacity: 1.0,
        turn: Turn::STILL,
        radii: [0.0; 4],
        smooth_corners: false,
        fill: Tone::NONE,
        border: 0.0,
        edge: Tone::NONE,
        shadow: None,
        blur: None,
        spacing: None,
        trim: None,
        line_width: None,
        phase: None,
        shadow_opacity: None,
        window: None,
        reveal: None,
    };
    let mut elements = Vec::new();
    for _ in 0..70 {
        elements.push(page.layout.tree.create_default(Kind::Rect));
    }
    let tested = [elements[0], elements[1], elements[2], elements[64], elements[69]];
    let traits = Traits {
        path: None,
        sides: None,
        shader: None,
        is_shape: false,
        is_path: false,
        is_svg: false,
        is_line: false,
        has_dash: false,
        has_conic: false,
        is_text_revealable: false,
        is_mirrored: false,
        flips: false,
        anchor: [0.5; 2],
        moves_anchor: false,
        blur: 0.0,
        spacing: 0.0,
        trim: WHOLE,
        depth: None,
    };
    let check = |movers: &Movers, ids: &[u32]| {
        for &e in ids {
            let in_motions = movers.motions.contains_key(&e);
            let in_left = movers.updates.left_frame(e).is_some();
            assert_eq!(movers.has_motion(e), in_motions, "has_motion mismatch for {e}");
            assert_eq!(movers.has_left(e), in_left, "has_left mismatch for {e}");
            assert_eq!(movers.covers(e), movers.lending && (in_motions || in_left), "covers mismatch for {e}");
        }
        assert!(!movers.has_motion(9999));
        assert!(!movers.covers(9999));
    };

    page.movers.lending = false;
    check(&page.movers, &tested);

    page.movers.add(tested[0], &shown, &traits, true);
    page.movers.add(tested[1], &shown, &traits, false);
    page.movers.add(tested[3], &shown, &traits, false);
    page.movers.note_left(tested[1], frame);
    page.movers.note_left(tested[2], frame);
    page.movers.note_left(tested[4], frame);
    check(&page.movers, &tested);

    page.movers.lending = true;
    check(&page.movers, &tested);

    page.movers.land(tested[1]);
    check(&page.movers, &tested);

    page.movers.forget(tested[0]);
    check(&page.movers, &tested);

    page.movers.end_updates();
    check(&page.movers, &tested);
    assert!(page.movers.left_bits.is_empty());

    page.movers.note_left(tested[4], frame);
    check(&page.movers, &tested);

    page.movers.painted = 0;
    page.movers.begin([100.0, 100.0], Grid::default(), &page.effects, &mut page.layout.tree);
    check(&page.movers, &tested);

    page.movers.begin([100.0, 100.0], Grid::default(), &page.effects, &mut page.layout.tree);
    check(&page.movers, &tested);

    page.movers.end_updates();
    check(&page.movers, &tested);
    assert!(page.movers.motions.is_empty());
    assert!(page.movers.motion_bits.is_empty());
    assert!(page.movers.left_bits.is_empty());
}

#[test]
fn aim_in_place_resting_unchanged_fast_path_updates_theme_tones_and_breaks_on_change() {
    let base_fill = Tone { ink: Ink::NONE, color: Some([0.1, 0.2, 0.3, 1.0]), has_state: false };
    let base_edge = Tone { ink: Ink::NONE, color: Some([0.4, 0.5, 0.6, 1.0]), has_state: false };
    let base = Shown {
        frame: Frame { x: 10.0, y: 20.0, width: 100.0, height: 40.0 },
        opacity: 1.0,
        turn: Turn::STILL,
        radii: [4.0; 4],
        smooth_corners: true,
        fill: base_fill,
        border: 1.0,
        edge: base_edge,
        shadow: None,
        blur: None,
        spacing: None,
        trim: None,
        line_width: None,
        phase: None,
        shadow_opacity: None,
        window: None,
        reveal: None,
    };
    let traits = Traits {
        path: None,
        sides: None,
        shader: None,
        is_shape: false,
        is_path: false,
        is_svg: false,
        is_line: false,
        has_dash: false,
        has_conic: false,
        is_text_revealable: false,
        is_mirrored: false,
        flips: false,
        anchor: [0.5; 2],
        moves_anchor: false,
        blur: 0.0,
        spacing: 0.0,
        trim: WHOLE,
        depth: None,
    };
    let aim_traits = AimTraits { anchor: [0.5; 2], blur: 0.0, spacing: 0.0, trim: WHOLE, depth: None };
    let pace = Some(Pace::new(Curve::named("linear", 0.5, 0.0), 1.0));
    let active_paces = Paces { slide: pace, dress: pace, tint: pace, fill: pace, keeps: false };

    let mut motion = Motion::new(&base, &traits);
    assert!(motion.dress.is_some());
    assert!(!motion.runs());

    let new_fill = Tone { ink: Ink::NONE, color: Some([0.9, 0.8, 0.7, 1.0]), has_state: false };
    let new_edge = Tone { ink: Ink::NONE, color: Some([0.2, 0.7, 0.1, 1.0]), has_state: false };
    let mut themed = Shown { fill: new_fill, edge: new_edge, trim: Some([0.2, 0.8]), ..base };
    motion.aim_in_place(&mut themed, aim_traits, &active_paces, 1.0, 0.0);
    assert!(!motion.runs());
    assert_eq!(motion.fill.target.color, new_fill.color);
    assert_eq!(motion.dress.as_deref().unwrap().edge.target.color, new_edge.color);
    assert_eq!(themed.trim, None);
    assert_eq!(themed.border, 1.0);

    let mut shifted = Shown { frame: Frame { x: 50.0, ..base.frame }, ..themed };
    motion.aim_in_place(&mut shifted, aim_traits, &active_paces, 1.0, 0.0);
    assert!(motion.center.runs());
    assert_eq!(shifted.frame.x, 10.0);
}

#[test]
fn slide_scratch_origin_cache_matches_content_origin_without_offsets() {
    use super::paint::Pose;

    let mut page = PageLayout::default();
    let root = page.layout.tree.create_default(Kind::ZStack);
    let scroll = page.layout.tree.create_default(Kind::Scroll);
    let row = page.layout.tree.create_default(Kind::VStack);
    let dot = page.layout.tree.create_default(Kind::Circle);
    for _ in [root, scroll, row, dot] {
        page.paints.push(Default::default());
    }
    page.layout.tree.set_children(root, &[scroll]);
    page.layout.tree.set_children(scroll, &[row]);
    page.layout.tree.set_children(row, &[dot]);
    page.layout.tree.put(root, Frame { x: 0., y: 0., width: 400., height: 600. });
    page.layout.tree.put(scroll, Frame { x: 10., y: 20., width: 380., height: 560. });
    page.layout.tree.put(row, Frame { x: 0., y: 90., width: 380., height: 64. });
    page.layout.tree.put(dot, Frame { x: 12., y: 6., width: 8., height: 8. });
    page.layout.tree.own_scroll(scroll).offset = crate::layout::tree::Point { x: 0., y: 25. };
    page.poses.insert(row, Pose { offset: [15., -10.], ..Default::default() });

    let mut scratch = SlideScratch::default();
    assert_eq!(scratch.content_origin(&page, dot), page.content_origin(dot, false));

    scratch.begin_origins(page.layout.tree.nodes.len());
    let first = scratch.content_origin(&page, dot);
    assert_eq!(first, page.content_origin(dot, false));
    assert_eq!(scratch.content_origin(&page, row), page.content_origin(row, false));
    assert_eq!(scratch.content_origin(&page, dot), first);

    page.layout.tree.own_scroll(scroll).offset = crate::layout::tree::Point { x: 4., y: 60. };
    scratch.begin_origins(page.layout.tree.nodes.len());
    assert_eq!(scratch.content_origin(&page, dot), page.content_origin(dot, false));
}
