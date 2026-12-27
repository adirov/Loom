#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame,
    list::{BoxShape, Command, DisplayList, Error, Layer, Quad, Surface, TextLine},
    runtime::{Display, Grid, PageLayout, Size},
    scene_drawing::SceneDrawing,
    software::{PaintError, paint},
};
use loom_runtime::{
    binary::DecodeProfile,
    display::Scene,
    document::decode,
    layout::{
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    session::Session,
};

struct Boxes;
impl TextHost for Boxes {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        panic!("unexpected text")
    }
    fn image(&mut self, _: &str) -> Size {
        panic!("unexpected image")
    }
}

fn surface(scale: f32) -> Surface {
    Surface {
        width: 8.,
        height: 6.,
        scale,
        effects: true,
    }
}

fn frame() -> Frame {
    Frame {
        x: 0.,
        y: 0.,
        width: 8.,
        height: 6.,
    }
}

fn page(source: &str, width: usize, height: usize) -> PageLayout {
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
    let mut session =
        Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size {
        width: width as f64,
        height: height as f64,
    };
    page.show(&mut session, &mut Boxes, size).unwrap();
    page
}

fn snapshot(
    page: &mut PageLayout,
    width: usize,
    height: usize,
    scale: usize,
) -> loom_render::picture_layer::PictureLayer {
    let size = Size {
        width: width as f64,
        height: height as f64,
    };
    let frame = Frame {
        width: size.width,
        height: size.height,
        ..Default::default()
    };
    let surface = Surface {
        width: width as f32,
        height: height as f32,
        ..surface(scale as f32)
    };
    let grid = Grid {
        backing: scale as f64,
        ..Grid::default()
    };
    let mut scene = Scene::default();
    page.scene(size, grid, &mut scene);
    let drawing = SceneDrawing::new(&scene, frame, &(), &Display::default()).unwrap();
    paint(surface, drawing.list(), &drawing.content).unwrap()
}

fn differences(pixels: &[u8], reference: &mut &[u8], over_white: bool) -> String {
    let (sample, rest) = reference.split_at(pixels.len());
    *reference = rest;
    let mut changed = 0;
    let mut max = [0; 4];
    for (&[b, g, r, a], expected) in pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(sample.as_chunks::<4>().0)
    {
        let actual = if over_white {
            [r + (255 - a), g + (255 - a), b + (255 - a), 255]
        } else {
            [r, g, b, a]
        };
        changed += usize::from(actual != *expected);
        for i in 0..4 {
            max[i] = max[i].max(actual[i].abs_diff(expected[i]));
        }
    }
    let [r, g, b, a] = max;
    format!("{changed}/{r},{g},{b},{a}")
}

#[test]
fn boxes_against_desktop_and_mac_snapshots_at_both_scales() {
    let mut desktop = include_bytes!("../proof/software/desktop.rgba").as_slice();
    let mut mac = include_bytes!("../proof/software/mac.rgba").as_slice();
    for case in include_str!("../proof/software/pages.txt")
        .trim()
        .split("\n\n")
    {
        let (header, source) = case.split_once('\n').unwrap();
        let mut fields = header.split_whitespace();
        let name = fields.next().unwrap();
        let width = fields.next().unwrap().parse::<usize>().unwrap();
        let height = fields.next().unwrap().parse::<usize>().unwrap();
        let mut page = page(source, width, height);
        let [[desktop1, mac1], [desktop2, mac2]] = [1, 2].map(|scale| {
            let image = snapshot(&mut page, width, height, scale);
            assert_eq!(image.bgra().len(), width * height * scale * scale * 4);
            [
                differences(image.bgra(), &mut desktop, false),
                differences(image.bgra(), &mut mac, true),
            ]
        });
        assert_eq!(
            [desktop1, desktop2, mac1, mac2],
            fields.collect::<Vec<_>>().as_slice(),
            "{name}"
        );
    }
    assert!(desktop.is_empty() && mac.is_empty());
}

fn example(name: &str) -> PageLayout {
    let source = include_str!("../proof/software/pages.txt")
        .split("\n\n")
        .find_map(|case| {
            let (header, source) = case.split_once('\n')?;
            (header.split_whitespace().next()? == name).then_some(source)
        })
        .unwrap();
    page(source, 8, 6)
}

#[test]
fn only_the_rounded_clip_snaps_the_box_and_border_inside_it() {
    let plain = snapshot(&mut example("fractional-box"), 8, 6, 1);
    let clipped = snapshot(&mut example("fractional-box-in-rounded-clip"), 8, 6, 1);
    let row = |image: &loom_render::picture_layer::PictureLayer| {
        let pixels = image.bgra().as_chunks::<4>().0;
        [pixels[17], pixels[21], pixels[22]]
    };
    assert_eq!(
        row(&plain),
        [[0, 128, 127, 255], [0, 255, 0, 255], [0, 128, 64, 192]]
    );
    assert_eq!(row(&clipped), [[0, 0, 255, 255], [0, 255, 0, 255], [0; 4]]);
}

#[test]
fn clipped_page_fades_once_after_the_border_and_overlapping_fills() {
    let mut page = example("boxes");
    for scale in [1, 2] {
        let image = snapshot(&mut page, 8, 6, scale);
        let pixels = image.bgra().as_chunks::<4>().0;
        assert_eq!(pixels.len(), 8 * 6 * scale * scale);
        let at = |x: usize, y: usize| pixels[y * scale * 8 * scale + x * scale];
        assert_eq!(at(3, 0), [0, 128, 0, 128]);
        assert_eq!(at(1, 3), [0, 0, 128, 128]);
        assert_eq!(at(3, 3), [128, 0, 0, 128]);
        assert_eq!(at(7, 3), [0, 128, 0, 128]);
        assert!(pixels.iter().all(|p| p[3] <= 128));
        assert!(pixels[0][3] < 128);
        if scale == 2 {
            assert_eq!(pixels[0], [0; 4]);
        }
    }
}

#[test]
fn invalid_lists_and_missing_text_are_not_blank_pictures() {
    let mut list = DisplayList {
        commands: &[Command::Quad(0)],
        ..Default::default()
    };
    let content = Display::default();
    assert_eq!(
        paint(surface(1.), list, &content).err(),
        Some(PaintError::Invalid(Error::Index))
    );
    list.commands = &[
        Command::Group {
            layer: 0,
            children: 1,
        },
        Command::Text(0),
    ];
    list.layers = &[Layer::Opacity(0.)];
    list.text = &[TextLine {
        block: 0,
        line: 0,
        x: 0.,
        baseline: 0.,
        scale: 1.,
        opacity: 1.,
        tint: None,
    }];
    assert_eq!(
        paint(surface(1.), list, &content).err(),
        Some(PaintError::Unsupported("text"))
    );
    assert_eq!(
        paint(surface(f32::NAN), list, &content).err(),
        Some(PaintError::Invalid(Error::Surface))
    );
}

#[test]
fn malformed_groups_and_out_of_range_geometry_are_rejected() {
    let content = Display::default();
    let group = DisplayList {
        commands: &[Command::Group {
            layer: 0,
            children: 1,
        }],
        layers: &[Layer::Opacity(0.5)],
        ..Default::default()
    };
    assert_eq!(
        paint(surface(1.), group, &content).err(),
        Some(PaintError::Invalid(Error::Group))
    );
    for scale in [0., -1., f32::INFINITY, f32::MAX] {
        assert_eq!(
            paint(surface(scale), DisplayList::default(), &content).err(),
            Some(PaintError::Invalid(Error::Surface))
        );
    }
    for width in [-1., f64::NAN, f64::MAX, f64::from(f32::MAX)] {
        let list = DisplayList {
            commands: &[Command::Quad(0)],
            quads: &[Quad {
                shape: BoxShape {
                    frame: Frame { width, ..frame() },
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            paint(surface(2.), list, &content).err(),
            Some(PaintError::Invalid(Error::Geometry))
        );
    }
}

#[test]
fn clips_trim_the_paint_without_moving_the_border() {
    let clip = Frame {
        x: 2.,
        y: 0.,
        width: 4.,
        height: 4.,
    };
    let shape = BoxShape {
        frame: frame(),
        ..Default::default()
    };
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
            shape,
            color: 0xff0000ff,
            border_color: 0x0000ffff,
            border: 1.,
            ..Default::default()
        }],
        ..Default::default()
    };
    let image = paint(surface(1.), list, &Display::default()).unwrap();
    let pixels = image.bgra().as_chunks::<4>().0;
    for y in 0..6 {
        for x in 0..8 {
            let expected = if !(2..6).contains(&x) || y >= 4 {
                [0; 4]
            } else if y == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(pixels[y * 8 + x], expected, "at {x}, {y}");
        }
    }
}

#[test]
fn straight_edges_keep_fractional_coverage_outside_rounded_clips() {
    let content = Display::default();
    for width in [0.5, 1.5] {
        let list = DisplayList {
            commands: &[Command::Quad(0)],
            quads: &[Quad {
                shape: BoxShape {
                    frame: frame(),
                    ..Default::default()
                },
                border: width,
                border_color: 0x00ff00ff,
                ..Default::default()
            }],
            ..Default::default()
        };
        for scale in [1, 2] {
            let image = paint(surface(scale as f32), list, &content).unwrap();
            let line = width * scale as f32;
            for (i, pixel) in image.bgra().as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i % (8 * scale), i / (8 * scale));
                let across = (line - x.min(8 * scale - 1 - x) as f32).clamp(0., 1.);
                let down = (line - y.min(6 * scale - 1 - y) as f32).clamp(0., 1.);
                let alpha = ((across + down - across * down) * 255.).round() as u8;
                assert_eq!(*pixel, [0, alpha, 0, alpha], "{x},{y} at {scale}x");
            }
        }
    }
    let list = DisplayList {
        commands: &[
            Command::Group {
                layer: 0,
                children: 1,
            },
            Command::Quad(0),
        ],
        layers: &[Layer::Clip(Frame {
            width: 6.5,
            height: 4.5,
            ..Default::default()
        })],
        quads: &[Quad {
            shape: BoxShape {
                frame: frame(),
                ..Default::default()
            },
            color: 0xffffffff,
            ..Default::default()
        }],
        ..Default::default()
    };
    for scale in [1, 2] {
        let image = paint(surface(scale as f32), list, &content).unwrap();
        for (i, pixel) in image.bgra().as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % (8 * scale), i / (8 * scale));
            let across = (6.5 * scale as f32 - x as f32).clamp(0., 1.);
            let down = (4.5 * scale as f32 - y as f32).clamp(0., 1.);
            assert_eq!(
                *pixel,
                [(across * down * 255.).round() as u8; 4],
                "{x},{y} at {scale}x"
            );
        }
    }
}
