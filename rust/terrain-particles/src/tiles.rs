use crate::terrain::{CHUNK_SIDE, ColorBand, Grid, heights_valid, normalize};
use crate::{Error, Mesh, Vertex};
use std::collections::HashMap;
use std::ops::Range;

const SIDE: usize = CHUNK_SIDE + 1;
const HALO_SIDE: usize = CHUNK_SIDE + 3;
pub const SMOOTH_WORD_COUNT: usize = 2 * SIDE + 5 * (SIDE * SIDE).div_ceil(2);
const MAX_QUADS: usize = CHUNK_SIDE * CHUNK_SIDE * 5;
const AO_BYTES: [u32; 4] = [140, 183, 221, 255];
const AO_WORD: u32 = u32::from_le_bytes([140, 183, 221, 255]);
const STRIP_CELLS: usize = 8;
const SMOOTH_INDEX_COUNT: usize = CHUNK_SIDE * CHUNK_SIDE * 6;
const STRIP_INDEX_COUNT: usize =
    CHUNK_SIDE / STRIP_CELLS * CHUNK_SIDE * (2 * (STRIP_CELLS + 1) + 1);
pub static FULL_INDICES: [u32; SMOOTH_INDEX_COUNT] = full_indices();
pub static STRIP_INDICES: [u16; STRIP_INDEX_COUNT] = strip_indices();
pub static QUAD_INDICES: [u16; MAX_QUADS * 6] = quad_indices();

const fn cell_indices(base: u32, row: u32) -> [u32; 6] {
    [
        base,
        base + row,
        base + 1,
        base + 1,
        base + row,
        base + row + 1,
    ]
}

const fn full_indices() -> [u32; SMOOTH_INDEX_COUNT] {
    let mut indices = [0; SMOOTH_INDEX_COUNT];
    let mut index = 0;
    while index < CHUNK_SIDE * CHUNK_SIDE {
        let base = (index / CHUNK_SIDE * SIDE + index % CHUNK_SIDE) as u32;
        let cell = cell_indices(base, SIDE as u32);
        let mut i = 0;
        while i < cell.len() {
            indices[index * cell.len() + i] = cell[i];
            i += 1;
        }
        index += 1;
    }
    indices
}

const fn strip_indices() -> [u16; STRIP_INDEX_COUNT] {
    let mut indices = [0; STRIP_INDEX_COUNT];
    let (mut slot, mut x) = (0, 0);
    while x < CHUNK_SIDE {
        let mut z = 0;
        while z < CHUNK_SIDE {
            let mut i = x;
            while i <= x + STRIP_CELLS {
                let a = (z * SIDE + i) as u16;
                indices[slot] = a;
                indices[slot + 1] = a + SIDE as u16;
                slot += 2;
                i += 1;
            }
            indices[slot] = u16::MAX;
            slot += 1;
            z += 1;
        }
        x += STRIP_CELLS;
    }
    indices
}

const fn quad_indices() -> [u16; MAX_QUADS * 6] {
    let mut indices = [0; MAX_QUADS * 6];
    let mut quad = 0;
    while quad < MAX_QUADS {
        let a = (quad * 4) as u16;
        let slot = quad * 6;
        indices[slot] = a;
        indices[slot + 1] = a + 1;
        indices[slot + 2] = a + 2;
        indices[slot + 3] = a;
        indices[slot + 4] = a + 2;
        indices[slot + 5] = a + 3;
        quad += 1;
    }
    indices
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TileEntry {
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub triangles: usize,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlockEntry {
    Mesh(TileEntry),
    Packed(TileEntry),
}

pub struct Tile<'a> {
    grid: &'a Grid<'a>,
    x: Range<usize>,
    z: Range<usize>,
}

pub struct TileScratch {
    halo: [f32; HALO_SIDE * HALO_SIDE],
    quads: Vec<Quad>,
    palette: Palette,
}

impl Default for TileScratch {
    fn default() -> Self {
        Self {
            halo: [0.0; HALO_SIDE * HALO_SIDE],
            quads: Vec::new(),
            palette: Palette::default(),
        }
    }
}

impl<'a> Tile<'a> {
    pub fn new(grid: &'a Grid<'a>, chunk: usize) -> Result<Self, Error> {
        if chunk >= grid.chunk_count() {
            return Err(Error::InvalidDimensions);
        }
        let tile = Self::at(grid, chunk);
        if !grid.heights_validated && !tile.valid_halo() {
            return Err(Error::InvalidData);
        }
        Ok(tile)
    }

    fn at(grid: &'a Grid<'a>, chunk: usize) -> Self {
        let chunks_x = grid.chunks_x();
        let left = chunk % chunks_x * CHUNK_SIDE;
        let back = chunk / chunks_x * CHUNK_SIDE;
        Self {
            grid,
            x: left..(left + CHUNK_SIDE).min(grid.width),
            z: back..(back + CHUNK_SIDE).min(grid.depth),
        }
    }

    pub fn x(&self) -> Range<usize> {
        self.x.clone()
    }

    pub fn z(&self) -> Range<usize> {
        self.z.clone()
    }

    pub fn full_smooth(&self) -> bool {
        !self.grid.blocks && self.x.len() == CHUNK_SIDE && self.z.len() == CHUNK_SIDE
    }

    pub fn halo_height(&self, x: i32, z: i32) -> Option<f32> {
        if !(self.x.start as i32 - 1..=self.x.end as i32 + 1).contains(&x)
            || !(self.z.start as i32 - 1..=self.z.end as i32 + 1).contains(&z)
        {
            return None;
        }
        let x = x.clamp(0, self.grid.width as i32) as usize;
        let z = z.clamp(0, self.grid.depth as i32) as usize;
        self.grid.sample(x, z)
    }

    fn valid_halo(&self) -> bool {
        let grid = self.grid;
        let first = self.x.start.saturating_sub(1);
        let last = (self.x.end + 1).min(grid.width);
        (self.z.start.saturating_sub(1)..=(self.z.end + 1).min(grid.depth)).all(|z| {
            let row = z * (grid.width + 1);
            heights_valid(&grid.heights[row + first..=row + last])
        })
    }

    fn load_halo(&self, out: &mut [f32; HALO_SIDE * HALO_SIDE]) {
        let grid = self.grid;
        let stride = self.x.len() + 3;
        let first = self.x.start.saturating_sub(1);
        let last = (self.x.end + 1).min(grid.width);
        let pad_left = usize::from(self.x.start == 0);
        let pad_right = usize::from(self.x.end == grid.width);
        for (z, row) in out[..stride * (self.z.len() + 3)]
            .chunks_exact_mut(stride)
            .enumerate()
        {
            let source = (self.z.start + z).saturating_sub(1).min(grid.depth) * (grid.width + 1);
            row[pad_left..stride - pad_right]
                .copy_from_slice(&grid.heights[source + first..=source + last]);
            row[0] = row[pad_left];
            row[stride - 1] = row[stride - 1 - pad_right];
        }
        if grid.blocks {
            for height in &mut out[..stride * (self.z.len() + 3)] {
                *height = grid.elevation(*height);
            }
        }
    }

    pub fn mesh(&self, scratch: &mut TileScratch, mesh: &mut Mesh) -> Result<(), Error> {
        if self.grid.blocks {
            self.make_quads(scratch);
            return self.mesh_quads(&scratch.quads, mesh);
        }
        self.load_halo(&mut scratch.halo);
        mesh.vertices.clear();
        mesh.indices.clear();
        mesh.vertices
            .reserve((self.x.len() + 1) * (self.z.len() + 1));
        self.smooth_vertices(&scratch.halo, |vertex| mesh.vertices.push(vertex));
        if self.full_smooth() {
            mesh.indices.extend_from_slice(&FULL_INDICES);
        } else {
            mesh.indices.reserve(self.x.len() * self.z.len() * 6);
            let row = self.x.len() as u32 + 1;
            for z in 0..self.z.len() as u32 {
                for x in 0..self.x.len() as u32 {
                    mesh.indices.extend(cell_indices(z * row + x, row));
                }
            }
        }
        mesh.compute_bounds();
        Ok(())
    }

    fn horizontal_spacing(&self) -> [f32; SIDE] {
        let grid = self.grid;
        let cell = grid.cell;
        let mut dx = [cell * 2.0; SIDE];
        if self.x.start == 0 {
            dx[0] = cell;
        }
        if self.x.end == grid.width {
            dx[self.x.len()] = cell;
        }
        dx
    }

    fn smooth_vertices(&self, halo: &[f32], mut visit: impl FnMut(Vertex)) {
        let grid = self.grid;
        let stride = self.x.len() + 3;
        let cell = grid.cell;
        let dx = self.horizontal_spacing();
        for (z, j) in (self.z.start..=self.z.end).enumerate() {
            let dz = if j == 0 || j == grid.depth {
                cell
            } else {
                cell * 2.0
            };
            let offset = z * stride + 1;
            let length = stride - 2;
            let back = &halo[offset..offset + length];
            let row = &halo[offset + stride - 1..offset + 2 * stride - 1];
            let front = &halo[offset + 2 * stride..offset + 2 * stride + length];
            let pos_z = grid.origin[1] + j as f32 * cell;
            for (i, ((neighbors, dx), (&back, &front))) in row
                .windows(3)
                .zip(dx)
                .zip(back.iter().zip(front))
                .enumerate()
            {
                let h = neighbors[1];
                let n = normalize([(neighbors[0] - neighbors[2]) / dx, 1.0, (back - front) / dz]);
                let pos_x = grid.origin[0] + (self.x.start + i) as f32 * cell;
                visit(Vertex::new([pos_x, h, pos_z], n, grid.color(h, n[1])));
            }
        }
    }

    pub fn append_smooth(
        &self,
        scratch: &mut TileScratch,
        words: &mut Vec<u32>,
    ) -> Result<TileEntry, Error> {
        if self.grid.blocks {
            return Err(Error::InvalidData);
        }
        let offset = check_word_range(words.len(), self.smooth_word_count())?;
        Ok(self.append_smooth_at(scratch, words, offset))
    }

    pub fn smooth_word_count(&self) -> usize {
        let (width, depth) = (self.x.len() + 1, self.z.len() + 1);
        width + depth + 5 * (width * depth).div_ceil(2)
    }

    fn append_smooth_at(
        &self,
        scratch: &mut TileScratch,
        words: &mut Vec<u32>,
        offset: u32,
    ) -> TileEntry {
        let start = words.len();
        words.resize(start + self.smooth_word_count(), 0);
        self.write_smooth_at(scratch, &mut words[start..], offset)
    }

    pub fn write_smooth(
        &self,
        scratch: &mut TileScratch,
        words: &mut [u32],
    ) -> Result<TileEntry, Error> {
        if self.grid.blocks || words.len() != self.smooth_word_count() {
            return Err(Error::InvalidData);
        }
        Ok(self.write_smooth_at(scratch, words, 0))
    }

    fn write_smooth_at(
        &self,
        scratch: &mut TileScratch,
        words: &mut [u32],
        offset: u32,
    ) -> TileEntry {
        self.load_halo(&mut scratch.halo);
        let grid = self.grid;
        let width = self.x.len() + 1;
        let (xs, words) = words.split_at_mut(width);
        let (zs, words) = words.split_at_mut(self.z.len() + 1);
        for (out, i) in xs.iter_mut().zip(self.x.start..=self.x.end) {
            *out = grid.point(i, 0.0, 0)[0].to_bits();
        }
        for (out, j) in zs.iter_mut().zip(self.z.start..=self.z.end) {
            *out = grid.point(0, 0.0, j)[2].to_bits();
        }
        let mut pairs = words.as_chunks_mut::<5>().0.iter_mut();
        let stride = width + 2;
        let cell = grid.cell;
        let dx = self.horizontal_spacing();
        let mut normals = [0; SIDE];
        let mut ups = [0.0; SIDE];
        let mut colors = [0; SIDE];
        let mut band = ColorBand::default();
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut first = None;
        for (z, j) in (self.z.start..=self.z.end).enumerate() {
            let dz = if j == 0 || j == grid.depth {
                cell
            } else {
                cell * 2.0
            };
            let back = &scratch.halo[z * stride + 1..][..width];
            let row = &scratch.halo[(z + 1) * stride..][..stride];
            let front = &scratch.halo[(z + 2) * stride + 1..][..width];
            for (((normal, up), (&left, &right)), ((&back, &front), &dx)) in normals
                .iter_mut()
                .zip(ups.iter_mut())
                .zip(row.iter().zip(&row[2..]))
                .zip(back.iter().zip(front).zip(&dx))
            {
                let [nx, ny, nz] = normalize([(left - right) / dx, 1.0, (back - front) / dz]);
                *normal = normal_byte(nx) | normal_byte(ny) << 8 | normal_byte(nz) << 16;
                *up = ny;
            }
            let heights = &row[1..width + 1];
            grid.smooth_colors(heights, &ups[..width], &mut colors[..width], &mut band);
            for ((&height, &normal), &color) in heights.iter().zip(&normals).zip(&colors) {
                (low, high) = terrain_range(low, high, height);
                let vertex = [height.to_bits(), normal, color];
                if let Some(first) = first.take() {
                    if let Some(out) = pairs.next() {
                        *out = pack_pair(first, vertex);
                    }
                } else {
                    first = Some(vertex);
                }
            }
        }
        if let (Some(last), Some(out)) = (first, pairs.next()) {
            *out = pack_pair(last, last);
        }
        self.entry(low, high, self.x.len() * self.z.len() * 2, offset)
    }

    pub fn changed_smooth_rows(
        &self,
        original: &[f32],
        visit: impl FnMut(Range<usize>),
    ) -> Result<(), Error> {
        if !self.full_smooth() || original.len() != self.grid.heights.len() {
            return Err(Error::InvalidDimensions);
        }
        self.visit_changed_rows(original, visit);
        Ok(())
    }

    fn visit_changed_rows(&self, original: &[f32], mut visit: impl FnMut(Range<usize>)) {
        let columns = self.grid.width + 1;
        let current = self.grid.heights;
        for j in self.z.start..=self.z.end {
            let row = j * columns;
            let back = j.saturating_sub(1) * columns;
            let front = (j + 1).min(self.grid.depth) * columns;
            let mut changed = None;
            for i in self.x.start..=self.x.end {
                let positions = [
                    row + i,
                    row + i.saturating_sub(1),
                    row + (i + 1).min(self.grid.width),
                    back + i,
                    front + i,
                ];
                if positions.into_iter().any(|at| current[at] != original[at]) {
                    let at = (j - self.z.start) * SIDE + i - self.x.start;
                    let range: &mut Range<usize> = changed.get_or_insert(at..at + 1);
                    range.end = at + 1;
                }
            }
            if let Some(range) = changed {
                visit(range);
            }
        }
    }

    pub fn append_edit(
        &self,
        original: &[f32],
        source: u32,
        packed: &[u32],
        offset: usize,
        edits: &mut Vec<u32>,
    ) -> Result<(), Error> {
        if !self.full_smooth() || original.len() != self.grid.heights.len() {
            return Err(Error::InvalidDimensions);
        }
        let end = offset
            .checked_add(SMOOTH_WORD_COUNT)
            .ok_or(Error::IndexOverflow)?;
        let packed = packed.get(offset..end).ok_or(Error::InvalidData)?;
        let header = edits.len();
        check_word_range(header, 1 + SIDE + 5 * SIDE * SIDE.div_ceil(2))?;
        edits.push(source);
        edits.resize(header + 1 + SIDE, 0);
        self.visit_changed_rows(original, |range| {
            let x = range.start % SIDE;
            let z = range.start / SIDE;
            let end = x + range.len();
            edits[header + 1 + z] = (x | end << 6 | (edits.len() - header) << 12) as u32;
            let first = 2 * SIDE + range.start / 2 * 5;
            let last = 2 * SIDE + range.end.div_ceil(2) * 5;
            edits.extend_from_slice(&packed[first..last]);
        });
        Ok(())
    }

    #[inline(never)]
    fn make_quads(&self, scratch: &mut TileScratch) {
        self.load_halo(&mut scratch.halo);
        let TileScratch { halo, quads, .. } = scratch;
        let mut tops = [0.0; CHUNK_SIDE * CHUNK_SIDE];
        let mut keys = [0; CHUNK_SIDE * CHUNK_SIDE];
        let width = self.x.len();
        let depth = self.z.len();
        let stride = width + 3;
        let bottom = (depth + 1) * stride;
        if self.z.start == 0 {
            halo[..stride].fill(f32::NEG_INFINITY);
        }
        if self.z.end == self.grid.depth {
            halo[bottom..bottom + stride].fill(f32::NEG_INFINITY);
        }
        for row in (0..=bottom).step_by(stride) {
            if self.x.start == 0 {
                halo[row] = f32::NEG_INFINITY;
            }
            if self.x.end == self.grid.width {
                halo[row + width + 1] = f32::NEG_INFINITY;
            }
        }
        quads.clear();
        quads.reserve(width * depth);
        for j in 0..depth {
            let row = (j + 1) * stride + 1;
            for i in 0..width {
                let at = row + i;
                let [left, h, right] = [halo[at - 1], halo[at], halo[at + 1]];
                let [back_left, back, back_right] = [
                    halo[at - stride - 1],
                    halo[at - stride],
                    halo[at - stride + 1],
                ];
                let [front_left, front, front_right] = [
                    halo[at + stride - 1],
                    halo[at + stride],
                    halo[at + stride + 1],
                ];
                let index = j * width + i;
                tops[index] = h;
                let neighbors = [
                    left,
                    right,
                    back,
                    front,
                    back_left,
                    back_right,
                    front_left,
                    front_right,
                ];
                if neighbors.into_iter().all(|other| other == h) {
                    keys[index] = 0xff;
                    continue;
                }
                keys[index] = level(left > h, back > h, back_left > h)
                    | level(left > h, front > h, front_left > h) << 2
                    | level(right > h, front > h, front_right > h) << 4
                    | level(right > h, back > h, back_right > h) << 6;
                for (low, from, to, start, end, face) in [
                    (left, front_left, back_left, [i, j + 1], [i, j], Face::Left),
                    (
                        right,
                        back_right,
                        front_right,
                        [i + 1, j],
                        [i + 1, j + 1],
                        Face::Right,
                    ),
                    (back, back_left, back_right, [i, j], [i + 1, j], Face::Back),
                    (
                        front,
                        front_right,
                        front_left,
                        [i + 1, j + 1],
                        [i, j + 1],
                        Face::Front,
                    ),
                ] {
                    if let Some(levels) = wall(h, low, from, to) {
                        quads.push(Quad {
                            start,
                            end,
                            top: h,
                            bottom: low,
                            face,
                            levels,
                        });
                    }
                }
            }
        }
        merge_rows(
            width,
            depth,
            |left, right| keys[left] == keys[right] && tops[left] == tops[right],
            |i, j, w, h| {
                let cell = j * width + i;
                quads.push(Quad {
                    start: [i, j],
                    end: [i + w, j + h],
                    top: tops[cell],
                    bottom: tops[cell],
                    face: Face::Top,
                    levels: keys[cell],
                });
            },
        );
    }

    fn mesh_quads(&self, quads: &[Quad], mesh: &mut Mesh) -> Result<(), Error> {
        mesh.vertices.clear();
        mesh.indices.clear();
        mesh.vertices.reserve(quads.len() * 4);
        mesh.indices.reserve(quads.len() * 6);
        for quad in quads {
            let [x0, z0] = [self.x.start + quad.start[0], self.z.start + quad.start[1]];
            let [x1, z1] = [self.x.start + quad.end[0], self.z.start + quad.end[1]];
            let top = quad.face == Face::Top;
            let color = self.grid.color(quad.top, if top { 1.0 } else { 0.0 }) & 0x00ff_ffff;
            let point = |x, height, z, shift| {
                let ao = (quad.levels >> shift) & 3_u8;
                let position = self.grid.point(x, height, z);
                Vertex::from_packed(
                    position,
                    quad.face.normal(),
                    color | AO_BYTES[usize::from(ao)] << 24,
                )
            };
            mesh.quad_vertices(
                [
                    point(x0, quad.top, z0, 0),
                    point(if top { x0 } else { x1 }, quad.top, z1, 2),
                    point(x1, quad.bottom, z1, 4),
                    point(if top { x1 } else { x0 }, quad.bottom, z0, 6),
                ],
                false,
            )?;
        }
        mesh.compute_bounds();
        Ok(())
    }

    pub fn block_entry(
        &self,
        scratch: &mut TileScratch,
        words: &mut Vec<u32>,
        mesh: &mut Mesh,
    ) -> Result<BlockEntry, Error> {
        if !self.grid.blocks {
            return Err(Error::InvalidData);
        }
        self.make_quads(scratch);
        let TileScratch { quads, palette, .. } = scratch;
        if quads.len() <= 3 {
            self.mesh_quads(quads, mesh)?;
            return Ok(BlockEntry::Mesh(TileEntry {
                lo: mesh.lo,
                hi: mesh.hi,
                triangles: mesh.triangles(),
                offset: 0,
            }));
        }
        let palette_offset = 2 * SIDE + 2 + quads.len() * 2;
        let offset = check_word_range(words.len(), palette_offset + 3 * HALO_SIDE * HALO_SIDE)?;
        words.reserve(palette_offset);
        let grid = self.grid;
        words.extend(
            (self.x.start..self.x.start + SIDE).map(|i| grid.point(i, 0.0, 0)[0].to_bits()),
        );
        words.extend(
            (self.z.start..self.z.start + SIDE).map(|j| grid.point(0, 0.0, j)[2].to_bits()),
        );
        words.extend([AO_WORD, palette_offset as u32]);
        palette.clear();
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for quad in quads.iter() {
            let [x0, z0] = quad.start;
            let [x1, z1] = quad.end;
            let a = (x0 | z0 << 6) as u32;
            let c = (x1 | z1 << 6) as u32;
            words.push(a | c << 12 | (quad.face as u32) << 24);
            let first = palette.index(quad.top, grid);
            let second = palette.index(quad.bottom, grid);
            words.push(first | second << 11 | u32::from(quad.levels) << 24);
            if quad.bottom < low {
                low = quad.bottom;
            }
            if high <= quad.top {
                high = quad.top;
            }
        }
        words.extend_from_slice(&palette.words);
        Ok(BlockEntry::Packed(self.entry(
            low,
            high,
            quads.len() * 2,
            offset,
        )))
    }

    fn entry(&self, low: f32, high: f32, triangles: usize, offset: u32) -> TileEntry {
        TileEntry {
            lo: self.grid.point(self.x.start, low, self.z.start),
            hi: self.grid.point(self.x.end, high, self.z.end),
            triangles,
            offset,
        }
    }
}

pub fn append_smooth_page(
    grid: &Grid<'_>,
    chunks: Range<usize>,
    scratch: &mut TileScratch,
    words: &mut Vec<u32>,
    entries: &mut Vec<TileEntry>,
) -> Result<(), Error> {
    if grid.blocks {
        return Err(Error::InvalidData);
    }
    if chunks.start > chunks.end || chunks.end > grid.chunk_count() {
        return Err(Error::InvalidDimensions);
    }
    if !grid.heights_validated
        && !chunks
            .clone()
            .all(|chunk| Tile::at(grid, chunk).valid_halo())
    {
        return Err(Error::InvalidData);
    }
    let mut offset = check_word_range(words.len(), chunks.len() * SMOOTH_WORD_COUNT)?;
    words.reserve(chunks.len() * SMOOTH_WORD_COUNT);
    entries.reserve(chunks.len());
    for chunk in chunks {
        let tile = Tile::at(grid, chunk);
        entries.push(tile.append_smooth_at(scratch, words, offset));
        offset += tile.smooth_word_count() as u32;
    }
    Ok(())
}

fn check_word_range(offset: usize, count: usize) -> Result<u32, Error> {
    offset
        .checked_add(count)
        .and_then(|end| u32::try_from(end).ok())
        .ok_or(Error::IndexOverflow)?;
    Ok(offset as u32)
}

fn terrain_range(low: f32, high: f32, height: f32) -> (f32, f32) {
    (
        if height < low { height } else { low },
        if high <= height { height } else { high },
    )
}

#[inline]
fn normal_byte(side: f32) -> u32 {
    const F32_INTEGER_ROUNDING_BIAS: f32 = 8_388_608.0;
    let value = side.clamp(-1.0, 1.0) * 127.0;
    let magnitude = value.abs();
    let shifted = magnitude + F32_INTEGER_ROUNDING_BIAS;
    let fraction = magnitude - (shifted - F32_INTEGER_ROUNDING_BIAS);
    let rounded = shifted.to_bits() + u32::from(fraction == 0.5);
    let sign = ((value.to_bits() as i32) >> 31) as u32;
    (rounded ^ sign).wrapping_sub(sign) & 255
}

fn pack_pair([ay, an, ac]: [u32; 3], [by, bn, bc]: [u32; 3]) -> [u32; 5] {
    [
        ay,
        an | ac << 24,
        (ac >> 8 & 0xffff) | by << 16,
        by >> 16 | bn << 16,
        bn >> 16 | bc << 8,
    ]
}

#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
enum Face {
    Top,
    Right,
    Left,
    Front,
    Back,
}

impl Face {
    fn normal(self) -> u32 {
        match self {
            Self::Top => 0x007f00,
            Self::Right => 0x00007f,
            Self::Left => 0x000081,
            Self::Front => 0x7f0000,
            Self::Back => 0x810000,
        }
    }
}

struct Quad {
    start: [usize; 2],
    end: [usize; 2],
    top: f32,
    bottom: f32,
    face: Face,
    levels: u8,
}

struct Palette {
    words: Vec<u32>,
    indices: HashMap<u32, u32>,
    recent: [u64; 64],
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            words: Vec::new(),
            indices: HashMap::new(),
            recent: [u64::MAX; 64],
        }
    }
}

impl Palette {
    fn clear(&mut self) {
        self.words.clear();
        self.indices.clear();
        self.recent.fill(u64::MAX);
    }

    fn index(&mut self, height: f32, grid: &Grid<'_>) -> u32 {
        let bits = height.to_bits();
        let slot = (bits.wrapping_mul(0x9e37_79b1) >> 26) as usize;
        let known = self.recent[slot];
        if (known >> 32) as u32 == bits {
            return known as u32;
        }
        let next = self.indices.len() as u32;
        let index = *self.indices.entry(bits).or_insert_with(|| {
            self.words
                .extend([bits, grid.color(height, 1.0), grid.color(height, 0.0)]);
            next
        });
        self.recent[slot] = u64::from(bits) << 32 | u64::from(index);
        index
    }
}

fn level(a: bool, b: bool, diagonal: bool) -> u8 {
    if a && b {
        0
    } else {
        3 - u8::from(a) - u8::from(b) - u8::from(diagonal)
    }
}

fn wall(top: f32, low: f32, from: f32, to: f32) -> Option<u8> {
    if low < top && low.is_finite() {
        Some(
            level(from >= top, false, from > top)
                | level(to >= top, false, to > top) << 2
                | level(to > low, true, to >= low) << 4
                | level(from > low, true, from >= low) << 6,
        )
    } else {
        None
    }
}

fn merge_rows(
    width: usize,
    depth: usize,
    same: impl Fn(usize, usize) -> bool,
    mut visit: impl FnMut(usize, usize, usize, usize),
) {
    let mut open = [(1_u32 << (width - 1) << 1).wrapping_sub(1); CHUNK_SIDE];
    for j in 0..depth {
        while open[j] != 0 {
            let i = open[j].trailing_zeros() as usize;
            let start = j * width + i;
            let length = (!(open[j] >> i)).trailing_zeros() as usize;
            let (mut w, mut h) = (1, 1);
            while w < length && same(start + w, start) {
                w += 1;
            }
            let run = (u32::MAX >> (CHUNK_SIDE - w)) << i;
            open[j] &= !run;
            while j + h < depth && open[j + h] & run == run {
                let first = start + h * width;
                if !(first..first + w).all(|other| same(other, start)) {
                    break;
                }
                open[j + h] &= !run;
                h += 1;
            }
            visit(i, j, w, h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AO_WORD, BlockEntry, Grid, SIDE, SMOOTH_WORD_COUNT, Tile, TileEntry, TileScratch,
        append_smooth_page, normal_byte,
    };
    use crate::terrain::{Brush, ColorStop, GridParams, sculpt};
    use crate::{Error, Mesh, Vertex};

    fn params(width: usize, depth: usize, blocks: bool) -> GridParams<'static> {
        GridParams {
            width,
            depth,
            cell: 0.5,
            step: 0.5,
            blocks,
            stops: &[],
            steep: None,
        }
    }

    #[test]
    fn terrain_tiles_clamp_halo_on_thin_partial_chunks() -> Result<(), Error> {
        for (width, depth) in [(1, 37), (37, 1)] {
            let heights: Vec<_> = (0..(width + 1) * (depth + 1))
                .map(|i| i as f32 * 0.25)
                .collect();
            let grid = Grid::new(params(width, depth, false), &heights)?;
            let mut mesh = Mesh::default();
            let mut scratch = TileScratch::default();
            assert!(matches!(
                Tile::new(&grid, grid.chunk_count()),
                Err(Error::InvalidDimensions)
            ));
            for index in 0..grid.chunk_count() {
                let tile = Tile::new(&grid, index)?;
                assert!(!tile.full_smooth());
                tile.mesh(&mut scratch, &mut mesh)?;
                assert!(mesh.is_valid_for_upload());
                assert_eq!(
                    mesh.vertices.len(),
                    (tile.x().len() + 1) * (tile.z().len() + 1)
                );
                assert_eq!(mesh.triangles(), tile.x().len() * tile.z().len() * 2);
                for z in tile.z().start as i32 - 1..=tile.z().end as i32 + 1 {
                    for x in tile.x().start as i32 - 1..=tile.x().end as i32 + 1 {
                        assert_eq!(
                            tile.halo_height(x, z),
                            grid.raw(
                                x.clamp(0, width as i32) as usize,
                                z.clamp(0, depth as i32) as usize
                            )
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn terrain_block_entry_preserves_greedy_fallback_and_palette_indices() -> Result<(), Error> {
        let flat = Grid::new(params(8, 8, true), &[2.0; 81])?;
        let mut mesh = Mesh::default();
        let mut scratch = TileScratch::default();
        let mut words = vec![555];
        let entry = Tile::new(&flat, 0)?.block_entry(&mut scratch, &mut words, &mut mesh)?;
        assert!(matches!(
            entry,
            BlockEntry::Mesh(TileEntry { triangles: 2, .. })
        ));
        assert_eq!(words, [555]);
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.vertices[0].color, 0xffff_ffff);

        let varied: Vec<_> = (0..81).map(|i| (i % 7) as f32 * 0.5).collect();
        let grid = Grid::new(params(8, 8, true), &varied)?;
        let tile = Tile::new(&grid, 0)?;
        let entry = tile.block_entry(&mut scratch, &mut words, &mut mesh)?;
        let BlockEntry::Packed(entry) = entry else {
            return Err(Error::InvalidData);
        };
        assert_eq!(entry.offset, 1);
        tile.mesh(&mut scratch, &mut mesh)?;
        assert_eq!(entry.triangles, mesh.triangles());
        let packed = &words[1..];
        let palette_start = packed[2 * SIDE + 1] as usize;
        let palette = &packed[palette_start..];
        assert_eq!(palette.len(), 3 * 7);
        let (quads, []) = packed[2 * SIDE + 2..palette_start].as_chunks::<2>() else {
            return Err(Error::InvalidData);
        };
        let (vertices, []) = mesh.vertices.as_chunks::<4>() else {
            return Err(Error::InvalidData);
        };
        for (quad, vertices) in quads.iter().zip(vertices) {
            let top = (quad[1] & 0x7ff) as usize;
            let bottom = ((quad[1] >> 11) & 0x7ff) as usize;
            assert_eq!(palette[3 * top], vertices[0].position[1].to_bits());
            assert_eq!(palette[3 * bottom], vertices[2].position[1].to_bits());
            for (index, vertex) in vertices.iter().enumerate() {
                let ao = (quad[1] >> (24 + index * 2)) & 3;
                assert_eq!(vertex.color >> 24, (AO_WORD >> (ao * 8)) & 255);
            }
        }
        Ok(())
    }

    fn unpack(words: &[u32], index: usize) -> [u32; 3] {
        let offset = index / 2 * 5;
        let [ay, a, ab, b, bc] = std::array::from_fn(|i| words[offset + i]);
        if index.is_multiple_of(2) {
            [ay, a & 0xffffff, a >> 24 | (ab & 0xffff) << 8]
        } else {
            [ab >> 16 | b << 16, b >> 16 | (bc & 255) << 16, bc >> 8]
        }
    }

    #[test]
    fn terrain_normal_bytes_match_mesh_around_signed_rounding_boundaries() {
        let verify = |value| {
            assert_eq!(
                normal_byte(value),
                Vertex::pack_normal([value, 0.0, 0.0]),
                "{value:?}"
            );
        };
        for value in [-1.0, -0.0, 0.0, 1.0] {
            verify(value);
        }
        for integer in -127..127 {
            let boundary = (integer as f32 + 0.5) / 127.0;
            let mut value = boundary;
            for _ in 0..4 {
                value = value.next_down();
            }
            for _ in 0..9 {
                verify(value);
                value = value.next_up();
            }
        }
    }

    #[test]
    fn terrain_packed_rows_match_mesh_across_partial_tiles_and_color_stops() -> Result<(), Error> {
        let stops = [
            ColorStop {
                height: -2.0,
                color: 0xff09_c102,
            },
            ColorStop {
                height: 0.0,
                color: 0xffe6_30a4,
            },
            ColorStop {
                height: 3.0,
                color: 0xff10_3370,
            },
        ];
        let mut samples = vec![-5.0, -0.0, 0.0, 4.0];
        for stop in stops {
            samples.extend([stop.height.next_down(), stop.height, stop.height.next_up()]);
        }
        let mut scratch = TileScratch::default();
        let mut mesh = Mesh::default();
        let mut words = Vec::new();
        for (width, depth) in [(1, 37), (37, 1), (32, 32), (35, 39)] {
            let heights: Vec<_> = (0..(width + 1) * (depth + 1))
                .map(|index| samples[index % samples.len()])
                .collect();
            let params = GridParams {
                cell: 0.01,
                stops: &stops,
                steep: Some(0xff60_6b79),
                ..params(width, depth, false)
            };
            let grid = Grid::new(params, &heights)?;
            for chunk in 0..grid.chunk_count() {
                let tile = Tile::new(&grid, chunk)?;
                tile.mesh(&mut scratch, &mut mesh)?;
                words.clear();
                let entry = tile.append_smooth(&mut scratch, &mut words)?;
                let header = tile.x.len() + tile.z.len() + 2;
                assert_eq!(entry.lo.map(f32::to_bits), mesh.lo.map(f32::to_bits));
                assert_eq!(entry.hi.map(f32::to_bits), mesh.hi.map(f32::to_bits));
                for (index, vertex) in mesh.vertices.iter().enumerate() {
                    assert_eq!(
                        unpack(&words[header..], index),
                        [
                            vertex.position[1].to_bits(),
                            vertex.normal,
                            vertex.color & 0x00ff_ffff
                        ]
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn terrain_smooth_edit_reconstructs_both_sides_of_a_seam() -> Result<(), Error> {
        let params = params(64, 32, false);
        let original: Vec<_> = (0..65 * 33).map(|i| (i % 13) as f32 * 0.125).collect();
        let grid = Grid::new(params, &original)?;
        let mut scratch = TileScratch::default();
        let mut before = Vec::new();
        let mut entries = Vec::new();
        append_smooth_page(&grid, 0..2, &mut scratch, &mut before, &mut entries)?;
        assert_eq!(before.len(), 2 * SMOOTH_WORD_COUNT);
        assert_eq!(entries[1].offset as usize, SMOOTH_WORD_COUNT);
        let mut heights = original.clone();
        let mut dirty = Vec::new();
        sculpt(
            params,
            &mut heights,
            Brush {
                center: [0.0, 7.5],
                radius: 1.25,
                amount: 0.375,
                scale_y: 1.0,
                local_min: [-1.25, 6.25],
                local_max: [1.25, 8.75],
                world_x: [1.0, 0.0, 0.0, 0.0],
                world_z: [0.0, 0.0, 1.0, 0.0],
            },
            &mut dirty,
        )?;
        assert_eq!(dirty, [0, 1]);
        let grid = Grid::new(params, &heights)?;
        let mut after = vec![11, 22];
        entries.clear();
        append_smooth_page(&grid, 0..2, &mut scratch, &mut after, &mut entries)?;
        for chunk in dirty {
            let tile = Tile::new(&grid, chunk)?;
            let source = (chunk * SMOOTH_WORD_COUNT) as u32;
            let offset = entries[chunk].offset as usize;
            let mut edits = vec![777];
            assert_eq!(
                tile.append_edit(&original, source, &after, usize::MAX, &mut edits),
                Err(Error::IndexOverflow)
            );
            assert_eq!(edits, [777]);
            tile.append_edit(&original, source, &after, offset, &mut edits)?;
            let edits = &edits[1..];
            assert_eq!(edits[0], source);
            let mut changed = 0;
            for z in 0..SIDE {
                let header = edits[z + 1] as usize;
                let (first, last, patch) = (header & 63, header >> 6 & 63, header >> 12);
                for x in 0..SIDE {
                    let index = z * SIDE + x;
                    let recovered = if (first..last).contains(&x) {
                        changed += 1;
                        unpack(&edits[patch..], index - ((z * SIDE + first) & !1))
                    } else {
                        unpack(&before[source as usize + 2 * SIDE..], index)
                    };
                    assert_eq!(recovered, unpack(&after[offset + 2 * SIDE..], index));
                }
            }
            assert!((1..SIDE * SIDE / 4).contains(&changed));
        }
        Ok(())
    }
}
