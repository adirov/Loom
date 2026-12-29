use super::{ChartKind, Charts, ChartSource, ChartStage, Values};
use crate::{
    display::Stage, hashing::Map, layout::tree::Tree, session::EvaluatedProperty, values::Result,
};
use loom_charts::{Span, VerticalScale, align_scales, vertical_scale};

pub(super) struct Axes {
    range: Span,
    weights: Vec<f64>,
    slices: Vec<loom_charts::PieSlice>,
    left: Span,
    right: Option<Span>,
    visible: [bool; 2],
    header: bool,
    percent: bool,
    animated: bool,
}

impl ChartSource<'_> {
    fn target(&self) -> Result<Option<Axes>> {
        if !matches!(self.kind, ChartKind::Step | ChartKind::Line | ChartKind::Area | ChartKind::Pie | ChartKind::Percent) {
            return Ok(None);
        }
        let data = self.data(1 << 20)?;
        let selection = self.selection(&data)?;
        if selection.stage != ChartStage::Plot || data.is_empty() {
            return Ok(None);
        }
        let (left, right) = selection
            .y_range(&data, self.kind, None)
            .map_err(|_| crate::values::Error::InvalidReference)?;
        let visible = std::array::from_fn(|i| selection.visible.get(i).copied().unwrap_or(true));
        let animated = self
            .option_value("animated")?
            .map(|v| self.values.truth(v))
            .transpose()?
            .unwrap_or(true);
        Ok(Some(Axes {
            range: selection.range,
            weights: selection.visible.iter().copied().map(f64::from).collect(),
            slices: if self.kind == ChartKind::Pie { selection.pie(&data, None, None) } else { Vec::new() },
            left,
            right,
            visible,
            header: selection.header,
            percent: self.kind == ChartKind::Percent,
            animated,
        }))
    }
}

pub(super) fn scales(
    left: Span,
    right: Option<Span>,
    height: f64,
    visible: [bool; 2],
    percent: bool,
) -> (VerticalScale, Option<VerticalScale>) {
    let left = vertical_scale(left, height, percent);
    if let Some(right) = right {
        let (a, b) = align_scales(
            left,
            vertical_scale(right, height, false),
            visible[0],
            visible[1],
        );
        (a, Some(b))
    } else {
        (left, None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shown {
    pub left: Span,
    pub right: Option<Span>,
}

impl Shown {
    fn advance(&mut self, target: Self, elapsed: f64) {
        let factor = 1. - (-18. * elapsed.clamp(0.001, 0.05)).exp();
        let mix = |from: Span, to: Span| {
            let lower = from.lower + (to.lower - from.lower) * factor;
            let upper = (from.upper + (to.upper - from.upper) * factor).max(lower + 1e-9);
            Span::new(lower, upper)
        };
        self.left = mix(self.left, target.left);
        self.right = target.right.map(|to| mix(self.right.unwrap_or(to), to));
    }

    fn settle(&mut self, target: Self, moving: bool) -> bool {
        let far = |from: Span, to: Span| {
            (from.lower - to.lower).abs().max((from.upper - to.upper).abs())
                > (to.upper - to.lower).max(1e-6) * 0.002
        };
        let active = moving || far(self.left, target.left)
            || self.right.zip(target.right).is_some_and(|(from, to)| far(from, to));
        if !active {
            *self = target
        }
        active
    }
}

pub struct ChartMotion {
    pub range: Span,
    pub tooltip: std::sync::OnceLock<crate::model::Frame>,
    pub weights: Vec<f64>,
    pub pops: Vec<f64>,
}

impl ChartMotion {
    fn new(axes: &Axes) -> Self {
        Self { tooltip: Default::default(), range: axes.range, weights: axes.weights.clone(), pops: vec![0.; axes.slices.len()] }
    }

    fn follow(&mut self, axes: &Axes, picked: Option<usize>, factor: f64) -> bool {
        let mut moving = false;
        let mut follow = |value: &mut f64, to: f64, tolerance| {
            *value += (to - *value) * factor;
            moving |= (*value - to).abs() > tolerance;
        };
        follow(&mut self.range.lower, axes.range.lower, 0.0001);
        follow(&mut self.range.upper, axes.range.upper, 0.0001);
        for (weight, &to) in self.weights.iter_mut().zip(&axes.weights) {
            follow(weight, to, 0.002);
        }
        for (index, pop) in self.pops.iter_mut().enumerate() {
            follow(pop, f64::from(Some(index) == picked), 0.005);
        }
        moving
    }
}

struct Track {
    axes: Axes,
    view: ChartMotion,
    last: Option<(f64, f64, Shown)>,
    moving: bool,
    waiting: bool,
}

use crate::{controls::charts::PieZoom, layout::{legend::Legend, shapes}};
use loom_motion::{Preset, TimingCurve};

#[derive(Clone)]
struct Face {
    zoom: Option<PieZoom>,
    placeholder: Option<Legend>,
}

struct Transition {
    current: Face,
    leaving: Option<Face>,
    opening: bool,
    start: Option<f64>,
    progress: f64,
    animated: bool,
}

impl Transition {
    fn update(&mut self, face: Face, animated: bool) {
        let reveal = self.current.placeholder.is_some() && face.placeholder.is_none();
        let zoom = self.current.zoom.is_some() != face.zoom.is_some();
        let previous = std::mem::replace(&mut self.current, face);
        self.animated = animated;
        if !animated || self.current.placeholder.is_some() {
            self.leaving = None;
        } else if zoom || reveal {
            self.opening = zoom && !reveal;
            self.leaving = Some(previous);
            self.start = None;
            self.progress = 0.;
        }
    }

    fn advance(&mut self, stage: Stage) -> bool {
        if self.leaving.is_none() { return false; }
        if std::mem::take(&mut self.opening) && !stage.reduces_motion { return true; }
        let time = stage.time - *self.start.get_or_insert(stage.time);
        if stage.reduces_motion || !self.animated || !time.is_finite() || time >= 0.22 {
            self.leaving = None;
        } else {
            self.progress = TimingCurve::new(Preset::EaseOut.control_points()).value(time.max(0.) / 0.22);
        }
        true
    }
}

#[derive(Default)]
pub(crate) struct StepScales {
    transitions: Map<u32, Transition>,
    pub(crate) reduces_motion: bool,
    tracks: Map<u32, Track>,
    pub moving: bool,
}

impl StepScales {
    pub(crate) fn forget(&mut self, element: u32) {
        self.tracks.remove(&element);
        self.transitions.remove(&element);
    }

    pub(crate) fn leaving_placeholder(&self, element: u32) -> Option<(&Legend, f64)> {
        let transition = self.transitions.get(&element)?;
        Some((transition.leaving.as_ref()?.placeholder.as_ref()?, transition.progress))
    }

    pub(super) fn previous(&self, element: u32) -> Option<(Option<&PieZoom>, f64)> {
        let transition = self.transitions.get(&element)?;
        let face = transition.leaving.as_ref()?;
        face.placeholder.is_none().then_some((face.zoom.as_ref(), transition.progress))
    }

    pub(super) fn loading(&self, element: u32) -> bool {
        self.transitions.get(&element).is_some_and(|t| t.current.placeholder.is_some())
    }

    pub(crate) fn update(&mut self, element: u32, values: Values<'_>, props: &[EvaluatedProperty], charts: &Charts) {
        let axes = ChartSource::read(values, props).and_then(|mut s| {
            s.choose(charts, element);
            let (legend, loading) = shapes::placeholder(values, s.options)?;
            let animated = s.option_value("animated")?.map(|v| values.truth(v)).transpose()?.unwrap_or(true);
            let current = Face { zoom: charts.pie_zoom(element).cloned(), placeholder: legend.filter(|_| loading.is_some()) };
            if let Some(t) = self.transitions.get_mut(&element) {
                t.update(current, animated && s.error_message()?.is_none());
            } else {
                self.transitions.insert(element, Transition { current, leaving: None, opening: false, start: None, progress: 0., animated });
            }
            s.target()
        });
        if let Ok(Some(axes)) = axes {
            if let Some(track) = self.tracks.get_mut(&element)
                && track.view.weights.len() == axes.weights.len()
                && track.view.pops.len() == axes.slices.len()
            {
                track.axes = axes;
            } else {
                self.tracks.insert(element, Track { view: ChartMotion::new(&axes), axes, last: None, moving: false, waiting: false });
            }
        } else {
            self.tracks.remove(&element);
        }
    }

    pub(super) fn shown(&self, element: u32) -> Option<Shown> {
        self.tracks.get(&element)?.last.map(|(_, _, axes)| axes)
    }

    pub(crate) fn moving(&self, element: u32) -> bool {
        self.tracks.get(&element).is_some_and(|track| track.moving)
            || self.transitions.get(&element).is_some_and(|t| t.leaving.is_some())
    }

    pub(crate) fn view(&self, element: u32) -> Option<&ChartMotion> {
        Some(&self.tracks.get(&element)?.view)
    }

    pub(crate) fn snap(&mut self, element: u32) {
        if let Some(track) = self.tracks.get_mut(&element) { track.last = None; }
    }

    pub(crate) fn tick(&mut self, tree: &Tree, stage: Stage, charts: &Charts) -> bool {
        let mut changed = false;
        self.moving = false;
        self.reduces_motion = stage.reduces_motion;
        for transition in self.transitions.values_mut() {
            changed |= transition.advance(stage);
            self.moving |= transition.leaving.is_some();
        }
        for (&element, track) in &mut self.tracks {
            let axes = &track.axes;
            track.view.tooltip.take();
            let height =
                (tree.n(element).frame.height - if axes.header { 75. } else { 47. }).max(1.);
            let (left, right) = scales(axes.left, axes.right, height, axes.visible, axes.percent);
            let target = Shown {
                left: left.range(),
                right: right.map(|r| r.range()),
            };
            let frame = tree.n(element).frame;
            let picked = charts.hovered(element).and_then(|[x, y]| {
                if axes.slices.is_empty() { return None; }
                let width = (frame.width - 32.).max(1.);
                let point = loom_charts::Point { x: x - 16., y: y - if axes.header { 40. } else { 12. } };
                let center = loom_charts::Point { x: width * 0.5, y: height * 0.5 };
                loom_charts::hit_pie(point, center, width.min(height) * 0.5, &axes.slices)
            });
            let mut next = target;
            let moved = std::mem::take(&mut track.moving);
            if let Some((h, time, mut shown)) = track.last {
                if axes.animated
                    && !stage.reduces_motion
                    && height == h
                    && stage.time.is_finite()
                    && time.is_finite()
                {
                    let advance = moved && !track.waiting && stage.time > time;
                    track.waiting = (!moved || track.waiting) && stage.time == time;
                    let factor = if advance { 1. - (-18. * (stage.time - time).clamp(0.001, 0.05)).exp() } else { 0. };
                    if advance {
                        shown.advance(target, stage.time - time);
                    }
                    let moving = track.view.follow(axes, picked, factor);
                    track.moving = shown.settle(target, moving);
                    next = shown;
                }
                changed |= Some(next) != track.last.map(|(_, _, v)| v);
            }
            if !track.moving {
                track.waiting = false;
                track.view.range = axes.range;
                track.view.weights.copy_from_slice(&axes.weights);
                for (index, pop) in track.view.pops.iter_mut().enumerate() {
                    *pop = f64::from(Some(index) == picked);
                }
            }
            self.moving |= track.moving;
            changed |= moved || track.moving;
            track.last = Some((height, stage.time, next));
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_sample_bounded_elapsed_time_and_stop_exactly() {
        let mut shown = Shown {
            left: Span::new(0., 10.),
            right: None,
        };
        let target = Shown {
            left: Span::new(30., 31.),
            right: Some(Span::new(0., 60.)),
        };
        shown.advance(target, 1.);
        assert!(shown.settle(target, false));
        assert_eq!(shown.left.lower, 30. * (1. - (-0.9f64).exp()));
        assert_eq!(shown.right, target.right);
        for _ in 0..60 {
            shown.advance(target, 1. / 60.);
            if !shown.settle(target, false) {
                break;
            }
        }
        assert_eq!(shown, target);
        shown.advance(target, 0.);
        assert!(!shown.settle(target, false));
    }
}
