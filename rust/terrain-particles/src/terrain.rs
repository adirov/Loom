use crate::Error;
use std::cell::Cell;
use std::ops::{Range, RangeInclusive};

pub const CHUNK_SIDE: usize = 32;
pub const MAX_CELLS: usize = 512;
pub const MAX_COLOR_STOPS: usize = 16;
const MAX_ELEVATION: f32 = 1024.0;
const MAX_COLUMNS: usize = MAX_CELLS + 1;
const MAX_CHUNKS: usize = (MAX_CELLS / CHUNK_SIDE).pow(2);
const SPACING: RangeInclusive<f32> = 0.01..=100.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub seed: u32,
    pub amplitude: f32,
    pub scale: f32,
    pub octaves: usize,
}

impl Noise {
    fn validate(&self) -> Result<(), Error> {
        if !(0.0..=MAX_ELEVATION).contains(&self.amplitude)
            || !(0.01..=65_536.0).contains(&self.scale)
            || !(1..=8).contains(&self.octaves)
        {
            return Err(Error::InvalidData);
        }
        Ok(())
    }

    fn lattice(&self, x: u32, z: u32) -> f32 {
        let mut bits = self.seed ^ x.wrapping_mul(0x9e37_79b1) ^ z.wrapping_mul(0x85eb_ca77);
        bits ^= bits >> 16;
        bits = bits.wrapping_mul(0x7feb_352d);
        bits ^= bits >> 15;
        bits = bits.wrapping_mul(0x846c_a68b);
        bits ^= bits >> 16;
        (bits >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    pub fn height(&self, x: f32, z: f32) -> Result<f32, Error> {
        self.validate()?;
        let (mut u, mut v) = (x / self.scale, z / self.scale);
        let max_frequency = (1_u32 << (self.octaves - 1)) as f32;
        let lattice_limit = 9_223_372_036_854_775_808.0_f32;
        if !(u.abs() * max_frequency < lattice_limit && v.abs() * max_frequency < lattice_limit) {
            return Err(Error::InvalidData);
        }
        let (mut sum, mut total, mut weight) = (0.0, 0.0, 1.0);
        for _ in 0..self.octaves {
            let (i, j) = (u.floor(), v.floor());
            let (a, b) = (ease(u - i), ease(v - j));
            let (i, j) = (i as i64 as u32, j as i64 as u32);
            let (next_i, next_j) = (i.wrapping_add(1), j.wrapping_add(1));
            let (p, q) = (self.lattice(i, j), self.lattice(i, next_j));
            let near = p + (self.lattice(next_i, j) - p) * a;
            let far = q + (self.lattice(next_i, next_j) - q) * a;
            sum += (near + (far - near) * b) * weight;
            total += weight;
            weight *= 0.5;
            u *= 2.0;
            v *= 2.0;
        }
        Ok((sum / total) * self.amplitude)
    }

    pub fn heights(
        &self,
        width: usize,
        depth: usize,
        cell: f32,
        output: &mut [f32],
    ) -> Result<(), Error> {
        validate_sample_dimensions(width, depth)?;
        self.heights_rows(width, depth, cell, 0..depth + 1, output)
    }

    pub fn heights_rows(
        &self,
        width: usize,
        depth: usize,
        cell: f32,
        rows: Range<usize>,
        output: &mut [f32],
    ) -> Result<(), Error> {
        self.validate()?;
        validate_sample_dimensions(width, depth)?;
        if !SPACING.contains(&cell) {
            return Err(Error::InvalidData);
        }
        let columns = width + 1;
        if rows.start > rows.end || rows.end > depth + 1 || output.len() != columns * rows.len() {
            return Err(Error::InvalidDimensions);
        }
        if output.is_empty() {
            return Ok(());
        }
        output.fill(0.0);
        let mut coordinates = [0.0; MAX_COLUMNS];
        for (x, coord) in coordinates[..columns].iter_mut().enumerate() {
            *coord = x as f32 * cell / self.scale;
        }
        let (mut near, mut far) = ([0.0; MAX_COLUMNS], [0.0; MAX_COLUMNS]);
        let mut cells = [0; MAX_COLUMNS];
        let mut fractions = [0.0; MAX_COLUMNS];
        let (mut total, mut weight, mut frequency) = (0.0, 1.0, 1.0);
        for _ in 0..self.octaves {
            for x in 0..columns {
                let u = coordinates[x] * frequency;
                let i = u as u32;
                cells[x] = i;
                fractions[x] = ease(u - i as f32);
            }
            let interpolate = |j, row: &mut [f32]| {
                let (mut last, mut p, mut delta) = (u32::MAX, 0.0, 0.0);
                for ((value, &i), &fraction) in row.iter_mut().zip(&cells).zip(&fractions) {
                    if i != last {
                        p = self.lattice(i, j);
                        delta = self.lattice(i + 1, j) - p;
                        last = i;
                    }
                    *value = p + delta * fraction;
                }
            };
            let mut rows_cache = (&mut near[..columns], &mut far[..columns]);
            let mut previous = u32::MAX - 1;
            for (z, row) in rows.clone().zip(output.chunks_exact_mut(columns)) {
                let v = (z as f32 * cell / self.scale) * frequency;
                let j = v as u32;
                if j != previous {
                    if j == previous + 1 {
                        std::mem::swap(&mut rows_cache.0, &mut rows_cache.1);
                    } else {
                        interpolate(j, rows_cache.0);
                    }
                    interpolate(j + 1, rows_cache.1);
                    previous = j;
                }
                let b = ease(v - j as f32);
                for ((value, &a), &f) in row
                    .iter_mut()
                    .zip(rows_cache.0.iter())
                    .zip(rows_cache.1.iter())
                {
                    *value += (a + (f - a) * b) * weight;
                }
            }
            total += weight;
            weight *= 0.5;
            frequency *= 2.0;
        }
        for value in output {
            *value = (*value / total) * self.amplitude;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorStop {
    pub height: f32,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridParams<'a> {
    pub width: usize,
    pub depth: usize,
    pub cell: f32,
    pub step: f32,
    pub blocks: bool,
    pub stops: &'a [ColorStop],
    pub steep: Option<u32>,
}

fn validate_sample_dimensions(width: usize, depth: usize) -> Result<(), Error> {
    if width > MAX_CELLS || depth > MAX_CELLS {
        return Err(Error::InvalidDimensions);
    }
    Ok(())
}

impl GridParams<'_> {
    #[inline(always)]
    fn validate(&self, heights_len: usize) -> Result<(), Error> {
        validate_sample_dimensions(self.width, self.depth)?;
        if self.width == 0 || self.depth == 0 || heights_len != (self.width + 1) * (self.depth + 1)
        {
            return Err(Error::InvalidDimensions);
        }
        if !SPACING.contains(&self.cell) || !SPACING.contains(&self.step) {
            return Err(Error::InvalidData);
        }
        Ok(())
    }

    pub fn origin(&self) -> [f32; 2] {
        [
            -(self.width as f32) * self.cell * 0.5,
            -(self.depth as f32) * self.cell * 0.5,
        ]
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct RgbStop {
    height: f32,
    rgb: [f32; 3],
}

pub(crate) struct ColorBand {
    low: f32,
    high: f32,
    rgb: [f32; 3],
    ramp: Option<(f32, [f32; 3])>,
}

impl Default for ColorBand {
    fn default() -> Self {
        Self {
            low: f32::INFINITY,
            high: f32::NEG_INFINITY,
            rgb: [1.0; 3],
            ramp: None,
        }
    }
}

pub struct HeightField<'a> {
    pub(crate) width: usize,
    pub(crate) depth: usize,
    pub(crate) cell: f32,
    pub(crate) step: f32,
    pub(crate) blocks: bool,
    pub(crate) heights: &'a [f32],
    pub(crate) heights_validated: bool,
    pub(crate) origin: [f32; 2],
}

pub struct Grid<'a> {
    field: HeightField<'a>,
    stops: [RgbStop; MAX_COLOR_STOPS],
    stop_count: usize,
    steep: Option<[f32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub height: f32,
    pub normal: [f32; 3],
}

impl<'a> std::ops::Deref for Grid<'a> {
    type Target = HeightField<'a>;

    fn deref(&self) -> &Self::Target {
        &self.field
    }
}

impl<'a> Grid<'a> {
    pub fn into_field(self) -> HeightField<'a> {
        self.field
    }

    pub fn new(params: GridParams<'_>, heights: &'a [f32]) -> Result<Self, Error> {
        let mut grid = Self::borrow_samples(params, heights)?;
        if !heights_valid(heights) {
            return Err(Error::InvalidData);
        }
        grid.field.heights_validated = true;
        Ok(grid)
    }

    pub fn borrow_samples(params: GridParams<'_>, heights: &'a [f32]) -> Result<Self, Error> {
        let field = HeightField::borrow(params, heights)?;
        if params.stops.len() > MAX_COLOR_STOPS
            || params
                .stops
                .iter()
                .any(|stop| stop.height.abs() > MAX_ELEVATION || !stop.height.is_finite())
            || params
                .stops
                .windows(2)
                .any(|pair| pair[0].height >= pair[1].height)
        {
            return Err(Error::InvalidData);
        }
        let mut stops = [RgbStop::default(); MAX_COLOR_STOPS];
        for (out, stop) in stops.iter_mut().zip(params.stops) {
            *out = RgbStop {
                height: stop.height,
                rgb: rgb(stop.color),
            };
        }
        Ok(Self {
            field,
            stops,
            stop_count: params.stops.len(),
            steep: params.steep.map(rgb),
        })
    }

    pub fn chunks_x(&self) -> usize {
        self.width.div_ceil(CHUNK_SIDE)
    }

    pub fn chunks_z(&self) -> usize {
        self.depth.div_ceil(CHUNK_SIDE)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks_x() * self.chunks_z()
    }

    pub fn color(&self, height: f32, up: f32) -> u32 {
        self.shade(height, up, &self.color_band(height))
    }

    pub(crate) fn smooth_colors(
        &self,
        mut heights: &[f32],
        mut ups: &[f32],
        mut colors: &mut [u32],
        band: &mut ColorBand,
    ) {
        while let Some(&height) = heights.first() {
            if !(height > band.low && height <= band.high) {
                *band = self.color_band(height);
            }
            let length = heights[1..]
                .iter()
                .position(|&height| !(height > band.low && height <= band.high))
                .map_or(heights.len(), |end| end + 1);
            let (heights_run, remaining) = heights.split_at(length);
            heights = remaining;
            let (ups_run, remaining) = ups.split_at(length);
            ups = remaining;
            let (colors_run, remaining) = colors.split_at_mut(length);
            colors = remaining;
            for ((color, &height), &up) in colors_run.iter_mut().zip(heights_run).zip(ups_run) {
                *color = self.shade(height, up, band);
            }
        }
    }

    fn color_band(&self, height: f32) -> ColorBand {
        let stops = &self.stops[..self.stop_count];
        let next = stops.partition_point(|stop| height > stop.height);
        let Some(below) = next.checked_sub(1).map(|index| &stops[index]) else {
            return ColorBand {
                low: f32::NEG_INFINITY,
                high: stops.first().map_or(f32::INFINITY, |stop| stop.height),
                rgb: stops.first().map_or([1.0; 3], |stop| stop.rgb),
                ramp: None,
            };
        };
        let above = stops.get(next);
        ColorBand {
            low: below.height,
            high: above.map_or(f32::INFINITY, |stop| stop.height),
            rgb: below.rgb,
            ramp: above.map(|above| {
                (
                    above.height - below.height,
                    std::array::from_fn(|i| above.rgb[i] - below.rgb[i]),
                )
            }),
        }
    }

    #[inline]
    fn shade(&self, height: f32, up: f32, band: &ColorBand) -> u32 {
        let mut color = band.rgb;
        if let Some((span, delta)) = band.ramp {
            let fraction = (height - band.low) / span;
            for (component, delta) in color.iter_mut().zip(delta) {
                *component += delta * fraction;
            }
        }
        if let Some(steep) = self.steep {
            let blend = ease(((1.0 - up) * 2.0).clamp(0.0, 1.0));
            for (component, steep) in color.iter_mut().zip(steep) {
                *component += (steep - *component) * blend;
            }
        }
        let [r, g, b] = color.map(|value| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as i32 as u32);
        0xff00_0000 | r | g << 8 | b << 16
    }
}

impl<'a> HeightField<'a> {
    #[inline]
    pub fn borrow(params: GridParams<'_>, heights: &'a [f32]) -> Result<Self, Error> {
        params.validate(heights.len())?;
        Ok(Self {
            width: params.width,
            depth: params.depth,
            cell: params.cell,
            step: params.step,
            blocks: params.blocks,
            heights,
            heights_validated: false,
            origin: params.origin(),
        })
    }

    #[inline]
    pub fn raw(&self, x: usize, z: usize) -> Option<f32> {
        (x <= self.width && z <= self.depth)
            .then(|| self.heights[z * (self.width + 1) + x])
            .filter(|height| height.abs() <= MAX_ELEVATION)
    }

    #[inline]
    pub fn sample(&self, x: usize, z: usize) -> Option<f32> {
        self.raw(x, z).map(|height| self.elevation(height))
    }

    #[inline]
    pub(crate) fn elevation(&self, height: f32) -> f32 {
        if self.blocks {
            quantize(height, self.step) * self.step
        } else {
            height
        }
    }

    pub(crate) fn point(&self, x: usize, height: f32, z: usize) -> [f32; 3] {
        [
            self.origin[0] + x as f32 * self.cell,
            height,
            self.origin[1] + z as f32 * self.cell,
        ]
    }

    pub fn surface(&self, x: f32, z: f32) -> Option<Surface> {
        self.surface_with_normal(x, z, normalize)
    }

    #[inline(always)]
    pub fn surface_with_normal(
        &self,
        x: f32,
        z: f32,
        normalize: impl FnOnce([f32; 3]) -> [f32; 3],
    ) -> Option<Surface> {
        let u = (x - self.origin[0]) / self.cell;
        let v = (z - self.origin[1]) / self.cell;
        if !(0.0..=self.width as f32).contains(&u) || !(0.0..=self.depth as f32).contains(&v) {
            return None;
        }
        let (i, j) = (
            (u as usize).min(self.width - 1),
            (v as usize).min(self.depth - 1),
        );
        let (u, v) = (u - i as f32, v - j as f32);
        let a = self.raw(i, j)?;
        if self.blocks {
            return Some(Surface {
                height: self.elevation(a),
                normal: [0.0, 1.0, 0.0],
            });
        }
        let (b, c) = (self.raw(i + 1, j)?, self.raw(i, j + 1)?);
        if u + v <= 1.0 {
            return Some(Surface {
                height: a + (b - a) * u + (c - a) * v,
                normal: normalize([a - b, self.cell, a - c]),
            });
        }
        let d = self.raw(i + 1, j + 1)?;
        Some(Surface {
            height: d + (c - d) * (1.0 - u) + (b - d) * (1.0 - v),
            normal: normalize([c - d, self.cell, b - d]),
        })
    }
}

pub(crate) fn heights_valid(heights: &[f32]) -> bool {
    heights.iter().fold(true, |valid, height| {
        valid & (height.abs() <= MAX_ELEVATION)
    })
}

fn rgb(color: u32) -> [f32; 3] {
    [color, color >> 8, color >> 16].map(|component| (component & 255) as f32 / 255.0)
}

pub(crate) fn normalize([x, y, z]: [f32; 3]) -> [f32; 3] {
    let length = (x * x + y * y + z * z).sqrt();
    [x / length, y / length, z / length]
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn quantize(height: f32, step: f32) -> f32 {
    (height / step).round()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub center: [f32; 2],
    pub radius: f32,
    pub amount: f32,
    pub scale_y: f32,
    pub local_min: [f32; 2],
    pub local_max: [f32; 2],
    pub world_x: [f32; 4],
    pub world_z: [f32; 4],
}

pub fn sculpt(
    params: GridParams<'_>,
    heights: &mut [f32],
    brush: Brush,
    dirty: &mut Vec<usize>,
) -> Result<(), Error> {
    let heights = Cell::from_mut(heights).as_slice_of_cells();
    sculpt_with(
        params,
        heights.len(),
        brush,
        dirty,
        |index| heights[index].get(),
        |index, height| heights[index].set(height),
    )
}

pub fn sculpt_changes(
    params: GridParams<'_>,
    heights: &[f32],
    brush: Brush,
    dirty: &mut Vec<usize>,
    edit: impl FnMut(usize, f32),
) -> Result<(), Error> {
    sculpt_with(
        params,
        heights.len(),
        brush,
        dirty,
        |index| heights[index],
        edit,
    )
}

fn sculpt_with(
    params: GridParams<'_>,
    count: usize,
    brush: Brush,
    dirty: &mut Vec<usize>,
    mut read: impl FnMut(usize) -> f32,
    mut edit: impl FnMut(usize, f32),
) -> Result<(), Error> {
    params.validate(count)?;
    dirty.clear();
    if !brush.center.into_iter().all(f32::is_finite)
        || !brush.radius.is_finite()
        || brush.radius <= 0.0
        || !brush.amount.is_finite()
        || brush.amount == 0.0
        || !brush.scale_y.is_finite()
        || brush.scale_y <= 0.0
        || !brush
            .world_x
            .into_iter()
            .chain(brush.world_z)
            .all(f32::is_finite)
    {
        return Ok(());
    }
    let [origin_x, origin_z] = params.origin();
    let write_range = |axis, origin, limit| {
        brush_range(
            brush.local_min[axis],
            brush.local_max[axis],
            origin,
            params.cell,
            limit,
        )
    };
    let Some(xs) = write_range(0, origin_x, params.width) else {
        return Ok(());
    };
    let Some(zs) = write_range(1, origin_z, params.depth) else {
        return Ok(());
    };
    let mut dirty_bits = [0_u64; MAX_CHUNKS.div_ceil(64)];
    let chunk_columns = params.width.div_ceil(CHUNK_SIDE);
    let mut mark = |x0: usize, x1: usize, z0: usize, z1: usize| {
        for z in z0 / CHUNK_SIDE..=z1.min(params.depth - 1) / CHUNK_SIDE {
            for x in x0 / CHUNK_SIDE..=x1.min(params.width - 1) / CHUNK_SIDE {
                let index = z * chunk_columns + x;
                dirty_bits[index / 64] |= 1 << (index % 64);
            }
        }
    };
    let mut mark_run = |start: usize, end: usize, j: usize| {
        if params.blocks {
            mark(start.saturating_sub(1), end + 1, j.saturating_sub(1), j + 1);
        } else {
            mark(start.saturating_sub(2), end + 1, j.saturating_sub(1), j);
            mark(start.saturating_sub(1), end, j.saturating_sub(2), j + 1);
        }
    };
    let amount = brush.amount / brush.scale_y;
    for j in zs {
        let local_z = origin_z + j as f32 * params.cell;
        let row = j * (params.width + 1);
        let mut run: Option<(usize, usize)> = None;
        for i in xs.clone() {
            let index = row + i;
            let old = read(index);
            let elevation = if params.blocks {
                quantize(old, params.step) * params.step
            } else {
                old
            };
            let local_x = origin_x + i as f32 * params.cell;
            let project = |[a, b, c, d]: [f32; 4]| a * local_x + b * elevation + c * local_z + d;
            let dx = project(brush.world_x) - brush.center[0];
            let dz = project(brush.world_z) - brush.center[1];
            let distance = (dx * dx + dz * dz).sqrt() / brush.radius;
            if distance.partial_cmp(&1.0) != Some(std::cmp::Ordering::Less) {
                continue;
            }
            let new = (old + amount * ease(1.0 - distance)).clamp(-MAX_ELEVATION, MAX_ELEVATION);
            if old == new || !new.is_finite() {
                continue;
            }
            edit(index, new);
            if params.blocks && quantize(old, params.step) == quantize(new, params.step) {
                continue;
            }
            if let Some((start, end)) = run {
                if i == end + 1 {
                    run = Some((start, i));
                    continue;
                }
                mark_run(start, end, j);
            }
            run = Some((i, i));
        }
        if let Some((start, end)) = run {
            mark_run(start, end, j);
        }
    }
    for (word, mut bits) in dirty_bits.into_iter().enumerate() {
        while bits != 0 {
            dirty.push(word * 64 + bits.trailing_zeros() as usize);
            bits &= bits - 1;
        }
    }
    Ok(())
}

fn brush_range(
    low: f32,
    high: f32,
    origin: f32,
    cell: f32,
    limit: usize,
) -> Option<RangeInclusive<usize>> {
    if !low.is_finite() || !high.is_finite() {
        return None;
    }
    let first = ((low - origin) / cell).ceil().max(0.0);
    let last = ((high - origin) / cell).floor().min(limit as f32);
    (first <= last).then_some(first as usize..=last as usize)
}

#[cfg(test)]
mod tests {
    use super::{
        Brush, ColorStop, Grid, GridParams, MAX_CELLS, MAX_ELEVATION, Noise, Surface, sculpt,
    };
    use crate::Error;

    fn params(width: usize, depth: usize, blocks: bool) -> GridParams<'static> {
        GridParams {
            width,
            depth,
            cell: 1.0,
            step: 0.5,
            blocks,
            stops: &[],
            steep: None,
        }
    }

    #[test]
    fn terrain_noise_rows_match_the_full_grid() -> Result<(), Error> {
        let noise = Noise {
            seed: u32::MAX,
            scale: 0.01,
            amplitude: 1024.0,
            octaves: 8,
        };
        let mut full = [0.0; 31 * 42];
        let mut pieces = [0.0; 31 * 42];
        noise.heights(30, 41, 100.0, &mut full)?;
        noise.heights_rows(30, 41, 100.0, 0..15, &mut pieces[..31 * 15])?;
        noise.heights_rows(30, 41, 100.0, 15..42, &mut pieces[31 * 15..])?;
        assert_eq!(pieces.map(f32::to_bits), full.map(f32::to_bits));
        assert_eq!(
            noise.height(3000.0, 4100.0)?.to_bits(),
            full[31 * 42 - 1].to_bits()
        );
        assert_eq!(
            noise.heights_rows(30, 41, 1.0, 40..43, &mut [0.0; 93]),
            Err(Error::InvalidDimensions)
        );
        assert_eq!(noise.height(f32::INFINITY, 0.0), Err(Error::InvalidData));
        Ok(())
    }

    #[test]
    fn terrain_noise_accepts_zero_cells_on_either_sample_axis() -> Result<(), Error> {
        let noise = Noise {
            seed: 7,
            scale: 24.0,
            amplitude: 6.0,
            octaves: 4,
        };
        let mut single = [0.0];
        noise.heights(0, 0, 1.0, &mut single)?;
        assert_eq!(single[0].to_bits(), 0x405e_d172);

        let cell = 0.75;
        let (mut row, mut column) = ([0.0; 9], [0.0; 9]);
        noise.heights(8, 0, cell, &mut row)?;
        noise.heights(0, 8, cell, &mut column)?;
        for i in 0..9 {
            let coordinate = i as f32 * cell;
            assert_eq!(row[i].to_bits(), noise.height(coordinate, 0.0)?.to_bits());
            assert_eq!(
                column[i].to_bits(),
                noise.height(0.0, coordinate)?.to_bits()
            );
        }
        let mut rows = [0.0; 3];
        noise.heights_rows(0, 8, cell, 2..5, &mut rows)?;
        assert_eq!(
            rows.map(f32::to_bits),
            [column[2], column[3], column[4]].map(f32::to_bits)
        );
        assert_eq!(
            noise.heights(0, MAX_CELLS + 1, cell, &mut []),
            Err(Error::InvalidDimensions)
        );
        assert!(matches!(
            Grid::new(params(8, 0, false), &[0.0; 9]),
            Err(Error::InvalidDimensions)
        ));
        Ok(())
    }

    #[test]
    fn terrain_grid_checks_dimensions_parameters_and_query_boundary() -> Result<(), Error> {
        assert!(matches!(
            Grid::new(params(0, 1, false), &[0.0; 2]),
            Err(Error::InvalidDimensions)
        ));
        assert!(matches!(
            Grid::new(params(1, MAX_CELLS + 1, false), &[]),
            Err(Error::InvalidDimensions)
        ));
        assert!(matches!(
            Grid::new(params(1, 1, false), &[0.0; 3]),
            Err(Error::InvalidDimensions)
        ));
        assert!(matches!(
            Grid::new(params(1, 1, false), &[0.0, 0.0, 0.0, f32::NAN]),
            Err(Error::InvalidData)
        ));
        let stop = ColorStop {
            height: 0.0,
            color: 0,
        };
        let invalid = GridParams {
            stops: &[stop; 2],
            ..params(1, 1, false)
        };
        assert!(matches!(
            Grid::new(invalid, &[0.0; 4]),
            Err(Error::InvalidData)
        ));

        let heights = [-2.0, 2.0, 3.0, 9.0];
        let smooth = Grid::new(params(1, 1, false), &heights)?;
        assert_eq!(smooth.raw(1, 1), Some(9.0));
        assert_eq!(smooth.raw(2, 0), None);
        assert_eq!(smooth.surface(0.5, 0.5).map(|s| s.height), Some(9.0));
        assert_eq!(smooth.surface(0.0, 0.0).map(|s| s.height), Some(2.5));
        assert_eq!(smooth.surface(0.25, 0.25).map(|s| s.height), Some(5.75));
        assert_eq!(smooth.surface(f32::NAN, 0.0), None);
        assert_eq!(smooth.surface(0.500_001, 0.5), None);
        let blocks = Grid::new(params(1, 1, true), &heights)?;
        assert_eq!(
            blocks.surface(0.5, 0.5),
            Some(Surface {
                height: -2.0,
                normal: [0.0, 1.0, 0.0]
            })
        );
        Ok(())
    }

    #[test]
    fn terrain_sculpt_tracks_quantized_changes_across_seams() -> Result<(), Error> {
        let mut heights = vec![0.0; 65 * 65];
        let mut dirty = vec![100];
        let params = params(64, 64, true);
        let mut brush = Brush {
            center: [0.0, 0.0],
            radius: 0.75,
            amount: 0.125,
            scale_y: 1.0,
            local_min: [-0.75, -0.75],
            local_max: [0.75, 0.75],
            world_x: [1.0, 0.0, 0.0, 0.0],
            world_z: [0.0, 0.0, 1.0, 0.0],
        };
        sculpt(params, &mut heights, brush, &mut dirty)?;
        let center = 32 * 65 + 32;
        assert_eq!(heights[center], 0.125);
        assert!(dirty.is_empty());
        sculpt(params, &mut heights, brush, &mut dirty)?;
        assert_eq!(heights[center], 0.25);
        assert_eq!(dirty, [0, 1, 2, 3]);
        assert_eq!(heights.iter().filter(|&&height| height != 0.0).count(), 1);
        brush.amount = -4096.0;
        sculpt(
            GridParams {
                blocks: false,
                ..params
            },
            &mut heights,
            brush,
            &mut dirty,
        )?;
        assert_eq!(heights[center], -MAX_ELEVATION);
        assert_eq!(dirty, [0, 1, 2, 3]);
        Ok(())
    }
}
