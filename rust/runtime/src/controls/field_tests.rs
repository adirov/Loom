use super::*;
use FieldInput::*;

pub(crate) struct FixtureCharacters;
impl Characters for FixtureCharacters {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let mut result = Vec::new();
        let mut remaining = text;
        while !remaining.is_empty() {
            let sample = [
                "👨‍👩‍👧‍👦",
                "👩‍👩‍👧",
                "👨‍👩‍👧",
                "🇩🇪",
                "🇫🇷",
                "🇷🇺",
                "\u{1100}\u{1161}\u{11a8}",
                "b\u{301}",
                "日\u{301}",
                "न",
                "म",
                "स्ते",
                "क्‍ष",
                "क्‍",
                "ক্ষি",
                "நி",
                "ที่",
                "မြ",
                "န်",
                "ខ្មែ",
                "مَّ",
                "ل",
                "ا",
                "م",
                "ی‌",
                "שָׁ",
                "א\u{301}",
                "\u{1112}\u{1161}\u{11ab}",
                "a\u{302}\u{301}",
                "1\u{fe0f}\u{20e3}",
                "❤️",
                "🇯🇵",
                "🇺🇳",
                "🇧🇷",
                "🇦🇧",
                "🇦",
                "🇧",
                "🇷",
                "👋🏽",
                "💡",
                "世",
                "界",
                "国",
                "𝟚",
                "۳",
                "４",
                "１",
                "中",
                "你",
                "好",
                "あ",
                "に",
                "ほ",
                "ん",
                "本",
                "\u{301}",
                "o\u{301}",
                "и\u{306}\u{301}",
                "и\u{306}",
                "й",
                "א",
                "क्",
                "ष",
                "👍🏽\u{301}",
                "👍🏽",
                "e\u{301}",
                "\r\n",
                "😀",
                "🙂",
                "👍",
                "日",
                "仮",
                "α",
                "β",
                "é",
            ]
            .into_iter()
            .find(|s| remaining.starts_with(s));
            let ch = remaining.chars().next()?;
            let size = if let Some(s) = sample {
                s.len()
            } else if "’١٢٣٤٬צה״גירפח׳\u{ad}·👨👩👧🇯🇵".contains(ch)
                || ch.is_ascii()
                || matches!(
                    ch,
                    'ש' | 'ל'
                        | 'ו'
                        | 'ם'
                        | 'т'
                        | 'р'
                        | 'и'
                        | '۲'
                        | '٫'
                        | '٤'
                        | '۵'
                        | '\u{85}'
                        | '\u{2028}'
                        | '\u{2029}'
                        | '語'
                        | '\u{200d}'
                )
            {
                ch.len_utf8()
            } else {
                return None;
            };
            result.push(Grapheme {
                bytes: size,
                letter: ch.is_alphabetic(),
                number: ch.is_numeric(),
                decimal: match ch {
                    '𝟚' | '۲' => Some(2),
                    '۳' => Some(3),
                    '４' | '٤' => Some(4),
                    '۵' => Some(5),
                    _ => ch.to_digit(10).map(|d| d as u8),
                },
                newline: matches!(ch, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'),
                whitespace: ch.is_whitespace(),
            });
            remaining = &remaining[size..];
        }
        Some(Cow::Owned(result))
    }
}
fn apply(field: &mut FieldEditor, session: Option<u64>, event: FieldInput<'_>) -> EditResult {
    field.event(&FixtureCharacters, session, event).unwrap()
}
fn marked_text(field: &FieldEditor) -> Option<&str> {
    field
        .edit
        .marked()
        .map(|m| &field.edit.text()[field.edit.bytes(m)])
}

#[test]
fn autocorrection_and_space_restore_precomposition_selection() {
    let mut field = FieldEditor::new("😀teh!", false, 0, 1);
    apply(&mut field, None, Select { start: 5, end: 2 });
    apply(
        &mut field,
        None,
        Compose {
            text: "th",
            cursor: 1,
        },
    );
    apply(&mut field, Some(1), BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: "the",
            cursor: 1,
        },
    );
    apply(&mut field, Some(1), BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: " ",
            cursor: 1,
        },
    );
    assert!(apply(&mut field, Some(2), EndBatch).rejected);
    assert!(!apply(&mut field, Some(1), EndBatch).committed);
    assert!(apply(&mut field, Some(1), EndBatch).committed);
    assert_eq!(field.edit.text(), "😀the !");
    assert_eq!(field.commit_count, 1);
    assert_eq!(field.edit.undo_depth(), 1);
    field.edit.undo();
    assert_eq!(field.edit.text(), "😀teh!");
    assert_eq!(field.edit.anchor(), 5);
    assert_eq!(field.edit.caret(), 2);
    assert!(!field.edit.revertible());
}

#[test]
fn batch_ending_in_preedit_keeps_draft_separate() {
    let mut field = FieldEditor::new("x👍🏽", false, 0, 0);
    apply(&mut field, None, BeginBatch);
    apply(
        &mut field,
        None,
        DeleteCodePoints {
            before: 1,
            after: 0,
        },
    );
    apply(
        &mut field,
        None,
        Commit {
            text: " ",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        None,
        Compose {
            text: "ni",
            cursor: 1,
        },
    );
    apply(&mut field, None, EndBatch);
    assert_eq!(marked_text(&field), Some("ni"));
    assert_eq!(field.edit.undo_depth(), 1);
    apply(&mut field, None, BeginBatch);
    apply(
        &mut field,
        None,
        Compose {
            text: "nih",
            cursor: 1,
        },
    );
    assert!(!apply(&mut field, None, EndBatch).committed);
    apply(&mut field, None, FinishComposition);
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "x ");
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "x👍🏽");
    assert!(!field.edit.revertible());
}

#[test]
fn no_net_change_preserves_full_history() {
    let mut field = FieldEditor::new("", false, 0, 0);
    for _ in 0..TextEdit::UNDO_LIMIT {
        apply(
            &mut field,
            None,
            Commit {
                text: "a",
                cursor: 1,
            },
        );
    }
    apply(&mut field, None, BeginBatch);
    for _ in 0..=TextEdit::UNDO_LIMIT {
        apply(
            &mut field,
            None,
            Commit {
                text: "b",
                cursor: 1,
            },
        );
    }
    apply(
        &mut field,
        None,
        DeleteSurrounding {
            before: TextEdit::UNDO_LIMIT as i64 + 1,
            after: 0,
            keeping_composition: true,
        },
    );
    apply(&mut field, None, EndBatch);
    for _ in 0..TextEdit::UNDO_LIMIT {
        apply(&mut field, None, Undo);
    }
    assert_eq!(field.edit.text(), "");
    assert!(!field.edit.revertible());
}

#[test]
fn session_end_finalizes_batch_and_composition_together() {
    let mut field = FieldEditor::new("a", false, 0, 1);
    apply(&mut field, Some(1), BeginBatch);
    apply(&mut field, Some(1), BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: "b",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        None,
        Compose {
            text: "日",
            cursor: 1,
        },
    );
    assert!(apply(&mut field, None, EndSession).committed);
    assert_eq!(field.edit.text(), "ab日");
    assert_eq!(field.batch_depth, 0);
    field.begin_session(&FixtureCharacters, 2).unwrap();
    apply(
        &mut field,
        Some(2),
        Commit {
            text: "!",
            cursor: 1,
        },
    );
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "ab日");
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "a");
}

#[test]
fn reset_and_undo_rebase_an_open_batch() {
    let mut field = FieldEditor::new("", false, 0, 0);
    apply(&mut field, None, BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: "old",
            cursor: 1,
        },
    );
    apply(&mut field, None, Reset("new"));
    assert!(!field.edit.revertible());
    apply(
        &mut field,
        None,
        Commit {
            text: "1",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        None,
        Commit {
            text: "2",
            cursor: 1,
        },
    );
    assert!(field.edit.revertible());
    assert!(!apply(&mut field, None, Undo).committed);
    assert_eq!(field.edit.text(), "new");
    apply(
        &mut field,
        None,
        Commit {
            text: "3",
            cursor: 1,
        },
    );
    apply(&mut field, None, EndBatch);
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "new");
    assert!(!field.edit.revertible());
}

#[test]
fn replacement_restores_batch_entry_rather_than_temporary_selection() {
    let mut field = FieldEditor::new("é!", false, 0, 0);
    apply(&mut field, None, BeginBatch);
    apply(&mut field, None, Select { start: 0, end: 1 });
    apply(
        &mut field,
        None,
        Replace {
            start: 0,
            end: 1,
            text: "e\u{301}",
            cursor: 1,
        },
    );
    apply(&mut field, None, EndBatch);
    assert_eq!(
        field.edit.text().encode_utf16().collect::<Vec<_>>(),
        [101, 769, 33]
    );
    apply(&mut field, None, Undo);
    assert_eq!(
        field.edit.text().encode_utf16().collect::<Vec<_>>(),
        [233, 33]
    );
    assert_eq!(field.edit.selection(), 2..2);
}

#[test]
fn redo_restores_the_entire_batch_and_directional_selection() {
    let mut field = FieldEditor::new("α", false, 0, 0);
    apply(&mut field, None, BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: "😀",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        None,
        Commit {
            text: "β",
            cursor: 1,
        },
    );
    apply(&mut field, None, Select { start: 4, end: 1 });
    apply(&mut field, None, EndBatch);
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "α");
    assert!(apply(&mut field, None, Redo).committed);
    assert_eq!(field.edit.text(), "α😀β");
    assert_eq!(field.edit.anchor(), 4);
    assert_eq!(field.edit.caret(), 1);
    assert!(!apply(&mut field, None, Redo).committed);
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "α");
}

#[test]
fn draft_cancellation_and_net_zero_batch_preserve_redo() {
    let mut field = FieldEditor::new("a", false, 0, 0);
    apply(
        &mut field,
        None,
        Commit {
            text: "b",
            cursor: 1,
        },
    );
    apply(&mut field, None, Undo);
    apply(
        &mut field,
        None,
        Compose {
            text: "仮",
            cursor: 1,
        },
    );
    assert!(!apply(&mut field, None, Redo).committed);
    apply(&mut field, None, Undo);
    apply(&mut field, None, BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: "c",
            cursor: 1,
        },
    );
    assert!(!field.edit.can_redo());
    apply(
        &mut field,
        None,
        DeleteSurrounding {
            before: 1,
            after: 0,
            keeping_composition: true,
        },
    );
    apply(&mut field, None, EndBatch);
    apply(&mut field, None, Redo);
    assert_eq!(field.edit.text(), "ab");
    apply(&mut field, None, Undo);
    apply(
        &mut field,
        None,
        Commit {
            text: "d",
            cursor: 1,
        },
    );
    assert!(!field.edit.can_redo());
    apply(&mut field, None, Undo);
    apply(&mut field, None, Reset("external"));
    assert!(!field.edit.can_redo());
}

#[test]
fn undo_and_redo_within_batch_rebase_the_next_commit() {
    let mut field = FieldEditor::new("", false, 0, 0);
    apply(&mut field, None, BeginBatch);
    apply(
        &mut field,
        None,
        Commit {
            text: "a",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        None,
        Commit {
            text: "b",
            cursor: 1,
        },
    );
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "");
    assert!(!apply(&mut field, None, Redo).committed);
    assert_eq!(field.edit.text(), "ab");
    apply(
        &mut field,
        None,
        Commit {
            text: "c",
            cursor: 1,
        },
    );
    apply(&mut field, None, EndBatch);
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "ab");
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "");
    apply(&mut field, None, Redo);
    apply(&mut field, None, Redo);
    assert_eq!(field.edit.text(), "abc");
}

#[test]
fn bounded_history_round_trip() {
    let mut edit = TextEdit::new("", 0, false);
    for _ in 0..=TextEdit::UNDO_LIMIT {
        edit.replace(&FixtureCharacters, "x", EditKind::Other)
            .unwrap();
    }
    for _ in 0..=TextEdit::UNDO_LIMIT {
        edit.undo();
    }
    assert_eq!(edit.text(), "x");
    for _ in 0..=TextEdit::UNDO_LIMIT {
        edit.redo();
    }
    assert_eq!(edit.length(), TextEdit::UNDO_LIMIT + 1);
    assert_eq!(edit.undo_depth(), TextEdit::UNDO_LIMIT);
    assert!(!edit.can_redo());
}

#[test]
fn equivalent_replacement_changes_units_and_can_be_undone() {
    let mut field = FieldEditor::new("\u{E9}", false, 0, 0);
    let result = apply(
        &mut field,
        None,
        Replace {
            start: 0,
            end: 1,
            text: "e\u{301}",
            cursor: 1,
        },
    );
    assert!(result.text_changed);
    assert_eq!(
        field.edit.text().encode_utf16().collect::<Vec<_>>(),
        [0x65, 0x301]
    );
    assert_eq!(field.edit.selection(), 2..2);
    assert_eq!(field.edit.undo_depth(), 1);
    assert!(apply(&mut field, None, Undo).text_changed);
    assert_eq!(field.edit.text().encode_utf16().collect::<Vec<_>>(), [0xE9]);
    assert_eq!(field.edit.selection(), 1..1);
}

#[test]
fn reset_distinguishes_identical_and_equivalent_text() {
    let mut field = FieldEditor::new("", false, 0, 0);
    apply(
        &mut field,
        None,
        Commit {
            text: "e\u{301}",
            cursor: 1,
        },
    );
    assert!(!apply(&mut field, None, Reset("e\u{301}")).changed());
    assert_eq!(field.edit.undo_depth(), 1);
    let reset = apply(&mut field, None, Reset("\u{E9}"));
    assert!(reset.text_changed);
    assert!(reset.selection_changed);
    assert_eq!(field.edit.length(), 1);
    assert_eq!(field.edit.undo_depth(), 0);
    assert_eq!(field.edit.selection(), 1..1);
}

#[test]
fn localized_digits_keep_the_suffix_and_undo_when_the_mark_ends_or_moves() {
    let mut field = FieldEditor::new("19", false, 4, 0);
    field.edit.allow = "[0-9]".into();
    apply(&mut field, None, Select { start: 1, end: 1 });
    apply(
        &mut field,
        None,
        Compose {
            text: "𝟚۳４",
            cursor: 1,
        },
    );
    assert_eq!(marked_text(&field), Some("𝟚۳４"));
    apply(&mut field, None, Select { start: 4, end: 3 });
    for moving in [false, true] {
        let mut field = field.clone();
        if moving {
            apply(&mut field, None, ComposeRegion { start: 5, end: 6 });
        } else {
            apply(&mut field, None, FinishComposition);
        }
        assert_eq!(field.edit.text(), "1239");
        assert_eq!(marked_text(&field), if moving { Some("9") } else { None });
        assert_eq!(field.edit.anchor(), 3);
        assert_eq!(field.edit.caret(), 2);
        apply(&mut field, None, FinishComposition);
        assert_eq!(field.edit.undo_depth(), 1);
        apply(&mut field, None, Undo);
        assert_eq!(field.edit.text(), "19");
        assert_eq!(field.edit.caret(), 1);
    }
}

#[test]
fn pinyin_preedit_exceeds_limit_until_commit() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    let composed = apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    assert!(composed.text_changed);
    assert!(composed.marked_changed);
    assert!(!composed.committed);
    assert_eq!(field.edit.text(), "abzhong");
    assert_eq!(marked_text(&field), Some("zhong"));
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        7
    );
    assert_eq!(field.edit.marked(), Some(2..7));
    assert_eq!(field.commit_count, 0);
    let committed = apply(
        &mut field,
        Some(1),
        Commit {
            text: "中",
            cursor: 1,
        },
    );
    assert!(committed.committed);
    assert_eq!(field.edit.text(), "ab中");
    assert!(field.edit.marked().is_none());
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        3
    );
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 3);
    assert_eq!(field.commit_count, 1);
}

#[test]
fn full_capacity_keeps_draft_visible_then_trims_on_finish() {
    let mut field = FieldEditor::new("a", false, 1, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "ni",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "ani");
    assert_eq!(marked_text(&field), Some("ni"));
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        3
    );
    assert_eq!(field.edit.undo_depth(), 0);
    let finished = apply(&mut field, Some(1), FinishComposition);
    assert!(finished.committed);
    assert_eq!(field.edit.text(), "a");
    assert!(field.edit.marked().is_none());
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        1
    );
    assert_eq!(field.edit.undo_depth(), 0);
    assert!(!field.edit.revertible());
}

#[test]
fn the_limit_and_undo_at_each_commit_path() {
    for path in 0..4 {
        let mut field = FieldEditor::new("ab", false, 3, 1);
        match path {
            0 => {
                apply(
                    &mut field,
                    Some(1),
                    Commit {
                        text: "zhong",
                        cursor: 1,
                    },
                );
            }
            1 => {
                apply(
                    &mut field,
                    Some(1),
                    Replace {
                        start: 2,
                        end: 2,
                        text: "zhong",
                        cursor: 1,
                    },
                );
            }
            _ => {
                apply(
                    &mut field,
                    Some(1),
                    Compose {
                        text: "zhong",
                        cursor: 1,
                    },
                );
                if path == 2 {
                    apply(&mut field, Some(1), FinishComposition);
                } else {
                    apply(
                        &mut field,
                        Some(1),
                        Commit {
                            text: "中",
                            cursor: 1,
                        },
                    );
                }
            }
        }
        assert_eq!(field.edit.text(), if path == 3 { "ab中" } else { "abz" });
        assert!(field.edit.marked().is_none());
        assert_eq!(
            field
                .edit
                .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
                .unwrap(),
            3
        );
        assert_eq!(field.edit.undo_depth(), 1);
        apply(&mut field, None, Undo);
        assert_eq!(field.edit.text(), "ab");
        assert_eq!(
            field
                .edit
                .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
                .unwrap(),
            2
        );
        assert!(field.edit.marked().is_none());
    }
}

#[test]
fn composing_over_selection_keeps_full_draft_then_commit_fits() {
    let mut field = FieldEditor::new("hello", false, 4, 1);
    apply(&mut field, Some(1), Select { start: 1, end: 4 });
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "ijk",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "hijko");
    assert_eq!(marked_text(&field), Some("ijk"));
    assert_eq!(field.edit.marked(), Some(1..4));
    apply(
        &mut field,
        Some(1),
        Commit {
            text: "XY",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "hXYo");
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 4);
    assert!(field.edit.marked().is_none());
}

#[test]
fn composing_in_the_middle_keeps_suffix_and_trims_on_finish() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    apply(&mut field, Some(1), Select { start: 1, end: 1 });
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "xyz",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "axyzb");
    assert_eq!(marked_text(&field), Some("xyz"));
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        4
    );
    apply(&mut field, Some(1), FinishComposition);
    assert_eq!(field.edit.text(), "axb");
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        2
    );
}

#[test]
fn empty_composing_cancels_over_limit_draft_without_undo() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "abzhong");
    assert!(
        !apply(
            &mut field,
            Some(1),
            Compose {
                text: "",
                cursor: 1
            }
        )
        .committed
    );
    assert_eq!(field.commit_count, 0);
    assert_eq!(field.edit.text(), "ab");
    assert!(field.edit.marked().is_none());
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        2
    );
    assert_eq!(field.edit.undo_depth(), 0);
}

#[test]
fn cursor_positions_stay_inside_untruncated_preedit() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.selection(), 7..7);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 0,
        },
    );
    assert_eq!(field.edit.text(), "abzhong");
    assert_eq!(field.edit.selection(), 2..2);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: -1,
        },
    );
    assert_eq!(field.edit.selection(), 1..1);
    let mut trailing = FieldEditor::new("ab!", false, 3, 1);
    apply(&mut trailing, Some(1), Select { start: 2, end: 2 });
    apply(
        &mut trailing,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 2,
        },
    );
    assert_eq!(trailing.edit.text(), "abzhong!");
    assert_eq!(marked_text(&trailing), Some("zhong"));
    assert_eq!(trailing.edit.selection(), 8..8);
}

#[test]
fn cjkcommit_fits_whole_characters() {
    let mut field = FieldEditor::new("あ", false, 2, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "にほん",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "あにほん");
    assert_eq!(marked_text(&field), Some("にほん"));
    apply(
        &mut field,
        Some(1),
        Commit {
            text: "日本",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "あ日");
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 2);
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        2
    );
}

#[test]
fn emoji_grapheme_preedit_is_not_split_before_commit() {
    let mut field = FieldEditor::new("a", false, 2, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "👍🏽x",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "a👍🏽x");
    assert_eq!(marked_text(&field), Some("👍🏽x"));
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 3);
    apply(
        &mut field,
        Some(1),
        Commit {
            text: "👨‍👩‍👧‍👦!",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "a👨‍👩‍👧‍👦");
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 2);
    assert_eq!(field.edit.length(), 1 + 11);
}

#[test]
fn combining_mark_joins_during_over_limit_preedit_and_commit() {
    let mut field = FieldEditor::new("e", false, 1, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "\u{301}x",
            cursor: 1,
        },
    );
    assert_eq!(
        field.edit.text().encode_utf16().collect::<Vec<_>>(),
        [0x65, 0x301, 0x78]
    );
    assert_eq!(marked_text(&field), Some("\u{301}x"));
    apply(&mut field, Some(1), FinishComposition);
    assert_eq!(
        field.edit.text().encode_utf16().collect::<Vec<_>>(),
        [0x65, 0x301]
    );
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 1);
    assert!(field.edit.marked().is_none());
}

#[test]
fn replace_text_after_over_limit_preedit_trims_then_replaces() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        Some(1),
        Replace {
            start: 0,
            end: 1,
            text: "x",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "xbz");
    assert!(field.edit.marked().is_none());
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 3);
}

#[test]
fn replace_text_keeps_its_target_when_the_preedit_is_trimmed() {
    let mut field = FieldEditor::new("abcd", false, 5, 1);
    apply(&mut field, Some(1), Select { start: 2, end: 2 });
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        Some(1),
        Replace {
            start: 7,
            end: 9,
            text: "x",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "abzx");
    assert!(field.edit.marked().is_none());
    assert_eq!(field.edit.selection(), 4..4);
}

#[test]
fn moving_the_composing_region_trims_the_preedit_it_leaves() {
    let mut field = FieldEditor::new("abcd", false, 5, 1);
    apply(&mut field, Some(1), Select { start: 2, end: 2 });
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    apply(&mut field, Some(1), ComposeRegion { start: 0, end: 7 });
    assert_eq!(field.edit.text(), "abzhongcd");
    assert_eq!(marked_text(&field), Some("abzhong"));
    apply(&mut field, Some(1), ComposeRegion { start: 7, end: 9 });
    assert_eq!(field.edit.text(), "abzcd");
    assert_eq!(marked_text(&field), Some("cd"));
    assert_eq!(field.edit.selection(), 3..3);
    apply(&mut field, Some(1), FinishComposition);
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 5);
}

#[test]
fn session_end_trims_over_limit_preedit() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    let ended = apply(&mut field, None, EndSession);
    assert!(ended.text_changed);
    assert!(ended.selection_changed);
    assert!(ended.marked_changed);
    assert!(ended.committed);
    assert_eq!(field.edit.text(), "abz");
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        3
    );
    assert!(field.edit.marked().is_none());
    assert!(!apply(&mut field, None, EndSession).changed());
    assert_eq!(field.commit_count, 1);
}

#[test]
fn updating_preedit_keeps_growing_past_the_limit() {
    let mut field = FieldEditor::new("", false, 2, 1);
    for step in ["n", "ni", "nih", "niha", "nihao"] {
        apply(
            &mut field,
            Some(1),
            Compose {
                text: step,
                cursor: 1,
            },
        );
        assert_eq!(field.edit.text(), step);
        assert_eq!(marked_text(&field), Some(step));
        assert_eq!(field.commit_count, 0);
    }
    apply(
        &mut field,
        Some(1),
        Commit {
            text: "你好",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "你好");
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 2);
}

#[test]
fn unlimited_field_keeps_committed_preedit() {
    let mut field = FieldEditor::new("ab", false, 0, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "abzhong");
    apply(&mut field, Some(1), FinishComposition);
    assert_eq!(field.edit.text(), "abzhong");
    assert!(field.edit.marked().is_none());
}

#[test]
fn composing_region_finish_trims_marked_overflow() {
    let mut field = FieldEditor::new("abcdef", false, 3, 1);
    apply(&mut field, Some(1), ComposeRegion { start: 0, end: 6 });
    assert_eq!(marked_text(&field), Some("abcdef"));
    apply(&mut field, Some(1), FinishComposition);
    assert_eq!(field.edit.text(), "abc");
    assert!(field.edit.marked().is_none());
    assert_eq!(
        field
            .edit
            .character_for_utf16(&FixtureCharacters, field.edit.caret(), false)
            .unwrap(),
        3
    );
}

#[test]
fn flag_emoji_commit_does_not_split_regional_indicators() {
    let mut field = FieldEditor::new("", false, 1, 1);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "riri",
            cursor: 1,
        },
    );
    assert_eq!(marked_text(&field), Some("riri"));
    apply(
        &mut field,
        Some(1),
        Commit {
            text: "🇯🇵",
            cursor: 1,
        },
    );
    assert_eq!(field.edit.text(), "🇯🇵");
    assert_eq!(count(&FixtureCharacters, field.edit.text()).unwrap(), 1);
    assert_eq!(field.edit.length(), 4);
}

#[test]
fn batch_commit_of_over_limit_preedit_is_one_undo_step() {
    let mut field = FieldEditor::new("ab", false, 3, 1);
    assert!(!apply(&mut field, Some(1), BeginBatch).rejected);
    apply(
        &mut field,
        Some(1),
        Compose {
            text: "zhong",
            cursor: 1,
        },
    );
    apply(
        &mut field,
        Some(1),
        Commit {
            text: "中",
            cursor: 1,
        },
    );
    assert!(apply(&mut field, Some(1), EndBatch).committed);
    assert_eq!(field.edit.text(), "ab中");
    assert_eq!(field.edit.undo_depth(), 1);
    apply(&mut field, None, Undo);
    assert_eq!(field.edit.text(), "ab");
}

#[path = "field_model_tests.rs"]
mod model;

#[test]
fn ascii_fast_paths_preserve_crlf_graphemes() {
    let mut edit = TextEdit::new("a\r\nb", 4, true);
    assert_eq!(edit.grapheme_boundary(&FixtureCharacters, 2, false), Ok(1));
    assert_eq!(edit.grapheme_boundary(&FixtureCharacters, 2, true), Ok(3));
    edit.replace(&FixtureCharacters, "cd", EditKind::Other)
        .unwrap();
    assert_eq!(edit.text(), "a\r\nbc");
    edit.reset("ab");
    edit.select(1, 1);
    edit.replace(&FixtureCharacters, "cdef", EditKind::Other)
        .unwrap();
    assert_eq!(edit.text(), "acdb");
}

#[path = "text_edit_tests.rs"]
mod text_edit;

#[test]
fn remarking_a_word_keeps_the_open_menu_copy_target() {
    for finish in [false, true] {
        let mut field = FieldEditor::new("one two", false, 0, 1);
        field.edit.select(0, 3);
        field.open_menu();
        apply(
            &mut field,
            Some(1),
            FieldInput::Compose {
                text: "one",
                cursor: 1,
            },
        );
        assert!(field.edit.selection().is_empty());
        if finish {
            apply(&mut field, Some(1), FieldInput::FinishComposition);
        }
        assert!(field.menu_open());
        use crate::controls::clipboard::{Clipboard, ClipboardCall, Permissions};
        let call = Clipboard::default().copy_from_menu(
            &mut field,
            Permissions {
                editable: true,
                exports: true,
                imports: true,
            },
            7,
        );
        assert_eq!(
            call,
            Some(ClipboardCall::Write {
                id: 1,
                text: "one".into()
            })
        );
        assert!(!field.menu_open());
    }
}
#[test]
fn typing_or_changing_the_mark_closes_the_menu() {
    for input in [
        FieldInput::Compose {
            text: "ones",
            cursor: 1,
        },
        FieldInput::Commit {
            text: "one",
            cursor: 1,
        },
    ] {
        let mut field = FieldEditor::new("one two", false, 0, 1);
        field.edit.select(0, 3);
        field.open_menu();
        apply(&mut field, Some(1), input);
        assert!(!field.menu_open());
    }
}

#[test]
fn every_pasted_line_break_starts_a_line() {
    for mark in ["\n", "\r", "\r\n", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
        let text = format!("one{mark}two");
        assert_eq!(super::clean(&text, true), "one\ntwo", "{mark:?}");
        assert_eq!(super::clean(&text, false), "onetwo", "{mark:?}");
    }
}
