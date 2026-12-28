#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame, TableRange,
    bindings::{PageScene, Prepared},
    list::{Command, DisplayList, Surface, TextLine},
    picture_layer::PictureLayer,
    runtime::{
        AccessHost, Display, DisplayLayer, Grid, HostedPage, Op, Page, PageSurface, RuntimeFrame,
        Size,
    },
    software::{Glyph, GlyphSource, PaintError, paint_with_text},
    text::{TextAnswer, TextHost, TextItem},
};
use loom_runtime::model::Trust;

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: 8.,
                height: 6.,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

impl GlyphSource for Host {
    fn glyphs(
        &self,
        _: TextLine,
        _: f32,
        _: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        panic!("posed text reached the glyph source")
    }
}

fn page(body: &str, scale: usize, right_to_left: bool) -> Page<'static> {
    let source = format!("ZStack(alignment: .topLeading) {{ {body} }}.fillWidth().fillHeight()");
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(&source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    let screen = PageSurface {
        viewport: Size {
            width: 32.,
            height: 24.,
        },
        grid: Grid {
            backing: scale as f64,
            ..Grid::default()
        },
        right_to_left,
        ..Default::default()
    };
    Page::open_owned(&bytes, Trust::App, &[], &[], screen, &mut Host).unwrap()
}

fn draw(body: &str, scale: usize, right_to_left: bool) -> Result<PictureLayer, PaintError> {
    let page = page(body, scale, right_to_left);
    let snapshot = page.snapshot().unwrap();
    let scene = PageScene::new(&snapshot, Prepared::default());
    paint(scene.frame(), scale)
}

fn paint(runtime: RuntimeFrame<'_>, scale: usize) -> Result<PictureLayer, PaintError> {
    let count = runtime.display.layers.len() as u32;
    let list = DisplayList {
        commands: &[Command::Layers(TableRange { start: 0, count })],
        ..Default::default()
    };
    let surface = Surface {
        width: 32.,
        height: 24.,
        scale: scale as f32,
        effects: true,
    };
    paint_with_text(surface, list, runtime, &Host)
}

#[test]
fn a_box_moves_scales_and_turns_about_its_center_before_clipping() {
    for (pose, left, top, width, height) in [
        (".offset(x: 12, y: 8)", 12, 8, 8, 4),
        (".scale(2).offset(x: 12, y: 8)", 8, 6, 16, 8),
        (".scale(x: 1.5, y: 0.5).offset(x: 12, y: 8)", 10, 9, 12, 2),
        (".rotation(90).offset(x: 12, y: 8)", 14, 6, 4, 8),
        (".rotation(180).offset(x: 12, y: 8)", 12, 8, 8, 4),
        (".rotation(270).offset(x: 12, y: 8)", 14, 6, 4, 8),
        (".scale(x: -1, y: 1).offset(x: 12, y: 8)", 12, 8, 8, 4),
        (".offset(x: -3, y: 22)", 0, 22, 5, 2),
        (".scale(0)", 0, 0, 0, 0),
    ] {
        let body = format!(r##"Rect().frame(width: 8, height: 4).background("#ff0000"){pose}"##);
        for scale in [1, 2] {
            let image = draw(&body, scale, false).unwrap();
            for (i, &pixel) in image.bgra().as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i % (32 * scale) / scale, i / (32 * scale * scale));
                let inside = (left..left + width).contains(&x) && (top..top + height).contains(&y);
                let expected = if inside { [0, 0, 255, 255] } else { [0; 4] };
                assert_eq!(pixel, expected, "{pose} at {scale}x, pixel {i}");
            }
        }
    }
}

#[test]
fn a_shifted_box_rounds_each_edge_on_the_device_grid() {
    let body =
        r##"Rect().frame(width: 8, height: 4).background("#ff0000").offset(x: 12.5, y: 6.25)"##;
    for (scale, left, top) in [(1, 12, 6), (2, 25, 12)] {
        let image = draw(body, scale, false).unwrap();
        for (i, &pixel) in image.bgra().as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % (32 * scale), i / (32 * scale));
            let inside =
                (left..left + 8 * scale).contains(&x) && (top..top + 4 * scale).contains(&y);
            assert_eq!(
                pixel,
                if inside { [0, 0, 255, 255] } else { [0; 4] },
                "{scale}x at {x},{y}"
            );
        }
    }
}

#[test]
fn a_rotated_sharp_edge_uses_the_coverage_of_its_outline() {
    let body = r##"Rect().frame(width: 20, height: 12).background("#ff0000").rotation(27).offset(x: 6, y: 6)"##;
    let image = draw(body, 1, false).unwrap();
    assert_eq!(
        image.bgra().as_chunks::<4>().0[11 * 32 + 27],
        [0, 0, 104, 104]
    );
    let twice = draw(body, 2, false).unwrap();
    assert_eq!(twice.bgra().as_chunks::<4>().0[5 * 64 + 22], [0, 0, 65, 65]);
    let shifted = r##"Rect().frame(width: 20, height: 12).background("#ff0000").rotation(90).offset(x: 12.5, y: 6.25)"##;
    let image = draw(shifted, 1, false).unwrap();
    let pixels = image.bgra().as_chunks::<4>().0;
    assert_eq!(pixels[2 * 32 + 16], [0, 0, 149, 149]);
    assert_eq!(pixels[22 * 32 + 28], [0; 4]);
}

#[test]
fn a_fill_and_its_border_fade_once_after_placement() {
    for (pose, x, y) in [
        ("", 0, 0),
        (".offset(x: 12, y: 8)", 12, 8),
        (".rotation(90).offset(x: 12, y: 8)", 14, 6),
        (".rotation(180).offset(x: 12, y: 8)", 12, 8),
        (".rotation(270).offset(x: 12, y: 8)", 14, 6),
        (".scale(x: -1, y: 1).offset(x: 12, y: 8)", 12, 8),
    ] {
        let body = format!(
            r##"Rect().frame(width: 8, height: 4).background("#ff0000").border("#00ff00", width: 1).opacity(0.5){pose}"##
        );
        for scale in [1, 2] {
            let image = draw(&body, scale, false).unwrap();
            let pixels = image.bgra().as_chunks::<4>().0;
            let at = |x: usize, y: usize| pixels[(y * 32 * scale + x) * scale];
            assert_eq!(at(x, y), [0, 128, 0, 128], "{pose} at {scale}x");
            assert_eq!(at(x + 1, y + 1), [0, 0, 128, 128], "{pose} at {scale}x");
        }
    }
}

const HALF: &str = r##"Svg("""<svg width="8" height="6"><path d="M0 0 H4 V6 H0Z" fill="#ff0000"/></svg>""").frame(width: 8, height: 6)"##;

#[test]
fn a_border_unequal_corners_and_a_vector_move_with_the_layer() {
    for shape in [
        r##"Spacer().frame(width: 8, height: 6).border("#ff0000", width: 1)"##,
        r##"ZStack {}.frame(width: 8, height: 6).background("#ff0000").cornerRadius(topLeading: 3, bottomTrailing: 2)"##,
        HALF,
    ] {
        for scale in [1, 2] {
            let placed = draw(
                &format!("{shape}.margin(leading: 12, top: 8)"),
                scale,
                false,
            )
            .unwrap();
            assert!(placed.bgra().iter().any(|&v| v != 0), "{shape}");
            let moved = draw(&format!("{shape}.offset(x: 12, y: 8)"), scale, false).unwrap();
            assert_eq!(moved.bgra(), placed.bgra(), "{shape} at {scale}x");
        }
    }
}

#[test]
fn a_vector_flips_only_in_a_right_to_left_layout() {
    let body = format!("{HALF}.flipsForRightToLeft(true)");
    for scale in [1, 2] {
        let left = draw(&body, scale, false).unwrap();
        let right = draw(&body, scale, true).unwrap();
        let row = |image: &PictureLayer| {
            image.bgra().as_chunks::<4>().0[..32 * scale]
                .iter()
                .map(|pixel| pixel[3])
                .collect::<Vec<_>>()
        };
        let mut expected = row(&left);
        assert_eq!(expected.iter().filter(|&&a| a == 255).count(), 4 * scale);
        expected.reverse();
        assert_eq!(row(&right), expected);
    }
}

#[test]
fn posed_text_is_refused_before_resolving_lines() {
    let body = r#"Text("A").offset(x: 12, y: 8)"#;
    assert_eq!(
        draw(body, 1, false).err(),
        Some(PaintError::Unsupported("turned text"))
    );
}

fn check_hosted_turn(with_fill: bool) {
    for scale in [1, 2] {
        let parent = page(
            r#"Media("tile").frame(width: 8, height: 4).rotation(90).offset(x: 12, y: 8)"#,
            scale,
            false,
        );
        let snapshot = parent.snapshot().unwrap();
        let instance = snapshot.layout.platform_paint_order()[0];
        let frame = Frame {
            width: 8.,
            height: 4.,
            ..Frame::default()
        };
        let mut display = Display::default();
        display.layers.push(DisplayLayer {
            element: snapshot.layout.element(instance as usize).unwrap(),
            instance,
            frame,
            clip: Frame {
                width: 32.,
                height: 24.,
                ..Frame::default()
            },
            opacity: 0.5,
            ops: 0,
        });
        if with_fill {
            display.ops.push(Op::Fill {
                frame,
                radius: 0.,
                color: [1., 0., 0., 1.],
                ellipse: false,
            });
        }
        let child = page(
            r##"Rect().frame(width: 4, height: 4).background("#0000ff")"##,
            scale,
            false,
        );
        let child_snapshot = child.snapshot().unwrap();
        let scene = PageScene::new(&child_snapshot, Prepared::default());
        let hosted = [HostedPage {
            instance,
            page: scene.frame(),
        }];
        let resources = Prepared {
            hosted: &hosted,
            layout: Some(snapshot.layout),
            ..Default::default()
        };
        let image = paint(
            RuntimeFrame {
                display: &display,
                resources: &resources,
            },
            scale,
        )
        .unwrap();
        for (i, &pixel) in image.bgra().as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % (32 * scale) / scale, i / (32 * scale * scale));
            let expected = match (x, y) {
                (14..18, 6..10) => [128, 0, 0, 128],
                (14..18, 10..14) if with_fill => [0, 0, 128, 128],
                _ => [0; 4],
            };
            assert_eq!(pixel, expected, "{scale}x at {x},{y}");
        }
    }
}

#[test]
fn a_turned_hosted_page_keeps_its_own_placement() {
    check_hosted_turn(false);
}

#[test]
fn a_turned_hosted_page_and_its_fill_move_and_fade_once() {
    check_hosted_turn(true);
}
