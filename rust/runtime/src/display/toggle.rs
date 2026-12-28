use super::scene::Pen;
use super::{Ink, Paint, Rgba, Shell, Step, Theme, ThumbGlass, ThumbLens};
use crate::controls::step_slider::LensPose;
use crate::controls::widgets::ToggleDrag;
use crate::layout::style::Input;
use crate::model::Frame;
use loom_glass::spring::{Spring, SpringValue};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Toggle {
    pub on: bool,
    pub disabled: bool,
    off_tint: Ink,
    disabled_tint: Ink,
}

impl Default for Toggle {
    fn default() -> Self {
        Self {
            on: false,
            disabled: false,
            off_tint: Ink::NONE,
            disabled_tint: Ink::NONE,
        }
    }
}

impl Toggle {
    pub(super) fn apply(&mut self, theme: &mut Theme, key: u16, value: Input<'_>) {
        let tint = |theme: &mut Theme| value.text().map_or(Ink::NONE, |v| theme.ink(v, false));
        match key {
            30 | 37 => self.on = value.double().is_some_and(|n| !n.is_nan() && n != 0.),
            58 => self.disabled = value.truthy(),
            154 => self.off_tint = tint(theme),
            155 => self.disabled_tint = tint(theme),
            _ => {}
        }
    }

    pub(super) fn draw(
        self,
        bounds: Frame,
        shown: Shown,
        paint: &Paint,
        theme: &Theme,
        pen: &mut Pen<'_>,
    ) {
        let Shown { place, lift, offset, glass, source } = shown;
        let unit = unit(bounds);
        if unit == 0. {
            return;
        }
        let shell = |x, y, width, height| Shell {
            frame: Frame {
                x,
                y,
                width,
                height,
            },
            radii: [height / 2.; 4],
            smooth: false,
        };
        let x = bounds.x + bounds.width / 2. - 22. * unit;
        let y = bounds.y + bounds.height / 2. - 10. * unit;
        let track = shell(x, y, 44. * unit, 20. * unit);
        let off = theme.color_or(self.off_tint, "toggleOff", "track");
        let on = track_ink(theme.color(paint.tint, "accent"));
        let (background, thumb) = source.map(|(id, time)| pen.switch_tracks(id, time, unit, off, on)).unwrap_or_default();
        let color = if self.disabled {
            theme.color_or(self.disabled_tint, "disabledTrack", "track")
        } else {
            if let Some(plan) = background { pen.play(plan, [0.; 2]); }
            let t = place.clamp(0., 1.);
            std::array::from_fn(|i| off[i] + (on[i] - off[i]) * t)
        };
        pen.put(Step::Fill {
            shell: track,
            color,
        });
        let knob = shell(
            x + (2. + 14. * place - 7. * lift) * unit + offset,
            y + (2. - 4. * lift) * unit,
            (26. + 14. * lift) * unit,
            (16. + 8. * lift) * unit,
        );
        let alpha = if self.disabled { 0.6 } else { 1. };
        if let Some(glass) = glass {
            let frame = Frame {
                x: glass.frame.x + knob.frame.x + knob.frame.width / 2.,
                y: glass.frame.y + knob.frame.y + knob.frame.height / 2.,
                ..glass.frame
            };
            pen.raise_switch(ThumbGlass { frame, ..glass });
        }
        pen.put(Step::Shadow {
            shell: knob,
            offset: [0., 0.5],
            radius: 0.5,
            color: [0., 0., 0., 0.12 * alpha],
        });
        if let Some(plan) = thumb { pen.play(plan, [0.; 2]); }
        pen.put(Step::Fill {
            shell: knob,
            color: [1., 1., 1., alpha],
        });
    }
}

pub(super) fn unit(bounds: Frame) -> f64 {
    (bounds.width / 44.).min(bounds.height / 24.).max(0.)
}

fn lens_pose(lifted: bool, unit: f64) -> LensPose {
    let thumb = |lift: f64| {
        let (width, height) = ((26. + 14. * lift) * unit, (16. + 8. * lift) * unit);
        Frame { x: -width / 2., y: -height / 2., width, height }
    };
    LensPose { start: thumb(0.), frame: thumb(f64::from(u8::from(lifted))), lifted }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shown {
    pub source: Option<(crate::identity::InstanceId, f64)>,
    pub place: f64,
    pub lift: f64,
    pub offset: f64,
    pub glass: Option<ThumbGlass>,
}

fn track_ink(color: Rgba) -> Rgba {
    let [r, g, b, alpha] = color;
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.8 && high > 0. && (high - low) / high < 0.1 {
        [138. / 255., 138. / 255., 138. / 255., alpha]
    } else {
        color
    }
}

pub(super) struct Position {
    spring: SpringValue,
    lift: Eased,
    pull: Eased,
    lens: Option<Box<ThumbLens>>,
    pub native: Option<(bool, bool, bool, f64)>,
    pub cancelled: bool,
    pub drawn: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Eased {
    target: f64,
    start: Option<(f64, f64)>,
}

impl Eased {
    fn value(&self, time: f64) -> f64 {
        let Some((from, since)) = self.start else { return self.target };
        let phase = ((time - since) / ToggleDrag::LIFT).clamp(0., 1.);
        from + (self.target - from) * loom_animation_clock::bezier(0.42, 0.0, 0.58, 1.0, phase)
    }

    fn aim(&mut self, target: f64, eased: bool, time: f64) -> f64 {
        if self.start.is_some_and(|start| time - start.1 >= ToggleDrag::LIFT) {
            self.start = None;
        }
        if target != self.target {
            self.start = eased.then(|| (self.value(time), time));
        }
        self.target = target;
        self.value(time)
    }
}

impl Position {
    pub fn new(on: bool) -> Self {
        Self {
            spring: SpringValue::new(f64::from(on), Spring::DROP),
            lift: Eased::default(),
            pull: Eased::default(),
            lens: None,
            native: None,
            cancelled: false,
            drawn: true,
        }
    }

    pub fn hold(&mut self, held: bool, offset: f64, now: Option<f64>) -> (f64, f64, bool) {
        let Some(time) = now else {
            (self.lift, self.pull) = (Eased::default(), Eased { target: offset, start: None });
            return (0., offset, false);
        };
        let lift = self.lift.aim(f64::from(held), true, time);
        let pull = self.pull.aim(offset, !held, time);
        (lift, pull, self.lift.start.is_some() || self.pull.start.is_some())
    }

    pub fn glass(&mut self, held: bool, unit: f64, now: Option<f64>) -> (Option<ThumbGlass>, bool) {
        let Some(time) = now else {
            self.lens = None;
            return (None, false);
        };
        if held && self.lens.is_none() {
            self.lens = Some(Box::default());
        }
        if let Some(lens) = self.lens.as_mut() {
            lens.aim_fading(lens_pose(held, unit), true, "easeInOut", time);
            if let Some(glass) = lens.look(time) {
                return (Some(glass), lens.moves);
            }
            self.lens = None;
        }
        (None, false)
    }

    pub fn tracks(&self, time: f64, unit: f64, off: Rgba, on: Rgba) -> (Option<super::Loop>, Option<super::Loop>) {
        let mut track = super::finite::Tracks::default();
        let mut thumb = super::finite::Tracks::default();
        let spring = self.spring;
        let start = spring.start_time;
        let moving = spring.end_age.is_finite() && time < start + spring.end_age;
        if moving && off != on {
            track.sample(17, start, spring.end_age, 255., |t| {
                let p = spring.value(start + t).clamp(0., 1.);
                std::array::from_fn::<_, 4, _>(|i| off[i] + (on[i] - off[i]) * p)
            });
        }
        let lift = self.lift;
        let pull = self.pull;
        let held = lift.start.map(|s| s.1);
        let stretch = held.into_iter().chain(pull.start.map(|s| s.1));
        let starts = moving.then_some(start).into_iter().chain(stretch.clone()).reduce(f64::max);
        let ends = moving.then_some(start + spring.end_age).into_iter().chain(stretch.map(|at| at + ToggleDrag::LIFT)).reduce(f64::max);
        if let (Some(at), Some(end)) = (starts, ends) {
            thumb.scalar(5, at, end - at, 1., |t| {
                let time = at + t;
                let x = 14. * (spring.value(time) - spring.target()) - 7. * (lift.value(time) - lift.target);
                x * unit + pull.value(time) - pull.target
            });
        }
        if let Some(at) = held {
            let value = |t| lift.value(at + t);
            thumb.scalar(6, at, ToggleDrag::LIFT, 1., |t| -4. * (value(t) - lift.target) * unit);
            thumb.scalar(18, at, ToggleDrag::LIFT, 1., |t| (8. + 4. * value(t)) * unit);
            thumb.sample(19, at, ToggleDrag::LIFT, 1., |t| [(26. + 14. * value(t)) * unit, (16. + 8. * value(t)) * unit]);
        }
        let play = |t: super::finite::Tracks| (!t.rows.is_empty()).then(|| t.play(super::LoopPart::Fill));
        (play(track), play(thumb))
    }

    pub fn update(&mut self, on: bool, now: Option<f64>) -> (f64, bool) {
        self.drawn = true;
        let goal = f64::from(on);
        let Some(time) = now else {
            self.spring = SpringValue::new(goal, Spring::DROP);
            return (goal, false);
        };
        if self.spring.target() != goal {
            self.spring.retarget(goal, Spring::new(ToggleDrag::RESPONSE, ToggleDrag::DAMPING), time, 0.);
            if self.native.is_some() { self.spring.end(ToggleDrag::SETTLING); }
        }
        if self.spring.is_settled(time, 1e-3) {
            (goal, false)
        } else {
            (self.spring.value(time), true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_lands_on_its_bound_value_and_retargets_without_a_jump() {
        let mut p = Position::new(false);
        assert_eq!(p.update(false, Some(0.)), (0., false));
        assert_eq!(p.update(true, Some(1.)), (0., true));
        let shown = p.update(true, Some(1.1));
        assert!(shown.1 && shown.0 > 0. && shown.0 < 1.);
        assert_eq!(p.update(false, Some(1.1)), shown);
        assert_eq!(p.update(false, Some(3.)), (0., false));
        assert_eq!(p.update(true, None), (1., false));
    }
}
