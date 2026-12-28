use loom_terrain_particles::Error;
use loom_terrain_particles::particles::{
    Batch, Bounds, Card, Frame, Grid, HEIGHT_COUNT, MAX_PARTICLES, MAX_SYSTEMS, System,
};
use std::ops::Range;

const SYSTEM_VALUES: usize = 48;
const SYSTEM_CODES: usize = 12;
const CARD_BYTES: usize = 12 * size_of::<f32>() + 2;
const PARALLEL_PARTICLES: usize = 8192;

pub(crate) fn card_bytes(
    time: f64,
    view: &[f32],
    input: &[f32],
    codes: &[u32],
    samples: &[f32],
) -> Option<Vec<u8>> {
    let &[ex, ey, ez, rx, ry, rz, ux, uy, uz] = view else {
        return None;
    };
    let frame = Frame {
        time,
        eye: [ex, ey, ez],
        right: [rx, ry, rz],
        up: [ux, uy, uz],
        budget: MAX_PARTICLES,
    };
    let (rows, rem) = input.as_chunks::<SYSTEM_VALUES>();
    let (codes, rem_codes) = codes.as_chunks::<SYSTEM_CODES>();
    if !rem.is_empty()
        || !rem_codes.is_empty()
        || rows.len() != codes.len()
        || rows.len() > MAX_SYSTEMS
    {
        return None;
    }
    let mut systems = Vec::with_capacity(rows.len());
    let mut remaining = MAX_PARTICLES;
    let mut collisions = 0;
    for (row, codes) in rows.iter().zip(codes) {
        if remaining == 0 {
            break;
        }
        let count = codes[9] as usize;
        if count == 0 {
            continue;
        }
        match system(row, codes, remaining) {
            Ok(system) => {
                systems.push(system);
                if row[43] > 0.5 {
                    collisions += count.min(remaining);
                }
            }
            Err(Error::InvalidData) => {}
            Err(_) => return None,
        }
        remaining = remaining.saturating_sub(count);
    }
    let samples = (!samples.is_empty()).then_some(samples);
    let batch = Batch::new(&systems, &frame, samples).ok()?;
    if samples.is_some() && collisions >= PARALLEL_PARTICLES {
        let middle = batch.len() / 2;
        let (left, right) = super::together(
            || write_range(&batch, 0..middle, batch.len()),
            || write_range(&batch, middle..batch.len(), batch.len() - middle),
        );
        let mut bytes = left?;
        let mut tail = right?;
        bytes.try_reserve_exact(tail.len()).ok()?;
        bytes.append(&mut tail);
        Some(bytes)
    } else {
        write_range(&batch, 0..batch.len(), batch.len())
    }
}

fn system(
    input: &[f32; SYSTEM_VALUES],
    codes: &[u32; SYSTEM_CODES],
    budget: usize,
) -> Result<System, Error> {
    let (vectors, _) = input.as_chunks::<4>();
    let [glyphs, splash_glyphs, mut counts] = *codes
        .as_chunks::<4>()
        .0
        .first_chunk::<3>()
        .ok_or(Error::InvalidDimensions)?;
    if counts[1] as usize > MAX_PARTICLES {
        return Err(Error::InvalidDimensions);
    }
    counts[1] = counts[1].min(budget as u32);
    let values = *vectors
        .first_chunk::<12>()
        .ok_or(Error::InvalidDimensions)?;
    System::from_gpu(values, glyphs, splash_glyphs, counts)
}

fn write_range(batch: &Batch<'_>, range: Range<usize>, capacity: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity.checked_mul(CARD_BYTES)?)
        .ok()?;
    let mut full = false;
    batch
        .for_each_card(range, |card| {
            if !full && bytes.try_reserve(CARD_BYTES).is_ok() {
                write_card(card, &mut bytes);
            } else {
                full = true;
            }
        })
        .ok()?;
    (!full).then_some(bytes)
}

fn write_card(card: Card, output: &mut Vec<u8>) {
    let mut bytes = [0; CARD_BYTES];
    let (values, flags) = bytes.split_at_mut(48);
    let coordinates = [card.centre, card.across, card.along, card.color];
    for (field, value) in values
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(coordinates.into_iter().flatten())
    {
        field.copy_from_slice(&value.to_le_bytes());
    }
    flags[0] = card.code;
    flags[1] = u8::from(card.is_narrow) | (u8::from(card.is_lit) << 1);
    output.extend_from_slice(&bytes);
}

pub(crate) fn rebuild_grid(
    grid: Grid,
    obstacles: &[f32],
    samples: &[f32],
    output: &mut [f32],
) -> bool {
    let (items, rem) = obstacles.as_chunks::<6>();
    let Ok(output) = <&mut [f32; HEIGHT_COUNT]>::try_from(output) else {
        return false;
    };
    if !rem.is_empty() {
        return false;
    }
    let bounds = items.iter().map(|&[lx, ly, lz, hx, hy, hz]| Bounds {
        lo: [lx, ly, lz],
        hi: [hx, hy, hz],
    });
    grid.rebuild_samples_into(samples, bounds, output).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_terrain_particles::particles::{self, Spec};

    fn view(frame: Frame) -> [f32; 9] {
        let [ex, ey, ez] = frame.eye;
        let [rx, ry, rz] = frame.right;
        let [ux, uy, uz] = frame.up;
        [ex, ey, ez, rx, ry, rz, ux, uy, uz]
    }

    fn gpu(spec: &Spec<'_>, grid: Option<Grid>) -> ([f32; SYSTEM_VALUES], [u32; SYSTEM_CODES]) {
        fn rgba([x, y, z]: [f32; 3], w: f32) -> [f32; 4] {
            [x, y, z, w]
        }
        fn color(color: u32) -> [f32; 3] {
            [0, 8, 16].map(|shift| ((color >> shift) & 255) as f32 / 255.0)
        }
        let span = if spec.follow_camera {
            spec.area[0].max(spec.area[2])
        } else {
            0.0
        };
        let height = grid.map_or([0.0, 0.0, 1.0, 0.0], |grid| {
            [grid.origin[0], grid.origin[1], grid.cell, 1.0]
        });
        let vectors = [
            [0.0, 7.0, 0.0, f32::from(spec.follow_camera)],
            rgba(spec.area, span),
            rgba(spec.velocity_low, spec.drag),
            rgba(spec.velocity_high, 0.0),
            rgba(spec.gravity, spec.wander),
            [spec.life[0], spec.life[1], spec.cycle[0], spec.cycle[1]],
            [spec.size[0], spec.size[1], spec.stretch, spec.far_fade],
            rgba(color(spec.color_start), f32::from(spec.lit)),
            rgba(color(spec.color_end), spec.bounce),
            [
                spec.spin[0],
                spec.spin[1],
                spec.splash_size,
                spec.splash_life,
            ],
            height,
            [0.0; 4],
        ];
        let mut values = [0.0; SYSTEM_VALUES];
        for (value, input) in values.iter_mut().zip(vectors.into_iter().flatten()) {
            *value = input;
        }
        let mut codes = [0; SYSTEM_CODES];
        codes[..4].copy_from_slice(&particles::pack_glyphs(spec.glyphs));
        codes[4..8].copy_from_slice(&particles::pack_glyphs(spec.splash_glyphs));
        codes[8..].copy_from_slice(&[
            spec.glyphs.len().min(16) as u32,
            spec.count as u32,
            (spec.splash_glyphs.len().min(16) as u32) << 8 | spec.splash_count as u32,
            spec.seed,
        ]);
        (values, codes)
    }

    #[test]
    fn particles_frame_writes_rank_order_and_preserves_every_card_word() {
        let specs = [
            Spec {
                count: 768,
                glyphs: b"|!i",
                color_start: 0xffab_cdef,
                color_end: 0xff65_4321,
                velocity_low: [-1.0, -8.0, -0.5],
                velocity_high: [1.0, -4.0, 0.5],
                gravity: [0.0, -9.81, 0.0],
                drag: 0.35,
                wander: 0.2,
                collide: true,
                splash_count: 3,
                splash_glyphs: b".,'",
                splash_life: 0.35,
                stretch: 0.12,
                far_fade: 0.7,
                bounce: 0.25,
                lit: false,
                seed: 0x5326_a80d,
                ..Spec::default()
            },
            Spec {
                count: 512,
                seed: 12345,
                glyphs: b"+",
                follow_camera: true,
                spin: [-2.0, 4.0],
                ..Spec::default()
            },
        ];
        let grid = Grid::centered([0.0; 2], 0.75).unwrap();
        let heights = grid
            .rebuild_samples(
                &[0.0; HEIGHT_COUNT],
                [Bounds {
                    lo: [-6.0, -2.0, -4.0],
                    hi: [1.0, 3.75, 4.0],
                }],
            )
            .unwrap();
        let frame = Frame {
            time: 4096.0 + 37.25,
            eye: [0.0, 9.0, 18.0],
            ..Frame::default()
        };
        let grids = [Some(grid), None];
        let systems = std::array::from_fn::<_, 2, _>(|index| {
            System::prepare(&specs[index], [0.0, 7.0, 0.0], [0.0; 3], grids[index]).unwrap()
        });
        let mut expected = Vec::new();
        particles::step(&systems, &frame, Some(&heights), &mut expected).unwrap();
        let mut input = Vec::new();
        let mut codes = Vec::new();
        for (spec, grid) in specs.iter().zip(grids) {
            let (row, row_codes) = gpu(spec, grid);
            input.extend(row);
            codes.extend(row_codes);
        }
        let output = card_bytes(frame.time, &view(frame), &input, &codes, &heights).unwrap();
        assert_eq!(output.len(), expected.len() * CARD_BYTES);
        assert!(
            expected
                .iter()
                .any(|card| !card.is_lit && b".,'".contains(&card.code))
        );
        assert!(expected.iter().any(|card| !card.is_lit && card.is_narrow));
        assert!(expected.iter().any(|card| card.is_lit && card.code == b'+'));
        for (card, bytes) in expected.iter().zip(output.as_chunks::<CARD_BYTES>().0) {
            for (offset, value) in [card.centre, card.across, card.along, card.color]
                .into_iter()
                .flatten()
                .enumerate()
            {
                assert_eq!(bytes[offset * 4..offset * 4 + 4], value.to_le_bytes());
            }
            assert_eq!(bytes[48], card.code);
            assert_eq!(bytes[49] & 1 != 0, card.is_narrow);
            assert_eq!(bytes[49] & 2 != 0, card.is_lit);
        }
    }

    #[test]
    fn parallel_step_joins_unequal_outputs_in_system_order() {
        let frame = Frame {
            time: 4096.25,
            ..Frame::default()
        };
        let grid = Grid::centered([0.0; 2], 0.75).unwrap();
        let heights = [0.0; HEIGHT_COUNT];
        let mut input = Vec::new();
        let mut codes = Vec::new();
        let mut systems = Vec::new();
        for (index, count) in [2000, 9001, 2000].into_iter().enumerate() {
            let spec = Spec {
                seed: index as u32 + 1,
                count,
                collide: index != 2,
                splash_count: if index == 1 { 3 } else { 0 },
                velocity_low: [-1.0, -8.0, -0.5],
                velocity_high: [1.0, -4.0, 0.5],
                lit: index != 1,
                ..Spec::default()
            };
            let (row, row_codes) = gpu(&spec, spec.collide.then_some(grid));
            systems.push(system(&row, &row_codes, MAX_PARTICLES).unwrap());
            input.extend(row);
            codes.extend(row_codes);
        }
        let batch = Batch::new(&systems, &frame, Some(&heights)).unwrap();
        let range = 0..batch.len();
        let mut expected = Vec::new();
        batch.step_range(range.clone(), &mut expected).unwrap();
        let output = card_bytes(frame.time, &view(frame), &input, &codes, &heights).unwrap();
        assert_eq!(output.len(), expected.len() * CARD_BYTES);
        let mut reference = Vec::new();
        for card in expected {
            write_card(card, &mut reference);
        }
        assert_eq!(output, reference);
    }

    #[test]
    fn dense_splashes_can_grow_both_halves_of_the_frame() {
        let grid = Grid::centered([0.; 2], 0.75).unwrap();
        let spec = Spec {
            count: MAX_PARTICLES,
            area: [0.1; 3],
            life: [0.03125; 2],
            cycle: [0.03125; 2],
            collide: true,
            bounce: 1.0,
            splash_count: 3,
            splash_life: 2.0,
            splash_glyphs: b".",
            ..Spec::default()
        };
        let (mut input, codes) = gpu(&spec, Some(grid));
        input[1] = -1.;
        let heights = [0.; HEIGHT_COUNT];
        let frame = Frame::default();
        let output = card_bytes(0., &view(frame), &input, &codes, &heights).unwrap();
        let systems = [system(&input, &codes, MAX_PARTICLES).unwrap()];
        let batch = Batch::new(&systems, &frame, Some(&heights)).unwrap();
        let mut expected = Vec::new();
        batch
            .for_each_card(0..batch.len(), |card| write_card(card, &mut expected))
            .unwrap();
        assert!(expected.len() > MAX_PARTICLES * 3 * CARD_BYTES);
        assert_eq!(output.len(), expected.len());
        assert!(output == expected);
    }

    #[test]
    fn particles_frame_rejects_bad_buffer_lengths_and_bad_count() {
        let frame = Frame::default();
        let spec = Spec {
            count: 2,
            ..Spec::default()
        };
        let (input, mut codes) = gpu(&spec, None);
        assert!(card_bytes(frame.time, &view(frame)[..8], &input, &codes, &[]).is_none());
        assert!(
            card_bytes(
                frame.time,
                &view(frame),
                &input[..input.len() - 1],
                &codes,
                &[]
            )
            .is_none()
        );
        assert!(
            card_bytes(
                frame.time,
                &view(frame),
                &input,
                &codes[..codes.len() - 1],
                &[]
            )
            .is_none()
        );
        assert!(card_bytes(frame.time, &view(frame), &input, &codes, &[0.0]).is_none());
        codes[9] = MAX_PARTICLES as u32 + 1;
        assert!(card_bytes(frame.time, &view(frame), &input, &codes, &[]).is_none());
        codes[9] = 2;
        assert!(card_bytes(f64::NAN, &view(frame), &input, &codes, &[]).is_none());
    }

    #[test]
    fn particles_frame_skips_an_invalid_emitter_and_accepts_an_empty_frame() {
        let frame = Frame::default();
        let spec = Spec {
            count: 2,
            ..Spec::default()
        };
        let (valid, codes) = gpu(&spec, None);
        let mut invalid = valid;
        invalid[0] = f32::INFINITY;
        let input = [invalid, valid].concat();
        let codes = [codes, codes].concat();
        let output = card_bytes(frame.time, &view(frame), &input, &codes, &[]).unwrap();
        assert_eq!(output.len(), 2 * CARD_BYTES);
        assert!(
            card_bytes(frame.time, &view(frame), &[], &[], &[])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_rebased_seed_keeps_the_native_hash_and_every_card_word() {
        let grid = Grid::centered([0.0; 2], 0.75).unwrap();
        let samples = [1.5; HEIGHT_COUNT];
        let frame = Frame {
            time: 4096.25,
            ..Frame::default()
        };
        let spec = Spec {
            count: 256,
            seed: 0xffff_fffe,
            collide: true,
            bounce: 0.2,
            splash_count: 3,
            splash_glyphs: b".,'",
            velocity_low: [0.0, -8.0, 0.0],
            velocity_high: [0.0, -4.0, 0.0],
            ..Spec::default()
        };
        let (values, codes) = gpu(&spec, Some(grid));
        let systems = [system(&values, &codes, MAX_PARTICLES).unwrap()];
        let batch = Batch::new(&systems, &frame, Some(&samples)).unwrap();
        for index in 0..spec.count {
            let seed = spec.seed.wrapping_add(
                (index as u32)
                    .wrapping_mul(0x8da6_b343)
                    .wrapping_mul(0xc5c1_d7c1),
            );
            assert_eq!(particles::hash(0, seed), particles::hash(index, spec.seed));
            let mut single = codes;
            single[9] = 1;
            single[11] = seed;
            let actual = card_bytes(frame.time, &view(frame), &values, &single, &samples).unwrap();
            let mut expected = Vec::new();
            batch
                .for_each_card(index..index + 1, |card| write_card(card, &mut expected))
                .unwrap();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn rebuilding_a_grid_accepts_float_obstacles_and_keeps_valid_heights() {
        let grid = Grid::centered([0.0; 2], 1.0).unwrap();
        let mut samples = [1.5; HEIGHT_COUNT];
        samples[0] = 1e16;
        let obstacle = [0.0, 0.0, 0.0, 0.5, 2.5, 0.5];
        let mut heights = [0.0; HEIGHT_COUNT];
        assert!(rebuild_grid(grid, &obstacle, &samples, &mut heights));
        assert_eq!(grid.height_at(&heights, -23.5, -23.5), Ok(0.0));
        assert_eq!(grid.height_at(&heights, 0.0, 0.0), Ok(2.5));
        assert_eq!(grid.height_at(&heights, 2.0, 2.0), Ok(1.5));
        assert!(!rebuild_grid(grid, &[], &samples[1..], &mut heights));
        assert_eq!(grid.height_at(&heights, 0.0, 0.0), Ok(2.5));
        assert!(!rebuild_grid(grid, &obstacle[..5], &samples, &mut heights));
        assert!(!rebuild_grid(
            grid,
            &obstacle,
            &samples,
            &mut heights[..HEIGHT_COUNT - 1]
        ));
    }
}
