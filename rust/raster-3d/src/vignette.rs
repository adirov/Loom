const SCALE: u32 = 1 << 24;

#[derive(Default, Debug)]
pub(crate) struct Vignette {
    key: (usize, usize, f32),
    gains: Vec<u32>,
}

impl Vignette {
    pub fn bytes(&self) -> usize {
        self.gains.capacity() * size_of::<u32>()
    }

    pub fn apply(&mut self, strength: f32, width: usize, height: usize, pixels: &mut [u8]) -> bool {
        self.apply_rows(strength, width, height, 0, height, pixels)
    }

    pub fn apply_rows(
        &mut self,
        strength: f32,
        width: usize,
        height: usize,
        top: usize,
        bottom: usize,
        pixels: &mut [u8],
    ) -> bool {
        if !strength.is_finite()
            || strength <= 0.
            || !(1..=16_384).contains(&width)
            || !(1..=16_384).contains(&height)
            || top > bottom
            || bottom > height
            || pixels.len() != width * (bottom - top) * 4
        {
            return false;
        }
        let strength = strength.min(1.);
        let columns = width.div_ceil(2);
        let rows = height.div_ceil(2);
        if self.key != (width, height, strength) {
            if self.gains.try_reserve_exact((rows * columns).saturating_sub(self.gains.len())).is_err() {
                return false;
            }
            self.gains.resize(rows * columns, SCALE);
            for (y, row) in self.gains.chunks_exact_mut(columns).enumerate() {
                let v = ((y as f32 + 0.5) / height as f32 - 0.5) * 1.12;
                for (x, gain) in row.iter_mut().enumerate() {
                    let u = (x as f32 + 0.5) / width as f32 - 0.5;
                    let d = u * u + v * v;
                    *gain = if d <= 0.09 {
                        SCALE
                    } else {
                        let t = ((d.sqrt() - 0.3) / (0.79 - 0.3)).clamp(0., 1.);
                        let k = 1. - strength * t * t * (3. - 2. * t);
                        (k * SCALE as f32).round_ties_even() as u32
                    };
                }
            }
            self.key = (width, height, strength);
        }
        for (local_y, line) in pixels.as_chunks_mut::<4>().0.chunks_exact_mut(width).enumerate() {
            let y = top + local_y;
            let offset = y.min(height - 1 - y) * columns;
            let row = &self.gains[offset..offset + columns];
            let (left, right) = line.split_at_mut(columns);
            for (pixel, &gain) in left.iter_mut().zip(row).chain(right.iter_mut().rev().zip(row)) {
                if gain == SCALE {
                    continue;
                }
                for channel in &mut pixel[..3] {
                    let product = *channel as u32 * gain;
                    let bias = (SCALE >> 1) - 1 + ((product >> 24) & 1);
                    *channel = ((product + bias) >> 24) as u8;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_sizes_keep_alpha_and_center() {
        let mut gains = Vignette::default();
        let mut pixels = [200; 7 * 5 * 4];
        assert!(!gains.apply(f32::INFINITY, 7, 5, &mut pixels));
        assert!(!gains.apply(1., usize::MAX, 5, &mut pixels));
        assert!(gains.apply(1., 7, 5, &mut pixels));
        assert_eq!(&pixels[17 * 4..18 * 4], &[200; 4]);
        assert!(pixels[0] < 200);
        assert_eq!(pixels[0], pixels[34 * 4]);
        assert!(pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 200));
        assert_eq!(gains.bytes(), 4 * 3 * 4);
    }
}
