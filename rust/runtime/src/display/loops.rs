use super::keyframes::{Channel, Playing};
use super::motion::Turn;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopPart {
    Turn,
    Fade,
    Line,
    Shadow,
}

impl LoopPart {
    fn code(self, channel: Channel) -> Option<u8> {
        Some(match (self, channel) {
            (Self::Fade, Channel::Opacity) => 0,
            (Self::Turn, Channel::Scale) => 1,
            (Self::Turn, Channel::ScaleX) => 2,
            (Self::Turn, Channel::ScaleY) => 3,
            (Self::Turn, Channel::Rotation) => 4,
            (Self::Turn, Channel::X) => 5,
            (Self::Turn, Channel::Y) => 6,
            (Self::Line, Channel::StrokeStart) => 7,
            (Self::Line, Channel::StrokeEnd) => 8,
            (Self::Line, Channel::LineWidth) => 12,
            (Self::Line, Channel::DashPhase) => 13,
            (Self::Shadow, Channel::ShadowOpacity) => 16,
            _ => return None,
        })
    }
}

#[derive(Debug)]
struct Movement {
    playing: Playing,
    is_mirrored: bool,
}

#[derive(Clone, Debug)]
pub struct Loop {
    movement: Arc<Movement>,
    lag: f64,
}

impl PartialEq for Loop {
    fn eq(&self, other: &Self) -> bool {
        self.lag == other.lag
            && (Arc::ptr_eq(&self.movement, &other.movement)
                || self.movement.is_mirrored == other.movement.is_mirrored && self.movement.playing.goes_as(&other.movement.playing))
    }
}

impl Loop {
    pub(super) fn tween(channel: Channel, values: [f64; 2], start: f64, options: loom_motion::KeyframeOptions) -> Self {
        let playing = Playing::tween(channel, values, start, options);
        Self { movement: Arc::new(Movement { playing, is_mirrored: false }), lag: 0. }
    }

    pub(super) fn of(playing: &Playing, turn: Turn, has_line: bool, is_mirrored: bool, lag: f64, was: Option<Self>, played: f64, begins: bool) -> Option<Self> {
        if !playing.source.plays_plainly() || playing.progress(played).is_none() {
            return None;
        }
        let has = |wanted: &[Channel]| playing.has(|channel| wanted.contains(&channel));
        let one_axis = has(&[Channel::ScaleX, Channel::ScaleY]);
        let is_drawn = |channel| {
            has_line && LoopPart::Line.code(channel).is_some()
                || LoopPart::Fade.code(channel).is_some()
                || LoopPart::Turn.code(channel).is_some()
                || LoopPart::Shadow.code(channel).is_some()
                || channel == Channel::StartAngle
        };
        let [across, down] = turn.scale;
        let turns = turn.angle != 0.0 || has(&[Channel::Rotation]);
        let stays_even = !turns || across == down && !one_axis;
        let is_plain = across > 0.0 && down > 0.0 && stays_even && !(one_axis && has(&[Channel::Scale]));
        if !is_plain || !has_line && playing.source.path.is_some() || playing.has(|channel| !is_drawn(channel)) {
            return None;
        }
        let movement = was.map(|was| was.movement).filter(|was| was.is_mirrored == is_mirrored && was.playing.goes_as(playing));
        let movement = movement.or_else(|| (begins || playing.ends()).then(|| Arc::new(Movement { playing: playing.clone(), is_mirrored })))?;
        Some(Self { movement, lag })
    }

    pub(super) fn is_over(&self, now: Option<f64>) -> bool {
        now.is_none_or(|now| self.movement.playing.progress(now - self.lag).is_none())
    }

    pub(super) fn later(&self, by: f64) -> Self {
        Self { lag: self.lag + by, ..self.clone() }
    }

    pub fn media_start(&self) -> Option<f64> {
        if self.lag == 0. { self.movement.playing.media_start() } else { None }
    }

    pub fn commit_delay(&self) -> f64 {
        self.movement.playing.source.commit_delay()
    }

    pub fn has(&self, part: LoopPart) -> bool {
        part == LoopPart::Line && self.movement.playing.source.path.is_some()
            || self.movement.playing.has(|channel| part.code(channel).is_some())
    }

    pub(super) fn gradient_rows(&self, shades: &super::Shades, theme: &super::Theme) -> Vec<[f64; 7]> {
        self.movement.playing.gradient_rows(self.lag, shades, theme)
    }

    pub fn reveal_timing(&self) -> Option<[f64; 4]> {
        let [start, duration, reverses, repeats] = self.movement.playing.timing();
        self.movement.playing.source.reveals().then_some([start + self.lag, duration, reverses, repeats])
    }

    pub fn path_frames(&self) -> Option<([f64; 7], &[loom_vectors::path::Path], &loom_motion::Segments)> {
        let path = self.movement.playing.source.path.as_ref()?;
        let [start, duration, reverses, repeats] = self.movement.playing.timing();
        let kind = if path.discrete { 15. } else { 14. };
        let head = [7., kind, path.frames.len() as f64, start + self.lag, duration, reverses, repeats];
        Some((head, &path.frames, &path.segments))
    }

    pub fn rows(&self, part: LoopPart) -> Vec<[f64; 7]> {
        let mut rows = Vec::new();
        for (channel, values, segments) in self.movement.playing.source.tracks() {
            let Some(code) = part.code(channel) else { continue };
            let by = match channel {
                Channel::Rotation => std::f64::consts::PI / 180.0,
                Channel::X if self.movement.is_mirrored => -1.0,
                _ => 1.0,
            };
            let [start, duration, reverses, repeats] = self.movement.playing.timing();
            rows.push([7.0, f64::from(code), values.len() as f64, start + self.lag, duration, reverses, repeats]);
            rows.extend(values.iter().zip(segments.keys()).enumerate().map(|(index, (&value, &key))| {
                let [a, b, c, d] = segments.curve(index).unwrap_or([0.0, 0.0, 1.0, 1.0]);
                [8.0, key, value * by, a, b, c, d]
            }));
        }
        rows
    }
}
