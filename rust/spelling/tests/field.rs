use loom_spelling::{Edited, FieldSpelling};
use std::{ops::Range, time::Duration};

fn range(text: &str) -> Range<usize> {
    let (start, end) = text.split_once('-').unwrap();
    start.parse().unwrap()..end.parse().unwrap()
}

#[test]
fn the_marks_of_a_field_are_those_of_swift_after_any_edits() {
    let field = || FieldSpelling::with_longest_turn(Duration::MAX);
    let mut spelling = field();
    for line in include_str!("fixtures/field.txt").lines() {
        if line == "field" {
            spelling = field();
            continue;
        }
        let [text, selection, seen, revision, flags, marks] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let letters: Vec<_> = text.encode_utf16().collect();
        let [is_typing, is_composing, is_left, is_pending, waits] = flags.chars().map(|flag| flag == '1').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let edit = Edited { letters: &letters, selection: range(selection), is_typing, is_composing, is_left };
        let revision = revision.parse().unwrap();
        spelling.update(edit, revision, range(seen), |word, found| {
            if (word.range.len() + revision) % 3 == 1 {
                found.push(word.range.clone());
            }
        });
        assert_eq!(spelling.marks(), marks.split_terminator(' ').map(range).collect::<Vec<_>>(), "{line}");
        assert_eq!([spelling.is_pending(), spelling.waits_in(0..10)], [is_pending, waits], "{line}");
    }
}
