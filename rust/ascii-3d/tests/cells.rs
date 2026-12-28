use loom_ascii_3d::{Analyzer, Cell, Config, Error, Frame, Glyphs};

fn single() -> Frame<'static> {
    Frame {
        width: 1,
        height: 1,
        cols: 1,
        rows: 1,
        pixels: &[128, 128, 128, 255],
        info: &[[128, 0, 0, 128]],
        config: Config { edges: false, ..Config::default() },
        ..Frame::default()
    }
}

#[test]
fn one_texel_covers_a_cell() {
    assert_eq!(size_of::<Cell>(), 8);
    let mut out = [Cell::default()];
    let mut analyzer = Analyzer::default();
    let mut f = single();
    analyzer.analyze(&f, Glyphs::default(), None, &mut out).expect("valid grey");
    assert_eq!(out[0], Cell { ink: [180; 3], glyph: 6, paper: [49; 3], mode: 0 });
    f.sets = &[[0.5, 0., 0., 1.]];
    analyzer.analyze(&f, Glyphs::default(), None, &mut out).expect("exposure");
    assert_eq!(out[0].glyph, 3);
    f.pixels = &[255; 4];
    f.sets = &[[1., 1., 0., 1.]];
    analyzer.analyze(&f, Glyphs::default(), None, &mut out).expect("fill");
    assert_eq!((out[0].ink, out[0].paper), ([141; 3], [237; 3]));
}

#[test]
fn incomplete_and_oversized_inputs_are_rejected_before_sampling() {
    let mut analyzer = Analyzer::default();
    let mut out = [Cell::default()];
    for f in [
        Frame { pixels: &[0; 3], ..single() },
        Frame { info: &[], ..single() },
        Frame { width: usize::MAX, ..single() },
        Frame { rows: usize::MAX, ..single() },
        Frame { cell: [0, 10], ..single() },
        Frame { config: Config::default(), ..single() },
        Frame::default(),
    ] {
        assert!(analyzer.analyze(&f, Glyphs::default(), None, &mut out).is_err());
    }
    let bad = Glyphs { ramp: 0, ..Glyphs::default() };
    assert_eq!(analyzer.analyze(&single(), bad, None, &mut out).err(), Some(Error::Glyphs));
    assert_eq!(analyzer.analyze(&single(), Glyphs::default(), None, &mut []).err(), Some(Error::Length));
}

#[test]
fn four_levels_refine_only_marked_parents() {
    let mut analyzer = Analyzer::default();
    let mut out = [Cell::default(); 3];
    let frame = Frame {
        width: 3,
        cols: 3,
        pixels: &[128; 12],
        info: &[[128, 7, 0, 128]; 3],
        fine_level: 4,
        fine_rects: &[[2., 0., 3., 1.], [0., 0., 1., 1.]],
        ..single()
    };
    let glyphs = Glyphs::default();
    let table = analyzer.analyze(&frame, glyphs, Some(glyphs), &mut out).expect("fine");
    assert_eq!(table.detail.len(), 32);
    assert!(table.detail.iter().all(|c| c.glyph == 6 && c.mode == 0));
    assert_eq!(out.map(|c| c.mode), [1, 0, 1]);
}

#[test]
fn silhouettes_survive_suppressed_edges_and_scratch_reuse() {
    let mut analyzer = Analyzer::default();
    let mut out = [Cell::default()];
    let mut frame = Frame {
        width: 6,
        height: 8,
        cols: 1,
        rows: 1,
        pixels: &[128; 48 * 4],
        info: &[[128, 0, 0, 128]; 48],
        depth: &[0.5; 48],
        sets: &[[1., 0., 1., 1.]],
        ..Frame::default()
    };
    let depths: Vec<_> = (0..48).map(|i| if i % 6 < 3 { 0.5 } else { 1. }).collect();
    frame.depth = &depths;
    let table = analyzer.analyze(&frame, Glyphs::default(), None, &mut out).expect("silhouette");
    assert_eq!(table.coarse[0].glyph, 10);
    assert!(table.edges.as_chunks::<6>().0.iter().all(|&row| row == [0, 0, 5, 5, 0, 0]));
    frame.depth = &[f32::NAN; 48];
    let table = analyzer.analyze(&frame, Glyphs::default(), None, &mut out).expect("nan");
    assert_eq!(table.edges, &[0; 48]);
    assert_eq!(table.coarse[0].glyph, 6);
}

#[test]
fn fine_cell_limit_does_not_truncate_a_table() {
    let count = loom_ascii_3d::MAX_FINE_CELLS + 1;
    let pixels = vec![128; count * 4];
    let info = vec![[128, 7, 0, 128]; count];
    let mut frame = Frame {
        width: count,
        cols: count,
        pixels: &pixels,
        info: &info,
        fine_level: 2,
        fine_rects: &[[0., 0., 5000., 1.]],
        ..single()
    };
    let glyphs = Glyphs::default();
    let mut out = vec![Cell::default(); count];
    let mut analyzer = Analyzer::default();
    let table = analyzer.analyze(&frame, glyphs, Some(glyphs), &mut out).expect("large table");
    assert_eq!(table.coarse.len(), count);
    assert!(table.detail.is_empty());
    frame.fine_rects = &[[0., 0., 4096., 1.]];
    let table = analyzer.analyze(&frame, glyphs, Some(glyphs), &mut out).expect("at limit");
    assert_eq!(table.detail.len(), 4096 * 4);
    (frame.width, frame.height) = (241, 17);
    (frame.cols, frame.rows) = (241, 17);
    for (rects, expected) in [(&[[0., 0., 241., 17.]], 0), (&[[0., 0., 240., 17.]], 240 * 17 * 4)] {
        frame.fine_rects = rects;
        let detail = analyzer.analyze_detail(&frame, glyphs, Some(glyphs), &mut out).expect("rows");
        assert_eq!(detail.len(), expected);
    }
}

#[test]
fn streamed_cells_match_the_full_map_across_skipped_and_repeated_rows() {
    let mut analyzer = Analyzer::default();
    let mut state = 19u32;
    let mut next = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 24) as u8
    };
    for (width, height, cols, rows) in [(61, 873, 3, 2), (113, 227, 11, 5), (33, 11, 28, 9), (1, 1, 1, 1)] {
        let n = width * height;
        let mut pixels: Vec<_> = (0..4 * n).map(|_| next()).collect();
        for y in 1..height {
            if y % 13 != 0 {
                pixels.copy_within((y - 1) * width * 4..y * width * 4, y * width * 4);
            }
        }
        let info: Vec<_> = (0..n).map(|_| [next(), 0, 0, next()]).collect();
        let depth: Vec<_> = info.iter().map(|p| p[0] as f32 / 255.).collect();
        let frame = Frame {
            width,
            height,
            cols,
            rows,
            pixels: &pixels,
            info: &info,
            depth: &depth,
            config: Config { edge_threshold: 0.02, outline: 0.75, ..Config::default() },
            ..Frame::default()
        };
        let mut full = vec![Cell::default(); cols * rows];
        let mut streamed = full.clone();
        analyzer.analyze(&frame, Glyphs::default(), None, &mut full).expect("full");
        analyzer.analyze_cells(&frame, Glyphs::default(), &mut streamed).expect("streamed");
        assert_eq!(full, streamed);
    }
}

#[test]
fn sky_majorities_can_skip_edges_but_ties_still_vote() {
    let (width, height) = (73, 32);
    let pixels = vec![123; width * height * 4];
    let depth: Vec<_> = (0..width * height).map(|i| (i % width % 3) as f32 * 0.5).collect();
    let info: Vec<_> = (0..width * height)
        .map(|i| {
            let y = i / width;
            let sky = y % 8 < [5, 4, 8, 0][y / 8];
            [if sky { 255 } else { 100 }, 0, 0, 0]
        })
        .collect();
    let frame = Frame {
        width,
        height,
        cols: 8,
        rows: 4,
        pixels: &pixels,
        depth: &depth,
        info: &info,
        config: Config { outline: 1., edge_threshold: 0.02, ..Config::default() },
        ..Frame::default()
    };
    let mut analyzer = Analyzer::default();
    let mut full = [Cell::default(); 32];
    let mut streamed = full;
    analyzer.analyze(&frame, Glyphs::default(), None, &mut full).expect("full");
    analyzer.analyze_cells(&frame, Glyphs::default(), &mut streamed).expect("streamed");
    assert_eq!(streamed, full);
    assert!(full[8..16].iter().any(|c| c.glyph >= Glyphs::default().ramp));
}

#[test]
fn packed_counts_match_individual_votes_with_ties_and_repeated_samples() {
    for (width, cols) in [(8, 7), (21, 10), (25, 10), (31, 10), (47, 9), (72, 12), (231, 12)] {
        let n = width * 16;
        let pixels: Vec<_> = (0..n * 4).map(|i| (i * 31) as u8).collect();
        let depth: Vec<_> = (0..n).map(|i| if i % width % 4 < 2 { 0.25 } else { 1. }).collect();
        let info: Vec<_> = (0..n)
            .map(|i| [if i % 4 < 2 { 255 } else { 1 }, [0, 7, 1, 2, 4, 5, 6, 255][i % 8], 0, (i * 17) as u8])
            .collect();
        let mut frame = Frame {
            width,
            height: 16,
            cols,
            rows: 2,
            pixels: &pixels,
            depth: &depth,
            info: &info,
            config: Config { outline: 0.5, edge_threshold: 0.02, ..Config::default() },
            ..Frame::default()
        };
        let mut analyzer = Analyzer::default();
        let mut fast = vec![Cell::default(); cols * 2];
        let mut ordinary = fast.clone();
        analyzer.analyze_cells(&frame, Glyphs::default(), &mut fast).expect("packed votes");
        frame.sets = &[[1., 0., 0., 1.], [0.; 4]];
        analyzer.analyze(&frame, Glyphs::default(), None, &mut ordinary).expect("individual votes");
        assert_eq!(fast, ordinary);
    }
}

#[test]
fn sky_bands_preserve_stars_and_grass_dimming() {
    let (width, height) = (83, 16);
    let pixels: Vec<_> = (0..width * height * 4).map(|i| (i * 57) as u8).collect();
    let depth = vec![1.; width * height];
    let info: Vec<_> = (0..width * height).map(|i| [if i / width % 8 < 5 { 255 } else { 2 }, 2, 0, 0]).collect();
    let mut analyzer = Analyzer::default();
    for (stars, ground_dim) in [(0., 0.), (0.25, 0.), (0., 0.75)] {
        let frame = Frame {
            width,
            height,
            cols: 12,
            rows: 2,
            pixels: &pixels,
            depth: &depth,
            info: &info,
            config: Config { stars, ground_dim, ..Config::default() },
            ..Frame::default()
        };
        let mut full = [Cell::default(); 24];
        let mut streamed = full;
        analyzer.analyze(&frame, Glyphs::default(), None, &mut full).expect("full");
        analyzer.analyze_cells(&frame, Glyphs::default(), &mut streamed).expect("streamed");
        assert_eq!(streamed, full);
    }
}

#[test]
fn fine_cells_follow_their_place_in_the_parent() {
    let (width, height) = (18, 24);
    let place = |i: usize| i / width / 4 * 6 + i % width / 3;
    let pixels: Vec<_> = (0..width * height).flat_map(|i| [(place(i) * 7) as u8; 4]).collect();
    let info = vec![[128, 7, 0, 128]; width * height];
    let mut frame = Frame {
        width,
        height,
        cols: 6,
        rows: 6,
        pixels: &pixels,
        info: &info,
        config: Config { edges: false, ..Config::default() },
        ..Frame::default()
    };
    let glyphs = Glyphs::default();
    let mut analyzer = Analyzer::default();
    let mut small = [Cell::default(); 36];
    analyzer.analyze_cells(&frame, glyphs, &mut small).expect("small");
    (frame.cols, frame.rows, frame.fine_level) = (3, 3, 2);
    frame.fine_rects = &[[1., 0., 3., 1.], [0., 2., 1., 3.]];
    let detail = analyzer.analyze_detail(&frame, glyphs, Some(glyphs), &mut [Cell::default(); 9]).expect("detail");
    let expected = [2, 3, 8, 9, 4, 5, 10, 11, 24, 25, 30, 31].map(|i| small[i].paper);
    assert!(detail.iter().map(|c| c.paper).eq(expected));
}

#[test]
fn detail_from_shared_rows_matches_the_full_map() {
    let mut analyzer = Analyzer::default();
    let mut state = 7u32;
    let mut next = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 24) as u8
    };
    let mut refined = 0;
    for (width, height, cols, rows) in
        [(61, 87, 9, 7), (240, 160, 40, 20), (33, 11, 28, 9), (300, 9, 11, 3), (95, 90, 90, 90)]
    {
        let n = width * height;
        for (step, level) in [(1, 2), (5, 2), (5, 3), (9, 4)] {
            let mut pixels: Vec<_> = (0..4 * n).map(|_| next()).collect();
            for y in 1..height {
                if y % 7 != 0 {
                    pixels.copy_within((y - 1) * width * 4..y * width * 4, y * width * 4);
                }
            }
            let info: Vec<_> = (0..n)
                .map(|i| {
                    let distance = if i / width % 16 < 8 { ((i / step) * 29) as u8 } else { 255 };
                    [distance, [6, 7, 6, 7, 7, 0, 5, 1][next() as usize % 8], 0, next()]
                })
                .collect();
            let depth: Vec<_> = info.iter().map(|p| p[0] as f32 / 255.).collect();
            for rects in [&[[2., 1., 4., 3.]][..], &[[1., 0., 2., 1.], [6., 2., 9., 3.]], &[[0., 0., 99., 99.]]] {
                for edges in [true, false] {
                    let frame = Frame {
                        width,
                        height,
                        cols,
                        rows,
                        pixels: &pixels,
                        info: &info,
                        depth: &depth,
                        fine_level: level,
                        fine_rects: rects,
                        config: Config { edges, edge_threshold: 0.02, ..Config::default() },
                        ..Frame::default()
                    };
                    let glyphs = Glyphs::default();
                    let mut full = vec![Cell::default(); cols * rows];
                    let mut streamed = full.clone();
                    let expected =
                        analyzer.analyze(&frame, glyphs, Some(glyphs), &mut full).expect("full").detail.to_vec();
                    let detail =
                        analyzer.analyze_detail(&frame, glyphs, Some(glyphs), &mut streamed).expect("rows").to_vec();
                    assert_eq!(full, streamed);
                    assert_eq!(detail, expected);
                    assert_eq!(analyzer.refine(&frame, glyphs, &full).expect("refined"), expected);
                    refined += detail.len();
                }
            }
        }
    }
    assert!(refined > 10_000);
}

#[test]
fn nan_hue_does_not_shift_the_color() {
    let mut f = single();
    f.pixels = &[234, 25, 132, 255];
    f.info = &[[42, 0, 0, 128]];
    f.depth = &[0.5];
    f.config.hue_shift = f32::NAN;
    let mut analyzer = Analyzer::default();
    let mut out = [Cell::default()];
    analyzer.analyze(&f, Glyphs::default(), None, &mut out).expect("no hue shift");
    assert_eq!(out[0].ink, [255, 63, 185]);
}

#[test]
fn streamed_bands_match_the_full_map_across_an_odd_row_count() {
    check_bands(385, 521, 64, 65);
    check_bands(1920, 1080, 320, 101);
}

fn check_bands(width: usize, height: usize, cols: usize, rows: usize) {
    let n = width * height;
    let pixels: Vec<_> = (0..4 * n).map(|i| (i / 9) as u8).collect();
    let info: Vec<_> = (0..n).map(|i| [if i / width < 256 { 65 } else { 190 }, 4, 0, (i / 31) as u8]).collect();
    let depth: Vec<_> = info.iter().map(|p| p[0] as f32 / 255.).collect();
    let frame = Frame { width, height, cols, rows, pixels: &pixels, info: &info, depth: &depth, ..Frame::default() };
    let mut analyzer = Analyzer::default();
    let mut full = vec![Cell::default(); cols * rows];
    let mut streamed = full.clone();
    analyzer.analyze(&frame, Glyphs::default(), None, &mut full).expect("full");
    analyzer.analyze_cells(&frame, Glyphs::default(), &mut streamed).expect("bands");
    assert_eq!(streamed, full);
}
