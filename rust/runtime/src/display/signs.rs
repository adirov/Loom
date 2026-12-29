use super::motion::{FRAME, Stage};
use super::theme::Rgba;
use crate::layout::page::PageLayout;
use crate::layout::tree::{Kind, NIL};
use crate::model::Frame;
use crate::session::Session;
use crate::values::Result;
use loom_motion::{Curve, slide_curve};
use std::mem::discriminant;
use std::sync::LazyLock;

const SECRET_FIELD: u16 = 241;
const PULSE_TURN: f64 = 0.5;
const PULSE_OPACITY: f64 = 0.5;
const SHAKE_DISTANCE: f64 = 3.0;
const SHAKE_STEP: f64 = 0.04;
const SHAKE_REPEATS: f64 = 4.0;
const SHAKE_DURATION: f64 = SHAKE_STEP * 2.0 * SHAKE_REPEATS;
const LIGHT_SHARE: f64 = 0.4;

static PULSE: LazyLock<Curve> = LazyLock::new(|| slide_curve(PULSE_TURN));

fn pulse(from: f64, elapsed: f64) -> Option<f64> {
    let share = || PULSE.progress(elapsed.min(2.0 * PULSE_TURN - elapsed));
    (elapsed < 2.0 * PULSE_TURN).then(|| from + (PULSE_OPACITY - from) * share())
}

fn shake(elapsed: f64) -> f64 {
    if !(0.0..SHAKE_DURATION).contains(&elapsed) {
        return 0.0;
    }
    let phase = (elapsed / SHAKE_STEP) % 2.0;
    SHAKE_DISTANCE * if phase < 1.0 { phase * 2.0 - 1.0 } else { 3.0 - phase * 2.0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Pulse { start: f64 },
    Shake { whole: bool, start: Option<f64> },
    Light { start: f64 },
    Dark,
}

struct Light {
    name: String,
    row: u32,
    start: f64,
    host: u32,
    frame: Frame,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shown {
    pub opacity: Option<f64>,
    pub shift: f64,
    pub wake: f64,
}

#[derive(Default)]
pub(crate) struct Signs {
    now: f64,
    asked: Vec<(String, Sign)>,
    pulses: Vec<(u32, f64, f64)>,
    cells: Vec<(u32, usize)>,
    shakes: Vec<(u32, Option<usize>, f64)>,
    lights: Vec<Light>,
    is_new: bool,
}

impl Signs {
    pub fn ask(&mut self, name: &str, sign: Sign) {
        if !matches!(sign, Sign::Light { .. }) {
            self.asked.retain(|(known, old)| known != name || discriminant(old) != discriminant(&sign));
        }
        self.asked.push((name.to_owned(), sign));
    }

    pub fn shake_cell(&mut self, e: u32, cell: usize) {
        self.cells.push((e, cell));
    }

    pub fn cell_shifts(&self, e: u32) -> impl Iterator<Item = (usize, f64)> + '_ {
        let cells = self.shakes.iter().filter(move |shake| shake.0 == e);
        cells.filter_map(|&(_, cell, start)| Some((cell?, shake(self.now - start))))
    }

    pub fn is_due(&self) -> bool {
        !self.asked.is_empty() || !self.cells.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        !self.is_due() && self.pulses.is_empty() && self.shakes.is_empty() && self.lights.is_empty()
    }

    pub fn forget(&mut self, e: u32) {
        self.pulses.retain(|pulse| pulse.0 != e);
        self.shakes.retain(|shake| shake.0 != e);
        self.cells.retain(|cell| cell.0 != e);
        for light in self.lights.iter_mut().filter(|light| light.row == e) {
            light.row = NIL;
        }
    }

    pub(super) fn shows(&self) -> bool {
        !self.pulses.is_empty() || !self.shakes.is_empty()
    }

    pub(super) fn look(&self, e: u32) -> Option<Shown> {
        let pulsed = self.pulses.iter().find(|pulse| pulse.0 == e);
        let shaken = self.shakes.iter().find(|shake| shake.0 == e && shake.1.is_none());
        if pulsed.is_none() && shaken.is_none() {
            return None;
        }
        Some(Shown {
            opacity: pulsed.and_then(|&(_, from, start)| pulse(from, self.now - start)),
            shift: shaken.map_or(0.0, |&(_, _, start)| shake(self.now - start)),
            wake: if shaken.is_some() { FRAME } else { pulsed.map_or(FRAME, |pulse| FRAME.max(pulse.2 - self.now)) },
        })
    }

    pub(super) fn light(&self, e: u32) -> bool {
        self.lights.iter().any(|light| light.host == e)
    }

    #[inline(always)]
    pub(super) fn has_lights(&self) -> bool {
        !self.lights.is_empty()
    }
}

impl PageLayout {
    pub fn shake_offset(&self, e: u32) -> Option<f64> {
        self.signs.look(e).map(|shown| shown.shift)
    }

    pub fn is_shaking(&self, element: u32, pending: Option<&str>) -> bool {
        self.signs.shakes.iter().any(|&(at, cell, _)| at == element && cell.is_none())
            || pending.is_some_and(|id| self.signs.asked.iter().any(|(name, sign)| name == id && matches!(sign, Sign::Shake { .. })))
    }

    pub(crate) fn follow_signs(&mut self, session: &Session<'_>, time: f64) -> Result<()> {
        if self.signs.is_empty() {
            return Ok(());
        }
        for (name, sign) in std::mem::take(&mut self.signs.asked) {
            match sign {
                Sign::Pulse { start } => {
                    if let Some(e) = self.find(session, &name)? {
                        self.begin_pulse(e, time, start);
                    }
                }
                Sign::Shake { whole, start } => {
                    let found = self.find(session, &name)?;
                    if let Some(e) = if whole { found } else { self.shaken(session, found, &name)? } {
                        self.signs.shakes.retain(|shake| shake.0 != e || shake.1.is_some());
                        self.signs.shakes.push((e, None, start.unwrap_or(time)));
                    }
                }
                Sign::Light { start } => {
                    self.signs.lights.push(Light { name, row: NIL, start, host: NIL, frame: Frame::default() });
                }
                Sign::Dark => self.signs.lights.retain(|light| light.name != name),
            }
            self.signs.is_new = true;
        }
        for (e, cell) in std::mem::take(&mut self.signs.cells) {
            self.signs.shakes.retain(|shake| (shake.0, shake.1) != (e, Some(cell)));
            self.signs.shakes.push((e, Some(cell), time));
            self.signs.is_new = true;
        }
        for at in 0..self.signs.lights.len() {
            let Light { name, row, .. } = &self.signs.lights[at];
            if *row == NIL || !self.carries(session, *row, name)? {
                let row = self.find(session, name)?.unwrap_or(NIL);
                self.signs.lights[at].row = row;
                self.signs.is_new = true;
            }
        }
        Ok(())
    }

    fn begin_pulse(&mut self, e: u32, now: f64, start: f64) {
        let known = self.signs.pulses.iter().position(|pulse| pulse.0 == e).map(|at| self.signs.pulses.swap_remove(at));
        let running = known.and_then(|(_, from, start)| pulse(from, now - start));
        let shown = || self.moving_opacity(e).unwrap_or(self.paints[e as usize].opacity);
        let from = running.unwrap_or_else(shown);
        self.signs.pulses.push((e, from, start));
    }

    fn shaken(&self, session: &Session<'_>, found: Option<u32>, name: &str) -> Result<Option<u32>> {
        let input = found.and_then(|e| if self.layout.tree.n(e).kind.is_input() { Some(e) } else { self.field_in(e) });
        let secret = if input.is_none() { self.secret_field(session, name, found)? } else { None };
        let target = input.or(secret).or(found);
        Ok(target.filter(|&e| self.layout.tree.n(e).kind != Kind::KeyEntry))
    }

    fn field_in(&self, e: u32) -> Option<u32> {
        self.layout.tree.children(e).iter().find_map(|&child| match self.layout.tree.n(child).kind {
            Kind::TextField | Kind::SearchField => Some(child),
            _ => self.field_in(child),
        })
    }

    fn secret_field(&self, session: &Session<'_>, name: &str, within: Option<u32>) -> Result<Option<u32>> {
        if name.is_empty() {
            return Ok(None);
        }
        let values = session.values();
        for e in (0..session.instances().len()).map_while(|index| self.element(index)) {
            if self.layout.tree.n(e).kind.is_input()
                && within.is_none_or(|within| self.lies_in(e, within))
                && values.canonical(&self.text_of(session, e, SECRET_FIELD))? == values.canonical(name)?
                && !self.is_left_out(e, true)
            {
                return Ok(Some(e));
            }
        }
        Ok(None)
    }

    pub(super) fn tick_signs(&mut self, stage: &Stage, width: f64) -> bool {
        self.signs.now = stage.time;
        if self.signs.is_empty() {
            return false;
        }
        if std::mem::take(&mut self.signs.is_new) {
            let Signs { pulses, shakes, lights, .. } = &self.signs;
            let called = pulses.iter().map(|pulse| pulse.0).chain(shakes.iter().map(|shake| shake.0));
            for e in called.chain(lights.iter().map(|light| light.row)).filter(|&e| e != NIL) {
                self.layout.tree.forget_reach(e);
            }
            self.passes += 1;
        }
        let time = stage.time;
        self.signs.pulses.retain(|&(_, from, start)| pulse(from, time - start).is_some());
        self.signs.shakes.retain(|&(_, _, start)| time - start < SHAKE_DURATION);
        self.signs.lights.retain(|light| pulse(0.0, time - light.start).is_some());
        for at in 0..self.signs.lights.len() {
            let row = self.signs.lights[at].row;
            let (host, frame) = if row == NIL { (NIL, Frame::default()) } else { self.lit_place(row, width) };
            let light = &mut self.signs.lights[at];
            (light.host, light.frame) = (host, frame);
        }
        !self.signs.is_empty()
    }

    fn layout_parent(&self, e: u32) -> u32 {
        let mut at = self.layout.tree.n(e).parent;
        while at != NIL && self.layout.tree.n(at).kind.transparent() {
            at = self.layout.tree.n(at).parent;
        }
        at
    }

    fn lit_place(&mut self, row: u32, width: f64) -> (u32, Frame) {
        let mut frame = self.layout.tree.n(row).frame;
        let parent = self.layout_parent(row);
        if parent == NIL {
            return (row, Frame { x: 0.0, y: 0.0, width, height: frame.height });
        }
        let laid = self.layout.tree.laid(parent);
        let next = (0..laid.len()).find(|&at| self.layout.tree.id(laid, at) == row).map(|at| at + 1);
        if let Some(next) = next.filter(|&next| next < laid.len()) {
            let next = self.layout.tree.n(self.layout.tree.id(laid, next));
            if next.kind == Kind::Divider || next.kind == Kind::Spacer && next.frame.height == 1.0 {
                let bottom = (frame.y + frame.height).max(next.frame.y + next.frame.height);
                frame.y = frame.y.min(next.frame.y);
                frame.height = bottom - frame.y;
            }
        }
        let (mut host, mut y) = (parent, frame.y);
        loop {
            let (node, paint) = (self.layout.tree.n(host), &self.paints[host as usize]);
            let (own, is_host) = (node.frame, node.kind == Kind::Scroll || paint.clips && paint.radius > 0.0);
            let above = self.layout_parent(host);
            if is_host || above == NIL {
                let width = if is_host { own.width } else { width };
                return (host, Frame { x: 0.0, y, width, height: frame.height });
            }
            y += own.y;
            host = above;
        }
    }

    pub(super) fn lights(&self, host: u32) -> impl Iterator<Item = (Frame, Rgba, f64)> + '_ {
        let time = self.signs.now;
        self.signs.lights.iter().filter(move |light| light.host == host).filter_map(move |light| {
            let mut color = match self.theme.named("focus") {
                Some(color) => color,
                None => {
                    let [red, green, blue, _] = self.theme.token("accent");
                    [red, green, blue, LIGHT_SHARE]
                }
            };
            color[3] *= pulse(0.0, time - light.start)?;
            Some((light.frame, color, FRAME.max(light.start - time)))
        })
    }
}
