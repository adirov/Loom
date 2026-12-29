use std::{collections::HashMap, sync::Arc};
use crate::{scene_pictures::AtlasCell, shader_texture::{MAX_SIDE, fits}};

#[derive(Clone, Copy, Default)]
pub struct Measurement {
    pub ink: Option<[f64; 4]>,
    pub advance: f64,
    pub ascent: f64,
    pub descent: f64,
}

pub struct Entry<T> {
    pub value: T,
    pub outline: Option<[f64; 4]>,
}

pub struct Plan<T> {
    pub entries: Vec<Entry<T>>,
    pub scale: f64,
    pub columns: usize,
    pub rows: usize,
    pub cell: [usize; 2],
    pub origin: [usize; 2],
}

pub fn scale(raw: f64) -> Option<f64> {
    raw.is_finite().then(|| raw.clamp(1., 4.))
}

fn outline([x, y, w, h]: [f64; 4], scale: f64) -> Option<[f64; 4]> {
    let x = ((x - 2. / scale) * scale).floor() / scale;
    let y = ((y - 2. / scale) * scale).floor() / scale;
    let w = ((w + 4. / scale) * scale + 1.).ceil() / scale;
    let h = ((h + 4. / scale) * scale + 1.).ceil() / scale;
    if !((x + w / 2.) as f32).is_finite() || !((y + h / 2.) as f32).is_finite()
        || w * scale >= isize::MAX as f64 || h * scale >= isize::MAX as f64
    {
        return None;
    }
    Some([x, y, w, h])
}

fn extent(value: f64, scale: f64) -> usize {
    ((value * scale).round() as usize).max(1)
}

impl<T> Plan<T> {
    pub fn new(raw_scale: f64, outlines: bool, input: impl Iterator<Item = (T, Measurement)>) -> Option<Self> {
        let scale = scale(raw_scale)?;
        let mut entries = Vec::with_capacity(input.size_hint().0);
        let (mut width, mut height) = (1, 1);
        let (mut left, mut right, mut top, mut bottom) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        for (value, Measurement { ink, advance, ascent, descent }) in input {
            let rect = if outlines {
                let Some(rect) = ink.and_then(|bounds| outline(bounds, scale)) else { continue };
                width = width.max(extent(rect[2], scale));
                height = height.max(extent(rect[3], scale));
                Some(rect)
            } else {
                let [x, y, w, h] = ink.unwrap_or_default();
                if ![advance, ascent, descent, x, y, x + w, y + h].into_iter().all(f64::is_finite) {
                    return None;
                }
                left = left.min(x);
                right = right.max(advance).max(x + w);
                bottom = bottom.min(-descent).min(y);
                top = top.max(ascent).max(y + h);
                None
            };
            entries.push(Entry { value, outline: rect });
        }
        let count = entries.len();
        if count == 0 { return None }
        let (cell, origin) = if outlines {
            if width > MAX_SIDE - 2 || height > MAX_SIDE - 2 { return None }
            ([width + 2, height + 2], [1, 1])
        } else {
            let [l, r, t, b] = [-left, right, top, -bottom].map(|v| ((v + 1.) * scale).ceil() as usize);
            if l.max(r).max(t).max(b) > MAX_SIDE { return None }
            ([l + r, t + b], [l, t])
        };
        let columns = count.min(MAX_SIDE / cell[0]).min(16);
        let rows = 1 + (count - 1).checked_div(columns)?;
        if !fits(columns * cell[0], rows.checked_mul(cell[1])?) { return None }
        Some(Self { entries, scale, columns, rows, cell, origin })
    }

    pub fn width(&self) -> usize { self.columns * self.cell[0] }
    pub fn height(&self) -> usize { self.rows * self.cell[1] }

    pub fn position(&self, index: usize) -> [usize; 2] {
        [index % self.columns * self.cell[0], index / self.columns * self.cell[1]]
    }

    pub fn cells(&self, mut glyph: impl FnMut(usize, &T) -> Arc<str>) -> (HashMap<Arc<str>, AtlasCell>, Vec<AtlasCell>) {
        let mut by_glyph = HashMap::with_capacity(self.entries.len());
        let mut ordered = Vec::with_capacity(self.entries.len());
        for (i, entry) in self.entries.iter().enumerate() {
            let cell = self.atlas_cell(i);
            by_glyph.insert(glyph(i, &entry.value), cell.clone());
            ordered.push(cell);
        }
        (by_glyph, ordered)
    }

    pub fn atlas_cell(&self, index: usize) -> AtlasCell {
        let [cx, cy] = self.position(index);
        let (w, h) = (self.width() as f32, self.height() as f32);
        if let Some([x, y, width, height]) = self.entries[index].outline {
            return AtlasCell {
                uv: [
                    (cx + self.origin[0]) as f32 / w,
                    (cy + self.origin[1]) as f32 / h,
                    extent(width, self.scale) as f32 / w,
                    extent(height, self.scale) as f32 / h,
                ],
                size: [width as f32, height as f32],
                offset: [(x + width / 2.) as f32, (y + height / 2.) as f32],
            };
        }
        let scale = self.scale as f32;
        let size = self.cell.map(|side| side as f32 / scale);
        AtlasCell {
            uv: [cx as f32 / w, cy as f32 / h, self.cell[0] as f32 / w, self.cell[1] as f32 / h],
            size,
            offset: std::array::from_fn(|i| size[i] / 2. - self.origin[i] as f32 / scale),
        }
    }
}

#[cfg(test)]
mod tests;
