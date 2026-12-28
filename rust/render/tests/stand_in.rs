#![forbid(unsafe_code)]
use loom_render::{runtime::Size, stand_in::StandIn};

const RED: u32 = 0xff0000ff;

fn dot(width: f64, height: f64, scale: f64) -> Option<StandIn> {
    StandIn::dot(Size { width, height }, scale, RED)
}

#[test]
fn a_dot_leaves_a_fifth_of_the_picture_free_on_every_side() {
    for (width, height, scale) in [(20., 20., 1.), (20., 20., 2.), (40., 10., 2.), (10., 30., 2.)] {
        let made = dot(width, height, scale).unwrap();
        let sides = [width * scale, height * scale].map(|side| side as usize);
        assert_eq!([made.width, made.height].map(|side| side as usize), sides);
        let pixels = made.bgra.as_chunks::<4>().0;
        assert_eq!(pixels.len(), sides[0] * sides[1]);
        assert!(pixels.iter().all(|&[b, g, r, a]| b == 0 && g == 0 && r == a));
        let inked = |index: fn(usize, usize) -> usize| {
            let at = pixels.iter().enumerate().filter(|(_, pixel)| pixel[3] > 0).map(|(i, _)| index(i, sides[0]));
            [at.clone().min().unwrap(), at.max().unwrap() + 1]
        };
        for (edges, side) in [(inked(|i, row| i % row), sides[0]), (inked(|i, row| i / row), sides[1])] {
            assert_eq!(edges, [side / 5, side - side / 5], "{width}x{height} at {scale}x");
        }
        assert_eq!(pixels[sides[1] / 2 * sides[0] + sides[0] / 2], [0, 0, 255, 255]);
        assert_eq!(pixels[sides[1] / 5 * sides[0] + sides[0] / 5], [0; 4]);
    }
}

#[test]
fn a_picture_that_has_no_pixels_or_too_many_has_no_dot() {
    for (width, height) in [(0., 10.), (0.4, 10.), (-4., 10.), (f64::NAN, 10.), (f64::INFINITY, 10.), (8193., 1.), (4097., 4096.)] {
        assert!(dot(width, height, 1.).is_none(), "{width}x{height}");
    }
}
