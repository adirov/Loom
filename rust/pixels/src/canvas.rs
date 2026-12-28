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

    pub fn fill(&mut self, source: [f32; 4], coverage: &Runs) {
        if !(source[3] > 0.0 && coverage.is_sound()) {
            return;
        }
        self.change_runs(coverage, 1, |_, _, value, out| over_color(out, times(source, value)));
    }

    pub(crate) fn change_runs(
        &mut self,
        coverage: &Runs,
        effort: usize,
        work: impl Fn(i64, i64, f32, &mut [Level]) + Sync,
    ) {
        self.change_with(&coverage.area(), effort, |(), row, first, line| {
            let last = first + line.len() as i64;
            for run in coverage.row(row) {
                let columns = run.start.max(first)..run.end.min(last);
                if !columns.is_empty() {
                    let place = (columns.start - first) as usize..(columns.end - first) as usize;
                    work(row, columns.start, run.value, &mut line[place]);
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

pub(crate) fn over_color(out: &mut [Level], source: Color) {
    if source[3] == 1.0 {
        out.fill(levels(times(source, 255.0)));
    } else if source[3] > 0.0 && out.len() < LANES / 2 {
        out.iter_mut().for_each(|out| *out = over(source, *out));
    } else if source[3] > 0.0 {
        let mut last = [[0; 4]; LANES];
        let source = same(source);
        let mut result = rounded(&source);
        in_blocks(out, |_, block| {
            if *block != last {
                (last, result) = (*block, rounded(&over_block(&source, &colors(block))));
            }
            *block = result;
        });
    }
}

pub(crate) fn over_colors(out: &mut [Level], sources: impl Iterator<Item = Color>) {
    for (out, source) in out.iter_mut().zip(sources) {
        *out = if source[3] > 0.0 { over(source, *out) } else { *out };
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
