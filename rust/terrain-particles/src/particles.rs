use crate::Error;
use crate::rig_math::{Vec3, add, cross, length, scale, sub};
use std::ops::{Range, RangeInclusive};

pub const MAX_PARTICLES: usize = 20_000;
pub const MAX_SYSTEMS: usize = 48;
pub const HEIGHT_SIDE: usize = 48;
pub const HEIGHT_COUNT: usize = HEIGHT_SIDE * HEIGHT_SIDE;
pub const NARROW_SHARE: f32 = 0.35;

const MAX_SPLASHES: usize = 3;
const MAX_COORDINATE: f32 = 1e15;
const CLOCK_WRAP: f64 = 4096.0;
const HOP_SECONDS: f32 = 0.35;
const BISECTIONS: usize = 10;
const MAX_FRACTION: f32 = f32::from_bits(0x3f7f_ffff);
const PHASE_TURN: f32 = f32::from_bits(0x40c9_0f28);
const HOP_HALF_TURN: f32 = f32::from_bits(0x4049_0fd0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub origin: [f32; 2],
    pub cell: f32,
}

impl Grid {
    pub fn centered(center: [f32; 2], cell: f32) -> Result<Self, Error> {
        if !valid_coordinates(center) {
            return Err(Error::InvalidData);
        }
        let half_span = (cell * HEIGHT_SIDE as f32) / 2.0;
        let grid = Self {
            origin: center.map(|coordinate| ((coordinate - half_span) / cell).floor() * cell),
            cell,
        };
        grid.validate()?;
        Ok(grid)
    }

    fn validate(self) -> Result<(), Error> {
        if !valid_coordinates(self.origin) || !(self.cell > 0.0 && self.cell <= MAX_COORDINATE) {
            return Err(Error::InvalidData);
        }
        Ok(())
    }

    #[inline(always)]
    fn index(self, coordinate: f32, axis: usize) -> usize {
        self.cell_coordinate(coordinate, axis)
            .clamp(0.0, (HEIGHT_SIDE - 1) as f32) as usize
    }

    #[inline(always)]
    fn cell_coordinate(self, coordinate: f32, axis: usize) -> f32 {
        ((coordinate - self.origin[axis]) / self.cell).floor()
    }

    fn obstacle_range(self, lo: f32, hi: f32, axis: usize) -> Option<RangeInclusive<usize>> {
        let first = self.cell_coordinate(lo, axis).max(0.0);
        let last = self.cell_coordinate(hi, axis).min((HEIGHT_SIDE - 1) as f32);
        (first <= last).then_some(first as usize..=last as usize)
    }

    #[inline(always)]
    fn height(self, samples: &[f32; HEIGHT_COUNT], x: f32, z: f32) -> f32 {
        samples[self.index(z, 1) * HEIGHT_SIDE + self.index(x, 0)]
    }

    pub fn height_at(self, samples: &[f32; HEIGHT_COUNT], x: f32, z: f32) -> Result<f32, Error> {
        self.validate()?;
        if !valid_coordinates([x, z]) {
            return Err(Error::InvalidData);
        }
        Ok(self.height(samples, x, z))
    }

    pub fn sample_axes(self) -> [[f32; HEIGHT_SIDE]; 2] {
        self.origin
            .map(|origin| std::array::from_fn(|index| origin + (index as f32 + 0.5) * self.cell))
    }

    pub fn update_cell(
        self,
        center: [f32; 2],
        extent: f32,
        time: f64,
        previous: Option<([f32; 2], f64)>,
    ) -> Result<Option<f32>, Error> {
        if !valid_coordinates(center)
            || !(0.0..=MAX_COORDINATE).contains(&extent)
            || !time.is_finite()
        {
            return Err(Error::InvalidData);
        }
        let cell = (extent * 2.0 / HEIGHT_SIDE as f32).max(0.05);
        if previous.is_some_and(|(previous_center, previous_time)| {
            let [dx, dz] = std::array::from_fn(|axis| center[axis] - previous_center[axis]);
            (dx * dx + dz * dz).sqrt() <= cell * 2.0
                && (cell - self.cell).abs() <= 1e-4
                && time - previous_time <= 0.25
                && time >= previous_time
        }) {
            return Ok(None);
        }
        Ok(Some(cell))
    }

    pub fn sample_into(
        self,
        mut terrain: impl FnMut(f32, f32) -> Option<f32>,
        obstacles: impl IntoIterator<Item = Bounds>,
        samples: &mut [f32; HEIGHT_COUNT],
    ) -> Result<(), Error> {
        self.validate()?;
        let [xs, zs] = self.sample_axes();
        let (rows, _) = samples.as_chunks_mut::<HEIGHT_SIDE>();
        for (z, values) in zs.into_iter().zip(rows) {
            for (x, height) in xs.into_iter().zip(values) {
                *height = terrain(x, z).unwrap_or(0.0);
                if !valid_height(*height) {
                    return Err(Error::InvalidData);
                }
            }
        }
        self.apply_obstacles(samples, obstacles);
        Ok(())
    }

    pub fn rebuild_samples(
        self,
        samples: &[f32],
        obstacles: impl IntoIterator<Item = Bounds>,
    ) -> Result<[f32; HEIGHT_COUNT], Error> {
        let mut output = [0.0; HEIGHT_COUNT];
        self.rebuild_samples_into(samples, obstacles, &mut output)?;
        Ok(output)
    }

    pub fn rebuild_samples_into(
        self,
        samples: &[f32],
        obstacles: impl IntoIterator<Item = Bounds>,
        output: &mut [f32; HEIGHT_COUNT],
    ) -> Result<(), Error> {
        self.validate()?;
        let samples: &[f32; HEIGHT_COUNT] =
            samples.try_into().map_err(|_| Error::InvalidDimensions)?;
        for (out, &height) in output.iter_mut().zip(samples) {
            *out = if valid_height(height) { height } else { 0.0 };
        }
        self.apply_obstacles(output, obstacles);
        Ok(())
    }

    fn apply_obstacles(
        self,
        samples: &mut [f32; HEIGHT_COUNT],
        obstacles: impl IntoIterator<Item = Bounds>,
    ) {
        let [x0, z0] = self.origin;
        let span = self.cell * HEIGHT_SIDE as f32;
        let (rows, _) = samples.as_chunks_mut::<HEIGHT_SIDE>();
        for Bounds { lo, hi } in obstacles {
            if !valid_coordinates(lo) || !valid_coordinates(hi) || lo[1] > hi[1] {
                continue;
            }
            if hi[1] - lo[1] >= 30.0
                || lo[1] >= 6.0
                || hi[0] <= x0
                || hi[2] <= z0
                || lo[0] >= x0 + span
                || lo[2] >= z0 + span
            {
                continue;
            }
            let (Some(x), Some(z)) = (
                self.obstacle_range(lo[0], hi[0], 0),
                self.obstacle_range(lo[2], hi[2], 1),
            ) else {
                continue;
            };
            for row in &mut rows[z] {
                for height in &mut row[x.clone()] {
                    if *height < hi[1] {
                        *height = hi[1];
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub lo: Vec3,
    pub hi: Vec3,
}

pub struct Heights {
    grid: Grid,
    last_update: Option<HeightUpdate>,
    samples: [f32; HEIGHT_COUNT],
}

struct HeightUpdate {
    time: f64,
    center: [f32; 2],
}

impl Default for Heights {
    fn default() -> Self {
        Self {
            grid: Grid {
                origin: [0.0; 2],
                cell: 1.0,
            },
            last_update: None,
            samples: [0.0; HEIGHT_COUNT],
        }
    }
}

impl Heights {
    pub fn grid(&self) -> Grid {
        self.grid
    }

    pub fn samples(&self) -> &[f32; HEIGHT_COUNT] {
        &self.samples
    }

    pub fn height(&self, x: f32, z: f32) -> Result<f32, Error> {
        self.grid.height_at(&self.samples, x, z)
    }

    pub fn update(
        &mut self,
        center: [f32; 2],
        extent: f32,
        time: f64,
        terrain: impl FnMut(f32, f32) -> Option<f32>,
        obstacles: &[Bounds],
    ) -> Result<bool, Error> {
        let previous = self
            .last_update
            .as_ref()
            .map(|last| (last.center, last.time));
        let Some(cell) = self.grid.update_cell(center, extent, time, previous)? else {
            return Ok(false);
        };
        self.rebuild(center, cell, terrain, obstacles)?;
        self.last_update = Some(HeightUpdate { time, center });
        Ok(true)
    }

    pub fn rebuild(
        &mut self,
        center: [f32; 2],
        cell: f32,
        terrain: impl FnMut(f32, f32) -> Option<f32>,
        obstacles: &[Bounds],
    ) -> Result<(), Error> {
        let grid = Grid::centered(center, cell)?;
        let mut samples = [0.0; HEIGHT_COUNT];
        grid.sample_into(terrain, obstacles.iter().copied(), &mut samples)?;
        self.grid = grid;
        self.samples = samples;
        self.last_update = None;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spec<'a> {
    pub count: usize,
    pub follow_camera: bool,
    pub area: Vec3,
    pub velocity_low: Vec3,
    pub velocity_high: Vec3,
    pub gravity: Vec3,
    pub wind: f32,
    pub drag: f32,
    pub wander: f32,
    pub life: [f32; 2],
    pub cycle: [f32; 2],
    pub size: [f32; 2],
    pub stretch: f32,
    pub color_start: u32,
    pub color_end: u32,
    pub glyphs: &'a [u8],
    pub spin: [f32; 2],
    pub collide: bool,
    pub bounce: f32,
    pub splash_glyphs: &'a [u8],
    pub splash_count: usize,
    pub splash_size: f32,
    pub splash_life: f32,
    pub far_fade: f32,
    pub lit: bool,
    pub seed: u32,
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            count: 0,
            follow_camera: false,
            area: [10.0, 4.0, 10.0],
            velocity_low: [0.0; 3],
            velocity_high: [0.0; 3],
            gravity: [0.0; 3],
            wind: 0.0,
            drag: 0.0,
            wander: 0.0,
            life: [2.0; 2],
            cycle: [0.0; 2],
            size: [0.12; 2],
            stretch: 0.0,
            color_start: u32::MAX,
            color_end: u32::MAX,
            glyphs: b"*",
            spin: [0.0; 2],
            collide: false,
            bounce: 0.0,
            splash_glyphs: b"",
            splash_count: 0,
            splash_size: 0.12,
            splash_life: 0.16,
            far_fade: 0.0,
            lit: true,
            seed: 1,
        }
    }
}

impl Spec<'_> {
    fn validate(&self, centre: Vec3, wind_velocity: Vec3) -> Result<(), Error> {
        if self.count > MAX_PARTICLES || self.splash_count > MAX_SPLASHES {
            return Err(Error::InvalidDimensions);
        }
        let within = |values: &[f32], range: std::ops::RangeInclusive<f32>| {
            values.iter().all(|value| range.contains(value))
        };
        if !valid_coordinates(centre)
            || !valid_coordinates(wind_velocity)
            || !within(&self.area, 0.1..=200.0)
            || !within(&self.velocity_low, -200.0..=200.0)
            || !within(&self.velocity_high, -200.0..=200.0)
            || !within(&self.gravity, -100.0..=100.0)
            || !within(&[self.wind], 0.0..=4.0)
            || !within(&[self.drag], 0.0..=20.0)
            || !within(&[self.wander], 0.0..=10.0)
            || !within(&self.life, 0.02..=60.0)
            || !within(&self.cycle, 0.0..=120.0)
            || !within(&self.size[..1], 0.005..=5.0)
            || !within(&self.size[1..], 0.0..=5.0)
            || !within(&self.spin, -40.0..=40.0)
            || !within(&[self.stretch, self.far_fade, self.bounce], 0.0..=1.0)
            || !within(&[self.splash_size], 0.01..=2.0)
            || !within(&[self.splash_life], 0.02..=2.0)
        {
            return Err(Error::InvalidData);
        }
        Ok(())
    }

    pub fn bounds(&self, centre: Vec3, wind_velocity: Vec3) -> Result<Bounds, Error> {
        self.validate(centre, wind_velocity)?;
        let half = if self.follow_camera {
            [1000.0; 3]
        } else {
            let speed = length(self.velocity_low).max(length(self.velocity_high))
                + length(wind_velocity) * self.wind;
            let life = self.life[1];
            let reach = (speed * life
                + 0.5 * length(self.gravity) * life * life
                + self.wander * life
                + self.size[0].max(self.size[1]))
            .min(1000.0);
            add(scale(self.area, 0.5), [reach; 3])
        };
        Ok(Bounds {
            lo: sub(centre, half),
            hi: add(centre, half),
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct Glyphs {
    words: [u32; 4],
    count: u32,
}

impl Glyphs {
    fn new(glyphs: &[u8]) -> Self {
        Self {
            words: pack_glyphs(glyphs),
            count: glyphs.len().min(16) as u32,
        }
    }

    #[inline(always)]
    fn code(self, share: f32) -> u8 {
        let count = self.count.max(1);
        let index = ((share * count as f32) as u32).min(count - 1);
        (self.words[(index >> 2) as usize] >> ((index & 3) * 8)) as u8
    }
}

pub fn pack_glyphs(glyphs: &[u8]) -> [u32; 4] {
    let mut words = [0; 4];
    for (index, &glyph) in glyphs.iter().take(16).enumerate() {
        words[index >> 2] |= u32::from(glyph) << ((index & 3) * 8);
    }
    words
}

#[derive(Clone, Copy, Debug)]
pub struct System {
    count: usize,
    centre: Vec3,
    area: Vec3,
    span: f32,
    velocity_low: Vec3,
    velocity_range: Vec3,
    gravity: Vec3,
    wind: Vec3,
    drag: f32,
    wander: f32,
    life: [f32; 2],
    cycle: [f32; 2],
    size: [f32; 2],
    stretch: f32,
    color_start: Vec3,
    color_end: Vec3,
    glyphs: Glyphs,
    spin: [f32; 2],
    grid: Option<Grid>,
    bounce: f32,
    splash_glyphs: Glyphs,
    splash_count: usize,
    splash_size: f32,
    splash_life: f32,
    far_fade: f32,
    lit: bool,
    seed: u32,
}

impl System {
    pub fn prepare(
        spec: &Spec<'_>,
        centre: Vec3,
        wind_velocity: Vec3,
        grid: Option<Grid>,
    ) -> Result<Self, Error> {
        spec.validate(centre, wind_velocity)?;
        if let Some(grid) = grid {
            grid.validate()?;
        }
        Ok(Self {
            count: spec.count,
            centre,
            area: spec.area,
            span: if spec.follow_camera {
                spec.area[0].max(spec.area[2])
            } else {
                0.0
            },
            velocity_low: spec.velocity_low,
            velocity_range: sub(spec.velocity_high, spec.velocity_low),
            gravity: spec.gravity,
            wind: scale(wind_velocity, spec.wind),
            drag: spec.drag,
            wander: spec.wander,
            life: spec.life,
            cycle: spec.cycle,
            size: spec.size,
            stretch: spec.stretch,
            color_start: rgb(spec.color_start),
            color_end: rgb(spec.color_end),
            glyphs: Glyphs::new(spec.glyphs),
            spin: spec.spin,
            grid: grid.filter(|_| spec.collide),
            bounce: spec.bounce,
            splash_glyphs: Glyphs::new(spec.splash_glyphs),
            splash_count: if spec.collide { spec.splash_count } else { 0 },
            splash_size: spec.splash_size,
            splash_life: spec.splash_life,
            far_fade: spec.far_fade,
            lit: spec.lit,
            seed: spec.seed,
        })
    }

    pub fn from_gpu(
        values: [[f32; 4]; 12],
        codes: [u32; 4],
        splash_codes: [u32; 4],
        counts: [u32; 4],
    ) -> Result<Self, Error> {
        let [
            centre,
            area,
            low,
            high,
            accel,
            life,
            size,
            start,
            end,
            spin,
            grid,
            wind,
        ] = values;
        let [glyph_count, count, splashes, seed] = counts;
        if count as usize > MAX_PARTICLES
            || glyph_count > 16
            || splashes >> 8 > 16
            || (splashes & 255) as usize > MAX_SPLASHES
        {
            return Err(Error::InvalidDimensions);
        }
        let within = |values: &[f32], range: RangeInclusive<f32>| {
            values.iter().all(|value| range.contains(value))
        };
        if !values.into_iter().all(valid_coordinates)
            || xyz(area)
                .into_iter()
                .any(|axis| axis != 0.0 && !(0.1..=200.0).contains(&axis))
            || !within(&life[..2], 0.02..=60.0)
            || !within(&life[2..], 0.0..=120.0)
            || !within(&size[..1], 0.005..=5.0)
            || !within(&size[1..2], 0.0..=5.0)
            || !within(&size[2..], 0.0..=1.0)
            || !within(&[end[3]], 0.0..=1.0)
            || !within(&spin[2..3], 0.01..=2.0)
            || !within(&spin[3..], 0.02..=2.0)
            || !within(&[low[3]], 0.0..=20.0)
            || !within(&[accel[3]], 0.0..=10.0)
        {
            return Err(Error::InvalidData);
        }
        let grid = if grid[3] > 0.5 {
            let grid = Grid {
                origin: [grid[0], grid[1]],
                cell: grid[2],
            };
            grid.validate()?;
            Some(grid)
        } else {
            None
        };
        Ok(Self {
            count: count as usize,
            centre: xyz(centre),
            area: xyz(area),
            span: area[3],
            velocity_low: xyz(low),
            velocity_range: sub(xyz(high), xyz(low)),
            gravity: xyz(accel),
            wind: xyz(wind),
            drag: low[3],
            wander: accel[3],
            life: [life[0], life[1]],
            cycle: [life[2], life[3]],
            size: [size[0], size[1]],
            stretch: size[2],
            color_start: xyz(start),
            color_end: xyz(end),
            glyphs: Glyphs {
                words: codes,
                count: glyph_count,
            },
            spin: [spin[0], spin[1]],
            grid,
            bounce: end[3],
            splash_glyphs: Glyphs {
                words: splash_codes,
                count: splashes >> 8,
            },
            splash_count: (splashes & 255) as usize,
            splash_size: spin[2],
            splash_life: spin[3],
            far_fade: size[3],
            lit: start[3] > 0.5,
            seed,
        })
    }
}

fn xyz([x, y, z, _]: [f32; 4]) -> Vec3 {
    [x, y, z]
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub time: f64,
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub budget: usize,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            time: 0.0,
            eye: [0.0; 3],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            budget: MAX_PARTICLES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub centre: Vec3,
    pub across: Vec3,
    pub along: Vec3,
    pub color: Vec3,
    pub code: u8,
    pub is_narrow: bool,
    pub is_lit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleState {
    pub hash: u32,
    pub life: f32,
    pub age: f32,
    pub start: Vec3,
    pub velocity: Vec3,
    pub phase: f32,
    pub landing: Option<f32>,
    pub position_at_age: Vec3,
    pub velocity_at_age: Vec3,
}

#[derive(Clone, Copy)]
struct HeightSamples<'a> {
    samples: &'a [f32; HEIGHT_COUNT],
    min: f32,
    max: f32,
}

impl<'a> HeightSamples<'a> {
    fn new(samples: &'a [f32]) -> Result<Self, Error> {
        let samples: &[f32; HEIGHT_COUNT] =
            samples.try_into().map_err(|_| Error::InvalidDimensions)?;
        let (mut min, mut max) = (MAX_COORDINATE, -MAX_COORDINATE);
        for &height in samples {
            if !valid_height(height) {
                return Err(Error::InvalidData);
            }
            min = min.min(height);
            max = max.max(height);
        }
        Ok(Self { samples, min, max })
    }
}

pub struct Batch<'a> {
    systems: &'a [System],
    frame: Frame,
    heights: Option<HeightSamples<'a>>,
    clock: f32,
    wraps: f32,
    count: usize,
}

impl<'a> Batch<'a> {
    pub fn new(
        systems: &'a [System],
        frame: &Frame,
        heights: Option<&'a [f32]>,
    ) -> Result<Self, Error> {
        if systems.len() > MAX_SYSTEMS || frame.budget > MAX_PARTICLES {
            return Err(Error::InvalidDimensions);
        }
        let clock = (frame.time % CLOCK_WRAP) as f32;
        let wraps = (frame.time / CLOCK_WRAP).floor() as f32;
        if !clock.is_finite()
            || !wraps.is_finite()
            || !valid_coordinates(frame.eye)
            || !valid_coordinates(frame.right)
            || !valid_coordinates(frame.up)
        {
            return Err(Error::InvalidData);
        }
        let heights = heights.map(HeightSamples::new).transpose()?;
        let count = systems
            .iter()
            .map(|system| system.count)
            .sum::<usize>()
            .min(frame.budget);
        Ok(Self {
            systems,
            frame: *frame,
            heights,
            clock,
            wraps,
            count,
        })
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn jobs(&self, range: Range<usize>) -> impl Iterator<Item = (&System, Range<usize>)> {
        self.systems
            .iter()
            .scan(0usize, move |offset, system| {
                let start = *offset;
                if start >= range.end {
                    return None;
                }
                *offset += system.count;
                let indices =
                    range.start.saturating_sub(start)..(range.end - start).min(system.count);
                Some((system, indices))
            })
            .filter(|(_, indices)| !indices.is_empty())
    }

    fn validate_range(&self, range: &Range<usize>) -> Result<(), Error> {
        if range.start > range.end || range.end > self.count {
            return Err(Error::InvalidDimensions);
        }
        Ok(())
    }

    pub fn card_capacity(&self, range: Range<usize>) -> Result<usize, Error> {
        self.validate_range(&range)?;
        Ok(self
            .jobs(range)
            .map(|(system, indices)| {
                let splashes = if system.grid.is_some() && self.heights.is_some() {
                    system.splash_count
                } else {
                    0
                };
                indices.len() * (1 + splashes)
            })
            .sum())
    }

    pub fn step_range(&self, range: Range<usize>, cards: &mut Vec<Card>) -> Result<(), Error> {
        let capacity = self.card_capacity(range.clone())?;
        cards
            .try_reserve(capacity.saturating_sub(cards.len()))
            .map_err(|_| Error::InvalidDimensions)?;
        cards.clear();
        self.for_each_card(range, |card| cards.push(card))
    }

    pub fn for_each_card(
        &self,
        range: Range<usize>,
        mut emit: impl FnMut(Card),
    ) -> Result<(), Error> {
        self.validate_range(&range)?;
        for (system, indices) in self.jobs(range) {
            let flight = Flight::new(self, system);
            flight.run_range(indices, &mut emit);
        }
        Ok(())
    }

    fn flight(&self, index: usize) -> Result<(Flight<'_>, usize), Error> {
        if index >= self.count {
            return Err(Error::InvalidDimensions);
        }
        let (system, indices) = self
            .jobs(index..index + 1)
            .next()
            .ok_or(Error::InvalidDimensions)?;
        Ok((Flight::new(self, system), indices.start))
    }

    pub fn state(&self, index: usize) -> Result<ParticleState, Error> {
        let (flight, index) = self.flight(index)?;
        let particle = flight.particle(index);
        let Particle {
            hash, life, age, ..
        } = particle;
        Ok(ParticleState {
            hash,
            life,
            age,
            start: particle.start,
            velocity: particle.velocity,
            phase: particle.phase,
            landing: flight.landing(&particle, None),
            position_at_age: flight.position(&particle, age),
            velocity_at_age: flight.velocity(&particle, age),
        })
    }

    pub fn particle(&self, index: usize) -> Result<Particle, Error> {
        let (flight, index) = self.flight(index)?;
        Ok(flight.particle(index))
    }

    pub fn probe(
        &self,
        index: usize,
        particle: &Particle,
        age: f32,
    ) -> Result<(Option<f32>, Vec3, Vec3), Error> {
        let (flight, _) = self.flight(index)?;
        if !valid_coordinates(particle.start)
            || !valid_coordinates(particle.velocity)
            || !valid_coordinates([particle.phase, age])
            || !(0.02..=60.0).contains(&particle.life)
        {
            return Err(Error::InvalidData);
        }
        Ok((
            flight.landing(particle, None),
            flight.position(particle, age),
            flight.velocity(particle, age),
        ))
    }
}

pub fn step(
    systems: &[System],
    frame: &Frame,
    heights: Option<&[f32]>,
    cards: &mut Vec<Card>,
) -> Result<(), Error> {
    let batch = Batch::new(systems, frame, heights)?;
    batch.step_range(0..batch.len(), cards)
}

pub struct Particle {
    pub hash: u32,
    pub life: f32,
    pub age: f32,
    pub start: Vec3,
    pub velocity: Vec3,
    pub phase: f32,
}

struct Flight<'a> {
    system: &'a System,
    heights: Option<(Grid, HeightSamples<'a>)>,
    frame: &'a Frame,
    clock: f32,
    wraps: f32,
    settled: Option<Vec3>,
}

struct Motion {
    linear: Vec3,
    response: Vec3,
    response_factor: f32,
}

impl Motion {
    fn coordinate(&self, start: f32, age: f32, axis: usize) -> f32 {
        (start + self.linear[axis] * age) + self.response[axis] * self.response_factor
    }
}

impl<'a> Flight<'a> {
    fn new(batch: &'a Batch<'a>, system: &'a System) -> Self {
        Self {
            system,
            heights: system.grid.zip(batch.heights),
            frame: &batch.frame,
            clock: batch.clock,
            wraps: batch.wraps,
            settled: (system.drag > 1e-3).then(|| divide(system.gravity, system.drag)),
        }
    }

    fn timing(&self, index: usize) -> (u32, f32, f32) {
        let s = self.system;
        let hash = hash(index, s.seed);
        let life = mix(s.life, random(hash, 1));
        let cycle = life.max(mix(s.cycle, random(hash, 2)));
        let turns =
            self.wraps * fract(CLOCK_WRAP as f32 / cycle) + self.clock / cycle + random(hash, 3);
        (hash, life, fract(turns) * cycle)
    }

    fn particle(&self, index: usize) -> Particle {
        let (hash, life, age) = self.timing(index);
        self.spawn(hash, life, age)
    }

    fn spawn(&self, hash: u32, life: f32, age: f32) -> Particle {
        let s = self.system;
        let share = [random(hash, 4), random(hash, 5), random(hash, 6)];
        let mut start = add(s.centre, multiply(sub(share, [0.5, 0.5, 0.5]), s.area));
        if s.span > 0.0 {
            start[0] = share[0] * s.span;
            start[2] = share[2] * s.span;
        }
        let velocity = add(
            add(
                s.velocity_low,
                multiply(
                    s.velocity_range,
                    [random(hash, 7), random(hash, 8), random(hash, 9)],
                ),
            ),
            s.wind,
        );
        Particle {
            hash,
            life,
            age,
            start,
            velocity,
            phase: random(hash, 10) * PHASE_TURN,
        }
    }

    fn run_range(&self, indices: Range<usize>, emit: &mut impl FnMut(Card)) {
        const TILE: usize = 64;
        let s = self.system;
        let splash_life = if s.splash_count > 0 && self.heights.is_some() {
            s.splash_life
        } else {
            0.0
        };
        let mut live_hash = [0u32; TILE];
        let mut live_life = [0.0f32; TILE];
        let mut live_age = [0.0f32; TILE];
        let mut live = 0usize;
        let use_wraps = self.wraps != 0.0 || self.clock < 0.0;
        let mut idx = indices.start;
        let end = indices.end;
        while idx + 4 <= end {
            let h = hash4(
                [idx as u32, (idx + 1) as u32, (idx + 2) as u32, (idx + 3) as u32],
                s.seed,
            );
            let life = mix4(s.life, random4(h, 1));
            let c_raw = mix4(s.cycle, random4(h, 2));
            let cycle = [
                life[0].max(c_raw[0]),
                life[1].max(c_raw[1]),
                life[2].max(c_raw[2]),
                life[3].max(c_raw[3]),
            ];
            let r3 = random4(h, 3);
            let turns = if use_wraps {
                let wf = fract4([
                    CLOCK_WRAP as f32 / cycle[0],
                    CLOCK_WRAP as f32 / cycle[1],
                    CLOCK_WRAP as f32 / cycle[2],
                    CLOCK_WRAP as f32 / cycle[3],
                ]);
                [
                    self.wraps * wf[0] + self.clock / cycle[0] + r3[0],
                    self.wraps * wf[1] + self.clock / cycle[1] + r3[1],
                    self.wraps * wf[2] + self.clock / cycle[2] + r3[2],
                    self.wraps * wf[3] + self.clock / cycle[3] + r3[3],
                ]
            } else {
                [
                    self.clock / cycle[0] + r3[0],
                    self.clock / cycle[1] + r3[1],
                    self.clock / cycle[2] + r3[2],
                    self.clock / cycle[3] + r3[3],
                ]
            };
            let ft = fract4(turns);
            let age = [
                ft[0] * cycle[0],
                ft[1] * cycle[1],
                ft[2] * cycle[2],
                ft[3] * cycle[3],
            ];
            for lane in 0..4 {
                if age[lane] - life[lane] <= splash_life {
                    live_hash[live] = h[lane];
                    live_life[live] = life[lane];
                    live_age[live] = age[lane];
                    live += 1;
                }
            }
            if live > TILE - 4 {
                let flush_n = live & !3;
                self.flush_live(&live_hash[..flush_n], &live_life[..flush_n], &live_age[..flush_n], emit);
                let rem = live - flush_n;
                for k in 0..rem {
                    live_hash[k] = live_hash[flush_n + k];
                    live_life[k] = live_life[flush_n + k];
                    live_age[k] = live_age[flush_n + k];
                }
                live = rem;
            }
            idx += 4;
        }
        while idx < end {
            let (h, life, age) = self.timing(idx);
            if age - life <= splash_life {
                live_hash[live] = h;
                live_life[live] = life;
                live_age[live] = age;
                live += 1;
                if live == TILE {
                    self.flush_live(&live_hash, &live_life, &live_age, emit);
                    live = 0;
                }
            }
            idx += 1;
        }
        if live > 0 {
            self.flush_live(&live_hash[..live], &live_life[..live], &live_age[..live], emit);
        }
    }

    fn flush_live(
        &self,
        hashes: &[u32],
        lives: &[f32],
        ages: &[f32],
        emit: &mut impl FnMut(Card),
    ) {
        if self.heights.is_none() {
            self.flush_no_collide(hashes, lives, ages, emit);
        } else {
            self.flush_collide(hashes, lives, ages, emit);
        }
    }

    #[inline(never)]
    fn flush_no_collide(
        &self,
        hashes: &[u32],
        lives: &[f32],
        ages: &[f32],
        emit: &mut impl FnMut(Card),
    ) {
        let s = self.system;
        let has_span = s.span > 0.0;
        let has_wander = s.wander > 0.0;
        let streaks = s.stretch > 0.0;
        let has_spin = s.spin[0] != 0.0 || s.spin[1] != 0.0;
        let n = hashes.len();
        let mut i = 0;
        while i + 4 <= n {
            let h = [hashes[i], hashes[i + 1], hashes[i + 2], hashes[i + 3]];
            let life = [lives[i], lives[i + 1], lives[i + 2], lives[i + 3]];
            let age = [ages[i], ages[i + 1], ages[i + 2], ages[i + 3]];
            let r4 = random4(h, 4);
            let r5 = random4(h, 5);
            let r6 = random4(h, 6);
            let (sx, sy, sz) = if has_span {
                (
                    mul4_s(r4, s.span),
                    add4_s(mul4_s(sub4_s(r5, 0.5), s.area[1]), s.centre[1]),
                    mul4_s(r6, s.span),
                )
            } else {
                (
                    add4_s(mul4_s(sub4_s(r4, 0.5), s.area[0]), s.centre[0]),
                    add4_s(mul4_s(sub4_s(r5, 0.5), s.area[1]), s.centre[1]),
                    add4_s(mul4_s(sub4_s(r6, 0.5), s.area[2]), s.centre[2]),
                )
            };
            let r7 = random4(h, 7);
            let r8 = random4(h, 8);
            let r9 = random4(h, 9);
            let vx = add4_s(add4_s(mul4_s(r7, s.velocity_range[0]), s.velocity_low[0]), s.wind[0]);
            let vy = add4_s(add4_s(mul4_s(r8, s.velocity_range[1]), s.velocity_low[1]), s.wind[1]);
            let vz = add4_s(add4_s(mul4_s(r9, s.velocity_range[2]), s.velocity_low[2]), s.wind[2]);
            let r10 = random4(h, 10);
            let (mut px, mut py, mut pz, pvx, pvy, pvz) = if let Some(settled) = self.settled {
                let decay = [
                    (-s.drag * age[0]).exp(),
                    (-s.drag * age[1]).exp(),
                    (-s.drag * age[2]).exp(),
                    (-s.drag * age[3]).exp(),
                ];
                let rf = [
                    (1.0 - decay[0]) / s.drag,
                    (1.0 - decay[1]) / s.drag,
                    (1.0 - decay[2]) / s.drag,
                    (1.0 - decay[3]) / s.drag,
                ];
                let rx = sub4_s(vx, settled[0]);
                let ry = sub4_s(vy, settled[1]);
                let rz = sub4_s(vz, settled[2]);
                let px = add4(add4(sx, mul4_s(age, settled[0])), mul4(rx, rf));
                let py = add4(add4(sy, mul4_s(age, settled[1])), mul4(ry, rf));
                let pz = add4(add4(sz, mul4_s(age, settled[2])), mul4(rz, rf));
                if streaks {
                    (
                        px,
                        py,
                        pz,
                        add4_s(mul4(rx, decay), settled[0]),
                        add4_s(mul4(ry, decay), settled[1]),
                        add4_s(mul4(rz, decay), settled[2]),
                    )
                } else {
                    (px, py, pz, [0.0; 4], [0.0; 4], [0.0; 4])
                }
            } else {
                let rf = mul4_s(mul4(age, age), 0.5);
                let px = add4(add4(sx, mul4(vx, age)), mul4_s(rf, s.gravity[0]));
                let py = add4(add4(sy, mul4(vy, age)), mul4_s(rf, s.gravity[1]));
                let pz = add4(add4(sz, mul4(vz, age)), mul4_s(rf, s.gravity[2]));
                if streaks {
                    (
                        px,
                        py,
                        pz,
                        add4(vx, mul4_s(age, s.gravity[0])),
                        add4(vy, mul4_s(age, s.gravity[1])),
                        add4(vz, mul4_s(age, s.gravity[2])),
                    )
                } else {
                    (px, py, pz, [0.0; 4], [0.0; 4], [0.0; 4])
                }
            };
            if has_wander {
                let phase = mul4_s(r10, PHASE_TURN);
                let wy = [
                    ((age[0] * 1.3 + phase[0] * 1.9).sin() * 0.6) * s.wander,
                    ((age[1] * 1.3 + phase[1] * 1.9).sin() * 0.6) * s.wander,
                    ((age[2] * 1.3 + phase[2] * 1.9).sin() * 0.6) * s.wander,
                    ((age[3] * 1.3 + phase[3] * 1.9).sin() * 0.6) * s.wander,
                ];
                let wx = [
                    (age[0] * 1.7 + phase[0]).sin() * s.wander,
                    (age[1] * 1.7 + phase[1]).sin() * s.wander,
                    (age[2] * 1.7 + phase[2]).sin() * s.wander,
                    (age[3] * 1.7 + phase[3]).sin() * s.wander,
                ];
                let wz = [
                    (age[0] * 1.1 + phase[0] * 2.7).sin() * s.wander,
                    (age[1] * 1.1 + phase[1] * 2.7).sin() * s.wander,
                    (age[2] * 1.1 + phase[2] * 2.7).sin() * s.wander,
                    (age[3] * 1.1 + phase[3] * 2.7).sin() * s.wander,
                ];
                px = add4(px, wx);
                py = add4(py, wy);
                pz = add4(pz, wz);
            }
            if has_span {
                px = wrap4(px, s.centre[0], s.span);
                pz = wrap4(pz, s.centre[2], s.span);
            }
            let frac = [
                (age[0] / life[0]).clamp(0.0, 1.0),
                (age[1] / life[1]).clamp(0.0, 1.0),
                (age[2] / life[2]).clamp(0.0, 1.0),
                (age[3] / life[3]).clamp(0.0, 1.0),
            ];
            let size = mix4(s.size, frac);
            let cr = add4_s(mul4_s(frac, s.color_end[0] - s.color_start[0]), s.color_start[0]);
            let cg = add4_s(mul4_s(frac, s.color_end[1] - s.color_start[1]), s.color_start[1]);
            let cb = add4_s(mul4_s(frac, s.color_end[2] - s.color_start[2]), s.color_start[2]);
            if !streaks && !has_spin && s.far_fade == 0.0 {
                let acx = mul4_s(size, self.frame.right[0]);
                let acy = mul4_s(size, self.frame.right[1]);
                let acz = mul4_s(size, self.frame.right[2]);
                let alx = mul4_s(size, self.frame.up[0]);
                let aly = mul4_s(size, self.frame.up[1]);
                let alz = mul4_s(size, self.frame.up[2]);
                for k in 0..4 {
                    emit(Card {
                        centre: [px[k], py[k], pz[k]],
                        across: [acx[k], acy[k], acz[k]],
                        along: [alx[k], aly[k], alz[k]],
                        color: [cr[k], cg[k], cb[k]],
                        code: s.glyphs.code(r10[k]),
                        is_narrow: false,
                        is_lit: s.lit,
                    });
                }
                i += 4;
                continue;
            }
            let tcx = sub4_from(self.frame.eye[0], px);
            let tcy = sub4_from(self.frame.eye[1], py);
            let tcz = sub4_from(self.frame.eye[2], pz);
            let dist = len4(tcx, tcy, tcz);
            let far = mul4_s(
                [
                    ((dist[0] - 3.0) / 25.0).clamp(0.0, 1.0),
                    ((dist[1] - 3.0) / 25.0).clamp(0.0, 1.0),
                    ((dist[2] - 3.0) / 25.0).clamp(0.0, 1.0),
                    ((dist[3] - 3.0) / 25.0).clamp(0.0, 1.0),
                ],
                s.far_fade,
            );
            let fade = sub4_from(1.0, mul4_s(far, 0.65));
            let fcr = mul4(cr, fade);
            let fcg = mul4(cg, fade);
            let fcb = mul4(cb, fade);
            if streaks {
                let speed = len4(pvx, pvy, pvz);
                if speed[0] > 1e-3 && speed[1] > 1e-3 && speed[2] > 1e-3 && speed[3] > 1e-3 {
                    let ax = div4(pvx, speed);
                    let ay = div4(pvy, speed);
                    let az = div4(pvz, speed);
                    let dclamp = [
                        dist[0].max(1e-4),
                        dist[1].max(1e-4),
                        dist[2].max(1e-4),
                        dist[3].max(1e-4),
                    ];
                    let dx = div4(tcx, dclamp);
                    let dy = div4(tcy, dclamp);
                    let dz = div4(tcz, dclamp);
                    let (sidex, sidey, sidez) = cross4(ax, ay, az, dx, dy, dz);
                    let side_len = len4(sidex, sidey, sidez);
                    if side_len[0] > 1e-3
                        && side_len[1] > 1e-3
                        && side_len[2] > 1e-3
                        && side_len[3] > 1e-3
                    {
                        let rx = div4(sidex, side_len);
                        let ry = div4(sidey, side_len);
                        let rz = div4(sidez, side_len);
                        let along = add4(
                            size,
                            mul4(mul4_s(speed, s.stretch), sub4_from(1.0, mul4_s(far, 0.6))),
                        );
                        let acx = mul4(rx, size);
                        let acy = mul4(ry, size);
                        let acz = mul4(rz, size);
                        let alx = mul4(ax, along);
                        let aly = mul4(ay, along);
                        let alz = mul4(az, along);
                        for k in 0..4 {
                            emit(Card {
                                centre: [px[k], py[k], pz[k]],
                                across: [acx[k], acy[k], acz[k]],
                                along: [alx[k], aly[k], alz[k]],
                                color: [fcr[k], fcg[k], fcb[k]],
                                code: s.glyphs.code(r10[k]),
                                is_narrow: along[k] > size[k] * 2.5,
                                is_lit: s.lit,
                            });
                        }
                        i += 4;
                        continue;
                    }
                }
                for k in 0..4 {
                    emit(self.card_fast(
                        [px[k], py[k], pz[k]],
                        [tcx[k], tcy[k], tcz[k]],
                        dist[k],
                        far[k],
                        size[k],
                        [fcr[k], fcg[k], fcb[k]],
                        s.glyphs.code(r10[k]),
                        [pvx[k], pvy[k], pvz[k]],
                        if has_spin { mix(s.spin, r7[k]) * age[k] } else { 0.0 },
                    ));
                }
            } else if !has_spin {
                let acx = mul4_s(size, self.frame.right[0]);
                let acy = mul4_s(size, self.frame.right[1]);
                let acz = mul4_s(size, self.frame.right[2]);
                let alx = mul4_s(size, self.frame.up[0]);
                let aly = mul4_s(size, self.frame.up[1]);
                let alz = mul4_s(size, self.frame.up[2]);
                for k in 0..4 {
                    emit(Card {
                        centre: [px[k], py[k], pz[k]],
                        across: [acx[k], acy[k], acz[k]],
                        along: [alx[k], aly[k], alz[k]],
                        color: [fcr[k], fcg[k], fcb[k]],
                        code: s.glyphs.code(r10[k]),
                        is_narrow: false,
                        is_lit: s.lit,
                    });
                }
            } else {
                for k in 0..4 {
                    emit(self.card_fast(
                        [px[k], py[k], pz[k]],
                        [tcx[k], tcy[k], tcz[k]],
                        dist[k],
                        far[k],
                        size[k],
                        [fcr[k], fcg[k], fcb[k]],
                        s.glyphs.code(r10[k]),
                        [0.0, 0.0, 0.0],
                        mix(s.spin, r7[k]) * age[k],
                    ));
                }
            }
            i += 4;
        }
        while i < n {
            let particle = self.spawn(hashes[i], lives[i], ages[i]);
            if let Some(card) = self.flying(&particle, None) {
                emit(card);
            }
            i += 1;
        }
    }

    #[inline(never)]
    fn flush_collide(
        &self,
        hashes: &[u32],
        lives: &[f32],
        ages: &[f32],
        emit: &mut impl FnMut(Card),
    ) {
        let Some((grid, heights)) = self.heights else {
            return;
        };
        let s = self.system;
        let has_span = s.span > 0.0;
        let has_wander = s.wander > 0.0;
        let has_spin = s.spin[0] != 0.0 || s.spin[1] != 0.0;
        let splash_life = if s.splash_count > 0 { s.splash_life } else { 0.0 };
        let bounce_life = if s.bounce > 0.0 { HOP_SECONDS } else { 0.0 };
        let visible = splash_life.max(bounce_life);
        let n = hashes.len();
        let mut i = 0;
        while i + 4 <= n {
            let h = [hashes[i], hashes[i + 1], hashes[i + 2], hashes[i + 3]];
            let life = [lives[i], lives[i + 1], lives[i + 2], lives[i + 3]];
            let age = [ages[i], ages[i + 1], ages[i + 2], ages[i + 3]];
            let r4 = random4(h, 4);
            let r5 = random4(h, 5);
            let r6 = random4(h, 6);
            let (sx, sy, sz) = if has_span {
                (
                    mul4_s(r4, s.span),
                    add4_s(mul4_s(sub4_s(r5, 0.5), s.area[1]), s.centre[1]),
                    mul4_s(r6, s.span),
                )
            } else {
                (
                    add4_s(mul4_s(sub4_s(r4, 0.5), s.area[0]), s.centre[0]),
                    add4_s(mul4_s(sub4_s(r5, 0.5), s.area[1]), s.centre[1]),
                    add4_s(mul4_s(sub4_s(r6, 0.5), s.area[2]), s.centre[2]),
                )
            };
            let r7 = random4(h, 7);
            let r8 = random4(h, 8);
            let r9 = random4(h, 9);
            let vx = add4_s(add4_s(mul4_s(r7, s.velocity_range[0]), s.velocity_low[0]), s.wind[0]);
            let vy = add4_s(add4_s(mul4_s(r8, s.velocity_range[1]), s.velocity_low[1]), s.wind[1]);
            let vz = add4_s(add4_s(mul4_s(r9, s.velocity_range[2]), s.velocity_low[2]), s.wind[2]);
            let r10 = random4(h, 10);
            let phase = mul4_s(r10, PHASE_TURN);
            for k in 0..4 {
                let particle = Particle {
                    hash: h[k],
                    life: life[k],
                    age: age[k],
                    start: [sx[k], sy[k], sz[k]],
                    velocity: [vx[k], vy[k], vz[k]],
                    phase: phase[k],
                };
                self.emit_colliding_particle(
                    &particle,
                    r5[k],
                    r7[k],
                    r10[k],
                    grid,
                    heights,
                    visible,
                    has_wander,
                    has_spin,
                    emit,
                );
            }
            i += 4;
        }
        while i < n {
            let h = hashes[i];
            let r5 = random(h, 5);
            let r7 = random(h, 7);
            let r10 = random(h, 10);
            let share = [random(h, 4), r5, random(h, 6)];
            let mut start = add(s.centre, multiply(sub(share, [0.5, 0.5, 0.5]), s.area));
            if has_span {
                start[0] = share[0] * s.span;
                start[2] = share[2] * s.span;
            }
            let velocity = add(
                add(
                    s.velocity_low,
                    multiply(s.velocity_range, [r7, random(h, 8), random(h, 9)]),
                ),
                s.wind,
            );
            let particle = Particle {
                hash: h,
                life: lives[i],
                age: ages[i],
                start,
                velocity,
                phase: r10 * PHASE_TURN,
            };
            self.emit_colliding_particle(
                &particle,
                r5,
                r7,
                r10,
                grid,
                heights,
                visible,
                has_wander,
                has_spin,
                emit,
            );
            i += 1;
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn emit_colliding_particle(
        &self,
        particle: &Particle,
        r5: f32,
        r7: f32,
        r10: f32,
        grid: Grid,
        heights: HeightSamples<'a>,
        visible: f32,
        has_wander: bool,
        has_spin: bool,
        emit: &mut impl FnMut(Card),
    ) {
        let s = self.system;
        let (linear, response) = if let Some(settled) = self.settled {
            (settled, sub(particle.velocity, settled))
        } else {
            (particle.velocity, s.gravity)
        };
        let landing = self.landing_precomputed(particle, linear, response, grid, heights, Some(visible), has_wander);
        let mut cached_landing_pos: Option<Vec3> = None;
        if particle.age <= particle.life {
            let (mut shown, mut hop, mut streaks, mut hit_landed) =
                (particle.age, 0.0, s.stretch > 0.0, false);
            let mut emit_fly = true;
            if let Some(land) = landing {
                if particle.age > land {
                    let since = particle.age - land;
                    if s.bounce <= 0.0 || since > HOP_SECONDS {
                        emit_fly = false;
                    } else {
                        shown = land;
                        hop = s.bounce * 0.5 * (HOP_HALF_TURN * since / HOP_SECONDS).sin();
                        streaks = false;
                        hit_landed = true;
                    }
                }
            }
            if emit_fly {
                let (mut place, vel) = self.pos_vel_precomputed(
                    particle, linear, response, shown, streaks, has_wander,
                );
                if hit_landed {
                    cached_landing_pos = Some(place);
                }
                place[1] += hop;
                let fraction = (particle.age / particle.life).clamp(0.0, 1.0);
                let spin = if !streaks && has_spin {
                    mix(s.spin, r7) * particle.age
                } else {
                    0.0
                };
                emit(self.card(
                    place,
                    mix(s.size, fraction),
                    add(
                        s.color_start,
                        scale(sub(s.color_end, s.color_start), fraction),
                    ),
                    s.glyphs.code(r10),
                    vel,
                    if streaks && has_spin {
                        mix(s.spin, r7) * particle.age
                    } else {
                        spin
                    },
                ));
            }
        }
        if let Some(land) = landing {
            let since = particle.age - land;
            if s.splash_count > 0 && (0.0..=s.splash_life).contains(&since) {
                let [x, _, z] = match cached_landing_pos {
                    Some(pos) => pos,
                    None => self.pos_vel_precomputed(
                        particle, linear, response, land, false, has_wander,
                    ).0,
                };
                let spread = since / s.splash_life;
                let reach = if s.splash_count > 1 {
                    spread * 0.12
                } else {
                    0.0
                };
                let height = grid.height(heights.samples, x, z) + 0.02 + spread * 0.04;
                let size = s.splash_size * (0.6 + 0.6 * spread);
                let color = scale(s.color_start, 1.0 - spread * 0.6);
                for piece in 0..s.splash_count {
                    let place = if reach != 0.0 {
                        let angle = (piece as f32 + r5) * 2.094;
                        [x + angle.cos() * reach, height, z + angle.sin() * reach]
                    } else {
                        [x, height, z]
                    };
                    emit(self.card(
                        place,
                        size,
                        color,
                        s.splash_glyphs
                            .code(random(particle.hash, 20 + piece as u32)),
                        [0.0, 0.0, 0.0],
                        0.0,
                    ));
                }
            }
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn landing_precomputed(
        &self,
        particle: &Particle,
        linear: Vec3,
        response: Vec3,
        grid: Grid,
        heights: HeightSamples<'a>,
        visible_after: Option<f32>,
        has_wander: bool,
    ) -> Option<f32> {
        let s = self.system;
        let has_drag = self.settled.is_some();
        let has_span = s.span > 0.0;
        let below_ground = |age: f32| {
            let rf = if has_drag {
                (1.0 - (-s.drag * age).exp()) / s.drag
            } else {
                0.5 * age * age
            };
            let mut y = (particle.start[1] + linear[1] * age) + response[1] * rf;
            if has_wander {
                y += ((age * 1.3 + particle.phase * 1.9).sin() * 0.6) * s.wander;
            }
            if y < heights.min {
                return true;
            }
            if y < heights.max {
                let mut x = (particle.start[0] + linear[0] * age) + response[0] * rf;
                let mut z = (particle.start[2] + linear[2] * age) + response[2] * rf;
                if has_wander {
                    x += (age * 1.7 + particle.phase).sin() * s.wander;
                    z += (age * 1.1 + particle.phase * 2.7).sin() * s.wander;
                }
                if has_span {
                    x = wrap(x, s.centre[0], s.span);
                    z = wrap(z, s.centre[2], s.span);
                }
                return y < grid.height(heights.samples, x, z);
            }
            false
        };
        if !below_ground(particle.life) {
            return None;
        }
        let (mut low, mut high) = (0.0, particle.life);
        for _ in 0..BISECTIONS {
            if visible_after
                .is_some_and(|seconds| particle.age <= low || particle.age - high > seconds)
            {
                break;
            }
            let middle = (low + high) * 0.5;
            if below_ground(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        Some(high)
    }

    #[inline(always)]
    fn pos_vel_precomputed(
        &self,
        particle: &Particle,
        linear: Vec3,
        response: Vec3,
        age: f32,
        want_vel: bool,
        has_wander: bool,
    ) -> (Vec3, Vec3) {
        let s = self.system;
        let (rf, vel) = if let Some(settled) = self.settled {
            let decay = (-s.drag * age).exp();
            let rf = (1.0 - decay) / s.drag;
            let vel = if want_vel {
                add(settled, scale(response, decay))
            } else {
                [0.0, 0.0, 0.0]
            };
            (rf, vel)
        } else {
            let rf = 0.5 * age * age;
            let vel = if want_vel {
                add(particle.velocity, scale(s.gravity, age))
            } else {
                [0.0, 0.0, 0.0]
            };
            (rf, vel)
        };
        let mut x = (particle.start[0] + linear[0] * age) + response[0] * rf;
        let mut y = (particle.start[1] + linear[1] * age) + response[1] * rf;
        let mut z = (particle.start[2] + linear[2] * age) + response[2] * rf;
        if has_wander {
            y += ((age * 1.3 + particle.phase * 1.9).sin() * 0.6) * s.wander;
            x += (age * 1.7 + particle.phase).sin() * s.wander;
            z += (age * 1.1 + particle.phase * 2.7).sin() * s.wander;
        }
        if s.span > 0.0 {
            x = wrap(x, s.centre[0], s.span);
            z = wrap(z, s.centre[2], s.span);
        }
        ([x, y, z], vel)
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn card_fast(
        &self,
        place: Vec3,
        to_camera: Vec3,
        distance: f32,
        far: f32,
        size: f32,
        faded_color: Vec3,
        code: u8,
        velocity: Vec3,
        spin: f32,
    ) -> Card {
        let speed = length(velocity);
        let (mut right, mut up, mut along) = (self.frame.right, self.frame.up, size);
        if speed > 1e-3 {
            let axis = divide(velocity, speed);
            let side = cross(axis, divide(to_camera, distance.max(1e-4)));
            let side_length = length(side);
            if side_length > 1e-3 {
                right = divide(side, side_length);
                up = axis;
                along = size + speed * self.system.stretch * (1.0 - 0.6 * far);
            }
        } else if spin != 0.0 {
            let (sine, cosine) = spin.sin_cos();
            (right, up) = (
                add(scale(right, cosine), scale(up, sine)),
                sub(scale(up, cosine), scale(right, sine)),
            );
        }
        Card {
            centre: place,
            across: scale(right, size),
            along: scale(up, along),
            color: faded_color,
            code,
            is_narrow: along > size * 2.5,
            is_lit: self.system.lit,
        }
    }

    fn motion(&self, particle: &Particle, age: f32) -> Motion {
        let s = self.system;
        if let Some(settled) = self.settled {
            Motion {
                linear: settled,
                response: sub(particle.velocity, settled),
                response_factor: (1.0 - (-s.drag * age).exp()) / s.drag,
            }
        } else {
            Motion {
                linear: particle.velocity,
                response: s.gravity,
                response_factor: 0.5 * age * age,
            }
        }
    }

    fn position(&self, particle: &Particle, age: f32) -> Vec3 {
        let motion = self.motion(particle, age);
        let y = self.vertical_position(particle, &motion, age);
        let [x, z] = self.horizontal_position(particle, &motion, age);
        [x, y, z]
    }

    fn vertical_position(&self, particle: &Particle, motion: &Motion, age: f32) -> f32 {
        let y = motion.coordinate(particle.start[1], age, 1);
        let wander = self.system.wander;
        if wander > 0.0 {
            y + ((age * 1.3 + particle.phase * 1.9).sin() * 0.6) * wander
        } else {
            y
        }
    }

    fn horizontal_position(&self, particle: &Particle, motion: &Motion, age: f32) -> [f32; 2] {
        let s = self.system;
        let mut x = motion.coordinate(particle.start[0], age, 0);
        let mut z = motion.coordinate(particle.start[2], age, 2);
        if s.wander > 0.0 {
            let phase = particle.phase;
            x += (age * 1.7 + phase).sin() * s.wander;
            z += (age * 1.1 + phase * 2.7).sin() * s.wander;
        }
        if s.span > 0.0 {
            x = wrap(x, s.centre[0], s.span);
            z = wrap(z, s.centre[2], s.span);
        }
        [x, z]
    }

    fn velocity(&self, particle: &Particle, age: f32) -> Vec3 {
        if let Some(settled) = self.settled {
            add(
                settled,
                scale(
                    sub(particle.velocity, settled),
                    (-self.system.drag * age).exp(),
                ),
            )
        } else {
            add(particle.velocity, scale(self.system.gravity, age))
        }
    }

    fn landing(&self, particle: &Particle, visible_after: Option<f32>) -> Option<f32> {
        let (grid, heights) = self.heights?;
        let below_ground = |age| {
            let motion = self.motion(particle, age);
            let y = self.vertical_position(particle, &motion, age);
            y < heights.min
                || (y < heights.max && {
                    let [x, z] = self.horizontal_position(particle, &motion, age);
                    y < grid.height(heights.samples, x, z)
                })
        };
        if !below_ground(particle.life) {
            return None;
        }
        let (mut low, mut high) = (0.0, particle.life);
        for _ in 0..BISECTIONS {
            if visible_after
                .is_some_and(|seconds| particle.age <= low || particle.age - high > seconds)
            {
                break;
            }
            let middle = (low + high) * 0.5;
            if below_ground(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        Some(high)
    }

    fn flying(&self, particle: &Particle, landing: Option<f32>) -> Option<Card> {
        let s = self.system;
        if particle.age > particle.life {
            return None;
        }
        let (mut shown, mut hop, mut streaks) = (particle.age, 0.0, s.stretch > 0.0);
        if let Some(landing) = landing.filter(|&landing| particle.age > landing) {
            let since = particle.age - landing;
            if s.bounce <= 0.0 || since > HOP_SECONDS {
                return None;
            }
            shown = landing;
            hop = s.bounce * 0.5 * (HOP_HALF_TURN * since / HOP_SECONDS).sin();
            streaks = false;
        }
        let mut place = self.position(particle, shown);
        place[1] += hop;
        let fraction = (particle.age / particle.life).clamp(0.0, 1.0);
        Some(self.card(
            place,
            mix(s.size, fraction),
            add(
                s.color_start,
                scale(sub(s.color_end, s.color_start), fraction),
            ),
            s.glyphs.code(random(particle.hash, 10)),
            if streaks {
                self.velocity(particle, shown)
            } else {
                [0.0; 3]
            },
            mix(s.spin, random(particle.hash, 7)) * particle.age,
        ))
    }

    #[cfg(test)]
    fn for_each_splash(
        &self,
        particle: &Particle,
        landing: f32,
        since: f32,
        emit: &mut impl FnMut(Card),
    ) {
        let Some((grid, heights)) = self.heights else {
            return;
        };
        let s = self.system;
        let [x, _, z] = self.position(particle, landing);
        let spread = since / s.splash_life;
        let reach = if s.splash_count > 1 {
            spread * 0.12
        } else {
            0.0
        };
        let height = grid.height(heights.samples, x, z) + 0.02 + spread * 0.04;
        let size = s.splash_size * (0.6 + 0.6 * spread);
        let color = scale(s.color_start, 1.0 - spread * 0.6);
        for piece in 0..s.splash_count {
            let angle = (piece as f32 + random(particle.hash, 5)) * 2.094;
            let place = [x + angle.cos() * reach, height, z + angle.sin() * reach];
            emit(
                self.card(
                    place,
                    size,
                    color,
                    s.splash_glyphs
                        .code(random(particle.hash, 20 + piece as u32)),
                    [0.0, 0.0, 0.0],
                    0.0,
                ),
            );
        }
    }

    #[inline(always)]
    fn card(
        &self,
        place: Vec3,
        size: f32,
        color: Vec3,
        code: u8,
        velocity: Vec3,
        spin: f32,
    ) -> Card {
        let to_camera = sub(self.frame.eye, place);
        let distance = length(to_camera);
        let speed = length(velocity);
        let far = ((distance - 3.0) / 25.0).clamp(0.0, 1.0) * self.system.far_fade;
        let (mut right, mut up, mut along) = (self.frame.right, self.frame.up, size);
        if speed > 1e-3 {
            let axis = divide(velocity, speed);
            let side = cross(axis, divide(to_camera, distance.max(1e-4)));
            let side_length = length(side);
            if side_length > 1e-3 {
                right = divide(side, side_length);
                up = axis;
                along = size + speed * self.system.stretch * (1.0 - 0.6 * far);
            }
        } else if spin != 0.0 {
            let (sine, cosine) = spin.sin_cos();
            (right, up) = (
                add(scale(right, cosine), scale(up, sine)),
                sub(scale(up, cosine), scale(right, sine)),
            );
        }
        Card {
            centre: place,
            across: scale(right, size),
            along: scale(up, along),
            color: scale(color, 1.0 - 0.65 * far),
            code,
            is_narrow: along > size * 2.5,
            is_lit: self.system.lit,
        }
    }
}

#[inline(always)]
fn hash4(indices: [u32; 4], seed: u32) -> [u32; 4] {
    let s = seed.wrapping_mul(0xd816_3841);
    let mut h = [
        indices[0].wrapping_mul(0x8da6_b343).wrapping_add(s),
        indices[1].wrapping_mul(0x8da6_b343).wrapping_add(s),
        indices[2].wrapping_mul(0x8da6_b343).wrapping_add(s),
        indices[3].wrapping_mul(0x8da6_b343).wrapping_add(s),
    ];
    for x in &mut h {
        *x ^= *x >> 15;
        *x = x.wrapping_mul(0x2c1b_3c6d);
        *x ^= *x >> 12;
        *x = x.wrapping_mul(0x297a_2d39);
        *x ^= *x >> 15;
    }
    h
}

#[inline(always)]
fn random4(hashes: [u32; 4], salt: u32) -> [f32; 4] {
    let mask = salt.wrapping_mul(0x9e37_79b9);
    let mut w = [
        hashes[0] ^ mask,
        hashes[1] ^ mask,
        hashes[2] ^ mask,
        hashes[3] ^ mask,
    ];
    for x in &mut w {
        *x ^= *x >> 16;
        *x = x.wrapping_mul(0x7feb_352d);
        *x ^= *x >> 15;
        *x = x.wrapping_mul(0x846c_a68b);
        *x ^= *x >> 16;
    }
    [
        (w[0] & 0xff_ffff) as f32 / 16_777_216.0,
        (w[1] & 0xff_ffff) as f32 / 16_777_216.0,
        (w[2] & 0xff_ffff) as f32 / 16_777_216.0,
        (w[3] & 0xff_ffff) as f32 / 16_777_216.0,
    ]
}

#[inline(always)]
fn fract4(v: [f32; 4]) -> [f32; 4] {
    [
        (v[0] - v[0].floor()).min(MAX_FRACTION),
        (v[1] - v[1].floor()).min(MAX_FRACTION),
        (v[2] - v[2].floor()).min(MAX_FRACTION),
        (v[3] - v[3].floor()).min(MAX_FRACTION),
    ]
}

#[inline(always)]
fn mix4([low, high]: [f32; 2], t: [f32; 4]) -> [f32; 4] {
    let d = high - low;
    [
        low + d * t[0],
        low + d * t[1],
        low + d * t[2],
        low + d * t[3],
    ]
}

#[inline(always)]
fn wrap4(p: [f32; 4], centre: f32, span: f32) -> [f32; 4] {
    let f = fract4([
        (p[0] - centre) / span + 0.5,
        (p[1] - centre) / span + 0.5,
        (p[2] - centre) / span + 0.5,
        (p[3] - centre) / span + 0.5,
    ]);
    [
        centre + (f[0] - 0.5) * span,
        centre + (f[1] - 0.5) * span,
        centre + (f[2] - 0.5) * span,
        centre + (f[3] - 0.5) * span,
    ]
}

#[inline(always)]
fn add4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline(always)]
fn add4_s(a: [f32; 4], s: f32) -> [f32; 4] {
    [s + a[0], s + a[1], s + a[2], s + a[3]]
}

#[inline(always)]
fn sub4_s(a: [f32; 4], s: f32) -> [f32; 4] {
    [a[0] - s, a[1] - s, a[2] - s, a[3] - s]
}

#[inline(always)]
fn sub4_from(s: f32, a: [f32; 4]) -> [f32; 4] {
    [s - a[0], s - a[1], s - a[2], s - a[3]]
}

#[inline(always)]
fn mul4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
}

#[inline(always)]
fn mul4_s(a: [f32; 4], s: f32) -> [f32; 4] {
    [a[0] * s, a[1] * s, a[2] * s, a[3] * s]
}

#[inline(always)]
fn div4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] / b[0], a[1] / b[1], a[2] / b[2], a[3] / b[3]]
}

#[inline(always)]
fn len4(x: [f32; 4], y: [f32; 4], z: [f32; 4]) -> [f32; 4] {
    [
        ((x[0] * x[0] + y[0] * y[0]) + z[0] * z[0]).sqrt(),
        ((x[1] * x[1] + y[1] * y[1]) + z[1] * z[1]).sqrt(),
        ((x[2] * x[2] + y[2] * y[2]) + z[2] * z[2]).sqrt(),
        ((x[3] * x[3] + y[3] * y[3]) + z[3] * z[3]).sqrt(),
    ]
}

#[inline(always)]
fn cross4(
    ax: [f32; 4],
    ay: [f32; 4],
    az: [f32; 4],
    bx: [f32; 4],
    by: [f32; 4],
    bz: [f32; 4],
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    use crate::rig_math::fused;
    (
        [
            fused(ay[0], bz[0], -(az[0] * by[0])),
            fused(ay[1], bz[1], -(az[1] * by[1])),
            fused(ay[2], bz[2], -(az[2] * by[2])),
            fused(ay[3], bz[3], -(az[3] * by[3])),
        ],
        [
            fused(az[0], bx[0], -(ax[0] * bz[0])),
            fused(az[1], bx[1], -(ax[1] * bz[1])),
            fused(az[2], bx[2], -(ax[2] * bz[2])),
            fused(az[3], bx[3], -(ax[3] * bz[3])),
        ],
        [
            fused(ax[0], by[0], -(ay[0] * bx[0])),
            fused(ax[1], by[1], -(ay[1] * bx[1])),
            fused(ax[2], by[2], -(ay[2] * bx[2])),
            fused(ax[3], by[3], -(ay[3] * bx[3])),
        ],
    )
}

pub fn hash(index: usize, seed: u32) -> u32 {
    let mut hash = (index as u32)
        .wrapping_mul(0x8da6_b343)
        .wrapping_add(seed.wrapping_mul(0xd816_3841));
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x2c1b_3c6d);
    hash ^= hash >> 12;
    hash = hash.wrapping_mul(0x297a_2d39);
    hash ^ (hash >> 15)
}

pub fn random(hash: u32, salt: u32) -> f32 {
    let mut word = hash ^ salt.wrapping_mul(0x9e37_79b9);
    word ^= word >> 16;
    word = word.wrapping_mul(0x7feb_352d);
    word ^= word >> 15;
    word = word.wrapping_mul(0x846c_a68b);
    word ^= word >> 16;
    (word & 0xff_ffff) as f32 / 16_777_216.0
}

#[inline(always)]
fn fract(value: f32) -> f32 {
    (value - value.floor()).min(MAX_FRACTION)
}

#[inline(always)]
fn wrap(position: f32, centre: f32, span: f32) -> f32 {
    centre + (fract((position - centre) / span + 0.5) - 0.5) * span
}

#[inline(always)]
fn mix([low, high]: [f32; 2], fraction: f32) -> f32 {
    low + (high - low) * fraction
}

pub fn rgb(color: u32) -> Vec3 {
    [0, 8, 16].map(|shift| ((color >> shift) & 255) as f32 / 255.0)
}

fn valid_coordinates<const N: usize>(values: [f32; N]) -> bool {
    values.into_iter().all(valid_height)
}

pub fn valid_height(value: f32) -> bool {
    value.abs() <= MAX_COORDINATE
}

fn multiply(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|axis| a[axis] * b[axis])
}

fn divide(value: Vec3, divisor: f32) -> Vec3 {
    value.map(|component| component / divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_follow_rank_and_preserve_local_indices() -> Result<(), Error> {
        let spec = Spec {
            count: 8,
            ..Spec::default()
        };
        let first = System::prepare(&spec, [0.0; 3], [0.0; 3], None)?;
        let second = System::prepare(&spec, [2.0; 3], [0.0; 3], None)?;
        let systems = [first, second];
        let frame = Frame {
            budget: 13,
            ..Frame::default()
        };
        let batch = Batch::new(&systems, &frame, None)?;
        assert_eq!(batch.len(), 13);
        assert_eq!(batch.state(0)?.hash, batch.state(8)?.hash);
        assert_eq!(batch.state(4)?.hash, batch.state(12)?.hash);
        assert_eq!(batch.state(13), Err(Error::InvalidDimensions));

        let mut full = Vec::new();
        let mut first_page = Vec::new();
        let mut second_page = Vec::new();
        step(&systems, &frame, None, &mut full)?;
        batch.step_range(0..10, &mut first_page)?;
        batch.step_range(10..13, &mut second_page)?;
        assert_eq!(full.len(), 13);
        first_page.extend(second_page);
        assert_eq!(full, first_page);
        assert_eq!(
            batch.step_range(13..14, &mut full),
            Err(Error::InvalidDimensions)
        );
        assert_eq!(full, first_page);
        let capacity = full.capacity();
        batch.step_range(8..8, &mut full)?;
        assert!(full.is_empty());
        assert_eq!(capacity, full.capacity());
        Ok(())
    }

    #[test]
    fn bounce_and_splashes_respect_the_height_grid() -> Result<(), Error> {
        let ground = [1.0; HEIGHT_COUNT];
        let grid = Grid::centered([0.0; 2], 0.75)?;
        let spec = Spec {
            count: 1,
            area: [0.1; 3],
            velocity_low: [0.0, -2.0, 0.0],
            velocity_high: [0.0, -2.0, 0.0],
            collide: true,
            bounce: 0.8,
            splash_glyphs: b".",
            splash_count: 3,
            splash_life: 0.25,
            lit: false,
            stretch: 0.3,
            ..Spec::default()
        };
        let systems = [System::prepare(
            &spec,
            [0.0, 2.0, 0.0],
            [0.0; 3],
            Some(grid),
        )?];
        let frame = Frame {
            time: 0.60 - 2.0 * f64::from(random(hash(0, spec.seed), 3)),
            ..Frame::default()
        };
        let batch = Batch::new(&systems, &frame, Some(&ground))?;
        let state = batch.state(0)?;
        assert!((0.475..=0.527).contains(&state.landing.ok_or(Error::InvalidData)?));
        let mut cards = Vec::new();
        batch.step_range(0..1, &mut cards)?;
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0].code, b'*');
        assert!(cards[0].centre[1] > 1.0 && !cards[0].is_narrow);
        assert!(
            cards[1..]
                .iter()
                .all(|card| card.code == b'.' && card.centre[1] > 1.02)
        );
        assert!(cards.iter().all(|card| !card.is_lit));
        step(&systems, &frame, None, &mut cards)?;
        assert_eq!(cards.len(), 1);
        assert!(cards[0].centre[1] < 1.0 && cards[0].is_narrow);
        Ok(())
    }

    #[test]
    fn a_flat_gpu_emitter_preserves_seeded_bounce_and_splash_order() -> Result<(), Error> {
        let mut values = [
            [0.0, 1.0, 0.0, 0.0],
            [2.0, 0.0, 2.0, 0.0],
            [0.0, -2.0, 0.0, 0.0],
            [0.0, -2.0, 0.0, 0.0],
            [0.0; 4],
            [2.0; 4],
            [0.12, 0.12, 0.0, 0.0],
            [1.0; 4],
            [1.0, 1.0, 1.0, 0.5],
            [0.0, 0.0, 0.12, 1.0],
            [-12.0, -12.0, 0.5, 1.0],
            [0.0; 4],
        ];
        let glyphs = pack_glyphs(b"abcdefghijklmnop");
        let splashes = pack_glyphs(b"RSTUVWXYZ");
        let counts = [16, 8, 3 | (9 << 8), 7];
        let system = System::from_gpu(values, glyphs, splashes, counts)?;
        for axis in [-0.1, 0.05, 200.01, f32::NAN, f32::INFINITY] {
            values[1][1] = axis;
            assert!(matches!(
                System::from_gpu(values, glyphs, splashes, counts),
                Err(Error::InvalidData)
            ));
        }
        for axis in [0.1, 200.0] {
            values[1][1] = axis;
            assert!(System::from_gpu(values, glyphs, splashes, counts).is_ok());
        }
        let systems = [system];
        let heights = [0.0; HEIGHT_COUNT];
        let frame = Frame {
            time: 4096.25,
            eye: [0.0, 0.0, 3.0],
            ..Frame::default()
        };
        let batch = Batch::new(&systems, &frame, Some(&heights))?;
        let sample = batch.state(3)?;
        assert_eq!(sample.hash, 0xca5c_ec65);
        assert_eq!(
            [
                sample.age,
                sample.start[0],
                sample.start[1],
                sample.start[2]
            ]
            .map(f32::to_bits),
            [0x3f19_5d42, 0xbf04_c0da, 0x3f80_0000, 0xbea1_b1a8]
        );
        let mut cards = Vec::new();
        for (index, expected) in [
            b"".as_slice(),
            b"e",
            b"",
            b"oWZV",
            b"YUX",
            b"j",
            b"TTT",
            b"c",
        ]
        .into_iter()
        .enumerate()
        {
            batch.step_range(index..index + 1, &mut cards)?;
            assert!(
                cards
                    .iter()
                    .map(|card| card.code)
                    .eq(expected.iter().copied())
            );
        }
        Ok(())
    }

    #[test]
    fn landing_requires_strictly_crossing_the_sampled_height() -> Result<(), Error> {
        let grid = Grid::centered([0.0; 2], 1.0)?;
        let spec = Spec {
            collide: true,
            ..Spec::default()
        };
        let systems = [System::prepare(&spec, [0.0; 3], [0.0; 3], Some(grid))?];
        let mut ground = [1.0; HEIGHT_COUNT];
        let mut varied_ground = ground;
        varied_ground[0] = 0.0;
        varied_ground[HEIGHT_COUNT - 1] = 2.0;
        for samples in [&ground, &varied_ground] {
            let batch = Batch::new(&systems, &Frame::default(), Some(samples))?;
            let flight = Flight::new(&batch, &systems[0]);
            let mut particle = Particle {
                hash: 0,
                life: 1.0,
                age: 0.0,
                start: [0.0, 2.0, 0.0],
                velocity: [0.0, -1.0, 0.0],
                phase: 0.0,
            };
            assert_eq!(flight.landing(&particle, None), None);
            particle.life = 2.0;
            assert_eq!(
                flight.landing(&particle, None),
                Some(1.0 + 2.0 / (1 << BISECTIONS) as f32)
            );
        }
        for invalid in [f32::NAN, f32::NEG_INFINITY, MAX_COORDINATE.next_up()] {
            ground[HEIGHT_COUNT - 1] = invalid;
            assert!(matches!(
                Batch::new(&systems, &Frame::default(), Some(&ground)),
                Err(Error::InvalidData)
            ));
        }
        Ok(())
    }

    #[test]
    fn height_bounds_keep_landing_bits_with_drag_and_wander() -> Result<(), Error> {
        let flat = [1.5; HEIGHT_COUNT];
        let relief: [f32; HEIGHT_COUNT] = std::array::from_fn(|index| {
            (index % HEIGHT_SIDE) as f32 * 0.125 - (index / HEIGHT_SIDE) as f32 * 0.0625
        });
        let grid = Grid::centered([0.375, -0.625], 0.75)?;
        for drag in [0.0, 0.001, 0.0011, 0.35, 20.0] {
            for wander in [0.0, 0.2, 10.0] {
                let spec = Spec {
                    count: 32,
                    seed: 0x5326_a80d,
                    follow_camera: true,
                    velocity_low: [-4.0, -8.0, -1.0],
                    velocity_high: [8.0, -1.0, 4.0],
                    gravity: [-0.5, -4.0, 0.25],
                    life: [0.2, 3.0],
                    drag,
                    wander,
                    collide: true,
                    ..Spec::default()
                };
                let systems = [System::prepare(
                    &spec,
                    [1.0, 2.0, -1.0],
                    [0.0; 3],
                    Some(grid),
                )?];
                for samples in [&flat, &relief] {
                    let batch = Batch::new(&systems, &Frame::default(), Some(samples))?;
                    let flight = Flight::new(&batch, &systems[0]);
                    for index in 0..spec.count {
                        let (hash, life, age) = flight.timing(index);
                        let particle = flight.spawn(hash, life, age);
                        let below = |age| {
                            let [x, y, z] = flight.position(&particle, age);
                            y < grid.height(samples, x, z)
                        };
                        let expected = below(life).then(|| {
                            let (mut low, mut high) = (0.0, life);
                            for _ in 0..BISECTIONS {
                                let middle = (low + high) * 0.5;
                                if below(middle) {
                                    high = middle;
                                } else {
                                    low = middle;
                                }
                            }
                            high.to_bits()
                        });
                        assert_eq!(flight.landing(&particle, None).map(f32::to_bits), expected);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn height_cache_samples_cells_and_keeps_last_grid_on_error() -> Result<(), Error> {
        let mut heights = Heights::default();
        let obstacle = Bounds {
            lo: [-1.0, 0.0, -1.0],
            hi: [1.0, 2.5, 1.0],
        };
        let terrain = |x, z| Some(x - z);
        assert!(heights.update([0.0; 2], 24.0, 1.0, terrain, &[obstacle])?);
        assert_eq!(heights.height(0.0, 0.0)?, 2.5);
        assert_eq!(heights.height(100.0, -100.0)?, 47.0);
        assert!(!heights.update([0.0; 2], 24.0, 1.25, terrain, &[])?);
        assert_eq!(heights.height(0.0, 0.0)?, 2.5);
        assert_eq!(
            heights.update([0.0; 2], 24.0, 2.0, |_, _| Some(f32::NAN), &[]),
            Err(Error::InvalidData)
        );
        assert_eq!(heights.height(0.0, 0.0)?, 2.5);
        assert!(heights.update([0.0; 2], 24.0, 0.5, terrain, &[])?);
        assert_eq!(heights.height(0.0, 0.0)?, 0.0);
        Ok(())
    }

    #[test]
    fn height_update_rebuilds_after_direct_rebuild() -> Result<(), Error> {
        let mut heights = Heights::default();
        assert!(heights.update([0.0; 2], 24.0, 1.0, |_, _| Some(1.0), &[])?);

        heights.rebuild([100.0, 0.0], 1.0, |_, _| Some(2.0), &[])?;
        assert_eq!(heights.grid().origin, [76.0, -24.0]);
        assert_eq!(heights.height(100.0, 0.0)?, 2.0);

        assert!(heights.update([0.0; 2], 24.0, 1.1, |_, _| Some(3.0), &[])?);
        assert_eq!(heights.grid().origin, [-24.0; 2]);
        assert_eq!(heights.height(0.0, 0.0)?, 3.0);
        assert!(!heights.update([0.0; 2], 24.0, 1.2, |_, _| Some(4.0), &[])?);
        assert_eq!(heights.height(0.0, 0.0)?, 3.0);
        Ok(())
    }

    #[test]
    fn failed_direct_rebuild_preserves_height_update_cache() -> Result<(), Error> {
        let mut heights = Heights::default();
        assert!(heights.update([0.0; 2], 24.0, 1.0, |_, _| Some(1.0), &[])?);
        assert_eq!(
            heights.rebuild([100.0, 0.0], 1.0, |_, _| Some(f32::NAN), &[]),
            Err(Error::InvalidData)
        );
        assert!(!heights.update([0.0; 2], 24.0, 1.1, |_, _| Some(2.0), &[])?);
        assert_eq!(heights.grid().origin, [-24.0; 2]);
        assert_eq!(heights.height(0.0, 0.0)?, 1.0);
        Ok(())
    }

    #[test]
    fn rebuild_samples_keeps_an_unrelated_bad_cell_from_erasing_collisions() -> Result<(), Error> {
        let grid = Grid::centered([0.0; 2], 1.0)?;
        let mut samples = [1.5; HEIGHT_COUNT];
        samples[0] = 1e16;
        let heights = grid.rebuild_samples(&samples, [])?;
        samples[0] = 0.0;
        assert_eq!(heights, samples);
        let spec = Spec {
            count: 1,
            area: [0.1; 3],
            velocity_low: [0.0, -2.0, 0.0],
            velocity_high: [0.0, -2.0, 0.0],
            collide: true,
            ..Spec::default()
        };
        let systems = [System::prepare(
            &spec,
            [0.0, 2.0, 0.0],
            [0.0; 3],
            Some(grid),
        )?];
        let frame = Frame {
            time: 0.75,
            ..Frame::default()
        };
        let batch = Batch::new(&systems, &frame, Some(&heights))?;
        let state = batch.state(0)?;
        assert!(state.landing.is_some_and(|age| age < state.age));
        let mut cards = Vec::new();
        batch.step_range(0..1, &mut cards)?;
        assert!(cards.is_empty());
        Ok(())
    }

    #[test]
    fn rebuild_skips_invalid_obstacles_and_keeps_surface_samples() -> Result<(), Error> {
        let obstacles = [
            Bounds {
                lo: [-6.0, 0.0, 0.0],
                hi: [-5.0, 2.0, 1.0],
            },
            Bounds {
                lo: [f32::NAN, 0.0, 0.0],
                hi: [1.0, 9.0, 1.0],
            },
            Bounds {
                lo: [1.0, 0.0, 0.0],
                hi: [0.0, 9.0, 1.0],
            },
            Bounds {
                lo: [5.0, 0.0, 0.0],
                hi: [6.0, 3.0, 1.0],
            },
        ];
        let mut heights = Heights::default();
        assert!(heights.update([0.0; 2], 24.0, 1.0, |_, _| Some(1.0), &obstacles)?);
        assert_eq!(heights.height(-5.5, 0.5)?, 2.0);
        assert_eq!(heights.height(0.5, 0.5)?, 1.0);
        assert_eq!(heights.height(5.5, 0.5)?, 3.0);
        let original = heights.grid();
        for (center, cell) in [
            ([f32::NAN, 0.0], 1.0),
            ([0.0; 2], 0.0),
            ([0.0; 2], f32::INFINITY),
        ] {
            assert_eq!(
                heights.rebuild(center, cell, |_, _| Some(8.0), &[]),
                Err(Error::InvalidData)
            );
        }
        assert_eq!(heights.grid(), original);
        assert!(!heights.update([0.0; 2], 24.0, 1.1, |_, _| Some(8.0), &[])?);
        assert_eq!(heights.height(5.5, 0.5)?, 3.0);
        Ok(())
    }

    #[test]
    fn obstacle_bounds_preserve_strict_overlap_and_rounded_far_edge() -> Result<(), Error> {
        let far = 24.0_f32;
        let inside = far.next_down();
        let obstacles = [
            Bounds {
                lo: [inside, 0.0, -4.0],
                hi: [far, 2.0, -3.0],
            },
            Bounds {
                lo: [inside.next_down(), 0.0, -1.0],
                hi: [far, 3.0, 0.0],
            },
            Bounds {
                lo: [4.0, 0.0, inside],
                hi: [5.0, 4.0, far],
            },
            Bounds {
                lo: [7.0, 0.0, inside.next_down()],
                hi: [8.0, 5.0, far],
            },
            Bounds {
                lo: [-25.0, 0.0, 2.0],
                hi: [-far, 6.0, 3.0],
            },
            Bounds {
                lo: [-25.0, 0.0, 5.0],
                hi: [(-far).next_up(), 7.0, 6.0],
            },
        ];
        let mut heights = Heights::default();
        heights.rebuild([0.0; 2], 1.0, |_, _| None, &obstacles)?;
        assert_eq!(
            heights.grid(),
            Grid {
                origin: [-far; 2],
                cell: 1.0
            }
        );
        assert_eq!(heights.height(inside, -3.5)?, 0.0);
        assert_eq!(heights.height(inside, -0.5)?, 3.0);
        assert_eq!(heights.height(4.5, inside)?, 0.0);
        assert_eq!(heights.height(7.5, inside)?, 5.0);
        assert_eq!(heights.height(-far, 2.5)?, 0.0);
        assert_eq!(heights.height(-far, 5.5)?, 7.0);
        assert_eq!(Grid::centered([0.125, -0.125], 0.5)?.origin, [-12.0, -12.5]);
        Ok(())
    }

    #[test]
    fn obstacle_bounds_check_horizontal_order_after_rounding() -> Result<(), Error> {
        let obstacles = [
            Bounds {
                lo: [0.75, 0.0, 0.25],
                hi: [0.25, 9.0, 0.75],
            },
            Bounds {
                lo: [2.25, 0.0, 0.75],
                hi: [2.75, 8.0, 0.25],
            },
            Bounds {
                lo: [4.25, 5.0, 0.25],
                hi: [4.75, 4.0, 0.75],
            },
            Bounds {
                lo: [-MAX_COORDINATE.next_up(), 0.0, 2.25],
                hi: [0.75, 7.0, 2.75],
            },
        ];
        let mut heights = Heights::default();
        heights.rebuild([0.0; 2], 1.0, |_, _| None, &obstacles)?;
        assert_eq!(heights.height(0.5, 0.5)?, 9.0);
        assert_eq!(heights.height(2.5, 0.5)?, 8.0);
        assert_eq!(heights.height(4.5, 0.5)?, 0.0);
        assert_eq!(heights.height(0.5, 2.5)?, 0.0);
        Ok(())
    }

    #[test]
    fn age_boundaries_keep_cards_until_life_and_splash_end() -> Result<(), Error> {
        let mut spec = Spec {
            count: 1,
            seed: 0,
            area: [0.1; 3],
            life: [1.0; 2],
            cycle: [2.0; 2],
            ..Spec::default()
        };
        let centre = [0.0, 7.0, 0.0];
        let mut cards = Vec::new();
        let mut check =
            |systems: &[System], heights: Option<&[f32]>, age, expected_codes: &[u8]| {
                let frame = Frame {
                    time: f64::from(age) - 2.0 * f64::from(random(hash(0, 0), 3)),
                    ..Frame::default()
                };
                let batch = Batch::new(systems, &frame, heights)?;
                let state = batch.state(0)?;
                assert_eq!(state.age, age);
                assert_eq!(state.landing, heights.map(|_| 0.875));
                batch.step_range(0..1, &mut cards)?;
                assert!(
                    cards
                        .iter()
                        .map(|card| card.code)
                        .eq(expected_codes.iter().copied())
                );
                Ok(())
            };
        let systems = [System::prepare(&spec, centre, [0.0; 3], None)?];
        let life = 1.0_f32;
        for (age, codes) in [
            (life.next_down(), &b"*"[..]),
            (life, b"*"),
            (life.next_up(), b""),
        ] {
            check(&systems, None, age, codes)?;
        }

        spec.collide = true;
        spec.velocity_low = [0.0, -8.0, 0.0];
        spec.velocity_high = spec.velocity_low;
        spec.splash_glyphs = b".";
        spec.splash_count = 1;
        spec.splash_life = 0.125;
        let grid = Grid::centered([0.0; 2], 1.0)?;
        let ground = [0.0; HEIGHT_COUNT];
        let systems = [System::prepare(&spec, centre, [0.0; 3], Some(grid))?];
        let landing = 0.875_f32;
        for (age, codes) in [
            (landing.next_down(), &b"*"[..]),
            (landing, b"*."),
            (landing.next_up(), b"."),
            (life, b"."),
            (life.next_up(), b""),
        ] {
            check(&systems, Some(&ground), age, codes)?;
        }
        Ok(())
    }

    #[test]
    fn stopping_the_search_keeps_flying_bounce_and_splash_cards() -> Result<(), Error> {
        let heights = [0.0; HEIGHT_COUNT];
        let tick = 1.0 / 1_048_576.0;
        let landing = 514.0 / 1024.0;
        let late = 0.5 + 1.0 / 4096.0;
        let cases: [(f32, u32, f32, f32, &[u8]); 24] = [
            (0.0, 0, 2.0, landing - tick, b"*"),
            (0.0, 0, 2.0, landing, b"*"),
            (0.0, 0, 2.0, landing + tick, b""),
            (0.5, 0, 2.0, landing, b"*"),
            (0.5, 0, 2.0, landing + 0.34375, b"*"),
            (0.5, 0, 2.0, landing + 0.359375, b""),
            (0.0, 1, 2.0, landing - tick, b"*"),
            (0.0, 1, 2.0, landing, b"*."),
            (0.0, 1, 2.0, landing + tick, b"."),
            (0.0, 1, 2.0, landing + 0.25, b"."),
            (0.0, 1, 2.0, landing + 0.25 + tick, b""),
            (0.0, 1, 2.0, 1.0, b""),
            (0.0, 1, 2.0, 1.25, b""),
            (0.5, 1, 2.0, landing + 0.25, b"*."),
            (0.5, 1, 2.0, landing + 0.25 + tick, b"*"),
            (0.5, 1, 2.0, landing + 0.34375, b"*"),
            (0.5, 1, 2.0, landing + 0.359375, b""),
            (0.5, 3, late, late, b"*..."),
            (0.5, 3, late, late + tick, b"..."),
            (0.5, 3, late, late + 0.25, b"..."),
            (0.5, 3, late, late + 0.25 + tick, b""),
            (0.0, 1, 0.5, 0.5 - tick, b"*"),
            (0.0, 1, 0.5, 0.5, b"*"),
            (0.0, 1, 0.5, 0.5 + tick, b""),
        ];
        for (bounce, splashes, life, age, codes) in cases {
            let systems = [System::from_gpu(
                [
                    [0.0, 1.0, 0.0, 0.0],
                    [2.0, 0.0, 2.0, 0.0],
                    [0.0, -2.0, 0.0, 0.0],
                    [0.0, -2.0, 0.0, 0.0],
                    [0.0; 4],
                    [life, life, 4.0, 4.0],
                    [0.12, 0.12, 0.5, 0.0],
                    [1.0; 4],
                    [1.0, 1.0, 1.0, bounce],
                    [0.0, 0.0, 0.12, 0.25],
                    [-12.0, -12.0, 0.5, 1.0],
                    [0.0; 4],
                ],
                pack_glyphs(b"*"),
                pack_glyphs(b"."),
                [1, 1, splashes | (1 << 8), 7],
            )?];
            let frame = Frame {
                time: f64::from(age) - 4.0 * f64::from(random(hash(0, 7), 3)),
                eye: [0.0, 0.0, 3.0],
                ..Frame::default()
            };
            let batch = Batch::new(&systems, &frame, Some(&heights))?;
            let flight = Flight::new(&batch, &systems[0]);
            let particle = flight.particle(0);
            assert_eq!(particle.age, age);
            let landing = flight.landing(&particle, None);
            let mut expected = Vec::from_iter(flight.flying(&particle, landing));
            if codes.contains(&b'.') {
                let landing = landing.ok_or(Error::InvalidData)?;
                flight.for_each_splash(&particle, landing, age - landing, &mut |card| {
                    expected.push(card);
                });
            }
            let mut cards = Vec::new();
            batch.step_range(0..1, &mut cards)?;
            assert_eq!(cards, expected);
            assert!(cards.iter().map(|card| card.code).eq(codes.iter().copied()));
        }
        Ok(())
    }

    #[test]
    fn validates_counts_time_and_height_payload() -> Result<(), Error> {
        let invalid = Spec {
            count: MAX_PARTICLES + 1,
            ..Spec::default()
        };
        assert!(matches!(
            System::prepare(&invalid, [0.0; 3], [0.0; 3], None),
            Err(Error::InvalidDimensions)
        ));
        let invalid = Spec {
            life: [0.0, f32::NAN],
            ..Spec::default()
        };
        assert!(matches!(
            System::prepare(&invalid, [0.0; 3], [0.0; 3], None),
            Err(Error::InvalidData)
        ));
        let spec = Spec {
            count: MAX_PARTICLES,
            ..Spec::default()
        };
        let system = System::prepare(&spec, [0.0; 3], [0.0; 3], None)?;
        let systems = [system; MAX_SYSTEMS + 1];
        let frame = Frame::default();
        assert!(matches!(
            Batch::new(&systems, &frame, None),
            Err(Error::InvalidDimensions)
        ));
        assert_eq!(
            Batch::new(&systems[..MAX_SYSTEMS], &frame, None)?.len(),
            MAX_PARTICLES
        );
        assert!(matches!(
            Batch::new(&[], &frame, Some(&[0.0; HEIGHT_COUNT - 1])),
            Err(Error::InvalidDimensions)
        ));
        assert!(matches!(
            Batch::new(&[], &frame, Some(&[f32::INFINITY; HEIGHT_COUNT])),
            Err(Error::InvalidData)
        ));
        let frame = Frame {
            time: f64::MAX,
            ..frame
        };
        assert!(matches!(
            Batch::new(&[], &frame, None),
            Err(Error::InvalidData)
        ));
        Ok(())
    }
}
