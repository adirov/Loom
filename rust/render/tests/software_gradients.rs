#![forbid(unsafe_code)]

use loom_render::{
    Frame, TableRange,
    list::{BoxShape, ColorStop, Command, DisplayList, Gradient, GradientPicture, Quad, Surface},
    runtime::Display,
    software::paint,
};

fn surface(width: f32, height: f32, scale: f32) -> Surface {
    Surface {
        width,
        height,
        scale,
        effects: true,
    }
}

fn shape(width: f64, height: f64) -> BoxShape {
    BoxShape {
        frame: Frame {
            width,
            height,
            ..Frame::default()
        },
        ..BoxShape::default()
    }
}

fn gradient(angle: f32) -> Gradient {
    Gradient {
        angle,
        stops: TableRange { start: 0, count: 2 },
    }
}

fn stops(alpha: u32) -> [ColorStop; 2] {
    [
        ColorStop {
            at: 0.,
            color: 0xff000000 | alpha,
        },
        ColorStop {
            at: 1.,
            color: 0x0000ff00 | alpha,
        },
    ]
}

#[test]
fn a_gradient_replaces_the_fill_but_keeps_the_border() {
    let list = DisplayList {
        commands: &[Command::Quad(0)],
        quads: &[Quad {
            shape: shape(4., 4.),
            color: 0xffffffff,
            border: 1.,
            border_color: 0x00ff00ff,
            gradient: Some(gradient(90.)),
        }],
        stops: &stops(128),
        ..DisplayList::default()
    };
    for (scale, red, blue) in [(1, 80, 48), (2, 88, 40)] {
        let image = paint(surface(4., 4., scale as f32), list, &Display::default()).unwrap();
        let pixels = image.bgra().as_chunks::<4>().0;
        let side = 4 * scale;
        let at = |x: usize, y: usize| pixels[y * side + x];
        assert_eq!(at(scale, scale), [blue, 0, red, 128]);
        assert_eq!(at(side - scale - 1, scale), [red, 0, blue, 128]);
        assert_eq!(at(scale - 1, scale), [0, 255, 0, 255]);
        assert_eq!(at(scale, side - scale), [0, 255, 0, 255]);
    }
}

#[test]
fn gradient_pictures_use_the_box_coordinates_for_radius_and_turn() {
    let draw = |radius| {
        let list = DisplayList {
            commands: &[Command::GradientPicture(0)],
            gradients: &[GradientPicture {
                shape: shape(5., 3.),
                gradient: gradient(0.),
                center: [0.5; 2],
                radius,
            }],
            stops: &stops(255),
            ..DisplayList::default()
        };
        paint(surface(5., 3., 1.), list, &Display::default()).unwrap()
    };
    let radial = draw(Some([0.5; 2]));
    let pixels = radial.bgra().as_chunks::<4>().0;
    assert_eq!(pixels[7], [0, 0, 255, 255]);
    assert_eq!(pixels[8], [102, 0, 153, 255]);
    assert_eq!(pixels[12], [170, 0, 85, 255]);
    let conic = draw(None);
    let pixels = conic.bgra().as_chunks::<4>().0;
    assert_eq!(pixels[8], [0, 0, 255, 255]);
    assert_eq!(pixels[12], [64, 0, 191, 255]);
    assert_eq!(pixels[2], [191, 0, 64, 255]);
}
