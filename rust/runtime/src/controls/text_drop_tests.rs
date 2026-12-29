use super::super::{
    characters::AsciiCharacters,
    field::{EditKind, TextEdit},
};
use super::*;

#[test]
fn inside_excludes_ends() {
    assert_eq!(
        (3..=8)
            .filter(|&i| inside(i, Some(&(4..7))))
            .collect::<Vec<_>>(),
        [5, 6]
    );
    assert!(!inside(5, None));
}
#[test]
fn moves_within_editor_copies_from_elsewhere() {
    let both = Offer::local(0);
    assert_eq!(both.action(true), Action::Move);
    assert_eq!(both.action(false), Action::Copy);
    for key in [OPTION, COMMAND] {
        assert_eq!(Offer::local(key).action(true), Action::Copy)
    }
    assert_eq!(
        Offer {
            generic: true,
            ..Offer::default()
        }
        .action(false),
        Action::Generic
    );
    assert_eq!(
        Offer {
            movable: true,
            ..Offer::default()
        }
        .action(false),
        Action::None
    );
}
#[test]
fn move_only_removes_existing_ranges() {
    assert_eq!(removed(Some(4..7), true, 7), Some(4..7));
    assert_eq!(removed(Some(4..7), true, 6), None);
    assert_eq!(removed(Some(4..7), false, 7), None);
    assert_eq!(removed(None, true, 7), None);
}
#[test]
fn position_shifts_only_after_range() {
    assert_eq!(
        [0, 4, 7, 10].map(|i| after_removal(i, &(4..7))),
        [0, 4, 4, 7]
    );
}
#[test]
fn read_only_offers_only_copy() {
    for within in [true, false] {
        assert_eq!(
            offer(within, false),
            DragOffer {
                copy: true,
                movable: false,
                delete: false
            }
        );
        assert_eq!(
            offer(within, true),
            DragOffer {
                copy: true,
                movable: within,
                delete: !within
            }
        );
    }
}
#[test]
fn dragged_text_follows_edits() {
    for (old, length, next) in [
        (0..0, 2, Some(6..9)),
        (1..3, 0, Some(2..5)),
        (4..4, 1, Some(5..8)),
        (7..7, 5, Some(4..7)),
        (5..5, 1, None),
        (3..5, 1, None),
    ] {
        assert_eq!(follow(4..7, &old, length), next);
    }
}
#[test]
fn service_requires_selection_and_editability() {
    for (s, r, sel, edit, result) in [
        (None, None, true, true, false),
        (Some(true), None, true, false, true),
        (Some(true), None, false, true, false),
        (Some(false), None, true, true, false),
        (None, Some(true), false, true, true),
        (None, Some(true), true, false, false),
        (Some(true), Some(false), true, true, false),
        (Some(true), Some(true), true, true, true),
    ] {
        assert_eq!(service(s, r, sel, edit), result)
    }
}
fn hit(x: f64, index: usize) -> Hit {
    Hit {
        point: Point { x, y: 10. },
        index,
        ..Hit::default()
    }
}
fn select(anchor: usize, head: usize) -> Effect {
    Effect::Select {
        anchor,
        head,
        upstream: false,
    }
}
#[test]
fn pointer_selects_characters_words_paragraphs() {
    let mut p = Pointer::default();
    let first = Hit {
        word: 0..3,
        paragraph: 0..8,
        ..hit(11., 1)
    };
    assert_eq!(p.down(&first, 1, false, 0, 0..0), select(1, 1));
    assert_eq!(p.drag(&hit(59., 6), false, 0.), select(1, 6));
    p.up();
    assert_eq!(p.down(&hit(5., 8), 1, true, 1, 1..6), select(1, 8));
    assert_eq!(
        p.down(
            &Hit {
                word: 4..7,
                ..hit(58., 6)
            },
            2,
            false,
            1,
            1..8
        ),
        select(4, 7)
    );
    assert_eq!(p.drag(&first, true, 0.), select(7, 0));
    assert_eq!(p.autoscroll_at, Some(0.05));
    p.up();
    assert_eq!(p.autoscroll_at, None);
    assert_eq!(p.down(&first, 3, false, 7, 0..7), select(0, 8));
}
#[test]
fn release_inside_selection_places_caret() {
    let mut p = Pointer::default();
    assert_eq!(
        p.down(
            &Hit {
                in_selection: true,
                ..hit(31., 3)
            },
            1,
            false,
            0,
            0..7
        ),
        Effect::None
    );
    assert_eq!(p.up(), select(3, 3));
}
struct Host {
    edit: TextEdit,
    refuse: bool,
    focus: bool,
}
impl Host {
    fn new(s: &str) -> Self {
        Self {
            edit: TextEdit::new(s, 0, true),
            refuse: false,
            focus: false,
        }
    }
}
impl DropHost for Host {
    type Content = String;
    fn unmark(&mut self) {
        self.edit.unmark(&AsciiCharacters).unwrap()
    }
    fn length(&self) -> usize {
        self.edit.text().len()
    }
    fn content(&mut self, source: Option<Range<usize>>) -> Option<(String, usize)> {
        let text = source.map_or("new ", |r| &self.edit.text()[r]);
        Some((text.into(), text.len()))
    }
    fn group(&mut self, begin: bool) {
        if begin {
            self.edit.begin_group()
        } else {
            self.edit.end_group()
        }
    }
    fn replace(&mut self, r: Range<usize>, s: Option<&String>, check: bool) -> bool {
        if self.refuse && s.is_some() && check {
            return false;
        }
        self.edit
            .replace_range(
                &AsciiCharacters,
                Some(r),
                s.map_or("", String::as_str),
                EditKind::Other,
            )
            .unwrap()
    }
    fn select(&mut self, r: Range<usize>, _: bool) {
        self.edit.select(r.start, r.end)
    }
    fn focus(&mut self) {
        self.focus = true
    }
}
fn dragging(r: Range<usize>) -> Pointer {
    let mut p = Pointer::default();
    p.down(
        &Hit {
            in_selection: true,
            ..hit(55., 6)
        },
        1,
        false,
        4,
        r.clone(),
    );
    assert_eq!(p.drag(&hit(57., 6), false, 0.), Effect::None);
    assert_eq!(p.drag(&hit(59., 6), false, 0.), Effect::StartDrag(r));
    p
}
#[test]
fn three_points_start_drag_and_move_undoes_as_one() {
    let mut p = dragging(4..8);
    assert_eq!(p.action(0, Offer::local(0), true), Action::Move);
    assert_eq!(p.drop_caret, Some(0));
    let mut host = Host::new("one two three");
    assert!(p.perform(Action::Move, 0, true, &mut host));
    assert!(host.focus);
    assert_eq!(host.edit.text(), "two one three");
    assert_eq!(host.edit.selection(), 0..4);
    host.edit.undo();
    assert_eq!(host.edit.text(), "one two three");
}
#[test]
fn replaced_selection_cannot_drop_but_external_copy_works() {
    let mut p = dragging(4..7);
    assert_eq!(p.action(0, Offer::local(OPTION), true), Action::Copy);
    p.edited(0..7, 7);
    assert_eq!(p.drop_caret, None);
    assert_eq!(p.action(0, Offer::local(OPTION), true), Action::None);
    assert_eq!(p.drop_caret, None);
    let mut host = Host::new("changed");
    assert!(!p.perform(Action::Copy, 0, true, &mut host));
    assert!(p.perform(Action::Copy, 0, false, &mut host));
    assert_eq!(host.edit.text(), "new changed");
}
#[test]
fn failed_move_restores_selection_and_text() {
    let mut p = dragging(4..7);
    let mut host = Host::new("one two");
    host.refuse = true;
    assert!(!p.perform(Action::Move, 0, true, &mut host));
    assert!(!host.focus);
    assert_eq!(host.edit.text(), "one two");
    assert_eq!(host.edit.selection(), 4..7);
}

#[test]
fn only_a_rejected_insert_after_removal_needs_restoration() {
    let move_text = Transfer::new(10, Some(4..7));
    assert!(move_text.erase && move_text.grouped);
    assert_eq!((move_text.start, move_text.length), (4, 3));
    let refused = move_text.reply(false);
    assert!(refused.finished && !refused.accepted && !refused.restore);
    let insert = move_text.reply(true);
    assert_eq!((insert.start, insert.length), (7, 0));
    let restore = insert.reply(false);
    assert!(restore.restore && !restore.finished);
    assert_eq!((restore.start, restore.length), (4, 0));
    for success in [true, false] {
        let done = restore.reply(success);
        assert!(done.finished && !done.accepted);
    }
    let copy = Transfer::new(10, None).reply(false);
    assert!(copy.finished && !copy.grouped && !copy.restore && !copy.accepted);
}
