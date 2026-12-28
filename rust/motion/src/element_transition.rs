use crate::number::{max, min};
use crate::{Curve, CurveKind, Point, Preset, Rect, Timing, directional_slide::DirectionalSlide};

fn over(elapsed: f64, curve: Curve) -> bool {
    elapsed >= curve.delay + curve.duration
}

fn played(mut curve: Curve) -> Curve {
    let duration = curve.playing_duration();
    if duration < f32::MAX as f64 {
        curve.duration = duration;
    }
    curve
}

pub fn sides(text: &str) -> (&str, Option<&str>) {
    if text == "none" {
        return ("none", Some("none"));
    }
    let (enter, exit) = text.split_once('|').unwrap_or((text, ""));
    (enter, (!exit.is_empty()).then_some(exit))
}
#[derive(Clone, Copy, Debug)]
pub struct Side<'a> {
    pub name: &'a str,
    pub scale: Option<f64>,
    pub duration: Option<f64>,
    pub timing: Option<Timing>,
    pub spring: bool,
    pub offset: Option<Point>,
    pub blur: Option<f64>,
    pub blur_duration: Option<f64>,
    pub sinks: bool,
    pub lifts: bool,
    pub immediate: bool,
}
impl<'a> Side<'a> {
    pub fn read(text: &'a str, number: impl Fn(&str) -> Option<f64>) -> Self {
        let mut effects = text.split('+');
        let motion = effects.next().unwrap_or("");
        let (kind, timing) = motion.split_once('/').unwrap_or((motion, ""));
        let (duration, curve) = timing.split_once('/').unwrap_or((timing, ""));
        let (name, scale) = kind.split_once('@').unwrap_or((kind, ""));
        let timing = match curve {
            "easeOutCirc" => Some(Timing::Bezier([0., 0.55, 0.45, 1.])),
            "linear" | "easeIn" | "easeOut" | "easeInOut" => Some(Timing::named(curve)),
            _ => None,
        };
        let mut side = Self {
            name,
            scale: number(scale),
            duration: number(duration),
            timing,
            spring: curve == "spring",
            offset: None,
            blur: None,
            blur_duration: None,
            sinks: false,
            lifts: false,
            immediate: text == "none",
        };
        for effect in effects {
            if effect == "below" {
                side.sinks = true
            } else if effect.starts_with("lift") {
                side.lifts = true
            } else if let Some(args) = effect.strip_prefix("blur") {
                let (radius, seconds) = args.split_once('/').map_or((args, None), |(a, b)| (a, Some(b)));
                side.blur = number(radius).map(|v| max(0., v));
                if let Some(seconds) = seconds {
                    side.blur_duration = number(seconds).map(|v| max(0., v))
                }
            } else if let Some((axis, value)) = effect.split_at_checked(1)
                && matches!(axis, "x" | "y")
                && let Some(n) = number(value).filter(|n| n.is_finite())
            {
                let n = n.clamp(-100000., 100000.);
                let offset = side.offset.get_or_insert_with(Point::default);
                if axis == "x" { offset.x = n } else { offset.y = n }
            }
        }
        side
    }
}

#[derive(Clone, Copy)]
pub struct Context {
    pub frame: Rect,
    pub container_width: Option<f64>,
    pub mirrored: bool,
    pub own: Option<Curve>,
    pub animation: f64,
    pub update_duration: f64,
    pub blur_limit: f64,
}

fn spring(mass: f64, stiffness: f64, damping: f64, length: Option<f64>, seconds: Option<f64>) -> Curve {
    let length = length.unwrap_or_else(|| {
        let ratio = damping / (2. * (mass * stiffness).sqrt());
        (1000. * (1. + ratio / (1. - ratio * ratio).sqrt())).ln() * 2. * mass / damping
    });
    Curve::new(CurveKind::Spring { mass, stiffness, damping, spring_duration: length }, seconds.unwrap_or(length), 0.)
}
fn soft(seconds: f64) -> Curve {
    spring(3., 1000., 500., Some(0.5), Some(seconds))
}
fn stiff(seconds: f64) -> Curve {
    spring(5., 900., 88., None, Some(seconds))
}
fn timed(t: Timing, seconds: f64) -> Curve {
    Curve::new(
        match t {
            Timing::Preset(p) => CurveKind::Preset(p),
            Timing::Bezier(v) => CurveKind::Bezier(v),
        },
        seconds,
        0.,
    )
}

impl Context {
    fn timing(self, side: Side<'_>) -> (f64, Curve) {
        let duration = side.duration.unwrap_or(match side.name {
            "softGrow" | "softGrowHold" | "softShrink" | "nativeSoftGrow" | "nativeSoftShrink" => 0.3,
            _ if self.animation > 0. => self.animation,
            _ => 0.2,
        });
        let own = if side.duration.is_none() { self.own.map(|c| c.kind) } else { None };
        let timing = side.timing.unwrap_or(match own {
            Some(CurveKind::Preset(p)) => Timing::Preset(p),
            Some(CurveKind::Bezier(v)) => Timing::Bezier(v),
            _ => Timing::Preset(Preset::EaseInOut),
        });
        (duration, timed(timing, duration))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub opacity: f64,
    pub scale: f64,
    pub offset: Point,
    pub blur_own: f64,
    pub blur_radius: f64,
}
impl Pose {
    pub fn blur(self, base: f64, limit: f64) -> f64 {
        min(limit, max(0., base * self.blur_own + self.blur_radius))
    }

    pub fn since(self, drawn: Self) -> Self {
        let scale = self.scale / drawn.scale;
        Self {
            opacity: self.opacity / drawn.opacity,
            scale,
            offset: Point { x: self.offset.x - scale * drawn.offset.x, y: self.offset.y - scale * drawn.offset.y },
            ..self
        }
    }
}

#[derive(Clone, Copy)]
struct Span<const N: usize> {
    from: [f64; N],
    to: [f64; N],
    curve: Curve,
    start: f64,
}
impl<const N: usize> Span<N> {
    fn new(from: [f64; N], to: [f64; N], curve: Curve, start: f64) -> Self {
        Self { from, to, curve: played(curve), start }
    }
    fn value(self, time: f64) -> [f64; N] {
        let p = self.curve.progress(time - self.start);
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * p)
    }
    fn active(self, time: f64) -> bool {
        !over(time - self.start, self.curve)
    }
    fn end(self) -> f64 {
        self.start + self.curve.delay + self.curve.duration
    }
}
#[derive(Clone, Default)]
pub struct Moving {
    opacity: Option<Span<1>>,
    scale: Option<Span<1>>,
    blur: Option<Span<2>>,
    shifts: Vec<Span<2>>,
    exit: Option<(f64, Curve)>,
    held: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnteringOpacity {
    curve: Curve,
    start: f64,
    drawn: f64,
}

impl EnteringOpacity {
    pub fn factor(self, time: f64) -> f64 {
        let alpha = |time| self.curve.progress(time - self.start).clamp(0., 1.);
        let from = alpha(self.drawn);
        if time > self.drawn && from > 0. { alpha(time) / from } else { 1. }
    }
}

impl Moving {
    pub fn fade_in(&self, drawn: f64) -> Option<EnteringOpacity> {
        self.opacity.filter(|s| s.from == [0.] && s.to == [1.] && s.active(drawn))
            .map(|s| EnteringOpacity { curve: s.curve, start: s.start, drawn })
    }

    pub fn pose(&self, time: f64) -> Pose {
        let mut offset = self.held;
        for shift in &self.shifts {
            let [x, y] = shift.value(time);
            offset.x += x;
            offset.y += y
        }
        let [blur_own, blur_radius] = self.blur.map_or([1., 0.], |s| s.value(time));
        Pose {
            opacity: max(0., min(1., self.opacity.map_or(1., |s| s.value(time)[0]))),
            scale: max(0., self.scale.map_or(1., |s| s.value(time)[0])),
            offset,
            blur_own,
            blur_radius,
        }
    }
    pub fn interval(&self) -> Option<[f64; 2]> {
        if self.blur.is_some() { return None; }
        let start = self.exit.map(|(at, _)| at).or_else(|| {
            [self.opacity.map(|s| s.start), self.scale.map(|s| s.start)].into_iter()
                .flatten().chain(self.shifts.iter().map(|s| s.start)).reduce(f64::min)
        })?;
        Some([start, self.end()])
    }

    pub fn has_constant_offset(&self) -> bool {
        self.shifts.is_empty() && self.held.x.is_finite() && self.held.y.is_finite()
    }

    pub fn travels(&self) -> bool {
        self.scale.is_some() || self.blur.is_some() || !self.shifts.is_empty() || self.held != Point::default()
    }
    pub fn moves(&self, time: f64) -> bool {
        if let Some((at, c)) = self.exit {
            return !over(time - at, c);
        }
        self.opacity.is_some_and(|s| s.active(time))
            || self.scale.is_some_and(|s| s.active(time))
            || self.blur.is_some_and(|s| s.active(time))
            || self.shifts.iter().any(|s| s.active(time))
    }
    pub fn end(&self) -> f64 {
        if let Some((at, c)) = self.exit {
            return at + c.delay + c.duration;
        }
        let shifts = self.shifts.iter().map(|s| s.end());
        [self.opacity.map(Span::end), self.scale.map(Span::end), self.blur.map(Span::end)].into_iter().flatten().chain(shifts).fold(f64::NEG_INFINITY, f64::max)
    }
    pub fn carry(&mut self, way: Point, passed: Point, origin: Point, previous: Point) {
        if way != passed {
            self.held.x += way.x - passed.x - origin.x + previous.x;
            self.held.y += way.y - passed.y - origin.y + previous.y
        }
    }
    pub fn fade_out(&mut self, curve: Curve, time: f64) {
        let from = self.opacity.map_or([1.], |s| if s.active(time) { s.value(time) } else { s.to });
        if self.opacity.is_none_or(|s| s.to != [0.]) {
            self.opacity = Some(Span::new(from, [0.], curve, time))
        }
        self.exit = Some((time, played(curve)));
    }

    fn shift(&mut self, p: Point, curve: Curve, time: f64, enter: bool) {
        let v = [p.x, p.y];
        let (from, to) = if enter { (v, [0.; 2]) } else { ([0.; 2], v) };
        if from != to {
            self.shifts.push(Span::new(from, to, curve, time))
        }
    }
    pub fn entering(s: Side<'_>, c: Context, time: f64) -> Self {
        let mut m = Self::default();
        if s.name == "none" {
            return m;
        }
        let (d, side) = c.timing(s);
        let out = |t| Curve::named("easeOut", t, 0.);
        let plain = |t| Curve::named("linear", t, 0.);
        let offset_curve = if s.spring { soft(max(0.001, d)) } else { side };
        let slide = DirectionalSlide::named(s.name);
        let (scale, fade) = if let Some(slide) = slide {
            m.shift(slide.offset(s.scale, c.frame.size, true), offset_curve, time, true);
            (None, slide.fades.then_some(if s.spring { out(d) } else { side }))
        } else {
            match s.name {
                "softGrow" | "softGrowHold" | "nativeSoftGrow" => {
                    (Some((s.scale.unwrap_or(0.1), soft(d))), Some(out(0.2)))
                }
                "grow" => (Some((s.scale.unwrap_or(0.2), side)), Some(side)),
                "springGrow" => (Some((s.scale.unwrap_or(0.2), stiff(d))), Some(side)),
                "fade" | "opacity" => (
                    None,
                    Some(if s.spring {
                        offset_curve
                    } else if s.timing.is_some() || s.duration.is_some() {
                        side
                    } else {
                        c.own.unwrap_or_else(|| plain(max(0.2, c.update_duration)))
                    }),
                ),
                "scale" | "pop" => (Some((0.6, spring(1., 100., 14., None, None))), Some(plain(0.2))),
                "bounce" => (Some((s.scale.unwrap_or(0.1), stiff(0.3))), Some(out(0.2))),
                "slideLeading" => {
                    let x = if c.mirrored {
                        c.container_width.unwrap_or(c.frame.max_x()) - c.frame.min_x()
                    } else {
                        -c.frame.max_x()
                    };
                    m.shift(Point { x, y: 0. }, out(0.2), time, true);
                    (None, Some(out(0.2)))
                }
                "slide" => {
                    m.shift(Point { x: 0., y: 12. }, out(0.25), time, true);
                    (None, Some(plain(0.25)))
                }
                _ => (None, (c.update_duration > 0.).then(|| out(c.update_duration))),
            }
        };
        if let Some((v, k)) = scale
            && v != 1.
        {
            m.scale = Some(Span::new([v], [1.], k, time))
        }
        m.opacity = fade.map(|k| Span::new([0.], [1.], k, time));
        if let Some(v) = s.blur.filter(|&v| v > 0.) {
            m.blur = Some(Span::new([0., min(v, c.blur_limit)], [1., 0.], s.blur_duration.map_or(side, out), time))
        }
        if let Some(offset) = s.offset.filter(|p| *p != Point::default()) {
            m.shift(
                offset,
                if s.duration.is_none() && !s.spring { c.own.unwrap_or(offset_curve) } else { offset_curve },
                time,
                true,
            )
        }
        m
    }
    pub fn leaving(&mut self, s: Side<'_>, c: Context, time: f64) -> bool {
        if s.immediate {
            return false;
        }
        let p = self.pose(time);
        let (d, side) = c.timing(s);
        let paced = if s.spring { soft(max(0.001, d)) } else { side };
        let out = |t| Curve::named("easeOut", t, 0.);
        let slide = DirectionalSlide::named(s.name);
        let (scale, fade) = if let Some(slide) = slide {
            self.shift(slide.offset(s.scale, c.frame.size, true), paced, time, false);
            self.exit = Some((time, paced));
            (None, slide.fades.then_some(if s.spring { out(d) } else { side }))
        } else {
            if let Some(offset) = s.offset.filter(|p| *p != Point::default()) {
                self.shift(offset, side, time, false);
                self.exit = Some((time, side))
            }
            match s.name {
                "softShrink" | "nativeSoftShrink" => {
                    (Some((s.scale.unwrap_or(0.1), soft(max(0.001, d)))), Some(out(0.2)))
                }
                "softGrow" | "softGrowHold" | "nativeSoftGrow" => (None, Some(out(0.2))),
                "shrink" => (Some((s.scale.unwrap_or(0.2), side)), Some(paced)),
                "springShrink" => (Some((s.scale.unwrap_or(0.2), stiff(max(0.001, d)))), Some(paced)),
                _ => (None, Some(paced)),
            }
        };
        if let Some(k) = fade {
            self.fade_out(k, time)
        }
        if let Some((to, k)) = scale
            && self.scale.map_or([1.], |s| s.to) != [to]
        {
            self.scale = Some(Span::new(
                self.scale.map_or([1.], |s| if s.active(time) { s.value(time) } else { s.to }),
                [to],
                k,
                time,
            ))
        }
        if slide.is_none()
            && let Some(v) = s.blur.filter(|&v| v > 0.)
        {
            self.blur = Some(Span::new(
                [p.blur_own, p.blur_radius],
                [0., min(c.blur_limit, v)],
                s.blur_duration.map_or(side, out),
                time,
            ))
        }
        true
    }
}

pub fn sink_prefix(id: &str) -> &str {
    id.rsplit_once(['_', '-']).map_or(id, |(prefix, _)| prefix)
}

pub fn sink_target<'a>(
    current: usize,
    prefix: &str,
    owners: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<usize> {
    owners.into_iter().take(current).position(|id| id.is_some_and(|s| s.starts_with(prefix)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Exit<'a, K> {
    Side(K, &'a str),
    Fade(Curve),
}

pub fn exit<'a, K>(
    ancestors_to_removed_root: impl IntoIterator<Item = (K, &'a str)>,
    own: Option<Curve>,
    seconds: f64,
) -> Option<Exit<'a, K>> {
    ancestors_to_removed_root
        .into_iter()
        .find_map(|(id, text)| sides(text).1.map(|s| Exit::Side(id, s)))
        .or_else(|| own.or_else(|| (seconds > 0.).then(|| Curve::named("linear", seconds, 0.))).map(Exit::Fade))
}

pub fn entrance<'a>(own: &'a str, parents: impl IntoIterator<Item = (&'a str, bool)>) -> Option<&'a str> {
    if own.is_empty() {
        for (text, holds_layer) in parents {
            if text == "none" {
                return None;
            }
            if holds_layer {
                break;
            }
        }
    }
    let text = sides(own).0;
    (text.split(['+', '/', '@']).next() != Some("none")).then_some(text)
}
