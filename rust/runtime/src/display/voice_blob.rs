use super::{
    PathSource, Rgba, Shell, Step,
    motion::FRAME,
    outline::{Tracer, Traces},
    scene::Pen,
};
use crate::{
    model::{Frame, Value},
    session::EvaluatedProperty,
    values::{Result, Values},
};
use loom_motion::{Curve, CurveKind, TimingCurve};
use std::f64::consts::{PI, TAU};

type Point = [f64; 2];
type Points = [Point; 8];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Voice {
    ranges: [Point; 3],
    level: f64,
    animated: bool,
}

impl Voice {
    pub(super) fn read(values: Values<'_>, props: &[EvaluatedProperty]) -> Result<Self> {
        let property = |key| {
            props
                .iter()
                .rev()
                .find(|p| p.key == key && p.action.is_none())
                .map(|p| p.value)
        };
        let number = |v| values.double(v).unwrap_or(f64::NAN);
        let mut ranges = [[f64::NAN; 2]; 3];
        if let Some(Value::List(items)) = property(158)
            && items.count == 3
        {
            for (slot, pair) in ranges.iter_mut().zip(values.list(items)?) {
                if let Value::List(parts) = *pair {
                    for (dst, &v) in slot.iter_mut().zip(values.list(parts)?) {
                        *dst = number(v);
                    }
                }
            }
        }
        Ok(Self::new(
            property(30).map_or(0., number),
            property(32).map_or(1., number),
            property(143).map_or(Ok(true), |v| values.truth(v))?,
            ranges,
        ))
    }

    fn new(level: f64, limit: f64, animated: bool, ranges: [Point; 3]) -> Self {
        let finite = |x: f64| x.is_finite().then_some(x);
        let limit = finite(limit).filter(|v| *v > 0.).unwrap_or(1.);
        let mut scales = [[0., 0.], [0.7, 0.8], [0.8, 0.9]];
        for (slot, [low, high]) in scales.iter_mut().zip(ranges) {
            let low = finite(low);
            *slot = [low.unwrap_or(slot[0]), finite(high).or(low).unwrap_or(slot[1])];
        }
        Self {
            ranges: scales,
            level: (finite(level).unwrap_or(0.) / limit).clamp(0., 1.),
            animated,
        }
    }
}

struct Random(u64);
impl Random {
    fn next(&mut self, n: u32) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        f64::from((self.0.wrapping_mul(2685821657736338717) >> 32) as u32 % n)
    }

    fn points(&mut self, size: Point) -> Points {
        let angle = TAU / 8.;
        let low = 1. / 1.1;
        let start = angle * self.next(100) / 100.;
        std::array::from_fn(|i| {
            let radius = (low + self.next(1000) / 1000. * (1. - low)) / 2.;
            let jitter = angle * 0.1;
            let step = angle + angle * (jitter * self.next(100) / 100. - jitter * 0.5);
            let a = start + i as f64 * step;
            [a.sin() * radius * size[0], a.cos() * radius * size[1]]
        })
    }
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[derive(Default)]
struct Wave {
    from: Option<Points>,
    to: Option<Points>,
    begin: f64,
    duration: f64,
    speed: f64,
}

impl Wave {
    fn points(&self, now: f64) -> Option<Points> {
        let a = self.from?;
        let Some(b) = self.to else { return Some(a) };
        let t = TimingCurve::new([0., 0., 0.58, 1.]).value((now - self.begin) / self.duration);
        Some(std::array::from_fn(|i| {
            [mix(a[i][0], b[i][0], t), mix(a[i][1], b[i][1], t)]
        }))
    }
    fn cycle(&mut self, size: Point, random: &mut Random, now: f64) {
        if self.from.is_none() {
            self.from = Some(random.points(size));
        }
        self.to = Some(random.points(size));
        self.begin = now;
        self.duration = 1. / (1.5 + 5.5 * self.speed);
        self.speed = 0.;
    }
}

#[derive(Clone, Copy)]
struct Shown {
    voice: Voice,
    frame: Frame,
    layers: [bool; 2],
    color: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeavingWave {
    pub id: u64,
    pub paths: [Option<u32>; 2],
}

pub struct VoiceBand {
    pub circle: bool,
    pub scale: [f64; 2],
    pub fill: Rgba,
    pub path: bool,
    pub cycle: Option<(f64, f64)>,
    pub changing_level: bool,
}

pub struct VoicePlayback {
    pub bands: [VoiceBand; 3],
    pub spring: Option<(f64, Curve, f64)>,
}

const CIRCLE: usize = 2;

fn band_color(mut color: Rgba, index: usize) -> Rgba {
    color[3] *= [0.15, 0.3, 1.][index];
    color
}

pub(super) struct Motion {
    shown: Option<Shown>,
    random: Random,
    waves: [Wave; 2],
    ranges: [Point; 3],
    size: Point,
    heard: f64,
    value: f64,
    target: f64,
    since: f64,
    spring: Option<f64>,
    moving: bool,
}

impl Motion {
    pub(super) fn new(serial: u64) -> Self {
        Self {
            shown: None,
            random: Random(serial.wrapping_mul(0x9e3779b97f4a7c15) | 1),
            waves: Default::default(),
            ranges: Default::default(),
            size: [0.; 2],
            heard: 0.,
            value: 0.,
            target: 0.,
            since: 0.,
            spring: None,
            moving: false,
        }
    }

    pub(super) fn show(&mut self, voice: Voice, frame: Frame, color: Rgba, now: f64, still: bool) -> Sample {
        let sample = self.sample(voice, frame, now, still);
        let layers = [0, 1].map(|i| sample.path(i).is_some());
        self.shown = Some(Shown { voice, frame, layers, color });
        sample
    }

    pub(super) fn leave(&mut self, now: f64, traces: &mut Traces, paths: &mut Vec<PathSource>) -> [Option<u32>; 2] {
        let Some(Shown { voice, frame, layers, .. }) = self.shown else { return [None; 2] };
        let sample = self.sample(voice, frame, now, false);
        let mut drawn = [0, 1].into_iter().filter(|&i| layers[i]);
        std::array::from_fn(|_| {
            let (scale, points) = sample.path(drawn.next()?)?;
            paths.push(traces.trace(|tracer| outline(&points, scale, frame, tracer)));
            Some(paths.len() as u32 - 1)
        })
    }

    fn level(&self, time: f64) -> f64 {
        let k = 0.9f64.powf((time - self.since).max(0.) * 60.);
        self.value * k + self.target * (1. - k)
    }

    pub(super) fn playback(&self) -> Option<VoicePlayback> {
        let shown = self.shown?;
        Some(VoicePlayback {
            bands: std::array::from_fn(|i| {
                let scale = self.ranges[CIRCLE - i];
                let wave = self.waves.get(i);
                VoiceBand {
                    circle: i == CIRCLE,
                    scale,
                    fill: band_color(shown.color, i),
                    path: shown.layers.get(i).copied().unwrap_or(false),
                    cycle: wave.and_then(|w| w.to.map(|_| (w.begin, w.duration))),
                    changing_level: self.moving && self.value != self.target && scale[0] != scale[1],
                }
            }),
            spring: self.spring.filter(|start| start.is_finite()).map(|start| {
                (start, self.curve(), self.spread(1.))
            }),
        })
    }

    fn curve(&self) -> Curve {
        let (mass, stiffness, damping, spring_duration) = if self.moving {
            (5., 900., 88., Curve::stiff(5., 900., 88., 0.).duration)
        } else {
            (3., 1000., 500., 0.5)
        };
        Curve::new(
            CurveKind::Spring {
                mass,
                stiffness,
                damping,
                spring_duration,
            },
            0.6,
            0.,
        )
    }

    fn spread(&self, t: f64) -> f64 {
        if self.moving {
            mix(0.1, 1., t)
        } else {
            mix(1., 0.1, t)
        }
    }

    pub(super) fn sample(&mut self, voice: Voice, frame: Frame, now: f64, still: bool) -> Sample {
        if self.ranges != voice.ranges {
            let seed = self.random.0;
            *self = Self::new(0);
            self.random.0 = seed;
            self.ranges = voice.ranges;
        }
        let size = [frame.width, frame.height];
        let resized = self.size != size;
        self.size = size;
        let moves = voice.animated && !still;
        let changed = moves != self.moving;
        if self.heard != voice.level {
            self.heard = voice.level;
            for w in &mut self.waves {
                w.speed = w.speed.max(voice.level);
            }
            if self.moving {
                self.value = self.level(now);
                self.target = voice.level;
                self.since = now;
            }
        }
        if changed {
            self.spring = Some(now);
            self.moving = moves;
            self.value = self.level(now);
            self.target = if moves { self.heard } else { self.value };
            self.since = now;
        }
        if still {
            self.spring = (!voice.animated).then_some(f64::NEG_INFINITY);
        }
        for (i, w) in self.waves.iter_mut().enumerate() {
            let [low, high] = voice.ranges[CIRCLE - i];
            if low <= 0. && high <= 0. {
                continue;
            }
            if changed && !moves {
                w.from = w.points(now);
                w.to = None;
            }
            if moves && (changed || resized) {
                w.from = w.points(now);
                w.cycle(size, &mut self.random, now);
            }
            if still && voice.animated && (resized || w.from.is_none()) {
                *w = Wave::default();
                w.cycle(size, &mut self.random, now);
                w.from = w.to.take();
            }
            while w.to.is_some() && now >= w.begin + w.duration {
                let end = w.begin + w.duration;
                let next = if now - end > w.duration { now } else { end };
                w.from = w.to;
                w.cycle(size, &mut self.random, next);
                if w.begin + w.duration <= w.begin {
                    break;
                }
            }
        }
        let level = if still { 0. } else { self.level(now) };
        let spread = self.spring.map_or(1., |start| self.spread(self.curve().progress(now - start)));
        let delta = (self.value - self.target).abs();
        let settling = moves
            && delta > 0.0005
            && now < self.since + (0.001 / delta).ln() / (60. * 0.9f64.ln());
        let bouncing = self.spring.is_some_and(|s| now < s + 0.6);
        let mut moving = false;
        let shapes = std::array::from_fn(|i| {
            let [low, high] = voice.ranges[CIRCLE - i];
            if low <= 0. && high <= 0. {
                return None;
            }
            let scale = mix(low, high, level);
            moving |= low != high && settling;
            if i == CIRCLE {
                return (scale > 0.).then_some((scale, None));
            }
            let w = &self.waves[i];
            let visible = mix(low, high, self.target) > 0.;
            moving |= visible && (w.to.is_some() || bouncing && w.from.is_some());
            if scale > 0. && (still || visible || settling) {
                Some((scale * spread, Some(w.points(now)?)))
            } else {
                None
            }
        });
        Sample {
            shapes,
            moving: !still && moving,
        }
    }
}

pub struct Sample {
    shapes: [Option<(f64, Option<Points>)>; 3],
    moving: bool,
}

impl VoicePlayback {
    pub fn sampler(serial: u64) -> impl FnMut(f64, Point, f64, f64, bool, bool, [Point; 3]) -> Sample {
        let mut motion = Motion::new(serial);
        move |time, [width, height], level, limit, animated, still, ranges| {
            let frame = Frame { width, height, ..Frame::default() };
            motion.sample(Voice::new(level, limit, animated, ranges), frame, time, still)
        }
    }

    pub fn outline(points: &[Point], emit: impl FnMut(Point, Point, Point)) {
        curves(points, emit)
    }
}

impl Sample {
    pub fn wake(&self) -> f64 {
        if self.moving { FRAME } else { 0. }
    }

    pub fn circle(&self) -> f64 {
        self.shapes[CIRCLE].map_or(0., |(scale, _)| scale)
    }

    pub fn wave(&self, index: usize, emit: impl FnMut(Point, Point, Point)) -> Option<(f64, f64)> {
        let (scale, points) = self.path(index)?;
        curves(&points, emit);
        Some((scale, band_color([1.; 4], index)[3]))
    }

    fn path(&self, layer: usize) -> Option<(f64, Points)> {
        let (scale, points) = (*self.shapes.get(layer)?)?;
        Some((scale, points?)).filter(|_| scale.is_finite() && scale > 0. && scale <= 1e6)
    }

    pub(super) fn has_paths(&self) -> bool {
        [0, 1].iter().any(|&i| self.path(i).is_some())
    }

    pub(super) fn draw(self, frame: Frame, color: Rgba, pen: &mut Pen<'_>) {
        if self.moving {
            pen.again(FRAME);
        }
        for (i, shape) in self.shapes.into_iter().enumerate() {
            let Some((scale, points)) = shape else {
                continue;
            };
            if !scale.is_finite() || scale <= 0. || scale > 1e6 {
                continue;
            }
            let Some(points) = points else {
                let width = frame.width * scale;
                let height = frame.height * scale;
                let frame = Frame {
                    x: frame.x + (frame.width - width) * 0.5,
                    y: frame.y + (frame.height - width) * 0.5,
                    width,
                    height,
                };
                pen.put(Step::Fill {
                    shell: Shell {
                        frame,
                        radii: [width.min(height) / 2.; 4],
                        smooth: false,
                    },
                    color: band_color(color, i),
                });
                continue;
            };
            let fill = band_color(color, i);
            let path = pen.trace(|tracer| outline(&points, scale, frame, tracer));
            pen.put(Step::Path {
                frame,
                path,
                fits: false,
                fill: Some(fill),
                stroke: None,
                even_odd: false,
            });
        }
    }
}

fn outline(points: &Points, scale: f64, frame: Frame, tracer: &mut Tracer<'_>) {
    let place = |p: Point| {
        [
            frame.width * 0.5 + p[0] * scale,
            frame.height * 0.5 + p[1] * scale,
        ]
    };
    tracer.start(place(points[0]));
    curves(points, |a, b, end| tracer.curve(place(a), place(b), place(end)));
    tracer.close();
}

fn curves(points: &[Point], mut emit: impl FnMut(Point, Point, Point)) {
    let n = points.len();
    if n == 0 {
        return;
    }
    let angle = TAU / 8.;
    let smooth = (4. / 3.) * (angle / 4.).tan() / (angle / 2.).sin() / 2.;
    let controls = |i: usize| {
        let prev = points[if i == 0 { n - 1 } else { i - 1 }];
        let p = points[i];
        let next = points[if i + 1 == n { 0 } else { i + 1 }];
        let raw = (prev[1] - next[1]).atan2(next[0] - prev[0]);
        let a = if raw < 0. { -raw } else { TAU - raw };
        let handle = |q: Point, angle: f64| {
            let dx = q[0] - p[0];
            let dy = q[1] - p[1];
            let len = smooth * (dx * dx + dy * dy).sqrt();
            [p[0] + len * angle.cos(), p[1] + len * angle.sin()]
        };
        (handle(prev, a + PI), handle(next, a))
    };
    let (first, mut out) = controls(0);
    for (i, &point) in points.iter().enumerate().skip(1) {
        let (end, after) = controls(i);
        emit(out, end, point);
        out = after;
    }
    emit(out, first, points[0]);
}

#[cfg(test)]
mod tests {
    use super::*;
    const FRAME64: Frame = Frame {
        x: 0.,
        y: 0.,
        width: 64.,
        height: 64.,
    };
    fn voice() -> Voice {
        Voice {
            ranges: [[0., 0.], [0.7, 0.8], [0.8, 0.9]],
            level: 0.5,
            animated: true,
        }
    }

    #[test]
    fn voice_blob_initial_spring_and_pause() {
        let mut model = Motion::new(1);
        let initial = model.sample(voice(), FRAME64, 0., false);
        assert!(initial.moving);
        assert!(initial.shapes[2].is_none());
        assert_eq!(initial.shapes[0].unwrap().0, 0.8 * 0.1);
        assert_eq!(
            initial.shapes,
            model.sample(voice(), FRAME64, 0., false).shapes
        );
        let second = model.sample(voice(), FRAME64, 0.6, false);
        assert_ne!(second.shapes[0], initial.shapes[0]);
        assert!(second.shapes[0].unwrap().0 > 0.84);
        let off = Voice {
            animated: false,
            ..voice()
        };
        assert!(model.sample(off, FRAME64, 0.6, false).moving);
        assert!(!model.sample(off, FRAME64, 1.3, false).moving);
    }

    #[test]
    fn voice_blob_samples_elapsed_time_near_the_last_spring_tick() {
        let mut model = Motion::new(1);
        let voice = Voice { level: 0., ..voice() };
        model.sample(voice, FRAME64, 0., false);
        let off = Voice { animated: false, ..voice };
        model.sample(off, FRAME64, 5., false);
        let boundary = 336. / 60.;
        let progress = model.curve().progress(boundary - 5.);
        assert!(progress < 1.);
        let wave = model.sample(off, FRAME64, boundary, false).shapes[0].unwrap();
        assert_eq!(wave.0, 0.8 * mix(1., 0.1, progress));
        let rest = model.sample(off, FRAME64, boundary + FRAME, false);
        assert_eq!(rest.shapes[0].unwrap().0, 0.8 * mix(1., 0.1, 1.));
        assert!(!rest.moving);
    }

    #[test]
    fn voice_blob_reduced_motion_uses_still_outlines() {
        let mut model = Motion::new(2);
        let first = model.sample(voice(), FRAME64, 0., true);
        assert!(!first.moving);
        assert_eq!(first.shapes[0].unwrap().0, 0.8);
        assert_eq!(
            first.shapes,
            model.sample(voice(), FRAME64, 5., true).shapes
        );
        let other = Motion::new(3).sample(voice(), FRAME64, 0., true);
        assert_ne!(first.shapes, other.shapes);
    }
}
