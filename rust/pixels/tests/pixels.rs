use loom_pixels::{Area, Blur, Canvas, Error, Image, Page, Runs, blur, bounds, box_blur, coverage, draw};

struct Dice(u64);

impl Dice {
    fn bits(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next(&mut self, count: usize) -> usize {
        (self.bits() >> 33) as usize % count
    }

    fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| (self.bits() >> 24) as u8).collect()
    }
}

fn box_mean(pixels: &[u8], width: usize, height: usize, kernel: usize) -> Vec<u8> {
    let half = kernel as i64 / 2;
    let mean = |source: &[u8], at: &dyn Fn(i64) -> usize| {
        let sum: usize = (-half..=half).map(|step| usize::from(source[at(step)])).sum();
        ((sum + kernel / 2) / kernel) as u8
    };
    let clamped = |at: usize, step: i64, count: usize| (at as i64 + step).clamp(0, count as i64 - 1) as usize;
    let place = |x: usize, y: usize, channel: usize| (y * width + x) * 4 + channel;
    let each = |source: &[u8], is_across: bool| {
        let mut result = vec![0; source.len()];
        for y in 0..height {
            for x in 0..width {
                for channel in 0..4 {
                    result[place(x, y, channel)] = mean(source, &|step| {
                        if is_across {
                            place(clamped(x, step, width), y, channel)
                        } else {
                            place(x, clamped(y, step, height), channel)
                        }
                    });
                }
            }
        }
        result
    };
    each(&each(pixels, true), false)
}

#[test]
fn box_blur_is_the_rounded_mean_of_its_box() {
    let mut dice = Dice(7);
    for (width, height) in [(1, 1), (1, 9), (17, 1), (200, 1), (15, 16), (33, 18)] {
        for kernel in [3, 5, 7, 9, 11, 63, 129, 255, 257, 511, 8191, 8193] {
            for source in [dice.bytes(width * height * 4), vec![255; width * height * 4]] {
                let mut pixels = source.clone();
                box_blur(&mut pixels, width, height, width * 4, kernel, 1);
                assert_eq!(pixels, box_mean(&source, width, height, kernel), "{width}x{height} kernel {kernel}");
            }
        }
    }
}

#[test]
fn box_blur_rounds_exactly_with_every_kernel() {
    for kernel in (3..=8193).step_by(2) {
        for first in (1..=u8::MAX).step_by(4) {
            let above: [u8; 4] = std::array::from_fn(|channel| first.saturating_add(channel as u8));
            let source = [above, above.map(|value| value - 1)].concat();
            let mut pixels = source.clone();
            box_blur(&mut pixels, 2, 1, 8, kernel, 1);
            assert_eq!(pixels, source, "kernel {kernel}");
        }
    }
}

fn gaussian_mean(mut pixels: Vec<f32>, width: usize, height: usize, look: &Blur) -> Vec<f32> {
    if look.radius == 0.0 && look.radius_y == 0.0 && look.within.is_none() {
        return pixels;
    }
    let convert = |pixels: &mut [f32], change: fn(f32) -> f32| {
        for [red, green, blue, alpha] in pixels.as_chunks_mut::<4>().0 {
            if *alpha > 0.0 {
                for channel in [red, green, blue] {
                    *channel = change((*channel / *alpha).min(1.0)) * *alpha;
                }
            }
        }
    };
    if look.linear_light {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { f64::from((v + 0.055) / 1.055).powf(2.4) as f32 };
        convert(&mut pixels, linear);
    }
    if let Some(within) = look.within {
        assert!(loom_pixels::extend(&mut pixels, width, height, within));
    }
    for (radius, length, step) in [(look.radius, width, 1), (look.radius_y, height, width)] {
        let weights = loom_pixels::kernel(radius);
        let source = pixels.clone();
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let at = index / step % length;
            pixel.fill(0.0);
            for (tap, weight) in weights.iter().enumerate() {
                let place = (at + tap) as isize - (weights.len() / 2) as isize;
                let clamped = place.clamp(0, length as isize - 1) as usize;
                if look.extends_edges || place == clamped as isize {
                    let first = (index - at * step + clamped * step) * 4;
                    for channel in 0..4 {
                        pixel[channel] += source[first + channel] * weight;
                    }
                }
            }
        }
    }
    if look.linear_light {
        let gamma =
            |v: f32| if v <= 0.0031308 { v * 12.92 } else { (1.055 * f64::from(v).powf(1.0 / 2.4) - 0.055) as f32 };
        convert(&mut pixels, gamma);
    }
    pixels
}

#[test]
fn gaussian_blur_matches_the_weighted_mean_to_the_last_bit() {
    let mut dice = Dice(19);
    for (width, height, radius, radius_y) in [
        (1, 1, 40.0, 40.0),
        (5, 7, 0.0, 0.0),
        (3, 9, 40.0, 0.0),
        (6, 2, 0.0, 1.5),
        (17, 16, 2.5, 4.0),
        (217, 153, 20.0, 20.0),
    ] {
        let bytes = dice.bytes(width * height * 4);
        let source = loom_pixels::floats(&bytes, width, height, width * 4).unwrap();
        for extends_edges in [false, true] {
            for within in [None, Some([0.2, 0.1, 0.8, 0.9])] {
                for linear_light in [false, true] {
                    let size = [width as f64, height as f64];
                    let look = Blur { radius, radius_y, within, extends_edges, linear_light, size, scale: 1.0 };
                    let mut pixels = source.clone();
                    assert!(blur(&mut pixels, width, height, &look));
                    let expected = gaussian_mean(source.clone(), width, height, &look);
                    for (i, (got, want)) in pixels.iter().zip(expected).enumerate() {
                        assert_eq!(got.to_bits(), want.to_bits(), "{look:?} channel {i}");
                    }
                }
            }
        }
    }
}

#[test]
fn shapes_cover_the_share_of_64_points() {
    let mut dice = Dice(11);
    for turn in 0..400 {
        let (width, height, even_odd) = (1 + dice.next(40), 1 + dice.next(30), turn % 2 == 1);
        let (mut program, mut shapes) = (Vec::new(), Vec::new());
        for _ in 0..1 + dice.next(3) {
            let mut size = |most: usize| 0.3 + dice.next(most * 10) as f64 / 10.0;
            let (x, y, across, down, corner) = (size(40), size(30), size(25), size(20), size(10));
            let kind = dice.next(3);
            let (cos, sin) = [(0.8, 0.6), (0.6, -0.8), (1.0, 0.0)][dice.next(if kind == 0 { 2 } else { 3 })];
            let inverse = [cos, -sin, sin, cos, -(cos * x + sin * y), sin * x - cos * y];
            let far: [f64; 2] = [cos * across + f64::abs(sin) * down, f64::abs(sin) * across + cos * down];
            program.extend([cos, sin, -sin, cos, x, y]);
            program.extend(inverse);
            program.push(kind as f64);
            program.extend((kind == 2).then_some(corner));
            program.extend([-across, -down, across, down, 0.0, 0.0, across * 2.0, down * 2.0]);
            program.extend([x - far[0], y - far[1], x + far[0], y + far[1]]);
            shapes.push((kind, inverse, [across, down], corner.min(across).min(down)));
        }
        let holds = |x: f64, y: f64| {
            let count = shapes.iter().filter(|(kind, [a, b, c, d, tx, ty], half, corner)| {
                let point = [a * x + c * y + tx, b * x + d * y + ty];
                let sum = |of: &dyn Fn(f64, f64) -> f64| of(point[0], half[0]) + of(point[1], half[1]);
                match kind {
                    0 => (0..2).all(|axis| (-half[axis]..half[axis]).contains(&point[axis])),
                    1 => sum(&|at, half| (at / half) * (at / half)) <= 1.0,
                    _ => {
                        let is_in_box = (0..2).all(|axis| point[axis].abs() <= half[axis]);
                        is_in_box && sum(&|at, half| (at.abs() - half + corner).max(0.0).powi(2)) <= corner * corner
                    }
                }
            });
            if even_odd { count.count() % 2 == 1 } else { count.count() > 0 }
        };
        let mut covered = vec![0.0; width * height];
        coverage(&program, width, height, even_odd, &mut covered).unwrap();
        for (index, part) in covered.into_iter().enumerate() {
            let place = |at: usize, step: usize| at as f64 + (step as f64 + 0.5) / 8.0;
            let hits = (0..64).filter(|step| holds(place(index % width, step % 8), place(index / width, step / 8)));
            assert_eq!(part, hits.count() as f32 / 64.0, "turn {turn}, pixel {index} of {width}x{height}");
        }
    }
}

#[test]
fn box_blur_leaves_the_space_between_rows() {
    let source = Dice(3).bytes(20 * 5);
    let mut pixels = source.clone();
    box_blur(&mut pixels, 3, 5, 20, 3, 3);
    for (line, before) in pixels.chunks(20).zip(source.chunks(20)) {
        assert_eq!(line[12..], before[12..]);
        assert_ne!(line[..12], before[..12]);
    }
}

#[test]
fn sizes_that_do_not_fit_change_nothing() {
    let mut pixels = vec![9; 64];
    for (width, height, row) in
        [(0, 4, 16), (4, 0, 16), (5, 4, 16), (4, 5, 16), (usize::MAX, 4, 16), (4, usize::MAX, 16)]
    {
        box_blur(&mut pixels, width, height, row, 3, 3);
        assert_eq!(pixels, [9; 64]);
    }
    let look = loom_pixels::Blur {
        radius: 2.0,
        radius_y: 2.0,
        within: None,
        extends_edges: true,
        linear_light: false,
        size: [2.0, 2.0],
        scale: 1.0,
    };
    assert!(!blur(&mut [0.0; 15], 2, 2, &look));
    assert!(!blur(&mut [], 0, 0, &look));
}

#[test]
fn broken_programs_are_refused() {
    let page = Page { width: 4, height: 4, bytes_per_row: 16, is_opaque: false };
    let mut pixels = [0; 64];
    assert_eq!(draw(&mut pixels[..63], &page, &[], &[], None), Err(Error::BadPage));
    assert_eq!(draw(&mut pixels, &page, &[7.0], &[], None), Err(Error::BadProgram));
    let (mut dice, levels) = (Dice(11), [128; 64]);
    let image = [Image::new(&levels, 4, 4, 16).expect("image")];
    let numbers = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 0.5, -1.0, 1e9, 1e300, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for _ in 0..200_000 {
        let program: Vec<f64> =
            (0..dice.next(60)).map(|_| numbers[dice.next(numbers.len()).min(dice.next(40))]).collect();
        let _ = draw(&mut pixels, &page, &program, &image, None);
        let _ = coverage(&program, 4, 4, false, &mut [0.0; 16]);
        let _ = bounds(&program);
    }
}

#[test]
fn canvases_refuse_runs_that_are_not_sound() {
    let mut canvas = Canvas::new(-2, 3, 5, 4).expect("canvas");
    let broken = Runs { top: 3, runs: Vec::new(), ends: vec![2, 1] };
    canvas.fill([1.0; 4], &broken);
    canvas.keep(&broken);
    assert!(canvas.is_clear());
    assert_eq!(canvas.whole(), &Area { columns: -2..3, rows: 3..7 });
    assert!(Canvas::new(i64::MAX, 0, 1, 1).is_none());
}

#[test]
fn software_blur_keeps_the_shader_and_bitmap_limits() {
    use loom_pixels::{floats_into, kernel, taps};

    assert_eq!(taps(0.06), [0.0, 1.0]);
    assert_eq!(taps(0.08).len(), 4);
    assert_eq!(taps(f32::MAX).len(), 128);
    assert_eq!(kernel(f32::MAX).len(), 8193);
    let mut pixels = [0.0; 8];
    let rows = [0, 1, 2, 3, 99, 4, 5, 6, 7];
    assert!(floats_into(&rows, 1, 2, 5, &mut pixels));
    assert_eq!(loom_pixels::bytes(&pixels), [0, 1, 2, 3, 4, 5, 6, 7]);
    assert!(!floats_into(&rows[..8], 1, 2, 5, &mut pixels));
    assert!(!floats_into(&rows, 1, 2, usize::MAX, &mut pixels));
}
