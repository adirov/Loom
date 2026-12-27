#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Allowed, Role, Tokens, allowed, tokens},
    controls::{
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input},
};

const INPUT: &str = include_str!("fixtures/token-input.txt");
const ACCESS: &str = include_str!("fixtures/token-access.txt");
const LOG: usize = 2;
const OFF: usize = 3;
const BUSY: usize = 4;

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

fn surface() -> Surface {
    Surface { viewport: Size { width: 300., height: 160. }, accessibility: true, ..Surface::default() }
}

fn open(hex: &str) -> Page<'static> {
    let hex = hex.trim_end();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    Page::open_owned(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap()
}

fn set(page: &mut Page<'_>, slot: usize, on: bool) {
    page.step(&[Event::Set(SlotId(slot as u32), Input::Bool(on))], &[], surface(), &mut Host).unwrap();
}

fn told(page: &Page<'_>, row: usize) -> Tokens {
    let view = page.snapshot().unwrap();
    tokens(view.session, view.layout, &view.access[row]).unwrap()
}

fn shown(page: &Page<'_>, row: usize) -> Vec<(String, bool)> {
    told(page, row).items.into_iter().map(|token| (token.title, token.is_selected)).collect()
}

fn chosen(page: &Page<'_>, row: usize) -> Vec<String> {
    shown(page, row).into_iter().filter(|token| token.1).map(|token| token.0).collect()
}

fn act(page: &mut Page<'_>, row: u32, action: AccessAction) -> bool {
    let revision = page.snapshot().unwrap().revision;
    page.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap()
}

fn send(page: &mut Page<'_>, event: Touch<'_>) {
    page.step_inputs(&[], &[TimedInput { time: 0., event }], surface(), &mut Host, |_, _, _| Tap::default()).unwrap();
}

fn log(page: &Page<'_>) -> String {
    let session = page.snapshot().unwrap().session;
    session.values().text(session.state()[LOG]).unwrap().trim().to_owned()
}

fn focused(page: &Page<'_>) -> Vec<String> {
    let rows = page.snapshot().unwrap().access.iter();
    rows.filter(|row| row.focused).map(|row| row.label.clone()).collect()
}

fn chip(x: f64) -> Frame {
    Frame { x, y: 4., width: 50., height: 22. }
}

#[test]
fn tokens_are_told_before_the_field_they_stand_in() {
    let mut page = open(ACCESS);
    let view = page.snapshot().unwrap();
    let rows: Vec<_> = view.access.iter().map(|n| (n.role, n.label.as_str(), n.help.as_str(), n.has_actions())).collect();
    assert_eq!(rows, [
        (Role::Tokens, "", "", false),
        (Role::TextField, "People", "Who gets it", true),
        (Role::Tokens, "", "", false),
        (Role::TextField, "Own", "", true),
        (Role::StaticText, "", "", true),
        (Role::TextField, "Empty", "", true),
    ]);
    assert_eq!(view.access[0].instance, view.access[1].instance);
    assert_eq!(allowed(view.session, &view.access[0]).unwrap(), Allowed::REVEAL);
    assert_eq!(shown(&page, 0), [("Ann Lee".to_owned(), false), ("Bob".to_owned(), false)]);
    assert_eq!(told(&page, 1), Tokens::default());
    assert!(page.spoken_nodes(&Host).unwrap().iter().all(|node| node.role != Role::Tokens));
}

#[test]
fn a_pressed_token_is_chosen_and_its_field_takes_the_keys() {
    let mut page = open(INPUT);
    assert_eq!(told(&page, 0).allowed.0, Allowed::PRESS.0 | Allowed::REVEAL.0);
    assert!(act(&mut page, 0, AccessAction::Token(1)));
    assert_eq!(chosen(&page, 0), ["P2"]);
    assert_eq!(focused(&page), ["Find"]);
    send(&mut page, Touch::Key("backspace"));
    assert_eq!(log(&page), "2");
    assert_eq!(shown(&page, 0).len(), 2);
    assert!(!act(&mut page, 0, AccessAction::Token(2)));
    assert!(act(&mut page, 0, AccessAction::Token(1)));
    assert_eq!(chosen(&page, 0), ["P3"]);
    assert!(act(&mut page, 2, AccessAction::Token(0)));
    assert_eq!((chosen(&page, 0), chosen(&page, 2)), (vec![], vec!["P1".to_owned()]));
    assert_eq!(focused(&page), ["Quiet"]);
    assert!(!act(&mut page, 1, AccessAction::Token(0)));
    assert!(!act(&mut page, 0, AccessAction::Press));
}

#[test]
fn a_pressed_token_stays_chosen_while_the_caret_stands_before_the_text() {
    let mut page = open(INPUT);
    page.step(&[Event::Set(SlotId(1), Input::Text("abc"))], &[], surface(), &mut Host).unwrap();
    assert!(act(&mut page, 0, AccessAction::Token(1)));
    let view = page.snapshot().unwrap();
    let identity = view.session.instances()[view.access[0].instance as usize].identity;
    let mut edit = TextEdit::new("abc", 0, false);
    for (caret, kept) in [(0, vec!["P2".to_owned()]), (3, vec![])] {
        edit.select(caret, caret);
        send(&mut page, Touch::Field(FieldUpdate { identity, edit: &edit, key_window: true }));
        assert_eq!(chosen(&page, 0), kept);
    }
}

#[test]
fn a_disabled_or_busy_field_does_not_let_its_tokens_be_pressed() {
    for (slot, left) in [(OFF, Allowed::REVEAL), (BUSY, Allowed::default())] {
        let mut page = open(INPUT);
        set(&mut page, slot, true);
        assert_eq!(told(&page, 0).allowed, left);
        assert!(!page.snapshot().unwrap().access[0].enabled);
        assert!(!act(&mut page, 0, AccessAction::Token(0)));
        assert_eq!(shown(&page, 0).len(), 3);
        assert!(chosen(&page, 0).is_empty() && focused(&page).is_empty());
    }
}

#[test]
fn a_field_with_its_own_answer_to_a_press_gives_it_for_its_tokens() {
    let mut page = open(ACCESS);
    assert!(act(&mut page, 2, AccessAction::Token(1)));
    assert_eq!(log(&page), "press");
    assert!(chosen(&page, 2).is_empty() && focused(&page).is_empty());
    assert!(act(&mut page, 0, AccessAction::Token(1)));
    assert_eq!(shown(&page, 0), [("Ann Lee".to_owned(), false), ("Bob".to_owned(), true)]);
    assert!(page.snapshot().unwrap().access.iter().any(|row| (row.role, row.label.as_str()) == (Role::StaticText, "named")));
}

#[test]
fn tokens_and_the_text_are_told_where_they_are_seen() {
    let mut page = open(INPUT);
    let places = page.token_frames(0, &mut Host).unwrap().unwrap();
    assert_eq!(places.tokens, [5., 60., 115.].map(chip));
    assert_eq!(places.input, Frame { x: 175., y: 4., width: 120., height: 22. });
    assert_eq!(page.token_frames(1, &mut Host).unwrap(), None);
    let low = |page: &mut Page<'_>| page.token_frames(4, &mut Host).unwrap().unwrap();
    let places = low(&mut page);
    assert_eq!(places.tokens, [chip(5.), Frame::default(), Frame::default()]);
    assert_eq!(places.input, Frame::default());
    assert!(act(&mut page, 4, AccessAction::Token(2)));
    assert_eq!(low(&mut page).tokens, [Frame::default(), Frame::default(), chip(5.)]);
}
