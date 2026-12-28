use super::{
    Point,
    batch::{Change, Target},
    seek::{Drag, Finish, Release, ScrubState, Scrubber, Track, VerticalTrack},
    swift_max, swift_min,
    widgets::{Control, Release as ToggleRelease, Slider, ToggleDrag},
};
use crate::{
    identity::InstanceId,
    layout::box_model::Insets,
    model::{Frame, Value},
    session::{EvaluatedProperty, Session},
    values::Result,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Start,
    Move,
    Hover,
    End,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Move => "move",
            Self::Hover => "hover",
            Self::End => "end",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SliderInput {
    pub instance: u32,
    pub slider: Slider,
    pub track: Track,
    pub current: f64,
    pub origin: Option<f64>,
    pub size: Point,
    pub content: Frame,
    pub scrubber: Scrubber,
}

pub(crate) fn current(session: &Session<'_>, props: &[EvaluatedProperty]) -> f64 {
    let read = |key| props.iter().find(|p| p.key == key);
    let value = read(37)
        .and_then(|p| p.binding)
        .and_then(|slot| session.state().get(slot.0 as usize).copied())
        .or_else(|| read(30).map(|p| p.value));
    value
        .and_then(|v| session.values().double(v))
        .unwrap_or_default()
}

impl SliderInput {
    pub(super) fn read(
        session: &Session<'_>,
        instance: u32,
        props: &[EvaluatedProperty],
        target: &Target,
        frame: Frame,
        padding: Insets,
    ) -> Result<Self> {
        let values = session.values();
        let read = |key| props.iter().find(|p| p.key == key);
        let number = |key| {
            read(key)
                .and_then(|p| values.double(p.value))
                .filter(|v| !v.is_nan())
        };
        let slider = Slider {
            min: number(31).unwrap_or(0.),
            max: number(32).unwrap_or(1.),
            step: number(128),
        };
        let content = Frame {
            x: padding.leading,
            y: padding.top,
            width: (frame.width - padding.horizontal()).max(0.),
            height: (frame.height - padding.vertical()).max(0.),
        };
        let track = if target.control.vertical {
            Track::Vertical(VerticalTrack::new(content))
        } else if number(119).is_some() {
            let mut live = true;
            let mut control_width = false;
            let linear = read(169).map_or(Value::Null, |p| p.value);
            if let Value::Record(id) = linear {
                let (keys, fields) = values.record(id)?;
                for (&key, &field) in keys.iter().zip(fields) {
                    match values.string(key)? {
                        "live" => live = values.truth(field)?,
                        "scrubUsesControlWidth" => control_width = values.truth(field)?,
                        _ => (),
                    }
                }
            }
            Track::Seek {
                linear: (linear != Value::Null).then_some(content),
                control_width,
                live,
            }
        } else if let Some(diameter) = number(202) {
            Track::Knob { diameter }
        } else {
            Track::Plain
        };
        let mut size = Point {
            x: frame.width,
            y: frame.height,
        };
        if matches!(
            track,
            Track::Plain | Track::Knob { .. } | Track::Seek { linear: None, .. }
        ) {
            size.x = content.width;
        }
        let item = &session.instances()[instance as usize];
        let scrubber = Scrubber {
            id: item.identity,
            action: read(171).and_then(|p| p.action),
            disabled: target.control.disabled,
            busy: target.control.busy,
            ..Default::default()
        };
        Ok(Self {
            instance,
            slider,
            track,
            current: current(session, props),
            origin: number(203),
            size,
            content,
            scrubber,
        })
    }

    pub fn find(sliders: &mut [Self], instance: u32) -> Option<&mut Self> {
        let index = sliders
            .binary_search_by_key(&instance, |s| s.instance)
            .ok()?;
        sliders.get_mut(index)
    }

    fn local(self, mut p: Point) -> Point {
        if matches!(
            self.track,
            Track::Plain | Track::Knob { .. } | Track::Seek { linear: None, .. }
        ) {
            p.x -= self.content.x;
        }
        p
    }

    pub(super) fn hover_value(self, point: Point) -> f64 {
        let p = self.local(point);
        if let Track::Seek {
            control_width: true,
            ..
        } = self.track
        {
            let f = if self.size.x > 0. {
                swift_max(0., swift_min(1., p.x / self.size.x))
            } else {
                0.
            };
            self.slider.min + f * (self.slider.max - self.slider.min)
        } else {
            self.value(p)
        }
    }

    fn value(self, local: Point) -> f64 {
        self.slider.min
            + self.track.fraction(local, self.size) * (self.slider.max - self.slider.min)
    }

    fn set(&mut self, value: f64, out: &mut Vec<Change>) {
        self.current = value;
        out.push(Change::Slider {
            instance: self.instance,
            value,
        });
    }

    fn report(self, phase: Phase, value: Option<f64>, out: &mut Vec<Change>) {
        if let Some(action) = self.scrubber.action {
            out.push(Change::Scrub {
                instance: self.instance,
                action,
                phase,
                value,
            });
        }
    }

    fn preview(self, fraction: f64, value: Option<f64>, out: &mut Vec<Change>) {
        out.push(Change::Preview {
            instance: self.instance,
            fraction: Some(fraction),
        });
        self.report(Phase::Move, value, out);
    }

    pub(super) fn is_vertical(&self) -> bool {
        matches!(self.track, Track::Vertical(_))
    }

    pub(super) fn nudge(&mut self, points: f64, out: &mut Vec<Change>) {
        if let Track::Vertical(track) = self.track
            && !self.scrubber.disabled
            && let Some(value) = track.nudged(self.current, points, self.slider)
        {
            self.set(value, out);
        }
    }

    fn vertical_knob(self, track: VerticalTrack, p: Point, scale: f64) -> bool {
        let span = self.slider.max - self.slider.min;
        let f = if span > 0. {
            swift_max(0., swift_min(1., (self.current - self.slider.min) / span))
        } else {
            0.
        };
        let scale = swift_max(1., scale);
        let side = self.content.width;
        let x = ((self.content.x + side / 2. - side / 2.) * scale).floor() / scale;
        let y = ((track.top - side / 2. + (1. - f) * track.length) * scale).round() / scale;
        track.length > 0. && p.x >= x && p.x < x + side && p.y >= y && p.y < y + side
    }

    pub fn press(
        &mut self,
        point: Point,
        clicks: u32,
        scale: f64,
        scrub: &mut ScrubState,
        out: &mut Vec<Change>,
    ) -> Option<Slide> {
        let element = self.scrubber;
        if element.disabled || element.busy {
            return None;
        }
        if let Some(value) = self.track.reset(clicks, false, self.slider, self.origin) {
            self.set(value, out);
            return None;
        }
        scrub.clear_active();
        let local = self.local(point);
        let mut grab = None;
        if matches!(self.track, Track::Knob { .. } | Track::Seek { .. })
            && scrub.start(element).is_some()
        {
            self.report(Phase::Start, None, out);
        }
        match self.track {
            Track::Vertical(track) => {
                grab = self.vertical_knob(track, point, scale).then_some(point.y)
            }
            Track::Seek { live: false, .. } => {
                self.preview(self.track.fraction(local, self.size), None, out)
            }
            Track::Seek { live: true, .. } => (),
            _ => self.drag(local, scrub, out),
        }
        Some(Slide {
            id: element.id,
            grab,
            previewed: matches!(self.track, Track::Seek { live: false, .. }),
        })
    }

    fn drag(&mut self, local: Point, scrub: &mut ScrubState, out: &mut Vec<Change>) {
        let fraction = self.track.fraction(local, self.size);
        let (step, hover) = self.track.drag(
            self.slider,
            self.scrubber.disabled,
            fraction,
            local.x,
            self.size.x,
        );
        if let Some(value) = hover
            && let Some(hover) = scrub.update_hover(self.scrubber, value)
        {
            self.report(Phase::Hover, hover.value, out);
        }
        match step {
            Drag::None => (),
            Drag::Preview { fraction, value } => self.preview(fraction, Some(value), out),
            Drag::Live(value) | Drag::Knob(value) | Drag::Step(value) => self.set(value, out),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Slide {
    id: InstanceId,
    grab: Option<f64>,
    previewed: bool,
}

impl Slide {
    pub fn moved(
        &mut self,
        slider: &mut SliderInput,
        point: Point,
        scrub: &mut ScrubState,
        out: &mut Vec<Change>,
    ) {
        let e = slider.scrubber;
        if e.id != self.id || e.disabled || e.busy || e.detached {
            return;
        }
        if slider.is_vertical() {
            if let Some(last) = self.grab.as_mut() {
                slider.nudge(std::mem::replace(last, point.y) - point.y, out);
            }
        } else {
            self.previewed |= matches!(slider.track, Track::Seek { live: false, .. });
            slider.drag(slider.local(point), scrub, out);
        }
    }

    pub fn finish(
        self,
        slider: &mut SliderInput,
        point: Option<Point>,
        scrub: &mut ScrubState,
        out: &mut Vec<Change>,
    ) {
        let e = slider.scrubber;
        if self.previewed || matches!(slider.track, Track::Seek { live: false, .. }) {
            out.push(Change::Preview {
                instance: slider.instance,
                fraction: None,
            });
        }
        if e.id != self.id {
            scrub.clear_active();
            return;
        }
        let Some(point) = point else {
            if scrub.cancel(|id| (id == e.id).then_some(e)).is_some() {
                slider.report(Phase::End, None, out);
            }
            return;
        };
        match scrub.finish(Some(e), |id| (id == e.id).then_some(e)) {
            Finish::None => return,
            Finish::EndOnly(..) => return slider.report(Phase::End, None, out),
            Finish::Finish => (),
        }
        let local = slider.local(point);
        match slider.track.release() {
            Release::Knob => {
                slider.drag(local, scrub, out);
                slider.report(Phase::End, None, out);
            }
            Release::Track { trailing_move } => {
                slider.report(Phase::End, None, out);
                slider.set(slider.value(local), out);
                if trailing_move {
                    slider.report(Phase::Move, None, out);
                }
            }
            Release::Vertical => {
                if self.grab.is_some()
                    || !(local.x >= 0.
                        && local.x < slider.size.x
                        && local.y >= 0.
                        && local.y < slider.size.y)
                {
                    return;
                }
                if let Track::Vertical(t) = slider.track
                    && let Some(value) = t.clicked(local.y, slider.slider).or_else(|| {
                        slider
                            .slider
                            .value(slider.value(local), slider.current, false)
                    })
                {
                    slider.set(value, out);
                }
            }
            Release::None => (),
        }
    }
}

#[derive(Default)]
pub(super) enum Tracking {
    #[default]
    None,
    Switch(ToggleDrag, u32),
    Slider(Slide),
    Color,
    Titles(Box<super::segments::Segments>),
    Steps,
    Bar(Option<f64>, Point),
}

impl Tracking {
    pub fn toggle(&mut self, target: Target, point: Point, out: &mut Vec<Change>) {
        let Self::Switch(drag, toggle) = self else { return };
        let (instance, size) = (*toggle, target.switch);
        let unit = swift_max(0., swift_min(size.x / 44., size.y / 24.));
        if drag.move_to(point, unit, target.control.mirrored) {
            out.push(Change::SwitchPreview {
                instance,
                side: drag.side,
                offset: drag.offset,
            });
        }
    }

    pub fn release_toggle(
        &self,
        instance: u32,
        pressed: Control,
        target: Target,
        size: Point,
        out: &mut Vec<Change>,
    ) -> bool {
        let Self::Switch(drag, toggle) = self else {
            return false;
        };
        match drag.release(
            pressed,
            instance == *toggle && target.control.disabled,
            None,
            target.toggled,
            true,
            true,
        ) {
            ToggleRelease::Click => false,
            ToggleRelease::Ignore => true,
            ToggleRelease::Turn(side) => {
                out.push(Change::Turn {
                    instance,
                    toggle: *toggle,
                    side,
                    local: Point {
                        x: size.x / 2.,
                        y: size.y / 2.,
                    },
                });
                true
            }
        }
    }
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
mod tests;
