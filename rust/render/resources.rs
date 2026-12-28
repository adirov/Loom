use super::{Error, TableRange};
use crate::desktop::{media, text};
use std::{marker::PhantomData, rc::Rc};

#[derive(Clone, Copy)]
pub struct Face<'a> {
    pub family: &'a str,
    pub size: f32,
    pub weight: f32,
    pub flags: u32,
    pub color: u32,
}

#[derive(Clone, Copy)]
pub struct Span<'a> {
    pub bytes: TableRange,
    pub face: Face<'a>,
    pub gap: f32,
    pub kern: f32,
    pub attachment: Option<f32>,
}

#[derive(Clone, Copy)]
pub struct Row {
    pub bytes: TableRange,
    pub cut: Option<TableRange>,
}

fn end(range: TableRange) -> Result<u32, Error> {
    range.start.checked_add(range.count).ok_or(Error::Index)
}

fn substring(source: &str, range: TableRange) -> Result<&str, Error> {
    source
        .get(range.start as usize..end(range)? as usize)
        .ok_or(Error::Index)
}

fn valid_face(face: Face<'_>) -> bool {
    face.size.is_finite() && face.weight.is_finite() && face.family.len() <= 1 << 20
}

#[path = "blocks.rs"]
mod blocks;
pub use blocks::TextBlocks;

pub struct ShapedText {
    pub(super) truncated: bool,
    rows: usize,
    handle: u32,
    owner: PhantomData<Rc<()>>,
}

impl ShapedText {
    pub fn prepare(
        source: &str,
        base: Face<'_>,
        spans: &[Span<'_>],
        rows: &[Row],
    ) -> Result<Self, Error> {
        if source.len() > 1 << 20
            || spans.len() > super::MAX_COMMANDS
            || rows.len() > super::MAX_COMMANDS
        {
            return Err(Error::Limit);
        }
        if !valid_face(base) {
            return Err(Error::Geometry);
        }
        let mut next = 0;
        for span in spans {
            if span.bytes.start != next {
                return Err(Error::Index);
            }
            substring(source, span.bytes)?;
            next = end(span.bytes)?;
            if !valid_face(span.face)
                || !span.gap.is_finite()
                || !span.kern.is_finite()
                || span.attachment.is_some_and(|w| !w.is_finite() || w < 0.)
            {
                return Err(Error::Geometry);
            }
        }
        if next as usize != source.len() {
            return Err(Error::Index);
        }
        let mut remaining = 1usize << 20;
        for row in rows {
            remaining = remaining
                .checked_sub(row.bytes.count as usize)
                .ok_or(Error::Limit)?;
            substring(source, row.bytes)?;
            if let Some(cut) = row.cut {
                if cut.start < row.bytes.start || end(cut)? > end(row.bytes)? {
                    return Err(Error::Index);
                }
                substring(source, cut)?;
            }
        }

        let handle = text::batch::prepare(source, base, spans, rows);
        if handle == 0 {
            return Err(Error::Resource);
        }
        Ok(Self {
            handle,
            rows: rows.len(),
            truncated: rows.iter().any(|row| row.cut.is_some()),
            owner: PhantomData,
        })
    }

    pub fn handle(&self) -> u32 {
        self.handle
    }
}

pub struct TextPiece {
    handle: u32,
    passes: u32,
    source: u32,
    owner: PhantomData<Rc<()>>,
}

impl ShapedText {
    pub(super) fn become_piece(&mut self, mut piece: TextPiece) {
        if piece.handle != 0 {
            std::mem::swap(&mut self.handle, &mut piece.handle);
        }
    }

    pub fn piece(&self, bytes: TableRange, token: bool) -> Result<TextPiece, Error> {
        let piece = text::loom_text_piece(self.handle, bytes.start, end(bytes)?, token);
        Ok(TextPiece {
            handle: piece.id,
            passes: piece.count,
            source: self.handle,
            owner: PhantomData,
        })
    }
}

impl TextPiece {
    pub(super) fn rows(&self) -> impl Iterator<Item = u32> {
        (0..self.passes).map(|index| text::loom_text_pass(self.handle, index).line)
    }

    pub(super) fn first_line(&self) -> Option<u32> {
        (self.passes > 0).then(|| text::loom_text_pass(self.handle, 0).line)
    }

    pub fn lines(
        &self,
        source: &[super::TextLine],
    ) -> impl Iterator<Item = Result<super::TextLine, Error>> {
        (0..self.passes).map(move |index| {
            let pass = text::loom_text_pass(self.handle, index);
            let line = source.get(pass.line as usize).ok_or(Error::Index)?;
            if line.block != self.source || line.line != pass.line {
                return Err(Error::Resource);
            }
            Ok(super::TextLine {
                block: self.handle,
                line: index,
                ..*line
            })
        })
    }
}

impl Drop for TextPiece {
    fn drop(&mut self) {
        if self.handle != 0 {
            text::batch::release(self.handle);
        }
    }
}

impl Drop for ShapedText {
    fn drop(&mut self) {
        text::batch::release(self.handle);
    }
}

pub struct DecodedPicture {
    session: u64,
    handle: u32,
    owner: PhantomData<Rc<()>>,
}

impl DecodedPicture {
    pub(super) fn create() -> Self {
        Self {
            handle: media::loom_image_create(),
            session: media::loom_image_session(),
            owner: PhantomData,
        }
    }

    pub fn rgba(width: u32, height: u32, pixels: &[u8]) -> Result<Self, Error> {
        let picture = Self::create();
        picture.replace(width, height, pixels)?;
        Ok(picture)
    }

    pub fn from_shared(id: u64) -> Result<Self, Error> {
        loom_bridge::with_decoded_picture(id, Self::from_bitmap).ok_or(Error::Resource)?
    }

    pub fn replace_shared(&self, id: u64) -> Result<(), Error> {
        loom_bridge::with_decoded_picture(id, |bitmap| self.replace_bitmap(bitmap))
            .ok_or(Error::Resource)?
    }

    pub fn from_bitmap(bitmap: &loom_render::picture::PictureBitmap) -> Result<Self, Error> {
        let picture = Self::create();
        picture.replace_bitmap(bitmap)?;
        Ok(picture)
    }

    pub fn replace_bitmap(
        &self,
        bitmap: &loom_render::picture::PictureBitmap,
    ) -> Result<(), Error> {
        let [w, h] = bitmap.size();
        self.replace_rows(w, h, bitmap.stride(), bitmap.bgra())
    }

    pub fn from_layer(layer: &loom_render::picture_layer::PictureLayer) -> Result<Self, Error> {
        let picture = Self::create();
        picture.replace_layer(layer)?;
        Ok(picture)
    }

    pub fn replace_layer(
        &self,
        layer: &loom_render::picture_layer::PictureLayer,
    ) -> Result<(), Error> {
        let area = layer.area();
        let width = (area.columns.end - area.columns.start) as usize;
        let height = (area.rows.end - area.rows.start) as usize;
        self.replace_rows(width, height, width * 4, layer.bgra())
    }

    fn replace_rows(&self, w: usize, h: usize, stride: usize, pixels: &[u8]) -> Result<(), Error> {
        let dimension = |n| u32::try_from(n).map_err(|_| Error::Limit);
        media::loom_image_push_rows(
            self.handle()?,
            dimension(w)?,
            dimension(h)?,
            dimension(stride)?,
            Some(pixels.into()),
        )
        .then_some(())
        .ok_or(Error::Resource)
    }

    pub fn replace(&self, width: u32, height: u32, pixels: &[u8]) -> Result<(), Error> {
        if self.session == media::loom_image_session()
            && media::loom_image_push(self.handle, width, height, Some(pixels.into()))
        {
            Ok(())
        } else {
            Err(Error::Resource)
        }
    }

    pub fn replace_in_strips(&self, width: u32, height: u32, pixels: &[u8]) -> Result<(), Error> {
        media::strips::push(self.handle()?, width, height, pixels).then_some(()).ok_or(Error::Resource)
    }

    pub fn handle(&self) -> Result<u32, Error> {
        (self.session == media::loom_image_session())
            .then_some(self.handle)
            .ok_or(Error::Resource)
    }
}

impl Drop for DecodedPicture {
    fn drop(&mut self) {
        media::release_hosted(self.session, self.handle);
    }
}

#[path = "paragraphs.rs"]
mod paragraphs;
pub use paragraphs::{Cluster, Paragraphs};

pub use loom_render::text::{MeasuredLine, PlacedLine, Value, Values};

#[derive(Clone, Copy)]
pub struct RunStyle<'a> {
    pub face: Face<'a>,
    pub gap: f32,
    pub kern: f32,
    pub attachment: Option<f32>,
}

impl ShapedText {
    pub fn prepare_runtime<'a>(
        values: Values<'a>,
        value: Value,
        base: Face<'a>,
        rows: &[Row],
        scratch: &mut Vec<Span<'a>>,
        mut style: impl FnMut(Value) -> Result<RunStyle<'a>, Error>,
    ) -> Result<Self, Error> {
        let (id, runs) = match value {
            Value::Spans(id) => {
                let spans = values.spans(id).map_err(|_| Error::Index)?;
                (spans.text, spans.runs)
            }
            Value::String(id) => (id, &[][..]),
            _ => return Err(Error::Resource),
        };
        let source = values.string(id).map_err(|_| Error::Index)?;
        scratch.clear();
        loom_render::text::for_each_run(source, runs, |bytes, attributes| {
            let RunStyle {
                face,
                gap,
                kern,
                attachment,
            } = style(attributes)?;
            scratch.push(Span {
                bytes,
                face,
                gap,
                kern,
                attachment,
            });
            Ok(())
        })?;
        Self::prepare(source, base, scratch, rows)
    }

    pub fn measured_line(&self, line: u32, right_to_left: bool) -> Result<MeasuredLine, Error> {
        if !text::batch::has_line(self.handle, line) {
            return Err(Error::Index);
        }
        Ok(MeasuredLine {
            width: f64::from(text::loom_text_line_width(self.handle, line)),
            right_to_left,
        })
    }
}

pub use media::runtime_samples::{Samples, Sampling};

#[path = "glyph.rs"]
mod glyph;
pub use glyph::{
    GlyphMask, GlyphMasks, InkMask, Level, Metrics, line_breaks, line_breaks_rc, reading_parts, set_features,
};

#[path = "measured.rs"]
mod measured;
pub use loom_render::text::{FirstLineIndent, LineGrid, TextAnswer, TextHost, TextItem};
pub use measured::Measured;

pub use media::named_pictures::NamedPictures;
pub use media::media_players::MediaPlayers;
