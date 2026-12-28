use super::*;
use crate::controls::{
    caret_places::{CaretPlaces, Letter},
    field::{Grapheme, TextEdit},
    field_geometry::{Line, Placement},
};
use std::{
    borrow::Cow,
    ops::{Range, RangeInclusive},
};

struct Rules;

impl Characters for Rules {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let graphemes = loom_strings::characters(text).map(|cluster| Grapheme { bytes: cluster.len(), ..Grapheme::default() });
        Some(graphemes.collect())
    }
}

struct Monospace<'a> {
    lines: &'a [Line],
    letters: Vec<Letter>,
    right_to_left: bool,
}

impl ShapedField for Monospace<'_> {
    fn glyph_x(&self, line: usize, byte: usize) -> f64 {
        if self.right_to_left {
            return -100.0;
        }
        (byte - self.lines[line].start) as f64 * 10.0
    }
    fn byte_at(&self, line: usize, x: f64) -> usize {
        let line = self.lines[line];
        (line.start + (x / 10.0).round().max(0.0) as usize).min(line.end)
    }
    fn caret_places(&self, _: usize) -> Option<CaretPlaces> {
        (!self.letters.is_empty()).then(|| CaretPlaces::new(&self.letters, self.right_to_left, false))
    }
    fn is_right_to_left(&self, _: usize) -> bool {
        self.right_to_left
    }
    fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
        emit(self.glyph_x(line, bytes.start)..=self.glyph_x(line, bytes.end));
    }
}

const AREA: Frame = Frame { x: 8.0, y: 0.0, width: 100.0, height: 60.0 };

fn check(edit: &TextEdit, lines: &[Line], letters: Vec<Letter>, look: impl FnOnce(&FieldLayout<'_, Monospace<'_>>)) {
    let shape = Monospace { lines, right_to_left: letters.first().is_some_and(|letter| letter.rtl), letters };
    look(&FieldLayout {
        edit,
        bytes: FieldBytes::Plain { prefix: 0 },
        shape: &shape,
        lines,
        placement: Placement { area: AREA, clip: AREA, left: 8.0, top: 5.0, hang: 0.0, text_width: 100.0, overflow: 0.0 },
        ascent: 12.0,
        descent: 4.0,
        hint_at_end: false,
        wraps: edit.multiline,
        spot: None,
    });
}

fn line(start: usize, end: usize, index: usize) -> Line {
    Line { start, end, lead: 0.0, baseline: 13.0 + 18.0 * index as f64 }
}

#[test]
fn a_line_ends_before_its_break() {
    let edit = TextEdit::new("one\ntwo\nthree", 0, true);
    let lines = [line(0, 4, 0), line(4, 8, 1), line(8, 13, 2)];
    check(&edit, &lines, Vec::new(), |layout| {
        for ((x, y), found) in [((90.0, 6.0), (3, 0)), ((90.0, 24.0), (7, 1)), ((90.0, 42.0), (13, 2)), ((0.0, 500.0), (8, 2)), ((-50.0, -50.0), (0, 0)), ((22.0, 23.0), (5, 1))] {
            let spot = layout.spot_at(&Rules, Point { x, y }).unwrap();
            assert_eq!((spot.offset, spot.line), found, "{x} {y}");
        }
    });
}

#[test]
fn a_caret_leads_back_to_its_place() {
    let edit = TextEdit::new("one two three", 0, false);
    check(&edit, &[line(0, 13, 0)], Vec::new(), |layout| {
        for offset in 0..=13 {
            let caret = layout.caret(offset, None);
            assert_eq!(layout.spot_at(&Rules, Point { x: caret.x, y: 20.0 }).unwrap().offset, offset);
        }
    });
}

#[test]
fn a_letter_of_several_units_is_not_divided() {
    let edit = TextEdit::new("a\u{1F468}\u{200D}\u{1F469}b", 0, false);
    check(&edit, &[line(0, 13, 0)], Vec::new(), |layout| {
        let offsets: Vec<_> = (0..14).map(|byte| layout.spot_at(&Rules, Point { x: 8.0 + 10.0 * byte as f64, y: 20.0 }).unwrap().offset).collect();
        assert_eq!(offsets, [0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 6, 7]);
    });
}

#[test]
fn the_nearest_caret_is_taken_between_two_directions() {
    let edit = TextEdit::new("\u{5d0}\u{5d1}\u{5d2}", 0, false);
    let letters = (0..3).map(|i| Letter { start: i, end: i + 1, leading: 30.0 - 10.0 * i as f64, trailing: 20.0 - 10.0 * i as f64, rtl: true }).collect();
    check(&edit, &[line(0, 6, 0)], letters, |layout| {
        for (x, offset) in [(8.0, 3), (18.0, 2), (28.0, 1), (38.0, 0)] {
            assert_eq!(layout.spot_at(&Rules, Point { x, y: 20.0 }).unwrap().offset, offset, "{x}");
        }
    });
}

#[test]
fn the_selection_is_held_only_over_its_letters() {
    let mut edit = TextEdit::new("one two three", 0, false);
    edit.select(4, 7);
    check(&edit, &[line(0, 13, 0)], Vec::new(), |layout| {
        for (x, y, held) in [(48.0, 10.0, true), (77.0, 10.0, true), (78.0, 10.0, false), (47.0, 10.0, false), (60.0, 30.0, false)] {
            assert_eq!(layout.holds_selection(Point { x, y }), held, "{x} {y}");
        }
    });
    edit.select(12, 13);
    check(&edit, &[line(0, 13, 0)], Vec::new(), |layout| assert!(!layout.holds_selection(Point { x: 130.0, y: 10.0 })));
}
