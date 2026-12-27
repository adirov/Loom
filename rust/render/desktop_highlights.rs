use super::{
    Error, TableRange,
    resources::{Face, Row, Span},
};
use loom_render::{
    Frame,
    inline::Band,
    page_text::{TextBackground, TextOutput},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape {
    Plain,
    Badge,
    Pill,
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
    fixed_height: Option<f64>,
    origin_x: f64,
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
            let extent = crate::desktop::text::loom_text_extent(block, index as u32, from, to);
            if extent.right <= extent.left {
                continue;
            }
            let [x, y] = bands[index].origin;
            let left = f64::from(extent.left);
            let right = f64::from(extent.right);
            let (frame, radius) = match highlight.shape {
                Shape::Plain => {
                    let leading = if from == start { highlight.padding } else { 0. };
                    let left = origin_x.max(x + left - leading);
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
                    let line_height = fixed_height
                        .unwrap_or(bands[index].ascent + bands[index].descent)
                        .floor();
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
