#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame, Kind, TableRange,
    bindings::{PageScene, Prepared},
    geometry::Affine,
    list::{
        BoxShape, ColorStop, Command, DisplayList, Error, Gradient, Layer, Path, PathStyle, Picture, Quad, Revision,
        Shadow, Surface, TextLine,
    },
    page_images::{ImageAsset, PageImages},
    picture_layer::PictureLayer,
    runtime::{AccessHost, Bindings, Display, Grid, Page, PageLayout, PageSurface, RuntimeFrame, Size, Snapshot, packed},
    scene_drawing::SceneDrawing,
    software::{Bitmap, Glyph, GlyphMask, GlyphSource, PaintError, PictureSource, paint_with_pictures},
    step_fills::{Label, StepFills},
    text::{TextAnswer, TextHost, TextItem},
};
use loom_runtime::{
    controls::{
        actions::Tap,
        batch::{Input as ControlInput, TimedInput},
    },
    display::{Scene, Step},
    model::{SlotId, Trust},
    session::{Event, Input},
};

const SIZE: Size = Size { width: 200., height: 160. };
const PAGE: &str = r##"
state code = "47"
state locked = false
VStack(spacing: 0) {
    StepSlider(value: 1, steps: [["title": "S", "image": "mark"], "M", "L", "XL"], markers: [11, 15]).frame(width: 200, height: 70)
    TimePicker(time: ["hours": 9, "minutes": 30]).disabled(locked).frame(width: 140, height: 30)
    CodeField(count: 2, code: $code).frame(width: 200, height: 60)
}
"##;

struct Room;
impl AccessHost for Room {}
impl TextHost for Room {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        panic!("unexpected text")
    }
    fn image(&mut self, _: &str) -> Size {
        Size { width: 8., height: 8. }
    }
}

struct Ink;
impl PictureSource for Ink {
    fn pixels(
        &self,
        _: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        draw(Bitmap::new(&[255, 0, 0, 255, 0, 255, 0, 255], 2, 1, 8).unwrap())
    }
}
impl GlyphSource for Ink {
    fn glyphs(
        &self,
        line: TextLine,
        scale: f32,
        draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        let [r, g, b, a] = line.tint.unwrap().to_be_bytes().map(|n| f32::from(n) / 255.);
        let coverage: Vec<u8> = (0..24).map(|i| (i * 11 + line.block % 7) as u8).collect();
        draw(GlyphMask {
            origin: [line.x, line.baseline - 8.].map(|v| (v * scale).round() as i32),
            width: 4,
            coverage: &coverage,
            rgba: [r, g, b, a * line.opacity],
        }.into())
    }
}

fn prepared(page: &Snapshot<'_, '_>, images: &PageImages) -> Vec<(u32, StepFills)> {
    let mut block = 0;
    let mut line = |text: &str| {
        block += 1;
        Ok(Label { block, width: 8. * text.len() as f64, height: 14., ascent: 11. })
    };
    let mut items = Vec::new();
    StepFills::prepare_pictured(&mut items, page, images, |_, text, _, _| line(text)).unwrap();
    let scene = page.display.drawing().unwrap();
    for command in &scene.commands {
        if let Step::Control { kind: Kind::CodeField, frame } = command.step {
            let code = scene.code_field(command.instance).unwrap();
            items.push((command.instance, StepFills::code_field(code, page, frame, &mut line).unwrap()));
        }
    }
    items
}

fn pictures(page: &Snapshot<'_, '_>, scale: f32) -> [PictureLayer; 2] {
    let mut images = PageImages::default();
    images
        .prepare(page, Affine::IDENTITY, |request| {
            let size = Room.image(&request.name);
            Ok(Some(ImageAsset { handle: 7, size, tint: request.tint_rgba, time: 0., grows: 1., viewport: None }))
        })
        .unwrap();
    let steps = prepared(page, &images);
    assert_eq!(steps.len(), 3);
    let bindings = Prepared {
        steps: &steps,
        image_rows: Some((&images, Revision::from(page))),
        ..Prepared::default()
    };
    let scene = PageScene::new(page, bindings);
    let runtime = scene.frame();
    let bounds = Frame { width: SIZE.width, height: SIZE.height, ..Frame::default() };
    let surface = Surface { width: SIZE.width as f32, height: SIZE.height as f32, scale, effects: true };
    let drawing = SceneDrawing::new(page.display.drawing().unwrap(), bounds, runtime.resources, page.display).unwrap();
    let whole = paint_with_pictures(surface, drawing.list(), drawing.frame(runtime), Some(&Ink), &Ink).unwrap();
    let alone = RuntimeFrame { display: &Display::default(), resources: &() };
    let paint = |list: DisplayList<'_>| paint_with_pictures(surface, list, alone, Some(&Ink), &Ink).unwrap();
    let mut expected = paint(DisplayList::default());
    for command in &page.display.drawing().unwrap().commands {
        let part = match command.step {
            Step::Fill { shell, color } => {
                let shape = BoxShape { frame: shell.frame, radii: shell.radii.map(|r| r as f32), smooth: shell.smooth };
                let quads = [Quad { shape, color: packed(color, 1.), ..Quad::default() }];
                paint(DisplayList { commands: &[Command::Quad(0)], quads: &quads, ..DisplayList::default() })
            }
            Step::Control { .. } => paint(steps.iter().find(|(at, _)| *at == command.instance).unwrap().1.list()),
            _ => continue,
        };
        expected.composite(&part, 1.).unwrap();
    }
    [whole, expected]
}

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

#[test]
fn a_slider_with_steps_a_time_and_a_code_are_drawn_from_their_prepared_lists() {
    let bytes = compiled(PAGE);
    for (right_to_left, scale) in [(false, 1.), (false, 2.), (true, 1.), (true, 2.)] {
        let mut surface = PageSurface {
            viewport: SIZE,
            grid: Grid { backing: scale.into(), ..Grid::default() },
            right_to_left,
            ..PageSurface::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let check = |page: &Snapshot<'_, '_>, name: &str| {
            let [whole, expected] = pictures(page, scale);
            assert!(expected.bgra().iter().any(|&byte| byte != 0));
            let differs = whole.bgra().iter().zip(expected.bgra()).map(|(&a, &b)| a.abs_diff(b)).max().unwrap();
            assert!(differs <= 1, "{name}, right to left {right_to_left}, {scale}x: {differs}");
        };
        let shot = page.snapshot().unwrap();
        check(&shot, "still");
        let scene = shot.display.drawing().unwrap();
        let code = scene.commands.iter().find(|c| matches!(c.step, Step::Control { kind: Kind::CodeField, .. })).unwrap().instance;
        surface.now = 0.5;
        let focus = [TimedInput { time: 0.5, event: ControlInput::Focus(Some(code)) }];
        let (shot, _) = page.step_inputs(&[], &focus, surface, &mut Room, |_, _, _| Tap::default()).unwrap();
        check(&shot, "outlined");
        surface.now = 1.;
        let events = [Event::Set(SlotId(0), Input::Text("7")), Event::Set(SlotId(1), Input::Bool(true))];
        page.step(&events, &[], surface, &mut Room).unwrap();
        surface.now = 1.1;
        let shot = page.step(&[], &[], surface, &mut Room).unwrap();
        check(&shot, "changing");
    }
}

struct Shown<'a> {
    list: Option<DisplayList<'a>>,
    layout: Option<&'a PageLayout>,
}
impl Bindings for Shown<'_> {
    fn layout(&self) -> Option<&PageLayout> {
        self.layout
    }
    fn step_fills(&self, _: u32) -> Option<DisplayList<'_>> {
        self.list
    }
}

#[test]
fn every_table_of_a_prepared_list_moves_with_its_commands() {
    let bytes = compiled("ZStack { TimePicker(time: []) TimePicker(time: []) }.frame(width: 40, height: 40)");
    let size = Size { width: 40., height: 40. };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], PageSurface { viewport: size, ..PageSurface::default() }, &mut Room).unwrap();
    let shot = page.snapshot().unwrap();
    let mut scene = Scene::default();
    let steps = &shot.display.drawing().unwrap().commands;
    scene.commands.extend(steps.iter().filter(|command| matches!(command.step, Step::Control { .. })));
    assert_eq!(scene.commands.len(), 2);
    let bounds = Frame { width: 40., height: 40., ..Frame::default() };
    let shape = |x| BoxShape { frame: Frame { x, y: 4., width: 12., height: 30. }, ..BoxShape::default() };
    let gradient = |start| Some(Gradient { angle: 90., stops: TableRange { start, count: 2 } });
    let stop = |at, color| ColorStop { at, color };
    let list = DisplayList {
        commands: &[
            Command::Shadow(0),
            Command::Quad(0),
            Command::Quad(1),
            Command::Group { layer: 0, children: 2 },
            Command::Group { layer: 1, children: 1 },
            Command::Path(1),
            Command::Path(0),
            Command::Text(0),
            Command::Picture(0),
        ],
        shadows: &[Shadow { shape: shape(20.), offset: [1., 2.], blur: 3., spread: 0., inset: false, color: 0xff }],
        quads: &[
            Quad { shape: shape(2.), color: 0xff0000ff, ..Quad::default() },
            Quad { shape: shape(8.), gradient: gradient(0), ..Quad::default() },
        ],
        layers: &[Layer::Opacity(0.5), Layer::Clip(Frame { x: 22., y: 6., width: 8., height: 8. })],
        stops: &[stop(0., 0x00ff00ff), stop(1., 0x0000ffff), stop(0., 0xffff00ff), stop(1., 0xff00ffff)],
        paths: &[(0, None), (6, gradient(2))].map(|(start, gradient)| Path {
            verbs: TableRange { start: start / 2, count: 3 },
            coordinates: TableRange { start, count: 6 },
            transform: Affine::IDENTITY,
            style: PathStyle::Fill { even_odd: false },
            color: 0x00ffffff,
            gradient,
        }),
        verbs: &[0, 1, 1, 0, 1, 1],
        coordinates: &[1., 1., 9., 1., 1., 9., 20., 4., 36., 4., 20., 36.],
        text: &[TextLine { block: 3, line: 0, x: 30., baseline: 30., scale: 1., opacity: 1., tint: Some(0x202020ff) }],
        pictures: &[Picture { handle: 7, time: 0., shape: shape(26.), image: shape(26.).frame, tint: None, opacity: 1., grows: 1. }],
        ..DisplayList::default()
    };
    let paint = |list, resources: &dyn Bindings| {
        let frame = RuntimeFrame { display: &Display::default(), resources };
        paint_with_pictures(Surface { width: 40., height: 40., scale: 1., effects: true }, list, frame, Some(&Ink), &Ink).unwrap()
    };
    let shown = Shown { list: Some(list), layout: Some(shot.layout) };
    let drawing = SceneDrawing::new(&scene, bounds, &shown, shot.display).unwrap();
    let twice: Vec<_> = list.commands.iter().chain(list.commands).copied().collect();
    let expected = paint(DisplayList { commands: &twice, ..list }, &());
    assert!(paint(drawing.list(), &shown).bgra() == expected.bgra());
    let refused = |shown: Shown| SceneDrawing::new(&scene, bounds, &shown, shot.display).err();
    assert_eq!(refused(Shown { list: Some(list), layout: None }), Some(Error::Resource));
    assert_eq!(refused(Shown { list: None, layout: Some(shot.layout) }), None);
    let glass = DisplayList { commands: &[Command::Glass(0)], ..list };
    assert_eq!(refused(Shown { list: Some(glass), layout: Some(shot.layout) }), Some(Error::Effect));
}

#[test]
fn pie_chart_legend_and_preview_render_in_scene_drawing_with_particles_and_dashes() {
    let source = r##"
state items = [
    ["id": 1, "count": 60, "color": "#3478F6", "particle": "star"],
    ["id": 2, "count": 40, "color": "#FF9500"]
]
VStack(spacing: 4) {
    PieChart(items, text: "1.2 GB").borderColor("#FFFFFF").lineWidth(1).color("#111111").tint("#FFFFFF").frame(width: 240, height: 140)
    ChartLegend(
        series: [
            ["id": "y0", "name": "Views", "color": "#2ea6ff"],
            ["id": "y1", "name": "Shares", "color": "#ff4455"]
        ],
        visible: ["y0", "y1"]
    ).frame(width: 240, height: 32)
    ChartPreview(
        type: .line,
        series: [["id": "y0", "name": "Views", "color": "#2ea6ff", "values": [10, 25, 15, 30]]],
        x: [1704067200, 1704153600, 1704240000, 1704326400]
    ).frame(width: 240, height: 40)
}.frame(width: 240, height: 220)
"##;
    let size = Size { width: 240., height: 220. };
    let bounds = Frame { x: 0., y: 0., width: 240., height: 220. };
    let bytes = compiled(source);
    let page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[],
        &[],
        PageSurface { viewport: size, ..PageSurface::default() },
        &mut Room,
    )
    .unwrap();
    let shot = page.snapshot().unwrap();
    let scene = shot.display.drawing().unwrap();
    let mut block = 0u32;
    let mut line = |text: &str| {
        block += 1;
        Ok(Label { block, width: 7. * text.len() as f64, height: 12., ascent: 9. })
    };
    let mut steps = Vec::new();
    for command in &scene.commands {
        let Step::Control { kind, frame } = command.step else { continue };
        match kind {
            Kind::PieChart => {
                let pie = command.pie_labels(shot.layout, scene).unwrap();
                let fills = StepFills::pie(pie, frame, |text, _, _, _| line(text)).unwrap();
                steps.push((command.instance, fills));
            }
            Kind::ChartLegend => {
                let chart = command.chart(shot.session, shot.layout).unwrap().unwrap();
                let fills = StepFills::chart_legend(
                    &chart,
                    &shot,
                    frame,
                    |text| Ok(7. * text.len() as f64),
                    |text, _, _| line(text),
                )
                .unwrap()
                .unwrap();
                steps.push((command.instance, fills));
            }
            Kind::ChartPreview => {
                let chart = command.chart(shot.session, shot.layout).unwrap().unwrap();
                let fills = StepFills::step_preview(&chart, &shot, frame).unwrap().unwrap();
                steps.push((command.instance, fills));
            }
            _ => {}
        }
    }
    assert_eq!(steps.len(), 3);
    struct WithParticles<'a> {
        inner: Prepared<'a>,
        particle: ImageAsset,
    }
    impl Bindings for WithParticles<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            self.inner.layout()
        }
        fn step_fills(&self, instance: u32) -> Option<DisplayList<'_>> {
            self.inner.step_fills(instance)
        }
        fn particle_art(&self, _: u32) -> Option<&ImageAsset> {
            Some(&self.particle)
        }
    }
    let plain_bindings = Prepared {
        layout: Some(shot.layout),
        steps: &steps,
        ..Prepared::default()
    };
    let plain_drawing = SceneDrawing::new(scene, bounds, &plain_bindings, shot.display).unwrap();
    let surface = Surface { width: 240., height: 220., scale: 1., effects: true };
    let runtime = RuntimeFrame { display: &plain_drawing.content, resources: &plain_bindings };
    let painted = paint_with_pictures(surface, plain_drawing.list(), runtime, Some(&Ink), &Ink).unwrap();
    let region_drawn = |y0: usize, y1: usize| {
        (y0..y1).any(|y| {
            painted.bgra().as_chunks::<4>().0[y * 240..(y + 1) * 240]
                .iter()
                .any(|p| p[3] > 0)
        })
    };
    assert!(region_drawn(0, 140), "PieChart region should paint");
    assert!(region_drawn(144, 176), "ChartLegend region should paint");
    assert!(region_drawn(180, 220), "ChartPreview region should paint");

    let with_particles = WithParticles {
        inner: plain_bindings,
        particle: ImageAsset {
            handle: 9,
            size: Size { width: 8., height: 8. },
            tint: None,
            time: 0.,
            grows: 1.,
            viewport: None,
        },
    };
    let particle_drawing = SceneDrawing::new(scene, bounds, &with_particles, shot.display).unwrap();
    assert!(!particle_drawing.list().pictures.is_empty());
    assert!(particle_drawing.list().pictures.iter().all(|p| p.handle == 9));

    let dashed = DisplayList {
        commands: &[Command::Path(0)],
        paths: &[Path {
            verbs: TableRange { start: 0, count: 2 },
            coordinates: TableRange { start: 0, count: 4 },
            transform: Affine::IDENTITY,
            style: PathStyle::Stroke {
                width: 2.,
                cap: 0,
                join: 0,
                miter: 4.,
                dash: TableRange { start: 0, count: 2 },
            },
            color: 0xff0000ff,
            gradient: None,
        }],
        verbs: &[0, 1],
        coordinates: &[4., 10., 36., 10.],
        dashes: &[4., 4.],
        ..DisplayList::default()
    };
    let shown = Shown { list: Some(dashed), layout: Some(shot.layout) };
    let mut single = Scene::default();
    single.commands.push(
        scene
            .commands
            .iter()
            .copied()
            .find(|c| matches!(c.step, Step::Control { kind: Kind::ChartPreview, .. }))
            .unwrap(),
    );
    let embedded = SceneDrawing::new(&single, bounds, &shown, shot.display).unwrap();
    assert_eq!(embedded.list().dashes, &[4., 4.]);
}

