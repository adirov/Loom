use loom_runtime::{
    controls::{
        Point,
        caret_places::{CaretPlaces, Letter},
        editing::{Caret, PageMetrics, TextGeometry},
    },
    model::Frame,
};
use std::{collections::BTreeMap, ops::Range};

const HEIGHT: f64 = 10.;

#[derive(Clone)]
struct Line {
    units: Range<usize>,
    right_to_left: bool,
    letters: Vec<Letter>,
    places: Option<CaretPlaces>,
}

#[derive(Clone)]
pub struct Lines {
    lines: Vec<Line>,
    characters: Vec<usize>,
}

impl Line {
    fn read(text: &str, characters: &[usize]) -> Self {
        let (right_to_left, runs) = text
            .strip_prefix("rtl ")
            .map_or((false, text), |runs| (true, runs));
        let mut letters = Vec::new();
        let mut units = usize::MAX..0;
        let mut two_way = right_to_left;
        for run in runs.split(' ') {
            let rtl = run.contains('<');
            two_way |= rtl;
            let (from, to) = run.split_once(['<', '>']).unwrap();
            let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
            let range = from.min(to)..from.max(to);
            units = units.start.min(range.start)..units.end.max(range.end);
            let mut found: Vec<_> = characters
                .windows(2)
                .filter(|pair| range.start <= pair[0] && pair[1] <= range.end)
                .collect();
            if rtl {
                found.reverse();
            }
            for pair in found {
                let x = letters.len() as f64;
                let (leading, trailing) = if rtl { (x + 1., x) } else { (x, x + 1.) };
                letters.push(Letter {
                    start: pair[0],
                    end: pair[1],
                    leading,
                    trailing,
                    rtl,
                });
            }
        }
        letters.sort_by_key(|letter| letter.start);
        let end = characters[characters.len() - 1];
        Self {
            units: units.start.min(end)..units.end.min(end),
            right_to_left,
            places: two_way.then(|| CaretPlaces::new(&letters, right_to_left, false)),
            letters,
        }
    }
}

impl Lines {
    pub fn new(text: &str, measured: &BTreeMap<String, String>) -> Self {
        let mut characters = vec![0];
        for character in loom_strings::characters(text) {
            characters.push(characters[characters.len() - 1] + character.encode_utf16().count());
        }
        let mut lines: Vec<_> = (0..)
            .map_while(|line| measured.get(&format!("line.{line}")))
            .map(|line| Line::read(line, &characters))
            .collect();
        if lines.is_empty() {
            let end = characters[characters.len() - 1];
            lines.push(Line::read(&format!("0>{end}"), &characters));
        }
        Self { lines, characters }
    }

    pub fn unwrapped(text: &str) -> Self {
        let mut start = 0;
        let mut measured = BTreeMap::new();
        for (row, line) in text.split('\n').enumerate() {
            let end = start + line.encode_utf16().count();
            measured.insert(format!("line.{row}"), format!("{start}>{end}"));
            start = end + 1;
        }
        Self::new(text, &measured)
    }

    pub fn rows(&self) -> impl Iterator<Item = (Range<usize>, &[Letter], bool)> {
        self.lines
            .iter()
            .map(|line| (line.units.clone(), &*line.letters, line.right_to_left))
    }

    pub fn is_two_way(&self) -> bool {
        self.lines.iter().any(|line| line.places.is_some())
    }

    fn column(&self, unit: usize) -> usize {
        self.characters.partition_point(|at| *at < unit)
    }

    pub fn place(&self, caret: Caret) -> (usize, usize) {
        let row = self
            .lines
            .iter()
            .rposition(|line| line.units.start + usize::from(caret.upstream) <= caret.index)
            .unwrap_or(0);
        let line = &self.lines[row];
        match line
            .places
            .as_ref()
            .and_then(|places| places.place(caret.index))
        {
            Some(place) => (row, place.x as usize),
            None => (
                row,
                self.column(caret.index) - self.column(line.units.start),
            ),
        }
    }

    pub fn shown(&self, caret: Caret) -> Option<(usize, usize)> {
        let plain = self.lines.len() == 1 && self.lines[0].places.is_none();
        (!plain).then(|| self.place(caret))
    }
}

impl TextGeometry for Lines {
    fn right_to_left(&self, at: usize) -> bool {
        let row = self
            .place(Caret {
                index: at,
                upstream: false,
            })
            .0;
        self.lines[row].right_to_left
    }

    fn visual_step(&self, from: Caret, right: bool) -> Option<Caret> {
        let (row, x) = self.place(from);
        let places = self.lines[row].places.as_ref()?;
        let next = places.stop(Some(from.index), x as f64, right);
        Some(next.map_or(from, |place| Caret {
            index: place.unit,
            upstream: false,
        }))
    }

    fn line(&self, at: Caret) -> Range<usize> {
        self.lines[self.place(at).0].units.clone()
    }

    fn caret(&self, at: Caret) -> Frame {
        let (row, column) = self.place(at);
        Frame {
            x: column as f64,
            y: row as f64 * HEIGHT,
            width: 1.,
            height: HEIGHT,
        }
    }

    fn closest(&self, point: Point) -> Caret {
        let end = self.characters.len() - 1;
        if point.y < 0. {
            return Caret::default();
        }
        let row = (point.y / HEIGHT) as usize;
        let Some(line) = self.lines.get(row) else {
            return Caret {
                index: self.characters[end],
                upstream: false,
            };
        };
        let column = (self.column(line.units.start) + point.x as usize).min(end);
        let index = self.characters[column].min(line.units.end);
        let wraps = self
            .lines
            .get(row + 1)
            .is_some_and(|next| next.units.start == index);
        Caret {
            index,
            upstream: wraps,
        }
    }

    fn metrics(&self) -> PageMetrics {
        let height = self.lines.len() as f64 * HEIGHT;
        PageMetrics {
            used_height: height,
            visible_height: height,
            line_height: HEIGHT,
        }
    }
}
