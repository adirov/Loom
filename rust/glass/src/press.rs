use crate::frame_grid::FrameGrid;
use crate::rect_ops;
use crate::spring::{Spring, SpringValue};
use crate::{Point, Rect, Size, swift_max, swift_min};

const MAX_PROVISIONAL_EVENTS: usize = 4096;
const NEVER: f64 = f64::NEG_INFINITY;

pub const GLOW_CLAMP: f64 = 0.0;
pub const CLOCK_STEP: f64 = 1.0 / 300.0;
const BOUNDARY_SLACK: f64 = 1.5e-7;
const PRESENTATION_LEAK_AGE: f64 = 0.1925;
const DRAG_GLOW_SPRING: Spring = Spring::new(0.48, 1.0);

pub const GLOW_RISE: Spring = Spring::new(0.088, 1.13);
pub const GLOW_RELEASE: Spring = Spring::new(0.4894, 1.0214);
pub const GLOW_RELEASE_GROWTH: f64 = 3.0;
pub const GLOW_FOLLOW: Spring = Spring::new(0.16, 1.0);

pub const LITTLE_GLOW_MATRIX: [f64; 20] = [
    2.3229, -0.5962, -0.0600, 0.0, 0.0, -0.1772, 1.9040, -0.0602, 0.0, 0.0, -0.1773, -0.5958,
    2.4399, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
];
pub const LITTLE_GLOW_MATRIX_DARK: [f64; 20] = [
    5.5748, -1.4308, -0.1440, 0.0, 0.0, -0.4252, 4.5696, -0.1444, 0.0, 0.0, -0.4256, -1.4300,
    5.8556, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
];
pub const WHITE_GLOW_MATRIX: [f64; 20] = [
    0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0,
    0.0,
];
pub const BIG_GLOW_MATRIX: [f64; 20] = [
    1.1575, -0.1431, -0.0144, 0.0, 0.05, -0.0425, 1.057, -0.0145, 0.0, 0.05, -0.0426, -0.143,
    1.1856, 0.0, 0.05, 0.0, 0.0, 0.0, 1.0, 0.0,
];

fn clamp01(x: f64) -> f64 {
    swift_min(1.0, swift_max(0.0, x))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Press,
    Drag,
    Release,
}

#[derive(Clone, Debug)]
struct Provisional {
    base: Press,
    events: Vec<(Kind, Point, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct PressState {
    pub scale: f64,
    pub glow_center: Point,
    pub glow_size: f64,
    pub glow_base_size: f64,
    pub glow_limit: f64,
    pub glow_is_white: bool,
    pub glow_opacity: f64,
    pub big_glow_opacity: f64,
    pub active: bool,
}

impl PressState {
    pub const REST: PressState = PressState {
        scale: 1.0,
        glow_center: Point::new(0.0, 0.0),
        glow_size: 90.0,
        glow_base_size: 90.0,
        glow_limit: GLOW_CLAMP,
        glow_is_white: false,
        glow_opacity: 0.0,
        big_glow_opacity: 0.0,
        active: false,
    };
}

#[derive(Clone, Debug)]
pub struct Press {
    pub pressed_scale: f64,
    pub glow_level: f64,
    pub big_glow_level: f64,
    pub glow_base_size: f64,
    pub glow_limit: f64,
    pub glow_is_white: bool,
    pub press_spring: Spring,
    pub release_spring: Spring,
    pub press_lead: f64,
    pub frame_grid: Option<FrameGrid>,
    pub settle_epsilon: (f64, f64),
    pub presentation_leaks: bool,
    pub drag_glow_distance: f64,
    pub release_cutoff: Option<f64>,
    pub next_press_unanimated: bool,
    motion: PressMotion,
    provisional: Option<Box<Provisional>>,
}

impl Press {
    pub fn new(
        pressed_scale: f64,
        glow_level: f64,
        big_glow_level: f64,
        press_spring: Spring,
        release_spring: Spring,
    ) -> Self {
        Self {
            pressed_scale,
            glow_level,
            big_glow_level,
            glow_base_size: 90.0,
            glow_limit: GLOW_CLAMP,
            glow_is_white: false,
            press_spring,
            release_spring,
            press_lead: 1.0 / 30.0,
            frame_grid: None,
            settle_epsilon: (0.0095, 0.08),
            presentation_leaks: true,
            drag_glow_distance: 26.0,
            release_cutoff: None,
            next_press_unanimated: false,
            motion: PressMotion::default(),
            provisional: None,
        }
    }

    pub fn sized(width: f64, height: f64) -> Self {
        let (little, big) = Self::glow_levels(width);
        let mut press = Self::new(
            Self::pressed_scale_for(width, height),
            little,
            big,
            Spring::flex(width),
            Spring::flex(width),
        );
        press.glow_base_size = Self::glow_side(width, height);
        press
    }

    pub fn is_pressed(&self) -> bool {
        self.motion.pressed
    }

    pub fn pointer(&self) -> Point {
        self.motion.pointer
    }

    pub fn dropped_on_release(&self) -> bool {
        self.motion.dropped_on_release
    }

    pub fn release_cutoff_for(width: f64) -> Option<f64> {
        (width > 225.0).then_some(0.41)
    }

    pub fn glow_side(width: f64, height: f64) -> f64 {
        swift_min(1.5 * swift_min(width, height), 160.0)
    }

    pub fn pressed_scale_for(width: f64, height: f64) -> f64 {
        if width <= 100.0 {
            1.0 + 2.5 / width
        } else if height > 100.0 {
            1.0 + 2.04 / width
        } else {
            1.0 + 2.25 / width
        }
    }

    pub fn glow_levels(width: f64) -> (f64, f64) {
        let little = swift_min(
            0.2625,
            swift_max(0.0375, 0.1132 + 0.00891 * (151.5 - width)),
        );
        let big = swift_min(0.75, swift_max(0.0, 0.0797 + 0.009375 * (151.5 - width)));
        (little, big)
    }

    pub fn little_glow_matrix(dark: bool) -> [f64; 20] {
        if dark {
            LITTLE_GLOW_MATRIX_DARK
        } else {
            LITTLE_GLOW_MATRIX
        }
    }

    pub fn little_glow_shadow(side: f64) -> (f64, f64) {
        (0.9404 * side / 2.0, 0.7823)
    }

    pub fn lens_source_size(lens: Rect, scale: f64) -> Size {
        let up64 = |v: f64| swift_max(64.0, (v / 64.0).ceil() * 64.0);
        Size::new(
            up64(rect_ops::width(lens) * scale + 17.0),
            up64(rect_ops::height(lens) * scale + 25.0),
        )
    }

    pub fn tab_lens_source_size(
        lens: Rect,
        stretch: Option<Size>,
        canvas: Size,
        scale: f64,
    ) -> Size {
        let up64 = |v: f64| swift_max(64.0, (v / 64.0 - 1e-6).ceil() * 64.0);
        let factor = stretch.unwrap_or(Size::ONE);
        let grown = rect_ops::inset(lens, -100.0 * factor.width, -100.0 * factor.height);
        let left = swift_max(rect_ops::min_x(grown), 0.0);
        let top = swift_max(rect_ops::min_y(grown), 0.0);
        let right = swift_min(rect_ops::max_x(grown), canvas.width);
        let bottom = swift_min(rect_ops::max_y(grown), canvas.height);
        if !(right - left > 0.0 && bottom - top > 0.0) {
            return Self::lens_source_size(lens, scale);
        }
        Size::new(up64((right - left) * scale), up64((bottom - top) * scale))
    }

    pub fn follow(&mut self, grid: &FrameGrid) {
        self.frame_grid = Some(grid.clone());
        if !grid.is_live() {
            return;
        }
        let Some(provisional) = self.provisional.take() else {
            return;
        };
        let Provisional { base, events } = *provisional;
        *self = base;
        self.frame_grid = Some(grid.clone());
        for (kind, point, time) in events {
            match kind {
                Kind::Press => self.press(point, time),
                Kind::Drag => self.drag(point, time),
                Kind::Release => self.end_press(point, time),
            }
        }
    }

    fn note(&mut self, kind: Kind, point: Point, time: f64, start: f64, before: Press) {
        if self
            .frame_grid
            .as_ref()
            .is_some_and(|grid| grid.delivered(start))
        {
            self.provisional = None;
            return;
        }
        let mut pending = match before.provisional {
            Some(existing) => existing,
            None => Box::new(Provisional {
                base: Press {
                    provisional: None,
                    ..before
                },
                events: Vec::new(),
            }),
        };
        pending.events.push((kind, point, time));
        self.provisional = (pending.events.len() <= MAX_PROVISIONAL_EVENTS).then_some(pending);
    }

    fn record(&mut self, kind: Kind, point: Point, time: f64) {
        if let Some(provisional) = &mut self.provisional {
            provisional.events.push((kind, point, time));
            if provisional.events.len() > MAX_PROVISIONAL_EVENTS {
                self.provisional = None;
            }
        }
    }

    pub fn provisional_events(&self) -> usize {
        self.provisional.as_ref().map_or(0, |p| p.events.len())
    }

    fn frame_target(&self, t: f64, frames: i64) -> f64 {
        self.frame_grid
            .as_ref()
            .map_or(t + 0.00568 + frames as f64 * 0.00625, |g| {
                g.target(t, frames)
            })
    }

    fn timing(&self, t: f64, frames: i64, spring: Spring) -> PressTiming {
        PressTiming {
            spring,
            pressed_scale: self.pressed_scale,
            target: self.frame_target(t, frames),
            period: self.frame_grid.as_ref().map_or(0.00625, |g| g.period),
            distance: self.settle_epsilon.0,
            velocity: self.settle_epsilon.1,
        }
    }

    pub fn press(&mut self, p: Point, t: f64) {
        let before = self.clone();
        let timing = self.timing(t, 1, self.press_spring);
        self.motion
            .press(p, t, timing, self.press_lead, self.next_press_unanimated);
        self.next_press_unanimated = false;
        self.note(Kind::Press, p, t, timing.target, before);
    }

    pub fn drag(&mut self, p: Point, t: f64) {
        self.record(Kind::Drag, p, t);
        self.motion.drag(p, t, self.drag_glow_distance);
    }

    pub fn end_press(&mut self, p: Point, t: f64) {
        if !self.motion.pressed {
            return;
        }
        let before = self.clone();
        let timing = self.timing(t, 0, self.release_spring);
        self.motion.release(p, t, timing, self.release_cutoff);
        if self.motion.dropped_on_release {
            self.record(Kind::Release, p, t);
            self.next_press_unanimated = true;
        } else {
            self.note(Kind::Release, p, t, timing.target, before);
        }
    }

    pub fn state(&self, t: f64) -> PressState {
        let display = PressDisplay {
            pressed_scale: self.pressed_scale,
            glow_level: self.glow_level,
            big_glow_level: self.big_glow_level,
            glow_base_size: self.glow_base_size,
            glow_limit: self.glow_limit,
            period: self.frame_grid.as_ref().map_or(0.00625, |g| g.period),
            glow_is_white: self.glow_is_white,
            presentation_leaks: self.presentation_leaks,
            live: self.frame_grid.as_ref().is_some_and(FrameGrid::is_live),
        };
        self.motion.state(t, display)
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct PressDisplay {
    pub pressed_scale: f64,
    pub glow_level: f64,
    pub big_glow_level: f64,
    pub glow_base_size: f64,
    pub glow_limit: f64,
    pub period: f64,
    pub glow_is_white: bool,
    pub presentation_leaks: bool,
    pub live: bool,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct PressTiming {
    pub spring: Spring,
    pub pressed_scale: f64,
    pub target: f64,
    pub period: f64,
    pub distance: f64,
    pub velocity: f64,
}

impl PressTiming {
    fn leak_frame(&self, start: f64) -> f64 {
        let p = self.period;
        self.target
            + swift_max(
                0.0,
                ((start + PRESENTATION_LEAK_AGE - self.target) / p - 1e-6).ceil(),
            ) * p
    }

    fn end_age(&self, d0: f64, v0: f64) -> f64 {
        let a = swift_max((self.pressed_scale - 1.0).abs(), 1e-9);
        for k in 0..=1200 {
            let (d, v) = self.spring.evaluate(d0, v0, k as f64 * CLOCK_STEP);
            if d.abs() / a < self.distance && v.abs() / a < self.velocity {
                return k as f64 * CLOCK_STEP;
            }
        }
        f64::INFINITY
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct PressMotion {
    scale: SpringValue,
    pressed: bool,
    press_time: f64,
    release_time: f64,
    shown_from: f64,
    clock_origin: f64,
    press_leak: f64,
    release_leak: f64,
    pointer: Point,
    press_point: Point,
    glow_scale: SpringValue,
    glow_op: SpringValue,
    glow_rise_value: SpringValue,
    big_op: SpringValue,
    glow_x: SpringValue,
    glow_y: SpringValue,
    drag_glow: bool,
    dropped_on_release: bool,
    pressed_scale_spring: SpringValue,
}

impl Default for PressMotion {
    fn default() -> Self {
        Self {
            scale: SpringValue::new(1.0, Spring::DROP),
            pressed: false,
            press_time: NEVER,
            release_time: NEVER,
            shown_from: NEVER,
            clock_origin: 0.0,
            press_leak: NEVER,
            release_leak: NEVER,
            pointer: Point::default(),
            press_point: Point::default(),
            glow_scale: SpringValue::new(1.0, Spring::DROP),
            glow_op: SpringValue::new(1.0, Spring::DROP),
            glow_rise_value: SpringValue::new(0.0, Spring::DROP),
            big_op: SpringValue::new(1.0, Spring::DROP),
            glow_x: SpringValue::new(0.0, Spring::DROP),
            glow_y: SpringValue::new(0.0, Spring::DROP),
            drag_glow: false,
            dropped_on_release: false,
            pressed_scale_spring: SpringValue::new(1.0, Spring::DROP),
        }
    }
}

impl PressMotion {
    pub fn press(&mut self, p: Point, t: f64, timing: PressTiming, lead: f64, instant: bool) {
        self.pressed = true;
        self.press_time = t;
        self.pointer = p;
        self.press_point = p;
        self.drag_glow = false;
        self.glow_x = SpringValue::new(p.x, Spring::DROP);
        self.glow_y = SpringValue::new(p.y, Spring::DROP);
        let u1 = timing.target;
        let t0 = swift_max(
            u1 - lead,
            if self.release_time.is_finite() {
                self.release_time
            } else {
                NEVER
            },
        );
        self.shown_from = u1;
        self.clock_origin = t0;
        self.press_leak = timing.leak_frame(t0);
        self.release_leak = NEVER;
        let q = CLOCK_STEP;
        self.scale
            .retarget(timing.pressed_scale, timing.spring, t0, q);
        let age = timing.end_age(
            self.scale.start_value() - timing.pressed_scale,
            self.scale.start_velocity(),
        );
        self.scale.end(age);
        self.glow_scale = SpringValue::new(1.0, Spring::DROP);
        self.glow_op = SpringValue::new(1.0, Spring::DROP);
        self.big_op = SpringValue::new(1.0, Spring::DROP);
        self.glow_rise_value = SpringValue::new(0.0, Spring::DROP);
        self.glow_rise_value.retarget(1.0, GLOW_RISE, t0, q);
        self.release_time = NEVER;
        if instant {
            self.scale = SpringValue::new(timing.pressed_scale, Spring::DROP);
            self.glow_rise_value = SpringValue::new(1.0, Spring::DROP);
            self.press_leak = NEVER;
        }
    }

    pub fn drag(&mut self, p: Point, t: f64, distance: f64) {
        self.pointer = p;
        if self.pressed {
            let q = CLOCK_STEP;
            let tq = self.clock_origin + ((t - self.clock_origin) / q - 1e-6).ceil() * q;
            let (x_start, y_start) = (self.glow_x.start_time, self.glow_y.start_time);
            self.glow_x
                .retarget(p.x, GLOW_FOLLOW, swift_max(tq, x_start), q);
            self.glow_y
                .retarget(p.y, GLOW_FOLLOW, swift_max(tq, y_start), q);
        }
        if self.pressed
            && !self.drag_glow
            && (p.x - self.press_point.x).hypot(p.y - self.press_point.y) >= distance
        {
            self.drag_glow = true;
            self.glow_scale.retarget(2.0, DRAG_GLOW_SPRING, t, 0.0);
            self.glow_op.retarget(0.5, DRAG_GLOW_SPRING, t, 0.0);
        }
    }

    pub fn release(&mut self, p: Point, t: f64, timing: PressTiming, cutoff: Option<f64>) {
        if !self.pressed {
            return;
        }
        self.pressed = false;
        self.pointer = p;
        self.dropped_on_release = false;
        if cutoff.is_some_and(|c| t - self.press_time >= c) {
            self.dropped_on_release = true;
            self.scale = SpringValue::new(1.0, Spring::DROP);
            self.glow_op = SpringValue::new(0.0, Spring::DROP);
            self.big_op = SpringValue::new(0.0, Spring::DROP);
            self.release_time = NEVER;
            return;
        }
        let q = CLOCK_STEP;
        let u0 = timing.target;
        let tr = self.clock_origin + ((u0 - self.clock_origin) / q - 1e-6).ceil() * q;
        self.release_time = tr;
        self.release_leak = timing.leak_frame(tr);
        self.pressed_scale_spring = self.scale;
        self.scale.retarget(1.0, timing.spring, tr, q);
        let age = timing.end_age(self.scale.start_value() - 1.0, self.scale.start_velocity());
        self.scale.end(age);
        self.glow_scale
            .retarget(1.0 + GLOW_RELEASE_GROWTH, GLOW_RELEASE, tr, q);
        self.glow_op.retarget(0.0, GLOW_RELEASE, tr, q);
        self.big_op.retarget(0.0, GLOW_RELEASE, tr, q);
    }

    pub fn state(&self, t: f64, display: PressDisplay) -> PressState {
        let c = if display.live { t + BOUNDARY_SLACK } else { t };
        let (mut op, mut size, mut big) = (0.0, display.glow_base_size, 0.0);
        let shown = t >= self.shown_from - 1e-4;
        if self.pressed || self.release_time.is_finite() {
            let rise = clamp01(self.glow_rise_value.value(c));
            let f = swift_max(0.0, self.glow_op.value(c)) * rise;
            op = if shown { display.glow_level * f } else { 0.0 };
            size = display.glow_base_size * self.glow_scale.value(c);
            big = if shown {
                display.big_glow_level * rise * clamp01(self.big_op.value(c))
            } else {
                0.0
            };
        }
        let mut s = if self.pressed && !shown {
            1.0
        } else {
            self.scale.value(c)
        };
        if !self.pressed && t < self.release_time {
            s = self.pressed_scale_spring.value(c);
        }
        if display.presentation_leaks {
            let half = display.period / 2.0;
            if (t - self.press_leak).abs() < half && (self.pressed || t < self.release_time) {
                s = display.pressed_scale;
            }
            if (t - self.release_leak).abs() < half && !self.pressed {
                s = 1.0;
            }
        }
        let active = self.pressed
            || (s - 1.0).abs() > 1e-5
            || op > 1e-4
            || (self.release_time.is_finite() && t < self.release_time);
        let center = if self.pressed || self.release_time.is_finite() {
            Point::new(self.glow_x.value(c), self.glow_y.value(c))
        } else {
            self.pointer
        };
        PressState {
            scale: s,
            glow_center: center,
            glow_size: size,
            glow_base_size: display.glow_base_size,
            glow_limit: display.glow_limit,
            glow_is_white: display.glow_is_white,
            glow_opacity: op,
            big_glow_opacity: big,
            active,
        }
    }
}
