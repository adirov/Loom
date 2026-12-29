use crate::frame_grid::FrameGrid;
use crate::press::{Press, PressState};
use crate::rect_ops;
use crate::segments::SegmentedLayout;
use crate::spring::{Spring, SpringValue};
use crate::stretch::{StepsFn, Stretch};
use crate::{Point, Rect, Size, swift_max, swift_min};

const MAX_SELECTION_CHANGES: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InputTime {
    pub time: f64,
    pub advanced: bool,
}

impl From<f64> for InputTime {
    fn from(time: f64) -> Self {
        Self {
            time,
            advanced: false,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Latency {
    pub press: f64,
    pub release_in_flight: f64,
    pub release_settled: f64,
    pub release_settled_other: f64,
    pub release_after_drag: f64,
    pub drag: f64,
    pub animated_selection: f64,
    pub animated_selection_frames: i64,
    pub selection_jump: f64,
    pub press_frames: i64,
    pub release_in_flight_frames: i64,
    pub release_idle_frames: i64,
    pub release_running_frames: i64,
    pub release_after_drag_frames: i64,
    pub release_stall_frames: i64,
    pub press_settle_epsilon: f64,
    pub press_animation_end_lift: f64,
    pub press_animation_end_move: f64,
    pub press_animation_end_wide_move: f64,
    pub wide_width_change: f64,
}

impl Default for Latency {
    fn default() -> Self {
        Self {
            press: 0.01819,
            release_in_flight: 0.00568,
            release_settled: 0.01818,
            release_settled_other: 0.02443,
            release_after_drag: 0.024,
            drag: 0.0011,
            animated_selection: 0.0143,
            animated_selection_frames: 1,
            selection_jump: 0.0095,
            press_frames: 2,
            release_in_flight_frames: 0,
            release_idle_frames: 1,
            release_running_frames: 2,
            release_after_drag_frames: 2,
            release_stall_frames: 1,
            press_settle_epsilon: 6.1e-4,
            press_animation_end_lift: 0.6037,
            press_animation_end_move: 7853.0 / 10000.0,
            press_animation_end_wide_move: 1.1,
            wide_width_change: 40.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensState {
    pub rect: Rect,
    pub p: f64,
    pub lifted: bool,
    pub selected: usize,
    pub platter: PressState,
    pub animating: bool,
    pub pill_layers: i64,
    pub clones_grouped: bool,
    pub lens_scale: Size,
}

impl LensState {
    pub fn label_scale(&self) -> f64 {
        1.0 + 0.1 * self.p
    }
}

#[derive(Clone, Copy, Debug)]
struct FrameStart {
    receipt: f64,
    count: i64,
    offset: f64,
    stall: i64,
}

#[derive(Clone, Copy, Debug)]
enum Action {
    PressDoubled,
    ClonesGrouped,
    Press {
        target: Rect,
        spring: Spring,
    },
    Morph {
        target: Rect,
    },
    Drag {
        was_morphed: bool,
        width: f64,
        center: f64,
        velocity: f64,
    },
    Release {
        target: Rect,
        spring: Spring,
        flex_dropped: bool,
        selection: usize,
    },
    Cancel {
        target: Rect,
    },
    Animate {
        target: Rect,
    },
    Jump {
        target: Rect,
    },
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    t: f64,
    seq: u64,
    frame: Option<FrameStart>,
    action: Action,
}

#[derive(Clone, Copy, Debug)]
struct HoverChange {
    t: f64,
    receipt: f64,
    segment: Option<usize>,
}

fn make_platter(layout: &SegmentedLayout) -> Press {
    let w = layout.control_size.width;
    let (little, big) = Press::glow_levels(w);
    let mut platter = Press::new(
        Press::pressed_scale_for(w, layout.size.height()),
        little,
        big,
        Spring::flex(w),
        Spring::flex(w),
    );
    platter.glow_base_size = swift_min(90.0, 1.5 * layout.size.height());
    platter.release_cutoff = Press::release_cutoff_for(w);
    platter
}

fn rect_of(layout: &SegmentedLayout, selected: usize) -> Rect {
    layout
        .pill_frames
        .get(selected)
        .copied()
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct SegmentedLens {
    layout: SegmentedLayout,
    selected: usize,
    pub latency: Latency,
    pub clock_quantum: f64,
    selection_changes: Vec<usize>,
    x: SpringValue,
    w: SpringValue,
    h: SpringValue,
    p: SpringValue,
    cy: f64,
    platter: Press,
    pending: Vec<Pending>,
    seq: u64,
    release_seq: u64,
    pressing: bool,
    released_selection: Option<usize>,
    press_seg: usize,
    press_x: f64,
    press_tx_time: f64,
    press_spring: Spring,
    dragging: bool,
    drag_offset: f64,
    morphed: bool,
    track_width: f64,
    last_drag: Option<(f64, f64)>,
    press_doubled: bool,
    pill_stuck: bool,
    hover_seg: Option<usize>,
    hover_target: Option<usize>,
    hover_changes: Vec<HoverChange>,
    pub hover_frames: i64,
    pub pill_stays_after_flex_drop: bool,
    clones_grouped: bool,
    stretch: Stretch,
    pub stretch_enabled: bool,
    stall_targets: Vec<f64>,
    pub settle_epsilon: f64,
    pub size_settle_epsilon: Option<f64>,
    pub lift_settle_epsilon: f64,
    press_slot: Rect,
    frame_grid: Option<FrameGrid>,
    pub counts_delivered_frames: bool,
}

impl SegmentedLens {
    pub fn new(layout: SegmentedLayout, selected: usize) -> Self {
        let s = if layout.count() == 0 {
            0
        } else {
            selected.min(layout.count() - 1)
        };
        let r = rect_of(&layout, s);
        let platter = make_platter(&layout);
        Self {
            selected: s,
            latency: Latency::default(),
            clock_quantum: 1.0 / 300.0,
            selection_changes: Vec::new(),
            x: SpringValue::new(rect_ops::min_x(r), Spring::DROP),
            w: SpringValue::new(rect_ops::width(r), Spring::DROP),
            h: SpringValue::new(rect_ops::height(r), Spring::DROP),
            p: SpringValue::new(0.0, Spring::DROP),
            cy: rect_ops::mid_y(r),
            platter,
            pending: Vec::new(),
            seq: 0,
            release_seq: 0,
            pressing: false,
            released_selection: None,
            press_seg: 0,
            press_x: 0.0,
            press_tx_time: f64::NEG_INFINITY,
            press_spring: Spring::LIFT,
            dragging: false,
            drag_offset: 0.0,
            morphed: false,
            track_width: 0.0,
            last_drag: None,
            press_doubled: false,
            pill_stuck: false,
            hover_seg: None,
            hover_target: None,
            hover_changes: Vec::new(),
            hover_frames: 1,
            pill_stays_after_flex_drop: true,
            clones_grouped: false,
            stretch: Stretch::default(),
            stretch_enabled: true,
            stall_targets: Vec::new(),
            settle_epsilon: 0.265,
            size_settle_epsilon: None,
            lift_settle_epsilon: 0.28,
            press_slot: Rect::new(0.0, 0.0, 1.0, 1.0),
            frame_grid: None,
            counts_delivered_frames: true,
            layout,
        }
    }

    pub fn layout(&self) -> &SegmentedLayout {
        &self.layout
    }

    pub fn set_layout(&mut self, layout: SegmentedLayout, selected: Option<usize>) {
        self.selected = selected
            .unwrap_or(self.selected)
            .min(layout.count().saturating_sub(1));
        let r = rect_of(&layout, self.selected);
        self.x = SpringValue::new(rect_ops::min_x(r), Spring::DROP);
        self.w = SpringValue::new(rect_ops::width(r), Spring::DROP);
        self.h = SpringValue::new(rect_ops::height(r), Spring::DROP);
        self.p = SpringValue::new(0.0, Spring::DROP);
        self.cy = rect_ops::mid_y(r);
        self.pending.clear();
        self.pressing = false;
        self.dragging = false;
        self.morphed = false;
        self.press_doubled = false;
        self.pill_stuck = false;
        self.hover_seg = None;
        self.hover_target = None;
        self.hover_changes.clear();
        self.stretch.stop();
        let lead = self.platter.press_lead;
        self.platter = make_platter(&layout);
        self.platter.press_lead = lead;
        self.layout = layout;
    }

    pub fn pressing(&self) -> bool {
        self.pressing
    }

    pub fn press_transaction_time(&self) -> f64 {
        self.press_tx_time
    }

    fn begin_input(&mut self, input: impl Into<InputTime>) -> InputTime {
        let input = input.into();
        if !input.advanced {
            self.advance(input.time);
        }
        input
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn released_selection(&self) -> Option<usize> {
        self.released_selection
    }

    pub fn take_selection_changes(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.selection_changes)
    }

    pub fn frame_grid(&self) -> Option<&FrameGrid> {
        self.frame_grid.as_ref()
    }

    pub fn set_frame_grid(&mut self, grid: Option<FrameGrid>) {
        self.frame_grid = grid;
        let Some(g) = self.frame_grid.as_ref().filter(|g| g.is_live()) else {
            return;
        };
        self.platter.follow(g);
        for i in 0..self.hover_changes.len() {
            self.hover_changes[i].t = self.hover_time(self.hover_changes[i].receipt);
        }
        if self.pending.iter().all(|p| p.frame.is_none()) {
            return;
        }
        for i in 0..self.pending.len() {
            if let Some(f) = self.pending[i].frame {
                self.pending[i].t = self.start_target(g, f.receipt, f.count, f.stall) + f.offset;
            }
        }
        self.sort_pending();
    }

    fn sort_pending(&mut self) {
        self.pending.sort_by(|a, b| {
            if a.t != b.t {
                a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal)
            } else {
                a.seq.cmp(&b.seq)
            }
        });
    }

    fn drag_start(&self, t: f64) -> f64 {
        match &self.frame_grid {
            Some(g) if g.is_live() => g.last_target(t).unwrap_or(t),
            _ => t,
        }
    }

    fn start_target(&self, g: &FrameGrid, t: f64, frames: i64, stall: i64) -> f64 {
        let shown = g.target(t, frames + stall);
        if self.counts_delivered_frames {
            swift_max(shown, g.delivered_target(t, frames))
        } else {
            shown
        }
    }

    fn transaction_time(&self, t: f64, frames: i64, stall: i64, fallback: f64) -> f64 {
        self.frame_grid
            .as_ref()
            .map_or(t + fallback, |g| self.start_target(g, t, frames, stall))
    }

    fn platter_presentation_lead(&self) -> f64 {
        self.frame_grid.as_ref().map_or(1.0 / 160.0, |g| g.period)
    }

    fn pill_doubled(&self) -> bool {
        self.press_doubled
            || self.pill_stuck
            || (self.hover_seg.is_some() && self.hover_seg == Some(self.selected))
    }

    fn step_stretch(&mut self, t: f64) {
        let x = self.x;
        self.stretch.step(t, self.frame_grid.as_ref(), |s| {
            x.is_direct().then(|| x.value(s))
        });
    }

    fn start_stretch(&mut self, t: f64) {
        if self.stretch_enabled && !self.stretch.is_active() {
            self.stretch.start(
                t,
                self.x.value(t),
                self.press_slot,
                self.frame_grid.as_ref(),
            );
        }
    }

    fn schedule(&mut self, t: f64, frame: Option<FrameStart>, action: Action) {
        self.seq += 1;
        self.pending.push(Pending {
            t,
            seq: self.seq,
            frame,
            action,
        });
        self.sort_pending();
    }

    pub fn pointer_moved(&mut self, px: f64, input: impl Into<InputTime>) -> bool {
        let t = self.begin_input(input).time;
        let segment =
            (self.layout.count() > 0 && px >= 0.0 && px <= self.layout.control_size.width)
                .then(|| self.layout.segment_at(px));
        self.set_hover(segment, t)
    }

    pub fn pointer_exited(&mut self, input: impl Into<InputTime>) -> bool {
        let t = self.begin_input(input).time;
        self.set_hover(None, t)
    }

    fn set_hover(&mut self, segment: Option<usize>, t: f64) -> bool {
        if segment == self.hover_target {
            return false;
        }
        self.hover_target = segment;
        let at = self.hover_time(t);
        self.hover_changes.push(HoverChange {
            t: at,
            receipt: t,
            segment,
        });
        true
    }

    fn hover_time(&self, t: f64) -> f64 {
        let frames = self.hover_frames;
        swift_max(
            t,
            self.frame_grid
                .as_ref()
                .map_or(t + frames as f64 / 160.0, |g| {
                    g.target(t, frames) - g.period - 1e-4
                }),
        )
    }

    pub fn advance(&mut self, t: f64) {
        while self.hover_changes.first().is_some_and(|c| c.t <= t) {
            self.hover_seg = self.hover_changes.remove(0).segment;
        }
        self.advance_pending(t);
    }

    pub fn advance_pending(&mut self, t: f64) {
        while self.pending.first().is_some_and(|p| p.t <= t) {
            let first = self.pending.remove(0);
            self.step_stretch(first.t);
            self.apply(first.action, first.t);
        }
    }

    pub fn release_time(&self) -> Option<f64> {
        self.pending
            .iter()
            .find(|p| p.seq == self.release_seq)
            .map(|p| p.t)
    }

    fn finish_release(&mut self) {
        if let Some(release) = self.release_time() {
            self.advance(release);
        }
    }

    fn retarget_rect(&mut self, r: Rect, spring: Spring, t: f64) {
        let q = self.clock_quantum;
        self.x.retarget(rect_ops::min_x(r), spring, t, q);
        self.w.retarget(rect_ops::width(r), spring, t, q);
        self.h.retarget(rect_ops::height(r), spring, t, q);
        if self.settle_epsilon <= 0.0 {
            return;
        }
        let ex = if spring != Spring::MOVE {
            self.lift_settle_epsilon
        } else {
            self.settle_epsilon
        };
        let size_epsilon = self.size_settle_epsilon.unwrap_or(2.0 * ex);
        let x_age = self.x.settle_time(ex);
        self.x.end(x_age);
        let size = swift_max(
            self.w.settle_time(size_epsilon),
            self.h.settle_time(size_epsilon),
        );
        self.w.end(size);
        self.h.end(size);
    }

    fn apply(&mut self, action: Action, ts: f64) {
        let q = self.clock_quantum;
        match action {
            Action::PressDoubled => self.press_doubled = true,
            Action::ClonesGrouped => self.clones_grouped = true,
            Action::Press { target, spring } => {
                self.retarget_rect(target, spring, ts);
                self.p.retarget(1.0, spring, ts, q);
                self.press_tx_time = ts;
            }
            Action::Morph { target } => {
                self.start_stretch(ts);
                let at = self.drag_start(ts);
                self.retarget_rect(target, Spring::MOVE, at);
            }
            Action::Drag {
                was_morphed,
                width,
                center,
                velocity,
            } => {
                if was_morphed {
                    let at = self.drag_start(ts);
                    self.w.retarget(width, Spring::MOVE, at, q);
                }
                let wn = self.w.value(ts);
                self.start_stretch(ts);
                self.x.set(center - wn / 2.0, velocity, ts);
            }
            Action::Release {
                target,
                spring,
                flex_dropped,
                selection,
            } => {
                self.pending.clear();
                if self.x.is_direct() {
                    let xv = self.x.value(ts);
                    self.x = SpringValue::new(xv, Spring::DROP);
                    self.x.set(xv, 0.0, ts);
                    self.x.clear_direct();
                }
                self.press_doubled = false;
                self.pill_stuck = flex_dropped;
                self.stretch
                    .release(ts, Spring::MOVE, q, self.frame_grid.as_ref());
                self.retarget_rect(target, spring, ts);
                self.p.retarget(0.0, spring, ts, q);
                if self.selected != selection {
                    self.selected = selection;
                    if self.selection_changes.len() == MAX_SELECTION_CHANGES {
                        self.selection_changes.remove(0);
                    }
                    self.selection_changes.push(selection);
                }
            }
            Action::Cancel { target } => {
                self.pending.clear();
                self.press_doubled = false;
                self.x.clear_direct();
                self.retarget_rect(target, Spring::DROP, ts);
                self.p.retarget(0.0, Spring::DROP, ts, q);
            }
            Action::Animate { target } => self.retarget_rect(target, Spring::MOVE, ts),
            Action::Jump { target } => {
                self.x = SpringValue::new(rect_ops::min_x(target), Spring::DROP);
                self.w = SpringValue::new(rect_ops::width(target), Spring::DROP);
                self.h = SpringValue::new(rect_ops::height(target), Spring::DROP);
            }
        }
    }

    pub fn mouse_down(&mut self, px: f64, py: f64, input: impl Into<InputTime>) {
        let InputTime { time: t, advanced } = self.begin_input(input);
        if self.layout.count() == 0 {
            return;
        }
        if !advanced {
            self.finish_release();
        }
        let seg = self.layout.segment_at(px);
        self.pressing = true;
        self.press_seg = seg;
        self.press_x = px;
        self.dragging = false;
        self.morphed = false;
        self.last_drag = None;
        self.clones_grouped = false;
        self.stretch.stop();
        self.platter.frame_grid = self.frame_grid.clone();
        self.platter.press(Point::new(px, py), t);
        let selected = self.selected;
        let target = self.layout.lifted(self.layout.pressed_frame(seg, selected));
        let spring = if seg == selected {
            Spring::LIFT
        } else {
            Spring::MOVE
        };
        self.track_width = rect_ops::width(target);
        self.press_slot =
            rect_ops::offset_by(self.layout.slot_frame(seg), -rect_ops::min_x(target), 0.0);
        if seg == selected {
            let tr = self
                .frame_grid
                .as_ref()
                .map_or(t - 0.0006, |g| g.target(t, 0) - g.period);
            let offset = -self.frame_grid.as_ref().map_or(0.0, |g| g.period) - 1e-4;
            self.schedule(
                tr - 1e-4,
                Some(FrameStart {
                    receipt: t,
                    count: 0,
                    offset,
                    stall: 0,
                }),
                Action::PressDoubled,
            );
        }
        self.press_spring = spring;
        let at = self.transaction_time(t, self.latency.press_frames, 0, self.latency.press);
        let frame = FrameStart {
            receipt: t,
            count: self.latency.press_frames,
            offset: 0.0,
            stall: 0,
        };
        self.schedule(at, Some(frame), Action::Press { target, spring });
    }

    pub fn mouse_dragged(&mut self, px: f64, py: f64, input: impl Into<InputTime>) {
        let t = self.begin_input(input).time;
        if !self.pressing {
            return;
        }
        if self.hover_target.is_some() {
            self.pointer_moved(px, t);
        }
        self.platter.drag(Point::new(px, py), t);
        let cw = self.layout.control_size.width;
        let selected = self.selected;
        if !self.dragging {
            self.dragging = true;
            let lens = self
                .layout
                .lifted(self.layout.pressed_frame(self.press_seg, selected));
            self.drag_offset = rect_ops::mid_x(lens) - self.press_x;
        }
        let ts = t + self.latency.drag;
        let tw = self.track_width;
        self.schedule(ts, None, Action::ClonesGrouped);
        if px > cw + 10.0 || px < -10.0 {
            if !self.morphed {
                self.morphed = true;
                let end = if px > cw { self.layout.count() - 1 } else { 0 };
                let target = self.layout.lifted(self.layout.pressed_frame(end, selected));
                self.schedule(ts, None, Action::Morph { target });
            }
            return;
        }
        let was_morphed = self.morphed;
        self.morphed = false;
        let mut c = (px * 2.0).round() / 2.0 + self.drag_offset;
        let lo = rect_ops::min_x(self.layout.lifted(self.layout.pressed_frame(0, selected)));
        let hi = rect_ops::max_x(
            self.layout
                .lifted(self.layout.pressed_frame(self.layout.count() - 1, selected)),
        );
        let cmin = lo + tw / 2.0;
        let cmax = swift_max(cmin, hi - tw / 2.0);
        c = swift_min(swift_max(c, cmin), cmax);
        let velocity = match self.last_drag {
            Some((lt, lc)) if t > lt => (c - lc) / (t - lt),
            _ => 0.0,
        };
        self.last_drag = Some((t, c));
        self.schedule(
            ts,
            None,
            Action::Drag {
                was_morphed,
                width: tw,
                center: c,
                velocity,
            },
        );
    }

    pub fn mouse_up(&mut self, px: f64, py: f64, input: impl Into<InputTime>) {
        let t = self.begin_input(input).time;
        if !self.pressing {
            return;
        }
        if self.hover_target.is_some() {
            self.pointer_moved(px, t);
        }
        self.pressing = false;
        self.platter.frame_grid = self.frame_grid.clone();
        self.platter.end_press(Point::new(px, py), t);
        let flex_dropped = self.platter.dropped_on_release()
            && self.pill_stays_after_flex_drop
            && self.hover_target.is_some();
        let latency = self.latency;
        let mut stall = latency.release_stall_frames;
        let mut in_flight = false;
        let was_dragging = self.dragging;
        let (selection, spring, frames, at);
        if self.dragging {
            let c = self.last_drag.map_or(px, |(_, c)| c);
            selection = if self.morphed {
                if px > self.layout.control_size.width {
                    self.layout.count() - 1
                } else {
                    0
                }
            } else {
                self.layout.segment_at(c)
            };
            spring = Spring::MOVE;
            frames = latency.release_after_drag_frames;
            at = self.transaction_time(t, frames, stall, latency.release_after_drag);
        } else {
            selection = self.press_seg;
            spring = Spring::DROP;
            let started = if self.pending.is_empty() {
                self.press_tx_time
            } else {
                self.transaction_time(t, latency.press_frames, 0, latency.press)
            };
            let age = t - started;
            let press_end = self
                .press_spring
                .settle_time(-1.0, 0.0, latency.press_settle_epsilon);
            let wide = (rect_ops::width(self.layout.pill_frames[self.press_seg])
                - rect_ops::width(self.layout.pill_frames[self.selected]))
            .abs()
                > latency.wide_width_change;
            let animation_end = if self.press_spring == Spring::LIFT {
                latency.press_animation_end_lift
            } else if wide {
                latency.press_animation_end_wide_move
            } else {
                latency.press_animation_end_move
            };
            if age < press_end {
                in_flight = true;
                frames = latency.release_in_flight_frames;
                stall = 0;
                at = self.transaction_time(t, frames, 0, latency.release_in_flight);
            } else if age < animation_end {
                frames = latency.release_running_frames;
                at = self.transaction_time(t, frames, stall, latency.release_settled_other);
            } else {
                frames = latency.release_idle_frames;
                at = self.transaction_time(t, frames, stall, latency.release_settled);
            }
        }
        let target = self.layout.pill_frames[selection];
        self.released_selection = Some(selection);
        let frame = FrameStart {
            receipt: t,
            count: frames,
            offset: 0.0,
            stall,
        };
        self.schedule(
            at,
            Some(frame),
            Action::Release {
                target,
                spring,
                flex_dropped,
                selection,
            },
        );
        self.release_seq = self.seq;
        self.dragging = false;
        self.morphed = false;
        if let Some(g) = &self.frame_grid {
            self.stall_targets.retain(|&s| s >= t - 1.0);
            if in_flight || was_dragging {
                self.stall_targets.push(g.target(t, 2));
            } else {
                self.stall_targets.extend([g.target(t, 1), g.target(t, 2)]);
            }
        }
    }

    pub fn cancel(&mut self, input: impl Into<InputTime>) {
        let t = self.begin_input(input).time;
        if !self.pressing {
            return;
        }
        self.pressing = false;
        self.dragging = false;
        self.morphed = false;
        self.platter.frame_grid = self.frame_grid.clone();
        self.platter.end_press(self.platter.pointer(), t);
        let target = self.layout.pill_frames[self.selected];
        let frames = self.latency.release_in_flight_frames;
        let at = self.transaction_time(t, frames, 0, self.latency.release_in_flight);
        self.schedule(
            at,
            Some(FrameStart {
                receipt: t,
                count: frames,
                offset: 0.0,
                stall: 0,
            }),
            Action::Cancel { target },
        );
        self.release_seq = self.seq;
    }

    pub fn set_selected(
        &mut self,
        i: usize,
        animated: bool,
        input: impl Into<InputTime>,
        frames: Option<i64>,
    ) {
        let InputTime { time: t, advanced } = self.begin_input(input);
        if i >= self.layout.count() {
            return;
        }
        if !advanced {
            self.finish_release();
        }
        self.selected = i;
        let target = self.layout.pill_frames[i];
        if animated {
            let fallback = self.latency.animated_selection;
            let start = frames.map_or(t + fallback, |n| self.transaction_time(t, n, 0, fallback));
            let frame = frames.map(|count| FrameStart {
                receipt: t,
                count,
                offset: 0.0,
                stall: 0,
            });
            self.schedule(start, frame, Action::Animate { target });
        } else {
            self.schedule(
                t + self.latency.selection_jump,
                None,
                Action::Jump { target },
            );
        }
    }

    pub fn state(&mut self, input: impl Into<InputTime>) -> LensState {
        let t = self.begin_input(input).time;
        let mut st = self.live_state(t);
        if let Some(g) = &self.frame_grid
            && self
                .stall_targets
                .iter()
                .any(|&s| (s - g.period - t).abs() < g.period / 2.0)
        {
            st.platter = self
                .platter
                .state(t + self.platter_presentation_lead() - g.period);
        }
        st
    }

    fn live_state(&mut self, t: f64) -> LensState {
        self.step_stretch(t);
        let rate = if self.clock_quantum > 0.0 {
            (1.0 / self.clock_quantum).round()
        } else {
            0.0
        };
        let grid = self.frame_grid.as_ref();
        let n = |s: &SpringValue| {
            if rate > 0.0 {
                grid.and_then(|g| g.link_steps(s.start_time, t, rate))
            } else {
                None
            }
        };
        let (mut xv, mut wv, mut hv) = (
            self.x.value_at_step(t, n(&self.x)),
            self.w.value_at_step(t, n(&self.w)),
            self.h.value_at_step(t, n(&self.h)),
        );
        let p_raw = self.p.value_at_step(t, n(&self.p));
        let pv = swift_min(1.0, swift_max(0.0, p_raw));
        let dropping = self.p.target() == 0.0;
        if self.settle_epsilon == 0.0 && dropping && p_raw < 0.052 && !self.pressing {
            let dx = (xv - self.x.target()).abs();
            let dw = (wv - self.w.target()).abs();
            let dh = (hv - self.h.target()).abs();
            if swift_max(swift_max(dx, dw), dh) < 0.62 {
                xv = self.x.target();
                wv = self.w.target();
                hv = self.h.target();
            }
        }
        let lifted = self.pressing || !self.pending.is_empty() || !dropping || p_raw >= 6e-4;
        let yh = if self.settle_epsilon > 0.0 && !self.h.is_direct() {
            if self.x.ended_at_step(t, n(&self.x)) {
                self.h.target()
            } else {
                self.h.raw_value_at_step(t, n(&self.h))
            }
        } else {
            hv
        };
        let mut rect = Rect::new(xv, self.cy - yh / 2.0, wv, hv);
        let mut lens_scale = Size::ONE;
        let live = self.frame_grid.as_ref().is_some_and(FrameGrid::is_live);
        let now = if lifted && self.stretch.is_active() {
            let steps: Option<StepsFn> = if live { Some(&n) } else { None };
            self.stretch.values(t, self.frame_grid.as_ref(), steps)
        } else {
            (0.0, 0.0)
        };
        if !lifted {
            self.stretch.stop();
        }
        let stretched = now.0 != 0.0 || now.1 != 0.0;
        if stretched && wv > 1.0 {
            let slot = self.stretch.slot();
            let sx = 1.0 + now.0 / slot.width;
            let sy = 1.0 - now.0 / slot.height;
            rect = Rect::new(xv - now.1, self.cy - hv * sy / 2.0, wv * sx, hv * sy);
            lens_scale = Size::new(sx, sy);
        }
        let platter = self.platter.state(t + self.platter_presentation_lead());
        let moving = !self.pending.is_empty()
            || !self.hover_changes.is_empty()
            || self.pressing
            || stretched
            || !(self.x.is_settled(t, 1e-3)
                && self.w.is_settled(t, 1e-3)
                && self.h.is_settled(t, 1e-3))
            || p_raw >= 6e-4
            || platter.active;
        if !lifted {
            self.clones_grouped = false;
        }
        LensState {
            rect,
            p: if lifted { pv } else { 0.0 },
            lifted,
            selected: self.selected,
            platter,
            animating: moving,
            pill_layers: if self.pill_doubled() { 2 } else { 1 },
            clones_grouped: lifted && self.clones_grouped,
            lens_scale,
        }
    }
}
