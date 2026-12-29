use crate::blocks::{LANES, padded};
use crate::grid::{Image, Level, Taps};
use crate::strips::{share, workers};
use std::ops::Range;

const TAPS: usize = 4;
const COLORS: usize = 8;
const WHOLE: f32 = 12_582_912.0;

type Sum = [f32; 4];

pub(crate) struct Resampler<'a> {
    image: Image<'a>,
    columns: Taps,
    rows: Taps,
    way: Way,
}

enum Way {
    Copied,
    Contiguous { first: usize },
    Mixed { across: Vec<u16>, down: Vec<u16> },
    Summed { across: Shares, down: Shares, unsure: f32 },
}

struct Shares {
    groups: usize,
    values: Vec<[f32; TAPS]>,
}

impl Shares {
    fn of(&self, index: usize) -> &[[f32; TAPS]] {
        &self.values[index * self.groups..][..self.groups]
    }
}

#[derive(Default)]
pub(crate) struct Band {
    line: Vec<Level>,
    held: Vec<Option<usize>>,
    source: Vec<Sum>,
    sums: Vec<Sum>,
    total: Vec<f32>,
    mixes: Vec<[u16; 4]>,
}

impl<'a> Resampler<'a> {
    pub fn new(image: Image<'a>, columns: Taps, rows: Taps) -> Self {
        let way = if columns.is_copied() && rows.is_copied() {
            if let Some(first) = columns.first.first().copied().filter(|_| columns.first.windows(2).all(|pair| pair[1] == pair[0] + 1)) {
                Way::Contiguous { first }
            } else {
                Way::Copied
            }
        } else if let (Some(across), Some(down)) = (columns.sixteenths(), rows.sixteenths()) {
            Way::Mixed { across, down }
        } else {
            let (across, down) = (columns.shares(), rows.shares());
            let losses = columns.loss(&across) * rows.gain() + rows.loss(&down) * columns.gain();
            Way::Summed { across, down, unsure: (losses * 255.0) as f32 + 1e-5 }
        };
        Self { image, columns, rows, way }
    }

    pub fn is_summed(&self) -> bool {
        matches!(self.way, Way::Summed { .. })
    }

    pub fn width(&self) -> usize {
        self.columns.len()
    }

    pub fn height(&self) -> usize {
        self.rows.len()
    }

    pub fn whole(&self) -> Vec<u8> {
        let row = self.width() * 4;
        let mut result = vec![0; row * self.height()];
        if !result.is_empty() {
            let workers = workers(result.len(), self.height());
            let count = self.height().div_ceil(workers);
            share(result.chunks_mut(count * row).enumerate(), workers, |(index, part)| {
                let mut band = Band::default();
                for (y, line) in part.chunks_exact_mut(row).enumerate() {
                    line.copy_from_slice(self.row(&mut band, 0..self.width(), index * count + y).as_flattened());
                }
            });
        }
        result
    }

    pub fn row<'b>(&self, band: &'b mut Band, columns: Range<usize>, y: usize) -> &'b [Level] {
        band.line.resize(self.width().next_multiple_of(LANES), [0; 4]);
        match &self.way {
            Way::Copied => self.copy(band, y),
            Way::Contiguous { first } => self.copy_contiguous(band, y, *first),
            Way::Mixed { across, down } => self.mix(band, y, across, down[y]),
            Way::Summed { across, down, unsure } => self.sum(band, y, across, down.of(y), *unsure),
        }
        &band.line[columns]
    }

    fn copy_contiguous(&self, band: &mut Band, y: usize, first: usize) {
        let source = &self.image.row(self.rows.first[y])[first..][..self.width()];
        band.line[..source.len()].copy_from_slice(source);
        under_alphas(&mut band.line);
    }

    fn copy(&self, band: &mut Band, y: usize) {
        let (source, columns) = (self.image.row(self.rows.first[y]), &self.columns.first);
        if columns.windows(2).all(|pair| pair[1] == pair[0] + 1) {
            let source = &source[columns[0]..][..columns.len()];
            band.line[..source.len()].copy_from_slice(source);
        } else {
            band.line.iter_mut().zip(columns).for_each(|(out, &column)| *out = source[column]);
        }
        under_alphas(&mut band.line);
    }

    fn mix(&self, band: &mut Band, y: usize, across: &[u16], part: u16) {
        let width = band.line.len();
        let first = self.rows.first[y];
        let last = first + usize::from(part > 0);
        self.hold(band, &(first..last + 1), 2, |source, band, slot| {
            band.mixes.resize(width * 2, [0; 4]);
            let mixes = band.mixes[slot * width..].as_chunks_mut::<LANES>().0.iter_mut();
            for ((mix, columns), parts) in mixes.zip(self.columns.first.chunks(LANES)).zip(across.chunks(LANES)) {
                let (columns, parts) = (padded(columns), padded(parts));
                let left = columns.map(|column| source[column]);
                let right: [Level; LANES] =
                    std::array::from_fn(|index| source[columns[index] + usize::from(parts[index] > 0)]);
                let (rests, parts) = (parts.map(|part| [16 - part; 4]), parts.map(|part| [part; 4]));
                let left = left.as_flattened().iter().zip(rests.as_flattened());
                let right = right.as_flattened().iter().zip(parts.as_flattened());
                for ((mix, (&left, rest)), (&right, part)) in mix.as_flattened_mut().iter_mut().zip(left).zip(right) {
                    *mix = u16::from(left) * rest + u16::from(right) * part;
                }
            }
        });
        let Band { line, mixes, .. } = band;
        let row = |row: usize| mixes[row % 2 * width..][..width].as_flattened();
        for ((out, a), b) in line.as_flattened_mut().iter_mut().zip(row(first)).zip(row(last)) {
            *out = ((a * (16 - part) + b * part + 128) >> 8) as u8;
        }
        under_alphas(line);
    }

    fn sum(&self, band: &mut Band, y: usize, across: &Shares, down: &[[f32; TAPS]], unsure: f32) {
        let (width, slots) = (band.line.len(), down.len() * TAPS);
        let (first, count) = (self.rows.first[y], self.rows.range(y).len());
        self.hold(band, &(first..first + count), slots, |source, band, slot| {
            band.sums.resize(width * (slots + 1), [0.0; 4]);
            band.source.resize(source.len() + across.groups * TAPS, [0.0; 4]);
            let colors = band.source.as_flattened_mut().iter_mut();
            colors.zip(source.as_flattened()).for_each(|(color, &level)| *color = f32::from(level));
            let (sums, columns) = (&mut band.sums[slot * width..], &self.columns.first);
            match across.groups {
                1 => gather::<1>(sums, &band.source, columns, &across.values),
                2 => gather::<2>(sums, &band.source, columns, &across.values),
                3 => gather::<3>(sums, &band.source, columns, &across.values),
                4 => gather::<4>(sums, &band.source, columns, &across.values),
                groups => {
                    for ((sum, &first), shares) in sums.iter_mut().zip(columns).zip(across.values.chunks_exact(groups))
                    {
                        *sum = [0.0; 4];
                        for (colors, shares) in band.source[first..].as_chunks().0.iter().zip(shares) {
                            add(sum, colors, shares);
                        }
                    }
                }
            }
        });
        let Band { line, sums, total, .. } = band;
        total.clear();
        total.resize(width * 4, 0.0);
        let row = |tap: usize| {
            let slot = if tap < count { (first + tap) % slots } else { slots };
            sums[slot * width..][..width].as_flattened()
        };
        for (group, shares) in down.iter().enumerate() {
            let [a, b, c, d] = std::array::from_fn(|tap| row(group * TAPS + tap));
            for ((((total, a), b), c), d) in total.iter_mut().zip(a).zip(b).zip(c).zip(d) {
                *total += four([*a, *b, *c, *d], shares);
            }
        }
        let is_sure = |sum: f32| (sum - (sum + WHOLE - WHOLE)).abs() < 0.5 - unsure;
        let blocks = line.as_chunks_mut::<COLORS>().0.iter_mut().zip(total.as_chunks().0);
        for (block, (out, total)) in blocks.enumerate() {
            *out = rounded(total);
            if total.iter().fold(false, |found, &sum| found | !is_sure(sum)) {
                for (x, (out, sum)) in (block * COLORS..self.width()).zip(out.iter_mut().zip(total.as_chunks::<4>().0))
                {
                    if !sum.iter().all(|&sum| is_sure(sum)) {
                        *out = self.exact(x, y);
                    }
                }
            }
        }
    }

    fn hold(&self, band: &mut Band, rows: &Range<usize>, slots: usize, fill: impl Fn(&[Level], &mut Band, usize)) {
        band.held.resize(slots, None);
        for row in rows.clone() {
            if band.held[row % slots] != Some(row) {
                band.held[row % slots] = Some(row);
                fill(self.image.row(row), band, row % slots);
            }
        }
    }

    fn exact(&self, x: usize, y: usize) -> Level {
        let (mut sum, down) = ([0.0f64; 4], self.rows.weights(y));
        for (column, &across) in (self.columns.first[x]..).zip(self.columns.weights(x)) {
            let mut line = [0.0f64; 4];
            for (row, &weight) in (self.rows.first[y]..).zip(down) {
                let level = self.image.row(row)[column];
                line.iter_mut().zip(level).for_each(|(sum, byte)| *sum += f64::from(byte) * weight);
            }
            sum.iter_mut().zip(line).for_each(|(sum, value)| *sum += value * across);
        }
        level(sum)
    }
}

fn level(sum: [f64; 4]) -> Level {
    const WHOLE: f64 = 6_755_399_441_055_744.0;
    let color = sum.map(|value| {
        let near = value + WHOLE;
        (near + if value - (near - WHOLE) >= 0.5 { 1.0 } else { 0.0 }).to_bits() as i32
    });
    let alpha = color[3].clamp(0, 255);
    color.map(|value| value.min(alpha).max(0) as u8)
}

fn under_alphas(line: &mut [Level]) {
    for block in line.as_chunks_mut::<LANES>().0 {
        let alphas = block.map(|level| {
            let alpha = u32::from_le_bytes(level) >> 24;
            (alpha | alpha << 8 | alpha << 16 | alpha << 24).to_le_bytes()
        });
        let pairs = block.as_flattened_mut().iter_mut().zip(alphas.as_flattened());
        pairs.for_each(|(level, &alpha)| *level = alpha.min(*level));
    }
}

fn gather<const GROUPS: usize>(sums: &mut [Sum], source: &[Sum], columns: &[usize], shares: &[[f32; TAPS]]) {
    for ((sum, &first), shares) in sums.iter_mut().zip(columns).zip(shares.as_chunks::<GROUPS>().0) {
        let mut total = [0.0; 4];
        if let Some(colors) = source[first..].as_chunks::<TAPS>().0.first_chunk::<GROUPS>() {
            for group in 0..GROUPS {
                add(&mut total, &colors[group], &shares[group]);
            }
        }
        *sum = total;
    }
}

#[inline(always)]
fn add(total: &mut Sum, [a, b, c, d]: &[Sum; TAPS], shares: &[f32; TAPS]) {
    for channel in 0..4 {
        total[channel] += four([a[channel], b[channel], c[channel], d[channel]], shares);
    }
}

#[inline(always)]
fn four(colors: [f32; TAPS], shares: &[f32; TAPS]) -> f32 {
    let pair = |tap: usize| {
        let (first, second, share) = (colors[tap] * shares[tap], colors[tap + 1], shares[tap + 1]);
        if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
            second.mul_add(share, first)
        } else {
            first + second * share
        }
    };
    pair(0) + pair(2)
}

#[inline(always)]
fn rounded(sums: &[f32; COLORS * 4]) -> [Level; COLORS] {
    let wholes = sums.map(|sum| (sum + WHOLE).to_bits() as i16);
    let (mut limits, mut levels) = ([[0; 4]; COLORS], [[0; 4]; COLORS]);
    limits.iter_mut().zip(wholes.as_chunks::<4>().0).for_each(|(limit, whole)| *limit = [whole[3].min(255); 4]);
    let pairs = wholes.iter().zip(limits.as_flattened());
    for (level, (&whole, &limit)) in levels.as_flattened_mut().iter_mut().zip(pairs) {
        *level = whole.min(limit).max(0) as u8;
    }
    levels
}

impl Taps {
    pub fn len(&self) -> usize {
        self.first.len()
    }

    fn weights(&self, index: usize) -> &[f64] {
        &self.weights[self.range(index)]
    }

    fn range(&self, index: usize) -> Range<usize> {
        if index > 0 { self.ends[index - 1]..self.ends[index] } else { 0..self.ends[index] }
    }

    fn all(&self) -> impl Iterator<Item = &[f64]> {
        (0..self.len()).map(|index| self.weights(index))
    }

    fn is_copied(&self) -> bool {
        self.all().all(|weights| weights == [1.0])
    }

    fn sixteenths(&self) -> Option<Vec<u16>> {
        let part = |weight: f64| {
            ((0.0..=16.0).contains(&(weight * 16.0)) && (weight * 16.0).fract() == 0.0)
                .then_some((weight * 16.0) as u16)
        };
        self.all()
            .map(|weights| match *weights {
                [1.0] => Some(0),
                [first, second] if first + second == 1.0 => part(second),
                _ => None,
            })
            .collect()
    }

    fn shares(&self) -> Shares {
        let groups = self.all().map(|weights| weights.len().div_ceil(TAPS)).max().unwrap_or(0);
        let mut values = vec![[0.0; TAPS]; groups * self.len()];
        for (shares, weights) in values.chunks_exact_mut(groups.max(1)).zip(self.all()) {
            shares.as_flattened_mut().iter_mut().zip(weights).for_each(|(share, &weight)| *share = weight as f32);
        }
        Shares { groups, values }
    }

    fn gain(&self) -> f64 {
        self.all().map(|weights| weights.iter().map(|weight| weight.abs()).sum()).fold(0.0, f64::max) * 1.001
    }

    fn loss(&self, shares: &Shares) -> f64 {
        self.gain() * (shares.groups + 5) as f64 * f64::from(f32::EPSILON) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::Quality;

    const SCALED: [Quality; 2] = [Quality::Medium, Quality::High];

    fn noise(width: usize, height: usize, padding: usize, mut state: u32) -> Vec<u8> {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let alpha = if y % 3 == 0 || x % 5 == 0 { 255 } else { state >> 24 };
                pixels.extend([0, 8, 16].map(|shift| ((state >> shift & 255) * alpha / 255) as u8));
                pixels.push(alpha as u8);
            }
            pixels.extend(vec![77; padding]);
        }
        pixels
    }

    fn taps(count: usize, length: usize, quality: Quality) -> Taps {
        let (step, mut taps) = (length as f64 / count as f64, Taps::default());
        for index in 0..count {
            taps.add(step / 2.0 + index as f64 * step, step, length, quality);
        }
        taps
    }

    #[test]
    fn levels_round_away_from_zero_and_stay_under_alpha() {
        for step in -40..=8240 {
            let value = f64::from(step) / 32.0;
            for near in [value.next_down(), value, value.next_up()] {
                assert_eq!(level([near; 4]), [near.round().clamp(0.0, 255.0) as u8; 4]);
            }
        }
        assert_eq!(level([200.0, 10.5, -90.0, 100.25]), [100, 11, 0, 100]);
    }

    #[test]
    fn scaled_pictures_are_the_weighted_sums_of_their_pixels() {
        let pixels = noise(24, 18, 12, 7);
        let image = Image::new(&pixels, 24, 18, 108).unwrap();
        for quality in SCALED {
            for (width, height) in [(24, 18), (19, 14), (12, 9), (7, 5), (1, 1), (60, 18), (24, 45), (31, 7)] {
                let (columns, rows) = (taps(width, 24, quality), taps(height, 18, quality));
                let mut expected = Vec::new();
                for y in 0..height {
                    for x in 0..width {
                        let mut sums = [0.0; 4];
                        for (column, across) in (columns.first[x]..).zip(columns.weights(x)) {
                            let mut parts = [0.0; 4];
                            for (row, share) in (rows.first[y]..).zip(rows.weights(y)) {
                                let level = image.row(row)[column];
                                parts.iter_mut().zip(level).for_each(|(part, level)| *part += f64::from(level) * share);
                            }
                            sums.iter_mut().zip(parts).for_each(|(sum, part)| *sum += part * across);
                        }
                        let levels = sums.map(|sum: f64| sum.round().clamp(0.0, 255.0) as u8);
                        expected.extend(levels.map(|level| level.min(levels[3])));
                    }
                }
                assert_eq!(Resampler::new(image, columns, rows).whole(), expected, "{width} {height} {quality:?}");
            }
        }
    }

    #[test]
    fn a_reduced_picture_uses_all_of_its_pixels() {
        for width in [8193, 2_000_000] {
            let mut pixels = vec![255; width * 4];
            let (mut all, mut half, mut one) = (Taps::default(), Taps::default(), Taps::default());
            all.add(width as f64 / 2.0, width as f64, width, Quality::Medium);
            half.add(1.0, 2.0, 2, Quality::Medium);
            one.add(0.5, 1.0, 1, Quality::Medium);
            let white = Image::new(&pixels, width, 1, width * 4).unwrap();
            assert_eq!(Resampler::new(white, all, one).whole(), [255; 4]);
            pixels.resize(width * 8, 0);
            let mut all = Taps::default();
            all.add(width as f64 / 2.0, width as f64, width, Quality::Medium);
            let mixed = Resampler::new(Image::new(&pixels, width, 2, width * 4).unwrap(), all, half).whole();
            assert!(mixed.iter().all(|level| (127..=128).contains(level)));
        }
    }

    #[test]
    fn taps_stay_inside_the_picture_and_add_up_to_one() {
        for quality in [Quality::High, Quality::Low, Quality::Medium] {
            for count in [1, 2, 7] {
                for step in [0.1, 1.0, 1.5, 40.0] {
                    for center in [-5.0, 0.0, 0.3, 1.0, 3.5, 7.0, 90.0] {
                        let mut taps = Taps::default();
                        taps.add(center, step, count, quality);
                        assert!(taps.first[0] + taps.weights.len() <= count);
                        let sum: f64 = taps.weights.iter().sum();
                        assert!((sum - 1.0).abs() <= 1e-9, "{quality:?} {count} {step} {center}");
                    }
                }
            }
        }
    }

    #[test]
    fn copied_rows_keep_cropped_and_discontinuous_columns() {
        let pixels = noise(32, 12, 12, 7);
        let image = Image::new(&pixels, 32, 12, 140).unwrap();
        for selected in [vec![3, 4, 5, 6, 7], vec![21, 8, 8, 30, 1], vec![19]] {
            let mut columns = Taps::default();
            for &column in &selected {
                columns.add(column as f64 + 0.5, 1.0, 32, Quality::Low);
            }
            let mut expected = Vec::new();
            for y in 0..12 {
                for &x in &selected {
                    expected.extend(image.row(y)[x]);
                }
            }
            let resampler = Resampler::new(image, columns, taps(12, 12, Quality::Low));
            assert!(matches!(resampler.way, Way::Copied | Way::Contiguous { .. }));
            assert_eq!(resampler.whole(), expected);
        }
    }

    #[test]
    fn a_picture_at_its_own_size_keeps_its_pixels() {
        let pixels = [10, 20, 30, 40, 200, 100, 50, 80, 0, 0, 0, 0, 255, 254, 253, 255];
        let taps = || taps(2, 2, Quality::High);
        let image = Image::new(&pixels, 2, 2, 8).unwrap();
        let expected = [10, 20, 30, 40, 80, 80, 50, 80, 0, 0, 0, 0, 255, 254, 253, 255];
        assert_eq!(Resampler::new(image, taps(), taps()).whole(), expected);
    }
}
