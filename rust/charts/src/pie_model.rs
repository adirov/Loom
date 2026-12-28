use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::LazyLock;

use crate::number::{max, min, to_int};
use crate::plot::{Point, Rect, Size};
use crate::types::Error;

const HOVER_RATE: f64 = 120.0;
const HOVER_STEP: f64 = 0.016 * 8.0 * 60.0 / HOVER_RATE;
const MAX_FRAMES: usize = 512;
const COUNT_LIMIT: f64 = 9.2e18;
const INITIAL_ANGLE: f64 = PI / 3.0;
const FONT_FRACTION: f64 = PI / 4.0;

pub const PIE_SIDE: f64 = 200.0;
pub const SHADE_BRIGHTNESS: f64 = 0.96;
pub const SHADE_STOPS: [(f64, f64); 5] = [(0.5, 1.0), (0.65, 0.0), (0.75, 0.0), (0.85, 0.0), (1.0, 1.0)];
pub const PARTICLE_COUNT: usize = 24;
pub const PARTICLE_INSTANCES: usize = 8;
pub const PARTICLE_DELAY: f64 = 0.37;
pub const PARTICLE_LEAD: f64 = 997.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieCount {
    pub value: i64,
    pub time: f64,
}

impl PieCount {
    fn step(&mut self, target: i64) -> Result<i64, Error> {
        self.time += 0.016 / 3.0;
        let part = target.checked_sub(self.value).ok_or(Error::OutOfRange)? as f64 * ease_in_out(self.time);
        let step = to_int(if part < 0.0 { part.floor() } else { part.ceil() })?;
        self.value = self.value.checked_add(step).ok_or(Error::OutOfRange)?;
        Ok(step)
    }

    pub fn advance(&mut self, target: i64, steps: i64) -> Result<Option<i64>, Error> {
        for step in 1..=steps {
            if self.step(target)? == 0 {
                return Ok(Some(step));
            }
        }
        Ok(None)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PieItem<Look> {
    pub id: String,
    pub count: i64,
    pub look: Look,
}

pub fn ease_in_out(x: f64) -> f64 {
    let coord = |t: f64, a: f64, b: f64| (((1.0 - 3.0 * b + 3.0 * a) * t + (3.0 * b - 6.0 * a)) * t + 3.0 * a) * t;
    let (x1, x2) = (0.42, 0.58);
    let mut t = x;
    for _ in 0..4 {
        let slope = 3.0 * (1.0 - 3.0 * x2 + 3.0 * x1) * t * t + 2.0 * (3.0 * x2 - 6.0 * x1) * t + 3.0 * x1;
        if slope == 0.0 {
            break;
        }
        t -= (coord(t, x1, x2) - x) / slope;
    }
    let value = coord(t, 0.0, 1.0);
    if value >= 0.997 { 1.0 } else { value }
}

#[derive(Clone, Debug, Default)]
pub struct CountUp {
    counts: HashMap<String, PieCount>,
    steps: i64,
    start: f64,
}

impl CountUp {
    const RATE: f64 = 60.0;

    pub fn counts(&self) -> &HashMap<String, PieCount> {
        &self.counts
    }

    pub fn steps(&self) -> i64 {
        self.steps
    }

    pub fn is_running(&self) -> bool {
        !self.counts.is_empty()
    }

    pub fn cancel(&mut self) {
        self.counts.clear();
    }

    pub fn begin<Look: PartialEq>(
        &mut self,
        items: &[PieItem<Look>],
        previous: &[PieItem<Look>],
        time: f64,
    ) -> Result<(), Error> {
        self.retarget(items, previous);
        if self.is_running() {
            self.start = time;
            self.steps = 1;
            self.step(items, 1)?;
        }
        Ok(())
    }

    pub fn advance<Look>(&mut self, items: &[PieItem<Look>], time: f64) -> Result<bool, Error> {
        let raw = ((time - self.start) * Self::RATE + 0.0001).floor();
        if !self.is_running() || !raw.is_finite() {
            return Ok(false);
        }
        let due = 1 + to_int(max(0.0, raw))?;
        if due <= self.steps {
            return Ok(false);
        }
        let landed = self.step(items, due - self.steps)?;
        self.steps = if self.is_running() { due } else { self.steps + landed };
        Ok(true)
    }

    fn retarget<Look: PartialEq>(&mut self, items: &[PieItem<Look>], previous: &[PieItem<Look>]) {
        if previous.is_empty() && !items.is_empty() {
            let average = items.iter().fold(0.0, |sum, item| sum + item.count as f64) / items.len() as f64;
            let value = min(COUNT_LIMIT, average) as i64;
            self.counts.clear();
            self.counts.extend(items.iter().map(|item| (item.id.clone(), PieCount { value, time: 0.0 })));
            return;
        }
        let old = first_by_id(previous, |item| item);
        for item in items {
            let value = match old.get(item.id.as_str()) {
                Some(old) if *old == item => continue,
                Some(old) => self.counts.get(&item.id).map_or(old.count, |count| count.value),
                None => 0,
            };
            self.counts.insert(item.id.clone(), PieCount { value, time: 0.0 });
        }
        let valid: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
        self.counts.retain(|id, _| valid.contains(id.as_str()));
    }

    fn step<Look>(&mut self, items: &[PieItem<Look>], steps: i64) -> Result<i64, Error> {
        // Most pies have only a handful of sectors. Keep the first occurrence of each id.
        let targets = (items.len() > 16).then(|| first_by_id(items, |item| item.count));
        let mut landed = Ok(0);
        self.counts.retain(|id, count| {
            let target = match &targets {
                Some(map) => map.get(id.as_str()).copied(),
                None => items.iter().find(|item| item.id == *id).map(|item| item.count),
            };
            let Some(target) = target else { return true };
            let last = count.advance(target, steps);
            landed = landed.and_then(|landed| Ok(landed.max(last?.unwrap_or(0))));
            last.is_ok_and(|last| last.is_none())
        });
        landed
    }
}

fn first_by_id<'a, Look, Entry>(
    items: &'a [PieItem<Look>],
    entry: impl Fn(&'a PieItem<Look>) -> Entry,
) -> HashMap<&'a str, Entry> {
    items.iter().rev().map(|item| (item.id.as_str(), entry(item))).collect()
}

#[derive(Clone, Debug)]
pub struct Hover {
    ids: Vec<String>,
    frames: usize,
    selection: Vec<f64>,
    shrinks: Vec<f64>,
    start: f64,
}

impl Default for Hover {
    fn default() -> Self {
        Self { ids: Vec::new(), frames: 1, selection: Vec::new(), shrinks: Vec::new(), start: 0.0 }
    }
}

impl Hover {
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn frame(&self, time: f64) -> usize {
        let last = (self.frames - 1) as f64;
        let raw = ((time - self.start) * HOVER_RATE + 0.0001).floor();
        if raw.is_nan() { 0 } else { max(0.0, min(last, raw)) as usize }
    }

    pub fn is_running(&self, time: f64) -> bool {
        self.frames > 1 && time < self.start + (self.frames - 1) as f64 / HOVER_RATE
    }

    pub fn shrink(&self, index: usize, frame: usize) -> f64 {
        if index < self.ids.len() { self.shrinks[frame.min(self.frames - 1) * self.ids.len() + index] } else { 0.0 }
    }

    pub fn retarget(&mut self, ids: Vec<String>, selected: Option<&str>, time: f64) {
        let row = self.frame(time) * self.ids.len();
        let old: HashMap<&str, usize> =
            self.ids.iter().enumerate().rev().map(|(index, id)| (id.as_str(), row + index)).collect();
        let places: Vec<Option<usize>> = ids.iter().map(|id| old.get(id.as_str()).copied()).collect();
        let start = |values: &[f64]| places.iter().map(|place| place.map_or(0.0, |place| values[place])).collect();
        let selected = selected.and_then(|selected| ids.iter().position(|id| id == selected));
        let result = simulate(start(&self.selection), start(&self.shrinks), selected, HOVER_STEP);
        (self.selection, self.shrinks, self.frames) = result;
        self.ids = ids;
        self.start = time;
    }

    pub fn finish(&mut self, time: f64) {
        self.start = time - self.frames as f64 / HOVER_RATE;
    }
}

pub fn simulate(
    mut selection: Vec<f64>,
    mut radius: Vec<f64>,
    selected: Option<usize>,
    step: f64,
) -> (Vec<f64>, Vec<f64>, usize) {
    let width = selection.len();
    let mut frames = 1;
    while frames < MAX_FRAMES {
        let row = selection.len() - width;
        let mut any = false;
        for index in 0..width {
            let value = selection[row + index];
            let next = if Some(index) == selected {
                min(value + step, 1.0)
            } else if value > 0.0 {
                max(0.0, value - step)
            } else {
                0.0
            };
            any = any || next > 0.0;
            selection.push(next);
        }
        for index in 0..width {
            let value = radius[row + index];
            let next = if any && selection[row + width + index] == 0.0 {
                min(value + step, 1.0)
            } else {
                max(value - step, 0.0)
            };
            radius.push(next);
        }
        let end = row + width;
        if selection[row..end] == selection[end..] && radius[row..end] == radius[end..] {
            selection.truncate(end);
            radius.truncate(end);
            break;
        }
        frames += 1;
    }
    (selection, radius, frames)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sector {
    pub index: usize,
    pub count: i64,
    pub start: f64,
    pub end: f64,
    pub radius: f64,
}

impl Sector {
    pub fn middle(&self) -> f64 {
        (self.start + self.end) / 2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieLayout {
    pub size: Size,
    pub stroke_width: f64,
}

impl PieLayout {
    pub fn chart_frame(&self) -> Rect {
        Rect { x: self.size.width / 2.0 - 100.0, y: self.size.height / 2.0 - 100.0, width: PIE_SIDE, height: PIE_SIDE }
    }

    pub fn inner_radius(&self) -> f64 {
        min(self.size.width, self.size.height) / 5.0
    }

    pub fn base_radius(&self) -> f64 {
        min(self.size.width, self.size.height) / 2.0 - self.stroke_width - 8.0
    }

    pub fn total_limit(&self) -> f64 {
        self.inner_radius() * 2.0
    }

    pub fn radius(&self, shrink: f64, visible: usize) -> f64 {
        max(self.inner_radius(), if visible > 1 { self.base_radius() - 5.0 * shrink } else { self.base_radius() })
    }

    pub fn sectors<Look>(
        &self,
        items: &[PieItem<Look>],
        counting: &HashMap<String, PieCount>,
        shrink: impl Fn(usize) -> f64,
    ) -> (Vec<Sector>, f64) {
        let shown = |(index, item): (usize, &PieItem<Look>)| {
            let count = counting.get(&item.id).map_or(item.count, |count| count.value);
            Sector { index, count, start: 0.0, end: 0.0, radius: shrink(index) }
        };
        let mut sectors: Vec<Sector> = items.iter().enumerate().map(shown).collect();
        let (visible, total) = self.lay(&mut sectors);
        sectors.truncate(visible);
        (sectors, total)
    }

    pub fn lay(&self, sectors: &mut [Sector]) -> (usize, f64) {
        let shown = sectors.iter().filter(|sector| sector.count > 0);
        let (visible, total) = shown.fold((0, 0.0), |(visible, total), sector| (visible + 1, total + sector.count as f64));
        let (mut start, mut place) = (INITIAL_ANGLE, 0);
        for from in 0..sectors.len() {
            let sector = sectors[from];
            if sector.count > 0 {
                let end = start + 2.0 * PI * (sector.count as f64 / total);
                sectors[place] = Sector { start, end, radius: self.radius(sector.radius, visible), ..sector };
                (start, place) = (end, place + 1);
            }
        }
        (visible, total)
    }

    pub fn total_frame(&self, total: Size) -> Rect {
        Rect {
            x: ((self.size.width - total.width) / 2.0).round(),
            y: ((self.size.height - total.height) / 2.0).round(),
            width: total.width,
            height: total.height,
        }
    }

    pub fn percentage(count: i64, total: f64) -> Option<i64> {
        let fraction = count as f64 / total;
        (fraction >= 0.04 && fraction != 1.0 && fraction.is_finite()).then(|| (count as f64 * 100.0 / total) as i64)
    }

    pub fn label(middle: f64, radius: f64) -> (f64, Point) {
        let font_size = (4.0 + (radius / 7.0 - 4.0) * FONT_FRACTION).floor();
        let offset = label_offset(radius);
        (font_size, Point { x: 100.0 + middle.cos() * offset, y: 100.0 + middle.sin() * offset })
    }

    pub fn sector_at(&self, point: Point, sectors: &[Sector]) -> Option<Sector> {
        self.place_at(point, sectors).map(|place| sectors[place])
    }

    pub fn place_at(&self, point: Point, sectors: &[Sector]) -> Option<usize> {
        let (dx, dy) = (self.size.width / 2.0 - point.x, self.size.height / 2.0 - point.y);
        let distance = dx.hypot(dy);
        if !(self.inner_radius()..=self.base_radius()).contains(&distance) {
            return None;
        }
        let angle = dy.atan2(dx) + PI;
        let next = angle + 2.0 * PI;
        let holds = |sector: &Sector| {
            angle >= sector.start && angle <= sector.end || next >= sector.start && next <= sector.end
        };
        sectors.iter().position(holds)
    }

    pub fn tooltip_origin(&self, sector: &Sector) -> Point {
        self.tooltip_at(sector.middle())
    }

    pub fn tooltip_at(&self, middle: f64) -> Point {
        let offset = label_offset(self.base_radius());
        let (x, y) = (middle.cos(), middle.sin());
        Point {
            x: (x * offset + self.size.width / 2.0 + x * 5.0).floor(),
            y: (y * offset + self.size.height / 2.0 + y * 5.0).floor(),
        }
    }
}

fn label_offset(radius: f64) -> f64 {
    let radius = radius - 5.0;
    radius / 2.0 + radius / 2.0 * (1.0 - FONT_FRACTION) + 15.0
}

pub fn shade_amount(place: f64) -> f64 {
    match SHADE_STOPS.iter().position(|stop| stop.0 >= place) {
        None | Some(0) => 1.0,
        Some(next) => {
            let (from, to) = (SHADE_STOPS[next - 1], SHADE_STOPS[next]);
            from.1 + (to.1 - from.1) * (place - from.0) / (to.0 - from.0)
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Life {
    pub velocity: f64,
    pub alpha: f32,
    pub scale: f64,
}

impl Life {
    pub const START: f64 = 0.4 * 105.0;

    pub fn duration(&self) -> f64 {
        (110.0 - Self::START) / self.velocity
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub direction: Point,
    pub cycle: Vec<Life>,
    pub total: f64,
}

impl Track {
    pub fn at(&self, time: f64) -> (Life, f64) {
        let mut left = time % self.total;
        if left < 0.0 {
            left += self.total;
        }
        for life in &self.cycle {
            if left < life.duration() {
                return (*life, Life::START + life.velocity * left);
            }
            left -= life.duration();
        }
        (self.cycle[0], Life::START)
    }

    pub fn point(&self, offset: f64) -> Point {
        Point { x: 100.0 + self.direction.x * offset, y: 100.0 + self.direction.y * offset }
    }
}

struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn half_open(&mut self, lower: f64, upper: f64) -> f64 {
        loop {
            let unit = (self.next() & ((1 << 53) - 1)) as f64 * (f64::EPSILON / 2.0);
            let value = (upper - lower) * unit + lower;
            if value != upper {
                return value;
            }
        }
    }

    fn closed(&mut self, lower: f64, upper: f64) -> f64 {
        const MOST: u64 = 1 << 53;
        let bound = MOST + 1;
        let mut wide = u128::from(self.next()) * u128::from(bound);
        if (wide as u64) < bound {
            let least = bound.wrapping_neg() % bound;
            while (wide as u64) < least {
                wide = u128::from(self.next()) * u128::from(bound);
            }
        }
        let random = (wide >> 64) as u64;
        if random == MOST { upper } else { (upper - lower) * (random as f64 * (f64::EPSILON / 2.0)) + lower }
    }
}

pub fn tracks() -> &'static [Track] {
    static TRACKS: LazyLock<Vec<Track>> = LazyLock::new(|| {
        let mut seeded = Seeded(0x5049_4543_4841_5254);
        (0..PARTICLE_COUNT / PARTICLE_INSTANCES)
            .map(|index| {
                let angle = index as f64 / PARTICLE_COUNT as f64 * PI * 2.0;
                let cycle: Vec<Life> = (0..8)
                    .map(|_| Life {
                        velocity: seeded.half_open(20.0, 40.0),
                        alpha: seeded.half_open(0.1, 0.4) as f32,
                        scale: seeded.closed(0.5, 1.0) * 0.22,
                    })
                    .collect();
                let total = cycle.iter().fold(0.0, |total, life| total + life.duration());
                Track { direction: Point { x: angle.cos(), y: angle.sin() }, cycle, total }
            })
            .collect()
    });
    &TRACKS
}
