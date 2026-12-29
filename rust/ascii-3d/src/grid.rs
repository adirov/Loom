use crate::{Config, MAX_FINE_CELLS, MAX_FINE_RECTS, MAX_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cell: [usize; 2],
    pub size: [usize; 2],
    pub scene: [usize; 2],
}

impl Grid {
    fn fit(drawable: [usize; 2], scale: f32, config: &Config<'_>, budget: u64, pixel: u64) -> (Self, u64) {
        let cell = config.cell.map(|v| ((v * scale).round() as usize).max(2));
        let cols = drawable[0].div_ceil(cell[0]);
        let rows = drawable[1].div_ceil(cell[1]);
        let mut sw = cols * cell[0].min(6);
        let mut sh = rows * cell[1].min(8);
        let storage = cols as u64 * rows as u64 * 8 + 64 * (cell[0] * cell[1]) as u64;
        let available = budget.saturating_sub(storage).max(1 << 18);
        let bytes = sw as u64 * sh as u64 * pixel;
        if bytes > available {
            let k = (available as f64 / bytes as f64).sqrt();
            sw = cols.max((sw as f64 * k) as usize);
            sh = rows.max((sh as f64 * k) as usize);
        }
        (Self { cell, size: [cols, rows], scene: [sw.min(MAX_SIZE), sh.min(MAX_SIZE)] }, storage)
    }

    pub fn surface(drawable: [usize; 2], scale: f32, config: &Config<'_>, budget: usize, bytes: u32) -> Option<Self> {
        if !drawable.iter().all(|&v| (1..=MAX_SIZE).contains(&v))
            || !config.cell.iter().all(|v| (0.0..=256.).contains(v))
            || !(0.0..=256.).contains(&scale)
            || !(1..=1024).contains(&bytes)
        {
            return None;
        }
        Some(Self::fit(drawable, scale, config, budget as u64, u64::from(bytes)).0)
    }

    pub fn desktop(drawable: [usize; 2], scale: f32, config: &Config<'_>, budget: usize) -> Option<Self> {
        if !drawable.iter().all(|&v| (1..=MAX_SIZE).contains(&v)) || budget < 1 << 18 || !scale.is_finite() {
            return None;
        }
        let [cw, ch] = config.cell;
        if !(4.0..=32.).contains(&cw) || !(6.0..=48.).contains(&ch) {
            return None;
        }
        let limit = (budget as f32 / (256. * cw * ch)).sqrt().min(256. / cw.max(ch));
        let mut scale = scale.clamp(0., limit);
        let budget = budget as u64;
        const ROW_BYTES: u64 = (16 - 1) * 12 + 6 * 16 * 4 + 5 * 8;
        loop {
            let (grid, storage) = Self::fit(drawable, scale, config, budget, 26);
            let [cols, rows] = grid.size;
            let [sw, sh] = grid.scene;
            let available = budget.saturating_sub(storage);
            let column = rows as u64 * 26 + ROW_BYTES;
            let width = (sw as u64).min(available / column);
            if width >= cols as u64 {
                let height = (sh as u64).min((available / width - ROW_BYTES) / 26);
                return Some(Self { scene: [width as usize, height as usize], ..grid });
            }
            if scale >= limit {
                return None;
            }
            let needed = cols as u64 * column + storage;
            scale = limit.min((scale + 0.125).max(scale * (needed as f32 / budget as f32).sqrt()));
        }
    }

    pub fn projection(&self, view: [usize; 2]) -> [[f32; 4]; 4] {
        let ratio = |i: usize| view[i] as f32 / self.size[i].saturating_mul(self.cell[i]).max(1) as f32;
        let (x, y) = (ratio(0), ratio(1));
        [[x, 0., 0., 0.], [0., y, 0., 0.], [0., 0., 1., 0.], [x - 1., 1. - y, 0., 1.]]
    }

    pub fn detail_rect(view: &[[f32; 4]; 4], low: [f32; 3], high: [f32; 3]) -> Option<[f32; 4]> {
        let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for corner in 0..8 {
            let point = |axis: usize| if corner & (1 << axis) == 0 { low[axis] } else { high[axis] };
            let clip = |i: usize| view[0][i] * point(0) + view[1][i] * point(1) + view[2][i] * point(2) + view[3][i];
            let w = clip(3);
            if !w.is_finite() || w <= 1e-3 {
                return None;
            }
            let x = (clip(0) / w + 1.) * 0.5;
            let y = (1. - clip(1) / w) * 0.5;
            rect = [rect[0].min(x), rect[1].min(y), rect[2].max(x), rect[3].max(y)];
        }
        (rect[2] > 0. && rect[3] > 0. && rect[0] < 1. && rect[1] < 1.).then_some(rect)
    }

    pub fn fine_rects(&self, target: [usize; 2], rects: &[[f32; 4]], out: &mut [[f32; 4]; MAX_FINE_RECTS]) -> usize {
        let [w, h] = self.cell;
        let [cols, rows] = self.size;
        if w < 4 || h < 4 || cols == 0 || rows == 0 {
            return 0;
        }
        let (sx, sy) = (target[0] as f32 / w as f32, target[1] as f32 / h as f32);
        let (mut count, mut area) = (0, 0.);
        for &[l, t, r, b] in rects.iter().take(32) {
            if ![l, t, r, b].into_iter().all(f32::is_finite) || r <= l || b <= t {
                continue;
            }
            let height = (b - t) * sy;
            if height <= 0. || height > 28. {
                continue;
            }
            let x0 = (l * sx - 1.).floor().max(0.);
            let y0 = (t * sy - 1.).floor().max(0.);
            let x1 = (r * sx + 1.).ceil().min(cols as f32);
            let y1 = (b * sy + 1.).ceil().min(rows as f32);
            let next = (x1 - x0) * (y1 - y0);
            if x1 > x0 && y1 > y0 && area + next <= MAX_FINE_CELLS as f32 {
                area += next;
                out[count] = [x0, y0, x1, y1];
                count += 1;
                if count == out.len() {
                    break;
                }
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_caps_each_buffer_using_the_pixel_stride() {
        let c = Config::default();
        let fit = |budget| Grid::surface([1200, 900], 1., &c, budget, 14).unwrap();
        let large = fit(64 << 20);
        let small = fit(2 << 20);
        assert_eq!(large.cell, [6, 10]);
        assert_eq!(large.size, [200, 90]);
        assert_eq!(large.scene, [1200, 720]);
        assert_eq!(small.cell, large.cell);
        assert_eq!(small.size, large.size);
        let bytes = small.scene[0] * small.scene[1] * 14 + 200 * 90 * 8 + 64 * 60;
        assert!(bytes <= 2 << 20 && bytes > 2000000);
        assert!(Grid::surface([0, 0], 1., &c, 0, 14).is_none());
        assert!(Grid::surface([1, 2], f32::NAN, &c, 0, 14).is_none());
    }
}
