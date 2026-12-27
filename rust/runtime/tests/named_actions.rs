#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, offered_actions},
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

const NAMES: &str = include_str!("fixtures/named-actions.txt");
const SWIPES: &str = include_str!("fixtures/swipe-actions.txt");
const MOVES: &str = include_str!("fixtures/row-moves.txt");
const LIST: &str = include_str!("fixtures/list-moves.txt");

fn document(hex: &str) -> Vec<u8> {
    let hex = hex.trim();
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
        let actions = offered_actions(view.session, view.layout, node.instance).unwrap();
        let named = actions.into_iter().filter_map(|offered| match offered.action {
            AccessAction::Named(index) => Some((index, offered.name)),
            _ => None,
        });
        named.collect()
    }

    fn all(&self, label: &str) -> Vec<(AccessAction, String)> {
        let view = self.0.snapshot().unwrap();
        let node = view.access.iter().find(|node| node.label == label).unwrap();
        let actions = offered_actions(view.session, view.layout, node.instance).unwrap();
        actions.into_iter().map(|offered| (offered.action, offered.name)).collect()
    }

    fn perform(&mut self, row: (u64, u32), index: u32) -> bool {
        self.run(row, AccessAction::Named(index))
    }

    fn act(&mut self, label: &str, action: AccessAction) -> bool {
        self.run(self.row(label), action)
    }

    fn labels(&self) -> Vec<String> {
        self.0.snapshot().unwrap().access.iter().map(|node| node.label.clone()).collect()
    }

    fn run(&mut self, (revision, row): (u64, u32), action: AccessAction) -> bool {
        self.0.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap()
    }

    fn chosen(&self) -> String {
        self.state(0)
    }

    fn state(&self, slot: usize) -> String {
        let session = self.0.snapshot().unwrap().session;
        session.values().text(session.state()[slot]).unwrap()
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
    let data = document(NAMES);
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
    let data = document(NAMES);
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

fn listed(actions: &[(AccessAction, &str)]) -> Vec<(AccessAction, String)> {
    actions.iter().map(|&(action, name)| (action, name.to_owned())).collect()
}

#[test]
fn a_row_offers_its_swipes_to_itself_and_to_the_views_inside() {
    use AccessAction::{Named, Swipe};
    let data = document(SWIPES);
    for trust in [Trust::Untrusted, Trust::User, Trust::App] {
        let page = Page::open_bytes(&data, trust, &[], &[], surface(), &mut Host).unwrap();
        let mut screen = Screen(page);
        let row = listed(&[(Swipe(0), "Pin"), (Swipe(1), "Read"), (Swipe(2), "Mute"), (Swipe(3), "Delete")]);
        assert_eq!(screen.all("Still"), row);
        let inside = [(Swipe(0), "Pin"), (Swipe(1), "Read"), (Swipe(3), "Delete"), (Named(0), "Mute")];
        assert_eq!(screen.all("Anna"), listed(&inside));
        assert_eq!(screen.all("Own"), listed(&[(Swipe(0), "Archive")]));
        assert_eq!(screen.all("Dragged"), []);
        assert_eq!(screen.all("Alone"), []);
        for (label, action, chosen) in [
            ("Still", Swipe(0), "pin"),
            ("Still", Swipe(3), "delete"),
            ("Anna", Swipe(1), "Read"),
            ("Anna", Named(0), "named"),
            ("Own", Swipe(0), "own"),
            ("Still", Swipe(2), "mute"),
        ] {
            assert!(screen.act(label, action), "{label}");
            assert_eq!(screen.chosen(), chosen);
        }
        for (label, action) in [("Anna", Swipe(2)), ("Still", Swipe(4)), ("Dragged", Swipe(0)), ("Alone", Swipe(0))] {
            assert!(!screen.act(label, action), "{label}");
        }
        assert_eq!(screen.chosen(), "mute");
    }
}

#[test]
fn swipes_follow_their_titles_and_stop_with_the_row() {
    use AccessAction::Swipe;
    let data = document(SWIPES);
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap();
    let mut screen = Screen(page);
    let before = screen.row("Still");
    screen.set(1, Input::Bool(false));
    assert_eq!(screen.all("Still"), listed(&[(Swipe(1), "Read"), (Swipe(2), "Mute"), (Swipe(3), "Delete")]));
    assert!(!screen.run(before, Swipe(1)));
    assert!(!screen.act("Still", Swipe(0)));
    for slot in [2, 3] {
        screen.set(slot, Input::Bool(true));
        assert_eq!(screen.all("Still"), []);
        assert!(!screen.act("Still", Swipe(1)));
        screen.set(slot, Input::Bool(false));
    }
    assert_eq!(screen.chosen(), "");
    assert!(screen.act("Still", Swipe(1)));
    assert_eq!(screen.chosen(), "Read");
}

#[test]
fn rows_move_by_one_and_stay_beside_a_row_that_does_not() {
    use AccessAction::{MoveBack, MoveForward};
    let data = document(MOVES);
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap();
    let mut screen = Screen(page);
    let (up, down) = ((MoveBack, "Move Up"), (MoveForward, "Move Down"));
    assert_eq!(screen.all("a"), listed(&[down]));
    assert_eq!(screen.all("b"), listed(&[up, down]));
    assert_eq!(screen.all("d"), listed(&[up]));
    assert_eq!(screen.all("one"), listed(&[(MoveForward, "Move Later")]));
    assert_eq!(screen.all("two"), listed(&[(MoveBack, "Move Earlier")]));
    assert!(screen.act("b", MoveForward));
    assert_eq!(screen.labels(), ["a", "c", "b", "d", "one", "two"]);
    assert_eq!(screen.state(2), "1 2");
    assert!(!screen.act("a", MoveBack));
    assert!(!screen.act("d", MoveForward));
    screen.set(1, Input::Text("b"));
    assert_eq!(screen.all("b"), []);
    assert_eq!(screen.all("c"), listed(&[up]));
    assert_eq!(screen.all("d"), []);
    assert!(!screen.act("c", MoveForward));
    assert!(screen.act("two", MoveBack));
    assert_eq!(screen.labels(), ["a", "c", "b", "d", "two", "one"]);
    assert_eq!(screen.state(2), "tab 1 0");
}

#[test]
fn a_long_list_moves_rows_inside_a_section_and_past_its_built_rows() {
    use AccessAction::{MoveBack, MoveForward};
    let data = document(LIST);
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut Host).unwrap();
    let mut screen = Screen(page);
    for (row, moves) in [(0, &[][..]), (1, &[]), (2, &[]), (3, &[]), (4, &[MoveForward]), (5, &[MoveBack, MoveForward])] {
        let offered = screen.all(&format!("row {row}"));
        assert_eq!(offered.into_iter().map(|(action, _)| action).collect::<Vec<_>>(), moves, "{row}");
    }
    let last = screen.labels().pop().unwrap();
    let at: u32 = last[4..].parse().unwrap();
    assert!(at < 199);
    assert_eq!(screen.all(&last).len(), 2);
    screen.set(1, Input::Int(i64::from(at) + 1));
    let before = screen.labels();
    assert!(screen.act(&last, MoveForward));
    assert_eq!(screen.chosen(), "");
    assert_eq!(screen.labels()[..before.len()], before);
    screen.set(1, Input::Int(1));
    assert!(screen.act(&last, MoveForward));
    assert_eq!(screen.chosen(), format!("{at} {}", at + 1));
    assert!(screen.labels().contains(&format!("row {}", at + 1)));
}
