use super::theme::{Ink, Theme};
use super::timing::{MOST_FRAMES, field, fields, text, timing};
use crate::model::Value;
use crate::values::Values;
use loom_motion::{KeyframeTimeline, KeyframeWarp, Segments, Timing, Track};
use std::sync::Arc;

const MOST_COPIES: usize = 64;
const LONGEST: f64 = 3600.0;
const SMALLEST: f64 = 0.0001;

pub(super) fn list<'a>(values: Values<'a>, value: Option<Value>) -> Option<&'a [Value]> {
    match value {
        Some(Value::List(range)) => values.list(range).ok(),
        _ => None,
    }
}

pub(super) fn strings(values: Values<'_>, items: &[Value]) -> Vec<Arc<str>> {
    items.iter().take(MOST_FRAMES).filter_map(|&item| text(values, item)).map(Arc::from).collect()
}

pub fn grid(from: f64, to: f64, step: f64, limit: usize) -> Vec<f64> {
    if !(from.is_finite() && to.is_finite() && step.is_finite() && step > 0.0 && limit > 0) {
        return Vec::new();
    }
    let (first, last) = ((from / step).floor(), (to / step).ceil());
    let inside = last - first - 1.0;
    let bounded = first.is_finite() && last.is_finite() && inside > 0.0;
    let count = if bounded { inside.min((limit - 1) as f64) as usize } else { 0 };
    let mut times = Vec::with_capacity(count + 2);
    times.push(from);
    times.extend((0..count).map(|index| (first + 1.0 + index as f64) * step));
    if times.len() < limit {
        times.push(to);
    }
    times
}

struct Drops {
    count: f64,
    spacing: Vec<f64>,
    counts: Vec<f64>,
    alpha: Vec<f64>,
}

pub(super) struct Fall {
    pub texts: Vec<Arc<str>>,
    pub y: Vec<f64>,
    pub opacity: Vec<f64>,
    pub times: Vec<f64>,
    drops: Drops,
}

fn framed(start: f64, middle: impl Iterator<Item = f64>, end: [f64; 2]) -> Vec<f64> {
    std::iter::once(start).chain(middle).chain(end).collect()
}

impl Fall {
    pub fn read(values: Values<'_>, value: Value) -> Option<Self> {
        let found = fields(values, value)?;
        let number = |name: &str, fallback: f64| {
            field(&found, name).and_then(|v| values.double(v)).filter(|v| v.is_finite()).unwrap_or(fallback)
        };
        let least = |name: &str, fallback: f64| number(name, fallback).max(SMALLEST);
        let pair = |name: &str| {
            let numbers = list(values, field(&found, name)).unwrap_or_default();
            let mut numbers = numbers.iter().filter_map(|&v| values.double(v));
            [numbers.next().unwrap_or(0.0), numbers.next().unwrap_or(0.0)]
        };
        let (step, start, fall) = (least("step", 0.015), number("start", 0.0), least("duration", 1.0));
        let (travel, limit, line) = (number("travel", 0.0), number("limit", f64::INFINITY), number("line", 0.0));
        let (scale, enter) = (number("scale", 1.0), least("enter", 1.0));
        let (head, base) = (number("head", 1.0), number("base", 0.0));
        let ([c3, c2], [s2, s1]) = (pair("path"), pair("speed"));
        let (above, first, per, most) = (number("above", 1.0), number("first", 2.0), least("per", 1.0), number("most", 14.0));
        let (tick, first_tick, length) = (least("tick", 1.0), number("firstTick", 0.0), least("length", 1.0));
        let glyphs = list(values, field(&found, "glyphs")).unwrap_or_default();
        let mut times = Vec::new();
        for &span in list(values, field(&found, "spans"))? {
            let room = MOST_FRAMES - 3 - times.len();
            if room == 0 {
                break;
            }
            let Some(&[from, to]) = list(values, Some(span)) else { continue };
            let (Some(from), Some(to)) = (values.double(from), values.double(to)) else { continue };
            times.extend(grid(from, to, step, room));
        }
        let end = *times.last()?;
        let mut texts: Vec<Arc<str>> = Vec::with_capacity(times.len() + 3);
        let empty = Arc::<str>::from("");
        texts.push(empty.clone());
        let track = || Vec::with_capacity(times.len());
        let (mut ys, mut alphas, mut lengths, mut counts) = (track(), track(), track(), track());
        for &time in &times {
            let u = (time - start) / fall;
            let back = u - 1.0;
            let place = 1.0 + c3 * back * back * back + c2 * back * back;
            let trail = ((s2 * back * back + s1 * back).max(0.0) * travel / fall * scale).min(limit);
            let entered = if line > 0.0 { (travel * place / line).clamp(0.0, 1.0) } else { (u.max(0.0) / enter).min(1.0) };
            ys.push(travel * (place - 1.0));
            lengths.push(trail);
            counts.push(if trail > above { (first + (trail / per).floor()).min(most) } else { 1.0 });
            alphas.push(if line > 0.0 { entered * entered } else { entered });
            let index = (time / tick + SMALLEST).floor() - first_tick;
            let glyph = (index >= 0.0 && index < glyphs.len() as f64).then(|| glyphs[index as usize]);
            let glyph = glyph.and_then(|glyph| text(values, glyph)).unwrap_or_default();
            let next = texts.last().filter(|previous| previous.as_ref() == glyph);
            texts.push(next.cloned().unwrap_or_else(|| Arc::from(glyph)));
        }
        texts.extend([empty.clone(), empty]);
        let moment = |time: f64| (time / length).clamp(0.0, 1.0);
        let most_counted = counts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Some(Self {
            texts,
            y: framed(ys[0] + base, ys.iter().map(|y| y + base), [base; 2]),
            opacity: framed(0.0, alphas.iter().map(|alpha| alpha * head), [0.0; 2]),
            times: framed(0.0, times.iter().map(|&time| moment(time)), [moment(end), 1.0]),
            drops: Drops {
                count: (most_counted - 1.0).max(1.0),
                spacing: framed(lengths[0], lengths.iter().copied(), [0.0; 2]),
                counts: framed(counts[0], counts.iter().copied(), [0.0; 2]),
                alpha: framed(0.0, alphas.iter().copied(), [0.0; 2]),
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CopyTrack {
    offsets: Vec<f64>,
    fades: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
struct Copies {
    tracks: Vec<CopyTrack>,
    segments: Segments,
    color: Arc<str>,
    ink: Ink,
}

pub struct CopySettings {
    pub count: usize,
    pub spacing: Vec<f64>,
    pub counts: Vec<f64>,
    pub alpha: Vec<f64>,
    pub weights: Vec<Vec<f64>>,
    pub color: Option<Value>,
}

impl CopySettings {
    pub(super) fn read(values: Values<'_>, value: Value, fall: Option<&Fall>, keys: Option<usize>) -> Option<Self> {
        let found = fields(values, value)?;
        let numbers = |name: &str| {
            let items = list(values, field(&found, name)).filter(|items| items.len() <= MOST_FRAMES)?;
            items.iter().map(|&v| values.double(v).filter(|v| v.is_finite())).collect::<Option<Vec<_>>>()
        };
        let drops = match fall {
            Some(Fall { drops: Drops { count, spacing, counts, alpha }, .. }) => {
                let finite = [spacing, counts, alpha].iter().all(|list| list.iter().all(|v| v.is_finite()));
                finite.then(|| Drops { count: *count, spacing: spacing.clone(), counts: counts.clone(), alpha: alpha.clone() })?
            }
            None => Drops {
                count: field(&found, "count").and_then(|v| values.double(v))?,
                spacing: numbers("spacing")?,
                counts: numbers("counts")?,
                alpha: numbers("alpha")?,
            },
        };
        let Drops { count, spacing, counts, alpha } = drops;
        let keys = keys.unwrap_or(spacing.len());
        let same = [spacing.len(), counts.len(), alpha.len()] == [keys; 3];
        if !count.is_finite() || count < 2.0 || !same || keys < 2 {
            return None;
        }
        let rows = list(values, field(&found, "weights")).unwrap_or_default();
        let weights: Vec<Vec<f64>> = rows
            .iter()
            .take(MOST_COPIES)
            .map(|&row| {
                let row = list(values, Some(row)).unwrap_or_default().iter().take(MOST_COPIES);
                row.map(|&weight| values.double(weight).unwrap_or(0.0)).collect()
            })
            .collect();
        Some(Self { count: count.min(MOST_COPIES as f64) as usize, spacing, counts, alpha, weights, color: field(&found, "color") })
    }
}

impl Copies {
    fn read(values: Values<'_>, value: Value, fall: Option<&Fall>, keys: usize, segments: &Segments, theme: &mut Theme) -> Option<Self> {
        let CopySettings { count, spacing, mut counts, alpha, weights, color } = CopySettings::read(values, value, fall, Some(keys))?;
        counts.iter_mut().for_each(|count| *count = count.round());
        let weight = |count: f64, index: usize| {
            let row = (count > index as f64 && count < MOST_COPIES as f64).then_some(count as usize)?;
            weights.get(row)?.get(index).copied()
        };
        let tracks = (1..count)
            .map(|index| CopyTrack {
                offsets: spacing
                    .iter()
                    .zip(&counts)
                    .map(|(spacing, &count)| {
                        if count > 1.0 { -spacing * (index as f64 / (count - 1.0)).min(1.0) } else { 0.0 }
                    })
                    .collect(),
                fades: alpha
                    .iter()
                    .zip(&counts)
                    .map(|(alpha, &count)| weight(count, index).map_or(0.0, |weight| alpha * weight))
                    .collect(),
            })
            .collect();
        let color = color.map_or(Some("secondary"), |color| text(values, color)).unwrap_or("secondary");
        Some(Self { tracks, segments: segments.clone(), color: color.into(), ink: theme.ink(color, true) })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Letters {
    texts: Vec<Arc<str>>,
    keys: Vec<f64>,
    copies: Option<Copies>,
}

impl Letters {
    pub fn new(texts: Vec<Arc<str>>, times: Option<&Vec<f64>>) -> Self {
        let count = texts.len();
        let keys = match times.filter(|times| times.len() == count) {
            Some(times) => times.iter().copied().chain([1.0]).collect(),
            None => (0..=count).map(|index| index as f64 / count.max(1) as f64).collect(),
        };
        Self { texts, keys, copies: None }
    }

    pub fn copy(&mut self, values: Values<'_>, value: Value, fall: Option<&Fall>, keys: usize, segments: &Segments, theme: &mut Theme) {
        self.copies = Copies::read(values, value, fall, keys, segments, theme);
    }

    fn step(&self, progress: f64) -> usize {
        let later = self.keys[1..self.texts.len()].iter().position(|&key| !(progress >= key));
        later.unwrap_or(self.texts.len() - 1)
    }

    pub fn next(&self, progress: f64) -> f64 {
        self.keys[self.step(progress) + 1]
    }

    pub fn shown(&self, moment: Moment, is_sampled: bool, opacity: f64) -> ShownLetters {
        let text = self.texts[self.step(moment.progress())].clone();
        let copies = self.copies.as_ref().filter(|copies| is_sampled && !copies.tracks.is_empty());
        let Some(copies) = copies else {
            return ShownLetters { text, opacity: 1.0, copies: Vec::new(), color: None };
        };
        let value = |values: &Vec<f64>| moment.value(Track { values, segments: &copies.segments }).unwrap_or(0.0);
        let sampled = copies.tracks.iter().map(|track| [value(&track.offsets), value(&track.fades).clamp(0.0, 1.0)]);
        ShownLetters { text, opacity, copies: sampled.collect(), color: Some((copies.color.clone(), copies.ink)) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownLetters {
    pub text: Arc<str>,
    pub opacity: f64,
    pub copies: Vec<[f64; 2]>,
    pub color: Option<(Arc<str>, Ink)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Moment {
    Own(f64),
    Warped(KeyframeWarp),
}

impl Moment {
    pub fn progress(&self) -> f64 {
        match self {
            Self::Own(progress) => *progress,
            Self::Warped(warp) => warp.progress(),
        }
    }

    pub fn value(&self, track: Track<'_>) -> Option<f64> {
        let value = match self {
            Self::Own(progress) => track.value(*progress),
            Self::Warped(warp) => track.warped_value(warp),
        };
        value.is_finite().then_some(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timeline {
    pub(super) plan: KeyframeTimeline,
    pub(super) since: f64,
}

impl Timeline {
    pub fn read(values: Values<'_>, value: Value) -> Option<Self> {
        let found = fields(values, value)?;
        let number = |name: &str| field(&found, name).and_then(|v| values.double(v));
        let given = |name: &str| number(name).filter(|v| v.is_finite() && *v > 0.0);
        let (since, duration) = (given("since")?, given("duration")?);
        let (from, to) = (number("from").unwrap_or(0.0), number("to").unwrap_or(duration));
        let curve = field(&found, "curve").and_then(|curve| timing(values, curve)).unwrap_or(Timing::LINEAR);
        let plan = KeyframeTimeline { from, to, duration: duration.min(LONGEST), curve };
        (from.is_finite() && to.is_finite() && to > from).then_some(Self { plan, since })
    }

    pub fn moment(&self, duration: f64, now: f64, media_offset: f64) -> Option<Moment> {
        KeyframeWarp::new(&self.plan, self.since, duration, now + media_offset).map(Moment::Warped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_keeps_its_ends_and_its_limit() {
        assert_eq!(grid(0.0, 1.0, 0.25, 512), [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(grid(0.0, 1.0, 0.25, 3), [0.0, 0.25, 0.5]);
        assert_eq!(grid(0.0, 1.0, 0.25, 1), [0.0]);
        assert!(grid(0.0, 1.0, 0.25, 0).is_empty());
        assert!(grid(0.0, 1.0, 0.0, 5).is_empty());
        assert!(grid(f64::NAN, 1.0, 0.25, 5).is_empty());
        assert_eq!(grid(-1e308, 1e308, 1e-4, 512), [-1e308, 1e308]);
        assert_eq!(grid(0.0, 1e12, 0.015, 509).len(), 509);
    }

    #[test]
    fn letters_step_at_their_times() {
        let letters = |count: usize, times: Option<Vec<f64>>| {
            Letters::new((0..count).map(|index| Arc::from(index.to_string())).collect(), times.as_ref())
        };
        assert_eq!(letters(3, Some(vec![0.0, 0.2, 0.9])).keys, [0.0, 0.2, 0.9, 1.0]);
        assert_eq!(letters(4, None).keys, [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(letters(2, Some(vec![0.0, 0.2, 0.9])).keys, [0.0, 0.5, 1.0]);
        let three = letters(3, Some(vec![0.0, 0.2, 0.9]));
        let steps = [f64::NEG_INFINITY, 0.0, 0.19, 0.2, 0.89, 0.9, 1.0].map(|at| three.step(at));
        assert_eq!(steps, [0, 0, 0, 1, 1, 2, 2]);
        assert_eq!([0.0, 0.2, 0.95].map(|at| three.next(at)), [0.2, 0.9, 1.0]);
    }
}
