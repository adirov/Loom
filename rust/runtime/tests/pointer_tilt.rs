#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{Point, batch::{Input as Touch, TimedInput}},
    display::{Effect, Step},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::Trust,
    page::{Page, Snapshot, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn leaning(shown: &Snapshot<'_, '_>) -> Vec<[f64; 3]> {
    let scene = shown.display.drawing().unwrap();
    let turns = scene.commands.iter().filter_map(|command| match command.step {
        Step::Group { effect: effect @ (Effect::Transform(_) | Effect::Project { .. }), .. } => scene.flat_turn(effect),
        _ => None,
    });
    turns.map(|t| [t.tx, t.ty, t.a]).collect()
}

#[test]
fn a_card_follows_the_pointer_and_a_roll_and_rests_without_them() {
    let hex = include_str!("fixtures/pointer-tilt.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    let data: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
    assert!(leaning(&page.snapshot().unwrap()).is_empty());
    let point = |page: &mut Page<'_>, x, y, surface| {
        let event = Touch::Hover { point: Point { x, y }, leave_local: None, content_changed: false };
        let (shown, _) = page
            .step_inputs(&[], &[TimedInput { time: 1., event }], surface, &mut Host, |_, _, _| unreachable!())
            .unwrap();
        assert!(shown.moves_on);
    };
    point(&mut page, 75., 25., surface);
    for _ in 0..200 {
        surface.now += 1. / 60.;
        page.step(&[], &[], surface, &mut Host).unwrap();
    }
    let shown = page.snapshot().unwrap();
    assert!(!shown.moves_on);
    assert_eq!(leaning(&shown)[0], [5., -5., 1.]);
    point(&mut page, 150., 25., surface);
    for _ in 0..200 {
        surface.now += 1. / 60.;
        page.step(&[], &[], surface, &mut Host).unwrap();
    }
    assert!(leaning(&page.snapshot().unwrap()).is_empty());
    let rolled = page.step(&[Event::Handler("roll", &[Input::Double(0.5)])], &[], surface, &mut Host).unwrap();
    let turns = leaning(&rolled);
    assert_eq!(turns.len(), 1);
    assert!((turns[0][2] - 0.5_f64.cos()).abs() < 1e-9);
}

fn light(page: &Page<'_>) -> (bool, [f32; 4]) {
    let shown = page.snapshot().unwrap();
    let shader = &shown.display.drawing().unwrap().shaders[0];
    (shader.moving, shader.arguments[1])
}

#[test]
fn the_light_of_the_pointer_is_a_moving_shader_until_it_rests() {
    let hex = include_str!("fixtures/pointer-light.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    let data: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut surface = Surface { viewport: Size { width: 200., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
    assert_eq!(light(&page), (false, [0., 0., 0., 0.25]));
    let point = |page: &mut Page<'_>, x, y, surface| {
        let event = Touch::Hover { point: Point { x, y }, leave_local: None, content_changed: false };
        page.step_inputs(&[], &[TimedInput { time: 1., event }], surface, &mut Host, |_, _, _| unreachable!()).unwrap();
    };
    let ease = |page: &mut Page<'_>, surface: &mut Surface| {
        let mut shown = vec![];
        for _ in 0..400 {
            surface.now += 1. / 60.;
            let moves_on = page.step(&[], &[], *surface, &mut Host).unwrap().moves_on;
            shown.push((moves_on, light(page)));
            if !moves_on {
                break;
            }
        }
        shown
    };
    for (x, y, goal) in [(150., 25., [0.5, -0.5, 1., 0.25]), (250., 50., [0., 0., 0., 0.25])] {
        point(&mut page, x, y, surface);
        let shown = ease(&mut page, &mut surface);
        assert!((10..300).contains(&shown.len()), "{}", shown.len());
        let (last, rest) = shown.split_last().unwrap();
        assert!(rest.iter().all(|(moves_on, (moving, _))| *moves_on && *moving));
        assert_eq!(last.1, (false, goal));
        assert!(rest.windows(2).any(|pair| pair[0].1.1 != pair[1].1.1));
        assert_eq!(light(&page), (false, goal));
        let again = ease(&mut page, &mut surface);
        assert_eq!(again.len(), 1);
        assert_eq!(light(&page), (false, goal));
    }
}
