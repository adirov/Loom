#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{Point, actions::Tap, batch::{Input as Touch, TimedInput}, wheel::Phase},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::Trust,
    page::{Page, Surface},
    session::Event,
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

struct Screen {
    page: Page<'static>,
    surface: Surface,
}

impl Screen {
    fn turning() -> Self {
        let hex = include_str!("fixtures/page-turn.txt").trim();
        let digits = (0..hex.len()).step_by(2);
        let data: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., ..Surface::default() };
        let page = Page::open_bytes(data.leak(), Trust::App, &[], &[], surface, &mut Host).unwrap();
        let mut screen = Self { page, surface };
        screen.send(1., "turn");
        assert!(screen.at(1.1));
        let place = screen.place().unwrap();
        assert!(place > 50. && place < 80., "{place}");
        screen
    }

    fn at(&mut self, time: f64) -> bool {
        self.surface.now = time;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap().moves_on
    }

    fn send(&mut self, time: f64, handler: &str) {
        self.surface.now = time;
        self.page.step(&[Event::Handler(handler, &[])], &[], self.surface, &mut Host).unwrap();
    }

    fn scroll(&mut self, time: f64, dy: f64) {
        self.surface.now = time;
        let (point, phase, momentum) = (Point { x: 50., y: 50. }, Phase::None, Phase::None);
        let event = Touch::Wheel { point, dx: 0., dy, phase, momentum, precise: true, modifiers: 0, inverted: false };
        self.page.step_inputs(&[], &[TimedInput { time, event }], self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
    }

    fn place(&self) -> Option<f64> {
        let shown = self.page.snapshot().unwrap();
        let tree = &shown.layout.layout.tree;
        let views = (0..shown.session.instances().len()).filter_map(|index| shown.layout.element(index));
        let inner = views.filter(|&view| tree.is_pager(view)).nth(1);
        inner.and_then(|view| tree.scroll(view)).map(|scroll| scroll.offset.x)
    }
}

#[test]
fn a_page_turn_goes_on_while_it_is_scrolled_out_of_view() {
    let mut seen = Screen::turning();
    let mut unseen = Screen::turning();
    unseen.scroll(1.1, -300.);
    for time in [1.15, 1.2, 1.3] {
        assert!(seen.at(time) && unseen.at(time));
        assert_eq!(unseen.place(), seen.place());
    }
    unseen.at(2.);
    assert!(!unseen.page.motion_schedule().0);
    assert!(!unseen.at(2.5));
    unseen.scroll(3., 300.);
    unseen.at(3.1);
    assert!(!unseen.page.motion_schedule().0);
    assert_eq!(unseen.place(), Some(100.));
}

#[test]
fn a_hidden_page_turn_is_over_at_once() {
    let mut screen = Screen::turning();
    screen.send(1.12, "hide");
    screen.at(1.14);
    assert!(!screen.at(1.16));
    screen.send(1.18, "hide");
    assert_eq!(screen.place(), Some(100.));
}

#[test]
fn a_page_turn_is_over_at_once_when_the_page_around_it_is_left() {
    let mut screen = Screen::turning();
    screen.send(1.12, "leave");
    screen.at(1.14);
    assert_eq!(screen.place(), Some(100.));
}

#[test]
fn a_removed_page_turn_asks_for_no_more_pictures() {
    let mut screen = Screen::turning();
    screen.send(1.12, "remove");
    assert!(!screen.at(1.14));
    assert_eq!(screen.place(), None);
}
