#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Role, TextLink},
    controls::actions::Tap,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem, TextSpot},
    },
    model::{Frame, SlotId, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input, Session},
};

const INSETS: usize = 0;
const NO_ROOM: usize = 1;
const SCALED: usize = 2;
const NESTED: usize = 3;
const PARTS: usize = 4;
const TOKENS: usize = 5;
const LAZY: usize = 6;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 7., height: 16. },
            reusable: true,
        }
    }

    fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
        Some(label.len() as f64 * 7.)
    }

    fn line_size(&mut self, text: &str, _: f32, _: f32, _: Option<f64>) -> Option<Size> {
        Some(Size { width: text.len() as f64 * 8., height: 16. })
    }

    fn link_frames(&mut self, _: TextSpot, links: &[TextLink], _: &Session<'_>) -> Vec<Option<Frame>> {
        (0..links.len()).map(|at| (at == 0).then_some(Frame { x: 60., y: 92., width: 30., height: 16. })).collect()
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Shown {
    page: Page<'static>,
    surface: Surface,
}

impl Shown {
    fn open(document: usize, right_to_left: bool) -> Self {
        let hex = include_str!("fixtures/row-reveals.txt").lines().nth(document).unwrap();
        let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let viewport = Size { width: 200., height: 200. };
        let surface = Surface { viewport, accessibility: true, right_to_left, ..Surface::default() };
        let page = Page::open_owned(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        Self { page, surface }
    }

    fn row(&self, is_it: impl Fn(Role, &str) -> bool) -> u32 {
        let rows = self.page.snapshot().unwrap().access;
        rows.iter().position(|row| is_it(row.role, &row.label)).unwrap() as u32
    }

    fn named(&self, label: &str) -> u32 {
        self.row(|_, name| name == label)
    }

    fn act(&mut self, row: u32, part: Option<u32>) -> bool {
        let revision = self.page.snapshot().unwrap().revision;
        self.page.accessibility_action(revision, row, AccessAction::Reveal(part), Tap::default(), &mut Host).unwrap()
    }

    fn frame(&mut self, row: u32) -> Frame {
        let view = self.page.snapshot().unwrap();
        let instance = view.access[row as usize].instance;
        let identity = view.session.instances()[instance as usize].identity;
        let size = self.surface.viewport;
        let window = Frame { x: 0., y: 0., width: size.width, height: size.height };
        self.page.spoken_frame(instance, identity, (u32::MAX, 0.), window, false).unwrap().unwrap_or_default()
    }

    fn reveal(&mut self, label: &str) -> Frame {
        let row = self.named(label);
        assert!(self.act(row, None));
        let row = self.named(label);
        self.frame(row)
    }
}

fn end(frame: Frame) -> f64 {
    frame.y + frame.height
}

#[test]
fn a_row_is_shown_inside_the_content_insets() {
    let mut shown = Shown::open(INSETS, false);
    assert_eq!(end(shown.reveal("Row 10")), 150.);
    shown.reveal("Row 9");
    let row = shown.named("Row 10");
    assert_eq!(end(shown.frame(row)), 150.);
    assert_eq!(shown.reveal("Row 3").y, 60.);
    assert_eq!(shown.reveal("Row 15").y, 60.);
    assert_eq!(shown.reveal("Row 0").y, 60.);
    assert_eq!(end(shown.reveal("Row 19")), 150.);
}

#[test]
fn insets_without_room_leave_the_whole_view() {
    assert_eq!(end(Shown::open(NO_ROOM, false).reveal("Row 0")), 200.);
}

#[test]
fn a_scaled_list_moves_by_its_own_points() {
    assert_eq!(end(Shown::open(SCALED, false).reveal("Row 10")), 100.);
}

#[test]
fn every_list_around_a_row_moves() {
    for right_to_left in [false, true] {
        let mut shown = Shown::open(NESTED, right_to_left);
        for label in ["7-8", "0-0", "4-5"] {
            let frame = shown.reveal(label);
            assert!(frame.x >= 0. && frame.x + frame.width <= 200. && frame.y >= 0. && end(frame) <= 200., "{label} {frame:?}");
            assert_eq!((frame.width, frame.height), (90., 30.));
        }
    }
}

#[test]
fn a_disabled_row_is_shown_and_a_busy_one_is_not() {
    let mut shown = Shown::open(NESTED, false);
    let row = shown.named("7-8");
    assert!(!shown.page.snapshot().unwrap().access[row as usize].enabled);
    assert!(shown.act(row, None));
    shown.page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], shown.surface, &mut Host).unwrap();
    let row = shown.named("0-0");
    let before = shown.frame(row);
    assert!(!shown.act(row, None));
    assert_eq!(shown.frame(row), before);
}

#[test]
fn a_link_is_shown_and_not_the_whole_text() {
    let mut shown = Shown::open(PARTS, false);
    let row = shown.named("Read the rules or help");
    assert_eq!(shown.frame(row).y, 130.);
    assert!(shown.act(row, Some(0)));
    assert_eq!(shown.frame(row).y + 92. + 16., 200.);
    assert!(!shown.act(row, Some(2)));
}

#[test]
fn a_segment_moves_its_strip_and_the_list() {
    for right_to_left in [false, true] {
        let mut shown = Shown::open(PARTS, right_to_left);
        let row = shown.named("Tabs");
        for index in [5, 0, 3] {
            assert!(shown.act(row, Some(index)));
            let strip = shown.frame(row);
            let view = shown.page.snapshot().unwrap();
            let told = loom_runtime::access::segments(view.session, view.layout, view.display.drawing(), &view.access[row as usize]).unwrap();
            let slot = told.items[index as usize].frame.unwrap();
            assert!(slot.x >= 0. && slot.x + slot.width <= strip.width, "{index} {slot:?}");
            assert!((strip.y + slot.y + slot.height - 200.).abs() < 0.01, "{strip:?} {slot:?}");
        }
        assert!(!shown.act(row, Some(6)));
    }
}

#[test]
fn a_cell_and_a_time_field_show_their_control() {
    let mut shown = Shown::open(PARTS, false);
    for (role, count) in [(Role::CodeField, 6), (Role::TimePicker, 2)] {
        let row = shown.row(|told, _| told == role);
        assert!(!shown.act(row, Some(count)));
        assert!(shown.act(row, Some(count - 1)));
        assert_eq!(end(shown.frame(row)), 200.);
    }
}

#[test]
fn a_token_and_the_text_are_shown_in_their_field() {
    let mut shown = Shown::open(TOKENS, false);
    let tokens = shown.row(|role, _| role == Role::Tokens);
    let field = shown.named("Find");
    let visible = |shown: &mut Shown| {
        let frames = shown.page.token_frames(tokens, &mut Host).unwrap().unwrap();
        (frames.tokens[0].height, frames.tokens[39].height, frames.input.height)
    };
    assert_eq!(visible(&mut shown), (22., 0., 0.));
    assert!(shown.act(tokens, Some(39)));
    assert_eq!(visible(&mut shown).0, 0.);
    assert_eq!(visible(&mut shown).1, 22.);
    assert_eq!(end(shown.frame(tokens)), 200.);
    assert!(shown.act(tokens, Some(0)));
    assert_eq!(visible(&mut shown), (22., 0., 0.));
    assert!(shown.act(field, None));
    assert_eq!(visible(&mut shown).2, 22.);
    assert!(!shown.act(tokens, Some(40)));
    assert!(!shown.act(tokens, None));
}

#[test]
fn a_row_of_a_long_list_is_shown_while_the_list_still_opens() {
    let mut shown = Shown::open(LAZY, false);
    for _ in 0..6 {
        let rows = shown.page.snapshot().unwrap().access;
        let last = rows.iter().rfind(|row| row.label.starts_with("Row")).unwrap().label.clone();
        assert_eq!(end(shown.reveal(&last)), 200., "{last}");
    }
}
