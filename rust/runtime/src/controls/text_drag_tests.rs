use super::*;
use crate::controls::{
    field::Grapheme,
    field_geometry::{Line, Placement},
    keyboard::{COMMAND, OPTION},
};
use std::ops::RangeInclusive;

struct Rules;

impl Characters for Rules {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let graphemes = loom_strings::characters(text).map(|cluster| Grapheme { bytes: cluster.len(), ..Grapheme::default() });
        Some(graphemes.collect())
    }
}

struct Monospace;

impl ShapedField for Monospace {
    fn glyph_x(&self, _: usize, byte: usize) -> f64 {
        byte as f64 * 10.0
    }
    fn byte_at(&self, _: usize, x: f64) -> usize {
        ((x / 10.0).round().max(0.0) as usize).min(13)
    }
    fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
        emit(self.glyph_x(line, bytes.start)..=self.glyph_x(line, bytes.end));
    }
}

const LINE: Line = Line { start: 0, end: 13, lead: 0.0, baseline: 12.0 };

fn layout(edit: &TextEdit) -> FieldLayout<'_, Monospace> {
    let area = Frame { x: 0.0, y: 0.0, width: 100.0, height: 16.0 };
    FieldLayout {
        edit,
        bytes: FieldBytes::Plain { prefix: 0 },
        shape: &Monospace,
        lines: &[LINE],
        placement: Placement { area, clip: area, left: 0.0, top: 0.0, hang: 0.0, text_width: 130.0, overflow: 0.0 },
        ascent: 12.0,
        descent: 4.0,
        hint_at_end: false,
        wraps: false,
        spot: None,
    }
}

const NOTE: InstanceId = InstanceId(1);
const OTHER: InstanceId = InstanceId(2);

fn spot(offset: usize) -> FieldSpot {
    FieldSpot { offset, line: 0, at_glyph: true }
}

fn note(text: &str, selected: Range<usize>) -> TextEdit {
    let mut edit = TextEdit::new(text, 0, true);
    edit.select(selected.start, selected.end);
    edit
}

fn drag(edit: &TextEdit) -> TextDrag {
    TextDrag::new(NOTE, spot(1), Point { x: 10.0, y: 10.0 }, edit)
}

#[test]
fn a_plain_press_on_the_selection_holds_the_text() {
    let edit = TextEdit::new("one two three", 0, false);
    let begin = |edit: &TextEdit, bytes, x, clicks, modifiers| {
        let (layout, at) = (FieldLayout { bytes, ..layout(edit) }, Point { x, y: 8.0 });
        TextDrag::begin(NOTE, &layout, &Rules, at, at, clicks, modifiers).unwrap().map(|drag| drag.pressed().offset)
    };
    let plain = || FieldBytes::Plain { prefix: 0 };
    assert_eq!(begin(&edit, plain(), 12.0, 1, 0), None);
    let mut edit = edit;
    edit.select(0, 4);
    assert_eq!(begin(&edit, plain(), 12.0, 1, 0), Some(1));
    assert_eq!(begin(&edit, plain(), 12.0, 1, COMMAND), Some(1));
    assert_eq!(begin(&edit, plain(), 12.0, 1, SHIFT), None);
    assert_eq!(begin(&edit, plain(), 12.0, 2, 0), None);
    assert_eq!(begin(&edit, plain(), 52.0, 1, 0), None);
    let dots: Vec<_> = (1..14).collect();
    assert_eq!(begin(&edit, FieldBytes::Secure { grapheme_ends: &dots }, 12.0, 1, 0), None);
}

#[test]
fn a_field_moves_on_until_its_end() {
    let mut edit = TextEdit::new("one two three", 0, false);
    edit.select(0, 4);
    let (mut drag, mut viewport, mut layout) = (drag(&edit), FieldViewport::default(), layout(&edit));
    let edge = Point { x: 97.0, y: 8.0 };
    for (now, shift, next) in [(0.0, 9.0, Some(0.05)), (1.0, 18.0, Some(1.05)), (2.0, 27.0, Some(2.05)), (3.0, 32.0, Some(3.05)), (4.0, 32.0, None)] {
        drag.scroll(&mut layout, &mut viewport, edge, now);
        assert_eq!((viewport.shift, layout.placement.left, drag.scrolls_at()), (shift, -shift, next));
    }
    drag.scroll(&mut layout, &mut viewport, Point { x: 2.0, y: 8.0 }, 5.0);
    assert_eq!((viewport.shift, drag.scrolls_at()), (22.0, Some(5.05)));
    drag.leave(edge, 0);
    assert_eq!(drag.scrolls_at(), None);
}

#[test]
fn three_points_take_the_text_along() {
    let mut drag = drag(&note("one two three", 0..4));
    assert!(!drag.lift(Point { x: 12.0, y: 12.0 }));
    assert!(drag.lift(Point { x: 13.0, y: 10.0 }));
    assert!(drag.lift(Point { x: 10.0, y: 10.0 }));
    assert_eq!((drag.text(), drag.label(), drag.pressed().offset), ("one ", "one ", 1));
}

#[test]
fn the_label_is_one_short_line() {
    assert_eq!(drag(&note("one\r\ntwo\nthree", 0..14)).label(), "one two three");
    let family = "\u{1F468}\u{200D}\u{1F469}";
    for (count, end) in [(60, ""), (61, "\u{2026}")] {
        let text = family.repeat(count);
        assert_eq!(drag(&note(&text, 0..count * 5)).label(), family.repeat(60) + end);
    }
}

#[test]
fn its_own_field_moves_and_another_one_copies() {
    let mut drag = drag(&note("one two three", 0..4));
    let own = |offset| Some(Landing { field: NOTE, spot: spot(offset) });
    let other = Some(Landing { field: OTHER, spot: spot(2) });
    for (landing, modifiers, cursor, moved) in [
        (own(8), 0, CursorName::Arrow, Some(0..4)),
        (own(8), SHIFT, CursorName::Arrow, Some(0..4)),
        (own(8), COMMAND, CursorName::DragCopy, None),
        (own(8), OPTION, CursorName::DragCopy, None),
        (own(0), 0, CursorName::Arrow, Some(0..4)),
        (own(4), 0, CursorName::Arrow, Some(0..4)),
        (own(2), 0, CursorName::Arrow, None),
        (own(2), COMMAND, CursorName::Arrow, None),
        (other, 0, CursorName::DragCopy, None),
        (None, 0, CursorName::OperationNotAllowed, None),
    ] {
        drag.leave(Point { x: 30.0, y: 10.0 }, modifiers);
        landing.into_iter().for_each(|landing| drag.aim(landing));
        assert_eq!((drag.cursor(), drag.moved()), (cursor, moved), "{landing:?} {modifiers}");
        let is_inside = landing.is_some_and(|landing| landing.field == NOTE && landing.spot.offset == 2);
        assert_eq!(drag.landing(), landing.filter(|_| !is_inside));
    }
}

#[test]
fn a_changed_field_ends_the_drag() {
    let mut edit = note("one two three", 0..4);
    let drag = drag(&edit);
    assert!(drag.is_current(Some((NOTE, &edit))));
    assert!(!drag.is_current(Some((OTHER, &edit))));
    assert!(!drag.is_current(None));
    edit.select(0, 3);
    assert!(!drag.is_current(Some((NOTE, &edit))));
}

#[test]
fn a_field_is_pulled_in_a_band_at_its_edges() {
    let area = Frame { x: 10.0, y: 20.0, width: 100.0, height: 40.0 };
    for ((x, y), pulled) in [((60.0, 40.0), (0.0, 0.0)), ((13.0, 40.0), (-9.0, 0.0)), ((107.0, 40.0), (9.0, 0.0)), ((60.0, 24.0), (0.0, -6.0)), ((60.0, 59.0), (0.0, 9.0)), ((22.0, 30.0), (0.0, 0.0)), ((98.0, 50.0), (0.0, 0.0))] {
        assert_eq!(pull(Point { x, y }, area), Point { x: pulled.0, y: pulled.1 });
    }
}

#[test]
fn a_search_takes_lines_as_words() {
    let drop = |text: &str, raw: &str, is_search| {
        let edit = TextEdit::new(text, 0, false);
        dropped(&edit, &Rules, raw, 0, None, is_search).unwrap().map(|edit| (edit.text().to_owned(), edit.selection()))
    };
    assert_eq!(drop("abc", "one\r\ntwo\nthree ", true), Some(("one two three abc".to_owned(), 0..14)));
    assert_eq!(drop("", " ", true), None);
    assert_eq!(drop("", " ", false), Some((" ".to_owned(), 0..1)));
}

#[test]
fn a_move_is_one_step_to_undo() {
    let edit = note("one two three", 0..4);
    let mut moved = dropped(&edit, &Rules, "one ", 8, Some(0..4), false).unwrap().unwrap();
    assert_eq!((moved.text(), moved.selected(), moved.undo_depth()), ("two one three", "one ", 1));
    moved.undo();
    assert_eq!((moved.text(), moved.selection()), ("one two three", 0..4));
}

#[test]
fn flattened_and_affix_replace_bare_carriage_returns() {
    assert_eq!(flattened("a\rb"), "a b");
    assert_eq!(flattened("a\r\nb\nc"), "a b c");
    assert_eq!(crate::controls::field_label::affix("a\rb", false), "a b");
    assert_eq!(crate::controls::field_label::affix("a\rb", true), "a\rb");
}
