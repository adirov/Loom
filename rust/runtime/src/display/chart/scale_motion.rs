use super::{ChartKind, Charts, ChartSource, ChartStage, Values};
use crate::{
    display::Stage, hashing::Map, layout::tree::Tree, session::EvaluatedProperty, values::Result,
};
use loom_charts::{Span, VerticalScale, align_scales, vertical_scale};

#[derive(Clone, Copy)]
pub(super) struct Axes {
    left: Span,
    right: Option<Span>,
    visible: [bool; 2],
    header: bool,
    animated: bool,
}

impl ChartSource<'_> {
    fn target(&self) -> Result<Option<Axes>> {
        if self.kind != ChartKind::Step {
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
            left,
            right,
            visible,
            header: selection.header,
            animated,
        }))
    }
}

pub(super) fn scales(
    left: Span,
    right: Option<Span>,
    height: f64,
    visible: [bool; 2],
) -> (VerticalScale, Option<VerticalScale>) {
    let left = vertical_scale(left, height, false);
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
    fn advance(&mut self, target: Self, elapsed: f64) -> bool {
        let factor = 1. - (-18. * elapsed.clamp(0.001, 0.05)).exp();
        let mut active = false;
        let mut mix = |from: Span, to: Span| {
            let lower = from.lower + (to.lower - from.lower) * factor;
            let upper = (from.upper + (to.upper - from.upper) * factor).max(lower + 1e-9);
            active |= (lower - to.lower).abs().max((upper - to.upper).abs())
                > (to.upper - to.lower).max(1e-6) * 0.002;
            Span::new(lower, upper)
        };
        self.left = mix(self.left, target.left);
        self.right = target.right.map(|to| mix(self.right.unwrap_or(to), to));
        if !active {
            *self = target
        }
        active
    }
}

struct Track {
    axes: Axes,
    last: Option<(f64, f64, Shown)>,
}

#[derive(Default)]
pub(crate) struct StepScales {
    tracks: Map<u32, Track>,
    pub moving: bool,
}

impl StepScales {
    pub(crate) fn forget(&mut self, element: u32) {
        self.tracks.remove(&element);
    }
    pub(crate) fn update(&mut self, element: u32, values: Values<'_>, props: &[EvaluatedProperty], charts: &Charts) {
        let axes = ChartSource::read(values, props).and_then(|mut s| {
            s.choose(charts, element);
            s.target()
        });
        if let Ok(Some(axes)) = axes {
            self.tracks
                .entry(element)
                .or_insert(Track { axes, last: None })
                .axes = axes;
        } else {
            self.forget(element)
        }
    }

    pub(super) fn shown(&self, element: u32) -> Option<Shown> {
        self.tracks.get(&element)?.last.map(|(_, _, axes)| axes)
    }

    pub(crate) fn tick(&mut self, tree: &Tree, stage: Stage) -> bool {
        let mut changed = false;
        self.moving = false;
        for (&element, track) in &mut self.tracks {
            let axes = track.axes;
            let height =
                (tree.n(element).frame.height - if axes.header { 75. } else { 47. }).max(1.);
            let (left, right) = scales(axes.left, axes.right, height, axes.visible);
            let target = Shown {
                left: left.range(),
                right: right.map(|r| r.range()),
            };
            let mut next = target;
            if let Some((h, time, mut shown)) = track.last {
                if axes.animated
                    && !stage.reduces_motion
                    && height == h
                    && shown != target
                    && stage.time.is_finite()
                    && time.is_finite()
                {
                    self.moving |= shown.advance(target, stage.time - time);
                    next = shown;
                }
                changed |= Some(next) != track.last.map(|(_, _, v)| v);
            }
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
        assert!(shown.advance(target, 1.));
        assert_eq!(shown.left.lower, 30. * (1. - (-0.9f64).exp()));
        assert_eq!(shown.right, target.right);
        for _ in 0..60 {
            if !shown.advance(target, 1. / 60.) {
                break;
            }
        }
        assert_eq!(shown, target);
        assert!(!shown.advance(target, 0.));
    }
}
