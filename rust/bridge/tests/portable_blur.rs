#![forbid(unsafe_code)]

use loom_pixels::{convolve, extend, kernel};

#[test]
fn convolution_uses_transparent_or_extended_edges() {
    let weights = [0.25, 0.5, 0.25];
    for (extend, first) in [(false, 0.5), (true, 0.75)] {
        let mut pixels = [1., 0., 0., 1., 0., 0., 0., 0.];
        assert!(convolve(&mut pixels, 2, 1, true, &weights, extend));
        assert_eq!(pixels, [first, 0., 0., first, 0.25, 0., 0., 0.25]);
    }
}

#[test]
fn extreme_kernel_and_extension_inputs_stay_bounded() {
    assert_eq!(kernel(f32::INFINITY), [1.]);
    assert_eq!(kernel(f32::NAN), [1.]);
    assert_eq!(kernel(1e20).len(), 4096 * 2 + 1);
    let mut pixels = [0.5; 64];
    assert!(extend(&mut pixels, 4, 4, [-1e20, f32::NAN, 1e20, f32::INFINITY]));
    assert_eq!(pixels, [0.5; 64]);
}

#[test]
fn convolution_matches_a_plain_sum_on_every_size() {
    let mut seed = 3_u64;
    for (width, height) in [(1, 1), (1, 6), (2, 3), (5, 4), (7, 9), (12, 5)] {
        let source: Vec<_> = (0..width * height * 4)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 40) as f32 / (1 << 24) as f32
            })
            .collect();
        for sigma in [0.4, 1.5, 4.] {
            let weights = kernel(sigma);
            let reach = (weights.len() / 2) as isize;
            for (horizontal, extend) in [(true, true), (true, false), (false, true), (false, false)] {
                let mut result = source.clone();
                assert!(convolve(&mut result, width, height, horizontal, &weights, extend));
                let last = (if horizontal { width } else { height }) as isize - 1;
                for (index, value) in result.iter().enumerate() {
                    let (x, y, channel) = (index / 4 % width, index / 4 / width, index % 4);
                    let mut sum = 0.;
                    for (tap, weight) in weights.iter().enumerate() {
                        let place = (if horizontal { x } else { y }) as isize + tap as isize - reach;
                        if extend || (0..=last).contains(&place) {
                            let near = place.clamp(0, last) as usize;
                            let pixel = if horizontal { y * width + near } else { near * width + x };
                            sum += source[pixel * 4 + channel] * weight;
                        }
                    }
                    assert!((value - sum).abs() <= 1e-6, "{width}x{height} at {index}: {value} != {sum}");
                }
            }
        }
    }
}

#[test]
fn constant_box_blur_preserves_channels_and_padding_even_with_large_kernels() {
    let mut image = [12, 34, 56, 78].repeat(3);
    image.extend([0xaa, 0xbb]);
    image.extend([12, 34, 56, 78].repeat(3));
    image.extend([0xcc, 0xdd]);
    let mut padded = image.clone();
    loom_pixels::box_blur(&mut padded, 3, 2, 14, 9, 3);
    assert_eq!(padded, image);
    for kernel in [8191, u32::MAX as usize] {
        let mut pixels = vec![255; 70 * 70 * 4];
        loom_pixels::box_blur(&mut pixels, 70, 70, 280, kernel, 3);
        assert_eq!(pixels, [255; 70 * 70 * 4]);
    }
}

#[test]
fn one_pass_spreads_each_channel_symmetrically_without_touching_padding() {
    let mut pixels = [0; 5 * 22];
    for (y, row) in pixels.chunks_exact_mut(22).enumerate() {
        row[20..].copy_from_slice(&[0x80 + y as u8, 0xf0 - y as u8]);
    }
    pixels[52..56].copy_from_slice(&[255, 128, 64, 255]);
    loom_pixels::box_blur(&mut pixels, 5, 5, 22, 3, 1);
    for (y, row) in pixels.chunks_exact(22).enumerate() {
        for (x, pixel) in row.chunks_exact(4).enumerate() {
            let inside = (1..4).contains(&x) && (1..4).contains(&y);
            assert_eq!(pixel, if inside { [28, 14, 7, 28] } else { [0; 4] });
        }
        assert_eq!(row[20..], [0x80 + y as u8, 0xf0 - y as u8]);
    }
}

#[test]
fn three_box_passes_match_independent_clamped_sums_on_a_padded_rectangle() {
    let mut pixels = [0; 3 * 32];
    for (y, row) in pixels.chunks_exact_mut(32).enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().take(7).enumerate() {
            *pixel = [(37, 91), (13, 53), (61, 19), (7, 113)].map(|(a, b)| (x * a + y * b) as u8);
        }
        for (i, byte) in row[28..].iter_mut().enumerate() {
            *byte = (0xa0 + y * 16 + i) as u8;
        }
    }
    let mut expected = pixels;
    for horizontal in [true, false].repeat(3) {
        let source = expected;
        for (y, row) in expected.chunks_exact_mut(32).enumerate() {
            for (i, byte) in row[..28].iter_mut().enumerate() {
                let sum: usize = (0..5)
                    .map(|tap| {
                        let offset = |at: usize, last| (at + tap).saturating_sub(2).min(last);
                        let (x, line) = if horizontal { (offset(i / 4, 6), y) } else { (i / 4, offset(y, 2)) };
                        source[line * 32 + x * 4 + i % 4] as usize
                    })
                    .sum();
                *byte = ((sum + 2) / 5) as u8;
            }
        }
    }
    loom_pixels::box_blur(&mut pixels, 7, 3, 32, 5, 3);
    assert_eq!(pixels, expected);
}
