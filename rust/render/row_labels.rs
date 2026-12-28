use super::{
    Batch, BoxShape, Canvas, Error, Frame, Painter, list, packed, segment_titles::Label, stage,
};
use loom_render::placement::{ImageDrawing, Placement};

impl Painter<'_> {
    pub(super) fn row_label(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        label: u32,
        frame: Frame,
    ) -> Result<(), Error> {
        let row = self
            .scene
            .row_labels
            .get(label as usize)
            .ok_or(Error::Index)?;
        let canvas = Canvas {
            alpha: canvas.alpha * row.opacity,
            ..canvas
        };
        batch.spend(1)?;
        if let Some(size) = row.size {
            let title = Label::new(&row.text, size)?;
            let x = frame.x + (frame.width - title.width) * 0.5;
            title.draw(batch, canvas, Frame { x, ..frame }, packed(row.color, 1.))?;
            batch.labels.push(title.block);
            return Ok(());
        }
        let Some(asset) = self.frame.resources.row_icon(label) else {
            return Ok(());
        };
        let mut drawing = ImageDrawing::default();
        drawing.prepare(
            super::Picture {
                handle: asset.handle,
                time: asset.time,
                shape: BoxShape {
                    frame,
                    ..Default::default()
                },
                image: frame,
                tint: asset.tint,
                opacity: canvas.alpha as f32,
                grows: asset.grows,
            },
            Placement::Fit,
            asset.size,
            loom_render::geometry::Affine::IDENTITY,
            stage(|s| f64::from(s.scale)),
            asset.viewport,
        )?;
        list(batch, canvas, drawing.list(), 1.)
    }
}
