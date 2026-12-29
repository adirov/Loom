use loom_motion::letter_morph::{MAX_LETTERS, band_groups, changed_lines, is_same_offset};
use loom_text_tools::{Kind, clusters, window};
use std::ops::Range;

type Span = Range<usize>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub x: f64,
    pub baseline: f64,
    pub ascent: f64,
    pub descent: f64,
    pub is_mixed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub scale: f64,
    pub outset: [f64; 2],
}

#[derive(Clone, Copy)]
pub struct Side<'a> {
    pub units: &'a [u16],
    pub lines: &'a [Line],
    pub carets: &'a [f64],
    pub raster: Raster,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub redrawn: [Span; 2],
    pub lines: [Span; 2],
    pub is_whole: bool,
    window: [Span; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Kept,
    Uncovered,
    Old,
    New,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub place: Place,
    pub left: usize,
    pub right: usize,
    pub top: usize,
    pub bottom: usize,
    pub from: [f64; 2],
}

fn pixel(value: f64, limit: usize) -> usize {
    value.round().max(0.).min(limit as f64) as usize
}

impl Slice {
    pub fn frame(&self, raster: &Raster) -> [f64; 4] {
        let size = |pixels: usize| pixels as f64 / raster.scale;
        let [x, y] = raster.outset;
        [size(self.left) - x, size(self.top) - y, size(self.right - self.left), size(self.bottom - self.top)]
    }

    pub fn contents(&self, raster: &Raster) -> [f64; 4] {
        let [width, height] = [raster.width as f64, raster.height as f64];
        let [left, top] = [self.left as f64 / width, self.top as f64 / height];
        [left, top, (self.right - self.left) as f64 / width, (self.bottom - self.top) as f64 / height]
    }
}

impl Side<'_> {
    pub fn is_valid(&self) -> bool {
        let mut end = 0;
        self.lines.iter().all(|line| {
            let is_next = end <= line.start && line.start <= line.end;
            end = line.end;
            is_next
        }) && end <= self.units.len()
    }

    fn ranges(&self) -> Vec<Span> {
        self.lines.iter().map(|line| line.start..line.end).collect()
    }

    fn cut(&self, line: usize) -> usize {
        let (above, below) = (&self.lines[line], &self.lines[line + 1]);
        let y = (above.baseline + above.descent + below.baseline - below.ascent) / 2. + self.raster.outset[1];
        pixel(y * self.raster.scale, self.raster.height)
    }

    fn top(&self, line: usize, after: usize) -> usize {
        if line == 0 { 0 } else { after.max(self.cut(line - 1)) }
    }

    fn bottom(&self, line: usize, top: usize) -> usize {
        if line + 1 == self.lines.len() { self.raster.height } else { top.max(self.cut(line)) }
    }

    fn band(&self, place: Place, top: usize, bottom: usize) -> Slice {
        Slice { place, left: 0, right: self.raster.width, top, bottom, from: [0.; 2] }
    }

    fn bands(&self, place: Place, lines: &Span) -> Vec<Slice> {
        if lines.is_empty() {
            return Vec::new();
        }
        let mut edges = vec![self.top(lines.start, 0)];
        for line in lines.start..lines.end - 1 {
            let cut = self.cut(line);
            if cut > edges[edges.len() - 1] && cut < self.raster.height {
                edges.push(cut);
            }
        }
        let last = edges[edges.len() - 1];
        let end = self.bottom(lines.end - 1, last);
        if end > last {
            edges.push(end);
        }
        band_groups(0..edges.len() - 1).map(|band| self.band(place, edges[band.start], edges[band.end])).collect()
    }

    fn caret(&self, line: usize, unit: usize) -> f64 {
        self.carets.get(unit + line).copied().unwrap_or_default()
    }

    fn edge(&self, line: usize, unit: usize, space: usize) -> usize {
        let x = (self.caret(line, unit) + self.caret(line, space)) / 2.;
        pixel((self.lines[line].x + x + self.raster.outset[0]) * self.raster.scale, self.raster.width)
    }
}

impl Edit {
    pub fn new(old: &Side<'_>, new: &Side<'_>, keeps_lines: bool) -> Self {
        let all = [old, new].map(|side| 0..side.units.len());
        if !keeps_lines {
            let lines = [old, new].map(|side| 0..side.lines.len());
            return Self { redrawn: all.clone(), lines, is_whole: true, window: all };
        }
        let found = window(old.units, new.units, true);
        let lines = changed_lines(&old.ranges(), &new.ranges(), [&found.old, &found.new]);
        let [a, b] = [&old.lines[lines[0].clone()], &new.lines[lines[1].clone()]];
        let is_whole = a.iter().chain(b).any(|line| line.is_mixed);
        let window = [found.old, found.new];
        let start = window[0].start;
        let redrawn = if is_whole {
            [a, b].map(|lines| lines.first().zip(lines.last()).map_or(start..start, |(first, last)| first.start..last.end))
        } else {
            window.clone()
        };
        Self { redrawn, lines, is_whole, window }
    }

    pub fn slices(&self, old: &Side<'_>, new: &Side<'_>, shift: [f64; 2]) -> Option<Vec<Slice>> {
        let mut slicer = Slicer::new(self, old, new, shift);
        let [a, b] = &self.lines;
        slicer.keep_lines(0, 0, a.start);
        if self.is_whole {
            if !b.is_empty() {
                slicer.uncover(b.start, b.end - 1);
            }
        } else {
            let words = clusters(new.units, 0..new.units.len());
            for line in b.clone() {
                slicer.keep_parts(line, &words)?;
            }
        }
        slicer.keep_lines(a.end, b.end, new.lines.len() - b.end);
        Some([slicer.kept, slicer.uncovered].concat())
    }

    pub fn bands(&self, old: &Side<'_>, new: &Side<'_>, shift: [f64; 2]) -> Vec<Slice> {
        let [a, b] = &self.lines;
        let changed = new.bands(Place::New, b);
        let mut slicer = Slicer::new(self, old, new, shift);
        slicer.keep_lines(0, 0, a.start);
        slicer.cut = slicer.cut.max(changed.last().map_or(0, |band| band.bottom));
        slicer.keep_lines(a.end, b.end, new.lines.len() - b.end);
        [slicer.kept, old.bands(Place::Old, a), changed].concat()
    }
}

struct Slicer<'a> {
    edit: &'a Edit,
    old: &'a Side<'a>,
    new: &'a Side<'a>,
    shift: [f64; 2],
    cut: usize,
    line: usize,
    kept: Vec<Slice>,
    uncovered: Vec<Slice>,
}

impl<'a> Slicer<'a> {
    fn new(edit: &'a Edit, old: &'a Side<'a>, new: &'a Side<'a>, shift: [f64; 2]) -> Self {
        let line = edit.lines[0].start;
        Self { edit, old, new, shift, cut: 0, line, kept: Vec::new(), uncovered: Vec::new() }
    }

    fn from(&self, old: usize, new: usize) -> [f64; 2] {
        let (a, b) = (&self.old.lines[old], &self.new.lines[new]);
        [a.x + self.shift[0] - b.x, a.baseline + self.shift[1] - b.baseline]
    }

    fn span(&mut self, first: usize, last: usize) -> Option<[usize; 2]> {
        let top = self.new.top(first, self.cut);
        self.cut = self.new.bottom(last, top);
        (self.cut > top).then_some([top, self.cut])
    }

    fn keep(&mut self, slice: Slice) {
        let from = if is_same_offset(slice.from, [0.; 2]) { [0.; 2] } else { slice.from };
        self.kept.push(Slice { from, ..slice });
    }

    fn keep_lines(&mut self, old: usize, new: usize, count: usize) {
        let mut first = 0;
        while first < count {
            let from = self.from(old + first, new + first);
            let mut end = first + 1;
            while end < count && is_same_offset(self.from(old + end, new + end), from) {
                end += 1;
            }
            if let Some([top, bottom]) = self.span(new + first, new + end - 1) {
                self.keep(Slice { from, ..self.new.band(Place::Kept, top, bottom) });
            }
            first = end;
        }
    }

    fn uncover(&mut self, first: usize, last: usize) {
        if let Some([top, bottom]) = self.span(first, last) {
            self.uncovered.push(self.new.band(Place::Uncovered, top, bottom));
        }
    }

    fn keep_parts(&mut self, line: usize, words: &[(Span, Kind)]) -> Option<()> {
        let Some(rows) = self.span(line, line) else { return Some(()) };
        let Line { start, end, .. } = self.new.lines[line];
        let [old, new] = &self.edit.window;
        let (head, tail) = (new.start, new.end);
        let (mut left, mut right) = (0, self.new.raster.width);
        if start < head {
            let parts = self.keep_part(line, start..end.min(head), [0, 0], rows, words)?;
            left = self.kept[parts].iter().map(|part| part.right).max().unwrap_or(left);
        }
        if end > tail {
            let parts = self.keep_part(line, start.max(tail)..end, [old.end, tail], rows, words)?;
            right = self.kept[parts].iter().map(|part| part.left).min().unwrap_or(right);
        }
        if start < tail && end > head && right > left {
            self.uncovered.push(Slice { left, right, ..self.new.band(Place::Uncovered, rows[0], rows[1]) });
        }
        Some(())
    }

    fn keep_part(&mut self, line: usize, part: Span, [was, is]: [usize; 2], [top, bottom]: [usize; 2], words: &[(Span, Kind)]) -> Option<Span> {
        let first = self.kept.len();
        let ink = inked(words, part.clone());
        if ink.is_empty() {
            return Some(first..first);
        }
        let (old, new, row) = (self.old, self.new, self.new.lines[line]);
        let (start, end) = (ink.start - is + was, ink.end - is + was);
        while self.line > 0 && old.lines[self.line - 1].end > start {
            self.line -= 1;
        }
        while self.line < old.lines.len() && old.lines[self.line].end <= start {
            self.line += 1;
        }
        while let Some(known) = old.lines.get(self.line).filter(|known| known.start < end) {
            let piece = inked(words, start.max(known.start) - was + is..end.min(known.end) - was + is);
            if !piece.is_empty() {
                let opens = piece.start == ink.start && part.start == row.start;
                let closes = piece.end == ink.end && part.end == row.end;
                let left = if opens { 0 } else { new.edge(line, piece.start, before(words, piece.start, row.start)) };
                let right = if closes { new.raster.width } else { new.edge(line, piece.end, after(words, piece.end, row.end)) };
                if right > left {
                    if self.kept.len() >= MAX_LETTERS {
                        return None;
                    }
                    let [x, y] = self.from(self.line, line);
                    let x = x + old.caret(self.line, piece.start - is + was) - new.caret(line, piece.start);
                    self.keep(Slice { place: Place::Kept, left, right, top, bottom, from: [x, y] });
                }
            }
            if known.end > end {
                break;
            }
            self.line += 1;
        }
        Some(first..self.kept.len())
    }
}

fn space(words: &[(Span, Kind)], unit: usize) -> Option<&Span> {
    let (range, kind) = words.get(words.partition_point(|(range, _)| range.end <= unit))?;
    (*kind == Kind::Space).then_some(range)
}

fn after(words: &[(Span, Kind)], mut unit: usize, end: usize) -> usize {
    while unit < end && let Some(space) = space(words, unit) {
        unit = space.end.min(end);
    }
    unit
}

fn before(words: &[(Span, Kind)], mut unit: usize, start: usize) -> usize {
    while unit > start && let Some(space) = space(words, unit - 1) {
        unit = space.start.max(start);
    }
    unit
}

fn inked(words: &[(Span, Kind)], part: Span) -> Span {
    let start = after(words, part.start, part.end);
    start..before(words, part.end, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: f64 = 10.;

    struct Text {
        units: Vec<u16>,
        lines: Vec<Line>,
        carets: Vec<f64>,
        raster: Raster,
    }

    fn text(rows: &[&str], scale: usize) -> Text {
        let units: Vec<u16> = rows.concat().encode_utf16().collect();
        let (mut lines, mut carets) = (Vec::new(), Vec::new());
        let mut start = 0;
        for (index, row) in rows.iter().enumerate() {
            let count = row.encode_utf16().count();
            let is_mixed = row.chars().any(|letter| ('\u{5d0}'..'\u{5ea}').contains(&letter));
            lines.push(Line { start, end: start + count, x: 0., baseline: 15. + index as f64 * 20., ascent: 12., descent: 3., is_mixed });
            carets.extend((0..=count).map(|unit| unit as f64 * WIDTH));
            start += count;
        }
        let raster = Raster { width: 200 * scale, height: rows.len() * 20 * scale, scale: scale as f64, outset: [2., 3.] };
        Text { units, lines, carets, raster }
    }

    impl Text {
        fn side(&self) -> Side<'_> {
            Side { units: &self.units, lines: &self.lines, carets: &self.carets, raster: self.raster }
        }
    }

    fn cut(old: &[&str], new: &[&str], shift: [f64; 2]) -> (Edit, Vec<Slice>, Vec<Slice>, Raster) {
        let (old, new) = (text(old, 1), text(new, 1));
        let edit = Edit::new(&old.side(), &new.side(), true);
        let slices = edit.slices(&old.side(), &new.side(), shift).unwrap();
        let (kept, uncovered) = slices.into_iter().partition(|slice| slice.place == Place::Kept);
        (edit, kept, uncovered, new.raster)
    }

    #[test]
    fn only_the_edited_line_is_redrawn() {
        let (edit, kept, uncovered, raster) = cut(&["aaa bbb ", "ccc ddd ", "eee fff"], &["aaa bbb ", "ccc dxd ", "eee fff"], [0.; 2]);
        assert_eq!(edit.lines, [1..2, 1..2]);
        assert_eq!(edit.redrawn[1], 12..15);
        assert!(!edit.is_whole);
        assert_eq!(kept.len(), 3);
        assert!(kept.iter().all(|slice| slice.from == [0.; 2]));
        assert_eq!([kept[0].top, kept[1].top, kept[2].top, 60], [0, kept[0].bottom, kept[1].bottom, kept[2].bottom]);
        assert_eq!([kept[1].left, kept[1].right], [0, 37]);
        assert_eq!(uncovered.len(), 1);
        let [x, _, width, _] = uncovered[0].frame(&raster);
        assert_eq!([x, x + width], [35., 198.]);
        assert_eq!(kept[1].contents(&raster)[2], 37. / 200.);
    }

    #[test]
    fn an_inserted_line_moves_the_lines_below_it() {
        let (_, kept, _, _) = cut(&["aaa\n", "bbb\n", "ccc"], &["aaa\n", "xxx\n", "bbb\n", "ccc"], [0., 5.]);
        assert_eq!(kept[0].from, [0., 5.]);
        let last = kept.last().unwrap();
        assert_eq!((last.from, last.bottom), ([0., -15.], 80));
    }

    #[test]
    fn a_word_that_wraps_moves_from_its_old_line() {
        let (_, kept, _, _) = cut(&["aa bb ", "cc"], &["aa xxx ", "bb cc"], [0.; 2]);
        assert!(kept.iter().any(|slice| slice.from == [30., -20.]));
        assert!(kept.iter().any(|slice| slice.from == [-30., 0.]));
    }

    #[test]
    fn too_many_pieces_are_refused() {
        let words = "aa ".repeat(MAX_LETTERS + 2);
        let rows: Vec<_> = (0..MAX_LETTERS + 2).map(|word| &words[word * 3..word * 3 + 3]).collect();
        let (old, mut new) = (text(&rows, 1), text(&[&format!("x {words}")], 1));
        new.raster.width = 40_000;
        let edit = Edit::new(&old.side(), &new.side(), true);
        assert_eq!(edit.slices(&old.side(), &new.side(), [0.; 2]), None);
    }

    #[test]
    fn right_to_left_lines_are_redrawn_whole() {
        let (edit, kept, uncovered, raster) = cut(&["aaa\n", "\u{5d0}\u{5d1} \u{5d2}\n", "ccc"], &["aaa\n", "\u{5d0}\u{5d1} \u{5d3}\n", "ccc"], [0.; 2]);
        assert!(edit.is_whole);
        assert_eq!(edit.redrawn, [4..9, 4..9]);
        assert_eq!((kept.len(), uncovered.len()), (2, 1));
        assert_eq!(uncovered[0].frame(&raster)[2], 200.);
    }

    #[test]
    fn bands_cover_the_picture_and_stay_bounded() {
        let rows: Vec<String> = (0..400).map(|row| format!("row {row}\n")).collect();
        let long = text(&rows.iter().map(String::as_str).collect::<Vec<_>>(), 2);
        let bands = long.side().bands(Place::New, &(0..400));
        assert!(bands.len() <= 160);
        assert_eq!((bands[0].top, bands[bands.len() - 1].bottom), (0, 16000));
        assert!(bands.windows(2).all(|pair| pair[0].bottom == pair[1].top));
        assert!(long.side().bands(Place::New, &(3..3)).is_empty());
    }

    #[test]
    fn without_a_window_every_line_is_replaced() {
        let (old, new) = (text(&["aaa\n", "bbb"], 1), text(&["aaa\n", "ccc"], 1));
        let edit = Edit::new(&old.side(), &new.side(), false);
        let places: Vec<_> = edit.bands(&old.side(), &new.side(), [0.; 2]).iter().map(|band| band.place).collect();
        assert_eq!(places, [Place::Old, Place::Old, Place::New, Place::New]);
    }

    #[test]
    fn extreme_places_stay_inside_the_picture() {
        assert_eq!([1e20, -1e20, f64::INFINITY, f64::NAN].map(|value| pixel(value, 100)), [100, 0, 100, 0]);
    }

    #[test]
    fn lines_outside_the_text_are_refused() {
        let mut text = text(&["aaa\n", "bbb"], 1);
        assert!(text.side().is_valid());
        text.lines[1].end = 8;
        assert!(!text.side().is_valid());
        text.lines[1] = Line { start: 2, end: 7, ..text.lines[1] };
        assert!(!text.side().is_valid());
    }
}
