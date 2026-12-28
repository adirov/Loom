use super::{
    Error, TableRange,
    resources::{Face, Row, Span},
};
use loom_render::{
    Frame,
    inline::Band,
    page_text::{BlockPart, TextBackground, TextOutput},
    selection_shape,
    text::{ShownLetter, characters},
};

const BLOCK_PADDING: f64 = 5.;
const BLOCK_INNER_RADIUS: f64 = 5.;
const BLOCK_OUTER_RADIUS: f64 = 10.;
const BLOCK_MERGE: f64 = 40.;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape {
    Plain,
    Badge,
    Pill,
    Block,
    Strike,
}

#[derive(Clone, Copy)]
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

struct BlockCorner {
    line: usize,
    left: bool,
    top: bool,
    inner: bool,
    point: [f64; 2],
    center: [f64; 2],
}

fn block_rects(mut rects: Vec<Frame>) -> Vec<Frame> {
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| rects[b].width.total_cmp(&rects[a].width));
    for index in order {
        for other in [index.checked_sub(1), index.checked_add(1)].into_iter().flatten() {
            if other < rects.len() && (rects[other].width - rects[index].width).abs() < BLOCK_MERGE {
                rects[other].width = rects[other].width.max(rects[index].width);
            }
        }
    }
    let top_pad = (-BLOCK_PADDING / 2.).floor();
    for rect in &mut rects {
        rect.x -= BLOCK_PADDING;
        rect.y += top_pad;
        rect.width += BLOCK_PADDING * 2.;
        rect.height += BLOCK_PADDING;
    }
    rects
}

fn block_corners(rects: &[Frame], outer: f64, inner: f64) -> Vec<BlockCorner> {
    let mut corners = Vec::new();
    for (index, rect) in rects.iter().enumerate() {
        let before = index.checked_sub(1).and_then(|i| rects.get(i));
        let after = rects.get(index + 1);
        let gap = match (before, after) {
            (Some(a), Some(b)) => inner.min(((b.y - (a.y + a.height)) / 2.).floor()),
            _ => inner,
        };
        for corner in 0..4 {
            let left = corner % 2 == 0;
            let top = corner < 2;
            let x = if left { rect.x } else { rect.x + rect.width };
            let y = if top { rect.y } else { rect.y + rect.height };
            let dx = if left { 1. } else { -1. };
            let dy = if top { 1. } else { -1. };
            let adjacent = if top { before } else { after };
            let probe = if left { x } else { x - 1. };
            if let Some(n) = adjacent
                .filter(|n| probe >= n.x && probe < n.x + n.width && y >= n.y && y < n.y + n.height)
            {
                let difference = if left && top {
                    rect.x - n.x
                } else {
                    rect.x + rect.width - (n.x + n.width)
                };
                if difference.abs() < inner || gap <= 0. {
                    continue;
                }
                let point_y = if top { n.y + n.height } else { n.y };
                corners.push(BlockCorner {
                    line: index,
                    left,
                    top,
                    inner: true,
                    point: [x, point_y],
                    center: [x - dx * gap, point_y + dy * gap],
                });
            } else if outer > 0. {
                corners.push(BlockCorner {
                    line: index,
                    left,
                    top,
                    inner: false,
                    point: [x, y],
                    center: [x + dx * outer, y + dy * outer],
                });
            }
        }
    }
    corners
}

fn emit_block(rects: Vec<Frame>, color: u32, group: u32, output: &mut TextOutput<'_>) -> Result<(), Error> {
    if rects.is_empty() {
        return Ok(());
    }
    let padded = block_rects(rects);
    if padded.len() == 1 {
        let frame = padded[0];
        if frame.width > 0. {
            output.background(TextBackground {
                frame,
                radius: (frame.height / 2.) as f32,
                color,
                covers_text: false,
                block: None,
            })?;
        }
        return Ok(());
    }
    let corners = block_corners(&padded, BLOCK_OUTER_RADIUS, BLOCK_INNER_RADIUS);
    let mut min_x = padded[0].x;
    let mut max_x = padded[0].x + padded[0].width;
    for rect in &padded[1..] {
        min_x = min_x.min(rect.x);
        max_x = max_x.max(rect.x + rect.width);
    }
    let mut radii = vec![[0_f32; 4]; padded.len()];
    for corner in &corners {
        let r = (corner.center[0] - corner.point[0]).abs() as f32;
        if !corner.inner {
            let slot = match (corner.top, corner.left) {
                (true, true) => 0,
                (true, false) => 1,
                (false, false) => 2,
                (false, true) => 3,
            };
            radii[corner.line][slot] = r;
            continue;
        }
        if corner.center[0] < min_x || corner.center[0] > max_x {
            continue;
        }
        let fx = corner.point[0].min(corner.center[0]);
        let fy = corner.point[1].min(corner.center[1]);
        let fw = (corner.center[0] - corner.point[0]).abs();
        let fh = (corner.center[1] - corner.point[1]).abs();
        if fw > 0. && fh > 0. {
            output.background(TextBackground {
                frame: Frame { x: fx, y: fy, width: fw, height: fh },
                radius: 0.,
                color,
                covers_text: false,
                block: Some(BlockPart::Fillet { left: corner.left, top: corner.top, group }),
            })?;
        }
    }
    for (frame, rect_radii) in padded.into_iter().zip(radii) {
        if frame.width > 0. && frame.height > 0. {
            output.background(TextBackground {
                frame,
                radius: 0.,
                color,
                covers_text: false,
                block: Some(BlockPart::Rect { radii: rect_radii, group }),
            })?;
        }
    }
    Ok(())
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
    let mut blocks: Vec<Highlight> = Vec::new();
    for highlight in highlights {
        if highlight.shape == Shape::Block {
            if let Some(existing) = blocks.iter_mut().find(|existing| {
                existing.color == highlight.color
                    && existing.bytes.start + existing.bytes.count == highlight.bytes.start
            }) {
                existing.bytes.count += highlight.bytes.count;
                existing.ascent = existing.ascent.max(highlight.ascent);
                existing.descent = existing.descent.max(highlight.descent);
            } else {
                blocks.push(*highlight);
            }
            continue;
        }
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
                Shape::Strike | Shape::Block => continue,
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
                block: None,
            })?;
        }
    }
    for (group, highlight) in blocks.into_iter().enumerate() {
        let start = highlight.bytes.start;
        let end = start + highlight.bytes.count;
        let first = rows.partition_point(|row| row.bytes.start + row.bytes.count <= start);
        let mut rects = Vec::new();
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
            let extent = crate::desktop::text::loom_text_extent(block, index as u32, from, to);
            let line_width = f64::from(crate::desktop::text::loom_text_line_width(block, index as u32));
            let left = f64::from(extent.left).max(0.);
            let right = f64::from(extent.right).min(line_width);
            let [x, y] = bands[index].origin;
            rects.push(Frame {
                x: x + left,
                y: y - highlight.ascent.floor() + 2.,
                width: (right - left).max(0.),
                height: (highlight.ascent + highlight.descent).floor(),
            });
        }
        emit_block(rects, highlight.color, group as u32, output)?;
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
                block: None,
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

    pub fn marked(&self, bytes: TableRange, line_height: f64, mut add: impl FnMut(Frame)) -> Result<(), Error> {
        let end = bytes.start + bytes.count;
        let band = |index: usize| selection_shape::band(self.bands[index].origin[1], line_height, self.metrics[index].1);
        self.pieces(bytes, |index, x, width| {
            let (y, height) = band(index);
            add(Frame { x, y, width, height });
            Ok(())
        })?;
        for (index, pair) in self.rows.windows(2).enumerate() {
            let last = pair[0].bytes.start + pair[0].bytes.count;
            let is_drawn = pair[0].bytes.start.max(bytes.start) < last;
            if !is_drawn && bytes.start <= last && end > last && pair[1].bytes.start > last {
                let x = crate::desktop::text::loom_text_x(self.block, index as u32, last);
                let (y, height) = band(index);
                add(Frame { x: self.bands[index].origin[0] + f64::from(x), y, width: 0., height });
            }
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

    pub fn reveal_bands(
        &self,
        text: &str,
        reveal: loom_render::runtime::TextReveal,
        frame: Frame,
        leading: f64,
    ) -> Result<Option<Vec<Frame>>, Error> {
        let total = text.encode_utf16().count();
        let count = reveal.count(total);
        if count == 0 {
            return Ok(Some(Vec::new()));
        }
        if count >= total {
            return Ok(None);
        }
        let end = reveal_byte_end(text, count);
        let mut top = 0.0_f64;
        for (index, row) in self.rows.iter().enumerate() {
            let is_last = index + 1 == self.rows.len();
            let (_, descent) = *self.metrics.get(index).ok_or(Error::Index)?;
            let origin = self.bands.get(index).ok_or(Error::Index)?.origin;
            let bottom = if is_last {
                frame.height.max(top)
            } else {
                (origin[1] - frame.y) + descent + leading.max(2.0)
            };
            let next_start = if is_last {
                row.bytes.start + row.bytes.count
            } else {
                self.rows[index + 1].bytes.start
            };
            if end >= next_start {
                top = bottom;
                continue;
            }
            let mut shown = Vec::new();
            if top > 0.0 && frame.width > 0.0 {
                shown.push(Frame { x: 0.0, y: 0.0, width: frame.width, height: top });
            }
            if end > row.bytes.start {
                let mirrored = crate::desktop::text::loom_text_right_to_left(self.block, index as u32);
                let part = TableRange { start: row.bytes.start, count: end - row.bytes.start };
                self.pieces(part, |_, x, width| {
                    let right = (x - frame.x) + width;
                    let left = if mirrored { x - frame.x } else { 0.0 };
                    let band_w = (right - left).max(0.0);
                    let band_h = (bottom - top).max(0.0);
                    if band_w > 0.0 && band_h > 0.0 {
                        shown.push(Frame { x: left, y: top, width: band_w, height: band_h });
                    }
                    Ok(())
                })?;
            }
            return Ok(Some(shown));
        }
        Ok(None)
    }
}

fn reveal_byte_end(text: &str, count: usize) -> u32 {
    let mut byte = 0_usize;
    let mut utf16 = 0_usize;
    for cluster in characters(text) {
        let next = utf16 + cluster.encode_utf16().count();
        if count < next {
            return byte as u32;
        }
        byte += cluster.len();
        utf16 = next;
    }
    text.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_rects_merges_near_widths_and_pads_like_swift() {
        let near = block_rects(vec![
            Frame { x: 10., y: 20., width: 120., height: 18. },
            Frame { x: 10., y: 40., width: 95., height: 18. },
        ]);
        assert_eq!(near[0], Frame { x: 5., y: 17., width: 130., height: 23. });
        assert_eq!(near[1], Frame { x: 5., y: 37., width: 130., height: 23. });

        let stepped = block_rects(vec![
            Frame { x: 10., y: 20., width: 140., height: 18. },
            Frame { x: 10., y: 40., width: 60., height: 18. },
        ]);
        assert_eq!(stepped[0].width, 150.);
        assert_eq!(stepped[1].width, 70.);
    }

    #[test]
    fn block_corners_produces_outer_radii_and_concave_inner_fillets() {
        let rects = block_rects(vec![
            Frame { x: 10., y: 20., width: 140., height: 18. },
            Frame { x: 10., y: 38., width: 60., height: 18. },
        ]);
        let min_x = rects.iter().map(|r| r.x).fold(f64::INFINITY, f64::min);
        let max_x = rects.iter().map(|r| r.x + r.width).fold(f64::NEG_INFINITY, f64::max);
        let corners = block_corners(&rects, BLOCK_OUTER_RADIUS, BLOCK_INNER_RADIUS);
        let inner: Vec<&BlockCorner> = corners
            .iter()
            .filter(|c| c.inner && c.center[0] >= min_x && c.center[0] <= max_x)
            .collect();
        let outer: Vec<&BlockCorner> = corners.iter().filter(|c| !c.inner).collect();
        assert_eq!(inner.len(), 1);
        assert!(!inner[0].left);
        assert!(inner[0].top);
        assert_eq!(inner[0].line, 1);
        assert!((inner[0].center[0] - inner[0].point[0] - BLOCK_INNER_RADIUS).abs() < 1e-6);
        assert!((inner[0].center[1] - inner[0].point[1] - BLOCK_INNER_RADIUS).abs() < 1e-6);
        assert!(outer.iter().any(|c| c.line == 0 && c.left && c.top));
        assert!(outer.iter().any(|c| c.line == 0 && !c.left && !c.top));
        assert!(outer.iter().any(|c| c.line == 1 && !c.left && !c.top));
    }

    #[test]
    fn reveal_byte_end_snaps_to_grapheme_boundaries() {
        assert_eq!(reveal_byte_end("Hello", 2), 2);
        assert_eq!(reveal_byte_end("A😀B", 1), 1);
        assert_eq!(reveal_byte_end("A😀B", 2), 1);
        assert_eq!(reveal_byte_end("A😀B", 3), 5);
        assert_eq!(reveal_byte_end("e\u{0301}x", 1), 0);
        assert_eq!(reveal_byte_end("e\u{0301}x", 2), 3);
    }
}

