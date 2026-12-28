use loom_runtime::{
    controls::{
        field::TextEdit,
        field_geometry::{FieldBytes, FieldLayout, Line, Placement, ShapedField},
    },
    model::Frame,
};
use std::ops::{Range, RangeInclusive};

struct Letter {
    bytes: Range<usize>,
    left: f64,
    right: f64,
    is_backwards: bool,
}

struct Shape(Vec<Vec<Letter>>);

impl Shape {
    fn letter(&self, line: usize, byte: usize) -> Option<&Letter> {
        self.0[line].iter().find(|letter| letter.bytes.contains(&byte))
    }
}

impl ShapedField for Shape {
    fn glyph_x(&self, line: usize, byte: usize) -> f64 {
        let end = self.0[line].iter().map(|letter| letter.right).fold(0., f64::max);
        self.letter(line, byte).map_or(end, |letter| if letter.is_backwards { letter.right } else { letter.left })
    }

    fn byte_at(&self, _: usize, _: f64) -> usize {
        unreachable!()
    }

    fn is_backwards(&self, line: usize, byte: usize) -> bool {
        self.letter(line, byte).is_some_and(|letter| letter.is_backwards)
    }

    fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
        let shared = |letter: &&Letter| letter.bytes.start < bytes.end && bytes.start < letter.bytes.end;
        self.0[line].iter().filter(shared).for_each(|letter| emit(letter.left..=letter.right));
    }
}

fn numbers(text: &str) -> Vec<f64> {
    text.split_terminator(' ').map(|number| number.parse().unwrap()).collect()
}

fn frame(text: &str) -> Frame {
    let [x, y, width, height] = numbers(text)[..] else { panic!("{text}") };
    Frame { x, y, width, height }
}

#[test]
fn the_letters_of_a_field_are_told_where_swift_tells_them() {
    let recording = include_str!("fixtures/field-speech.txt").replace("\r\n", "\n");
    for told in recording.split_terminator("end\n") {
        let rows: Vec<Vec<_>> = told.lines().map(|line| line.split('|').collect()).collect();
        let named = |name: &str| rows.iter().filter(|row| row[0] == name).map(|row| row[1..].to_vec()).collect::<Vec<_>>();
        let [text, prefix, area, left, top] = named("field")[0][..] else { panic!("{told}") };
        let (mut lines, mut letters) = (Vec::new(), Vec::new());
        for row in named("line") {
            let [start, end] = [row[0], row[1]].map(|byte| byte.parse().unwrap());
            let [lead, baseline] = [row[2], row[3]].map(|number| number.parse().unwrap());
            lines.push(Line { start, end, lead, baseline });
            letters.push(row[4].split_terminator(',').map(|letter| {
                let [start, end, left, right, backwards] = numbers(letter)[..] else { panic!("{told}") };
                Letter { bytes: start as usize..end as usize, left, right, is_backwards: backwards == 1. }
            }).collect());
        }
        let (area, left) = (frame(area), left.parse().unwrap());
        let edit = TextEdit::new(&text.replace('/', "\n"), 0, true);
        let speech = FieldLayout {
            edit: &edit,
            bytes: FieldBytes::Plain { prefix: prefix.parse().unwrap() },
            shape: &Shape(letters),
            lines: &lines,
            placement: Placement { area, clip: area, left, top: top.parse().unwrap(), hang: 0., text_width: area.width, overflow: 0. },
            ascent: 6.,
            descent: 2.,
            hint_at_end: false,
            wraps: true,
            spot: None,
        }
        .speech(true)
        .unwrap();
        let said: Vec<_> = speech.runs.runs().zip(&speech.lines).map(|(run, line)| {
            let place = line.as_ref().map(|line| (line.frame, line.characters.iter().map(|c| vec![c.x, c.width]).collect::<Vec<_>>()));
            (run.line, run.bytes.clone(), run.is_backwards, place)
        }).collect();
        let expected: Vec<_> = named("run").iter().map(|row| {
            let [line, start, end] = [row[0], row[1], row[2]].map(|number| number.parse().unwrap());
            let place = (row[4] != "-").then(|| (frame(row[4]), row[5].split_terminator(',').map(numbers).collect()));
            (line, start..end, row[3] == "1", place)
        }).collect();
        assert_eq!(said, expected, "{told}");
    }
}
