#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
        wheel::Phase,
    },
    display::Step,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

const PAGES: &str = include_str!("fixtures/token-wheel.txt");
const PLAIN: usize = 0;
const BUSY: usize = 1;
const DISABLED: usize = 2;
const ROW: usize = 3;
const COVERS: std::ops::Range<usize> = 4..12;
const LIST: usize = 12;
const BESIDE: usize = 13;
const QUERY: u32 = 1;
const LOG: usize = 2;
const OVERFLOW: f64 = 52.;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn line_size(&mut self, text: &str, _: f32, _: f32, room: Option<f64>) -> Option<Size> {
        let width = text.chars().filter(|&c| c != '\u{200b}').count() as f64 * 8.;
        Some(Size { width: width.min(room.unwrap_or(f64::MAX)), height: 16. })
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Window {
    page: Page<'static>,
    surface: Surface,
}

impl Window {
    fn open(page: usize) -> Self {
        let hex = PAGES.lines().nth(page).unwrap();
        let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let viewport = Size { width: 300., height: 200. };
        let surface = Surface { viewport, now: 5., ..Surface::default() };
        let mut page = Page::open_owned(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        Self { page, surface }
    }

    fn send(&mut self, event: Touch<'_>) {
        let input = TimedInput { time: self.surface.now, event };
        self.page.step_inputs(&[], &[input], self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
    }

    fn roll(&mut self, y: f64, [dx, dy]: [f64; 2], phase: Phase, momentum: Phase) {
        let point = Point { x: 100., y };
        self.send(Touch::Wheel { point, dx, dy, phase, momentum, precise: true, modifiers: 0, inverted: false });
    }

    fn wheel(&mut self, dy: f64) {
        let y = self.middle();
        self.roll(y, [0., dy], Phase::Changed, Phase::None);
    }

    fn hover(&mut self, x: f64, y: f64) {
        self.send(Touch::Hover { point: Point { x, y }, leave_local: None, content_changed: false });
    }

    fn find(&self, kind: Kind) -> (u32, u32) {
        let snap = self.page.snapshot().unwrap();
        (0..snap.session.instances().len() as u32)
            .find_map(|i| snap.layout.element(i as usize).filter(|&e| snap.layout.layout.tree.n(e).kind == kind).map(|e| (i, e)))
            .unwrap()
    }

    fn middle(&self) -> f64 {
        let (_, field) = self.find(Kind::TokenField);
        let tree = &self.page.snapshot().unwrap().layout.layout.tree;
        let mut y = tree.n(field).frame.height / 2.;
        let mut at = field;
        while at != u32::MAX {
            y += tree.n(at).frame.y;
            at = tree.n(at).parent;
        }
        y
    }

    fn offset(&self, kind: Kind) -> f64 {
        let (_, e) = self.find(kind);
        self.page.snapshot().unwrap().layout.layout.tree.offset(e).y
    }

    fn tokens(&self) -> f64 {
        self.offset(Kind::TokenField)
    }

    fn log(&self) -> String {
        let session = self.page.snapshot().unwrap().session;
        session.values().text(session.state()[LOG]).unwrap()
    }

    fn write(&mut self, text: &str) {
        self.page.step(&[Event::Set(SlotId(QUERY), Input::Text(text))], &[], self.surface, &mut Host).unwrap();
        let mut edit = TextEdit::new(text, 0, false);
        edit.select(text.len(), text.len());
        let (field, _) = self.find(Kind::TokenField);
        let identity = self.page.snapshot().unwrap().session.instances()[field as usize].identity;
        self.send(Touch::Field(FieldUpdate { identity, edit: &edit, key_window: true }));
    }

    fn bars(&self) -> Vec<[f64; 4]> {
        let snap = self.page.snapshot().unwrap();
        let commands = snap.display.drawing().map_or(&[][..], |scene| &scene.commands);
        let bars = commands.iter().filter_map(|command| match command.step {
            Step::Fill { shell, .. } if shell.radii == [shell.frame.width / 2.; 4] && shell.frame.width <= 8. => {
                let frame = shell.frame;
                Some([frame.x, frame.y, frame.width, frame.height])
            }
            _ => None,
        });
        bars.collect()
    }
}

#[test]
fn the_wheel_scrolls_an_overflowing_field_to_its_ends() {
    let mut window = Window::open(PLAIN);
    window.wheel(-10.);
    assert_eq!(window.tokens(), 10.);
    window.wheel(-400.);
    assert_eq!(window.tokens(), OVERFLOW);
    window.wheel(30.);
    assert_eq!(window.tokens(), OVERFLOW - 30.);
    window.wheel(400.);
    assert_eq!(window.tokens(), 0.);
}

#[test]
fn a_busy_or_disabled_field_does_not_scroll() {
    for page in [BUSY, DISABLED] {
        let mut window = Window::open(page);
        window.wheel(-30.);
        assert_eq!(window.tokens(), 0., "{page}");
    }
}

#[test]
fn the_wheel_reaches_the_field_unless_a_view_above_takes_it() {
    let scrolls = [true, false, false, true, false, true, true, true];
    for (page, scrolls) in COVERS.zip(scrolls) {
        let mut window = Window::open(page);
        window.wheel(-10.);
        assert_eq!(window.tokens(), if scrolls { 10. } else { 0. }, "{page}");
        assert_eq!(window.log(), if page == COVERS.start + 2 { "wheel" } else { "" }, "{page}");
    }
}

#[test]
fn a_sideways_or_broken_wheel_leaves_the_tokens_in_place() {
    let mut window = Window::open(ROW);
    let y = window.middle();
    window.wheel(-10.);
    for delta in [[0., f64::NAN], [-40., -1.]] {
        window.roll(y, delta, Phase::Changed, Phase::None);
    }
    assert_eq!(window.tokens(), 10.);
    let (_, row) = window.find(Kind::HScroll);
    assert!(window.page.snapshot().unwrap().layout.layout.tree.offset(row).x > 0.);
}

#[test]
fn a_glide_ends_with_the_field_and_the_list_around_it_stays() {
    let mut window = Window::open(LIST);
    let y = window.middle();
    window.roll(y, [0., -10.], Phase::Began, Phase::None);
    window.roll(y, [0., 0.], Phase::Ended, Phase::None);
    window.roll(y, [0., -20.], Phase::None, Phase::Began);
    assert_eq!(window.tokens(), 30.);
    for _ in 0..2 {
        window.roll(y, [0., -40.], Phase::None, Phase::Changed);
        assert_eq!(window.tokens(), OVERFLOW);
    }
    window.roll(y, [0., 0.], Phase::None, Phase::Ended);
    window.roll(y, [0., -40.], Phase::Began, Phase::None);
    assert_eq!(window.offset(Kind::Scroll), 0.);
}

#[test]
fn a_gesture_stays_with_the_view_it_began_over() {
    let mut window = Window::open(BESIDE);
    let field = window.middle();
    let view = field + 97.;
    let mut gesture = |points: &[f64]| {
        for (at, &y) in points.iter().enumerate() {
            window.roll(y, [0., -10.], if at == 0 { Phase::Began } else { Phase::Changed }, Phase::None);
        }
        window.roll(points[0], [0., 0.], Phase::Ended, Phase::None);
        (window.tokens(), window.log())
    };
    assert_eq!(gesture(&[field, view, field]), (20., String::new()));
    assert_eq!(gesture(&[view, field]), (20., "wheel".into()));
}

#[test]
fn the_text_is_shown_again_when_it_is_typed_and_not_when_the_wheel_moves_on() {
    let mut window = Window::open(PLAIN);
    let (field, _) = window.find(Kind::TokenField);
    window.send(Touch::Focus(Some(field)));
    assert_eq!(window.tokens(), 0.);
    window.send(Touch::Focus(None));
    let point = Point { x: 2., y: window.middle() };
    window.send(Touch::ClickPress { point, clicks: 1 });
    window.send(Touch::Focus(Some(field)));
    window.send(Touch::Release { point, window_local: None, cancelled: false });
    assert_eq!(window.tokens(), OVERFLOW);
    window.wheel(30.);
    window.page.step(&[], &[], window.surface, &mut Host).unwrap();
    assert_eq!(window.tokens(), OVERFLOW - 30.);
    window.write("a");
    assert_eq!(window.tokens(), OVERFLOW);
}

#[test]
fn the_bar_of_the_field_grows_under_the_pointer_and_can_be_dragged() {
    let mut window = Window::open(PLAIN);
    let middle = window.middle();
    assert_eq!(window.bars(), [[0.; 4]; 0]);
    window.wheel(-10.);
    let [[x, _, width, _]] = window.bars()[..] else { panic!("{:?}", window.bars()) };
    assert_eq!((x + width, width), (298., 6.));
    window.hover(295., middle);
    let [[x, y, width, height]] = window.bars()[..] else { panic!("{:?}", window.bars()) };
    assert_eq!((x + width, width), (298., 8.));
    let (x, y) = (x + width / 2., y + height / 2.);
    window.send(Touch::ClickPress { point: Point { x, y }, clicks: 1 });
    window.send(Touch::MovePress { point: Point { x, y: 199. }, threshold: 3. });
    window.hover(x, 199.);
    assert_eq!(window.tokens(), OVERFLOW);
    window.send(Touch::Release { point: Point { x, y: 199. }, window_local: None, cancelled: false });
    let (field, _) = window.find(Kind::TokenField);
    let layout = window.page.snapshot().unwrap().layout;
    assert!(layout.active_field(field).is_none() && layout.chosen_token(field).is_none());
}

#[test]
fn a_disabled_field_has_no_bar() {
    let mut window = Window::open(DISABLED);
    let middle = window.middle();
    window.hover(295., middle);
    assert_eq!(window.bars(), [[0.; 4]; 0]);
}
