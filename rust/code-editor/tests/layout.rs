use loom_code_editor::{CodeBuffer, CodeLayout, NsRange, Point, Rect, Syntax};

fn layout(text: &str, columns: f64) -> CodeLayout {
    CodeLayout::new(&CodeBuffer::new(text, Syntax::Loom), columns * 10.0, 10.0)
}

fn strings(layout: &CodeLayout) -> Vec<String> {
    layout.rows().iter().map(|row| layout.string(row.range.clone())).collect()
}

fn at(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn lines_wrap_after_a_word_and_long_words_break() {
    let wrapped = layout("one two three\nabcdefghijkl", 9.0);
    assert_eq!(strings(&wrapped), ["one two ", "three", "abcdefghi", "jkl"]);
    assert_eq!(wrapped.rows().iter().map(|row| row.line).collect::<Vec<_>>(), [1, 1, 2, 2]);
    assert_eq!(wrapped.rows().iter().map(|row| row.is_first).collect::<Vec<_>>(), [true, false, true, false]);
    assert_eq!(wrapped.height(), 76.0);
}

#[test]
fn empty_lines_and_a_trailing_newline_keep_their_rows() {
    assert_eq!(strings(&layout("", 100.0)), [""]);
    assert_eq!(strings(&layout("a\r\n\nb\n", 100.0)), ["a", "", "b", ""]);
}

#[test]
fn points_and_carets_agree() {
    let code = layout("one two three\nx", 9.0);
    assert_eq!(code.caret(8, 1), Rect::new(0.0, 19.0, 1.0, 19.0));
    assert_eq!(code.offset_at(at(14.0, 20.0)), 9);
    assert_eq!(code.offset_at(at(16.0, 20.0)), 10);
    assert_eq!(code.offset_at(at(500.0, 5.0)), 7);
    assert_eq!(code.offset_at(at(-5.0, -5.0)), 0);
    assert_eq!(code.offset_at(at(500.0, 500.0)), 15);
    assert_eq!(code.character_at(at(16.0, 20.0)), Some(9));
    assert_eq!(code.character_at(at(60.0, 20.0)), None);
    assert_eq!(code.character_at(at(0.0, 57.0)), None);
}

#[test]
fn tabs_and_wide_characters_take_their_columns() {
    let code = layout("\ta漢b", 100.0);
    assert_eq!((0..=4).map(|offset| code.x_of(offset, 0)).collect::<Vec<_>>(), [0.0, 40.0, 50.0, 70.0, 80.0]);
    assert_eq!(code.pieces(0).iter().map(|piece| piece.1).collect::<Vec<_>>(), [40.0, 50.0, 70.0]);
    assert_eq!(layout("  a b", 100.0).pieces(0).iter().map(|piece| piece.0.clone()).collect::<Vec<_>>(), [2..5]);
    assert_eq!(code.offset_at(at(62.0, 0.0)), 3);
}

#[test]
fn a_selection_marks_the_line_break_it_covers() {
    let code = layout("ab\ncd", 100.0);
    assert_eq!(
        code.frames(NsRange::new(1, 3), 0, 1, true),
        [Rect::new(10.0, 0.0, 15.0, 19.0), Rect::new(0.0, 19.0, 10.0, 19.0)]
    );
    assert_eq!(code.frames(NsRange::new(1, 3), 1, 1, true).len(), 1);
    assert_eq!(code.frames(NsRange::new(1, 1), 0, 1, false), [Rect::new(10.0, 0.0, 10.0, 19.0)]);
}

#[test]
fn unicode_17_emoji_presentation_scalars_are_wide() {
    for emoji in ['\u{1F6D8}', '\u{1FA8A}', '\u{1FA8E}', '\u{1FAC8}', '\u{1FACD}', '\u{1FAEA}', '\u{1FAEF}'] {
        let text = format!("{emoji}a");
        let code = layout(&text, 100.0);
        assert_eq!(code.x_of(2, 0), 20.0, "U+{:04X}", u32::from(emoji));
        assert_eq!(code.x_of(3, 0), 30.0, "U+{:04X}", u32::from(emoji));
    }
}
