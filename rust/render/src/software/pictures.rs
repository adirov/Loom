use super::{
    Affine, Area, CornerClip, Edges, Error, Frame, PaintError, Painter, PictureLayer, integral,
};
use crate::{
    TableRange,
    list::{Command, DisplayList, Picture, frame_ok},
    runtime::{DisplayLayer, Op},
};
use std::ops::Range;
pub use loom_pixels::Image as Bitmap;

pub trait PictureSource {
    fn edge_width(&self) -> loom_pixels::EdgeWidth {
        loom_pixels::EdgeWidth::Fixed
    }

    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError>;
}

impl Painter<'_> {
    pub(super) fn placed_picture(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        frame: Frame,
        radius: f64,
        clip: Edges,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if self.pictures.is_none() {
            return Err(Unsupported("picture"));
        }
        let resources = self.runtime.resources;
        let mut picture = if let Some(list) = resources.placed_picture(layer)? {
            list.validate()?;
            match list.commands {
                [Command::Picture(index)] => list.pictures[*index as usize],
                [] => return Ok(()),
                _ => {
                    let pictures: Vec<_> = list.pictures.iter().map(|picture| picture.transformed(self.moved)).collect();
                    let list = DisplayList { pictures: &pictures, ..list };
                    return Painter {
                        fade: self.fade * layer.opacity as f32,
                        ..self.listing(list)
                    }
                    .draw(image, list.commands, clip);
                }
            }
        } else {
            let mut picture = resources.picture(layer, frame)?;
            picture.shape.frame = frame;
            picture.shape.radii = [radius.max(0.) as f32; 4];
            picture
        };
        picture = picture.transformed(self.moved);
        picture.opacity *= layer.opacity as f32;
        if !picture.valid() {
            return Err(Error::Geometry.into());
        }
        self.picture(image, picture, clip)
    }

    pub(super) fn has_pieces(&self, commands: &[Command]) -> Result<bool, PaintError> {
        let [Command::Layers(TableRange { start, count: 1 })] = *commands else {
            return Ok(false);
        };
        let (index, runtime) = (start as usize, self.runtime);
        let Some(layer) = runtime.display.layers.get(index) else {
            return Ok(false);
        };
        if !matches!(runtime.display.ops(index), [Op::Picture { .. }]) || runtime.has_hosted_content(layer.instance) {
            return Ok(false);
        }
        let list = runtime.resources.placed_picture(layer)?;
        Ok(list.is_some_and(|list| list.commands.len() > 1))
    }

    pub(super) fn paint_bitmap(
        &self,
        image: &mut PictureLayer,
        shape: crate::list::BoxShape,
        picture_image: Frame,
        opacity: f32,
        tint: Option<u32>,
        grows: f32,
        clip: Edges,
        pixels: Bitmap<'_>,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if self.projected {
            return Err(Unsupported("transformed picture"));
        }
        let whole = !self.transformed && (crate::clip::off_grid(shape.frame, self.scale) || !integral(clip));
        let [bounds, rect] = [shape.frame, picture_image].map(|frame| Edges::frame(frame).device(self.scale, !whole));
        let clip = if whole { clip.outward() } else { clip };
        if !frame_ok(bounds.points(1.)) || !frame_ok(rect.points(1.)) {
            return Err(Error::Geometry.into());
        }
        let clipped = clip.intersect(bounds);
        let visible = clipped.intersect(rect);
        let partial = visible.positive() && !integral(visible);
        if partial
            && (opacity < 1. || shape.radii != [0.; 4] || !integral(clip))
        {
            return Err(Unsupported("picture between pixels"));
        }
        if !visible.positive() || opacity == 0. {
            return Ok(());
        }
        let area = Area {
            columns: visible.left as i64..visible.right as i64,
            rows: visible.top as i64..visible.bottom as i64,
        };
        let place = [rect.left, rect.top, rect.right, rect.bottom].map(|v| v as f32);
        let side = picture_image.width.max(picture_image.height) as f32 * self.scale as f32 * grows.max(1.);
        let sampled = |canvas: &mut loom_pixels::Canvas, pixels: Bitmap<'_>| {
            let [left, top, right, bottom] = place;
            let [width, height] = pixels.size().map(|side| side as f32);
            let (pixels, place) = if right - left == width && bottom - top == height {
                let [x, y] = [left, top].map(|edge| (edge - 0.5).ceil());
                (pixels, [x, y, x + width, y + height])
            } else if partial || bounds.intersect(rect) == rect {
                (pixels, place)
            } else {
                let part = whole_texels(shape.frame, picture_image, pixels.size())
                    .and_then(|[columns, rows]| pixels.part(columns, rows));
                let (pixels, Edges { left, top, right, bottom }) = match part {
                    Some(part) => (part, bounds.intersect(rect)),
                    None => (pixels, Edges::frame(picture_image).device(self.scale, false)),
                };
                (pixels, [left, top, right, bottom].map(|edge| edge as f32))
            };
            if partial {
                draw_fitted(canvas, pixels, visible, place);
            } else {
                canvas.draw_bilinear(pixels, &area, place, opacity);
            }
        };
        let draw = |layer: &mut PictureLayer| {
            pixels.with_reduction(side, |pixels| {
                let canvas = layer.ink().canvas_mut();
                let Some(tint) = tint else {
                    return sampled(canvas, pixels);
                };
                let [width, height] = pixels.size();
                let tinted = pixels.tinted(tint);
                if let Some(pixels) = Bitmap::new(&tinted, width, height, width * 4) {
                    sampled(canvas, pixels);
                }
            });
        };
        let radius = shape.radii[0];
        if shape.radii == [0.; 4] {
            draw(image);
        } else {
            let mut rounded = PictureLayer::covering(visible.points(1.))?;
            draw(&mut rounded);
            if shape.radii == [radius; 4] {
                rounded.keep_corners(
                    CornerClip {
                        frame: bounds.intersect(rect).points(1.),
                        radius: f64::from(radius) * self.scale,
                        corners: [true; 4],
                        smooth: shape.smooth,
                    },
                    Affine::IDENTITY,
                )?;
            } else {
                let mut mask = rounded.empty();
                self.quad(
                    &mut mask,
                    crate::list::Quad {
                        shape: crate::list::BoxShape {
                            frame: bounds.intersect(rect).points(self.scale),
                            radii: shape.radii,
                            smooth: shape.smooth,
                        },
                        color: u32::MAX,
                        ..crate::list::Quad::default()
                    },
                    visible,
                )?;
                rounded.keep_alpha(&mask)?;
            }
            image.composite(&rounded, 1.)?;
        }
        Ok(())
    }

    pub(super) fn picture(
        &self,
        image: &mut PictureLayer,
        picture: Picture,
        clip: Edges,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        let source = self.pictures.ok_or(Unsupported("picture"))?;
        let mut supplied = false;
        source.pixels(picture.handle, &mut |pixels| {
            if std::mem::replace(&mut supplied, true) {
                return Err(Unsupported("multiple picture frames"));
            }
            self.paint_bitmap(
                image,
                picture.shape,
                picture.image,
                picture.opacity,
                picture.tint,
                picture.grows,
                clip,
                pixels,
            )
        })?;
        if !supplied {
            return Err(Unsupported("missing picture"));
        }
        Ok(())
    }

    pub(super) fn shader_fill(
        &self,
        image: &mut PictureLayer,
        fill: crate::list::ShaderFill,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if fill.shape.frame.width <= 0. || fill.shape.frame.height <= 0. || !clip.positive() {
            return Ok(());
        }
        let side = crate::shader_fills::SHARP_SIDE;
        let pixels = fill.kind.raster(side, 1., &fill.arguments, fill.time);
        let n = side as usize;
        let bitmap = Bitmap::new(&pixels, n, n, n * 4).ok_or(Error::Geometry)?;
        self.paint_bitmap(image, fill.shape, fill.shape.frame, 1., None, 1., clip, bitmap)
    }
}

fn whole_texels(shown: Frame, image: Frame, size: [usize; 2]) -> Option<[Range<usize>; 2]> {
    let axes = |frame: Frame| [[frame.x, frame.width], [frame.y, frame.height]].map(|axis| axis.map(|v| v as f32));
    let ([columns, rows], [across, down]) = (axes(shown), axes(image));
    let inside = |shown: [f32; 2], image: [f32; 2]| shown[0] >= image[0] && shown[0] + shown[1] <= image[0] + image[1];
    let whole = inside(columns, across) && inside(rows, down);
    let part = |shown: [f32; 2], image: [f32; 2], count: usize| {
        let first = shown[0].max(image[0]);
        let length = if whole { shown[1].min(image[1]) } else { (shown[0] + shown[1]).min(image[0] + image[1]) - first };
        let begin = (first - image[0]) / image[1] * count as f32;
        let share = length / image[1] * count as f32;
        let end = begin + share;
        if begin < count as f32 - 0.5 && end > 0.5 && (begin.fract() != 0. || end.fract() != 0.) {
            return None;
        }
        let first = (begin.round() as usize).min(count - 1);
        Some(first..first + (share.round() as usize).clamp(1, count - first))
    };
    Some([part(columns, across, size[0])?, part(rows, down, size[1])?])
}

fn draw_fitted(
    canvas: &mut loom_pixels::Canvas,
    pixels: Bitmap<'_>,
    visible: Edges,
    place: [f32; 4],
) {
    fn spans(from: f64, to: f64) -> [(std::ops::Range<i64>, i64, bool); 3] {
        let [start, end] = [from, to].map(|edge| (edge * 4. + 0.5).floor() as i64);
        let first = start.div_euclid(4);
        let last = end.div_euclid(4);
        let offset = start.rem_euclid(4);
        let whole = first + i64::from(offset != 0);
        [
            (first..whole.min(last), 4 - offset, true),
            (whole..last, 4, true),
            (last..last + 1, end - start.max(last * 4), false),
        ]
    }
    let across = spans(visible.left, visible.right);
    for (rows, height, includes_fourth) in spans(visible.top, visible.bottom) {
        if rows.is_empty() || height == 0 {
            continue;
        }
        for (columns, width, _) in &across {
            if columns.is_empty() || *width == 0 {
                continue;
            }
            let area = Area {
                columns: columns.clone(),
                rows: rows.clone(),
            };
            let alpha = width * height * 16 - i64::from(*width == 4 && includes_fourth);
            let coverage = alpha as f32 * (1. / 255.);
            canvas.draw_bilinear(pixels, &area, place, coverage);
        }
    }
}
