use crate::frame_grid::{FrameGrid, FrameTimes};
use crate::press::CLOCK_STEP;
use crate::rect_ops;
use crate::spring::{Spring, SpringValue};
use crate::{Point, Rect, Size, swift_max, swift_min};

pub const TAB_HOLD: f64 = 0.22;
const TRACKER_GAP: f64 = 0.05;
const TRACKER_SHARE: f64 = 0.3;
const SETTLE: f64 = 1e-3;

pub fn start_time(
    receipt: f64,
    replaying: bool,
    grid: Option<&FrameGrid>,
    timer_time: impl FnOnce() -> Option<f64>,
) -> Option<f64> {
    start_on(receipt, replaying, grid.map(FrameGrid::times), timer_time)
}

pub fn start_on(
    receipt: f64,
    replaying: bool,
    grid: Option<FrameTimes<'_>>,
    timer_time: impl FnOnce() -> Option<f64>,
) -> Option<f64> {
    if replaying {
        return Some(receipt);
    }
    let Some(grid) = grid else {
        return timer_time();
    };
    let target = grid.target(receipt, 0);
    grid.delivered(target).then_some(target)
}

pub fn spring(center_delta: f64, from: f64, to: f64) -> Spring {
    if center_delta.abs() > 1.0 {
        Spring::MOVE
    } else if to > from {
        Spring::LIFT
    } else if to < from {
        Spring::DROP
    } else {
        Spring::MOVE
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Springs {
    pub position: Spring,
    pub size: Spring,
    pub optics: Spring,
}

pub fn tab(from: f64, to: f64) -> Springs {
    let lift = Spring::new(0.25, 1.0);
    Springs {
        position: if from > 0.0 && to > 0.0 {
            Spring::new(0.29, 0.77)
        } else {
            Spring::new(0.4, 0.85)
        },
        size: lift,
        optics: if to < from {
            Spring::new(0.4, 1.0)
        } else {
            lift
        },
    }
}

struct Limits {
    width: (f64, f64),
    height: (f64, f64),
    acceleration: f64,
    spring: Spring,
}

impl Limits {
    fn new(size: Size) -> Self {
        let width = swift_max(1.0, size.width);
        let height = swift_max(1.0, size.height);
        let part = swift_min(
            1.0,
            swift_max(0.0, (swift_min(width, height) - 37.0) / 33.0),
        );
        let mix = |small: f64, large: f64| small + (large - small) * part;
        let points = mix(10.0, 100.0);
        let (low, high) = (mix(0.9, 0.75), mix(1.1, 1.15));
        let range = |side: f64| {
            (
                swift_max(low, (side - points) / side),
                swift_min(high, (side + points) / side),
            )
        };
        Self {
            width: range(width),
            height: range(height),
            acceleration: mix(2000.0, 2500.0),
            spring: Spring::new(mix(0.444, 0.5), mix(0.56, 0.9)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Tracker {
    last: Option<(f64, f64)>,
    velocity: Option<f64>,
    acceleration: Option<f64>,
}

fn blend(value: f64, average: Option<f64>) -> f64 {
    average.map_or(value, |a| a + (value - a) * TRACKER_SHARE)
}

impl Tracker {
    fn add(&mut self, position: f64, time: f64) -> bool {
        if self
            .last
            .is_some_and(|(last_time, _)| time - last_time > TRACKER_GAP)
        {
            *self = Self::default();
        }
        let Some((last_time, last_position)) = self.last else {
            self.last = Some((time, position));
            return true;
        };
        let elapsed = time - last_time;
        if elapsed < 0.0001 {
            return false;
        }
        let shown = blend(position, Some(last_position));
        let speed = blend((shown - last_position) / elapsed, self.velocity);
        self.acceleration = Some(blend(
            (speed.abs() - self.velocity.unwrap_or(0.0).abs()) / elapsed,
            self.acceleration,
        ));
        self.velocity = Some(speed);
        self.last = Some((time, shown));
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LensFlex {
    tracker: Tracker,
    width: SpringValue,
    height: SpringValue,
    drift: SpringValue,
    is_active: bool,
    shown: f64,
}

impl Default for LensFlex {
    fn default() -> Self {
        Self {
            tracker: Tracker::default(),
            width: SpringValue::new(1.0, Spring::DROP),
            height: SpringValue::new(1.0, Spring::DROP),
            drift: SpringValue::new(0.0, Spring::DROP),
            is_active: false,
            shown: 0.0,
        }
    }
}

pub fn soft(value: f64, range: (f64, f64)) -> f64 {
    let room = (range.1 - range.0) / 3.0;
    let edge = swift_min(range.1, swift_max(range.0, value));
    if room > 0.0 {
        edge + room * (0.55 * (value - edge) / room).tanh()
    } else {
        edge
    }
}

impl LensFlex {
    pub fn is_settled(&self, time: f64) -> bool {
        !self.is_active
            || self.tracker.acceleration.unwrap_or(0.0).abs() < 2.0
                && [&self.width, &self.height, &self.drift]
                    .iter()
                    .all(|v| v.is_settled(time, SETTLE))
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn follow(
        &mut self,
        center: f64,
        start: f64,
        size: Size,
        lifted: bool,
        time: f64,
        period: f64,
    ) {
        if !lifted && self.is_settled(time) {
            self.reset();
        }
        if !self.is_active {
            if !lifted {
                return;
            }
            self.is_active = true;
            self.shown = center;
            self.tracker
                .add(start, time - swift_min(period, TRACKER_GAP));
        }
        if !self.tracker.add(self.shown, time) {
            return;
        }
        self.shown = center;
        let limits = Limits::new(size);
        let push = self.tracker.acceleration.unwrap_or(0.0) / limits.acceleration;
        let wide = soft(1.0 + (limits.width.1 - 1.0) * push, limits.width);
        let tall = soft(1.0 + (limits.height.0 - 1.0) * push, limits.height);
        self.width.retarget(wide, limits.spring, time, 0.0);
        self.height.retarget(tall, limits.spring, time, 0.0);
        let direction = if self.tracker.velocity.unwrap_or(0.0) < 0.0 {
            -1.0
        } else {
            1.0
        };
        self.drift.retarget(
            (1.0 - wide) / 2.0 * size.width * direction,
            limits.spring,
            time,
            0.0,
        );
    }

    pub fn apply(&self, frame: Rect, time: f64) -> Rect {
        if self.is_settled(time) {
            return frame;
        }
        let scale = self.width.value(time);
        let w = rect_ops::width(frame) * scale;
        let h = rect_ops::height(frame) * self.height.value(time);
        Rect::new(
            rect_ops::mid_x(frame) + self.drift.value(time) * scale - w / 2.0,
            rect_ops::mid_y(frame) - h / 2.0,
            w,
            h,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbLensPose {
    pub start: Rect,
    pub frame: Rect,
    pub is_lifted: bool,
}

impl ThumbLensPose {
    pub fn progress(&self) -> f64 {
        if self.is_lifted { 1.0 } else { 0.0 }
    }
}

#[derive(Clone, Copy, Debug)]
struct Queued {
    receipt: f64,
    frame: Rect,
    progress: f64,
}

#[derive(Clone, Debug)]
pub struct LensSprings {
    x: SpringValue,
    y: SpringValue,
    width: SpringValue,
    height: SpringValue,
    progress: SpringValue,
    optics: SpringValue,
    lifted: f64,
    pub follows_tabs: bool,
    queued: Vec<Queued>,
    flex: LensFlex,
    is_placed: bool,
}

impl LensSprings {
    pub fn new(follows_tabs: bool) -> Self {
        let zero = SpringValue::new(0.0, Spring::DROP);
        Self {
            x: zero,
            y: zero,
            width: zero,
            height: zero,
            progress: zero,
            optics: zero,
            lifted: f64::NEG_INFINITY,
            follows_tabs,
            queued: Vec::new(),
            flex: LensFlex::default(),
            is_placed: false,
        }
    }

    pub fn is_placed(&self) -> bool {
        self.is_placed
    }

    fn anchor(&self, frame: Rect) -> Point {
        if self.follows_tabs {
            Point::new(rect_ops::mid_x(frame), rect_ops::mid_y(frame))
        } else {
            Point::new(rect_ops::min_x(frame), rect_ops::min_y(frame))
        }
    }

    pub fn place(&mut self, frame: Rect, progress: f64) {
        let anchor = self.anchor(frame);
        let value = |v: f64| SpringValue::new(v, Spring::DROP);
        (self.x, self.y) = (value(anchor.x), value(anchor.y));
        (self.width, self.height) = (
            value(rect_ops::width(frame)),
            value(rect_ops::height(frame)),
        );
        (self.progress, self.optics) = (value(progress), value(progress));
        self.queued.clear();
        self.flex.reset();
        self.is_placed = true;
    }

    pub fn move_to(&mut self, frame: Rect, progress: f64, receipt: f64) {
        let last = self
            .queued
            .last()
            .map_or(self.progress.target(), |q| q.progress);
        if progress > last {
            self.lifted = receipt;
        }
        let receipt = if self.follows_tabs && progress < last {
            swift_max(receipt, self.lifted + TAB_HOLD)
        } else {
            receipt
        };
        self.queued.push(Queued {
            receipt,
            frame,
            progress,
        });
    }

    pub fn has_queued(&self) -> bool {
        !self.queued.is_empty()
    }

    pub fn start_next(
        &mut self,
        replaying: bool,
        grid: Option<FrameTimes<'_>>,
        timer_time: impl FnOnce() -> Option<f64>,
    ) -> bool {
        let Some(next) = self.queued.first().copied() else {
            return false;
        };
        let Some(start) = start_on(next.receipt, replaying, grid, timer_time) else {
            return false;
        };
        self.queued.remove(0);
        self.retarget(next.frame, next.progress, start);
        true
    }

    pub fn start_queued(
        &mut self,
        replaying: bool,
        grid: Option<&FrameGrid>,
        timer_time: impl Fn() -> Option<f64>,
    ) {
        while self.start_next(replaying, grid.map(FrameGrid::times), &timer_time) {}
    }

    pub fn start(&mut self, until: f64) {
        while let Some(next) = self
            .queued
            .first()
            .copied()
            .filter(|next| next.receipt <= until)
        {
            self.queued.remove(0);
            self.retarget(next.frame, next.progress, next.receipt);
        }
    }

    fn retarget(&mut self, frame: Rect, goal: f64, time: f64) {
        let springs = if self.follows_tabs {
            tab(self.progress.target(), goal)
        } else {
            let center = self.x.value(time) + self.width.value(time) / 2.0;
            let one = spring(
                center - (rect_ops::min_x(frame) + rect_ops::width(frame) / 2.0),
                self.progress.target(),
                goal,
            );
            Springs {
                position: one,
                size: one,
                optics: one,
            }
        };
        let anchor = self.anchor(frame);
        self.x
            .retarget(anchor.x, springs.position, time, CLOCK_STEP);
        self.y
            .retarget(anchor.y, springs.position, time, CLOCK_STEP);
        self.width
            .retarget(rect_ops::width(frame), springs.size, time, CLOCK_STEP);
        self.height
            .retarget(rect_ops::height(frame), springs.size, time, CLOCK_STEP);
        self.progress.retarget(goal, springs.size, time, CLOCK_STEP);
        self.optics.retarget(goal, springs.optics, time, CLOCK_STEP);
    }

    fn value(spring: &SpringValue, time: f64, grid: Option<FrameTimes<'_>>) -> f64 {
        let steps = if spring.quantum > 0.0 {
            grid.and_then(|g| g.link_steps(spring.start_time, time, 300.0))
        } else {
            None
        };
        spring.value_at_step(time, steps)
    }

    fn part(&self) -> f64 {
        if self.follows_tabs { 0.5 } else { 0.0 }
    }

    pub fn frame(&self, time: f64, grid: Option<&FrameGrid>) -> Rect {
        self.frame_on(time, grid.map(FrameGrid::times))
    }

    pub fn frame_on(&self, time: f64, grid: Option<FrameTimes<'_>>) -> Rect {
        let w = swift_max(0.0, Self::value(&self.width, time, grid));
        let h = swift_max(0.0, Self::value(&self.height, time, grid));
        let part = self.part();
        Rect::new(
            Self::value(&self.x, time, grid) - w * part,
            Self::value(&self.y, time, grid) - h * part,
            w,
            h,
        )
    }

    pub fn flex(&mut self) -> &mut LensFlex {
        &mut self.flex
    }

    pub fn goal(&self) -> Rect {
        let part = self.part();
        Rect::new(
            self.x.target() - self.width.target() * part,
            self.y.target() - self.height.target() * part,
            self.width.target(),
            self.height.target(),
        )
    }

    pub fn flexed(
        &mut self,
        frame: Rect,
        time: f64,
        grid: Option<&FrameGrid>,
        center: impl Fn(Rect) -> f64,
    ) -> Rect {
        if !self.follows_tabs {
            return frame;
        }
        let shown = self.flex.apply(frame, time);
        self.follow_centers(
            center(shown),
            center(self.goal()),
            self.progress(time, grid),
            time,
            grid.map(|g| g.period),
        );
        shown
    }

    pub fn follow_centers(
        &mut self,
        center: f64,
        start: f64,
        progress: f64,
        time: f64,
        period: Option<f64>,
    ) {
        let goal = self.goal();
        self.flex.follow(
            center,
            start,
            Size::new(goal.width, goal.height),
            progress > 0.001,
            time,
            period.unwrap_or(1.0 / 60.0),
        );
    }

    pub fn progress(&self, time: f64, grid: Option<&FrameGrid>) -> f64 {
        self.progress_on(time, grid.map(FrameGrid::times))
    }

    pub fn progress_on(&self, time: f64, grid: Option<FrameTimes<'_>>) -> f64 {
        swift_min(1.0, swift_max(0.0, Self::value(&self.progress, time, grid)))
    }

    pub fn optics(&self, time: f64, grid: Option<&FrameGrid>) -> f64 {
        self.optics_on(time, grid.map(FrameGrid::times))
    }

    pub fn optics_on(&self, time: f64, grid: Option<FrameTimes<'_>>) -> f64 {
        swift_min(1.0, swift_max(0.0, Self::value(&self.optics, time, grid)))
    }

    pub fn is_settled(&self, time: f64) -> bool {
        self.queued.is_empty()
            && [
                &self.x,
                &self.y,
                &self.width,
                &self.height,
                &self.progress,
                &self.optics,
            ]
            .iter()
            .all(|v| v.is_settled(time, SETTLE))
            && self.flex.is_settled(time)
    }

    pub fn remove(&mut self) {
        self.queued.clear();
        self.is_placed = false;
    }
}
