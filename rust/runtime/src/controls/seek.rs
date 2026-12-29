use super::{Point, swift_max, swift_min, widgets::Slider};
use crate::{
    identity::InstanceId,
    model::{ActionId, Frame},
};

fn unit(value: f64) -> f64 {
    swift_max(0., swift_min(1., value))
}

#[derive(Clone, Copy, Debug)]
pub struct VerticalTrack {
    pub top: f64,
    pub length: f64,
}
impl VerticalTrack {
    pub fn new(content: Frame) -> Self {
        Self {
            top: content.y + content.width / 2.,
            length: swift_max(0., content.height - content.width),
        }
    }
    pub fn fraction(self, y: f64, height: f64) -> f64 {
        if self.length > 0. {
            (self.top + self.length - y) / self.length
        } else {
            1. - y / swift_max(1., height)
        }
    }
    pub fn clicked(self, y: f64, slider: Slider) -> Option<f64> {
        if self.length <= 0. {
            return None;
        }
        let span = slider.max - slider.min;
        let mut from_top = (y - self.top) / self.length;
        if let Some(step) = slider.step.filter(|s| *s > 0. && span > 0.) {
            let step = step / span;
            from_top = (from_top / step).round() * step;
        }
        Some(slider.min + unit(1. - from_top) * span)
    }
    pub fn nudged(self, current: f64, points: f64, slider: Slider) -> Option<f64> {
        let span = slider.max - slider.min;
        if !(span > 0. && self.length > 0. && points != 0.) {
            return None;
        }
        let next = slider.min + unit((current - slider.min) / span + points / self.length) * span;
        (next != current).then_some(next)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Track {
    Plain,
    Knob {
        diameter: f64,
    },
    Vertical(VerticalTrack),
    Seek {
        linear: Option<Frame>,
        control_width: bool,
        live: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    None,
    Live(f64),
    Preview { fraction: f64, value: f64 },
    Knob(f64),
    Step(f64),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Release {
    None,
    Knob,
    Track { trailing_move: bool },
    Vertical,
}
impl Track {
    pub fn reset(
        self,
        clicks: u32,
        disabled: bool,
        slider: Slider,
        origin: Option<f64>,
    ) -> Option<f64> {
        (clicks == 2 && !disabled && matches!(self, Self::Knob { .. }))
            .then_some(origin.unwrap_or(slider.min))
    }
    pub fn fraction(self, point: Point, size: Point) -> f64 {
        unit(match self {
            Self::Vertical(track) => track.fraction(point.y, size.y),
            Self::Seek {
                linear: Some(content),
                ..
            } => {
                if content.width > 0. {
                    swift_max(point.x - content.x, 0.) / content.width
                } else {
                    0.
                }
            }
            _ => {
                let inset = if let Self::Knob { diameter } = self {
                    diameter / 2.
                } else {
                    0.
                };
                (point.x - inset) / swift_max(1., size.x - 2. * inset)
            }
        })
    }
    pub fn release(self) -> Release {
        match self {
            Self::Plain => Release::None,
            Self::Knob { .. } => Release::Knob,
            Self::Vertical(_) => Release::Vertical,
            Self::Seek { linear, .. } => Release::Track {
                trailing_move: linear.is_some(),
            },
        }
    }
    pub fn drag(
        self,
        slider: Slider,
        disabled: bool,
        fraction: f64,
        x: f64,
        width: f64,
    ) -> (Drag, Option<f64>) {
        if disabled {
            return (Drag::None, None);
        }
        let value = |fraction: f64| slider.min + fraction * (slider.max - slider.min);
        let target = value(fraction);
        match self {
            Self::Knob { .. } => (Drag::Knob(target), None),
            Self::Seek {
                live,
                control_width,
                ..
            } => {
                let shown = if control_width {
                    value(if width > 0. { unit(x / width) } else { 0. })
                } else {
                    target
                };
                (
                    if live {
                        Drag::Live(target)
                    } else {
                        Drag::Preview {
                            fraction,
                            value: shown,
                        }
                    },
                    Some(shown),
                )
            }
            _ => (Drag::Step(target), None),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scrubber {
    pub id: InstanceId,
    pub row: Option<u64>,
    pub action: Option<ActionId>,
    pub disabled: bool,
    pub busy: bool,
    pub detached: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finish {
    None,
    EndOnly(InstanceId, ActionId),
    Finish,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hover {
    pub id: InstanceId,
    pub action: ActionId,
    pub value: Option<f64>,
}
#[derive(Default)]
pub struct ScrubState {
    active: Option<(InstanceId, ActionId, Option<u64>)>,
    hover: Option<(InstanceId, f64)>,
}
impl ScrubState {
    pub(super) fn has_hover(&self) -> bool {
        self.hover.is_some()
    }

    pub fn start(&mut self, element: Scrubber) -> Option<ActionId> {
        let action = element.action.filter(|_| !element.disabled)?;
        self.active = Some((element.id, action, element.row));
        Some(action)
    }
    pub fn clear_active(&mut self) {
        self.active = None;
    }
    pub fn cancel(
        &mut self,
        resolve: impl FnOnce(InstanceId) -> Option<Scrubber>,
    ) -> Option<(InstanceId, ActionId)> {
        let (id, action, _) = self.active.take()?;
        let target = resolve(id)?;
        (!target.disabled && target.action == Some(action)).then_some((id, action))
    }
    pub fn finish(
        &mut self,
        element: Option<Scrubber>,
        resolve: impl FnOnce(InstanceId) -> Option<Scrubber>,
    ) -> Finish {
        if let Some((id, action, row)) = self.active.take()
            && let Some(target) = resolve(id)
            && (target.disabled || target.busy)
        {
            if self.hover.is_some_and(|h| h.0 == id) {
                self.hover = None;
            }
            if target.action == Some(action) && !target.detached && target.row == row {
                return Finish::EndOnly(id, action);
            }
            return Finish::None;
        }
        if element.is_some_and(|e| !e.disabled && !e.busy && !e.detached) {
            Finish::Finish
        } else {
            Finish::None
        }
    }
    pub fn move_hover(
        &mut self,
        next: Option<Scrubber>,
        value: Option<f64>,
        resolve: impl FnOnce(InstanceId) -> Option<Scrubber>,
        mut emit: impl FnMut(Hover),
    ) {
        if let Some((id, _)) = self.hover
            && next
                .zip(value)
                .is_none_or(|(e, _)| e.id != id || e.disabled || e.action.is_none())
        {
            self.hover = None;
            if let Some(action) = resolve(id).and_then(|e| e.action) {
                emit(Hover {
                    id,
                    action,
                    value: None,
                });
            }
        }
        if let Some((e, value)) = next.zip(value)
            && !e.disabled
            && let Some(action) = e.action
            && self.hover != Some((e.id, value))
        {
            self.hover = Some((e.id, value));
            emit(Hover {
                id: e.id,
                action,
                value: Some(value),
            });
        }
    }
    pub fn update_hover(&mut self, element: Scrubber, value: f64) -> Option<Hover> {
        let (id, old) = self.hover?;
        if id != element.id || old == value || element.disabled {
            return None;
        }
        let action = element.action?;
        self.hover = Some((id, value));
        Some(Hover {
            id,
            action,
            value: Some(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slider() -> Slider {
        Slider {
            min: 0.,
            max: 100.,
            step: Some(30.),
        }
    }
    fn seek(live: bool) -> Track {
        Track::Seek {
            linear: Some(Frame {
                x: 8.,
                y: 0.,
                width: 200.,
                height: 80.,
            }),
            control_width: true,
            live,
        }
    }
    fn element(id: u32) -> Scrubber {
        Scrubber {
            id: InstanceId(id as u64),
            action: Some(ActionId(id)),
            row: Some(1),
            ..Default::default()
        }
    }
    #[test]
    fn vertical_click_and_nudge() {
        let track = VerticalTrack::new(Frame {
            x: 6.,
            y: 11.,
            width: 18.,
            height: 78.,
        });
        assert_eq!((track.top, track.length), (20., 60.));
        let s = Slider {
            step: Some(40.),
            ..slider()
        };
        assert_eq!(track.nudged(50., 0., s), None);
        for (delta, value) in [(15., 75.), (999., 100.), (-999., 0.)] {
            assert_eq!(track.nudged(50., delta, s), Some(value));
        }
        assert_eq!(track.nudged(100., 15., s), None);
        for (y, step, value) in [
            (20., Some(40.), 100.),
            (64., Some(40.), 20.),
            (200., Some(10.), 0.),
            (35., None, 75.),
        ] {
            assert!((track.clicked(y, Slider { step, ..s }).unwrap() - value).abs() < 1e-9);
        }
        assert_eq!(track.fraction(35., 100.), 0.75);
        let collapsed = VerticalTrack::new(Frame {
            x: 0.,
            y: 0.,
            width: 20.,
            height: 10.,
        });
        assert_eq!(collapsed.length, 0.);
        assert_eq!(collapsed.nudged(50., 5., s), None);
        assert_eq!(collapsed.clicked(5., s), None);
        assert_eq!(collapsed.fraction(2.5, 10.), 0.75);
    }
    #[test]
    fn step_follows_current_value_and_includes_maximum() {
        let s = slider();
        assert_eq!(s.increment(), 30.);
        assert_eq!(s.adjust(90., 1), Some(100.));
        assert_eq!(s.adjust(100., 1), None);
        assert_eq!(s.adjust(100., -1), Some(70.));
        assert_eq!(s.value(100., 70., false), Some(100.));
        assert_eq!(s.value(44., 0., false), Some(30.));
        assert_eq!(s.value(46., 0., false), Some(60.));
        for n in [f64::NAN, f64::INFINITY] {
            assert_eq!(s.value(n, 0., false), None);
        }
        for step in [Some(0.), Some(-10.), None] {
            assert_eq!(Slider { step, ..s }.increment(), 5.);
        }
        let s = Slider {
            min: 0.,
            max: 1.,
            step: Some(0.1),
        };
        for (from, by, to) in [(0.55, 1, 0.65), (0.65, -1, 0.55), (0.5, 1, 0.6)] {
            assert!((s.adjust(from, by).unwrap() - to).abs() < 1e-12);
        }
        assert_eq!(s.adjust(0.9, 1), Some(1.));
        assert_eq!(s.adjust(1., 1), None);
        let knob = Track::Knob { diameter: 16. };
        assert_eq!(knob.reset(2, false, s, Some(0.5)), Some(0.5));
        assert_eq!(knob.reset(1, false, s, Some(0.5)), None);
        assert_eq!(knob.reset(2, true, s, Some(0.5)), None);
        assert_eq!(seek(false).reset(2, false, s, Some(0.5)), None);
        assert_eq!(knob.reset(2, false, s, None), Some(0.));
    }
    #[test]
    fn seek_classification_drag_and_release() {
        let knob = Track::Knob { diameter: 16. };
        let vertical = Track::Vertical(VerticalTrack {
            top: 10.,
            length: 60.,
        });
        let track = Track::Seek {
            linear: None,
            control_width: false,
            live: true,
        };
        let s = slider();
        assert_eq!(Track::Plain.release(), Release::None);
        assert_eq!(knob.release(), Release::Knob);
        assert_eq!(
            track.release(),
            Release::Track {
                trailing_move: false
            }
        );
        for live in [true, false] {
            assert_eq!(
                seek(live).release(),
                Release::Track {
                    trailing_move: true
                }
            );
        }
        assert_eq!(vertical.release(), Release::Vertical);
        assert_eq!(
            seek(false).drag(s, false, 47.25 / 200., 55.25, 216.).1,
            Some(55.25 / 216. * 100.)
        );
        assert_eq!(
            track.drag(s, false, 47.25 / 200., 55.25, 216.).1,
            Some(47.25 / 200. * 100.)
        );
        assert_eq!(seek(false).drag(s, false, 0.5, 10., 0.).1, Some(0.));
        assert_eq!(Track::Plain.drag(s, false, 0.5, 0., 0.).0, Drag::Step(50.));
        assert_eq!(knob.drag(s, false, 0.5, 0., 0.).0, Drag::Knob(50.));
        assert_eq!(
            seek(false).drag(s, false, 0.25, 30., 100.).0,
            Drag::Preview {
                fraction: 0.25,
                value: 30.
            }
        );
        assert_eq!(
            seek(true).drag(s, false, 0.25, 25., 100.).0,
            Drag::Live(25.)
        );
        assert_eq!(seek(false).drag(s, true, 0.25, 25., 100.).0, Drag::None);
        for (t, x) in [(Track::Plain, 54.), (knob, 58.), (seek(false), 58.)] {
            assert_eq!(
                t.fraction(Point { x, y: 0. }, Point { x: 216., y: 80. }),
                0.25
            );
        }
        assert_eq!(
            vertical.fraction(Point { x: 12., y: 20. }, Point { x: 20., y: 80. }),
            50. / 60.
        );
    }
    #[test]
    fn scrub_hover_uses_control_width() {
        for live in [false, true] {
            let mut state = ScrubState::default();
            let a = element(1);
            state.move_hover(Some(a), Some(0.), |_| None, |_| {});
            let (step, hover) = seek(live).drag(slider(), false, 0.2, 25., 100.);
            assert_eq!(
                state.update_hover(a, hover.unwrap()).unwrap().value,
                Some(25.)
            );
            assert_eq!(
                step,
                if live {
                    Drag::Live(20.)
                } else {
                    Drag::Preview {
                        fraction: 0.2,
                        value: 25.,
                    }
                }
            );
            assert_eq!(state.update_hover(a, 25.), None);
        }
    }
    #[test]
    fn scrub_handles_disable_busy_detach_and_cancel() {
        let (a, b) = (element(1), element(2));
        let mut state = ScrubState::default();
        assert_eq!(state.start(Scrubber::default()), None);
        assert_eq!(state.start(a), a.action);
        let mut events = Vec::new();
        state.move_hover(Some(a), Some(0.25), |_| None, |h| events.push(h));
        assert_eq!(events[0].value, Some(0.25));
        state.move_hover(Some(a), Some(0.25), |_| None, |_| panic!());
        assert_eq!(state.update_hover(a, 0.5).unwrap().value, Some(0.5));
        assert_eq!(state.update_hover(a, 0.5), None);
        assert_eq!(state.update_hover(b, 0.5), None);
        events.clear();
        state.move_hover(Some(b), Some(0.75), |_| Some(a), |h| events.push(h));
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].id, events[0].value), (a.id, None));
        assert_eq!((events[1].id, events[1].value), (b.id, Some(0.75)));
        events.clear();
        state.move_hover(
            None,
            None,
            |_| {
                Some(Scrubber {
                    disabled: true,
                    ..b
                })
            },
            |h| events.push(h),
        );
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].id, events[0].value), (b.id, None));
        assert!(state.hover.is_none());
        state.move_hover(Some(a), Some(0.4), |_| None, |_| {});
        assert_eq!(state.finish(Some(a), |_| Some(a)), Finish::Finish);
        let end = Finish::EndOnly(a.id, a.action.unwrap());
        for (target, expected) in [
            (
                Scrubber {
                    disabled: true,
                    ..a
                },
                end,
            ),
            (Scrubber { busy: true, ..a }, end),
            (
                Scrubber {
                    busy: true,
                    detached: true,
                    ..a
                },
                Finish::None,
            ),
            (
                Scrubber {
                    busy: true,
                    row: Some(2),
                    ..a
                },
                Finish::None,
            ),
        ] {
            state.start(a);
            assert_eq!(
                state.finish((!target.disabled).then_some(target), |_| Some(target)),
                expected
            );
            assert!(state.hover.is_none());
        }
        state.start(a);
        assert_eq!(state.cancel(|_| Some(a)), Some((a.id, ActionId(1))));
        assert_eq!(state.cancel(|_| Some(a)), None);
        state.start(a);
        assert_eq!(
            state.cancel(|_| Some(Scrubber {
                disabled: true,
                ..a
            })),
            None
        );
    }

    #[test]
    fn move_hover_clears_stale_hover_when_disabled_or_missing_value() {
        let mut state = ScrubState::default();
        let a = element(1);
        state.move_hover(Some(a), Some(0.25), |_| Some(a), |_| {});

        let mut events = Vec::new();
        let disabled_a = Scrubber { disabled: true, ..a };
        state.move_hover(Some(disabled_a), Some(0.25), |_| Some(a), |h| events.push(h));
        assert_eq!(
            events,
            [Hover {
                id: a.id,
                action: a.action.unwrap(),
                value: None,
            }]
        );

        events.clear();
        state.move_hover(Some(a), Some(0.25), |_| Some(a), |h| events.push(h));
        assert_eq!(
            events,
            [Hover {
                id: a.id,
                action: a.action.unwrap(),
                value: Some(0.25),
            }]
        );

        events.clear();
        state.move_hover(Some(a), None, |_| Some(a), |h| events.push(h));
        assert_eq!(
            events,
            [Hover {
                id: a.id,
                action: a.action.unwrap(),
                value: None,
            }]
        );
    }

}
