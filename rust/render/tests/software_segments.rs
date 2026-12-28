#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame,
    bindings::{Prepared, SegmentLabel},
    geometry::Affine,
    list::{BoxShape, Command, DisplayList, Error, Layer, Quad, Surface, TextLine, Trust},
    page_images::{ImageAsset, PageImages},
    runtime::{AccessHost, Display, Grid, Page, PageSurface, RuntimeFrame, Size},
    scene_drawing::SceneDrawing,
    scene_lens::Coverage,
    software::{Glyph, GlyphMask, GlyphSource, PaintError, paint, paint_with_text},
    step_fills::{Label, StepFills},
    text::{TextAnswer, TextHost, TextItem},
};

struct Room;

impl AccessHost for Room {}

impl TextHost for Room {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        panic!("unexpected paragraph")
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16., height: 8. }
    }

    fn segment_width(&mut self, text: &str, _: f32) -> Option<f64> {
        Some(text.len() as f64 * 8.)
    }
}

fn surface(width: f32, height: f32, scale: f32) -> Surface {
    Surface { width, height, scale, effects: false }
}

fn scene(source: &str, screen: Surface, dark: bool, rtl: bool) -> Result<SceneDrawing, Error> {
    labelled_scene(source, screen, dark, rtl, None)
}

fn labelled_scene(
    source: &str,
    screen: Surface,
    dark: bool,
    rtl: bool,
    segment_label: Option<SegmentLabel>,
) -> Result<SceneDrawing, Error> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let viewport = Size { width: screen.width.into(), height: screen.height.into() };
    let surface = PageSurface {
        viewport,
        grid: Grid { backing: screen.scale.into(), ..Grid::default() },
        dark,
        right_to_left: rtl,
        ..PageSurface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut images = PageImages::default();
    images.prepare(&snapshot, Affine::IDENTITY, |request| {
        Ok(Some(ImageAsset {
            handle: 7,
            size: Room.image(&request.name),
            tint: request.tint_rgba,
            time: 0.,
            grows: 1.,
            viewport: None,
        }))
    })?;
    let mut steps = Vec::new();
    StepFills::prepare_segments(&mut steps, &snapshot, &images, |text, size, weight, width| {
        assert_eq!((weight, width), (500., None));
        Ok(Label {
            block: size as u32,
            width: Room.segment_width(text, size).unwrap(),
            height: 14.,
            ascent: 11.,
        })
    })?;
    let bindings = Prepared {
        layout: Some(snapshot.layout),
        steps: &steps,
        segment_label,
        ..Prepared::default()
    };
    let bounds = Frame { width: viewport.width, height: viewport.height, ..Frame::default() };
    SceneDrawing::new(snapshot.display.drawing().unwrap(), bounds, &bindings, snapshot.display)
}

#[test]
fn the_flat_plate_and_a_translucent_background_each_have_one_round_edge() {
    for (dark, color) in [(false, 0xf4f4f5ff), (true, 0x2c2c2eff)] {
        for scale in [1., 2.] {
            let screen = surface(64., 32., scale);
            for (background, color) in [("", color), (r##".background("#2481cc80")"##, 0x2481cc80)] {
                let source = format!("Segments(titles: [], selected: 0){background}.frame(width: 64, height: 32)");
                let drawing = scene(&source, screen, dark, false).unwrap();
                let shape = BoxShape {
                    frame: Frame { width: 64., height: 32., ..Frame::default() },
                    radii: [16.; 4],
                    smooth: false,
                };
                let expected = DisplayList {
                    commands: &[Command::Quad(0)],
                    quads: &[Quad { shape, color, ..Quad::default() }],
                    ..DisplayList::default()
                };
                let once = paint(screen, expected, &Display::default()).unwrap();
                let painted = paint(screen, drawing.list(), &drawing.content).unwrap();
                assert_eq!(painted.bgra(), once.bgra());
                let [glass] = drawing.list().glass else { panic!("expected one panel") };
                assert!(glass.program.count > 0 && !glass.shadow);
                let effects = Surface { effects: true, ..screen };
                let lens = paint(effects, drawing.list(), &drawing.content).unwrap();
                assert_ne!(lens.bgra(), once.bgra());
            }
        }
    }
}

#[test]
fn the_compact_pill_follows_fractional_position_and_titles_follow_the_reading_direction() {
    let source = r#"Segments(titles: ["A", "B"], selected: 0, position: 0.25, compact: true).frame(width: 166, height: 28)"#;
    for scale in [1., 2.] {
        for (rtl, x, left, right) in [(false, 23., 39., 119.), (true, 63., 119., 39.)] {
            let drawing = scene(source, surface(166., 28., scale), false, rtl).unwrap();
            let list = drawing.list();
            let [a, b] = list.text else { panic!("expected two titles") };
            assert_eq!((a.block, b.block), (13, 13));
            assert_eq!((a.x, b.x, a.baseline, b.baseline), (left, right, 18., 18.));
            let pill = list.quads.iter().find(|q| q.shape.frame.height == 22.).unwrap();
            assert_eq!(pill.shape.frame, Frame { x, y: 3., width: 80., height: 22. });
            assert_eq!(pill.shape.radii, [11.; 4]);
            assert_eq!(pill.color & 255, 19);
        }
    }
}

#[test]
fn the_inset_frame_owns_the_plate_and_the_scrolling_clip() {
    struct Bar;
    impl GlyphSource for Bar {
        fn glyphs(
            &self,
            _: TextLine,
            _: f32,
            draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
        ) -> Result<(), PaintError> {
            draw(GlyphMask {
                origin: [0, 0],
                width: 240,
                coverage: &[255; 240],
                rgba: [1., 0., 0., 1.],
            }.into())
        }
    }

    let source = r#"Segments(titles: ["Every message", "Unread", "New"], selected: 0).padding(bottom: 8).frame(width: 120, height: 48)"#;
    let screen = surface(120., 48., 2.);
    let drawing = scene(source, screen, false, false).unwrap();
    let list = drawing.list();
    let frame = Frame { x: 0., y: 0., width: 120., height: 40. };
    let plate = list.commands.iter().find_map(|command| match command {
        Command::Glass(i) => Some(list.glass[*i as usize].panel.shape),
        _ => None,
    }).unwrap();
    assert_eq!((plate.frame, plate.radii), (frame, [20.; 4]));
    assert!(list.layers.iter().any(|layer| matches!(
        layer, Layer::RoundedClip(shape) if shape.frame == frame && shape.radii == plate.radii
    )));
    assert_eq!(list.text.len(), 3);
    assert!(list.text.iter().all(|line| line.block == 14));
    let runtime = RuntimeFrame { display: &drawing.content, resources: &() };
    let image = paint_with_text(screen, list, runtime, &Bar).unwrap();
    let pixels = image.bgra().as_chunks::<4>().0;
    assert_eq!(pixels[0], [0; 4]);
    assert_eq!(pixels[120], [0, 0, 255, 255]);
    assert!(pixels[80 * 240..].iter().all(|p| *p == [0; 4]));
}

#[test]
fn a_title_icon_fits_its_box_and_mirrors_with_its_label() {
    let source = r#"Segments(titles: [["id": "a", "title": "A", "icon": "star"], "B"], selected: 0).frame(width: 166, height: 40)"#;
    for rtl in [false, true] {
        let drawing = scene(source, surface(166., 40., 1.), false, rtl).unwrap();
        let list = drawing.list();
        let [picture] = list.pictures else { panic!("expected one icon") };
        assert_eq!((picture.handle, picture.image.width, picture.image.height), (7, 18., 9.));
        let label = f64::from(list.text[0].x);
        assert_eq!(picture.shape.frame.x - label, if rtl { -20. } else { 10. });
    }
}

#[test]
fn glass_markers_are_named_and_disabled_controls_keep_their_ordinary_opacity() {
    let source = r#"Segments(titles: ["A", "B"], selected: 1, glassSize: "xl").frame(width: 166, height: 40)"#;
    let screen = surface(166., 40., 1.);
    assert_eq!(scene(source, screen, false, false).err(), Some(Error::SegmentsGlass));
    let disabled = scene(&format!("{source}.disabled(true)"), screen, true, true).unwrap();
    assert_eq!(disabled.list().text.len(), 2);
    assert!(disabled.list().layers.iter().any(|layer| matches!(
        layer, Layer::Opacity(alpha) if (*alpha - 0.45).abs() < 1e-6
    )));
}

#[test]
fn a_sized_control_is_one_lens_with_its_letters_inside() {
    fn block(_: &str, font: f32, scale: f32, [x, y]: [f32; 2], _: bool, read: bool) -> Option<(f32, Option<Coverage>)> {
        assert_eq!((font, scale), (13., 2.));
        let coverage = Coverage {
            pixels: vec![255; 40 * 12],
            bounds: [(x * scale) as i32, (y * scale) as i32 - 12, 40, 12],
        };
        Some((20., read.then_some(coverage)))
    }

    fn blank(text: &str, font: f32, scale: f32, point: [f32; 2], light: bool, _: bool) -> Option<(f32, Option<Coverage>)> {
        block(text, font, scale, point, light, false)
    }

    let source = r##"ZStack { Rect().fill("#34c759").frame(width: 166, height: 40) Segments(titles: ["A", "B"], selected: 1, glassSize: "xl").frame(width: 166, height: 40) }"##;
    let screen = Surface { effects: true, ..surface(166., 40., 2.) };
    let picture = |label| {
        let drawing = labelled_scene(source, screen, false, false, Some(label)).unwrap();
        let list = drawing.list();
        assert_eq!((list.glass.len(), list.text.len()), (1, 0));
        assert!(list.glass[0].program.count > 0);
        paint(screen, list, &drawing.content).unwrap()
    };
    let (lettered, empty) = (picture(block), picture(blank));
    let changed = lettered.bgra().as_chunks::<4>().0.iter().zip(empty.bgra().as_chunks::<4>().0).filter(|(a, b)| a != b).count();
    assert!((2 * 40 * 10..2 * 48 * 20).contains(&changed), "{changed}");
}
