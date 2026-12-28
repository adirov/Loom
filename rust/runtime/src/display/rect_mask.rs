use crate::model::{Frame, Value};
use crate::values::Values;
use loom_motion::{Segments, Track};
use std::fmt::Write;

const FARTHEST: f64 = 1e6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub frame: Frame,
    pub radius: f64,
    pub smooth: Option<bool>,
    pub is_inverted: bool,
}

const CONTINUOUS_REACH: f64 = 1.528665;
const CORNER_STEPS: usize = 16;

fn continuous_axis(d: f64, radius: f64, blend: f64) -> f64 {
    let extension = CONTINUOUS_REACH - 1.0;
    let circle = d / radius + 1.0;
    let bend = ((1.14 - extension - circle) / 1.14).clamp(0.0, 1.0);
    let b2 = bend * bend;
    let curve = (circle + b2 * (0.28182 + bend * (0.672913 - 0.426068 * b2))).max(0.0);
    let arc = circle.max(0.0);
    arc * arc + (curve * curve - arc * arc) * blend
}

fn solve_axis(target: f64, low: f64, radius: f64, blend: f64) -> f64 {
    if target <= 0.0 {
        return low;
    }
    if target >= 1.0 {
        return 0.0;
    }
    let mut lo = low;
    let mut hi = 0.0;
    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        if continuous_axis(mid, radius, blend) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn continuous_corner_offsets(half: [f64; 2], radius: f64) -> [[f64; 2]; CORNER_STEPS + 1] {
    let extension = CONTINUOUS_REACH - 1.0;
    let blend = [
        ((half[0] / radius - 1.0) / extension).clamp(0.0, 1.0),
        ((half[1] / radius - 1.0) / extension).clamp(0.0, 1.0),
    ];
    let low = [
        -half[0].min(radius * CONTINUOUS_REACH),
        -half[1].min(radius * CONTINUOUS_REACH),
    ];
    let min_x = continuous_axis(low[0], radius, blend[0]);
    let min_y = continuous_axis(low[1], radius, blend[1]);
    let span = (1.0 - min_x - min_y).max(0.0);
    std::array::from_fn(|step| {
        let angle = std::f64::consts::FRAC_PI_2 * (step as f64 / CORNER_STEPS as f64);
        let s = angle.sin();
        let tx = min_x + span * s * s;
        let ty = (1.0 - tx).max(min_y);
        [
            solve_axis(tx, low[0], radius, blend[0]),
            solve_axis(ty, low[1], radius, blend[1]),
        ]
    })
}

impl Window {
    pub fn outside(&self, owner: Frame, smooth: bool) -> String {
        let Frame { x, y, width: w, height: h } = self.frame;
        let far = owner.width + owner.height + w + h + x.abs() + y.abs();
        let r = self.radius;
        let (right, bottom) = (x + w, y + h);
        let mut path = format!("M{} {} h{} v{} h{} Z", -far, -far, 3. * far, 3. * far, -3. * far);
        if w > 0. && h > 0. {
            if smooth && r > 0. {
                let offsets = continuous_corner_offsets([w * 0.5, h * 0.5], r);
                let mut emit = |first: bool, px: f64, py: f64| {
                    let cmd = if first { 'M' } else { 'L' };
                    let _ = write!(path, " {cmd}{px} {py}");
                };
                for (i, &[dx, dy]) in offsets.iter().enumerate() {
                    emit(i == 0, right + dx, y - dy);
                }
                for &[dx, dy] in offsets.iter().rev() {
                    emit(false, right + dx, bottom + dy);
                }
                for &[dx, dy] in offsets.iter() {
                    emit(false, x - dx, bottom + dy);
                }
                for &[dx, dy] in offsets.iter().rev() {
                    emit(false, x - dx, y - dy);
                }
                path.push_str(" Z");
            } else {
                let _ = write!(
                    path,
                    " M{} {y} L{} {y} A{r} {r} 0 0 1 {right} {} L{right} {} A{r} {r} 0 0 1 {} {bottom} L{} {bottom} A{r} {r} 0 0 1 {x} {} L{x} {} A{r} {r} 0 0 1 {} {y} Z",
                    x + r, right - r, y + r, bottom - r, right - r, x + r, bottom - r, y + r, x + r,
                );
            }
        }
        path
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RoundMask {
    tracks: [Option<(Vec<f64>, Segments)>; 5],
    smooth: Option<bool>,
    is_inverted: bool,
}

impl RoundMask {
    const NAMES: [&str; 5] = ["maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"];

    pub fn new(tracks: impl Iterator<Item = (&'static str, Segments, Vec<f64>)>, smooth: Option<bool>, is_inverted: bool) -> Self {
        let mut mask = Self { tracks: [const { None }; 5], smooth, is_inverted };
        for (name, segments, mut values) in tracks {
            let Some(at) = Self::NAMES.iter().position(|&known| known == name) else { continue };
            let least = if at < 3 { 0. } else { -FARTHEST };
            for value in &mut values {
                *value = if value.is_finite() { value.clamp(least, FARTHEST) } else { 0. };
            }
            mask.tracks[at] = Some((values, segments));
        }
        mask
    }

    pub fn segments(&self) -> Option<&Segments> {
        self.tracks.iter().flatten().next().map(|(_, segments)| segments)
    }

    pub fn can_play(&self) -> bool {
        let Some(keys) = self.segments() else { return false };
        if !keys.covers_all() || keys.keys().windows(2).any(|w| w[0] >= w[1]) || self.tracks.iter().flatten().any(|(_, segments)| segments != keys)
            || self.is_inverted && (self.smooth != Some(false) || keys.keys().len() > 256)
        {
            return false;
        }
        let [width, height, radius, ..] = &self.tracks;
        let Some((radii, _)) = radius else { return !self.is_inverted };
        let (Some((w, _)), Some((h, _))) = (width, height) else { return false };
        radii.iter().enumerate().all(|(i, &r)| {
            2. * r <= w[i].min(h[i]) && (!self.is_inverted || r > 0.)
                && keys.curve(i).is_none_or(|[_, a, _, b]| (0.0..=1.).contains(&a) && (0.0..=1.).contains(&b))
        })
    }

    pub fn sample(&self, progress: Option<f64>, size: [f64; 2]) -> Window {
        let [width, height, radius, x, y] = std::array::from_fn(|at| {
            let (values, segments) = self.tracks[at].as_ref()?;
            match progress {
                Some(progress) => Some(Track { values, segments }.value(progress)),
                None => values.last().copied(),
            }
        });
        let [w, h] = size;
        let (width, height) = (width.unwrap_or(w).max(0.), height.unwrap_or(h).max(0.));
        Window {
            frame: Frame {
                x: (w - width) / 2. + x.unwrap_or(0.),
                y: (h - height) / 2. + y.unwrap_or(0.),
                width,
                height,
            },
            radius: radius.unwrap_or(0.).min(width / 2.).min(height / 2.).max(0.),
            smooth: self.smooth,
            is_inverted: self.is_inverted,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RectMask {
    frames: Vec<[f64; 4]>,
    segments: Segments,
}

impl RectMask {
    pub fn new(values: Values<'_>, items: &[Value], segments: Segments) -> Self {
        let frames = items
            .iter()
            .map(|value| {
                let Value::List(range) = *value else {
                    return [0.; 4];
                };
                let Ok([x, y, w, h]) = values.list(range) else {
                    return [0.; 4];
                };
                let [x, y, w, h] = [x, y, w, h].map(|v| values.double(*v).unwrap_or(0.));
                [x + w.min(0.), y + h.min(0.), w.abs(), h.abs()]
            })
            .collect();
        Self { frames, segments }
    }

    pub fn can_play(&self) -> bool {
        self.segments.covers_all() && self.segments.keys().windows(2).all(|w| w[0] < w[1]) && self.frames.iter().flatten().all(|v| v.abs() <= FARTHEST)
    }

    pub fn segments(&self) -> &Segments {
        &self.segments
    }

    pub fn sample(&self, progress: Option<f64>) -> Option<Window> {
        let [x, y, width, height] = if let Some(progress) = progress {
            let segment = self.segments.sample(progress)?;
            let a = self.frames.get(segment.from)?;
            let b = self.frames.get(segment.to)?;
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * segment.fraction)
        } else {
            *self.frames.last()?
        };
        Some(Window {
            frame: Frame { x, y, width, height },
            radius: 0.,
            smooth: Some(false),
            is_inverted: false,
        })
    }
}
