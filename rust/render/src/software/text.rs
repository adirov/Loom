use super::{
    Affine, BoxShape, Edges, Error, Frame, PaintError, Painter, PictureLayer, Quad, bgra, packed,
};
use crate::{
    list::{MAX_COMMANDS, TextLine, frame_ok},
    page_text::{
        BlockPart, QuoteBox, TextBackground, TextLayer, between_pixels, field_clip, icon_clip,
    },
    quote_bar,
    selection_shape::{self, Step},
    runtime::{Align, DisplayLayer, Rgba},
    word_dust::{SIDE, specks, visible_words},
};
use loom_pixels::{Area, Element, Image, Outline, Place, Run, Runs};

fn faded(color: u32, opacity: f64) -> u32 {
    if opacity == 1. {
        return color;
    }
    let alpha = (f64::from(color & 255) / 255. * opacity * 255.).round() as u32;
    color & !255 | alpha
}

fn text_box(frame: Frame, radii: [f32; 4], color: u32) -> Quad {
    Quad {
        shape: BoxShape {
            frame,
            radii,
            smooth: false,
        },
        color,
        ..Default::default()
    }
}

fn block_contour(path: &mut Vec<Element>, frame: Frame, part: BlockPart) {
    match part {
        BlockPart::Rect { radii, .. } => {
            let shape = BoxShape {
                frame,
                radii,
                smooth: false,
            };
            crate::glass::rounded_contour(shape, 0., |verb, points| {
                path.push(match (verb, points) {
                    (0, &[x, y]) => Element::Move([x, y]),
                    (1, &[x, y]) => Element::Line([x, y]),
                    (3, &[a, b, c, d, x, y]) => Element::Curve([a, b], [c, d], [x, y]),
                    (4, &[]) => Element::Close,
                    _ => unreachable!(),
                });
            });
        }
        BlockPart::Fillet { left, top, .. } => {
            const ARC: f64 = 0.5522847498;
            let (x, right) = (frame.x, frame.x + frame.width);
            let (y, bottom) = (frame.y, frame.y + frame.height);
            let (px, cx) = if left { (right, x) } else { (x, right) };
            let (py, cy) = if top { (y, bottom) } else { (bottom, y) };
            let mut bend = [
                [px, cy],
                [px, cy + (py - cy) * ARC],
                [cx + (px - cx) * ARC, py],
                [cx, py],
            ];
            if left != top {
                bend.reverse();
            }
            path.extend([
                Element::Move([px, py]),
                Element::Line(bend[0]),
                Element::Curve(bend[1], bend[2], bend[3]),
                Element::Close,
            ]);
        }
        BlockPart::Corner { .. } => {}
    }
}

fn corner_contours(path: &mut Vec<Element>, group: &[TextBackground]) {
    for corners in group.split_inclusive(|part| matches!(part.block, Some(BlockPart::Corner { closes: true, .. }))) {
        if !matches!(corners[0].block, Some(BlockPart::Corner { .. })) {
            continue;
        }
        selection_shape::contour(corners, |step| {
            path.push(match step {
                Step::Move(to) => Element::Move(to),
                Step::Line(to) => Element::Line(to),
                Step::Curve(a, b, to) => Element::Curve(a, b, to),
                Step::Close => Element::Close,
            });
        });
    }
}

pub struct GlyphMask<'a> {
    pub origin: [i32; 2],
    pub width: usize,
    pub coverage: &'a [u8],
    pub rgba: [f32; 4],
}

pub struct GlyphPicture<'a> {
    pub origin: [i32; 2],
    pub width: usize,
    pub bgra: &'a [u8],
    pub opacity: f32,
}

pub enum Glyph<'a> {
    Mask(GlyphMask<'a>),
    Picture(GlyphPicture<'a>),
}

impl<'a> From<GlyphMask<'a>> for Glyph<'a> {
    fn from(mask: GlyphMask<'a>) -> Self {
        Self::Mask(mask)
    }
}

pub trait GlyphSource {
    fn glyphs(
        &self,
        line: TextLine,
        scale: f32,
        draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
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
        if !entry.attachments.is_empty() && self.pictures.is_none() {
            return Err(Unsupported("text attachment"));
        }
        if !entry.turns.is_empty() {
            return Err(Unsupported("turned text"));
        }
        let shift = resources.search_shift(layer)?;
        if !resources.text_parts(layer)?.parts.is_empty() {
            return Err(Unsupported("changing text"));
        }
        let outer = clip;
        if let Some(bounds) = entry.clip {
            if !frame_ok(bounds) {
                return Err(Error::Geometry.into());
            }
            if bounds.width == 0. || bounds.height == 0. {
                return Ok(());
            }
            clip = clip.intersect(Edges::frame(bounds).device(self.scale, false));
        }
        let cost = entry.lines.len()
            + entry.backgrounds.len()
            + entry.spoilers.len()
            + 3 * entry.quotes.len()
            + entry.attachments.len()
            + entry.icons.len();
        let mut remaining = MAX_COMMANDS.checked_sub(cost).ok_or(Error::Limit)?;
        if !entry.quotes.is_empty() {
            self.quotes(image, entry.quotes, layer.opacity, clip, &mut remaining)?;
        }
        let media = !entry.icons.is_empty() || !entry.attachments.is_empty() || entry.emoji != 0;
        let mut words = clip;
        if let Some(bounds) = resources
            .layout()
            .and_then(|layout| field_clip(layout, layer, frame, entry.attachments, entry.icons))
        {
            let bounds = Frame {
                x: bounds.x + shift,
                ..bounds
            };
            words = words.intersect(Edges::frame(bounds).device(self.scale, false));
        }
        if !entry.backgrounds.is_empty() {
            self.backgrounds(image, entry.backgrounds, false, layer.opacity, words)?;
        }
        for mut line in entry.lines.iter().copied() {
            line.opacity *= layer.opacity as f32;
            self.line(image, line, words)?;
        }
        if !entry.backgrounds.is_empty() {
            self.backgrounds(image, entry.backgrounds, true, layer.opacity, words)?;
        }
        if !entry.spoilers.is_empty() {
            let shown = resources
                .layout()
                .map_or(0., |layout| layout.uncovered(layer.element));
            self.dust(
                image,
                entry.spoilers,
                color,
                layer.opacity * (1. - shown),
                clip,
                remaining,
            )?;
        }
        if media {
            self.inline_content(image, layer, entry, clip, outer)?;
        }
        Ok(())
    }

    fn dust(
        &self,
        image: &mut PictureLayer,
        words: &[Frame],
        color: Rgba,
        opacity: f64,
        clip: Edges,
        mut remaining: usize,
    ) -> Result<(), PaintError> {
        let display = self
            .runtime
            .resources
            .text_display()
            .unwrap_or(self.runtime.display);
        let (size, _) = display
            .surface()
            .ok_or(PaintError::Unsupported("text spoiler viewport"))?;
        let time = display.drawing().map_or(0., |scene| scene.dust_time());
        if !time.is_finite() || words.iter().any(|&word| !frame_ok(word)) {
            return Err(Error::Geometry.into());
        }
        if !clip.positive() || opacity <= 0. || color[3] <= 0. {
            return Ok(());
        }
        let mut transform = Affine::IDENTITY;
        if self.transformed {
            let mut parent = self.behind;
            while let Some(group) = parent {
                transform = transform.then(group.place);
                parent = group.parent;
            }
            transform.tx /= self.scale;
            transform.ty /= self.scale;
        }
        let (visible, _, rate) = visible_words(words, transform, size);
        let rgb = packed(color, 1.) & !255;
        let mut rows = Runs::default();
        for (index, word) in visible.enumerate() {
            specks(word, index as u64 + 1, rate, time, |x, y, alpha| {
                remaining = remaining.checked_sub(1).ok_or(Error::Limit)?;
                let part = Edges::frame(Frame {
                    x,
                    y,
                    width: SIDE,
                    height: SIDE,
                })
                .device(self.scale, false)
                .intersect(clip);
                if !part.positive() {
                    return Ok(());
                }
                let run = Run {
                    start: part.left.round() as i64,
                    end: part.right.round() as i64,
                    value: 1.,
                };
                rows.top = part.top.round() as i64;
                let height = (part.bottom.round() as i64 - rows.top) as usize;
                rows.runs.clear();
                rows.runs.resize(height, run);
                rows.ends.clear();
                rows.ends.extend(1..=height);
                let ink = rgb | u32::from((color[3] * (alpha * opacity) * 255.).round() as u8);
                image.ink().canvas_mut().fill(bgra(ink), &rows);
                Ok(())
            })?;
        }
        Ok(())
    }

    fn inline_content(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        entry: TextLayer<'_>,
        clip: Edges,
        outer: Edges,
    ) -> Result<(), PaintError> {
        let images = entry.attachments;
        let first = images.len().checked_sub(entry.emoji).ok_or(Error::Index)?;
        let bounds = self
            .runtime
            .resources
            .layout()
            .and_then(|layout| icon_clip(layout, layer, images, entry.icons));
        let clipped = |at, clip: Edges| match &bounds {
            Some((range, rect)) if range.contains(&at) => {
                clip.intersect(Edges::frame(*rect).device(self.scale, false))
            }
            _ => clip,
        };
        let pictures = |image: &mut PictureLayer, range: std::ops::Range<usize>, clip| {
            for at in range {
                let mut picture = images[at];
                if !picture.valid() {
                    return Err(Error::Geometry.into());
                }
                picture.opacity *= layer.opacity as f32;
                let clip = clipped(at, clip);
                if picture.tint.is_some() && picture.shape.radii == [0.; 4] {
                    let rect = Edges::frame(picture.image).device(self.scale, true);
                    let shape = Edges::frame(picture.shape.frame).device(self.scale, true);
                    let part = clip.intersect(shape).intersect(rect);
                    if part.positive() && part != rect {
                        let mut cut = PictureLayer::covering(part.points(1.))?;
                        self.picture(&mut cut, picture, clip)?;
                        image.composite(&cut, 1.)?;
                        continue;
                    }
                }
                self.picture(image, picture, clip)?;
            }
            Ok::<_, PaintError>(())
        };
        pictures(image, 0..first, clip)?;
        for (index, mut mark) in entry.icons.iter().copied().enumerate() {
            if !mark.valid() {
                return Err(Error::Geometry.into());
            }
            mark.color = faded(mark.color, layer.opacity);
            let area = clipped(images.len() + index, clip);
            if mark.color & 255 != 0 && area.positive() {
                mark.draw(Affine::IDENTITY, |list| {
                    list.validate()?;
                    Painter {
                        list,
                        shades: None,
                        ..*self
                    }
                    .draw(image, list.commands, area)
                })?;
            }
        }
        pictures(image, first..images.len(), outer)
    }

    fn fill_text_path(
        &self,
        image: &mut PictureLayer,
        clip: Edges,
        elements: &[Element],
        color: u32,
    ) {
        let ink = image.ink();
        ink.save();
        ink.clip(&Outline::Rect([
            clip.left,
            clip.top,
            clip.right,
            clip.bottom,
        ]));
        let place = Place {
            a: self.scale,
            b: 0.,
            c: 0.,
            d: self.scale,
            tx: 0.,
            ty: 0.,
        };
        ink.fill(
            &Outline::Path {
                elements,
                place,
                unit: self.scale,
            },
            bgra(color),
        );
        ink.restore();
    }

    fn backgrounds(
        &self,
        image: &mut PictureLayer,
        backgrounds: &[TextBackground],
        covers_text: bool,
        opacity: f64,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let mut path = Vec::new();
        for group in backgrounds.chunk_by(|a, b| {
            a.block.is_some()
                && a.block.map(BlockPart::group) == b.block.map(BlockPart::group)
                && a.color == b.color
                && a.covers_text == b.covers_text
        }) {
            let mark = group[0];
            if mark.covers_text != covers_text {
                continue;
            }
            if group.iter().any(|part| !part.valid()) {
                return Err(Error::Geometry.into());
            }
            let color = faded(mark.color, opacity);
            if color & 255 == 0 || !clip.positive() {
                continue;
            }
            if mark.block.is_none() {
                self.quad(image, text_box(mark.frame, [mark.radius; 4], color), clip)?;
            } else {
                path.clear();
                for part in group {
                    block_contour(&mut path, part.frame, part.block.unwrap());
                }
                corner_contours(&mut path, group);
                self.fill_text_path(image, clip, &path, color);
            }
        }
        Ok(())
    }

    fn quotes(
        &self,
        image: &mut PictureLayer,
        quotes: &[QuoteBox],
        opacity: f64,
        clip: Edges,
        remaining: &mut usize,
    ) -> Result<(), PaintError> {
        let mut path = Vec::new();
        for quote in quotes {
            let frame = quote.frame;
            if !frame_ok(frame) {
                return Err(Error::Geometry.into());
            }
            self.quad(
                image,
                text_box(frame, [3.; 4], packed(quote.fill, opacity)),
                clip,
            )?;
            if let Some(header) = quote.header {
                let top = Frame {
                    height: 22.,
                    ..frame
                };
                self.quad(
                    image,
                    text_box(top, [3., 3., 0., 0.], packed(header, opacity)),
                    clip,
                )?;
            }
            let bar = Frame {
                width: quote_bar::WIDTH,
                ..frame
            };
            let edge = clip.intersect(Edges::frame(bar).device(self.scale, false));
            if !edge.positive() {
                continue;
            }
            self.quad(
                image,
                text_box(frame, [3.; 4], packed(quote.bar.color, opacity)),
                edge,
            )?;
            let visible = (clip.top / self.scale - bar.y)..(clip.bottom / self.scale - bar.y);
            quote.bar.stripes_in(bar, 3., visible, |ink, points| {
                *remaining = remaining.checked_sub(1).ok_or(Error::Limit)?;
                if let Some((&start, rest)) = points.split_first() {
                    path.clear();
                    path.push(Element::Move(start));
                    path.extend(rest.iter().copied().map(Element::Line));
                    path.push(Element::Close);
                    self.fill_text_path(image, clip, &path, packed(ink, opacity));
                }
                Ok::<_, Error>(())
            })?;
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
        source.glyphs(line, self.scale as f32, &mut |glyph| match glyph {
            Glyph::Mask(mask) => mask.paint(image, clip, &mut runs),
            Glyph::Picture(picture) => picture.paint(image, clip),
        })
    }
}

fn seen(
    origin: [i32; 2],
    [width, height]: [usize; 2],
    clip: Edges,
) -> Result<Option<Area>, PaintError> {
    if width > 4096 || height > 4096 {
        return Err(Error::Limit.into());
    }
    let [left, top] = origin.map(i64::from);
    let area = Area {
        columns: left.max(clip.left.round() as i64)..(left + width as i64).min(clip.right.round() as i64),
        rows: top.max(clip.top.round() as i64)..(top + height as i64).min(clip.bottom.round() as i64),
    };
    Ok((!area.columns.is_empty() && !area.rows.is_empty()).then_some(area))
}

impl GlyphPicture<'_> {
    fn paint(&self, image: &mut PictureLayer, clip: Edges) -> Result<(), PaintError> {
        let row = self.width * 4;
        if row == 0 || !self.bgra.len().is_multiple_of(row) || !(0. ..=1.).contains(&self.opacity) {
            return Err(Error::Resource.into());
        }
        let height = self.bgra.len() / row;
        let Some(area) = seen(self.origin, [self.width, height], clip)? else {
            return Ok(());
        };
        let pixels = Image::new(self.bgra, self.width, height, row).ok_or(Error::Resource)?;
        let [left, top] = self.origin.map(|n| n as f32);
        let place = [left, top, left + self.width as f32, top + height as f32];
        image.ink().canvas_mut().draw_bilinear(pixels, &area, place, self.opacity);
        Ok(())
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
        let Some(area) = seen(self.origin, [self.width, height], clip)? else {
            return Ok(());
        };
        let [left, top] = self.origin.map(i64::from);
        let (first, last) = (area.columns.start, area.columns.end);
        let (from, to) = (area.rows.start, area.rows.end);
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
