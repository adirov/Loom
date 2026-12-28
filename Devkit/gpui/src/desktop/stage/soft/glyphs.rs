use super::{Glyphs, Mark, channels, glyph, text};
use crate::desktop::stage::snapped;
use gpui::{Bounds, FontId, GlyphId, Hsla, Pixels, RenderGlyphParams, UNSMOOTHED_GLYPH, point, rgba};
use loom_render::{
    list::{Error, TextLine},
    software::{Glyph, GlyphMask, GlyphPicture, GlyphSource, PaintError},
};
use std::cell::RefCell;

pub(super) fn parameters(
    font_id: FontId,
    glyph_id: GlyphId,
    font_size: Pixels,
    is_emoji: bool,
) -> RenderGlyphParams {
    RenderGlyphParams {
        font_id,
        glyph_id,
        font_size,
        subpixel_variant: point(0, 0),
        scale_factor: 1.,
        is_emoji,
        subpixel_rendering: false,
        dilation: UNSMOOTHED_GLYPH,
    }
}

pub(super) fn panel_spot(origin: [f32; 2], [left, top]: [f32; 2], scale: f32) -> [i32; 2] {
    [origin[0] - left, origin[1] - top].map(|v| (v * scale).round() as i32)
}

fn bar(
    bounds: Bounds<Pixels>,
    clip: Option<[i32; 2]>,
    scale: f32,
    color: Hsla,
    draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
) -> Result<(), PaintError> {
    let [left, top, right, bottom] =
        [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(|edge| snapped(edge, scale));
    let [from, to] = clip.map_or([left, right], |[from, to]| [left.max(from as f32), right.min(to as f32)]);
    let (width, height) = (to - from, bottom - top);
    if width <= 0. || height <= 0. {
        return Ok(());
    }
    if !(width <= 4096. && height <= 4096.) {
        return Err(Error::Limit.into());
    }
    draw(Glyph::Mask(GlyphMask {
        origin: [from as i32, top as i32],
        width: width as usize,
        coverage: &vec![u8::MAX; width as usize * height as usize],
        rgba: channels(color),
    }))
}

struct DesktopGlyphs {
    borrowed: bool,
    cache: RefCell<Glyphs>,
}

pub fn with_glyphs<T>(paint: impl FnOnce(&dyn GlyphSource) -> T) -> T {
    paint(&DesktopGlyphs {
        borrowed: text::loom_ink_begin(),
        cache: RefCell::default(),
    })
}

impl Drop for DesktopGlyphs {
    fn drop(&mut self) {
        if self.borrowed {
            text::loom_ink_end();
        }
    }
}

impl GlyphSource for DesktopGlyphs {
    fn glyphs(
        &self,
        line: TextLine,
        scale: f32,
        draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        let clip = text::batch::line_clip(line.block, line.line)?.map(|range| {
            [range.start, range.end].map(|x| ((line.x + x * line.scale) * scale).round() as i32)
        });
        let block = text::block(line.block).ok_or(Error::Resource)?;
        let mut marks = block
            .marks(
                line.line as usize,
                line.x,
                line.baseline,
                line.scale,
                line.opacity,
                line.tint.map(|color| rgba(color).into()),
            )
            .ok_or(Error::Resource)?;
        marks.sort_by_key(|mark| matches!(mark, Mark::Glyph { .. }));
        let mut cache = self.cache.try_borrow_mut().map_err(|_| Error::Resource)?;
        for mark in marks {
            let (origin, font_id, glyph_id, size, color, is_emoji) = match mark {
                Mark::Glyph { origin, font_id, glyph_id, size, color, is_emoji } => {
                    (origin, font_id, glyph_id, size, color, is_emoji)
                }
                Mark::Rect(bounds, color) => {
                    bar(bounds, clip, scale, color, draw)?;
                    continue;
                }
            };
            if !(0. ..=4096.).contains(&(f32::from(size) * scale))
                || !origin.iter().all(|v| (v * scale).is_finite())
            {
                return Err(Error::Limit.into());
            }
            let mut params = parameters(font_id, glyph_id, size, is_emoji);
            params.scale_factor = scale;
            let [x, y] = if is_emoji {
                text::device_spot(origin, size, true, scale).0
            } else {
                panel_spot(origin, [0.; 2], scale)
            };
            let ink = glyph(&mut cache, params, color).ok_or(Error::Resource)?;
            if ink.place.is_empty() {
                continue;
            }
            let [width, height] = [ink.place.size.width.0, ink.place.size.height.0].map(|side| side as usize);
            let depth = if is_emoji { 4 } else { 1 };
            if width.checked_mul(height).and_then(|cells| cells.checked_mul(depth)) != Some(ink.pixels.len()) {
                return Err(Error::Resource.into());
            }
            let x = x.checked_add(ink.place.origin.x.0).ok_or(Error::Geometry)?;
            let y = y.checked_add(ink.place.origin.y.0).ok_or(Error::Geometry)?;
            let columns = clip.map_or(0..width, |[left, right]| {
                let offset = |v: i32| v.saturating_sub(x).max(0) as usize;
                offset(left)..offset(right).min(width)
            });
            if columns.is_empty() {
                continue;
            }
            let rgba = channels(color);
            if is_emoji {
                let mut bgra = Vec::with_capacity(columns.len() * height * 4);
                for row in ink.pixels.as_chunks::<4>().0.chunks_exact(width) {
                    bgra.extend(row[columns.clone()].iter().flat_map(|&[r, g, b, a]| [b, g, r, a]));
                }
                draw(Glyph::Picture(GlyphPicture {
                    origin: [x + columns.start as i32, y],
                    width: columns.len(),
                    bgra: &bgra,
                    opacity: rgba[3],
                }))?;
            } else if columns.len() < width {
                for (i, row) in ink.pixels.chunks_exact(width).enumerate() {
                    draw(Glyph::Mask(GlyphMask {
                        origin: [x + columns.start as i32, y.checked_add(i as i32).ok_or(Error::Geometry)?],
                        width: columns.len(),
                        coverage: &row[columns.clone()],
                        rgba,
                    }))?;
                }
            } else {
                draw(Glyph::Mask(GlyphMask {
                    origin: [x, y],
                    width,
                    coverage: &ink.pixels,
                    rgba,
                }))?;
            }
        }
        Ok(())
    }
}
