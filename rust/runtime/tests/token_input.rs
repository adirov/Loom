#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

const PEOPLE: usize = 0;
const WORDS: usize = 1;
const LOG: usize = 2;
const OFF: usize = 3;
const BUSY: usize = 4;
const KEPT: usize = 5;
const TAPS: usize = 6;

const BODIES: [f64; 3] = [9., 64., 119.];
const CLEARS: [f64; 3] = [40.5, 95.5, 150.5];
const FIRST: f64 = 15.;
const QUIET: f64 = 55.;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 8., height: 16. },
            reusable: true,
        }
    }

    fn line_size(&mut self, text: &str, _: f32, _: f32, room: Option<f64>) -> Option<Size> {
        let width = text.chars().count() as f64 * 8.;
        Some(Size { width: width.min(room.unwrap_or(f64::MAX)), height: 16. })
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Window {
    page: Page<'static>,
    surface: Surface,
    edit: TextEdit,
    chosen: Option<(i64, u32)>,
    changes: Vec<Change>,
}

impl Window {
    fn open() -> Self {
        Self::directed(false)
    }

    fn directed(right_to_left: bool) -> Self {
        let hex = include_str!("fixtures/token-input.txt").trim_end();
        let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let viewport = Size { width: 300., height: 110. };
        let surface = Surface { viewport, right_to_left, ..Surface::default() };
        let page = Page::open_owned(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        Self { page, surface, edit: TextEdit::new("", 0, false), chosen: None, changes: Vec::new() }
    }

    fn fields(&self) -> Vec<u32> {
        let view = self.page.snapshot().unwrap();
        let kind = loom_runtime::layout::tree::Kind::TokenField as u8;
        let instances = view.session.instances().iter().enumerate();
        instances.filter(|(_, node)| node.kind == kind).map(|(at, _)| at as u32).collect()
    }

    fn send(&mut self, events: &[Touch<'_>]) {
        let inputs: Vec<_> = events.iter().map(|&event| TimedInput { time: self.surface.now, event }).collect();
        let (_, changes) = self.page.step_inputs(&[], &inputs, self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
        self.changes = changes.to_vec();
        for change in &self.changes {
            if let Change::ChooseToken { token, .. } = change {
                let caret = if token.is_some() { 0 } else { self.edit.text().encode_utf16().count() };
                self.edit.select(caret, caret);
            }
        }
        self.look();
    }

    fn look(&mut self) {
        let view = self.page.snapshot().unwrap();
        let chosen = self.fields().into_iter().filter_map(|field| view.layout.chosen_token(field));
        let chosen: Vec<_> = chosen.map(|token| (token.id, token.part)).collect();
        assert!(chosen.len() < 2);
        self.chosen = chosen.first().copied();
    }

    fn focus(&mut self, field: usize) {
        let field = self.fields()[field];
        self.send(&[Touch::Focus(Some(field))]);
        self.tell();
    }

    fn focused(&self) -> bool {
        let view = self.page.snapshot().unwrap();
        self.fields().into_iter().any(|field| view.layout.active_field(field).is_some())
    }

    fn tell(&mut self) {
        let edit = self.edit.clone();
        let view = self.page.snapshot().unwrap();
        let focused = self.fields().into_iter().find(|&field| view.layout.active_field(field).is_some()).unwrap();
        let identity = view.session.instances()[focused as usize].identity;
        self.send(&[Touch::Field(FieldUpdate { identity, edit: &edit, key_window: true })]);
    }

    fn write(&mut self, text: &str, caret: usize) {
        self.set(WORDS, Input::Text(text));
        self.edit = TextEdit::new(text, 0, false);
        self.edit.select(caret, caret);
        self.tell();
    }

    fn set(&mut self, slot: usize, value: Input<'_>) {
        self.page.step(&[Event::Set(SlotId(slot as u32), value)], &[], self.surface, &mut Host).unwrap();
        self.look();
    }

    fn people(&mut self, ids: &[i64]) {
        let people: Vec<_> = ids.iter().map(|&id| [("id", Input::Int(id)), ("title", Input::Text("P0"))]).collect();
        let people: Vec<_> = people.iter().map(|person| Input::Record(person)).collect();
        self.set(PEOPLE, Input::List(&people));
    }

    fn key(&mut self, name: &str) -> bool {
        self.send(&[Touch::Key(name)]);
        self.changes.contains(&Change::Consumed)
    }

    fn drag(&mut self, from: [f64; 2], to: [f64; 2]) -> bool {
        let [from, to] = [from, to].map(|[x, y]| Point { x, y });
        self.send(&[Touch::ClickPress { point: from, clicks: 1 }]);
        let taken = self.changes.contains(&Change::Consumed);
        self.send(&[Touch::Release { point: to, window_local: None, cancelled: false }]);
        taken
    }

    fn click(&mut self, x: f64, y: f64) -> bool {
        self.drag([x, y], [x, y])
    }

    fn text(&self, slot: usize) -> String {
        let session = self.page.snapshot().unwrap().session;
        session.values().text(session.state()[slot]).unwrap()
    }

    fn log(&self) -> String {
        self.text(LOG).trim().to_owned()
    }

    fn scroll(&self, field: usize) -> f64 {
        let field = self.fields()[field];
        let layout = self.page.snapshot().unwrap().layout;
        let e = layout.element(field as usize).unwrap();
        layout.layout.tree.scroll(e).map_or(0., |scroll| scroll.offset.y)
    }
}

#[test]
fn a_clicked_token_takes_the_focus_and_backspace() {
    let mut window = Window::open();
    window.set(WORDS, Input::Text("abc"));
    window.edit = TextEdit::new("abc", 0, false);
    assert!(window.click(BODIES[1], FIRST));
    assert!(window.focused());
    assert_eq!(window.chosen, Some((2, 1)));
    window.tell();
    assert_eq!(window.chosen, Some((2, 1)));
    assert!(window.key("backspace"));
    assert_eq!((window.log().as_str(), window.chosen), ("2", Some((3, 1))));
    assert!(window.key("backspace"));
    assert_eq!((window.log().as_str(), window.chosen), ("2 3", None));
    assert_eq!(window.edit.caret(), 3);
    assert!(!window.key("backspace"));
    assert_eq!((window.log().as_str(), window.text(WORDS).as_str()), ("2 3", "abc"));
}

#[test]
fn the_cross_removes_its_token_when_it_is_pressed_and_released_on_it() {
    let mut window = Window::open();
    assert!(window.drag([CLEARS[1], FIRST], [CLEARS[0], FIRST]));
    assert!(window.drag([CLEARS[1], FIRST], [250., 105.]));
    assert_eq!(window.log(), "");
    assert!(!window.focused());
    assert!(window.click(CLEARS[1], FIRST));
    assert_eq!(window.log(), "2");
    assert!(!window.focused());
    assert!(window.drag([CLEARS[0], FIRST], [BODIES[0], FIRST]));
    assert_eq!((window.log().as_str(), window.chosen), ("2", Some((1, 1))));
    for x in [CLEARS[1] - 6.4, CLEARS[1] + 6.4] {
        window.click(x, FIRST);
    }
    assert_eq!(window.log(), "2 3");
}

#[test]
fn a_press_does_not_remove_a_token_that_replaced_the_pressed_one() {
    for (between, log) in [(&[][..], ""), (&[1, 2], "1")] {
        let mut window = Window::open();
        let point = Point { x: CLEARS[0], y: FIRST };
        window.send(&[Touch::ClickPress { point, clicks: 1 }]);
        window.people(between);
        window.people(&[1]);
        window.send(&[Touch::Release { point, window_local: None, cancelled: false }]);
        assert_eq!(window.log(), log);
    }
}

#[test]
fn escape_releases_the_chosen_token_before_the_next_frame() {
    for leave in [Touch::Key("escape"), Touch::Focus(None)] {
        let mut window = Window::open();
        window.click(BODIES[0], FIRST);
        assert_eq!(window.chosen, Some((1, 1)));
        assert!(window.focused());
        window.send(&[leave]);
        assert!(!window.focused());
        assert_eq!(window.chosen, None);
        assert_eq!(window.log(), "");
    }
}

#[test]
fn returning_to_the_text_or_moving_in_it_leaves_the_token() {
    let mut window = Window::open();
    window.click(BODIES[0], FIRST);
    assert_eq!(window.chosen, Some((1, 1)));
    assert!(!window.click(250., FIRST));
    assert_eq!(window.chosen, None);
    window.click(BODIES[0], FIRST);
    window.write("b", 1);
    assert_eq!(window.chosen, None);
    window.write("", 0);
    assert!(window.key("backspace"));
    assert_eq!((window.log().as_str(), window.chosen), ("", Some((3, 1))));
}

#[test]
fn arrows_move_through_the_tokens_and_back_to_the_text() {
    let mut window = Window::open();
    window.focus(0);
    window.write("abc", 1);
    assert!(!window.key("left") && !window.key("backspace"));
    window.write("abc", 0);
    let mut seen = Vec::new();
    for key in ["left", "left", "left", "left", "right", "right"] {
        assert!(window.key(key));
        seen.push(window.chosen.unwrap().0);
    }
    assert_eq!(seen, [3, 2, 1, 1, 2, 3]);
    assert!(window.key("right"));
    assert_eq!((window.chosen, window.edit.caret()), (None, 3));
    window.edit.select(0, 2);
    window.tell();
    assert!(!window.key("backspace") && !window.key("left"));
}

#[test]
fn arrows_follow_the_direction_of_the_field_and_of_the_text() {
    for (mirrored, text, arrow) in [(true, "ab", "right"), (false, "אב", "left")] {
        let mut window = Window::directed(mirrored);
        window.focus(0);
        window.write(text, 0);
        assert!(!window.key(arrow));
        assert_eq!(window.chosen, None);
        assert!(window.key("backspace") && window.key(arrow));
        assert_eq!(window.chosen, Some((2, 1)));
    }
    let mut window = Window::directed(true);
    window.focus(0);
    assert!(window.key("right") && window.key("right"));
    assert_eq!(window.chosen, Some((2, 1)));
    assert!(window.click(300. - BODIES[0], FIRST));
    assert_eq!(window.chosen, Some((1, 1)));
    assert!(window.click(300. - CLEARS[2], FIRST));
    assert_eq!(window.log(), "3");
}

#[test]
fn keys_of_one_frame_remove_each_token_once() {
    let mut window = Window::open();
    window.focus(0);
    window.send(&[Touch::Key("backspace"); 4]);
    assert_eq!(window.log(), "3 2");
    window.set(KEPT, Input::Bool(true));
    for _ in 0..4 {
        window.send(&[Touch::Key("backspace")]);
    }
    assert_eq!(window.log(), "3 2 1 1");
    window.people(&[]);
    assert!(window.key("backspace"));
    assert_eq!(window.log(), "3 2 1 1 0");
}

#[test]
fn return_stays_in_the_field() {
    let mut window = Window::open();
    window.focus(0);
    assert!(window.key("return") && window.key("enter"));
    assert_eq!(window.text(TAPS), "0");
}

#[test]
fn composed_text_keeps_its_keys() {
    let mut window = Window::open();
    window.focus(0);
    window.edit.mark("n", None);
    window.tell();
    assert!(!window.key("left") && !window.key("backspace"));
    assert_eq!(window.chosen, None);
}

#[test]
fn a_disabled_or_busy_field_keeps_its_tokens() {
    for slot in [OFF, BUSY] {
        let mut window = Window::open();
        window.set(slot, Input::Bool(true));
        window.click(CLEARS[0], FIRST);
        window.click(BODIES[1], FIRST);
        assert_eq!((window.log().as_str(), window.chosen, window.focused()), ("", None, false));
    }
    let mut window = Window::open();
    window.focus(0);
    window.set(BUSY, Input::Bool(true));
    window.key("backspace");
    window.key("backspace");
    assert_eq!((window.log().as_str(), window.chosen), ("", None));
}

#[test]
fn a_field_that_declines_the_focus_still_loses_tokens_through_their_crosses() {
    let mut window = Window::open();
    assert!(window.click(BODIES[1], QUIET));
    assert!(!window.focused());
    assert!(window.click(CLEARS[1], QUIET));
    assert_eq!((window.log().as_str(), window.focused()), ("quiet 2", false));
}

#[test]
fn tokens_with_the_same_id_are_chosen_one_by_one_and_kept_when_the_list_changes() {
    let mut window = Window::open();
    window.people(&[1, 1, 4]);
    window.focus(0);
    let mut seen = Vec::new();
    for _ in 0..3 {
        window.key("left");
        seen.push(window.chosen.unwrap());
    }
    assert_eq!(seen, [(4, 1), (1, 2), (1, 1)]);
    window.key("right");
    window.people(&[1, 1]);
    assert_eq!(window.chosen, Some((1, 2)));
    window.people(&[1]);
    assert_eq!(window.chosen, None);
    window.people(&[1, 1]);
    assert_eq!(window.chosen, None);
}

#[test]
fn the_chosen_token_is_scrolled_into_sight() {
    let mut window = Window::open();
    window.focus(2);
    assert_eq!(window.scroll(2), 0.);
    let mut offsets = Vec::new();
    for key in ["left", "left", "left", "right", "right", "right"] {
        assert!(window.key(key));
        offsets.push(window.scroll(2));
    }
    assert_eq!(offsets, [52., 26., 0., 26., 52., 78.]);
}
