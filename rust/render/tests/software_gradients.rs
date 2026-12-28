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
        let screen = surface(4., 4., scale as f32);
        let image = paint(screen, list, &Display::default()).unwrap();
        let plain = Surface {
            effects: false,
            ..screen
        };
        assert_eq!(
            paint(plain, list, &Display::default()).unwrap().bgra(),
            image.bgra()
        );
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
    let draw = |radius, angle| {
        let list = DisplayList {
            commands: &[Command::GradientPicture(0)],
            gradients: &[GradientPicture {
                shape: shape(5., 3.),
                gradient: gradient(angle),
                center: [0.5; 2],
                radius,
            }],
            stops: &stops(255),
            ..DisplayList::default()
        };
        paint(surface(5., 3., 1.), list, &Display::default()).unwrap()
    };
    let radial = draw(Some([0.5; 2]), 0.);
    let pixels = radial.bgra().as_chunks::<4>().0;
    assert_eq!(pixels[7], [0, 0, 255, 255]);
    assert_eq!(pixels[8], [102, 0, 153, 255]);
    assert_eq!(pixels[12], [170, 0, 85, 255]);
    let conic = draw(None, 0.);
    let pixels = conic.bgra().as_chunks::<4>().0;
    assert_eq!(pixels[8], [0, 0, 255, 255]);
    assert_eq!(pixels[12], [64, 0, 191, 255]);
    assert_eq!(pixels[2], [191, 0, 64, 255]);
    for angle in [std::f32::consts::TAU, -std::f32::consts::TAU] {
        assert_eq!(draw(None, angle).bgra(), conic.bgra());
    }
}

#[test]
fn empty_single_and_collapsed_colors_use_the_desktop_fallbacks() {
    let endpoints = stops(255);
    let same = [
        endpoints[0],
        ColorStop {
            at: 0.,
            ..endpoints[1]
        },
    ];
    for (colors, expected) in [
        (&endpoints[..0], [0, 255, 0, 255]),
        (&endpoints[..1], [0, 0, 255, 255]),
        (&same[..], [255, 0, 0, 255]),
    ] {
        let mut brush = gradient(90.);
        brush.stops.count = colors.len() as u32;
        let list = DisplayList {
            commands: &[Command::Quad(0)],
            quads: &[Quad {
                shape: shape(1., 1.),
                color: 0x00ff00ff,
                gradient: Some(brush),
                ..Quad::default()
            }],
            stops: colors,
            ..DisplayList::default()
        };
        let image = paint(surface(1., 1., 1.), list, &Display::default()).unwrap();
        assert_eq!(image.bgra(), expected);
    }
}

#[test]
fn invalid_gradients_are_checked_even_outside_the_clip() {
    use loom_render::{list::Error, software::PaintError};

    let draw = |shape, angle, colors: &[ColorStop]| {
        let list = DisplayList {
            commands: &[Command::Quad(0)],
            quads: &[Quad {
                shape,
                gradient: Some(gradient(angle)),
                ..Quad::default()
            }],
            stops: colors,
            ..DisplayList::default()
        };
        paint(surface(4., 4., 2.), list, &Display::default())
    };
    let invalid = Some(PaintError::Invalid(Error::Geometry));
    let empty = shape(0., 4.);
    let colors = stops(255);
    assert_eq!(draw(empty, f32::NAN, &colors).err(), invalid);
    assert_eq!(draw(shape(-1., 4.), 0., &colors).err(), invalid);
    assert_eq!(draw(shape(f32::MAX as f64, 4.), 0., &colors).err(), invalid);
    assert!(
        draw(empty, 0., &colors)
            .unwrap()
            .bgra()
            .iter()
            .all(|&b| b == 0)
    );
    let mut invalid_stops = colors;
    invalid_stops[1].at = f32::NAN;
    assert_eq!(draw(empty, 0., &invalid_stops).err(), invalid);
}

fn page(source: &str, surface: Surface, now: f64) -> loom_render::picture_layer::PictureLayer {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::{
        runtime::{AccessHost, Grid, Page, PageSurface, Size},
        scene_drawing::SceneDrawing,
        text::{TextAnswer, TextHost, TextItem},
    };
    use loom_runtime::model::Trust;

    struct Host;
    impl AccessHost for Host {}
    impl TextHost for Host {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            panic!("unexpected text")
        }
        fn image(&mut self, _: &str) -> Size {
            panic!("unexpected image")
        }
    }

    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    let bounds = shape(surface.width.into(), surface.height.into()).frame;
    let screen = PageSurface {
        viewport: Size {
            width: bounds.width,
            height: bounds.height,
        },
        grid: Grid {
            backing: surface.scale.into(),
            ..Grid::default()
        },
        now,
        ..PageSurface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], screen, &mut Host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let scene = snapshot.display.drawing().unwrap();
    let drawing = SceneDrawing::new(scene, bounds, &(), snapshot.display).unwrap();
    paint(surface, drawing.list(), &drawing.content).unwrap()
}

#[test]
fn the_shimmer_band_keeps_its_color_as_it_leaves_the_box() {
    let source = r##"Rect().gradient(type: "shimmer", colors: ["#000000", "#ff0000"], band: 40, static: true).frame(width: 100, height: 4)"##;
    for scale in [1, 2] {
        let screen = surface(100., 4., scale as f32);
        let moving = page(source, screen, 1.2);
        let leaving = page(source, screen, 1.5);
        let paused = page(source, screen, 2.);
        let at = |image: &[u8], x: usize| image[4 * scale * x + 2];
        assert!(at(moving.bgra(), 39) > 240);
        assert_eq!(at(moving.bgra(), 99), 0);
        assert_eq!(at(leaving.bgra(), 39), 0);
        assert!(at(leaving.bgra(), 99) > 190);
        assert!(
            paused
                .bgra()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 0, 255])
        );
    }
}

#[test]
fn gradients_and_solid_boxes_cover_the_same_corners() {
    for scale in [1., 2.] {
        for (radii, smooth) in [
            ([3.; 4], true),
            ([1., 2., 3., 4.], false),
            ([0., 0., 3., 0.], false),
            ([6., 1., 0., 0.], false),
        ] {
            let draw = |gradient| {
                let list = DisplayList {
                    commands: &[Command::Quad(0)],
                    quads: &[Quad {
                        shape: BoxShape {
                            radii,
                            smooth,
                            ..shape(12., 8.)
                        },
                        color: 0xffffffff,
                        gradient,
                        ..Quad::default()
                    }],
                    stops: &stops(255),
                    ..DisplayList::default()
                };
                paint(surface(12., 8., scale), list, &Display::default()).unwrap()
            };
            let solid = draw(None);
            let shaded = draw(Some(gradient(45.)));
            assert_ne!(solid.bgra(), shaded.bgra());
            assert!(
                solid
                    .bgra()
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .eq(shaded.bgra().iter().skip(3).step_by(4)),
                "{radii:?} at {scale}x"
            );
        }
    }
}

#[test]
fn gradient_pages_match_the_desktop_at_both_scales() {
    let mut reference = include_bytes!("../proof/software/gradients.rgba").as_slice();
    for row in include_str!("../proof/software/gradients.txt").lines() {
        let [name, w, h, one, two, source]: [&str; 6] =
            row.splitn(6, '|').collect::<Vec<_>>().try_into().unwrap();
        for (scale, expected) in [(1., one), (2., two)] {
            let surface = surface(w.parse().unwrap(), h.parse().unwrap(), scale);
            let image = page(source, surface, 1.);
            let (pixels, rest) = reference.split_at(image.bgra().len());
            reference = rest;
            let mut changed = 0;
            let mut max = [0; 4];
            for (&[b, g, r, a], &pixel) in image
                .bgra()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(pixels.as_chunks::<4>().0)
            {
                let rgba = [r, g, b, a];
                changed += usize::from(rgba != pixel);
                for i in 0..4 {
                    max[i] = max[i].max(rgba[i].abs_diff(pixel[i]));
                }
            }
            let [r, g, b, a] = max;
            assert_eq!(
                format!("{changed}/{r},{g},{b},{a}"),
                expected,
                "{name} {scale}x"
            );
        }
    }
    assert!(reference.is_empty());
}

#[test]
fn rounded_gradient_keeps_corners_under_fractional_clip() {
    use loom_render::list::Layer;

    let clip = Frame {
        x: 0.5,
        y: 0.5,
        width: 11.0,
        height: 7.0,
    };
    for scale in [1., 2.] {
        let draw = |gradient| {
            let list = DisplayList {
                commands: &[
                    Command::Group {
                        layer: 0,
                        children: 1,
                    },
                    Command::Quad(0),
                ],
                layers: &[Layer::Clip(clip)],
                quads: &[Quad {
                    shape: BoxShape {
                        radii: [3.; 4],
                        smooth: false,
                        ..shape(12., 8.)
                    },
                    color: 0xffffffff,
                    gradient,
                    ..Quad::default()
                }],
                stops: &stops(255),
                ..DisplayList::default()
            };
            paint(surface(12., 8., scale), list, &Display::default()).unwrap()
        };
        let solid = draw(None);
        let shaded = draw(Some(gradient(45.)));
        assert_ne!(solid.bgra(), shaded.bgra());
        assert!(
            solid
                .bgra()
                .iter()
                .skip(3)
                .step_by(4)
                .eq(shaded.bgra().iter().skip(3).step_by(4)),
            "rounded gradient alpha must match solid quad under fractional clip at {scale}x"
        );
    }
}
