#![forbid(unsafe_code)]

use loom_aseprite_import::{Layout, Sheet, parse};
mod support;
use support::{cel, chunk, file, layer};

const ABCD: &[u8] = include_bytes!("../../../Tests/Fixtures/aseprite/abcd.aseprite");
const TAGS: &[u8] = include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite");

const RED: [u8; 4] = [255, 0, 0, 255];

fn frames(side: u16, depth: u16, frames: &[(u16, Vec<Vec<u8>>)]) -> Vec<u8> {
    let mut data = file(side, depth, &[])[..128].to_vec();
    data[6..8].copy_from_slice(&(frames.len() as u16).to_le_bytes());
    for (duration, chunks) in frames {
        let body = chunks.concat();
        data.extend((body.len() as u32 + 16).to_le_bytes());
        data.extend(0xf1fa_u16.to_le_bytes());
        data.extend((chunks.len() as u16).to_le_bytes());
        data.extend(duration.to_le_bytes());
        data.extend([0; 2]);
        data.extend((chunks.len() as u32).to_le_bytes());
        data.extend(body);
    }
    let length = data.len() as u32;
    data[..4].copy_from_slice(&length.to_le_bytes());
    data
}

fn refusal(data: &[u8]) -> String {
    parse(data).map(drop).unwrap_err()
}

fn solid(layer: u8, size: u16, color: [u8; 4]) -> Vec<u8> {
    cel(
        layer,
        size,
        false,
        &color.repeat(usize::from(size) * usize::from(size)),
    )
}

fn canvases(data: &[u8]) -> Vec<Vec<[u8; 4]>> {
    let mut all = Vec::new();
    parse(data)
        .unwrap()
        .compose_frames(|_, canvas| all.push(canvas.iter().map(|p| p.to_be_bytes()).collect()))
        .unwrap();
    all
}

fn sheet(data: &[u8]) -> Sheet {
    parse(data)
        .unwrap()
        .make_sprite_sheet("a", Layout::default())
        .unwrap()
}

fn link(layer: u8, frame: u16) -> Vec<u8> {
    let mut data = vec![0; 16];
    data[0] = layer;
    data[6] = 255;
    data[7] = 1;
    data.extend(frame.to_le_bytes());
    chunk(0x2005, &data)
}

fn state(mut chunk: Vec<u8>, state: u8) -> Vec<u8> {
    chunk[6] = state;
    chunk
}

fn palette(first: u32, colors: &[[u8; 4]]) -> Vec<u8> {
    let mut data = Vec::new();
    for number in [colors.len() as u32, first, first + colors.len() as u32 - 1] {
        data.extend(number.to_le_bytes());
    }
    data.extend([0; 8]);
    for color in colors {
        data.extend([0; 2]);
        data.extend(color);
    }
    chunk(0x2019, &data)
}

fn tags(list: &[(u16, u16, u16)]) -> Vec<u8> {
    let mut data = (list.len() as u16).to_le_bytes().to_vec();
    data.extend([0; 8]);
    for &(from, to, repeats) in list {
        data.extend(from.to_le_bytes());
        data.extend(to.to_le_bytes());
        data.push(0);
        data.extend(repeats.to_le_bytes());
        data.extend([0; 10]);
        data.extend([1, 0, b't']);
    }
    chunk(0x2018, &data)
}

fn slice(flags: u32, numbers: &[u32]) -> Vec<u8> {
    let mut data = Vec::new();
    for number in [1, flags, 0] {
        data.extend(number.to_le_bytes());
    }
    data.extend([1, 0, b's']);
    for number in numbers {
        data.extend(number.to_le_bytes());
    }
    chunk(0x2022, &data)
}

#[test]
fn files_of_another_kind_and_tilemaps_are_refused() {
    assert!(parse(b"hello").is_err());
    let mut data = file(2, 32, &[]);
    data[5] = 0x42;
    assert_eq!(refusal(&data), "not an ASE file (magic 42E0)");
    let mut tilemap = vec![0; 16];
    tilemap[7] = 3;
    assert_eq!(
        refusal(&file(2, 32, &[layer(0, false, 255), chunk(0x2005, &tilemap)])),
        "aseprite tilemap cels are not supported"
    );
}

#[test]
fn a_tag_that_ends_past_the_last_frame_is_refused() {
    assert_eq!(
        refusal(&file(2, 32, &[tags(&[(0, 1, 0)])])),
        "aseprite tag t ends at frame 1, but the file has 1 frames"
    );
}

#[test]
fn a_link_takes_only_an_earlier_cel_with_pixels_on_its_layer() {
    let two = |second: Vec<u8>| {
        frames(
            4,
            32,
            &[
                (
                    100,
                    vec![
                        layer(0, false, 255),
                        layer(0, false, 255),
                        solid(1, 1, RED),
                    ],
                ),
                (100, vec![second]),
            ],
        )
    };
    assert!(parse(&two(link(1, 0))).is_ok());
    for frame in [1, 2] {
        assert!(refusal(&two(link(1, frame))).contains("is not earlier"));
    }
    assert!(refusal(&two(link(0, 0))).contains("has no cel with pixels on layer 0"));
}

#[test]
fn slices_keep_their_parts_and_refuse_values_out_of_range() {
    let read = |chunk: Vec<u8>| file(4, 32, &[layer(0, false, 255), chunk]);
    let data = read(slice(3, &[0, 5, 7, 10, 12, 1, 2, 3, 4, 6, 8]));
    let document = parse(&data).unwrap();
    let parsed = &document.slices()[0];
    assert_eq!(
        (parsed.name, parsed.rect, parsed.patch, parsed.pivot),
        ("s", [5, 7, 10, 12], Some([1, 2, 3, 4]), Some([6, 8]))
    );
    let plain = read(slice(2, &[0, 5, 7, 10, 12, 2, 3]));
    assert_eq!(parse(&plain).unwrap().slices()[0].patch, None);
    for bad in [
        slice(0, &[0, 0, 0, 0x8000_0000, 4]),
        slice(0, &[0, 0, 0, 4, u32::MAX]),
        slice(1, &[0, 0, 0, 4, 4, 0, 0, 0x8000_0000, 1]),
        slice(1, &[0, 0, 0, 4, 4, 0, 0, 1, u32::MAX]),
    ] {
        assert_eq!(refusal(&read(bad)), "aseprite slice value is out of range");
    }
}

#[test]
fn bytes_left_over_in_a_frame_are_skipped() {
    let mut first = vec![layer(0, false, 255), solid(0, 1, [1, 2, 3, 255])];
    let mut data = frames(1, 32, &[(100, first.clone())]);
    data.extend([0; 7]);
    data[6] = 2;
    let length = data[128..132].try_into().map(u32::from_le_bytes).unwrap() + 7;
    data[128..132].copy_from_slice(&length.to_le_bytes());
    first = vec![solid(0, 1, [5, 6, 7, 255])];
    data.extend(&frames(1, 32, &[(150, first)])[128..]);
    let length = data.len() as u32;
    data[..4].copy_from_slice(&length.to_le_bytes());
    assert_eq!(parse(&data).unwrap().frames()[1].duration, 150);
    assert_eq!(canvases(&data)[1], [[5, 6, 7, 255]]);
}

#[test]
fn every_flipped_bit_of_a_real_file_is_read_or_refused() {
    for index in 0..ABCD.len() {
        for bit in 0..8 {
            let mut data = ABCD.to_vec();
            data[index] ^= 1 << bit;
            if let Ok(document) = parse(&data) {
                let _ = document.make_sprite_sheet("a", Layout::default());
            }
        }
    }
}

#[test]
fn files_saved_by_aseprite_keep_their_layers_cels_and_tags() {
    let document = parse(ABCD).unwrap();
    assert_eq!(document.transparent_index(), Some(0));
    let names: Vec<_> = document.layers().iter().map(|l| l.name).collect();
    assert_eq!(names, ["a", "b", "c", "d"]);
    let cels = &document.frames()[0].cels;
    let sizes: Vec<_> = cels
        .iter()
        .map(|c| (c.width, c.height, c.pixels.len()))
        .collect();
    assert_eq!(sizes, [(5, 7, 35), (5, 9, 45), (4, 7, 28), (5, 9, 45)]);
    assert_eq!(document.palette().len(), 5);

    let document = parse(TAGS).unwrap();
    let names: Vec<_> = document.layers().iter().map(|l| l.name).collect();
    assert_eq!(names, ["a", "b", "c"]);
    let tags: Vec<_> = document
        .tags()
        .iter()
        .map(|t| (t.name, t.direction))
        .collect();
    assert_eq!(tags, [("forward", 0), ("reverse", 1), ("pingpong", 2)]);
    assert_eq!(document.frames()[1].cels[0].linked, Some(0));
    assert_eq!(document.frames()[8].cels[1].linked, Some(7));
}

#[test]
fn the_transparent_index_is_clear_except_in_a_background() {
    let colors = [[9, 9, 9, 255], [0, 0, 0, 0], [7, 8, 9, 255]];
    let paint = cel(0, 2, false, &[0, 1, 2, 1]);
    let picture = |first: Vec<u8>, index: u8| {
        let mut data = file(2, 8, &[first, palette(0, &colors), paint.clone()]);
        data[28] = index;
        data
    };
    let clear = [0; 4];
    let plain = picture(layer(0, false, 255), 0);
    assert_eq!(canvases(&plain)[0], [clear, clear, [7, 8, 9, 255], clear]);
    assert_eq!(
        canvases(&picture(state(layer(0, false, 255), 9), 0))[0][0],
        [9, 9, 9, 255]
    );
    let other = picture(layer(0, false, 255), 2);
    assert_eq!(canvases(&other)[0], [[9, 9, 9, 255], clear, clear, clear]);
    assert_eq!(parse(&other).unwrap().transparent_index(), Some(2));
    assert_eq!(
        parse(&file(2, 32, &[])).unwrap().transparent_index(),
        None
    );
}

#[test]
fn the_old_palette_counts_only_without_a_new_one() {
    let old = chunk(4, &[2, 0, 0, 1, 9, 9, 9, 0, 1, 1, 2, 3]);
    let paint = cel(0, 1, false, &[1]);
    let only = file(1, 8, &[layer(0, false, 255), old.clone(), paint.clone()]);
    assert_eq!(canvases(&only)[0], [[1, 2, 3, 255]]);
    let new = palette(0, &[[0, 0, 0, 0], [5, 6, 7, 255]]);
    let both = file(1, 8, &[layer(0, false, 255), new, old, paint]);
    assert_eq!(canvases(&both)[0], [[5, 6, 7, 255]]);
    let mut long = vec![2, 0, 255, 0];
    long.extend([1; 768]);
    long.extend([0, 1, 1, 1, 1]);
    assert_eq!(
        refusal(&file(1, 8, &[chunk(4, &long)])),
        "aseprite palette chunk is malformed"
    );
    assert!(parse(&file(1, 8, &[chunk(0x2019, &[0; 4])])).is_err());
}

#[test]
fn hidden_and_reference_layers_are_not_drawn() {
    let one = |first: Vec<u8>| file(2, 32, &[first, solid(0, 2, RED)]);
    assert_eq!(canvases(&one(state(layer(0, false, 255), 65)))[0], [[0; 4]; 4]);
    let mut multiply = layer(0, false, 255);
    multiply[16] = 1;
    assert_eq!(canvases(&one(multiply))[0], [RED; 4]);
    let mut half = one(layer(0, false, 128));
    half[14] = 0;
    assert_eq!(canvases(&half)[0][0], RED);
    half[14] = 1;
    assert_eq!(canvases(&half)[0][0], [255, 0, 0, 128]);
    for (shown, first) in [(1, RED), (0, [0; 4])] {
        let mut after = solid(2, 1, RED);
        after[8] = 1;
        let data = file(
            2,
            32,
            &[
                state(layer(0, true, 255), shown),
                layer(1, false, 255),
                layer(0, false, 255),
                solid(1, 1, RED),
                after,
            ],
        );
        assert_eq!(canvases(&data)[0][..2], [first, RED]);
    }
}

#[test]
fn a_group_is_a_picture_only_where_the_file_says_so() {
    let (green, blue) = ([0, 255, 0, 255], [0, 0, 255, 255]);
    let order = |flags: u8, after: u8| {
        let mut high = solid(1, 2, RED);
        high[15] = 5;
        let mut data = file(
            2,
            32,
            &[
                layer(0, true, 255),
                layer(1, false, 255),
                layer(1, false, 255),
                layer(0, false, after),
                high,
                solid(2, 2, blue),
                solid(3, 2, green),
            ],
        );
        data[14] = flags;
        canvases(&data)[0][0]
    };
    assert_eq!(order(3, 255), green);
    assert_eq!(order(3, 0), RED);
    assert_eq!(order(1, 255), RED);
    let mut group = layer(0, true, 255);
    group[16] = 19;
    let mut data = file(2, 32, &[group, layer(1, false, 255), solid(1, 2, RED)]);
    data[14] = 1;
    assert_eq!(canvases(&data)[0], [RED; 4]);
    data[14] = 3;
    assert!(
        parse(&data)
            .unwrap()
            .compose_frames(|_, _| {})
            .unwrap_err()
            .contains("blend mode 19")
    );
    for (flags, opacity) in [(0, 0), (1, 128), (2, 0)] {
        let mut data = file(
            2,
            32,
            &[
                layer(0, true, opacity),
                layer(1, false, 255),
                solid(1, 2, blue),
            ],
        );
        data[14] = flags;
        assert_eq!(canvases(&data)[0], [blue; 4]);
    }
}

#[test]
fn a_frame_without_cels_is_clear() {
    let data = frames(
        2,
        32,
        &[
            (100, vec![layer(0, false, 255), solid(0, 2, RED)]),
            (100, vec![]),
        ],
    );
    assert_eq!(canvases(&data), [[RED; 4], [[0; 4]; 4]]);
}

#[test]
fn cels_are_cut_at_every_edge_of_the_canvas() {
    let colors: Vec<[u8; 4]> = (0..10).map(|c| [c, 0, 0, 255]).collect();
    for y in -4_i16..=3 {
        for x in -4_i16..=3 {
            let mut paint = cel(0, 3, false, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
            paint[8..10].copy_from_slice(&x.to_le_bytes());
            paint[10..12].copy_from_slice(&y.to_le_bytes());
            let data = file(2, 8, &[layer(0, false, 255), palette(0, &colors), paint]);
            let expected = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(px, py)| {
                let (column, row) = (px - x, py - y);
                if (0..3).contains(&column) && (0..3).contains(&row) {
                    (row * 3 + column) as u8 + 1
                } else {
                    0
                }
            });
            let drawn: Vec<u8> = canvases(&data)[0].iter().map(|p| p[0]).collect();
            assert_eq!(drawn, expected, "{x}, {y}");
        }
    }
}

#[test]
fn a_sheet_sorts_counts_and_cuts_its_colours() {
    let picture = |count: u8| {
        let pixels: Vec<u8> = (0..100).flat_map(|i| [255 - i % count, 7, 9, 255]).collect();
        file(10, 32, &[layer(0, false, 255), cel(0, 10, false, &pixels)])
    };
    let made = sheet(&picture(60));
    let mut palette = vec![0];
    palette.extend((196..=255).map(|c: u32| c << 24 | 0x0709FF));
    assert_eq!(made.palette, palette);
    let indices: Vec<u8> = (0..100).map(|i| 60 - i % 60).collect();
    assert_eq!(made.indices, indices);
    assert!(
        parse(&picture(100))
            .unwrap()
            .make_sprite_sheet("a", Layout::default())
            .unwrap_err()
            .contains("has 100 colours")
    );
    let framed = |data: &[u8], side: usize| {
        parse(data)
            .unwrap()
            .make_sprite_sheet(
                "a",
                Layout {
                    frame_width: Some(side),
                    frame_height: Some(side),
                    ..Layout::default()
                },
            )
            .unwrap()
    };
    let red = file(2, 32, &[layer(0, false, 255), solid(0, 2, RED)]);
    assert_eq!(framed(&red, 3).indices, [1, 1, 0, 1, 1, 0, 0, 0, 0]);
    let nine: Vec<u8> = (0..9).flat_map(|i| [i * 20, 1, 2, 255]).collect();
    let cut = framed(
        &file(3, 32, &[layer(0, false, 255), cel(0, 3, false, &nine)]),
        2,
    );
    assert_eq!((cut.width, cut.height, cut.palette.len()), (2, 2, 10));
    assert!(cut.indices.iter().all(|&i| i != 0));
}

#[test]
fn clips_keep_the_duration_of_every_frame() {
    let two = |second: u16, list: &[(u16, u16, u16)]| {
        let mut first = vec![layer(0, false, 255), solid(0, 2, RED)];
        if !list.is_empty() {
            first.push(tags(list));
        }
        sheet(&frames(
            2,
            32,
            &[(100, first), (second, vec![solid(0, 2, [0, 255, 0, 255])])],
        ))
        .clips
        .remove(0)
    };
    let run = two(250, &[(0, 1, 0)]);
    assert_eq!(
        (run.name.as_str(), &run.frames[..], run.looping),
        ("t", &[0, 1][..], true)
    );
    assert_eq!(run.holds, [0.1, 0.25]);
    assert!((run.fps - 1000.0 / 175.0).abs() < 0.001);
    let twice = two(250, &[(0, 1, 2)]);
    assert_eq!(twice.frames, [0, 1, 0, 1]);
    assert_eq!(twice.holds, [0.1, 0.25, 0.1, 0.25]);
    assert!(!twice.looping);
    let plain = two(250, &[]);
    assert_eq!(plain.name, "default");
    assert_eq!(plain.holds, [0.1, 0.25]);
    let even = two(100, &[]);
    assert!(even.holds.is_empty());
    assert_eq!(even.fps, 10.0);
    let single = sheet(&file(2, 32, &[layer(0, false, 255), solid(0, 2, RED)]));
    assert_eq!((single.clips[0].fps, &single.clips[0].frames[..]), (0.0, &[0][..]));
}

#[test]
fn raw_compressed_and_linked_cels_keep_their_pixels_and_offsets() {
    let pixels = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 255];
    let mut compressed = cel(0, 2, true, &[120, 156, 99, 96, 64, 5, 0, 0, 16, 0, 1]);
    compressed[8..13].copy_from_slice(&[1, 0, 1, 0, 128]);
    let data = frames(
        8,
        32,
        &[
            (100, vec![layer(0, false, 255), cel(0, 2, false, &pixels)]),
            (150, vec![compressed]),
            (100, vec![link(0, 0)]),
        ],
    );
    let document = parse(&data).unwrap();
    assert!(document.layers()[0].visible);
    let frames = document.frames();
    assert_eq!(frames.len(), 3);
    let raw = &frames[0].cels[0];
    assert_eq!((raw.width, raw.height), (2, 2));
    assert_eq!(raw.pixels.as_ref(), pixels);
    let unpacked = &frames[1].cels[0];
    assert_eq!((unpacked.x, unpacked.y, unpacked.opacity), (1, 1, 128));
    assert_eq!(unpacked.pixels.as_ref(), [0; 16]);
    let linked = &frames[2].cels[0];
    assert_eq!((linked.layer, linked.linked), (0, Some(0)));
    let drawn = canvases(&data);
    assert_eq!(drawn[0], drawn[2]);
    assert_eq!(drawn[1], [[0; 4]; 64]);
}

#[test]
fn slices_in_one_chunk_share_a_long_name() {
    let mut body = 4096_u32.to_le_bytes().to_vec();
    body.extend([0; 8]);
    body.extend(u16::MAX.to_le_bytes());
    body.extend(vec![b'n'; usize::from(u16::MAX)]);
    body.extend(vec![0; 20 * 4096]);
    let data = file(2, 32, &[chunk(0x2022, &body)]);
    let document = parse(&data).unwrap();
    let slices = document.slices();
    assert_eq!(slices.len(), 4096);
    assert_eq!(slices[0].name.len(), usize::from(u16::MAX));
    assert!(slices.iter().all(|s| std::ptr::eq(s.name, slices[0].name)));
}
