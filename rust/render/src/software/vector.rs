//! `Op::Vector`: the drawing of an inline vector picture. The window plans
//! the picture into a list of clipped, faded groups and paths in the page's
//! points; the list is drawn here by the same painter, cut by the frame of the
//! picture, with the opacity of its layer.

use super::{Edges, PaintError, Painter};
use crate::{
    list::{DisplayList, Error},
    picture_layer::PictureLayer,
    runtime::{DisplayLayer, Op},
    vector::VectorDrawing,
};

impl Painter<'_> {
    pub(super) fn vector(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        op: Op,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let Op::Vector { frame, picture, color, tint } = op else {
            return Err(Error::Resource.into());
        };
        let resources = self.runtime.resources;
        let plan;
        let list = if let Some((sources, trust)) = resources.vector_source(layer) {
            let stroke = resources.layout().map(|layout| layout.vector_stroke(layer.element)).unwrap_or_default();
            plan = VectorDrawing::stroked(sources, op, trust, stroke)?;
            plan.list()
        } else {
            resources.vector(layer, frame, picture, color, tint)?
        };
        let part = clip.intersect(Edges::frame(frame).device(self.scale, !self.rounded_clip));
        if !part.positive() || layer.opacity <= 0. {
            return Ok(());
        }
        list.validate()?;
        self.listed(image, list, part, layer.opacity as f32)
    }

    /// A list drawn inside `part` with an opacity of its own.
    fn listed(&self, image: &mut PictureLayer, list: DisplayList<'_>, part: Edges, opacity: f32) -> Result<(), PaintError> {
        let nested = Painter {
            list,
            runtime: self.runtime,
            glyphs: self.glyphs,
            pictures: self.pictures,
            scale: self.scale,
            rounded_clip: self.rounded_clip,
            transformed: self.transformed,
            depth: self.depth,
            effects: self.effects,
            flat_frost: self.flat_frost,
            behind: self.behind,
        };
        if opacity == 1. {
            return nested.draw(image, list.commands, part);
        }
        let mut group = PictureLayer::covering(part.points(1.))?;
        let area = group.area();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        nested.draw(&mut group, list.commands, whole.intersect(part))?;
        image.composite(&group, opacity)?;
        Ok(())
    }
}
