use super::{Area, Bitmap, Edges, Error, PaintError, Painter, PictureLayer};
use crate::list::{PixelPicture, frame_ok};

impl Painter<'_> {
    pub(super) fn pixels(
        &self,
        image: &mut PictureLayer,
        picture: &PixelPicture,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let source = &picture.source;
        if source.bgra.len() > 1 << 22 {
            return Err(PaintError::Unsupported("pixels over 4 MiB"));
        }
        let width = source.width as usize;
        let height = source.height as usize;
        let invalid = PaintError::Unsupported("invalid pixel rows");
        let stride = width.checked_mul(4).ok_or(invalid)?;
        if height.checked_mul(stride) != Some(source.bgra.len()) {
            return Err(invalid);
        }
        let pixels = Bitmap::new(&source.bgra, width, height, stride).ok_or(invalid)?;
        let rect = Edges::frame(picture.frame).device(self.scale, false);
        if !frame_ok(rect.points(1.)) {
            return Err(Error::Geometry.into());
        }
        let visible = clip.intersect(rect);
        if visible.positive() {
            let area = Area {
                columns: visible.left as i64..visible.right as i64,
                rows: visible.top as i64..visible.bottom as i64,
            };
            let place = [rect.left, rect.top, rect.right, rect.bottom].map(|v| v as f32);
            image
                .ink()
                .canvas_mut()
                .draw_bilinear(pixels, &area, place, 1.);
        }
        Ok(())
    }
}
