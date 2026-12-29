use crate::blocks::{Colors, LANES, Levels, colors, in_blocks, over as over_block, padded, put_over, rounded, same};
use crate::grid::{Color, Level, color, levels, mix, times};
use crate::runs::{Run, Runs};
use crate::strips::{share, workers};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub columns: Range<i64>,
    pub rows: Range<i64>,
}

impl Area {
    pub(crate) fn shared(&self, other: &Self) -> Self {
        let within = |a: &Range<i64>, b: &Range<i64>| {
            let start = a.start.max(b.start);
            start..a.end.min(b.end).max(start)
        };
        Self { columns: within(&self.columns, &other.columns), rows: within(&self.rows, &other.rows) }
    }

    pub(crate) fn joined(&self, other: &Self) -> Self {
        if self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }
        let around = |a: &Range<i64>, b: &Range<i64>| a.start.min(b.start)..a.end.max(b.end);
        Self { columns: around(&self.columns, &other.columns), rows: around(&self.rows, &other.rows) }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.columns.is_empty() || self.rows.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Canvas {
    whole: Area,
    used: Area,
    pixels: Vec<Level>,
}

impl Canvas {
    pub fn new(left: i64, top: i64, width: usize, height: usize) -> Option<Self> {
        let right = left.checked_add_unsigned(u64::try_from(width).ok()?)?;
        let bottom = top.checked_add_unsigned(u64::try_from(height).ok()?)?;
        let count = width.checked_mul(height).filter(|&count| (1..=1 << 28).contains(&count))?;
        let whole = Area { columns: left..right, rows: top..bottom };
        let used = Area { columns: left..left, rows: top..top };
        Some(Self { whole, used, pixels: vec![[0; 4]; count] })
    }

    pub fn empty(&self) -> Self {
        let (left, top) = (self.whole.columns.start, self.whole.rows.start);
        let used = Area { columns: left..left, rows: top..top };
        Self { whole: self.whole.clone(), used, pixels: vec![[0; 4]; self.pixels.len()] }
    }

    pub fn whole(&self) -> &Area {
        &self.whole
    }

    pub fn used(&self) -> &Area {
        &self.used
    }

    pub fn bytes(&self) -> &[u8] {
        self.pixels.as_flattened()
    }

    pub fn replace_bytes(&mut self, bytes: &[u8]) -> bool {
        let pixels = self.pixels.as_flattened_mut();
        if bytes.len() != pixels.len() {
            return false;
        }
        pixels.copy_from_slice(bytes);
        self.used = self.whole.clone();
        true
    }

    pub fn is_clear(&self) -> bool {
        self.used.rows.clone().all(|row| self.line(row, &self.used.columns).iter().all(|level| *level == [0; 4]))
    }

    fn width(&self) -> usize {
        (self.whole.columns.end - self.whole.columns.start) as usize
    }

    fn place(&self, row: i64, columns: &Range<i64>) -> Range<usize> {
        let start = (row - self.whole.rows.start) as usize * self.width();
        let left = self.whole.columns.start;
        start + (columns.start - left) as usize..start + (columns.end - left) as usize
    }

    pub(crate) fn line(&self, row: i64, columns: &Range<i64>) -> &[Level] {
        &self.pixels[self.place(row, columns)]
    }

    fn part(&self, area: &Area) -> Area {
        self.whole.shared(area)
    }

    pub(crate) fn change(&mut self, area: &Area, work: impl Fn(i64, i64, &mut [Level]) + Sync) {
        self.change_with(area, 1, |(), row, first, line| work(row, first, line));
    }

    pub(crate) fn change_with<State: Default>(
        &mut self,
        area: &Area,
        effort: usize,
        work: impl Fn(&mut State, i64, i64, &mut [Level]) + Sync,
    ) {
        let area = self.part(area);
        if area.is_empty() {
            return;
        }
        self.used = self.used.joined(&area);
        let width = self.width();
        let rows = (area.rows.end - area.rows.start) as usize;
        let columns = self.place(self.whole.rows.start, &area.columns);
        let first = self.place(area.rows.start, &self.whole.columns).start;
        let workers = workers(rows * columns.len() * effort, rows);
        let count = rows.div_ceil(workers);
        let lines = self.pixels[first..][..rows * width].chunks_mut(count * width);
        share(lines.enumerate(), workers, |(index, lines)| {
            let mut state = State::default();
            for (row, line) in (area.rows.start + (index * count) as i64..).zip(lines.chunks_exact_mut(width)) {
                work(&mut state, row, area.columns.start, &mut line[columns.clone()]);
            }
        });
    }

    pub fn replace(&mut self, area: &Area, other: &Self) {
        self.change(&other.part(area), |row, first, line| {
            line.copy_from_slice(other.line(row, &(first..first + line.len() as i64)));
        });
    }

    pub fn combine_pixels(&mut self, area: &Area, other: &Self, mix: impl Fn([u8; 4], [u8; 4]) -> [u8; 4] + Sync) {
        self.change_with(&other.part(area), 8, |(), row, first, line| {
            let other = other.line(row, &(first..first + line.len() as i64));
            for (pixel, &source) in line.iter_mut().zip(other) {
                *pixel = mix(*pixel, source);
            }
        });
    }

    pub fn fill(&mut self, source: [f32; 4], coverage: &Runs) {
        if !(source[3] > 0.0 && coverage.is_sound()) {
            return;
        }
        self.change_runs(coverage, 1, |lut, _, _, value, out| over_color(out, times(source, value), Some(lut)));
    }

    pub(crate) fn change_runs(
        &mut self,
        coverage: &Runs,
        effort: usize,
        work: impl Fn(&mut Table, i64, i64, f32, &mut [Level]) + Sync,
    ) {
        self.change_with(&coverage.area(), effort, |table: &mut Table, row, first, line| {
            let last = first + line.len() as i64;
            for run in coverage.row(row) {
                let columns = run.start.max(first)..run.end.min(last);
                if !columns.is_empty() {
                    let place = (columns.start - first) as usize..(columns.end - first) as usize;
                    work(table, row, columns.start, run.value, &mut line[place]);
                }
            }
        });
    }

    pub fn composite(&mut self, other: &Self, opacity: f32) {
        self.change(&other.used, |row, first, line| {
            let end = first + line.len() as i64;
            over_levels(line, first, &[Run { start: first, end, value: opacity }], other.line(row, &(first..end)));
        });
    }

    pub fn keep(&mut self, coverage: &Runs) {
        if !coverage.is_sound() {
            return;
        }
        self.change(&self.used.clone(), |row, first, line| {
            let (last, mut next) = (first + line.len() as i64, 0);
            for run in coverage.row(row) {
                let columns = run.start.max(first)..run.end.min(last);
                if columns.is_empty() {
                    continue;
                }
                let (start, end) = ((columns.start - first) as usize, (columns.end - first) as usize);
                line[next.min(start)..start].fill([0; 4]);
                line[start..end].iter_mut().for_each(|level| *level = faded(*level, run.value));
                next = end;
            }
            line[next..].fill([0; 4]);
        });
    }

    pub fn keep_alpha(&mut self, stencil: &Self) {
        self.change(&self.used.clone(), |row, first, line| {
            let stencil = stencil.line(row, &(first..first + line.len() as i64));
            for (level, [_, _, _, alpha]) in line.iter_mut().zip(stencil) {
                *level = faded(*level, f32::from(*alpha) / 255.0);
            }
        });
    }

    pub fn drop_alpha(&mut self, stencil: &Self) {
        self.change(&self.used.clone(), |row, first, line| {
            let stencil = stencil.line(row, &(first..first + line.len() as i64));
            for (level, [_, _, _, alpha]) in line.iter_mut().zip(stencil) {
                let remain = 255 - u16::from(*alpha);
                for channel in level {
                    *channel = ((u16::from(*channel) * remain + 127) / 255) as u8;
                }
            }
        });
    }

    pub fn cross(&mut self, old: &Self, part: f32) {
        self.change(&self.used.joined(&old.used), |row, first, line| {
            let old = old.line(row, &(first..first + line.len() as i64));
            for (level, &old) in line.iter_mut().zip(old) {
                *level = levels(times(mix(color(old), color(*level), part), 255.0));
            }
        });
    }
}

#[inline(always)]
fn over(source: Color, under: Level) -> Level {
    let (under, rest) = (color(under), 1.0 - source[3]);
    levels(std::array::from_fn(|channel| (source[channel] + under[channel] * rest) * 255.0))
}

pub(crate) struct Table {
    source: Option<[u32; 4]>,
    levels: [[u8; 256]; 4],
}

impl Default for Table {
    fn default() -> Self {
        Self { source: None, levels: [[0; 256]; 4] }
    }
}

impl Table {
    fn prepare(&mut self, source: Color) {
        let key = source.map(f32::to_bits);
        if self.source == Some(key) {
            return;
        }
        let source = same(source);
        for first in (0..256).step_by(LANES) {
            let under: Levels = std::array::from_fn(|lane| [(first + lane) as u8; 4]);
            let result = rounded(&over_block(&source, &colors(&under)));
            for (lane, level) in result.iter().enumerate() {
                for (channel, &value) in level.iter().enumerate() {
                    self.levels[channel][first + lane] = value;
                }
            }
        }
        self.source = Some(key);
    }
}

const TABLE_FROM: usize = 32;

#[inline(always)]
fn blocks_equal(a: &Levels, b: &Levels) -> bool {
    let a = a.as_flattened();
    let b = b.as_flattened();
    let (ac, _) = a.as_chunks::<8>();
    let (bc, _) = b.as_chunks::<8>();
    let mut diff = 0u64;
    for (x, y) in ac.iter().zip(bc) {
        diff |= u64::from_ne_bytes(*x) ^ u64::from_ne_bytes(*y);
    }
    diff == 0
}

#[inline(always)]
fn block_is_clear(block: &Levels) -> bool {
    let (chunks, _) = block.as_flattened().as_chunks::<8>();
    let mut acc = 0u64;
    for x in chunks {
        acc |= u64::from_ne_bytes(*x);
    }
    acc == 0
}

#[inline(always)]
fn block_is_uniform(block: &Levels) -> bool {
    let first = u32::from_ne_bytes(block[0]);
    let pair = u64::from(first) | (u64::from(first) << 32);
    let (chunks, _) = block.as_flattened().as_chunks::<8>();
    let mut diff = 0u64;
    for x in chunks {
        diff |= u64::from_ne_bytes(*x) ^ pair;
    }
    diff == 0
}

pub(crate) fn over_color(out: &mut [Level], source: Color, table: Option<&mut Table>) {
    if source[3] == 1.0 {
        out.fill(levels(times(source, 255.0)));
    } else if source[3] > 0.0 && out.len() < LANES / 2 {
        out.iter_mut().for_each(|out| *out = over(source, *out));
    } else if source[3] > 0.0 {
        if let Some(table) = table.filter(|_| out.len() >= TABLE_FROM) {
            table.prepare(source);
            let [b, g, r, a] = &table.levels;
            let mut last = [[0; 4]; LANES];
            let mut result = [[b[0], g[0], r[0], a[0]]; LANES];
            in_blocks(out, |_, block| {
                if !blocks_equal(block, &last) {
                    last = *block;
                    if block_is_uniform(&last) {
                        let p = last[0];
                        result = [[
                            b[usize::from(p[0])],
                            g[usize::from(p[1])],
                            r[usize::from(p[2])],
                            a[usize::from(p[3])],
                        ]; LANES];
                    } else {
                        for (dst, src) in result.iter_mut().zip(last) {
                            *dst = [
                                b[usize::from(src[0])],
                                g[usize::from(src[1])],
                                r[usize::from(src[2])],
                                a[usize::from(src[3])],
                            ];
                        }
                    }
                }
                *block = result;
            });
            return;
        }
        let mut last = [[0; 4]; LANES];
        let source_block = same(source);
        let mut result = rounded(&source_block);
        in_blocks(out, |_, block| {
            if !blocks_equal(block, &last) {
                last = *block;
                result = if block_is_uniform(&last) {
                    [over(source, last[0]); LANES]
                } else {
                    rounded(&over_block(&source_block, &colors(block)))
                };
            }
            *block = result;
        });
    }
}

#[inline(always)]
fn blend_table_block(
    block: &mut Levels,
    ids: [usize; LANES],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    lut: Option<&mut Table>,
) {
    if value == 1.0 {
        if let Some(solid) = precomputed {
            if all_opaque || block_is_clear(block) {
                for (level, id) in block.iter_mut().zip(ids) {
                    *level = solid[id];
                }
                return;
            }
        }
        let first = ids[0];
        if ids[LANES - 1] == first && ids.iter().all(|&id| id == first) {
            let c = table[first];
            if c[3] == 0.0 {
                return;
            }
            if c[3] == 1.0 {
                let filled = precomputed.map_or_else(|| levels(times(c, 255.0)), |s| s[first]);
                block.fill(filled);
                return;
            }
            over_color(block, c, lut);
            return;
        }
        let mut sources = [0.0; LANES * 4];
        let mut min_alpha = 1.0f32;
        let mut max_alpha = 0.0f32;
        for (source, id) in sources.as_chunks_mut::<4>().0.iter_mut().zip(ids) {
            let c = table[id];
            let a = c[3];
            if a < min_alpha {
                min_alpha = a;
            }
            if a > max_alpha {
                max_alpha = a;
            }
            *source = c;
        }
        if max_alpha == 0.0 {
            return;
        }
        if min_alpha == 1.0 {
            if let Some(solid) = precomputed {
                for (level, id) in block.iter_mut().zip(ids) {
                    *level = solid[id];
                }
            } else {
                *block = rounded(&sources);
            }
            return;
        }
        let under = if block_is_uniform(block) {
            same(color(block[0]))
        } else {
            colors(block)
        };
        let result = rounded(&over_block(&sources, &under));
        if min_alpha > 0.0 {
            *block = result;
        } else {
            for ((level, new), source) in block.iter_mut().zip(result).zip(sources.as_chunks::<4>().0) {
                if source[3] > 0.0 {
                    *level = new;
                }
            }
        }
        return;
    }
    let mut sources = [0.0; LANES * 4];
    for (source, id) in sources.as_chunks_mut::<4>().0.iter_mut().zip(ids) {
        *source = times(table[id], value);
    }
    let under = if block_is_uniform(block) {
        same(color(block[0]))
    } else {
        colors(block)
    };
    let result = rounded(&over_block(&sources, &under));
    for ((level, new), source) in block.iter_mut().zip(result).zip(sources.as_chunks::<4>().0) {
        if source[3] > 0.0 {
            *level = new;
        }
    }
}

pub(crate) fn over_table_axial(
    out: &mut [Level],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    mut lut: Option<&mut Table>,
    across: &[f64],
    down: f64,
    inv_length: f64,
    step_fn: impl Fn(f64) -> usize,
) {
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let (xs_blocks, xs_rest) = across.as_chunks::<LANES>();
    if all_opaque && value == 1.0 && let Some(solid) = precomputed {
        for (block, xs) in blocks.iter_mut().zip(xs_blocks) {
            let p0 = (xs[0] + down) * inv_length;
            let p1 = (xs[LANES - 1] + down) * inv_length;
            if p0 <= 0.0 && p1 <= 0.0 {
                block.fill(solid[0]);
            } else if p0 >= 1.0 && p1 >= 1.0 {
                block.fill(solid[solid.len() - 1]);
            } else {
                for (level, &a) in block.iter_mut().zip(xs) {
                    *level = solid[step_fn((a + down) * inv_length)];
                }
            }
        }
        for (out, &a) in rest.iter_mut().zip(xs_rest) {
            *out = solid[step_fn((a + down) * inv_length)];
        }
        return;
    }
    for (block, xs) in blocks.iter_mut().zip(xs_blocks) {
        let p0 = (xs[0] + down) * inv_length;
        let p1 = (xs[LANES - 1] + down) * inv_length;
        if p0 <= 0.0 && p1 <= 0.0 {
            let c = if value == 1.0 { table[0] } else { times(table[0], value) };
            if c[3] > 0.0 {
                over_color(block, c, lut.as_deref_mut());
            }
            continue;
        }
        if p0 >= 1.0 && p1 >= 1.0 {
            let last = table.len() - 1;
            let c = if value == 1.0 { table[last] } else { times(table[last], value) };
            if c[3] > 0.0 {
                over_color(block, c, lut.as_deref_mut());
            }
            continue;
        }
        let ids: [usize; LANES] = std::array::from_fn(|lane| step_fn((xs[lane] + down) * inv_length));
        blend_table_block(block, ids, value, table, precomputed, all_opaque, lut.as_deref_mut());
    }
    for (out, &a) in rest.iter_mut().zip(xs_rest) {
        let id = step_fn((a + down) * inv_length);
        let source = if value == 1.0 { table[id] } else { times(table[id], value) };
        if source[3] > 0.0 {
            *out = if source[3] == 1.0 || *out == [0; 4] {
                if value == 1.0 && let Some(solid) = precomputed {
                    solid[id]
                } else {
                    levels(times(source, 255.0))
                }
            } else {
                over(source, *out)
            };
        }
    }
}

pub(crate) fn over_table(
    out: &mut [Level],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    mut lut: Option<&mut Table>,
    index: impl Fn(usize) -> usize,
) {
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let whole = blocks.len() * LANES;
    if all_opaque && value == 1.0 && let Some(solid) = precomputed {
        for (n, block) in blocks.iter_mut().enumerate() {
            let base = n * LANES;
            for (lane, level) in block.iter_mut().enumerate() {
                *level = solid[index(base + lane)];
            }
        }
        for (lane, out) in rest.iter_mut().enumerate() {
            *out = solid[index(whole + lane)];
        }
        return;
    }
    for (n, block) in blocks.iter_mut().enumerate() {
        let base = n * LANES;
        let ids: [usize; LANES] = std::array::from_fn(|lane| index(base + lane));
        blend_table_block(block, ids, value, table, precomputed, all_opaque, lut.as_deref_mut());
    }
    for (lane, out) in rest.iter_mut().enumerate() {
        let id = index(whole + lane);
        let source = if value == 1.0 { table[id] } else { times(table[id], value) };
        if source[3] > 0.0 {
            *out = if source[3] == 1.0 || *out == [0; 4] {
                if value == 1.0 && let Some(solid) = precomputed {
                    solid[id]
                } else {
                    levels(times(source, 255.0))
                }
            } else {
                over(source, *out)
            };
        }
    }
}

pub(crate) fn over_levels(out: &mut [Level], first: i64, runs: &[Run], sources: &[Level]) {
    let (mut last, mut result) = (([[0; 4]; LANES], [0.0; LANES], [[0; 4]; LANES]), [[0; 4]; LANES]);
    in_parts(out, first, runs, |index, parts, block| {
        let levels = padded(&sources[index..]).map(|level: Level| {
            let level = u32::from_le_bytes(level);
            if level >> 24 > 0 { level.to_le_bytes() } else { [0; 4] }
        });
        if levels == [[0; 4]; LANES] {
            return;
        }
        if *parts == [1.0; LANES] {
            put_over(block, &levels, 0);
        } else {
            if last != (levels, *parts, *block) {
                last = (levels, *parts, *block);
                put_parts(block, &colors(&levels), parts);
                result = *block;
            }
            *block = result;
        }
    });
}

pub(crate) fn over_runs(out: &mut [Level], first: i64, runs: &[Run], source: impl Fn(usize) -> Colors) {
    in_parts(out, first, runs, |index, parts, block| put_parts(block, &source(index), parts));
}

fn in_parts(out: &mut [Level], first: i64, mut runs: &[Run], mut work: impl FnMut(usize, &[f32; LANES], &mut Levels)) {
    in_blocks(out, |index, block| {
        let start = first + index as i64;
        let end = start + LANES as i64;
        while runs.first().is_some_and(|run| run.end <= start) {
            runs = &runs[1..];
        }
        let mut parts = [0.0; LANES];
        for run in runs.iter().take_while(|run| run.start < end) {
            parts[(run.start.max(start) - start) as usize..(run.end.min(end) - start) as usize].fill(run.value);
        }
        if parts != [0.0; LANES] {
            work(index, &parts, block);
        }
    });
}

#[inline(always)]
fn put_parts(out: &mut Levels, source: &Colors, parts: &[f32; LANES]) {
    for ((out, source), &part) in out.iter_mut().zip(source.as_chunks::<4>().0).zip(parts) {
        let source = times(*source, part);
        let level = over(source, *out);
        *out = if source[3] > 0.0 { level } else { *out };
    }
}

#[inline(always)]
fn faded(level: Level, part: f32) -> Level {
    if part < 1.0 {
        if part > 0.0 { levels(color(level).map(|value| value * part * 255.0)) } else { [0; 4] }
    } else {
        level
    }
}

#[cfg(test)]
mod tests {
    use super::{Table, over, over_color, over_table, over_table_axial};
    use crate::grid::{Color, Level, levels, times};

    fn scalar_over_table(out: &mut [Level], value: f32, table: &[Color], index: impl Fn(usize) -> usize) {
        for (i, pixel) in out.iter_mut().enumerate() {
            let source = times(table[index(i)], value);
            if source[3] > 0.0 {
                *pixel = over(source, *pixel);
            }
        }
    }

    #[test]
    fn combining_pixels_is_clipped_to_both_canvas_origins() {
        use super::{Area, Canvas};
        let mut base = Canvas::new(-4, 2, 8, 6).unwrap();
        let mut over = Canvas::new(-2, 0, 3, 5).unwrap();
        assert!(base.replace_bytes(&[12; 8 * 6 * 4]));
        assert!(over.replace_bytes(&[41; 3 * 5 * 4]));
        base.combine_pixels(&Area { columns: -1..4, rows: 1..4 }, &over, |a, b| {
            std::array::from_fn(|i| a[i] + b[i])
        });
        for row in 2..8 {
            for col in -4..4 {
                let expected = if (-1..1).contains(&col) && (2..4).contains(&row) { 53 } else { 12 };
                assert_eq!(base.line(row, &(col..col + 1)), &[[expected; 4]]);
            }
        }
    }

    #[test]
    fn over_color_matches_scalar_across_lengths_and_backgrounds() {
        let sources: [Color; 4] = [
            [0.2, 0.4, 0.6, 0.75],
            [0.1, 0.0, 0.3, 0.35],
            [0.8, 0.5, 0.2, 1.0],
            [0.0, 0.0, 0.0, 0.0],
        ];
        let mut lut = Table::default();
        for &source in &sources {
            for len in [1usize, 7, 16, 31, 32, 65] {
                for mode in 0..3 {
                    let initial: Vec<Level> = (0..len)
                        .map(|i| match mode {
                            0 => [0; 4],
                            1 => [40, 120, 200, 255],
                            _ => [(i * 17) as u8, (i * 31) as u8, (i * 53) as u8, ((i * 29) | 1) as u8],
                        })
                        .collect();
                    let mut expected = initial.clone();
                    if source[3] > 0.0 {
                        for pixel in &mut expected {
                            *pixel = over(source, *pixel);
                        }
                    }
                    let mut with_lut = initial.clone();
                    over_color(&mut with_lut, source, Some(&mut lut));
                    assert_eq!(with_lut, expected);
                    let mut without_lut = initial;
                    over_color(&mut without_lut, source, None);
                    assert_eq!(without_lut, expected);
                }
            }
        }
    }

    #[test]
    fn over_table_and_axial_match_scalar_across_stops_and_backgrounds() {
        let table: Vec<Color> = (0..64)
            .map(|i| {
                let a = match i {
                    0..=15 => 0.0,
                    16..=47 => (i - 15) as f32 / 33.0,
                    _ => 1.0,
                };
                [0.25 * a, 0.6 * a, 0.9 * a, a]
            })
            .collect();
        let precomputed: Vec<Level> = table.iter().map(|&c| levels(times(c, 255.0))).collect();
        let step_fn = |part: f64| {
            let at = part.clamp(0.0, 1.0) * 63.0;
            let whole = at as usize;
            whole + usize::from(at - whole as f64 >= 0.5)
        };
        let mut lut = Table::default();
        for value in [1.0f32, 0.5] {
            for mode in 0..3 {
                let initial: Vec<Level> = (0..99)
                    .map(|i| match mode {
                        0 => [0; 4],
                        1 => [30, 90, 150, 220],
                        _ => [(i * 13) as u8, (i * 29) as u8, (i * 47) as u8, (i * 7) as u8],
                    })
                    .collect();
                let across: Vec<f64> = (0..99).map(|i| i as f64 * 0.02 - 0.4).collect();
                let down = 0.05;
                let inv_length = 1.0;

                let mut expected = initial.clone();
                scalar_over_table(&mut expected, value, &table, |at| step_fn((across[at] + down) * inv_length));

                let mut got_axial = initial.clone();
                over_table_axial(
                    &mut got_axial,
                    value,
                    &table,
                    Some(&precomputed),
                    false,
                    Some(&mut lut),
                    &across,
                    down,
                    inv_length,
                    step_fn,
                );
                assert_eq!(got_axial, expected);

                let mut got_general = initial;
                over_table(
                    &mut got_general,
                    value,
                    &table,
                    Some(&precomputed),
                    false,
                    Some(&mut lut),
                    |at| step_fn((across[at] + down) * inv_length),
                );
                assert_eq!(got_general, expected);
            }
        }
    }
}
