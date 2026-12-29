pub mod block_layout;
pub mod figure;
pub mod glyph_mask;
pub mod glyph_reuse;
pub mod letters;
pub mod line_fit;
pub mod line_geometry;
pub mod line_metrics;
pub mod paint;
pub mod stack;

use crate::{
    TableRange,
    list::{Error, TextLine},
};
pub use loom_runtime::{
    layout::text::{MeasuredLine, PlacedLine},
    model::Value,
    span_storage::SpanRun,
    values::Values,
};

pub struct Utf16Cursor<'a> {
    text: &'a str,
    units: usize,
    bytes: usize,
    ascii: bool,
}

impl<'a> Utf16Cursor<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, units: 0, bytes: 0, ascii: text.is_ascii() }
    }

    pub fn byte(&mut self, offset: usize) -> usize {
        if self.ascii {
            self.bytes = offset.min(self.text.len());
            self.units = self.bytes;
            return self.bytes;
        }
        if offset < self.units {
            self.bytes = 0;
            self.units = 0;
        }
        if self.units < offset {
            for ch in self.text[self.bytes..].chars() {
                let next = self.units + ch.len_utf16();
                if next > offset {
                    break;
                }
                self.bytes += ch.len_utf8();
                self.units = next;
                if next == offset {
                    break;
                }
            }
        }
        self.bytes
    }
}

pub fn line_end(text: &str, start: usize, end: usize) -> usize {
    if end > start && text.as_bytes().get(end - 1) == Some(&b'\n') {
        end - 1
    } else {
        end
    }
}

pub fn for_each_run(
    source: &str,
    runs: &[SpanRun],
    mut visit: impl FnMut(TableRange, Value) -> Result<(), Error>,
) -> Result<(), Error> {
    if source.len() > 1 << 20 || runs.len() > crate::list::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    if runs.is_empty() && !source.is_empty() {
        return visit(
            TableRange {
                start: 0,
                count: source.len() as u32,
            },
            Value::Null,
        );
    }
    let mut cursor = Utf16Cursor::new(source);
    for run in runs {
        if run.location as usize != cursor.units {
            return Err(Error::Index);
        }
        let end = run.location.checked_add(run.length).ok_or(Error::Index)? as usize;
        let start = cursor.bytes as u32;
        let bytes = cursor.byte(end) as u32;
        if cursor.units != end {
            return Err(Error::Index);
        }
        visit(
            TableRange {
                start,
                count: bytes - start,
            },
            run.attributes,
        )?;
    }
    if cursor.bytes != source.len() {
        return Err(Error::Index);
    }
    Ok(())
}

impl TextLine {
    pub fn transformed(mut self, transform: crate::geometry::Affine) -> Result<Self, Error> {
        let (x, y) = transform.apply(f64::from(self.x), f64::from(self.baseline));
        self.x = x as f32;
        self.baseline = y as f32;
        self.scale = (f64::from(self.scale) * transform.magnitude()) as f32;
        self.valid().then_some(self).ok_or(Error::Geometry)
    }

    pub fn placed(block: u32, line: PlacedLine, origin: [f64; 2]) -> Result<Self, Error> {
        let x = (line.x + origin[0]) as f32;
        let baseline = (line.baseline + origin[1]) as f32;
        if !x.is_finite() || !baseline.is_finite() {
            return Err(Error::Geometry);
        }
        Ok(Self {
            block,
            line: line.line.try_into().map_err(|_| Error::Index)?,
            x,
            baseline,
            scale: 1.,
            opacity: 1.,
            tint: None,
        })
    }
}

pub use loom_runtime::layout::text::{TextAlignment, TextFlow};

pub fn place_lines(
    target: &mut Vec<TextLine>,
    block: u32,
    flow: &TextFlow<'_>,
    origin: [f64; 2],
    alignment: TextAlignment,
    natural: bool,
) -> Result<TableRange, Error> {
    let lines = flow.place(alignment, natural);
    let start = target.len();
    let count = lines.len();
    if start.saturating_add(count) > crate::list::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    target.reserve(count);
    for line in lines {
        match TextLine::placed(block, line, origin) {
            Ok(item) => target.push(item),
            Err(error) => {
                target.truncate(start);
                return Err(error);
            }
        }
    }
    Ok(TableRange {
        start: start as u32,
        count: count as u32,
    })
}

pub use loom_runtime::{
    host::{DrawsSymbol, TextCluster, TextFacts, TextFont, TextFrame, TextQueries, TextQuery, TextRow, TextStyles},
    access::{AccessHost, TextLink, text_links},
    identity::InstanceId,
    letters::characters,
    session::{EvaluatedProperty, Session},
};
pub use loom_runtime::display::FoundMark;
pub use loom_runtime::layout::{
    engine::TextAnswer,
    page::{ImageItem, ShownLetter, ShownText, TextHost, TextItem, TextPress, TextSpot, plain_text, span_text},
    text::{FirstLineIndent, LineGrid},
};
