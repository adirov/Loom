use super::*;

fn units(text: &str) -> isize {
    text.encode_utf16().count() as isize
}

#[test]
fn ranges_are_clamped_to_the_text() {
    assert_eq!(Span::new(3, 4).clamp(10), Span::new(3, 4));
    assert_eq!(Span::new(8, 9).clamp(10), Span::new(8, 2));
    assert_eq!(Span::new(10, 1).clamp(10), Span::new(10, 0));
    assert_eq!(Span::new(-4, 6).clamp(10), Span::new(0, 6));
    assert_eq!(Span::new(2, -1).clamp(10), Span::new(2, 0));
    assert_eq!(Span::new(NOT_FOUND, 3).clamp(10), Span::new(10, 0));
    assert_eq!(Span::new(0, 5).clamp(0), Span::new(0, 0));
    assert_eq!(Span::new(4, 2).clamp(-3), Span::new(0, 0));
    assert_eq!(Span::new(isize::MAX - 1, 9).clamp(isize::MAX), Span::new(isize::MAX - 1, 1));
}

#[test]
fn edits_join_into_one_waiting_range() {
    let first = record_edit(None, Span::new(10, 3), 3, 20);
    assert_eq!(first, Span::new(10, 3));
    let second = record_edit(Some(first), Span::new(2, 4), 2, 22);
    assert_eq!(second, Span::new(2, 13));
    assert_eq!(record_edit(Some(second), Span::new(0, 1), -10, 12), Span::new(0, 12));
    let later = record_edit(Some(Span::new(2, 4)), Span::new(10, 2), 2, 22);
    assert_eq!(later, Span::new(2, 10));
    assert_eq!(record_edit(Some(later), Span::new(8, 0), -15, 5), Span::new(2, 3));
    assert_eq!(record_edit(Some(Span::new(3, 2)), Span::new(3, 0), -9, 4), Span::new(0, 3));
    assert_eq!(record_edit(None, Span::new(0, 0), 0, 0), Span::new(0, 0));
    assert_eq!(record_edit(Some(Span::new(0, 0)), Span::new(0, 0), -4, 0), Span::new(0, 0));
}

#[test]
fn an_edit_at_either_end_of_the_text_stays_inside_it() {
    let length = units("ab");
    assert_eq!(record_edit(None, Span::new(length, 0), 0, length), Span::new(2, 0));
    assert_eq!(record_edit(None, Span::new(0, 5), 5, length), Span::new(0, 2));
    assert_eq!(record_edit(Some(Span::new(0, 1)), Span::new(length - 1, 1), 1, length), Span::new(0, 2));
    assert_eq!(record_edit(Some(Span::new(1, 1)), Span::new(0, 1), 1, length), Span::new(0, 2));
}

#[test]
fn a_correction_that_changes_the_length_moves_what_waits_after_it() {
    let waiting = Span::new(12, 5);
    assert_eq!(record_edit(Some(waiting), Span::new(4, 9), 6, 40), Span::new(4, 19));
    assert_eq!(record_edit(Some(waiting), Span::new(4, 2), -3, 40), Span::new(4, 10));
    assert_eq!(record_edit(Some(waiting), Span::new(14, 1), 3, 40), Span::new(12, 5));
    assert_eq!(adjusted_caret(20, &[4, 3, 9], 40), 26);
    assert_eq!(adjusted_caret(20, &[4, 9, 3], 40), 14);
}

#[test]
fn offsets_count_utf16_units_of_emoji_composed_and_right_to_left_text() {
    let text = "e\u{301} 👍🏽 שלום abc";
    let length = units(text);
    assert_eq!(length, 16);
    let emoji = Span::new(units("e\u{301} "), units("👍🏽"));
    assert_eq!(emoji, Span::new(3, 4));
    let hebrew = Span::new(emoji.end() + 1, units("שלום"));
    let mut rows = [SPELLING, 0, emoji.location, emoji.length, SPELLING, 0, hebrew.location, hebrew.length, SPELLING, 0, 13, 9];
    assert_eq!(classify(&mut rows, Some(hebrew.location + 2), length), (2, Some(hebrew)));
    assert_eq!(rows[..8], [SPELLING, 3, 4, 0, SPELLING, 13, 3, 0]);
    assert_eq!(record_edit(Some(hebrew), emoji, emoji.length - 1, length), Span::new(3, 12));
    assert!(!rechecks(hebrew, Span::new(hebrew.end(), 0)));
    assert!(rechecks(hebrew, Span::new(hebrew.end() + 1, 0)));
    assert_eq!(next(&[emoji.location, hebrew.location], Span::new(emoji.location, emoji.length)), Some(1));
}

#[test]
fn the_word_being_typed_is_skipped_and_grammar_details_are_placed_in_the_sentence() {
    let mut rows = [SPELLING, 0, 0, 4, SPELLING, 0, 8, 4, GRAMMAR, 20, 2, 3, GRAMMAR, 20, 7, 2, SPELLING, 0, 30, 10, GRAMMAR, 38, 0, 0];
    assert_eq!(classify(&mut rows, Some(10), 35), (4, Some(Span::new(8, 4))));
    assert_eq!(rows[..16], [SPELLING, 0, 4, 0, GRAMMAR, 22, 3, 0, GRAMMAR, 27, 2, 0, SPELLING, 30, 5, 0]);
    let mut ends = [SPELLING, 0, 0, 3, SPELLING, 0, 7, 3];
    assert_eq!(classify(&mut ends, Some(0), 10), (1, Some(Span::new(0, 3))));
    assert_eq!(classify(&mut [SPELLING, 0, 7, 3], Some(10), 10), (0, Some(Span::new(7, 3))));
    assert_eq!(classify(&mut [SPELLING, 0, 7, 3], None, 10), (1, None));
    assert_eq!(classify(&mut [SPELLING, 0, NOT_FOUND, 3, 9, 0, 1, 1], Some(2), 10), (0, None));
    assert_eq!(classify(&mut [], Some(0), 0), (0, None));
    assert_eq!(classify(&mut [SPELLING, 0, 0, 3], None, 0), (0, None));
}

#[test]
fn a_skipped_word_is_checked_again_once_the_caret_leaves_it() {
    let skipped = Span::new(5, 5);
    assert!(!rechecks(skipped, Span::new(5, 0)));
    assert!(!rechecks(skipped, Span::new(10, 0)));
    assert!(rechecks(skipped, Span::new(6, 2)));
    assert!(rechecks(skipped, Span::new(4, 0)));
    assert!(rechecks(skipped, Span::new(11, 0)));
    assert!(!rechecks(Span::new(0, 0), Span::new(0, 0)));
}

#[test]
fn marks_prefer_spelling() {
    assert_eq!([0, 1, 2, 3, 4, 6].map(mark), [0, SPELLING, GRAMMAR, SPELLING, 0, GRAMMAR]);
}

#[test]
fn the_next_misspelling_wraps_to_the_first() {
    let places = [5, 15];
    assert_eq!(next(&[], Span::new(0, 0)), None);
    assert_eq!(next(&places, Span::new(0, 0)), Some(0));
    assert_eq!(next(&places, Span::new(2, 3)), Some(0));
    assert_eq!(next(&places, Span::new(2, 4)), Some(1));
    assert_eq!(next(&places, Span::new(10, 0)), Some(1));
    assert_eq!(next(&places, Span::new(18, 2)), Some(0));
}

#[test]
fn typed_letters_choose_the_kinds_to_look_for() {
    let all = QUOTE | DASH | CORRECTION | REPLACEMENT;
    assert_eq!(typing_kinds(true, true, all), QUOTE | DASH);
    assert_eq!(typing_kinds(true, false, all), QUOTE | DASH);
    assert_eq!(typing_kinds(false, true, all), DASH | CORRECTION | REPLACEMENT);
    assert_eq!(typing_kinds(false, false, all), DASH);
    assert_eq!(typing_kinds(false, true, QUOTE), 0);
    assert_eq!(typing_kinds(true, true, QUOTE), QUOTE);
    assert_eq!(typing_kinds(false, true, CORRECTION), CORRECTION);
}

#[test]
fn substitutions_are_planned_from_the_end_without_overlaps() {
    let rows = [0, 9, 1, 1, 7, 2, 2, 4, 5, 3, 0, 3];
    let mut order = [usize::MAX; 6];
    assert_eq!(plan(&rows, 10, 1, &mut order), 2);
    assert_eq!(order[..2], [0, 1]);
    assert_eq!(plan(&[2, 0, 9, 3, 0, 9, 2, 0, 8], 10, 1, &mut order), 1);
    assert_eq!(order[0], 0);
    assert_eq!(plan(&[1, 4, 2, 1, 4, 2], 6, 1, &mut order), 1);
    assert_eq!(plan(&[2, 3, 0, 3, 3, 0, 0, 3, 1], 4, 1, &mut order), 3);
    assert_eq!(order[..3], [0, 1, 2]);
    assert_eq!(plan(&[0, 0, 1], 1, 1, &mut []), 0);
    assert_eq!(plan(&[], 0, 0, &mut order), 0);
    assert_eq!(plan(&[7, 0, 1], 1, 1, &mut order), 0);
}

#[test]
fn the_caret_follows_replacements_before_it() {
    assert_eq!(adjusted_caret(10, &[8, 2, 1, 2, 3, 5], 11), 11);
    assert_eq!(adjusted_caret(15, &[], 10), 10);
    assert_eq!(adjusted_caret(5, &[5, 2, 6], 20), 5);
    assert_eq!(adjusted_caret(5, &[3, 2, 0], 20), 3);
    assert_eq!(adjusted_caret(0, &[0, 0, 4], 4), 4);
}

#[test]
fn dots_stay_inside_the_word_and_under_the_baseline() {
    let mut places = [0.; 8];
    assert_eq!(dots([10., 30.], 14., [0., 20.], 0., 0., &mut places), (26., 5));
    assert_eq!(places, [0., 4., 8., 12., 16., 0., 0., 0.]);
    assert_eq!(dots([10., 20.], 14., [3., 9.5], 2., 100., &mut places), (117.5, 2));
    assert_eq!(places[..2], [5., 9.]);
    assert_eq!(dots([0., 20.], 10., [0., 2.], 0., 0., &mut places).1, 0);
    assert_eq!(dots([0., 20.], 10., [0., 20.], 0., 0., &mut []).1, 5);
    assert_eq!(dots([0., 20.], 10., [0., f64::INFINITY], 0., 0., &mut []).1, MOST_DOTS);
    assert_eq!(dots([0., 20.], 10., [f64::NAN, 9.], 0., 0., &mut []).1, 0);
    assert_eq!(dots([0., 20.], 10., [1e300, f64::INFINITY], 0., 0., &mut []).1, 1);
}
