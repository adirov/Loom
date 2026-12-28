use super::{Edges, Error, Frame, PaintError, Painter, PictureLayer};
use crate::{
    list::{MAX_COMMANDS, TextLine, frame_ok},
    page_text::{TextLayer, between_pixels},
    runtime::{Align, DisplayLayer, Rgba},
};
use loom_pixels::{Run, Runs};

pub struct GlyphMask<'a> {
    pub origin: [i32; 2],
    pub width: usize,
    pub coverage: &'a [u8],
    pub rgba: [f32; 4],
}

pub trait GlyphSource {
    fn masks(
        &self,
        line: TextLine,
        scale: f32,
        draw: &mut dyn FnMut(GlyphMask<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError>;
}

impl Painter<'_> {
    pub(super) fn text(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        frame: Frame,
        color: Rgba,
        align: Align,
        mut clip: Edges,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if self.glyphs.is_none() {
            return Err(Unsupported("text"));
        }
        let resources = self.runtime.resources;
        if resources
            .layout()
            .is_some_and(|layout| between_pixels(layout, layer, frame, self.scale))
        {
            return Err(Unsupported("text between pixels"));
        }
        let entry = match resources.text_layer(layer) {
            Some(cached) => cached?,
            None => TextLayer {
                lines: resources.text(layer, frame, color, align)?,
                turns: &[],
                backgrounds: resources.text_backgrounds(layer)?,
                spoilers: resources.text_spoilers(layer)?,
                quotes: resources.text_quotes(layer)?,
                icons: resources.text_icons(layer)?,
                attachments: resources.attachments(layer)?,
                emoji: resources.text_emoji(layer)?,
                clip: resources.text_clip(layer)?,
            },
        };
        if !entry.backgrounds.is_empty() {
            return Err(Unsupported("text background"));
        }
        if !entry.spoilers.is_empty() {
            return Err(Unsupported("text spoiler"));
        }
        if !entry.quotes.is_empty() {
            return Err(Unsupported("text quote"));
        }
        if !entry.icons.is_empty() {
            return Err(Unsupported("text icon"));
        }
        if !entry.attachments.is_empty() {
            return Err(Unsupported("text attachment"));
        }
        if !entry.turns.is_empty() {
            return Err(Unsupported("turned text"));
        }
        if resources.search_shift(layer)? != 0. {
            return Err(Unsupported("shifted text"));
        }
        if !resources.text_parts(layer)?.parts.is_empty() {
            return Err(Unsupported("changing text"));
        }
        if let Some(bounds) = entry.clip {
            if !frame_ok(bounds) {
                return Err(Error::Geometry.into());
            }
            clip = clip.intersect(Edges::frame(bounds).device(self.scale, false));
        }
        if entry.lines.len() > MAX_COMMANDS {
            return Err(Error::Limit.into());
        }
        for mut line in entry.lines.iter().copied() {
            line.opacity *= layer.opacity as f32;
            self.line(image, line, clip)?;
        }
        Ok(())
    }

    pub(super) fn line(
        &self,
        image: &mut PictureLayer,
        line: TextLine,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let source = self.glyphs.ok_or(PaintError::Unsupported("text"))?;
        if !line.valid() {
            return Err(Error::Geometry.into());
        }
        let mut runs = Runs::default();
        source.masks(line, self.scale as f32, &mut |mask| {
            mask.paint(image, clip, &mut runs)
        })
    }
}

impl GlyphMask<'_> {
    fn paint(
        &self,
        image: &mut PictureLayer,
        clip: Edges,
        rows: &mut Runs,
    ) -> Result<(), PaintError> {
        if self.width == 0
            || !self.coverage.len().is_multiple_of(self.width)
            || self.rgba.iter().any(|c| !(0. ..=1.).contains(c))
        {
            return Err(Error::Resource.into());
        }
        let height = self.coverage.len() / self.width;
        if self.width > 4096 || height > 4096 {
            return Err(Error::Limit.into());
        }
        let [left, top] = self.origin.map(i64::from);
        let first = left.max(clip.left.round() as i64);
        let last = (left + self.width as i64).min(clip.right.round() as i64);
        let from = top.max(clip.top.round() as i64);
        let to = (top + height as i64).min(clip.bottom.round() as i64);
        if first >= last || from >= to {
            return Ok(());
        }
        rows.top = from;
        rows.runs.clear();
        rows.ends.clear();
        for y in from..to {
            let start = (y - top) as usize * self.width + (first - left) as usize;
            let row = &self.coverage[start..start + (last - first) as usize];
            let mut x = first;
            for same in row.chunk_by(|a, b| a == b) {
                let end = x + same.len() as i64;
                if same[0] != 0 {
                    rows.runs.push(Run {
                        start: x,
                        end,
                        value: f32::from(same[0]) / 255.,
                    });
                }
                x = end;
            }
            rows.ends.push(rows.runs.len());
        }
        let [r, g, b, a] = self.rgba;
        image
            .ink()
            .canvas_mut()
            .fill([b * a, g * a, r * a, a], rows);
        Ok(())
    }
}
