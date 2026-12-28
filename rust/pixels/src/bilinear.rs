use std::{array, mem, ops::Range};

pub(super) const LANES: usize = 8;
const WHOLE_FLOATS: f32 = 12_582_912.;
pub(super) const LEVEL: f32 = 1. / 255.;

type Lane = [f32; LANES];
pub(super) type Colors = [Lane; 4];

struct Axis {
    cells: Vec<[usize; 2]>,
    weights: Vec<[f32; 2]>,
}

impl Axis {
    fn new(range: Range<i64>, scale: f32, start: f32, count: usize) -> Self {
        let last = (count as f32).next_down();
        let (cells, weights) = range
            .map(|at| {
                let at = (at as f32 + 0.5) * scale + start;
                let first = at - 0.5;
                let far = (at + 0.5) - (at + 0.5).floor();
                ([first, first + 1.].map(|cell| cell.max(0.).min(last) as usize), [1. - far, far])
            })
            .unzip();
        Self { cells, weights }
    }
}

#[derive(Default)]
struct Line {
    row: Option<usize>,
    opaque: bool,
    colors: Vec<[Colors; 2]>,
}

impl Line {
    fn read(&mut self, pixels: &[[u8; 4]], row: usize, cells: &[[usize; 2]]) {
        if self.row.replace(row) == Some(row) {
            return;
        }
        let mut alpha = 255;
        self.colors.clear();
        self.colors.extend(cells.chunks(LANES).map(|cells| {
            let mut sides = [[0; LANES]; 2];
            for (lane, cells) in cells.iter().enumerate() {
                for (side, cell) in sides.iter_mut().zip(cells) {
                    let pixel = pixels[*cell];
                    alpha &= pixel[3];
                    side[lane] = u32::from_le_bytes(pixel);
                }
            }
            array::from_fn(|side| array::from_fn(|channel| color(&sides[side], channel)))
        }));
        self.opaque = alpha == 255;
    }
}

#[inline(always)]
fn color(pixels: &[u32; LANES], channel: usize) -> Lane {
    array::from_fn(|i| (pixels[i] >> (channel * 8) & 255) as f32 * LEVEL)
}

#[inline(always)]
fn weights(across: &[Lane; 2], [d0, d1]: [f32; 2]) -> [Lane; 4] {
    [
        array::from_fn(|i| across[0][i] * d0),
        array::from_fn(|i| across[1][i] * d0),
        array::from_fn(|i| across[0][i] * d1),
        array::from_fn(|i| across[1][i] * d1),
    ]
}

#[inline(always)]
pub(super) fn blend_opaque(
    pixels: &mut [[u8; 4]; LANES],
    [above, below]: [&[Colors; 2]; 2],
    across: &[Lane; 2],
    down: [f32; 2],
) {
    let [w00, w10, w01, w11] = weights(across, down);
    if (0..LANES).fold(false, |leaves, i| leaves | (w00[i] + w10[i] + w01[i] + w11[i] != 1.)) {
        return blend(pixels, [above, below], across, down, 1., None);
    }
    let mut mixed = [0xff00_0000; LANES];
    for channel in 0..3 {
        for i in 0..LANES {
            let over = w00[i] * above[0][channel][i]
                + w10[i] * above[1][channel][i]
                + w01[i] * below[0][channel][i]
                + w11[i] * below[1][channel][i];
            let color = over.max(0.).min(1.);
            mixed[i] |= ((color * 255. + WHOLE_FLOATS).to_bits() & 255) << (channel * 8);
        }
    }
    *pixels = array::from_fn(|i| mixed[i].to_le_bytes());
}

#[inline(always)]
fn blend(
    pixels: &mut [[u8; 4]; LANES],
    [above, below]: [&[Colors; 2]; 2],
    across: &[Lane; 2],
    down: [f32; 2],
    opacity: f32,
    cover: Option<&Lane>,
) {
    let under = array::from_fn(|i| u32::from_le_bytes(pixels[i]));
    let is_clear = under.iter().fold(0u32, |acc, &v| acc | v) == 0;
    let (mut mixed, mut clear) = ([0; LANES], [0.; LANES]);
    let [w00, w10, w01, w11] = weights(across, down);
    if is_clear {
        for channel in 0..4 {
            let mut over: Lane = array::from_fn(|i| {
                (w00[i] * above[0][channel][i]
                    + w10[i] * above[1][channel][i]
                    + w01[i] * below[0][channel][i]
                    + w11[i] * below[1][channel][i])
                    * opacity
            });
            if let Some(cover) = cover {
                over = array::from_fn(|i| over[i] * cover[i]);
            }
            for i in 0..LANES {
                let color = over[i].max(0.).min(1.);
                mixed[i] |= ((color * 255. + WHOLE_FLOATS).to_bits() & 255) << (channel * 8);
            }
        }
        *pixels = array::from_fn(|i| mixed[i].to_le_bytes());
        return;
    }
    for channel in [3, 0, 1, 2] {
        let mut over: Lane = array::from_fn(|i| {
            (w00[i] * above[0][channel][i]
                + w10[i] * above[1][channel][i]
                + w01[i] * below[0][channel][i]
                + w11[i] * below[1][channel][i])
                * opacity
        });
        if let Some(cover) = cover {
            over = array::from_fn(|i| over[i] * cover[i]);
        }
        if channel == 3 {
            clear = array::from_fn(|i| 1. - over[i]);
        }
        let under = color(&under, channel);
        for i in 0..LANES {
            let color = (under[i] * clear[i] + over[i]).max(0.).min(1.);
            mixed[i] |= ((color * 255. + WHOLE_FLOATS).to_bits() & 255) << (channel * 8);
        }
    }
    *pixels = array::from_fn(|i| mixed[i].to_le_bytes());
}

pub(super) struct Bilinear {
    columns: Vec<[usize; 2]>,
    weights: Vec<[Lane; 2]>,
    top: i64,
    down: Axis,
}

#[derive(Default)]
pub(super) struct Lines([Line; 2]);

impl Bilinear {
    pub(super) fn new(
        columns: Range<i64>,
        rows: Range<i64>,
        [width, height]: [usize; 2],
        [sx, sy]: [f32; 2],
        [tx, ty]: [f32; 2],
    ) -> Self {
        let across = Axis::new(columns, sx, tx, width);
        let top = rows.start;
        let down = Axis::new(rows, sy, ty, height);
        let weights = across
            .weights
            .chunks(LANES)
            .map(|weights| {
                array::from_fn(|side| array::from_fn(|i| weights.get(i).map_or(0., |weights| weights[side])))
            })
            .collect();
        Self { columns: across.cells, weights, top, down }
    }

    pub(super) fn paint<'a>(
        &self,
        lines: &mut Lines,
        row: i64,
        source: impl Fn(usize) -> &'a [[u8; 4]],
        target: &mut [[u8; 4]],
        opacity: f32,
        covers: Option<&[u8]>,
    ) {
        let index = (row - self.top) as usize;
        let (cells, down) = (&self.down.cells[index], &self.down.weights[index]);
        let [above, below] = &mut lines.0;
        if below.row == Some(cells[0]) {
            mem::swap(above, below);
        }
        above.read(source(cells[0]), cells[0], &self.columns);
        let same_row = cells[0] == cells[1];
        if !same_row {
            below.read(source(cells[1]), cells[1], &self.columns);
        }
        let covers = covers.filter(|covers| covers.iter().any(|cover| *cover < 255));
        let opaque_row = opacity == 1. && covers.is_none() && above.opaque && (same_row || below.opaque);
        let (full, rest) = target.as_chunks_mut::<LANES>();
        if opaque_row {
            for (i, chunk) in full.iter_mut().enumerate() {
                let below = if same_row { &above.colors[i] } else { &below.colors[i] };
                blend_opaque(chunk, [&above.colors[i], below], &self.weights[i], *down);
            }
        } else {
            for (i, chunk) in full.iter_mut().enumerate() {
                let below = if same_row { &above.colors[i] } else { &below.colors[i] };
                let cover: Option<Lane> = covers.map(|covers| {
                    let covers = &covers[i * LANES..];
                    array::from_fn(|i| f32::from(covers[i]) / 255.)
                });
                blend(chunk, [&above.colors[i], below], &self.weights[i], *down, opacity, cover.as_ref());
            }
        }
        if !rest.is_empty() {
            let i = full.len();
            let below = if same_row { &above.colors[i] } else { &below.colors[i] };
            let cover: Option<Lane> = covers.map(|covers| {
                let covers = &covers[i * LANES..];
                array::from_fn(|i| covers.get(i).map_or(0., |cover| f32::from(*cover) / 255.))
            });
            let mut whole = [[0; 4]; LANES];
            whole[..rest.len()].copy_from_slice(rest);
            if opaque_row {
                blend_opaque(&mut whole, [&above.colors[i], below], &self.weights[i], *down);
            } else {
                blend(&mut whole, [&above.colors[i], below], &self.weights[i], *down, opacity, cover.as_ref());
            }
            rest.copy_from_slice(&whole[..rest.len()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bilinear, Lines};

    #[test]
    fn bilinear_clear_destination_matches_non_clear_path() {
        let src: Vec<[u8; 4]> = (0..16)
            .map(|i| [(i * 15) as u8, (i * 11) as u8, (i * 7) as u8, ((i * 16) + 15) as u8])
            .collect();
        let plan = Bilinear::new(0..19, 0..5, [4, 4], [4.0 / 19.0, 4.0 / 5.0], [0.0, 0.0]);
        let cover: Vec<u8> = (0..19).map(|i| ((i * 13) % 256) as u8).collect();
        for opacity in [1.0f32, 0.6] {
            for use_cover in [false, true] {
                let mut lines_clear = Lines::default();
                let mut lines_ref = Lines::default();
                for row in 0..5 {
                    let mut out_clear = vec![[0u8; 4]; 19];
                    plan.paint(
                        &mut lines_clear,
                        row,
                        |r| &src[r * 4..(r + 1) * 4],
                        &mut out_clear,
                        opacity,
                        use_cover.then_some(&cover),
                    );
                    let mut out_tail = vec![[0u8; 4]; 19];
                    out_tail[0] = [1, 2, 3, 4];
                    plan.paint(
                        &mut lines_ref,
                        row,
                        |r| &src[r * 4..(r + 1) * 4],
                        &mut out_tail,
                        opacity,
                        use_cover.then_some(&cover),
                    );
                    assert_eq!(&out_clear[8..], &out_tail[8..]);
                }
            }
        }
    }
}
