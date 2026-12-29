use super::*;
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct Host {
    text: RefCell<String>,
    submitted: RefCell<Vec<String>>,
    focus: Cell<bool>,
    writes: Cell<usize>,
}
impl Holder for Host {
    fn with_text(&self, read: &mut dyn FnMut(&str)) {
        read(self.text.borrow().as_str())
    }
    fn set(&self, s: &str) {
        self.writes.set(self.writes.get() + 1);
        self.text.replace(s.into());
    }
    fn submit(&self) {
        self.submitted.borrow_mut().push(self.text.borrow().clone())
    }
    fn focus(&self) -> bool {
        self.focus.replace(true)
    }
}
#[test]
fn reports_hold_length_and_never_text() {
    for (text, kind, length) in [
        ("hunter2", "type", 7),
        ("", "delete", 0),
        ("né🔑", "type", 4),
    ] {
        let r = Report::new(text, kind);
        assert_eq!(r, Report { kind, length });
        r.with_record(|arg| {
            let Input::Record([("kind", Input::Text(actual)), ("length", Input::Int(n))]) = arg
            else {
                panic!()
            };
            assert_eq!((*actual, *n), (kind, length as i64));
        });
    }
}
#[test]
fn every_kind_of_edit_becomes_length() {
    for (code, text, kind, k, length) in [
        (None, Some("12345"), None, "type", 5),
        (Some("123"), None, Some("delete"), "delete", 3),
        (Some("123"), None, None, "type", 3),
        (None, Some("ab"), Some("paste"), "type", 2),
        (Some("1"), Some("ab"), None, "type", 1),
        (None, None, Some("focus"), "type", 0),
        (None, None, None, "type", 0),
    ] {
        assert_eq!(Report::edit(code, text, kind), Report { kind: k, length })
    }
}
#[test]
fn a_shorter_text_and_a_deletion_are_told_as_deletions() {
    for (before, after, is_deleting, kind, length) in [
        ("", "river", false, "type", 5),
        ("river", "rivers", false, "type", 6),
        ("river", "rive", true, "delete", 4),
        ("river", "x", false, "delete", 1),
        ("e\u{301}", "e", true, "delete", 1),
        ("e\u{301}", "e", false, "type", 1),
        ("👩‍👧", "ab", false, "type", 2),
    ] {
        assert_eq!(Report::typed(before, after, is_deleting), Report { kind, length }, "{before} {after}")
    }
}
#[test]
fn unattached_field_holds_nothing() {
    let f = Field::<Host>::default();
    f.set("1234");
    f.submit();
    assert!(!f.attached());
    f.with_text(|s| assert!(s.is_empty()));
    assert!(!f.focus());
}
#[test]
fn reads_writes_and_submits_through_holder() {
    let mut f = Field::default();
    let h = Rc::new(Host::default());
    let mut attached = 0;
    f.attach(&h, || attached += 1);
    assert_eq!(attached, 1);
    assert!(f.attached_to(&h));
    f.set("1234");
    f.with_text(|s| assert_eq!(s, "1234"));
    f.submit();
    f.clear();
    f.clear();
    assert_eq!(h.writes.get(), 2);
    assert!(h.text.borrow().is_empty());
    assert_eq!(*h.submitted.borrow(), ["1234"]);
    assert!(!f.focus());
    assert!(f.focus());
}
#[test]
fn only_current_holder_detaches_and_dead_one_is_forgotten() {
    let mut f = Field::default();
    let first = Rc::new(Host::default());
    let second = Rc::new(Host::default());
    f.attach(&first, || {});
    f.attach(&second, || {});
    f.detach(&first);
    f.set("99");
    assert_eq!(*second.text.borrow(), "99");
    assert!(first.text.borrow().is_empty());
    drop(second);
    assert!(!f.attached());
    f.with_text(|s| assert!(s.is_empty()));
    assert!(!f.focus());
    f.attach(&first, || {});
    f.detach(&first);
    assert!(!f.attached());
    assert!(!f.focus());
}
#[test]
fn host_submits_current_display() {
    let mut f = Field::default();
    let host = Rc::new(Host::default());
    f.attach(&host, || {});
    f.set("pa55");
    assert_eq!(*host.text.borrow(), "pa55");
    host.text.borrow_mut().push('!');
    f.with_text(|s| assert_eq!(s, "pa55!"));
    f.submit();
    assert_eq!(*host.submitted.borrow(), ["pa55!"]);
}
#[test]
fn only_matching_texts_invalidate() {
    let nodes = [
        (0, Kind::VStack, ""),
        (1, Kind::Text, "word"),
        (2, Kind::Text, ""),
        (3, Kind::Text, "word"),
        (4, Kind::Text, "words"),
        (5, Kind::TextField, "word"),
    ];
    let mut ids = Vec::new();
    assert!(change("word", || true, nodes, |i| ids.push(i)));
    assert_eq!(ids, [1, 3]);
    for kind in [Kind::Text, Kind::TextField, Kind::VStack] {
        let mut count = 0;
        assert_eq!(
            change("word", || true, [(0, kind, "word")], |_| count += 1),
            kind == Kind::Text
        );
        assert_eq!(count, usize::from(kind == Kind::Text))
    }
}
#[test]
fn no_change_for_unchanged_or_unnamed_values() {
    let nodes = [
        (0, Kind::VStack, ""),
        (1, Kind::Text, ""),
        (2, Kind::Text, "word"),
    ];
    assert!(!change("", || panic!(), nodes, |_| panic!()));
    let mut asked = Vec::new();
    for (s, b) in [("word", false), ("nobody shows it", true)] {
        assert!(!change(
            s,
            || {
                asked.push(s);
                b
            },
            nodes,
            |_| panic!()
        ));
    }
    assert_eq!(asked, ["word", "nobody shows it"]);
    assert!(change("word", || true, nodes, |i| assert_eq!(i, 2)));
}
#[test]
fn host_sees_secret_before_empty_document_action() {
    let called = Cell::new(false);
    submit(
        "pass",
        true,
        |s| {
            assert_eq!(s, "pass");
            called.set(true)
        },
        |args| assert!(called.get() && args.is_empty()),
    );
    submit(
        "text",
        false,
        |_| panic!(),
        |args| assert!(matches!(args, [Input::Text("text")])),
    );
    assert_eq!(paste_argument("pass", true), "");
    assert_eq!(paste_argument("text", false), "text");
}
