use super::{
    field::TextEdit,
    field_display::{FieldGeometry, FieldSpot},
    field_geometry::{FieldBytes, FieldLayout, ShapedField},
    swift_max, swift_min,
};
use crate::model::Frame;
use loom_text_tools::{FieldRun, FieldTextRuns, Position};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpokenCharacter {
    pub x: f64,
    pub width: f64,
}

#[derive(Debug, PartialEq)]
pub struct SpokenLine {
    pub frame: Frame,
    pub characters: Vec<SpokenCharacter>,
}

pub struct SpokenSelection {
    pub anchor: Position,
    pub caret: Position,
}

pub struct FieldSpeech {
    pub runs: FieldTextRuns,
    pub lines: Vec<Option<SpokenLine>>,
    pub selection: Option<SpokenSelection>,
}

impl FieldSpeech {
    pub fn unseen(edit: &TextEdit, is_edited: bool) -> Option<Self> {
        let breaks = edit.text().match_indices('\n').map(|(at, _)| at + 1);
        let starts: Vec<_> = std::iter::once(0).chain(breaks).collect();
        Self::unplaced(edit, &starts, |_, _| false, None, is_edited)
    }

    fn unplaced(
        edit: &TextEdit,
        starts: &[usize],
        is_backwards: impl FnMut(usize, Range<usize>) -> bool,
        spot: Option<FieldSpot>,
        is_edited: bool,
    ) -> Option<Self> {
        let text = edit.text();
        if text.contains('\0') {
            return None;
        }
        let runs = FieldTextRuns::new(text, starts, is_backwards);
        let position = |unit| runs.position(unit, spot.filter(|spot| spot.offset == unit).map(|spot| spot.line));
        let selection = is_edited.then(|| SpokenSelection { anchor: position(edit.anchor()), caret: position(edit.caret()) });
        Some(Self { runs, lines: Vec::new(), selection })
    }
}

impl<S: ShapedField> FieldLayout<'_, S> {
    pub fn speech(&self, is_edited: bool) -> Option<FieldSpeech> {
        let FieldBytes::Plain { prefix } = self.bytes else { return None };
        let starts: Vec<_> = if self.edit.text().is_empty() && prefix == 0 {
            vec![0]
        } else {
            self.lines.iter().map(|line| line.start.saturating_sub(prefix)).collect()
        };
        let is_backwards = |line, bytes: Range<usize>| {
            is_edited && line < self.lines.len() && self.shape.is_backwards(line, prefix + bytes.start)
        };
        let mut speech = FieldSpeech::unplaced(self.edit, &starts, is_backwards, self.spot, is_edited)?;
        if is_edited {
            speech.lines = speech.runs.runs().map(|run| self.spoken_line(&run, prefix)).collect();
        }
        Some(speech)
    }

    fn spoken_line(&self, run: &FieldRun<'_>, prefix: usize) -> Option<SpokenLine> {
        let line = *self.lines.get(run.line)?;
        let (area, lead) = (self.placement.area, self.lead(line));
        let (y, height) = (self.placement.top + line.baseline - self.ascent, self.ascent + self.descent);
        if y >= area.y + area.height || y + height <= area.y {
            return None;
        }
        let end = (prefix + run.bytes.end).min(line.end);
        let start = (prefix + run.bytes.start).min(end);
        let edge = if self.edit.text().is_empty() {
            self.caret(0, None).x - lead
        } else {
            self.shape.glyph_x(run.line, start)
        };
        let span = |bytes: Range<usize>| {
            let mut span: Option<[f64; 2]> = None;
            if !bytes.is_empty() {
                self.shape.extents(run.line, bytes, |part| {
                    let [left, right] = span.unwrap_or([*part.start(), *part.end()]);
                    span = Some([swift_min(left, *part.start()), swift_max(right, *part.end())]);
                });
            }
            span.unwrap_or([edge; 2])
        };
        let [left, right] = span(start..end);
        if lead + left > area.x + area.width || lead + right < area.x {
            return None;
        }
        let mut byte = start;
        let characters = run.characters.iter().map(|&size| {
            let from = byte;
            byte += usize::from(size);
            if from >= end {
                return SpokenCharacter { x: right - left, width: 0. };
            }
            let own = span(from..byte);
            SpokenCharacter { x: if run.is_backwards { right - own[1] } else { own[0] - left }, width: own[1] - own[0] }
        });
        Some(SpokenLine { characters: characters.collect(), frame: Frame { x: lead + left, y, width: right - left, height } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::field_geometry::{Line, Placement};
    use std::ops::RangeInclusive;

    struct Shape(Range<usize>);
    impl ShapedField for Shape {
        fn glyph_x(&self, _: usize, byte: usize) -> f64 {
            byte as f64
        }
        fn byte_at(&self, _: usize, x: f64) -> usize {
            x.round() as usize
        }
        fn is_backwards(&self, _: usize, byte: usize) -> bool {
            self.0.contains(&byte)
        }
        fn extents(&self, _: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
            let place = |byte| (if self.0.contains(&byte) { self.0.start + self.0.end - 1 - byte } else { byte }) as f64;
            bytes.map(place).for_each(|x| emit(x..=x + 1.));
        }
    }

    fn told(text: &str, prefix: usize, lines: &[[usize; 2]], backwards: Range<usize>, spot: Option<usize>, select: Range<usize>) -> Option<FieldSpeech> {
        let mut edit = TextEdit::new(text, 0, true);
        edit.select(select.start, select.end);
        let area = Frame { x: 10., y: 0., width: 50., height: 20. };
        let lines: Vec<_> = lines.iter().enumerate().map(|(i, &[start, end])| Line { start, end, lead: 0., baseline: 6. + i as f64 * 8. }).collect();
        FieldLayout {
            edit: &edit,
            bytes: FieldBytes::Plain { prefix },
            shape: &Shape(backwards),
            lines: &lines,
            placement: Placement { area, clip: area, left: area.x, top: 0., hang: 0., text_width: 50., overflow: 0. },
            ascent: 6.,
            descent: 2.,
            hint_at_end: false,
            wraps: true,
            spot: spot.map(|line| FieldSpot { offset: edit.caret(), line, at_glyph: false }),
        }
        .speech(true)
    }

    fn frames(speech: &FieldSpeech) -> Vec<Option<[f64; 4]>> {
        speech.lines.iter().map(|line| line.as_ref().map(|line| [line.frame.x, line.frame.y, line.frame.width, line.frame.height])).collect()
    }

    fn characters(speech: &FieldSpeech, run: usize) -> Vec<[f64; 2]> {
        speech.lines[run].as_ref().unwrap().characters.iter().map(|character| [character.x, character.width]).collect()
    }

    #[test]
    fn each_line_tells_its_letters_and_the_caret_stays_on_its_line() {
        let speech = |spot| told("one two", 1, &[[0, 5], [5, 8]], 0..0, spot, 0..4).unwrap();
        let first = speech(None);
        assert_eq!(frames(&first), [Some([11., 0., 4., 8.]), Some([15., 8., 3., 8.])]);
        assert_eq!(characters(&first, 0), [[0., 1.], [1., 1.], [2., 1.], [3., 1.]]);
        assert_eq!(first.runs.runs().map(|run| run.words.to_vec()).collect::<Vec<_>>(), [vec![0], vec![0]]);
        let [first, held] = [first, speech(Some(0))].map(|speech| speech.selection.unwrap());
        assert_eq!((first.anchor, first.caret), (Position { run: 0, character: 0 }, Position { run: 1, character: 0 }));
        assert_eq!(held.caret, Position { run: 0, character: 4 });
    }

    #[test]
    fn letters_that_run_to_the_left_are_told_from_the_right() {
        let speech = told("abאבcd", 0, &[[0, 8]], 2..6, None, 0..0).unwrap();
        let runs: Vec<_> = speech.runs.runs().map(|run| (run.bytes.clone(), run.is_backwards, run.joins_previous)).collect();
        assert_eq!(runs, [(0..2, false, false), (2..6, true, true), (6..8, false, true)]);
        assert_eq!(frames(&speech), [Some([10., 0., 2., 8.]), Some([12., 0., 4., 8.]), Some([16., 0., 2., 8.])]);
        assert_eq!(characters(&speech, 1), [[0., 2.], [2., 2.]]);
    }

    #[test]
    fn a_line_out_of_sight_has_no_place_and_an_empty_field_has_an_empty_one() {
        let long = told("abcd", 0, &[[0, 1], [1, 2], [2, 3], [3, 4]], 0..0, None, 0..0).unwrap();
        assert_eq!(long.lines.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, true, false]);
        let empty = told("", 0, &[[0, 4], [4, 8]], 0..0, None, 0..0).unwrap();
        assert_eq!(frames(&empty), [Some([10., 0., 0., 8.])]);
        assert!(characters(&empty, 0).is_empty());
        assert!(told("a\0b", 0, &[[0, 3]], 0..0, None, 0..0).is_none());
    }

    #[test]
    fn a_field_out_of_sight_tells_its_lines_and_its_caret_without_places() {
        let mut edit = TextEdit::new("ab\n\ncd", 0, true);
        edit.select(1, 5);
        let told = FieldSpeech::unseen(&edit, true).unwrap();
        assert_eq!(told.runs.runs().map(|run| (run.line, run.bytes)).collect::<Vec<_>>(), [(0, 0..3), (1, 3..4), (2, 4..6)]);
        let selection = told.selection.unwrap();
        assert_eq!([selection.anchor, selection.caret], [Position { run: 0, character: 1 }, Position { run: 2, character: 1 }]);
        assert!(told.lines.is_empty());
        assert!(FieldSpeech::unseen(&edit, false).unwrap().selection.is_none());
    }
}
