#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    binary::DecodeProfile,
    controls::{
        actions::Tap,
        batch::{Input as Touch, TimedInput},
    },
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

const PEOPLE: usize = 0;
const QUERY: usize = 1;
const LOG: usize = 2;
const ON_CHANGE: u16 = 36;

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
    Surface { viewport: Size { width: 300., height: 110. }, ..Surface::default() }
}

fn open(at: usize) -> Page<'static> {
    let hex = include_str!("fixtures/token-typing.txt").lines().nth(at).unwrap();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    Page::open_owned(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap()
}

fn step(page: &mut Page<'_>, events: &[Event<'_>]) {
    page.step(events, &[], surface(), &mut Host).unwrap();
}

fn field(page: &Page<'_>) -> u32 {
    let instances = page.snapshot().unwrap().session.instances();
    instances.iter().position(|node| node.kind == Kind::TokenField as u8).unwrap() as u32
}

fn write(page: &mut Page<'_>, text: &str) {
    let changed = Event::ActivateWith { instance: field(page), property: ON_CHANGE, arguments: &[Input::Text(text)] };
    step(page, &[Event::Set(SlotId(QUERY as u32), Input::Text(text)), changed]);
}

fn send(page: &mut Page<'_>, name: &str, arguments: &[Input<'_>]) {
    step(page, &[Event::Handler(name, arguments)]);
}

fn touch(page: &mut Page<'_>, event: Touch<'_>) {
    page.step_inputs(&[], &[TimedInput { time: 0., event }], surface(), &mut Host, |_, _, _| Tap::default()).unwrap();
}

fn text(page: &Page<'_>, slot: usize) -> String {
    let session = page.snapshot().unwrap().session;
    session.values().text(session.state()[slot]).unwrap()
}

fn told(page: &Page<'_>) -> (usize, String) {
    let session = page.snapshot().unwrap().session;
    let loom_runtime::model::Value::List(people) = session.state()[PEOPLE] else { unreachable!() };
    (people.count as usize, text(page, QUERY))
}

fn state(count: usize, query: &str) -> (usize, String) {
    (count, query.to_owned())
}

fn scroll(page: &Page<'_>) -> f64 {
    let layout = page.snapshot().unwrap().layout;
    let e = layout.element(field(page) as usize).unwrap();
    layout.layout.tree.scroll(e).map_or(0., |scroll| scroll.offset.y)
}

#[test]
fn the_typed_text_goes_when_the_page_answers_it_with_a_token() {
    let mut page = open(0);
    write(&mut page, "ev");
    assert_eq!(told(&page), state(0, "ev"));
    write(&mut page, "eve,");
    assert_eq!(told(&page), state(1, ""));
}

#[test]
fn a_text_the_page_rewrote_with_the_token_stays() {
    let mut page = open(0);
    write(&mut page, "ann,bo");
    assert_eq!(told(&page), state(1, "bo"));
    write(&mut page, "eve,");
    assert_eq!(told(&page), state(2, ""));
}

#[test]
fn an_earlier_rewrite_does_not_keep_the_text_of_a_later_token() {
    let mut page = open(0);
    write(&mut page, "a");
    assert_eq!(told(&page), state(0, "A"));
    write(&mut page, "A,");
    assert_eq!(told(&page), state(1, ""));
    write(&mut page, "abc");
    assert_eq!(told(&page), state(1, "ab"));
    let people = [[("id", Input::Int(9)), ("title", Input::Text("Ann"))]];
    step(&mut page, &[Event::Set(SlotId(PEOPLE as u32), Input::List(&[Input::Record(&people[0])]))]);
    assert_eq!(told(&page), state(1, ""));
}

#[test]
fn a_text_set_by_a_view_that_appears_with_the_token_stays() {
    let mut page = open(1);
    send(&mut page, "add", &[]);
    assert_eq!(told(&page), state(1, "next"));
}

#[test]
fn a_token_added_to_a_hidden_alternative_keeps_the_text() {
    let mut page = open(2);
    send(&mut page, "add", &[Input::Int(2)]);
    assert_eq!(told(&page), state(2, "bo"));
}

#[test]
fn the_field_hears_that_its_text_went_and_shows_its_end() {
    let mut page = open(3);
    let first = field(&page);
    touch(&mut page, Touch::Focus(Some(first)));
    touch(&mut page, Touch::Key("left"));
    let chosen = |page: &Page<'_>| page.snapshot().unwrap().layout.chosen_token(first);
    assert_eq!(chosen(&page).map(|token| token.id), None);
    send(&mut page, "drop", &[]);
    assert_eq!((told(&page), text(&page, LOG)), (state(1, "bo"), String::new()));
    send(&mut page, "add", &[Input::Int(3)]);
    assert_eq!((told(&page), text(&page, LOG)), (state(2, ""), "[]".to_owned()));
    assert_eq!(scroll(&page), 52.);
    let active = page.snapshot().unwrap().layout.active_field(first).unwrap();
    assert_eq!(active.edit.text(), "");
    touch(&mut page, Touch::Key("left"));
    assert_eq!(chosen(&page).map(|token| token.id), Some(3));
    send(&mut page, "both", &[Input::Int(4)]);
    assert_eq!((told(&page), text(&page, LOG)), (state(3, "new"), "[]".to_owned()));
    assert_eq!((chosen(&page), scroll(&page)), (None, 78.));
}

#[test]
fn an_unfocused_field_shows_the_end_it_had_and_reports_its_cleared_text_once() {
    let mut page = open(3);
    send(&mut page, "add", &[Input::Int(3)]);
    assert_eq!((told(&page), text(&page, LOG)), (state(3, ""), "[]".to_owned()));
    let at = field(&page) as usize;
    let node = page.snapshot().unwrap().session.instances()[at];
    assert_eq!(scroll(&page), 52.);
    assert_eq!(page.take_cleared_tokens(), [(node.identity, node.node.0)]);
    assert_eq!(page.take_cleared_tokens(), []);
    send(&mut page, "both", &[Input::Int(4)]);
    assert_eq!((told(&page), scroll(&page)), (state(4, "new"), 78.));
    assert_eq!(page.take_cleared_tokens(), []);
}

#[test]
fn post_show_token_phase_populates_token_scroll_content() {
    let hex = include_str!("fixtures/token-typing.txt").lines().nth(3).unwrap();
    let data: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut session = loom_runtime::session::Session::open(
        decode(&data, DecodeProfile::Bundled).unwrap(),
        Trust::App,
    )
    .unwrap();
    let mut layout = PageLayout::default();
    let mut host = Host;
    let viewport = Size { width: 200., height: 400. };
    let field = session
        .instances()
        .iter()
        .position(|node| node.kind == Kind::TokenField as u8)
        .unwrap();

    session.show(&mut layout, &mut host, viewport).unwrap();
    layout.follow_tokens(&mut session, &mut host, viewport, 1).unwrap();
    session.step(&[Event::Handler("add", &[])]).unwrap();
    session.show(&mut layout, &mut host, viewport).unwrap();
    layout.follow_tokens(&mut session, &mut host, viewport, 1).unwrap();

    let content = layout.layout.tree.content(layout.element(field).unwrap());
    assert!(content.height > 0., "token content was not measured: {content:?}");
}
