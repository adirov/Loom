use crate::blocks::{LANES, padded};
use crate::strips::{share, workers};

const PIECE: usize = 64;
const LARGEST_FLOAT_KERNEL: usize = 8191;

type Pixel = [u8; 4];
type Lanes = [Pixel; LANES];

pub fn box_blur(pixels: &mut [u8], width: usize, height: usize, bytes_per_row: usize, kernel: usize, passes: usize) {
    let Some(row) = width.checked_mul(4) else { return };
    let Some(bytes) = height.checked_mul(bytes_per_row) else { return };
    if row == 0
        || height == 0
        || bytes_per_row < row
        || kernel < 3
        || kernel > u32::MAX as usize
        || pixels.len() < bytes
    {
        return;
    }
    if bytes_per_row == row {
        return blur_packed(pixels[..bytes].as_chunks_mut().0, width, kernel | 1, passes);
    }
    let mut packed = Vec::with_capacity(width * height);
    for line in pixels[..bytes].chunks_exact(bytes_per_row) {
        packed.extend_from_slice(line[..row].as_chunks::<4>().0);
    }
    blur_packed(&mut packed, width, kernel | 1, passes);
    for (line, blurred) in pixels[..bytes].chunks_exact_mut(bytes_per_row).zip(packed.chunks_exact(width)) {
        line[..row].copy_from_slice(blurred.as_flattened());
    }
}

fn blur_packed(pixels: &mut [Pixel], width: usize, kernel: usize, passes: usize) {
    if let Some(mean) = Short::new(kernel) {
        blur(pixels, width, kernel / 2, passes, mean);
    } else if kernel <= LARGEST_FLOAT_KERNEL {
        blur(pixels, width, kernel / 2, passes, Float { inverse: 1.0 / kernel as f32 });
    } else {
        blur(pixels, width, kernel / 2, passes, Wide { kernel: kernel as u64 });
    }
}

trait Mean: Copy + Sync {
    type Sum: Copy + Default;
    fn add(sum: Self::Sum, value: u8, count: usize) -> Self::Sum;
    fn slide(sum: Self::Sum, entering: u8, leaving: u8) -> Self::Sum;
    fn mean(self, sum: Self::Sum) -> u8;
}

#[derive(Clone, Copy)]
struct Short {
    half: u16,
    factor: u16,
    shift: u32,
}

impl Short {
    fn new(kernel: usize) -> Option<Self> {
        let shift = kernel.ilog2().min(16);
        let factor = (1usize << (16 + shift)).div_ceil(kernel);
        let is_exact = |quotient: usize| {
            let first = quotient * kernel;
            let mean = |sum: usize| (sum * factor) >> (16 + shift);
            mean(first) == quotient && mean(first + kernel - 1) == quotient
        };
        let half = kernel / 2;
        let fits = 255 * kernel + half <= usize::from(u16::MAX) && factor <= usize::from(u16::MAX);
        (fits && (0..256).all(is_exact)).then_some(Self { half: half as u16, factor: factor as u16, shift })
    }
}

impl Mean for Short {
    type Sum = u16;

    #[inline(always)]
    fn add(sum: u16, value: u8, count: usize) -> u16 {
        sum.wrapping_add(u16::from(value).wrapping_mul(count as u16))
    }

    #[inline(always)]
    fn slide(sum: u16, entering: u8, leaving: u8) -> u16 {
        sum.wrapping_add(u16::from(entering)).wrapping_sub(u16::from(leaving))
    }

    #[inline(always)]
    fn mean(self, sum: u16) -> u8 {
        (((u32::from(sum.wrapping_add(self.half)) * u32::from(self.factor)) >> 16) as u16 >> self.shift) as u8
    }
}

#[derive(Clone, Copy)]
struct Float {
    inverse: f32,
}

impl Mean for Float {
    type Sum = i32;

    #[inline(always)]
    fn add(sum: i32, value: u8, count: usize) -> i32 {
        sum + i32::from(value) * count as i32
    }

    #[inline(always)]
    fn slide(sum: i32, entering: u8, leaving: u8) -> i32 {
        sum + i32::from(entering) - i32::from(leaving)
    }

    #[inline(always)]
    fn mean(self, sum: i32) -> u8 {
        (sum as f32 * self.inverse + 8_388_608.0).to_bits() as u8
    }
}

#[derive(Clone, Copy)]
struct Wide {
    kernel: u64,
}

impl Mean for Wide {
    type Sum = u64;

    #[inline(always)]
    fn add(sum: u64, value: u8, count: usize) -> u64 {
        sum + u64::from(value) * count as u64
    }

    #[inline(always)]
    fn slide(sum: u64, entering: u8, leaving: u8) -> u64 {
        sum + u64::from(entering) - u64::from(leaving)
    }

    #[inline(always)]
    fn mean(self, sum: u64) -> u8 {
        ((sum + self.kernel / 2) / self.kernel) as u8
    }
}

fn blur<M: Mean>(pixels: &mut [Pixel], width: usize, half: usize, passes: usize, mean: M) {
    let height = pixels.len() / width;
    let workers = workers(pixels.len(), height.div_ceil(LANES).min(height / (half + 1)));
    let count = height.div_ceil(LANES).div_ceil(workers) * LANES;
    if passes > 0 {
        share(pixels.chunks_mut(count * width), workers, |lines| across(lines, width, half, mean));
    }
    for pass in 1..=passes {
        let kept: Vec<Kept> =
            (0..height).step_by(count).map(|top| Kept::new(pixels, width, half, top, count)).collect();
        share(pixels.chunks_mut(count * width).zip(kept), workers, |(lines, kept)| {
            kept.down(lines, mean, |lines| {
                if pass < passes {
                    across(lines, width, half, mean);
                }
            });
        });
    }
}

fn across<M: Mean>(pixels: &mut [Pixel], width: usize, half: usize, mean: M) {
    let last = width - 1;
    let mut source = vec![[[0; 4]; LANES]; width];
    let mut target = [[[0; 4]; LANES]; PIECE];
    for lines in pixels.chunks_mut(LANES * width) {
        for (index, blocks) in source.chunks_mut(PIECE).enumerate() {
            for (lane, line) in lines.chunks_exact(width).enumerate() {
                blocks.iter_mut().zip(&line[index * PIECE..]).for_each(|(block, &pixel)| block[lane] = pixel);
            }
        }
        let mut sums = [[M::Sum::default(); 4]; LANES];
        let mut add = |block: &Lanes, count: usize| {
            sums.as_flattened_mut()
                .iter_mut()
                .zip(block.as_flattened())
                .for_each(|(sum, &value)| *sum = M::add(*sum, value, count));
        };
        add(&source[0], half + 1);
        source[1..=half.min(last)].iter().for_each(|block| add(block, 1));
        add(&source[last], half.saturating_sub(last));
        for left in (0..width).step_by(PIECE) {
            let piece = left..(left + PIECE).min(width);
            for (index, out) in piece.clone().zip(&mut target) {
                let entering = &source[(index + half + 1).min(last)];
                let leaving = &source[index.saturating_sub(half)];
                step(mean, &mut sums, out, entering, leaving);
            }
            for (lane, line) in lines.chunks_exact_mut(width).enumerate() {
                line[piece.clone()].iter_mut().zip(&target).for_each(|(pixel, block)| *pixel = block[lane]);
            }
        }
    }
}

#[inline(always)]
fn step<M: Mean>(mean: M, sums: &mut [[M::Sum; 4]; LANES], out: &mut Lanes, entering: &Lanes, leaving: &Lanes) {
    let (entering, leaving, mut means) = (*entering, *leaving, [[0; 4]; LANES]);
    for index in 0..LANES * 4 {
        let sum = &mut sums.as_flattened_mut()[index];
        means.as_flattened_mut()[index] = mean.mean(*sum);
        *sum = M::slide(*sum, entering.as_flattened()[index], leaving.as_flattened()[index]);
    }
    *out = means;
}

struct Kept {
    width: usize,
    height: usize,
    half: usize,
    top: usize,
    ring: Vec<Pixel>,
    after: Vec<Pixel>,
}

impl Kept {
    fn new(pixels: &[Pixel], width: usize, half: usize, top: usize, count: usize) -> Self {
        let height = pixels.len() / width;
        let bottom = (top + count).min(height);
        let mut ring = vec![[0; 4]; half.saturating_add(1).min(height) * width];
        let slots = ring.len() / width;
        for row in top.saturating_sub(half)..top {
            ring[row % slots * width..][..width].copy_from_slice(&pixels[row * width..][..width]);
        }
        let after = pixels[bottom * width..bottom.saturating_add(half + 1).min(height) * width].to_vec();
        Self { width, height, half, top, ring, after }
    }

    fn down<M: Mean>(mut self, lines: &mut [Pixel], mean: M, mut finish: impl FnMut(&mut [Pixel])) {
        let (width, half, last) = (self.width, self.half, self.height - 1);
        let (count, slots) = (lines.len() / width, self.ring.len() / width);
        let bottom = self.top + count;
        let mut sums = vec![[[M::Sum::default(); 4]; LANES]; width.div_ceil(LANES)];
        let mut add = |line: &[Pixel], count: usize| {
            let sums = sums.as_flattened_mut().as_flattened_mut().iter_mut();
            sums.zip(line.as_flattened()).for_each(|(sum, &value)| *sum = M::add(*sum, value, count));
        };
        for row in self.top.saturating_sub(half)..=(self.top + half).min(last) {
            let above = if row == 0 { half.saturating_sub(self.top) } else { 0 };
            let below = if row == last { (self.top + half).saturating_sub(last) } else { 0 };
            let line = match row {
                _ if row < self.top => &self.ring[row % slots * width..],
                _ if row < bottom => &lines[(row - self.top) * width..],
                _ => &self.after[(row - bottom) * width..],
            };
            add(&line[..width], 1 + above + below);
        }
        for index in 0..count {
            let row = self.top + index;
            let (upper, lower) = lines.split_at_mut((index + 1) * width);
            let out = &mut upper[index * width..];
            self.ring[row % slots * width..][..width].copy_from_slice(out);
            let leaving = &self.ring[row.saturating_sub(half) % slots * width..][..width];
            let next = (row + half + 1).min(last);
            let entering = match next {
                _ if next <= row => leaving,
                _ if next < bottom => &lower[(next - row - 1) * width..][..width],
                _ => &self.after[(next - bottom) * width..][..width],
            };
            let (out, rest) = out.as_chunks_mut::<LANES>();
            let (entering, last_entering) = entering.as_chunks::<LANES>();
            let (leaving, last_leaving) = leaving.as_chunks::<LANES>();
            let (blocks, last_sums) = sums.split_at_mut(out.len());
            for (((sums, out), entering), leaving) in blocks.iter_mut().zip(out).zip(entering).zip(leaving) {
                step(mean, sums, out, entering, leaving);
            }
            if let [sums] = last_sums {
                let mut out = [[0; 4]; LANES];
                step(mean, sums, &mut out, &padded(last_entering), &padded(last_leaving));
                rest.copy_from_slice(&out[..rest.len()]);
            }
            if (index + 1) % LANES == 0 || index + 1 == count {
                finish(&mut lines[index / LANES * LANES * width..(index + 1) * width]);
            }
        }
    }
}
