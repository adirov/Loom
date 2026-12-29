use crate::{
    curve::TimingCurve,
    geometry::{Insets, Point, Rect, Size},
    number::{max, min},
};
use std::collections::VecDeque;

mod columns;
mod drag;
mod trailing;

#[cfg(test)]
mod tests;

pub use columns::{Accessory, PanePlace, Proportion, Tokens};
pub use drag::{Drag, Dragged};
pub use trailing::{Docked, Request, Trailing, TrailingHost};

use columns::{Columns, Pane};
use drag::Handle;
use trailing::Dock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    None,
    Single,
    Dual,
    Triple,
    Minimized,
}

impl Mode {
    pub fn has_handle(self) -> bool {
        matches!(self, Self::Dual | Self::Minimized)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Notice,
    Layout,
    Move,
    Shift,
    Run,
    Rest,
    BeginResize,
    EndResize,
    Own(u64),
    WillAppear(u64, bool),
    DidAppear(u64, bool),
    WillDisappear(u64, bool),
    DidDisappear(u64, bool),
    Detach(u64),
    Remove { pane: u64, leaves: bool, animated: bool },
    Raise(u64),
    Resume,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Host {
    pub size: Size,
    pub now: f64,
    pub folds: bool,
    pub changes: bool,
    pub hides_list: bool,
    pub list_trails: bool,
    pub right_to_left: bool,
    pub resizes: bool,
    pub reduces_motion: bool,
    pub has_window: bool,
    pub is_shown: bool,
    pub awaits_layout: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Edges {
    leading: f64,
    trailing: f64,
}

#[derive(Clone, Debug)]
struct Tween {
    duration: f64,
    start: f64,
    from: f64,
    to: f64,
    curve: TimingCurve,
}

impl Tween {
    fn value(&self, now: f64) -> (f64, bool) {
        let progress = max(0., min(1., min(now - self.start, self.duration) / self.duration));
        let solved = self.curve.value(progress);
        (self.from * (1. - solved) + self.to * solved, (progress - 1.).abs() < f64::EPSILON)
    }
}

const SHOWING: TimingCurve = TimingCurve::new([0., 0., 0.58, 1.]);
const SLIDING: TimingCurve = TimingCurve::new([0.42, 0., 0.58, 1.]);

#[derive(Debug)]
struct Slide {
    frames: Vec<(u64, Rect)>,
    size: Size,
    edges: Edges,
    folds: bool,
    is_drawn: bool,
    tween: Option<Tween>,
    progress: f64,
}

impl Slide {
    fn edge(&self, from: f64, to: f64) -> f64 {
        (from + (to - from) * self.progress).round()
    }

    fn edges(&self, to: Edges) -> Edges {
        Edges {
            leading: self.edge(self.edges.leading, to.leading),
            trailing: self.edge(self.edges.trailing, to.trailing),
        }
    }

    fn from(&self, pane: u64) -> Option<Rect> {
        self.frames.iter().find(|(id, _)| *id == pane).map(|(_, frame)| *frame)
    }

    fn frame(&self, pane: u64, to: Rect) -> Rect {
        let Some(from) = self.from(pane) else {
            return to;
        };
        let x = self.edge(from.min_x(), to.min_x());
        let width = if from.width() == to.width() { to.width() } else { self.edge(from.max_x(), to.max_x()) - x };
        Rect::new(x, to.min_y(), width, to.height())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub panes: Vec<u64>,
    pub handle: Option<Rect>,
    pub backdrop: Option<(f64, f64)>,
    pub docks: bool,
}

pub const BACKDROP_COVER: f64 = 100_000.;

#[derive(Debug, Default)]
pub struct Split {
    host: Host,
    tokens: Tokens,
    mode: Mode,
    is_automatic: bool,
    notices_again: bool,
    dual: Option<Proportion>,
    triple: Option<Proportion>,
    names: u64,
    panes: Vec<Pane>,
    accessory: Option<Accessory>,
    columns: Columns,
    handle: Handle,
    slide: Option<Slide>,
    dock: Dock,
    drawing: Option<Drawing>,
    steps: VecDeque<Step>,
}

impl Split {
    fn push(&mut self, step: Step) {
        self.steps.push_back(step);
    }

    pub fn next_step(&mut self) -> Option<Step> {
        self.steps.pop_front()
    }

    pub fn set_host(&mut self, host: Host) {
        self.host = host;
    }

    pub fn name(&mut self) -> u64 {
        self.names += 1;
        self.names
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn is_automatic(&self) -> bool {
        self.is_automatic
    }

    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    pub fn tokens_mut(&mut self) -> &mut Tokens {
        &mut self.tokens
    }

    pub fn is_folding(&self) -> bool {
        self.slide.as_ref().is_some_and(|slide| slide.folds)
    }

    pub fn is_animating(&self) -> bool {
        self.slide.is_some() || self.dock.is_animating()
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.push(Step::Notice);
        }
    }

    pub fn set_range(&mut self, mode: Mode, range: Proportion) {
        match mode {
            Mode::Dual => self.dual = Some(range),
            Mode::Triple => self.triple = Some(range),
            _ => {}
        }
    }

    fn next_mode(&self) -> (Mode, Option<bool>) {
        let width = self.host.size.width - self.fixed_width(false);
        let narrow = if self.host.hides_list { Mode::Single } else { Mode::Minimized };
        let dual = self.dual.filter(Proportion::is_set).filter(|_| self.host.changes && !self.host.folds);
        let Some(dual) = dual else {
            return (if self.host.folds { Mode::Minimized } else { self.mode }, None);
        };
        let is_narrow = width < dual.min;
        let next = if is_narrow {
            narrow
        } else if self.triple.is_some_and(|range| range.is_set()) && width > dual.max {
            Mode::Triple
        } else {
            Mode::Dual
        };
        (next, (!is_narrow || self.mode != next).then_some(next == Mode::Minimized))
    }

    pub fn fold(&mut self) {
        self.is_automatic = false;
        let next = self.next_mode().0;
        self.notices_again = self.host.folds || self.mode == next;
        self.set_mode(next);
        self.push(Step::Layout);
    }

    pub fn follow_width(&mut self) {
        let (next, automatic) = self.next_mode();
        self.is_automatic = automatic.unwrap_or(self.is_automatic);
        self.set_mode(next);
        if std::mem::take(&mut self.notices_again) {
            self.push(Step::Notice);
        }
    }

    pub fn follow_panes(&mut self) {
        if let Some(slide) = &self.slide
            && (slide.size != self.host.size
                || self.host.resizes
                || (self.handle.is_down() && !slide.folds)
                || slide.frames.len() != self.panes.len()
                || self.panes.iter().any(|pane| slide.from(pane.id).is_none()))
        {
            self.end_slide();
        }
    }

    pub fn slide(&mut self, animated: bool, folds: bool) {
        let moves = animated && self.host.is_shown && !self.host.resizes && !self.host.reduces_motion;
        if !moves {
            return self.end_slide();
        }
        self.slide = Some(Slide {
            frames: self.panes.iter().map(|pane| (pane.id, self.shown_frame(pane))).collect(),
            size: self.host.size,
            edges: self.shown_edges(),
            folds,
            is_drawn: false,
            tween: None,
            progress: 0.,
        });
    }

    pub fn begin_slide(&mut self) {
        let Some(slide) = &self.slide else { return };
        if slide.edges != self.columns.edges || self.panes.iter().any(|pane| slide.from(pane.id) != Some(pane.frame)) {
            self.steps.extend([Step::BeginResize, Step::Run]);
        } else {
            self.end_slide();
        }
    }

    fn end_slide(&mut self) {
        let Some(slide) = self.slide.take() else { return };
        if slide.folds && self.mode == Mode::Minimized {
            self.push(Step::Notice);
        }
        self.push(Step::Layout);
    }

    pub fn step(&mut self) {
        if !self.is_animating() {
            self.push(Step::Rest);
            if !self.handle.is_down() {
                self.push(Step::EndResize);
            }
            return;
        }
        let now = self.host.now;
        let mut moves = false;
        if let Some((shown, ends)) = self.dock.showing.as_ref().map(|tween| tween.value(now)) {
            self.dock.shown = shown;
            moves = true;
            if ends {
                self.dock.showing = None;
                self.push(Step::Layout);
            }
        }
        let duration = self.tokens.slide;
        let mut arrives = false;
        if let Some(slide) = &mut self.slide
            && std::mem::replace(&mut slide.is_drawn, true)
        {
            let start = Tween { duration, start: now, from: 0., to: 1., curve: SLIDING };
            (slide.progress, arrives) = slide.tween.get_or_insert(start).value(now);
            moves = true;
        }
        if moves {
            if self.has_content() && !self.host.awaits_layout {
                self.arrange_dock();
            }
            self.steps.push_front(Step::Move);
        }
        self.step_replacement(now);
        if arrives {
            self.end_slide();
        }
    }
}
