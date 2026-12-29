#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{Point, batch::{Change, Input as Touch, TimedInput}},
    display::{Effect, Step},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}, tree::Kind},
    model::Trust,
    page::{Page, Scroll, Snapshot, Surface},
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

type Shown = (Vec<[f64; 6]>, Vec<f64>);

fn shown(page: &Page<'_>) -> Shown {
    let view: Snapshot<'_, '_> = page.snapshot().unwrap();
    let commands = &view.display.drawing().unwrap().commands;
    let effects = || commands.iter().filter_map(|command| match command.step {
        Step::Group { effect, .. } => Some(effect),
        _ => None,
    });
    let near = |n: f64| (n * 1e9).round() / 1e9 + 0.;
    let turns = effects().filter_map(|effect| match effect {
        Effect::Transform(t) => Some([t.a, t.b, t.c, t.d, t.tx, t.ty].map(near)),
        _ => None,
    });
    let fades = effects().filter_map(|effect| match effect {
        Effect::Opacity(opacity) => Some(near(opacity)),
        _ => None,
    });
    (turns.collect(), fades.collect())
}

fn opened(data: &[u8], surface: Surface) -> Page<'_> {
    Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Host).unwrap()
}

fn data() -> Vec<u8> {
    code(include_str!("fixtures/scroll-path.txt").trim())
}

fn code(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn surface(right_to_left: bool) -> Surface {
    Surface { viewport: Size { width: 200., height: 1200. }, right_to_left, ..Surface::default() }
}

fn scroll(page: &mut Page<'_>, distance: f64, surface: Surface) {
    let view = page.snapshot().unwrap();
    let scrolls = view.session.instances().iter().position(|i| i.kind == Kind::Scroll as u8);
    let moved = Scroll { instance: scrolls.unwrap() as u32, distance };
    page.step(&[], &[moved], surface, &mut Host).unwrap();
}

fn is_tapped(page: &mut Page<'_>, x: f64, y: f64, surface: Surface) -> bool {
    let point = Point { x, y };
    let events = [Touch::ClickPress { point, clicks: 1 }, Touch::Release { point, window_local: None, cancelled: false }];
    let inputs = events.map(|event| TimedInput { time: 1., event });
    let (_, changes) = page.step_inputs(&[], &inputs, surface, &mut Host, |_, _, _| unreachable!()).unwrap();
    changes.iter().any(|change| matches!(change, Change::Activate { .. }))
}

#[test]
fn an_element_stands_where_its_path_puts_it_at_every_scroll() {
    let (data, surface) = (data(), surface(false));
    let mut page = opened(&data, surface);
    let rest = (vec![[1., 0., 0., 1., 10., 100.], [1., 0., 0., 1., 0., 900.], [0., 1., -1., 0., 60., 0.]], vec![0.]);
    assert_eq!((shown(&page).0, vec![0.]), rest);
    scroll(&mut page, 100., surface);
    let half = vec![[0.75, 0., 0., 0.75, 30., 50.], [1., 0., 0., 1., 0., 470.], [0., 0.75, -0.75, 0., 70., 0.]];
    assert_eq!(shown(&page), (half, vec![0.75]));
    scroll(&mut page, 700., surface);
    let end = vec![[0.5, 0., 0., 0.5, 50., 0.], [1., 0., 0., 1., 0., 40.], [0., 0.5, -0.5, 0., 80., 0.]];
    assert_eq!(shown(&page), (end, vec![0.5]));
    scroll(&mut page, -800., surface);
    assert_eq!((shown(&page).0, vec![0.]), rest);
}

#[test]
fn a_path_is_mirrored_from_right_to_left() {
    let (data, surface) = (data(), surface(true));
    let mut page = opened(&data, surface);
    scroll(&mut page, 100., surface);
    assert_eq!(shown(&page).0[0], [0.75, 0., 0., 0.75, 20., 50.]);
}

#[test]
fn an_element_is_tapped_where_its_path_shows_it() {
    let (data, surface) = (data(), surface(false));
    let mut page = opened(&data, surface);
    assert!(!is_tapped(&mut page, 59., 64., surface));
    scroll(&mut page, 100., surface);
    assert!(!is_tapped(&mut page, 11., 101., surface));
    assert!(!is_tapped(&mut page, 61., 66., surface));
    assert!(is_tapped(&mut page, 59., 64., surface));
}

#[test]
fn an_element_follows_the_list_of_another_page() {
    let (data, surface) = (data(), surface(false));
    let own = |distance: f64| {
        let mut page = opened(&data, surface);
        scroll(&mut page, distance, surface);
        shown(&page)
    };
    let follow = |page: &mut Page<'_>, offset| {
        page.follow_other_page(offset).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        shown(page)
    };
    let mut page = opened(&data, surface);
    for offset in [100., 700., 0., 60.] {
        assert_eq!(follow(&mut page, Some(Some(offset))), own(offset));
        scroll(&mut page, 30., surface);
        assert_eq!(shown(&page), own(offset));
    }
    assert_eq!(follow(&mut page, Some(None)).0[0], [1., 0., 0., 1., 10., 100.]);
    assert_eq!(follow(&mut page, None), own(120.));
    assert!(page.follow_other_page(Some(Some(f64::NAN))).is_err());
    for (offset, [x, y], is_hit) in [(0., [11., 101.], true), (0., [59., 64.], false), (100., [11., 101.], false), (100., [59., 64.], true)] {
        let mut page = opened(&data, surface);
        follow(&mut page, Some(Some(offset)));
        assert_eq!(is_tapped(&mut page, x, y, surface), is_hit);
    }
}

const KEEPS_PIN_GROUP_AT_REST: bool = cfg!(target_vendor = "apple");

fn pinned(draws_pins: bool) -> Page<'static> {
    let data = code(include_str!("fixtures/row-pin.txt").trim());
    let plain = (loom_runtime::display::HostWallpaper::Plain, 0);
    *Page::prepare_hosted(&data, Trust::App, &[], None, &[], Default::default(), surface(false), None, Vec::new(), plain, false, draws_pins, false, loom_runtime::page::LoopPause::FollowWindow, &mut Host).unwrap()
}

#[test]
fn a_pinned_view_is_drawn_at_its_new_place_in_the_same_moment() {
    let (mut page, surface) = (pinned(true), surface(false));
    let pin = page.snapshot().unwrap().session.instances()[1].identity;
    let still = shown(&page).0;
    assert_eq!(still, vec![[1., 0., 0., 1., 0., 0.]; usize::from(KEEPS_PIN_GROUP_AT_REST)]);
    for down in [40., 12.5, 0., -30.] {
        page.position_pins([(pin, down)].into()).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        assert_eq!(shown(&page).0, [[1., 0., 0., 1., 0., down]]);
    }
    page.position_pins([].into()).unwrap();
    page.step(&[], &[], surface, &mut Host).unwrap();
    assert_eq!(shown(&page).0, still);
}

#[test]
fn a_host_that_moves_its_pinned_views_itself_gets_no_other_picture() {
    let (mut page, surface) = (pinned(false), surface(false));
    let pin = page.snapshot().unwrap().session.instances()[1].identity;
    let state = |page: &Page<'_>| {
        let view = page.snapshot().unwrap();
        (view.display.drawing().unwrap().commands.clone(), view.revision)
    };
    let still = state(&page);
    let mut drawn = state(&pinned(true)).0;
    if KEEPS_PIN_GROUP_AT_REST {
        let own = drawn.remove(0).step;
        assert!(matches!(own, Step::Group { effect: Effect::Transform(t), .. } if [t.a, t.b, t.c, t.d, t.tx, t.ty] == [1., 0., 0., 1., 0., 0.]), "{own:?}");
    }
    assert_eq!(still.0, drawn);
    for down in [40., -30.] {
        page.position_pins([(pin, down)].into()).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        assert_eq!(state(&page), still);
    }
}

fn wheel(page: &mut Page<'_>, time: f64, dy: f64, surface: Surface) {
    use loom_runtime::controls::{actions::Tap, wheel::Phase};
    let event = Touch::Wheel { point: Point { x: 100., y: 500. }, dx: 0., dy, phase: Phase::None, momentum: Phase::None, precise: true, modifiers: 0, inverted: false };
    page.step_inputs(&[], &[TimedInput { time, event }], surface, &mut Host, |_, _, _| Tap::default()).unwrap();
}

#[test]
fn an_element_is_tapped_where_its_path_shows_it_after_the_wheel_moves_the_list() {
    let (data, surface) = (data(), surface(false));
    let mut page = opened(&data, surface);
    wheel(&mut page, 1., -100., surface);
    assert!(!is_tapped(&mut page, 11., 101., surface));
    assert!(!is_tapped(&mut page, 61., 66., surface));
    assert!(is_tapped(&mut page, 59., 64., surface));
}
