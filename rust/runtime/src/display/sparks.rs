mod sprite;
use super::effects::Fields;
use super::theme::{Ink, Rgba, Theme};
use super::timing::MotionLimits;
use crate::model::Value;
use crate::values::Result;
use loom_terrain_particles::rules::{self, Area, CellRates, ColorKeyframe};
use std::{
    f64::consts::{FRAC_PI_2, TAU},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Point,
    Line,
    Rectangle,
    Circle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Points,
    Outline,
    Surface,
}

const CELLS: usize = 16;
const SOURCES: usize = 1500;
const BURSTS: usize = 64;
const FRAME: f64 = 1. / 60.;
const SLOW_FRAME: f64 = 1. / 30.;
const SLOW_SPEED: f64 = 15.;

#[derive(Clone, Debug, PartialEq)]
struct Cell {
    rates: CellRates,
    size: f64,
    color: Option<Rgba>,
    velocity: [f64; 2],
    angle: [f64; 2],
    acceleration: [f64; 2],
    spin: [f64; 2],
    scale: [f64; 3],
    alpha: [f64; 2],
    spread: f64,
    art: Option<Arc<str>>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Emitter {
    seed: u64,
    shape: Shape,
    mode: Mode,
    placement: [Option<f64>; 4],
    cells: Vec<Cell>,
    burst: Option<f64>,
    cap: usize,
    keys: Vec<ColorKeyframe>,
    inks: Vec<Ink>,
    playing: bool,
    sprite: Option<Box<sprite::Sprite>>,
    pub(super) additive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spark {
    pub cell: usize,
    pub spot: [f64; 2],
    pub scale: f64,
    pub turn: f64,
    pub side: f64,
    pub color: Rgba,
}

struct Run {
    from: f64,
    base: f64,
    length: f64,
}

pub(super) struct Flow {
    emitter: Arc<Emitter>,
    runs: Vec<Run>,
    sources: Vec<(f64, Area)>,
    since: f64,
    simulation: Option<Box<sprite::Simulation>>,
    playing: bool,
}

impl Cell {
    fn longest(&self) -> f64 {
        self.rates.lifetime + self.rates.lifetime_range
    }

    fn motion(&self) -> (f64, bool) {
        let longest = self.longest();
        let speed = self.velocity[0].abs() + self.velocity[1].abs();
        let pull = self.acceleration[0].hypot(self.acceleration[1]);
        let [scale, range, grows] = self.scale;
        let largest = (scale.abs() + range.abs() + grows.max(0.) * longest) * self.size;
        let spin = (self.spin[0].abs() + self.spin[1].abs()) * largest / 2.;
        let slow = longest >= 1. && speed + pull * longest + grows.abs() * self.size + spin <= SLOW_SPEED;
        ((speed + pull * longest / 2.) * longest + largest, slow)
    }
}

pub(super) struct Random(u64);
impl Random {
    pub fn new(stream: u64, number: i64) -> Self {
        Self(stream.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (number as u64).wrapping_mul(0xd1b5_4a32_d192_ed03))
    }

    pub fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn spread(&mut self) -> f64 {
        self.unit() * 2. - 1.
    }

    fn edge(&mut self) -> f64 {
        if self.unit() < 0.5 { -0.5 } else { 0.5 }
    }
}

impl crate::layout::page::PageLayout {
    pub fn particle_tints(&self, element: u32) -> Option<u32> {
        let emitter = self.effects.get(&element)?.emitter()?;
        let base = self.theme.color(self.paints.get(element as usize)?.foreground, "white");
        Some((0..emitter.cells.len().min(32)).fold(0, |mask, i| mask | (u32::from(emitter.is_tinted(i, base)) << i)))
    }
}

impl Emitter {
    pub(super) fn read(
        fields: &Fields<'_>,
        image: Option<&str>,
        seed: u64,
        theme: &mut Theme,
        limits: &MotionLimits,
    ) -> Result<Option<Self>> {
        if !matches!(fields.record, Value::Record(_))
            || fields.input("style")?.text() == Some("spoiler")
        {
            return Ok(None);
        }
        let sprite = fields.input("engine")?.text() == Some("spritekit");
        let additive = fields.input("renderMode")?.text() == Some("additive");
        let burst = rules::burst_duration(fields.input("duration")?.finite(), limits.duration);
        let cap = limits.particles;
        let mut inks = Vec::new();
        let mut keys = Vec::new();
        if let Some(colors) = fields.list("colors")?
            && colors.len() <= rules::MOST_KEYFRAMES
        {
            for &color in colors {
                let ink = fields.ink(color, theme)?;
                inks.push(ink);
                keys.push(ColorKeyframe { time: 0., rgba: theme.color(ink, "white") });
            }
            let times = match fields.list("times")? {
                Some(times) if times.len() == keys.len() => {
                    Some(times.iter().map(|&time| fields.coordinate(time)).collect::<Result<Vec<_>>>()?)
                }
                _ => None,
            };
            if rules::prepare_keyframes(&mut keys, times.as_deref()).is_err() {
                keys.clear();
            }
        }
        let own = [fields.record];
        let records = match fields.list("cells")? {
            Some(cells) if !sprite && !cells.is_empty() => &cells[..cells.len().min(CELLS)],
            _ => &own[..],
        };
        let mut cells = Vec::with_capacity(records.len());
        for &record in records {
            let cell = Fields { values: fields.values, record };
            let n = |key, fallback| -> Result<f64> {
                Ok(match cell.length(key)? {
                    Some(value) => value,
                    None => fields.length(key)?.unwrap_or(fallback),
                })
            };
            let color = if keys.is_empty() {
                match cell.find("color")?.map_or_else(|| fields.find("color"), |found| Ok(Some(found)))? {
                    Some(value) => {
                        let ink = fields.ink(value, theme)?;
                        inks.push(ink);
                        Some(theme.color(ink, "white"))
                    }
                    None => None,
                }
            } else {
                None
            };
            let names = [cell.input("image")?, fields.input("image")?];
            let art = names.iter().find_map(|name| name.text()).or(image).unwrap_or("");
            let spin = [rules::radians(n("spin", 0.)?), rules::radians(n("spinRange", 0.)?)];
            if art.ends_with(".sks") {
                return Ok(None);
            }
            cells.push(Cell {
                rates: CellRates {
                    birth_rate: n("birthRate", 10.)?,
                    lifetime: n("lifetime", 2.)?,
                    lifetime_range: n("lifetimeRange", 0.)?,
                },
                size: n("size", 8.)?,
                color,
                velocity: [n("velocity", 40.)?, n("velocityRange", 0.)?],
                angle: [
                    rules::radians(n("direction", -90.)?),
                    rules::radians(n("emissionRange", 0.)?),
                ],
                acceleration: [n("xAcceleration", 0.)?, n("yAcceleration", 0.)?],
                spin,
                scale: [n("scale", 1.)?, n("scaleRange", 0.)?, n("scaleSpeed", 0.)?],
                alpha: [n("alphaRange", 0.)?, n("alphaSpeed", 0.)?],
                spread: n("colorRange", 0.)?,
                art: (!art.is_empty()).then(|| art.into()),
            });
        }
        let sprite = if sprite {
            Some(Box::new(sprite::Sprite::read(fields, &mut cells[0], cap, limits.duration, theme.dark)?))
        } else {
            let mut rates: Vec<_> = cells.iter().map(|cell| cell.rates).collect();
            rules::configure_cells(
                &mut rates,
                limits.duration,
                cap as f64,
                None,
                None,
                burst,
                |cell| cell.lifetime + cell.lifetime_range,
            );
            for (cell, rates) in cells.iter_mut().zip(rates) {
                cell.rates = rates;
            }
            None
        };
        Ok(Some(Self {
            seed, sprite, additive,
            shape: match fields.input("shape")?.text() {
                Some("circle" | "sphere") => Shape::Circle,
                Some("rectangle" | "cuboid") => Shape::Rectangle,
                Some("line") => Shape::Line,
                _ => Shape::Point,
            },
            mode: match fields.input("mode")?.text() {
                Some("points") => Mode::Points,
                Some("outline") => Mode::Outline,
                _ => Mode::Surface,
            },
            placement: [
                fields.length("x")?,
                fields.length("y")?,
                fields.length("width")?,
                fields.length("height")?,
            ],
            cells,
            cap,
            burst,
            keys,
            inks,
            playing: fields.find("playing")?.is_none() || fields.input("playing")?.truthy(),
        }))
    }

    pub(super) fn is_sprite(&self) -> bool { self.sprite.is_some() }

    pub(super) fn textures(&self) -> Vec<(&str, f64)> {
        self.cells.iter().map(|cell| (cell.art.as_deref().unwrap_or(""), cell.size)).collect()
    }

    pub(super) fn loops_image(&self) -> bool {
        self.sprite.is_none() && !self.additive && self.playing && self.burst.is_none() && matches!(self.cells.as_slice(), [cell] if cell.art.is_some() && cell.spin == [0.; 2])
    }

    pub(super) fn is_plain(&self) -> bool {
        self.playing && self.keys.is_empty() && matches!(self.cells.as_slice(), [cell] if cell.art.is_none())
    }

    pub(super) fn art(&self, cell: usize) -> Option<&Arc<str>> {
        self.cells.get(cell)?.art.as_ref()
    }

    pub(super) fn is_tinted(&self, cell: usize, base: Rgba) -> bool {
        let Some(cell) = self.cells.get(cell) else { return false };
        let is_white = |color: Rgba| color[..3] == [1.; 3];
        if self.keys.is_empty() {
            cell.spread != 0. || !is_white(cell.color.unwrap_or(base))
        } else {
            self.keys.iter().any(|key| !is_white(key.rgba))
        }
    }

    fn continues(&self, other: &Self) -> bool {
        let same = |(a, b): (&Cell, &Cell)| {
            (a.rates, a.size, a.velocity, a.angle, a.acceleration, a.spin, a.scale, a.alpha, a.spread, &a.art)
                == (b.rates, b.size, b.velocity, b.angle, b.acceleration, b.spin, b.scale, b.alpha, b.spread, &b.art)
        };
        self.seed == other.seed && self.sprite == other.sprite && self.additive == other.additive
            && (self.sprite.is_none() || self.keys == other.keys && self.cells == other.cells)
            && (self.shape, self.mode, self.burst, self.cap) == (other.shape, other.mode, other.burst, other.cap)
            && self.inks == other.inks
            && self.keys.iter().map(|key| key.time).eq(other.keys.iter().map(|key| key.time))
            && self.cells.len() == other.cells.len()
            && self.cells.iter().zip(&other.cells).all(same)
    }

    fn color_at(&self, progress: f64) -> Rgba {
        let found = rules::sample_segment(self.keys.len(), progress, |index| self.keys[index].time);
        let Some((from, to, fraction)) = found else { return [0.; 4] };
        let [from, to] = [from, to].map(|index| self.keys[index].rgba);
        std::array::from_fn(|c| from[c] + (to[c] - from[c]) * fraction)
    }

    fn place(&self, area: Area, random: &mut Random) -> [f64; 2] {
        let [x, y] = match (self.shape, self.mode) {
            (Shape::Point, _) => return area.center,
            (Shape::Circle, mode) => {
                let angle = if mode == Mode::Points {
                    (random.unit() * 4.).floor() * FRAC_PI_2
                } else {
                    random.unit() * TAU
                };
                let radius = if mode == Mode::Surface {
                    random.unit().sqrt()
                } else {
                    1.
                };
                return area.circle(angle, radius);
            }
            (Shape::Line, Mode::Points) => [random.edge(), 0.],
            (Shape::Line, _) => [random.unit() - 0.5, 0.],
            (Shape::Rectangle, Mode::Points) => [random.edge(), random.edge()],
            (Shape::Rectangle, Mode::Outline) => {
                let t = random.unit() * 4.;
                let u = t - t.floor() - 0.5;
                match t as u8 {
                    0 => [u, -0.5],
                    1 => [0.5, u],
                    2 => [-u, 0.5],
                    _ => [-0.5, -u],
                }
            }
            (Shape::Rectangle, _) => [random.unit() - 0.5, random.unit() - 0.5],
        };
        [
            area.center[0] + x * area.size[0],
            area.center[1] + y * area.size[1],
        ]
    }

}

impl Flow {
    pub(super) fn new(emitter: Arc<Emitter>, now: f64) -> Self {
        Self { simulation: emitter.is_sprite().then(Box::default), emitter, runs: Vec::new(), sources: Vec::new(), since: now, playing: false }
    }

    fn take(&mut self, emitter: &Arc<Emitter>, now: f64) {
        if now < self.since || !self.emitter.continues(emitter) {
            *self = Self::new(emitter.clone(), now);
        } else if !Arc::ptr_eq(&self.emitter, emitter) {
            self.emitter = emitter.clone();
        }
    }

    pub(super) fn update(&mut self, emitter: &Arc<Emitter>, size: [f64; 2], now: f64, base: Rgba) {
        if !now.is_finite() {
            return;
        }
        self.take(emitter, now);
        if let (Some(simulation), Some(sprite)) = (&mut self.simulation, &emitter.sprite) {
            simulation.update(emitter, sprite, size, now - self.since, base);
            return;
        }
        if emitter.playing && !self.playing {
            let base = self.runs.last().map_or(0., |run| run.base + run.length);
            let length = emitter.burst.unwrap_or(f64::INFINITY);
            self.runs.push(Run { from: now, base, length });
        } else if !emitter.playing && self.playing
            && let Some(last) = self.runs.last_mut()
        {
            last.length = last.length.min(now - last.from);
        }
        self.playing = emitter.playing;
        let longest = emitter.cells.iter().map(Cell::longest).fold(0., f64::max);
        while self.runs.len() > 1
            && (self.runs.len() > BURSTS || self.runs[0].from + self.runs[0].length < now - longest)
        {
            self.runs.remove(0);
        }
        let elapsed = self.runs.last().map_or(0., |run| run.base + run.length.min(now - run.from));
        self.follow(Area::new(size, emitter.placement), elapsed, longest);
    }

    fn follow(&mut self, source: Area, elapsed: f64, longest: f64) {
        while self.sources.last().is_some_and(|last| last.0 > elapsed) {
            self.sources.pop();
        }
        if self.sources.len() > 1 {
            let expired = self.sources[1..].iter().take_while(|s| s.0 <= elapsed - longest).count();
            let excess = (self.sources.len() + 1).saturating_sub(SOURCES);
            self.sources.drain(..expired.max(excess));
        }
        if let Some(&(at, last)) = self.sources.last() {
            if last == source {
                return;
            }
            let has_births = |cell: &Cell| (at * cell.rates.birth_rate).ceil() < elapsed * cell.rates.birth_rate;
            if !self.emitter.cells.iter().any(has_births) {
                self.sources.pop();
            }
        }
        self.sources.push((elapsed, source));
    }

    pub(super) fn reaches(&self, frame: crate::model::Frame, clip: crate::model::Frame) -> bool {
        if self.simulation.is_some() { return true; }
        let reach = self.emitter.cells.iter().map(|cell| cell.motion().0).fold(0., f64::max);
        self.sources.iter().any(|(_, area)| {
            let [x, y] = area.center;
            let [w, h] = area.size.map(|side| reach + side.abs() / 2.);
            frame.x + x + w > clip.x && frame.x + x - w < clip.x + clip.width
                && frame.y + y + h > clip.y && frame.y + y - h < clip.y + clip.height
        })
    }

    pub(super) fn remembered(&self) -> (usize, usize) { (self.runs.len(), self.sources.len()) }

    pub(super) fn emit(&self, base: Rgba, now: f64, mut paint: impl FnMut(Spark) -> bool) -> Option<f64> {
        if !now.is_finite() {
            return None;
        }
        if let Some(simulation) = &self.simulation {
            return simulation.emit(paint);
        }
        let emitter = &*self.emitter;
        let mut live = false;
        let mut drawn = 0;
        for (index, cell) in emitter.cells.iter().enumerate() {
            let rate = cell.rates.birth_rate;
            if rate <= 0. {
                continue;
            }
            let color = cell.color.unwrap_or(base);
            let mut position = 0;
            for run in &self.runs {
                let end = run.length.min(now - run.from);
                let begin = (now - run.from - cell.longest()).max(0.);
                if end.is_nan() || begin > end {
                    continue;
                }
                let low = ((run.base + begin) * rate).ceil() as u64;
                let high = ((run.base + end) * rate).floor() as u64;
                for number in low..=high {
                    if drawn >= emitter.cap {
                        break;
                    }
                    let birth = number as f64 / rate;
                    let born = birth - run.base;
                    let age = now - run.from - born;
                    if born >= run.length || age < 0. {
                        continue;
                    }
                    let mut r = Random(
                        emitter.seed
                            ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                            ^ number.wrapping_mul(0xd1b5_4a32_d192_ed03),
                    );
                    let life = (cell.rates.lifetime + cell.rates.lifetime_range * r.spread()).max(0.01);
                    if age >= life {
                        continue;
                    }
                    live = true;
                    while self.sources.get(position + 1).is_some_and(|next| next.0 <= birth) {
                        position += 1;
                    }
                    let Some(&(_, area)) = self.sources.get(position) else { continue };
                    let speed = cell.velocity[0] + cell.velocity[1] * r.spread();
                    let angle = cell.angle[0] + cell.angle[1] * r.spread();
                    let [x, y] = emitter.place(area, &mut r);
                    let spin = cell.spin[0] + cell.spin[1] * r.spread();
                    let scale = cell.scale[0] + cell.scale[1] * r.spread() + cell.scale[2] * age;
                    let color = if emitter.keys.is_empty() {
                        let mut ink = color;
                        for c in &mut ink[..3] {
                            *c = (*c + cell.spread * r.spread()).clamp(0., 1.);
                        }
                        ink[3] = (ink[3] + cell.alpha[0] * r.spread() + cell.alpha[1] * age).clamp(0., 1.);
                        ink
                    } else {
                        emitter.color_at(age / life)
                    };
                    if scale <= 0. || scale * cell.size > 1e7 || color[3] <= 0.001 {
                        continue;
                    }
                    drawn += 1;
                    let spark = Spark {
                        cell: index,
                        spot: [
                            x + angle.cos() * speed * age + cell.acceleration[0] * age * age / 2.,
                            y + angle.sin() * speed * age + cell.acceleration[1] * age * age / 2.,
                        ],
                        scale,
                        turn: spin * age,
                        side: cell.size,
                        color,
                    };
                    if !paint(spark) {
                        return None;
                    }
                }
            }
        }
        let is_emitting = self.playing
            && emitter.cells.iter().any(|cell| cell.rates.birth_rate > 0.)
            && self.runs.last().is_some_and(|run| now < run.from + run.length);
        let short_burst = is_emitting && emitter.burst.is_some_and(|duration| duration < SLOW_FRAME);
        (live || is_emitting)
            .then(|| if !short_burst && emitter.cells.iter().all(|cell| cell.motion().1) { SLOW_FRAME } else { FRAME })
    }
}

pub(super) struct Emission {
    pub flow: Flow,
    pub now: f64,
    delay: f64,
    runs: bool,
}

impl Emission {
    pub(super) fn new(emitter: Arc<Emitter>, time: f64, runs: bool) -> Self {
        let flow = Flow::new(emitter, 0.);
        let mut emission = Self { flow, now: 0., delay: 0., runs: true };
        emission.move_to(time, runs);
        emission.flow.since = emission.now;
        emission
    }

    fn move_to(&mut self, time: f64, runs: bool) {
        if runs && !self.runs {
            self.delay = time - self.now;
        }
        if runs {
            self.now = time - self.delay;
        }
        self.runs = runs;
    }

    pub(super) fn unseen(&mut self) {
        if self.flow.emitter.is_sprite() { self.runs = false; }
    }

    pub(super) fn advance(&mut self, emitter: &Arc<Emitter>, time: f64, runs: bool) -> f64 {
        let previous = self.now;
        self.move_to(time, runs);
        if emitter.is_sprite() && self.now < previous {
            self.flow = Flow::new(emitter.clone(), self.now);
        }
        self.flow.take(emitter, self.now);
        self.now - self.flow.since
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Frame;

    fn emitter() -> Emitter {
        Emitter {
            seed: rules::seed(b"test"),
            sprite: None, additive: false,
            shape: Shape::Point,
            mode: Mode::Surface,
            placement: [None; 4],
            cells: vec![Cell {
                rates: CellRates {
                    birth_rate: 4.,
                    lifetime: 1.,
                    lifetime_range: 0.,
                },
                size: 8.,
                color: None,
                velocity: [4., 0.],
                angle: [0., 0.],
                acceleration: [0., 8.],
                spin: [0.; 2],
                scale: [1., 0., 0.],
                alpha: [0., -1.],
                spread: 0.,
                art: None,
            }],
            cap: 300,
            burst: Some(0.5),
            keys: vec![],
            inks: vec![],
            playing: true,
        }
    }

    fn flow(emitter: Emitter, frame: Frame) -> Flow {
        let emitter = Arc::new(emitter);
        let mut flow = Flow::new(emitter.clone(), 0.);
        flow.update(&emitter, [frame.width, frame.height], 0., [1.; 4]);
        flow
    }

    fn dot(spark: Spark, frame: Frame) -> Frame {
        let side = spark.side * spark.scale;
        Frame {
            x: frame.x + (spark.spot[0] - side / 2.),
            y: frame.y + (spark.spot[1] - side / 2.),
            width: side,
            height: side,
        }
    }

    #[test]
    fn emission_excludes_the_burst_endpoint_and_retires_at_lifetime() {
        let frame = Frame {
            x: 5.,
            y: 7.,
            width: 20.,
            height: 40.,
        };
        let spark = flow(emitter(), frame);
        let mut dots = vec![];
        assert!(spark.emit([1.; 4], 0.5, |spark| {
            dots.push((dot(spark, frame), spark.color[3]));
            true
        }).is_some());
        assert_eq!(dots.len(), 2);
        assert_eq!(
            dots[0],
            (
                Frame {
                    x: 13.,
                    y: 24.,
                    width: 8.,
                    height: 8.
                },
                0.5
            )
        );
        assert_eq!(dots[1].1, 0.75);
        assert!(spark.emit([1.; 4], 1.25, |_| panic!()).is_none());
        assert!(spark.emit([1.; 4], f64::NAN, |_| panic!()).is_none());
    }

    #[test]
    fn repeatable_circle_emission_obeys_the_particle_limit() {
        let mut spark = emitter();
        spark.shape = Shape::Circle;
        spark.mode = Mode::Outline;
        spark.cap = 1;
        spark.cells[0].velocity = [0.; 2];
        spark.cells[0].acceleration = [0.; 2];
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 32.,
            height: 32.,
        };
        let spark = flow(spark, frame);
        let mut dots = vec![];
        for _ in 0..2 {
            spark.emit([1.; 4], 0.25, |spark| {
                dots.push(dot(spark, frame));
                true
            });
        }
        assert_eq!(dots.len(), 2);
        assert_eq!(dots[0], dots[1]);
        assert!(((dots[0].x - 12.).hypot(dots[0].y - 12.) - 16.).abs() < 1e-12);
    }

    #[test]
    fn a_paused_emitter_goes_on_from_its_last_birth() {
        let mut spark = emitter();
        spark.burst = None;
        let playing = Arc::new(spark);
        let paused = Arc::new(Emitter { playing: false, ..emitter_like(&playing) });
        let size = [20., 40.];
        let mut flow = Flow::new(playing.clone(), 0.);
        flow.update(&playing, size, 0., [1.; 4]);
        flow.update(&paused, size, 0.6, [1.; 4]);
        let ages = |flow: &Flow, now| {
            let mut found = vec![];
            let more = flow.emit([1.; 4], now, |spark| {
                found.push(1. - spark.color[3]);
                true
            });
            (found, more.is_some())
        };
        assert_eq!(ages(&flow, 0.75), (vec![0.75, 0.5, 0.25], true));
        assert_eq!(ages(&flow, 2.), (vec![], false));
        flow.update(&playing, size, 2., [1.; 4]);
        let (found, more) = ages(&flow, 2.2);
        assert!(more && found.len() == 1 && (found[0] - 0.05).abs() < 1e-9);
        flow.update(&playing, size, -1., [1.; 4]);
        assert_eq!(ages(&flow, -1.), (vec![0.], true));
    }

    fn emitter_like(other: &Emitter) -> Emitter {
        Emitter { burst: other.burst, ..emitter() }
    }

    #[test]
    fn sparks_stay_with_the_source_they_left() {
        let mut first = emitter();
        first.burst = None;
        first.cells[0].velocity = [0.; 2];
        first.cells[0].acceleration = [0.; 2];
        first.placement = [Some(0.), Some(0.), None, None];
        let mut second = emitter_like(&first);
        second.cells = first.cells.clone();
        second.placement = [Some(1.), Some(0.), None, None];
        let (first, second) = (Arc::new(first), Arc::new(second));
        let mut flow = Flow::new(first.clone(), 0.);
        flow.update(&first, [100., 100.], 0., [1.; 4]);
        flow.update(&second, [100., 100.], 0.3, [1.; 4]);
        let mut spots = vec![];
        flow.emit([1.; 4], 0.5, |spark| {
            spots.push(spark.spot[0]);
            true
        });
        assert_eq!(spots, [0., 0., 100.]);
    }

    #[test]
    fn colours_run_through_a_life_and_cells_share_the_limit() {
        let mut spark = emitter();
        spark.keys = [[1., 0., 0., 1.], [0., 0., 1., 1.]].into_iter().enumerate()
            .map(|(at, rgba)| ColorKeyframe { time: at as f64, rgba }).collect();
        spark.burst = None;
        spark.cells.push(spark.cells[0].clone());
        spark.cap = 3;
        assert!(!spark.is_plain() && spark.is_tinted(0, [1.; 4]));
        let frame = Frame { x: 0., y: 0., width: 10., height: 10. };
        let flow = flow(spark, frame);
        let mut seen = vec![];
        flow.emit([1.; 4], 0.25, |spark| {
            seen.push((spark.cell, spark.color));
            true
        });
        let [old, new] = [[0.75, 0., 0.25, 1.], [1., 0., 0., 1.]];
        assert_eq!(seen, [(0, old), (0, new), (1, old)]);
    }

    #[test]
    fn inactive_emission_clock_pauses_and_resumes_without_jumping() {
        let spark = Arc::new(emitter());
        let mut paused = Emission::new(Arc::clone(&spark), 5., false);
        assert_eq!(paused.now - paused.flow.since, 0.);
        assert_eq!(paused.advance(&spark, 5.5, false), 0.);
        assert_eq!(paused.advance(&spark, 10., true), 0.);
        assert_eq!(paused.advance(&spark, 10.25, true), 0.25);
        assert_eq!(paused.advance(&spark, 12., false), 0.25);
        assert_eq!(paused.advance(&spark, 20., true), 0.25);
        assert_eq!(paused.advance(&spark, 20.5, true), 0.75);

        let mut active = Emission::new(Arc::clone(&spark), 2., true);
        assert_eq!(active.now - active.flow.since, 0.);
        assert_eq!(active.advance(&spark, 2.25, true), 0.25);
        assert_eq!(active.advance(&spark, 4., false), 0.25);
        assert_eq!(active.advance(&spark, 9., true), 0.25);
        assert_eq!(active.advance(&spark, 9.5, true), 0.75);
    }
}
