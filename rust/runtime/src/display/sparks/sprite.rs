use super::{Cell, Emitter, Fields, Random, Result, Rgba, Spark, rules};
use crate::layout::style::COORDINATE;
use std::array::from_fn;

#[derive(Debug, PartialEq)]
struct Track {
    values: Vec<f64>,
    times: Vec<f64>,
}

impl Track {
    fn read(fields: &Fields<'_>, name: &str) -> Result<Option<Self>> {
        let Some(items) = fields.list(name)?.filter(|v| !v.is_empty() && v.len() <= rules::MOST_KEYFRAMES) else {
            return Ok(None);
        };
        let read = |items: &[crate::model::Value]| items.iter().map(|&v| fields.coordinate(v)).collect::<Result<Vec<_>>>();
        let values = read(items)?;
        let times = if let Some(times) = fields.list("times")?.filter(|v| v.len() == items.len()) {
            let mut times = read(times)?;
            rules::normalized_times(&mut times);
            times
        } else {
            let mut times = vec![0.; items.len()];
            rules::even_times(&mut times);
            times
        };
        Ok(Some(Self { values, times }))
    }

    fn sample(&self, progress: f64) -> f64 {
        let Some((a, b, f)) = rules::segment(&self.times, progress) else { return 0. };
        self.values[a] + (self.values[b] - self.values[a]) * f
    }
}

#[derive(Debug, PartialEq)]
enum Field {
    Gravity,
    Drag,
    Radial,
    Vortex,
    Noise,
    Turbulence,
}

#[derive(Debug, PartialEq)]
pub(super) struct Sprite {
    key: Option<String>,
    dark: bool,
    count: u64,
    duration: f64,
    spread: [f64; 2],
    field: Option<Field>,
    strength: f64,
    scales: Option<Track>,
    alphas: Option<Track>,
}

impl Sprite {
    pub(super) fn read(fields: &Fields<'_>, cell: &mut Cell, cap: usize, duration: f64, dark: bool) -> Result<Self> {
        let mut count = fields.length("count")?.unwrap_or(0.).clamp(0., 1e6) as u64;
        if cap < 1000 && (count == 0 || count > cap as u64 * 100) {
            count = cap as u64 * 100;
        }
        let rates = &mut cell.rates;
        let longest = (rates.lifetime + rates.lifetime_range.abs() / 2.).clamp(0.01, duration);
        rates.birth_rate *= rules::rate_scale(rates.birth_rate * longest, cap as f64);
        cell.size = cell.size.clamp(0., 2048.);
        let strength = fields.length("strength")?.unwrap_or(1.).clamp(-100., 100.) as f32;
        let field = match fields.input("field")?.text() {
            Some("gravity") => Some(Field::Gravity),
            Some("drag") => Some(Field::Drag),
            Some("radialGravity") => Some(Field::Radial),
            Some("vortex") => Some(Field::Vortex),
            Some("noise") => Some(Field::Noise),
            Some("turbulence") => Some(Field::Turbulence),
            _ => None,
        };
        Ok(Self {
            key: fields.find("key")?.map(|v| fields.values.text(v)).transpose()?,
            dark, count, duration,
            spread: [fields.length("rangeX")?.unwrap_or(0.), fields.length("rangeY")?.unwrap_or(0.)],
            field: field.filter(|_| strength != 0.),
            strength: strength as f64,
            scales: Track::read(fields, "scales")?,
            alphas: Track::read(fields, "alphas")?,
        })
    }

    fn force(&self, [x, y]: Point, t: f64) -> Point {
        let g = self.strength * 9.8;
        match self.field {
            Some(Field::Radial) => {
                let r = x.hypot(y).max(1.);
                let f = -g / (r * (1. + r * r / 400.));
                [x * f, y * f]
            }
            Some(Field::Vortex) => {
                let f = g / x.hypot(y).max(1.);
                [y * f, -x * f]
            }
            Some(Field::Noise | Field::Turbulence) => {
                let (x, y) = (x / 32., y / 32.);
                let mut flow = [(y + t).sin() + (x - 1.7 * t).cos(), (x + t).cos() - (y - 1.3 * t).sin()];
                if self.field == Some(Field::Turbulence) {
                    flow[0] += (3. * y - 2.1 * t).cos();
                    flow[1] += (3. * x + 2.7 * t).sin();
                }
                flow.map(|v| v * g)
            }
            _ => [0.; 2],
        }
    }
}

type Point = [f64; 2];

struct Particle {
    number: u64,
    born: f64,
    life: f64,
    position: Point,
    velocity: Point,
    rotation: f64,
    scale: f64,
    alpha: f64,
    steps: u32,
    partial: f64,
}

impl Particle {
    fn born(sprite: &Sprite, cell: &Cell, seed: u64, number: u64, born: f64, center: Point) -> Self {
        let mut random = Random(seed ^ number.wrapping_mul(0xd1b5_4a32_d192_ed03));
        let mut offset = |width| (random.unit() - 0.5) * width;
        let life = sprite.duration.min(cell.rates.lifetime + offset(cell.rates.lifetime_range));
        let position = from_fn(|i| center[i] + offset(sprite.spread[i]));
        let angle = -cell.angle[0] + offset(cell.angle[1]);
        let speed = cell.velocity[0] + offset(cell.velocity[1]);
        Self {
            number, born, life, position,
            velocity: [angle.cos() * speed, -angle.sin() * speed],
            rotation: -offset(cell.spin[1]),
            scale: cell.scale[0] + offset(cell.scale[1]),
            alpha: (1. + offset(cell.alpha[0])).clamp(0., 1.),
            steps: 0, partial: 0.,
        }
    }

    fn point(&mut self, age: f64, mut acceleration: Point, sprite: &Sprite, center: Point, moved: bool) -> Point {
        let strength = sprite.strength;
        match sprite.field {
            Some(Field::Drag) if (strength * age).abs() >= 1e-8 => {
                let travel = -(-strength * age).min(40.).exp_m1() / strength;
                return from_fn(|i| self.position[i] + self.velocity[i] * travel + acceleration[i] * ((age - travel) / strength));
            }
            Some(Field::Gravity) => acceleration[1] += 9.8 * strength,
            None | Some(Field::Drag) => {}
            _ => {
                let dt = (self.life / 240.).max(1. / 60.);
                let target = (age / dt).min(240.) as u32;
                loop {
                    let elapsed = self.steps as f64 * dt;
                    let full = self.steps < target;
                    let duration = if full { dt - self.partial } else { age - elapsed - self.partial }.max(0.);
                    if !full && duration == 0. { return self.position; }
                    let offset = from_fn(|i| self.position[i] - center[i]);
                    let field = sprite.force(offset, self.born + elapsed + self.partial);
                    let force: Point = from_fn(|i| acceleration[i] + field[i]);
                    let point = from_fn(|i| self.position[i] + self.velocity[i] * duration + force[i] * (duration * duration / 2.));
                    if full || moved {
                        self.position = point;
                        self.velocity = from_fn(|i| self.velocity[i] + force[i] * duration);
                        self.partial = if full { 0. } else { age - elapsed };
                    }
                    if !full { return point; }
                    self.steps += 1;
                }
            }
        }
        from_fn(|i| self.position[i] + self.velocity[i] * age + acceleration[i] * (age * age / 2.))
    }
}

#[derive(Default)]
pub(super) struct Simulation {
    live: Vec<Particle>,
    shown: Vec<Spark>,
    center: Option<Point>,
    color: Option<Rgba>,
    stopped: Option<f64>,
    offset: f64,
    emitted: u64,
    awake: bool,
}

impl Simulation {
    pub(super) fn update(&mut self, emitter: &Emitter, sprite: &Sprite, size: Point, now: f64, base: Rgba) {
        let cell = &emitter.cells[0];
        let rate = cell.rates.birth_rate;
        let color = cell.color.unwrap_or(base);
        if emitter.keys.is_empty() && self.color.is_some_and(|last| last != color) {
            *self = Self { offset: now, ..Self::default() };
        }
        self.color = Some(color);
        self.shown.clear();
        self.awake = false;
        if now < 0. || rate <= 0. || cell.rates.lifetime <= 0. || cell.size <= 0. { return; }
        let center = from_fn(|i| emitter.placement[i].unwrap_or(0.5) * size[i]);
        let previous = self.center.replace(center).unwrap_or(center);
        if !emitter.playing {
            self.stopped.get_or_insert(now);
        } else if let Some(stopped) = self.stopped.take() {
            if sprite.count > 0 {
                self.live.clear();
                self.emitted = 0;
                self.offset = now;
            } else {
                self.offset += now - stopped;
            }
        }
        let births = (self.stopped.unwrap_or(now) - self.offset).max(0.) * rate;
        let total = if self.stopped.is_none() { births.floor() + 1. } else { births.ceil() };
        let end = if sprite.count > 0 { total.min(sprite.count as f64) } else { total };
        if end >= i64::MAX as f64 {
            self.live.clear();
            return;
        }
        let end = end as u64;
        let first = end.saturating_sub(emitter.cap as u64);
        self.live.retain(|p| p.number >= first && now < p.born + p.life);
        self.emitted = self.emitted.max(first);
        while self.emitted < end {
            let born = self.offset + self.emitted as f64 / rate;
            let origin = if born < now { previous } else { center };
            let particle = Particle::born(sprite, cell, emitter.seed, self.emitted, born, origin);
            self.emitted += 1;
            if self.live.len() < emitter.cap && particle.life > 0. && now < born + particle.life {
                self.live.push(particle);
            }
        }
        self.awake = !self.live.is_empty() || self.stopped.is_none() && (sprite.count == 0 || self.emitted < sprite.count);
        for p in &mut self.live {
            let age = (now - p.born).max(0.);
            let spot = p.point(age, cell.acceleration, sprite, previous, previous != center);
            let t = age / p.life;
            let scale = sprite.scales.as_ref().map_or(p.scale + cell.scale[2] * age, |track| track.sample(t));
            let alpha = sprite.alphas.as_ref().map_or(p.alpha + cell.alpha[1] * age, |track| track.sample(t));
            let mut ink = if emitter.keys.is_empty() { color } else { emitter.color_at(t) };
            ink[3] *= alpha.min(1.);
            if scale > 0. && ink[3] > 0.001 && spot.iter().all(|v| v.abs() <= COORDINATE) {
                self.shown.push(Spark {
                    cell: 0, spot, scale: scale.min(4096. / cell.size), turn: p.rotation - cell.spin[0] * age,
                    side: cell.size, color: ink,
                });
            }
        }
    }

    pub(super) fn emit(&self, paint: impl FnMut(Spark) -> bool) -> Option<f64> {
        (self.shown.iter().copied().all(paint) && self.awake).then_some(super::FRAME)
    }
}
