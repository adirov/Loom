#![forbid(unsafe_code)]

use loom_aseprite_import::{Clip, Layout, parse};
mod support;
use support::{cel, chunk, file, layer};

fn pixels(bytes: &[u8], expected: [u8; 4]) {
    let mut count = 0;
    parse(bytes)
        .unwrap()
        .compose_frames(|index, canvas| {
            assert_eq!(index, 0);
            assert_eq!(canvas, &[u32::from_be_bytes(expected); 4]);
            count += 1;
        })
        .unwrap();
    assert_eq!(count, 1);
}

fn stack(mode: u8, lower: &[u8], upper: &[u8]) -> Vec<u8> {
    let mut top = layer(0, false, 255);
    top[16] = mode;
    file(
        2,
        (lower.len() * 8) as u16,
        &[
            layer(0, false, 255),
            top,
            cel(0, 2, false, &lower.repeat(4)),
            cel(1, 2, false, &upper.repeat(4)),
        ],
    )
}

#[test]
fn blend_modes_and_channel_endpoints() {
    let expected = [
        [5, 153, 91],
        [5, 153, 52],
        [251, 255, 185],
        [247, 255, 115],
        [5, 153, 91],
        [251, 255, 146],
        [255, 255, 227],
        [51, 255, 0],
        [10, 255, 104],
        [247, 255, 128],
        [246, 102, 55],
        [246, 102, 133],
        [217, 255, 239],
        [251, 255, 146],
        [217, 255, 239],
        [111, 115, 6],
        [255, 255, 237],
        [246, 102, 55],
        [255, 255, 255],
    ];
    for (mode, [r, g, b]) in expected.into_iter().enumerate() {
        pixels(
            &stack(mode as u8, &[251, 255, 146, 255], &[5, 153, 91, 255]),
            [r, g, b, 255],
        );
    }
    for mode in [19, 60] {
        let bytes = stack(mode, &[255; 4], &[255; 4]);
        let doc = parse(&bytes).unwrap();
        assert_eq!(
            doc.compose_frames(|_, _| panic!()).unwrap_err(),
            format!("aseprite layer  has blend mode {mode}, which this reader doesn't know")
        );
    }
    for (mode, a, b, v) in [
        (6, 0, 255, 0),
        (7, 255, 0, 255),
        (18, 0, 0, 0),
        (18, 204, 51, 255),
        (16, 204, 102, 255),
        (17, 51, 204, 0),
    ] {
        pixels(
            &stack(mode, &[a, a, a, 255], &[b, b, b, 255]),
            [v, v, v, 255],
        );
    }
    for mode in 12..=15 {
        pixels(&stack(mode, &[200, 255], &[100, 255]), [100, 100, 100, 255]);
    }
    pixels(&stack(1, &[200, 255], &[100, 255]), [78, 78, 78, 255]);
}

#[test]
fn opacity_and_group_isolation() {
    for (back, top, alpha, expected) in [
        (128, 255, 255, [92, 143, 92, 255]),
        (255, 255, 255, [82, 82, 31, 255]),
        (255, 128, 255, [143, 92, 41, 255]),
        (255, 255, 128, [143, 92, 41, 255]),
    ] {
        let mut upper = layer(0, false, top);
        upper[16] = 1;
        let mut paint = cel(1, 2, false, &[102, 204, 153, 255].repeat(4));
        paint[12] = alpha;
        pixels(
            &file(
                2,
                32,
                &[
                    layer(0, false, back),
                    upper,
                    cel(0, 2, false, &[204, 102, 51, 255].repeat(4)),
                    paint,
                ],
            ),
            expected,
        );
    }
    let mut inside = layer(1, false, 255);
    inside[16] = 1;
    let mut bytes = file(
        2,
        32,
        &[
            layer(0, false, 255),
            layer(0, true, 255),
            inside,
            cel(0, 2, false, &[128, 64, 32, 255].repeat(4)),
            cel(2, 2, false, &[255, 0, 255, 255].repeat(4)),
        ],
    );
    pixels(&bytes, [255, 0, 255, 255]);
    bytes[14] = 1;
    pixels(&bytes, [128, 0, 32, 255]);
}

fn clip(length: u16, direction: u8, repeats: u16) -> Clip {
    let mut tag = vec![0; 27];
    tag[0] = 1;
    tag[12..14].copy_from_slice(&(length - 1).to_le_bytes());
    tag[14] = direction;
    tag[15..17].copy_from_slice(&repeats.to_le_bytes());
    tag.extend([1, 0, b't']);
    let mut bytes = file(
        2,
        32,
        &[
            layer(0, false, 255),
            cel(0, 2, false, &[255, 0, 0, 255].repeat(4)),
            chunk(0x2018, &tag),
        ],
    );
    bytes[6..8].copy_from_slice(&length.to_le_bytes());
    let empty = file(2, 32, &[]);
    for _ in 1..length {
        bytes.extend_from_slice(&empty[128..]);
    }
    let size = bytes.len() as u32;
    bytes[..4].copy_from_slice(&size.to_le_bytes());
    parse(&bytes)
        .unwrap()
        .make_sprite_sheet("a", Layout::default())
        .unwrap()
        .clips
        .remove(0)
}

#[test]
fn ping_pong_ends_and_finite_repetitions() {
    for (length, mode, frames) in [
        (1, 2, &[0][..]),
        (1, 3, &[0]),
        (2, 2, &[0, 1]),
        (2, 3, &[1, 0]),
        (4, 2, &[0, 1, 2, 3, 2, 1]),
        (4, 3, &[3, 2, 1, 0, 1, 2]),
    ] {
        let c = clip(length, mode, 0);
        assert_eq!(c.frames, frames);
        assert!(c.looping);
    }
    for mode in 0..=3 {
        assert!(clip(3, mode, 0).looping);
    }
    for (length, mode, repeats, frames) in [
        (3, 0, 1, &[0, 1, 2][..]),
        (2, 0, 2, &[0, 1, 0, 1]),
        (4, 1, 2, &[3, 2, 1, 0, 3, 2, 1, 0]),
        (3, 2, 1, &[0, 1, 2]),
        (2, 2, 2, &[0, 1, 0]),
        (2, 2, 3, &[0, 1, 0, 1]),
        (4, 2, 2, &[0, 1, 2, 3, 2, 1, 0]),
        (3, 2, 3, &[0, 1, 2, 1, 0, 1, 2]),
        (4, 3, 1, &[3, 2, 1, 0]),
        (4, 3, 2, &[3, 2, 1, 0, 1, 2, 3]),
        (1, 2, 3, &[0, 0, 0]),
    ] {
        let c = clip(length, mode, repeats);
        assert_eq!(c.frames, frames);
        assert!(!c.looping);
    }
    assert_eq!(clip(2, 0, u16::MAX).frames.len(), 256);
    assert_eq!(clip(3, 2, u16::MAX).frames.len(), 255);
}

#[test]
fn group_pictures_start_empty_for_every_group_and_frame() {
    let mut bytes = file(
        2,
        32,
        &[
            layer(0, true, 200),
            layer(1, false, 255),
            layer(0, true, 200),
            layer(1, false, 255),
            cel(1, 2, false, &[255, 0, 0, 255].repeat(4)),
            cel(3, 1, false, &[0, 0, 255, 255]),
        ],
    );
    let green = cel(3, 1, false, &[0, 255, 0, 255]);
    let size = 16 + green.len() as u32;
    bytes.extend(size.to_le_bytes());
    bytes.extend(0xf1fa_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(100_u16.to_le_bytes());
    bytes.extend([0; 2]);
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend(green);
    bytes[6] = 2;
    let length = bytes.len() as u32;
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    let mut frames = Vec::new();
    parse(&bytes)
        .unwrap()
        .compose_frames(|_, canvas| frames.push(canvas.to_vec()))
        .unwrap();
    let pixel = u32::from_be_bytes;
    let red = pixel([255, 0, 0, 200]);
    assert_eq!(
        frames,
        [
            vec![pixel([45, 0, 210, 243]), red, red, red],
            vec![pixel([0, 255, 0, 200]), 0, 0, 0],
        ]
    );
}

fn scalar_over(mode: u16, color: u32, pixel: u32, opacity: f32) -> u32 {
    if color & 255 == 0 {
        return pixel;
    }
    if opacity == 1.0 && (pixel == 0 || (mode == 0 && color & 255 == 255)) {
        return color;
    }
    let source = color.to_be_bytes();
    let backdrop = pixel.to_be_bytes();
    let sa = source[3] as f32 * opacity / 255.0;
    let ba = backdrop[3] as f32 / 255.0;
    let mix = |b: [f32; 3], s: [f32; 3]| -> [f32; 3] {
        let extremes = |c: [f32; 3]| (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let sat = |c: [f32; 3]| {
            let (lo, hi) = extremes(c);
            hi - lo
        };
        let saturate = |c: [f32; 3], v: f32| {
            let (lo, hi) = extremes(c);
            if hi > lo {
                c.map(|x| (x - lo) * v / (hi - lo))
            } else {
                [0.0; 3]
            }
        };
        let illuminate = |c: [f32; 3], v: f32| {
            let shift = v - lum(c);
            let mut rgb = c.map(|x| x + shift);
            let (lo, hi) = extremes(rgb);
            if lo < 0.0 && v > lo {
                let k = v / (v - lo);
                rgb = rgb.map(|x| v + (x - v) * k);
            }
            if hi > 1.0 && hi > v {
                let k = (1.0 - v) / (hi - v);
                rgb = rgb.map(|x| v + (x - v) * k);
            }
            rgb
        };
        let hard_light = |bv: f32, sv: f32| {
            if sv <= 0.5 {
                2.0 * bv * sv
            } else {
                1.0 - 2.0 * (1.0 - bv) * (1.0 - sv)
            }
        };
        match mode {
            12 => illuminate(saturate(s, sat(b)), lum(b)),
            13 => illuminate(saturate(b, sat(s)), lum(b)),
            14 => illuminate(s, lum(b)),
            15 => illuminate(b, lum(s)),
            _ => std::array::from_fn(|i| match mode {
                1 => b[i] * s[i],
                2 => b[i] + s[i] - b[i] * s[i],
                3 => hard_light(s[i], b[i]),
                4 => b[i].min(s[i]),
                5 => b[i].max(s[i]),
                6 if b[i] == 0.0 => 0.0,
                6 if s[i] == 1.0 => 1.0,
                6 => (b[i] / (1.0 - s[i])).min(1.0),
                7 if b[i] == 1.0 => 1.0,
                7 if s[i] == 0.0 => 0.0,
                7 => 1.0 - ((1.0 - b[i]) / s[i]).min(1.0),
                8 => hard_light(b[i], s[i]),
                9 if s[i] <= 0.5 => b[i] - (1.0 - 2.0 * s[i]) * b[i] * (1.0 - b[i]),
                9 => {
                    let d = if b[i] <= 0.25 {
                        ((16.0 * b[i] - 12.0) * b[i] + 4.0) * b[i]
                    } else {
                        b[i].sqrt()
                    };
                    b[i] + (2.0 * s[i] - 1.0) * (d - b[i])
                }
                10 => (b[i] - s[i]).abs(),
                11 => b[i] + s[i] - 2.0 * b[i] * s[i],
                16 => (b[i] + s[i]).min(1.0),
                17 => (b[i] - s[i]).max(0.0),
                18 if b[i] == 0.0 => 0.0,
                18 if b[i] >= s[i] => 1.0,
                18 => b[i] / s[i],
                _ => s[i],
            }),
        }
    };
    if mode != 0 && sa == 1.0 && ba == 1.0 {
        let s = std::array::from_fn(|i| source[i] as f32 / 255.0);
        let b = std::array::from_fn(|i| backdrop[i] as f32 / 255.0);
        let m = mix(b, s);
        let [r, g, b] = m.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        return u32::from_be_bytes([r, g, b, 255]);
    }
    let uncovered = 1.0 - sa;
    let alpha = sa + ba * uncovered;
    if alpha == 0.0 {
        return 0;
    }
    if ba == 0.0 {
        return u32::from_be_bytes([source[0], source[1], source[2], (alpha * 255.0 + 0.5) as u8]);
    }
    let [r, g, b]: [u8; 3] = if mode == 0 {
        std::array::from_fn(|i| {
            ((source[i] as f32 * sa + backdrop[i] as f32 * ba * uncovered) / alpha + 0.5) as u8
        })
    } else {
        let s = std::array::from_fn(|i| source[i] as f32 / 255.0);
        let b = std::array::from_fn(|i| backdrop[i] as f32 / 255.0);
        let m = mix(b, s);
        let both = sa * ba / alpha;
        let behind = ba * uncovered / alpha;
        if ba == 1.0 {
            std::array::from_fn(|i| {
                ((m[i] * both + b[i] * behind).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            })
        } else {
            let own = sa * (1.0 - ba) / alpha;
            std::array::from_fn(|i| {
                ((s[i] * own + m[i] * both + b[i] * behind).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            })
        }
    };
    u32::from_be_bytes([r, g, b, (alpha * 255.0 + 0.5) as u8])
}

#[test]
fn quad_blending_matches_scalar_across_all_modes_widths_and_opacities() {
    let mut state = 0x5eed_cafe_1234_5678_u64;
    let mut next_u8 = || -> u8 {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 56) as u8
    };
    let edge_alphas = [0_u8, 1, 64, 127, 128, 200, 254, 255];
    let mut make_rgba = |count: usize, mode_kind: usize| -> Vec<u8> {
        let mut out = Vec::with_capacity(count * 4);
        for i in 0..count {
            let (r, g, b) = if i % 11 == 0 {
                let v = [0_u8, 64, 128, 255][i % 4];
                (v, v, v)
            } else {
                (next_u8(), next_u8(), next_u8())
            };
            let a = match mode_kind {
                0 => 0,
                1 => 255,
                2 => edge_alphas[i % edge_alphas.len()],
                _ => match i % 5 {
                    0 => 0,
                    1 | 2 => 255,
                    _ => next_u8(),
                },
            };
            out.extend_from_slice(&[r, g, b, a]);
        }
        out
    };

    for side in [1_u16, 2, 3, 4, 5, 7, 11] {
        let count = usize::from(side) * usize::from(side);
        for back_kind in 0..4 {
            let back_bytes = make_rgba(count, back_kind);
            let front_bytes = make_rgba(count, 3);
            for (layer_op, cel_op) in [(255_u8, 255_u8), (200, 255), (255, 128), (1, 1), (0, 255)] {
                let opacity = cel_op as f32 / 255.0 * layer_op as f32 / 255.0;
                for mode in 0..=18_u16 {
                    let mut top = layer(0, false, layer_op);
                    top[16] = mode as u8;
                    let mut front_cel = cel(1, side, false, &front_bytes);
                    front_cel[12] = cel_op;
                    let bytes = file(
                        side,
                        32,
                        &[
                            layer(0, false, 255),
                            top,
                            cel(0, side, false, &back_bytes),
                            front_cel,
                        ],
                    );
                    let mut expected = vec![0_u32; count];
                    for (dst, px) in expected.iter_mut().zip(back_bytes.chunks_exact(4)) {
                        *dst = scalar_over(0, u32::from_be_bytes([px[0], px[1], px[2], px[3]]), 0, 1.0);
                    }
                    for (dst, px) in expected.iter_mut().zip(front_bytes.chunks_exact(4)) {
                        *dst = scalar_over(mode, u32::from_be_bytes([px[0], px[1], px[2], px[3]]), *dst, opacity);
                    }
                    let mut actual = Vec::new();
                    parse(&bytes)
                        .unwrap()
                        .compose_frames(|_, canvas| actual = canvas.to_vec())
                        .unwrap();
                    assert_eq!(actual, expected, "side={side} back={back_kind} mode={mode} op=({layer_op},{cel_op})");
                }
            }
        }
    }
}

#[test]
fn group_and_multithreaded_composition_matches_scalar_bit_for_bit() {
    let mut state = 0x1234_5678_9abc_def0_u64;
    let mut next_u8 = || -> u8 {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 56) as u8
    };
    let side = 13_u16;
    let count = usize::from(side) * usize::from(side);
    let mut back = vec![0_u8; count * 4];
    let mut mid = vec![0_u8; count * 4];
    let mut top = vec![0_u8; count * 4];
    for i in 0..count {
        for buf in [&mut back, &mut mid, &mut top] {
            buf[i * 4] = next_u8();
            buf[i * 4 + 1] = next_u8();
            buf[i * 4 + 2] = next_u8();
            buf[i * 4 + 3] = if i % 6 == 0 { 0 } else if i % 3 == 0 { 255 } else { next_u8() };
        }
    }
    let mut mid_layer = layer(1, false, 210);
    mid_layer[16] = 12;
    let mut group_layer = layer(0, true, 180);
    group_layer[16] = 9;
    let mut top_layer = layer(1, false, 230);
    top_layer[16] = 6;
    let mut bytes = file(
        side,
        32,
        &[
            layer(0, false, 255),
            group_layer,
            mid_layer,
            top_layer,
            cel(0, side, false, &back),
            cel(2, side, false, &mid),
            cel(3, side, false, &top),
        ],
    );
    bytes[14] = 3;

    let mut expected_group = vec![0_u32; count];
    for (dst, px) in expected_group.iter_mut().zip(mid.chunks_exact(4)) {
        *dst = scalar_over(12, u32::from_be_bytes([px[0], px[1], px[2], px[3]]), *dst, 210.0 / 255.0);
    }
    for (dst, px) in expected_group.iter_mut().zip(top.chunks_exact(4)) {
        *dst = scalar_over(6, u32::from_be_bytes([px[0], px[1], px[2], px[3]]), *dst, 230.0 / 255.0);
    }
    let mut expected = vec![0_u32; count];
    for (dst, px) in expected.iter_mut().zip(back.chunks_exact(4)) {
        *dst = scalar_over(0, u32::from_be_bytes([px[0], px[1], px[2], px[3]]), 0, 1.0);
    }
    for (dst, &gp) in expected.iter_mut().zip(&expected_group) {
        *dst = scalar_over(9, gp, *dst, 180.0 / 255.0);
    }

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let data = bytes.clone();
            let want = expected.clone();
            std::thread::spawn(move || {
                let mut got = Vec::new();
                parse(&data)
                    .unwrap()
                    .compose_frames(|_, canvas| got = canvas.to_vec())
                    .unwrap();
                assert_eq!(got, want);
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
}

#[test]
fn linked_prefix_dirty_restore_matches_independent_frames() {
    fn multi_frame(side: u16, frames: &[Vec<Vec<u8>>]) -> Vec<u8> {
        let mut data = vec![0u8; 128];
        for (at, n) in [
            (4, 0xa5e0u16),
            (6, frames.len() as u16),
            (8, side),
            (10, side),
            (12, 32u16),
            (14, 3u16),
        ] {
            data[at..at + 2].copy_from_slice(&n.to_le_bytes());
        }
        for chunks in frames {
            let start = data.len();
            data.extend_from_slice(&[0u8; 16]);
            data[start + 4..start + 6].copy_from_slice(&0xf1fau16.to_le_bytes());
            data[start + 8..start + 10].copy_from_slice(&100u16.to_le_bytes());
            data[start + 12..start + 16].copy_from_slice(&(chunks.len() as u32).to_le_bytes());
            for chunk in chunks {
                data.extend_from_slice(chunk);
            }
            let frame_len = (data.len() - start) as u32;
            data[start..start + 4].copy_from_slice(&frame_len.to_le_bytes());
        }
        let total = data.len() as u32;
        data[..4].copy_from_slice(&total.to_le_bytes());
        data
    }

    fn placed_cel(layer: u8, x: i16, y: i16, size: u16, opacity: u8, z: i16, pixels: &[u8]) -> Vec<u8> {
        let mut data = vec![0u8; 16];
        data[0] = layer;
        data[2..4].copy_from_slice(&x.to_le_bytes());
        data[4..6].copy_from_slice(&y.to_le_bytes());
        data[6] = opacity;
        data[7] = 0;
        data[9..11].copy_from_slice(&z.to_le_bytes());
        data.extend_from_slice(&size.to_le_bytes());
        data.extend_from_slice(&size.to_le_bytes());
        data.extend_from_slice(pixels);
        chunk(0x2005, &data)
    }

    fn linked_cel(layer: u8, frame: u16, x: i16, y: i16, opacity: u8, z: i16) -> Vec<u8> {
        let mut data = vec![0u8; 18];
        data[0] = layer;
        data[2..4].copy_from_slice(&x.to_le_bytes());
        data[4..6].copy_from_slice(&y.to_le_bytes());
        data[6] = opacity;
        data[7] = 1;
        data[9..11].copy_from_slice(&z.to_le_bytes());
        data[16..18].copy_from_slice(&frame.to_le_bytes());
        chunk(0x2005, &data)
    }

    let side = 16u16;
    let fill = |w: usize, seed: u8, alpha: u8| -> Vec<u8> {
        (0..w * w)
            .flat_map(|i| {
                let v = seed.wrapping_add((i * 13) as u8);
                [v, v.wrapping_mul(3), 255u8.wrapping_sub(v), alpha]
            })
            .collect()
    };

    let bg0 = fill(16, 17, 255);
    let bg6 = fill(16, 91, 255);
    let badge0 = fill(4, 41, 220);
    let badge4 = fill(4, 133, 200);
    let ov_a = fill(5, 73, 180);
    let ov_b = fill(5, 199, 255);
    let grp_a = fill(4, 55, 210);
    let grp_b = fill(4, 155, 170);

    let mut overlay_layer = layer(0, false, 230);
    overlay_layer[16] = 1;
    let mut group_layer = layer(0, true, 180);
    group_layer[16] = 2;
    let group_child = layer(1, false, 255);
    let layers = vec![
        layer(0, false, 255),
        layer(0, false, 255),
        overlay_layer,
        group_layer,
        group_child,
    ];

    let specs: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
        ),
        (
            linked_cel(0, 0, 0, 0, 255, 0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
        ),
        (
            linked_cel(0, 0, 0, 0, 255, 0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
        ),
        (
            linked_cel(0, 0, 0, 0, 255, 0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
        ),
        (
            linked_cel(0, 0, 0, 0, 255, 0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
        ),
        (
            linked_cel(0, 0, 0, 0, 255, 0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg0),
        ),
        (
            placed_cel(0, 0, 0, 16, 255, 0, &bg6),
            placed_cel(0, 0, 0, 16, 255, 0, &bg6),
        ),
        (
            linked_cel(0, 6, 0, 0, 255, 0),
            placed_cel(0, 0, 0, 16, 255, 0, &bg6),
        ),
    ];

    let badges: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (placed_cel(1, 1, 1, 4, 255, 0, &badge0), placed_cel(1, 1, 1, 4, 255, 0, &badge0)),
        (linked_cel(1, 0, 1, 1, 255, 0), placed_cel(1, 1, 1, 4, 255, 0, &badge0)),
        (linked_cel(1, 0, 1, 1, 255, 0), placed_cel(1, 1, 1, 4, 255, 0, &badge0)),
        (linked_cel(1, 0, 1, 1, 255, 0), placed_cel(1, 1, 1, 4, 255, 0, &badge0)),
        (placed_cel(1, 2, 2, 4, 255, 0, &badge4), placed_cel(1, 2, 2, 4, 255, 0, &badge4)),
        (linked_cel(1, 4, 2, 2, 255, 0), placed_cel(1, 2, 2, 4, 255, 0, &badge4)),
        (linked_cel(1, 4, 2, 2, 255, 0), placed_cel(1, 2, 2, 4, 255, 0, &badge4)),
        (linked_cel(1, 4, 2, 2, 255, 0), placed_cel(1, 2, 2, 4, 255, 0, &badge4)),
    ];

    let overlays = [
        placed_cel(2, 2, 2, 5, 255, 0, &ov_a),
        placed_cel(2, 7, 3, 5, 200, 0, &ov_b),
        placed_cel(2, 10, 9, 5, 255, 0, &ov_a),
        placed_cel(2, 3, 3, 5, 255, -5, &ov_b),
        placed_cel(2, 5, 6, 5, 255, 0, &ov_a),
        linked_cel(2, 4, 5, 6, 255, 0),
        placed_cel(2, 0, 11, 5, 190, 0, &ov_b),
        placed_cel(2, 11, 0, 5, 255, 0, &ov_a),
    ];

    let overlays_standalone = [
        placed_cel(2, 2, 2, 5, 255, 0, &ov_a),
        placed_cel(2, 7, 3, 5, 200, 0, &ov_b),
        placed_cel(2, 10, 9, 5, 255, 0, &ov_a),
        placed_cel(2, 3, 3, 5, 255, -5, &ov_b),
        placed_cel(2, 5, 6, 5, 255, 0, &ov_a),
        placed_cel(2, 5, 6, 5, 255, 0, &ov_a),
        placed_cel(2, 0, 11, 5, 190, 0, &ov_b),
        placed_cel(2, 11, 0, 5, 255, 0, &ov_a),
    ];

    let groups = [
        placed_cel(4, 1, 9, 4, 255, 0, &grp_a),
        placed_cel(4, 9, 1, 4, 255, 0, &grp_b),
        placed_cel(4, 6, 6, 4, 255, 0, &grp_a),
        placed_cel(4, 11, 11, 4, 255, 0, &grp_b),
        placed_cel(4, 4, 10, 4, 255, 0, &grp_a),
        linked_cel(4, 4, 4, 10, 255, 0),
        placed_cel(4, 8, 2, 4, 255, 0, &grp_b),
        placed_cel(4, 2, 8, 4, 255, 0, &grp_a),
    ];

    let groups_standalone = [
        placed_cel(4, 1, 9, 4, 255, 0, &grp_a),
        placed_cel(4, 9, 1, 4, 255, 0, &grp_b),
        placed_cel(4, 6, 6, 4, 255, 0, &grp_a),
        placed_cel(4, 11, 11, 4, 255, 0, &grp_b),
        placed_cel(4, 4, 10, 4, 255, 0, &grp_a),
        placed_cel(4, 4, 10, 4, 255, 0, &grp_a),
        placed_cel(4, 8, 2, 4, 255, 0, &grp_b),
        placed_cel(4, 2, 8, 4, 255, 0, &grp_a),
    ];

    let mut all_frames = Vec::new();
    let mut expected = Vec::new();
    for i in 0..specs.len() {
        let mut frame_chunks = if i == 0 { layers.clone() } else { Vec::new() };
        frame_chunks.push(specs[i].0.clone());
        frame_chunks.push(badges[i].0.clone());
        frame_chunks.push(overlays[i].clone());
        frame_chunks.push(groups[i].clone());
        all_frames.push(frame_chunks);

        let mut single_chunks = layers.clone();
        single_chunks.push(specs[i].1.clone());
        single_chunks.push(badges[i].1.clone());
        single_chunks.push(overlays_standalone[i].clone());
        single_chunks.push(groups_standalone[i].clone());
        let single = multi_frame(side, &[single_chunks]);
        let mut pixels = Vec::new();
        parse(&single)
            .unwrap()
            .compose_frames(|_, canvas| pixels = canvas.to_vec())
            .unwrap();
        expected.push(pixels);
    }

    let bytes = multi_frame(side, &all_frames);
    let mut got = Vec::new();
    parse(&bytes)
        .unwrap()
        .compose_frames(|_, canvas| got.push(canvas.to_vec()))
        .unwrap();
    assert_eq!(got.len(), expected.len());
    for (i, (actual, want)) in got.iter().zip(&expected).enumerate() {
        assert_eq!(actual, want, "frame {i} mismatch");
    }
}

#[test]
fn integer_fast_paths_match_scalar_exhaustively() {
    let mut back = Vec::with_capacity(256 * 256 * 4);
    let mut front = Vec::with_capacity(256 * 256 * 4);
    for b in 0..=255u8 {
        for s in 0..=255u8 {
            back.extend_from_slice(&[b, 255 - b, b.wrapping_mul(3), 255]);
            front.extend_from_slice(&[s, 255 - s, s.wrapping_mul(5), if (b ^ s) == 17 { 0 } else { 255 }]);
        }
    }
    for mode in 0..=18u8 {
        let mut upper = layer(0, false, 255);
        upper[16] = mode;
        let bytes = file(
            256,
            32,
            &[
                layer(0, false, 255),
                upper,
                cel(0, 256, false, &back),
                cel(1, 256, false, &front),
            ],
        );
        let mut got = Vec::new();
        parse(&bytes)
            .unwrap()
            .compose_frames(|_, canvas| got = canvas.to_vec())
            .unwrap();
        for (i, (&actual, (bp, fp))) in got
            .iter()
            .zip(back.as_chunks::<4>().0.iter().zip(front.as_chunks::<4>().0.iter()))
            .enumerate()
        {
            let want = scalar_over(u16::from(mode), u32::from_be_bytes(*fp), u32::from_be_bytes(*bp), 1.0);
            assert_eq!(actual, want, "mode {mode} pixel {i}");
        }
    }

    let mut back_n = Vec::with_capacity(256 * 256 * 4);
    let mut front_n = Vec::with_capacity(256 * 256 * 4);
    for a in 0..=255u8 {
        for x in 0..=255u8 {
            let b = x.wrapping_mul(7).wrapping_add(a);
            let s = x.wrapping_mul(13).wrapping_add(255 - a);
            back_n.extend_from_slice(&[b, 255 - b, x, 255]);
            front_n.extend_from_slice(&[s, 255 - s, 255 - x, a]);
        }
    }
    let bytes = file(
        256,
        32,
        &[
            layer(0, false, 255),
            layer(0, false, 255),
            cel(0, 256, false, &back_n),
            cel(1, 256, false, &front_n),
        ],
    );
    let mut got = Vec::new();
    parse(&bytes)
        .unwrap()
        .compose_frames(|_, canvas| got = canvas.to_vec())
        .unwrap();
    for (i, (&actual, (bp, fp))) in got
        .iter()
        .zip(back_n.as_chunks::<4>().0.iter().zip(front_n.as_chunks::<4>().0.iter()))
        .enumerate()
    {
        let want = scalar_over(0, u32::from_be_bytes(*fp), u32::from_be_bytes(*bp), 1.0);
        assert_eq!(actual, want, "normal alpha pixel {i}");
    }
}
