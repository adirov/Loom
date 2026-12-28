#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame,
    bindings::{PageScene, Prepared},
    list::{BoxShape, Command, DisplayList, Error, Picture, Surface},
    picture_layer::PictureLayer,
    runtime::{AccessHost, Display, Grid, Page, PageSurface, RuntimeFrame, Size, Snapshot},
    scene_drawing::SceneDrawing,
    scene_pictures::ScenePictures,
    software::{Bitmap, PaintError, PictureSource, paint_with_pictures},
    text::{TextAnswer, TextHost, TextItem},
};
use loom_runtime::{display::Step, model::Trust};

const SIZE: Size = Size { width: 80., height: 40. };
const HANDLE: u32 = 5;

struct Room;
impl AccessHost for Room {}
impl TextHost for Room {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        panic!("unexpected text")
    }
    fn image(&mut self, _: &str) -> Size {
        panic!("unexpected image")
    }
}

struct Filled<'a>(&'a ScenePictures);
impl PictureSource for Filled<'_> {
    fn pixels(&self, handle: u32, draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>) -> Result<(), PaintError> {
        assert_eq!(handle, HANDLE);
        let image = &self.0.images()[0];
        let [width, height] = [image.width as usize, image.height as usize];
        draw(Bitmap::new(&image.pixels, width, height, width * 4).unwrap())
    }
}

fn compiled(view: &str) -> Vec<u8> {
    let source = format!(
        r##"shader waves """
LOOM_FILL(waves) {{
    float2 spot = position / float2(u.size);
    return half4(half(spot.x), half(spot.y), 0.5h, 1.0h) * half(u.args[0].x + 0.5 * spot.x);
}}
"""
VStack {{ {view} }}.frame(width: 80, height: 40)"##
    );
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap()
}

fn painted(page: &Snapshot<'_, '_>, scenes: &ScenePictures, scale: f32) -> Result<PictureLayer, Error> {
    let handles: Vec<_> = scenes.images().iter().map(|image| (image.instance, HANDLE)).collect();
    let effects = scenes.scene_effects();
    let bindings = Prepared {
        scene_pictures: &handles,
        effects: &effects,
        ..Prepared::default()
    };
    let scene = PageScene::new(page, bindings);
    let runtime = scene.frame();
    let bounds = Frame { width: SIZE.width, height: SIZE.height, ..Frame::default() };
    let surface = Surface { width: SIZE.width as f32, height: SIZE.height as f32, scale, effects: true };
    let drawing = SceneDrawing::new(page.display.drawing().unwrap(), bounds, runtime.resources, page.display)?;
    Ok(paint_with_pictures(surface, drawing.list(), drawing.frame(runtime), None, &Filled(scenes)).unwrap())
}

#[test]
fn a_view_filled_by_a_shader_shows_the_picture_of_the_shader() {
    let bytes = compiled(r##"MetalView("waves", 0.5).frame(width: 60, height: 30).cornerRadius(8)"##);
    for scale in [1f32, 2.] {
        let surface = PageSurface { viewport: SIZE, grid: Grid { backing: scale.into(), ..Grid::default() }, ..PageSurface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let shot = page.snapshot().unwrap();
        let mut scenes = ScenePictures::default();
        scenes.prepare_frame(&shot, scale.into(), true).unwrap();
        assert_eq!(scenes.images().len(), 1);
        let frame = Frame { x: 10., y: 5., width: 60., height: 30. };
        let shape = BoxShape { frame, radii: [8.; 4], smooth: false };
        let picture = Picture { handle: HANDLE, time: 0., shape, image: frame, tint: None, opacity: 1., grows: 0. };
        let list = DisplayList { commands: &[Command::Picture(0)], pictures: &[picture], ..DisplayList::default() };
        let alone = RuntimeFrame { display: &Display::default(), resources: &() };
        let screen = Surface { width: SIZE.width as f32, height: SIZE.height as f32, scale, effects: true };
        let expected = paint_with_pictures(screen, list, alone, None, &Filled(&scenes)).unwrap();
        assert!(expected.bgra().iter().any(|&byte| byte != 0));
        assert!(painted(&shot, &scenes, scale).unwrap().bgra() == expected.bgra(), "{scale}x");
    }
}

#[test]
fn builtin_shader_fills_and_blur_passes_render_at_both_scales() {
    for scale in [1f32, 2.] {
        let waves_plain = compiled(r##"MetalView("waves", 0.5).frame(width: 60, height: 30)"##);
        let waves_blur = compiled(r##"MetalView("waves", 0.5, passes: [["blur": 4]]).frame(width: 60, height: 30)"##);
        let surface = PageSurface {
            viewport: SIZE,
            grid: Grid { backing: scale.into(), ..Grid::default() },
            ..PageSurface::default()
        };
        let render_bytes = |label: &str, bytes: &[u8]| {
            let page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            let shot = page.snapshot().unwrap();
            assert!(shot.display.drawing().unwrap().commands.iter().any(|c| matches!(c.step, Step::Shader { .. })), "{label}");
            let mut scenes = ScenePictures::default();
            scenes.prepare_frame(&shot, scale.into(), true).unwrap();
            painted(&shot, &scenes, scale).unwrap_or_else(|e| panic!("{label} at {scale}x: {e:?}"))
        };
        let plain = render_bytes("waves_plain", &waves_plain);
        let blurred = render_bytes("waves_blur", &waves_blur);
        assert!(blurred.bgra().iter().any(|&b| b != 0), "blurred waves non-empty at {scale}x");
        assert_ne!(plain.bgra(), blurred.bgra(), "blur pass changes waves output at {scale}x");

        for view in [
            r##"MetalView("gradient", "#ff0000", "#0000ff", 45).frame(width: 60, height: 30).cornerRadius(8)"##,
            r##"MetalView("aurora", "#ff0000", "#00ff00", "#0000ff", 0.5).frame(width: 60, height: 30)"##,
            r##"MetalView("meshGradient", "#ff0000", "#00ff00", "#0000ff", "#ffff00").frame(width: 60, height: 30)"##,
            r##"MetalView("blob", "#ff0000").frame(width: 60, height: 30).cornerRadius(8)"##,
            r##"MetalView("gradient", "#ff0000", "#0000ff", passes: [["blur": 4]]).frame(width: 60, height: 30).cornerRadius(8)"##,
        ] {
            let bytes = compiled(view);
            let drawn = render_bytes(view, &bytes);
            assert!(drawn.bgra().iter().any(|&b| b != 0), "{view} at {scale}x");
            let px = |x: usize, y: usize| drawn.bgra().as_chunks::<4>().0[y * (SIZE.width as usize * scale as usize) + x];
            assert_eq!(px(0, 0), [0; 4], "outside frame clear for {view} at {scale}x");
        }

        let unknown = render_bytes("nobody", &compiled(r##"MetalView("nobody").frame(width: 60, height: 30)"##));
        assert!(unknown.bgra().iter().all(|&b| b == 0), "unknown shader empty at {scale}x");
    }
}

#[test]
fn custom_document_shader_effects_render_at_both_scales() {
    let compile_doc = |body: &str| {
        let source = format!(
            r##"
shader swap """
LOOM_COLOR_EFFECT(swap) {{
    return half4(color.b, color.g, color.r, color.a) * half(u.args[0].x);
}}
"""
shader shift """
LOOM_LAYER_EFFECT(shift) {{
    return layer.sample(position - float2(u.args[0].x, 0));
}}
"""
shader mirror """
LOOM_DISTORTION_EFFECT(mirror) {{
    return float2(u.size.x - position.x, position.y);
}}
"""
VStack {{ {body} }}.frame(width: 80, height: 40)
"##
        );
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap()
    };

    for scale in [1f32, 2.] {
        let surface = PageSurface {
            viewport: SIZE,
            grid: Grid { backing: scale.into(), ..Grid::default() },
            ..PageSurface::default()
        };
        let render = |body: &str| {
            let bytes = compile_doc(body);
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            let shot = page.snapshot().unwrap();
            let mut scenes = ScenePictures::default();
            scenes.prepare_frame(&shot, scale.into(), true).unwrap();
            painted(&shot, &scenes, scale).unwrap()
        };
        let stride = SIZE.width as usize * scale as usize;
        let px = |img: &PictureLayer, x: usize, y: usize| {
            img.bgra().as_chunks::<4>().0[(y * scale as usize) * stride + (x * scale as usize)]
        };

        let swapped = render(r##"Rect().background("#ff0000").frame(width: 40, height: 20).colorEffect("swap", 1.0)"##);
        assert_eq!(px(&swapped, 40, 20), [255, 0, 0, 255], "swap red -> blue at {scale}x");

        let dimmed = render(r##"Rect().background("#ff0000").frame(width: 40, height: 20).colorEffect("swap", 0.5)"##);
        assert_eq!(px(&dimmed, 40, 20), [128, 0, 0, 128], "swap dimmed at {scale}x");

        let blurred = render(r##"Rect().background("#ff0000").frame(width: 40, height: 20).colorEffect("swap", 1.0, passes: [["blur": 4]])"##);
        assert_ne!(swapped.bgra(), blurred.bgra(), "custom colorEffect + blur pass at {scale}x");

        let halves = r##"HStack(spacing: 0) { Rect().background("#ff0000").frame(width: 20, height: 20) Rect().background("#00ff00").frame(width: 20, height: 20) }.frame(width: 40, height: 20)"##;
        let shifted = render(&format!(r##"{halves}.layerEffect("shift", 10.0)"##));
        assert_eq!(px(&shifted, 45, 20), [0, 0, 255, 255], "shift moves red into right half at {scale}x");

        let mirrored = render(&format!(r##"{halves}.distortionEffect("mirror")"##));
        assert_eq!(px(&mirrored, 25, 20), [0, 255, 0, 255], "mirror puts green on left at {scale}x");
        assert_eq!(px(&mirrored, 55, 20), [0, 0, 255, 255], "mirror puts red on right at {scale}x");
    }
}
