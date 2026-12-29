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
