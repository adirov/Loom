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
    let bindings = Prepared { scene_pictures: &handles, ..Prepared::default() };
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
fn a_shader_that_cannot_be_drawn_is_refused_and_an_unknown_one_is_empty() {
    for (view, expected) in [
        (r##"MetalView("waves", 0.5, passes: [["blur": 4]])"##, Some(Error::Effect)),
        (r##"MetalView("aurora", "#ff0000", "#00ff00", "#0000ff", 0.5)"##, Some(Error::Effect)),
        (r##"MetalView("nobody")"##, None),
    ] {
        let bytes = compiled(&format!("{view}.frame(width: 60, height: 30)"));
        let surface = PageSurface { viewport: SIZE, ..PageSurface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let shot = page.snapshot().unwrap();
        assert!(shot.display.drawing().unwrap().commands.iter().any(|command| matches!(command.step, Step::Shader { .. })), "{view}");
        let mut scenes = ScenePictures::default();
        scenes.prepare_frame(&shot, 1., true).unwrap();
        let picture = painted(&shot, &scenes, 1.);
        assert_eq!(picture.as_ref().err(), expected.as_ref(), "{view}");
        if let Ok(picture) = picture {
            assert_eq!(picture.bgra().iter().any(|&byte| byte != 0), !scenes.images().is_empty(), "{view}");
        }
    }
}
