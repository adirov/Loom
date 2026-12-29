use super::*;

const IDLE: u8 = 0;
const BUTTON: u8 = 1;
const HOLDING: u8 = 2;
const TRACKING: u8 = 3;
const OUTSIDE: u8 = 4;

const PRESS: usize = 0;
const HOLD: usize = 1;
const START: usize = 2;
const HIGHLIGHT: usize = 3;
const LATE_GLOW: usize = 4;
const OUTSIDE_TAP: usize = 5;

impl Give {
    fn offset(&self) -> Point {
        Point { x: self.drag_x.value + self.band_x.value, y: self.drag_y.value + self.band_y.value }
    }
    fn at_rest(&self) -> bool {
        self.drag_x.at_rest() && self.drag_y.at_rest() && self.band_x.at_rest() && self.band_y.at_rest()
    }
    fn follow(&mut self, x: (f64, f64), y: (f64, f64), drag: Spring, band: Spring) {
        self.drag_x.move_to(x.0, drag);
        self.drag_y.move_to(y.0, drag);
        self.band_x.move_to(x.1, band);
        self.band_y.move_to(y.1, band);
    }
    fn release(&mut self, spring: Spring) {
        self.follow((0., 0.), (0., 0.), spring, spring);
    }
    fn advance(&mut self, step: f64) {
        self.drag_x.advance(step);
        self.drag_y.advance(step);
        self.band_x.advance(step);
        self.band_y.advance(step);
    }
    fn scale(&self, base: f64, size: Size) -> Size {
        let p = self.offset();
        let x = (p.x / size.width).abs();
        let y = (p.y / size.height).abs();
        Size { width: base + x - y, height: base + y - x }
    }
}

fn contains(rect: Rect, p: Point) -> bool {
    p.x >= rect.min_x() && p.x < rect.max_x() && p.y >= rect.min_y() && p.y < rect.max_y()
}

impl Menu {
    pub fn new(morph: Morph, row_count: isize, reduced: bool, settings: MenuSettings) -> Self {
        let presented = morph.presented;
        let alpha = if presented { 1. } else { 0. };
        Self {
            destination: morph.destination,
            morph,
            row_count,
            reduced,
            settings,
            presented,
            highlighted_row: -1,
            selection: -1,
            press: Value::new(1.),
            halo: Value::new(settings.halo_scale),
            glow_size: Value::new(settings.touch_glow_size),
            menu_alpha: Value::new(alpha),
            source_alpha: Value::new(1. - alpha),
            caption: 1. - alpha,
            ..Self::default()
        }
    }
    fn values(&mut self) -> [&mut Value; 10] {
        [
            &mut self.press,
            &mut self.anchor,
            &mut self.press_glow,
            &mut self.halo,
            &mut self.highlight_top,
            &mut self.highlight_opacity,
            &mut self.glow_size,
            &mut self.glow_opacity,
            &mut self.menu_alpha,
            &mut self.source_alpha,
        ]
    }
    pub fn at_rest(&mut self) -> bool {
        self.scheduled == 0
            && self.velocity == Point::default()
            && self.menu_give.at_rest()
            && self.source_give.at_rest()
            && (self.reduced || self.morph.at_rest())
            && self.values().iter().all(|v| v.at_rest())
    }
    fn shifted(&self, shift: f64) -> Rect {
        let from = self.morph.source;
        let to = self.destination;
        to.moved(
            if from.mid_x() >= to.mid_x() { shift } else { -shift },
            if from.mid_y() >= to.mid_y() { shift } else { -shift },
        )
    }
    pub fn rect(&self) -> Rect {
        self.shifted(if self.opened_by_hold && !self.reduced { self.settings.press_growth / 2. } else { 0. })
    }
    pub fn row(&self, p: Point) -> isize {
        let rect = self.rect();
        if self.row_count <= 0 || !contains(rect, p) {
            return -1;
        }
        let index = ((p.y - rect.min_y() - self.settings.row_inset.height) / self.settings.row_height).floor() as isize;
        index.clamp(0, self.row_count - 1)
    }
    fn within_slop(&self, p: Point) -> bool {
        (p.x - self.touch_origin.x).abs() <= self.settings.drag_slop
            && (p.y - self.touch_origin.y).abs() <= self.settings.drag_slop
    }
    fn schedule(&mut self, kind: usize, delay: f64) {
        self.deadlines[kind] = self.time + max(0., delay);
        self.scheduled |= 1 << kind;
    }
    fn scheduled(&self, kind: usize) -> bool {
        self.scheduled & (1 << kind) != 0
    }
    fn remove(&mut self, kind: usize) {
        self.scheduled &= !(1 << kind);
    }
    fn schedule_start(&mut self) {
        self.schedule(
            START,
            if self.reduced { self.settings.reduced_trigger_delay } else { self.settings.trigger_delay },
        );
    }
    fn present(&mut self, by_hold: bool) {
        if self.presented {
            return;
        }
        self.opened = true;
        self.presented = true;
        self.caption_limited = !self.morph.at_rest();
        self.opened_by_hold = by_hold;
        self.remove(PRESS);
        self.press.place(self.press.value);
        self.source_give.release(self.settings.source_stretch_release_spring);
        self.schedule_start();
    }
    fn end_touch(&mut self) {
        self.touch = IDLE;
        for kind in [HOLD, HIGHLIGHT, LATE_GLOW, OUTSIDE_TAP] {
            self.remove(kind);
        }
    }
    fn dismiss(&mut self) {
        if !self.presented {
            return;
        }
        self.presented = false;
        self.caption_limited = !self.morph.at_rest();
        self.dismissed = true;
        self.end_touch();
        self.set_row(-1);
        self.release();
        self.glow_opacity.move_to(0., self.settings.highlight_fade_spring);
        self.schedule_start();
    }
    fn select(&mut self, row: isize) {
        if !self.presented || row < 0 || row >= self.row_count {
            return;
        }
        self.selection = row;
        self.highlighted_row = -1;
        self.highlight_opacity.place(0.);
        self.dismiss();
    }
    fn down(&mut self, p: Point) {
        self.cancel();
        self.finger = p;
        self.touch_origin = p;
        self.drag_origin = p;
        self.velocity = Point::default();
        if self.presented {
            if contains(self.rect(), p) {
                self.touch = TRACKING;
                self.schedule(HIGHLIGHT, self.settings.highlight_delay);
                self.begin_glow();
                self.follow(1.);
            } else {
                self.touch = OUTSIDE;
                self.schedule(OUTSIDE_TAP, self.settings.outside_tap_limit);
            }
        } else {
            let b = self.morph.source;
            if (p.x - b.mid_x()).hypot(p.y - b.mid_y()) <= b.width() / 2. {
                self.touch = BUTTON;
                self.halo.place(self.settings.halo_scale);
                self.schedule(PRESS, self.settings.press_delay);
                self.schedule(HOLD, self.settings.hold_delay);
            }
        }
    }
    fn moved(&mut self, p: Point) {
        let before = self.finger;
        self.finger = p;
        match self.touch {
            OUTSIDE => {
                if (p.x - self.touch_origin.x).hypot(p.y - self.touch_origin.y) > self.settings.drag_slop {
                    self.dismiss();
                }
            }
            BUTTON => {
                if !self.within_slop(p) {
                    self.remove(HOLD);
                }
                self.follow(1.);
            }
            HOLDING | TRACKING => {
                if self.touch == HOLDING {
                    if self.within_slop(p) {
                        return;
                    }
                    self.touch = TRACKING;
                    self.drag_origin = p;
                    self.begin_glow();
                } else {
                    let smoothing = self.settings.stretch_velocity_smoothing;
                    if smoothing > 0. {
                        self.velocity.x += (p.x - before.x) / smoothing;
                        self.velocity.y += (p.y - before.y) / smoothing;
                    }
                    if self.within_slop(p) && self.scheduled(HIGHLIGHT) {
                        self.follow(1.);
                        return;
                    }
                }
                self.remove(HIGHLIGHT);
                self.set_row(self.row(p));
                self.follow(1.);
            }
            _ => (),
        }
    }
    fn up(&mut self, p: Point) {
        self.finger = p;
        let ended = self.touch;
        self.touch = IDLE;
        match ended {
            BUTTON => {
                self.remove(HOLD);
                self.end_glow();
                self.release();
                if self.within_slop(p) {
                    self.present(false);
                } else {
                    self.remove(PRESS);
                    self.press.move_to(1., self.settings.release_spring);
                }
            }
            TRACKING | HOLDING => {
                self.end_glow();
                self.remove(HIGHLIGHT);
                self.remove(LATE_GLOW);
                self.release();
                self.glow_opacity.move_to(0., self.settings.highlight_fade_spring);
                let row = self.row(p);
                if ended == TRACKING && row >= 0 {
                    self.select(row);
                } else {
                    self.set_row(-1);
                }
            }
            OUTSIDE => {
                self.remove(OUTSIDE_TAP);
                self.dismiss();
            }
            _ => (),
        }
    }
    fn cancel(&mut self) {
        if self.touch == IDLE {
            return;
        }
        self.end_touch();
        if !self.presented {
            self.remove(PRESS);
            self.press.move_to(1., self.settings.release_spring);
        }
        self.end_glow();
        self.set_row(-1);
        self.release();
        self.glow_opacity.move_to(0., self.settings.highlight_fade_spring);
    }
    fn advance(&mut self, delta: f64) {
        let end = self.time + max(0., delta);
        while self.scheduled != 0 {
            let mut next = None;
            let mut when = f64::INFINITY;
            for (kind, &at) in self.deadlines.iter().enumerate() {
                if self.scheduled(kind) && at < when {
                    next = Some(kind);
                    when = at;
                }
            }
            let Some(kind) = next else { break };
            if when > end + 1e-9 {
                break;
            }
            self.integrate(max(0., when - self.time));
            self.remove(kind);
            self.fire(kind);
        }
        self.integrate(max(0., end - self.time));
    }
    fn integrate(&mut self, mut left: f64) {
        loop {
            let moving = self.velocity != Point::default();
            let step = if moving { min(left, 1. / 240.) } else { left };
            let smoothing = self.settings.stretch_velocity_smoothing;
            let kept = if moving && smoothing > 0. { (-step / smoothing).exp() } else { 0. };
            if moving && step > 0. {
                self.follow(smoothing * (1. - kept) / step);
            }
            let previous = self.time;
            self.time += step;
            self.morph.advance(step);
            let elapsed = self.time - previous;
            for v in self.values() {
                v.advance(elapsed);
            }
            self.menu_give.advance(self.time - previous);
            self.source_give.advance(self.time - previous);
            let change = if self.caption_limited { self.settings.caption_rate * step } else { 1. };
            let fade = if self.morph.presented {
                self.settings.caption_opening_fade
            } else {
                self.settings.caption_closing_fade
            };
            let target = unit((fade.y - self.morph.progress.value) / (fade.y - fade.x));
            self.caption += min(change, max(-change, target - self.caption));
            if moving {
                self.velocity.x *= kept;
                self.velocity.y *= kept;
                if self.velocity.x.hypot(self.velocity.y) < 1.
                    || !self.velocity.x.is_finite()
                    || !self.velocity.y.is_finite()
                {
                    self.velocity = Point::default();
                    self.follow(1.);
                }
            }
            left -= step;
            if left <= 0. {
                break;
            }
        }
    }
    fn fire(&mut self, kind: usize) {
        let s = &self.settings;
        match kind {
            PRESS => {
                let w = self.morph.source.width();
                if !self.reduced {
                    self.press.move_to((w + s.press_growth) / w, s.press_spring);
                }
                if self.touch != IDLE {
                    self.press_glow.move_to(1., s.glow_in_spring);
                }
            }
            OUTSIDE_TAP if self.touch == OUTSIDE => self.touch = IDLE,
            HOLD if self.touch == BUTTON => {
                self.touch = HOLDING;
                self.present(true);
            }
            START => self.start(),
            HIGHLIGHT if self.touch == TRACKING => self.set_row(self.row(self.finger)),
            LATE_GLOW if !self.within_slop(self.finger) => {
                self.glow_size.move_to(s.touch_glow_late_size, s.touch_glow_late_spring);
                self.glow_opacity.move_to(s.touch_glow_late_opacity, s.touch_glow_late_spring);
            }
            _ => (),
        }
    }
    fn destination(&self) -> Rect {
        self.shifted(if self.reduced { 0. } else { self.anchor.value })
    }
    fn start(&mut self) {
        let presented = self.presented;
        if presented == self.morph.presented {
            if !presented {
                self.press.move_to(1., self.settings.release_spring);
            }
            return;
        }
        let s = &self.morph.settings;
        let rest = self.morph.at_rest();
        if presented {
            let target = if self.opened_by_hold { self.settings.press_growth / 2. } else { 0. };
            if rest {
                self.anchor.place(target);
            } else {
                self.anchor.move_to(target, s.main_eject_spring.scaled(s.speed));
            }
            self.end_glow();
        } else {
            self.press.move_to(1., s.main_absorb_spring.scaled(s.speed));
        }
        self.morph.destination = self.destination();
        if !rest {
            self.caption_limited = true;
        }
        self.morph.present(presented);
        let s = &self.settings;
        if presented {
            self.menu_alpha.move_to(1., s.reduced_menu_in_spring);
            self.source_alpha.move_to(0., s.reduced_source_out_spring);
        } else {
            self.menu_alpha.move_to(0., s.reduced_menu_out_spring);
            self.source_alpha.move_to(1., s.reduced_source_in_spring);
        }
    }
    fn end_glow(&mut self) {
        if self.press_glow.value > 0. || self.press_glow.target > 0. {
            self.press_glow.move_to(0., self.settings.glow_out_spring);
            self.halo.move_to(self.settings.halo_release_scale, self.settings.glow_out_spring);
        }
    }
    fn begin_glow(&mut self) {
        self.glow_size.place(self.settings.touch_glow_size);
        self.glow_opacity.move_to(self.settings.touch_glow_opacity, self.settings.glow_in_spring);
        self.schedule(LATE_GLOW, self.settings.touch_glow_late_delay);
    }
    fn set_row(&mut self, row: isize) {
        if row == self.highlighted_row {
            return;
        }
        if row >= 0 {
            let top = self.settings.row_inset.height + row as f64 * self.settings.row_height;
            if self.highlighted_row < 0 {
                self.highlight_top.place(top);
            } else {
                self.highlight_top.move_to(top, self.settings.highlight_slide_spring);
            }
        }
        self.highlight_opacity.move_to(if row < 0 { 0. } else { 1. }, self.settings.highlight_fade_spring);
        self.highlighted_row = row;
    }
    fn follow(&mut self, share: f64) {
        if self.reduced {
            return;
        }
        let s = &self.settings;
        let give = |finger: f64, origin: f64, lead: f64, center: f64, size: f64, reach: f64, range: f64| {
            let travel = s.stretch_travel;
            let distance = finger - center;
            let edge = max(0., distance.abs() - reach) / range;
            let band = max(0., edge * size - distance.abs() / travel);
            ((finger - origin + lead) / travel, if distance < 0. { -band } else { band })
        };
        if self.touch == TRACKING && self.presented {
            let r = self.rect();
            let lead = s.stretch_lead * share;
            let x = give(
                self.finger.x,
                self.drag_origin.x,
                self.velocity.x * lead,
                r.mid_x(),
                r.width(),
                r.width() / 2. - s.stretch_margin,
                s.stretch_range,
            );
            let y = give(
                self.finger.y,
                self.drag_origin.y,
                self.velocity.y * lead,
                r.mid_y(),
                r.height(),
                r.height() / 2. - s.stretch_margin,
                s.stretch_range,
            );
            self.menu_give.follow(x, y, s.stretch_drag_spring, s.stretch_track_spring);
        } else if self.touch == BUTTON && !self.presented {
            let r = self.morph.source;
            let x = give(
                self.finger.x,
                self.touch_origin.x,
                0.,
                r.mid_x(),
                r.width(),
                s.source_stretch_slack,
                s.source_stretch_range,
            );
            let y = give(
                self.finger.y,
                self.touch_origin.y,
                0.,
                r.mid_y(),
                r.height(),
                s.source_stretch_slack,
                s.source_stretch_range,
            );
            self.source_give.follow(x, y, s.source_stretch_spring, s.source_stretch_spring);
        }
    }
    fn release(&mut self) {
        self.velocity = Point::default();
        self.menu_give.release(self.settings.stretch_release_spring);
        self.source_give.release(self.settings.source_stretch_release_spring);
    }
    pub fn act(&mut self, action: u8, p: Point, row: isize, delta: f64) {
        self.opened = false;
        self.dismissed = false;
        self.selection = -1;
        match action {
            0 => self.present(false),
            1 => self.dismiss(),
            2 => {
                if self.presented {
                    self.dismiss();
                } else {
                    self.present(false);
                }
            }
            3 => self.select(row),
            4 => self.down(p),
            5 => self.moved(p),
            6 => self.up(p),
            7 => self.cancel(),
            8 if delta.is_finite() => self.advance(delta),
            _ => (),
        }
    }
    pub fn touching(&self) -> bool {
        self.touch != IDLE
    }
    pub fn frame(&self) -> MenuFrame {
        let menu = self.destination;
        let b = self.morph.source;
        let side = min(b.width(), b.height());
        let mut out = MenuFrame::default();
        let m = &mut out.morph;
        if self.reduced {
            let shape = |r: Rect, radius: f64| Shape {
                center: Point { x: r.mid_x(), y: r.mid_y() },
                size: r.size,
                radius,
                scale: 1.,
            };
            *m = MorphFrame {
                progress: if self.morph.presented { 1. } else { 0. },
                shape: shape(menu, self.morph.destination_radius),
                source: shape(b, side / 2.),
                lens_scale: 1.,
                presence: 1.,
                retention: 1.,
                elevation: 1.,
                ..MorphFrame::default()
            };
            out.menu_opacity = unit(self.menu_alpha.value);
            out.source_opacity = unit(self.source_alpha.value);
            out.shows_menu = out.menu_opacity > 0.002;
            out.shows_source = out.source_opacity > 0.002;
            out.menu_content_opacity = 1.;
            out.source_content_opacity = 1.;
            out.caption_opacity = 1. - out.menu_opacity;
        } else {
            *m = self.morph.frame(self.destination());
            let base = self.press.value;
            m.source.scale = max(0., base - (base - self.morph.settings.growing_intermediate_shape_ratio) * m.progress);
            let rest = self.morph.at_rest();
            out.shows_menu = self.morph.presented || !rest;
            out.shows_source = !self.morph.presented || !rest;
            out.menu_opacity = 1.;
            out.source_opacity = 1.;
            out.menu_content_opacity = unit(m.progress);
            out.source_content_opacity = unit(1. - m.progress);
            out.menu_content_blur = 1. - m.progress;
            out.source_content_blur = m.progress;
            out.caption_opacity = if out.shows_menu { self.caption } else { 1. };
        }
        let scale = self.menu_give.scale(1., menu.size);
        out.stretch = scale;
        let pull = self.menu_give.offset();
        let r = self.rect();
        let stretched = |p: Point| Point {
            x: r.mid_x() + (p.x - r.mid_x() + pull.x) * scale.width,
            y: r.mid_y() + (p.y - r.mid_y() + pull.y) * scale.height,
        };
        m.shape.center = stretched(m.shape.center);
        m.shape.size.width *= scale.width;
        m.shape.size.height *= scale.height;
        if self.presented {
            m.source.center = stretched(m.source.center);
        }
        if !self.reduced {
            let given = self.source_give.scale(m.source.scale, b.size);
            let offset = self.source_give.offset();
            m.source.center.x += offset.x * given.width;
            m.source.center.y += offset.y * given.height;
            m.source.size = Size { width: b.size.width * given.width, height: b.size.height * given.height };
            m.source.radius = side * min(given.width, given.height) / 2.;
        }
        let inset = self.settings.row_inset.width;
        out.highlight = Rect::new(inset, self.highlight_top.value, r.width() - 2. * inset, self.settings.row_height);
        out.highlight_opacity = unit(self.highlight_opacity.value);
        out.touch_glow_center = Point {
            x: min(max(self.finger.x, r.min_x()), r.max_x()) - r.min_x(),
            y: min(max(self.finger.y, r.min_y()), r.max_y()) - r.min_y(),
        };
        out.touch_glow_size = self.glow_size.value;
        out.touch_glow_opacity = unit(self.glow_opacity.value);
        out.press_glow = unit(self.press_glow.value);
        out.halo_scale = self.halo.value;
        out
    }
}
