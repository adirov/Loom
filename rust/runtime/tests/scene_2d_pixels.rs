#![forbid(unsafe_code)]

use loom_game::Frame;
use loom_scene_2d::Pixels;

#[test]
fn enlarged_and_cropped_chunks_sample_the_center_of_each_destination_pixel() {
    for (w, h) in [(2, 3), (3, 2), (4, 4)] {
        let (width, height) = (w * 16, h * 16);
        let texel = |x: i64, y: i64| [x as u8, y as u8, (y * width + x) as u8, 255];
        let image = Pixels::new(
            [width, height],
            (0..height)
                .flat_map(|y| (0..width).flat_map(move |x| texel(x, y)))
                .collect(),
        )
        .unwrap();
        for part in [
            Frame {
                x: 0,
                y: 0,
                width,
                height,
            },
            Frame {
                x: 3,
                y: 5,
                width: width - 4,
                height: height - 7,
            },
            Frame {
                x: width - 1,
                y: height - 1,
                width: 1,
                height: 1,
            },
        ] {
            for [cols, rows] in (1..=90)
                .flat_map(|size| [[size, 91 - size], [size, 1], [1, size]])
                .chain([[part.width * 2, part.height * 3]])
            {
                let pixels = image.scaled(part, [cols, rows], false).unwrap();
                assert_eq!(pixels.size(), [cols, rows]);
                for (at, actual) in pixels.bytes().chunks_exact(4).enumerate() {
                    let center = |i: i64, side, output| (2 * i + 1) * side / (2 * output);
                    let x = part.x + center(at as i64 % cols, part.width, cols);
                    let y = part.y + center(at as i64 / cols, part.height, rows);
                    assert_eq!(actual, texel(x, y));
                }
            }
        }
    }
}
