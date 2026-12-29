use super::glass_pull::GlassPulls;
use super::effects::{Fields, key as effect_key};
use super::motion::{FRAME, Stage};
use super::theme::Ink;
use crate::builtins::color::Color;
use crate::controls::Point;
use crate::identity::InstanceId;
use crate::layout::page::{PageLayout, input};
use crate::layout::tree::{Kind, NIL};
use crate::model::Value;
use crate::session::{EvaluatedProperty, Session};
use crate::values::Result;
use loom_motion::{ripple_radius, PressFade, PressScale, RippleWave};

const PLAIN_PRESS_OPACITY: f64 = 0.6;

mod key {
    pub const DISABLED: u16 = 58;
    pub const PRESS_COLOR: u16 = 59;
    pub const PRESS_SCALE: u16 = 81;
    pub const HOVER_COLOR: u16 = 115;
    pub const PRESS_OPACITY: u16 = 116;
    pub const BUSY: u16 = 259;
    pub const RIPPLE: u16 = 288;
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Style {
    kind: Kind,
    is_blocked: bool,
    on_glass: bool,
    has_color: bool,
    ripple: Ink,
    scale: f64,
    opacity: f64,
}

impl Style {
    fn answers(&self) -> bool {
        !matches!(
            self.kind,
            Kind::Toggle | Kind::Slider | Kind::StepSlider | Kind::Segments | Kind::Chart | Kind::ChartPreview | Kind::ChartLegend
                | Kind::TextField | Kind::SearchField | Kind::TokenField | Kind::CodeField | Kind::KeyEntry
        )
    }

    fn scales(&self) -> bool {
        self.scale != 1.0 && !self.on_glass
    }

    fn pressed_scale(&self) -> Option<f64> {
        (self.answers() && !self.is_blocked && self.scales()).then_some(self.scale)
    }

    fn pressed_opacity(&self, still: bool) -> f64 {
        let dims = self.answers() && !self.scales() && !self.has_color && (still || !self.on_glass);
        if dims { self.opacity.min(1.0) } else { 1.0 }
    }

    fn takes_ripple(&self) -> bool {
        self.ripple != Ink::NONE && !self.is_blocked && self.kind != Kind::Toggle
    }
}

struct Scale {
    element: u32,
    change: PressScale,
    start: f64,
}

pub(super) struct Ripple {
    pub element: u32,
    pub center: [f64; 2],
    pub ink: Ink,
    pub wave: RippleWave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub dim: f64,
    pub scale: f64,
    pub pull: Option<[f64; 4]>,
    pub wake: Option<f64>,
}

#[derive(Clone, Copy)]
pub(super) enum AnswerTargets {
    None,
    One(u32),
    Many,
}

impl AnswerTargets {
    pub(super) fn includes(self, element: u32) -> bool {
        match self {
            Self::None => false,
            Self::One(target) => target == element,
            Self::Many => true,
        }
    }
}

#[derive(Default)]
pub(crate) struct Answers {
    now: f64,
    pub native: bool,
    press: Option<(u32, Style)>,
    down: Option<(u32, bool)>,
    fades: Vec<(u32, PressFade)>,
    interrupted: Option<(u32, PressFade)>,
    scales: Vec<Scale>,
    ripples: Vec<Ripple>,
    pulls: GlassPulls,
    pub is_due: bool,
    pub is_paused: bool,
}

impl Answers {
    pub(super) fn now(&self) -> f64 {
        self.now
    }

    pub(super) fn ripples(&self, e: u32) -> impl Iterator<Item = &Ripple> {
        self.ripples.iter().filter(move |ripple| ripple.element == e)
    }

    pub fn moves(&self) -> bool {
        self.is_due || self.shows()
    }

    pub fn is_empty(&self) -> bool {
        self.press.is_none() && !self.moves()
    }

    pub fn shows(&self) -> bool {
        !self.fades.is_empty() || !self.scales.is_empty() || !self.ripples.is_empty() || !self.pulls.is_empty()
    }

    pub(super) fn targets(&self) -> AnswerTargets {
        let mut elements = self.fades.iter().map(|fade| fade.0)
            .chain(self.scales.iter().map(|scale| scale.element))
            .chain(self.ripples.iter().map(|ripple| ripple.element))
            .chain(self.pulls.elements());
        let Some(first) = elements.next() else { return AnswerTargets::None };
        if elements.any(|element| element != first) { AnswerTargets::Many } else { AnswerTargets::One(first) }
    }

    pub fn forget(&mut self, e: u32) {
        if self.is_empty() {
            return;
        }
        self.press = self.press.filter(|held| held.0 != e);
        self.down = self.down.filter(|held| held.0 != e);
        self.fades.retain(|fade| fade.0 != e);
        self.interrupted = self.interrupted.filter(|old| old.0 != e);
        self.scales.retain(|scale| scale.element != e);
        self.ripples.retain(|ripple| ripple.element != e);
        self.pulls.forget(e);
    }

    fn release(&mut self, time: f64) {
        if let Some((e, still)) = self.down.take() {
            self.resize(e, None, time, still);
        }
    }

    fn end_ripple(&mut self, time: f64) {
        if let Some(last) = self.ripples.last_mut().filter(|ripple| ripple.wave.end.is_none()) {
            last.wave.end = Some(time);
            self.is_due = true;
        }
    }

    fn begin_ripple(&mut self, element: u32, center: [f64; 2], size: [f64; 2], ink: Ink, time: f64) {
        self.end_ripple(time);
        if ink == Ink::NONE
            || !(size[0] > 0.0 && size[1] > 0.0 && center[0].is_finite() && center[1].is_finite())
        {
            return;
        }
        let reach = ripple_radius(
            loom_motion::Point { x: center[0], y: center[1] },
            loom_motion::Rect::new(0.0, 0.0, size[0], size[1]),
        )
        .max(1.0);
        self.ripples.push(Ripple {
            element,
            center,
            ink,
            wave: RippleWave { reach, start: time, end: None },
        });
        self.is_due = true;
    }

    fn press(
        &mut self,
        next: Option<(u32, Style)>,
        point: Option<[f64; 2]>,
        size: Option<[f64; 2]>,
        time: f64,
        still: bool,
        scales: bool,
    ) {
        let held = next.filter(|_| scales);
        self.hold(held.and_then(|(e, style)| Some((e, style.pressed_scale()?))), time, still);
        self.end_ripple(time);
        if let Some((e, style)) = held {
            if style.takes_ripple()
                && let (Some(center), Some(size)) = (point, size)
            {
                self.begin_ripple(e, center, size, style.ripple, time);
            }
        }
        self.release_fades(next.map(|(e, _)| e), time, false);
        (self.press, self.is_due) = (next, true);
    }

    fn hold(&mut self, next: Option<(u32, f64)>, time: f64, still: bool) {
        self.release(time);
        if let Some((e, scale)) = next {
            self.resize(e, Some(scale), time, still);
            self.down = Some((e, still));
        }
        self.is_due = true;
    }

    fn resize(&mut self, element: u32, pressed: Option<f64>, time: f64, still: bool) {
        let old = self.scales.iter().position(|scale| scale.element == element).map(|at| self.scales.swap_remove(at));
        let current = old.as_ref().map(|old| old.change.value(time - old.start));
        let scale = pressed.unwrap_or_else(|| old.map_or(1.0, |old| old.change.to));
        if let Some(mut change) = PressScale::new(scale, pressed.is_some(), pressed.is_none(), current, still) {
            if self.native && !still && let Some(current) = current {
                change.from = current;
            }
            self.scales.push(Scale { element, change, start: time });
        }
    }

    fn release_fades(&mut self, held: Option<u32>, time: f64, drawing: bool) {
        for (e, fade) in &mut self.fades {
            if fade.to < 1.0 && held != Some(*e) {
                *fade = match self.interrupted.take() {
                    Some((id, old)) if id == *e && fade.start == time => old,
                    _ if !drawing && fade.start == time && fade.from == 1.0 => continue,
                    _ => PressFade { from: fade.opacity(time, false), to: 1., start: time },
                };
            }
        }
    }

    fn follow(&mut self, stage: &Stage) {
        let time = stage.time;
        let held = self.press.map(|(e, style)| (e, style.pressed_opacity(stage.reduces_motion)));
        let turned = |fade: &PressFade, to| PressFade { from: fade.opacity(time, false), to, start: time };
        self.release_fades(held.map(|(e, _)| e), time, true);
        self.fades.retain(|(_, fade)| fade.to != 1.0 || fade.is_running(time, false));
        if let Some((e, to)) = held {
            match self.fades.iter_mut().find(|fade| fade.0 == e) {
                Some((_, fade)) if fade.to != to => {
                    self.interrupted = (fade.to == 1.0).then_some((e, *fade));
                    *fade = turned(fade, to);
                }
                None if to != 1.0 => self.fades.push((e, PressFade { from: 1.0, to, start: time })),
                _ => {}
            }
        }
        self.scales.retain(|scale| scale.change.to != 1.0 || scale.change.is_moving(time - scale.start));
        self.ripples.retain(|ripple| ripple.wave.opacity(time) > 0.0);
        self.pulls.settle(time);
    }

    pub(super) fn play(&self, e: u32, pivot: [f64; 2], extent: f64, pen: &mut super::scene::Pen<'_>) {
        use super::{Affine, Effect, LoopPart, finite::Tracks};
        if let Some(scale) = self.scales.iter().find(|scale| scale.element == e) {
            let change = scale.change;
            if self.now < scale.start + loom_motion::PRESS_DURATION && change.from != change.to {
                let mut tracks = Tracks::default();
                tracks.scalar(1, scale.start, loom_motion::PRESS_DURATION, extent, |t| change.value(t));
                pen.play(tracks.play(LoopPart::Turn), pivot);
            }
            let [x, y] = pivot;
            let pose = Affine::moved(-x, -y).then(Affine::scaled(change.to, change.to)).then(Affine::moved(x, y));
            pen.open(Effect::Transform(pose));
        }
        if let Some((_, fade)) = self.fades.iter().find(|fade| fade.0 == e) {
            if self.now < fade.start + fade.duration() && fade.from != fade.to {
                let mut tracks = Tracks::default();
                tracks.scalar(0, fade.start, fade.duration(), 1360., |t| fade.opacity(fade.start + t, false));
                pen.play(tracks.play(LoopPart::Fade), [0.; 2]);
            }
            pen.open(Effect::Opacity(fade.to));
        }
    }

    pub(super) fn look(&self, e: u32) -> Option<Look> {
        let time = self.now;
        let fade = self.fades.iter().find(|fade| fade.0 == e).map(|fade| fade.1);
        let scale = self.scales.iter().find(|scale| scale.element == e);
        let has_ripple = self.ripples.iter().any(|ripple| ripple.element == e);
        let pull = self.pulls.look(e, time);
        if fade.is_none() && scale.is_none() && !has_ripple && pull.is_none() {
            return None;
        }
        let runs = !self.native && (fade.is_some_and(|fade| fade.is_running(time, false))
            || scale.is_some_and(|scale| scale.change.is_moving(time - scale.start))
            || self.ripples.iter().any(|ripple| ripple.element == e && ripple.wave.is_moving(time)))
            || pull.is_some_and(|(_, moves)| moves);
        Some(Look {
            dim: fade.filter(|_| !self.native).map_or(1.0, |fade| fade.opacity(time, false)),
            scale: scale.filter(|_| !self.native).map_or(1.0, |scale| scale.change.value(time - scale.start)),
            pull: pull.map(|(pose, _)| pose),
            wake: runs.then_some(FRAME),
        })
    }
}

fn properties<'s>(session: &'s Session<'_>, instance: u32) -> &'s [EvaluatedProperty] {
    let item = session.instances().get(instance as usize);
    item.and_then(|item| item.properties.slice(session.properties())).unwrap_or_default()
}

fn glass_answers(session: &Session<'_>, instance: u32) -> Result<(bool, bool)> {
    let Some(backdrop) = properties(session, instance).iter().rfind(|prop| prop.key == effect_key::BACKDROP) else {
        return Ok((false, false));
    };
    let fields = Fields { values: session.values(), record: backdrop.value };
    let is_glass = fields.input("material")?.text() == Some("glass") && fields.input("interactive")?.truthy();
    Ok((is_glass, is_glass && fields.input("ancestorPress")?.truthy()))
}

fn is_busy(session: &Session<'_>, instance: u32) -> Result<bool> {
    let busy = properties(session, instance).iter().rfind(|prop| prop.key == key::BUSY);
    busy.map_or(Ok(false), |prop| session.values().truth(prop.value))
}

impl PageLayout {
    pub fn press_scale(&self, element: u32) -> Option<(PressScale, f64)> {
        self.answers.scales.iter().find(|s| s.element == element).map(|s| (s.change, s.start))
    }

    fn ancestor_pressed(&self, session: &Session<'_>, e: u32) -> Result<Option<u32>> {
        for &child in self.layout.tree.children(e) {
            let at = self.instance_of(child);
            if glass_answers(session, at)?.1 {
                return Ok(Some(at));
            }
            if self.layout.tree.n(child).kind.transparent()
                && let Some(at) = self.ancestor_pressed(session, child)?
            {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    pub(crate) fn pressed_glass(&self, session: &Session<'_>, e: u32) -> Result<Option<u32>> {
        let mut at = e;
        while at != NIL {
            let instance = self.instance_of(at);
            if glass_answers(session, instance)?.0 {
                return Ok(Some(instance));
            }
            at = self.layout.tree.n(at).parent;
        }
        self.ancestor_pressed(session, e)
    }

    fn answer_style(&mut self, session: &Session<'_>, e: u32) -> Result<Style> {
        let mut style = Style {
            kind: self.layout.tree.n(e).kind,
            is_blocked: false,
            on_glass: self.pressed_glass(session, e)?.is_some(),
            has_color: false,
            ripple: Ink::NONE,
            scale: 1.0,
            opacity: PLAIN_PRESS_OPACITY,
        };
        let mut at = e;
        while at != NIL {
            let instance = self.instance_of(at);
            style.is_blocked |= is_busy(session, instance)?;
            at = self.layout.tree.n(at).parent;
        }
        let values = session.values();
        let props = properties(session, self.instance_of(e));
        if self.button_feedback.applies(session, style.kind, props)? {
            style.ripple = self.theme.ink("track", false);
            style.has_color = true;
        }
        for prop in props {
            let value = prop.value;
            let number = |plain: f64| -> Result<f64> { Ok(Some(input(values, value)?.finite()).filter(|n| !n.is_nan()).unwrap_or(plain)) };
            match prop.key {
                key::DISABLED => style.is_blocked |= values.truth(value)?,
                key::PRESS_COLOR | key::HOVER_COLOR => {
                    style.has_color |= matches!(value, Value::String(id) if Color::parse(values.string(id)?).is_some());
                }
                key::RIPPLE => {
                    let name = match value {
                        Value::String(id) => Some(values.string(id)?),
                        _ => None,
                    };
                    style.has_color |= name.is_some_and(|name| Color::parse(name).is_some());
                    style.ripple = name.map_or(Ink::NONE, |name| self.theme.ink(name, false));
                }
                key::PRESS_SCALE => style.scale = number(1.0)?,
                key::PRESS_OPACITY => style.opacity = number(PLAIN_PRESS_OPACITY)?,
                _ => {}
            }
        }
        Ok(style)
    }

    pub(crate) fn show_press(
        &mut self,
        session: &Session<'_>,
        e: Option<u32>,
        point: Option<[f64; 2]>,
        time: f64,
        still: bool,
        scales: bool,
    ) -> Result<()> {
        if self.answers.press.map(|held| held.0) != e || point.is_some() {
            let next = e.map(|e| Ok((e, self.answer_style(session, e)?))).transpose()?;
            let size = e.map(|e| {
                let frame = self.layout.tree.n(e).frame;
                [frame.width, frame.height]
            });
            self.answers.press(next, point, size, time, still, scales);
        }
        Ok(())
    }

    pub(crate) fn hold_for_host(&mut self, session: &Session<'_>, id: Option<InstanceId>, time: f64, still: bool) -> Result<()> {
        self.ensure_by_identity();
        let next = match id.and_then(|id| self.live(id)) {
            Some(e) => self.answer_style(session, e)?.pressed_scale().map(|scale| (e, scale)),
            None => None,
        };
        self.answers.hold(next, time, still);
        Ok(())
    }

    pub(crate) fn press_glass(&mut self, instance: u32, start: Point, time: f64) {
        if let Some(e) = self.element(instance as usize) {
            let frame = self.layout.tree.n(e).frame;
            self.answers.pulls.press(e, [frame.width, frame.height], start, time);
            self.answers.is_due = true;
        }
    }

    pub(crate) fn drag_glass(&mut self, point: Option<Point>, time: f64) -> bool {
        let holds = self.answers.pulls.holds();
        match point {
            _ if !holds => return false,
            Some(point) => self.answers.pulls.drag(point, time),
            None => self.answers.pulls.release(time),
        }
        self.answers.is_due = true;
        true
    }

    pub(crate) fn forward_glass_presses(&mut self, presses: impl IntoIterator<Item = (crate::identity::InstanceId, [f64; 4])>) {
        self.ensure_by_identity();
        let next = presses.into_iter().filter_map(|(id, pose)| Some((self.live(id)?, pose))).collect();
        let held = &mut self.answers.pulls.forwarded;
        // tick_answers invalidates the new targets. Also cover any that just let go.
        for e in std::mem::replace(held, next).into_keys() {
            if !held.contains_key(&e) {
                self.layout.tree.forget_reach(e);
            }
        }
        self.answers.is_due = true;
    }

    pub(crate) fn follow_press(&mut self, session: &Session<'_>, time: f64) -> Result<()> {
        let Some((e, old)) = self.answers.press else { return Ok(()) };
        let style = self.answer_style(session, e)?;
        if style.is_blocked {
            self.answers.release(time);
            self.answers.end_ripple(time);
        } else if !style.takes_ripple() {
            self.answers.end_ripple(time);
        }
        if style != old {
            let is_held = style.kind != Kind::Button || !style.is_blocked;
            self.answers.press = is_held.then_some((e, style));
            self.answers.is_due = true;
        }
        Ok(())
    }

    pub(super) fn tick_answers(&mut self, stage: &Stage) -> bool {
        self.answers.now = stage.time;
        if !self.answers.is_paused && !self.answers.is_empty() {
            if std::mem::take(&mut self.answers.is_due) {
                let held = self.answers.press.iter().map(|held| held.0);
                let scales = self.answers.scales.iter().map(|scale| scale.element);
                let ripples = self.answers.ripples.iter().map(|ripple| ripple.element);
                for e in held.chain(scales).chain(ripples).chain(self.answers.pulls.elements()) {
                    self.layout.tree.forget_reach(e);
                }
                self.passes += 1;
            }
            self.answers.follow(stage);
        }
        self.answers.moves()
    }
}
