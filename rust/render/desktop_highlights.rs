use super::{
    Error, TableRange,
    resources::{Face, Row, Span},
};
use loom_render::{
    Frame,
    inline::Band,
    page_text::{TextBackground, TextOutput},
    text::{ShownLetter, characters},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape {
    Plain,
    Badge,
    Pill,
    Strike,
}

pub(super) struct Highlight {
    pub shape: Shape,
    pub bytes: TableRange,
    pub color: u32,
    pub padding: f64,
    pub ascent: f64,
    pub descent: f64,
}

pub(super) fn line_metrics(
    spans: &[Span<'_>],
    row: &Row,
    next: u32,
    ellipsis: Face<'_>,
) -> Result<(f64, f64), Error> {
    let mut ascent = 0_f32;
    let mut descent = 0_f32;
    let end = row.cut.map_or(next, |_| row.bytes.start + row.bytes.count);
    let first =
        spans.partition_point(|span| span.bytes.start + span.bytes.count <= row.bytes.start);
    let shown = spans[first..]
        .iter()
        .take_while(|span| span.bytes.start < end)
        .filter(|span| {
            !row.cut.is_some_and(|cut| {
                cut.start <= span.bytes.start.max(row.bytes.start)
                    && (span.bytes.start + span.bytes.count).min(end) <= cut.start + cut.count
            })
        })
        .map(|span| span.face);
    for mut face in shown.chain(row.cut.map(|_| ellipsis)) {
        if cfg!(target_os = "macos") {
            face.family = ".SystemUIFont";
            face.flags = 0;
            face.weight = 400.;
        }
        let metrics = face.metrics()?;
        ascent = ascent.max(metrics.ascent);
        descent = descent.max(metrics.descent);
    }
    Ok((f64::from(ascent), f64::from(descent)))
}

pub(super) fn paint(
    highlights: &[Highlight],
    block: u32,
    rows: &[Row],
    metrics: &[(f64, f64)],
    bands: &[Band],
    line_height: f64,
    text_left: f64,
    output: &mut TextOutput<'_>,
) -> Result<(), Error> {
    if bands.len() != rows.len() {
        return Err(Error::Index);
    }
    for highlight in highlights {
        let start = highlight.bytes.start;
        let end = start + highlight.bytes.count;
        let first = rows.partition_point(|row| row.bytes.start + row.bytes.count <= start);
        for (index, row) in rows
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, row)| row.bytes.start < end)
        {
            let from = start.max(row.bytes.start);
            let to = end.min(row.bytes.start + row.bytes.count);
            if from >= to {
                continue;
            }
            if highlight.shape == Shape::Strike {
                strike(highlight, block, index, row, from..to, bands[index].origin, index + 1 == rows.len(), output)?;
                continue;
            }
            let extent = crate::desktop::text::loom_text_extent(block, index as u32, from, to);
            if extent.right <= extent.left {
                continue;
            }
            let [x, y] = bands[index].origin;
            let left = f64::from(extent.left);
            let right = f64::from(extent.right);
            let (frame, radius) = match highlight.shape {
                Shape::Strike => continue,
                Shape::Plain => {
                    let leading = if from == start { highlight.padding } else { 0. };
                    let left = text_left.max(x + left - leading);
                    let right = x + right + f64::from(extent.gap).min(highlight.padding);
                    let height = highlight.ascent + highlight.descent + 2.;
                    (
                        Frame {
                            x: left,
                            y: y - highlight.ascent - 1.,
                            width: right - left,
                            height,
                        },
                        (height / 2.).min(4.),
                    )
                }
                Shape::Badge => {
                    let (ascent, descent) = metrics[index];
                    let height = ascent + descent + 2.;
                    let width = right - left + if to == end { 3. } else { 0. };
                    (
                        Frame {
                            x: x + left,
                            y: y - (highlight.ascent - highlight.descent + height) / 2.,
                            width,
                            height,
                        },
                        height / 2.,
                    )
                }
                Shape::Pill => {
                    let line_width =
                        crate::desktop::text::loom_text_line_width(block, index as u32);
                    let right = right.min(f64::from(line_width));
                    let left = left.max(0.);
                    if right <= left {
                        continue;
                    }
                    let width = (right - left).ceil() + 2. * highlight.padding;
                    let line_height = line_height.floor();
                    let height = line_height + 5.;
                    let top = y - line_height + 2. * (line_height * 0.12).floor() - 2.;
                    (
                        Frame {
                            x: x + (left + right - width) / 2.,
                            y: top,
                            width,
                            height,
                        },
                        height / 2.,
                    )
                }
            };
            if frame.width <= 0. {
                continue;
            }
            output.background(TextBackground {
                frame,
                radius: radius as f32,
                color: highlight.color,
                covers_text: false,
            })?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn strike(
    highlight: &Highlight,
    block: u32,
    index: usize,
    row: &Row,
    bytes: std::ops::Range<u32>,
    [x, baseline]: [f64; 2],
    is_last: bool,
    output: &mut TextOutput<'_>,
) -> Result<(), Error> {
    use crate::desktop::text;
    let line = index as u32;
    let at = |byte| f64::from(text::loom_text_x(block, line, byte));
    let width = f64::from(text::loom_text_line_width(block, line));
    let parts = match row.cut {
        Some(cut) => [
            bytes.start..bytes.end.min(cut.start),
            bytes.start.max(cut.start + cut.count)..bytes.end,
        ],
        None => [bytes, 0..0],
    };
    for part in parts.into_iter().filter(|part| part.start < part.end) {
        let start = at(part.start).floor();
        let mut end = at(part.end).ceil();
        if start > 0. && end == 0. && at(row.bytes.start + row.bytes.count) > 0. {
            end = width.ceil();
        }
        if start == 0. && !part.contains(&text::loom_text_byte(block, line, 0.)) {
            continue;
        }
        let (mut left, mut right) = (start.min(end), start.max(end));
        if is_last && row.cut.is_some() {
            (left, right) = (left.max(0.), right.min(width));
        }
        if left < right {
            output.background(TextBackground {
                frame: Frame {
                    x: x + left,
                    y: baseline - highlight.ascent / 2.,
                    width: right - left,
                    height: 1.,
                },
                radius: 0.,
                color: highlight.color,
                covers_text: true,
            })?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct Link<'a> {
    pub bytes: TableRange,
    pub target: &'a str,
}

const LINK_SLOP: f64 = 1.;

pub(super) struct Lines<'a> {
    pub block: u32,
    pub rows: &'a [Row],
    pub metrics: &'a [(f64, f64)],
    pub bands: &'a [Band],
}

impl Lines<'_> {
    pub fn spoilers(
        &self,
        hidden: &[TableRange],
        line_height: f64,
        mut add: impl FnMut(Frame) -> Result<(), Error>,
    ) -> Result<(), Error> {
        for &part in hidden {
            self.pieces(part, |index, x, width| {
                let (_, descent) = self.metrics[index];
                add(Frame {
                    x,
                    y: self.bands[index].origin[1] - line_height + 2.,
                    width,
                    height: line_height + descent.ceil(),
                })
            })?;
        }
        Ok(())
    }

    pub fn link(&self, bytes: TableRange, add: impl FnMut(Frame)) -> Result<(), Error> {
        self.grown(bytes, LINK_SLOP, add)
    }

    pub fn text(&self, bytes: TableRange, add: impl FnMut(Frame)) -> Result<(), Error> {
        self.grown(bytes, 0., add)
    }

    fn grown(&self, bytes: TableRange, by: f64, mut add: impl FnMut(Frame)) -> Result<(), Error> {
        self.pieces(bytes, |index, x, width| {
            let (ascent, descent) = self.metrics[index];
            add(Frame {
                x,
                y: self.bands[index].origin[1] - ascent - by,
                width,
                height: ascent + descent + by * 2.,
            });
            Ok(())
        })
    }

    pub fn letters(&self, text: &str, hidden: &[TableRange]) -> Result<Vec<ShownLetter>, Error> {
        let end = |range: TableRange| range.start + range.count;
        let overlaps = |range: TableRange, from: u32, to: u32| range.start < to && end(range) > from;
        let mut letters = Vec::new();
        let (mut line, mut covered, mut byte, mut unit) = (0, 0, 0, 0);
        for character in characters(text) {
            let (from, units) = (byte, unit..unit + character.encode_utf16().count());
            byte += character.len() as u32;
            unit = units.end;
            while self.rows.get(line + 1).is_some_and(|row| row.bytes.start <= from) {
                line += 1;
            }
            while hidden.get(covered).is_some_and(|&range| end(range) <= from) {
                covered += 1;
            }
            let row = self.rows.get(line).ok_or(Error::Index)?;
            if from < row.bytes.start
                || hidden.get(covered).is_some_and(|&range| overlaps(range, from, byte))
                || row.cut.is_some_and(|cut| overlaps(cut, from, byte))
            {
                continue;
            }
            let Some([left, right]) = self.edges(character, from, line, end(row.bytes)) else { continue };
            let [x, y] = self.bands.get(line).ok_or(Error::Index)?.origin;
            let (ascent, descent) = *self.metrics.get(line).ok_or(Error::Index)?;
            let frame = Frame { x: x + left, y: y - ascent, width: right - left, height: ascent + descent };
            letters.push(ShownLetter { units, frame, line });
        }
        Ok(letters)
    }

    fn edges(&self, character: &str, from: u32, line: usize, end: u32) -> Option<[f64; 2]> {
        use crate::desktop::text;
        let index = line as u32;
        let width = text::loom_text_line_width(self.block, index);
        if from + character.len() as u32 > end {
            let is_break = character.starts_with(['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}']);
            let x = f64::from(text::loom_text_x(self.block, index, end).min(width));
            return (is_break && from == end).then_some([x, x]);
        }
        let (left, right) = character.char_indices().fold((f32::INFINITY, f32::NEG_INFINITY), |(left, right), (at, _)| {
            let [from, to] = text::loom_text_glyph(self.block, index, from + at as u32).edges();
            (left.min(from).min(to), right.max(from).max(to))
        });
        Some([left.min(width), right.min(width)].map(f64::from))
    }

    fn pieces(
        &self,
        part: TableRange,
        mut add: impl FnMut(usize, f64, f64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        use crate::desktop::text;
        let Self { block, rows, bands, .. } = *self;
        let end = part.start + part.count;
        let first = rows.partition_point(|row| row.bytes.start + row.bytes.count <= part.start);
        for (index, row) in rows
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, row)| row.bytes.start < end)
        {
            let line = index as u32;
            let last = row.bytes.start + row.bytes.count;
            let from = part.start.max(row.bytes.start);
            let to = end.min(last);
            if from >= to {
                continue;
            }
            let x = bands.get(index).ok_or(Error::Index)?.origin[0];
            let mut add = |left: f32, right: f32| {
                add(index, x + f64::from(left), f64::from(right) - f64::from(left))
            };
            if text::loom_text_right_to_left(block, line) {
                for i in 0..text::loom_text_extents(block, line, from, to) {
                    let edge = |right| text::loom_text_extent_edge(block, line, from, to, i, right);
                    let left = edge(false);
                    add(left, edge(true).max(left))?;
                }
            } else {
                let width = text::loom_text_line_width(block, line);
                let left = text::loom_text_x(block, line, from);
                let right = if to == last {
                    width
                } else {
                    text::loom_text_x(block, line, to).min(width)
                };
                add(left.min(right), left.max(right))?;
            }
        }
        Ok(())
    }
}
