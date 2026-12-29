use loom_pixels::{Page, box_blur, draw};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[cfg(test)]
mod tests;

pub(super) const CORNERS: f64 = 2.;
pub(super) const SHADOW: f64 = 3.;

pub(super) fn apply(page: &Page, program: &[f64], pixels: &mut [u8]) -> Option<()> {
    let Page {
        width,
        height,
        bytes_per_row,
        ..
    } = *page;
    if width == 0 || height == 0 || bytes_per_row / 4 < width || pixels.len() / bytes_per_row < height {
        return None;
    }
    match *program {
        [CORNERS, scale, tl, tr, bl, br] => {
            for (corner, radius) in [tl, tr, bl, br].into_iter().enumerate() {
                if let Some(side) = side(radius, scale) {
                    let alpha = MASKS.get(corner, side)?;
                    multiply(page, pixels, corner, side, &alpha);
                }
            }
        }
        [SHADOW, w, h, inset, corner, drop, strength, kernel]
            if program.iter().all(|v| v.is_finite())
                && (1.0..=u32::MAX as f64).contains(&kernel)
                && kernel.fract() == 0. =>
        {
            let coverage = |x: usize, y: f64| {
                let dx = (x as f64 + 0.5 - inset - w / 2.).abs() - w / 2. + corner;
                let dy = (y + 0.5 - inset - h / 2.).abs() - h / 2. + corner;
                let distance = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - corner;
                (0.5 - distance).clamp(0., 1.)
            };
            let paint = |pixels: &mut [u8], offset, outside| {
                for (y, row) in pixels.chunks_exact_mut(bytes_per_row).take(height).enumerate() {
                    for (x, pixel) in row[..width * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let part = coverage(x, y as f64 - offset);
                        let alpha = if outside {
                            pixel[3] as f64 * strength * (1. - part)
                        } else {
                            part * 255.
                        };
                        *pixel = [0, 0, 0, alpha.round() as u8];
                    }
                }
            };
            paint(pixels, drop, false);
            box_blur(pixels, width, height, bytes_per_row, kernel as usize, 3);
            paint(pixels, 0., true);
        }
        _ => return None,
    }
    Some(())
}

fn side(radius: f64, scale: f64) -> Option<usize> {
    let side = (radius * scale).trunc();
    (radius > f64::EPSILON && (1.0..=4096.).contains(&side)).then_some(side as usize)
}

type Masks = BTreeMap<(usize, usize), Arc<[u8]>>;
struct Cache(Mutex<Masks>);
static MASKS: Cache = Cache(Mutex::new(BTreeMap::new()));

impl Cache {
    fn get(&self, corner: usize, side: usize) -> Option<Arc<[u8]>> {
        let key = (corner, side);
        let store = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mask) = store().get(&key) {
            return Some(mask.clone());
        }
        let mask = disc(corner, side)?;
        let mut masks = store();
        if masks.len() >= 64 || masks.values().map(|m| m.len()).sum::<usize>() + mask.len() > 16 << 20 {
            masks.clear();
        }
        masks.insert(key, mask.clone());
        Some(mask)
    }
}

fn disc(corner: usize, side: usize) -> Option<Arc<[u8]>> {
    if !(1..=4096).contains(&side) {
        return None;
    }
    let r = side as f64;
    let x = if corner % 2 == 0 { r } else { 0. };
    let y = if corner < 2 { r } else { 0. };
    let page = Page {
        width: side,
        height: side,
        bytes_per_row: side * 4,
        is_opaque: false,
    };
    let fill = [0., 1., 1., 1., 0., 0., 0., 1.];
    let identity = [1., 0., 0., 1., 0., 0.];
    let ellipse = [
        1.,
        x - r,
        y - r,
        x + r,
        y + r,
        x,
        y,
        2. * r,
        2. * r,
        x - r,
        y - r,
        x + r,
        y + r,
    ];
    let program = [&fill[..], &identity, &identity, &ellipse].concat();
    let mut bytes = vec![0; page.bytes_per_row * side];
    draw(&mut bytes, &page, &program, &[], None).ok()?;
    Some(bytes.chunks_exact(4).map(|p| p[3]).collect())
}

fn multiply(page: &Page, pixels: &mut [u8], corner: usize, side: usize, mask: &[u8]) {
    if side == 0 || mask.len() / side < side {
        return;
    }
    let (w, h) = (side.min(page.width), side.min(page.height));
    let (left, column) = if corner % 2 == 0 {
        (0, 0)
    } else {
        (page.width - w, side - w)
    };
    let (top, row) = if corner < 2 {
        (0, 0)
    } else {
        (page.height - h, side - h)
    };
    for y in 0..h {
        let start = (top + y) * page.bytes_per_row + left * 4;
        let target = pixels[start..start + 4 * w].as_chunks_mut::<4>().0;
        let source = (row + y) * side + column;
        for (pixel, &alpha) in target.iter_mut().zip(&mask[source..source + w]) {
            if alpha != 255 {
                *pixel = pixel.map(|value| (value as u16 * alpha as u16 / 255) as u8);
            }
        }
    }
}
