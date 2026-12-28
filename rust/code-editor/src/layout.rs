use crate::buffer::{CodeBuffer, CodeChange};
use crate::geometry::{Point, Rect};
use crate::range::NsRange;
use crate::text::{composed, string};
use std::ops::Range;

/// The text of a layout in UTF-16 units, kept up to date with the changes of the buffer.
struct CodeUnits {
    units: Vec<u16>,
}

impl CodeUnits {
    fn replace(&mut self, change: CodeChange, buffer: &CodeBuffer) {
        let inserted = &buffer.units()[change.location..change.location + change.inserted];
        self.units.splice(change.location..change.location + change.removed, inserted.iter().copied());
    }

    fn next(&self, offset: usize) -> usize {
        let next = offset + 1;
        if self.units[offset] < 0x300 && (next == self.units.len() || self.units[next] < 0x300) {
            return next;
        }
        composed(&self.units, offset).end
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    pub range: Range<usize>,
    pub is_first: bool,
}

/// How lines of code are broken into rows and where a point or an offset falls in them.
pub struct CodeLayout {
    pub advance: f64,
    rows: Vec<Row>,
    text: CodeUnits,
    first_rows: Vec<usize>,
    columns: i64,
}

fn emoji_presentation(value: u32) -> bool {
    const RANGES: &[(u32, u32)] = &[
        (0x231A, 0x231B), (0x23E9, 0x23EC), (0x23F0, 0x23F0), (0x23F3, 0x23F3), (0x25FD, 0x25FE), (0x2614, 0x2615),
        (0x2648, 0x2653), (0x267F, 0x267F), (0x2693, 0x2693), (0x26A1, 0x26A1), (0x26AA, 0x26AB), (0x26BD, 0x26BE),
        (0x26C4, 0x26C5), (0x26CE, 0x26CE), (0x26D4, 0x26D4), (0x26EA, 0x26EA), (0x26F2, 0x26F3), (0x26F5, 0x26F5),
        (0x26FA, 0x26FA), (0x26FD, 0x26FD), (0x2705, 0x2705), (0x270A, 0x270B), (0x2728, 0x2728), (0x274C, 0x274C),
        (0x274E, 0x274E), (0x2753, 0x2755), (0x2757, 0x2757), (0x2795, 0x2797), (0x27B0, 0x27B0), (0x27BF, 0x27BF),
        (0x2B1B, 0x2B1C), (0x2B50, 0x2B50), (0x2B55, 0x2B55), (0x1F004, 0x1F004), (0x1F0CF, 0x1F0CF),
        (0x1F18E, 0x1F18E), (0x1F191, 0x1F19A), (0x1F1E6, 0x1F1FF), (0x1F201, 0x1F201), (0x1F21A, 0x1F21A),
        (0x1F22F, 0x1F22F), (0x1F232, 0x1F236), (0x1F238, 0x1F23A), (0x1F250, 0x1F251), (0x1F300, 0x1F320),
        (0x1F32D, 0x1F335), (0x1F337, 0x1F37C), (0x1F37E, 0x1F393), (0x1F3A0, 0x1F3CA), (0x1F3CF, 0x1F3D3),
        (0x1F3E0, 0x1F3F0), (0x1F3F4, 0x1F3F4), (0x1F3F8, 0x1F43E), (0x1F440, 0x1F440), (0x1F442, 0x1F4FC),
        (0x1F4FF, 0x1F53D), (0x1F54B, 0x1F54E), (0x1F550, 0x1F567), (0x1F57A, 0x1F57A), (0x1F595, 0x1F596),
        (0x1F5A4, 0x1F5A4), (0x1F5FB, 0x1F64F), (0x1F680, 0x1F6C5), (0x1F6CC, 0x1F6CC), (0x1F6D0, 0x1F6D2),
        (0x1F6D5, 0x1F6D7), (0x1F6DC, 0x1F6DF), (0x1F6EB, 0x1F6EC), (0x1F6F4, 0x1F6FC), (0x1F7E0, 0x1F7EB),
        (0x1F7F0, 0x1F7F0), (0x1F90C, 0x1F93A), (0x1F93C, 0x1F945), (0x1F947, 0x1F9FF), (0x1FA70, 0x1FA7C),
        (0x1FA80, 0x1FA89), (0x1FA8F, 0x1FAC6), (0x1FACE, 0x1FADC), (0x1FADF, 0x1FAE9), (0x1FAF0, 0x1FAF8),
        (0x1F3FB, 0x1F3FF),
    ];
    RANGES.iter().any(|&(low, high)| (low..=high).contains(&value))
}

fn is_wide(letter: char) -> bool {
    matches!(u32::from(letter), 0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFD)
        || emoji_presentation(letter.into())
}

impl CodeLayout {
    pub const ROW_HEIGHT: f64 = 19.0;
    pub const TAB_WIDTH: usize = 4;

    pub fn new(buffer: &CodeBuffer, width: f64, advance: f64) -> Self {
        let limit = (1u64 << 20) as f64;
        let columns = if advance > 0.0 { (width / advance).min(limit) as i64 } else { 1 << 20 };
        let mut layout = Self {
            advance,
            rows: Vec::new(),
            text: CodeUnits { units: buffer.units().to_vec() },
            first_rows: Vec::new(),
            columns: columns.max(8),
        };
        layout.place(0..buffer.lines().line_count(), buffer, 0..0, 0);
        layout
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn height(&self) -> f64 {
        self.rows.len() as f64 * Self::ROW_HEIGHT
    }

    pub fn replace(&mut self, change: CodeChange, buffer: &CodeBuffer) {
        self.text.replace(change, buffer);
        let lines = buffer.lines();
        let first = lines.line(change.location) - 1;
        let end = lines.line(change.location + change.inserted);
        let old_end = self.first_rows.len() + end - lines.line_count();
        self.place(first..end, buffer, first..old_end, change.inserted as i64 - change.removed as i64);
    }

    fn place(&mut self, lines: Range<usize>, buffer: &CodeBuffer, old: Range<usize>, delta: i64) {
        let first = self.first_rows.get(old.start).copied().unwrap_or(self.rows.len());
        let end = self.first_rows.get(old.end).copied().unwrap_or(self.rows.len());
        let mut added: Vec<Row> = Vec::new();
        let mut starts = Vec::with_capacity(lines.len());
        for line in lines.clone() {
            let content = buffer.content_of_line(buffer.lines().offset(line + 1));
            starts.push(first + added.len());
            let mut start = content.start;
            loop {
                let stop = self.end_of(start, content.end);
                added.push(Row { line: line + 1, range: start..stop, is_first: start == content.start });
                start = stop;
                if start >= content.end {
                    break;
                }
            }
        }
        let added_count = added.len();
        self.rows.splice(first..end, added);
        let old_lines = old.len();
        self.first_rows.splice(old, starts);
        let moved_rows = added_count as i64 - (end - first) as i64;
        let moved_lines = lines.len() as i64 - old_lines as i64;
        if moved_rows != 0 {
            for line in lines.end..self.first_rows.len() {
                self.first_rows[line] = (self.first_rows[line] as i64 + moved_rows) as usize;
            }
        }
        if delta == 0 && moved_lines == 0 {
            return;
        }
        for row in &mut self.rows[first + added_count..] {
            row.line = (row.line as i64 + moved_lines) as usize;
            row.range = (row.range.start as i64 + delta) as usize..(row.range.end as i64 + delta) as usize;
        }
    }

    pub fn row(&self, offset: usize, line: usize) -> usize {
        let index = line.clamp(1, self.first_rows.len()) - 1;
        let first = self.first_rows[index];
        let end = self
            .first_rows
            .get(index + 1)
            .copied()
            .unwrap_or(self.rows.len());
        let count = self.rows[first..end].partition_point(|row| row.range.start <= offset);
        first + count.saturating_sub(1)
    }

    pub fn x_of(&self, offset: usize, row: usize) -> f64 {
        let range = &self.rows[row].range;
        self.columns_of(range.start..offset.max(range.start).min(range.end)) as f64 * self.advance
    }

    pub fn caret(&self, offset: usize, line: usize) -> Rect {
        let row = self.row(offset, line);
        Rect::new(self.x_of(offset, row), row as f64 * Self::ROW_HEIGHT, 1.0, Self::ROW_HEIGHT)
    }

    pub fn offset_at(&self, point: Point) -> usize {
        let row = (point.y / Self::ROW_HEIGHT).floor().max(0.0).min((self.rows.len() - 1) as f64) as usize;
        self.offset_in_row(row, point.x)
    }

    pub fn offset_in_row(&self, row: usize, x: f64) -> usize {
        let range = self.rows[row].range.clone();
        let wrapped = row + 1 < self.rows.len() && !self.rows[row + 1].is_first;
        let (mut column, mut last, mut offset) = (0usize, range.start, range.start);
        while offset < range.end {
            let next = self.text.next(offset);
            let width = self.width_of(offset, column);
            if x < (column as f64 + width as f64 / 2.0) * self.advance {
                return offset;
            }
            (last, offset, column) = (offset, next, column + width);
        }
        if wrapped { last } else { range.end }
    }

    pub fn character_at(&self, point: Point) -> Option<usize> {
        if !(point.x >= 0.0 && point.y >= 0.0 && point.y < self.height()) {
            return None;
        }
        let range = self.rows[(point.y / Self::ROW_HEIGHT) as usize].range.clone();
        let (mut column, mut offset) = (0usize, range.start);
        while offset < range.end {
            column += self.width_of(offset, column);
            if point.x < column as f64 * self.advance {
                return Some(offset);
            }
            offset = self.text.next(offset);
        }
        None
    }

    /// The runs of a row that are drawn as one piece, and where each starts.
    pub fn pieces(&self, row: usize) -> Vec<(Range<usize>, f64)> {
        let range = self.rows[row].range.clone();
        let mut pieces = Vec::new();
        let (mut column, mut offset) = (0usize, range.start);
        let mut start: Option<(usize, usize)> = None;
        while offset < range.end {
            let next = self.text.next(offset);
            let width = self.width_of(offset, column);
            let unit = self.text.units[offset];
            if unit == 9 || (unit == 32 && start.is_none()) {
                if let Some((from, at)) = start.take() {
                    pieces.push((from..offset, at as f64 * self.advance));
                }
            } else if width > 1 {
                if let Some((from, at)) = start.take() {
                    pieces.push((from..offset, at as f64 * self.advance));
                }
                pieces.push((offset..next, column as f64 * self.advance));
            } else if start.is_none() {
                start = Some((offset, column));
            }
            (offset, column) = (next, column + width);
        }
        if let Some((from, at)) = start {
            pieces.push((from..offset, at as f64 * self.advance));
        }
        pieces
    }

    pub fn frames(&self, range: NsRange, first: usize, last: usize, spans_breaks: bool) -> Vec<Rect> {
        if range.length == 0 || first > last || self.rows.is_empty() {
            return Vec::new();
        }
        (first..=last.min(self.rows.len() - 1))
            .filter_map(|row| {
                let own = &self.rows[row].range;
                let start = range.location.max(own.start);
                let end = range.max().min(own.end);
                let breaks = spans_breaks
                    && range.max() > own.end
                    && range.location <= own.end
                    && (row + 1 == self.rows.len() || self.rows[row + 1].is_first);
                if !(start < end || breaks && start <= own.end) {
                    return None;
                }
                let left = self.x_of(start, row);
                let extra = if breaks { self.advance / 2.0 } else { 0.0 };
                Some(Rect::new(left, row as f64 * Self::ROW_HEIGHT, self.x_of(end, row) - left + extra, Self::ROW_HEIGHT))
            })
            .collect()
    }

    pub fn string(&self, range: Range<usize>) -> String {
        string(&self.text.units[range])
    }

    fn columns_of(&self, range: Range<usize>) -> usize {
        let (mut column, mut offset) = (0, range.start);
        while offset < range.end {
            column += self.width_of(offset, column);
            offset = self.text.next(offset);
        }
        column
    }

    fn width_of(&self, offset: usize, column: usize) -> usize {
        let unit = self.text.units[offset];
        if unit == 9 {
            return Self::TAB_WIDTH - column % Self::TAB_WIDTH;
        }
        if unit < 0x1100 {
            return 1;
        }
        let part = &self.text.units[offset..self.text.next(offset)];
        if string(part).chars().next().is_some_and(is_wide) { 2 } else { 1 }
    }

    fn end_of(&self, start: usize, limit: usize) -> usize {
        let (mut column, mut offset) = (0usize, start);
        let mut word: Option<usize> = None;
        while offset < limit {
            let width = self.width_of(offset, column);
            let unit = self.text.units[offset];
            if (column + width) as i64 > self.columns && unit != 32 && offset > start {
                return word.unwrap_or(offset);
            }
            column += width;
            offset = self.text.next(offset);
            if unit == 32 || unit == 9 {
                word = Some(offset);
            }
        }
        limit
    }
}
