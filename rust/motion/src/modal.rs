use crate::curve::{spring_remaining, spring_response};
use crate::number::{max, min};
use crate::{Point, Rect, Size};

pub const SAMPLE_RATE: f64 = 120.;
pub const MAX_DURATION: f64 = 1.5;
pub const GEOMETRY_TOLERANCE: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub omega: f64,
    pub damping: f64,
}
impl Spring {
    pub const fn new(omega: f64, damping: f64) -> Self {
        Self { omega, damping }
    }
    pub fn remaining(self, t: f64) -> f64 {
        spring_remaining(self.omega, self.damping, t)
    }
    fn turn(self) -> f64 {
        self.omega * (1. - self.damping * self.damping).sqrt()
    }
    pub fn impulse(self, t: f64) -> f64 {
        let Self { omega: w, damping: d } = self;
        if d < 1. {
            let turn = self.turn();
            (-d * w * t).exp() * (turn * t).sin() / turn
        } else {
            t * (-w * t).exp()
        }
    }
    pub fn remaining_velocity(self, t: f64) -> f64 {
        let Self { omega: w, damping: d } = self;
        if d < 1. {
            let turn = self.turn();
            let sine = (turn * t).sin();
            let rate = -(-d * w * t).exp() * w * w / turn;
            if cfg!(target_os = "linux") && sine.is_nan() { sine } else { rate * sine }
        } else {
            -w * w * t * (-w * t).exp()
        }
    }
    pub fn impulse_velocity(self, t: f64) -> f64 {
        let Self { omega: w, damping: d } = self;
        if d < 1. {
            let turn = self.turn();
            (-d * w * t).exp() * ((turn * t).cos() - d * w / turn * (turn * t).sin())
        } else {
            (1. - w * t) * (-w * t).exp()
        }
    }
}
pub type Springs = [Spring; 3];
pub fn springs(opening: bool) -> Springs {
    if opening {
        [Spring::new(20.5, 0.82), Spring::new(22., 0.74), Spring::new(19., 0.76)]
    } else {
        [Spring::new(22., 1.), Spring::new(23., 1.), Spring::new(21., 1.)]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Channel {
    pub from: f64,
    pub to: f64,
    pub spring: Spring,
    pub tolerance: f64,
    pub initial_velocity: f64,
}
impl Channel {
    pub fn value(self, t: f64) -> f64 {
        self.to + (self.from - self.to) * self.spring.remaining(t) + self.initial_velocity * self.spring.impulse(t)
    }
    pub fn velocity(self, t: f64) -> f64 {
        (self.from - self.to) * self.spring.remaining_velocity(t)
            + self.initial_velocity * self.spring.impulse_velocity(t)
    }
    pub fn settling_time(self) -> f64 {
        settle(|t| (self.value(t) - self.to).abs() <= self.tolerance)
    }
}
fn settle(mut settled: impl FnMut(f64) -> bool) -> f64 {
    let step = 1. / SAMPLE_RATE;
    let mut time = MAX_DURATION;
    while time > 0. && settled(time) {
        time -= step;
    }
    min(MAX_DURATION, max(0., time + step))
}

#[derive(Clone, Debug)]
pub struct ModalMotion {
    channels: [Channel; 4],
    pub modal: Rect,
    pub duration: f64,
    start_size: Size,
    start_fraction: f64,
}
fn targets(r: Rect) -> [f64; 4] {
    [r.mid_x(), r.mid_y(), r.width(), r.height()]
}
impl ModalMotion {
    pub fn new(control: Rect, modal: Rect, opening: bool, starting_frame: Option<Rect>, springs: Springs) -> Self {
        let (start, end) = if opening { (control, modal) } else { (starting_frame.unwrap_or(modal), control) };
        Self::build(targets(start), end, [0.; 4], springs, modal, control.size, 0.)
    }
    fn build(
        from: [f64; 4],
        end: Rect,
        velocity: [f64; 4],
        springs: Springs,
        modal: Rect,
        start_size: Size,
        start_fraction: f64,
    ) -> Self {
        let to = targets(end);
        let [position, width, height] = springs;
        let springs = [position, position, width, height];
        let channels = std::array::from_fn(|i| Channel {
            from: from[i],
            to: to[i],
            initial_velocity: velocity[i],
            spring: springs[i],
            tolerance: GEOMETRY_TOLERANCE,
        });
        let duration = settle(|t| channels.iter().all(|c| (c.value(t) - c.to).abs() <= c.tolerance));
        Self { channels, duration, modal, start_size, start_fraction }
    }
    pub fn channels(&self) -> &[Channel; 4] {
        &self.channels
    }
    fn values(&self, t: f64) -> [f64; 4] {
        let [x, y, w, h] = self.channels;
        let response = |c: Channel| spring_response(c.spring.omega, c.spring.damping, t);
        let value = |c: Channel, (remaining, impulse): (f64, f64)| {
            c.to + (c.from - c.to) * remaining + c.initial_velocity * impulse
        };
        let position = response(x);
        [value(x, position), value(y, position), value(w, response(w)), value(h, response(h))]
    }
    pub fn can_retarget(&self, modal: Rect) -> bool {
        modal != self.modal && modal.width() >= 1. && modal.height() >= 1.
    }
    pub fn retargeted(&self, modal: Rect, elapsed: f64, springs: Springs) -> Self {
        let settled = elapsed >= self.duration;
        let from = if settled { self.channels.map(|c| c.to) } else { self.values(elapsed) };
        let velocity = if settled { [0.; 4] } else { self.channels.map(|c| c.velocity(elapsed)) };
        let size = content_size(Size { width: from[2], height: from[3] });
        Self::build(from, modal, velocity, springs, modal, size, self.size_fraction(size.width, size.height))
    }
    pub fn playback(&self, scale: f64) -> (f64, usize) {
        let play = max(0.0001, self.duration * scale);
        (play, ((play * SAMPLE_RATE).ceil() as usize).saturating_add(1).max(2))
    }
    pub fn sample(&self, fraction: f64) -> (Rect, f64) {
        let [x, y, w, h] =
            if fraction == 1. { self.channels.map(|c| c.to) } else { self.values(fraction * self.duration) };
        let (w, h) = (max(1., w), max(1., h));
        (Rect::new(x - w / 2., y - h / 2., w, h), self.size_fraction(w, h))
    }
    pub fn size_fraction(&self, w: f64, h: f64) -> f64 {
        let mut count = 0.;
        let mut sum = 0.;
        for (v, start, end) in
            [(w, self.start_size.width, self.modal.width()), (h, self.start_size.height, self.modal.height())]
        {
            if (end - start).abs() >= 1. {
                sum += (v - start) / (end - start);
                count += 1.;
            }
        }
        let progress = if count == 0. { 1. } else { max(0., min(1., sum / count)) };
        self.start_fraction + (1. - self.start_fraction) * progress
    }
}
pub fn elapsed(now: f64, begin: f64, scale: f64) -> f64 {
    max(0., (now - begin) / max(0.0001, scale))
}
pub fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    if b > a {
        let t = max(0., min(1., (x - a) / (b - a)));
        t * t * (3. - 2. * t)
    } else if x < a {
        0.
    } else {
        1.
    }
}
pub fn content_size(s: Size) -> Size {
    Size { width: max(1., s.width), height: max(1., s.height) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners<T> {
    pub bottom_left: T,
    pub bottom_right: T,
    pub top_right: T,
    pub top_left: T,
}
impl Corners<bool> {
    pub fn mask(bits: u8) -> Self {
        Self {
            bottom_left: bits & 1 != 0,
            bottom_right: bits & 2 != 0,
            top_right: bits & 8 != 0,
            top_left: bits & 4 != 0,
        }
    }
    pub fn radii(self, rounded: f64, square: f64) -> Corners<f64> {
        let r = |corner: bool| if corner { rounded } else { square };
        Corners {
            bottom_left: r(self.bottom_left),
            bottom_right: r(self.bottom_right),
            top_right: r(self.top_right),
            top_left: r(self.top_left),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct ModalMorphStyle {
    pub corner_radius: f64,
    pub control_corner_radius: f64,
    pub control_corners: Corners<bool>,
    pub border_width: f64,
    pub background_alpha: Option<f64>,
    pub has_control: bool,
    pub shadow_opacity: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub frame: Rect,
    pub viewport: Rect,
    pub area: f64,
}
pub fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    if a.is_null() || b.is_null() {
        return None;
    }
    let span = |a0, a1, aw, b0, b1, bw| {
        let lo = max(a0, b0);
        let hi = min(a1, b1);
        let length = if !cfg!(target_vendor = "apple") && lo == a0 && hi == a1 {
            aw
        } else if !cfg!(target_vendor = "apple") && lo == b0 && hi == b1 {
            bw
        } else {
            hi - lo
        };
        (lo, length)
    };
    let (x, width) = span(a.min_x(), a.max_x(), a.width(), b.min_x(), b.max_x(), b.width());
    let (y, height) = span(a.min_y(), a.max_y(), a.height(), b.min_y(), b.max_y(), b.height());
    (width >= 0. && height >= 0.).then_some(Rect::new(x, y, width, height))
}
fn area(a: Rect, b: Rect) -> f64 {
    intersection(a, b).map_or(0., |r| r.width() * r.height())
}
impl Landing {
    pub fn new(frame: Rect, viewport: Rect) -> Self {
        Self { frame, viewport, area: area(viewport, frame) }
    }
    pub fn offset(self, center: Point) -> Point {
        Point { x: center.x - self.frame.mid_x(), y: center.y - self.frame.mid_y() }
    }
    pub fn coverage(self, p: Point) -> f64 {
        if self.area > 0. { area(self.viewport, self.frame.moved(p.x, p.y)) / self.area } else { 1. }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct ModalMorphFrame {
    pub fraction: f64,
    pub rect: Rect,
    pub radius: f64,
    pub radii: Corners<f64>,
    pub control_corner_radius: f64,
    pub control_corners: Corners<bool>,
    pub shadow_opacity: f64,
    pub border_width: f64,
    pub background_opacity: f64,
    pub dim_opacity: f64,
    pub control_size: Size,
    pub control_opacity: f64,
    pub content_position: Point,
    pub content_scale: f64,
    pub content_opacity: f64,
    pub landing_offset: Option<Point>,
}
impl ModalMorphFrame {
    pub fn bounds(self) -> Rect {
        Rect { origin: Point::default(), size: self.rect.size }
    }
    pub fn control_bounds(self) -> Rect {
        Rect { origin: Point::default(), size: self.control_size }
    }
    pub fn control_position(self) -> Point {
        Point { x: self.rect.width() / 2., y: self.rect.height() / 2. }
    }
    pub fn position(self, anchor: Point) -> Point {
        Point {
            x: self.rect.min_x() + anchor.x * self.rect.width(),
            y: self.rect.min_y() + anchor.y * self.rect.height(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Morph {
    pub control: Rect,
    pub style: ModalMorphStyle,
    pub content_size: Size,
    pub anchor: Point,
    pub landing: Option<Landing>,
}
impl Morph {
    pub fn frames<'a>(
        &'a self,
        motion: &'a ModalMotion,
        count: usize,
    ) -> impl DoubleEndedIterator<Item = ModalMorphFrame> + 'a {
        (0..count).map(move |i| self.frame(motion, i as f64 / count.saturating_sub(1) as f64))
    }
    pub fn frame(&self, motion: &ModalMotion, fraction: f64) -> ModalMorphFrame {
        self.converted_frame(motion, fraction, |p| p)
    }
    pub fn converted_frame(
        &self,
        motion: &ModalMotion,
        fraction: f64,
        convert: impl FnOnce(Point) -> Point,
    ) -> ModalMorphFrame {
        let (rect, p) = motion.sample(fraction);
        let (w, h) = (rect.width(), rect.height());
        let s = self.style;
        let landing_offset = self.landing.map(|l| l.offset(convert(Point { x: rect.mid_x(), y: rect.mid_y() })));
        let paper = if let Some((l, o)) = self.landing.zip(landing_offset) {
            1. - (1. - smoothstep(0.015, 0.23, p)) * smoothstep(0.7, 1., l.coverage(o))
        } else if s.has_control {
            smoothstep(0.05, 0.2, p)
        } else {
            1.
        };
        let content = self.content_size;
        let scale = if s.background_alpha == Some(0.) {
            min(w / content.width, h / content.height)
        } else {
            max(w / motion.modal.width(), h / motion.modal.height())
        };
        let (width, height) = (content.width * scale, content.height * scale);
        let limit = min(w, h) / 2.;
        let radius = min(limit, s.control_corner_radius + (s.corner_radius - s.control_corner_radius) * p);
        let square = max(0., min(limit, s.corner_radius * p));
        let alpha = if s.has_control { smoothstep(0.05, 0.4, p) } else { 1. };
        ModalMorphFrame {
            fraction,
            rect,
            radius,
            radii: s.control_corners.radii(radius, square),
            control_corner_radius: s.control_corner_radius,
            control_corners: s.control_corners,
            shadow_opacity: s.shadow_opacity * s.background_alpha.unwrap_or(1.) * smoothstep(0., 0.2, p) * paper,
            border_width: s.border_width * smoothstep(0., 0.3, p) * paper,
            background_opacity: paper,
            dim_opacity: smoothstep(0.1, 1., p),
            control_size: Size { width: min(self.control.width(), w), height: min(self.control.height(), h) },
            control_opacity: 1. - alpha,
            content_position: Point {
                x: (w - width) / 2. + self.anchor.x * width,
                y: (h - height) / 2. + self.anchor.y * height,
            },
            content_scale: scale,
            content_opacity: if self.landing.is_some() { smoothstep(0.08, 0.5, p) } else { alpha },
            landing_offset,
        }
    }
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub struct Finish {
    pub shows_modal: bool,
    pub removes_bubble: bool,
}
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Stop {
    Outdated,
    Waits,
    Finishes,
}

pub struct ModalMorphRun {
    opening: bool,
    lands_live: bool,
    finished: bool,
    motion: Option<ModalMotion>,
    generation: u64,
}
impl ModalMorphRun {
    pub fn new(opening: bool, lands_live: bool) -> Self {
        Self { opening, lands_live, finished: false, motion: None, generation: 0 }
    }
    pub fn moves_content(s: Size) -> bool {
        s.width >= 1. && s.height >= 1.
    }
    pub fn can_start(reduced: bool, content: bool, control: Rect, modal: Rect) -> bool {
        !reduced && content && [control, modal].iter().all(|r| r.width() >= 1. && r.height() >= 1.)
    }
    pub fn is_opening(&self) -> bool {
        self.opening && !self.finished
    }
    pub fn play(&mut self, motion: ModalMotion) -> u64 {
        self.motion = Some(motion);
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }
    pub fn retargeted(&self, modal: Rect, springs: Springs, elapsed: impl FnOnce() -> f64) -> Option<ModalMotion> {
        let m = self.motion.as_ref()?;
        (self.is_opening() && m.can_retarget(modal)).then(|| m.retargeted(modal, elapsed(), springs))
    }
    pub fn stopped(&self, generation: u64) -> Stop {
        if generation != self.generation {
            Stop::Outdated
        } else if self.opening || self.lands_live {
            Stop::Finishes
        } else {
            Stop::Waits
        }
    }
    pub fn finish(&mut self) -> Option<Finish> {
        if self.finished {
            return None;
        }
        self.finished = true;
        Some(Finish { shows_modal: self.opening, removes_bubble: self.opening || self.lands_live })
    }
    pub fn cancel(&mut self) -> Option<Finish> {
        self.generation = self.generation.wrapping_add(1);
        self.finish()
    }
}
pub struct ModalMorphPlayer {
    morph: Morph,
    run: ModalMorphRun,
    start: Option<f64>,
    shown: Rect,
    playing: bool,
}
pub struct Tick {
    pub frame: ModalMorphFrame,
    pub finish: Option<Finish>,
    pub completed: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct PlayerConfig {
    pub opening: bool,
    pub control: Rect,
    pub modal: Rect,
    pub starting: Option<Rect>,
    pub size: Size,
    pub style: ModalMorphStyle,
    pub viewport: Option<Rect>,
    pub reduced: bool,
}

impl ModalMorphPlayer {
    pub fn new(config: PlayerConfig) -> Option<Self> {
        let PlayerConfig { opening, control, modal, starting, size, style, viewport, reduced } = config;
        if !ModalMorphRun::can_start(reduced, ModalMorphRun::moves_content(size), control, modal) {
            return None;
        }
        let morph = Morph {
            control,
            style,
            content_size: size,
            anchor: Point { x: 0.5, y: 0.5 },
            landing: viewport.map(|v| Landing::new(control, v)),
        };
        let mut run = ModalMorphRun::new(opening, viewport.is_some());
        let motion = ModalMotion::new(control, modal, opening, starting, springs(opening));
        let shown = motion.sample(0.).0;
        run.play(motion);
        Some(Self { morph, run, start: None, shown, playing: true })
    }
    pub fn presented_opening_frame(&self) -> Option<Rect> {
        self.run.is_opening().then_some(self.shown)
    }
    pub fn content_size(&self) -> Size {
        self.morph.content_size
    }
    pub fn first(&self) -> Option<ModalMorphFrame> {
        Some(self.morph.frame(self.run.motion.as_ref()?, 0.))
    }
    pub fn retarget(&mut self, modal: Rect, size: Size, now: f64) -> Option<ModalMorphFrame> {
        let next = self.run.retargeted(modal, springs(true), || self.start.map_or(0., |t| elapsed(now, t, 1.)))?;
        self.morph.content_size = content_size(size);
        self.start = None;
        self.run.play(next);
        let frame = self.first()?;
        self.shown = frame.rect;
        Some(frame)
    }
    pub fn advance(&mut self, now: f64) -> Option<Tick> {
        if !self.playing {
            return None;
        }
        let motion = self.run.motion.as_ref()?;
        let fraction = min(1., elapsed(now, *self.start.get_or_insert(now), 1.) / motion.playback(1.).0);
        let frame = self.morph.frame(motion, fraction);
        self.shown = frame.rect;
        let completed = fraction == 1.;
        self.playing = !completed;
        let finish =
            if completed && self.run.stopped(self.run.generation) == Stop::Finishes { self.run.finish() } else { None };
        Some(Tick { frame, finish, completed })
    }
    pub fn cancel(&mut self) -> Option<Finish> {
        let was_playing = std::mem::take(&mut self.playing);
        self.run.cancel().filter(|_| was_playing)
    }
}
pub const BLANK_SAMPLE_SIDE: usize = 8;
pub const BLANK_ALPHA_THRESHOLD: u8 = 8;
pub fn cg_screen_rect(rect: Rect, height: Option<f64>) -> Rect {
    Rect::new(rect.min_x(), height.unwrap_or(rect.max_y()) - rect.max_y(), rect.width(), rect.height())
}
pub fn snapshot_pixel_size(size: Size, scale: f64) -> Option<(usize, usize)> {
    let side = |n: f64| {
        let pixels = (n * scale).round();
        (pixels > 0. && pixels < isize::MAX as f64).then_some(pixels as usize)
    };
    Some((side(size.width)?, side(size.height)?))
}
pub fn is_mostly_blank(pixels: &[u8], width: usize, height: usize, stride: usize, threshold: u8) -> bool {
    let Some(row) = width.checked_mul(4) else { return false };
    if row == 0 || height == 0 || stride < row || pixels.len() < row || height - 1 > (pixels.len() - row) / stride {
        return false;
    }
    pixels.chunks(stride).take(height).all(|p| p[..row].chunks_exact(4).all(|pixel| pixel[3] < threshold))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeNode {
    pub size: Size,
    pub override_radius: Option<f64>,
    pub provided: Option<(f64, u64)>,
    pub layer_radius: f64,
    pub depth: usize,
}
fn scan(nodes: &[ShapeNode], threshold: f64, all: Option<u64>) -> (f64, u64) {
    let mut path = Vec::<(f64, u64)>::new();
    let mut blocked = None;
    let fold = |path: &mut Vec<(f64, u64)>| {
        if let Some(child) = path.pop()
            && let Some(parent) = path.last_mut()
        {
            if all.is_none() {
                parent.0 = max(parent.0, child.0)
            } else if child.0 > parent.0 {
                *parent = child
            }
        }
    };
    for (i, node) in nodes.iter().enumerate() {
        let d = node.depth;
        if blocked.is_some_and(|depth| d > depth) {
            continue;
        }
        blocked = None;
        if d > path.len() || (i > 0 && d == 0) {
            break;
        }
        while path.len() > d {
            fold(&mut path)
        }
        let side = min(node.size.width, node.size.height);
        if d > 0 && (side.is_nan() || threshold.is_nan() || side < threshold) {
            blocked = Some(d);
            continue;
        }
        if let Some(mask) = all
            && let Some(hit) = node.override_radius.map(|r| (max(0., min(r, side / 2.)), mask)).or(node.provided)
        {
            path.push(hit);
            blocked = Some(d);
            continue;
        }
        path.push((node.layer_radius, all.unwrap_or(0)));
    }
    while path.len() > 1 {
        fold(&mut path)
    }
    path.pop().unwrap_or((0., all.unwrap_or(0)))
}
pub fn largest_corner_radius(nodes: &[ShapeNode], smallest_side: f64) -> f64 {
    scan(nodes, smallest_side, None).0
}
pub fn control_shape(nodes: &[ShapeNode], all: u64, ratio: f64) -> (f64, u64) {
    let Some(root) = nodes.first() else { return (0., all) };
    let side = min(root.size.width, root.size.height);
    if side / 2. > 0. {
        let (r, c) = scan(nodes, side * ratio, Some(all));
        (min(side / 2., r), c)
    } else {
        (0., all)
    }
}
pub fn displayed_bounds(bounds: Rect, layer: Size, anchor: Point, [a, b, c, d, tx, ty]: [f64; 6]) -> Rect {
    let x = layer.width * (0.5 - anchor.x);
    let y = layer.height * (0.5 - anchor.y);
    if b.abs() < 0.001
        && c.abs() < 0.001
        && a > 0.
        && d > 0.
        && (a * x + c * y + tx - x).abs() < 1.
        && (b * x + d * y + ty - y).abs() < 1.
    {
        let dx = bounds.width() * (1. - a) / 2.;
        let dy = bounds.height() * (1. - d) / 2.;
        Rect::new(bounds.min_x() + dx, bounds.min_y() + dy, bounds.width() - 2. * dx, bounds.height() - 2. * dy)
    } else {
        bounds
    }
}
