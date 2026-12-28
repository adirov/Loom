use super::*;
use loom_render::bindings::{Instance, Prepared};
use loom_render::{
    border::{Border, BorderDrawing},
    stroke::StrokeOutlines,
};

fn samples(scale: f32, count: usize) -> Vec<image::RgbaImage> {
    let mut capture = Capture::open(120., 50., scale).unwrap();
    let mut cache = StrokeOutlines::default();
    let mut drawing = BorderDrawing::default();
    let rect = |x, y, width, height| Frame {
        x,
        y,
        width,
        height,
    };
    let full = rect(0., 0., 120., 50.);
    let moving = [rect(0., 0., 120., 34.), rect(0., 14., 120., 36.)];
    let mut shots = Vec::new();
    for index in 0usize..count {
        let mut shape = BoxShape {
            frame: full,
            ..Default::default()
        };
        let mut color = 0x00000080;
        let sides = |top, leading, bottom, trailing| Border::Sides {
            top,
            leading,
            bottom,
            trailing,
        };
        let edge = match index {
            0 => sides(8., 8., 8., 8.),
            1 => Border::Line {
                border: 8.,
                width: None,
                dash: &[],
                phase: 0.,
                trim: None,
            },
            2 => sides(50., 0., 0., 0.),
            3 => sides(34., 80., 36., 80.),
            4 => sides(0., 80., 0., 80.),
            5 => Border::Moving(&moving),
            6..=8 => {
                shape.frame = rect(0., 0., 60., 18.);
                sides([42., 18., 9.][index - 6], 0., 0., 0.)
            }
            9..=17 | 30 => {
                shape.radii = [16.; 4];
                color = 0x000000ff;
                let patterns: [&[f64]; 9] = [
                    &[6., 0., 4., 8.],
                    &[10., 8.],
                    &[6., 4., 0., 4.],
                    &[6., 8.],
                    &[6., 0.],
                    &[],
                    &[0., 4.],
                    &[6., 0., 4.],
                    &[6., 4., 8.],
                ];
                Border::Line {
                    border: 1.5,
                    width: None,
                    dash: if index == 30 {
                        &[10., 10.]
                    } else {
                        patterns[index - 9]
                    },
                    phase: 0.,
                    trim: None,
                }
            }
            _ => {
                shape.frame = rect(10., 5., 100., 40.);
                color = 0xff0000ff;
                if index >= 24 {
                    shape.radii = [10., 0., 6., 0.]
                }
                let phase = match index {
                    19 => 7.,
                    20 => 20.,
                    27..=29 => (index - 26) as f64 * 12.5,
                    _ => 0.,
                };
                let trim = match index {
                    21 => Some([0.25, 0.75]),
                    24..=26 => Some([0., (index - 23) as f64 / 4.]),
                    _ => None,
                };
                Border::Line {
                    border: 4.,
                    width: matches!(index, 22 | 23).then_some(8.),
                    dash: if (24..=26).contains(&index) {
                        &[]
                    } else {
                        &[12., 8.]
                    },
                    phase,
                    trim,
                }
            }
        };
        drawing
            .prepare(shape, color, edge, index == 23, &mut cache)
            .unwrap();
        let mut display = Display::default();
        display.layers.push(DisplayLayer {
            element: 0,
            instance: 0,
            frame: full,
            clip: full,
            opacity: 1.,
            ops: 0,
        });
        display.ops.push(Op::Fill {
            frame: full,
            color: [1.; 4],
            radius: 0.,
            ellipse: false,
        });
        display.ops.push(Op::Stroke {
            frame: shape.frame,
            color: color.to_be_bytes().map(|c| f64::from(c) / 255.),
            width: match edge {
                Border::Line { border, .. } => border,
                _ => 1.,
            },
            radius: f64::from(shape.radii[0]),
        });
        let resources = Prepared {
            instances: &[Instance {
                border: Some(0),
                ..Default::default()
            }],
            drawings: &[drawing.list()],
            ..Default::default()
        };
        let rev = Revision {
            session: index as u64 + 1,
            display: 0,
            resources: 0,
        };
        let picture = capture
            .render(
                rev,
                RuntimeFrame {
                    display: &display,
                    resources: &resources,
                },
            )
            .unwrap()
            .unwrap();
        shots.push(picture);
    }
    shots
}

#[test]
fn sides_dashes_and_trims_preserve_border_coverage() {
    let _guard = media::tests::exclusive();
    let shots = samples(1., 31);
    for (a, b) in [
        (0, 1),
        (2, 3),
        (2, 4),
        (2, 5),
        (6, 7),
        (9, 10),
        (11, 12),
        (13, 14),
        (16, 30),
        (18, 20),
    ] {
        assert!(shots[a] == shots[b], "borders {a} and {b}");
    }
    for (a, b) in [
        (0, 2),
        (7, 8),
        (10, 17),
        (16, 10),
        (18, 19),
        (22, 23),
        (24, 25),
        (25, 26),
        (24, 26),
        (27, 28),
        (28, 29),
        (27, 29),
    ] {
        assert!(shots[a] != shots[b], "borders {a} and {b}");
    }
    assert!(shots[15].pixels().all(|p| p.0 == [255; 4]));
}

#[test]
#[ignore = "requires Swift BoxEdge shots from proof/border"]
fn swift_borders_match_rust() {
    let _guard = media::tests::exclusive();
    let dir = PathBuf::from(std::env::var_os("LOOM_SWIFT_RENDER_SHOTS").unwrap());
    let mut differences = Vec::new();
    for scale in [1., 1.5, 2.] {
        for (index, candidate) in samples(scale, 30).into_iter().enumerate() {
            let name = format!("border-{index}-{scale}.png");
            let expected = image::open(dir.join(&name)).unwrap().into_rgba8();
            assert_eq!(candidate.dimensions(), expected.dimensions());
            let count = candidate
                .pixels()
                .zip(expected.pixels())
                .filter(|(a, b)| a != b)
                .count();
            if count > 0 {
                differences.push((name, count))
            }
        }
    }
    assert!(differences.is_empty(), "{differences:?}");
}

#[test]
fn a_filled_box_with_a_border_has_the_edge_of_the_window_without_one() {
    use loom_render::{list::Surface, software::paint_on_background};
    let _guard = crate::desktop::media::tests::exclusive();
    let [white, line] = [0xffffffff, 0x3060c0ff];
    let shape = |x, width, radii| BoxShape { frame: Frame { x, y: 3., width, height: 20. }, radii, smooth: false };
    let quad = |shape, color, border, border_color| Quad { shape, color, border, border_color, gradient: None };
    let looks = [
        ("knob", quad(shape(4., 32., [10.; 4]), white, 0.5, line)),
        ("one", quad(shape(4., 32., [6.; 4]), white, 1., line)),
        ("wide", quad(shape(4., 32., [10.; 4]), white, 3., line)),
        ("clear line", quad(shape(4., 32., [10.; 4]), white, 2., 0x3060c080)),
        ("clear fill", quad(shape(4., 32., [10.; 4]), 0xffffff80, 2., line)),
        ("both clear", quad(shape(4., 32., [10.; 4]), 0xffffff80, 2., 0x3060c080)),
        ("smooth", quad(BoxShape { smooth: true, ..shape(4., 32., [6.; 4]) }, white, 2., line)),
        ("corners", quad(shape(4., 32., [2., 9., 0., 6.]), white, 2., line)),
        ("straight", quad(shape(4., 32., [0.; 4]), white, 2., line)),
        ("between", quad(shape(4.25, 32.5, [10.; 4]), white, 1., line)),
    ];
    let mut wrong = Vec::new();
    for ((name, quad), scale) in looks.into_iter().flat_map(|look| [1., 2.].map(|scale| (look, scale))) {
        let list = DisplayList { commands: &[Command::Quad(0)], quads: &[quad], ..DisplayList::default() };
        let mut capture = Capture::open(40., 26., scale).unwrap();
        capture.render(Revision { session: 1, display: 1, resources: 0 }, list).unwrap();
        let window = capture.expose().unwrap();
        let display = Display::default();
        let runtime = RuntimeFrame { display: &display, resources: &() };
        let surface = Surface { width: 40., height: 26., scale, effects: true };
        let alone = with_glyphs(|glyphs| paint_on_background(surface, list, runtime, glyphs, &DesktopPictures, Some([0., 0., 0., 1.]))).unwrap();
        let pairs = window.as_raw().as_chunks::<4>().0.iter().zip(alone.bgra().as_chunks::<4>().0);
        let off: Vec<_> = pairs.map(|(a, &[b, g, r, o])| (0..4).map(|i| a[i].abs_diff([r, g, b, o][i])).max().unwrap()).filter(|&d| d > 1).collect();
        if !off.is_empty() {
            wrong.push((name, scale, off.len(), off.iter().max().copied().unwrap()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
