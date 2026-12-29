use std::{array::from_fn, f32::consts::PI, ops::Range};

pub const REACH: f32 = 3.;
const CELLS_PER_SIGMA: f32 = 4.;
const MAX_CELLS: f32 = 512.;
const UNITS_PER_SIGMA: f32 = 256.;
const WHOLE: f32 = 8_388_608.;

#[path = "../../../../rust/pixels/src/reduction.rs"]
mod reduction;
pub(super) use reduction::{MAX_TURNED_SIDE, SOURCE_SIDE, source_side};
use reduction::{reduce_pixels, scaled_by_alpha};
#[cfg(test)]
use reduction::{recip, rounded_mean};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub frame: [f32; 2],
    pub picture: [f32; 4],
    pub cells: f32,
}

pub struct Blurred {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Shape {
    pub fn new(frame: [f32; 2], picture: [f32; 4], sigma: f32) -> Option<Self> {
        let rounded = |v: f32| (v / sigma * UNITS_PER_SIGMA).round() / UNITS_PER_SIGMA;
        let shape = Self { frame: frame.map(rounded), picture: picture.map(rounded), cells: CELLS_PER_SIGMA };
        let sizes = [shape.frame[0], shape.frame[1], shape.picture[2], shape.picture[3]];
        let drawable = sigma > 0. && sizes.iter().all(|v| *v > 0.) && shape.picture.iter().chain(&shape.frame).all(|v| v.is_finite());
        (drawable && shape.frame[0].max(shape.frame[1]) + 2. * REACH <= 2. * MAX_CELLS).then_some(shape)
    }

    pub fn least_sigma([width, height]: [f32; 2]) -> f32 {
        width.max(height) / (2. * (MAX_CELLS - REACH) - 1.)
    }
}

pub fn reduce(source: &[[u8; 4]], size: (u32, u32), premultiplied: bool) -> (u32, u32, Vec<u8>) {
    reduce_to(SOURCE_SIDE, source, size, premultiplied)
}

pub fn reduce_to(most: u32, source: &[[u8; 4]], size: (u32, u32), premultiplied: bool) -> (u32, u32, Vec<u8>) {
    if size.0 > 0 && size.1 > 0 && size.0.max(size.1) <= most {
        let pixels = &source[..size.0 as usize * size.1 as usize];
        let out = if premultiplied {
            pixels.as_flattened().to_vec()
        } else {
            pixels.iter().copied().map(scaled_by_alpha).collect::<Vec<_>>().into_flattened()
        };
        return (size.0, size.1, out);
    }
    let width = size.0 as usize;
    let row = |index: usize| &source[index * width..][..width];
    if premultiplied { reduce_pixels::<true>(most, size, row) } else { reduce_pixels::<false>(most, size, row) }
}

fn overlap(low: f32, high: f32, index: usize) -> f32 {
    (high.min(index as f32 + 1.) - low.max(index as f32)).max(0.)
}

fn kernel(sigma: f32) -> Vec<f32> {
    let radius = (sigma * REACH).ceil() as i32;
    let weight = |i: i32| (-((i * i) as f32) / (2. * sigma * sigma)).exp() / ((2. * PI).sqrt() * sigma);
    let weights: Vec<f32> = (-radius..=radius).map(weight).collect();
    let sum: f32 = weights.iter().sum();
    weights.iter().map(|w| w / sum).collect()
}

const TAPS: usize = 4;

#[inline(always)]
fn add<const C: usize, const N: usize, const FIRST: bool>(sums: &mut [[f32; C]], rows: [&[[f32; C]]; N], weights: [f32; N]) {
    let sums = sums.as_flattened_mut();
    let rows = rows.map(|row| &row.as_flattened()[..sums.len()]);
    for (i, sum) in sums.iter_mut().enumerate() {
        let mut total = if FIRST { 0. } else { *sum };
        for (row, weight) in rows.iter().zip(weights) {
            total += row[i] * weight;
        }
        *sum = total;
    }
}

fn weigh<'a, const C: usize>(sums: &mut [[f32; C]], kernel: &[f32], row: impl Fn(usize) -> &'a [[f32; C]]) {
    if kernel.is_empty() {
        sums.fill([0.; C]);
    }
    let (most, rest) = kernel.as_chunks::<TAPS>();
    let (twos, ones) = rest.as_chunks::<2>();
    let done = weigh_blocks(sums, 0, most, &row);
    let done = weigh_blocks(sums, done, twos, &row);
    weigh_blocks(sums, done, ones.as_chunks::<1>().0, &row);
}

fn weigh_blocks<'a, const C: usize, const N: usize>(sums: &mut [[f32; C]], mut done: usize, blocks: &[[f32; N]], row: &impl Fn(usize) -> &'a [[f32; C]]) -> usize {
    for weights in blocks {
        let rows = from_fn(|i| row(done + i));
        if done == 0 { add::<C, N, true>(sums, rows, *weights) } else { add::<C, N, false>(sums, rows, *weights) }
        done += N;
    }
    done
}

fn smooth_rows<const C: usize>(cells: &mut [[f32; C]], width: usize, lit: Range<usize>, kernel: &[f32]) {
    let radius = kernel.len() / 2;
    let reached = lit.start.saturating_sub(radius)..(lit.end + radius).min(width);
    let mut padded = vec![[0.; C]; width + 2 * radius];
    for cells in cells.chunks_exact_mut(width) {
        padded[radius..][lit.clone()].copy_from_slice(&cells[lit.clone()]);
        weigh(&mut cells[reached.clone()], kernel, |i| &padded[reached.start + i..]);
    }
}

fn smooth_columns<const C: usize>(cells: &[[f32; C]], width: usize, lit: Range<usize>, kernel: &[f32], mut done: impl FnMut(&[[f32; C]])) {
    let radius = kernel.len() / 2;
    let mut sums = vec![[0.; C]; width];
    for y in 0..cells.len() / width {
        let near = (lit.start + radius).saturating_sub(y).min(kernel.len());
        let far = (lit.end + radius).saturating_sub(y).clamp(near, kernel.len());
        weigh(&mut sums, &kernel[near..far], |i| &cells[(y + near + i - radius) * width..][..width]);
        done(&sums);
    }
}

struct Taps {
    first: usize,
    weights: Vec<f32>,
}

fn taps(cells: usize, step: f32, scale: f32, span: impl Fn(usize) -> Option<(f32, f32, f32)>) -> Vec<Taps> {
    let kernel = kernel(1. / step);
    let radius = kernel.len() / 2;
    let touched: Vec<_> = (0..cells + 2 * radius).map(|cell| {
        let (low, high, _) = cell.checked_sub(radius).filter(|cell| *cell < cells).and_then(&span)?;
        let first = low as usize;
        Some((first, [first, first + 1].map(|pixel| overlap(low, high, pixel) / (step * scale))))
    }).collect();
    touched.windows(kernel.len()).map(|near| {
        let mut lit = near.iter().flatten().map(|(first, _)| *first);
        let first = lit.next().unwrap_or(0);
        let mut weights = vec![0.; lit.next_back().unwrap_or(first) + 2 - first];
        for (share, touched) in kernel.iter().zip(near) {
            if let Some((pixel, parts)) = touched {
                for (weight, part) in weights[pixel - first..].iter_mut().zip(parts) {
                    *weight += share * part;
                }
            }
        }
        while weights.last() == Some(&0.) {
            weights.pop();
        }
        Taps { first, weights }
    }).collect()
}

struct Gather<const C: usize> {
    spans: Vec<(usize, usize)>,
    weights: Vec<[f32; C]>,
    most: usize,
    lights: Vec<[f32; C]>,
}

impl<const C: usize> Gather<C> {
    fn new(across: &[Taps], columns: usize) -> Self {
        let most = across.iter().map(|taps| taps.weights.len()).max().unwrap_or(0);
        let spans: Vec<_> = across.iter().map(|taps| {
            let count = if most <= 4 { most } else { taps.weights.len() };
            (taps.first.min(columns.saturating_sub(count)), count)
        }).collect();
        let weights = across.iter().zip(&spans).flat_map(|(taps, (first, count))| (0..*count).map(move |i| {
            let known = (first + i).checked_sub(taps.first).and_then(|i| taps.weights.get(i));
            [known.copied().unwrap_or(0.); C]
        })).collect();
        Self { spans, weights, most, lights: vec![[0.; C]; columns] }
    }

    fn row(&mut self, row: &[[u8; 4]], premultiplied: bool, line: &mut [[f32; C]]) {
        if premultiplied {
            for (light, pixel) in self.lights.iter_mut().zip(row) {
                *light = from_fn(|i| f32::from(pixel[i + 4 - C]));
            }
        } else {
            for (light, pixel) in self.lights.iter_mut().zip(row) {
                let [r, g, b, a] = pixel.map(f32::from);
                let scale = a / 255.;
                let channels = [r * scale, g * scale, b * scale, a];
                *light = from_fn(|i| channels[i + 4 - C]);
            }
        }
        match self.most {
            0 => line.fill([0.; C]),
            1 => self.sum_few::<1>(line),
            2 => self.sum_few::<2>(line),
            3 => self.sum_few::<3>(line),
            4 => self.sum_few::<4>(line),
            _ => self.sum(line),
        }
    }

    fn sum_few<const N: usize>(&self, line: &mut [[f32; C]]) {
        for (((first, _), weights), cell) in self.spans.iter().zip(self.weights.as_chunks::<N>().0).zip(line) {
            let Some(pixels) = self.lights[*first..].first_chunk::<N>() else { continue };
            let mut sums = [0.; C];
            for i in 0..N {
                sums = from_fn(|c| sums[c] + pixels[i][c] * weights[i][c]);
            }
            *cell = sums;
        }
    }

    fn sum(&self, line: &mut [[f32; C]]) {
        let mut rest = self.weights.as_slice();
        for ((first, count), cell) in self.spans.iter().zip(line) {
            let (weights, after) = rest.split_at(*count);
            rest = after;
            let (pixels, last) = self.lights[*first..][..*count].as_chunks::<4>();
            let (blocks, left) = weights.as_chunks::<4>();
            let mut sums = [0.; C];
            for (pixels, weights) in pixels.iter().zip(blocks) {
                for i in 0..4 {
                    sums = from_fn(|c| sums[c] + pixels[i][c] * weights[i][c]);
                }
            }
            for (pixel, weight) in last.iter().zip(left) {
                sums = from_fn(|c| sums[c] + pixel[c] * weight[c]);
            }
            *cell = sums;
        }
    }
}

fn enlarge<const C: usize>(source: &[[u8; 4]], columns: usize, premultiplied: bool, across: &[Taps], down: &[Taps], pixels: &mut [[u8; C]]) {
    let width = across.len();
    let top = down.iter().find(|taps| !taps.weights.is_empty()).map_or(0, |taps| taps.first);
    let bottom = down.iter().map(|taps| taps.first + taps.weights.len()).max().unwrap_or(0);
    let mut lines = vec![[0.; C]; bottom * width];
    let mut gather = Gather::new(across, columns);
    let mut prev_src: Option<&[[u8; 4]]> = None;
    for (y, row) in source.chunks_exact(columns).enumerate().take(bottom).skip(top) {
        if prev_src == Some(row) && y > top {
            let (before, after) = lines.split_at_mut(y * width);
            after[..width].copy_from_slice(&before[(y - 1) * width..y * width]);
        } else {
            gather.row(row, premultiplied, &mut lines[y * width..(y + 1) * width]);
            prev_src = Some(row);
        }
    }
    let mut sums = vec![[0.; C]; width];
    for (taps, pixels) in down.iter().zip(pixels.chunks_exact_mut(width)) {
        weigh(&mut sums, &taps.weights, |i| &lines[(taps.first + i) * width..][..width]);
        round(&sums, pixels);
    }
}

fn nearest(v: f32) -> u8 {
    let whole = v + WHOLE;
    (whole.to_bits() + u32::from(v - (whole - WHOLE) >= 0.5)) as u8
}

fn round<const C: usize>(cells: &[[f32; C]], pixels: &mut [[u8; C]]) {
    for (cell, pixel) in cells.iter().zip(pixels) {
        let alpha = cell[C - 1].min(255.);
        *pixel = cell.map(|v| nearest(v.min(alpha)));
    }
}

pub fn blur(source: &[[u8; 4]], size: (u32, u32), premultiplied: bool, shape: Shape) -> Option<Blurred> {
    blur_last::<4>(source, size, premultiplied, shape)
}

pub fn blur_last<const C: usize>(source: &[[u8; 4]], size: (u32, u32), premultiplied: bool, shape: Shape) -> Option<Blurred> {
    let Shape { frame: [w, h], picture: [px, py, pw, ph], cells } = shape;
    let (columns, rows) = (size.0 as usize, size.1 as usize);
    if columns == 0 || rows == 0 || source.len() < columns * rows {
        return None;
    }
    let reach = REACH;
    let cell = (1. / cells).max((w.max(h) + 2. * reach) / MAX_CELLS);
    let grid = |length: f32| {
        let span = length + 2. * reach;
        let count = span / cell;
        if (span - count.round() * cell).abs() <= 0.5 / UNITS_PER_SIGMA {
            (count.round() as usize, cell)
        } else {
            (count.ceil() as usize, span / count.ceil())
        }
    };
    let [(width, step_x), (height, step_y)] = [w, h].map(grid);
    let (scale_x, scale_y) = (columns as f32 / pw, rows as f32 / ph);
    let span = |index: usize, step: f32, limit: f32, start: f32, length: f32, scale: f32, count: usize| {
        let low = (index as f32 * step - reach).max(0.).max(start);
        let high = ((index as f32 + 1.) * step - reach).min(limit).min(start + length);
        (high > low).then(|| {
            let (low, high) = ((low - start) * scale, ((high - start) * scale).min(count as f32));
            (low, high, (high - low) / (step * scale))
        })
    };
    let mut pixels = vec![0; width * height * C];
    let targets = pixels.as_chunks_mut::<C>().0;
    if step_x * scale_x < 1. && step_y * scale_y < 1. {
        let across = taps(width, step_x, scale_x, |x| span(x, step_x, w, px, pw, scale_x, columns));
        let down = taps(height, step_y, scale_y, |y| span(y, step_y, h, py, ph, scale_y, rows));
        enlarge(source, columns, premultiplied, &across, &down, targets);
        return Some(Blurred { width: width as u32, height: height as u32, pixels });
    }
    let share = |low: f32, high: f32, part: f32, count: usize| {
        let near = low as usize..(high.ceil() as usize).min(count);
        let total: f32 = near.clone().map(|i| overlap(low, high, i)).sum();
        near.filter(move |_| total > 0.).map(move |i| (i, overlap(low, high, i) * part / total))
    };
    let across: Vec<_> = (0..width).map(|x| {
        let Some((left, right, part)) = span(x, step_x, w, px, pw, scale_x, columns) else { return Taps { first: 0, weights: Vec::new() } };
        Taps { first: left as usize, weights: share(left, right, part, columns).map(|(_, weight)| weight).collect() }
    }).collect();
    let shown = |taps: &Taps| !taps.weights.is_empty();
    let lit = across.iter().position(shown).unwrap_or(0)..across.iter().rposition(shown).map_or(0, |last| last + 1);
    let mut cells = vec![[0.; C]; width * height];
    let mut lines = 0..0;
    let mut row_cells = vec![[0.; C]; width];
    let mut gather = Gather::new(&across, columns);
    let mut known = None;
    for y in 0..height {
        let Some((top, bottom, part)) = span(y, step_y, h, py, ph, scale_y, rows) else { continue };
        lines = if lines.is_empty() { y } else { lines.start }..y + 1;
        for (row, weight) in share(top, bottom, part, rows) {
            if known != Some(row) {
                gather.row(&source[row * columns..][..columns], premultiplied, &mut row_cells);
                known = Some(row);
            }
            add::<C, 1, false>(&mut cells[y * width..][lit.clone()], [&row_cells[lit.clone()]], [weight]);
        }
    }
    smooth_rows(&mut cells[lines.start * width..lines.end * width], width, lit, &kernel(1. / step_x));
    let mut targets = targets.chunks_exact_mut(width);
    smooth_columns(&cells, width, lines, &kernel(1. / step_y), |row| {
        if let Some(pixels) = targets.next() {
            round(row, pixels);
        }
    });
    Some(Blurred { width: width as u32, height: height as u32, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(b: &Blurred, x: f32, y: f32, sigma: f32) -> [u8; 4] {
        let reach = REACH * sigma;
        let across = |v: f32, count: u32| (((v + reach) / (100. + 2. * reach) * count as f32) as u32).min(count - 1);
        let i = (across(y, b.height) * b.width + across(x, b.width)) as usize * 4;
        [b.pixels[i], b.pixels[i + 1], b.pixels[i + 2], b.pixels[i + 3]]
    }

    #[test]
    fn rounding_the_bounds_preserves_a_whole_pixel_blur_grid() {
        for width in 27..=32 {
            let mut shape = Shape::new([width as f32, 30.], [0., 0., width as f32, 30.], 3.).unwrap();
            shape.cells = 3.;
            let source = vec![[255; 4]; width as usize * 30];
            let image = blur_last::<1>(&source, (width, 30), true, shape).unwrap();
            assert_eq!((image.width, image.height), (width + 18, 48));
            let middle = (image.height / 2 * image.width) as usize;
            assert_eq!(image.pixels[middle + 17], 255);
            assert!(image.pixels[middle + 16] < 255);
        }
    }

    #[test]
    fn a_flat_picture_keeps_its_color_and_fades_at_the_edge() {
        let source = vec![[200, 100, 50, 255]; 64];
        let shape = Shape::new([100., 100.], [0., 0., 100., 100.], 10.).unwrap();
        let b = blur(&source, (8, 8), false, shape).unwrap();
        assert_eq!(at(&b, 50., 50., 10.), [200, 100, 50, 255]);
        let edge = at(&b, 0.1, 50., 10.)[3];
        assert!((110..=145).contains(&edge), "{edge}");
        assert!(at(&b, -28., 50., 10.)[3] < 4);
        assert!(at(&b, 20., 50., 10.)[3] > 245);
    }

    #[test]
    fn whole_rows_add_up_like_single_cells() {
        let cell = |i: usize| [i * 37 % 256, i * 91 % 211, i * 53 % 199, i * 17 % 256].map(|v| v as f32 / 1.7);
        for (width, height, sigma, lit, lines) in [(40, 23, 4., 0..40, 0..23), (7, 5, 4., 2..6, 1..4), (1, 9, 1.3, 0..1, 8..9), (30, 1, 2.6, 20..30, 0..1), (50, 9, 4., 0..3, 0..2), (3, 30, 1.3, 1..3, 4..6), (9, 9, 4., 0..0, 0..0)] {
            let filled = |i: usize| lit.contains(&(i % width)) && lines.contains(&(i / width));
            let cells: Vec<_> = (0..width * height).map(|i| if filled(i) { cell(i) } else { [0.; 4] }).collect();
            let kernel = kernel(sigma);
            let radius = kernel.len() / 2;
            let sum = |x: usize, y: usize, across: bool| {
                kernel.iter().enumerate().fold([0.; 4], |sum: [f32; 4], (i, weight)| {
                    let (sx, sy) = if across { ((x + i).checked_sub(radius), Some(y)) } else { (Some(x), (y + i).checked_sub(radius)) };
                    let Some((sx, sy)) = sx.zip(sy).filter(|(sx, sy)| *sx < width && *sy < height) else { return sum };
                    from_fn(|c| sum[c] + cells[sy * width + sx][c] * weight)
                })
            };
            let all = |across: bool| (0..width * height).map(|i| sum(i % width, i / width, across)).collect::<Vec<_>>();
            let (mut across, mut down) = (cells.clone(), Vec::new());
            smooth_rows(&mut across, width, lit.clone(), &kernel);
            smooth_columns(&cells, width, lines.clone(), &kernel, |row| down.extend_from_slice(row));
            assert_eq!(across, all(true));
            assert_eq!(down, all(false));
        }
    }

    #[test]
    fn a_row_adds_up_like_pixel_after_pixel() {
        let row: Vec<_> = (0..23).map(|i| [i * 37 % 256, i * 91 % 211, i * 53 % 199, i * 17 % 256].map(|v| v as u8)).collect();
        for most in 0..=14 {
            let across: Vec<_> = (0..=23 - most).map(|first| Taps { first, weights: (0..most - first % (most / 2 + 1)).map(|i| 0.3 / (first + i + 1) as f32).collect() }).collect();
            for premultiplied in [true, false] {
                let mut line = vec![[7.; 4]; across.len()];
                Gather::new(&across, row.len()).row(&row, premultiplied, &mut line);
                for (taps, cell) in across.iter().zip(line) {
                    let expected = row[taps.first..].iter().zip(&taps.weights).fold([0.; 4], |sum: [f32; 4], (pixel, weight)| {
                        let alpha = f32::from(pixel[3]);
                        let scale = if premultiplied { 1. } else { alpha / 255. };
                        from_fn(|c| sum[c] + if c == 3 { alpha } else { f32::from(pixel[c]) * scale } * weight)
                    });
                    assert_eq!(cell, expected, "{most} {} {premultiplied}", taps.first);
                }
            }
        }
    }

    #[test]
    fn a_cell_with_many_pixels_leaves_the_others_short() {
        let across = [0, 90, 3, 0, 1].map(|count| Taps { first: 100 - count, weights: vec![0.5; count] });
        let gather = Gather::<4>::new(&across, 100);
        assert_eq!(gather.weights.len(), 94);
        assert_eq!(gather.spans.iter().map(|(_, count)| *count).collect::<Vec<_>>(), [0, 90, 3, 0, 1]);
    }

    fn weighed(source: &[[u8; 4]], size: (usize, usize), premultiplied: bool, shape: Shape, width: usize, height: usize) -> Vec<f64> {
        let reach = f64::from(REACH);
        let axis = |cells: usize, frame: f32, start: f32, length: f32, count: usize| {
            let (frame, start, length) = (f64::from(frame), f64::from(start), f64::from(length));
            let step = (frame + 2. * reach) / cells as f64;
            let sigma = 1. / step;
            let radius = (sigma * reach).ceil() as i32;
            let bell: Vec<f64> = (-radius..=radius).map(|i| (-f64::from(i * i) / (2. * sigma * sigma)).exp()).collect();
            let all: f64 = bell.iter().sum();
            let area = |cell: i32, pixel: usize| {
                let (low, high) = (f64::from(cell) * step - reach, f64::from(cell + 1) * step - reach);
                let (from, to) = (start + length * pixel as f64 / count as f64, start + length * (pixel + 1) as f64 / count as f64);
                (high.min(to).min(frame) - low.max(from).max(0.)).max(0.) / step
            };
            let near = |cell: i32| (0..cells as i32).contains(&cell);
            (0..cells as i32).map(|cell| (0..count).map(|pixel| {
                (-radius..=radius).zip(&bell).filter(|(i, _)| near(cell + i)).map(|(i, bell)| bell / all * area(cell + i, pixel)).sum()
            }).collect()).collect::<Vec<Vec<f64>>>()
        };
        let (across, down) = (axis(width, shape.frame[0], shape.picture[0], shape.picture[2], size.0), axis(height, shape.frame[1], shape.picture[1], shape.picture[3], size.1));
        (0..width * height * 4).map(|i| {
            let (x, y, channel) = (i / 4 % width, i / 4 / width, i % 4);
            source.iter().enumerate().map(|(pixel, color)| {
                let alpha = if premultiplied || channel == 3 { 1. } else { f64::from(color[3]) / 255. };
                f64::from(color[channel]) * alpha * across[x][pixel % size.0] * down[y][pixel / size.0]
            }).sum()
        }).collect()
    }

    #[test]
    fn every_pixel_counts_by_the_area_it_covers() {
        let source: Vec<_> = (0..9 * 7_u32).map(|i| {
            let alpha = if i % 5 == 0 { i * 4 } else { 255 };
            [i * 37 % 256, i * 91 % 211, i * 53 % 199].map(|v| v * alpha / 255).into_iter().chain([alpha]).map(|v| v as u8).collect::<Vec<_>>().try_into().unwrap()
        }).collect();
        for (frame, picture, sigma) in [([60., 40.], [0., 0., 60., 40.], 12.), ([30., 50.], [-8., -3., 47., 61.], 7.), ([40., 30.], [6., 9., 20., 11.], 9.), ([50., 50.], [30., -20., 90., 40.], 20.)] {
            let shape = Shape::new(frame, picture, sigma).unwrap();
            for premultiplied in [true, false] {
                let b = blur(&source, (9, 7), premultiplied, shape).unwrap();
                let expected = weighed(&source, (9, 7), premultiplied, shape, b.width as usize, b.height as usize);
                assert!(b.pixels.iter().any(|v| *v > 10));
                for (made, expected) in b.pixels.iter().zip(expected) {
                    assert!((f64::from(*made) - expected).abs() < 0.6, "{made} {expected} {frame:?} {picture:?}");
                }
            }
        }
    }

    #[test]
    fn halves_are_rounded_up() {
        for v in [0., 0.25, 0.499_999_97, 0.5, 0.75, 1.499_999_9, 1.5, 126.5, 127.499_99, 254.5, 255., 255.000_02] {
            assert_eq!(f32::from(nearest(v)), v.round(), "{v}");
        }
    }

    #[test]
    fn repeating_pixels_does_not_change_the_blur() {
        let (width, height) = (24, 17);
        let source: Vec<_> = (0..width * height).map(|i| [i * 37 % 256, i * 91 % 211, i * 53 % 199, i * 17 % 256].map(|v| v as u8)).collect();
        for (across, down) in [(9, 9), (9, 1), (1, 9)] {
            let repeated: Vec<_> = (0..width * across * height * down).map(|i| source[i / (width * across) / down * width + i % (width * across) / across]).collect();
            for picture in [[0., 0., 60., 40.], [-31., -13., 90., 70.], [12., 9., 30., 20.], [-80., 5., 81., 20.], [70., 0., 60., 40.]] {
                for (sigma, premultiplied) in [(1.3, true), (2., false), (3.1, true)] {
                    let shape = Shape::new([60., 40.], picture, sigma).unwrap();
                    let b = blur(&source, (width as u32, height as u32), premultiplied, shape).unwrap();
                    let same = blur(&repeated, ((width * across) as u32, (height * down) as u32), premultiplied, shape).unwrap();
                    assert_eq!((b.width, b.height), (same.width, same.height));
                    for (pixel, same) in b.pixels.as_chunks::<4>().0.iter().zip(same.pixels.as_chunks::<4>().0) {
                        assert!(pixel.iter().zip(same).all(|(a, b)| a.abs_diff(*b) <= 1), "{picture:?} {sigma} {pixel:?} {same:?}");
                        assert!(pixel.iter().all(|channel| *channel <= pixel[3]), "{pixel:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_last_channel_alone_blurs_like_the_alpha_of_all_four() {
        let source: Vec<_> = (0..24 * 17).map(|i| [i * 37 % 256, i * 91 % 211, i * 53 % 199, i * 17 % 256].map(|v| v as u8)).collect();
        for (frame, picture, sigma) in [([60., 40.], [0., 0., 60., 40.], 12.), ([30., 50.], [-8., -3., 47., 61.], 7.), ([60., 40.], [12., 9., 30., 20.], 1.3)] {
            let shape = Shape::new(frame, picture, sigma).unwrap();
            for premultiplied in [true, false] {
                let all = blur(&source, (24, 17), premultiplied, shape).unwrap();
                let alone = blur_last::<1>(&source, (24, 17), premultiplied, shape).unwrap();
                assert_eq!((all.width, all.height), (alone.width, alone.height));
                assert!(all.pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).eq(alone.pixels));
            }
        }
    }

    #[test]
    fn small_cells_take_few_pixels_with_the_weights_of_all_cells_around() {
        let span = |cell: usize| (20..180).contains(&cell).then(|| ((cell - 20) as f32 * 0.2, (cell - 19) as f32 * 0.2, 1.));
        let (kernel, all) = (kernel(4.), taps(200, 0.25, 0.8, span));
        assert_eq!((kernel.len(), all.len()), (25, 200));
        for (cell, taps) in all.iter().enumerate() {
            assert!(taps.weights.len() <= 6, "{cell}");
            for pixel in 0..32 {
                let near = kernel.iter().enumerate().filter_map(|(i, weight)| Some((span((cell + i).checked_sub(12)?)?, weight)));
                let expected: f32 = near.map(|((low, high, _), weight)| weight * overlap(low, high, pixel) / 0.2).sum();
                let weight = pixel.checked_sub(taps.first).and_then(|i| taps.weights.get(i)).unwrap_or(&0.);
                assert!((weight - expected).abs() < 1e-6, "{cell} {pixel}");
            }
        }
    }

    #[test]
    fn two_halves_meet_softly_and_the_crop_is_kept() {
        let source: Vec<_> = (0..256).map(|i| if i % 16 < 8 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let whole = Shape::new([100., 100.], [0., 0., 100., 100.], 5.).unwrap();
        let b = blur(&source, (16, 16), false, whole).unwrap();
        let middle = at(&b, 50., 50., 5.);
        assert!((100..=155).contains(&middle[0]) && (100..=155).contains(&middle[2]), "{middle:?}");
        assert_eq!(at(&b, 25., 50., 5.), [255, 0, 0, 255]);
        let cropped = blur(&source, (16, 16), false, Shape::new([100., 100.], [-200., -100., 300., 300.], 5.).unwrap()).unwrap();
        assert_eq!(at(&cropped, 50., 50., 5.), [0, 0, 255, 255]);
    }

    #[test]
    fn clear_pixels_do_not_darken_their_neighbors() {
        let source: Vec<_> = (0..256).map(|i| if i % 16 < 8 { [255, 255, 255, 255] } else { [0, 0, 0, 0] }).collect();
        let b = blur(&source, (16, 16), false, Shape::new([100., 100.], [0., 0., 100., 100.], 5.).unwrap()).unwrap();
        for pixel in b.pixels.as_chunks::<4>().0 {
            assert!(pixel[0].abs_diff(pixel[3]) <= 1, "{pixel:?}");
        }
    }

    #[test]
    fn the_result_stays_small_and_bad_shapes_are_refused() {
        let source = vec![[1, 2, 3, 255]; 4];
        let shape = Shape::new([900., 40.], [0., 0., 900., 40.], 1.).unwrap();
        let b = blur(&source, (2, 2), false, shape).unwrap();
        assert!(b.width <= 513 && b.height <= 513);
        assert!(blur(&source, (3, 2), false, shape).is_none());
        for (frame, sigma) in [([90., 40.], 0.), ([90., 40.], f32::NAN), ([0., 5.], 1.), ([f32::INFINITY, 5.], 1.), ([9000., 5.], 1.)] {
            assert_eq!(Shape::new(frame, [0., 0., 90., 40.], sigma), None);
        }
    }

    #[test]
    fn a_scaled_view_asks_for_the_same_blur() {
        let shape = Shape::new([380., 380.], [-10., 0., 400., 380.], 44.);
        for scale in [0.5, 1.03, 2., 2.7] {
            assert_eq!(Shape::new([380. * scale; 2], [-10. * scale, 0., 400. * scale, 380. * scale], 44. * scale), shape);
        }
    }

    #[test]
    fn unscaled_images_keep_only_the_requested_pixels() {
        let source = [[255, 100, 0, 128], [3, 5, 7, 0], [1, 2, 3, 4]];
        assert_eq!(reduce(&source, (2, 1), true), (2, 1, vec![255, 100, 0, 128, 3, 5, 7, 0]));
        assert_eq!(reduce(&source, (2, 1), false), (2, 1, vec![128, 50, 0, 128, 0, 0, 0, 0]));
    }

    #[test]
    fn odd_dimensions_keep_the_last_block_and_alpha_rounding() {
        let source: Vec<_> = (0..513 * 2).map(|i| {
            if i % 513 == 512 { [0, 0, 0, 0] } else if i < 513 { [100, 0, 50, 128] } else { [0, 50, 60, 64] }
        }).collect();
        for (premultiplied, interior, edge) in [(true, [50, 25, 55, 96], [25, 13, 28, 48]), (false, [25, 7, 20, 96], [13, 3, 10, 48])] {
            let (width, height, result) = reduce(&source, (513, 2), premultiplied);
            assert_eq!((width, height, result.len()), (512, 1, 512 * 4));
            assert!(result[..511 * 4].as_chunks::<4>().0.iter().all(|pixel| *pixel == interior));
            assert_eq!(result[511 * 4..], edge);
        }
    }

    #[test]
    fn cells_are_the_rounded_means_of_their_pixels() {
        let mut seed = 5_u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 8) % below
        };
        for (width, height, most) in [(700, 3, 512), (33, 47, 8), (5, 41, 7), (3, 1100, 2), (640, 2, 1), (64, 64, 64)] {
            let mut source = Vec::new();
            for y in 0..height {
                source.extend((0..width).map(|_| {
                    let [red, green, blue, alpha] = [(); 4].map(|()| random(256) as u8);
                    [red, green, blue, if y % 3 == 0 { 255 } else { alpha }]
                }));
            }
            for premultiplied in [true, false] {
                let (columns, rows, pixels) = reduce_to(most, &source, (width, height), premultiplied);
                let edge = |at: u32, count: u32, side: u32| (at * side / count) as usize;
                for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                    let (x, y) = (at as u32 % columns, at as u32 / columns);
                    let across = edge(x, columns, width)..edge(x + 1, columns, width);
                    let down = edge(y, rows, height)..edge(y + 1, rows, height);
                    let count = (across.len() * down.len()) as u32;
                    let covered = || down.clone().flat_map(|y| &source[y * width as usize..][across.clone()]);
                    let mean = |channel: usize| {
                        let share = |pixel: &[u8; 4]| match (premultiplied, channel) {
                            (false, 0..3) => (u32::from(pixel[channel]) * u32::from(pixel[3]) + 127) / 255,
                            _ => u32::from(pixel[channel]),
                        };
                        ((covered().map(share).sum::<u32>() + count / 2) / count) as u8
                    };
                    assert_eq!(*pixel, from_fn(mean), "{width}x{height} to {most} at {x} {y}, {premultiplied}");
                }
            }
        }
    }

    #[test]
    fn a_picture_without_pixels_is_reduced_to_nothing() {
        for size in [(0, 3), (3, 0), (0, 0)] {
            let (width, height, pixels) = reduce(&[], size, false);
            assert_eq!((width, height), (size.0.max(1), size.1.max(1)));
            assert_eq!(pixels, vec![0; (width * height * 4) as usize]);
        }
    }

    #[test]
    fn requested_reduction_limit_controls_both_paths() {
        let source = [[255, 0, 0, 128], [0, 200, 0, 128], [0, 0, 100, 255], [0, 0, 0, 0]];
        assert_eq!(reduce_to(2, &source, (2, 2), true), (2, 2, source.as_flattened().to_vec()));
        assert_eq!(reduce_to(1, &source, (2, 2), true), (1, 1, vec![64, 50, 25, 128]));
        assert_eq!(reduce_to(1, &source, (2, 2), false), (1, 1, vec![32, 25, 25, 128]));
    }

    #[test]
    fn reciprocal_rounded_mean_is_exact_for_all_small_counts() {
        for count in 1..4096_u32 {
            let mul = recip(count);
            let max_total = count * 255;
            for total in [0, 1, count / 2, count / 2 + 1, count, max_total / 2, max_total - 1, max_total] {
                let expected = ((total + count / 2) / count) as u8;
                assert_eq!(rounded_mean(total, count, mul), expected, "count={count} total={total}");
            }
        }
        assert_eq!(recip(4096), 0);
        assert_eq!(rounded_mean(4096 * 127 + 2048, 4096, recip(4096)), 128);
    }

    #[test]
    fn reduce_handles_mixed_alpha_rows_and_max_stacked_boundary() {
        let mut seed = 17_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as u8
        };
        let (width, height, most) = (17_u32, 600_u32, 2_u32);
        let source: Vec<[u8; 4]> = (0..height)
            .flat_map(|y| {
                let opaque = y % 3 != 1;
                (0..width).map(|_| [random(), random(), random(), if opaque { 255 } else { random() }]).collect::<Vec<_>>()
            })
            .collect();
        for premultiplied in [true, false] {
            let (columns, rows, pixels) = reduce_to(most, &source, (width, height), premultiplied);
            let edge = |at: u32, count: u32, side: u32| (u64::from(at) * u64::from(side) / u64::from(count)) as usize;
            for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (at as u32 % columns, at as u32 / columns);
                let across = edge(x, columns, width)..edge(x + 1, columns, width);
                let down = edge(y, rows, height)..edge(y + 1, rows, height);
                let count = (across.len() * down.len()) as u32;
                let mean = |channel: usize| {
                    let sum: u32 = down
                        .clone()
                        .flat_map(|row| &source[row * width as usize..][across.clone()])
                        .map(|p| match (premultiplied, channel) {
                            (false, 0..3) => (u32::from(p[channel]) * u32::from(p[3]) + 127) / 255,
                            _ => u32::from(p[channel]),
                        })
                        .sum();
                    ((sum + count / 2) / count) as u8
                };
                assert_eq!(*pixel, from_fn(mean), "pre={premultiplied} x={x} y={y}");
            }
        }
    }

    #[test]
    fn a_large_picture_is_reduced_evenly() {
        let source: Vec<_> = (0..1500 * 700).map(|i| if i % 1500 < 750 { [200, 0, 0, 200] } else { [0, 0, 100, 255] }).collect();
        let (width, height, pixels) = reduce(&source, (1500, 700), true);
        assert_eq!((width, height, pixels.len()), (512, 238, 512 * 238 * 4));
        assert_eq!(pixels[..4], [200, 0, 0, 200]);
        assert_eq!(pixels[511 * 4..512 * 4], [0, 0, 100, 255]);
        assert_eq!(reduce(&source[..6], (3, 2), true).2, source[..6].as_flattened());
        assert_eq!(reduce(&[[255, 100, 0, 128]], (1, 1), false).2, [128, 50, 0, 128]);
    }

    #[test]
    fn identical_middle_rows_in_enlarge_stay_uniform() {
        let mut source = vec![[0u8, 0, 0, 200]; 64 * 40];
        for x in 0..64 {
            source[x] = [0, 0, 0, 80];
            source[39 * 64 + x] = [0, 0, 0, 80];
        }
        let shape = Shape::new([64., 40.], [0., 0., 64., 40.], 3.).unwrap();
        let blurred = blur_last::<1>(&source, (64, 40), true, shape).unwrap();
        let mid = blurred.height as usize / 2;
        let w = blurred.width as usize;
        assert_eq!(&blurred.pixels[mid * w..(mid + 1) * w], &blurred.pixels[(mid + 1) * w..(mid + 2) * w]);
    }
}
