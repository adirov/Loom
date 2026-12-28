#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame, TableRange,
    list::{Command, DisplayList, Error, Surface, TextLine},
    picture_layer::PictureLayer,
    runtime::{AccessHost, Align, Bindings, DisplayLayer, Page, PageLayout, PageSurface, Rgba, RuntimeFrame, Size},
    scene_drawing::SceneDrawing,
    software::{Glyph, GlyphMask, GlyphSource, PaintError, paint_with_text},
    text::{TextAnswer, TextHost, TextItem},
};
use loom_runtime::model::Trust;

const SIZE: Size = Size { width: 100., height: 40. };
const FIELD: std::ops::Range<f64> = 20.0..80.;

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

struct Words<'a>(&'a PageLayout, [TextLine; 1]);
impl Bindings for Words<'_> {
    fn layout(&self) -> Option<&PageLayout> {
        Some(self.0)
    }
    fn text(&self, _: &DisplayLayer, _: Frame, _: Rgba, _: Align) -> Result<&[TextLine], Error> {
        Ok(&self.1)
    }
}

struct Band {
    coverage: u8,
}
impl GlyphSource for Band {
    fn glyphs(
        &self,
        _: TextLine,
        scale: f32,
        draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        let width = (SIZE.width as f32 * scale) as usize;
        draw(GlyphMask { origin: [0, (20. * scale) as i32], width, coverage: &vec![self.coverage; width], rgba: [1.; 4] }.into())
    }
}

fn painted(hint: &str, opacity: f64, scale: f32, coverage: u8) -> (bool, PictureLayer) {
    let source = format!(
        r##"state name = ""
VStack(spacing: 0) {{
    TextField("{hint}", text: $name).frame(width: 60, height: 24)
    Rect().fill("clear").frame(width: 60, height: 1)
}}.opacity({opacity}).frame(width: 100, height: 40)"##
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
    let bytes = loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap();
    let surface = PageSurface { viewport: SIZE, ..PageSurface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let shot = page.snapshot().unwrap();
    let words = Words(shot.layout, [TextLine { block: 0, line: 0, x: 0., baseline: 0., scale: 1., opacity: 1., tint: None }]);
    let runtime = RuntimeFrame { display: shot.display, resources: &words };
    let screen = Surface { width: SIZE.width as f32, height: SIZE.height as f32, scale, effects: true };
    let bounds = Frame { width: SIZE.width, height: SIZE.height, ..Frame::default() };
    let image = match shot.display.drawing() {
        Some(scene) => {
            let drawing = SceneDrawing::new(scene, bounds, &words, shot.display).unwrap();
            paint_with_text(screen, drawing.list(), drawing.frame(runtime), &Band { coverage })
        }
        None => {
            let commands = [Command::Layers(TableRange { start: 0, count: shot.display.layers.len() as u32 })];
            paint_with_text(screen, DisplayList { commands: &commands, ..DisplayList::default() }, runtime, &Band { coverage })
        }
    };
    (shot.display.drawing().is_some(), image.unwrap())
}

fn columns_of_words(hint: &str, opacity: f64, scale: f32) -> (bool, Vec<f64>) {
    let [(is_scene, words), (_, plate)] = [255, 0].map(|coverage| painted(hint, opacity, scale, coverage));
    let row = (SIZE.width as f32 * scale) as usize;
    let [words, plate] = [&words, &plate].map(|image| image.bgra().as_chunks::<4>().0);
    let changed = words.iter().zip(plate).enumerate().filter(|(_, (a, b))| a != b);
    (is_scene, changed.map(|(at, _)| (at % row) as f64 / f64::from(scale)).collect())
}

#[test]
fn the_words_of_a_field_end_where_its_area_ends() {
    for scale in [1f32, 2.] {
        for (opacity, in_a_scene) in [(1., false), (0.5, true)] {
            let (is_scene, columns) = columns_of_words("Name", opacity, scale);
            assert_eq!(is_scene, in_a_scene);
            assert!(columns.len() > 20, "{opacity} at {scale}x");
            assert!(columns.iter().all(|x| FIELD.contains(x)), "{opacity} at {scale}x: {columns:?}");
        }
    }
}

#[test]
fn a_field_without_a_hint_or_a_value_is_a_plate_without_words() {
    for (opacity, in_a_scene) in [(1., false), (0.5, true)] {
        assert_eq!(columns_of_words("", opacity, 2.), (in_a_scene, Vec::new()));
        let (_, plate) = painted("", opacity, 2., 255);
        assert!(plate.bgra().iter().any(|&byte| byte != 0));
    }
}
