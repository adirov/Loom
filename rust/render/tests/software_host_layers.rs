#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame, Kind,
    bindings::{PageScene, Prepared},
    list::Surface,
    runtime::{AccessHost, Page, PageSurface, Size},
    scene_drawing::SceneDrawing,
    software::{Bitmap, PaintError, PictureSource, paint_with_pictures},
    step_fills::StepFills,
    text::{TextAnswer, TextHost, TextItem},
};
use loom_runtime::{
    display::{HostLayer, HostPicture, Shell},
    model::{SlotId, Trust},
    session::{Event, Input},
};

const PAGE: &str = r##"
state place = 10.0
state round = false
VStack(alignment: .leading, spacing: 0) {
    Rect().frame(width: 40, height: 10)
    HStack(spacing: 0) {
        Rect().frame(width: place, height: 20)
        Media("host:art").frame(width: 20, height: 20).cornerRadius(10).clip(round)
        Spacer()
    }
    Spacer()
}.frame(width: 40, height: 40).background("#0000FF")
"##;
const SIZE: Size = Size { width: 40., height: 40. };
const RED: [f64; 4] = [1., 0., 0., 1.];
const BLUE_SEEN: [u8; 3] = [255, 0, 0];
const RED_SEEN: [u8; 3] = [0, 0, 255];
const GREEN_SEEN: [u8; 3] = [0, 255, 0];
const WHITE_SEEN: [u8; 3] = [255; 3];

struct Room;
impl AccessHost for Room {}
impl TextHost for Room {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        panic!("unexpected text")
    }
    fn image(&mut self, _: &str) -> Size {
        Size { width: 20., height: 20. }
    }
}

struct Art;
impl PictureSource for Art {
    fn pixels(&self, handle: u32, draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>) -> Result<(), PaintError> {
        let tone = if handle == 1 { [0, 255, 0, 255] } else { [255; 4] };
        draw(Bitmap::new(&tone.repeat(4), 2, 2, 8).unwrap())
    }
}

fn frame([x, y, width, height]: [f64; 4]) -> Frame {
    Frame { x, y, width, height }
}

fn shell(place: [f64; 4], radius: f64) -> Shell {
    Shell { frame: frame(place), radii: [radius; 4], smooth: false }
}

fn layer(place: [f64; 4]) -> HostLayer {
    HostLayer {
        picture: None,
        leaving: None,
        arrival: 1.,
        fill: None,
        tint: None,
        shape: shell(place, 0.),
        ground: None,
        image: frame(place),
        opacity: 1.,
        turn: 0.,
        blend: None,
        cuts: Vec::new(),
    }
}

fn filled(place: [f64; 4]) -> HostLayer {
    HostLayer { fill: Some(RED), ..layer(place) }
}

fn pictured(place: [f64; 4]) -> HostLayer {
    HostLayer { picture: Some(HostPicture { handle: 1, stamp: 1 }), ..layer(place) }
}

fn compiled() -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(PAGE, &options).unwrap().document.encoded().unwrap()
}

fn opened(bytes: &[u8]) -> Page<'_> {
    Page::open_bytes(bytes, Trust::App, &[], &[], surface(0.), &mut Room).unwrap()
}

fn surface(now: f64) -> PageSurface {
    PageSurface { viewport: SIZE, now, ..PageSurface::default() }
}

fn give(page: &mut Page<'_>, layers: Vec<HostLayer>) {
    let shot = page.snapshot().unwrap();
    let media = |instance: &&loom_runtime::session::Instance| instance.kind == Kind::Media as u8;
    let slot = shot.session.instances().iter().find(media).unwrap().identity;
    page.take_host_layers([(slot, layers)]);
}

fn painted(page: &mut Page<'_>, now: f64) -> impl Fn(usize, usize) -> [u8; 3] + use<> {
    let page = page.step(&[], &[], surface(now), &mut Room).unwrap();
    let mut steps = Vec::new();
    StepFills::prepare_host_layers(&mut steps, &page).unwrap();
    let scene = PageScene::new(&page, Prepared { steps: &steps, ..Prepared::default() });
    let runtime = scene.frame();
    let bounds = frame([0., 0., SIZE.width, SIZE.height]);
    let drawing = SceneDrawing::new(page.display.drawing().unwrap(), bounds, runtime.resources, page.display).unwrap();
    let surface = Surface { width: 40., height: 40., scale: 1., effects: true };
    let image = paint_with_pictures(surface, drawing.list(), drawing.frame(runtime), None, &Art).unwrap();
    let pixels = image.bgra().to_vec();
    move |x, y| pixels[(y * 40 + x) * 4..][..3].try_into().unwrap()
}

#[track_caller]
fn shows(layers: Vec<HostLayer>, places: &[(usize, usize, [u8; 3])]) {
    let bytes = compiled();
    let mut page = opened(&bytes);
    give(&mut page, layers);
    let pixel = painted(&mut page, 0.1);
    for &(x, y, expected) in places {
        let seen = pixel(x, y);
        assert!(seen.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1), "{x}, {y}: {seen:?}, not {expected:?}");
    }
}

#[test]
fn layers_lie_over_each_other_in_the_order_of_the_host_from_the_corner_of_the_element() {
    let [below, above] = [filled([0., 0., 10., 10.]), pictured([5., 5., 10., 10.])];
    shows(vec![below.clone(), above.clone()], &[(9, 9, BLUE_SEEN), (12, 12, RED_SEEN), (17, 17, GREEN_SEEN), (24, 24, GREEN_SEEN), (26, 26, BLUE_SEEN)]);
    shows(vec![above, below], &[(17, 17, RED_SEEN), (22, 22, GREEN_SEEN)]);
    shows(Vec::new(), &[(12, 12, BLUE_SEEN), (20, 20, BLUE_SEEN)]);
    shows(vec![filled([-5., 0., 30., 4.])], &[(6, 11, RED_SEEN), (34, 11, RED_SEEN), (4, 11, BLUE_SEEN)]);
}

#[test]
fn a_layer_has_its_own_opacity_cuts_turn_and_blend() {
    let whole = [0., 0., 20., 20.];
    shows(vec![HostLayer { opacity: 0.5, ..filled(whole) }], &[(20, 20, [128, 0, 128])]);
    let cuts = vec![shell([0., 0., 12., 20.], 0.), shell([4., 0., 16., 20.], 0.)];
    shows(vec![HostLayer { cuts, ..pictured(whole) }], &[(12, 20, BLUE_SEEN), (18, 20, GREEN_SEEN), (24, 20, BLUE_SEEN)]);
    shows(vec![HostLayer { cuts: vec![shell(whole, 10.)], ..filled(whole) }], &[(10, 10, BLUE_SEEN), (20, 20, RED_SEEN), (29, 29, BLUE_SEEN)]);
    let bar = [0., 8., 20., 4.];
    shows(vec![HostLayer { turn: 90., ..filled(bar) }], &[(12, 20, BLUE_SEEN), (20, 12, RED_SEEN), (20, 28, RED_SEEN)]);
    let cuts = vec![shell([0., 0., 20., 10.], 0.)];
    shows(vec![HostLayer { turn: 90., cuts, ..filled(bar) }], &[(20, 12, RED_SEEN), (20, 28, BLUE_SEEN)]);
    let lighter = |opacity| HostLayer { opacity, blend: Some((5, false)), ..filled(whole) };
    shows(vec![lighter(1.)], &[(20, 20, [255, 0, 255])]);
    shows(vec![lighter(0.5)], &[(20, 20, [255, 0, 128])]);
}

#[test]
fn a_picture_is_cut_to_its_shape_tinted_and_swapped() {
    let whole = [0., 0., 20., 20.];
    let half = HostLayer { image: frame(whole), shape: shell([0., 0., 10., 20.], 0.), ..pictured(whole) };
    shows(vec![half], &[(12, 20, GREEN_SEEN), (22, 20, BLUE_SEEN)]);
    let ground = HostLayer { ground: Some(frame([0., 0., 20., 10.])), ..filled(whole) };
    shows(vec![ground], &[(20, 12, RED_SEEN), (20, 28, BLUE_SEEN)]);
    let tinted = |ink| HostLayer { tint: Some(ink), ..pictured(whole) };
    shows(vec![tinted(RED)], &[(20, 20, RED_SEEN)]);
    shows(vec![tinted([1., 0., 0., 0.])], &[(20, 20, BLUE_SEEN)]);
    let swapped = |arrival| HostLayer { leaving: Some(HostPicture { handle: 2, stamp: 1 }), arrival, tint: Some(RED), ..pictured(whole) };
    shows(vec![swapped(0.)], &[(20, 20, WHITE_SEEN)]);
    shows(vec![swapped(0.5)], &[(20, 20, [128, 128, 255])]);
    shows(vec![swapped(1.)], &[(20, 20, RED_SEEN)]);
}

#[test]
fn layers_move_with_their_element_and_are_cut_by_its_corners() {
    let bytes = compiled();
    let mut page = opened(&bytes);
    let whole = [0., 0., 20., 20.];
    give(&mut page, vec![filled(whole)]);
    assert_eq!([painted(&mut page, 0.1)(10, 10), painted(&mut page, 0.1)(29, 29)], [RED_SEEN; 2]);
    page.step(&[Event::Set(SlotId(0), Input::Double(0.))], &[], surface(0.2), &mut Room).unwrap();
    let pixel = painted(&mut page, 0.3);
    assert_eq!([pixel(1, 11), pixel(25, 20)], [RED_SEEN, BLUE_SEEN]);
    page.step(&[Event::Set(SlotId(1), Input::Bool(true))], &[], surface(0.4), &mut Room).unwrap();
    let pixel = painted(&mut page, 0.5);
    assert_eq!([pixel(0, 10), pixel(10, 20), pixel(19, 29)], [BLUE_SEEN, RED_SEEN, BLUE_SEEN]);
    give(&mut page, vec![pictured(whole)]);
    assert_eq!(painted(&mut page, 0.6)(10, 20), GREEN_SEEN);
}
