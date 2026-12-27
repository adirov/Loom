#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, named_actions},
    controls::actions::Tap,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 7., height: 16. },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn surface() -> Surface {
    Surface {
        viewport: Size { width: 320., height: 480. },
        accessibility: true,
        ..Surface::default()
    }
}

fn document() -> Vec<u8> {
    let hex = include_str!("fixtures/named-actions.txt").trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

struct Screen<'a>(Page<'a>);

impl Screen<'_> {
    fn row(&self, label: &str) -> (u64, u32) {
        let view = self.0.snapshot().unwrap();
        let row = view.access.iter().position(|node| node.label == label).unwrap();
        (view.revision, row as u32)
    }

    fn offers(&self, label: &str) -> Vec<(u32, String)> {
        let view = self.0.snapshot().unwrap();
        let node = view.access.iter().find(|node| node.label == label).unwrap();
        let actions = named_actions(view.session, node.instance).unwrap();
        actions.into_iter().map(|action| (action.index, action.name)).collect()
    }

    fn perform(&mut self, (revision, row): (u64, u32), index: u32) -> bool {
        let action = AccessAction::Named(index);
        self.0.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap()
    }

    fn chosen(&self) -> String {
        let session = self.0.snapshot().unwrap().session;
        session.values().text(session.state()[0]).unwrap()
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.0.step(&[Event::Set(SlotId(slot), value)], &[], surface(), &mut Host).unwrap();
    }
}

fn offered(names: &[(u32, &str)]) -> Vec<(u32, String)> {
    names.iter().map(|&(index, name)| (index, name.to_owned())).collect()
}

#[test]
fn names_keep_their_place_and_empty_ones_are_left_out() {
    let data = document();
    for trust in [Trust::Untrusted, Trust::User, Trust::App] {
        let page = Page::open_bytes(&data, trust, &[], &[], surface(), &mut Host).unwrap();
        let mut screen = Screen(page);
        assert_eq!(screen.offers("card"), offered(&[(1, "Ann")]));
        assert_eq!(screen.offers("single"), offered(&[(0, "Reset")]));
        assert_eq!(screen.offers("empty"), []);
        assert_eq!(screen.offers("doubled"), offered(&[(1, "Second")]));
        assert_eq!(screen.offers("plain"), []);
        for (label, index, chosen) in [
            ("card", 1, "card 1"),
            ("single", 0, "single 0"),
            ("doubled", 1, "second 1"),
            ("Eve", 1, "Eve 1"),
            ("Max", 0, "Max 0"),
        ] {
            let row = screen.row(label);
            assert!(screen.perform(row, index), "{label}");
            assert_eq!(screen.chosen(), chosen);
        }
        for (label, index) in [("card", 0), ("card", 2), ("single", 1), ("empty", 0), ("plain", 0)] {
            let row = screen.row(label);
            assert!(!screen.perform(row, index), "{label}");
        }
        assert_eq!(screen.chosen(), "Max 0");
    }
}

#[test]
fn a_name_that_changed_a_disabled_view_and_a_waiting_one_do_nothing() {
    let data = document();
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap();
    let mut screen = Screen(page);
    let before = screen.row("card");
    screen.set(1, Input::Bool(false));
    assert_eq!(screen.offers("card"), offered(&[(0, "Install"), (1, "Ann")]));
    screen.set(2, Input::Text(""));
    assert_eq!(screen.offers("card"), offered(&[(0, "Install")]));
    assert!(!screen.perform(before, 1));
    let now = screen.row("card");
    assert!(!screen.perform(now, 1));
    screen.set(3, Input::Bool(true));
    assert_eq!(screen.offers("card"), []);
    let disabled = screen.row("card");
    assert!(!screen.perform(disabled, 0));
    screen.set(3, Input::Bool(false));
    assert_eq!(screen.offers("inside"), offered(&[(0, "Open")]));
    screen.set(4, Input::Bool(true));
    assert_eq!(screen.offers("inside"), []);
    let waiting = screen.row("inside");
    assert!(!screen.perform(waiting, 0));
    assert_eq!(screen.chosen(), "");
    screen.set(4, Input::Bool(false));
    let ready = screen.row("inside");
    assert!(screen.perform(ready, 0));
    assert_eq!(screen.chosen(), "open");
}
