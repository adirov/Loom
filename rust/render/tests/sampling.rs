#![forbid(unsafe_code)]

use loom_render::{
    list::Error,
    sampling::*,
    vector::{VectorPaint, VectorPicture},
};
use loom_runtime::document::VectorGradient;

#[test]
fn nearest_enlarges_and_trilinear_shrinks() {
    use Step::*;
    for (kind, size, shown, expected) in [
        ("nearest", [2, 1], [8., 4.], Some(Enlarge(4))),
        ("nearest", [2, 1], [10., 1.], Some(Enlarge(8))),
        ("nearest", [20, 20], [20., 10.], None),
        ("trilinear", [100, 80], [25., 20.], Some(Halve(2))),
        ("trilinear", [100, 80], [40., 20.], Some(Halve(1))),
        ("trilinear", [100, 80], [60., 20.], None),
        ("trilinear", [8, 2], [1., 0.25], Some(Halve(1))),
    ] {
        assert_eq!(Sampling::from(kind).step(size, shown), expected);
    }
    for name in ["", "linear", "cubic"] {
        assert_eq!(Sampling::from(name).step([2, 1], [80., 40.]), None);
    }
}

#[test]
fn large_invalid_and_infinite_sizes_are_bounded() {
    for (side, factor) in [(2048, Some(2)), (1, Some(64)), (8192, None)] {
        assert_eq!(
            Sampling::Nearest.step([side; 2], [1e6; 2]),
            factor.map(Step::Enlarge)
        );
    }
    assert_eq!(Sampling::Nearest.step([0, 4], [10.; 2]), None);
    assert_eq!(Sampling::Nearest.step([4; 2], [f64::INFINITY, 10.]), None);
    assert_eq!(
        Sampling::Trilinear.step([usize::MAX; 2], [1.; 2]),
        Some(Step::Halve(usize::BITS as usize - 1))
    );
    assert_eq!(
        sample(Step::Nearest([usize::MAX; 2]), vec![0; 4], [1; 2]),
        Err(Error::Limit)
    );
    assert_eq!(bytes([usize::MAX, 3]), Err(Error::Limit));
}

#[test]
fn each_pixel_is_repeated_as_a_square() {
    let a = [1, 2, 3, 4];
    let b = [5, 6, 7, 8];
    assert_eq!(
        sample(Step::Enlarge(2), [a, b].concat(), [2, 1]).unwrap(),
        ([a, a, b, b, a, a, b, b].concat(), 4)
    );
    assert!(sample(Step::Enlarge(2), a.to_vec(), [2, 1]).is_err());
}

#[test]
fn halving_averages_all_pixels_on_an_odd_edge() {
    let pixels: Vec<_> = [0, 10, 100, 40, 50, 20, 30, 100, 40, 51]
        .into_iter()
        .flat_map(|v| [v, v, v, 255])
        .collect();
    for n in [1, 3] {
        assert_eq!(
            sample(Step::Halve(n), pixels.clone(), [5, 2]).unwrap(),
            (vec![15, 15, 15, 255, 64, 64, 64, 255], 2)
        );
    }
}

#[test]
fn sampling_matches_individual_pixels_and_swift() {
    let reference =
        std::env::var_os("LOOM_SAMPLING_BYTES").map(|path| std::fs::read(path).unwrap());
    let mut nearest = 0xcbf29ce484222325u64;
    let mut stepped = nearest;
    let record = |word: &mut u64, data: &[u8]| {
        for &byte in data {
            *word = (*word ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    };
    let mut offset = 0;
    let mut check = |data: &[u8]| {
        if let Some(bytes) = &reference {
            let expected = &bytes[offset..offset + data.len()];
            if let Some(i) = expected.iter().zip(data).position(|(a, b)| a != b) {
                panic!(
                    "byte {} expected {} got {}",
                    offset + i,
                    expected[i],
                    data[i]
                );
            }
        }
        offset += data.len();
    };
    for w in 1..=19 {
        for h in 1..=19 {
            let pixels: Vec<_> = (0..w * h * 4).map(|x| (x * x * 31 + 250) as u8).collect();
            for (width, height) in [(1, 1), (w * 3, h * 3), (w + 2, h + 5), ((w / 2).max(1), 2)] {
                let (out, stride) =
                    sample(Step::Nearest([width, height]), pixels.clone(), [w, h]).unwrap();
                assert_eq!(stride, width);
                for y in 0..height {
                    for x in 0..width {
                        let src = ((2 * y + 1) * h / (2 * height) * w
                            + (2 * x + 1) * w / (2 * width))
                            * 4;
                        let dst = (y * width + x) * 4;
                        assert_eq!(out[dst..dst + 4], pixels[src..src + 4]);
                    }
                }
                check(&out);
                record(&mut nearest, &out);
            }
            for step in [Step::Enlarge(2), Step::Halve(1), Step::Halve(3)] {
                let (out, _) = sample(step, pixels.clone(), [w, h]).unwrap();
                check(&out);
                record(&mut stepped, &out);
                if step != Step::Halve(1) || w <= 1 || h <= 1 {
                    continue;
                }
                for y in 0..h / 2 {
                    for x in 0..w / 2 {
                        let end_x = if x == w / 2 - 1 { w } else { 2 * x + 2 };
                        let end_y = if y == h / 2 - 1 { h } else { 2 * y + 2 };
                        let count = (end_y - 2 * y) * (end_x - 2 * x);
                        for c in 0..4 {
                            let mut sum = count / 2;
                            for r in 2 * y..end_y {
                                for col in 2 * x..end_x {
                                    sum += pixels[(r * w + col) * 4 + c] as usize;
                                }
                            }
                            assert_eq!(out[(y * (w / 2) + x) * 4 + c], (sum / count) as u8);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(nearest, 0xe04859420c161e0d);
    assert_eq!(stepped, 0xb4af1b283eeb19cd);
    for a in [255u8, 254, 200, 128, 77, 20, 3, 2, 1, 0] {
        let levels: Vec<u8> = (0..=40)
            .step_by(if a == 255 { 1 } else { 8 })
            .chain((41..=255).step_by(if a == 255 { 6 } else { 19 }))
            .chain([255])
            .collect();
        let mut pixels = Vec::new();
        let mut expected = Vec::new();
        let light = |c: u8| {
            let x = (f32::from(c) / f32::from(a)).min(1.);
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        for &r in &levels {
            for &g in &levels {
                for &b in &levels {
                    pixels.extend([b, g, r, a]);
                    if a == 0 || r == g && g == b {
                        expected.extend([b, g, r, a]);
                        continue;
                    }
                    let y = 0.2225 * light(r) + 0.7169 * light(g) + 0.0606 * light(b);
                    let v = if y <= 0.0031308 {
                        12.92 * y
                    } else {
                        1.055 * y.powf(1. / 2.4) - 0.055
                    };
                    let gray = (v * f32::from(a)).round() as u8;
                    expected.extend([gray, gray, gray, a]);
                }
            }
        }
        let n = levels.len();
        gray_bgra(&mut pixels, [n, n * n], n * 4).unwrap();
        assert!(pixels == expected, "alpha {a}");
        check(&pixels);
    }
    assert_eq!(offset, 4_336_624);
    if let Some(bytes) = reference {
        assert_eq!(offset, bytes.len());
    }
}

#[test]
fn linear_light_keeps_alpha_and_neutral_channels() {
    let mut pixels = [
        0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 0, 0, 128, 128, 32, 64, 96, 128,
    ];
    gray_bgra(&mut pixels, [5, 1], 20).unwrap();
    assert_eq!(
        pixels,
        [
            130, 130, 130, 255, 220, 220, 220, 255, 70, 70, 70, 255, 65, 65, 65, 128, 72, 72, 72,
            128
        ]
    );
    for color in [
        0xff0000ffu32,
        0x00ff00ff,
        0x0000ffff,
        0x3388ffff,
        0x102030ff,
    ] {
        let [r, g, b, a] = color.to_be_bytes();
        let mut pixel = [b, g, r, a];
        gray_bgra(&mut pixel, [1, 1], 4).unwrap();
        assert_eq!(gray_rgba(color), u32::from_be_bytes(pixel));
    }
    assert_eq!(gray_rgba(0x07070740), 0x07070740);
    assert_eq!(gray_rgba(0xff000000), 0x82828200);
    assert_eq!(gray_rgba(0xff000040), 0x82828240);
}

#[test]
fn padding_transparency_and_partial_last_rows_are_untouched() {
    let mut pixels = [
        23, 184, 81, 192, 7, 7, 7, 50, 1, 2, 3, 4, 11, 12, 13, 0, 23, 184, 81, 192,
    ];
    gray_bgra(&mut pixels, [2, 2], 12).unwrap();
    assert_eq!(
        pixels,
        [
            162, 162, 162, 192, 7, 7, 7, 50, 1, 2, 3, 4, 11, 12, 13, 0, 162, 162, 162, 192
        ]
    );
    let source = [0, 0, 255, 255, 0, 255, 0, 255];
    for (w, h, row) in [(2, 2, 8), (2, 1, 4), (0, 1, 4), (1, 0, 4)] {
        let mut data = source;
        assert!(gray_bgra(&mut data, [w, h], row).is_err());
        assert_eq!(data, source);
    }
}

#[test]
fn recolor_preserves_geometry_and_indirect_paints() {
    let mut picture = VectorPicture::default();
    picture.nodes.to_mut().resize_with(2, Default::default);
    let nodes = picture.nodes.to_mut();
    nodes[0].fill = VectorPaint::Color(1);
    nodes[0].stroke = VectorPaint::Color(2);
    nodes[1].fill = VectorPaint::Current;
    nodes[1].stroke = VectorPaint::Gradient(0);
    picture.gradients.to_mut().push(VectorGradient {
        is_radial: false,
        is_user_space: false,
        spread: 0,
        transform: -1,
        coordinates: [0.; 6],
        stops: vec![(0., 3), (1., 4)],
    });
    picture.points.push(1.);
    picture.points.push(2.);
    recolor(&mut picture, |v| v + 10);
    assert_eq!(
        [picture.nodes[0].fill, picture.nodes[1].fill],
        [VectorPaint::Color(11), VectorPaint::Current]
    );
    assert_eq!(
        [picture.nodes[0].stroke, picture.nodes[1].stroke],
        [VectorPaint::Color(12), VectorPaint::Gradient(0)]
    );
    assert_eq!(picture.gradients[0].stops, [(0., 13), (1., 14)]);
    assert_eq!(picture.points.iter().collect::<Vec<_>>(), [1., 2.]);
}

#[test]
fn every_alpha_matches_a_double_precision_reference() {
    let mut source = Vec::new();
    let mut expected = Vec::new();
    let light = |x: f64| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    for a in 1..=255u8 {
        for (r, g, b) in [(a, a / 3, 0), (a / 4, a, a / 2), (0, a / 5, a)] {
            let alpha = f64::from(a);
            let y = 0.2225 * light(f64::from(r) / alpha)
                + 0.7169 * light(f64::from(g) / alpha)
                + 0.0606 * light(f64::from(b) / alpha);
            let v = if y <= 0.0031308 {
                12.92 * y
            } else {
                1.055 * y.powf(1. / 2.4) - 0.055
            };
            let value = (v * alpha).round() as u8;
            source.extend([b, g, r, a]);
            expected.extend([value, value, value, a]);
        }
    }
    let len = source.len();
    gray_bgra(&mut source, [len / 4, 1], len).unwrap();
    assert_eq!(source, expected);
}

#[test]
fn adjacent_colors_are_distinguished_in_each_channel() {
    let first = [40, 90, 180, 200];
    let brighter = [210, 250, 230, 200];
    for channel in 0..4 {
        let mut second = first;
        second[channel] = 255;
        for colors in [
            [first, second, first],
            [second, first, second],
            [brighter, second, brighter],
        ] {
            let mut all = colors.concat();
            gray_bgra(&mut all, [3, 1], 12).unwrap();
            for (part, mut pixel) in all.chunks_exact(4).zip(colors) {
                gray_bgra(&mut pixel, [1, 1], 4).unwrap();
                assert_eq!(part, pixel);
            }
        }
    }
    let source = [0, 0, 128, 128, 1, 2, 3, 4, 0, 255, 0, 255, 5, 6, 7, 8];
    let mut converted = source;
    gray_bgra(&mut converted, [1, 2], 8).unwrap();
    assert_eq!(
        converted,
        [65, 65, 65, 128, 1, 2, 3, 4, 220, 220, 220, 255, 5, 6, 7, 8]
    );
    assert_eq!(source[0], 0);
}

#[test]
fn halve_matches_reference_across_even_and_odd_sizes() {
    fn reference_halve(pixels: &mut [u8], w: usize, h: usize) {
        let pixels = pixels.as_chunks_mut::<4>().0;
        let (width, height) = (w / 2, h / 2);
        for y in 0..height {
            let rows = if y + 1 == height { h - 2 * y } else { 2 };
            for x in 0..width {
                let columns = if x + 1 == width { w - 2 * x } else { 2 };
                let start = 2 * (y * w + x);
                let count = (rows * columns) as u16;
                let mut sum = [count / 2; 4];
                for row in 0..rows {
                    let i = start + row * w;
                    for pixel in &pixels[i..i + columns] {
                        for ch in 0..4 {
                            sum[ch] += u16::from(pixel[ch]);
                        }
                    }
                }
                pixels[y * width + x] = sum.map(|v| (v / count) as u8);
            }
        }
    }

    for [w, h] in [[2, 2], [3, 2], [2, 3], [3, 3], [16, 16], [17, 16], [16, 17], [17, 17], [37, 29]] {
        let mut seed = (w * 131 + h * 17) as u64;
        let input: Vec<u8> = (0..w * h * 4)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 56) as u8
            })
            .collect();
        for times in 1..=3 {
            let (actual, actual_w) = sample(Step::Halve(times), input.clone(), [w, h]).unwrap();
            let mut expected = input.clone();
            let (mut ew, mut eh) = (w, h);
            for _ in 0..times {
                if ew <= 1 || eh <= 1 {
                    break;
                }
                reference_halve(&mut expected, ew, eh);
                ew /= 2;
                eh /= 2;
            }
            expected.truncate(ew * eh * 4);
            assert_eq!(actual_w, ew, "size {w}x{h} times {times}");
            assert_eq!(actual, expected, "size {w}x{h} times {times}");
        }
    }
}
