use crate::{CHUNK, Layout, contains};
use loom_game::{FLIP_DIAGONAL, FLIP_HORIZONTAL, FLIP_VERTICAL, Frame, Tilemap};
use std::collections::BTreeSet;

pub const MAX_IMAGE_SIDE: i64 = 16_384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
}

fn dimensions([w, h]: [i64; 2]) -> Option<(usize, usize)> {
    let valid = 1..=MAX_IMAGE_SIDE;
    (valid.contains(&w) && valid.contains(&h)).then_some((w as usize, h as usize))
}

fn texels_iter(start: i64, length: i64, count: usize) -> impl Iterator<Item = i64> {
    (0..count).map(move |i| start + (2 * i as i64 + 1) * length / (2 * count as i64))
}

fn texels(start: i64, length: i64, count: usize) -> Vec<i64> {
    texels_iter(start, length, count).collect()
}

impl Pixels {
    pub fn new(size: [i64; 2], bytes: Vec<u8>) -> Option<Self> {
        let (width, height) = dimensions(size)?;
        (bytes.len() == width * height * 4).then_some(Self {
            width,
            height,
            bytes,
        })
    }
    pub fn copy(size: [i64; 2], bytes: &[u8]) -> Option<Self> {
        let (width, height) = dimensions(size)?;
        if bytes.len() != width * height * 4 {
            return None;
        }
        Self::new(size, bytes.to_vec())
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    pub fn size(&self) -> [i64; 2] {
        [self.width as i64, self.height as i64]
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn valid(&self, r: Frame) -> bool {
        contains(r, self.width as i64, self.height as i64)
    }
    pub fn scaled(&self, part: Frame, size: [i64; 2], flip: bool) -> Option<Self> {
        if !self.valid(part) {
            return None;
        }
        let (width, height) = dimensions(size)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(width * height * 4).ok()?;
        bytes.resize(width * height * 4, 0);
        self.draw_sprite(part, size, flip, &mut bytes)?;
        Some(Self {
            width,
            height,
            bytes,
        })
    }

    pub fn draw_sprite(&self, part: Frame, size: [i64; 2], flip: bool, bytes: &mut [u8]) -> Option<()> {
        let (width, height) = dimensions(size)?;
        if !self.valid(part) || bytes.len() != width * height * 4 {
            return None;
        }
        let copy_rows = width as i64 == part.width && !flip;
        let columns = (!copy_rows).then(|| {
            let mut columns = texels(part.x, part.width, width);
            if flip {
                for column in &mut columns {
                    *column = part.x + part.width - 1 - (*column - part.x);
                }
            }
            columns
        });
        let pixels = bytes.as_chunks_mut::<4>().0;
        let source = self.bytes.as_chunks::<4>().0;
        let mut last = -1;
        for (y, line) in texels_iter(part.y, part.height, height).enumerate() {
            let start = y * width;
            if last == line {
                pixels.copy_within(start - width..start, start);
                continue;
            }
            let base = line as usize * self.width;
            let row = &mut pixels[start..start + width];
            if let Some(columns) = &columns {
                for (dest, &x) in row.iter_mut().zip(columns) {
                    *dest = source[base + x as usize];
                }
            } else {
                let from = base + part.x as usize;
                row.copy_from_slice(&source[from..from + width]);
            }
            last = line;
        }
        Some(())
    }
}

struct Sheet {
    x: Vec<i64>,
    y: Vec<i64>,
    image: Pixels,
    empty: bool,
    native: bool,
}

impl Sheet {
    fn new(part: Frame, size: [i64; 2]) -> Option<Self> {
        let (width, height) = dimensions(size)?;
        dimensions([part.width, part.height])?;
        part.x.checked_add(part.width)?;
        part.y.checked_add(part.height)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(width * height * 4).ok()?;
        bytes.resize(width * height * 4, 0);
        Some(Self {
            x: texels(part.x, part.width, width),
            y: texels(part.y, part.height, height),
            image: Pixels {
                width,
                height,
                bytes,
            },
            empty: true,
            native: part.width == size[0],
        })
    }
    fn draw(&mut self, atlas: &Pixels, r: Frame, x: i64, y: i64, flags: u32, opacity: f32) {
        let alpha = (opacity * 255.0).round() as u8 as u32;
        if alpha == 0 || !atlas.valid(r) {
            return;
        }
        let turned = flags & FLIP_DIAGONAL != 0;
        let mirror = flags & FLIP_HORIZONTAL != 0;
        let invert = flags & FLIP_VERTICAL != 0;
        let (w, h) = if turned {
            (r.height, r.width)
        } else {
            (r.width, r.height)
        };
        let left = x + (r.width - w) / 2;
        let top = y + (r.height - h) / 2;
        let cols = self.x.partition_point(|&u| u < left)..self.x.partition_point(|&u| u < left + w);
        if cols.is_empty() {
            return;
        }
        let rows = self.y.partition_point(|&v| v < top)..self.y.partition_point(|&v| v < top + h);
        for row in rows {
            let v = self.y[row] - top;
            let v = if invert { h - 1 - v } else { v };
            let start = (row * self.image.width + cols.start) * 4;
            let out = &mut self.image.bytes[start..start + cols.len() * 4];
            if self.native && !turned && !mirror && alpha == 255 {
                let src = ((r.y + v) * atlas.width as i64 + r.x + (self.x[cols.start] - left))
                    as usize
                    * 4;
                let input = &atlas.bytes[src..src + out.len()];
                if input.chunks_exact(4).all(|p| p[3] == 255) {
                    out.copy_from_slice(input);
                    self.empty = false;
                    continue;
                }
            }
            for (&u, pixel) in self.x[cols.clone()].iter().zip(out.chunks_exact_mut(4)) {
                let u = u - left;
                let u = if mirror { w - 1 - u } else { u };
                let (dx, dy) = if turned { (v, u) } else { (u, v) };
                let src = ((r.y + dy) * atlas.width as i64 + r.x + dx) as usize * 4;
                let color = &atlas.bytes[src..src + 4];
                let below = 65025 - u32::from(color[3]) * alpha;
                if below == 65025 {
                    continue;
                }
                self.empty = false;
                if below == 0 {
                    pixel.copy_from_slice(color);
                } else {
                    for (to, &from) in pixel.iter_mut().zip(color) {
                        *to = ((u32::from(from) * alpha * 255 + u32::from(*to) * below + 32512)
                            / 65025)
                            .min(255) as u8;
                    }
                }
            }
        }
    }
}

pub struct ChunkImage {
    sheet: Sheet,
    left: i64,
    top: i64,
}

fn chunk_size(map: &Tilemap) -> Option<[i64; 2]> {
    let size = [
        map.tile_width.checked_mul(CHUNK)?,
        map.tile_height.checked_mul(CHUNK)?,
    ];
    dimensions(size)?;
    Some(size)
}

impl ChunkImage {
    pub fn new(map: &Tilemap, index: usize, part: Frame, size: [i64; 2]) -> Option<Self> {
        chunk_size(map)?;
        dimensions(size)?;
        dimensions([part.width, part.height])?;
        let layout = Layout::new(map, [0.; 2], 1.)?;
        if index >= layout.columns() * layout.rows() {
            return None;
        }
        let size = if size[0] * size[1] >= 2 * part.width * part.height {
            [size[0].min(part.width), size[1].min(part.height)]
        } else {
            size
        };
        Some(Self {
            sheet: Sheet::new(part, size)?,
            left: (index % layout.columns()) as i64 * CHUNK,
            top: (index / layout.columns()) as i64 * CHUNK,
        })
    }

    pub fn layer<'a>(
        &mut self,
        map: &Tilemap,
        dimensions: [i64; 2],
        gids: &[u32],
        opacity: f32,
        atlas: impl Fn(usize) -> Option<&'a Pixels>,
    ) {
        let [w, h] = dimensions;
        let side = 1..=loom_game::MAX_SIDE as i64;
        if !side.contains(&w)
            || !side.contains(&h)
            || w * h != gids.len() as i64
            || gids.len() > loom_game::MAX_CELLS
        {
            return;
        }
        let (left, top) = (self.left, self.top);
        for y in top..(top + CHUNK).min(h) {
            for x in left..(left + CHUNK).min(w) {
                let gid = gids[(y * w + x) as usize];
                let Some((k, local)) = map.tileset(gid) else {
                    continue;
                };
                let Some(atlas) = atlas(k) else { continue };
                let r = map.tilesets[k].source_rect(local);
                if atlas.valid(r) {
                    self.sheet.draw(
                        atlas,
                        r,
                        (x - left) * map.tile_width,
                        (y - top + 1) * map.tile_height - r.height,
                        gid,
                        opacity,
                    );
                }
            }
        }
    }

    pub fn image(self) -> Option<Pixels> {
        (!self.sheet.empty).then_some(self.sheet.image)
    }
}

pub struct Picture<'a> {
    pub map: &'a Tilemap,
    pub draw: Option<&'a BTreeSet<String>>,
    pub atlases: &'a [Option<Pixels>],
}

impl Picture<'_> {
    pub fn chunk_size(&self) -> Option<[i64; 2]> {
        chunk_size(self.map)
    }
    pub fn drawn(&self, index: usize, part: Frame, size: [i64; 2]) -> Option<Pixels> {
        let m = self.map;
        let mut sheet = ChunkImage::new(m, index, part, size)?;
        for layer in &m.layers {
            if !layer.visible
                || !layer.has_valid_extent()
                || self.draw.is_some_and(|d| {
                    !d.contains(&layer.name)
                        && !d.iter().any(|n| loom_strings::equal(n, &layer.name))
                })
            {
                continue;
            }
            sheet.layer(
                m,
                [layer.width, layer.height],
                &layer.gids,
                layer.opacity,
                |k| self.atlases.get(k)?.as_ref(),
            );
        }
        sheet.image()
    }
    pub fn pixels(&self, index: usize, part: Frame, size: [i64; 2]) -> Option<Pixels> {
        let image = self.drawn(index, part, size)?;
        if image.size() == size {
            return Some(image);
        }
        image.scaled(
            Frame {
                x: 0,
                y: 0,
                width: image.width as i64,
                height: image.height as i64,
            },
            size,
            false,
        )
    }
}
