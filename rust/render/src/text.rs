pub mod figure;
pub mod glyph_mask;
pub mod paint;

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

pub fn for_each_run(
    source: &str,
    runs: &[SpanRun],
    mut visit: impl FnMut(TableRange, Value) -> Result<(), Error>,
) -> Result<(), Error> {
    if source.len() > 1 << 20 || runs.len() > crate::list::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    let mut units = 0u32;
    let mut bytes = 0u32;
    let mut chars = source.chars();
    for run in runs {
        if run.location != units {
            return Err(Error::Index);
        }
        let end = units.checked_add(run.length).ok_or(Error::Index)?;
        let start = bytes;
        while units < end {
            let ch = chars.next().ok_or(Error::Index)?;
            units += ch.len_utf16() as u32;
            bytes += ch.len_utf8() as u32;
        }
        if units != end {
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
    if runs.is_empty() && !source.is_empty() {
        visit(
            TableRange {
                start: 0,
                count: source.len() as u32,
            },
            Value::Null,
        )?;
    } else if bytes as usize != source.len() {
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
