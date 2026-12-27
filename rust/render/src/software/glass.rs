use super::{PaintError, Painter};
use crate::{geometry::Edges, list::Glass, picture_layer::PictureLayer};

impl Painter<'_> {
    pub(super) fn glass(
        &self,
        image: &mut PictureLayer,
        glass: Glass,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if self.effects && glass.program.count > 0 {
            return Err(PaintError::Unsupported("glass lens"));
        }
        if let Some(shadow) = glass.shadow() {
            self.box_shadow(image, shadow, clip)?;
        }
        self.quad(image, glass.panel, clip)
    }
}
