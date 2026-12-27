use crate::Frame;
use loom_runtime::{
    controls::{
        field::TextEdit,
        field_display::ActiveField,
        field_geometry::{FieldBytes, FieldLayout, Line, ShapedField},
        field_style::FieldMode,
        field_viewport::FieldViewport,
    },
    identity::InstanceId,
    layout::{box_model::Size, style::Align, tree::Kind},
};

#[derive(Default)]
pub struct FieldView {
    shown: Option<(InstanceId, TextEdit)>,
    viewport: FieldViewport,
}

impl FieldView {
    pub(crate) fn leave(&mut self, id: InstanceId) {
        if self.shown.as_ref().is_some_and(|(shown, _)| *shown == id) {
            *self = Self::default();
        }
    }

    pub(crate) fn shift(
        &mut self,
        active: &ActiveField,
        area: Frame,
        size: Size,
        shape: &impl ShapedField,
        lines: &[Line],
        [ascent, descent]: [f64; 2],
        has_suffix: bool,
    ) -> [f64; 2] {
        let known = self.shown.as_ref().filter(|(id, _)| *id == active.identity);
        let is_edited = known.is_none_or(|(_, edit)| *edit != active.edit);
        if known.is_none() {
            self.viewport = FieldViewport::default();
        }
        if is_edited {
            self.shown = Some((active.identity, active.edit.clone()));
        }
        let multiline = active.edit.multiline;
        let hint = active.prefix.is_empty() && active.edit.text().is_empty();
        let mode = FieldMode {
            kind: Kind::TextField,
            multiline,
            hint,
            mirrored: false,
            wraps: multiline,
            align: Align::Start,
        };
        let end = lines.first().map_or(0., |line| shape.glyph_x(0, line.end));
        let placement = mode.place(area, size, end, self.viewport.scroll, self.viewport.shift, 0.);
        let layout = FieldLayout {
            edit: &active.edit,
            bytes: FieldBytes::Plain { prefix: active.prefix.len() },
            shape,
            lines,
            placement,
            ascent,
            descent,
            hint_at_end: false,
            wraps: multiline,
            spot: None,
        };
        self.viewport.reveal(&layout, mode, size.height, has_suffix, is_edited);
        [self.viewport.shift, self.viewport.scroll.min(placement.overflow)]
    }
}
