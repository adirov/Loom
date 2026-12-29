use super::finite::Tracks;
use super::keyframes::{Channel, Playing};
use super::motion::Turn;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopPart {
    Turn,
    Fade,
    Line,
    Shadow,
    Border,
    Fill,
    Mask,
    Matrix,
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
enum Movement {
    Keys { playing: Playing, is_mirrored: bool },
    Finite(LoopPart, Tracks),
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
                || match (&*self.movement, &*other.movement) {
                    (Movement::Keys { playing: a, is_mirrored: x }, Movement::Keys { playing: b, is_mirrored: y }) => x == y && a.goes_as(b),
                    (Movement::Finite(p, a), Movement::Finite(q, b)) => p == q && a == b,
                    _ => false,
                })
    }
}

impl Loop {
    pub(super) fn finite(part: LoopPart, tracks: Tracks) -> Self {
        Self { movement: Arc::new(Movement::Finite(part, tracks)), lag: 0. }
    }

    pub fn is_entrance(&self) -> bool {
        matches!(&*self.movement, Movement::Finite(_, tracks) if tracks.entrance)
    }

    pub(super) fn cleanup(&self) -> Option<f64> {
        match &*self.movement {
            Movement::Finite(_, tracks) => Some(tracks.end + self.lag),
            Movement::Keys { playing, .. } if playing.ends() && (playing.source.masks() || playing.source.turns()) => Some(playing.end() + self.lag),
            _ => None,
        }
    }

    fn keys(&self) -> Option<&Playing> {
        match &*self.movement {
            Movement::Keys { playing, .. } => Some(playing),
            _ => None,
        }
    }

    pub(super) fn tween(channel: Channel, values: [f64; 2], start: f64, options: loom_motion::KeyframeOptions) -> Self {
        let playing = Playing::tween(channel, values, start, options);
        Self { movement: Arc::new(Movement::Keys { playing, is_mirrored: false }), lag: 0. }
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
        let movement = was.map(|was| was.movement).filter(|was| matches!(&**was, Movement::Keys { playing: old, is_mirrored: flip } if *flip == is_mirrored && old.goes_as(playing)));
        let movement = movement.or_else(|| (begins || playing.ends()).then(|| Arc::new(Movement::Keys { playing: playing.clone(), is_mirrored })))?;
        Some(Self { movement, lag })
    }

    pub(super) fn is_over(&self, now: Option<f64>) -> bool {
        now.is_none_or(|now| self.keys().is_none_or(|keys| keys.progress(now - self.lag).is_none()))
    }

    pub(super) fn later(&self, by: f64) -> Self {
        Self { lag: self.lag + by, ..self.clone() }
    }

    pub fn media_start(&self) -> Option<f64> {
        if self.lag == 0. { self.keys()?.media_start() } else { None }
    }

    pub fn commit_delay(&self) -> f64 {
        self.keys().map_or(0., |keys| keys.source.commit_delay())
    }

    pub fn has(&self, part: LoopPart) -> bool {
        match &*self.movement {
            Movement::Finite(own, _) => part == *own,
            Movement::Keys { playing, .. } => part == LoopPart::Mask && playing.source.masks()
                || part == LoopPart::Matrix && playing.source.turns()
                || part == LoopPart::Line && playing.source.path.is_some()
                || playing.has(|channel| part.code(channel).is_some()),
        }
    }

    pub(super) fn gradient_rows(&self, shades: &super::Shades, theme: &super::Theme) -> Vec<[f64; 7]> {
        self.keys().map_or_else(Vec::new, |keys| keys.gradient_rows(self.lag, shades, theme))
    }

    pub fn reveal_timing(&self) -> Option<[f64; 4]> {
        let [start, duration, reverses, repeats] = self.keys()?.timing();
        self.keys()?.source.reveals().then_some([start + self.lag, duration, reverses, repeats])
    }

    pub fn path_frames(&self) -> Option<([f64; 7], &[loom_vectors::path::Path], &loom_motion::Segments)> {
        let path = self.keys()?.source.path.as_ref()?;
        let [start, duration, reverses, repeats] = self.keys()?.timing();
        let kind = if path.discrete { 15. } else { 14. };
        let head = [7., kind, path.frames.len() as f64, start + self.lag, duration, reverses, repeats];
        Some((head, &path.frames, &path.segments))
    }

    pub fn mask_frames(&self, size: [f64; 2]) -> Option<([f64; 4], &loom_motion::Segments, Vec<super::rect_mask::Window>)> {
        let playing = self.keys()?;
        let mut timing = playing.timing();
        timing[0] += self.lag;
        let segments = match &playing.source.round_mask {
            Some(mask) => mask.segments()?,
            None => playing.source.rect_mask.as_ref()?.segments(),
        };
        let windows = segments.keys().iter().map(|&key| playing.window(Some(key), size)).collect::<Option<_>>()?;
        Some((timing, segments, windows))
    }

    pub fn rows(&self, part: LoopPart) -> Vec<[f64; 7]> {
        let mut rows = Vec::new();
        self.append_rows(part, &mut rows);
        rows
    }

    pub fn append_rows(&self, part: LoopPart, rows: &mut Vec<[f64; 7]>) {
        let base = rows.len();
        let (playing, mirrored) = match &*self.movement {
            Movement::Finite(own, tracks) if *own == part => {
                rows.extend_from_slice(&tracks.rows);
                if self.lag != 0. {
                    for row in rows[base..].iter_mut().filter(|row| row[0] == 7.) { row[3] += self.lag; }
                }
                return;
            }
            Movement::Finite(..) => return,
            Movement::Keys { playing, is_mirrored } => (playing, *is_mirrored),
        };
        if part == LoopPart::Matrix && let Some((frames, segments)) = playing.source.matrix_frames() {
            let [start, duration, reverses, repeats] = playing.timing();
            rows.push([7., 22., 0., start + self.lag, duration, reverses, repeats]);
            let mut push = |time, frame: loom_motion::transforms::Matrix| {
                rows.push([8., time, 3., 0., 0., 1., 1.]);
                for chunk in frame.0.chunks(6) {
                    let mut row = [0.; 7];
                    row[1..=chunk.len()].copy_from_slice(chunk);
                    rows.push(row);
                }
            };
            let resolution = (duration * 480.).min(super::timing::MOST_FRAMES as f64);
            for (pair, times) in frames.windows(2).zip(segments.keys().windows(2)) {
                let span = times[1] - times[0];
                let projected = [1, 3, 4, 7].iter().any(|&i| pair[0].0[i] != 0. || pair[1].0[i] != 0.);
                let pieces = if projected { ((span * resolution).ceil() as usize).next_power_of_two() } else { 1 };
                for step in 0..pieces {
                    let fraction = step as f64 / pieces as f64;
                    push(times[0] + span * fraction, pair[0].interpolated(pair[1], fraction));
                }
            }
            push(1., frames[frames.len() - 1]);
            rows[base][2] = ((rows.len() - base - 1) / 4) as f64;
            return;
        }
        for (channel, values, segments) in playing.source.tracks() {
            let Some(code) = part.code(channel) else { continue };
            let by = match channel {
                Channel::Rotation => std::f64::consts::PI / 180.0,
                Channel::X if mirrored => -1.0,
                _ => 1.0,
            };
            let [start, duration, reverses, repeats] = playing.timing();
            rows.push([7.0, f64::from(code), values.len() as f64, start + self.lag, duration, reverses, repeats]);
            rows.extend(values.iter().zip(segments.keys()).enumerate().map(|(index, (&value, &key))| {
                let [a, b, c, d] = segments.curve(index).unwrap_or([0.0, 0.0, 1.0, 1.0]);
                [8.0, key, value * by, a, b, c, d]
            }));
        }
    }
}
