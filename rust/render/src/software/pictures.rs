use super::{
    Affine, Area, CornerClip, Edges, Error, Frame, PaintError, Painter, PictureLayer, integral,
};
use crate::{
    list::{Command, Picture, frame_ok},
    runtime::{DisplayLayer, Pose, layer_pose},
};
pub use loom_pixels::Image as Bitmap;

pub trait PictureSource {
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
        if let Some(layout) = resources.layout() {
            if layer_pose(layout, layer) != Pose::default() {
                return Err(Unsupported("transformed picture"));
            }
            if crate::clip::fractional_layer(layout, layer.element, frame, self.scale) {
                return Err(Unsupported("picture between pixels"));
            }
        }
        let mut picture = if let Some(list) = resources.placed_picture(layer)? {
            list.validate()?;
            match list.commands {
                [Command::Picture(index)] => list.pictures[*index as usize],
                [] => return Ok(()),
                _ => return Err(Unsupported("complex picture placement")),
            }
        } else {
            let mut picture = resources.picture(layer, frame)?;
            picture.shape.frame = frame;
            picture.shape.radii = [radius.max(0.) as f32; 4];
            picture
        };
        picture.opacity *= layer.opacity as f32;
        if !picture.valid() {
            return Err(Error::Geometry.into());
        }
        self.picture(image, picture, clip)
    }

    pub(super) fn paint_bitmap(
        &self,
        image: &mut PictureLayer,
        shape: crate::list::BoxShape,
        picture_image: Frame,
        opacity: f32,
        tint: Option<u32>,
        clip: Edges,
        pixels: Bitmap<'_>,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if self.transformed {
            return Err(Unsupported("transformed picture"));
        }
        let bounds = Edges::frame(shape.frame).device(self.scale, true);
        let rect = Edges::frame(picture_image).device(self.scale, true);
        if !frame_ok(bounds.points(1.)) || !frame_ok(rect.points(1.)) {
            return Err(Error::Geometry.into());
        }
        let visible = clip.intersect(bounds).intersect(rect);
        if visible.positive() && !integral(visible) {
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
        let tint = tint.map(|rgba| {
            let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
            [b * a * opacity, g * a * opacity, r * a * opacity, a * opacity]
        });
        let side = picture_image.width.max(picture_image.height) as f32 * self.scale as f32;
        let draw = |layer: &mut PictureLayer| {
            if let Some(tint) = tint {
                let mut result = Ok(());
                pixels.with_reduction(side, |pixels| {
                    result = layer.draw_pixels(
                        pixels,
                        Frame {
                            x: f64::from(place[0]),
                            y: f64::from(place[1]),
                            width: f64::from(place[2] - place[0]),
                            height: f64::from(place[3] - place[1]),
                        },
                        Affine::IDENTITY,
                        false,
                        Some(tint),
                        None,
                    );
                });
                result
            } else {
                pixels.with_reduction(side, |pixels| {
                    let [left, top, right, bottom] = place;
                    let [width, height] = pixels.size().map(|side| side as f32);
                    let place = if right - left == width && bottom - top == height {
                        let [x, y] = [left, top].map(|edge| (edge - 0.5).ceil());
                        [x, y, x + width, y + height]
                    } else {
                        place
                    };
                    layer
                        .ink()
                        .canvas_mut()
                        .draw_bilinear(pixels, &area, place, opacity);
                });
                Ok(())
            }
        };
        let radius = shape.radii[0];
        if shape.radii == [0.; 4] {
            draw(image)?;
        } else {
            let mut rounded = PictureLayer::covering(visible.points(1.))?;
            draw(&mut rounded)?;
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
        self.paint_bitmap(image, fill.shape, fill.shape.frame, 1., None, clip, bitmap)
    }
}
