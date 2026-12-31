use super::*;
use loom_render::{
    bindings::{PageResources, Prepared},
    runtime::{AccessHost, Page, PageSurface, Scroll, Size},
    text::{FirstLineIndent, LineGrid, TextAnswer, TextHost, TextItem},
};
use std::collections::HashMap;

#[path = "path_capture_tests.rs"]
mod path_capture_tests;
#[path = "vector_shot_tests.rs"]
mod vector_shot_tests;

#[derive(Default)]
struct NativeHost {
    blocks: HashMap<u32, resources::ShapedText>,
    measures: usize,
}

fn grid() -> LineGrid {
    LineGrid::field_line(20., 15.)
}

fn indent(width: f64) -> FirstLineIndent {
    FirstLineIndent::new(0., width, false)
}

impl TextHost for NativeHost {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        let face = resources::Face {
            family: ".SystemUIFont",
            size: 15.,
            weight: 400.,
            flags: 0,
            color: 0xffffffff,
        };
        let bytes = TableRange {
            start: 0,
            count: item.text.len() as u32,
        };
        let span = resources::Span {
            bytes,
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        let block = resources::ShapedText::prepare(
            item.text,
            face,
            &[span],
            &[resources::Row { bytes, cut: None }],
        )
        .unwrap();
        let answer = block
            .layout(&mut Vec::new(), width, grid(), indent(width), false)
            .unwrap()
            .answer(true);
        self.blocks.insert(item.instance, block);
        self.measures += 1;
        answer
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}
impl AccessHost for NativeHost {}

#[test]
fn a_decoded_picture_needs_no_window() {
    use loom_render::software::{PaintError, paint_with_pictures};

    let _guard = media::tests::exclusive();
    let handle = media::loom_image_create();
    let size = Frame {
        width: 2.,
        height: 1.,
        ..Frame::default()
    };
    let surface = Surface {
        width: 2.,
        height: 1.,
        scale: 1.,
        effects: true,
    };
    let frame = RuntimeFrame {
        display: &Display::default(),
        resources: &(),
    };
    let list = DisplayList {
        commands: &[Command::Picture(0)],
        pictures: &[Picture {
            handle,
            time: 0.,
            shape: BoxShape {
                frame: size,
                ..BoxShape::default()
            },
            image: size,
            tint: None,
            opacity: 1.,
            grows: 1.,
        }],
        ..DisplayList::default()
    };
    let draw = || paint_with_pictures(surface, list, frame, None, &DesktopPictures);
    assert_eq!(
        draw().err(),
        Some(PaintError::Unsupported("missing picture"))
    );
    let bytes = [0, 0, 255, 255, 128, 0, 0, 128];
    assert!(media::loom_image_push_rows(
        handle,
        2,
        1,
        8,
        Some(bytes.as_slice().into())
    ));
    assert_eq!(draw().unwrap().bgra(), bytes);
    media::loom_image_close(handle);
}

fn software_text_page(
    bytes: &[u8],
    scale: f32,
) -> Result<loom_render::picture_layer::PictureLayer, loom_render::software::PaintError> {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_with_text};
    let size = Size {
        width: 128.,
        height: 40.,
    };
    let surface = PageSurface {
        viewport: size,
        grid: Grid {
            backing: scale.into(),
            ..Grid::default()
        },
        ..Default::default()
    };
    with_glyphs(|glyphs| {
        let mut host = DesktopMeasurer::new(scale.into());
        let page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        let prepared = native.proof_scene(&snapshot).unwrap();
        let runtime = prepared.frame();
        let bounds = Frame {
            width: size.width,
            height: size.height,
            ..Frame::default()
        };
        let screen = Surface {
            width: 128.,
            height: 40.,
            scale,
            effects: true,
        };
        let pixels = if let Some(scene) = snapshot.display.drawing() {
            let drawing = SceneDrawing::new(scene, bounds, runtime.resources, snapshot.display)?;
            paint_with_text(screen, drawing.list(), drawing.frame(runtime), glyphs)?
        } else {
            let count = runtime.display.layers.len() as u32;
            let commands = [Command::Layers(TableRange { start: 0, count })];
            let list = DisplayList {
                commands: if count == 0 { &[] } else { &commands },
                ..Default::default()
            };
            paint_with_text(screen, list, runtime, glyphs)?
        };
        Ok(pixels)
    })
}

#[test]
fn software_letters_use_the_prepared_page_without_a_window() {
    std::thread::spawn(|| {
        for case in include_str!("proof/software/text.txt").lines() {
            let (name, rest) = case.split_once(' ').unwrap();
            let (hex, _) = rest.split_once(' ').unwrap();
            let bytes: Vec<_> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let scales: &[f32] = if name == "part" {
                &[1., 2., 8.]
            } else {
                &[1., 2.]
            };
            for &scale in scales {
                assert!(text::system().is_none());
                let result = software_text_page(&bytes, scale);
                assert!(text::system().is_none());
                let image = result.unwrap_or_else(|e| panic!("{name} at {scale}x: {e:?}"));
                let pixels = image.bgra().as_chunks::<4>().0;
                let top = pixels.iter().map(|p| p[3]).max().unwrap();
                assert_eq!(top == 0, matches!(name, "blank" | "hidden"), "{name} at {scale}x");
                if name == "half" {
                    assert!(top <= 128, "{top} at {scale}x");
                }
            }
        }
    })
    .join()
    .unwrap();
}

#[test]
fn a_shot_needs_no_pictures_and_views_of_the_app_and_a_comparison_refuses_the_page() {
    use loom_render::{scene_drawing::SceneDrawing, software::paint_on_background};
    let hex = concat!(
        "4c4f4f4d090009000969636f6e2e61776179072366663030303004617761790473697a6507233030",
        "3030666605696d6167650b6c6f747469653a61776179072330306666303002010401060000000000",
        "060400041d000501120005020a0003280b000314000400041d0005030e04080003100a0003280b00",
        "0314000400031d0005000a0003280b00031400110004110005050a0003280b0003144f0008010501",
        "001700041d000507110005080a0003280b0003140000000101000300050001020304050000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    for scale in [1f32, 2.] {
        let size = Size { width: 20., height: 50. };
        let mut surface = PageSurface { viewport: size, ..Default::default() };
        surface.grid.backing = scale.into();
        let mut host = DesktopMeasurer::new(scale.into());
        host.proof(false);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        assert_eq!(native.proof_scene(&snapshot).err().unwrap(), "picture icon.away: Resource");
        let image = with_glyphs(|glyphs| {
            let mut native = NativePage::default();
            let prepared = native.shot_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let bounds = Frame { width: size.width, height: size.height, ..Default::default() };
            let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), bounds, runtime.resources, snapshot.display).unwrap();
            let screen = Surface { width: 20., height: 50., scale, effects: true };
            paint_on_background(screen, drawing.list(), drawing.frame(runtime), glyphs, &DesktopPictures, None).unwrap()
        });
        let pixels = image.bgra().as_chunks::<4>().0;
        let side = |points: f32| (points * scale) as usize;
        let pixel = |x: f32, y: f32| pixels[side(y) * side(20.) + side(x)];
        assert_eq!([pixel(10., 5.), pixel(4.5, 5.), pixel(10., 2.5)].map(|p| p[2] > 200 && p[0] == 0), [true; 3], "{scale}");
        assert_eq!([pixel(3., 5.), pixel(16., 5.), pixel(10., 1.), pixel(10., 8.), pixel(4., 2.)], [[0; 4]; 5], "{scale}");
        assert!(pixels[side(10.) * side(20.)..side(30.) * side(20.)].iter().all(|p| *p == [0; 4]), "{scale}");
        assert!(pixels[side(30.) * side(20.)..side(40.) * side(20.)].iter().all(|p| *p == [255, 0, 0, 255]), "{scale}");
        assert!(pixels[side(40.) * side(20.)..].iter().all(|p| *p == [0, 255, 0, 255]), "{scale}");
    }
}

#[test]
fn a_shot_measures_and_draws_the_pictures_of_the_theme_folder() {
    use loom_render::software::paint_on_background;
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let source = r##"VStack(spacing: 0) {
        Image("mark")
        Image("mark").tint("#ff0000")
        Image("mark").flipsForRightToLeft()
        Image("unavailablethemeicon").symbol(size: 4, fallback: "mark").frame(width: 4, height: 2).tint("#ff0000")
    }"##;
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let _guard = media::tests::exclusive();
    let folder = std::env::temp_dir().join(format!("loom-theme-shot-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let halves = |x, _| image::Rgba(if x < 4 { [0, 0, 255, 255] } else { [0, 255, 0, 128] });
    image::RgbaImage::from_fn(8, 4, halves).save(folder.join("mark.png")).unwrap();
    image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255])).save(folder.join("unavailablethemeicon.png")).unwrap();
    for (scale, right_to_left) in [(1f32, false), (2., false), (2., true)] {
        let size = Size { width: 4., height: 8. };
        let mut surface = PageSurface { viewport: size, right_to_left, ..Default::default() };
        surface.grid.backing = scale.into();
        let mut host = DesktopMeasurer::new(scale.into());
        host.proof(false);
        host.set_theme_pictures(Some(&folder));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let image = with_glyphs(|glyphs| {
            let mut native = NativePage::default();
            let prepared = native.shot_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let commands = [Command::Layers(TableRange { start: 0, count: runtime.display.layers.len() as u32 })];
            let list = DisplayList { commands: &commands, ..Default::default() };
            let screen = Surface { width: 4., height: 8., scale, effects: true };
            paint_on_background(screen, list, runtime, glyphs, &DesktopPictures, None).unwrap()
        });
        let pixels = image.bgra().as_chunks::<4>().0;
        let side = |points: f32| (points * scale) as usize;
        let row = |y: f32| [0.5, 3.5].map(|x| pixels[side(y) * side(4.) + side(x)]);
        let [plain, tinted] = [[[255, 0, 0, 255], [0, 128, 0, 128]], [[0, 0, 255, 255], [0, 0, 128, 128]]];
        let last = if right_to_left { [plain[1], plain[0]] } else { plain };
        assert_eq!([row(1.), row(3.), row(5.), row(7.)], [plain, tinted, last, tinted], "{scale} {right_to_left}");
    }
    DesktopMeasurer::new(1.).set_theme_pictures(None);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_shot_needs_no_pictures_of_the_app_on_a_3d_panel_and_in_a_shader() {
    use loom_render::{scene_drawing::SceneDrawing, software::paint_on_background};
    let hex = include_str!("tests/fixtures/stand-ins.txt").trim_end();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    for scale in [1f32, 2.] {
        let size = Size { width: 40., height: 120. };
        let mut surface = PageSurface { viewport: size, ..Default::default() };
        surface.grid.backing = scale.into();
        let mut host = DesktopMeasurer::new(scale.into());
        host.proof(false);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let refused = NativePage::default().proof_scene(&snapshot).err().unwrap();
        assert!(refused.starts_with("picture icon.") && refused.ends_with(": Resource"), "{refused}");
        let image = with_glyphs(|glyphs| {
            let mut native = NativePage::default();
            let prepared = native.shot_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let bounds = Frame { width: size.width, height: size.height, ..Default::default() };
            let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), bounds, runtime.resources, snapshot.display).unwrap();
            let screen = Surface { width: 40., height: 120., scale, effects: true };
            paint_on_background(screen, drawing.list(), drawing.frame(runtime), glyphs, &DesktopPictures, None).unwrap()
        });
        let pixels = image.bgra().as_chunks::<4>().0;
        let side = |points: f32| (points * scale) as usize;
        let pixel = |x: f32, y: f32| pixels[side(y) * side(40.) + side(x)];
        for top in [0., 40., 80.] {
            let dot = [(20., 20.), (10., 20.), (30., 20.), (20., 10.), (20., 30.)].map(|(x, y)| pixel(x, top + y));
            assert!(dot.iter().all(|p| *p == dot[0] && p[3] == 255 && p[0] > p[2]), "{scale} {top} {dot:?}");
            let around = [(4., 20.), (36., 20.), (20., 4.), (20., 36.), (10., 10.), (30., 30.)].map(|(x, y)| pixel(x, top + y));
            assert_eq!(around, [[0; 4]; 6], "{scale} {top}");
        }
    }
}

#[test]
fn a_page_of_particles_has_the_pixels_of_the_window() {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_with_pictures};
    let sparks = concat!(
        "4c4f4f4d06000b000962697274685261746506636f6c6f72730d656d697373696f6e52616e676508",
        "6c69666574696d65057363616c650a7363616c6552616e67650876656c6f636974790d76656c6f63",
        "69747952616e67650723666663633030072366663333303001080102030405060708000000000001",
        "19000352000800037806020509050a03d00504000000000000f83f049a9999999999d93f04333333",
        "333333d33f033c03140a0003780b00035000000000070000",
    );
    let dust = concat!(
        "4c4f4f4d060004000872657665616c6564057374796c650773706f696c6572010201020000000000",
        "011100030a0003500b0003285200080001050300000000070000",
    );
    let _guard = media::tests::exclusive();
    let size = Size { width: 60., height: 40. };
    for (hex, scale) in [(sparks, 1f32), (sparks, 2.), (dust, 1.), (dust, 2.)] {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = |now| PageSurface { viewport: size, now, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut host).unwrap();
        for now in [0.5, 1.] {
            page.step(&[], &[], surface(now), &mut host).unwrap();
        }
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        let prepared = native.proof_scene(&snapshot).unwrap();
        let runtime = prepared.frame();
        let mut capture = Capture::open(60., 40., scale).unwrap();
        capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
        let window = capture.expose().unwrap();
        let bounds = Frame { width: size.width, height: size.height, ..Frame::default() };
        let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), bounds, runtime.resources, snapshot.display).unwrap();
        let screen = Surface { width: 60., height: 40., scale, effects: true };
        let image = paint_with_pictures(screen, drawing.list(), drawing.frame(runtime), None, &DesktopPictures).unwrap();
        let drawn = image.bgra().as_chunks::<4>().0;
        assert!(drawn.iter().filter(|pixel| pixel[3] > 0).count() > 100);
        for (&[r, g, b, _], &[blue, green, red, _]) in window.as_raw().as_chunks::<4>().0.iter().zip(drawn) {
            assert!(r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue)) <= 2, "{scale}");
        }
    }
}

#[test]
fn text_on_a_path_is_drawn_without_a_window() {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_with_text};
    let hex = concat!(
        "4c4f4f4d090006000c416c6f6e6720612070617468072366666666666605696e7365740672616469",
        "757304726563740103030405000000000001030006000005011900031c1200050209040800031c03",
        "2806040300030003c80103780a0003c8010b00037800000000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let size = Size { width: 100., height: 60. };
    let whole = Frame { width: size.width, height: size.height, ..Frame::default() };
    with_glyphs(|glyphs| for scale in [1f32, 2.] {
        let surface = PageSurface { viewport: size, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
        let mut host = DesktopMeasurer::new(scale.into());
        host.proof(false);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        let prepared = native.proof_scene(&snapshot).unwrap();
        let runtime = prepared.frame();
        let mut capture = Capture::open(100., 60., scale).unwrap();
        capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
        let window = capture.expose().unwrap();
        let screen = Surface { width: 100., height: 60., scale, effects: true };
        let layers = [Command::Layers(TableRange { start: 0, count: snapshot.display.layers.len() as u32 })];
        let scene = snapshot.display.drawing().map(|scene| SceneDrawing::new(scene, whole, runtime.resources, snapshot.display).unwrap());
        let image = match &scene {
            Some(drawing) => paint_with_text(screen, drawing.list(), drawing.frame(runtime), glyphs),
            None => paint_with_text(screen, DisplayList { commands: &layers, ..Default::default() }, runtime, glyphs),
        }
        .unwrap();
        let pairs: Vec<_> = window.as_raw().as_chunks::<4>().0.iter().zip(image.bgra().as_chunks::<4>().0).map(|(a, b)| (a[0], b[2])).collect();
        let [there, here] = pairs.iter().fold([0; 2], |[a, b], &(x, y)| [a + u32::from(x), b + u32::from(y)]);
        assert!(there > 20_000 && there.abs_diff(here) * 50 < there, "{scale}: {there} {here}");
        assert!(pairs.iter().all(|&(a, b)| a.abs_diff(b) <= 64), "{scale}");
    });
}

#[test]
fn a_page_with_moving_masks_has_the_pixels_of_the_window() {
    use loom_render::{list::{Command, Layer}, runtime::Grid, scene_drawing::SceneDrawing, software::paint_with_pictures};
    let hex = concat!(
        "4c4f4f4d06000d000723333061303330072361303330613005616c7068610462616e640576616c75",
        "650770656e64696e670723333036306430077368696d6d65720723643033303330087468696e6b69",
        "6e67076c656164696e6707236666666666660103030405000000000007110003110005010a000350",
        "0b00031800110003110005020a00031c0b000318000200014f000800049a9999999999b93f033c05",
        "06020001110005110005070a0003640b0003104f0005082c00030800110003110005090a0003780b",
        "000310000200030a00033c0b0003104f00050a01040000040200050b01000308030003081100050c",
        "03020305060000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let size = Size { width: 70., height: 50. };
    let whole = Frame { width: size.width, height: size.height, ..Frame::default() };
    for scale in [1f32, 2.] {
        let surface = |now| PageSurface { viewport: size, now, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut host).unwrap();
        for now in [0.3, 0.9] {
            page.step(&[], &[], surface(now), &mut host).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut native = NativePage::default();
            let prepared = native.proof_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let mut capture = Capture::open(70., 50., scale).unwrap();
            capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
            let window = capture.expose().unwrap();
            let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), whole, runtime.resources, snapshot.display).unwrap();
            let list = drawing.list();
            assert_eq!(list.layers.iter().filter(|layer| matches!(layer, Layer::Strips { .. })).count(), 3);
            assert!(list.commands.iter().filter(|command| matches!(command, Command::Quad(_))).count() > 40);
            let mut capture = Capture::open(70., 50., scale).unwrap();
            capture.render(prepared.revision(), Input::Commands(list)).unwrap();
            let listed = capture.expose().unwrap();
            let screen = Surface { width: 70., height: 50., scale, effects: true };
            let image = paint_with_pictures(screen, list, drawing.frame(runtime), None, &DesktopPictures).unwrap();
            let drawn = image.bgra().as_chunks::<4>().0;
            for (at, &[blue, green, red, _]) in drawn.iter().enumerate() {
                for other in [&window, &listed] {
                    let [r, g, b, _] = other.as_raw().as_chunks::<4>().0[at];
                    assert!(r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue)) <= 1, "{scale} {now} {at}");
                }
            }
        }
    }
}

#[test]
fn a_moved_text_has_the_pixels_of_a_text_that_stands_there() {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_with_text};
    let hex = concat!(
        "4c4f4f4d040004000241670a746f704c656164696e6708696e66696e697479000000000005030002",
        "000005011900031a00030004000005011900031a2c00033c2d000328001100020a0003020b000302",
        "000200012f0003b4010102020003020005020d0005030f000503030001030400000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let whole = Frame { width: 60., height: 40., ..Frame::default() };
    for scale in [1usize, 2] {
        with_glyphs(|glyphs| {
            let viewport = Size { width: whole.width, height: whole.height };
            let surface = PageSurface { viewport, grid: Grid { backing: scale as f64, ..Default::default() }, ..Default::default() };
            let mut host = DesktopMeasurer::new(scale as f64);
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut native = NativePage::default();
            let prepared = native.proof_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), whole, runtime.resources, snapshot.display).unwrap();
            let screen = Surface { width: 60., height: 40., scale: scale as f32, effects: true };
            let image = paint_with_text(screen, drawing.list(), drawing.frame(runtime), glyphs).unwrap();
            let pixels = image.bgra().as_chunks::<4>().0;
            let part = |x: usize, y: usize| (0..20 * scale).flat_map(move |row| {
                let start = ((y * scale + row) * 60 + x) * scale;
                pixels[start..start + 30 * scale].iter().copied()
            });
            assert!(part(0, 0).filter(|pixel| pixel[3] > 0).count() > 30);
            assert!(part(0, 0).eq(part(30, 20)), "{scale}");
        });
    }
}

#[test]
fn a_tinted_picture_has_the_pixels_of_the_window_inside_its_clip() {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_on_background};
    let hex = concat!(
        "4c4f4f4d04000d000474696c65072343303430313007737472657463680923323036304430433007",
        "233130413034300466696c6c07233830323041300723453045304530036669740723463038303230",
        "0a746f704c656164696e6708696e66696e6974790000000000090400071d000501320005027e0005",
        "030a0003300b0003282c0003082d000308000400051d000501320005047e0005030a0003300b0003",
        "28000200050a00031a0b0003122a00022c0003442d00030801010400071d000501320005057e0005",
        "060a0003300b0003142c0003442d000324000400091d000501320005077e0005030a0003300b0003",
        "281300030c160004333333333333e33f2c0003082d000344000400071d000501320005087e000509",
        "0a0003200b0003202c0003442d000348000400071d0005013200050a7e0005030a0003140b000312",
        "2c0003682d000348000400071d0005013200050a7e0005030a00030a0b00030c2c00036c2d000360",
        "000200030200050b0d00050c0f00050c07000203040506070800000700",
    );
    let bytes = kept_page(hex);
    let _guard = media::tests::exclusive();
    let tile: Vec<_> = (0..=255u8).flat_map(|at| [at / 3, 10, 0, 255 - at / 2]).collect();
    let shared = media::loom_image_derive(tile.as_slice().into(), 16).id;
    HOST_IMAGES.set(HostImages { shared, ..Default::default() });
    media::named_pictures::loom_host_page_image_source(Some(host_image));
    for scale in [1f32, 2.] {
        with_glyphs(|glyphs| {
            let surface = PageSurface { viewport: Size { width: 64., height: 60. }, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
            let mut host = DesktopMeasurer::new(scale.into());
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut native = NativePage::default();
            let prepared = native.proof_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let mut capture = Capture::open(64., 60., scale).unwrap();
            capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
            let window = capture.expose().unwrap();
            let bounds = Frame { width: 64., height: 60., ..Frame::default() };
            let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), bounds, runtime.resources, snapshot.display).unwrap();
            let screen = Surface { width: 64., height: 60., scale, effects: true };
            let image = paint_on_background(screen, drawing.list(), drawing.frame(runtime), glyphs, &DesktopPictures, Some([0., 0., 0., 1.])).unwrap();
            let mut drawn = 0;
            for (&[r, g, b, _], &[blue, green, red, _]) in window.as_raw().as_chunks::<4>().0.iter().zip(image.bgra().as_chunks::<4>().0) {
                drawn += usize::from(r.max(g).max(b) > 0);
                assert!(r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue)) <= 1, "{scale} {:?}", [r, g, b, red, green, blue]);
            }
            assert!(drawn > 1000, "{drawn}");
        });
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn pictures_of_several_pieces_have_the_pixels_of_the_window() {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_on_background};
    let hex = concat!(
        "4c4f4f4d04000c000472696e6705636865636b072333303430353005706c61746507736c69636520",
        "350c6e696e65203320352037203407736c696365203407233430413045300466696c6c076c656164",
        "696e6708696e66696e69747900000000000e0400051d0005018c0005021e00020a0003240b000324",
        "000400061d0005018c0005021e00020a0003240b000324160004000000000000e03f001100011100",
        "0503000400051d0005018c0005021e00020a0003240b000324000200030a00032c0b00032c160004",
        "666666666666e63f02020301000101000308030001040400041d0005047e0005050a0003500b0003",
        "3c000400051d0005047e0005060a0003360b00032c160004333333333333e33f0001000101000308",
        "0206070400051d0005047e0005050a00033c0b00033013000310000400051d0005047e0005070a00",
        "03340b00033032000508000400041d0005047e0005090a0003400b00032000010001010003080309",
        "0a0b0000050200050a01000308030003080d00050b0f00050b0305080c0d00000700",
    );
    let bytes = kept_page(hex);
    let _guard = media::tests::exclusive();
    let tile: Vec<_> = (0..=255u8).flat_map(|at| {
        let (x, y) = (at % 16, at / 16);
        if (x + y) % 5 < 3 { [x * 16, y * 16, 90, 255] } else { [y, 20, x * 2, 40] }
    }).collect();
    let shared = media::loom_image_derive(tile.as_slice().into(), 16).id;
    HOST_IMAGES.set(HostImages { shared, ..Default::default() });
    media::named_pictures::loom_host_page_image_source(Some(host_image));
    for scale in [1f32, 2.] {
        with_glyphs(|glyphs| {
            let surface = PageSurface { viewport: Size { width: 104., height: 96. }, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
            let mut host = DesktopMeasurer::new(scale.into());
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut native = NativePage::default();
            let prepared = native.proof_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let mut capture = Capture::open(104., 96., scale).unwrap();
            capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
            let window = capture.expose().unwrap();
            let bounds = Frame { width: 104., height: 96., ..Frame::default() };
            let drawing = SceneDrawing::new(snapshot.display.drawing().unwrap(), bounds, runtime.resources, snapshot.display).unwrap();
            let screen = Surface { width: 104., height: 96., scale, effects: true };
            let image = paint_on_background(screen, drawing.list(), drawing.frame(runtime), glyphs, &DesktopPictures, Some([0., 0., 0., 1.])).unwrap();
            let mut drawn = 0;
            for (&[r, g, b, _], &[blue, green, red, _]) in window.as_raw().as_chunks::<4>().0.iter().zip(image.bgra().as_chunks::<4>().0) {
                drawn += usize::from(r.max(g).max(b) > 0);
                assert!(r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue)) <= 2, "{scale} {:?}", [r, g, b, red, green, blue]);
            }
            assert!(drawn > 4000, "{drawn}");
        });
    }
    media::named_pictures::loom_host_page_image_source(None);
}

fn beside_the_window(hex: &str, scale: f32, check: impl FnOnce(&[[u8; 4]], &[[u8; 4]])) {
    use loom_render::{runtime::Grid, scene_drawing::SceneDrawing, software::paint_on_background};
    let bytes = kept_page(hex);
    let whole = Frame { width: 104., height: 96., ..Frame::default() };
    let mut capture = Capture::open(104., 96., scale).unwrap();
    with_glyphs(|glyphs| {
        let surface = PageSurface { viewport: Size { width: 104., height: 96. }, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
        let mut host = DesktopMeasurer::new(scale.into());
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        let prepared = native.proof_scene(&snapshot).unwrap();
        let runtime = prepared.frame();
        capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
        let window = capture.expose().unwrap();
        let scene = snapshot.display.drawing().map(|scene| SceneDrawing::new(scene, whole, runtime.resources, snapshot.display).unwrap());
        let layers = [Command::Layers(TableRange { start: 0, count: snapshot.display.layers.len() as u32 })];
        let flat = DisplayList { commands: &layers, ..Default::default() };
        let (list, frame) = scene.as_ref().map_or((flat, runtime), |scene| (scene.list(), scene.frame(runtime)));
        let screen = Surface { width: 104., height: 96., scale, effects: true };
        let image = paint_on_background(screen, list, frame, glyphs, &DesktopPictures, Some([0., 0., 0., 1.])).unwrap();
        check(window.as_raw().as_chunks::<4>().0, image.bgra().as_chunks::<4>().0);
    });
}

#[test]
fn pictures_between_pixels_and_with_a_place_of_their_own_have_the_pixels_of_the_window() {
    let between = concat!(
        "4c4f4f4d060008000474696c6507737472657463680366697407233430433038300a746f704c6561",
        "64696e6708696e66696e69747909706978656c536e61700101070000000000130400051d0005010a",
        "0004000000000000d03f0b0003027e000502fc0001000200020a0003100b00030c01000400051d00",
        "05010a00030e0b00030a7e000502fc0001000200030a0003100b00030c6900031801020400051d00",
        "05010a000400000000000019400b0003087e000502fc0001000200030a0003100b00030c69000330",
        "01040400061d0005010a00031a0b00031a7e000502fc000113000308000200030a0003200b000320",
        "6900035001060400061d0005010a00040000000000002b400b00040000000000002b407e00050216",
        "0004000000000000e03ffc0001000200030a0003200b0003206900037801080400061d0005010a00",
        "031e0b00031e7e00050332000504fc0001000200030a0003200b000320690003a001010a0400031d",
        "0005010a0003200b000320000200030a00032a0b00032afc0001010c0200030a0003500b00035067",
        "000328010d0400041d0005010a00033c0b00033c7e000502000200030a00032a0b00032a2a000201",
        "0f0200040a0003500b00035067000328690003780110020003020005050d0005060f000506080103",
        "0507090b0e1112000008000200",
    );
    let placed = concat!(
        "4c4f4f4d040006000474696c65077374726574636807233430433038300a746f704c656164696e67",
        "08696e66696e6974790000000000050400061d0005017e0005020a00031c0b00031c2c00030c2d00",
        "038201000400061d0005017e0005020a00031c0b00031c2c00040000000000803e402d0003820100",
        "0400081d0005017e000502320005030a00031c0b00031c2e0004000000000000e03f2c0003642d00",
        "038201000400081d0005017e0005020a00031c0b00031c2e0004000000000000f83f160004000000",
        "000000e03f2c0003a0012d0003880100020003020005040d0005050f000505040001020304000007",
        "00",
    );
    let _guard = media::tests::exclusive();
    let tile: Vec<_> = (0..=255u8).flat_map(|at| {
        let (x, y) = (at % 16, at / 16);
        if (x + y) % 5 < 3 { [x * 16, y * 16, 90, 255] } else { [y, 20, x * 2, 40] }
    }).collect();
    let shared = media::loom_image_derive(tile.as_slice().into(), 16).id;
    HOST_IMAGES.set(HostImages { shared, ..Default::default() });
    media::named_pictures::loom_host_page_image_source(Some(host_image));
    for (hex, scale) in [(between, 1u8), (between, 2), (placed, 1), (placed, 2)] {
        beside_the_window(hex, scale.into(), |window, painter| {
            let mut drawn = 0;
            for (at, (&[r, g, b, _], &[blue, green, red, _])) in window.iter().zip(painter).enumerate() {
                drawn += usize::from(r.max(g).max(b) > 0);
                let far = r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue));
                assert!(far <= 2, "{scale}x {at}: {:?}", [r, g, b, red, green, blue]);
            }
            assert!(drawn > 500 * usize::from(scale * scale), "{drawn}");
        });
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_movement_that_also_drives_a_control_has_the_pixels_of_the_window() {
    let _guard = media::tests::exclusive();
    let driven = concat!(
        "4c4f4f4d06000a000723666638303430086475726174696f6e076f70616369747906706172616d73",
        "0178017905737065656407233430613066660a746f704c656164696e670205020304050601070000",
        "00000003110004110005010a00033c0b000328480008000302060204000000000000e03f03020801",
        "06020300030206020318035006020312031200110005110005080a0003280b000318690003786700",
        "038c0100020003020005090a0003d0010b0003c001020001020000070000",
    );
    for scale in [1u8, 2] {
        beside_the_window(driven, scale.into(), |window, painter| {
            let seen = |color: [u8; 3]| window.iter().filter(|pixel| pixel[..3].iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 2)).count();
            let side = usize::from(scale);
            assert_eq!([seen([128, 64, 32]), seen([64, 160, 255])], [30 * 20 * side * side, 20 * 12 * side * side]);
            for (at, (&[r, g, b, _], &[blue, green, red, _])) in window.iter().zip(painter).enumerate() {
                let far = r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue));
                assert!(far <= 1, "{scale}x {at}: {:?}", [r, g, b, red, green, blue]);
            }
        });
    }
}

#[test]
fn letters_have_the_place_and_the_shape_of_the_window() {
    let _guard = media::tests::exclusive();
    let words = concat!(
        "4c4f4f4d06000f000f57696e646d696c6c2c2031343a303507236666666666660d61206c6f6e6765",
        "72206c696e65072334306130666605636f6c6f720474657874067765696768740723666636303430",
        "04626f6c640473697a65072334306666383009207468696e20696c6c0968616c6620676f6e65076c",
        "656164696e67020305060703050a06000000000005030003000005011900031a1200050200030004",
        "0000050319000316120005040800049a9999999999d93f000300027d000602080005080509050908",
        "01050b0314050c12000502000300060000050d19000318160004000000000000e03f120005022c00",
        "04333333333333d33f2d0004333333333333e33f000000040200050e010003040a0003d0010b0003",
        "c0010400010203040000070000",
    );
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        beside_the_window(words, scale, |window, painter| {
            let mut drawn = 0;
            for (at, (&[r, g, b, _], &[blue, green, red, _])) in window.iter().zip(painter).enumerate() {
                drawn += usize::from(r.max(g).max(b) > 0);
                let far = r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue));
                assert!(far <= 1, "{scale}x {at}: {:?}", [r, g, b, red, green, blue]);
            }
            assert!(drawn > 1000, "{drawn}");
        });
    }
}

#[test]
fn square_boxes_stand_on_the_pixels_of_the_window() {
    let snapped = concat!(
        "4c4f4f4d04000900046f70656e072334306130666607236666363034300723666666666666066120",
        "6c696e65072332303330343007233830343066660a746f704c656164696e67000101020000000711",
        "0003110005020a00033e0b00031200110005110005030a000400000000004035400b00030e140005",
        "0415000302000300040000050519000316120005031100050600110003110005070a0003520b0003",
        "26000200030a00032a0b0003122a000201030600010a000352000000050100030603000400000000",
        "000015400a0003d0010b0003c001020005080500010204050600000700",
    );
    let scene = concat!(
        "4c4f4f4d04000a00046f70656e072334306130666607236666363034300723666666666666066120",
        "6c696e65072332303330343007233830343066660a646966666572656e63650a746f704c65616469",
        "6e670001010200000008110003110005020a00033e0b00031200110005110005030a000400000000",
        "004035400b00030e1400050415000302000300040000050519000316120005031100050600110003",
        "110005070a0003520b000326000200030a00032a0b0003122a00020103110004110005040a000342",
        "0b00030a56000508000600010a000352000000050100030603000400000000000015400a0003d001",
        "0b0003c00102000509060001020405060700000700",
    );
    let loose = concat!(
        "4c4f4f4d06000500046f70656e07233430666638300a746f704c656164696e6709706978656c536e",
        "61700101040001010200000002110004110005020a0003360b00030cfc0001000000050100030603",
        "000400000000000015400a0003d0010b0003c00102000503010001000008000200",
    );
    for (page, corners) in [(snapped, 0), (scene, 0), (loose, 4)] {
        has_the_pixels_of_the_window(page, corners);
    }
}

fn has_the_pixels_of_the_window(page: &str, spare: usize) {
    let _guard = media::tests::exclusive();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        beside_the_window(page, scale, |window, painter| {
            let (mut drawn, mut other) = (0, 0);
            for (&[r, g, b, _], &[blue, green, red, _]) in window.iter().zip(painter) {
                drawn += usize::from(r.max(g).max(b) > 0);
                let far = r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue));
                other += usize::from(far > 1);
            }
            assert!(drawn > 150 && other <= spare, "{scale}: drawn {drawn}, other {other}");
        });
    }
}

#[test]
fn moved_and_scaled_groups_have_the_pixels_of_the_window() {
    let moved = concat!(
        "4c4f4f4d04000c00046f70656e0857696e646d696c6c072366666666666607233430613066660661",
        "206c696e65072366663630343007233230333034300723343066663830076c656164696e6705736d",
        "616c6c0a746f704c656164696e67000101020000000a030003000005021900031a12000503001100",
        "04110005040a00033c0b000310130003060003000400000505190003161200050611000507001200",
        "03110005080a0003120b000312000100010100030402020300000402000509010003042c00043333",
        "3333333315402d00046666666666661240030001040300030000050a1900031a1200050300110006",
        "110005060a0003140b00031413000304140005031500030200010004010003042e00049a99999999",
        "99e93f2c00030c2d0003740206070200030200050b0a0003d0010b0003c0010205080900000700",
    );
    let nested = concat!(
        "4c4f4f4d04000f00046f70656e072334306130666607236666666666660723383034306666072366",
        "66343038300468616c660723666636303430036d69780673637265656e076c656164696e6702696e",
        "036e657207233430666638300a746f704c656164696e670001010200000012110005110005020a00",
        "033c0b000310140005031500030200110003110005040a0003520b000326000200030a00032a0b00",
        "03122a00020101110003110005050a0003520b000326000200040a00032a0b000312130003082a00",
        "02010303000300000506190003161200050300110003110005070a0003120b000312000100020100",
        "0304160004000000000000e03f02050603000300000508190003161200050300110004110005040a",
        "0003260b000312130003040001000201000304560005090208090000050200050a010003042e0004",
        "9a9999999999f13f2c00049a999999999922402d00046666666666661a4005000204070a03000300",
        "00050b1900031a12000503000300030000050c190003121200050d000600010a00031c0000000301",
        "0003022c00049a9999999999d93f2d0004cdccccccccccf43f020d0e010004010003042e0004cdcc",
        "ccccccccf43f2c00049a99999999194e402d00043333333333b33440020c0f0200030200050e0a00",
        "03d0010b0003c001020b101100000700",
    );
    for page in [moved, nested] {
        has_the_pixels_of_the_window(page, 0);
    }
}

#[test]
fn chosen_people_have_the_pixels_of_the_window() {
    let still = concat!(
        "4c4f4f4d060007000171026964057469746c6503416e6e034d6178035a6f65010202030001010500",
        "00000001250007210005002502004100060308000302050408000304050508000306050642000601",
        "0304e300020a0003c8010b0003a00100000000070000",
    );
    let moved = concat!(
        "4c4f4f4d060007000171026964057469746c6503416e6e034d617807233430613066660102020300",
        "01010500000000032500072100050025020041000602080003020504080003040505420006010304",
        "e300020a0003b4010b000378001100030a00030a0b00030a11000506000200060a0003c8010b0003",
        "a0012c00049a9999999999d93f2d0004333333333333d33f2e00049a9999999999f13f1600049a99",
        "99999999e93f020001020000070000",
    );
    for page in [still, moved] {
        has_the_pixels_of_the_window(page, 400);
    }
}

#[test]
fn a_moved_group_brings_its_words_in_from_beyond_the_page() {
    let page = concat!(
        "4c4f4f4d040007000948657920746865726507236666666666660465646765072334306130666607",
        "236666363034300a746f704c656164696e67000000000005030005000005011900031c1200050269",
        "0003ec016700031000030005000005031900031c12000504690003c40167000340001100050a0003",
        "180b00031211000505690003fc0267000368000200050a0003e0030b0003a001020005062c0003db",
        "01160004cdccccccccccec3f030001020200030a0003d0010b0003c0010200050601030400000700",
    );
    has_the_pixels_of_the_window(page, 0);
}

#[test]
fn lines_under_and_through_words_have_the_pixels_of_the_window() {
    let _guard = media::tests::exclusive();
    let bars = concat!(
        "4c4f4f4d0600100012c2a0c2a0c2a0c2a0c2a0c2a0c2a0c2a0c2a0072366666666666614c2a0c2a0",
        "c2a0c2a0c2a0c2a0c2a0c2a0c2a0c2a0072334306130666605636f6c6f720473697a650474657874",
        "09756e6465726c696e65072366663630343008c2a0c2a0c2a0c2a006737472696b65072334306666",
        "38300ac2a0c2a0c2a0c2a0c2a004c2a0c2a0076c656164696e670304050607080405060b07010700",
        "0000000005030004000005013600021900031a120005020003000500000503370002190003181200",
        "05040800049a9999999999d93f000300027d000603080005090322050a020801050c031202050d08",
        "02050e12000502000300080000050137000236000219000316160004000000000000e03f12000502",
        "2c0004333333333333d33f2d0004333333333333e33f000000040200050f010003060a0003d0010b",
        "0003c0010400010203040000070000",
    );
    for scale in [1u8, 2] {
        beside_the_window(bars, scale.into(), |window, painter| {
            let mut drawn = std::collections::HashSet::new();
            for (at, (&[r, g, b, _], &[blue, green, red, _])) in window.iter().zip(painter).enumerate() {
                if r.max(g).max(b) > 0 {
                    drawn.insert([r.cmp(&g), g.cmp(&b)]);
                }
                let far = r.abs_diff(red).max(g.abs_diff(green)).max(b.abs_diff(blue));
                assert!(far <= 1, "{scale}x {at}: {:?}", [r, g, b, red, green, blue]);
            }
            use std::cmp::Ordering::{Equal, Greater, Less};
            for line in [[Less, Less], [Greater, Greater], [Equal, Equal]] {
                assert!(drawn.contains(&line), "{scale}x {line:?} {drawn:?}");
            }
        });
    }
}

#[test]
fn words_with_a_place_of_their_own_have_the_pixels_of_words_that_stand_there() {
    let there = concat!(
        "4c4f4f4d04000900056d6f766564072346464646464602757007233630433046460f74776f206c69",
        "6e6573206f6620697407233330343035300a746f704c656164696e6708696e66696e697479000000",
        "000004030005000005011900031a120005020800030c0600030800030005000005031900031a1200",
        "05040800037806000306000300060000050519000318110005060a00036469000328670003500002",
        "0003020005070d0005080f000508030001020300000700",
    );
    let moved = concat!(
        "4c4f4f4d04000900056d6f766564072346464646464602757007233630433046460f74776f206c69",
        "6e6573206f6620697407233330343035300a746f704c656164696e6708696e66696e697479000000",
        "000004030005000005011900031a120005022c00030c2d00030800030005000005031900031a1200",
        "05042c0003782d000306000300060000050519000318110005060a0003642c0003282d0003500002",
        "0003020005070d0005080f000508030001020300000700",
    );
    let _guard = media::tests::exclusive();
    for scale in [1., 2.] {
        beside_the_window(there, scale, |_, there| {
            assert!(there.iter().filter(|pixel| pixel[1] > 0).count() > 400);
            beside_the_window(moved, scale, |_, moved| assert!(there == moved, "{scale}x"));
        });
    }
}

#[test]
fn letters_with_colors_of_their_own_have_the_pixels_of_the_window() {
    use loom_render::{runtime::Grid, software::paint_on_background};
    let hex = concat!(
        "4c4f4f4d0400050008f09f918bf09f8e8904f09f8e8906e29da4efb88f0923666630303030383000",
        "0000000004030003000005011900031e080004333333333333d33f00030003000005021900031a16",
        "0004000000000000e03f000300030000050319000400000000008034401200050400000001010003",
        "00030001020300000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let size = Size { width: 60., height: 80. };
    for scale in [1f32, 2.] {
        with_glyphs(|glyphs| {
            let surface = PageSurface { viewport: size, grid: Grid { backing: scale.into(), ..Default::default() }, ..Default::default() };
            let mut host = DesktopMeasurer::new(scale.into());
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut native = NativePage::default();
            let prepared = native.proof_scene(&snapshot).unwrap();
            let runtime = prepared.frame();
            let mut capture = Capture::open(60., 80., scale).unwrap();
            capture.render(prepared.revision(), Input::Runtime(runtime)).unwrap();
            let window = capture.expose().unwrap();
            let window = window.as_raw().as_chunks::<4>().0;
            if !window.iter().any(|&[r, g, b, _]| r.abs_diff(g).max(g.abs_diff(b)) > 60) {
                return eprintln!("no color emoji font is installed, the colors are not compared");
            }
            let commands = [Command::Layers(TableRange { start: 0, count: runtime.display.layers.len() as u32 })];
            let list = DisplayList { commands: &commands, ..Default::default() };
            let screen = Surface { width: 60., height: 80., scale, effects: true };
            let image = paint_on_background(screen, list, runtime, glyphs, &DesktopPictures, Some([0., 0., 0., 1.])).unwrap();
            let worst = window.iter().zip(image.bgra().as_chunks::<4>().0).map(|(&[r, g, b, a], drawn)| {
                [b, g, r, a].iter().zip(drawn).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
            });
            assert!(worst.max().unwrap() <= 2, "{scale}");
        });
    }
}

fn greeting() -> Vec<u8> {
    let hex = concat!(
        "4c4f4f4d040003000b48656c6c6f207468657265057469746c6500000000000403000200",
        "0005011b0003020000000118000502010003000100000501000000000201020300000700",
    );
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn empty_labels_shape_the_same_line_as_a_zero_width_space() {
    use crate::desktop::text;
    text::tests::install_bundled();
    let bytes = kept_page(concat!(
        "4c4f4f4d0900020003e2808b00000000000005030003000005000a000390010b00033000030003000005010a000390010b00",
        "0330000300047d0006000f0404000000000000e83f0a000390010b00033000030004000005010f0404000000000000e83f0a",
        "000390010b000330000000000400010203040000070000",
    ));
    let surface = PageSurface { viewport: Size { width: 80., height: 128. }, ..Default::default() };
    let mut host = DesktopMeasurer::new(1.);
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut native = NativePage::default();
    let scene = native.proof_scene(&snapshot).unwrap();
    let mut labels = Vec::new();
    for (i, layer) in snapshot.display.layers.iter().enumerate() {
        for &op in snapshot.display.ops(i) {
            let loom_render::runtime::Op::Text { frame, color, align } = op else { continue };
            let lines = scene.frame().resources.text(layer, frame, color, align).unwrap();
            let [line] = lines else { panic!() };
            labels.push((text::line_bytes(line.block, line.line), text::loom_text_line_width(line.block, line.line)));
        }
    }
    let [plain, space, spans, kerned] = labels.as_slice() else { panic!("{labels:?}") };
    assert_eq!(space, &(0.."\u{200b}".len(), 0.));
    assert_eq!(plain, space);
    assert_eq!(spans, kerned);
}

#[test]
fn a_text_is_measured_in_the_font_of_its_parent_without_its_line_limit() {
    let bytes = greeting();
    with_glyphs(|_| {
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 400., height: 100. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let layout = snapshot.layout;
        let nodes = (0..snapshot.session.instances().len()).filter_map(|i| Some((i as u32, layout.layout.tree.n(layout.element(i)?))));
        let texts: Vec<_> = nodes.filter(|(_, node)| node.kind == loom_render::Kind::Text).map(|(i, node)| (i, node.frame.width)).collect();
        let [(inside, large), (_, plain)] = texts[..] else { panic!("{texts:?}") };
        assert!(large > plain, "{texts:?}");
        let mut measured = |width| {
            let item = TextItem { text: "Hello there", line_limit: 1, instance: inside };
            host.text_lines(item, width, snapshot.session).unwrap()
        };
        assert_eq!(measured(1e6), (large, 1));
        assert_eq!(measured(plain).1, 2);
    });
}

#[test]
fn a_page_measures_text_itself_with_the_letters_of_its_layout() {
    use loom_render::text::{TextFacts, TextQuery, Value};
    let bytes = greeting();
    with_glyphs(|_| {
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 400., height: 100. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let (layout, values) = (snapshot.layout, snapshot.session.values());
        let nodes = (0..snapshot.session.instances().len()).filter_map(|i| Some(layout.layout.tree.n(layout.element(i)?)));
        let plain = nodes.filter(|node| node.kind == loom_render::Kind::Text).map(|node| node.frame).last().unwrap();
        let mut texts = snapshot.session.properties().iter().map(|p| p.value);
        let text = texts.find(|&value| matches!(value, Value::String(id) if values.string(id) == Ok("Hello there"))).unwrap();
        let ask = |name, font, max_width, line_limit| {
            let query = TextQuery { name, text, font, max_width, line_limit, values };
            host.text_queries().unwrap()(&query).unwrap()
        };
        let size = |font, width, limit| match ask("text.size", font, width, limit) {
            TextFacts::Size(size, lines) => (size, lines),
            _ => panic!(),
        };
        let ([width, height], 1) = size(Value::Null, f64::INFINITY, 0) else { panic!() };
        assert_eq!((width.ceil(), height), (plain.width, plain.height));
        assert!(size(Value::Int(20), f64::INFINITY, 0).0[0] > width);
        let ([narrower, both], 2) = size(Value::Null, width - 1., 0) else { panic!() };
        assert!(narrower < width - 1. && both == 2. * height);
        assert_eq!(size(Value::Null, width - 1., 1).1, 1);
        let TextFacts::Rows(rows) = ask("text.lines", Value::Null, width - 1., 0) else { panic!() };
        assert_eq!(rows.iter().map(|row| row.text.as_str()).collect::<Vec<_>>(), ["Hello ", "there"]);
        assert!(rows.iter().all(|row| row.ink.is_some_and(|[_, y, ink, _]| y < 0. && ink < row.width)));
        let TextFacts::Clusters(clusters) = ask("text.clusters", Value::Null, f64::INFINITY, 0) else { panic!() };
        assert_eq!(clusters.iter().map(|c| c.text.as_str()).collect::<String>(), "Hello there");
        assert!(clusters.windows(2).all(|pair| pair[0].edges[1] == pair[1].edges[0]));
        assert_eq!(clusters.last().unwrap().edges[1], width);
        let TextFacts::Clusters(clusters) = ask("text.clusters", Value::Null, width - 1., 1) else { panic!() };
        let last = clusters.last().unwrap();
        assert_eq!((last.text.as_str(), last.index), ("…", None));
        assert!(last.edges[1] < width);
        let TextFacts::Font(font) = ask("text.font", Value::Int(20), f64::INFINITY, 0) else { panic!() };
        assert!(0. < font.x_height && font.x_height < font.cap_height && font.cap_height < font.ascent && font.descent > 0.);
        let TextFacts::Font(base) = ask("text.font", Value::Null, f64::INFINITY, 0) else { panic!() };
        let line = base.ascent + base.descent;
        let TextFacts::Size(room, 2) = ask("text.containerSize", Value::Null, width - 1., 0) else { panic!() };
        let edges = clusters.iter().take("Hello ".len()).map(|cluster| cluster.edges[1]);
        assert_eq!(room, [edges.last().unwrap(), 2. * line.ceil()]);
        let query = TextQuery { name: "text.containerSize", text: Value::Null, font: Value::Null, max_width: 90., line_limit: 0, values };
        let Some(TextFacts::Size(empty, 1)) = host.text_queries().unwrap()(&query) else { panic!() };
        assert_eq!(empty, [0., line.ceil()]);
        let TextFacts::Frames(frames) = ask("text.frames", Value::Null, width - 1., 0) else { panic!() };
        let widths: Vec<_> = frames.iter().map(|frame| frame.width).collect();
        assert_eq!(widths, rows.iter().map(|row| row.width).collect::<Vec<_>>());
        assert!(frames.iter().all(|frame| frame.height == line.floor() && !frame.is_right_to_left));
        assert_eq!((frames[0].y, frames[1].y - frames[0].y), (rows[0].baseline, height));
        let theme = [("body".to_owned(), (17., "bold".to_owned()))].into();
        DesktopMeasurer::new(1.).set_text_styles(Some(&theme));
        let plain = ask("text.size", Value::Null, f64::INFINITY, 0);
        DesktopMeasurer::new(1.).set_text_styles(None);
        assert!(matches!(plain, TextFacts::Size(size, 1) if size == [width, height]));
    });
}

fn asked(check: impl Fn(&dyn Fn(&str, &str, Option<u32>, f64, i64) -> loom_render::text::TextFacts)) {
    use loom_render::text::{TextQuery, Value};
    let bytes = kept_page(concat!(
        "4c4f4f4d060012000574657874730b48656c6c6f207468657265035757570357205706780a7920616204610a0a6206f09f99",
        "822061015702780a04780d0a6205666f6e74730473697a650a7472756e636174696f6e066d6964646c6504636c6970046b65",
        "726e0872656e646572656403020c0d02100c03110c0d000201060905020503050405050506050705080509050a0b06040800",
        "031a050e0800031a050f08010308031a080202031a050e000000010300010000050200000000070000",
    ));
    with_glyphs(|_| {
        let mut host = DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], PageSurface::default(), &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let values = snapshot.session.values();
        check(&|name, text, font, max_width, line_limit| {
            let texts = TableRange { start: 0, count: 9 };
            let is_asked = |value: &Value| matches!(*value, Value::String(id) if values.string(id) == Ok(text));
            let found = values.list(texts).unwrap().iter().copied().find(is_asked);
            let text = if text == SPANS { Value::List(texts) } else { found.unwrap() };
            let font = font.map_or(Value::Null, Value::Record);
            host.text_queries().unwrap()(&TextQuery { name, text, font, max_width, line_limit, values }).unwrap()
        });
    });
}

fn asked_sizes(check: impl Fn(&dyn Fn(&str, &str, Option<u32>, f64, i64) -> (f64, i64))) {
    use loom_render::text::TextFacts;
    asked(|ask| {
        check(&|name, text, font, width, limit| match ask(name, text, font, width, limit) {
            TextFacts::Size([width, _], rows) => (width, rows),
            TextFacts::Clusters(clusters) => (clusters.last().unwrap().edges[1], clusters.len() as i64),
            TextFacts::Rows(rows) => (rows.iter().map(|row| row.width).sum(), rows.len() as i64),
            _ => panic!("{name}"),
        });
    });
}

const WIDE: f64 = f64::INFINITY;
const SPANS: &str = "spans";

fn text_sizes(hex: &str) -> Vec<[f64; 2]> {
    let bytes = kept_page(hex);
    let mut sizes = Vec::new();
    with_glyphs(|_| {
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 400., height: 2000. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let nodes = &page.snapshot().unwrap().layout.layout.tree.nodes;
        let texts = nodes.iter().filter(|node| node.kind == loom_render::Kind::Text);
        sizes = texts.map(|node| [node.frame.width, node.frame.height]).collect();
    });
    sizes
}

#[test]
fn a_text_that_shows_nothing_has_a_line_without_width() {
    let sizes = text_sizes(concat!(
        "4c4f4f4d0400160003e385a403e2808b03e281a003efbbbf03e2808e06e2808be2808b06e385a4e385a40561e2808b620261",
        "6206efbbbf416e6e03416e6e09ed959ce385a4eab5ad06ed959ceab5ad12f09f91a8e2808df09f91a9e2808df09f91a706e2",
        "9da4efb88f0731efb88fe283a309e18480e185a1e186a806e1859fe185a106e18480e185a00365cc81076c656164696e6700",
        "0000000015030002000005011900032800030002000005021900032800030002000005031900032800030002000005041900",
        "0328000300020000050519000328000300020000050619000328000300020000050719000328000300020000050819000328",
        "000300020000050919000328000300020000050a19000328000300020000050b19000328000300020000050c190003280003",
        "00020000050d19000328000300020000050e19000328000300020000050f1900032800030002000005101900032800030002",
        "0000051119000328000300020000051219000328000300020000051319000328000300020000051419000328000000010200",
        "051514000102030405060708090a0b0c0d0e0f101112131400000700",
    ));
    let (hidden, shown) = sizes.split_at(7);
    assert!(hidden.iter().all(|size| size[0] == 0. && size[1] == shown[1][1]), "{hidden:?}");
    for (text, same) in [(0, 1), (2, 3), (4, 5)] {
        assert_eq!(shown[text], shown[same]);
    }
    assert_eq!(shown.len(), 13);
    assert!(shown.iter().all(|size| size[0] > 0.), "{shown:?}");
}

#[test]
fn a_letter_wider_than_its_row_is_measured_whole() {
    asked_sizes(|size| {
        let (letter, _) = size("text.size", "W", None, WIDE, 0);
        assert_eq!(size("text.size", "WWW", None, letter * 0.6, 0), (letter, 3));
        assert_eq!(size("text.measure", "WWW", None, letter * 0.6, 0), (letter, 3));
    });
}

#[test]
fn the_space_after_a_letter_wider_than_its_row_takes_no_row() {
    asked_sizes(|size| {
        let rows = |name, text| size(name, text, None, 1., 0).1;
        assert_eq!(["W W", "🙂 a", "a\n\nb"].map(|text| rows("text.size", text)), [2, 3, 2]);
        assert_eq!(["W W", "🙂 a", "a\n\nb"].map(|text| rows("text.lines", text)), [2, 3, 2]);
        assert_eq!(["W W", "🙂 a", "a\n\nb"].map(|text| rows("text.containerSize", text)), [2, 2, 3]);
        assert_eq!([1., WIDE].map(|width| size("text.containerSize", "x\n", None, width, 0).1), [2, 2]);
    });
}

#[test]
fn spaces_before_a_character_that_shows_nothing_have_no_width() {
    let bytes = kept_page(concat!(
        "4c4f4f4d0400070001200420e385a40420e2808b052020efbbbf0720e281a0e2808e076c656164696e670000000000060300",
        "0200000501190003280003000200000502190003280003000200000503190003280003000200000504190003280003000200",
        "0005051900032800000001020005060500010203040500000700",
    ));
    with_glyphs(|_| {
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 400., height: 400. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let nodes = &page.snapshot().unwrap().layout.layout.tree.nodes;
        let texts = nodes.iter().filter(|node| node.kind == loom_render::Kind::Text);
        let sizes: Vec<_> = texts.map(|node| [node.frame.width, node.frame.height]).collect();
        assert!(sizes[0][1] > 0.);
        assert_eq!(sizes, [[0., sizes[0][1]]; 5]);
    });
}

#[test]
fn an_ellipsis_without_room_is_measured_whole() {
    asked_sizes(|size| {
        let (letter, _) = size("text.size", "W", None, WIDE, 0);
        let (ellipsis, 1) = size("text.clusters", "WWW", None, letter * 0.6, 1) else { panic!() };
        assert!(ellipsis < letter);
        for text in ["WWW", "W"] {
            assert_eq!(size("text.size", text, None, letter * 0.6, 1), (ellipsis, 1), "{text}");
        }
        assert_eq!(size("text.size", "WWW", Some(2), letter * 0.6, 1), (ellipsis + 4., 1));
    });
}

#[test]
fn a_measured_last_row_goes_on_after_a_line_break() {
    asked_sizes(|size| {
        let (both, 2) = size("text.lines", "x\ny ab", None, WIDE, 0) else { panic!() };
        let (width, rows) = size("text.size", "x\ny ab", None, WIDE, 1);
        assert!((width - both).abs() < 0.01 && rows == 1, "{width} {both}");
        assert_eq!(size("text.clusters", "x\ny ab", None, WIDE, 1).1, 2);
        assert_eq!(size("text.size", "x\ny ab", None, width, 1), (width, 1));
        for (text, units) in [("x\ny ab", 6.), ("x\r\nb", 4.)] {
            let (plain, _) = size("text.size", text, None, WIDE, 1);
            let (kerned, _) = size("text.size", text, Some(2), WIDE, 1);
            assert!((kerned - plain - 4. * units).abs() < 0.01, "{text:?} {kerned} {plain}");
        }
    });
}

#[test]
fn only_a_drawn_text_gets_a_line_limit_from_its_truncation() {
    asked_sizes(|size| {
        let (whole, _) = size("text.size", "Hello there", None, WIDE, 0);
        let room = whole - 1.;
        let plain = size("text.size", "Hello there", None, room, 0);
        assert_eq!(plain.1, 2);
        assert_eq!(size("text.size", "Hello there", Some(0), room, 0), plain);
        assert_eq!(size("text.size", "Hello there", Some(3), room, 0), plain);
        assert!(size("text.measure", SPANS, Some(0), room, 0).1 > 1);
        assert_eq!(size("text.measure", SPANS, Some(3), room, 0).1, 1);
        assert_eq!(size("text.measure", "Hello there", Some(3), room, 0).1, 2);
        assert_eq!(size("text.size", "Hello there", Some(1), room, 1), size("text.size", "Hello there", None, room, 1));
    });
}

#[test]
fn frames_of_a_page_text_tell_lines_that_read_from_right_to_left() {
    use loom_render::text::{TextFacts, TextQuery, Value};
    let cases = [
        ("Hello there", vec![false], vec![false]),
        ("ab שלום", vec![false], vec![true]),
        ("שלום ab", vec![false], vec![true]),
        ("שלום\nab", vec![true, false], vec![true]),
        ("שלום\n\na", vec![true, false, false], vec![true]),
        ("של ab\n123", vec![true, false], vec![true]),
    ];
    for (words, starts, first) in cases {
        let mut bytes = greeting();
        let place = bytes.windows(11).position(|part| part == b"Hello there").unwrap();
        bytes[place..place + 11].copy_from_slice(words.as_bytes());
        with_glyphs(|_| {
            let mut host = DesktopMeasurer::new(1.);
            let surface = PageSurface { viewport: Size { width: 400., height: 100. }, ..Default::default() };
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let snapshot = page.snapshot().unwrap();
            let values = snapshot.session.values();
            let mut texts = snapshot.session.properties().iter().map(|p| p.value);
            let text = texts.find(|&value| matches!(value, Value::String(id) if values.string(id) == Ok(words))).unwrap();
            let reads = |line_limit| {
                let query = TextQuery { name: "text.frames", text, font: Value::Null, max_width: f64::INFINITY, line_limit, values };
                let Some(TextFacts::Frames(frames)) = host.text_queries().unwrap()(&query) else { panic!() };
                frames.iter().map(|frame| frame.is_right_to_left).collect::<Vec<_>>()
            };
            assert_eq!((reads(0), reads(1), reads(9)), (starts.clone(), first, starts), "{words:?}");
        });
    }
}

#[test]
fn measured_page_text_reaches_the_window_and_its_retained_scene() {
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(320., 160., 1.).unwrap();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 320.,
            height: 160.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(
        include_bytes!("../../Tests/Fixtures/format/format.v9.loomb"),
        Trust::App,
        &[],
        &[],
        surface,
        &mut host,
    )
    .unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut resources = PageResources::default();
    let mut painted = Vec::new();
    let mut widths = Vec::new();
    resources
        .text
        .prepare(&snapshot, |request, output| {
            let block = host.blocks.get(&request.instance).ok_or(Error::Resource)?;
            let measured = block.layout(
                &mut widths,
                request.inner.width,
                grid(),
                indent(request.inner.width),
                false,
            )?;
            measured.paint(&request, |_| None, output)?;
            painted.push(request.text);
            Ok(())
        })
        .unwrap();
    assert_eq!(painted, ["$3", "B, A", "many", "show", "Clear"]);
    let scene = resources.scene(&snapshot, Prepared::default());
    let shot = capture
        .render(scene.revision(), scene.frame())
        .unwrap()
        .unwrap();
    assert!(
        shot.pixels()
            .filter(|p| p[0] > 128 && p[1] > 128 && p[2] > 128)
            .count()
            > 30
    );
    let measures = host.measures;
    let idle = page.step(&[], &[], surface, &mut host).unwrap();
    assert_eq!(host.measures, measures);
    assert!(
        !resources
            .text
            .prepare(&idle, |_, _| panic!("idle shaping"))
            .unwrap()
    );
    let next = resources.scene(&idle, Prepared::default());
    assert!(
        capture
            .render(next.revision(), next.frame())
            .unwrap()
            .is_none()
    );
    assert!(capture.expose().unwrap() == shot);
}

#[test]
fn what_moves_inside_a_leaving_row_keeps_moving() {
    assert_eq!(leaving(0, false), [[[20, 0, 30, 10], [0, 30, 40, 50]], [[40, 0, 50, 10], [0, 30, 60, 50]]]);
}

#[test]
fn a_leaving_row_that_moves_itself_is_moved_once() {
    assert_eq!(leaving(10, false), [[[20, 0, 30, 10], [0, 30, 40, 50]], [[45, 0, 55, 10], [5, 30, 65, 50]]]);
}

#[test]
fn a_leaving_shape_that_moves_and_grows_is_moved_once() {
    let none = [100, 60, 0, 0];
    assert_eq!(leaving(20, true), [[none, [0, 0, 20, 20]], [none, [10, 0, 50, 20]]]);
}

fn leaving(shift: i64, alone: bool) -> [[[usize; 4]; 2]; 2] {
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 60., 1.).unwrap();
    let mut resources = PageResources::default();
    let mut boxes = Vec::new();
    leaving_row(shift, alone, |snapshot| {
        resources.text.prepare(snapshot, |_, _| Ok(())).unwrap();
        let scene = resources.scene(snapshot, Prepared::default());
        let Some(shot) = capture.render(scene.revision(), scene.frame()).unwrap() else { return };
        let pixels: Vec<_> = shot.pixels().map(|p| [p[0], p[1], p[2]].map(i32::from)).collect();
        let area = |ink: usize| {
            let found = pixels.iter().enumerate().filter(|(_, p)| p[ink] > p[2 - ink] + 50).map(|(at, _)| [at % 100, at / 100]);
            found.fold([100, 60, 0, 0], |[x, y, r, b], [px, py]| [x.min(px), y.min(py), r.max(px + 1), b.max(py + 1)])
        };
        boxes.push([area(2), area(0)]);
    });
    [boxes[0], boxes[boxes.len() - 1]]
}

pub(in super::super) fn leaving_row(shift: i64, alone: bool, mut show: impl FnMut(&loom_render::runtime::Snapshot<'_, '_>)) {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    let hex = include_str!("tests/fixtures/leaving-row.txt").trim_end();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
    let mut host = NativeHost::default();
    let mut surface = PageSurface { viewport: Size { width: 100., height: 60. }, ..Default::default() };
    let state = [(SlotId(2), StateInput::Int(shift)), (SlotId(3), StateInput::Bool(alone))];
    let mut page = Page::open_bytes(&bytes, Trust::App, &state, &[], surface, &mut host).unwrap();
    for (now, event) in [(0., None), (1., Some((0, true))), (1., Some((1, false))), (1.5, None)] {
        surface.now = now;
        let events: Vec<_> = event.map(|(slot, value)| PageEvent::Set(SlotId(slot), StateInput::Bool(value))).into_iter().collect();
        show(&page.step(&events, &[], surface, &mut host).unwrap());
    }
}

#[test]
#[ignore = "reads the chatlist.pane binary from the shared runtime proof"]
fn recorded_chatlist_pane_positions_and_clips_the_hosted_rows() {
    use loom_render::{
        bindings::PageScene,
        page_paint::PagePaint,
        runtime::{PageEvent, SlotId, StateInput},
    };
    let _guard = media::tests::exclusive();
    let bytes = std::fs::read(std::env::var_os("LOOM_CHATLIST_PANE").unwrap()).unwrap();
    let mut host = NativeHost::default();
    let view = Size {
        width: 350.,
        height: 660.,
    };
    let surface = PageSurface {
        viewport: view,
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let doc = snapshot.session.document();
    let slot = |name| {
        SlotId(
            doc.slots
                .iter()
                .position(|s| doc.constants.string(s.name) == Some(name))
                .unwrap() as u32,
        )
    };
    let contacts = slot("contacts");
    let events = [
        PageEvent::Set(slot("width"), StateInput::Int(350)),
        PageEvent::Set(slot("height"), StateInput::Int(660)),
        PageEvent::Set(slot("list"), StateInput::Text("rows")),
        PageEvent::Set(slot("listTop"), StateInput::Int(90)),
        PageEvent::Set(slot("header"), StateInput::Bool(true)),
    ];
    let mut capture = Capture::open(350., 660., 1.).unwrap();
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 350.,
        height: 660.,
    };
    let mut child = Display::default();
    child.layers.push(DisplayLayer {
        element: 0,
        instance: 0,
        frame,
        clip: frame,
        ops: 0,
        opacity: 1.,
    });
    child.ops.push(Op::Fill {
        frame,
        color: [0., 1., 0., 1.],
        radius: 0.,
        ellipse: false,
    });
    child.ops.push(Op::Fill {
        frame: Frame {
            height: 100.,
            ..frame
        },
        color: [1., 0., 0., 1.],
        radius: 0.,
        ellipse: false,
    });
    let rows = RuntimeFrame {
        display: &child,
        resources: &(),
    };
    let mut views = Vec::new();
    let mut clock = loom_render::bindings::HostedRevisions::default();
    let mut recolored = Display::default();
    recolored.layers.extend_from_slice(&child.layers);
    recolored.ops.push(Op::Fill {
        frame,
        color: [0., 0., 1., 1.],
        radius: 0.,
        ellipse: false,
    });
    for step in [
        &events[..],
        &[PageEvent::Set(contacts, StateInput::Bool(true))][..],
    ] {
        let snapshot = page.step(step, &[], surface, &mut host).unwrap();
        let mut slots = Vec::new();
        PagePaint::new(snapshot.session)
            .hosted_pages(snapshot.display, &mut views, |layer, slot| {
                slots.push((slot.source.to_string(), layer.frame, layer.clip));
                Ok((slot.source == "rows").then_some(rows))
            })
            .unwrap();
        assert!(slots.iter().any(|(name, ..)| name == "header"), "{slots:?}");
        let (_, position, clip) = slots.iter().find(|(name, ..)| name == "rows").unwrap();
        assert_eq!(views.len(), 1);
        let stamp = Revision {
            session: 7,
            display: 1,
            resources: 0,
        };
        let id = views[0].instance;
        let scene = PageScene::new(
            &snapshot,
            Prepared {
                hosted: &views,
                ..Default::default()
            },
        )
        .track_children(&mut clock, &[(id, stamp)])
        .unwrap();
        let shot = capture
            .render(scene.revision(), scene.frame())
            .unwrap()
            .unwrap();
        let x = 175;
        let expected = |y: f64| {
            if y < position.y
                || y < clip.y
                || y >= clip.y + clip.height
                || y >= position.y + position.height
            {
                [0, 0, 0, 255]
            } else if y < position.y + 100. {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            }
        };
        for y in 0..660 {
            assert_eq!(
                shot.get_pixel(x, y).0,
                expected(y as f64 + 0.5),
                "row {y}, {slots:?}"
            );
        }
        assert!(shot.pixels().any(|p| p.0 == [0, 255, 0, 255]));
        assert!(
            capture
                .render(scene.revision(), scene.frame())
                .unwrap()
                .is_none()
        );
        assert!(capture.expose().unwrap() == shot);
        views[0].page = RuntimeFrame {
            display: &recolored,
            resources: &(),
        };
        let updated = PageScene::new(
            &snapshot,
            Prepared {
                hosted: &views,
                ..Default::default()
            },
        )
        .track_children(
            &mut clock,
            &[(
                id,
                Revision {
                    display: 2,
                    ..stamp
                },
            )],
        )
        .unwrap();
        let next = capture
            .render(updated.revision(), updated.frame())
            .unwrap()
            .unwrap();
        assert_ne!(next.get_pixel(175, 300), shot.get_pixel(175, 300));
        assert_eq!(next.get_pixel(175, 300).0, [0, 0, 255, 255]);
        assert!(
            capture
                .render(updated.revision(), updated.frame())
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn released_page_handle_refuses_before_preparing_window_resources() {
    assert!(matches!(
        with_page_scene(
            0,
            &mut Default::default(),
            |_| panic!("missing handle was prepared"),
            |_| Ok(())
        ),
        Err(Error::Resource)
    ));
}

#[test]
fn entering_child_keeps_fading_in_as_its_parent_leaves() {
    use loom_render::runtime::PageEvent;

    let hex = concat!(
        "4c4f4f4d040008000573686f776e0723666630303030072366666666666611666164652f302e327c",
        "666164652f302e321c6e6f6e657c736872696e6b40302e30312f302e322f656173654f7574047368",
        "6f770468696465000101010003010100010002010001020100000101000002071100030a0003500b",
        "00035012000502001100030a0003280b00032812000503000200030a0003280b0003283300050401",
        "010200030a0003500b0003503300050502000213000001030f000126010001040200000105060206",
        "0000070001000700",
    );
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 96.,
            height: 96.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface {
        width: 96.,
        height: 96.,
        scale: 1.,
        effects: true,
    };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        presenter
            .scene
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Quad(_, _, Fill::Solid(color), ..) if color.l == 1. => {
                    Some((color.a * 255.).round() as u8)
                }
                _ => None,
            })
    };
    assert_eq!(draw(page.snapshot().unwrap()), None);
    let show = PageEvent::Handler("show", &[]);
    assert_eq!(draw(page.step(&[show], &[], surface, &mut host).unwrap()), None);
    let hide = PageEvent::Handler("hide", &[]);
    assert_eq!(draw(page.step(&[hide], &[], surface, &mut host).unwrap()), None);
    let tick = PageSurface {
        now: 1. / 60.,
        ..surface
    };
    assert_eq!(draw(page.step(&[], &[], tick, &mut host).unwrap()), Some(3));
}

#[test]
fn a_child_keeps_scaling_as_its_parent_leaves() {
    use loom_render::runtime::PageEvent;

    let centered = concat!(
        "4c4f4f4d06000d000573686f776e0723666630303030072366666666666605637572766508647572",
        "6174696f6e057363616c650573696e63650574696d6573066c696e6561720b6e6f6e657c66616465",
        "2f310473686f77046869646501050405060708000101010003010100010002010001020100000101",
        "000002061100030a0003500b00035012000502001200050a0003280b000328120005034800080005",
        "09030206020302030403000602030003023300050a000200030a0003500b0003503300050a020001",
        "13000001020f00012601000103020000010405020b00000c000100070000",
    );
    let corner = concat!(
        "4c4f4f4d06000e000573686f776e072366663030303007236666666666660a746f704c656164696e",
        "67056375727665086475726174696f6e057363616c650573696e63650574696d6573066c696e6561",
        "720b6e6f6e657c666164652f310473686f7704686964650105050607080900010101000301010001",
        "0002010001020100000101000002061100030a0003500b00035012000502001200060a0003280b00",
        "0328120005035500050448000800050a030206020302030403000602030003023300050b00020003",
        "0a0003500b0003503300050b02000113000001020f00012601000103020000010405020c00000d00",
        "0100070000",
    );
    for (hex, offset) in [(centered, -2.5), (corner, 0.)] {
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let _guard = media::tests::exclusive();
        let mut host = NativeHost::default();
        let surface = PageSurface {
            viewport: Size {
                width: 96.,
                height: 96.,
            },
            ..Default::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let screen = Surface {
            width: 96.,
            height: 96.,
            scale: 1.,
            effects: true,
        };
        let resources = PageResources::default();
        let mut presenter = Presenter::default();
        let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
            let scene = resources.scene(&snapshot, Prepared::default());
            presenter
                .update(screen, scene.revision(), scene.frame())
                .unwrap();
            presenter
                .scene
                .as_ref()
                .unwrap()
                .items()
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::Quad(bounds, _, Fill::Solid(color), ..) if color.l == 1. => {
                        Some((f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width)))
                    }
                    _ => None,
                })
        };
        assert_eq!(draw(page.snapshot().unwrap()), None);
        let show = PageEvent::Handler("show", &[]);
        let (x, y, width) = draw(page.step(&[show], &[], surface, &mut host).unwrap()).unwrap();
        assert_eq!(width, 20.);
        let hide = PageEvent::Handler("hide", &[]);
        assert_eq!(draw(page.step(&[hide], &[], surface, &mut host).unwrap()), Some((x, y, width)));
        let tick = PageSurface {
            now: 0.25,
            ..surface
        };
        assert_eq!(draw(page.step(&[], &[], tick, &mut host).unwrap()), Some((x + offset, y + offset, 25.)));
    }
}

const BOX: &str = concat!(
    "4c4f4f4d040007000473686f77072330303030303007236666666666661c736f667447726f774030",
    "2e30312f302e347c736f6674536872696e6b0a746f704c656164696e670468696465000101010003",
    "01010001000201000102010000010100000205110003110005020a0003c0010b0003c00100110004",
    "110005030a0003500b000328330005040013000001010f00012601000102020003020005050a0003",
    "c0010b0003c0010200030402010000060001000700",
);

fn boxes_drawn(hex: &str, steps: &[(f64, Option<&str>)]) -> Vec<Vec<(i32, i32)>> {
    let widths = |drawn: Vec<([f32; 4], i32)>| drawn.into_iter().map(|([left, _, right, _], alpha)| ((right - left).round() as i32, alpha)).collect();
    edges_drawn(hex, steps).into_iter().map(widths).collect()
}

fn edges_drawn(hex: &str, steps: &[(f64, Option<&str>)]) -> Vec<Vec<([f32; 4], i32)>> {
    use loom_render::runtime::PageEvent;

    let edges = |b: &gpui::Bounds<gpui::Pixels>| [b.left(), b.top(), b.right(), b.bottom()].map(f32::from);
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 160.,
            height: 96.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface {
        width: 160.,
        height: 96.,
        scale: 1.,
        effects: true,
    };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        presenter
            .scene
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Quad(bounds, _, Fill::Solid(color), ..) if color.l == 1. => Some((
                    edges(bounds),
                    (color.a * 255.).round() as i32,
                )),
                Shape::Path(outline, Fill::Solid(color)) => Some((
                    edges(&outline.bounds),
                    (color.a * 255.).round() as i32,
                )),
                Shape::Turned(turned) => Some((
                    edges(&turned.bounds()),
                    (turned.opacity * 255.).round() as i32,
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut boxes = vec![draw(page.snapshot().unwrap())];
    for &(now, handler) in steps {
        let events: Vec<_> = handler.iter().map(|name| PageEvent::Handler(name, &[])).collect();
        let surface = PageSurface { now, ..surface };
        boxes.push(draw(page.step(&events, &[], surface, &mut host).unwrap()));
    }
    boxes
}

#[test]
fn an_element_removed_before_its_second_frame_still_leaves() {
    let boxes = boxes_drawn(BOX, &[(0., Some("show")), (5., Some("hide")), (5.05, None), (6., None)]);
    let [before, shown, hidden, leaving, gone] = &boxes[..] else { panic!("five frames") };
    assert!(before.is_empty() && shown.is_empty() && gone.is_empty(), "{boxes:?}");
    assert_eq!(hidden[..], [(40, 255)]);
    assert!(matches!(leaving[..], [(width, alpha)] if width < 40 && alpha < 255), "{boxes:?}");
}

#[test]
fn an_element_removed_while_it_enters_leaves_from_where_it_is() {
    let exit = [(0.09, Some("hide")), (0.11, None), (0.14, None), (0.24, None)];
    let swift = [(24, 160), (22, 135), (15, 100), (5, 15)];
    for entered in [&[0.03, 0.06, 0.09][..], &[0.03]] {
        let steps: Vec<_> = entered.iter().map(|&now| (now, None)).collect();
        let boxes = boxes_drawn(BOX, &[&[(0., Some("show"))][..], &steps, &exit].concat());
        for (drawn, (width, alpha)) in boxes[steps.len() + 2..].iter().zip(swift) {
            let [(w, a)] = drawn[..] else { panic!("one box in each frame: {boxes:?}") };
            assert!((w - width).abs() <= 1 && (a - alpha).abs() <= 1, "{boxes:?}");
        }
    }
}

#[test]
fn an_element_with_a_path_shrinks_as_it_leaves() {
    let hex = concat!(
        "4c4f4f4d040008000473686f7707233030303030300d4d30203048343056323048305a0723666666",
        "6666661c736f667447726f7740302e30312f302e347c736f6674536872696e6b0a746f704c656164",
        "696e6704686964650001010100030101000100020100010201000001010000020511000311000502",
        "0a0003c0010b0003c0010011000550000503120005040a0003500b00032833000505001300000101",
        "0f00012601000102020003020005060a0003c0010b0003c0010200030402010000070001000700",
    );
    let boxes = boxes_drawn(hex, &[(0., Some("show")), (5., None), (5., Some("hide")), (5.02, None), (5.05, None)]);
    for (drawn, (width, alpha)) in boxes[2..].iter().zip([(40, 255), (40, 255), (36, 214), (24, 159)]) {
        let [(w, a)] = drawn[..] else { panic!("one path in each frame: {boxes:?}") };
        assert!((w - width).abs() <= 2 && (a - alpha).abs() <= 1, "{boxes:?}");
    }
}

#[test]
fn a_glass_that_clips_itself_is_not_merged_with_its_group() {
    use loom_render::runtime::PageEvent;

    let hex = concat!(
        "4c4f4f4d0600070005617061727405676c617373086d6174657269616c0672616469757304636c697003637574010203",
        "040001010100020400050200031401000c030304050100020101000001031100030a00033c0b00033c57010000110003",
        "0a00033c0b00033c5700080005020314000100020100030cc7000318020001020106000000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface { viewport: Size { width: 96., height: 96. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface { width: 96., height: 96., scale: 1., effects: true };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut lenses = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let items = presenter.scene.as_ref().unwrap().items();
        items.iter().filter(|item| matches!(item.shape, Shape::Glass(_))).count()
    };
    assert_eq!(lenses(page.snapshot().unwrap()), 1);
    let cut = PageEvent::Handler("cut", &[]);
    assert_eq!(lenses(page.step(&[cut], &[], surface, &mut host).unwrap()), 2);
}

fn lenses_drawn(hex: &str, [width, height]: [f64; 2], steps: &[(bool, f64)]) -> Vec<usize> {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let mut surface = PageSurface { viewport: Size { width, height }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface { width: width as f32, height: height as f32, scale: 1., effects: true };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    steps.iter().map(|&(is_shown, now)| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let items = presenter.scene.as_ref().unwrap().items();
        items.iter().filter(|item| matches!(item.shape, Shape::Glass(_))).count()
    }).collect()
}

#[test]
fn a_glass_that_left_the_window_is_not_drawn() {
    let hex = concat!(
        "4c4f4f4d060008000573686f776e086d6174657269616c0672616469757305676c61737308696e66696e69747929736c696465",
        "426f74746f6d2f312f6c696e6561727c736c696465426f74746f6d2f312f6c696e6561720a746f704c656164696e6701020203",
        "0001010200010101000006050000001100030a0003500b000328570008000504031400000004010003000d0005050f00050533",
        "00050602000113000001020f00012601000103020003020005070d0005050f0005050104050000070000",
    );
    assert_eq!(lenses_drawn(hex, [96.; 2], &[(true, 1.), (false, 2.), (false, 2.1), (false, 2.9)]), [1, 1, 1, 0]);
}

#[test]
fn glass_panels_that_flow_together_leave_as_one() {
    let plain = concat!(
        "4c4f4f4d060007000573686f776e086d6174657269616c0672616469757305676c6173730e7c666164652f312f6c696e656172",
        "02676f0102020300010102000201010002010005000101000001060200030a0003580b00038001570008000504032c00020003",
        "0a0003580b00038001570008000504032c000100030100030cc70003303300050502000113000001020f000126010001030200",
        "020a000380040b000380020104050106000000070000",
    );
    let in_a_round_card = concat!(
        "4c4f4f4d060008000573686f776e086d6174657269616c0672616469757305676c61737307233333363639390e7c666164652f",
        "312f6c696e65617202676f0102020300010102000201010002010005000101000001070200030a00037a0b0003800157000800",
        "0504032c000200030a00037a0b00038001570008000504032c000100020100030cc70003300200010200060a000380020b0003",
        "800111000505130003282a000233000506010213000001030f000126010001040200020a000380040b00038002010506010700",
        "0000070000",
    );
    let steps = [(true, 1.), (false, 2.), (false, 2.1), (false, 2.9), (false, 3.1)];
    for hex in [plain, in_a_round_card] {
        assert_eq!(lenses_drawn(hex, [256., 128.], &steps), [1, 1, 1, 1, 0]);
    }
}

#[test]
fn glass_panels_that_flow_together_are_there_while_they_arrive() {
    let hex = concat!(
        "4c4f4f4d060007000573686f776e086d6174657269616c0672616469757305676c6173731b666164652f312f6c696e6561727c",
        "666164652f312f6c696e65617202676f0102020300010102000201010002010005000101000001060200030a0003580b000380",
        "01570008000504032c000200030a0003580b00038001570008000504032c000100030100030cc7000330330005050200011300",
        "0001020f000126010001030200020a000380040b000380020104050106000000070000",
    );
    let steps = [(false, 1.), (false, 3.), (true, 4.), (true, 4.1), (true, 4.9), (true, 5.1)];
    assert_eq!(lenses_drawn(hex, [256., 128.], &steps)[1..], [0, 0, 1, 1, 1]);
}

#[test]
fn a_picture_plays_from_its_first_look_and_rests_after_its_last_frame() {
    use crate::desktop::media::{loom_image_duration, loom_image_open, loom_image_state, tests::fixture};

    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(fixture("sample.gif"));
    let image = loom_image_open(path.as_ref());
    media::tests::wait_until(|| loom_image_state(image) == 1);
    let length = loom_image_duration(image);
    let mut players = resources::MediaPlayers::default();
    let mut look = |name: &str, now: f64, active: bool| {
        players.begin(now, active, [7].into_iter());
        let time = players.time(7, 0, name, image, false);
        (time, players.moves(), players.waits(active))
    };
    let (first, moves, waits) = look("gif:a:once", 40., true);
    assert!(first < length / 2. && moves && !waits);
    let (last, moves, waits) = look("gif:a:once", 40. + 2. * length, true);
    assert!(last > first && last < length && !moves && waits);
    assert_eq!(look("gif:b", 90., true).0, first);
    assert!(!look("gif:b", 99., false).1);
    assert_eq!(look("gif:a:last", 99., true), (last, false, true));
    assert!(!players.waits(false));
}

#[test]
fn a_hidden_group_asks_for_its_picture_only_when_its_keyframes_reveal_it() {
    use loom_render::runtime::PageEvent;
    let _guard = media::tests::exclusive();
    let hex = concat!(
        "4c4f4f4d060008000473686f7706696e73696465086475726174696f6e076f706163697479077c66",
        "6164652f310468696465137374727563747572616c416e696d6174696f6e02020304010700010102",
        "00020101000100010101000001051700031d0005020a0003140b0003140002000248000800030206",
        "020300030233000505010013000001010f000126010001020200020a000380010b00038001010304",
        "01060000000801030000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    for leaves in [false, true] {
        let mut host = NativeHost::default();
        let surface = PageSurface { viewport: Size { width: 64., height: 64. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut requests = |now, events: &[PageEvent<'_>]| {
            let snapshot = page.step(events, &[], PageSurface { now, ..surface }, &mut host).unwrap();
            let mut names = Vec::new();
            native.proof_scene_with_slots(&snapshot, |name| {
                names.push(name.to_owned());
                Ok(())
            }).unwrap();
            names
        };
        assert!(requests(0., &[]).is_empty());
        if leaves {
            assert!(requests(0., &[PageEvent::Handler("hide", &[])]).is_empty());
        }
        assert_eq!(requests(0.25, &[]), ["inside"]);
        if leaves {
            assert!(requests(1.25, &[]).is_empty());
        }
    }
}

#[test]
fn a_picture_fades_out_inside_a_stretched_stack() {
    use loom_render::runtime::PageEvent;
    use media::named_pictures::{HostPicture, loom_host_page_image_source};

    thread_local! { static PICTURE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    extern "C" fn supply(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        HostPicture { id: PICTURE.get(), width: 16., height: 12., ..Default::default() }
    }
    let hex = concat!(
        "4c4f4f4d040006000573686f776e07233030303066660770686f746f3a320e7c666164652f312f6c696e65617204686964650001",
        "01020002010100010001010100000105110003110005020a0003400b000338000400041d0005030a0003200b0003183300050400",
        "13000001010f00012601000102020002920004000000000000f43f930003020200030401050000000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let red = resources::DecodedPicture::rgba(4, 3, &[255, 0, 0, 255].repeat(12)).unwrap();
    PICTURE.set(red.handle().unwrap());
    for scale in [1., 2.] {
        let mut capture = Capture::open(40., 28., scale).unwrap();
        let mut host = NativeHost::default();
        let mut native = NativePage::default();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 28. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut colors = |now, events: &[PageEvent<'_>]| {
            surface.now = now;
            let snapshot = page.step(events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene_with_slots(&snapshot, |_| Ok(())).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let frame = capture.expose().unwrap();
            [8., 11., 20., 28., 31.].map(|x| frame.get_pixel((x * scale) as u32, (14. * scale) as u32).0)
        };
        loom_host_page_image_source(Some(supply));
        let before = colors(1., &[]);
        let start = colors(2., &[PageEvent::Handler("hide", &[])]);
        let middle = colors(2.5, &[]);
        let end = colors(3.1, &[]);
        loom_host_page_image_source(None);
        let (blue, red) = ([0, 0, 255, 255], [255, 0, 0, 255]);
        assert_eq!(before, [blue, red, red, red, blue]);
        assert_eq!(start, before);
        assert_eq!(middle, [blue, middle[2], middle[2], middle[2], blue]);
        assert!(middle[2][0] > 0 && middle[2][2] > 0);
        assert_eq!(end, [blue; 5]);
    }
}

#[test]
fn a_picture_that_leaves_stays_under_what_was_above_it() {
    use loom_render::runtime::PageEvent;
    use media::named_pictures::{HostPicture, loom_host_page_media_source};
    thread_local! { static CAT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    extern "C" fn cat(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        HostPicture { id: CAT.get(), width: 2., height: 2., ..Default::default() }
    }
    let _guard = media::tests::exclusive();
    let hex = include_str!("../runtime/tests/fixtures/leaving-picture.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let decoded = resources::DecodedPicture::rgba(2, 2, &[255; 16]).unwrap();
    CAT.set(decoded.handle().unwrap());
    loom_host_page_media_source(Some(cat));
    let mut host = NativeHost::default();
    let surface = PageSurface { viewport: Size { width: 64., height: 64. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let (mut native, mut presenter) = (NativePage::default(), Presenter::default());
    let mut missing = Vec::new();
    let mut widths = |now: f64, events: &[PageEvent<'_>], missing: &mut Vec<String>| -> Vec<f32> {
        let surface = PageSurface { now, ..surface };
        let snapshot = page.step(events, &[], surface, &mut host).unwrap();
        let scene = native
            .proof_scene_with_slots(&snapshot, |name| {
                missing.push(name.to_owned());
                Ok(())
            })
            .unwrap();
        presenter.update(Surface { width: 64., height: 64., scale: 1., effects: false }, scene.revision(), scene.frame()).unwrap();
        presenter.scene.as_ref().unwrap().items().iter().filter_map(|item| match &item.shape {
            Shape::Quad(bounds, ..) => Some(bounds.size.width.into()),
            Shape::Image(draw) => Some(draw.bounds.size.width.into()),
            _ => None,
        }).collect()
    };
    let seen = [
        widths(0., &[], &mut missing),
        widths(0.1, &[PageEvent::Handler("hide", &[])], &mut missing),
    ];
    loom_host_page_media_source(None);
    assert_eq!(seen, [[40., 30., 20.]; 2]);
    assert!(missing.is_empty());

    CAT.set(0);
    loom_host_page_media_source(Some(cat));
    let _ = widths(0.2, &[], &mut missing);
    loom_host_page_media_source(None);
    assert_eq!(missing, ["cat"]);
}

#[test]
fn an_element_shrinks_to_its_anchor_as_it_leaves() {
    let hex = concat!(
        "4c4f4f4d06000c000473686f77072330303030303007236666666666660178017905637572766508",
        "6475726174696f6e07656173654f75741c736f667447726f7740302e30312f302e347c736f667453",
        "6872696e6b0a746f704c656164696e67046869646502020405020607000101020002010100010001",
        "010100000105110003110005020a0003c0020b0003c00100110008110005030a0003c8010b000338",
        "690003506700032855000800049a9999999999c93f03022b0008010508049a9999999999c93f3300",
        "05090013000001010f000126010001020200030200050a0a0003c0020b0003c00102000304010b00",
        "0000070000",
    );
    let half = concat!(
        "4c4f4f4d06000c000473686f77072330303030303007236666666666660178017905637572766508",
        "6475726174696f6e07656173654f75741c736f667447726f7740302e30312f302e347c736f667453",
        "6872696e6b0a746f704c656164696e67046869646502020405020607000101020002010100010001",
        "010100000105110003110005020a0003c0020b0003c00100110009110005030a0003c8010b000338",
        "690003506700032855000800049a9999999999c93f03022e0004000000000000e03f2b0008010508",
        "049a9999999999c93f330005090013000001010f000126010001020200030200050a0a0003c0020b",
        "0003c00102000304010b000000070000",
    );
    let steps = [(0., Some("hide")), (0.05, None), (0.1, None), (0.13, None)];
    let boxes = edges_drawn(hex, &steps);
    let swift = [([40., 20., 140., 48.], 255), ([48., 31.5, 107.5, 48.], 159), ([54.5, 40.5, 82., 48.], 80), ([56.5, 43., 75., 48.], 43)];
    for (drawn, (place, alpha)) in boxes[1..].iter().zip(swift) {
        let [(edges, a)] = drawn[..] else { panic!("one box in each frame: {boxes:?}") };
        assert!(edges.iter().zip(place).all(|(edge, at)| (edge - at).abs() <= 1.) && (a - alpha).abs() <= 1, "{boxes:?}");
    }
    for (drawn, whole) in edges_drawn(half, &steps)[1..].iter().zip(&boxes[1..]) {
        let ([(edges, a)], [(place, alpha)]) = (&drawn[..], &whole[..]) else { panic!("one box in each frame") };
        let nearer = [60., 48., 60., 48.].iter().zip(place).map(|(anchor, at)| (anchor + at) / 2.);
        assert!(edges.iter().zip(nearer).all(|(edge, at)| (edge - at).abs() <= 1.) && a == alpha, "{edges:?} {place:?}");
    }
}

#[test]
fn a_view_that_comes_in_fades_and_blurs_as_one_piece() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d0400080004736f6674026f6e07236666666666660a666164652b626c757238072330303030666607236666303030",
        "30057363616c6500020101020100020101000101010009110004110005030a00033c0b00033c330005040013000001000f00",
        "012601000101110003110005050a0003500b00035000110003110005060a00033c0b00033c00020001330005070203041300",
        "0001050f000126010101060200030a0003500b000350110005030202070800000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut capture = Capture::open(40., 40., 1.).unwrap();
    let mut middle = |is_soft: bool, is_shown: bool, now: f64| {
        surface.now = now;
        let events = [(0, is_soft), (1, is_shown)].map(|(slot, value)| PageEvent::Set(SlotId(slot), StateInput::Bool(value)));
        let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap().get_pixel(20, 20).0
    };
    for (is_soft, now) in [(false, 1.), (true, 1.1), (true, 1.2), (true, 1.292)] {
        middle(is_soft, false, now);
    }
    let shades = [2., 2.05, 2.1, 4.].map(|now| {
        let [red, green, blue, _] = middle(true, true, now);
        assert_eq!((red, green), (255, blue));
        green
    });
    assert_eq!([shades[0], shades[3]], [255, 0]);
    assert!(shades.is_sorted_by(|before, after| before > after), "{shades:?}");
}

#[test]
fn exiting_shadow_fades_before_alpha_is_packed() {
    use loom_render::runtime::PageEvent;

    let hex = concat!(
        "4c4f4f4d06000a000573686f776e072366663030666605636f6c6f72076f70616369747906726164",
        "69757301780179072330303030303004686964650105030405060700010102000201010001000101",
        "0106c8010100000104110004110005020a0003280b0003284c000800050804000000000000d03f03",
        "04033c03020013000001000f000126010001010200000102030109000000070000",
    );
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 96.,
            height: 96.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface {
        width: 96.,
        height: 96.,
        scale: 1.,
        effects: false,
    };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        presenter
            .scene
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Shadow(_, _, shadow) => Some((shadow.color.a * 255.).round() as u8),
                _ => None,
            })
    };
    assert_eq!(draw(page.snapshot().unwrap()), Some(64));
    let hide = PageEvent::Handler("hide", &[]);
    assert_eq!(
        draw(page.step(&[hide], &[], surface, &mut host).unwrap()),
        Some(64)
    );
    let tick = PageSurface {
        now: 1. / 60.,
        ..surface
    };
    assert_eq!(
        draw(page.step(&[], &[], tick, &mut host).unwrap()),
        Some(58)
    );
}

#[test]
fn a_mask_larger_than_its_group_shows_nothing_beyond_the_group() {
    let hex = concat!(
        "4c4f4f4d040004000723666630303030072330303030303007636f6e74656e74000000000006110004110005010a0003",
        "280b0003282c000318000200000100110003110005020a0003780b0003780002000161000201020200014f0005030201",
        "030200020a0003c0010b0003c00101040500000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface { viewport: Size { width: 96., height: 96. }, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let resources = PageResources::default();
    let snapshot = page.snapshot().unwrap();
    let scene = resources.scene(&snapshot, Prepared::default());
    let mut capture = Capture::open(96., 96., 1.).unwrap();
    let shot = capture.render(scene.revision(), scene.frame()).unwrap().unwrap();
    let red: Vec<_> = shot.enumerate_pixels().filter(|(.., pixel)| pixel[0] > 0).map(|(x, y, _)| (x, y)).collect();
    let expected: Vec<_> = (38..58).flat_map(|y| (50..59).map(move |x| (x, y))).collect();
    assert_eq!(red, expected);
}

#[test]
fn symbols_keep_their_picture_while_a_page_scrolls() {
    let _guard = media::tests::exclusive();
    let hex = include_str!("../runtime/tests/fixtures/kept-symbols.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 100. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let (mut native, mut presenter) = (NativePage::default(), Presenter::default());
    let mut show = |surface: PageSurface, distance: f64| {
        let instance = {
            let s = page.snapshot().unwrap();
            let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
            (0..s.session.instances().len()).find(scrolls).unwrap() as u32
        };
        let snapshot = page.step(&[], &[Scroll { instance, distance }], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        let screen = Surface { width: 100., height: 100., scale: surface.grid.backing as f32, effects: false };
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let shown: std::collections::HashSet<_> = presenter.scene.as_ref().unwrap().items().iter().filter_map(|item| match &item.shape {
            Shape::Image(draw) => Some(draw.data.id),
            _ => None,
        }).collect();
        shown
    };
    let first = show(surface, 0.);
    assert_eq!(first.len(), 2);
    for _ in 0..4 {
        assert_eq!(show(surface, 5.), first);
    }
    surface.dark = true;
    let dark = show(surface, 1.);
    assert_eq!((dark.len(), dark.is_disjoint(&first)), (2, true));
    surface.grid.backing = 2.;
    let sharp = show(surface, 1.);
    assert_eq!((sharp.len(), sharp.is_disjoint(&dark)), (2, true));
    let away = show(surface, 200.);
    assert!(away.len() == 1 && away.is_subset(&sharp));
    let back = show(surface, -200.);
    assert_eq!((back.len(), back.intersection(&sharp).count()), (2, 1));
}

#[test]
fn a_page_scrolled_between_two_pixels_keeps_its_pictures_on_whole_ones() {
    let _guard = media::tests::exclusive();
    let hex = include_str!("../runtime/tests/fixtures/kept-symbols.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    for scale in [1., 2.] {
        let mut host = DesktopMeasurer::new(scale);
        let mut surface = PageSurface { viewport: Size { width: 100., height: 100. }, ..Default::default() };
        surface.grid.backing = scale;
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let (mut native, mut presenter, mut offset) = (NativePage::default(), Presenter::default(), 0.);
        let mut show = |pixels: f64| {
            let instance = {
                let s = page.snapshot().unwrap();
                let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
                (0..s.session.instances().len()).find(scrolls).unwrap() as u32
            };
            let distance = pixels / scale - std::mem::replace(&mut offset, pixels / scale);
            page.step(&[], &[Scroll { instance, distance }], surface, &mut host).unwrap();
            surface.now += 2.;
            let snapshot = page.step(&[], &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            let screen = Surface { width: 100., height: 100., scale: scale as f32, effects: false };
            presenter.update(screen, scene.revision(), scene.frame()).unwrap();
            let top = presenter.scene.as_ref().unwrap().items().iter().find_map(|item| match &item.shape {
                Shape::Image(draw) => Some(f64::from(picture_place(draw)[1]) * scale),
                _ => None,
            });
            (top.unwrap(), snapshot.display.drawing().is_some())
        };
        let (rest, _) = show(0.);
        assert_eq!(rest.fract(), 0.);
        for (pixels, shown) in [(0.25, 0.), (0.5, 1.), (1., 1.), (1.75, 2.), (2.5, 3.), (3., 3.)] {
            assert_eq!(show(pixels), (rest - shown, pixels.fract() != 0.), "{scale} {pixels}");
        }
    }
}

#[test]
fn a_scroll_bar_is_drawn_over_the_rows_and_grows_under_the_pointer() {
    use loom_render::runtime::{PageInput, Point, TimedInput};
    let hex = "4c4f4f4d0400020008696e66696e6974790000000000021100020a0003c8010b0003a006000c00020d0005010f00050101000100000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 100., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { dark: true, viewport: Size { width: 100., height: 100. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |now: f64, x: Option<f64>| {
        surface.now = now;
        let hover = x.map(|x| PageInput::Hover { point: Point { x, y: 50. }, leave_local: None, content_changed: false });
        let inputs: Vec<_> = hover.into_iter().map(|event| TimedInput { time: now, event }).collect();
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let image = capture.expose().unwrap();
        let bare = image[(50, 12)].0;
        let changed = |at: &(u32, u32)| image[*at].0 != bare;
        let across = (0..100).map(|x| (x, 12)).filter(changed).map(|at| at.0).collect::<Vec<_>>();
        let down = (0..100).map(|y| (96, y)).filter(changed).count();
        (across, down, image[(96, 12)].0)
    };
    assert!(shown(1., None).0.is_empty());
    let (across, down, held) = shown(2., Some(95.));
    assert_eq!((across, down), ((91..98).collect(), 25));
    let (across, _, thin) = shown(3., Some(50.));
    assert_eq!((across, thin), ((95..98).collect(), held));
    let (across, _, faint) = shown(4.15, None);
    assert_eq!(across, (95..98).collect::<Vec<_>>());
    assert_ne!(faint, held);
    assert!(shown(4.4, None).0.is_empty());
}

#[test]
fn the_wheel_moves_the_tokens_under_the_bar_of_their_field() {
    use loom_render::runtime::{PageInput, Point, TimedInput, WheelPhase};
    let hex = include_str!("../runtime/tests/fixtures/token-wheel.txt").lines().next().unwrap();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(300., 108., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 300., height: 108. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |now: f64, dy: Option<f64>| {
        surface.now = now;
        let event = |dy| PageInput::Wheel {
            point: Point { x: 100., y: 50. },
            dx: 0.,
            dy,
            phase: WheelPhase::Changed,
            momentum: WheelPhase::None,
            precise: true,
            modifiers: 0,
            inverted: false,
        };
        let inputs: Vec<_> = dy.map(|dy| TimedInput { time: now, event: event(dy) }).into_iter().collect();
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let first = shown(1., None);
    let turned = shown(2., Some(-10.));
    let still = shown(4., None);
    let moved = (0..290).flat_map(|x| (12..88).map(move |y| (x, y))).all(|(x, y)| first[(x, y + 10)] == still[(x, y)]);
    assert!(moved && first != still);
    let bar: Vec<_> = (0..300).filter(|&x| (0..108).any(|y| turned[(x, y)] != still[(x, y)])).collect();
    assert_eq!(bar, (292..298).collect::<Vec<_>>());
}

#[test]
fn a_rounded_design_wins_over_monospaced() {
    let _guard = media::tests::exclusive();
    let hex = "4c4f4f4d0400040009312e3578203130302507726f756e646564076c656164696e67000000000004030004000005011900031aac00050235000200030003000005011900031aac00050200030003000005011900031a3500020000000102000503030001020300000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 200., height: 90. }, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut capture = Capture::open_on(200., 90., 1., Some(0xffffffff)).unwrap();
    let mut native = NativePage::default();
    let scene = native.proof_scene(&snapshot).unwrap();
    let shot = match capture.render(scene.revision(), scene.frame()).unwrap() {
        Some(shot) => shot,
        None => capture.expose().unwrap(),
    };
    let lines: Vec<Vec<_>> = (0..snapshot.session.instances().len())
        .filter_map(|i| snapshot.layout.element(i))
        .map(|e| snapshot.layout.layout.tree.n(e))
        .filter(|n| n.kind == loom_render::Kind::Text)
        .map(|n| {
            let top = n.frame.y.round() as u32;
            (top..top + n.frame.height as u32).flat_map(|y| (0..shot.width()).map(move |x| (x, y))).map(|(x, y)| *shot.get_pixel(x, y)).collect()
        })
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0] == lines[1]);
    assert!(lines[0] != lines[2]);
}

const HALVES: [[u8; 4]; 2] = [[255; 4], [0, 0, 0, 255]];

fn with_host_picture<T>(id: u32, picture: [f64; 2], show: impl FnOnce() -> T) -> T {
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;
    use std::cell::Cell;

    thread_local! { static PICTURE: Cell<(u32, [f64; 2])> = const { Cell::new((0, [0.; 2])) }; }
    extern "C" fn supply(
        _: char_p::Raw,
        _: char_p::Raw,
        _: f64,
        _: f64,
        _: f64,
        _: u32,
    ) -> HostPicture {
        let (id, [width, height]) = PICTURE.get();
        HostPicture {
            id,
            width,
            height,
            ..Default::default()
        }
    }

    PICTURE.set((id, picture));
    loom_host_page_image_source(Some(supply));
    let shown = show();
    loom_host_page_image_source(None);
    shown
}

fn host_pictures<T>(
    hex: &str,
    picture: [f64; 2],
    width: f64,
    look: impl Fn(&media::Draw) -> T,
) -> [Vec<T>; 2] {
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let decoded = resources::DecodedPicture::rgba(2, 1, HALVES.as_flattened()).unwrap();
    let render = |scale| {
        let mut measure = DesktopMeasurer::new(scale);
        let viewport = Size { width, height: 24. };
        let mut surface = PageSurface {
            viewport,
            ..Default::default()
        };
        surface.grid.backing = scale;
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
        let screen = Surface {
            width: viewport.width as f32,
            height: viewport.height as f32,
            scale: scale as f32,
            effects: false,
        };
        let mut presenter = Presenter::default();
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        let items = presenter.scene.as_ref().unwrap().items();
        items
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Image(draw) => Some(look(draw)),
                _ => None,
            })
            .collect()
    };
    with_host_picture(decoded.handle().unwrap(), picture, || [1., 2.].map(render))
}

fn timed_picture(
    native: &mut NativePage,
    kind: loom_render::Kind,
    file: &str,
    start: f64,
) -> [(Revision, f64, bool); 4] {
    use loom_render::runtime::Snapshot;

    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture(file));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let mut bytes = b"LOOM\x04\0\x02\0\x0aart:a:once\0\0\0\0\0\x01".to_vec();
    bytes.extend([kind as u8, 0, 1, 29, 0, 5, 1, 0, 0, 0, 0, 7, 0]);
    let surface = PageSurface {
        viewport: Size {
            width: 64.,
            height: 48.,
        },
        ..Default::default()
    };
    let page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[],
        &[],
        surface,
        &mut NativeHost::default(),
    )
    .unwrap();
    let samples = with_host_picture(id, [64., 48.], || {
        [0., 0.4, 1., 2.].map(|elapsed| {
            let snapshot = Snapshot {
                seconds: start + elapsed,
                ..page.snapshot().unwrap()
            };
            let scene = native.proof_scene(&snapshot).unwrap();
            let frame = scene.frame();
            let picture = if kind == loom_render::Kind::Media {
                frame.resources.hosted_pictures()[0].1
            } else {
                frame
                    .resources
                    .placed_picture(&frame.display.layers[0])
                    .unwrap()
                    .unwrap()
                    .pictures[0]
            };
            assert_eq!(picture.handle, id);
            (scene.revision(), picture.time, native.plays())
        })
    });
    media::loom_image_close(id);
    samples
}

#[test]
fn a_media_frame_changes_the_scene_even_when_the_layout_stays_the_same() {
    let mut native = NativePage::default();
    let [first, third, last, rested] = timed_picture(&mut native, loom_render::Kind::Media, "sample.gif", 0.);
    assert!(first.1 < 0.1 && (0.3..0.6).contains(&third.1) && (0.6..1.).contains(&last.1));
    assert!(first.2 && third.2 && !last.2);
    assert_ne!(first.0, third.0);
    assert_ne!(third.0, last.0);
    assert_eq!(last, rested);
}

#[test]
fn a_plain_animated_image_follows_the_paint_time_on_a_cached_page() {
    let mut native = NativePage::default();
    let samples = timed_picture(&mut native, loom_render::Kind::Image, "sample-animated.webp", 0.);
    assert_eq!(samples.map(|(_, time, _)| time), [0., 0.4, 1., 2.]);
    assert_ne!(samples[0].0, samples[1].0);
    assert!(samples.iter().all(|sample| sample.2));
    let still = timed_picture(&mut native, loom_render::Kind::Image, "sample.webp", 0.);
    assert!(still.iter().all(|sample| !sample.2 && sample.0 == still[0].0));
}

#[test]
fn an_inline_icon_keeps_the_animated_picture_beside_it_playing() {
    use loom_render::runtime::Snapshot;

    let _guard = media::tests::exclusive();
    media::reset();
    crate::desktop::text::tests::install_bundled();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample-animated.webp"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let hex = concat!(
        "4c4f4f4d04000400017109776562703a7761766506536561726368000101",
        "0500000000030400031d0005020a000380010b0003600024000421000503",
        "2502000a000390030b00033c00010001010003000200010200000700",
    );
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let surface = PageSurface {
        viewport: Size {
            width: 264.,
            height: 48.,
        },
        ..Default::default()
    };
    let page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[],
        &[],
        surface,
        &mut DesktopMeasurer::new(1.),
    )
    .unwrap();
    let mut native = NativePage::default();
    let shown = with_host_picture(id, [64., 48.], || {
        let snapshot = Snapshot {
            seconds: 0.4,
            ..page.snapshot().unwrap()
        };
        let scene = native.proof_scene(&snapshot).unwrap();
        let frame = scene.frame();
        let image = frame
            .display
            .layers
            .iter()
            .find_map(|layer| frame.resources.placed_picture(layer).ok().flatten())
            .unwrap()
            .pictures[0];
        (image.handle, image.time, native.plays())
    });
    media::loom_image_close(id);
    assert_eq!(shown, (id, 0.4, true));
}

#[test]
fn another_page_with_the_same_element_starts_its_own_playback() {
    let mut native = NativePage::default();
    let first = timed_picture(&mut native, loom_render::Kind::Media, "sample.gif", 0.);
    let second = timed_picture(&mut native, loom_render::Kind::Media, "sample.gif", 3.);
    assert_eq!(first[0].1, second[0].1);
    assert!(second[0].2);
}

#[test]
fn the_last_decode_replaces_the_old_frame_without_restarting_playback() {
    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let mut players = resources::MediaPlayers::default();
    let draw = |time| media::image_data(id, time, 64., 48., 0, 1., 1.);
    players.begin(0., true, [7].into_iter());
    let first = players.time(7, 0, "gif:a:once", id, false);
    media::tests::wait_until(|| draw(first).is_some());
    let stamp = media::loom_image_stamp(id);
    players.begin(2., true, [7].into_iter());
    let last = players.time(7, 0, "gif:a:once", id, false);
    let old = draw(last).unwrap();
    assert!(!players.moves() && players.waits(true));
    media::tests::wait_until(|| media::loom_image_stamp(id) != stamp);
    assert!(!players.moves() && !players.waits(true));
    players.begin(3., true, [7].into_iter());
    assert_eq!(players.time(7, 0, "gif:a:once", id, false), last);
    assert!(!players.moves() && players.waits(true));
    assert!(old.as_bytes(0).unwrap() != draw(last).unwrap().as_bytes(0).unwrap());
    media::loom_image_close(id);
}

#[test]
fn an_inactive_window_holds_a_media_player_until_it_is_active_again() {
    use loom_render::runtime::Snapshot;

    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let mut bytes = b"LOOM\x04\0\x02\0\x0aart:a:loop\0\0\0\0\0\x01".to_vec();
    bytes.extend([loom_render::Kind::Media as u8, 0, 1, 29, 0, 5, 1, 0, 0, 0, 0, 7, 0]);
    let viewport = Size { width: 64., height: 48. };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[],
        &[],
        PageSurface { viewport, ..Default::default() },
        &mut host,
    )
    .unwrap();
    page.set_scene_only(true);
    let mut native = NativePage::default();
    let mut step = |now, inactive| {
        let stepped = page
            .step(&[], &[], PageSurface { viewport, now, inactive, ..Default::default() }, &mut host)
            .unwrap();
        let snapshot = Snapshot { seconds: now, ..stepped };
        let scene = native.proof_scene(&snapshot).unwrap();
        (scene.frame().resources.hosted_pictures()[0].1.time, native.plays())
    };
    let (start, played, held, still_held, resumed, advanced) = with_host_picture(id, [64., 48.], || {
        (step(0., false), step(0.4, false), step(0.41, true), step(10., true), step(10.5, false), step(10.8, false))
    });
    media::loom_image_close(id);
    assert!(start.1 && played.1 && start.0 != played.0);
    assert!(!held.1 && !still_held.1 && held.0 == played.0 && still_held.0 == played.0);
    assert!(resumed.1 && resumed.0 == still_held.0);
    assert!(advanced.1 && advanced.0 != still_held.0);
}

#[test]
fn closing_a_registered_lottie_invalidates_its_media_player_and_replaces_it() {
    let _guard = media::tests::exclusive();
    media::reset();
    let lottie = |color: &str| {
        format!(
            r#"{{"v":"5.7.4","fr":24,"ip":0,"op":1,"w":8,"h":8,"layers":[{{"ty":1,"ind":1,"sw":8,"sh":8,"sc":"{color}","ip":0,"op":1,"st":0,"sr":1,"ks":{{"o":{{"k":100}},"r":{{"k":0}},"p":{{"k":[0,0,0]}},"a":{{"k":[0,0,0]}},"s":{{"k":[100,100,100]}}}}}}]}}"#
        )
        .into_bytes()
    };
    let red_bytes = lottie("#FF0000");
    let first = media::loom_image_open_lottie(Some(red_bytes.as_slice().into()));
    media::tests::wait_until(|| media::loom_image_state(first.id) == 1);
    let mut players = resources::MediaPlayers::default();
    players.begin(0., true, [7].into_iter());
    let _ = players.time(7, 0, "lottie:data:icon:still", first.id, false);
    let before = players.generation();
    assert!(players.waits(true));

    media::loom_image_close_lottie(first);
    assert!(!players.waits(true));

    let blue_bytes = lottie("#0000FF");
    let second = media::loom_image_open_lottie(Some(blue_bytes.as_slice().into()));
    media::tests::wait_until(|| media::loom_image_state(second.id) == 1);
    assert_eq!(second.id, first.id);
    assert_ne!(second.ticket, first.ticket);
    players.begin(0.1, true, [7].into_iter());
    let _ = players.time(7, 0, "lottie:data:icon:still", second.id, false);
    assert!(players.generation() > before);
    assert!(players.waits(true));
    media::loom_image_close_lottie(second);
}

#[test]
fn a_media_slot_checks_parsed_tint_flags_on_data_sources() {
    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let tint_of = |source: &str| {
        let mut bytes = b"LOOM\x04\0\x03\0".to_vec();
        bytes.push(source.len() as u8);
        bytes.extend_from_slice(source.as_bytes());
        bytes.push(7);
        bytes.extend_from_slice(b"#FF0000");
        bytes.extend([0, 0, 0, 0, 0, 1, loom_render::Kind::Media as u8, 0, 2, 29, 0, 5, 1, 18, 0, 5, 2, 0, 0, 0, 0, 7, 0]);
        let surface = PageSurface { viewport: Size { width: 64., height: 48. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
        let mut native = NativePage::default();
        with_host_picture(id, [64., 48.], || {
            let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
            scene.frame().resources.hosted_pictures()[0].1.tint
        })
    };
    let data_id = tint_of("lottie:data:tint:still");
    let flag = tint_of("lottie:data:icon:still:tint");
    media::loom_image_close(id);
    assert_eq!(data_id, None);
    assert_eq!(flag, Some(0xff0000ff));
}

#[test]
fn a_media_slot_fills_its_frame_in_a_mode_of_an_image() {
    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let placed = |mode: &str| {
        let mut bytes = b"LOOM\x04\0\x03\0\x08gif:wave".to_vec();
        bytes.push(mode.len() as u8);
        bytes.extend_from_slice(mode.as_bytes());
        bytes.extend([0, 0, 0, 0, 0, 1, loom_render::Kind::Media as u8, 0, 2, 29, 0, 5, 1, 126, 0, 5, 2, 0, 0, 0, 0, 7, 0]);
        let surface = PageSurface { viewport: Size { width: 40., height: 60. }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
        let mut native = NativePage::default();
        with_host_picture(id, [20., 10.], || {
            let scene = native.proof_scene(&page.snapshot().unwrap()).map_err(|error| format!("{mode}: {error:?}")).unwrap();
            let pictures: Vec<_> = scene.frame().resources.hosted_pictures().iter().map(|(_, picture)| (picture.shape.frame, picture.image)).collect();
            pictures
        })
    };
    let frame = |x: f64, y: f64, width: f64, height: f64| loom_render::Frame { x, y, width, height };
    let slot = frame(0., 0., 40., 60.);
    for (mode, picture) in [
        ("fill", frame(-40., 0., 120., 60.)),
        ("fit", frame(0., 20., 40., 20.)),
        ("slice 4", frame(-40., 0., 120., 60.)),
        ("nine 1 2 3 4", frame(-40., 0., 120., 60.)),
        ("slice", frame(-40., 0., 120., 60.)),
        ("viewport 0 0 200 200", frame(-40., 0., 120., 60.)),
    ] {
        assert_eq!(placed(mode), [(slot, picture)], "{mode}");
    }
    media::loom_image_close(id);
}

#[test]
fn a_media_player_reports_load_frame_and_end_events_only_when_listening() {
    use loom_render::motion::MediaEvent;

    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let mut players = resources::MediaPlayers::default();
    let mut events = Vec::new();
    for now in [0., 0.3, 0.7, 3.7] {
        players.begin(now, true, [7, 8, 9].into_iter());
        let _ = players.time(7, 42, "gif:wave:from=1:to=2:at=2", id, true);
        let _ = players.time(8, 43, "gif:wave:from=1:to=2:at=2", id, false);
        let _ = players.time(9, 44, "gif:wave", id, true);
        while let Some(event) = players.take_event() {
            events.push(event);
        }
    }
    media::loom_image_close(id);
    assert_eq!(
        events,
        vec![
            (42, MediaEvent::Loaded { frames: 4 }),
            (42, MediaEvent::Reached { frame: 2 }),
            (42, MediaEvent::Ended { frame: 2 }),
        ]
    );
}

#[test]
fn a_media_slot_with_on_change_queues_playback_events_on_the_page() {
    use loom_render::{motion::MediaEvent, runtime::Snapshot};

    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    let source = "gif:wave:from=1:to=2:at=2";
    let mut bytes = b"LOOM\x04\0\x02\0".to_vec();
    bytes.push(source.len() as u8);
    bytes.extend_from_slice(source.as_bytes());
    bytes.extend([0, 0, 0, 0, 1, 0, 1, loom_render::Kind::Media as u8, 0, 2, 29, 0, 5, 1, 36, 3, 0, 0, 0, 0, 0, 7, 0]);
    let surface = PageSurface { viewport: Size { width: 64., height: 48. }, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
    let mut native = NativePage::default();
    let events = with_host_picture(id, [64., 48.], || {
        let mut out = Vec::new();
        for seconds in [0., 0.3, 0.7, 3.7] {
            let snapshot = Snapshot { seconds, ..page.snapshot().unwrap() };
            let _ = native.proof_scene(&snapshot).unwrap();
            while let Some(event) = native.take_media_event() {
                out.push(event);
            }
        }
        out
    });
    media::loom_image_close(id);
    assert_eq!(
        events,
        vec![
            (0, MediaEvent::Loaded { frames: 4 }),
            (0, MediaEvent::Reached { frame: 2 }),
            (0, MediaEvent::Ended { frame: 2 }),
        ]
    );
}

fn picture_place(draw: &media::Draw) -> [f32; 4] {
    let (origin, size) = (draw.image.origin, draw.image.size);
    [origin.x, origin.y, size.width, size.height].map(f32::from)
}

#[test]
fn a_symbol_size_places_the_picture_a_host_supplies() {
    let hex = concat!(
        "4c4f4f4d0900070009686f73742e69636f6e0473697a650663656e7465720466696c6c09486f7374",
        "5f49636f6e03746f700101020000000000070400041d0005010e04080003240a0003300b00033000",
        "0400041d0005010e04080003500a0003300b000330000400051d0005010e040800049a9999999999",
        "2e407e0005030a0003300b000330000400051d0005010e04080003247e0005040a0003300b000330",
        "000400041d0005050e04080003240a0003300b000330000400031d0005010a0003300b0003300001",
        "0002010003000200050606000102030405060000070000",
    );
    let [once, twice] = host_pictures(hex, [24., 12.], 144., picture_place);
    let row = |centered: [f32; 4]| {
        [
            [3., 7.5, 18., 9.],
            [24., 6., 24., 12.],
            centered,
            [60., 0., 48., 24.],
            [96., 6., 24., 12.],
            [120., 6., 24., 12.],
        ]
    };
    assert_eq!(once, row([52., 8., 16., 8.]));
    assert_eq!(twice, row([52.25, 8.125, 15.5, 7.75]));
}

#[test]
fn a_blurred_symbol_softens_its_own_picture_at_its_own_place() {
    use crate::desktop::blur;

    let hex = concat!(
        "4c4f4f4d0900040009686f73742e69636f6e0473697a6503746f700101020000000000030400051d",
        "0005010e040800032c0a00031e0b00031e4d0004666666666666e63f000400051d0005010e040800",
        "03240a0003300b0003304d0004666666666666e63f00010002010003000200050302000102000007",
        "0000",
    );
    let soft = |[x, y, side]: [f32; 3]| {
        let reach = blur::REACH * 0.7;
        let whole = side + 2. * reach;
        let shape = blur::Shape::new([side; 2], [0., 0., side, side], 0.7).unwrap();
        let own = blur::blur(&HALVES, (2, 1), true, shape).unwrap();
        ([x - reach, y - reach, whole, whole], own.pixels)
    };
    let expected = [[0., 0., 15.], [18., 3., 18.]].map(soft);
    for pictures in host_pictures(hex, [24., 24.], 39., |draw| {
        (picture_place(draw), draw.data.as_bytes(0).unwrap().to_vec())
    }) {
        assert!(pictures == expected);
    }
}

#[derive(Default)]
struct HostImages {
    made: Vec<media::DerivedImage>,
    asked: usize,
    shade: u8,
    shared: u32,
}

thread_local! { static HOST_IMAGES: std::cell::RefCell<HostImages> = Default::default(); }

extern "C" fn host_image(_: safer_ffi::prelude::char_p::Raw, _: safer_ffi::prelude::char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> media::named_pictures::HostPicture {
    HOST_IMAGES.with_borrow_mut(|host| {
        host.asked += 1;
        if host.shade == 0 && host.shared == 0 {
            return media::named_pictures::HostPicture { miss: 1, ..Default::default() };
        }
        if host.shared != 0 {
            return media::named_pictures::HostPicture { id: host.shared, width: 16., height: 16., ..Default::default() };
        }
        let pixels = [host.shade, 0, 0, 255].repeat(16 * 16);
        let made = media::loom_image_derive(pixels.as_slice().into(), 16);
        host.made.push(made);
        media::named_pictures::HostPicture { id: made.id, width: 16., height: 16., ticket: made.ticket, ..Default::default() }
    })
}

struct KeptRows<'a> {
    page: Page<'a>,
    host: DesktopMeasurer,
    surface: PageSurface,
    native: NativePage,
    presenter: Presenter,
}

impl<'a> KeptRows<'a> {
    fn open(bytes: &'a [u8], shade: u8) -> Self {
        HOST_IMAGES.set(HostImages { shade, ..Default::default() });
        media::named_pictures::loom_host_page_image_source(Some(host_image));
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 100., height: 200. }, ..Default::default() };
        let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        Self { page, host, surface, native: NativePage::default(), presenter: Presenter::default() }
    }

    fn scroll(&mut self, distance: f64) -> (std::collections::HashSet<gpui::ImageId>, usize) {
        let instance = {
            let s = self.page.snapshot().unwrap();
            let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
            (0..s.session.instances().len()).find(scrolls).unwrap() as u32
        };
        let before = HOST_IMAGES.with_borrow(|host| host.asked);
        let snapshot = self.page.step(&[], &[Scroll { instance, distance }], self.surface, &mut self.host).unwrap();
        let scene = self.native.proof_scene(&snapshot).unwrap();
        let asked = HOST_IMAGES.with_borrow(|host| host.asked) - before;
        let screen = Surface { width: 100., height: 200., scale: self.surface.grid.backing as f32, effects: false };
        self.presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let shown = self.presenter.scene.as_ref().unwrap().items().iter().filter_map(|item| match &item.shape {
            Shape::Image(draw) => Some(draw.data.id),
            _ => None,
        }).collect();
        (shown, asked)
    }
}

fn live_host_images() -> usize {
    HOST_IMAGES.with_borrow(|host| host.made.iter().filter(|&&image| media::loom_image_derived_exists(image)).count())
}

fn kept_rows_page() -> Vec<u8> {
    kept_page(include_str!("../runtime/tests/fixtures/kept-symbols.txt"))
}

fn kept_page(hex: &str) -> Vec<u8> {
    let hex = hex.trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn shared_image(shade: u8) -> u32 {
    let pixels: Vec<_> = (0..16 * 16_u32).flat_map(|i| [shade, 0, 0, if (i / 16 + i % 16) % 5 < 3 { 255 } else { 60 }]).collect();
    media::loom_image_derive(pixels.as_slice().into(), 16).id
}

#[test]
fn rows_that_only_move_keep_their_symbol() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    let mut rows = KeptRows::open(&bytes, 0);
    assert_eq!(rows.scroll(0.).1, 5);
    let first = rows.scroll(5.).0;
    for distance in [5., 5., -5., -5.] {
        let (shown, asked) = rows.scroll(distance);
        assert!(asked <= 3, "{asked} pictures looked up again");
        assert_eq!(shown, first);
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn rows_that_only_move_are_drawn_from_the_frame_before() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    let mut rows = KeptRows::open(&bytes, 0);
    let first = [0., 5., 5.].map(|distance| {
        rows.scroll(distance);
        rows.presenter.rows[0].replayed()
    });
    assert_eq!(first, [0; 3]);
    for distance in [5., -5., 0.4, 5.] {
        rows.scroll(distance);
        let replayed = rows.presenter.rows[0].replayed();
        assert!(replayed >= 3, "{replayed} rows are drawn from the frame before");
    }
    rows.surface.grid.backing = 2.;
    let sharp = [5., 5., 5.].map(|distance| {
        rows.scroll(distance);
        rows.presenter.rows[0].replayed() >= 3
    });
    assert_eq!(sharp, [false, false, true]);
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn nested_blends_paint_placed_and_clipped_content_once_with_or_without_capture() {
    use loom_render::{bindings::PageScene, page_paint::PagePaint};
    use scene_batch::{BLEND_CAPTURE, MEDIA_DRAWS};
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface { viewport: Size { width: 48., height: 28. }, ..Default::default() };
    let bytes = scroll_document(r##"ZStack {
        Rect().fill("#ff0000").frame(width: 48, height: 28)
        Rect().fill("#00ff00").frame(width: 24, height: 12)
    }.frame(width: 48, height: 28)"##);
    let probe = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let snapshot = probe.snapshot().unwrap();
    let mut native = NativePage::default();
    let child = native.proof_scene(&snapshot).unwrap();
    let paint = |blend: &str, opacity: f64, clip: &str, x: i32, capture_blend: bool| {
        let bytes = scroll_document(&format!(r##"ZStack {{
            Rect().fill("#0000ff").frame(width: 60, height: 40)
            ZStack {{
                Media("probe").frame(width: 48, height: 28){blend}
            }}.frame(width: 30, height: 20).cornerRadius(5){clip}.offset(x: {x}, y: 3).opacity({opacity}){blend}
        }}.frame(width: 60, height: 40)"##));
        let surface = PageSurface { viewport: Size { width: 60., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut window = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        window.set_scene_only(true);
        let parent = window.step(&[], &[], surface, &mut host).unwrap();
        let mut pages = Vec::new();
        PagePaint::new(parent.session).hosted_pages(parent.display, &mut pages, |_, _| Ok(Some(child.frame()))).unwrap();
        assert_eq!(pages.len(), 1);
        let scene = PageScene::new(&parent, Prepared { hosted: &pages, ..Default::default() });
        let mut capture = Capture::open(60., 40., 1.).unwrap();
        BLEND_CAPTURE.set(capture_blend);
        MEDIA_DRAWS.replace(Some(Vec::new()));
        let result = capture.render(scene.revision(), scene.frame());
        BLEND_CAPTURE.set(true);
        let draws = MEDIA_DRAWS.take().unwrap();
        let pixels = result.unwrap().unwrap();
        assert_eq!(draws, [(capture_blend, 1., opacity)], "{blend} {opacity} {clip} {x}");
        pixels
    };
    let multiply = r#".blend("multiply")"#;
    let plain = |opacity| paint("", opacity, ".clip()", 5, false);
    for opacity in [1., 0.5] {
        let expected = plain(opacity);
        assert!(paint(multiply, opacity, ".clip()", 5, false) == expected);
        assert!(paint(multiply, opacity, ".clip()", 5, true) != expected);
        assert!(paint("", opacity, "", 5, false) != expected);
        assert!(paint("", opacity, ".clip()", 0, false) != expected);
    }
    assert!(plain(1.) != plain(0.5));
}

#[test]
fn a_nested_scroll_replays_the_same_rows_as_a_standalone_page() {
    use loom_render::{bindings::PageScene, page_paint::PagePaint};
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = kept_page(include_str!("../runtime/tests/fixtures/kept-walk.txt"));
    let mut rows = KeptRows::open(&bytes, 70);
    rows.surface.viewport = Size { width: 160., height: 210. };
    let wrapper = kept_page("4c4f4f4d04000300056368696c640a746f704c656164696e670000000000021700031d0005010a0003c0020b0003a40300020003020005020a0003c0020b0003a40301000100000700");
    let mut host = NativeHost::default();
    let mut window = Page::open_bytes(&wrapper, Trust::App, &[], &[], rows.surface, &mut host).unwrap();
    window.set_scene_only(true);
    let mut nested = Capture::open(160., 210., 1.).unwrap();
    let mut direct = Capture::open(160., 210., 1.).unwrap();
    let instance = {
        let s = rows.page.snapshot().unwrap();
        (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
    };
    for (step, distance) in [0., 5., 5., 5., -5., 7., 5., 5.].into_iter().enumerate() {
        rows.surface.now += 0.05;
        let snapshot = rows.page.step(&[], &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
        let child = rows.native.proof_scene(&snapshot).unwrap();
        let parent = window.step(&[], &[], rows.surface, &mut host).unwrap();
        let mut pages = Vec::new();
        PagePaint::new(parent.session).hosted_pages(parent.display, &mut pages, |_, _| Ok(Some(child.frame()))).unwrap();
        assert_eq!(pages.len(), 1);
        let scene = PageScene::new(&parent, Prepared { hosted: &pages, ..Default::default() }).with_scene_generation(step as u64);
        nested.render(scene.revision(), scene.frame()).unwrap();
        let mut fresh = Capture::open(160., 210., 1.).unwrap();
        fresh.render(scene.revision(), scene.frame()).unwrap();
        let pixels = nested.expose().unwrap();
        assert!(pixels == fresh.expose().unwrap(), "nested scroll differs at step {step}");
        assert!(pixels.pixels().any(|pixel| *pixel != pixels[(0, 0)]));
        direct.render(child.revision(), child.frame()).unwrap();
        assert_eq!(direct.replayed(), if step < 2 { 0 } else { 2 });
        assert_eq!(nested.replayed(), direct.replayed(), "replay at step {step}");
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_hosted_page_does_not_inherit_the_parent_scroll_view() {
    use loom_render::{bindings::PageScene, geometry::Affine, page_images::ImageAsset, page_paint::PagePaint};
    let decode = |hex: &str| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<_>>();
    let parent = decode(concat!(
        "4c4f4f4d040004000723313031303130056368696c640723313831383138000000000005110003110005010a0003780b0003",
        "28001700031d0005020a0003780b00032800110003110005030a0003780b0003a0010000000101000300030001020c00020a",
        "0003780b00037801030400000700",
    ));
    let child = decode(concat!(
        "4c4f4f4d04000300036f776e1276696577706f7274203020302036302036300000000000010400041d0005017e0005020a00",
        "03780b000328000000000700",
    ));
    let [red, green, blue] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let bands: Vec<u8> = [red, green, blue].iter().flat_map(|band| band.repeat(60 * 20)).collect();
    let _guard = media::tests::exclusive();
    let picture = resources::DecodedPicture::rgba(60, 60, &bands).unwrap();
    let surface = |height| PageSurface { viewport: Size { width: 60., height }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut parent = Page::open_bytes(&parent, Trust::App, &[], &[], surface(60.), &mut host).unwrap();
    let child = Page::open_bytes(&child, Trust::App, &[], &[], surface(20.), &mut host).unwrap();
    let snapshot = child.snapshot().unwrap();
    let mut resources = PageResources::default();
    resources.images.prepare(&snapshot, Affine::IDENTITY, |_| Ok(Some(ImageAsset {
        handle: picture.handle().unwrap(), size: surface(60.).viewport, tint: None, time: 0., grows: 1., viewport: None,
    }))).unwrap();
    let child = resources.scene(&snapshot, Prepared::default());
    for scale in [1., 2.] {
        let mut capture = Capture::open(60., 60., scale).unwrap();
        for (distance, top) in [(0., 20), (10., 10), (-10., 20)] {
            let page = parent.step(&[], &[Scroll { instance: 0, distance }], surface(60.), &mut host).unwrap();
            let mut pages = Vec::new();
            PagePaint::new(page.session)
                .hosted_pages(page.display, &mut pages, |_, slot| Ok((slot.source == "child").then(|| child.frame())))
                .unwrap();
            assert_eq!(pages.len(), 1);
            let scene = PageScene::new(&page, Prepared { hosted: &pages, ..Default::default() });
            capture.render(scene.revision(), scene.frame()).unwrap();
            let shot = capture.expose().unwrap();
            let factor = scale as u32;
            assert_eq!([3, 10, 16].map(|y| shot.get_pixel(30 * factor, (top + y) * factor).0), [red, green, blue]);
        }
    }
}

#[test]
fn a_carried_picture_moves_only_the_mask_when_attached_to_the_viewport() {
    use loom_render::presentation::Motion;

    let _guard = media::tests::exclusive();
    let pixels: Vec<u8> = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]].iter().flat_map(|band| band.repeat(60 * 20)).collect();
    let picture = resources::DecodedPicture::rgba(60, 60, &pixels).unwrap();
    let viewport = rect(0., 0., 60., 60.);
    let mut capture = Capture::open(60., 60., 1.).unwrap();
    capture.render(Revision { session: 1, display: 1, resources: 1 }, DisplayList::default()).unwrap();
    let draw = |offset: f64| {
        crate::desktop::stage::begin(viewport, 1.);
        let strip = stage(|s| s.begin_strip(0., 80.)).unwrap();
        let area = Frame { x: 0., y: 0., width: 60., height: 60. };
        let pictures = [0., 30.].map(|x| Picture {
            handle: picture.handle().unwrap(), time: 0., tint: None, opacity: 1., grows: 0.,
            shape: BoxShape { frame: Frame { x, y: 20. - offset, width: 30., height: 40. }, ..Default::default() },
            image: Frame { y: if x == 0. { 0. } else { -offset }, ..area },
        });
        let list = DisplayList {
            commands: &[Command::Picture(0), Command::Picture(1)], pictures: &pictures,
            attached: &[(0, area)], ..Default::default()
        };
        Batch::new(list, true).draw(list.commands, 1.).unwrap();
        stage(|s| s.end_strip(strip));
        crate::desktop::stage::end()
    };
    let mut scene = draw(0.);
    let motion = Motion::to(1., 0., 0., 20., 0.25).unwrap();
    scene.carry(ScrollBand { generation: 3, items: 0..2, viewport, prepared: 0. ..=20., origin: 0., motion }, 1.).unwrap();
    let shown = capture.present(scene.step(1.25).unwrap()).unwrap();
    assert_ne!(shown.get_pixel(10, 10), shown.get_pixel(40, 10));
    assert!(shown == capture.present(draw(20.)).unwrap());
}

#[test]
fn a_prepared_pin_takes_a_new_picture_and_follows_its_limits_through_a_flight() {
    use crate::desktop::stage;
    use loom_render::{drawing::PinBounds, presentation::Motion};

    let _guard = media::tests::exclusive();
    let cold = resources::DecodedPicture::rgba(4, 4, &[250, 250, 250, 255].repeat(16)).unwrap();
    let ready = resources::DecodedPicture::rgba(4, 4, &[10, 100, 220, 255].repeat(16)).unwrap();
    let cold = media::still(cold.handle().unwrap()).unwrap();
    let ready = media::still(ready.handle().unwrap()).unwrap();
    let viewport = rect(0., 0., 60., 60.);
    let pins = [
        PinBounds { start: 68.25, end: 110., height: 12., line: 24. },
        PinBounds { start: -20., end: 66., height: 12., line: 6. },
    ];
    for scale in [1., 2.] {
        let mut capture = Capture::open(60., 60., scale).unwrap();
        capture.render(Revision { session: 1, display: 1, resources: 1 }, DisplayList::default()).unwrap();
        let draw = |offset: f64, first| {
            stage::begin(viewport, scale);
            let strip = stage(|s| s.begin_strip(0., 180.)).unwrap();
            stage::image(media::Draw::whole(rect(0., -offset as f32, 4., 8.), ready.clone()));
            stage(|s| s.end_strip(strip));
            for (pin, x, image) in [(pins[0], 4., first), (pins[1], 36., ready.clone())] {
                let y = pin.placement(offset, scale.into(), 60., std::iter::empty()).shift;
                let start = stage(|s| s.begin_pin()).unwrap();
                stage::image(media::Draw::whole(rect(x, y as f32, 12., 12.), image));
                stage(|s| s.end_pin(start, pin, y));
            }
            stage::end()
        };
        let mut scene = draw(0., cold.clone());
        let motion = Motion::to(1., 0., 0., 120., 1.).unwrap();
        scene.carry(ScrollBand { generation: 3, items: 0..1, viewport, prepared: 0. ..=120., origin: 0., motion }, 1.).unwrap();
        assert!(scene.replace_picture(cold.id, &ready, [0.; 4]).is_some());
        for tick in 1..=100 {
            let time = 1. + f64::from(tick) / 100.;
            let actual = capture.present(scene.step(time).unwrap()).unwrap();
            let fresh = capture.present(draw(motion.sample(time).position, ready.clone())).unwrap();
            assert!(actual == fresh, "tick {tick} scale {scale}");
        }
    }
}

#[test]
fn a_picture_attached_to_its_scroll_view_stays_in_place_while_its_row_moves() {
    use loom_render::{
        geometry::Affine,
        page_images::ImageAsset,
        runtime::{PageEvent, SlotId, StateInput},
    };

    let hex = concat!(
        "4c4f4f4d04000900047475726e04736f6674047370696e01611276696577706f727420302030203630203630127669657770",
        "6f7274203020302036302032301776696577706f727420336533382030203165333820363008696e66696e69747900030104",
        "000000000000e03f0204000000000000e03f0304000000000000e03f000301010101010201010000081100020a0003780b00",
        "0328000400051d0005047e0005050a0003780b0003284d0100000400051d0005047e0005050a0003780b0003284d01000004",
        "00051d0005047e0005050a0003780b0003284d0100000400051d0005047e0005060a0003780b0003282f0101000400041d00",
        "05047e0005070a0003780b0003280000000101000300060001020304050c00030d0005080f0005082f010201060700000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let [red, green, blue] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let bands: Vec<u8> = [red, green, blue].iter().flat_map(|band| band.repeat(60 * 20)).collect();
    let _guard = media::tests::exclusive();
    let picture = resources::DecodedPicture::rgba(60, 60, &bands).unwrap();
    let size = Size { width: 60., height: 60. };
    let surface = PageSurface { viewport: size, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut capture = Capture::open(60., 60., 1.).unwrap();
    let mut shown = |turn: f64, soft: f64, spin: f64, distance: f64| {
        let state = [turn, soft, spin].map(StateInput::Double);
        let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
        let snapshot = page.step(&events, &[Scroll { instance: 0, distance }], surface, &mut host).unwrap();
        let mut resources = PageResources::default();
        let asset = || ImageAsset { handle: picture.handle().unwrap(), size, tint: None, time: 0., grows: 1., viewport: None };
        resources.images.prepare(&snapshot, Affine::IDENTITY, |_| Ok(Some(asset()))).unwrap();
        let scene = resources.scene(&snapshot, Prepared::default());
        capture.render(scene.revision(), scene.frame()).unwrap();
        let shot = capture.expose().unwrap();
        [10, 30, 50].map(|y| if turn == 0. { shot.get_pixel(30, y).0 } else { shot.get_pixel(59 - y, 30).0 })
    };
    for (turn, soft) in [(0., 0.), (0., 1.), (90., 0.), (90., 1.)] {
        assert_eq!(shown(turn, soft, 0., 0.)[1..], [green, blue], "{turn} {soft}");
        assert_eq!(shown(turn, soft, 0., 20.), [red, green, blue], "{turn} {soft}");
        shown(turn, soft, 0., -20.);
    }
    assert_eq!(shown(0., 0., 20., 40.)[0], red);
    assert_eq!(shown(0., 0., 0., 20.)[2], [0, 0, 0, 255]);
}

#[test]
fn a_kept_row_shows_the_full_picture_after_its_preview() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    let mut rows = KeptRows::open(&bytes, 0);
    let [preview, full] = [10, 20].map(shared_image);
    HOST_IMAGES.with_borrow_mut(|host| host.shared = preview);
    rows.scroll(0.);
    let first = rows.scroll(5.).0;
    assert!(!first.is_empty() && rows.scroll(5.).0 == first);
    HOST_IMAGES.with_borrow_mut(|host| host.shared = full);
    let second = rows.scroll(5.).0;
    assert!(!second.is_empty() && second.is_disjoint(&first));
    assert!(rows.scroll(5.).0 == second && media::loom_image_stamp(preview) != 0);
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_kept_page_looks_like_a_page_that_is_prepared_again() {
    let _guard = media::tests::exclusive();
    HOST_IMAGES.set(HostImages::default());
    let picture = shared_image(90);
    let [cuts, exits, scaled, bubbles, symbols] = [
        include_str!("../runtime/tests/fixtures/scene-cuts.txt"),
        include_str!("../runtime/tests/fixtures/scene-exits.txt"),
        include_str!("../runtime/tests/fixtures/kept-scaled.txt"),
        include_str!("../runtime/tests/fixtures/kept-bubbles.txt"),
        include_str!("../runtime/tests/fixtures/kept-symbols.txt"),
    ];
    for (hex, width, height, shared) in [(cuts, 420., 480., 0), (exits, 420., 480., 0), (scaled, 100., 200., 0), (bubbles, 100., 200., 0), (symbols, 100., 200., 0), (symbols, 100., 200., picture)] {
        HOST_IMAGES.with_borrow_mut(|host| host.shared = shared);
        media::named_pictures::loom_host_page_image_source(Some(host_image));
        let hex = hex.trim();
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width, height }, dark: true, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        let mut native = NativePage::default();
        let mut captures = [(); 2].map(|()| Capture::open(width as f32, height as f32, 1.).unwrap());
        let (mut drawn, mut kept) = (0, 0);
        for distance in [7., 13.3, 2.45, -5.7, 60.2, -31.9, 9.05] {
            let instance = {
                let s = page.snapshot().unwrap();
                let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
                (0..s.session.instances().len()).find(scrolls).unwrap() as u32
            };
            let snapshot = page.step(&[], &[Scroll { instance, distance }], surface, &mut host).unwrap();
            let drawing = snapshot.display.drawing().unwrap();
            kept += drawing.kept_commands();
            drawn += drawing.commands.iter().filter(|c| matches!(snapshot.layout.layout.tree.n(c.element).kind, loom_render::Kind::Text | loom_render::Kind::Image)).count();
            let mut fresh = NativePage::default();
            let [first, second] = &mut captures;
            let [one, two] = [(&mut native, first), (&mut fresh, second)].map(|(native, capture)| {
                let scene = native.proof_scene(&snapshot).unwrap();
                capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
                capture.expose().unwrap()
            });
            assert!(one == two, "a kept page differs after {distance}");
            assert!(one.pixels().any(|pixel| *pixel != one[(0, 0)]), "an empty page after {distance}");
        }
        assert!(drawn > 0 && kept > 0, "{drawn} drawn, {kept} kept of {}", hex.len());
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_text_that_changes_in_a_kept_row_looks_like_one_that_is_asked_in_every_frame() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let hex = include_str!("../runtime/tests/fixtures/kept-change.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 200., height: 200. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    page.set_scene_only(true);
    let (mut native, mut asked) = (NativePage::default(), NativePage::default());
    let mut captures = [(); 3].map(|()| Capture::open(200., 200., 1.).unwrap());
    let (mut kept, mut changing) = (0, Vec::new());
    let frames = [
        (0., 0., None), (0.1, 5., None), (0.2, 5., None), (0.3, 5., Some("Seven old")), (0.35, 5., None), (0.4, 0., None), (0.45, -7., None),
        (0.5, 5., Some("Nine new")), (0.55, 5., None), (0.6, 5., None), (2., 5., None), (2.1, 5., None), (2.1, 0., None), (2.2, -5., None),
    ];
    for (now, distance, title) in frames {
        surface.now = now;
        let instance = {
            let s = page.snapshot().unwrap();
            let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
            (0..s.session.instances().len()).find(scrolls).unwrap() as u32
        };
        let events: Vec<_> = title.map(|title| PageEvent::Set(SlotId(0), StateInput::Text(title))).into_iter().collect();
        let snapshot = page.step(&events, &[Scroll { instance, distance }], surface, &mut host).unwrap();
        kept += snapshot.display.drawing().map_or(0, |scene| scene.kept_commands());
        asked.forget_rows();
        native.proof_scene(&snapshot).unwrap();
        let mut fresh = NativePage::default();
        let [first, second, third] = &mut captures;
        let [one, two, three] = [(&mut native, first), (&mut asked, second), (&mut fresh, third)].map(|(native, capture)| {
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        });
        assert!(one == two, "the page differs at {now}");
        if one != three {
            changing.push(now);
        }
    }
    assert!(kept > 0);
    assert_eq!(changing, [0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6]);
}

#[test]
fn a_picture_without_pixels_is_prepared_again_in_every_frame() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    let mut rows = KeptRows::open(&bytes, 0);
    let late = media::loom_image_create();
    HOST_IMAGES.with_borrow_mut(|host| host.shared = late);
    rows.scroll(0.);
    let empty = [5., -5., 5., -5.].map(|distance| rows.scroll(distance));
    assert!(empty[2].1 >= 5 && media::loom_image_stamp(late) == 0);
    assert!(media::loom_image_push_rows(late, 16, 16, 64, Some([9, 9, 9, 255].repeat(16 * 16).as_slice().into())));
    let full = rows.scroll(5.);
    assert_eq!((full.0.len(), full.1), (1, empty[2].1));
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_fixed_picture_is_kept_until_its_row_changes() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = kept_page(include_str!("../runtime/tests/fixtures/kept-pose.txt"));
    let KeptRows { mut page, mut surface, mut native, mut host, .. } = KeptRows::open(&bytes, 0);
    HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(90));
    let mut state = [false, false, false, false, true];
    let mut offset = 0.;
    let mut capture = Capture::open(100., 200., 1.).unwrap();
    let mut removed = false;
    for (tick, change) in [
        "rtl", "still", "offset", "still", "turn", "still", "opacity", "still", "theme", "still",
        "scale", "still", "font", "still", "direction", "still", "scroll", "still", "remove", "return", "still",
    ].into_iter().enumerate() {
        surface.now = (tick + 1) as f64 / 60.;
        let mut distance = 0.;
        let slot = match change {
            "offset" => Some(0),
            "turn" => Some(1),
            "opacity" => Some(2),
            "font" => Some(3),
            "remove" | "return" => Some(4),
            _ => None,
        };
        match change {
            "rtl" | "direction" => surface.right_to_left = !surface.right_to_left,
            "theme" => surface.dark = true,
            "scale" => {
                surface.grid.backing = 2.;
                capture = Capture::open(100., 200., 2.).unwrap();
            }
            "scroll" => distance = 7.,
            _ => {}
        }
        let event = slot.map(|i| {
            state[i] = !state[i];
            PageEvent::Set(SlotId(i as u32), StateInput::Bool(state[i]))
        });
        offset += distance;
        let scroll = Scroll { instance: page.scroll_instance(None).unwrap(), distance };
        let shown = page.step(event.as_slice(), &[scroll], surface, &mut host).unwrap();
        let mut start = PageSurface { now: 0., ..surface };
        start.grid.backing = 3. - surface.grid.backing;
        let mut measure = DesktopMeasurer::new(surface.grid.backing);
        let mut fresh = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut measure).unwrap();
        fresh.set_scene_only(true);
        removed |= change == "remove";
        if removed {
            fresh.step(&[PageEvent::Set(SlotId(4), StateInput::Bool(false))], &[], start, &mut measure).unwrap();
        }
        let events: Vec<_> = state.iter().enumerate().map(|(i, &v)| PageEvent::Set(SlotId(i as u32), StateInput::Bool(v))).collect();
        let scroll = Scroll { instance: fresh.scroll_instance(None).unwrap(), distance: offset };
        let reference = fresh.step(&events, &[scroll], surface, &mut measure).unwrap();
        let drawing = shown.display.drawing().unwrap();
        let expected = reference.display.drawing().unwrap();
        assert_eq!(expected.kept_commands(), 0);
        assert_eq!(drawing.commands, expected.commands, "{tick} {change}");
        let picture_kept = drawing.kept_since(drawing.turn() - 1).iter().any(|range| {
            drawing.commands[range.first as usize..(range.first + range.count) as usize].iter()
                .any(|c| shown.layout.layout.tree.n(c.element).kind == loom_render::Kind::Image)
        });
        assert_eq!(picture_kept, change == "still", "{tick} {change}");
        let mut other = NativePage::default();
        let mut clean = Capture::open(100., 200., surface.grid.backing as f32).unwrap();
        let [actual, wanted] = [(&shown, &mut native, &mut capture), (&reference, &mut other, &mut clean)].map(|(snapshot, native, target)| {
            let scene = native.proof_scene(snapshot).unwrap();
            target.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            target.expose().unwrap()
        });
        assert!(actual == wanted, "{tick} {change}");
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_page_with_rows_from_the_frame_before_looks_like_a_drawn_one() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    struct Shown<'a> {
        page: Page<'a>,
        host: DesktopMeasurer,
        surface: PageSurface,
        native: NativePage,
        asked: NativePage,
        captures: [Capture; 2],
    }
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let hex = include_str!("../runtime/tests/fixtures/kept-walk.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut pages = [1., -1.].map(|way| {
        let surface = PageSurface { viewport: Size { width: 160., height: 210. }, dark: true, ..Default::default() };
        let mut host = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        let captures = [(); 2].map(|()| Capture::open(160., 210., 1.).unwrap());
        (way, Shown { page, host, surface, native: NativePage::default(), asked: NativePage::default(), captures })
    });
    let none = || None;
    let changes = [
        ("a scroll", none()),
        ("a chosen row", Some((0, StateInput::Double(2.)))),
        ("another chosen row", Some((0, StateInput::Double(4.)))),
        ("another text", Some((1, StateInput::Text("Other")))),
        ("a light page", none()),
        ("a dark page", none()),
        ("a row that leaves", Some((2, StateInput::Bool(true)))),
        ("a row that comes back", Some((2, StateInput::Bool(false)))),
        ("a part of a row that leaves", Some((3, StateInput::Bool(false)))),
    ];
    for (turn, (name, change)) in changes.into_iter().enumerate() {
        for step in 0..7 {
            for (way, shown) in &mut pages {
                let Shown { page, host, surface, native, asked, captures } = shown;
                surface.now += if step < 4 { 0.05 } else { 0.4 };
                surface.dark = name != "a light page";
                let instance = {
                    let s = page.snapshot().unwrap();
                    let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
                    (0..s.session.instances().len()).find(scrolls).unwrap() as u32
                };
                let first = if turn == 0 && step == 0 && *way < 0. { 240. } else { 0. };
                let distance = first + *way * if turn % 2 == 0 { 7. } else { -6. };
                let events: Vec<_> = change.filter(|_| step == 0).map(|(slot, value)| PageEvent::Set(SlotId(slot), value)).into_iter().collect();
                let snapshot = page.step(&events, &[Scroll { instance, distance }], *surface, host).unwrap();
                asked.forget_rows();
                let [first, second] = captures;
                let [one, two] = [(native, first), (asked, second)].map(|(native, capture)| {
                    let scene = native.proof_scene(&snapshot).unwrap();
                    capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
                    (capture.expose().unwrap(), capture.replayed())
                });
                assert!(one.0 == two.0, "{name} differs in frame {step}");
                assert!(one.0.pixels().any(|pixel| *pixel != one.0[(0, 0)]), "an empty page after {name}");
                assert_eq!(two.1, 0);
                assert!(step < 6 || one.1 >= 2, "{} rows from the frame before after {name}", one.1);
            }
        }
    }
}

#[test]
fn a_row_with_a_path_is_recorded_once() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = kept_page(include_str!("../runtime/tests/fixtures/kept-bubbles.txt"));
    let mut rows = KeptRows::open(&bytes, 0);
    rows.scroll(0.);
    rows.scroll(5.);
    for dark in [true, false] {
        rows.surface.dark = dark;
        let recorded = [1., -1., 1., -1., 1., -1.].map(|distance| {
            rows.scroll(distance);
            rows.presenter.rows[0].recorded(true)
        });
        assert_eq!(recorded, [0, 1, 0, 0, 0, 0]);
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_picture_in_a_row_from_the_frame_before_counts_as_painted() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    let mut rows = KeptRows::open(&bytes, 0);
    rows.surface.viewport.height = 180.;
    let picture = shared_image(90);
    HOST_IMAGES.with_borrow_mut(|host| host.shared = picture);
    let shown = [0., 29., 0.5, 0.5, 0.5].map(|distance| {
        rows.scroll(distance);
        (rows.presenter.rows[0].replayed(), media::tests::take_painted(picture))
    });
    assert_eq!(shown[3..], [(4, true); 2]);
    let (pictures, _) = rows.scroll(1.);
    let mut drawn_again = 0;
    for frame in 0..130 {
        let (shown, _) = rows.scroll(if frame % 2 == 0 { -1. } else { 1. });
        assert!(shown == pictures && media::tests::take_painted(picture), "frame {frame}");
        drawn_again += rows.presenter.rows[0].recorded(false);
    }
    assert_eq!(drawn_again, 4);
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_picture_that_arrives_or_changes_shows_in_a_kept_row() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    let mut rows = KeptRows::open(&bytes, 0);
    let mut before = rows.scroll(0.).0;
    assert_eq!((before.len(), live_host_images()), (2, 0));
    assert_eq!(rows.scroll(5.).0, before);
    for shade in [10, 20] {
        HOST_IMAGES.with_borrow_mut(|host| host.shade = shade);
        rows.surface.resources += 1;
        for distance in [5., 5.] {
            let (shown, asked) = rows.scroll(distance);
            assert!(shown.is_disjoint(&before) && shown.len() >= 5);
            assert_eq!(live_host_images(), asked);
            before = shown;
        }
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_kept_row_can_leave_and_come_back_without_a_leak() {
    let _guard = media::tests::exclusive();
    let bytes = kept_rows_page();
    for (shade, looks) in [(0, 1), (10, 5)] {
        let mut rows = KeptRows::open(&bytes, shade);
        let mut round = || {
            let shown = [5., 240., 5., -5., -240., -5.].map(|distance| rows.scroll(distance).0.len());
            assert!(shown.iter().all(|&shown| shown >= looks) && live_host_images() <= 7);
            (shown, media::count())
        };
        round();
        let second = round();
        for _ in 0..3 {
            assert_eq!(round(), second);
        }
        drop(rows);
        assert_eq!(live_host_images(), 0);
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn an_svg_is_drawn_with_the_stroke_of_its_element() {
    let hex = include_str!("tests/fixtures/svg-stroke.txt").trim_end();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(60., 60., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 60., height: 60. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |now, places: [[u32; 2]; 3]| {
        surface.now = now;
        let snapshot = page.step(&[], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        places.map(|[x, y]| picture.get_pixel(x, y).0[0])
    };
    assert_eq!(shown(0.5, [[10, 6], [30, 6], [50, 6]]), [255, 0, 255], "dash");
    assert_eq!(shown(0.5, [[18, 18], [21, 18], [41, 18]]), [0, 255, 0], "cap");
    assert_eq!(shown(0.5, [[16, 26], [20, 30], [40, 30]]), [0, 255, 255], "join");
    assert_eq!(shown(0.5, [[10, 42], [30, 42], [50, 42]]), [0, 255, 0], "phase");
    assert_eq!(shown(0.5, [[30, 49], [30, 51], [30, 56]]), [0, 255, 255], "width");
}

#[test]
fn same_pixels_after_reusing_rounded_blurred_rows() {
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;
    use std::cell::Cell;
    thread_local! { static ID: Cell<u32> = const { Cell::new(0) }; }
    extern "C" fn supply(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        HostPicture { id: ID.get(), width: 20., height: 40., ..Default::default() }
    }
    let hex = concat!(
        "4c4f4f4d0400030001610577686974650000000201020001020300060400061d0005010a0003280b000350130003102a0002",
        "4d000306001002022700060603000302030403060308030a2801010100010002010003001100050201011000022700061e03",
        "000302030403060308030a030c030e03100312031403160318031a031c031e03200322032403260328032a032c032e033003",
        "32033403360338033a28010001020000010100030001030c00020a0003e8020b0003c80601040500000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let picture = resources::DecodedPicture::rgba(20, 40, &[255, 0, 0, 255].repeat(800)).unwrap();
    ID.set(picture.handle().unwrap());
    loom_host_page_image_source(Some(supply));
    let mut host = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 180., height: 420. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut capture = Capture::open(180., 420., 1.).unwrap();
    let mut errors = 0;
    for distance in [0., 2., 2., 2., 2.] {
        surface.now += 1.;
        let snap = page.step(&[], &[Scroll { instance: 0, distance }], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snap).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let cached = capture.expose().unwrap();
        let mut reference = NativePage::default();
        let fresh = reference.proof_scene(&snap).unwrap();
        let mut screen = Capture::open(180., 420., 1.).unwrap();
        screen.render(fresh.revision(), Input::Runtime(fresh.frame())).unwrap();
        let expected = screen.expose().unwrap();
        let diff = cached.pixels().zip(expected.pixels()).filter(|(a,b)| a != b).count();
        let first = cached.enumerate_pixels().find(|(x,y,c)| *c != expected.get_pixel(*x,*y));
        eprintln!("now={} kept={} diff={diff} first={first:?}", surface.now, snap.display.drawing().unwrap().kept_commands());
        errors += diff;
    }
    loom_host_page_image_source(None);
    assert_eq!(errors, 0);
}

#[test]
fn digit_roll_keeps_the_colors_background_and_inline_picture() {
    use safer_ffi::prelude::char_p;
    use super::super::loom_host_page_inline_media;
    thread_local! { static FRAMES: std::cell::RefCell<Vec<[f64; 4]>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn supply(_: u64, _: u32, _: u32, _: u32, _: char_p::Raw, x: f64, y: f64, width: f64, height: f64, _: bool) {
        FRAMES.with_borrow_mut(|frames| frames.push([x, y, width, height]));
    }
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let shot = |first: &str, last: &str, roll: &str, now: f64| {
        let bytes = scroll_document(&format!(r##"VStack(alignment: .leading) {{ Text(spans: [["text": "{first} ", "color": "#ff0000", "size": 20], ["emoji": "7", "text": "7"], ["text": "{last}", "weight": "bold", "background": "#00ff0080"]]).font(size: 30, design: .monospaced){roll} }}.padding(20)"##));
        let surface = PageSurface { viewport: Size { width: 320., height: 160. }, now, ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut capture = Capture::open(320., 160., 1.).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        (capture.expose().unwrap(), FRAMES.take())
    };
    for host in [false, true] {
        loom_host_page_inline_media(host.then_some(supply));
        let pending = shot("12", "+34", ".roll(pending: true, at: 0)", 0.);
        let half = shot("26", "+08", r#".roll(at: 10, duration: 1, turns: 0, curve: "linear")"#, 10.5);
        let zero = shot("00", "+00", "", 0.);
        let plain = shot("12", "+34", "", 0.);
        let expected = shot("13", "+04", "", 0.);
        loom_host_page_inline_media(None);
        assert!(plain.0 != zero.0);
        if host {
            assert_eq!(pending.1.len(), 1);
            assert!(pending.1[0][2] > 0. && pending.1[0][3] > 0.);
            assert_eq!(pending.1, zero.1);
            assert_eq!(half.1, expected.1);
        }
        assert!(pending.0 == zero.0, "pending host={host}");
        assert!(half.0 == expected.0, "half host={host}");
    }
}

#[test]
fn rolling_digits_stand_where_they_end_in_right_to_left_text() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let shot = |text: &str, roll: &str, now: f64| {
        let bytes = scroll_document(&format!(r##"VStack {{ Text("{text}").font(size: 32, design: .monospaced).color("#ff0000"){roll} }}.padding(20)"##));
        let surface = PageSurface { viewport: Size { width: 320., height: 160. }, now, ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut capture = Capture::open(320., 160., 1.).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    for (before, after) in [("", " הודעות"), ("הודעות ", "")] {
        let text = |digits: &str| format!("{before}{digits}{after}");
        let plain = |digits: &str| shot(&text(digits), "", 0.);
        let half = r#".roll(at: 10, duration: 1, turns: 0, curve: "linear")"#;
        assert!(plain("13") != plain("31"));
        assert!(shot(&text("57"), ".roll(pending: true, at: 0)", 0.) == plain("00"), "pending {before}{after}");
        assert!(shot(&text("26"), half, 10.5) == plain("13"), "half {before}{after}");
        assert!(shot(&text("57"), half, 11.) == plain("57"), "end {before}{after}");
    }
}

#[test]
fn a_roll_on_a_path_draws_only_the_letters_of_the_path() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let shot = |modifiers: &str, now: f64| {
        let bytes = scroll_document(&format!(r##"ZStack {{ Text("2657").font(size: 24).color("#ff0000").frame(width: 200, height: 100){modifiers} }}.padding(20)"##));
        let surface = PageSurface { viewport: Size { width: 320., height: 160. }, now, ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut capture = Capture::open(320., 160., 1.).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let path = ".alongPath(radius: 20, speed: 0)";
    for (roll, now) in [(".roll(pending: true, at: 0)", 0.), (r#".roll(at: 10, duration: 1, turns: 0, curve: "linear")"#, 10.5)] {
        let letters = shot(path, now);
        assert!(shot(roll, now) != shot("", now), "{roll} rolls without a path");
        assert!(shot("", now) != letters, "the path moves the letters");
        assert!(shot(&format!("{path}{roll}"), now) == letters, "{roll} on a path");
    }
}

#[test]
fn a_roll_turns_the_digits_in_and_ends_as_the_plain_text() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d04000c0006616d6f756e740524312e32350770656e64696e67026174066c696e656172086475726174696f6e0574",
        "75726e730563757276650a6d6f6e6f73706163656407236666303030300a746f704c656164696e6700030105020301040300",
        "000201010006010101020003040003040005050c050304060708000203000600010019000328ac0005091200050a1b000302",
        "ad0101000200030200050b0a0003c8010b00035001000100000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 40., 2.).unwrap();
    let mut measure = DesktopMeasurer::new(2.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 40. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |amount: &str, pending, at, now| {
        surface.now = now;
        let state = [StateInput::Text(amount), StateInput::Bool(pending), StateInput::Double(at)];
        let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
        let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
        let moves_on = snapshot.moves_on;
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        (capture.expose().unwrap(), moves_on)
    };
    let (zeros, _) = shown("$0.00", false, 0., 1.);
    let (plain, _) = shown("$1.25", false, 0., 2.);
    let (other, _) = shown("$1.26", false, 0., 3.);
    assert!(shown("$1.25", true, 0., 4.) == (zeros.clone(), false));
    assert!(shown("$1.25", false, 5., 5.) == (zeros.clone(), true));
    let (rolling, moves_on) = shown("$1.25", false, 5., 6.);
    assert!(moves_on && rolling != plain && rolling != zeros);
    assert!((0..80).all(|y| (0..24).all(|x| rolling.get_pixel(x, y) == plain.get_pixel(x, y))));
    assert!(shown("$1.25", false, 5., 7.) == (plain.clone(), false));
    assert!(shown("$1.25", false, 8., 9.).0 == rolling);
    assert!(shown("$1.26", false, 8., 9.1).0 == other);
    assert!(shown("$1.26", false, 8., 9.2).0 == other);
    assert!(shown("$1.25", false, 11., 12.).0 == rolling);
    let mut hosted = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    hosted.set_native_loops();
    let start = [PageEvent::Set(SlotId(2), StateInput::Double(surface.now))];
    let mut native = NativePage::default();
    let mut capture = Capture::open(100., 40., 2.).unwrap();
    let began = surface.now;
    let mut hosted_frame = |elapsed: f64, events: &[PageEvent<'_>]| {
        surface.now = began + elapsed;
        let snapshot = hosted.step(events, &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        (capture.expose().unwrap(), snapshot.moves_on)
    };
    assert!(hosted_frame(0., &start) == (zeros, true));
    assert!(hosted_frame(1., &[]) == (rolling, true));
    let (finished, moves_on) = hosted_frame(2., &[]);
    assert!(!moves_on && finished == plain);
    assert!(hosted_frame(3., &[]) == (plain, false));
}

#[test]
fn a_reveal_of_changing_letters_uses_the_text_underneath() {
    let _guard = media::tests::exclusive();
    let drawn = |text: &str, tracks: &str| {
        let source = format!(r##"ZStack {{ Text("{text}").font(24).background("#ffff00").frame(width: 160, height: 60).keyframes({tracks}, duration: 1).scrub(by: 0.5) }}.frame(width: 200, height: 100)"##);
        let bytes = scroll_document(&source);
        let mut capture = Capture::open_on(200., 100., 1., Some(0xffffffff)).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 200., height: 100. }, renders_frames: true, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let text_instance = snapshot.session.instances().iter().position(|item| item.kind == loom_render::Kind::Text as u8).unwrap();
        let bands = scene.frame().resources.reveal_bands(text_instance as u32).unwrap().map(<[Frame]>::to_vec);
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        (capture.expose().unwrap(), bands)
    };
    let letters = r#"text: ["MMMM", "WWWW"]"#;
    let combined = format!("{letters}, reveal: [0, 4]");
    let hidden = drawn("iiii", "opacity: [0, 0]").0;
    let (plain, bands) = drawn("iiii", "reveal: [0, 4]");
    let part = bands.unwrap().last().copied().unwrap();
    let edge = part.x + part.width;
    let half = format!("{letters}, maskRect: [[0, 0, {edge}, 60], [0, 0, {edge}, 60]]");
    let changed = drawn("iiii", &combined).0;
    let clipped = drawn("iiii", &half).0;
    let empty = drawn("", letters).0;
    let empty_revealed = drawn("", &combined).0;
    assert!(changed != plain);
    assert!(empty != hidden);
    assert_eq!((changed == clipped, empty_revealed == hidden), (true, true));
}

#[test]
fn keyframed_letters_and_their_copies_are_drawn_like_plain_texts() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let pages = [
        concat!(
            "4c4f4f4d06001600072366663030303006636f70696573056375727665086475726174696f6e076f7061636974790773616d",
            "706c65640573696e636504746578740574696d6573017905616c70686105636f6c6f7205636f756e7406636f756e74730773",
            "706163696e6707776569676874730723303066663030066c696e65617201410237650a746f704c656164696e670209020304",
            "05060708090a060b0c0d0e0f100000000000020300060000050019000328120005010a0003500b00033c4800080008010603",
            "04000000000000e03f04000000000000e03f04000000000000e03f0511030406030304030403040603040000000000002940",
            "0400000000000029400400000000000029400603060006010302060203020302051203020603030203000300020302060305",
            "13051405140603030004000000000000e03f03020603030003160316000200030a0003a0010b0003a0010200051501000100",
            "00070000",
        ),
        concat!(
            "4c4f4f4d0400080004776f7264014104646f776e057368616465072366663030303007233030666630300a746f704c656164",
            "696e670003010502030400000000000000000404000000000000f03f00040101000101020101010301010004000000000000",
            "29400601000303000700010019000328120005050a0003500b00033c1601012d01020003000700010019000328120005060a",
            "0003500b00033c160004000000000000e03f2d0103000200030a0003a0010b0003a001020005070200010200000700",
        ),
    ]
    .map(|hex| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<_>>());
    let _guard = media::tests::exclusive();
    for scale in [1., 1.5, 2.] {
        let [mut letters, mut plain] = pages.each_ref().map(|bytes| {
            let mut capture = Capture::open(80., 80., scale).unwrap();
            let mut measure = DesktopMeasurer::new(f64::from(scale));
            let mut surface = PageSurface { viewport: Size { width: 80., height: 80. }, now: 0.5, ..Default::default() };
            surface.grid.backing = f64::from(scale);
            let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let mut native = NativePage::default();
            move |now: f64, events: &[PageEvent<'_>]| {
                surface.now = now;
                let snapshot = page.step(events, &[], surface, &mut measure).unwrap();
                let scene = native.proof_scene(&snapshot).unwrap();
                capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
                capture.expose().unwrap()
            }
        });
        let colored = |image: &image::RgbaImage| [0, 1].map(|channel| image.pixels().any(|pixel| pixel.0[channel] > 60));
        for (index, (now, word, down, shade)) in [(1., "A", 0., 1.), (1.25, "A", 5.5, 0.5), (1.5, "7e", 11., 0.), (1.75, "7e", 11., 0.)].into_iter().enumerate() {
            let state = [StateInput::Text(word), StateInput::Double(down), StateInput::Double(shade)];
            let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
            let (shown, expected) = (letters(now, &[]), plain(1. + index as f64, &events));
            assert_eq!(colored(&shown), [shade > 0., true], "{scale} {now}");
            assert!(shown == expected, "{scale} {now}");
        }
    }
}

#[test]
fn a_blurred_picture_keeps_its_round_corners_and_the_background_of_its_view() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;
    use std::cell::Cell;

    const VECTOR: f64 = 24.;
    thread_local! { static PICTURES: Cell<[u32; 2]> = const { Cell::new([0; 2]) }; }
    extern "C" fn supply(_: char_p::Raw, _: char_p::Raw, width: f64, _: f64, _: f64, _: u32) -> HostPicture {
        let is_vector = width == VECTOR;
        HostPicture { id: PICTURES.get()[usize::from(is_vector)], width: 20., height: 20., ticket: u64::from(is_vector), ..Default::default() }
    }

    let hex = concat!(
        "4c4f4f4d04000800026f6e016201610466696c6c072330306666303001760723666666666666000101010001050100080400",
        "0502070500050300040400071d01007e0005040a0003280b0003281300030c4d0003047f00049a9999999999c93f00040005",
        "1d0005030a0003480b000328110005054d000304000400061d0005067e0005040a0003300b0003281300030c4d0003040001",
        "0004010003140a0003f0010b00035011000507030001020300000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let pictures = [[255, 0, 0, 255], [0, 0, 255, 255]].map(|color| resources::DecodedPicture::rgba(20, 20, &color.repeat(400)).unwrap());
    PICTURES.set([0, 1].map(|at: usize| pictures[at].handle().unwrap()));
    loom_host_page_image_source(Some(supply));
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 120., height: 40. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut capture = Capture::open(120., 40., 1.).unwrap();
    let shots = [(false, 1.), (true, 2.), (true, 2.1)].map(|(is_changed, now)| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_changed))], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let shot = capture.expose().unwrap();
        [(9, 20), (10, 10), (20, 20), (39, 20), (40, 20), (58, 20), (85, 20)].map(|(x, y)| shot.get_pixel(x, y).0)
    });
    loom_host_page_image_source(None);
    let [white, green, red] = [[255; 4], [0, 255, 0, 255], [255, 0, 0, 255]];
    for [side, corner, middle, beside, background, picture, vector] in shots {
        assert_eq!([side, corner, middle], [white, white, red]);
        assert_eq!([beside, background, picture], [white, green, red]);
        assert_ne!(vector, white);
    }
}

#[test]
fn a_glyph_range_fades_between_only_the_visible_parts() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let _guard = media::tests::exclusive();
    let bytes = scroll_document(r##"state text = "AAA111"
        Text(text).font(20).color("#ff0000").glyphRange(0, 3).contentTransition("textMorph")
            .frame(width: 160, height: 40, alignment: .topLeading)"##);
    let mut capture = Capture::open(160., 40., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 160., height: 40. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut show = |now, value: &str| {
        surface.now = now;
        let change = PageEvent::Set(SlotId(0), StateInput::Text(value));
        let snapshot = page.step(&[change], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        let fade = snapshot.display.layers.iter().find_map(|layer| scene.frame().resources.text_parts(layer).ok()?.dissolved);
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        (capture.expose().unwrap(), fade)
    };
    let before = show(1., "AAA111").0;
    let start = show(2., "BBB222").0;
    let (middle, fade) = show(2.06, "BBB222");
    let after = show(3., "BBB222").0;
    assert!(start == before);
    assert!(fade.is_some_and(|p| p > 0. && p < 1.));
    assert!(middle != before && middle != after && before != after);
    show(4., "AAA");
    assert!(show(5., "AAA").0 == before);
    show(6., "BBB");
    assert!(show(6.06, "BBB").0 == middle);
    assert!(show(7., "BBB").0 == after);
}

#[test]
fn a_glyph_range_draws_only_its_part_of_the_text() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let pages = [
        concat!(
            "4c4f4f4d090006000466726f6d02746f0631322020333407236666303030300a746f704c656164696e670000020103000203",
            "c601000103010001010b02000203000400000503190003281200050410050000020003020005050a0003c8010b0003500100",
            "010000070000",
        ),
        concat!(
            "4c4f4f4d090007000466726f6d02746f06313220203334072366663030303009746578744d6f7270680a746f704c65616469",
            "6e670000020103000203c601000103010001010b020002030005000005031900032812000504950005051005000002000302",
            "0005060a0003c8010b0003500100010000070000",
        ),
        concat!(
            "4c4f4f4d090006000466726f6d02746f0631322020333407236666303030300a746f704c656164696e670000020103000203",
            "c601000103010001010b02000203000500000503190003281200050483000210050000020003020005050a0003c8010b0003",
            "500100010000070000",
        ),
    ];
    let _guard = media::tests::exclusive();
    for hex in pages {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut capture = Capture::open(100., 40., 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let mut surface = PageSurface { viewport: Size { width: 100., height: 40. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let mut shown = |from, to| {
            surface.now += 1.;
            let bounds = [(0, from), (1, to)].map(|(slot, unit)| PageEvent::Set(SlotId(slot), StateInput::Int(unit)));
            let snapshot = page.step(&bounds, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        let [whole, left, right, none, back] = [(0, 99), (0, 3), (3, 6), (3, 3), (-9, 99)].map(|(from, to)| shown(from, to));
        let inked = |image: &image::RgbaImage| image.pixels().any(|p| p.0[0] != 0);
        assert!(inked(&left) && inked(&right) && !inked(&none));
        assert!(whole.pixels().zip(left.pixels()).zip(right.pixels()).all(|((whole, left), right)| {
            whole == left && right.0[0] == 0 || whole == right && left.0[0] == 0
        }));
        assert!(whole == back);
    }
}

#[test]
fn a_change_in_a_see_through_group_is_as_strong_as_the_group() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let boxes = concat!(
        "4c4f4f4d06000c000573686f776e08737472656e6774680142014107233030666630300723666630303030046661646505637572",
        "7665086475726174696f6e066c696e656172072366666666666601020809000201010204000000000000f03f0003010100050100",
        "080400050307050005040101010009110003110005050a0003280b000328001300000100110003110005060a0003280b00032800",
        "13000001020f0001260100020103020002950005072b000800050a030201040300060001011200050b0a0003280b000328950005",
        "072b000800050a030200010001010003000205060200011601020107080000070000",
    );
    let turned = concat!(
        "4c4f4f4d06000a000573686f776e08737472656e6774680723303066663030072366663030303001410466616465056375727665",
        "086475726174696f6e066c696e656172010207080002010102030200020101000101010009110003110005030a0003200b000320",
        "001300000100110003110005040a0003180b00031800030003000005051900031a2f00033c000100010100030402020313000001",
        "040f0001260100020105020002950005062b0008000509030201060200030a0003500b0003281601010107080000070000",
    );
    let _guard = media::tests::exclusive();
    for (hex, strengths) in [(boxes, &[(0.5, 0.5), (1., 0.5), (0.5, 1.)][..]), (turned, &[(0.5, 0.5), (1., 0.5)])] {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let halfway = |before: f64, after: f64| {
            let mut capture = Capture::open(40., 20., 1.).unwrap();
            let mut surface = PageSurface { viewport: Size { width: 40., height: 20. }, ..Default::default() };
            let mut measure = DesktopMeasurer::new(1.);
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let mut native = NativePage::default();
            let mut show = |is_changed, strength, now| {
                surface.now = now;
                let events = [PageEvent::Set(SlotId(0), StateInput::Bool(is_changed)), PageEvent::Set(SlotId(1), StateInput::Double(strength))];
                let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
                let scene = native.proof_scene(&snapshot).unwrap();
                capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
                capture.expose().unwrap()
            };
            show(false, before, 1.);
            show(true, after, 2.);
            show(true, after, 2.5)
        };
        let whole = halfway(1., 1.);
        assert!(whole.get_pixel(14, 8).0[..2].iter().all(|&side| side > 50));
        for &(before, after) in strengths {
            let shown = halfway(before, after);
            for (x, y, pixel) in whole.enumerate_pixels() {
                let other = shown.get_pixel(x, y);
                let near = (0..3).all(|at| (f64::from(pixel[at]) * after - f64::from(other[at])).abs() <= 1.);
                assert!(near, "{before} to {after} at {x} {y}: {pixel:?} {other:?}");
            }
        }
    }
}

#[test]
fn an_old_swap_side_does_not_show_new_content_when_its_group_becomes_opaque() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000b000573686f776e08737472656e6774680723303030306666072366663030303007233030666630300a746f704c65",
        "6164696e670466616465056375727665086475726174696f6e066c696e65617201020809000201010204000000000000f03f000201",
        "01000101010009110003110005030a0003280b00032800110003110005040a0003280b000328001300000101110003110005050a00",
        "03140b0003280013000001030f0001260100020204020005020005060a0003280b000328950005072b000800050a03020105010001",
        "01000300020006020004020005060a0003500b0003281601010107080000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let swap = |before: f64, after: f64| {
        let mut capture = Capture::open(40., 20., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 20. }, ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let mut show = |is_changed, strength, now| {
            surface.now = now;
            let events = [PageEvent::Set(SlotId(0), StateInput::Bool(is_changed)), PageEvent::Set(SlotId(1), StateInput::Double(strength))];
            let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        show(false, before, 1.);
        [show(true, after, 2.), show(true, after, 2.5)]
    };
    let [whole_start, whole_half] = swap(1., 1.);
    let [opaque_start, opaque_half] = swap(0.5, 1.);
    assert_eq!(whole_start.get_pixel(10, 10).0, [0, 0, 255, 255]);
    assert_eq!(whole_start.get_pixel(25, 10).0, [0, 255, 0, 255]);
    assert_eq!(whole_start.get_pixel(35, 10).0, [0, 0, 0, 255]);
    assert_eq!(whole_half.get_pixel(25, 10).0, [175, 80, 0, 255]);
    assert_eq!(whole_half.get_pixel(35, 10).0, [175, 0, 0, 255]);
    for (moment, expected, shown) in [("start", &whole_start, &opaque_start), ("half", &whole_half, &opaque_half)] {
        for (x, y, pixel) in expected.enumerate_pixels() {
            assert_eq!(pixel, shown.get_pixel(x, y), "{moment} at {x} {y}");
        }
    }
}

#[test]
fn letters_that_stay_fade_only_between_spans_and_a_plain_text() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000f00016905776f7264730474657874044275792006776569676874046d696c6b04626f6c64036a616d046d6f6e6f",
        "0742757920746561084275792073616c74072366666666666609746578744d6f7270680a746f704c656164696e67030103020305",
        "02090300020103000206050602080005040801050605070602080005040801050805070601080201050a06010800050b06000001",
        "03010101000400010300077d0100190003281200050c9500050d0a0003f0010b00033c0200050e00000000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let change = |from: i64, to: i64| {
        let mut capture = Capture::open(120., 30., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 120., height: 30. }, ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let mut show = |words, now| {
            surface.now = now;
            let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Int(words))], &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        show(from, 1.);
        let before = show(from, 2.);
        show(to, 3.);
        [before, show(to, 3.1)]
    };
    let light = |image: &image::RgbaImage| image.enumerate_pixels().filter(|(x, ..)| *x < 20).map(|(.., pixel)| u32::from(pixel[0])).sum::<u32>();
    let [milk, jam, tea, salt, nothing] = [0, 1, 2, 3, 4];
    for (from, to, stays) in [(milk, jam, true), (tea, salt, true), (milk, tea, false), (tea, milk, false)] {
        let [before, during] = change(from, to).map(|image| light(&image));
        assert!(before > 1000);
        assert_eq!(during == before, stays, "{from} to {to}: {before} {during}");
    }
    for (from, stands) in [(milk, true), (tea, false)] {
        let [before, during] = change(from, nothing);
        assert!(light(&during) > 0 && light(&during) < light(&before));
        let is_inside = during.enumerate_pixels().all(|(x, y, pixel)| pixel[0] <= before.get_pixel(x, y)[0]);
        assert_eq!(is_inside, stands, "{from}");
    }
}

const CHANGING_NOTE: &str = concat!(
    "4c4f4f4d04000a000473746570056d6f766573076174206e696e650d61742061626f7574206e696e65046e6f746504746578",
    "7404686f73740367656e09746578744d6f7270680002010300020200020b0100000300060508060005030707000504000505",
    "01000c030607080b010501010804000509070500050000010300047d01009501010a000398020b000358000000000700",
);

fn changing_note() -> Vec<u8> {
    let hex = CHANGING_NOTE;
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn registering_text_waits_for_a_layout_before_remeasuring_a_row() {
    use loom_render::page_text::host_text::{HostTextEntry, HostTextLayout};

    let _guard = media::tests::exclusive();
    let surface = PageSurface { viewport: Size { width: 140., height: 44. }, now: 1., ..Default::default() };
    let mut measure = DesktopMeasurer::new(1.);
    let bytes = changing_note();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let layout = || HostTextEntry::Ready(HostTextLayout {
        size: Size { width: 130., height: 40. }, baseline: None, lines: 1, steps: Vec::new(),
    });

    assert!(page.set_host_texts(&["note"]).is_empty());
    page.step(&[], &[], surface, &mut measure).unwrap();
    assert_eq!(page.needed_host_texts(), &[("note".to_owned(), 0)]);
    assert_eq!(page.put_host_text_layouts(vec![("note".into(), 0, layout())]).len(), 1);
    page.step(&[], &[], surface, &mut measure).unwrap();
    assert!(page.needed_host_texts().is_empty());
    assert!(page.set_host_texts(&["note", "next"]).is_empty());
    assert_eq!(page.set_host_texts(&["next"]).len(), 1);
    page.put_host_text_layouts(vec![("note".into(), 0, layout())]);
    assert_eq!(page.set_host_texts(&["note", "next"]).len(), 1);
}

#[test]
fn a_selection_shows_in_a_text_that_moves_its_letters() {
    use loom_render::{
        page_text::host_text::{HostTextEntry, HostTextFont, HostTextLayout, HostTextPiece, HostTextStep},
        runtime::{PageEvent, SlotId, StateInput},
    };

    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(140., 44., 1.).unwrap();
    let surface = PageSurface { viewport: Size { width: 140., height: 44. }, now: 1., ..Default::default() };
    let mut measure = DesktopMeasurer::new(1.);
    let bytes = changing_note();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    page.set_host_texts(&["note"]);
    page.step(&[PageEvent::Set(SlotId(1), StateInput::Bool(true))], &[], surface, &mut measure).unwrap();
    let font = HostTextFont { family: String::new(), size: 13., weight: 400., features: String::new() };
    let piece = HostTextPiece { text: "at nine".into(), font, kern: 0., flags: 0, color: Some([1.; 4]), ink_changes: Vec::new(), x: 0., baseline: 14. };
    let layout = HostTextLayout { size: Size { width: 130., height: 40. }, baseline: None, lines: 1, steps: vec![HostTextStep::Letters(piece)] };
    page.put_host_text_layouts(vec![("note".into(), 0, HostTextEntry::Ready(layout))]);
    let mut native = NativePage::default();
    let marked = Frame { x: 0., y: 2., width: 60., height: 16. };
    let [plain, selected, cleared] = [false, true, false].map(|selects| {
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let text = snapshot.session.instances().iter().find(|instance| instance.kind == loom_render::Kind::Text as u8).unwrap().identity;
        let range = loom_render::page_text::MarkedText { from: 0, to: 7, color: 0x0000_ffff, stamp: 0 };
        page.mark_text(selects.then_some((text, range)), if selects { vec![marked] } else { Vec::new() });
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    });
    let blue = |image: &image::RgbaImage| image.pixels().filter(|pixel| pixel[2] > 200 && pixel[0] < 50).count();
    assert_eq!(blue(&plain), 0);
    assert!(blue(&selected) > 400, "{}", blue(&selected));
    assert!(cleared == plain);
}

#[test]
fn hidden_words_that_the_app_has_laid_out_are_moving_dust() {
    use loom_render::page_text::host_text::{HostTextEntry, HostTextLayout, HostTextStep};

    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(140., 44., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 140., height: 44. }, now: 1., ..Default::default() };
    let mut measure = DesktopMeasurer::new(1.);
    let bytes = changing_note();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    page.set_host_texts(&["note"]);
    let cover = HostTextStep::Cover { rect: Frame { x: 0., y: 0., width: 120., height: 40. }, color: Some([1., 0., 0., 1.]) };
    let layout = HostTextLayout { size: Size { width: 130., height: 40. }, baseline: None, lines: 1, steps: vec![cover] };
    page.put_host_text_layouts(vec![("note".into(), 0, HostTextEntry::Ready(layout))]);
    let mut native = NativePage::default();
    let [first, second] = [2., 2.5].map(|now| {
        surface.now = now;
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    });
    for image in [&first, &second] {
        let red = image.pixels().filter(|pixel| pixel[0] > 40 && pixel[1] < 40 && pixel[2] < 40).count();
        assert!((200..3600).contains(&red), "{red} of 4800");
    }
    assert!(first != second);
    assert!(page.snapshot().unwrap().display.drawing().unwrap().next_wake().is_some());
    page.set_host_texts(&[]);
    surface.now = 3.;
    let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
    assert!(snapshot.display.drawing().is_none());
}

#[test]
fn replacing_a_hosted_layout_settles_its_words_while_the_same_registration_keeps_moving() {
    use loom_render::{
        page_text::host_text::{HostTextEntry, HostTextFont, HostTextLayout, HostTextPiece, HostTextStep},
        runtime::{PageEvent, SlotId, StateInput},
    };

    let _guard = media::tests::exclusive();
    let bytes = scroll_document(r#"state text = []
        Text(spans: text).contentTransition("textMorph")"#);
    let mut surface = PageSurface { viewport: Size { width: 140., height: 44. }, ..Default::default() };
    let mut measure = DesktopMeasurer::new(1.);
    let mut capture = Capture::open(140., 44., 1.).unwrap();
    for (name, generation) in [("note", 2), ("next", 1)] {
        surface.now = 0.;
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        page.set_host_texts(&["note", "next"]);
        let mut show = |now, id: &str, version, text: &str| {
            surface.now = now;
            let fields = [("gen", StateInput::Int(version)), ("host", StateInput::Text(id)), ("text", StateInput::Text(text))];
            let spans = [StateInput::Record(&fields)];
            let events = [PageEvent::Set(SlotId(0), StateInput::List(&spans))];
            let font = HostTextFont { family: String::new(), size: 13., weight: 400., features: String::new() };
            let piece = HostTextPiece { text: text.into(), font, kern: 0., flags: 0, color: Some([1.; 4]), ink_changes: Vec::new(), x: 0., baseline: 14. };
            let layout = HostTextLayout {
                size: Size { width: 130., height: 40. }, baseline: None, lines: 1, steps: vec![HostTextStep::Letters(piece)],
            };
            page.put_host_text_layouts(vec![(id.into(), version, HostTextEntry::Ready(layout))]);
            let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        let old = show(1., "note", 0, "at nine");
        let start = show(2., "note", 1, "at about nine");
        let moving = show(2.06, "note", 1, "at about nine");
        let replaced = show(2.1, name, generation, "at about nine");
        let settled = show(3., name, generation, "at about nine");
        assert!(old == start && moving != old && moving != settled);
        assert!(replaced == settled, "{name} {generation}");
    }
}

#[test]
fn a_changed_text_that_the_app_has_laid_out_moves_its_letters() {
    use loom_render::{
        page_text::host_text::{HostTextEntry, HostTextFont, HostTextLayout, HostTextPiece, HostTextStep},
        runtime::{PageEvent, SlotId, StateInput},
    };

    let bytes = changing_note();
    let _guard = media::tests::exclusive();
    let piece = |text: &str, weight: f64, x: f64, baseline: f64, color| {
        let font = HostTextFont { family: String::new(), size: 13., weight, features: String::new() };
        HostTextStep::Letters(HostTextPiece { text: text.into(), font, kern: 0., flags: 0, color, ink_changes: Vec::new(), x, baseline })
    };
    let layout = |steps| HostTextEntry::Ready(HostTextLayout { size: Size { width: 130., height: 40. }, baseline: None, lines: 2, steps });
    let [white, red] = [Some([1.; 4]), Some([1., 0., 0., 1.])];
    let last = |image: &image::RgbaImage| image.enumerate_pixels().filter(|(.., pixel)| pixel[0] > 100).map(|(x, ..)| x).max().unwrap();
    let show = |old: Vec<HostTextStep>, new: Vec<HostTextStep>, moves: bool, reduces_motion: bool| {
        let mut capture = Capture::open(140., 44., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 140., height: 44. }, reduces_motion, ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        page.set_host_texts(&["note"]);
        let mut layouts = [Some(old), Some(new)];
        let mut native = NativePage::default();
        [(0, 1.), (0, 2.), (1, 3.), (1, 3.06), (1, 3.12), (1, 5.)].map(|(step, now)| {
            surface.now = now;
            page.step(&[PageEvent::Set(SlotId(0), StateInput::Int(step)), PageEvent::Set(SlotId(1), StateInput::Bool(moves))], &[], surface, &mut measure).unwrap();
            if let Some(steps) = layouts[step as usize].take() {
                page.put_host_text_layouts(vec![("note".into(), step, layout(steps))]);
            }
            let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        })
    };
    let [old, new] = ["at nine", "at about nine"].map(|text| move || vec![piece(text, 400., 0., 14., white)]);
    let [_, before, start, first, second, after] = show(old(), new(), true, false);
    assert!(last(&after) > last(&before) + 20);
    assert_eq!(last(&start), last(&before));
    assert!(last(&before) < last(&first) && last(&first) < last(&second) && last(&second) < last(&after));
    for (moves, reduces_motion) in [(false, false), (true, true)] {
        let [_, still, start, .., rest] = show(old(), new(), moves, reduces_motion);
        assert!(still == before && start == after && rest == after, "{moves} {reduces_motion}");
    }

    let marked = |mut steps: Vec<HostTextStep>| {
        steps.push(HostTextStep::Fill { rect: loom_render::Frame { x: 0., y: 20., width: 40., height: 3. }, color: red });
        steps
    };
    let ink = |picture: &image::RgbaImage| picture.pixels().map(|p| u32::from(p[0].saturating_sub(p[1]))).sum::<u32>();
    let [_, before, start, middle, gone, end] = show(marked(old()), new(), true, false);
    assert!(ink(&before) > 80 * 255);
    assert_eq!(ink(&start), ink(&before));
    assert!(0 < ink(&middle) && ink(&middle) < ink(&start));
    assert!(gone == second);
    assert_eq!(ink(&end), 0);
    let [_, _, start, waiting, middle, end] = show(old(), marked(new()), true, false);
    assert!(waiting == first);
    assert_eq!(ink(&start), 0);
    assert!(0 < ink(&middle) && ink(&middle) < ink(&end));
    assert_eq!(ink(&end), ink(&before));

    let styled = || {
        vec![
            piece("Ada: ", 600., 0., 14., red),
            piece("some words", 400., 34., 14., white),
            piece("\u{5e9}\u{5dc}\u{5d5}\u{5dd} (1)", 400., 0., 32., white),
        ]
    };
    let [.., moving] = show(old(), styled(), true, false);
    let [.., still] = show(old(), styled(), false, false);
    assert!(moving == still);

    let long = |word: &str| {
        let line = format!("{word} ").repeat(16);
        (0..12).map(|line_index| piece(&line, 400., 0., 14. + 6. * f64::from(line_index), white)).collect::<Vec<_>>()
    };
    let [_, before, _, first, second, after] = show(long("word"), long("other"), true, false);
    let [.., still] = show(long("word"), long("other"), false, false);
    assert!(before != first && first != second && second != after);
    assert!(after == still);

    let words = |second: &str, x: f64| vec![piece("at", 400., 0., 14., white), piece(second, 400., x, 14., white)];
    let spaced = vec![piece("at ", 400., 0., 14., white), piece("nine", 400., 50., 14., white)];
    let [_, before, start, first, _, after] = show(words("nine", 14.), spaced, true, false);
    assert!(last(&after) > last(&before) + 20);
    assert_eq!(last(&start), last(&before));
    assert!(last(&before) < last(&first) && last(&first) < last(&after));

    let restyled = vec![piece("at", 400., 0., 14., white), piece("ni", 600., 14., 14., red), piece("ne", 400., 26., 14., white)];
    let [_, before, start, .., after] = show(words("nine", 14.), restyled, true, false);
    assert!(before != start && start == after);

    let message = |word: &str, second: f64| {
        let half = "word ".repeat(2);
        let mut steps: Vec<_> = (0..40)
            .flat_map(|line| [(0., 400.), (second, 600.)].map(|(x, weight)| piece(&half, weight, x, 14. + 12. * f64::from(line), white)))
            .collect();
        steps.push(piece(word, 400., 0., 494., white));
        steps
    };
    let [_, before, start, first, _, after] = show(message("one", 68.), message("sixth", 74.), true, false);
    assert!(start == before && before != first && first != after);
}

#[test]
fn a_view_leaves_inside_a_see_through_or_blurred_container() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040008000573686f776e08737472656e67746804736f6674072330306666303007236666303030300e7c666164652f31",
        "2f6c696e6561720a746f704c656164696e67000301020204000000000000e03f0303000003010100010101010102000611000311",
        "0005040a0003500b00035000110004110005050a0003280b000328330005060013000001010f0001260100010202000302000507",
        "1601014d01020200030200010200050701040500000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let leave = |before: [f64; 2], last: [f64; 2], after: [f64; 2]| {
        let mut capture = Capture::open(40., 40., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut shown = |is_shown, [strength, soft]: [f64; 2], now| {
            surface.now = now;
            let state = [StateInput::Bool(is_shown), StateInput::Double(strength), StateInput::Double(soft)];
            let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            [picture.get_pixel(8, 8).0, picture.get_pixel(32, 32).0].map(|[r, g, b, _]| [r, g, b])
        };
        shown(true, before, 1.);
        shown(true, last, 2.);
        shown(false, after, 3.);
        [shown(false, after, 3.5), shown(false, after, 4.5)]
    };
    let near = |shown: [[[u8; 3]; 2]; 2], expected: [[[u8; 3]; 2]; 2]| {
        let colors = shown.as_flattened().as_flattened().iter().zip(expected.as_flattened().as_flattened());
        assert!(colors.into_iter().all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (half, whole) = ([0, 128, 0], [0, 255, 0]);
    near(leave([0.5, 0.], [0.5, 0.], [0.5, 0.]), [[[64, 64, 0], half], [half, half]]);
    near(leave([0.5, 0.], [0.5, 0.], [1., 0.]), [[[128, 128, 0], whole], [whole, whole]]);
    near(leave([1., 0.], [1., 0.], [0.5, 0.]), [[[64, 64, 0], half], [half, half]]);
    near(leave([1., 1.], [1., 1.], [1., 1.]), [[[128, 128, 0], whole], [whole, whole]]);
    near(leave([1., 1.], [1., 1.], [1., 0.]), [[[128, 128, 0], whole], [whole, whole]]);
    for before in [[0.5, 0.], [1., 1.]] {
        near(leave(before, [1., 0.], [1., 0.]), [[[128, 128, 0], whole], [whole, whole]]);
    }
}

#[test]
fn a_picture_plays_on_under_the_opacity_blend_blur_and_corners_of_a_view_that_leaves() {
    for scale in [1., 2.] {
        leaving_pictures(scale);
    }
}

fn leaving_pictures(scale: f32) {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    use media::named_pictures::{HostPicture, loom_host_page_media_source};
    use safer_ffi::prelude::char_p;
    use std::cell::Cell;

    thread_local! { static HANDLE: Cell<u32> = const { Cell::new(0) }; }
    extern "C" fn answer(_: char_p::Raw, _: char_p::Raw, width: f64, height: f64, _: f64, _: u32) -> HostPicture {
        HostPicture { id: HANDLE.get(), width, height, ..Default::default() }
    }

    let hex = include_str!("tests/fixtures/leaving-pictures.txt").trim_end();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 20., scale).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 100., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let filled = |color: [u8; 4]| resources::DecodedPicture::rgba(2, 2, &color.repeat(4)).unwrap();
    let pictures = [filled([255, 0, 0, 255]), filled([0, 0, 255, 255])];
    let [red, blue] = pictures.each_ref().map(|picture| picture.handle().unwrap());
    loom_host_page_media_source(Some(answer));
    let mut shown = |is_shown, handle, now| {
        HANDLE.set(handle);
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene_with_slots(&snapshot, |_| Ok(())).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        let pixel = |x: f32| picture.get_pixel((x * scale) as u32, (10. * scale) as u32).0;
        assert!(pixel(60.)[1] > pixel(70.)[1], "the blurred edge at {scale}x");
        [10., 30., 50., 70., 90.].map(|x| {
            let [red, _, blue, _] = pixel(x);
            if blue > red { "blue" } else { "red" }
        })
    };
    assert_eq!(shown(true, red, 1.), ["red"; 5]);
    assert_eq!(shown(false, red, 2.), ["red"; 5]);
    assert_eq!(shown(false, blue, 2.5), ["blue"; 5], "plain, opacity, blend, blur, corners, {scale}x");
    loom_host_page_media_source(None);
}

#[test]
fn a_view_leaves_inside_a_small_or_turned_container() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040008000573686f776e0473697a6505616e676c65072330306666303007236666303030300e7c666164652f312f6c69",
        "6e6561720a746f704c656164696e67000301020204000000000000e03f0304000000000000e03f00030101000101010101020006",
        "110003110005040a0003500b00035000110004110005050a0003280b000328330005060013000001010f00012601000102020005",
        "020005070a0003500b0003502e01012f0102020003020003020005070a0003500b00035001040500000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let leave = |before: [f64; 2], last: [f64; 2], after: [f64; 2]| {
        let mut capture = Capture::open(40., 40., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut shown = |is_shown, [size, angle]: [f64; 2], now| {
            surface.now = now;
            let state = [StateInput::Bool(is_shown), StateInput::Double(size), StateInput::Double(angle)];
            let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            [[4, 4], [13, 13], [27, 13], [36, 4], [27, 27]].map(|[x, y]| picture.get_pixel(x, y).0).map(|[r, g, b, _]| [r, g, b])
        };
        shown(true, before, 1.);
        shown(true, last, 2.);
        shown(false, after, 3.);
        shown(false, after, 3.5)
    };
    let (none, half, whole) = ([0; 3], [128, 128, 0], [0, 255, 0]);
    let near = |shown: [[u8; 3]; 5], expected: [[u8; 3]; 5]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (small, large) = ([none, half, whole, none, whole], [half, half, whole, whole, whole]);
    let (small_turned, large_turned) = ([none, whole, half, none, whole], [whole, whole, half, half, whole]);
    near(leave([0.5, 0.], [0.5, 0.], [0.5, 0.]), small);
    near(leave([0.5, 0.], [0.5, 0.], [1., 0.]), large);
    near(leave([1., 0.], [1., 0.], [0.5, 0.]), small);
    near(leave([0.5, 0.], [1., 0.], [1., 0.]), large);
    near(leave([1., 90.], [1., 90.], [1., 90.]), large_turned);
    near(leave([0.5, 90.], [0.5, 90.], [0.5, 90.]), small_turned);
    near(leave([0.5, 0.], [0.5, 0.], [1., 90.]), large_turned);
    near(leave([1., 90.], [1., 90.], [0.5, 0.]), small);
}

#[test]
fn a_tilted_wallpaper_keeps_its_blended_pattern_on_the_window() {
    let _guard = media::tests::exclusive();
    let paint = |pattern: &str, turn: &str, child: &str, shade| {
        let wall = format!(r##"Rect().gradient(colors: ["#6080a0", "#6080a0"], type: "wallpaper"{pattern}).frame(width: 120, height: 100)"##);
        let view = if child.is_empty() { wall } else { format!("ZStack {{ {wall}{child} }}") };
        let bytes = scroll_document(&format!("ZStack {{ {view}{turn} }}.frame(width: 160, height: 120)"));
        let surface = PageSurface { viewport: Size { width: 160., height: 120. }, ..Default::default() };
        let mut capture = Capture::open(160., 120., 1.).unwrap();
        let shared = if shade == 0 { 0 } else { shared_image(shade) };
        HOST_IMAGES.set(HostImages { shared, ..Default::default() });
        media::named_pictures::loom_host_page_image_source(Some(host_image));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        media::named_pictures::loom_host_page_image_source(None);
        capture.expose().unwrap()
    };
    let turn = r#".rotation3D(30, axis: "y")"#;
    let stars = r#", pattern: "stars""#;
    let absent = r#", pattern: "missing""#;
    let missing = paint(absent, turn, "", 0);
    let shown = paint(stars, turn, "", 255);
    assert!(shown != missing);
    for image in [&shown, &missing] {
        let background = image.get_pixel(0, 60);
        let width = (0..160).filter(|&x| image.get_pixel(x, 60) != background).count();
        assert!((103..=105).contains(&width), "{width}");
    }
    assert!(missing != paint("", turn, "", 0));
    let rotated = ".rotation(20)";
    assert!(paint(absent, turn, rotated, 0) == paint("", turn, rotated, 0));
}

#[test]
fn a_tilted_group_blurs_at_its_projected_scale() {
    let bytes = kept_page(concat!(
        "4c4f4f4d060008000723333339396666072366663838303004617869730b70657273706563746976650576616c756501790a6261",
        "636b67726f756e640103030405000000000004110003110005010a0003780b00035000110003110005020a00033c0b0003280002",
        "00024d0003044e000800050603e80703500200010200030a0003f0010b0003b401110005070102030000070000",
    ));
    let _guard = media::tests::exclusive();
    for (scale, expected) in [(1u32, [81, 229]), (2, [64, 206])] {
        let mut capture = Capture::open(120., 90., scale as f32).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 120., height: 90. }, now: 1., ..Default::default() };
        surface.grid.backing = scale as f64;
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
        let mut native = NativePage::default();
        let snapshot = page.snapshot().unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        let picture = capture.render_checkpoint(&mut CaptureHistory::default(), scene.revision(), scene.frame()).unwrap().unwrap();
        let red = |y: u32| picture.get_pixel(60 * scale, y * scale).0[0];
        assert_eq!([red(32), red(36)], expected, "{scale}x");
    }
}

#[test]
fn the_layer_of_a_tilted_card_is_as_large_as_in_swift() {
    let hex = concat!(
        "4c4f4f4d06000800072330303030666607236666303030300a746f704c656164696e6704617869730b7065727370656374697665",
        "0576616c756501590103040506000000000009110003110005010a0003ec040b0003a80500110005110005020a0003640b000364",
        "2c0003142d00031400020006020005030a0003a0010b0003a0014e000800050703a00603e80269000398026700039c0401011100",
        "05110005020a0003640b0003642c0003142d00031400020006020005030a0003a0010b0003a0014e000800050703a00603e80269",
        "00031e6700039c040103110003110005020a000390030b0003f20100020006020005030a000390030b0003f2014e000800050703",
        "a0060350690003c7016700031401050200060a0003c8010b0003b401020005032a00026900039003670003000106020003020005",
        "030a0003ec040b0003a8050400020407080000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(310., 340., 1.).unwrap();
    let surface = PageSurface { viewport: Size { width: 310., height: 340. }, now: 1., ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let snapshot = page.step(&[], &[], surface, &mut host).unwrap();
    let scene = native.proof_scene(&snapshot).unwrap();
    capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
    let picture = capture.expose().unwrap();
    let red = |x, y| picture.get_pixel(x, y).0[0];
    assert_eq!([red(170, 279), red(45, 279)], [102, 32], "a card on its back");
    assert_eq!([red(200, 9), red(201, 9)], [26, 11], "a card of which a clip leaves the far half");
}

#[test]
fn a_view_leaves_inside_a_container_that_leans_back() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000a000573686f776e07233030666630300e7c666164652f312f6c696e65617207236666303030300a746f704c6561",
        "64696e6704617869730b70657273706563746976650576616c756501590103060708000101020001010100000f11000411000502",
        "0a0003140b000328330005030013000001000f00012601000101110003110005040a0003080b00030800020004020005050a0003",
        "280b0003284e000800050903a00603e802020203110004110005020a0003140b000328330005030013000001050f000126010001",
        "06110003110005040a0003080b00030800020005020005050a0003280b0003284e000800050903a00603786900033c0207081100",
        "04110005020a0003140b0003283300050300130000010a0f0001260100010b020005020005050a0003280b0003284e0008000509",
        "03a00603e80269000378010c020003020005050a0003a0010b0003280304090d0e0000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(80., 20., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 80., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [5, 15, 33, 37, 43, 65, 75].map(|x| picture.get_pixel(x, 10).0).map(|[r, g, b, _]| [r, g, b])
    };
    let near = |shown: [[u8; 3]; 7], expected: [[u8; 3]; 7]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (none, green) = ([0; 3], |by| [0, by, 0]);
    shown(true, 1.);
    near(shown(true, 2.), [none, green(255), none, green(255), none, none, green(255)]);
    shown(false, 3.);
    near(shown(false, 3.5), [none, green(128), none, green(128), none, none, green(128)]);
}

#[test]
fn a_child_outside_the_window_still_casts_its_groups_shadow_inside() {
    let bytes = kept_page(concat!(
        "4c4f4f4d0600090004626c756505636f6c6f72076f70616369747904706174680672616469757301780372656407236161616161",
        "6101050203040506000000000003110003110005010a0003380b000338000200024c0008000507030201030603172c0003960101",
        "000200030a0003f0010b0003b401110005080101020000070000",
    ));
    let _guard = media::tests::exclusive();
    let surface = PageSurface { viewport: Size { width: 120., height: 90. }, dark: true, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
    let snapshot = page.snapshot().unwrap();
    for scale in [1, 2] {
        let mut capture = Capture::open(120., 90., scale as f32).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let picture = capture.render_checkpoint(&mut CaptureHistory::default(), scene.revision(), scene.frame()).unwrap().unwrap();
        let pixel = |x| picture.get_pixel(x * scale, 45 * scale).0;
        assert_eq!(pixel(60), [170, 170, 170, 255]);
        assert_eq!(pixel(117), [255, 69, 58, 255], "shadow at {scale}x");
    }
}

#[test]
fn a_view_leaves_with_the_shadow_and_the_effect_of_its_container() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d060010000573686f776e07233030666630300e7c666164652f312f6c696e65617207236666303030300a746f704c6561",
        "64696e6705636f6c6f72076f70616369747904706174680672616469757301780179072330303030666604617267730576616c75",
        "6509677261797363616c650206060708090a0b020d0e000101020001010100000f110004110005020a0003140b00032833000503",
        "0013000001000f00012601000101110003110005040a0003080b00030800020004020005050a0003140b0003284c000800050c03",
        "0201030003280300020203110004110005020a0003140b000328330005030013000001050f00012601000106110003110005040a",
        "0003080b00030800020005020005050a0003140b0003288700080106010302050f6900035a020708110004110005020a0003140b",
        "0003283300050300130000010a0f0001260100010b020005020005050a0003140b0003284c000800050c03020103000314030069",
        "000378010c020003020005050a0003a0010b0003280304090d0e0000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(80., 20., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 80., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [7, 27, 52, 65, 75].map(|x| picture.get_pixel(x, 10).0).map(|[r, g, b, _]| [r, g, b])
    };
    let near = |shown: [[u8; 3]; 5], expected: [[u8; 3]; 5]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (green, blue) = ([0, 255, 0], [0, 0, 255]);
    shown(true, 1.);
    near(shown(true, 2.), [green, blue, [182; 3], green, blue]);
    shown(false, 3.);
    near(shown(false, 3.5), [[0, 128, 0], [0, 0, 128], [91; 3], [0, 128, 0], [0, 0, 128]]);
}

#[test]
fn a_path_that_fades_in_as_its_parent_leaves_keeps_the_rounded_clip() {
    use loom_render::runtime::PageEvent;
    let _guard = media::tests::exclusive();
    let hex = concat!(
        "4c4f4f4d050007000473686f7705626c61636b08666164652f302e34077c666164652f3103616464",
        "0464726f70000101010003010100010002010001020100000101000002071100030a0003280b0003",
        "2812000502001d0003700003000a0003280b000328000200013300050301010200050a0003280b00",
        "0328130003142a000233000504010213000001030f000126010001040200020a0003280b00032802",
        "0005060205000006000100070001000000a0410000a04100000000000000000000a0410000a04105",
        "0004000101040600000000000000000000a04100000000000000000000a041000000000001000000",
        "00803f0000040001ffffffff0000803f00",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut capture = Capture::open(20., 20., 1.).unwrap();
    let surface = PageSurface { viewport: Size { width: 20., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut show = |now, events: &[PageEvent<'_>]| {
        let snapshot = page.step(events, &[], PageSurface { now, ..surface }, &mut host).unwrap();
        let scene = native.proof_scene_with_slots(&snapshot, |_| Ok(())).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [0, 5].map(|at| picture.get_pixel(at, at).0[0])
    };
    assert_eq!(show(0., &[]), [0, 0]);
    assert_eq!(show(0., &[PageEvent::Handler("add", &[])]), [0, 0]);
    assert_eq!(show(0., &[PageEvent::Handler("drop", &[])]), [0, 0]);
    let [corner, inside] = show(0.2, &[]);
    assert!(inside > 0);
    assert_eq!(corner, 0);
}

#[test]
fn a_leaving_fill_keeps_the_opacity_of_the_theme_color_until_it_is_drawn() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000c000573686f776e07236266626662660c6772617949636f6e40302e310b2339653965613340302e310923396539",
        "65613331610723396539656133086772617949636f6e092339653965613331390a746f704c656164696e67066368616e67651373",
        "74727563747572616c416e696d6174696f6e01010b000101020002010100020100050001010000010a110003110005020a000378",
        "0b000378001100040a0003780b000302110005032d000308001100040a0003780b000302110005042d000310001100040a000378",
        "0b000302110005052d000318001100050a0003780b000302110005061600049a9999999999b93f2d000320001100050a0003780b",
        "000302110005071600049a9999999999b93f2d000328001100040a0003780b000302110005082d00033000130000060102030405",
        "060f00012601000107020003020005090a0003780b00037802000809010a0000000800049a9999999999c93f00",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    for scale in [1., 2.] {
        let mut surface = PageSurface { viewport: Size { width: 60., height: 60. }, ..Default::default() };
        surface.grid.backing = f64::from(scale);
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut capture = Capture::open(60., 60., scale).unwrap();
        for (now, hide) in [(0., false), (0., true), (0.05, false)] {
            surface.now = now;
            let events = hide.then(|| PageEvent::Set(SlotId(0), StateInput::Bool(false)));
            let snapshot = page.step(events.as_slice(), &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        }
        for (x, y, pixel) in capture.expose().unwrap().enumerate_pixels() {
            let expected = match y / scale as u32 {
                4 | 16 | 20 | 24 => [189, 189, 189, 255],
                8 | 12 => [188, 188, 189, 255],
                _ => [191, 191, 191, 255],
            };
            assert_eq!(pixel.0, expected, "{scale}x at ({x}, {y})");
        }
    }
}

#[test]
fn a_leaving_mask_covers_the_part_scrolled_into_view() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000c000573686f776e07233230633034300866696c6c52756c650470617468076576656e4f64641d4d302030483430",
        "56343048305a4d3132202d344833325631344831325a07233230343063300a746f704c656164696e670723663066306630046869",
        "6465137374727563747572616c416e696d6174696f6e02020304010b00010102000201010001000101010000010b0500020a0003",
        "780b00035000110004110005020a0003500b0003504f00080005050506000200020a0003500b0003500101110003110005070a00",
        "03180b00031400020003020005080a0003500b00035002020313000001040f000126010001050500020a0003780b0003a0010000",
        "000101000300030006070c0003ec00010a0003780b0003780108000002010003001100050901090a010a0000000801049a999999",
        "9999d93f00",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    for scale in [1., 2.] {
        let mut surface = PageSurface { viewport: Size { width: 60., height: 60. }, ..Default::default() };
        surface.grid.backing = f64::from(scale);
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let scroll = {
            let snapshot = page.snapshot().unwrap();
            (0..snapshot.session.instances().len()).find(|&i| {
                snapshot.layout.element(i).is_some_and(|e| snapshot.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)
            }).unwrap() as u32
        };
        let mut native = NativePage::default();
        let mut capture = Capture::open(60., 60., scale).unwrap();
        for (now, hide, distance) in [(0., false, 0.), (0., true, 0.), (0.2, false, 0.), (0.2, false, 10.)] {
            surface.now = now;
            let events = hide.then(|| PageEvent::Set(SlotId(0), StateInput::Bool(false)));
            let snapshot = page.step(events.as_slice(), &[Scroll { instance: scroll, distance }], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        }
        let frame = capture.expose().unwrap();
        for (x, y, pixel) in frame.enumerate_pixels() {
            let (u, v) = (x / scale as u32, y / scale as u32);
            let expected = match (u, v) {
                (10..22, 30..40) => [136, 152, 216, 255],
                (22..42, 30..44) => [240, 240, 240, 255],
                (10..50, 30..) => [136, 216, 152, 255],
                _ => [240, 240, 240, 255],
            };
            assert_eq!(pixel.0, expected, "{scale}x at ({x}, {y})");
        }
    }
}

#[test]
fn a_view_leaves_under_the_mask_of_its_container() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000c000573686f776e07233030666630300e7c666164652f312f6c696e65617207236666303030300a746f704c6561",
        "64696e67072366666666666607636f6e74656e7406636972636c6506706572696f640576616c7565077368696d6d65720102090a",
        "0001010200010101000019110004110005020a0003280b000328330005030013000001000f00012601000101110003110005040a",
        "0003080b00030800020003020005050a0003280b000328020203110003110005060a0003140b0003280002000161000201050200",
        "014f000507020406110004110005020a0003280b000328330005030013000001080f00012601000109020006020005050a000328",
        "0b000328110005044f00050869000328010a110004110005020a0003280b0003283300050300130000010c0f0001260100010d11",
        "0003110005040a0003080b00030800020005020005050a0003280b0003284f00080004000000000000e03f050b69000350020e0f",
        "110004110005020a0003280b000328330005030013000001110f00012601000112020003020005050a0003280b00032801131100",
        "03110005060a0003140b0003280002000161000201150200024f00050769000378021416020003020005050a0003a0010b000328",
        "04070b1017180000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(80., 20., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 80., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [2, 10, 30, 55, 62, 70].map(|x| picture.get_pixel(x, 10).0).map(|[r, g, b, _]| [r, g, b])
    };
    let near = |shown: [[u8; 3]; 6], expected: [[u8; 3]; 6]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (none, green) = ([0; 3], [0, 255, 0]);
    shown(true, 1.);
    near(shown(true, 2.), [none, green, green, [0, 89, 0], none, green]);
    shown(false, 3.);
    near(shown(false, 3.5), [none, [0, 128, 0], [127, 128, 0], [0, 45, 0], none, [0, 128, 0]]);
}

#[test]
fn a_view_leaves_once_from_a_container_with_a_fill_and_a_clip() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000a000573686f776e072366663030303007233030666630300e7c666164652f312f6c696e6561720a746f704c6561",
        "64696e67072330303030666606626f74746f6d03746f700723666666666666010207080001010200010101000010110003110005",
        "020a0003080b00030800110004110005030a0003140b000328330005040013000001010f00012601000102020005020005050a00",
        "03140b00032811000506160004000000000000e03f020003110003110005020a0003080b00030800110004110005030a0003140b",
        "000328330005040013000001060f00012601000107020007020005050a0003140b000328110005062a0002160004000000000000",
        "e03f69000328020508110003110005020a0003080b00030800110004110005030a0003140b0003283300050400130000010b0f00",
        "01260100010c02000a020005050a0003140b00032811000506130003046e00080003040304140005092a00021600040000000000",
        "00e03f69000350020a0d020003020005050a0003780b0003280304090e0f0000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(60., 20., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 60., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [7, 27, 47].map(|x| picture.get_pixel(x, 10).0).map(|[r, g, b, _]| [r, g, b])
    };
    let near = |shown: [[u8; 3]; 3], expected: [[u8; 3]; 3]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    shown(true, 1.);
    near(shown(true, 2.), [[0, 128, 0]; 3]);
    shown(false, 3.);
    near(shown(false, 3.5), [[0, 64, 64]; 3]);
}

#[test]
fn an_element_removed_while_its_entrance_blurs_it_is_blurred_once() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000a000473686f7707233030303030300723666666666666056375727665086475726174696f6e0965617365496e4f",
        "75741d666164652b626c7572382f302e327c666164652b626c7572382f302e320a746f704c656164696e67046869646501020405",
        "00010101000301010001000201000102010000010100000205110003110005020a0003c0020b0003c00100110007110005030a00",
        "03500b00035069000378670003382b0008000506049a9999999999c93f330005070013000001010f000126010001020200030200",
        "05080a0003c0020b0003c001020003040201000009000100070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(160., 96., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 160., height: 96. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut row = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        (40..80).map(|x| picture.get_pixel(x, 48).0[0]).collect::<Vec<_>>()
    };
    row(true, 1.);
    row(true, 1.05);
    let entering = row(true, 1.1);
    let leaving = row(false, 1.1);
    assert!(entering.iter().zip(&leaving).all(|(a, b)| a.abs_diff(*b) <= 1), "{entering:?} {leaving:?}");
    let swift = [
        (1.1, 128, [0, 1, 3, 6, 14, 25, 41, 60, 80, 97, 111, 119, 124]),
        (1.12, 125, [2, 3, 6, 11, 18, 28, 40, 53, 68, 82, 95, 105, 112]),
        (1.14, 117, [5, 8, 13, 18, 26, 35, 45, 56, 66, 77, 87, 95, 102]),
        (1.16, 104, [7, 10, 14, 19, 26, 32, 40, 48, 56, 64, 73, 80, 85]),
    ];
    for (now, brightest, edge) in swift {
        let drawn = row(false, now);
        assert!(drawn[39].abs_diff(brightest) <= 1, "{now} {drawn:?}");
        assert!(drawn[12..].iter().zip(edge).all(|(a, b)| a.abs_diff(b) <= 6), "{now} {drawn:?}");
    }
}

#[test]
fn turned_text_fades_when_it_leaves() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040005000573686f776e056c6967687407236666303030300e7c666164652f312f6c696e656172000101020001010100",
        "00050300040000050212000503190003302f0003280002000133000504010013000001010f000126010001020200020a0003c801",
        "0b00037801030400000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 60., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 60. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut brightest = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap().pixels().map(|pixel| pixel.0[0]).max().unwrap()
    };
    let whole = f64::from(brightest(true, 1.));
    assert!(whole > 200.);
    brightest(false, 2.);
    for (now, left) in [(2.25, 0.75), (2.5, 0.5), (2.75, 0.25)] {
        assert!((f64::from(brightest(false, now)) - whole * left).abs() <= 1.5, "{now}");
    }
}

#[test]
fn text_is_drawn_at_its_size_while_it_shrinks_beside_a_mask() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000a000573686f776e066d61736b65640447696674072366666666666607236666303030300a746f704c656164696e",
        "670470617468134d302030204c32302030204c3230203230205a147c736872696e6b40302e352f312f6c696e6561720101070002",
        "010202010002010101010100000a0300050000050319000320120005046900030c6700030800110003110005050a0003280b0003",
        "2800110004110005050a0003180b0003286900030800020006020005060a0003280b0003284f0008000508690003980167000308",
        "02010213000001030f00012601000104020004020005060a0003c8010b00033c3300050902000513000001060f00012601010107",
        "020003020005060a0003c8010b00033c0108090000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let half_gone = |is_masked| {
        let mut capture = Capture::open(100., 30., 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let mut surface = PageSurface { viewport: Size { width: 100., height: 30. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let mut shown = |is_shown, now| {
            surface.now = now;
            let state = [StateInput::Bool(is_shown), StateInput::Bool(is_masked)];
            let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
            let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        shown(true, 1.);
        shown(false, 2.);
        shown(false, 2.5)
    };
    let (plain, masked) = (half_gone(false), half_gone(true));
    let part = |image: &image::RgbaImage, across: std::ops::Range<u32>| {
        across.flat_map(|x| (0..30).map(move |y| [x, y])).map(|[x, y]| image.get_pixel(x, y).0).collect::<Vec<_>>()
    };
    assert!(part(&plain, 0..60).iter().any(|pixel| pixel[1] > 60));
    let (alone, beside) = (part(&plain, 0..60), part(&masked, 0..60));
    assert!(alone.iter().flatten().zip(beside.iter().flatten()).all(|(a, b)| a.abs_diff(*b) <= 1));
    assert!(part(&masked, 60..100).iter().any(|pixel| pixel[0] > 60 && pixel[1] == 0));
}

#[test]
fn a_view_that_shrinks_beside_a_rounded_corner_is_cut_where_it_is() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040007000573686f776e0261740723666630303030147c736872696e6b40302e322f312f6c696e6561720a746f704c65",
        "6164696e670723303066663030000201020204000000000000154000020101010101000004110006110005030a0003300b000330",
        "2c01002d0100330005040013000001000f00012601010101020006020005050a0003500b00035011000506130003202a00020102",
        "0300000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let half_gone = |at| {
        let mut capture = Capture::open(40., 40., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut row = |is_shown, now| {
            surface.now = now;
            let events = [PageEvent::Set(SlotId(0), StateInput::Bool(is_shown)), PageEvent::Set(SlotId(1), StateInput::Double(at))];
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            (0..40).map(|x| picture.get_pixel(x, 14).0[0]).collect::<Vec<_>>()
        };
        row(true, 1.);
        row(false, 2.);
        row(false, 2.5)
    };
    let covered = |span: std::ops::Range<usize>| (0..40).map(|x| if span.contains(&x) { 128 } else { 0 }).collect::<Vec<_>>();
    assert_eq!(half_gone(5.25), covered(10..24));
    assert_eq!(half_gone(-4.), covered(1..15));
}

#[test]
fn the_only_view_of_a_see_through_stack_leaves_with_the_opacity_the_stack_has_now() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    // state shown, state strength; a stack with `.opacity(strength)` whose only view is a
    // green square with `.transition("|fade/1/linear")`, on black.
    let hex = "4c4f4f4d040006000573686f776e08737472656e67746807233030666630300e7c666164652f312f6c696e6561720723303030303030000201020204000000000000f03f00020101000101010005110004110005030a0003500b000350330005040013000001000f0001260100010100000116010101020200030a0003500b0003501100050501030400000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let leave = |before: f64, after: f64| {
        let mut capture = Capture::open(40., 40., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut shown = |is_shown, strength, now| {
            surface.now = now;
            let state = [StateInput::Bool(is_shown), StateInput::Double(strength)];
            let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            picture.get_pixel(20, 20).0[1]
        };
        shown(true, before, 1.);
        shown(true, before, 2.);
        shown(false, after, 3.);
        [shown(false, after, 3.5), shown(false, after, 4.5)]
    };
    let near = |shown: [u8; 2], expected: [u8; 2]| {
        assert!(shown.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1), "{shown:?} {expected:?}");
    };
    // The view has faded half way after half a second, the stack counts with what it is now.
    near(leave(1., 0.5), [64, 0]);
    near(leave(0.5, 1.), [128, 0]);
    near(leave(0.5, 0.5), [64, 0]);
    near(leave(1., 1.), [128, 0]);
}

fn clicked_link(page: &mut Page<'_>, surface: PageSurface, measure: &mut DesktopMeasurer, x: f64, y: f64) -> Option<String> {
    use loom_render::runtime::{PageInput, Point, Tap, TimedInput};
    let point = Point { x, y };
    let release = PageInput::Release { point, window_local: None, cancelled: false };
    let inputs = [PageInput::Press { point }, release].map(|event| TimedInput { time: surface.now, event });
    let tap = |_, _, _| Tap { local: point, window: point, modifiers: 0 };
    page.step_inputs(&[], &inputs, surface, measure, tap).unwrap();
    page.take_unhandled_link()
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn links_are_where_swift_finds_them() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut answers = 0;
    for part in include_str!("tests/link_areas.txt").split("page ").skip(1) {
        let mut lines = part.lines();
        let [name, direction, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut measure = DesktopMeasurer::new(1.);
        let viewport = Size { width: 200., height: 120. };
        let surface = PageSurface { viewport, right_to_left: direction == "rtl", ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        for line in lines {
            let mut words = line.split(' ');
            let mut row = || words.next().unwrap().parse::<u32>().unwrap();
            let rows = [row(), row()];
            let areas: Vec<_> = words
                .map(|word| {
                    let (range, target) = word.split_once('=').unwrap();
                    let (from, to) = range.split_once('-').unwrap();
                    (from.parse::<u32>().unwrap()..to.parse().unwrap(), target)
                })
                .collect();
            for (row, area) in rows.iter().flat_map(|row| areas.iter().map(move |(area, _)| (*row, area))) {
                for column in [area.start.wrapping_sub(1), area.start, area.end - 1, area.end] {
                    if column >= 400 {
                        continue;
                    }
                    let expected = areas.iter().find(|(area, _)| area.contains(&column)).map(|(_, target)| *target);
                    let [x, y] = [column, row].map(|half| f64::from(half) / 2. + 0.25);
                    let found = clicked_link(&mut page, surface, &mut measure, x, y);
                    assert_eq!(found.as_deref(), expected, "{name} {x} {y}");
                    answers += 1;
                }
            }
        }
    }
    assert!(answers > 1000, "{answers}");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn the_letters_of_a_text_stand_where_swift_shows_them() {
    use loom_render::Frame;
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let number = |text: &str| text.parse::<f64>().unwrap();
    let mut compared = 0;
    for part in include_str!("tests/shown_letters.txt").split("page ").skip(1) {
        let mut lines = part.lines();
        let [name, direction, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut measure = DesktopMeasurer::new(1.);
        let viewport = Size { width: 200., height: 300. };
        let at = |now| PageSurface { viewport, right_to_left: direction == "rtl", now, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], at(0.), &mut measure).unwrap();
        let kinds: Vec<_> = page.snapshot().unwrap().session.instances().iter().map(|item| item.kind).collect();
        let mut texts = (0..).zip(kinds).filter(|(_, kind)| *kind == loom_render::Kind::Text as u8).map(|(at, _)| at);
        let (mut text, mut before) = (0, Vec::new());
        for line in lines {
            let (when, rows) = line.split_once('|').unwrap_or((line, ""));
            let mut answers: Vec<[f64; 7]> = Vec::new();
            for row in rows.split('|').filter(|row| !row.is_empty()) {
                let words: Vec<_> = row.split(' ').collect();
                let [line, y, height] = [words[0], words[1], words[2]].map(number);
                for word in &words[3..] {
                    let (units, sides) = word.split_once('@').unwrap();
                    let ((start, count), (x, width)) = (units.split_once('+').unwrap(), sides.split_once(':').unwrap());
                    answers.push([number(start), number(count), line, number(x), y, number(width), height]);
                }
            }
            if when == "uncovered" {
                let layers = &page.snapshot().unwrap().display.layers;
                let place = layers.iter().find(|layer| layer.instance == text).unwrap().frame;
                let &[.., x, y, width, height] = answers.iter().find(|letter| letter[5] > 2. && !before.contains(*letter)).unwrap();
                let [x, y] = [place.x + x + width / 2., place.y + y + height / 2.];
                clicked_link(&mut page, at(1.), &mut measure, x, y);
                page.step(&[], &[], at(2.), &mut measure).unwrap();
            } else {
                text = texts.next().unwrap();
            }
            let shown = page.shown_text(text, &mut measure).unwrap().unwrap();
            assert_eq!(shown.letters.len(), answers.len(), "{name} {when}");
            for (letter, answer) in shown.letters.iter().zip(&answers) {
                let Frame { x, y, width, height } = letter.frame;
                let ours = [letter.units.start as f64, letter.units.len() as f64, letter.line as f64, x, y, width, height];
                let is_same = ours.iter().zip(answer).all(|(ours, swift)| (ours - swift).abs() < 0.03);
                assert!(is_same, "{name} {when}: {ours:?} {answer:?}");
            }
            compared += answers.len();
            before = answers;
        }
        assert_eq!(texts.next(), None, "{name}");
    }
    assert!(compared > 700, "{compared}");
}

#[test]
fn colored_words_of_a_clear_text_are_drawn() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let [clear, pieces] = [
        "4c4f4f4d06000c000474657874086e6f7468696e672005636f6c6f7207236666303030300372656404206e6f20046c696e6b0161092330303030303030300a746f704c656164696e6707236666666666660301010203010207010000000000020300037d00060408000502080105040505080005060802050805071900031a12000509000200040200050a0a000398020b0003301100050b0100010000070000",
        "4c4f4f4d06000d0005636f6c6f72047465787409233030303030303030086e6f7468696e672007236666303030300372656404206e6f20046c696e6b016107233030303030300a746f704c656164696e670723666666666666020201020208020000000000020300037d0006040800050305040800050505060800050305070801050905081900031a1200050a000200040200050b0a000398020b0003301100050c0100010000070000",
    ].map(|hex| {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut capture = Capture::open(140., 24., 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 140., height: 24. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    });
    let is_red = |pixel: &image::Rgba<u8>| pixel[0] > 200 && pixel[1] < 120 && pixel[2] < 120;
    let is_blue = |pixel: &image::Rgba<u8>| pixel[2] > 200 && pixel[0] < 120;
    assert!(clear.pixels().any(is_red) && clear.pixels().any(is_blue));
    assert!(clear == pieces);
}

fn ink_areas(picture: &image::RgbaImage, ink: [u8; 3]) -> Vec<[u32; 4]> {
    let inked = picture.enumerate_pixels().filter(|(_, _, pixel)| pixel.0[..3] == ink);
    let mut left: Vec<_> = inked.map(|(x, y, _)| [x, y]).collect();
    let mut areas = Vec::new();
    while let Some(start) = left.pop() {
        let (mut from, mut to, mut near) = (start, start, vec![start]);
        while let Some(at) = near.pop() {
            for axis in 0..2 {
                (from[axis], to[axis]) = (from[axis].min(at[axis]), to[axis].max(at[axis]));
            }
            near.extend(left.extract_if(.., |[x, y]| x.abs_diff(at[0]) + y.abs_diff(at[1]) == 1));
        }
        areas.push([from[0], from[1], to[0] + 1 - from[0], to[1] + 1 - from[1]]);
    }
    areas.sort_unstable();
    areas
}

fn differs_from_swift(pages: &str, look: impl Fn(&image::RgbaImage) -> Vec<(&'static str, Vec<[u32; 4]>)>) -> (usize, Vec<String>) {
    crate::desktop::text::tests::install_bundled();
    let mut capture = Capture::open(200., 300., 1.).unwrap();
    let (mut count, mut wrong) = (0, Vec::new());
    for part in pages.split("page ").skip(1) {
        let mut lines = part.lines();
        let [page_name, direction, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let answers: HashMap<_, _> = lines.map(|line| line.split_once(' ').unwrap()).collect();
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let viewport = Size { width: 200., height: 300. };
        let surface = PageSurface { viewport, right_to_left: direction == "rtl", ..Default::default() };
        let mut measure = DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        count += 1;
        let scene = match native.proof_scene(&page.snapshot().unwrap()) {
            Ok(scene) => scene,
            Err(error) => {
                wrong.push(format!("{page_name}: {error}"));
                continue;
            }
        };
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        for (name, areas) in look(&capture.expose().unwrap()) {
            let ours: Vec<_> = areas.iter().map(|area| area.map(|side| side.to_string()).join(",")).collect();
            let swift = answers.get(name).copied().unwrap_or_default();
            if ours.join(" ") != swift {
                wrong.push(format!("{page_name} {name}: {ours:?} {swift}"));
            }
        }
    }
    (count, wrong)
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn the_emoji_and_pictures_of_a_text_are_drawn_where_swift_draws_them() {
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;

    thread_local! { static PICTURE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    extern "C" fn supply(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        HostPicture { id: PICTURE.get(), width: 16., height: 12., ..Default::default() }
    }

    const INKS: [(&str, [u8; 3]); 4] = [("blue", [0, 0, 255]), ("green", [0, 255, 0]), ("red", [255, 0, 0]), ("yellow", [255, 255, 0])];
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let ink = |at: usize| INKS[[[2, 0], [1, 3]][at / 32 / 12][at % 32 / 16]].1;
    let pixels: Vec<_> = (0..32 * 24).flat_map(|at| { let [r, g, b] = ink(at); [r, g, b, 255] }).collect();
    let picture = resources::DecodedPicture::rgba(32, 24, &pixels).unwrap();
    PICTURE.set(picture.handle().unwrap());
    loom_host_page_image_source(Some(supply));
    let (pages, wrong) = differs_from_swift(include_str!("tests/inline_pictures.txt"), |shown| {
        INKS.map(|(name, ink)| (name, ink_areas(shown, ink))).to_vec()
    });
    loom_host_page_image_source(None);
    assert_eq!((pages, wrong), (37, Vec::new()));
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn the_backgrounds_and_the_cut_of_a_text_are_where_swift_has_them() {
    let _guard = media::tests::exclusive();
    let (pages, wrong) = differs_from_swift(include_str!("tests/text_marks.txt"), |shown| {
        let mut letters: Option<[u32; 4]> = None;
        for (x, y, _) in shown.enumerate_pixels().filter(|(_, _, pixel)| pixel.0[0] > 64) {
            let [left, top, right, bottom] = letters.unwrap_or([x, y, x, y]);
            letters = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
        }
        let letters = letters.map(|[left, top, right, bottom]| [left, top, right + 1 - left, bottom + 1 - top]);
        vec![("blue", ink_areas(shown, [0, 0, 255])), ("letters", letters.into_iter().collect())]
    });
    assert_eq!((pages, wrong), (31, Vec::new()));
}

#[test]
fn a_hidden_word_stays_as_it_was_until_the_next_one_fades_in() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = "4c4f4f4d04000a0004776f72640b7468652073746174696f6e08737472656e67746804746578740773706f696c657204626f647909746578744d6f7270680a746f704c656164696e67072366666666666600020105020304000000000000f03f000204010000020c0204050b0101010100020300057d010018000506950005071601010300030a000200040a0003c0020b00033c020005081100050901000100000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut measure = DesktopMeasurer::new(1.);
    let mut pictures = |strength: f64, uncovers: bool| {
        let mut capture = Capture::open(160., 30., 1.).unwrap();
        let mut native = NativePage::default();
        let mut surface = PageSurface { viewport: Size { width: 160., height: 30. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        page.step(&[PageEvent::Set(SlotId(1), StateInput::Double(strength))], &[], surface, &mut measure).unwrap();
        if uncovers {
            clicked_link(&mut page, surface, &mut measure, 30., 14.);
        }
        [(1., None), (1., Some("the airport")), (1.11, None), (2., None)].map(|(now, word)| {
            surface.now = now;
            let events: Vec<_> = word.map(|word| PageEvent::Set(SlotId(0), StateInput::Text(word))).into_iter().collect();
            let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        })
    };
    let [covered, changed, half, next] = pictures(1., false);
    let [open, open_changed, open_half, open_next] = pictures(1., true);
    assert!(covered != open && covered != next);
    assert!(changed == covered);
    assert!(open_changed == open);
    assert!(half != changed && half != next);
    assert!(open_half != open && open_half != half);
    assert!(open_next == next);
    let [_, see_through, ..] = pictures(0.5, false);
    let farthest = see_through.iter().zip(changed.iter()).map(|(&ours, &whole)| ours.abs_diff(((u16::from(whole) + 255) / 2) as u8)).max();
    assert!(farthest.is_some_and(|farthest| farthest <= 1), "{farthest:?}");
}

fn unlike_swift(films: &str) -> (usize, Vec<String>) {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let (mut frames, mut wrong) = (0, Vec::new());
    for part in films.split("page ").skip(1) {
        let mut lines = part.lines();
        let [name, height, direction, motion, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let viewport = Size { width: 240., height: height.parse().unwrap() };
        let mut surface = PageSurface { viewport, right_to_left: direction == "rtl", reduces_motion: motion == "calm", ..Default::default() };
        let mut capture = Capture::open(240., viewport.height as f32, 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let mut last = 0;
        for line in lines {
            let (moment, swift) = line.split_once(' ').unwrap();
            let (time, step) = moment.split_once(':').unwrap();
            let step = step.parse().unwrap();
            surface.now = time.parse().unwrap();
            let change = [PageEvent::Set(SlotId(0), StateInput::Int(step))];
            let events = if step == last { &[][..] } else { &change };
            last = step;
            let snapshot = page.step(events, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let mut ink = [0; 30];
            for (x, _, pixel) in capture.expose().unwrap().enumerate_pixels() {
                let [red, green, blue, _] = pixel.0.map(u32::from);
                ink[x as usize / 8] += red + green + blue;
            }
            let mut swift = swift.split(' ').map(|part| part.parse::<u32>().unwrap());
            frames += 1;
            if ink.iter().any(|ink| ink.div_ceil(765).abs_diff(swift.next().unwrap_or(0)) > 1) {
                wrong.push(format!("{name} {moment}"));
            }
        }
    }
    (frames, wrong)
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn a_streamed_text_comes_and_goes_as_in_swift() {
    assert_eq!(unlike_swift(include_str!("tests/streamed_texts.txt")), (293, Vec::new()));
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn a_counter_rolls_and_letters_slide_from_their_old_place_as_in_swift() {
    assert_eq!(unlike_swift(include_str!("tests/rolled_texts.txt")), (232, Vec::new()));
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn a_text_that_fades_as_a_whole_stays_in_its_old_place_as_in_swift() {
    assert_eq!(unlike_swift(include_str!("tests/faded_texts.txt")), (255, Vec::new()));
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn a_transition_switched_on_or_off_with_its_text_starts_from_the_old_text_as_in_swift() {
    assert_eq!(unlike_swift(include_str!("tests/switched_texts.txt")), (258, Vec::new()));
}

#[test]
fn a_legacy_strike_is_one_bar_over_the_text() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = "4c4f4f4d04000800057374796c65066c65676163790174094f6c642070726963650723303030303030076c656164696e670723666666666666000201050203050400020101010101000002030005000100360002d701011b0003021200050500000004020005060a0003c8010b0003301100050701000100000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 24., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 24. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |style: &str, text: &str| {
        surface.now += 1.;
        let state = [(0, style), (1, text)].map(|(slot, value)| PageEvent::Set(SlotId(slot), StateInput::Text(value)));
        let snapshot = page.step(&state, &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let bars = |image: &image::RgbaImage| -> Vec<(u32, u32)> {
        (0..24).filter_map(|y| {
            let row: Vec<_> = (0..100).filter(|&x| image[(x, y)].0[0] < 40).collect();
            (row.len() > 30 && row.windows(2).all(|pair| pair[1] == pair[0] + 1)).then(|| (row[0], row[row.len() - 1]))
        }).collect()
    };
    let legacy = shown("legacy", "Old price");
    let plain = shown("plain", "Old price");
    assert!(legacy != plain);
    assert_eq!(bars(&legacy).len(), 1);
    assert_eq!(bars(&legacy)[0].0, 0);
    let cut = shown("legacy", "Old price that is too long for its box");
    let [(left, right)] = bars(&cut)[..] else { panic!("{:?}", bars(&cut)) };
    assert!(left == 0 && right > 80, "{right}");
    let over_dots = (0..24).filter(|&y| (right - 9..=right).all(|x| cut[(x, y)].0[0] < 40));
    assert_eq!(over_dots.count(), 1);
    assert!(shown("legacy", "Old price") == legacy);
}

#[test]
fn found_words_are_marked_over_the_text_until_it_changes() {
    use loom_render::{Frame, runtime::{PageEvent, SlotId, StateInput}, text::FoundMark};
    let hex = "4c4f4f4d0400060005776f7264730b666f756e6420776f7264730a746f704c656164696e67072366666666666607233030303030300001010502000101010000020300050001001900031a030003042c0003142d00032800020005020005030a0003f0010b000378110005041200050501000100000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut capture = Capture::open(120., 60., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 120., height: 60. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |page: &mut Page<'_>, text: &str| {
        surface.now += 1.;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Text(text))], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let plain = shown(&mut page, "found words");
    let instances = page.snapshot().unwrap().session.instances();
    let instance = instances.iter().position(|item| item.kind == loom_render::Kind::Text as u8).unwrap() as u32;
    let frames = vec![Frame { x: 4., y: 1., width: 12., height: 9. }, Frame { x: 30., y: 2., width: 5., height: 6. }];
    let mark = |color| FoundMark { instance, frames: frames.clone(), color };
    let is_marked = |x: u32, y: u32| frames.iter().any(|frame| {
        let (x, y) = (f64::from(x) - 10. - frame.x, f64::from(y) - 20. - frame.y);
        (0. ..frame.width).contains(&x) && (0. ..frame.height).contains(&y)
    });

    page.mark_found(&[mark([1., 0., 0., 0.4])]);
    let marked = shown(&mut page, "found words");
    for (x, y, pixel) in marked.enumerate_pixels() {
        let under = plain[(x, y)].0;
        let ink = if is_marked(x, y) { [255., 0., 0.].map(|ink| Some(ink * 0.4)) } else { [None; 3] };
        for (channel, ink) in ink.into_iter().enumerate() {
            let expected = ink.map_or(f64::from(under[channel]), |ink| ink + f64::from(under[channel]) * 0.6);
            assert!((f64::from(pixel[channel]) - expected).abs() < 1.6, "{x} {y} {channel}: {} {expected}", pixel[channel]);
        }
    }

    let other = shown(&mut page, "other words");
    page.mark_found(&[]);
    assert!(shown(&mut page, "other words") == other);
    assert!(shown(&mut page, "found words") == plain);
    page.mark_found(&[mark([1., 0., 0., 1.]), mark([0., 0., 1., 1.])]);
    let covered = shown(&mut page, "found words");
    assert!(covered.enumerate_pixels().all(|(x, y, pixel)| !is_marked(x, y) || pixel.0 == [0, 0, 255, 255]));
}

#[test]
fn a_chosen_token_is_drawn_in_the_shade_of_swift() {
    use loom_render::runtime::{PageInput, TimedInput};
    let hex = "4c4f4f4d0600070001770446696e64026964057469746c6503416e6e02426f0102030400010105000000000125000621000502250200410006020800030205050800030405064200060103020a000390030b00033c00000000070000";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(200., 30., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 200., height: 30. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |event: Option<PageInput<'_>>| {
        surface.now += 1.;
        let inputs: Vec<_> = event.into_iter().map(|event| TimedInput { time: surface.now, event }).collect();
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let image = capture.expose().unwrap();
        [12, 72].map(|x| image[(x, 15)].0)
    };
    let theme = loom_render::runtime::Theme::standard(false);
    let [red, accent] = ["red", "accent"].map(|name| theme.token(name));
    let near = |pixel: [u8; 4], color: [f64; 3]| (0..3).all(|i| (f64::from(pixel[i]) - color[i].min(1.) * 255.).abs() <= 1.5);
    let plain = [red, accent].map(|[r, g, b, _]| [r, g, b]);
    let chosen = [plain[0].map(|part| part + 0.1), plain[1].map(|part| part * 0.85)];
    for (event, colors) in [
        (None, plain),
        (Some(PageInput::Focus(Some(0))), plain),
        (Some(PageInput::Key("left")), [plain[0], chosen[1]]),
        (Some(PageInput::Key("left")), [chosen[0], plain[1]]),
    ] {
        let pixels = shown(event);
        assert!((0..2).all(|i| near(pixels[i], colors[i])), "{pixels:?} {colors:?}");
    }
}

#[test]
fn tokens_are_told_where_they_are_drawn_and_chosen_by_a_press() {
    use loom_render::runtime::{AccessAction, Tap};
    let hex = "4c4f4f4d060006000171026964057469746c6505416c69636503426f620102020300010105000000000125000521000500250200410006020800030205040800030405050a000390030b00033c00000000070000";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(200., 30., 2.).unwrap();
    let mut measure = DesktopMeasurer::new(2.);
    let surface = PageSurface { viewport: Size { width: 200., height: 30. }, accessibility: true, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |page: &Page<'_>| {
        let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let image = capture.expose().unwrap();
        move |x: f64, y: f64| image[((x * 2.) as u32, (y * 2.) as u32)].0
    };
    let places = page.token_frames(0, &mut measure).unwrap().unwrap();
    let pixel = shown(&page);
    let field = pixel(190., 15.);
    assert_eq!(places.tokens.len(), 2);
    for frame in &places.tokens {
        let (right, middle) = (frame.x + frame.width, frame.y + frame.height / 2.);
        assert!([frame.x + 1., right - 1.].into_iter().all(|x| pixel(x, middle) != field), "{frame:?}");
        assert!([frame.x - 1., right + 1.].into_iter().all(|x| pixel(x, middle) == field), "{frame:?}");
    }
    let revision = page.snapshot().unwrap().revision;
    assert!(page.accessibility_action(revision, 0, AccessAction::Token(1), Tap::default(), &mut measure).unwrap());
    let chosen = shown(&page);
    let changed = |i: usize| chosen(places.tokens[i].x + 4., 8.) != pixel(places.tokens[i].x + 4., 8.);
    assert_eq!([0, 1].map(changed), [false, true]);
}

#[test]
fn the_fields_of_a_time_picker_are_told_where_they_are_drawn() {
    use loom_render::runtime::{PageInput, TimedInput};
    let hex = "4c4f4f4d06000500017405686f757273076d696e75746573077365636f6e6473010302030400010108000312030a030e00020101000102000101000001012700044201002403000a000398020b00033c00000000070000";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(200., 60., 2.).unwrap();
    let mut measure = DesktopMeasurer::new(2.);
    let mut surface = PageSurface { viewport: Size { width: 200., height: 60. }, accessibility: true, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let told = page.time_frames(0, &mut measure).unwrap();
    assert_eq!(told.len(), 3);
    let mut native = NativePage::default();
    for (index, field) in told.into_iter().enumerate() {
        surface.now += 1.;
        let event = if index == 0 { PageInput::Focus(Some(0)) } else { PageInput::Key("right") };
        let inputs = [TimedInput { time: surface.now, event }];
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let place = snapshot.display.layers.iter().find(|layer| layer.instance == snapshot.access[0].instance).unwrap().frame;
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let image = capture.expose().unwrap();
        let accent = |x: u32, y: u32| {
            let [r, _, b, _] = image[(x, y)].0;
            b > 200 && r < 120
        };
        let marked: Vec<_> = (0..120).flat_map(|y| (0..400).map(move |x| (x, y))).filter(|&(x, y)| accent(x, y)).collect();
        let edges = |axis: fn(&(u32, u32)) -> u32| {
            let along = marked.iter().map(axis);
            [along.clone().min().unwrap(), along.max().unwrap() + 1].map(|edge| f64::from(edge) / 2.)
        };
        let expected = [(place.x + field.x, field.width), (place.y + field.y, field.height)];
        for (edges, (from, length)) in [edges(|p| p.0), edges(|p| p.1)].into_iter().zip(expected) {
            assert!((edges[0] - from).abs() <= 0.5 && (edges[1] - from - length).abs() <= 0.5, "{index} {edges:?} {from} {length}");
        }
    }
}

#[test]
fn a_text_longer_than_its_field_moves_with_its_caret_and_marks() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageInput, TimedInput},
    };
    let hex = "4c4f4f4d0900070001711c612074657874206c6f6e676572207468616e20697473206669656c64044e616d6507236666303030300723303030303030072366666666666600000101050200000001090007210005032502001d04050412000505110005060a0003c8010b00034000000000070000";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 32., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 32. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let identity = page.snapshot().unwrap().session.instances()[0].identity;
    let mut native = NativePage::default();
    let mut shown = |edit: Option<&TextEdit>| {
        surface.now += 1.;
        let time = surface.now;
        let focus = TimedInput { time, event: PageInput::Focus(edit.map(|_| 0)) };
        let update = edit.map(|edit| TimedInput { time, event: PageInput::Field(FieldUpdate { identity, edit, key_window: true }) });
        let inputs: Vec<_> = [focus].into_iter().chain(update).collect();
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let columns = |image: &image::RgbaImage, rows: std::ops::Range<u32>, found: fn([u8; 4]) -> bool| -> Vec<u32> {
        (0..100).filter(|&x| rows.clone().any(|y| found(image[(x, y)].0))).collect()
    };
    let caret = |image: &image::RgbaImage| columns(image, 0..32, |[r, g, b, _]| r > 200 && g < 120 && b < 120);
    let ink = |image: &image::RgbaImage| columns(image, 8..24, |[r, g, b, _]| r < 100 && g < 100 && b < 100);
    let mut edit = TextEdit::new("a text longer than its field", 0, false);
    let mut at = |anchor, to| {
        edit.select(anchor, to);
        shown(Some(&edit))
    };

    let end = at(28, 28);
    let [right, ..] = caret(&end)[..] else { panic!("no caret at the end") };
    assert!((86..90).contains(&right), "{right}");
    assert!(*ink(&end).iter().rfind(|x| **x < right).unwrap() > right - 4);

    let before = at(27, 27);
    let step = right - caret(&before)[0];
    assert!((1..12).contains(&step), "{step}");
    let kept = |image: &image::RgbaImage| ink(image).into_iter().filter(|x| *x < right - 14).collect::<Vec<_>>();
    assert_eq!(kept(&before), kept(&end));

    let start = at(0, 0);
    assert_eq!(caret(&start)[0], 10);

    let all = at(0, 28);
    let chosen = columns(&all, 8..24, |[r, _, b, _]| b > 200 && r < 230);
    assert_eq!((chosen[0], *chosen.last().unwrap()), (10, right - 1));
    assert!(caret(&all).is_empty());

    edit.select(28, 28);
    edit.mark("WW", None);
    let marked = shown(Some(&edit));
    let line = (0..32).find_map(|y| {
        let dark = columns(&marked, y..y + 1, |[r, g, b, _]| r < 100 && g < 100 && b < 100);
        (dark.len() > 20 && dark.windows(2).all(|pair| pair[1] == pair[0] + 1)).then_some(dark)
    });
    let line = line.expect("no line under the marked text");
    assert!((right - 1..=right).contains(line.last().unwrap()), "{line:?} {right}");

    assert_eq!(ink(&shown(None))[..3], ink(&start)[..].iter().copied().filter(|x| *x > 10).take(3).collect::<Vec<_>>()[..]);
}

#[test]
fn a_letter_is_told_where_the_caret_stands_before_it() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageInput, TimedInput},
    };
    let _guard = media::tests::exclusive();
    for (text, hex) in [
        ("a text longer than its field", "4c4f4f4d0900070001711c612074657874206c6f6e676572207468616e20697473206669656c64044e616d6507236666303030300723303030303030072366666666666600000101050200000002090007210005032502001d04050412000505110005060a0003c8010b00034000000001030003280100010000070000"),
        ("news", "4c4f4f4d090009000171046e657773044e616d65014003626f740723666630303030072330303030303007236666666666660000010105020000000209000921000503250200a6000504af0005051d04050612000507110005080a0003c8010b00034000000001030003280100010000070000"),
    ] {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut capture = Capture::open(140., 72., 2.).unwrap();
        let mut measure = DesktopMeasurer::new(2.);
        let mut surface = PageSurface { viewport: Size { width: 140., height: 72. }, accessibility: true, ..Default::default() };
        surface.grid.backing = 2.;
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let instance = page.snapshot().unwrap().access[0].instance;
        let identity = page.snapshot().unwrap().session.instances()[instance as usize].identity;
        let mut native = NativePage::default();
        let mut edit = TextEdit::new(text, 0, false);
        for at in (0..=text.len()).rev().chain([text.len() / 2, text.len()]) {
            edit.select(at, at);
            surface.now += 1.;
            let time = surface.now;
            let update = PageInput::Field(FieldUpdate { identity, edit: &edit, key_window: true });
            let inputs = [PageInput::Focus(Some(instance)), update].map(|event| TimedInput { time, event });
            let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let image = capture.expose().unwrap();
            let red = |x, y| matches!(image[(x, y)].0, [r, g, b, _] if r > 200 && g < 120 && b < 120);
            let caret: Vec<_> = (0..280).flat_map(|x| (0..144).map(move |y| (x, y))).filter(|&(x, y)| red(x, y)).collect();
            let [left, top] = [caret.iter().map(|p| p.0).min(), caret.iter().map(|p| p.1).min()].map(|edge| f64::from(edge.unwrap()) / 2. - 20.);
            let bottom = f64::from(caret.iter().map(|p| p.1).max().unwrap() + 1) / 2. - 20.;

            let told = native.field_speech(&snapshot, 0).unwrap().unwrap();
            let selection = told.selection.unwrap();
            assert_eq!([selection.anchor.character, selection.caret.character], [at; 2]);
            let line = told.lines[0].as_ref().unwrap();
            assert_eq!(line.characters.len(), text.len());
            let x = line.characters.get(at).map_or(line.frame.width, |character| character.x);
            assert!((line.frame.x + x - left).abs() <= 1., "{text} {at}: {} {left}", line.frame.x + x);
            let edges = [line.frame.y, line.frame.y + line.frame.height];
            assert!((edges[0] - top).abs() <= 1. && (edges[1] - bottom).abs() <= 1., "{edges:?} {top} {bottom}");
        }
    }
}

#[test]
fn each_field_tells_its_text_and_the_edited_one_its_places() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate, field_speech::FieldSpeech},
        runtime::{PageInput, TimedInput},
    };
    let hex = concat!(
        "4c4f4f4d06001700046e6f74650e616220d7a9d79cd795d79d203132046c6f6e67216f6e652074776f20746872656520666f75722066697665207369780a0a656e640a04776f7264046e65777305656d",
        "707479044e6f7465044c6f6e6704576f7264014003626f7405456d7074790446696e6402546f026964057469746c6503416e6e06536563757265065365637265740870617373776f7264076c65616469",
        "6e6701021011000401050203050405050607050000000009090004210005082502000a000390030b00034000090005210005092502011b0003080a0003c8010b000378000900062100050a250202a600",
        "050baf00050c0a000390030b000340000900042100050d2502030a000390030b000340002400032100050e2502020a00039003002500042100050f250202410006010800030205120a00039003000900",
        "05210005132502023f00020a000390030b0003400009000421000514f10005150a000390030b000340000000020200051601000300080001020304050607080000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let _capture = Capture::open(200., 320., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 200., height: 320. }, accessibility: true, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let parts = |told: &FieldSpeech, text: &str| told.runs.runs().map(|run| text[run.bytes].to_owned()).collect::<Vec<_>>();
    let is_quiet = |told: &FieldSpeech| told.lines.is_empty() && told.selection.is_none();
    let mut told = |name: &str, edit: Option<&TextEdit>| {
        surface.now += 1.;
        let time = surface.now;
        let snapshot = page.snapshot().unwrap();
        let row = snapshot.access.iter().position(|node| node.label == name).unwrap();
        let instance = snapshot.access[row].instance;
        let identity = snapshot.session.instances()[instance as usize].identity;
        let focus = PageInput::Focus(edit.map(|_| instance));
        let update = edit.map(|edit| PageInput::Field(FieldUpdate { identity, edit, key_window: true }));
        let inputs: Vec<_> = [focus].into_iter().chain(update).map(|event| TimedInput { time, event }).collect();
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let unseen = NativePage::default().field_speech(&snapshot, row as u32).unwrap();
        native.proof_scene(&snapshot).unwrap();
        let frame = snapshot.display.layers.iter().find(|layer| layer.instance == instance).unwrap().frame;
        (native.field_speech(&snapshot, row as u32).unwrap(), unseen, frame)
    };

    let long = "one two three four five six\n\nend\n";
    for (name, text) in [("Note", "ab שלום 12"), ("Long", long), ("Word", "news"), ("Empty", ""), ("Find", "news"), ("To", "news")] {
        let multiline = name == "Long";
        let (calm, ..) = told(name, None);
        let calm = calm.unwrap();
        assert_eq!(parts(&calm, text).concat(), text, "{name}");
        assert!(is_quiet(&calm) && calm.runs.runs().all(|run| !run.is_backwards), "{name}");

        let mut edit = TextEdit::new(text, 0, multiline);
        edit.select(0, 0);
        let (edited, unseen, frame) = told(name, Some(&edit));
        let (edited, unseen) = (edited.unwrap(), unseen.unwrap());
        assert_eq!(parts(&edited, text).concat(), text, "{name}");
        assert_eq!(parts(&unseen, text).concat(), text, "{name}");
        assert!(unseen.lines.is_empty() && unseen.selection.is_some(), "{name}");
        assert_eq!(edited.lines.len(), edited.runs.runs().count(), "{name}");
        for (run, line) in edited.runs.runs().zip(&edited.lines) {
            let Some(line) = line else { continue };
            assert!(line.frame.x >= 0. && line.frame.x + line.frame.width <= frame.width, "{name} {line:?}");
            assert!(line.frame.y >= 0. && line.frame.y < frame.height, "{name} {line:?}");
            assert_eq!(line.characters.len(), run.characters.len(), "{name}");
            for pair in line.characters.windows(2) {
                assert!((pair[0].x + pair[0].width - pair[1].x).abs() < 0.01, "{name} {pair:?}");
            }
            let whole: f64 = line.characters.iter().map(|character| character.width).sum();
            assert!((whole - line.frame.width).abs() < 0.01, "{name} {whole} {line:?}");
        }
        if multiline {
            let lines = parts(&edited, text);
            assert_eq!(parts(&calm, text), lines);
            assert_eq!(edited.runs.runs().map(|run| run.line).collect::<Vec<_>>(), (0..lines.len()).collect::<Vec<_>>());
            assert!(lines.len() > 5 && lines.ends_with(&["\n".into(), "end\n".into(), "".into()]), "{lines:?}");
            assert_eq!(parts(&unseen, text), ["one two three four five six\n", "\n", "end\n", ""]);
            let tops: Vec<_> = edited.lines.iter().flatten().map(|line| line.frame.y).collect();
            assert!(tops.len() < lines.len() && tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
        } else if name == "Note" {
            let hebrew: Vec<_> = edited.runs.runs().filter(|run| run.is_backwards).map(|run| text[run.bytes].trim().to_owned()).collect();
            assert_eq!(hebrew, ["שלום"]);
        } else {
            assert_eq!(edited.lines.iter().flatten().count(), 1, "{name}");
        }
    }
    let mut dots = TextEdit::new("••••", 0, false);
    dots.select(0, 4);
    for name in ["Secure", "Secret"] {
        for edit in [None, Some(&dots)] {
            let (told, unseen, _) = told(name, edit);
            assert!(told.is_none() && unseen.is_none(), "{name}");
        }
    }
}

#[test]
fn a_search_field_tells_its_letters_at_rest_while_it_still_slides() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageEvent, PageInput, SlotId, StateInput, TimedInput},
    };
    let hex = "4c4f4f4d0400030001740446696e64000101050000000001240003210005022502000a00039003000000000700";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let _capture = Capture::open(200., 40., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 200., height: 40. }, accessibility: true, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let identity = page.snapshot().unwrap().session.instances()[0].identity;
    let mut native = NativePage::default();
    native.proof_scene(&page.snapshot().unwrap()).unwrap();
    let mut told = |time, text| {
        let edit = TextEdit::new(text, 0, false);
        surface.now = time;
        let update = PageInput::Field(FieldUpdate { identity, edit: &edit, key_window: true });
        let inputs = [PageInput::Focus(Some(0)), update].map(|event| TimedInput { time, event });
        let (snapshot, _) = page.step_inputs(&[PageEvent::Set(SlotId(0), StateInput::Text(text))], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        native.proof_scene(&snapshot).unwrap();
        native.field_speech(&snapshot, 0).unwrap().unwrap().lines
    };
    told(1., "");
    let sliding = told(1.05, "news");
    let [sliding, rest] = [sliding, told(9., "news")].map(|lines| lines.into_iter().next().unwrap().unwrap());
    assert_eq!(sliding.characters.len(), 4);
    assert_eq!(sliding.characters, rest.characters);
    assert!((sliding.frame.x - rest.frame.x).abs() < 0.001, "{:?} {:?}", sliding.frame, rest.frame);
}

#[test]
fn the_menu_of_a_field_is_drawn_where_its_rows_are() {
    use loom_render::{Frame, edit_menu::EditCommand, page_text::field::TextEdit, runtime::Point};
    let hex = concat!(
        "4c4f4f4d0400060001740568656c6c6f044e616d650a746f704c656164696e670723653865386538000101050200000002090004210005032502000a0003b8030b000340000200040a0003e0030b0003",
        "8804020005041100050501000100000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(240., 260., 2.).unwrap();
    let mut measure = DesktopMeasurer::new(2.);
    let mut surface = PageSurface { viewport: Size { width: 240., height: 260. }, ..Default::default() };
    surface.grid.backing = 2.;
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let pose = std::cell::Cell::new(Pose::default());
    let mut draw = |page: &mut Page<'_>, native: &mut NativePage, now: f64| {
        surface.now = now;
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.pose(pose.get());
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let plain = draw(&mut page, &mut native, 0.);
    let field = page.snapshot().unwrap().session.instances()[1].identity;
    let offer = page.edit_offer(field, &TextEdit::new("hello", 0, false), None).unwrap();
    native.open_edit_menu(&mut page, Point { x: 60., y: 20. }, offer).unwrap();
    let menu = page.edit_menus().open().unwrap().clone();

    let is_white = |image: &image::RgbaImage, x: f64, y: f64| image[((x * 2.) as u32, (y * 2.) as u32)].0 == [255; 4];
    let is_panel = |image: &image::RgbaImage, Frame { x, y, width, height }: Frame| {
        let [middle, beside] = [x + width / 2., y + height / 2.];
        let inside = [[x + 1., beside], [x + width - 1.5, beside], [middle, y + 1.], [middle, y + height - 1.5]];
        let outside = [[x - 1., beside], [x + width + 1., beside], [middle, y - 1.], [middle, y + height + 1.]];
        inside.iter().all(|&[x, y]| is_white(image, x, y)) && !outside.iter().any(|&[x, y]| is_white(image, x, y))
    };
    let mut now = 1.;
    let (image, scale) = loop {
        let image = draw(&mut page, &mut native, now);
        let [_, Some(shown)] = page.edit_menus().shown() else { panic!("{now}") };
        if shown.pose.scale > 0.85 {
            assert_eq!(shown.pose.opacity, 1.);
            break (image, shown.pose.scale);
        }
        now += 1. / 120.;
    };
    assert!(scale < 0.97, "{scale}");
    let about = |anchor: f64, edge: f64| anchor + (edge - anchor) * scale;
    let Frame { x, y, width, height } = menu.frame;
    let smaller = Frame { x: about(menu.anchor.x, x), y: about(menu.anchor.y, y), width: width * scale, height: height * scale };
    assert!(is_panel(&image, smaller) && !is_panel(&image, menu.frame));

    let open = draw(&mut page, &mut native, 9.);
    assert!(is_panel(&open, menu.frame));
    pose.set(Pose { t: Affine { a: 0.5, d: 0.5, tx: 10., ty: 8., ..Affine::IDENTITY }, ..Default::default() });
    let half = Frame { x: 10. + x / 2., y: 8. + y / 2., width: width / 2., height: height / 2. };
    assert!(is_panel(&draw(&mut page, &mut native, 9.), half));
    pose.set(Pose::default());
    assert!(draw(&mut page, &mut native, 9.) == open);
    let darkest = |image: &image::RgbaImage, row: Frame| {
        let columns = (row.x * 2.) as u32..((row.x + row.width) * 2.) as u32;
        let rows = (row.y * 2.) as u32 + 2..((row.y + row.height) * 2.) as u32 - 2;
        rows.flat_map(|y| columns.clone().map(move |x| (x, y))).map(|at| image[at].0[1]).min().unwrap()
    };
    for row in &menu.rows {
        let ink = darkest(&open, row.frame);
        assert_eq!(row.enabled, [EditCommand::Paste, EditCommand::SelectAll].contains(&row.command));
        assert!(if row.enabled { ink < 60 } else { (120..200).contains(&ink) }, "{} {ink}", row.title);
    }
    let line = menu.separators().next().unwrap();
    assert!(!is_white(&open, line.x + 2., line.y + 0.25) && is_white(&open, line.x - 2., line.y + 0.25));

    let paste = menu.rows[4].frame;
    page.edit_menus().point_at(Point { x: paste.x + 80., y: paste.y + 13. });
    let chosen = draw(&mut page, &mut native, 9.);
    let [red, _, blue, _] = chosen[((paste.x * 2.) as u32 + 4, (paste.y * 2.) as u32 + 26)].0;
    assert!(blue > 180 && red < 90, "{red} {blue}");
    let is_same = |row: Frame| darkest(&chosen, row) == darkest(&open, row);
    assert!(menu.rows.iter().filter(|row| row.command != EditCommand::Paste).all(|row| is_same(row.frame)));

    page.edit_menus().close();
    draw(&mut page, &mut native, 10.);
    assert!(draw(&mut page, &mut native, 10.1) != plain);
    assert!(draw(&mut page, &mut native, 10.3) == plain);
}

#[test]
fn a_tooltip_lies_over_its_page_while_it_is_open() {
    use loom_render::runtime::{PageInput, Point, Tap, TimedInput};

    let hex = concat!(
        "4c4f4f4d040003000723323234343636055265706c79000000000001110004110005010a000390030b0003c801bd000502",
        "000000000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(200., 100., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 200., height: 100. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    page.set_keeps_tooltip(true);
    let mut native = NativePage::default();
    let mut shown = |now, point: Option<[f64; 2]>| {
        surface.now = now;
        let inputs = point.map(|[x, y]| TimedInput {
            time: now,
            event: PageInput::Hover { point: Point { x, y }, leave_local: None, content_changed: false },
        });
        let tap = |_, _, _| Tap::default();
        let (snapshot, _) = page.step_inputs(&[], inputs.as_slice(), surface, &mut measure, tap).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap()
    };
    let plain = shown(0., Some([20., 10.])).unwrap();
    assert!(shown(0.9, None).is_none());
    let open = shown(1., None).unwrap();
    assert!(shown(5., None).is_none());
    let changed: Vec<_> = plain.enumerate_pixels().filter(|&(x, y, pixel)| pixel != open.get_pixel(x, y)).map(|(x, y, _)| [x, y]).collect();
    assert!([30, 40].map(|x| [x, 32]).iter().all(|inside| changed.contains(inside)));
    assert!(changed.iter().all(|&[x, y]| (0..100).contains(&x) && (15..75).contains(&y)));
    assert!(shown(11., None).unwrap() == plain);
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn the_links_of_a_text_are_told_where_swift_finds_them() {
    use loom_render::Frame;
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let joined = |all: &mut Vec<(String, [f64; 4])>, target: &str, [left, top, right, bottom]: [f64; 4]| {
        match all.iter_mut().find(|(name, _)| name == target) {
            Some((_, edges)) => {
                *edges = [edges[0].min(left), edges[1].min(top), edges[2].max(right), edges[3].max(bottom)];
            }
            None => all.push((target.to_owned(), [left, top, right, bottom])),
        }
    };
    let mut compared = 0;
    for part in include_str!("tests/link_areas.txt").split("page ").skip(1) {
        let mut lines = part.lines();
        let [name, direction, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut measure = DesktopMeasurer::new(1.);
        let viewport = Size { width: 200., height: 120. };
        let surface = PageSurface { viewport, right_to_left: direction == "rtl", accessibility: true, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut areas = Vec::new();
        for line in lines {
            let words: Vec<_> = line.split(' ').collect();
            let [top, bottom] = [words[0], words[1]].map(|row| row.parse::<f64>().unwrap());
            for word in &words[2..] {
                let (range, target) = word.split_once('=').unwrap();
                let (left, right) = range.split_once('-').unwrap();
                let [left, right] = [left, right].map(|half| half.parse::<f64>().unwrap());
                joined(&mut areas, target, [left / 2., top / 2., right / 2., (bottom + 1.) / 2.]);
            }
        }
        let view = page.snapshot().unwrap();
        let place = |instance| view.display.layers.iter().find(|layer| layer.instance == instance).unwrap().frame;
        let links = |node| loom_render::text::text_links(view.session, view.layout, node).unwrap();
        let rows: Vec<_> = view.access.iter().map(|node| (place(node.instance), links(node))).collect();
        let mut told = Vec::new();
        for (row, (at, links)) in rows.iter().enumerate() {
            let frames = page.link_frames(row as u32, &mut measure).unwrap();
            assert_eq!(frames.len(), links.len());
            for (link, frame) in links.iter().zip(frames) {
                let Some(Frame { x, y, width, height }) = frame else { continue };
                joined(&mut told, &link.target, [at.x + x, at.y + y, at.x + x + width, at.y + y + height]);
            }
        }
        if ["trailing", "turned"].contains(&name) {
            continue;
        }
        let sized = ["sizes", "over-links", "cut-big-base-tail", "cut-big-base-middle"].contains(&name);
        told.retain(|(target, _)| name != "spoiler" || target == "a");
        areas.retain(|(target, _)| name != "spoiler" || target == "a");
        assert_eq!(told.len(), areas.len(), "{name} {told:?}");
        for (target, [left, top, right, bottom]) in &areas {
            let [x, y, end, under] = told.iter().find(|(name, _)| name == target).unwrap().1;
            assert!((x.max(0.) - left).abs() <= 0.5 && (end - right).abs() <= 0.5, "{name} {target}");
            assert!(sized || (y - top).abs() < 1.5 && (under.min(viewport.height) - bottom).abs() < 1.5, "{name} {target}");
        }
        compared += areas.len();
    }
    assert!(compared > 30, "{compared}");
}

fn field_picture(capture: &mut Capture, scale: f64, secure: bool, text: &str, selection: Option<[usize; 2]>, now: f64) -> image::RgbaImage {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageEvent, PageInput, SlotId, StateInput, TimedInput},
    };
    let hex = include_str!("../runtime/tests/fixtures/secure-field.txt").trim_end();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(scale);
    let mut surface = PageSurface { viewport: Size { width: 220., height: 52. }, ..Default::default() };
    surface.grid.backing = scale;
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let instances = page.snapshot().unwrap().session.instances();
    let field = instances.iter().position(|i| i.kind == loom_render::Kind::TextField as u8).unwrap();
    let identity = instances[field].identity;
    let mut edit = TextEdit::new(text, 0, false);
    let mut inputs = Vec::new();
    if let Some([anchor, caret]) = selection {
        edit.select(anchor, caret);
        inputs.push(PageInput::Focus(Some(field as u32)));
        inputs.push(PageInput::Field(FieldUpdate { identity, edit: &edit, key_window: true }));
    }
    let inputs: Vec<_> = inputs.into_iter().map(|event| TimedInput { time: 0., event }).collect();
    let state = [PageEvent::Set(SlotId(0), StateInput::Text(text)), PageEvent::Set(SlotId(1), StateInput::Bool(secure))];
    page.step_inputs(&state, &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
    surface.now = now;
    let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let scene = native.proof_scene(&snapshot).unwrap();
    let mut presenter = Presenter::default();
    let screen = Surface { width: 220., height: 52., scale: scale as f32, effects: false };
    presenter.update(screen, scene.revision(), scene.frame()).unwrap();
    let drawn = presenter.scene.as_ref().unwrap().items().iter().any(|item| matches!(item.shape, Shape::Text(..)));
    assert_eq!(drawn, !secure);
    capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
    capture.expose().unwrap()
}

fn changed_columns(a: &image::RgbaImage, b: &image::RgbaImage) -> Vec<u32> {
    (0..a.width()).filter(|&x| (0..a.height()).any(|y| a.get_pixel(x, y) != b.get_pixel(x, y))).collect()
}

#[test]
fn a_secure_field_shows_its_caret_and_selection_between_the_dots() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let mut capture = Capture::open(220., 52., scale as f32).unwrap();
        let mut shot = |text: &str, selection, now| field_picture(&mut capture, scale, true, text, selection, now);
        let away = shot("illi", None, 0.);
        assert!(shot("WM語ж", None, 0.) == away);
        let mut places = Vec::new();
        for at in 0..=4 {
            let shown = shot("illi", Some([at, at]), 0.);
            assert!(shot("WM語ж", Some([at, at]), 0.) == shown);
            assert!(shot("illi", Some([at, at]), 0.6) == away);
            let caret = changed_columns(&shown, &away);
            assert!((1..=scale.ceil() as usize).contains(&caret.len()), "{scale} {at} {caret:?}");
            places.push(caret[0]);
        }
        assert!(places.is_sorted_by(|a, b| a < b), "{scale} {places:?}");
        let marked = shot("illi", Some([1, 3]), 0.);
        assert!(shot("WM語ж", Some([1, 3]), 0.6) == marked);
        let columns = changed_columns(&marked, &away);
        let ends = [columns[0], columns[columns.len() - 1] + 1];
        assert!(ends[0].abs_diff(places[1]) <= 1 && ends[1].abs_diff(places[3]) <= 1, "{scale} {ends:?} {places:?}");
    }
}

#[test]
fn a_counter_rolls_only_from_a_number_that_was_seen() {
    let hex = "4c4f4f4d040007000573686f776e016e072366663030303011666164652f302e327c666164652f302e3205656e746572066368616e67650002010102030e00040201010a0101010001000203010100030206010201000002010001030303000400010012000503830002330005040013000001000f000126010101010202050000060001000700";
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut capture = Capture::open(100., 40., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let viewport = Size { width: 100., height: 40. };
    let at = |now| PageSurface { viewport, now, ..Default::default() };
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut shown = |steps: &[(f64, Option<&str>)]| {
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], at(0.), &mut measure).unwrap();
        let mut native = NativePage::default();
        for &(now, name) in steps {
            let events: Vec<_> = name.iter().map(|&name| loom_render::runtime::PageEvent::Handler(name, &[])).collect();
            let snapshot = page.step(&events, &[], at(now), &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        }
        capture.expose().unwrap().into_raw()
    };
    let (enter, change) = (Some("enter"), Some("change"));
    let known = shown(&[(1., change), (1., enter), (1.1, None)]);
    assert!(shown(&[(1., enter), (1., change), (1.1, None)]) == known);
    let still = shown(&[(1., change), (1., enter), (2., None)]);
    assert!(shown(&[(1., enter), (1.5, None), (2., change), (2.1, None)]) != still);
    assert!(shown(&[(1., enter), (1.5, None), (2., change), (3., None)]) == still);
}

#[test]
fn pressed_hidden_words_fade_in_and_then_look_like_plain_words() {
    let hidden = "4c4f4f4d06000b0004746578740473656520046c696e6b0773706f696c65720161044848484804206e6f770723303030303030076c656164696e670723666666666666020101030304010000000000010300077d00060308000502080105050205060800050719000328120005080a0003c0020b000350020005091100050a00000000070000";
    let plain = "4c4f4f4d06000a0004746578740473656520046c696e6b0161044848484804206e6f770723303030303030076c656164696e6707236666666666660201010203010000000000010300077d000603080005020801050405050800050619000328120005070a0003c0020b000350020005081100050900000000070000";
    let bytes = |hex: &str| -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    };
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut capture = Capture::open(160., 40., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let viewport = Size { width: 160., height: 40. };
    let at = |now| PageSurface { viewport, now, inactive: true, ..Default::default() };
    let mut shown = |page: &mut Page<'_>, native: &mut NativePage, measure: &mut DesktopMeasurer, now| {
        let snapshot = page.step(&[], &[], at(now), measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap().into_raw()
    };
    let [hidden, plain] = [bytes(hidden), bytes(plain)];
    let mut page = Page::open_bytes(&plain, Trust::App, &[], &[], at(0.), &mut measure).unwrap();
    let whole = shown(&mut page, &mut NativePage::default(), &mut measure, 0.);
    let mut page = Page::open_bytes(&hidden, Trust::App, &[], &[], at(0.), &mut measure).unwrap();
    let mut native = NativePage::default();
    let covered = shown(&mut page, &mut native, &mut measure, 0.);
    assert_eq!(clicked_link(&mut page, at(1.), &mut measure, 10., 20.), None);
    assert_eq!(shown(&mut page, &mut native, &mut measure, 2.), covered);
    assert_eq!(clicked_link(&mut page, at(3.), &mut measure, 60., 20.), None);
    let half = shown(&mut page, &mut native, &mut measure, 3.1);
    assert!(covered != whole && half != covered && half != whole);
    assert!(shown(&mut page, &mut native, &mut measure, 3.2) == whole);
    assert_eq!(clicked_link(&mut page, at(4.), &mut measure, 60., 20.).as_deref(), Some("a"));
}

#[test]
fn the_caret_in_mixed_directions_stands_where_swift_puts_it() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut capture = Capture::open(220., 52., 2.).unwrap();
    for (text, from_left) in [
        ("ab אבג cd", &[0, 1, 2, 3, 5, 4, 6, 7, 8, 9][..]),
        ("אב abc גד", &[9, 8, 7, 6, 4, 5, 3, 2, 1, 0]),
        ("12 אב", &[5, 4, 3, 2, 1, 0]),
    ] {
        let mut shot = |selection| field_picture(&mut capture, 2., false, text, selection, 0.);
        let away = shot(None);
        let mut places: Vec<_> = (0..from_left.len()).map(|at| (changed_columns(&shot(Some([at, at])), &away)[0], at)).collect();
        places.sort();
        assert_eq!(places.iter().map(|place| place.1).collect::<Vec<_>>(), from_left, "{text} {places:?}");
        assert!(places.windows(2).all(|pair| pair[0].0 < pair[1].0), "{text} {places:?}");
    }
}

fn field_with_lines() -> Vec<u8> {
    let hex = include_str!("../runtime/tests/fixtures/field-lines.txt").trim_end();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn misspelled_words_have_dots_under_them() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageEvent, PageInput, SlotId, StateInput, TimedInput},
    };
    let bytes = field_with_lines();
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let mut capture = Capture::open(100., 60., scale as f32).unwrap();
        let mut measure = DesktopMeasurer::new(scale);
        let mut surface = PageSurface { viewport: Size { width: 100., height: 60. }, ..Default::default() };
        surface.grid.backing = scale;
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let identity = page.snapshot().unwrap().session.instances()[0].identity;
        let mut native = NativePage::default();
        let mut shown = |text: &str, marks: &[std::ops::Range<usize>], focused: bool| {
            surface.now += 1.;
            let edit = TextEdit::new(text, 0, true);
            let mut inputs = vec![PageInput::Focus(focused.then_some(0))];
            if focused {
                inputs.push(PageInput::Field(FieldUpdate { identity, edit: &edit, key_window: false }));
            }
            let inputs: Vec<_> = inputs.into_iter().map(|event| TimedInput { time: surface.now, event }).collect();
            let state = [PageEvent::Set(SlotId(0), StateInput::Text(text))];
            page.step_inputs(&state, &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
            if !marks.is_empty() {
                page.mark_misspelled(identity, text, marks).unwrap();
            }
            let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        let red = |image: &image::RgbaImage| -> [Vec<u32>; 2] {
            let found: Vec<_> = image.enumerate_pixels().filter(|(_, _, p)| p.0[0] > 200 && p.0[1] < 120 && p.0[2] < 120).map(|(x, y, _)| (x, y)).collect();
            [found.iter().map(|p| p.0).collect(), found.iter().map(|p| p.1).collect()].map(|mut all: Vec<u32>| {
                all.sort();
                all.dedup();
                all
            })
        };
        let plain = shown("the wrold", &[], false);
        assert!(red(&plain).iter().all(Vec::is_empty));
        let marked = shown("the wrold", &[4..9], false);
        let [columns, rows] = red(&marked);
        let ends = |all: &[u32]| [all[0], all[all.len() - 1]].map(|at| f64::from(at) / scale);
        assert!(ends(&columns)[0] > 25. && ends(&columns)[1] < 70., "{scale} {columns:?}");
        assert!(ends(&rows)[1] - ends(&rows)[0] < 3. && ends(&rows)[0] > 15., "{scale} {rows:?}");
        assert_eq!(red(&shown("the wrold", &[4..9], true)), [columns, rows]);
        assert!(shown("the wrold", &[], false) == marked);
        assert!(red(&shown("the world", &[], false)).iter().all(Vec::is_empty));
    }
}

#[test]
fn a_field_with_several_lines_scrolls_to_its_caret() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageEvent, PageInput, SlotId, StateInput, TimedInput},
    };
    let bytes = field_with_lines();
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let text = "one\ntwo\nthree\nfour\nfive";
    let mut capture = Capture::open(100., 60., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 60. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let identity = page.snapshot().unwrap().session.instances()[0].identity;
    let mut native = NativePage::default();
    let mut shown = |text: &str, caret: Option<usize>| {
        surface.now += 1.;
        let mut edit = TextEdit::new(text, 0, true);
        let mut inputs = vec![PageInput::Focus(caret.map(|_| 0))];
        if let Some(at) = caret {
            edit.select(at, at);
            inputs.push(PageInput::Field(FieldUpdate { identity, edit: &edit, key_window: true }));
        }
        let inputs: Vec<_> = inputs.into_iter().map(|event| TimedInput { time: surface.now, event }).collect();
        let state = [PageEvent::Set(SlotId(0), StateInput::Text(text))];
        let (snapshot, _) = page.step_inputs(&state, &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let rows = |image: &image::RgbaImage, found: fn([u8; 4]) -> bool| -> Vec<u32> {
        (0..60).filter(|&y| (10..90).any(|x| found(image[(x, y)].0))).collect()
    };
    let ink = |image: &image::RgbaImage| rows(image, |[r, g, b, _]| r < 120 && g < 120 && b < 120);
    let caret = |image: &image::RgbaImage| rows(image, |[r, g, b, _]| r.max(g).max(b) - r.min(g).min(b) > 100);
    let rest = ink(&shown(text, None));
    let start = shown(text, Some(0));
    assert_eq!(ink(&start), rest);
    assert!((4..8).contains(&caret(&start)[0]));

    let end = shown(text, Some(text.len()));
    assert_ne!(ink(&end), rest);
    assert!((50..=55).contains(caret(&end).last().unwrap()), "{:?}", caret(&end));
    assert!(ink(&end).iter().all(|y| (5..55).contains(y)), "{:?}", ink(&end));

    let above = shown(text, Some(16));
    assert_eq!(ink(&above), ink(&end));
    assert!(caret(&above)[0] < caret(&end)[0]);
    assert_eq!(ink(&shown(text, Some(0))), rest);
    assert_eq!(ink(&shown(text, None)), rest);

    for text in ["one\n", "one\ntwo\nthree\n"] {
        let last = shown(text, Some(text.len()));
        assert!(caret(&last)[0] > *ink(&last).last().unwrap() && *caret(&last).last().unwrap() <= 55, "{text:?} {:?}", caret(&last));
    }
}

#[test]
fn a_row_ends_before_every_line_break() {
    use super::super::desktop_field::{clusters, laid_rows, words};
    use loom_render::{
        page_text::{
            field::TextEdit,
            field_display::FieldUpdate,
            input_keys::System,
            typing::{Segmented, Typed, Typing},
        },
        runtime::{PageEvent, PageInput, SlotId, StateInput, TimedInput},
    };
    let bytes = field_with_lines();
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut capture = Capture::open(100., 60., 1.).unwrap();
    let mut wrong = vec![];
    for mark in ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
        let text = format!("one{mark}two");
        let mut measure = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 100., height: 60. }, now: 1., ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let identity = page.snapshot().unwrap().session.instances()[0].identity;
        let mut edit = TextEdit::new(&text, 0, true);
        edit.select(0, 0);
        let inputs = [PageInput::Focus(Some(0)), PageInput::Field(FieldUpdate { identity, edit: &edit, key_window: true })]
            .map(|event| TimedInput { time: 1., event });
        let state = [PageEvent::Set(SlotId(0), StateInput::Text(&text))];
        let (snapshot, _) = page.step_inputs(&state, &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let rows = laid_rows(snapshot.layout);
        let units: Vec<_> = rows.rows.iter().map(|row| row.units.clone()).collect();
        let mut field = Typing::new(identity, &text, true, 0, System::Linux);
        field.editor.edit.select(0, 0);
        let end = Typed::Key { code: 119, letter: None, flags: 0 };
        field.apply(&Segmented { clusters, words }, &rows, System::Linux, end).unwrap();
        let caret = field.editor.edit.caret();
        if units != [0..3, 4..7] || caret != 3 {
            wrong.push((mark, units, caret));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn words_written_without_spaces_are_cut_as_in_swift() {
    use super::super::desktop_field::words;
    for (text, cuts) in [
        ("中文字符", &[0, 2, 4][..]),
        ("日本語", &[0, 3]),
        ("我们明天去北京大学图书馆看书", &[0, 2, 4, 5, 7, 9, 11, 12, 14]),
        ("新しい写真を送ってください", &[0, 3, 5, 6, 7, 9, 11, 13]),
        ("ภาษาไทยง่าย", &[0, 4, 7, 11]),
        ("𠮷中文", &[0, 2, 4]),
    ] {
        assert_eq!(words(text), cuts, "{text}");
    }
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn the_mouse_selects_in_a_field_as_in_swift() {
    use super::super::desktop_field::{clusters, laid_room, laid_rows, laid_spot, words};
    use loom_render::{
        page_text::{input_keys::System, keyboard, typing::{Press, Rows, Segmented, Typed}},
        runtime::Point,
    };
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    for play in include_str!("../runtime/tests/fixtures/field-drag.txt").split("== ").skip(1) {
        let (head, steps) = play.split_once('\n').unwrap();
        let [name, width, height, hex] = head.split(' ').collect::<Vec<_>>()[..] else { panic!("{head}") };
        let [width, height] = [width, height].map(|side| side.parse::<f64>().unwrap());
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut capture = Capture::open(width as f32, height as f32, 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let mut surface = PageSurface { viewport: Size { width, height }, now: 1., ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        page.set_scene_only(true);
        let mut native = NativePage::default();
        for (at, line) in steps.lines().enumerate() {
            let (step, expected) = line.split_once(" | ").unwrap();
            let (action, numbers) = step.split_once(' ').unwrap();
            let numbers: Vec<f64> = numbers.split(' ').filter_map(|n| n.parse().ok()).collect();
            let point = |x: usize| Point { x: numbers[x], y: numbers[x + 1] };
            let mut told = Vec::new();
            match action {
                "wait" => {
                    surface.now += numbers[0];
                    let scroll = page.typing().and_then(|typing| typing.drag.take_scroll(surface.now));
                    told.extend(scroll.and_then(|point| page.drag_field(point, surface.now, laid_room, laid_spot)).map(|hit| Typed::hit(hit, 1, true)));
                }
                "move" => told.extend(
                    page.drag_field(point(0), surface.now, laid_room, laid_spot)
                        .map(|hit| Typed::hit(hit, 1, true)),
                ),
                "up" => page.typing().unwrap().drag.release(),
                "key" => told.push(Typed::Key { code: 124, letter: None, flags: keyboard::SHIFT }),
                "down" => {
                    let (focused, room) = (page.focused_identity(), laid_room(page.snapshot().unwrap().layout));
                    let place = usize::from(name == "two" && numbers[1] > 60.);
                    let press = Press { point: point(0), clicks: 1, extends: numbers[3] == 1. };
                    let focus = Typed::Focus(Some(place), Some(press));
                    page.type_into(focus, &Segmented { clusters, words }, &Rows::default(), System::Linux, surface, &mut measure).unwrap();
                    page.press_field(room, focused, true, surface.now);
                    let hit =
                        laid_spot(page.snapshot().unwrap().layout, press.point, false).unwrap();
                    told.push(Typed::hit(hit, 1, press.extends));
                }
                _ => panic!("{line}"),
            }
            for input in told {
                let rows = laid_rows(page.snapshot().unwrap().layout);
                page.type_into(input, &Segmented { clusters, words }, &rows, System::Linux, surface, &mut measure).unwrap();
            }
            page.step(&[], &[], surface, &mut measure).unwrap();
            page.ensure_field_labels().unwrap();
            let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            if name == "wrapped" && at == 1 {
                use loom_render::page_text::typing::Typing;
                let identity = page.focused_identity().unwrap();
                let layout = page.snapshot().unwrap().layout;
                let rows = laid_rows(layout);
                let first = &rows.rows[0];
                let end = first.units.end;
                assert_eq!(end, rows.rows[1].units.start);
                let rules = Segmented { clusters, words };
                let mut field = Typing::new(
                    identity,
                    page.field_edit().unwrap().text(),
                    true,
                    0,
                    System::Linux,
                );
                let home = Typed::Key {
                    code: 115,
                    letter: None,
                    flags: 0,
                };
                for (line, x) in [
                    (first, rows.area.x + rows.area.width - 1.),
                    (&rows.rows[1], rows.area.x),
                ] {
                    let point = Point {
                        x,
                        y: line.y + line.height / 2.,
                    };
                    let hit = laid_spot(layout, point, false).unwrap();
                    assert_eq!(hit.index, end);
                    field
                        .apply(&rules, &rows, System::Linux, Typed::hit(hit, 1, false))
                        .unwrap();
                    field.apply(&rules, &rows, System::Linux, home).unwrap();
                    assert_eq!(field.editor.edit.caret(), line.units.start);
                }
            }
            let view = laid_room(page.snapshot().unwrap().layout).map(|room| room.view);
            let shown = page.typing().zip(view).map_or("-".to_owned(), |(typing, [shift, scroll])| {
                let edit = &typing.editor.edit;
                format!("{} {} | {shift:?} {scroll:?}", edit.anchor(), edit.caret())
            });
            assert_eq!(shown, expected, "{name} {at}: {step}");
        }
    }
}

fn fractional_box(
    [factor, backing]: [f64; 2],
    [width, height]: [f64; 2],
    border: f64,
    left: f64,
    offset: f64,
    opacity: f64,
) -> Option<Vec<(gpui::Bounds<gpui::Pixels>, f32)>> {
    use crate::desktop::stage::PathStyleKey;
    use loom_render::runtime::{Grid, SlotId, StateInput};

    let _guard = media::tests::exclusive();
    let hex = concat!(
        "4c4f4f4d06000b00017701680465646765046c65667402647805616c70686107233362383266360723316533",
        "613861076c656164696e6709706978656c536e617001010a000601040000000000a054400204666666666626",
        "48400304000000000000f83f0403000503000603020006010100010101010102010104010105010103000211",
        "000a110005070a01000b0101fc000113000314140005081501022c01032d0003001601040000000402000509",
        "0801050a0003f0010b0003a001010001000008000200",
    );
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let state = [(0, width), (1, height), (2, border), (3, left), (4, offset), (5, opacity)]
        .map(|(slot, value)| (SlotId(slot), StateInput::Double(value)));
    let grid = Grid { factor, backing };
    let mut measure = DesktopMeasurer::new(grid.density());
    let surface = PageSurface {
        viewport: Size { width: 120., height: 80. },
        grid,
        ..Default::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &state, &[], surface, &mut measure).unwrap();
    let snapshot = page.snapshot().unwrap();
    snapshot.display.drawing()?;
    let mut native = NativePage::default();
    let scene = native.proof_scene(&snapshot).unwrap();
    let mut presenter = Presenter::default();
    let view = Surface { width: 120., height: 80., scale: grid.density() as f32, effects: false };
    presenter.update(view, scene.revision(), Input::Runtime(scene.frame())).unwrap();
    let paths = presenter.scene.as_ref().unwrap().items().iter().map(|item| {
        let Shape::Path(path, _) = &item.shape else { panic!("expected an unsnapped path") };
        let width = match path.contours.style {
            PathStyleKey::Fill(_) => 0.,
            PathStyleKey::Stroke { width, .. } => f32::from_bits(width),
        };
        (path.bounds, width)
    });
    Some(paths.collect())
}

#[test]
fn a_border_between_pixels_stays_on_the_edge_of_its_box() {
    let bounds = rect(0., 15., 82.5, 48.3);
    assert_eq!(fractional_box([1., 2.], [82.5, 48.3], 1.5, 0., 0., 1.), Some(vec![(bounds, 0.), (bounds, 1.5)]));
}

#[test]
fn a_zoomed_border_follows_the_fractional_box_on_a_single_density_display() {
    let bounds = rect(0., 16., 82., 48.);
    assert_eq!(fractional_box([1.25, 1.], [82., 48.], 1.5, 0., 0., 1.), Some(vec![(bounds, 0.), (bounds, 1.5)]));
}

#[test]
fn a_border_wider_than_its_fractional_box_leaves_only_the_fill() {
    assert_eq!(fractional_box([1., 2.], [4.25, 48.], 6., 10., 0., 1.), Some(vec![(rect(10., 16., 4.25, 48.), 0.)]));
}

#[test]
fn a_fractional_box_without_a_border_keeps_its_edges() {
    assert_eq!(fractional_box([1., 2.], [82.5, 48.3], 0., 0., 0., 1.), Some(vec![(rect(0., 15., 82.5, 48.3), 0.)]));
}

#[test]
fn a_box_between_pixels_covers_its_first_column_as_in_swift() {
    for (scale, swift) in [(1., 117), (1.25, 100), (1.5, 85), (2., 53)] {
        let boxes = fractional_box([1., scale], [82., 48.], 0., 0., 0.35, 1.).unwrap();
        assert_eq!(boxes.len(), 1, "{scale}");
        let covered = 1. - (f64::from(f32::from(boxes[0].0.left())) * scale).fract();
        assert!((covered * 179. - f64::from(swift)).abs() < 1., "{covered} at {scale}");
    }
}

#[test]
fn a_box_on_whole_pixels_stays_flat() {
    assert_eq!(fractional_box([1., 2.], [82.5, 48.], 0., 0., 0.5, 1.), None);
}

#[test]
fn a_border_follows_a_box_offset_between_pixels() {
    let paths = fractional_box([1., 1.], [82., 48.], 1.5, 0., 0.35, 1.).unwrap();
    assert_eq!(paths.len(), 2);
    for ((bounds, width), expected) in paths.into_iter().zip([0., 1.5]) {
        assert!((f32::from(bounds.origin.x) - 0.35).abs() < 0.00001);
        assert_eq!(bounds, rect(f32::from(bounds.origin.x), 16., 82., 48.));
        assert_eq!(width, expected);
    }
}

#[test]
fn an_invisible_fractional_border_stays_flat() {
    assert_eq!(fractional_box([1., 1.], [82.5, 48.], 1.5, 0., 0., 0.), None);
}

#[test]
fn a_tilted_stack_blends_the_child_fill_but_not_its_border() {
    let bytes = kept_page(concat!(
        "4c4f4f4d06000a000723333339396666072366663838303003726564086d756c7469706c7904617869730b706572737065637469",
        "76650576616c756501790a6261636b67726f756e640103050607000000000004110003110005010a0003780b0003500011000611",
        "0005020a00033c0b000328140005031500030456000504000200014e000800050803e80703500200010200030a0003f0010b0003",
        "b401110005090102030000070000",
    ));
    let _guard = media::tests::exclusive();
    for scale in [1u32, 2] {
        let mut capture = Capture::open(120., 90., scale as f32).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 120., height: 90. }, dark: true, ..Default::default() };
        surface.grid.backing = scale as f64;
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut NativeHost::default()).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
        let picture = capture.render_checkpoint(&mut CaptureHistory::default(), scene.revision(), scene.frame()).unwrap().unwrap();
        let pixel = |x: u32| picture.get_pixel(x * scale, 45 * scale).0;
        assert_eq!(pixel(49), [255, 69, 58, 255], "border at {scale}x");
        assert_eq!(pixel(60), [51, 79, 0, 255], "fill at {scale}x");
    }
}

#[test]
fn a_box_blends_its_fill_but_keeps_the_color_of_its_border() {
    let bytes = kept_page(concat!(
        "4c4f4f4d04000600072333333939666607236666383830300723666630303030086d756c7469706c790a6261636b67726f756e64",
        "000000000003110003110005010a0003780b00035000110006110005020a00033c0b000328140005031500030456000504000200",
        "030a0003f0010b0003b401110005050200010200000700",
    ));
    let _guard = media::tests::exclusive();
    let surface = PageSurface { viewport: Size { width: 120., height: 90. }, ..Default::default() };
    let mut host = NativeHost::default();
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let snapshot = page.snapshot().unwrap();
    for scale in [1, 2] {
        let mut capture = Capture::open(120., 90., scale as f32).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        let pixel = |x| picture.get_pixel(x * scale, 45 * scale).0;
        assert_eq!(pixel(46), [255, 0, 0, 255]);
        assert_eq!(pixel(60)[0], 51);
        assert_eq!(pixel(60)[2], 0);
    }
}

#[test]
fn a_rect_blends_each_border_side_over_its_fill() {
    let multiply = kept_page(concat!(
        "4c4f4f4d060008000723333339396666072366663838303006626f74746f6d076c656164696e6703726564086d756c7469706c79",
        "0a6261636b67726f756e6401020304000000000003110003110005010a0003780b00035000110006110005020a00033c0b000328",
        "6e000800030403041400050556000506000200030a0003f0010b0003b40111000507020001020000070000",
    ));
    let multiply_as_rects = kept_page(concat!(
        "4c4f4f4d0400060007233333393966660723666638383030086d756c7469706c79037265640a6261636b67726f756e6400000000",
        "0005110003110005010a0003780b00035000110004110005020a00033c0b0003285600050300110006110005040a00033c0b0003",
        "042c0003002d0003125600050300110006110005040a0003040b0003242c00031b2d00030156000503000200030a0003f0010b00",
        "03b4011100050504000102030400000700",
    ));
    let scaled_screen = kept_page(concat!(
        "4c4f4f4d060008000723333339396666072366663838303006626f74746f6d076c656164696e67037265640673637265656e0a62",
        "61636b67726f756e6401020304000000000004110003110005010a0003780b00035000110006110005020a00033c0b0003286e00",
        "08000304030414000505560005060002000292000304930003020200010200030a0003f0010b0003b40111000507010203000007",
        "0000",
    ));
    let scaled_screen_as_rects = kept_page(concat!(
        "4c4f4f4d04000600072333333939666607236666383830300673637265656e037265640a6261636b67726f756e64000000000006",
        "110003110005010a0003780b00035000110004110005020a00033c0b0003285600050300110006110005040a00033c0b0003042c",
        "0003002d0003125600050300110006110005040a0003040b0003242c00031b2d0003015600050300020002920003049300030204",
        "000102030200030a0003f0010b0003b4011100050501040500000700",
    ));
    let _guard = media::tests::exclusive();
    let surface = PageSurface { viewport: Size { width: 120., height: 90. }, ..Default::default() };
    let render = |bytes: &[u8], scale: f32| {
        let mut host = NativeHost::default();
        let page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut capture = Capture::open(120., 90., scale).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let mut differences = Vec::new();
    for (name, sides, separate_rects) in [
        ("multiply", &multiply, &multiply_as_rects),
        ("screen at 2×1", &scaled_screen, &scaled_screen_as_rects),
    ] {
        for scale in [1., 2.] {
            let actual = render(sides, scale);
            let expected = render(separate_rects, scale);
            assert_eq!(actual.dimensions(), expected.dimensions());
            if let Some((x, y, pixel)) = actual.enumerate_pixels().find(|&(x, y, pixel)| pixel != expected.get_pixel(x, y)) {
                differences.push((name, scale, x, y, pixel.0, expected.get_pixel(x, y).0));
            }
        }
    }
    assert!(differences.is_empty(), "first different pixel at each scale: {differences:?}");
}

#[test]
fn a_view_leaves_inside_a_container_that_blends() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040008000573686f776e072330303030666607233030666630300e7c666164652f312f6c696e65617207236666303030",
        "300a746f704c656164696e6705706c75734c0001010200010101000015110003110005020a0003c8010b00032800110004110005",
        "030a0003280b000328330005040013000001010f00012601000102110003110005050a0003080b00030800020004020005060a00",
        "03280b00032856000507020304110004110005030a0003280b000328330005040013000001060f00012601000107020005020005",
        "060a0003280b00032856000507690003280108110004110005030a0003280b0003283300050400130000010a0f0001260100010b",
        "110003110005050a0003080b00030800020006020005060a0003280b0003282e00049a9999999999e93f5600050769000350020c",
        "0d110004110005030a0003280b0003283300050400130000010f0f00012601000110110003110005050a0003080b000308000200",
        "07020005060a0003280b0003289200049a9999999999e93f930004333333333333e33f5600050769000378021112020003020005",
        "060a0003c8010b000328050005090e131400000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 20., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 100., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [10, 30, 50, 70, 90].map(|x| picture.get_pixel(x, 10).0).map(|[r, g, b, _]| [r, g, b])
    };
    let near = |shown: [[u8; 3]; 5], expected: [[u8; 3]; 5]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (cyan, blue) = ([0, 255, 255], [0, 0, 255]);
    let half = [0, 128, 255];
    shown(true, 1.);
    near(shown(true, 2.), [cyan, cyan, cyan, cyan, blue]);
    shown(false, 3.);
    near(shown(false, 3.5), [half, half, half, half, blue]);
}

#[test]
fn a_view_leaves_above_a_cut_out() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d04000a000573686f776e0723303030306666072366666666303007233030666630300e7c666164652f312f6c696e6561",
        "7207233030303030300e64657374696e6174696f6e4f757407236666303030300a746f704c656164696e67000101020002010100",
        "02010005000017110003110005020a0003780b00032800110003110005030a0003280b00032800110004110005040a0003280b00",
        "0328330005050013000001020f00012601000103110004110005060a0003100b0003285600050700110004110005080a0003080b",
        "0003282c00032000020003020005090a0003280b0003280401040506110003110005030a0003280b00032800110004110005040a",
        "0003280b000328330005050013000001090f0001260100010a110004110005060a0003100b000328560005070002000402000509",
        "0a0003280b0003286900032803080b0c110003110005030a0003280b00032800110004110005040a0003280b0003283300050500",
        "130000010f0f00012601000110110004110005060a0003100b000328560005070013000001120f00012601010113020006020005",
        "090a0003280b000328130003022a000269000350030e1114020003020005090a0003780b0003280400070d151600000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(60., 20., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 60., height: 20. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        [4, 12, 18, 24, 32, 44, 52].map(|x| picture.get_pixel(x, 10).0).map(|[r, g, b, _]| [r, g, b])
    };
    let near = |shown: [[u8; 3]; 7], expected: [[u8; 3]; 7]| {
        let mut colors = shown.as_flattened().iter().zip(expected.as_flattened());
        assert!(colors.all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (blue, green, red) = ([0, 0, 255], [0, 255, 0], [255, 0, 0]);
    let (hole, half) = ([0, 128, 127], [128, 255, 0]);
    shown(true, 1.);
    near(shown(true, 2.), [blue, green, red, blue, green, green, green]);
    shown(false, 3.);
    near(shown(false, 3.5), [hole, half, red, hole, half, hole, half]);
}

#[test]
fn a_view_leaves_a_turned_card_with_a_cut_out_as_one_without() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040008000573686f776e072330303030666607236666303030300e7c666164652f312f6c696e65617207233030303030",
        "300e64657374696e6174696f6e4f75740a746f704c656164696e67000101020001010100000b110003110005020a0003f0010b00",
        "037800110006110005030a0003320b0003322c00030a2d00030a330005040013000001010f00012601000102110007110005050a",
        "00031e0b00031e1300040000000000001e402c00031e2d00031e5600050600020006020005070a0003500b0003502f0003286900",
        "031467000314020304110006110005030a0003320b0003322c00030a2d00030a330005040013000001060f000126010001070200",
        "06020005070a0003500b0003502f0003286900038c01670003140108020003020005070a0003f0010b000378030005090a000007",
        "00",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(120., 60., 1.).unwrap();
    let mut surface = PageSurface { viewport: Size { width: 120., height: 60. }, ..Default::default() };
    let mut host = NativeHost::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut shown = |is_shown, now| {
        surface.now = now;
        let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_shown))], &[], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    shown(true, 1.);
    shown(true, 2.);
    shown(false, 3.);
    for step in 1..4 {
        let picture = shown(false, 3. + f64::from(step) * 0.25);
        let differs = |&(x, y): &(u32, u32)| picture.get_pixel(x, y) != picture.get_pixel(x + 60, y);
        let differing: Vec<_> = (0..60).flat_map(|y| (0..60).map(move |x| (x, y))).filter(differs).collect();
        assert!(differing.is_empty(), "{step}: {} {differing:?}", differing.len());
        assert!(picture.get_pixel(28, 28).0[0] > 40, "{:?}", picture.get_pixel(28, 28));
    }
}

#[test]
fn a_checkpoint_keeps_the_old_side_of_a_change_at_its_own_scale() {
    use loom_render::runtime::{Grid, PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000b00026f6e072330303030666605616e676c6506636f6c6f727307236666303030300a746f704c656164696e6704",
        "66616465056375727665086475726174696f6e066c696e656172020203040208090001010100010101000006110003110005020a",
        "0003100b0003100013000001001100030a00032a0b00032a4b00080003000602050505050013000001020f000126010002010302",
        "0005020005060a0003500b000350950005072b000801050a03020104050000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let edge = |scale: f64| {
        let grid = Grid { factor: 1., backing: scale };
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, grid, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut history = CaptureHistory::default();
        let mut shown = |is_on, now| {
            surface.now = now;
            let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_on))], &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            let mut capture = Capture::open(40., 40., scale as f32).unwrap();
            capture.render_checkpoint(&mut history, scene.revision(), Input::Runtime(scene.frame())).unwrap().unwrap()
        };
        shown(false, 1.);
        let picture = shown(true, 2.);
        let last = (21. * scale) as u32;
        [last - 1, last, last + 1].map(|x| picture.get_pixel(x, (10. * scale) as u32).0[0])
    };
    assert_eq!(edge(1.), [255, 0, 0]);
    assert_eq!(edge(1.25), [255, 64, 0]);
    assert_eq!(edge(1.5), [255, 128, 0]);
    assert_eq!(edge(2.), [255, 0, 0]);
}

#[test]
fn the_old_side_of_a_card_stands_between_pixels_in_the_first_frame_of_its_flip() {
    use loom_render::runtime::{Grid, PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000800026f6e072330303030666605616e676c6506636f6c6f727307236666303030300a746f704c656164696e670a",
        "666c69704f7246616465010203040001010100010101000007110003110005020a0003100b0003100013000001001100030a0003",
        "2a0b00032a4b00080003000602050505050013000001020f0001260100020103020005020005060a00032a0b00032a9500050703",
        "0003020104020003020005060a0003500b0003500105060000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let edges = |scale: f64| {
        let grid = Grid { factor: 1., backing: scale };
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, grid, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut history = CaptureHistory::default();
        let mut shown = |is_on, now| {
            surface.now = now;
            let snapshot = page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(is_on))], &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            let mut capture = Capture::open(40., 40., scale as f32).unwrap();
            capture.render_checkpoint(&mut history, scene.revision(), Input::Runtime(scene.frame())).unwrap().unwrap()
        };
        shown(false, 1.);
        let picture = shown(true, 2.);
        let end = (21. * scale) as u32;
        [0, 1, 2, end - 1, end].map(|x| picture.get_pixel(x, (10. * scale) as u32).0[0])
    };
    assert_eq!(edges(1.25), [4, 196, 255, 255, 0]);
    assert_eq!(edges(1.5), [2, 134, 255, 255, 0]);
}

#[test]
fn the_total_of_a_pie_rolls_to_its_new_text() {
    use loom_render::motion::{CounterLine, CounterRoll, CounterSegment};
    use loom_render::runtime::{Grid, PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d06000d00056c6162656c06352e3320474205636f6c6f7205636f756e7402696407236666336233300161072333346337",
        "353901620a6261636b67726f756e6407233030303066660577686974650103030405000101050200010101000001230008410006",
        "02080005060306050708000508030205090001001400050a770003021200050b3200050c0a000390030b00039003000000000700",
        "00",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let first_opacity = |scale: f64| {
        let mut capture = Capture::open(200., 200., scale as f32).unwrap();
        let grid = Grid { factor: 1., backing: scale };
        let mut surface = PageSurface { viewport: Size { width: 200., height: 200. }, grid, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut reference = Capture::open(200., 200., scale as f32).unwrap();
        let family = if cfg!(target_os = "macos") { ".AppleSystemUIFontRounded" } else { ".SystemUIFont" };
        let face = resources::Face { family, size: 15., weight: 700., flags: 0, color: 255 };
        let glyphs: HashMap<_, _> = "0123456789. GBEmpty".chars().map(|c| {
            let bytes = TableRange { start: 0, count: 1 };
            let span = resources::Span { bytes, face, gap: 0., kern: 0., attachment: None };
            let row = resources::Row { bytes, cut: None };
            let shape = resources::ShapedText::prepare(&c.to_string(), face, &[span], &[row]).unwrap();
            let width = if c == ' ' { 4. } else { shape.measured_line(0, false).unwrap().width.ceil() };
            (c, (shape, width))
        }).collect();
        let digit = ('0'..='9').map(|c| glyphs[&c].1).fold(0., f64::max);
        let label = |text: &str| {
            let mut edges = vec![0.];
            let mut width = 0.;
            let parts = text.chars().map(|c| {
                let advance = glyphs[&c].1;
                edges.push(edges.last().unwrap() + advance);
                width += if c.is_ascii_digit() { digit } else { advance };
                CounterSegment::new(&c.to_string(), c.is_ascii_digit())
            }).collect();
            let x = (100. - width / 2.).round();
            (CounterLine::new(parts, edges, x).unwrap(), x)
        };
        let metrics = face.metrics().unwrap();
        let height = f64::from(metrics.ascent) + f64::from(metrics.descent);
        let line = LineGrid::new(height.floor(), (height.floor() * 0.12).floor(), 0.);
        let baseline = (100. - line.advance() / 2.).round() + line.baseline(0);
        let (first, mut left) = label("5.3 GB");
        let mut counter = CounterRoll::new(first);
        let mut display = 0;
        let mut shown = |value: Option<&str>, now| {
            if let Some(value) = value {
                let (next, x) = label(value);
                counter.change(next, false, now);
                left = x;
            }
            let text: Vec<_> = counter.glyphs(now).filter(|g| g.pose.opacity > 0.).map(|g| {
                let pose = g.pose;
                TextLine {
                    block: glyphs[&g.text.chars().next().unwrap()].0.handle(),
                    line: 0,
                    x: (left + g.x + g.advance * (1. - pose.scale) / 2.) as f32,
                    baseline: (baseline + height * pose.offset - 15. * 0.35 * (1. - pose.scale)) as f32,
                    scale: pose.scale as f32,
                    opacity: pose.opacity as f32,
                    tint: Some(0x0000ffff),
                }
            }).collect();
            let commands: Vec<_> = (0..text.len() as u32).map(Command::Text).collect();
            let list = DisplayList { text: &text, commands: &commands, ..Default::default() };
            display += 1;
            reference.render(Revision { session: 1, display, resources: 1 }, Input::Commands(list)).unwrap();
            let expected = reference.expose().unwrap();
            let label = value;
            surface.now = now;
            let events: Vec<_> = label.map(|label| PageEvent::Set(SlotId(0), StateInput::Text(label))).into_iter().collect();
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            let blue = |p: &image::Rgba<u8>| p.0[2] > 128 && p.0[0] < 64 && p.0[1] < 64;
            assert_eq!(expected.dimensions(), picture.dimensions());
            assert!(expected.pixels().any(blue));
            let changes = expected.pixels().zip(picture.pixels()).filter(|(a, b)| blue(a) != blue(b)).count();
            assert_eq!(changes, 0, "{scale}x at {now}, {label:?}");
            text[0].opacity
        };
        [
            shown(None, 1.),
            shown(Some("1.1 GB"), 2.),
            shown(None, 2.1),
            shown(None, 2.2),
            shown(Some("Empty"), 2.2),
            shown(None, 2.3),
            shown(None, 2.7),
        ]
    };
    for scale in [1., 1.25] {
        assert_eq!(first_opacity(scale), [1., 1., 0.68156654, 0.22936139, 0.22936139, 0.052921176, 1.]);
    }
}

#[test]
fn a_leaving_rows_opacity_covers_the_part_scrolled_into_view() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let plain = concat!(
        "4c4f4f4d060008000573686f776e072366303030303007233030303066300a746f704c656164696e670723303030303030046869",
        "6465137374727563747572616c416e696d6174696f6e01010700010102000201010001000101010000010a0500020a0003a0010b",
        "00037800110003110005020a0003a0010b00037800110003110005030a0003100b00037800020004020005040a0003a0010b0003",
        "78160004000000000000e03f02010213000001030f000126010001040500020a0003a0010b0003a0010000000101000300030005",
        "060c0003ec00010a0003500b0003a0010107000002010003001100050501080901060000000800049a9999999999d93f00",
    );
    let striped = concat!(
        "4c4f4f4d060009000573686f776e07233230323032300723653063303830072366303030303007233030303066300a746f704c65",
        "6164696e670468696465137374727563747572616c416e696d6174696f6e01010800010102000201010001000101010000010e11",
        "0003110005020a0003a0010b0003a00100110003110005030a0003a0010b0003f00100000001010003000200010500020a0003a0",
        "010b00037800110003110005040a0003a0010b00037800110003110005050a0003100b00037800020004020005060a0003a0010b",
        "000378160004000000000000e03f02040513000001060f000126010001070500020a0003a0010b0003a001000000010100030003",
        "0308090200010200050602020a0c0003ec00010a0003500b0003a001010b00000101000300010c0d01070000000800049a999999",
        "9999d93f00",
    );
    let _guard = media::tests::exclusive();
    for (hex, upper, lower) in [(plain, [0; 3], [0; 3]), (striped, [32; 3], [224, 192, 128])] {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        for scale in [1., 2.] {
            let mut capture = Capture::open(40., 80., scale).unwrap();
            let mut surface = PageSurface { viewport: Size { width: 40., height: 80. }, ..Default::default() };
            surface.grid.backing = f64::from(scale);
            let mut host = NativeHost::default();
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let mut native = NativePage::default();
            let list = {
                let shown = page.snapshot().unwrap();
                let scrolls = |&i: &usize| shown.layout.element(i).is_some_and(|e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
                (0..shown.session.instances().len()).find(scrolls).unwrap() as u32
            };
            let mut scrolled = false;
            for (now, hide, distance, top, alpha_eighths) in [
                (0., false, 0., 60, 4),
                (0., true, 0., 60, 4),
                (0.2, false, 0., 60, 2),
                (0.2, false, 10., 50, 2),
                (0.3, false, 0., 50, 1),
                (0.42, false, 0., 80, 0),
            ] {
                surface.now = now;
                scrolled |= distance > 0.;
                let hide = hide.then(|| PageEvent::Set(SlotId(0), StateInput::Bool(false)));
                let snapshot = page.step(hide.as_slice(), &[Scroll { instance: list, distance }], surface, &mut host).unwrap();
                let scene = native.proof_scene(&snapshot).unwrap();
                capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
                let picture = capture.expose().unwrap();
                let factor = scale as u32;
                for (x, y, pixel) in picture.enumerate_pixels() {
                    let background = if scrolled && y >= 70 * factor { lower } else { upper };
                    let mut expected = [background[0], background[1], background[2], 255];
                    if y >= top * factor {
                        let painted = if x < 8 * factor { 2 } else { 0 };
                        for (channel, value) in expected[..3].iter_mut().enumerate() {
                            let ink = if channel == painted { 240 } else { 0 };
                            let mixed = u16::from(*value) * (8 - alpha_eighths) + ink * alpha_eighths;
                            assert_eq!(mixed % 8, 0);
                            *value = (mixed / 8) as u8;
                        }
                    }
                    assert_eq!(pixel.0, expected, "{scale}x at {now}s, pixel ({x}, {y}), background {background:?}");
                }
            }
        }
    }
}

fn taken_ask() -> (u32, u64, Vec<u8>) {
    let mut key = [0u8; 16];
    let ask = media::frame_pictures::loom_frames_take_ask(key.as_mut_slice().into());
    (ask.kind, ask.request, key[..ask.key_length as usize].to_vec())
}

fn shown_frames(players: &mut resources::MediaPlayers, is_shown: bool) -> u32 {
    players.begin(0., true, [7].into_iter());
    let image = is_shown.then(|| players.frame_picture(7, 0, "frames:k:loop", [2, 2], false, true));
    players.finish_frames();
    image.map_or(0, |image| image.id)
}

#[test]
fn a_frames_picture_asks_to_be_drawn_again_only_when_an_answer_arrives() {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened};
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    assert_eq!(shown_frames(&mut players, true), 0);
    assert!(!players.moves() && players.waits(true));
    assert_eq!(taken_ask(), (1, 0, b"k".to_vec()));
    loom_frames_opened(b"k".as_slice().into(), 2, 2, 1, 30, false);
    assert!(!players.waits(true));
    assert_eq!(shown_frames(&mut players, true), 0);
    let (kind, request, _) = taken_ask();
    assert_eq!(kind, 2);
    assert!(players.waits(true));
    assert!(!loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request, ..Default::default() }, 8, [255u8; 15].as_slice().into()));
    assert!(!players.waits(true));
    assert_eq!(shown_frames(&mut players, true), 0);
    assert_eq!(taken_ask().0, 0);
    assert!(!players.moves() && players.waits(true));
}

#[test]
fn identical_loop_frames_only_keep_pace_when_the_player_emits_events() {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened};
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    let mut show = |name, emits| {
        players.begin(0., true, [7].into_iter());
        let id = players.frame_picture(7, 0, name, [2, 2], emits, true).id;
        players.finish_frames();
        (id, players.moves(), players.waits(true))
    };
    for (name, key, frames, stride, changes, idle) in [
        ("frames:equal:loop", b"equal".as_slice(), 2, 8, false, true),
        ("frames:padded:loop", b"padded".as_slice(), 2, 12, false, true),
        ("frames:varied:loop", b"varied".as_slice(), 2, 8, true, false),
        ("frames:partial:loop", b"partial".as_slice(), 5, 8, false, false),
    ] {
        assert_eq!(show(name, false).0, 0);
        assert_eq!(taken_ask(), (1, 0, key.to_vec()));
        loom_frames_opened(key.into(), 2, 2, frames, 1, false);
        assert_eq!(show(name, false).0, 0);
        let (kind, request, _) = taken_ask();
        assert_eq!(kind, 2);
        let row = stride as usize;
        let mut pixels = vec![255; row * 2 * frames.min(4) as usize];
        if changes { pixels[row * 2] = 0; }
        if row > 8 { pixels[8..row].fill(0); }
        assert!(loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request, ..Default::default() }, stride, pixels.as_slice().into()));
        let (id, moves, waits) = show(name, false);
        assert_ne!(id, 0);
        assert_eq!((moves, waits), (!idle, idle));
        let (id, moves, waits) = show(name, true);
        assert_ne!(id, 0);
        assert_eq!((moves, waits), (true, false));
        if frames > 4 {
            crate::desktop::window::set_test_time(Some(crate::desktop::window::now() + 2.5));
            show(name, false);
            let (kind, request, _) = taken_ask();
            assert_eq!(kind, 2);
            assert!(loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request, ..Default::default() }, stride, pixels[..row * 2].into()));
            let (_, moves, waits) = show(name, false);
            assert!(!moves && waits);
            assert!(show(name, true).1);
            crate::desktop::window::set_test_time(None);
        }
    }
}

fn played_frames(players: &mut resources::MediaPlayers, pictures: &[(u64, &str, bool)], emits: bool) -> (bool, bool, usize) {
    players.begin(0., true, pictures.iter().map(|picture| picture.0));
    for &(element, name, in_view) in pictures {
        players.frame_picture(element, 0, name, [2, 2], emits, in_view);
    }
    players.finish_frames();
    let mut loops = 0;
    players.retain_loops(|_| true, |_, _, _| {
        loops += 1;
        true
    });
    (players.moves(), players.waits(true), loops)
}

fn load_frames(players: &mut resources::MediaPlayers, element: u64, name: &str, key: &[u8], frames: u32, sent: usize) {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened};
    played_frames(players, &[(element, name, true)], false);
    assert_eq!(taken_ask(), (1, 0, key.to_vec()));
    loom_frames_opened(key.into(), 2, 2, frames, 1, false);
    played_frames(players, &[(element, name, true)], false);
    let (kind, request, _) = taken_ask();
    assert_eq!(kind, 2);
    let mut pixels = vec![255; 16 * sent];
    pixels[16] = 0;
    assert!(loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request, ..Default::default() }, 8, pixels.as_slice().into()));
}

#[test]
fn a_moving_picture_out_of_view_lets_the_page_settle_and_plays_again_in_view() {
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    let name = "frames:away:loop";
    load_frames(&mut players, 7, name, b"away", 5, 4);
    assert_eq!(played_frames(&mut players, &[(7, name, true)], false), (false, false, 1));
    assert_eq!(played_frames(&mut players, &[(7, name, true)], true), (true, false, 0));
    assert_eq!(taken_ask().0, 0);
    for emits in [false, true] {
        assert_eq!(played_frames(&mut players, &[(7, name, false)], emits), (false, true, 0));
    }
    crate::desktop::window::set_test_time(Some(crate::desktop::window::now() + 2.5));
    for emits in [false, true] {
        assert_eq!(played_frames(&mut players, &[(7, name, false)], emits), (false, true, 0));
    }
    assert_eq!(taken_ask().0, 0);
    assert_eq!(played_frames(&mut players, &[(7, name, true)], false), (false, false, 1));
    assert_eq!(taken_ask().0, 2);
    assert_eq!(played_frames(&mut players, &[(7, name, true)], true), (true, false, 0));
    crate::desktop::window::set_test_time(None);
}

#[test]
fn of_two_moving_pictures_only_the_one_in_view_loops_and_a_still_page_stays_settled() {
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    let (near, far) = ("frames:near:loop", "frames:far:loop");
    load_frames(&mut players, 7, near, b"near", 2, 2);
    load_frames(&mut players, 8, far, b"far", 2, 2);
    assert_eq!(played_frames(&mut players, &[(7, near, true), (8, far, true)], false), (false, false, 2));
    assert_eq!(played_frames(&mut players, &[(7, near, true), (8, far, false)], false), (false, false, 1));
    assert_eq!(played_frames(&mut players, &[(7, near, false), (8, far, true)], false), (false, false, 1));
    assert_eq!(played_frames(&mut players, &[(7, near, false), (8, far, false)], false), (false, true, 0));
    assert_eq!(played_frames(&mut players, &[(7, "frames:near:still", true)], false), (false, true, 0));
    assert_eq!(played_frames(&mut players, &[(7, "frames:near:still", true)], true), (false, true, 0));
    assert_eq!(taken_ask().0, 0);
}

#[test]
fn only_the_frames_in_the_selected_range_and_rate_need_to_be_equal() {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened};
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    let mut show = |name, emits| {
        players.begin(0., true, [7].into_iter());
        let id = players.frame_picture(7, 0, name, [2, 2], emits, true).id;
        players.finish_frames();
        (id, players.moves())
    };
    for (name, key, count, changes) in [
        ("frames:even:loop:rate=30", b"even".as_slice(), 3, false),
        ("frames:late:loop:from=3", b"late".as_slice(), 3, false),
        ("frames:one:loop:from=2:to=2", b"one".as_slice(), 1, false),
        ("frames:last:loop:rate=30", b"last".as_slice(), 3, true),
    ] {
        assert_eq!(show(name, false).0, 0);
        assert_eq!(taken_ask(), (1, 0, key.to_vec()));
        loom_frames_opened(key.into(), 2, 2, 6, 60, false);
        assert_eq!(show(name, false).0, 0);
        let (kind, request, _) = taken_ask();
        assert_eq!(kind, 2);
        let mut pixels = vec![255; count * 16];
        if changes { pixels[(count - 1) * 16] = 0; }
        assert!(loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request, ..Default::default() }, 8, pixels.as_slice().into()), "{name}");
        let (id, moves) = show(name, false);
        assert_ne!(id, 0);
        assert_eq!(moves, changes, "{name}");
        assert!(show(name, true).1, "{name}");
    }
}

#[test]
fn a_frames_picture_is_released_after_its_element() {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened};
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    shown_frames(&mut players, true);
    assert_eq!(taken_ask().0, 1);
    loom_frames_opened(b"k".as_slice().into(), 2, 2, 1, 30, false);
    shown_frames(&mut players, true);
    let (kind, request, _) = taken_ask();
    assert_eq!(kind, 2);
    assert!(loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request, ..Default::default() }, 8, [255u8; 16].as_slice().into()));
    assert!(shown_frames(&mut players, true) != 0);
    assert!(!players.moves() && players.waits(true));
    assert_eq!(taken_ask().0, 0);
    shown_frames(&mut players, false);
    assert!(players.waits(true));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    shown_frames(&mut players, false);
    assert_eq!(taken_ask().0, 3);
}

#[test]
fn a_frames_source_is_closed_after_the_page_that_showed_it_is_gone() {
    use media::frame_pictures::loom_frames_opened;
    let _guard = media::tests::exclusive();
    let mut players = resources::MediaPlayers::default();
    shown_frames(&mut players, true);
    assert_eq!(taken_ask().0, 1);
    loom_frames_opened(b"k".as_slice().into(), 2, 2, 1, 30, false);
    shown_frames(&mut players, true);
    assert!(media::frame_pictures::loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request: taken_ask().1, ..Default::default() }, 8, [255u8; 16].as_slice().into()));
    drop(players);
    let mut other = resources::MediaPlayers::default();
    other.finish_frames();
    assert_eq!(taken_ask().0, 0);
    std::thread::sleep(std::time::Duration::from_millis(2100));
    other.finish_frames();
    assert_eq!(taken_ask().0, 3);
}

#[test]
fn a_frames_picture_takes_a_tint_only_when_its_source_says_so() {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened};
    let _guard = media::tests::exclusive();
    for (key, tintable) in [("own", false), ("ink", true)] {
        let name = format!("frames:{key}:still:tint");
        let mut players = resources::MediaPlayers::default();
        let mut show = |players: &mut resources::MediaPlayers| {
            players.begin(0., true, [7].into_iter());
            let image = players.frame_picture(7, 0, &name, [2, 2], false, true);
            players.finish_frames();
            image
        };
        show(&mut players);
        taken_ask();
        loom_frames_opened(key.as_bytes().into(), 2, 2, 1, 30, tintable);
        show(&mut players);
        assert!(loom_frames_deliver(media::frame_pictures::LoomFrameAsk { kind: 2, request: taken_ask().1, ..Default::default() }, 8, [255u8; 16].as_slice().into()));
        let image = show(&mut players);
        assert!(image.id != 0);
        assert_eq!(image.is_inked(), !tintable, "{key}");
    }
}

#[derive(Debug, PartialEq, Default)]
struct Asked {
    opened: usize,
    frames: usize,
}

fn answer_frames(tintable: bool) -> Asked {
    use media::frame_pictures::{loom_frames_deliver, loom_frames_opened, loom_frames_take_ask};
    let mut asked = Asked::default();
    loop {
        let mut key = [0u8; 16];
        let ask = loom_frames_take_ask(key.as_mut_slice().into());
        match ask.kind {
            1 => {
                asked.opened += 1;
                loom_frames_opened(key[..ask.key_length as usize].into(), 16, 16, 1, 30, tintable);
            }
            2 => {
                asked.frames += 1;
                let pixels = [0, 255, 0, 255].repeat(ask.width as usize * ask.height as usize * ask.count as usize);
                assert!(loom_frames_deliver(ask, ask.width * 4, pixels.as_slice().into()));
            }
            0 => return asked,
            _ => {}
        }
    }
}

fn span_frames_page(hex: &str, scrolls: &[f64], tintable: bool) -> (Vec<Asked>, image::RgbaImage) {
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 200., height: 40. }, ..Default::default() };
    let mut capture = Capture::open(200., 40., 1.).unwrap();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut asked = Vec::new();
    let mut picture = None;
    for &distance in scrolls {
        let list = {
            let shown = page.snapshot().unwrap();
            (0..shown.session.instances().len()).find(|&i| shown.layout.element(i).is_some_and(|e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll))
        };
        let scroll: Vec<_> = list.filter(|_| distance != 0.).map(|i| Scroll { instance: i as u32, distance }).into_iter().collect();
        let snapshot = page.step(&[], &scroll, surface, &mut measure).unwrap();
        let mut total = Asked::default();
        for _ in 0..3 {
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            picture = Some(capture.expose().unwrap());
            let now = answer_frames(tintable);
            total.opened += now.opened;
            total.frames += now.frames;
        }
        asked.push(total);
    }
    (asked, picture.unwrap())
}

fn effect_drawn(name: &str, number: u64) -> (Vec<u32>, usize) {
    use loom_render::{Frame, runtime::effects::{Options, Plan, Running}};
    let bytes: Vec<_> = (0..BOX.len()).step_by(2).map(|i| u8::from_str_radix(&BOX[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 200., height: 40. }, ..Default::default() };
    let mut capture = Capture::open(200., 40., 1.).unwrap();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let shown = page.step(&[], &[], surface, &mut measure).unwrap();
    let plan = Plan::play(Frame { x: 120., y: 8., width: 16., height: 16. }, &Options::default(), false).unwrap();
    let running: Vec<_> = (number != 0).then(|| Running::new(number, name, plan, 0.)).into_iter().collect();
    let snapshot = loom_render::runtime::Snapshot { effects: &running, ..shown };
    let mut native = NativePage::default();
    let mut picture = None;
    let mut frames = 0;
    for _ in 0..3 {
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        picture = Some(capture.expose().unwrap());
        frames += answer_frames(false).frames;
    }
    let green = picture.unwrap().enumerate_pixels().filter(|(_, _, pixel)| pixel.0 == [0, 255, 0, 255]).map(|(x, y, _)| y * 200 + x).collect();
    (green, frames)
}

#[test]
fn a_running_frames_effect_is_painted_at_its_rect_and_a_finished_or_refused_one_is_not() {
    let _guard = media::tests::exclusive();
    let (green, frames) = effect_drawn("frames:fx:loop", 1 << 63 | 5);
    let rect: Vec<u32> = (8..24).flat_map(|y| (120..136).map(move |x| y * 200 + x)).collect();
    assert!(green.len() > 200 && green.iter().all(|at| rect.contains(at)), "{green:?}");
    assert_eq!(frames, 1);
    assert_eq!(effect_drawn("frames:fx:loop", 0), (vec![], 0));
    assert_eq!(effect_drawn("frames:fx", 1 << 63 | 6), (vec![], 0));
    assert_eq!(effect_drawn("frames::loop", 1 << 63 | 7), (vec![], 0));
}

#[test]
fn ten_equal_frames_emoji_of_a_text_ask_once_and_stand_where_still_ones_do() {
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;

    thread_local! { static PICTURE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    extern "C" fn supply(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        HostPicture { id: PICTURE.get(), width: 16., height: 16., ..Default::default() }
    }

    let words = |emoji: &str| {
        let run = format!(r#"["emoji": "{emoji}", "text": "x", "name": "IBM Plex Sans"]"#);
        let source = format!(
            r##"Text(spans: [{}]).font(size: 16).foreground("#ff0000")"##,
            vec![run; 10].join(", ")
        );
        scroll_document(&source)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let letters = include_bytes!("../../Devkit/gpui/fonts/IBMPlexSans-Regular.ttf").as_slice();
    crate::desktop::text::system().unwrap().add_fonts(vec![letters.into()]).unwrap();
    let green = resources::DecodedPicture::rgba(16, 16, &[0, 255, 0, 255].repeat(16 * 16)).unwrap();
    PICTURE.set(green.handle().unwrap());
    loom_host_page_image_source(Some(supply));
    let (_, still) = span_frames_page(&words("7"), &[0.], false);
    let (asked, moving) = span_frames_page(&words("frames:k:loop"), &[0., 0.], false);
    loom_host_page_image_source(None);
    assert_eq!(asked, [Asked { opened: 1, frames: 1 }, Asked::default()]);
    assert!(still.pixels().filter(|pixel| pixel.0 == [0, 255, 0, 255]).count() > 1000);
    assert!(still == moving);
}

#[test]
fn a_frames_emoji_that_is_hidden_or_off_screen_asks_for_nothing() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let (asked, _) = span_frames_page("4c4f4f4d0600070005656d6f6a690773706f696c657204746578740d6672616d65733a6b3a6c6f6f700178072366663030303001030102030000000000010300037d00060108000504020505190003201200050600000000070000", &[0.], false);
    assert_eq!(asked, [Asked::default()]);
    let (asked, _) = span_frames_page("4c4f4f4d06000700072330303030303005656d6f6a6904746578740d6672616d65733a6b3a6c6f6f700178072366663030303001020203000000000004110003110005010a0003500b0003a006000300037d000601080005040505190003201200050600000001010003000200010c00000102030000070000", &[0., 400.], false);
    assert_eq!(asked, [Asked::default(), Asked { opened: 1, frames: 1 }]);
}

#[test]
fn a_frames_emoji_takes_the_colour_of_its_span_only_when_its_source_says_so() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let tint = "4c4f4f4d0600060005656d6f6a690474657874156672616d65733a696e6b3a7374696c6c3a74696e7401780723666630303030010201020000000000010300037d000601080005030504190003201200050500000000070000";
    for (hex, tintable, ink) in [(tint.to_owned(), true, [255, 0, 0, 255]), (tint.replace("696e6b", "6f776e"), false, [0, 255, 0, 255])] {
        let (_, picture) = span_frames_page(&hex, &[0.], tintable);
        assert!(picture.pixels().filter(|pixel| pixel.0 == ink).count() > 100, "{tintable}");
    }
}

#[test]
fn an_inline_animation_does_not_prevent_replaying_other_rows() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = kept_page("4c4f4f4d0600070004526f772005656d6f6a6904746578740f6672616d65733a726f773a6c6f6f700178096c6f636b2e66696c6c01020203000000020102000300050102000a0200070300037d000601080005040505190003200b000328000400031d0005060a0003180b0003180003000200010112000503000100010b0003320201021000022700060e03000302030403060308030a030c030e03100312031403160318031a2801000103000001010003000200040c00000105060000070000");
    let mut rows = KeptRows::open(&bytes, 0);
    let mut capture = Capture::open(100., 200., 1.).unwrap();
    let instance = rows.page.snapshot().unwrap().session.instances().iter().position(|i| i.kind == loom_render::Kind::Scroll as u8).unwrap() as u32;
    let replayed = [0., 1., 1., 1., -1., 1., 1., 1.].map(|distance| {
        rows.surface.now += 0.05;
        let snapshot = rows.page.step(&[], &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
        let scene = rows.native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), scene.frame()).unwrap();
        let mut fresh = Capture::open(100., 200., 1.).unwrap();
        fresh.render(scene.revision(), scene.frame()).unwrap();
        assert!(capture.expose().unwrap() == fresh.expose().unwrap());
        answer_two_frames();
        capture.replayed()
    });
    media::named_pictures::loom_host_page_image_source(None);
    assert_eq!(replayed, [0, 0, 0, 7, 7, 7, 7, 7]);
}

#[test]
fn a_frames_emoji_of_a_row_goes_on_playing_while_its_list_scrolls() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let rows = "4c4f4f4d0600050005656d6f6a6904746578740f6672616d65733a726f773a6c6f6f700178010201020000000101020000040300037d000601080005030504190003200b000328001000022700061403000302030403060308030a030c030e03100312031403160318031a031c031e032003220324032628010001000000010100030001010c00000102030000070000";
    let bytes: Vec<_> = (0..rows.len()).step_by(2).map(|i| u8::from_str_radix(&rows[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 200., height: 40. }, ..Default::default() };
    let mut capture = Capture::open(200., 40., 1.).unwrap();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut seen = Vec::new();
    for turn in 0..40 {
        let list = {
            let shown = page.snapshot().unwrap();
            (0..shown.session.instances().len()).find(|&i| shown.layout.element(i).is_some_and(|e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
        };
        let scroll = [Scroll { instance: list, distance: if turn % 2 == 0 { 1. } else { -1. } }];
        let snapshot = page.step(&[], &scroll, surface, &mut measure).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        let picture = capture.expose().unwrap();
        for colour in [[0, 255, 0, 255], [0, 0, 255, 255]] {
            if picture.pixels().filter(|pixel| pixel.0 == colour).count() > 100 && seen.last() != Some(&colour) {
                seen.push(colour);
            }
        }
        answer_two_frames();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(seen.len() > 3, "{seen:?}");
}

use media::frame_pictures::answer_two_frames;

#[test]
fn a_frames_emoji_of_a_text_takes_every_mode_of_the_name() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let hex = |name: &str| format!("{:02x}{}", name.len(), name.bytes().map(|byte| format!("{byte:02x}")).collect::<String>());
    let page = "4c4f4f4d0600060005656d6f6a6904746578740d6672616d65733a6b3a6c6f6f7001780723666630303030010201020000000000010300037d00060a080005030504080005030504080005030504080005030504080005030504080005030504080005030504080005030504080005030504080005030504190003201200050500000000070000";
    assert!(page.contains(&hex("frames:k:loop")));
    for mode in ["still", "loop:from=0:to=0", "once:end=first", "once:end=last", "once:from=0:end=last", "once:to=0:end=last", "once:count=1:end=first", "loop:tint", "loop:paused", "loop:rate=30"] {
        let (_, picture) = span_frames_page(&page.replace(&hex("frames:k:loop"), &hex(&format!("frames:k:{mode}"))), &[0.], false);
        assert!(picture.pixels().filter(|pixel| pixel.0 == [0, 255, 0, 255]).count() > 1000, "{mode}");
    }
}

#[test]
fn a_frames_emoji_low_on_the_page_is_on_the_screen() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let (asked, _) = span_frames_page("4c4f4f4d06000600072330303030303005656d6f6a6904746578740f6672616d65733a6c6f773a6c6f6f70017801020203000000000003110003110005010a0003140b000328000300027d000601080005040505190003200000000101000300020001020000070000", &[0.], false);
    assert_eq!(asked, [Asked { opened: 1, frames: 1 }]);
}

#[test]
fn a_tinted_frames_emoji_leaves_its_place_empty_until_its_frames_come() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let hex = "4c4f4f4d0600060005656d6f6a690474657874156672616d65733a696e6b3a7374696c6c3a74696e7401780723666630303030010201020000000000010300037d000601080005030504190003201200050500000000070000";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 200., height: 40. }, ..Default::default() };
    let mut capture = Capture::open(200., 40., 1.).unwrap();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
    let scene = native.proof_scene(&snapshot).unwrap();
    capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
    assert_eq!(capture.expose().unwrap().pixels().filter(|pixel| pixel.0 == [255, 0, 0, 255]).count(), 0);
}

fn scroll_band_document() -> Vec<u8> {
    scroll_document(include_str!("scroll-band.loom"))
}

fn scroll_document(source: &str) -> Vec<u8> {
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

#[test]
fn a_reused_list_keeps_its_measured_strip() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = scroll_band_document();
    let mut rows = KeptRows::open(&bytes, 0);
    rows.surface.viewport = Size { width: 360., height: 800. };
    let instance = {
        let s = rows.page.snapshot().unwrap();
        (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
    };
    for distance in [360., 8., 23., 7., 0.25, 0.25, 0.25, 0.25, 0.25] {
        rows.surface.now += 1. / 90.;
        let snapshot = rows.page.step(&[], &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
        let scene = snapshot.display.drawing().unwrap();
        assert!(scene.scroll_coverage(&(0..scene.commands.len())).is_some(), "missing coverage after {distance}");
    }
}

#[test]
fn window_batches_reuse_resources_only_until_a_document_change() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = scroll_band_document();
    let mut rows = KeptRows::open(&bytes, 0);
    rows.page.with_session(|session| {
        let id = session.instances().iter().find(|i| session.lazy_rows(i.identity).is_some()).unwrap().identity;
        let start = session.revision();
        session.step(&[PageEvent::Rows(id, 0..6)])?;
        session.step(&[PageEvent::Rows(id, 0..8)])?;
        assert!(session.only_row_windows_since(start));
        session.step(&[PageEvent::Set(SlotId(1), StateInput::Int(3))])?;
        assert!(!session.only_row_windows_since(start));
        let changed = session.revision();
        session.step(&[PageEvent::Rows(id, 0..10)])?;
        assert!(session.only_row_windows_since(changed));
        assert!(!session.only_row_windows_since(start));
        Ok(())
    }).unwrap();
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_fling_places_one_instance_per_unchanged_row_and_matches_a_fresh_page() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = scroll_band_document();
    let mut rows = KeptRows::open(&bytes, 0);
    HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(70));
    rows.surface.viewport = Size { width: 360., height: 800. };
    rows.surface.grid.backing = 2.;
    let instance = {
        let s = rows.page.snapshot().unwrap();
        (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
    };
    let screen = Surface { width: 360., height: 800., scale: 2., effects: true };
    let mut page = DesktopPage::default();
    let placing = Placing { x: 3., y: 6., opacity: 1., zoom: 1., is_flat: false, background: 0 };
    let viewport = rect(0., 0., 370., 820.);
    let mut capture = Capture::open(360., 800., 2.).unwrap();
    let mut previous = Scene::default();
    let mut shared = 0;
    let mut shared_after_realizing = 0;
    let mut revision = 0;
    for (step, distance) in [814., 17.25, 17.25, 17.25, 17.25, 17.25, -17.25, 75.25, 95.75, 93.25, 93.25, -76.5, -60.25, 0., -93.25].into_iter().enumerate() {
        rows.surface.now += 1. / 90.;
        let change = [PageEvent::Set(SlotId(1), StateInput::Int(18))];
        let events = if distance == 0. { &change[..] } else { &[] };
        let snapshot = rows.page.step(events, &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
        let realized = revision != snapshot.session.revision() && snapshot.session.rearranged().is_some();
        revision = snapshot.session.revision();
        let scene = rows.native.proof_scene(&snapshot).unwrap();
        page.presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let staged = page.presenter.scene.as_ref().unwrap();
        crate::desktop::stage::begin(viewport, 2.);
        page.put(staged, viewport, placing).unwrap();
        let placed = crate::desktop::stage::end();
        let mut reused = 0;
        for (source, item) in staged.items().iter().zip(placed.items()) {
            let Shape::Row(row, by) = &item.shape else { continue };
            assert!(matches!(&source.shape, Shape::Row(old, at) if std::rc::Rc::ptr_eq(old, row) && *by == *at + gpui::point(px(3.), px(6.))));
            if previous.items().iter().any(|old| matches!(&old.shape, Shape::Row(last, at) if std::rc::Rc::ptr_eq(last, row) && at != by)) {
                reused += 1;
            }
        }
        if realized && reused >= 5 { shared_after_realizing += 1; }
        if reused >= 8 {
            assert!(placed.items().len() < 50);
            assert!(placed.frame.as_ref().unwrap().packed >= 64);
            shared += 1;
        }
        previous = placed;
        capture.render(scene.revision(), scene.frame()).unwrap();
        let pixels = capture.expose().unwrap();
        let mut native = NativePage::default();
        let expected = native.proof_scene(&snapshot).unwrap();
        let mut fresh = Capture::open(360., 800., 2.).unwrap();
        fresh.render(expected.revision(), expected.frame()).unwrap();
        assert!(pixels == fresh.expose().unwrap(), "different pixels at step {step}");
        assert!(pixels.pixels().any(|pixel| *pixel != pixels[(0, 0)]));
    }
    assert!(shared >= 2);
    assert!(shared_after_realizing >= 3, "{shared_after_realizing}");
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn system_layers_compose_the_same_rows_and_glass_in_both_themes() {
    use loom_render::presentation::Motion;
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let pages = [include_str!("scroll-band.loom"), include_str!("scroll-messages.loom")];
    let opaque_source = pages[0];
    for (source, night) in pages.into_iter().flat_map(|source| [(source, false), (source, true)]) {
        let bytes = if night {
            scroll_document(&source.replace("#ffffff", "#17212b").replace("#222222", "#f1f3f4").replace("#777777", "#98acbc")
                .replace("#d4e3ea", "#0e1621").replace("#c4efaf", "#2b5278").replace("#212121", "#f1f3f4")
                .replace("#265d76", "#79c1e8").replace("#538259", "#98acbc"))
        } else { scroll_document(source) };
        let mut rows = KeptRows::open(&bytes, 0);
        HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(70));
        rows.surface.viewport = Size { width: 360., height: 800. };
        rows.surface.grid.backing = 2.;
        let instance = {
            let s = rows.page.snapshot().unwrap();
            (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
        };
        let mut flat = Capture::open(360., 800., 2.).unwrap();
        let mut split = Capture::open(360., 800., 2.).unwrap();
        for distance in [869., 7., 8.] {
            rows.surface.now += 1. / 90.;
            let snapshot = rows.page.step(&[], &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
            let scene = rows.native.proof_scene(&snapshot).unwrap();
            flat.render(scene.revision(), scene.frame()).unwrap();
            split.render(scene.revision(), scene.frame()).unwrap();
            rows.presenter.update(Surface { width: 360., height: 800., scale: 2., effects: true }, scene.revision(), scene.frame()).unwrap();
        }
        split.system_layers(true);
        let mut scene = rows.presenter.scene.take().unwrap();
        let at = gpui::point(px(160.), px(400.));
        let band = scene.strip(at, 1, |y| Motion::hold(scene.time, y)).unwrap();
        let step = ((*band.prepared.end() - band.origin) / 100.).min(2.75);
        assert!(step >= 0.5);
        scene.hold(band, scene.time).unwrap();
        let mut revision = None;
        let mut previous = None;
        let mut saw_layer = false;
        for tick in 0..100 {
            scene.shift_by(at, scene.time + 1. / 90., -step).unwrap();
            let (expected, actual) = if tick % 2 == 0 {
                (flat.present(scene.clone()).unwrap(), split.present(scene.clone()).unwrap())
            } else {
                let actual = split.present(scene.clone()).unwrap();
                (flat.present(scene.clone()).unwrap(), actual)
            };
            if let Some((layer, drew)) = split.layer() {
                saw_layer = true;
                assert_ne!(previous.replace(layer.crop.origin.y), Some(layer.crop.origin.y));
                assert_eq!(drew, tick == 0);
                assert_eq!(*revision.get_or_insert(layer.revision), layer.revision);
                assert!(layer.clip.top().0 >= 84 && layer.clip.bottom().0 <= 1512);
                assert!(layer.size.height.0 <= 3200);
            }
            assert!(expected == actual, "night={night} tick={tick} first difference at {:?}",
                expected.enumerate_pixels().find(|(x,y,p)| actual.get_pixel(*x,*y) != *p));
        }
        if source == opaque_source { assert!(saw_layer); }
        split.system_layers(false);
        assert!(flat.present(scene.clone()).unwrap() == split.present(scene).unwrap());
        assert!(split.layer().is_none());
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_released_page_moves_the_rows_and_the_indicator_under_both_glass_bars() {
    use loom_render::presentation::Motion;
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = scroll_band_document();
    let mut rows = KeptRows::open(&bytes, 0);
    HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(70));
    rows.surface.viewport = Size { width: 360., height: 800. };
    rows.surface.grid.backing = 2.;
    let instance = {
        let s = rows.page.snapshot().unwrap();
        (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
    };
    let origin = 884.;
    let mut capture = Capture::open(360., 800., 2.).unwrap();
    let mut page = DesktopPage::default();
    let surface = Surface { width: 360., height: 800., scale: 2., effects: true };
    for distance in [origin - 15., 7., 8.] {
        rows.surface.now += 1. / 90.;
        let snapshot = rows.page.step(&[], &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
        let scene = rows.native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), scene.frame()).unwrap();
        page.presenter.update(surface, scene.revision(), scene.frame()).unwrap();
    }
    let mut released = page.presenter.scene.clone().unwrap();
    let start = released.time;
    let frame = released.frame.clone().unwrap();
    let end = released.parts[0].items.start;
    assert!(released.items()[..end].iter().filter(|item| matches!(item.shape, Shape::Row(..))).count() >= 9);
    assert_eq!(released.items()[end..].iter().filter(|item| matches!(item.shape, Shape::Glass(..))).count(), 2);
    let motion = Motion::to(start, origin, 0., origin + 15., 0.25).unwrap();
    let at = gpui::point(px(160.), px(400.));
    assert!(released.strip(gpui::point(px(450.), px(400.)), 1, |_| Some(motion)).is_none());
    let band = released.strip(at, 1, |_| Some(motion)).unwrap();
    assert_eq!(band.items, 0..end);
    assert_eq!(band.origin, origin);
    let (_window, dragged, flung, airborne) = crate::desktop::window::contact::move_scene(released.clone(), at);
    assert_eq!(band.prepared, 864. ..=1216.);
    let mut far = released.clone();
    let leap = Motion::to(start, origin, 0., origin + 288., 0.25).unwrap();
    far.release(released.strip(at, 2, |_| Some(leap)).unwrap()).unwrap();
    released.release(band).unwrap();
    let mut at = origin;
    for elapsed in [0., 0.125, 0.25, 1.375, 1.625] {
        let time = start + elapsed;
        rows.surface.now += time - released.time;
        released = released.step(time).unwrap();
        assert!(std::rc::Rc::ptr_eq(&frame, released.frame.as_ref().unwrap()));
        let pixels = capture.present(released.clone()).unwrap();
        let position = motion.sample(time).position;
        let scroll = [Scroll { instance, distance: position - at }];
        let shifts = if elapsed <= 0.25 { &scroll[..] } else { &[] };
        let snapshot = rows.page.step(&[], shifts, rows.surface, &mut rows.host).unwrap();
        at = position;
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut fresh = Capture::open(360., 800., 2.).unwrap();
        fresh.render(scene.revision(), scene.frame()).unwrap();
        let expected = fresh.expose().unwrap();
        assert!(pixels == expected, "different pixels at {elapsed}");
        if elapsed == 0.125 {
            assert!(std::rc::Rc::ptr_eq(&frame, dragged.frame.as_ref().unwrap()));
            assert!(capture.present(dragged.clone()).unwrap() == expected);
        }
        if elapsed == 0.25 {
            assert!(released.next_turn().is_some());
            assert!(std::rc::Rc::ptr_eq(&frame, flung.frame.as_ref().unwrap()));
            assert!(capture.present(flung.clone()).unwrap() == expected);
        }
    }
    assert!(released.is_still());
    for elapsed in [0.125, 0.25] {
        far = far.step(start + elapsed).unwrap();
        let position = leap.sample(start + elapsed).position;
        rows.surface.now += 1. / 90.;
        let snapshot = rows.page.step(&[], &[Scroll { instance, distance: position - at }], rows.surface, &mut rows.host).unwrap();
        at = position;
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut fresh = Capture::open(360., 800., 2.).unwrap();
        fresh.render(scene.revision(), scene.frame()).unwrap();
        assert!(std::rc::Rc::ptr_eq(&frame, far.frame.as_ref().unwrap()));
        assert!(capture.present(far.clone()).unwrap() == fresh.expose().unwrap(), "different pixels at {position}");
    }
    for (flying, position, pixels) in airborne {
        rows.surface.now += 1. / 90.;
        let snapshot = rows.page.step(&[], &[Scroll { instance, distance: position - at }], rows.surface, &mut rows.host).unwrap();
        at = position;
        let mut native = NativePage::default();
        let scene = native.proof_scene(&snapshot).unwrap();
        let mut fresh = Capture::open(360., 800., 2.).unwrap();
        fresh.render(scene.revision(), scene.frame()).unwrap();
        assert!(std::rc::Rc::ptr_eq(&frame, flying.frame.as_ref().unwrap()));
        let expected = fresh.expose().unwrap();
        assert!(capture.present(flying).unwrap() == expected, "different pixels at {position}");
        assert!(&pixels == expected.as_raw(), "different window pixels at {position}");
    }
    media::named_pictures::loom_host_page_image_source(None);
}

#[test]
fn a_returning_row_shows_the_edit_new_avatar_and_current_loop_frame() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    use crate::desktop::window::set_test_time;
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let bytes = scroll_document(r##"
        state title = "before"
        state items = range(60)
        ScrollView {
            List(spacing: 0) {
                for i in items key i {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#abcdef").frame(width: 200, height: 40)
                        if i == 0 { Image("avatar").frame(width: 16, height: 16) }
                        Text(i == 0 ? title : "row \(i)").font(size: 14).color("#222222").offset(x: 25)
                        Media("frames:return:loop").frame(width: 16, height: 16).offset(x: 160)
                    }.frame(width: 200, height: 40)
                }.rowHeight(40)
            }
        }.frame(width: 200, height: 120)
    "##);
    let mut rows = KeptRows::open(&bytes, 0);
    rows.surface.viewport = Size { width: 200., height: 120. };
    rows.surface.renders_frames = true;
    let instance = {
        let s = rows.page.snapshot().unwrap();
        (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
    };
    let mut capture = Capture::open(200., 120., 1.).unwrap();
    HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(70));
    let mut seen = Vec::new();
    for tick in 0..=12 {
        let distance = match tick { 4 => 720., 8 => -720., _ => 0. };
        if tick == 5 {
            HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(190));
            media::named_pictures::loom_host_page_registered_image_changed();
        }
        let edits = [PageEvent::Set(SlotId(0), StateInput::Text(if tick == 5 { "edited" } else { "before" }))];
        let events = if matches!(tick, 5 | 12) { &edits[..] } else { &[] };
        rows.surface.now = 1. + tick as f64 * 0.024;
        set_test_time(Some(rows.surface.now));
        let s = rows.page.step(events, &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
        let first = s.session.instances().iter().find(|i| i.row_index == Some(0)).map(|i| i.identity);
        let scene = rows.native.proof_scene(&s).unwrap();
        capture.render(scene.revision(), scene.frame()).unwrap();
        let pixels = capture.expose().unwrap();
        if matches!(tick, 3 | 8 | 12) {
            let label = image::imageops::crop_imm(&pixels, 24, 0, 128, 38).to_image();
            seen.push((first.unwrap(), pixels[(5, 5)].0, label, pixels[(164, 4)].0));
        } else if tick == 5 {
            assert!(first.is_none());
        }
        answer_two_frames();
    }
    set_test_time(None);
    media::named_pictures::loom_host_page_image_source(None);
    let [before, back, restored] = seen.as_slice() else { unreachable!() };
    assert_ne!(before.0, back.0);
    assert_eq!((before.1[2], back.1[2], restored.1[2]), (70, 190, 190));
    assert!(before.2 != back.2 && before.2 == restored.2);
    assert_eq!(before.3, [0, 255, 0, 255]);
    assert_eq!(back.3, [0, 0, 255, 255]);
    assert_eq!(restored.3, before.3);
}

#[test]
fn one_fling_crosses_prepared_rows_in_a_chat_and_the_chat_list() {
    use loom_render::{motion::Edges, presentation::{Motion, FlingCurve}};
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let list = include_str!("scroll-band.loom");
    let transparent = list.replace(".background(i == selected ? \"#b2dfff\" : \"#ffffff\")", "");
    assert_ne!(list, transparent);
    let clipped = transparent.replace(".onTap { selected = i }", ".clip().onTap { selected = i }");
    assert_ne!(clipped, transparent);
    let messages = include_str!("scroll-messages.loom");
    let cases = [&clipped[..], list, messages, &transparent].map(|source| (source, 4250., false));
    for (source, speed, sliced) in cases.into_iter().chain([list, messages].into_iter().flat_map(|source| [(source, 4250., true), (source, -4250., true)])) {
        let bytes = scroll_document(source);
        let mut rows = KeptRows::open(&bytes, 0);
        let mut reference = KeptRows::open(&bytes, 0);
        rows.page.set_looks_ahead(sliced);
        HOST_IMAGES.with_borrow_mut(|host| host.shared = shared_image(70));
        let surface = Surface { width: 360., height: 800., scale: 2., effects: true };
        let instance = {
            let s = rows.page.snapshot().unwrap();
            (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)).unwrap() as u32
        };
        let mut capture = Capture::open(360., 800., 2.).unwrap();
        let mut started = false;
        let mut stage = |rows: &mut KeptRows<'_>, distance: f64, time: f64, capture: &mut Capture| {
            rows.surface.viewport = Size { width: 360., height: 800. };
            rows.surface.grid.backing = 2.;
            rows.surface.now = time;
            let snapshot = rows.page.step(&[], &[Scroll { instance, distance }], rows.surface, &mut rows.host).unwrap();
            let page = rows.native.proof_scene(&snapshot).unwrap();
            if !started {
                capture.render(page.revision(),page.frame()).unwrap();
                started = true;
            }
            rows.presenter.update(surface, page.revision(), page.frame()).unwrap();
            rows.presenter.scene.clone().unwrap()
        };
        for rows in [&mut rows, &mut reference] {
            if speed < 0. {
                stage(rows, 6550., 0.005, &mut capture);
                stage(rows, -950., 0.01, &mut capture);
                stage(rows, -7., 0.02, &mut capture);
                stage(rows, -8., 0.03, &mut capture);
            } else {
                stage(rows, 869., 0.01, &mut capture);
                stage(rows, 7., 0.02, &mut capture);
                stage(rows, 8., 0.03, &mut capture);
            }
        }
        let mut scene = rows.presenter.scene.clone().unwrap();
        let at = gpui::point(px(170.), px(420.));
        let mut last = scene.indicator_offset().unwrap();
        let mut previous = last;
        let edges = Edges { furthest: scene.scroll_limit().unwrap(), length: 800., bounces_at_start: false, bounces_at_end: false };
        let motion = Motion::fling(0.03, last, speed, edges, 2., FlingCurve::Android).unwrap();
        let band = scene.strip(at, 5, |_| Some(motion)).unwrap();
        assert!(!band.prepared.contains(&motion.target()));
        scene.carry(band, 0.03).unwrap();
        if source == transparent || source == clipped {
            assert!(scene.scroll.as_ref().unwrap().layer.is_none());
        }
        let mut refills = 0;
        let mut frames = 0;
        let interval = 1. / 90.;
        loop {
            frames += 1;
            let time = 0.03 + f64::from(frames) * interval;
            let sample = motion.sample(time);
            let planned = scene.refill_at(5, interval, true);
            scene = scene.step(time).unwrap_or_else(|| panic!("gap at frame {frames} offset {}", sample.position));
            assert_eq!(scene.scroll_sample(5), Some(sample));
            let refill = scene.refill_at(5, interval, false).is_some();
            assert_eq!(planned.is_some(), refill);
            if let Some(planned) = planned { assert!((time - planned).abs() < 1e-9); }
            if refill || sample.finished || frames == 1 || frames % 12 == 0 {
                reference.presenter = Presenter::default();
                reference.native = NativePage::default();
                let fresh = stage(&mut reference, sample.position - previous, time, &mut capture);
                previous = sample.position;
                let pixels = capture.present(scene.clone()).unwrap();
                assert!(pixels == capture.present(fresh).unwrap(), "frame {frames} at {}", sample.position);
            }
            if sample.finished { break; }
            if refill {
                let old = scene;
                let mut record = || stage(&mut rows, sample.position - last, time, &mut capture);
                scene = if sliced {
                    let travel = old.refill_travel(5, time, interval).unwrap();
                    assert!(travel * speed > 0.);
                    loom_render::refill::Refill::new(travel).run(record)
                } else {
                    record()
                };
                if sliced && source == list {
                    assert!(scene.items().iter().any(|item| {
                        let Shape::Row(now, _) = &item.shape else { return false };
                        old.items().iter().any(|i| matches!(&i.shape, Shape::Row(before, _) if std::rc::Rc::ptr_eq(before, now)))
                    }), "no layer survived at frame {frames}, speed {speed}");
                }
                last = sample.position;
                let band = scene.strip(at, 5, |_| Some(motion)).unwrap_or_else(|| panic!("refill at {last}"));
                scene.carry(band, time).unwrap();
                refills += 1;
            }
        }
        if speed > 0. {
            assert!(motion.target() - 884. > 1000.);
        } else {
            assert!(5585. - motion.target() > 1000.);
        }
        assert_eq!(frames, 145);
        assert!(refills > 1 && refills <= 12);
        media::named_pictures::loom_host_page_image_source(None);
    }
}

fn step_hosted_ring(source: &str, side: f32, background: u32, start: f64, paced: Option<f64>, part: bool, advance: bool) -> Option<image::RgbaImage> {
    use crate::desktop::{stage, window::staged_at};
    use desktop_page::{DesktopPage, Placing};
    let _guard = media::tests::exclusive();
    let bytes = scroll_document(source);
    let viewport = Size { width: side.into(), height: side.into() };
    let mut surface = PageSurface { viewport, renders_frames: true, ..Default::default() };
    let mut capture = Capture::open(side, side, 1.).unwrap();
    let mut host = DesktopMeasurer::new(1.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut native = NativePage::default();
    let mut presenter = Presenter::default();
    let bounds = stage::rect(0., 0., side, side);
    let screen = Surface { width: side, height: side, scale: 1., effects: false };
    let place = Placing { x: 0., y: 0., zoom: 1., opacity: 1., is_flat: true, background };
    let mut draw = |capture: &mut Capture, now| {
        surface.now = now;
        page.step(&[], &[], surface, &mut host).unwrap();
        page.set_host_clock(staged_at() - now);
        let snapshot = page.snapshot().unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), scene.frame()).unwrap();
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        stage::begin(bounds, 1.);
        assert!(DesktopPage::default().put(presenter.scene.as_ref().unwrap(), bounds, place).unwrap());
        let ring = stage::end();
        if now == start || advance && now == start + 0.3 {
            let scene = snapshot.display.drawing().unwrap();
            let plays = ring.visible_parts().next().is_some();
            assert_eq!((scene.wake, scene.next_wake(), plays), (paced, paced.or(part.then_some(1. / 60.)), part), "{source}");
            let (frame, due) = page.schedule_without(true);
            assert_eq!(frame, paced.is_some(), "{source}");
            if let Some(wait) = paced {
                assert!(now < due && due <= now + wait, "{source}: {due}");
            } else {
                assert_eq!(due, f64::INFINITY, "{source}");
            }
        }
        ring
    };
    draw(&mut capture, 0.);
    let ring = draw(&mut capture, start);
    if !advance { return None; }
    let before = capture.present(ring.clone()).unwrap();
    let moved = if part {
        let stepped = ring.step(ring.time + 0.3).unwrap();
        assert_eq!(stepped.visible_parts().map(|part| part.wait).collect::<Vec<_>>(), [1. / 60.]);
        stepped
    } else {
        draw(&mut capture, start + 0.3)
    };
    let picture = capture.present(moved).unwrap();
    assert_ne!(picture, before);
    let fresh = draw(&mut capture, start + 0.3);
    assert_eq!(picture, capture.present(fresh).unwrap());
    Some(picture)
}

#[test]
fn the_host_turns_the_radial_ring_without_the_screen() {
    for marks in ["", ", clockwise: false"] {
        let source = format!(r#"ZStack {{ RadialProgress("impossible", progress: 0.3{marks}) }}.frame(width: 60, height: 60)"#);
        step_hosted_ring(&source, 60., 0, 1.5, None, true, true).unwrap();
    }
}

#[test]
fn the_host_turns_the_cutout_ring_without_the_screen() {
    let source = r##"ZStack { RadialProgress("impossible", progress: 0.3, cutout: true).background("#3390ec") }.frame(width: 60, height: 60)"##;
    step_hosted_ring(source, 60., 0, 1.5, None, true, true).unwrap();
}

#[test]
fn the_host_turns_the_ring_without_the_screen() {
    let source = r##"state progress = nil
ZStack(alignment: .topLeading) { InfiniteProgress(nil, lineWidth: 8).color("#ff0000").frame(width: 100, height: 100) }.frame(width: 100, height: 100)"##;
    let picture = step_hosted_ring(source, 100., 0xffffffff, 0.6, None, true, true).unwrap();
    let red: Vec<_> = (0..720).map(|step| {
        let angle = (f64::from(step) / 2. - 90.).to_radians();
        let x = (50. + angle.cos() * 46.) as u32;
        let y = (50. + angle.sin() * 46.) as u32;
        let [r, g, b, _] = picture.get_pixel(x, y).0;
        r > 150 && g < 110 && b < 110
    }).collect();
    let gap = red.iter().position(|&on| !on).unwrap();
    let first = (gap..gap + 720).find(|at| red[at % 720]).unwrap();
    let cap = (8.0_f64 / 4. / 46.).asin().to_degrees() * 2.;
    let start = (first as f64 / 2. + cap) % 360.;
    let length = red.iter().filter(|&&on| on).count() as f64 / 2. - 2. * cap;
    assert!((start - 69.).abs() <= 3., "start {start}");
    assert!((length - 194.9).abs() <= 6., "length {length}");
}

#[test]
fn a_light_in_round_corners_looks_the_same_while_its_view_leaves() {
    use crate::desktop::stage;
    let source = r##"state gone = false
ZStack(alignment: .topLeading) {
    Rect().fill("#205080").frame(width: 120, height: 90)
    ZStack(alignment: .topLeading) {
        if !gone {
            ZStack { Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 60).frame(width: 81, height: 47) }
                .cornerRadius(12).clip().transition("fade/1/linear|LEAVE/1/linear")
        }
    }.frame(width: 81, height: 47).cornerRadius(20).clip().offset(x: 9, y: 7)
}.frame(width: 120, height: 90)"##;
    for (look, scale) in ["fade", "slideRight"].into_iter().flat_map(|look| [(look, 1.), (look, 2.)]) {
        let bytes = scroll_document(&source.replace("LEAVE", look));
        let _guard = media::tests::exclusive();
        let [by_page, by_window] = [true, false].map(|is_whole| {
            let mut surface = PageSurface {
                viewport: Size { width: 120., height: 90. }, renders_frames: true,
                grid: loom_render::runtime::Grid { backing: scale.into(), ..Default::default() }, ..Default::default()
            };
            let mut capture = Capture::open(120., 90., scale).unwrap();
            let mut host = DesktopMeasurer::new(scale.into());
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            let mut native = NativePage::default();
            [(0., false), (1.3, false), (1.4, true), (1.6, true), (1.9, true), (2.6, true)].map(|(now, gone)| {
                surface.now = now;
                let state = loom_render::runtime::StateInput::Bool(gone);
                let snapshot = page.step(&[loom_render::runtime::PageEvent::Set(loom_render::runtime::SlotId(0), state)], &[], surface, &mut host).unwrap();
                let scene = native.proof_scene(&snapshot).unwrap();
                stage::cycle::REFUSES.set(is_whole);
                capture.render(scene.revision(), scene.frame()).unwrap();
                stage::cycle::REFUSES.set(false);
                capture.expose().unwrap()
            })
        });
        assert!(by_page[2] != by_page[3], "{look} moves at {scale}");
        assert!(by_page[3] != by_page[5], "{look} ends at {scale}");
        for (at, (page, window)) in by_page.iter().zip(&by_window).enumerate() {
            assert!(page == window, "{look}, picture {at} at {scale}");
        }
    }
}
