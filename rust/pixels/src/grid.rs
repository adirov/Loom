use crate::blocks::LANES;
use crate::number::{floor, least, most};
use std::{f64::consts::PI, ops::Range};

pub(crate) type Color = [f32; 4];
pub(crate) type Level = [u8; 4];

#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) bytes_per_row: usize,
    pub(crate) pixels: &'a [u8],
}

impl<'a> Image<'a> {
    pub fn new(pixels: &'a [u8], width: usize, height: usize, bytes_per_row: usize) -> Option<Self> {
        let holds = width > 0
            && height > 0
            && width <= i32::MAX as usize
            && height <= i32::MAX as usize
            && bytes_per_row / 4 >= width
            && pixels.len() / bytes_per_row >= height;
        holds.then_some(Self { width, height, bytes_per_row, pixels })
    }

    pub fn size(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    pub fn part(self, columns: Range<usize>, rows: Range<usize>) -> Option<Self> {
        let holds = !columns.is_empty() && !rows.is_empty() && columns.end <= self.width && rows.end <= self.height;
        let start = rows.start * self.bytes_per_row + columns.start * 4;
        holds.then(|| Self { width: columns.len(), height: rows.len(), pixels: &self.pixels[start..], ..self })
    }

    pub fn with_reduction(self, side: f32, draw: impl FnOnce(Image<'_>)) {
        let longest = self.width.max(self.height);
        if longest <= crate::reduction::SOURCE_SIDE as usize {
            return draw(self);
        }
        let limit = crate::reduction::source_side(side);
        if longest <= limit as usize {
            return draw(self);
        }
        let size = (self.width as u32, self.height as u32);
        let (w, h, pixels) = crate::reduction::reduce_pixels::<true>(limit, size, |y| self.row(y));
        draw(Image { pixels: &pixels, width: w as usize, height: h as usize, bytes_per_row: w as usize * 4 });
    }

    pub fn tinted(&self, rgba: u32) -> Vec<u8> {
        let [red, green, blue, strength] = rgba.to_be_bytes().map(u32::from);
        let levels: [Level; 256] = std::array::from_fn(|alpha| {
            let part = |color| (color * alpha as u32 / 255 * strength / 255) as u8;
            [part(blue), part(green), part(red), part(255)]
        });
        let mut pixels = Vec::with_capacity(self.width * self.height);
        for y in 0..self.height {
            pixels.extend(self.row(y).iter().map(|level| levels[usize::from(level[3])]));
        }
        pixels.into_flattened()
    }

    pub(crate) fn row(&self, y: usize) -> &'a [Level] {
        self.pixels[y * self.bytes_per_row..][..self.width * 4].as_chunks().0
    }
}

const BLENDS: [f64; 9] = [0.0, 0.0625, 0.125, 0.25, 0.5, 0.75, 0.875, 0.9375, 1.0];

const PART: f32 = 1.0 / 255.0;
pub(crate) const COARSE: f32 = f32::from_bits(PART.to_bits() & !0xff);
pub(crate) const FINE: f32 = (1.0 / 255.0 - COARSE as f64) as f32;

#[inline(always)]
pub(crate) fn color(level: Level) -> Color {
    level.map(|value| f32::from(value) * COARSE + f32::from(value) * FINE)
}

pub(crate) fn times(color: Color, part: f32) -> Color {
    color.map(|value| value * part)
}

pub(crate) fn mix(first: Color, second: Color, part: f32) -> Color {
    let rest = 1.0 - part;
    std::array::from_fn(|channel| first[channel] * rest + second[channel] * part)
}

#[inline(always)]
pub(crate) fn mixed(upper: &[Level], lower: &[Level], x: &Spot, down: f32) -> Color {
    let line = |row: &[Level]| mix(color(row[x.first]), color(row[x.second]), x.blend);
    mix(line(upper), line(lower), down)
}

pub(crate) fn levels(color: Color) -> Level {
    const WHOLE: f32 = 12_582_912.0;
    color.map(|value| {
        let below = if value < 255.0 { value } else { 255.0 };
        let inside = if below >= 0.0 { below } else { 0.0 };
        if cfg!(target_arch = "aarch64") {
            return inside.round() as i32 as u8;
        }
        let near = inside + WHOLE;
        (near + if inside - (near - WHOLE) >= 0.5 { 1.0 } else { 0.0 }).to_bits() as u8
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Spot {
    pub first: usize,
    pub second: usize,
    pub blend: f32,
}

impl Spot {
    pub fn new(at: f64, count: usize, is_nearest: bool) -> Self {
        let inside = |place: i64| place.min(count as i64 - 1).max(0) as usize;
        if is_nearest {
            let first = inside(floor(at));
            return Self { first, second: first, blend: 0.0 };
        }
        let at = at - 0.5;
        let place = floor(at);
        let blend = blend(at - place as f64) as f32;
        let first = inside(place);
        Self { first, second: if blend == 0.0 { first } else { inside(place + 1) }, blend }
    }
}

pub(crate) struct Spots {
    pub first: [i32; LANES],
    pub second: [i32; LANES],
    pub blend: [f32; LANES],
}

impl Spots {
    pub fn new(places: &[f64; LANES], count: usize, is_nearest: bool) -> Self {
        let last = count as i32 - 1;
        let places = places.map(|place| if is_nearest { place } else { place - 0.5 });
        let first = places.map(|place| {
            let whole = place as i32;
            whole - i32::from(f64::from(whole) > place)
        });
        let mut parts = [0.0; LANES];
        if !is_nearest {
            let steps: [i32; LANES] = std::array::from_fn(|index| {
                let place = most(0.0, least(1.0, places[index] - f64::from(first[index]))) * 8.0;
                let whole = place as i32;
                whole + i32::from(place - f64::from(whole) >= 0.5)
            });
            parts = steps.map(|step| BLENDS[step as usize % BLENDS.len()] as f32);
        }
        let inside = |place: i32| place.min(last).max(0);
        let second = std::array::from_fn(|index| inside(first[index] + i32::from(parts[index] != 0.0)));
        Self { first: first.map(inside), second, blend: parts }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quality {
    None,
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Taps {
    pub first: Vec<usize>,
    pub ends: Vec<usize>,
    pub weights: Vec<f64>,
}

impl Taps {
    pub fn add(&mut self, center: f64, step: f64, count: usize, quality: Quality) {
        let limit = count as f64;
        let (center, step) = (most(0.0, least(limit, center)), least(step, limit));
        if step > 1.0001 && quality != Quality::Low {
            let reach = if quality == Quality::Medium { step / 2.0 } else { step * 2.0 };
            let (from, to) = (most(0.0, center - reach), least(limit, center + reach));
            let (start, begin) = ((count - 1).min(from as usize), self.weights.len());
            for pixel in start..(start + 1).max(to.ceil() as usize) {
                let at = pixel as f64;
                self.weights.push(if quality == Quality::Medium {
                    least(to, at + 1.0) - most(from, at)
                } else {
                    lanczos((at + 0.5 - center) / step)
                });
            }
            let zeros = self.weights[begin..].iter().take_while(|&&weight| weight == 0.0).count();
            self.weights.drain(begin..begin + zeros);
            while self.weights.ends_with(&[0.0]) {
                self.weights.pop();
            }
            let shares = &mut self.weights[begin..];
            let total = shares.iter().fold(0.0, |total, share| total + share);
            shares.iter_mut().for_each(|share| *share /= total);
            self.first.push(start + zeros);
        } else {
            let left = (center - 0.5).floor();
            let (blend, low) = (blend(center - 0.5 - left), left as i64);
            if blend == 0.0 || low + 1 >= count as i64 || low < 0 {
                self.first.push(low.min(count as i64 - 1).max(0) as usize);
                self.weights.push(1.0);
            } else {
                self.first.push(low as usize);
                self.weights.extend([1.0 - blend, blend]);
            }
        }
        self.ends.push(self.weights.len());
    }
}

pub(crate) fn whole_pixel(position: f64) -> Option<i64> {
    if position.is_nan() || position.abs() >= 1e9 {
        return None;
    }
    let left = floor(position - 0.5);
    match blend(position - 0.5 - left as f64) {
        0.0 => Some(left),
        1.0 => Some(left + 1),
        _ => None,
    }
}

fn blend(part: f64) -> f64 {
    let place = most(0.0, least(1.0, part)) * 8.0;
    let whole = place as usize;
    BLENDS[if place - (whole as f64) < 0.5 { whole } else { whole + 1 }]
}

fn lanczos(distance: f64) -> f64 {
    let angle = distance.abs() * PI;
    if angle < 1e-6 {
        1.0
    } else if angle < 2.0 * PI {
        angle.sin() / angle * (angle / 2.0).sin() / (angle / 2.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::{Image, color, levels};

    #[test]
    fn tint_packs_a_crop_from_padded_rows() {
        let mut bytes = [255; 26];
        bytes[7] = 0;
        bytes[11] = 128;
        bytes[20] = 64;
        let part = Image::new(&bytes, 3, 2, 13).unwrap().part(1..3, 0..2).unwrap();
        assert_eq!(part.tinted(0xff804080), [0, 0, 0, 0, 16, 32, 64, 64, 8, 16, 32, 32, 32, 64, 128, 128]);
    }

    #[test]
    fn reduction_uses_the_last_column_and_skips_row_padding() {
        let stride = 513 * 4 + 3;
        let mut bytes = vec![255; stride * 2];
        bytes[..513 * 4].fill(0);
        bytes[stride..stride + 513 * 4].fill(64);
        bytes[stride - 7..stride - 3].fill(3);
        let image = Image::new(&bytes, 513, 2, stride).unwrap();
        image.with_reduction(512., |small| {
            assert_eq!(small.size(), [512, 1]);
            assert_eq!(small.row(0)[..511], [[32; 4]; 511]);
            assert_eq!(small.row(0)[511], [33; 4]);
        });
        image.with_reduction(513., |same| {
            assert_eq!(same.size(), [513, 2]);
            assert_eq!(same.row(0)[512], [3; 4]);
            assert_eq!(same.row(1)[0], [64; 4]);
        });
    }

    #[test]
    fn levels_round_like_the_standard_library() {
        for step in -40i16..=8240 {
            let near = f32::from(step) / 32.0;
            assert_eq!(levels([near; 4]), [near.round().clamp(0.0, 255.0) as u8; 4]);
        }
        assert_eq!(levels([f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 1e9]), [255, 0, 255, 255]);
    }

    #[test]
    fn a_color_is_the_exact_part_of_255() {
        for value in 0..=255 {
            assert_eq!(color([value; 4])[0].to_bits(), (f32::from(value) / 255.0).to_bits());
        }
    }
}
