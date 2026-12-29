use super::rig::{LoomRigMatrix, LoomRigQuaternion, LoomRigVector};
use loom_render::scene_pictures::Terrain;
use loom_terrain_particles::Mesh;
use loom_terrain_particles::particles::{
    Bounds as ParticleBounds, Grid as ParticleGrid, valid_height,
};
use loom_terrain_particles::terrain::{
    Brush, ColorStop, Grid, GridParams, MAX_CELLS, MAX_COLOR_STOPS, Noise, sculpt_changes,
};
use loom_terrain_particles::tiles::{BlockEntry, SMOOTH_WORD_COUNT, Tile, TileEntry, TileScratch};

const MAX_PAGE_TILES: usize = 32;
const PARALLEL_SAMPLES: usize = 256 * 256;

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct LoomTerrainNoise {
    pub seed: u32,
    pub amplitude: f32,
    pub scale: f32,
    pub octaves: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct LoomTerrainGrid {
    pub width: u32,
    pub depth: u32,
    pub cell: f32,
    pub step: f32,
    pub blocks: u32,
    pub has_steep: u32,
    pub steep: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct LoomTerrainStop {
    pub height: f32,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct LoomTerrainEntry {
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub triangles: u32,
    pub offset: u32,
    pub length: u32,
    pub packed: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct LoomTerrainSource {
    pub chunk: u32,
    pub offset: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct LoomTerrainBrush {
    pub center: [f32; 2],
    pub radius: f32,
    pub amount: f32,
    pub scale_y: f32,
    pub local_min: [f32; 2],
    pub local_max: [f32; 2],
    pub world_x: [f32; 4],
    pub world_z: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct LoomTerrainHeightEdit {
    pub index: u32,
    pub height: f32,
}

const _: () = assert!(size_of::<LoomTerrainStop>() == 8);
const _: () = assert!(size_of::<LoomTerrainEntry>() == 40);
const _: () = assert!(size_of::<LoomTerrainSource>() == 8);
const _: () = assert!(size_of::<LoomTerrainHeightEdit>() == 8);

impl LoomTerrainGrid {
    fn params(self, stops: &[ColorStop]) -> GridParams<'_> {
        GridParams {
            width: self.width as usize,
            depth: self.depth as usize,
            cell: self.cell,
            step: self.step,
            blocks: self.blocks != 0,
            stops,
            steep: (self.has_steep != 0).then_some(self.steep),
        }
    }

    fn borrow<'a>(self, stops: &[LoomTerrainStop], heights: &'a [f32]) -> Option<Grid<'a>> {
        if stops.len() > MAX_COLOR_STOPS || self.blocks > 1 || self.has_steep > 1 {
            return None;
        }
        let mut decoded = [ColorStop {
            height: 0.0,
            color: 0,
        }; MAX_COLOR_STOPS];
        for (out, stop) in decoded.iter_mut().zip(stops) {
            *out = ColorStop {
                height: stop.height,
                color: stop.color,
            };
        }
        Grid::borrow_samples(self.params(&decoded[..stops.len()]), heights).ok()
    }
}

impl From<TileEntry> for LoomTerrainEntry {
    fn from(entry: TileEntry) -> Self {
        Self {
            lo: entry.lo,
            hi: entry.hi,
            triangles: entry.triangles as u32,
            offset: entry.offset,
            ..Self::default()
        }
    }
}

impl From<LoomTerrainNoise> for Noise {
    fn from(value: LoomTerrainNoise) -> Self {
        Self {
            seed: value.seed,
            amplitude: value.amplitude,
            scale: value.scale,
            octaves: value.octaves as usize,
        }
    }
}

pub fn height(noise: LoomTerrainNoise, x: f32, z: f32) -> f32 {
    Noise::from(noise).height(x, z).unwrap_or_default()
}

#[inline(always)]
pub fn contact(
    grid: LoomTerrainGrid,
    heights: &[f32],
    origin: LoomRigVector,
    direction: Option<LoomRigVector>,
) -> Option<LoomRigQuaternion> {
    if grid.blocks > 1 {
        return None;
    }
    let terrain = Terrain::borrow_samples(grid.params(&[]), heights).ok()?;
    let (distance, [x, y, z]) = match direction {
        Some(d) => terrain.ray(origin.into(), d.into()),
        None => terrain.surface(origin.x, origin.z),
    }?;
    Some([x, y, z, distance].into())
}

pub fn color(
    grid: LoomTerrainGrid,
    stops: &[LoomTerrainStop],
    heights: &[f32],
    height: f32,
    up: f32,
) -> Option<u32> {
    Some(grid.borrow(stops, heights)?.color(height, up))
}

pub(crate) fn make_heights(
    noise: LoomTerrainNoise,
    width: u32,
    depth: u32,
    cell: f32,
    output: &mut [f32],
) -> bool {
    let noise = Noise::from(noise);
    let (width, depth) = (width as usize, depth as usize);
    if output.len() <= PARALLEL_SAMPLES {
        return noise.heights(width, depth, cell, output).is_ok();
    }
    if width > MAX_CELLS || depth > MAX_CELLS || output.len() != (width + 1) * (depth + 1) {
        return false;
    }
    let middle = depth.div_ceil(2);
    let (top, bottom) = output.split_at_mut((width + 1) * middle);
    let (a, b) = super::together(
        || noise.heights_rows(width, depth, cell, 0..middle, top),
        || noise.heights_rows(width, depth, cell, middle..depth + 1, bottom),
    );
    a.is_ok() && b.is_ok()
}

pub(crate) fn sculpt(
    grid: LoomTerrainGrid,
    brush: LoomTerrainBrush,
    samples: &[f32],
    output: &mut [LoomTerrainHeightEdit],
    changed: &mut [u32],
) -> Option<(usize, usize)> {
    if grid.blocks > 1 {
        return None;
    }
    let mut dirty = Vec::new();
    let mut count = 0;
    sculpt_changes(
        grid.params(&[]),
        samples,
        Brush {
            center: brush.center,
            radius: brush.radius,
            amount: brush.amount,
            scale_y: brush.scale_y,
            local_min: brush.local_min,
            local_max: brush.local_max,
            world_x: brush.world_x,
            world_z: brush.world_z,
        },
        &mut dirty,
        |index, height| {
            if let Some(out) = output.get_mut(count) {
                *out = LoomTerrainHeightEdit {
                    index: index as u32,
                    height,
                };
            }
            count += 1;
        },
    )
    .ok()?;
    if count > output.len() {
        return None;
    }
    let changed = changed.get_mut(..dirty.len())?;
    for (out, index) in changed.iter_mut().zip(dirty) {
        *out = index as u32;
    }
    Some((count, changed.len()))
}

pub(crate) fn smooth_page(
    grid: LoomTerrainGrid,
    stops: &[LoomTerrainStop],
    indices: &[u32],
    samples: &[f32],
    mut output: &mut [u32],
    entries: &mut [LoomTerrainEntry],
) -> Option<()> {
    if indices.len() > MAX_PAGE_TILES || entries.len() != indices.len() {
        return None;
    }
    let grid = grid.borrow(stops, samples)?;
    let mut scratch = TileScratch::default();
    let mut offset = 0;
    for (&index, entry) in indices.iter().zip(entries) {
        let tile = Tile::new(&grid, index as usize).ok()?;
        let (words, tail) = output.split_at_mut_checked(tile.smooth_word_count())?;
        let bounds = tile.write_smooth(&mut scratch, words).ok()?;
        *entry = LoomTerrainEntry {
            offset,
            length: words.len() as u32,
            ..bounds.into()
        };
        offset += words.len() as u32;
        output = tail;
    }
    output.is_empty().then_some(())
}

pub(crate) fn edited_page(
    grid: LoomTerrainGrid,
    stops: &[LoomTerrainStop],
    sources: &[LoomTerrainSource],
    samples: &[f32],
    original: &[f32],
    entries: &mut [LoomTerrainEntry],
) -> Option<(Vec<u8>, bool)> {
    if entries.len() != sources.len() || sources.is_empty() || sources.len() > MAX_PAGE_TILES {
        return None;
    }
    let grid = grid.borrow(stops, samples)?;
    let mut scratch = TileScratch::default();
    let mut packed = Vec::with_capacity(sources.len() * SMOOTH_WORD_COUNT);
    let mut edits = Vec::new();
    let mut edit_entries = Vec::with_capacity(sources.len());
    for (source, entry) in sources.iter().zip(&mut *entries) {
        let tile = Tile::new(&grid, source.chunk as usize).ok()?;
        if !tile.full_smooth() {
            return None;
        }
        let bounds = tile.append_smooth(&mut scratch, &mut packed).ok()?;
        *entry = LoomTerrainEntry {
            length: SMOOTH_WORD_COUNT as u32,
            ..bounds.into()
        };
        if source.offset != u32::MAX {
            let offset = edits.len() as u32;
            tile.append_edit(
                original,
                source.offset,
                &packed,
                bounds.offset as usize,
                &mut edits,
            )
            .ok()?;
            edit_entries.push(LoomTerrainEntry {
                offset,
                length: edits.len() as u32 - offset,
                ..*entry
            });
        }
    }
    if edit_entries.len() == entries.len() && edits.len() < packed.len() * 3 / 4 {
        entries.copy_from_slice(&edit_entries);
        Some((super::to_bytes(edits)?, true))
    } else {
        Some((super::to_bytes(packed)?, false))
    }
}

pub(crate) fn mesh_entries(
    grid: LoomTerrainGrid,
    stops: &[LoomTerrainStop],
    indices: &[u32],
    samples: &[f32],
    packed: bool,
    entries: &mut [LoomTerrainEntry],
) -> Option<Vec<u8>> {
    if entries.len() != indices.len() || indices.len() > MAX_PAGE_TILES {
        return None;
    }
    let blocks = grid.blocks != 0;
    let grid = grid.borrow(stops, samples)?;
    let mut scratch = TileScratch::default();
    let mut mesh = Mesh::default();
    let mut output = Vec::new();
    for (&index, entry) in indices.iter().zip(entries) {
        let tile = Tile::new(&grid, index as usize).ok()?;
        let offset = output.len() as u32;
        let (bounds, packed) = if packed && blocks {
            match tile
                .block_entry(&mut scratch, &mut output, &mut mesh)
                .ok()?
            {
                BlockEntry::Mesh(bounds) => (bounds, false),
                BlockEntry::Packed(bounds) => (bounds, true),
            }
        } else {
            tile.mesh(&mut scratch, &mut mesh).ok()?;
            (
                TileEntry {
                    lo: mesh.lo,
                    hi: mesh.hi,
                    triangles: mesh.triangles(),
                    offset,
                },
                false,
            )
        };
        if !packed {
            output.extend(super::mesh_words(&mesh)?);
        }
        *entry = LoomTerrainEntry {
            offset,
            length: output.len() as u32 - offset,
            packed: u32::from(packed),
            ..bounds.into()
        };
    }
    super::to_bytes(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_terrain_particles::terrain::{CHUNK_SIDE, sculpt as sculpt_in_place};

    const STOPS: [LoomTerrainStop; 2] = [
        LoomTerrainStop {
            height: -2.0,
            color: 0xff00_40c0,
        },
        LoomTerrainStop {
            height: 9.0,
            color: 0xff60_f0d0,
        },
    ];
    const COLORS: [ColorStop; 2] = [
        ColorStop {
            height: -2.0,
            color: 0xff00_40c0,
        },
        ColorStop {
            height: 9.0,
            color: 0xff60_f0d0,
        },
    ];

    fn input(width: u32, depth: u32, blocks: bool) -> LoomTerrainGrid {
        LoomTerrainGrid {
            width,
            depth,
            cell: 1.0,
            step: 0.5,
            blocks: u32::from(blocks),
            has_steep: 0,
            steep: 0,
        }
    }

    #[test]
    fn contacts_read_only_the_samples_on_the_path() {
        let grid = input(2, 2, false);
        let mut heights = [1.; 9];
        let origin = LoomRigVector::from([0., 7., 0.]);
        let down = LoomRigVector::from([0., -1., 0.]);
        heights[0] = f32::NAN;
        assert!(contact(grid, &heights[..8], origin, Some(down)).is_none());
        let hit = contact(grid, &heights, origin, Some(down)).unwrap();
        assert_eq!([hit.x, hit.y, hit.z, hit.w], [0., 1., 0., 6.]);
        let hit = contact(grid, &heights, origin, None).unwrap();
        assert_eq!([hit.x, hit.y, hit.z, hit.w], [0., 1., 0., 1.]);
        heights[4] = f32::INFINITY;
        assert!(contact(grid, &heights, origin, Some(down)).is_none());
        assert!(contact(grid, &heights, origin, None).is_none());
    }

    fn assert_entry(actual: LoomTerrainEntry, expected: TileEntry, length: usize, packed: bool) {
        assert_eq!(actual.lo.map(f32::to_bits), expected.lo.map(f32::to_bits));
        assert_eq!(actual.hi.map(f32::to_bits), expected.hi.map(f32::to_bits));
        assert_eq!(actual.triangles as usize, expected.triangles);
        assert_eq!(actual.offset, expected.offset);
        assert_eq!(actual.length as usize, length);
        assert_eq!(actual.packed, u32::from(packed));
    }

    #[test]
    fn height_ranges_preserve_global_rows_and_check_dimensions() {
        let config = LoomTerrainNoise {
            seed: 93,
            amplitude: 28.0,
            scale: 37.0,
            octaves: 5,
        };
        let mut expected = vec![0.0; 513 * 513];
        Noise {
            seed: 93,
            amplitude: 28.0,
            scale: 37.0,
            octaves: 5,
        }
        .heights(512, 512, 0.75, &mut expected)
        .unwrap();
        let mut actual = vec![0.0; expected.len()];
        assert!(make_heights(config, 512, 512, 0.75, &mut actual));
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(!make_heights(config, 512, 512, 0.75, &mut actual[1..]));
        assert!(!make_heights(config, u32::MAX, 512, 0.75, &mut actual));
    }

    #[test]
    fn terrain_page_keeps_packed_words_bounds_and_offsets() {
        let config = input(64, 32, false);
        let data = (0..65 * 33)
            .map(|i| (i % 23) as f32 * 0.25)
            .collect::<Vec<_>>();
        let grid = Grid::new(config.params(&COLORS), &data).unwrap();
        let mut output = vec![0; 2 * SMOOTH_WORD_COUNT];
        let mut metadata = [LoomTerrainEntry::default(); 2];
        assert!(smooth_page(config, &STOPS, &[1, 0], &data, &mut output, &mut metadata).is_some());
        let mut packed = Vec::new();
        let mut scratch = TileScratch::default();
        for (index, metadata) in [1, 0].into_iter().zip(metadata) {
            let tile = Tile::new(&grid, index).unwrap();
            let entry = tile.append_smooth(&mut scratch, &mut packed).unwrap();
            assert_entry(metadata, entry, SMOOTH_WORD_COUNT, false);
        }
        assert_eq!(output, packed);
        let mut standalone = vec![0; SMOOTH_WORD_COUNT];
        let mut entry = [LoomTerrainEntry::default()];
        assert!(smooth_page(config, &STOPS, &[1], &data, &mut standalone, &mut entry).is_some());
        assert_eq!(standalone, output[..SMOOTH_WORD_COUNT]);
        assert_eq!(entry[0], metadata[0]);
    }

    #[test]
    fn terrain_sparse_page_keeps_source_and_edit_offsets() {
        let config = input(64, 32, false);
        let mut data = vec![1.0; 65 * 33];
        let original = data.clone();
        data[16 * 65 + CHUNK_SIDE] += 1.0;
        let grid = Grid::new(config.params(&COLORS), &data).unwrap();
        let sources = [
            LoomTerrainSource {
                chunk: 1,
                offset: 675,
            },
            LoomTerrainSource {
                chunk: 0,
                offset: 900,
            },
        ];
        let mut metadata = [LoomTerrainEntry::default(); 2];
        let (gpu, edited) =
            edited_page(config, &STOPS, &sources, &data, &original, &mut metadata).unwrap();
        assert!(edited);
        let mut edits = Vec::new();
        for ((chunk, source), metadata) in [(1, 675), (0, 900)].into_iter().zip(metadata) {
            let tile = Tile::new(&grid, chunk).unwrap();
            let mut packed = Vec::new();
            let mut entry = tile
                .append_smooth(&mut TileScratch::default(), &mut packed)
                .unwrap();
            let start = edits.len();
            entry.offset = start as u32;
            tile.append_edit(&original, source, &packed, 0, &mut edits)
                .unwrap();
            assert_entry(metadata, entry, edits.len() - start, false);
        }
        assert_eq!(gpu, super::super::to_bytes(edits).unwrap());
        let all_changed = vec![2.0; data.len()];
        let (fallback, edited) = edited_page(
            config,
            &STOPS,
            &sources,
            &all_changed,
            &original,
            &mut metadata,
        )
        .unwrap();
        assert!(!edited);
        assert_eq!(fallback.len(), 2 * SMOOTH_WORD_COUNT * size_of::<u32>());
    }

    #[test]
    fn terrain_batch_keeps_block_mesh_fallback_and_packed_quads() {
        let config = input(33, 3, true);
        let data = (0..34 * 4)
            .map(|i| f32::from(u8::from(i % 34 < 32 && i % 2 == 0)))
            .collect::<Vec<_>>();
        let grid = Grid::new(config.params(&COLORS), &data).unwrap();
        let mut records = [LoomTerrainEntry::default(); 2];
        let result = mesh_entries(config, &STOPS, &[0, 1], &data, true, &mut records).unwrap();
        let mut scratch = TileScratch::default();
        for (chunk, record) in records.into_iter().enumerate() {
            let tile = Tile::new(&grid, chunk).unwrap();
            let mut packed = Vec::new();
            let mut mesh = Mesh::default();
            let size = size_of::<u32>();
            let offset = record.offset as usize;
            let payload = &result[size * offset..size * (offset + record.length as usize)];
            match tile
                .block_entry(&mut scratch, &mut packed, &mut mesh)
                .unwrap()
            {
                BlockEntry::Mesh(mut entry) => {
                    let words = super::super::mesh_words(&mesh).unwrap();
                    assert_eq!((chunk, record.packed), (1, 0));
                    entry.offset = offset as u32;
                    assert_entry(record, entry, words.len(), false);
                    assert_eq!(payload, super::super::to_bytes(words).unwrap());
                }
                BlockEntry::Packed(mut entry) => {
                    assert_eq!((chunk, record.packed), (0, 1));
                    entry.offset = offset as u32;
                    assert_entry(record, entry, packed.len(), true);
                    assert_eq!(payload, super::super::to_bytes(packed).unwrap());
                }
            }
        }
    }

    #[test]
    fn terrain_sculpt_keeps_unquantized_edits_when_no_tile_is_dirty() {
        let config = input(33, 3, true);
        let original = vec![0.0; 34 * 4];
        let brush = LoomTerrainBrush {
            center: [0.0, 0.0],
            radius: 2.0,
            amount: 0.125,
            scale_y: 1.0,
            local_min: [-2.0; 2],
            local_max: [2.0; 2],
            world_x: [1.0, 0.0, 0.0, 0.0],
            world_z: [0.0, 0.0, 1.0, 0.0],
        };
        let mut actual = vec![LoomTerrainHeightEdit::default(); original.len()];
        let mut dirty = [0; 2];
        let (count, invalidated) =
            sculpt(config, brush, &original, &mut actual, &mut dirty).unwrap();
        assert_eq!(invalidated, 0);
        let mut expected = original.clone();
        let mut dirty = Vec::new();
        sculpt_in_place(
            config.params(&COLORS),
            &mut expected,
            Brush {
                center: [0.0, 0.0],
                radius: 2.0,
                amount: 0.125,
                scale_y: 1.0,
                local_min: [-2.0; 2],
                local_max: [2.0; 2],
                world_x: [1.0, 0.0, 0.0, 0.0],
                world_z: [0.0, 0.0, 1.0, 0.0],
            },
            &mut dirty,
        )
        .unwrap();
        assert!(dirty.is_empty());
        let edits = expected
            .iter()
            .enumerate()
            .filter(|(_, height)| **height != 0.0)
            .map(|(index, height)| (index as u32, height.to_bits()))
            .collect::<Vec<_>>();
        let actual = actual[..count]
            .iter()
            .map(|edit| (edit.index, edit.height.to_bits()))
            .collect::<Vec<_>>();
        assert!(!edits.is_empty());
        assert_eq!(actual, edits);
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Square {
    pub x: f32,
    pub z: f32,
    pub cell: f32,
}

impl Square {
    pub fn grid(self) -> ParticleGrid {
        ParticleGrid {
            origin: [self.x, self.z],
            cell: self.cell,
        }
    }

    pub fn centered(x: f32, z: f32, cell: f32) -> Option<Self> {
        let grid = ParticleGrid::centered([x, z], cell).ok()?;
        Some(Self {
            x: grid.origin[0],
            z: grid.origin[1],
            cell,
        })
    }

    pub fn next(
        self,
        center: [f32; 2],
        extent: f32,
        time: f64,
        last: LoomRigVector,
        previous: f64,
    ) -> Option<f32> {
        let prior = previous.is_finite().then_some(([last.x, last.z], previous));
        self.grid().update_cell(center, extent, time, prior).ok()?
    }
}

pub fn elevation(square: Square, surfaces: &[f32], x: f32, z: f32) -> Option<f32> {
    square
        .grid()
        .height_at(surfaces.try_into().ok()?, x, z)
        .ok()
}

pub fn project(
    square: Square,
    grid: LoomTerrainGrid,
    heights: &[f32],
    world: LoomRigMatrix,
    obstacles: &[f32],
    out: &mut [f32],
) -> Option<()> {
    let (items, rem) = obstacles.as_chunks::<6>();
    if !rem.is_empty() {
        return None;
    }
    let bounds = items
        .iter()
        .map(|&[lx, ly, lz, hx, hy, hz]| ParticleBounds {
            lo: [lx, ly, lz],
            hi: [hx, hy, hz],
        });
    let terrain = if heights.is_empty() {
        None
    } else {
        Some(Terrain::borrow_samples(grid.params(&[]), heights).ok()?)
    };
    let ground = terrain.as_ref().and_then(|t| t.placed(world.into()));
    square
        .grid()
        .sample_into(
            |x, z| ground.as_ref()?.height(x, z).filter(|&h| valid_height(h)),
            bounds,
            out.try_into().ok()?,
        )
        .ok()
}
