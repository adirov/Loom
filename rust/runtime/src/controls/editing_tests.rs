use super::*;
use crate::controls::{characters::AsciiCharacters, field::tests::FixtureCharacters};
use std::cell::Cell;

#[test]
fn field_keys_have_unique_selectors_and_known_key_names() {
    let mut selectors = std::collections::BTreeSet::new();
    assert_eq!(FIELD_KEYS.len(), 9);
    for &(selector, key) in FIELD_KEYS {
        let name = selector.to_str().unwrap();
        assert!(name.ends_with(':') && selectors.insert(name));
        let key = key.to_str().unwrap().to_ascii_lowercase();
        assert!(crate::controls::input_keys::code(&key).is_some());
    }
}

#[test]
fn editor_movements_recognize_only_complete_selectors() {
    use MotionKind::*;
    for (name, kind, forward, visual) in [
        ("moveLeft", Character, false, true),
        ("moveRight", Character, true, true),
        ("moveBackward", Character, false, false),
        ("moveForward", Character, true, false),
        ("moveUp", Vertical, false, false),
        ("moveDown", Vertical, true, false),
        ("pageUp", Vertical, false, false),
        ("pageDown", Vertical, true, false),
        ("moveWordLeft", Word, false, true),
        ("moveWordRight", Word, true, true),
        ("moveWordBackward", Word, false, false),
        ("moveWordForward", Word, true, false),
        ("moveToLeftEndOfLine", Line, false, true),
        ("moveToRightEndOfLine", Line, true, true),
        ("moveToBeginningOfLine", Line, false, false),
        ("moveToEndOfLine", Line, true, false),
        ("moveToBeginningOfParagraph", Paragraph, false, false),
        ("moveToEndOfParagraph", Paragraph, true, false),
        ("moveParagraphBackward", ParagraphStep, false, false),
        ("moveToNextParagraph", ParagraphStep, true, false),
        ("moveParagraphForward", ParagraphForward, true, false),
        ("moveToBeginningOfDocument", Document, false, false),
        ("moveToEndOfDocument", Document, true, false),
    ] {
        let expected = Motion { kind, forward, visual, page: name.starts_with("page"), extending: false };
        assert_eq!(Motion::selector(&format!("{name}:")), Some(expected));
        assert_eq!(Motion::selector(&format!("{name}AndModifySelection:")), Some(Motion { extending: true, ..expected }));
        assert!(Motion::selector(name).is_none());
    }
    for invalid in ["moveUp:\0extra", "moveUp\0:", "movepageUp:", "move:", "pageDown::", "Up:", "moveLeftAndModifySelectionAndModifySelection:"] {
        assert!(Motion::selector(invalid).is_none());
    }
}

#[test]
fn movement_collapses_to_the_requested_edge_or_extends_from_the_head() {
    for (anchor, head) in [(2, 9), (9, 2)] {
        for (positive, rtl, edge) in [(true, false, 9), (false, true, 9), (true, true, 2), (false, false, 2)] {
            let collapsed = direction(anchor, head, positive, rtl, false);
            assert_eq!(collapsed, Direction { origin: edge, forward: edge == 9, collapse: true });
            let extended = direction(anchor, head, positive, rtl, true);
            assert_eq!(extended, Direction { origin: head, forward: edge == 9, collapse: false });
        }
    }
    assert_eq!(line_end(5, 0, 10), Caret { index: 5, upstream: true });
    assert_eq!(line_end(5, 0, 5), Caret { index: 5, upstream: false });
    assert_eq!(line_end(5, 2, 10), Caret { index: 3, upstream: false });
}

#[test]
fn page_motion_keeps_a_goal_in_the_row_and_clamps_to_the_used_height() {
    let caret = Frame { x: 7., y: 20., width: 1., height: 10. };
    let goal = Some(Point { x: 15., y: 22. });
    let metrics = Lines.metrics();
    assert_eq!(vertical_goal(caret, goal, true, true, metrics), (Point { x: 15., y: 52. }, true));
    assert_eq!(vertical_goal(caret, goal, false, true, metrics), (Point { x: 15., y: 0. }, true));
    let changed = Frame { y: 30., ..caret };
    assert_eq!(vertical_goal(changed, goal, true, true, metrics), (Point { x: 15., y: 59. }, true));
    let last = Frame { y: 50., ..caret };
    assert_eq!(vertical_goal(last, None, true, true, metrics), (Point { x: 7., y: 61. }, false));
}

struct Lines;

impl TextGeometry for Lines {
    fn right_to_left(&self, _: usize) -> bool {
        false
    }
    fn visual_step(&self, _: Caret, _: bool) -> Option<Caret> {
        None
    }
    fn line(&self, c: Caret) -> Range<usize> {
        let start = c.index.saturating_sub(usize::from(c.upstream)) / 4 * 4;
        start..start + 4
    }
    fn caret(&self, c: Caret) -> Frame {
        let start = self.line(c).start;
        Frame {
            x: (c.index - start) as f64 * 8.,
            y: (start / 4) as f64 * 10.,
            width: 1.,
            height: 10.,
        }
    }
    fn closest(&self, p: Point) -> Caret {
        let col = (p.x / 8.).round() as usize;
        Caret {
            index: (p.y / 10.) as usize * 4 + col,
            upstream: col == 4,
        }
    }
    fn metrics(&self) -> PageMetrics {
        PageMetrics {
            line_height: 10.,
            visible_height: 40.,
            used_height: 60.,
        }
    }
}

fn ctx() -> Context<'static, AsciiCharacters, Lines> {
    Context {
        rules: &AsciiCharacters,
        geometry: &Lines,
        permissions: Permissions {
            editable: true,
            imports: true,
            exports: true,
        },
        session: 1,
        revision: 2,
    }
}

#[test]
fn return_submits_and_backspace_removes_only_an_empty_field() {
    let mut field = FieldActions {
        plain: true,
        ..Default::default()
    };
    let reads = Cell::new(0);
    let step = |field: FieldActions, name, empty| {
        field.step(name, false, || {
            reads.set(reads.get() + 1);
            empty
        })
    };
    assert_eq!(step(field, "", true), Step::Pass);
    assert_eq!(step(field, "cancelOperation:", true), Step::Pass);
    assert_eq!(step(field, "insertNewline:", true), Step::Handled);
    assert_eq!(step(field, "deleteBackward:", true), Step::Pass);
    field.tap = Some(ActionId(7));
    field.remove = Some(ActionId(8));
    assert_eq!(
        step(field, "insertNewline:", true),
        Step::Submit(ActionId(7))
    );
    assert_eq!(step(field, "cancelOperation:", true), Step::Pass);
    assert_eq!(reads.get(), 0);
    assert_eq!(step(field, "deleteBackward:", false), Step::Pass);
    assert_eq!(
        step(field, "deleteBackward:", true),
        Step::Remove(ActionId(8))
    );
    assert_eq!(reads.get(), 2);
    field.secret = true;
    assert_eq!(step(field, "insertNewline:", true), Step::SubmitSecret);
}

#[test]
fn line_breaks_require_tall_nonsecure_plain_fields() {
    let mut f = FieldActions {
        plain: true,
        ..Default::default()
    };
    for n in [0, 1, 2] {
        f.line_limit = n;
        assert_eq!(f.takes_lines(), n == 2);
        assert_eq!(
            f.step("insertNewline:", true, || false),
            if n == 2 { Step::Newline } else { Step::Handled }
        );
    }
    assert_eq!(f.step("insertNewline:", false, || false), Step::Handled);
    f.secure = true;
    assert!(!f.takes_lines());
    assert_eq!(f.step("insertNewline:", true, || false), Step::Handled);
    f.secure = false;
    f.plain = false;
    assert!(!f.takes_lines());
}

#[test]
fn word_deletion_stops_at_the_line_break() {
    for windows in [false, true] {
        let mut state = Editing {
            windows,
            ..Default::default()
        };
        for (text, at, command, expected) in [
            ("one\ntwo", 4, "deleteWordBackward:", "onetwo"),
            ("one\r\ntwo", 3, "deleteWordForward:", "onetwo"),
            ("one\r\ntwo", 5, "deleteWordBackward:", "onetwo"),
            ("one\r\ntwo", 4, "deleteWordBackward:", "one\ntwo"),
            ("one\r\ntwo", 4, "deleteWordForward:", "one\rtwo"),
            ("one\n\ntwo", 5, "deleteWordBackward:", "one\ntwo"),
            ("one\n  two", 6, "deleteWordBackward:", "one\ntwo"),
            ("one  \ntwo", 3, "deleteWordForward:", "one\ntwo"),
        ] {
            let mut edit = TextEdit::new(text, 0, false);
            edit.select(at, at);
            state.perform(&mut edit, &ctx(), command).unwrap();
            assert_eq!(edit.text(), expected, "{command} at {at} in {text:?}");
        }
    }
}

#[test]
fn word_keys_take_a_keycap_without_the_word_before_it() {
    let text = "North Shore1\u{fe0f}\u{20e3}";
    for (windows, mac) in [(true, false), (false, false), (false, true)] {
        let run = |from, command| {
            let mut state = Editing {
                windows,
                mac,
                ..Default::default()
            };
            let mut edit = TextEdit::new(text, 0, false);
            edit.select(from, from);
            let context = Context {
                rules: &FixtureCharacters,
                geometry: &Lines,
                permissions: ctx().permissions,
                session: 1,
                revision: 2,
            };
            state.perform(&mut edit, &context, command).unwrap();
            (edit.text().to_owned(), edit.selection())
        };
        assert_eq!(run(14, "deleteWordBackward:").0, "North Shore");
        assert_eq!(run(11, "deleteWordForward:").0, "North Shore");
        assert_eq!(run(6, "deleteWordForward:").0, "North 1\u{fe0f}\u{20e3}");
        assert_eq!(run(14, "moveWordLeft:").1, 11..11);
        assert_eq!(run(14, "moveWordLeftAndModifySelection:").1, 11..14);
        assert_eq!(run(6, "moveWordRightAndModifySelection:").1, 6..11);
    }
}

#[test]
fn word_deletion_goes_past_the_line_break_on_a_mac() {
    for (text, at, command, expected) in [
        ("one\ntwo", 4, "deleteWordBackward:", "two"),
        ("one two\nthree", 8, "deleteWordBackward:", "one three"),
        ("one\r\ntwo", 5, "deleteWordBackward:", "two"),
        ("one\n\ntwo", 5, "deleteWordBackward:", "two"),
        (
            "one two\nthree four",
            7,
            "deleteWordForward:",
            "one two four",
        ),
        ("one\r\ntwo", 3, "deleteWordForward:", "one"),
    ] {
        let mut state = Editing {
            mac: true,
            ..Default::default()
        };
        let mut edit = TextEdit::new(text, 0, false);
        edit.select(at, at);
        state.perform(&mut edit, &ctx(), command).unwrap();
        assert_eq!(edit.text(), expected, "{command} at {at} in {text:?}");
    }
}

#[test]
fn words_of_a_secure_field_are_one() {
    for (windows, mac) in [(true, false), (false, false), (false, true)] {
        for (secure, stop) in [(true, 0), (false, 4)] {
            let mut state = Editing {
                windows,
                mac,
                ..Default::default()
            };
            let mut other = TextEdit::new("a\nb\nc", 0, true);
            state
                .perform(&mut other, &ctx(), "deleteWordBackward:")
                .unwrap();
            state.secure = secure;
            let mut edit = TextEdit::new("one two", 0, false);
            state.perform(&mut edit, &ctx(), "moveWordLeft:").unwrap();
            assert_eq!(edit.selection(), stop..stop);
            edit.select(7, 7);
            state
                .perform(&mut edit, &ctx(), "moveWordLeftAndModifySelection:")
                .unwrap();
            assert_eq!(edit.selection(), stop..7);
            edit.select(7, 7);
            state
                .perform(&mut edit, &ctx(), "deleteWordBackward:")
                .unwrap();
            assert_eq!(edit.text(), &"one two"[..stop]);
        }
        let mut state = Editing {
            windows,
            mac,
            secure: true,
            ..Default::default()
        };
        let mut edit = TextEdit::new("one two", 0, false);
        edit.select(0, 0);
        state.perform(&mut edit, &ctx(), "moveWordRight:").unwrap();
        assert_eq!(edit.selection(), 7..7);
        edit.select(1, 1);
        state
            .perform(&mut edit, &ctx(), "deleteWordForward:")
            .unwrap();
        assert_eq!(edit.text(), "o");
    }
}

#[test]
fn word_forward_includes_trailing_space_only_on_windows() {
    for windows in [false, true] {
        let mut state = Editing {
            windows,
            ..Default::default()
        };
        let mut e = TextEdit::new("one two three", 0, false);
        e.select(0, 0);
        let start = if windows { 4 } else { 3 };
        state.perform(&mut e, &ctx(), "moveWordRight:").unwrap();
        assert_eq!(e.selection(), start..start);
        state
            .perform(&mut e, &ctx(), "moveWordRightAndModifySelection:")
            .unwrap();
        assert_eq!(e.selected(), if windows { "two " } else { " two" });
        state
            .perform(&mut e, &ctx(), "moveWordLeftAndModifySelection:")
            .unwrap();
        assert_eq!(e.selection(), start..4);
        e.select(0, 0);
        state.perform(&mut e, &ctx(), "deleteWordForward:").unwrap();
        assert_eq!(e.text(), if windows { "two three" } else { " two three" });
    }
}

#[test]
fn copy_cut_paste_and_undo() {
    let mut state = Editing::default();
    let mut e = TextEdit::new("one two", 0, false);
    e.select(0, 3);
    for (i, name) in ["copy:", "cut:"].into_iter().enumerate() {
        let id = i as u64 + 1;
        assert_eq!(
            state.perform(&mut e, &ctx(), name).unwrap(),
            Answer::Clipboard(ClipboardCall::Write {
                id,
                text: "one".into()
            })
        );
        assert_eq!(e.text(), "one two");
        assert!(
            state
                .clipboard
                .complete(
                    id,
                    1,
                    2,
                    &mut e,
                    &AsciiCharacters,
                    ctx().permissions,
                    true,
                    None
                )
                .unwrap()
        );
    }
    assert_eq!(e.text(), " two");
    assert_eq!(
        state.perform(&mut e, &ctx(), "paste:").unwrap(),
        Answer::Clipboard(ClipboardCall::Read { id: 3 })
    );
    assert!(
        state
            .clipboard
            .complete(
                3,
                1,
                2,
                &mut e,
                &AsciiCharacters,
                ctx().permissions,
                true,
                Some("1")
            )
            .unwrap()
    );
    assert_eq!(e.text(), "1 two");
    for command in ["undo:", "undo:"] {
        assert_eq!(
            state.perform(&mut e, &ctx(), command).unwrap(),
            Answer::Handled
        );
    }
    assert_eq!(e.text(), "one two");
    state.perform(&mut e, &ctx(), "redo:").unwrap();
    assert_eq!(e.text(), " two");
    state.perform(&mut e, &ctx(), "selectAll:").unwrap();
    assert_eq!(
        state.perform(&mut e, &ctx(), "copy:").unwrap(),
        Answer::Clipboard(ClipboardCall::Write {
            id: 4,
            text: " two".into()
        })
    );
}

#[test]
fn paste_is_read_only_when_editable_and_cannot_outlive_focus() {
    let mut state = Editing::default();
    let mut e = TextEdit::new("", 0, false);
    let mut ctx = ctx();
    for (id, session, reply, expected) in [
        (1, 1, None, ""),
        (2, 2, Some("stale"), ""),
        (3, 1, Some("pasted"), "pasted"),
    ] {
        assert_eq!(
            state.perform(&mut e, &ctx, "paste:").unwrap(),
            Answer::Clipboard(ClipboardCall::Read { id })
        );
        state
            .clipboard
            .complete(
                id,
                session,
                2,
                &mut e,
                &AsciiCharacters,
                ctx.permissions,
                true,
                reply,
            )
            .unwrap();
        assert_eq!(e.text(), expected);
    }
    state.perform(&mut e, &ctx, "undo:").unwrap();
    assert_eq!(e.text(), "");
    state.perform(&mut e, &ctx, "paste:").unwrap();
    state
        .clipboard
        .complete(
            4,
            1,
            2,
            &mut e,
            &AsciiCharacters,
            ctx.permissions,
            true,
            Some("pasted"),
        )
        .unwrap();
    ctx.permissions.editable = false;
    assert_eq!(state.perform(&mut e, &ctx, "paste:").unwrap(), Answer::Pass);
    assert_eq!(e.text(), "pasted");
}

#[test]
fn end_stops_before_the_whole_line_break() {
    for (text, end) in [
        ("ab\r\nnext", 2),
        ("abc\rnext", 3),
        ("abc\nnext", 3),
        ("abc\u{2028}next", 3),
    ] {
        let mut state = Editing::default();
        let mut e = TextEdit::new(text, 0, true);
        e.select(0, 0);
        state.perform(&mut e, &ctx(), "moveToEndOfLine:").unwrap();
        assert_eq!(
            state.caret(&e),
            Caret {
                index: end,
                upstream: false
            }
        );
    }
}

#[test]
fn vertical_movement_preserves_column_and_handles_soft_wraps() {
    let mut state = Editing::default();
    let mut e = TextEdit::new("abcdefghijklmnopqrstuvwx", 0, true);
    e.select(1, 1);
    state
        .perform(&mut e, &ctx(), "pageDownAndModifySelection:")
        .unwrap();
    assert_eq!(e.selection(), 1..13);
    state.perform(&mut e, &ctx(), "moveUp:").unwrap();
    assert_eq!(e.caret(), 1);
    state.perform(&mut e, &ctx(), "moveToEndOfLine:").unwrap();
    assert_eq!(
        state.caret(&e),
        Caret {
            index: 4,
            upstream: true
        }
    );
    state.perform(&mut e, &ctx(), "moveDown:").unwrap();
    assert_eq!(
        state.caret(&e),
        Caret {
            index: 8,
            upstream: true
        }
    );
    state
        .perform(&mut e, &ctx(), "moveToBeginningOfLine:")
        .unwrap();
    assert_eq!(
        state.caret(&e),
        Caret {
            index: 4,
            upstream: false
        }
    );
}

#[test]
fn a_field_gives_up_a_composition_on_backspace_and_undo() {
    for field in [true, false] {
        for (command, left, redo) in [
            ("deleteBackward:", "one twon", false),
            ("deleteWordBackward:", "one ", false),
            ("deleteToBeginningOfParagraph:", "", false),
            ("undo:", "one two", true),
        ] {
            let mut state = Editing {
                field,
                ..Default::default()
            };
            let mut edit = TextEdit::new("one two", 0, true);
            edit.mark("ni", None);
            assert_eq!(edit.text(), "one twoni");
            let answer = state.perform(&mut edit, &ctx(), command).unwrap();
            assert_eq!(answer, Answer::Handled);
            assert_eq!(edit.text(), if field { "one two" } else { left });
            assert_eq!(edit.can_redo(), redo && !field, "{command}");
            assert_eq!(edit.marked(), None);
        }
    }
}

#[test]
fn a_field_keeps_a_composition_on_redo() {
    for field in [true, false] {
        let mut state = Editing {
            field,
            ..Default::default()
        };
        let mut edit = TextEdit::new("ab", 0, false);
        edit.mark("ni", None);
        state.perform(&mut edit, &ctx(), "redo:").unwrap();
        assert_eq!(edit.text(), "abni");
        assert_eq!(edit.marked(), field.then_some(2..4));
    }
}

#[test]
fn a_field_takes_the_line_from_the_ends_of_a_selection() {
    for (field, anchor, caret, command, expected) in [
        (true, 1, 9, "moveToBeginningOfLine:", 0),
        (false, 1, 9, "moveToBeginningOfLine:", 8),
        (true, 9, 1, "moveToEndOfLine:", 12),
        (false, 9, 1, "moveToEndOfLine:", 4),
        (true, 1, 9, "moveToEndOfLineAndModifySelection:", 12),
        (true, 9, 1, "moveToEndOfLineAndModifySelection:", 4),
    ] {
        let mut state = Editing {
            field,
            ..Default::default()
        };
        let mut edit = TextEdit::new("abcdefghijklmnopqrstuvwx", 0, true);
        edit.select(anchor, caret);
        state.perform(&mut edit, &ctx(), command).unwrap();
        assert_eq!(edit.caret(), expected, "{command} {anchor} {caret} {field}");
    }
}

#[test]
fn a_field_forgets_the_column_at_the_end_of_the_text() {
    for (field, expected) in [(true, 20), (false, 23)] {
        let mut state = Editing {
            field,
            ..Default::default()
        };
        let mut edit = TextEdit::new("abcdefghijklmnopqrstuvwx", 0, true);
        edit.select(23, 23);
        state.perform(&mut edit, &ctx(), "moveDown:").unwrap();
        assert_eq!(edit.caret(), 24);
        state.perform(&mut edit, &ctx(), "moveUp:").unwrap();
        assert_eq!(edit.caret(), expected);
    }
}

#[test]
fn readonly_newline_and_tab_pass_through() {
    let mut ro = ctx();
    ro.permissions.editable = false;
    let mut state = Editing::default();
    let mut edit = TextEdit::new("hello", 0, true);
    for command in [
        "insertNewline:",
        "insertLineBreak:",
        "insertParagraphSeparator:",
        "insertNewlineIgnoringFieldEditor:",
        "insertTab:",
        "insertTabIgnoringFieldEditor:",
    ] {
        assert_eq!(state.perform(&mut edit, &ro, command).unwrap(), Answer::Pass, "{command}");
    }
    assert_eq!(edit.text(), "hello");
}
