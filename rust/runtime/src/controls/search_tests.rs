use super::super::{
    caret::{SyncedText, location},
    characters::Characters,
    field::{FieldEditor, Grapheme},
};
use super::*;
use std::borrow::Cow;

fn layout() -> Layout {
    Layout {
        size: Point { x: 300., y: 30. },
        placeholder_size: Point { x: 45., y: 15. },
        image_size: Point { x: 12., y: 12. },
        clear_size: Point { x: 13., y: 13. },
        ..Default::default()
    }
}

#[test]
fn idle_prompt_is_centred_and_moves_to_the_left_edge() {
    let mut l = layout();
    assert_eq!(l.holder(), frame(115., 5., 70., 21.));
    assert_eq!(l.icon(), frame(4., 4., 12., 12.));
    assert_eq!(l.placeholder(), frame(25., 2., 45., 15.));
    l.left = true;
    assert_eq!(l.holder(), frame(10., 5., 70., 21.));
}

#[test]
fn tokens_push_the_placeholder_and_editor_right() {
    let plain = Layout {
        left: true,
        ..layout()
    };
    let tokens = Layout {
        tokens_width: 40.,
        ..plain
    };
    assert_eq!(plain.input(), frame(33., 7., 239., 21.));
    assert_eq!(tokens.input(), frame(73., 7., 239., 21.));
    assert_eq!(tokens.placeholder().x, plain.placeholder().x + 40.);
    assert_eq!(tokens.holder().width, plain.holder().width + 40.);
    assert_eq!(tokens.icon(), plain.icon());
}

#[test]
fn clear_frame_lands_on_device_pixels() {
    assert_eq!(layout().clear(2.), frame(277., 8.5, 13., 13.));
    assert_eq!(layout().clear(1.), frame(277., 9., 13., 13.));
    assert_eq!(layout().spinner(), frame(274., 6., 18., 18.));
}

#[test]
fn bare_field_fills_its_insets_and_clears_from_the_trailing_edge() {
    let mut bare = Layout {
        bare_insets: Some((28., 24.)),
        ..layout()
    };
    assert_eq!(bare.input(), frame(26., 7., 250., 21.));
    assert_eq!(bare.clear_zone(2.), frame(276., 0., 24., 30.));
    bare.size.x = 20.;
    assert_eq!(bare.input().width, 0.);
    assert_eq!(layout().clear_zone(2.), frame(273., 4.5, 21., 21.));
}

#[test]
fn clear_and_spinner_replace_each_other() {
    let empty = Search::default();
    let focused = Search {
        focused: true,
        ..empty
    };
    assert!(!empty.clear());
    assert!(focused.clear());
    assert!(
        Search {
            text: true,
            ..empty
        }
        .clear()
    );
    assert!(
        !Search {
            clear_hidden: true,
            ..focused
        }
        .clear()
    );
    let loading = Search {
        text: true,
        loading: true,
        ..focused
    };
    assert!(loading.spinner() && !loading.clear());
    let idle = Search {
        focused: false,
        ..loading
    };
    assert!(!idle.spinner() && idle.clear());
    let bare = Search {
        loading: true,
        bare: true,
        ..focused
    };
    assert!(!bare.spinner() && bare.clear());
}

#[test]
fn cancelling_empties_the_text_before_closing() {
    let focused = Search {
        focused: true,
        ..Default::default()
    };
    assert_eq!(
        Search {
            text: true,
            ..focused
        }
        .cancellation(),
        Cancellation::Clear
    );
    assert_eq!(focused.cancellation(), Cancellation::Close);
    assert_eq!(
        Search {
            tokens: true,
            ..focused
        }
        .cancellation(),
        Cancellation::Close
    );
    assert!(
        !Search {
            tokens: true,
            ..Default::default()
        }
        .empty()
    );
    assert!(Search::default().empty());
    assert!(!Search { tokens: true, ..Default::default() }.shows_text());
}

#[test]
fn release_follows_the_press_and_focus() {
    use Release::*;
    let l = Layout {
        left: true,
        ..layout()
    };
    let clear = Point { x: 283., y: 15. };
    let text = Point { x: 80., y: 15. };
    let outside = Point { x: 80., y: 40. };
    let f = Search {
        focused: true,
        text: true,
        ..Default::default()
    };
    assert!(f.presses_clear(clear, l, 2.));
    assert!(!f.presses_clear(text, l, 2.));
    assert!(!Search::default().presses_clear(clear, l, 2.));
    for (p, pressed, responder, expected) in [
        (clear, true, true, Cancel),
        (text, true, true, Ignore),
        (clear, false, true, Ignore),
        (text, false, false, Refocus),
        (outside, true, false, Ignore),
    ] {
        assert_eq!(f.release(p, pressed, responder, l, 2.), expected);
    }
    assert_eq!(Search::default().release(text, false, false, l, 2.), Focus);
    let loading = Search { loading: true, ..f };
    assert!(!loading.presses_clear(clear, l, 2.));
    assert_eq!(loading.release(clear, false, true, l, 2.), Cancel);
}

#[test]
fn only_a_leading_blank_or_newline_is_rejected() {
    for text in ["\n", " ", "\u{a0}\t"] {
        assert!(!accepts(Some(text), 0..0, true));
    }
    for text in ["\n", "\r\n", "\n\n", "\u{2028}"] {
        assert!(!accepts(Some(text), 2..5, false));
    }
    for (text, range) in [(" ", 0..0), (" ", 3..3), ("", 0..4)] {
        assert!(accepts(Some(text), range, false));
    }
    for text in [Some("a\nb"), Some("я"), None] {
        assert!(accepts(text, 0..0, true));
    }
}

#[test]
fn snapshot_trims_the_query_and_drops_it_when_closed() {
    let s = Search {
        focused: true,
        ..Default::default()
    };
    assert_eq!(
        s.reported(" hi \n", true),
        Snapshot {
            focused: true,
            query: "hi",
            responder: true
        }
    );
    assert_eq!(
        Search::default().reported("hi", false),
        Snapshot {
            focused: false,
            query: "",
            responder: false
        }
    );
    assert_eq!(single_line("\r\n hi \n"), " hi ");
}

#[test]
fn binding_reports_each_edit_once_and_keeps_typed_spaces() {
    let mut b = Binding::default();
    assert!(b.edited("cat"));
    assert!(!b.edited("cat"));
    assert_eq!(b.received("cat", "cat ", true, true), (false, false));
    assert_eq!(b.received("dog", "dog ", true, true), (false, false));
    assert_eq!(b.received("bird", "dog", true, false), (true, false));
    assert_eq!(b.received("", "bird", true, false), (true, true));
    assert!(b.text.is_empty());
    assert!(b.edited("fish"));
    assert_eq!(b.received("", "fish", true, true), (true, false));
}

#[test]
fn moves_extend_from_the_anchor_and_collapse_to_the_edge() {
    let movement = |range, a, f: bool, e| {
        CaretMove::new(range, a, f, e, |i| {
            if f {
                (i < 5).then_some(i + 1)
            } else {
                i.checked_sub(1)
            }
        })
    };
    assert_eq!(movement(2..2, None, true, false).selection, 3..3);
    assert_eq!(movement(1..4, None, true, false).selection, 4..4);
    let back = movement(1..4, None, false, false);
    assert_eq!(back.selection, 1..1);
    assert_eq!(back.anchor, None);
    assert_eq!(
        movement(2..2, None, false, true),
        CaretMove {
            selection: 1..2,
            anchor: Some(2),
            head: 1
        }
    );
    assert_eq!(
        movement(1..2, Some(2), true, true),
        CaretMove {
            selection: 2..2,
            anchor: Some(2),
            head: 2
        }
    );
    assert_eq!(movement(5..5, None, true, true).selection, 5..5);
    assert_eq!(movement(0..0, None, false, false).selection, 0..0);
}

struct Letters;
impl Characters for Letters {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        Some(Cow::Owned(
            text.chars()
                .map(|c| Grapheme {
                    bytes: c.len_utf8(),
                    letter: c.is_alphabetic(),
                    number: c.is_numeric(),
                    ..Default::default()
                })
                .collect(),
        ))
    }
}

#[test]
fn a_synced_edit_preserves_the_caret_and_does_not_echo() {
    let mut sync = SyncedText::default();
    let mut e = FieldEditor::new("1234", false, 0, 1);
    e.edit.select(3, 3);
    assert!(sync.receive(&Letters, &mut e, "12 34").unwrap());
    assert_eq!(e.edit.selection(), 4..4);
    assert!(!sync.receive(&Letters, &mut e, "12 34").unwrap());
    assert_eq!(sync.unsaved(&Letters, &e, false).unwrap(), None);
}

#[test]
fn the_caret_stays_after_the_same_letter_or_digit() {
    assert_eq!(location(&Letters, "12 34", "1234", 3..3), Ok(4));
    assert_eq!(location(&Letters, "AXBC", "AxBC", 2..2), Ok(2));
    assert_eq!(location(&Letters, "ab-cd", "ABCd", 3..3), Ok(4));
    assert_eq!(location(&Letters, "ПРИВЕТ", "ПРиВЕТ", 3..3), Ok(3));
    assert_eq!(location(&Letters, "xyz", "abc", 1..1), Ok(3));
}

#[test]
fn the_caret_stays_after_aletter_whose_capital_has_another_small_form() {
    assert_eq!(location(&Letters, "KITAP", "KıTAP", 2..2), Ok(2));
    assert_eq!(location(&Letters, "ΟΣΦΙΑ", "ΟςΦΙΑ", 2..2), Ok(2));
    assert_eq!(location(&Letters, "ΜM", "µM", 1..1), Ok(1));
    assert_eq!(location(&Letters, "SA", "ſA", 1..1), Ok(1));
    assert_eq!(location(&Letters, "kitap", "KITAP", 2..2), Ok(2));
    assert_eq!(location(&Letters, "KXTAP", "KıTAP", 2..2), Ok(5));
}

#[test]
fn centered_prompt_and_editable_area_follow_the_search_holder_in_both_directions() {
    use crate::layout::style::Align;
    for width in [181., 212., 300.] {
        for label_width in [0., 1., 41., 102.] {
            let mut frames = layout();
            frames.size.x = width;
            frames.placeholder_size.x = label_width + 4.;
            let (area, align) = frames.label_area(true, false);
            assert_eq!(align, Align::Center);
            let x = area.x + ((area.width - label_width) / 2.).round();
            assert_eq!(x, frames.holder().x + frames.placeholder().x + 2.);
            let (mirrored, _) = frames.label_area(true, true);
            assert_eq!(mirrored.x, width - area.x - area.width);
        }
    }
    let mut frames = layout();
    frames.left = true;
    frames.bare_insets = Some((32., 45.));
    let (area, align) = frames.label_area(false, false);
    assert_eq!(align, Align::Start);
    assert_eq!(area.x, frames.input().x + 5.);
    assert_eq!(area.width, frames.input().width - 10.);
}

#[test]
fn editor_respects_responder_tokens_and_detachment() {
    use EditorAction::*;
    let closed = Search::default();
    let focused = Search { focused: true, ..closed };
    let tokens = Search { tokens: true, ..focused };
    let text = Search { text: true, ..focused };
    assert_eq!(closed.editor_action("pointer", false), Activate);
    assert_eq!(focused.editor_action("pointer", false), Refocus);
    assert_eq!(focused.editor_action("pointer", true), Ignore);
    assert_eq!(closed.editor_action("became", true), Activate);
    assert_eq!(focused.editor_action("became", true), Ignore);
    for event in ["editingBegan", "accessibility"] {
        assert_eq!(focused.editor_action(event, true), Activate);
    }
    assert_eq!(closed.editor_action("resigned", false), Ignore);
    assert_eq!(focused.editor_action("resigned", false), Dismiss);
    assert_eq!(focused.editor_action("editingEnded", false), Dismiss);
    assert_eq!(focused.editor_action("windowDetached", false), Detach);
    for event in ["resigned", "editingEnded", "windowDetached"] {
        assert_eq!(text.editor_action(event, false), Ignore);
        assert_eq!(tokens.editor_action(event, false), Ignore);
    }
    assert_eq!(text.editor_action("cancel", true), Clear);
    assert_eq!(tokens.editor_action("cancel", true), Dismiss);
}
