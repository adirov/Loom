use std::array::from_fn;
use std::f64::consts::PI;
use std::sync::OnceLock;

pub const REACH: usize = 160;
pub const FRACTION_BITS: u32 = 40;
pub const WHOLE: i64 = 1 << FRACTION_BITS;
const MASK: u64 = (1 << FRACTION_BITS) - 1;
pub const FASTEST: f64 = 16.0;
const LANES: usize = 8;
const BATCH: usize = 32;
const PHASES: usize = 128;
const WIDEST: usize = 40;
const STEPS_PER_OCTAVE: f64 = 8.0;
const NEARLY_ONE: f64 = 1.0027;
const TRANSITION: f64 = 5.4;
const FOLDING: f64 = 28_000.0 / 48_000.0;
const COUNT: usize = 33;

type Lanes = [f32; LANES];

static FILTERS: [OnceLock<Filter>; COUNT] = [const { OnceLock::new() }; COUNT];

#[derive(Clone, Copy, Debug)]
#[repr(align(64))]
struct Row {
    weights: Lanes,
    slopes: Lanes,
}

#[derive(Debug)]
pub struct Filter {
    number: usize,
    half: usize,
    phases: u64,
    rows: Box<[Row]>,
}

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    step: f64,
    stride: i64,
    filter: &'static Filter,
}

impl Pace {
    pub fn new(ratio: f64, rate: f32) -> Self {
        let ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 0.0 };
        let rate = f64::from(rate);
        let step = (ratio * if rate.is_finite() { rate.max(0.0) } else { 1.0 }).min(FASTEST);
        Self {
            step,
            stride: (step * WHOLE as f64) as i64,
            filter: Filter::suited(step),
        }
    }

    pub fn step(&self) -> f64 {
        self.step
    }

    pub fn stride(&self) -> i64 {
        self.stride
    }

    pub fn filter(&self) -> &'static Filter {
        self.filter
    }
}

impl Filter {
    fn suited(step: f64) -> &'static Self {
        let number = if step > NEARLY_ONE {
            (step.min(FASTEST).log2() * STEPS_PER_OCTAVE - 1e-9).ceil() as usize
        } else {
            0
        };
        let number = number.min(COUNT - 1);
        FILTERS[number].get_or_init(|| Self::new(number))
    }

    fn new(number: usize) -> Self {
        let stretch = (number as f64 / STEPS_PER_OCTAVE).exp2();
        let (taps, sharpness) = if number == 0 {
            (16.0, 7.86)
        } else {
            (20.0, 8.4)
        };
        let vectors = (taps * stretch / 8.0).ceil() as usize;
        let width = vectors * LANES;
        let cutoff = if number == 0 {
            0.5
        } else {
            (FOLDING / stretch - TRANSITION / width as f64 / 2.0).min(0.5)
        };
        let phases = ((PHASES as f64 / stretch).ceil() as usize).max(16);
        let mut near = weights(width, 0.0, cutoff, sharpness);
        let mut rows = Vec::with_capacity(phases * vectors);
        for phase in 1..=phases {
            let far = weights(width, phase as f64 / phases as f64, cutoff, sharpness);
            let lanes = near.as_chunks::<LANES>().0.iter();
            for (near, far) in lanes.zip(far.as_chunks::<LANES>().0) {
                rows.push(Row {
                    weights: from_fn(|lane| near[lane] as f32),
                    slopes: from_fn(|lane| (far[lane] - near[lane]) as f32),
                });
            }
            near = far;
        }
        Self {
            number,
            half: width / 2,
            phases: phases as u64,
            rows: rows.into(),
        }
    }

    pub fn number(&self) -> usize {
        self.number
    }

    pub fn half(&self) -> usize {
        self.half
    }

    pub fn weights(&self) -> impl Iterator<Item = f32> + '_ {
        self.rows
            .iter()
            .flat_map(|row| row.weights.iter().chain(&row.slopes).copied())
    }

    pub fn read<const CHANNELS: usize>(
        &self,
        windows: [&[f32]; CHANNELS],
        fraction: i64,
        stride: i64,
        output: [&mut [f32]; CHANNELS],
    ) {
        if stride as u64 & MASK == 0 {
            return self.read_evenly(windows, fraction, stride, output);
        }
        let table = self.rows.as_chunks::<2>().0.first_chunk::<{ PHASES }>();
        if let Some(table) = table.filter(|_| self.number == 0) {
            let rows = |phase: usize| &table[phase % PHASES][..];
            self.convert(2, rows, windows, fraction, stride, output);
        } else if self.half * 2 == 3 * LANES {
            let table = self.rows.as_chunks::<3>().0;
            let rows = |phase: usize| &table[phase][..];
            self.convert(3, rows, windows, fraction, stride, output);
        } else {
            let vectors = self.half * 2 / LANES;
            let rows = |phase: usize| &self.rows[phase * vectors..][..vectors];
            self.convert(vectors, rows, windows, fraction, stride, output);
        }
    }

    fn read_evenly<const CHANNELS: usize>(
        &self,
        windows: [&[f32]; CHANNELS],
        fraction: i64,
        stride: i64,
        output: [&mut [f32]; CHANNELS],
    ) {
        let vectors = self.half * 2 / LANES;
        let phase = (fraction as u64 & MASK) * self.phases;
        let part = (phase & MASK) as f32 * (1.0 / WHOLE as f32);
        let rows = &self.rows[(phase >> FRACTION_BITS) as usize * vectors..][..vectors];
        let mut weights = [[0.0; LANES]; WIDEST];
        for (weights, row) in weights.iter_mut().zip(rows) {
            *weights = from_fn(|lane| row.weights[lane] + row.slopes[lane] * part);
        }
        let weights = &weights[..vectors];
        let start = (fraction as u64 >> FRACTION_BITS) as usize;
        let stride = (stride as u64 >> FRACTION_BITS) as usize;
        for (window, output) in windows.into_iter().zip(output) {
            let heard = |frame: usize| {
                window[start + frame * stride..][..vectors * LANES]
                    .as_chunks::<LANES>()
                    .0
            };
            let (pairs, last) = output.as_chunks_mut::<2>();
            let done = pairs.len() * 2;
            for (index, pair) in pairs.iter_mut().enumerate() {
                *pair = summed(weights, [heard(index * 2), heard(index * 2 + 1)]);
            }
            if let [value] = last {
                [*value] = summed(weights, [heard(done)]);
            }
        }
    }

    #[inline(always)]
    fn convert<'a, const CHANNELS: usize>(
        &self,
        vectors: usize,
        rows: impl Fn(usize) -> &'a [Row],
        windows: [&[f32]; CHANNELS],
        fraction: i64,
        stride: i64,
        mut output: [&mut [f32]; CHANNELS],
    ) {
        let count = output.iter().map(|output| output.len()).min().unwrap_or(0);
        let (mut place, stride) = (fraction as u64, stride as u64);
        let mut batch = [[[0.0; 4]; CHANNELS]; BATCH];
        for start in (0..count).step_by(BATCH) {
            let range = start..count.min(start + BATCH);
            for sums in batch.iter_mut().take(range.len()) {
                let phase = (place & MASK) * self.phases;
                let part = (phase & MASK) as f32 * (1.0 / WHOLE as f32);
                let rows = rows((phase >> FRACTION_BITS) as usize);
                let first = (place >> FRACTION_BITS) as usize;
                let heard = windows.map(|window| {
                    window[first..first + vectors * LANES]
                        .as_chunks::<LANES>()
                        .0
                });
                *sums = weighed(rows, heard, part);
                place += stride;
            }
            for (channel, output) in output.iter_mut().enumerate() {
                for (value, sums) in output[range.clone()].iter_mut().zip(&batch) {
                    let [first, second, third, fourth] = sums[channel];
                    *value = (first + third) + (second + fourth);
                }
            }
        }
    }
}

#[inline(always)]
fn summed<const FRAMES: usize>(weights: &[Lanes], heard: [&[Lanes]; FRAMES]) -> [f32; FRAMES] {
    let heard = heard.map(|heard| &heard[..weights.len()]);
    let mut sums = [[0.0; LANES]; FRAMES];
    for (index, weights) in weights.iter().enumerate() {
        for (sum, heard) in sums.iter_mut().zip(heard) {
            for lane in 0..LANES {
                let sample = weights[lane] * heard[index][lane];
                sum[lane] = if index == 0 {
                    sample
                } else {
                    sum[lane] + sample
                };
            }
        }
    }
    sums.map(|sum| {
        let near: [f32; 4] = from_fn(|lane| sum[lane] + sum[lane + 4]);
        (near[0] + near[2]) + (near[1] + near[3])
    })
}

#[inline(always)]
fn weighed<const CHANNELS: usize>(
    rows: &[Row],
    heard: [&[Lanes]; CHANNELS],
    part: f32,
) -> [[f32; 4]; CHANNELS] {
    let mut sums = [[0.0; LANES]; CHANNELS];
    for (index, row) in rows.iter().enumerate() {
        let weights: Lanes = from_fn(|lane| row.weights[lane] + row.slopes[lane] * part);
        for (sum, heard) in sums.iter_mut().zip(heard) {
            for lane in 0..LANES {
                let sample = weights[lane] * heard[index][lane];
                sum[lane] = if index == 0 {
                    sample
                } else {
                    sum[lane] + sample
                };
            }
        }
    }
    sums.map(|sum| from_fn(|lane| sum[lane] + sum[lane + 4]))
}

fn weights(width: usize, fraction: f64, cutoff: f64, sharpness: f64) -> Vec<f64> {
    let half = (width / 2) as f64;
    let mut weights: Vec<f64> = (0..width)
        .map(|index| {
            let distance = (index + 1) as f64 - half - fraction;
            let part = distance / half;
            let angle = 2.0 * PI * cutoff * distance;
            let window = bessel(sharpness * (1.0 - part * part).max(0.0).sqrt());
            if angle.abs() < 1e-9 {
                window
            } else {
                window * angle.sin() / angle
            }
        })
        .collect();
    let sum = weights.iter().fold(0.0, |sum, weight| sum + weight);
    for weight in &mut weights {
        *weight /= sum;
    }
    weights
}

fn bessel(value: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for index in 1..=30 {
        let part = value / f64::from(2 * index);
        term *= part * part;
        sum += term;
    }
    sum
}
