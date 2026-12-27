use crate::Frame;
use loom_runtime::{
    controls::{
        field::TextEdit,
        field_display::ActiveField,
        field_geometry::{FieldBox, FieldBytes, FieldLayout, Line, ShapedField},
        field_style::FieldMode,
        field_viewport::FieldViewport,
    },
    identity::InstanceId,
    layout::{style::Align, tree::Kind},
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
        [width, height]: [f64; 2],
        shape: &impl ShapedField,
        end: usize,
        has_suffix: bool,
    ) -> f64 {
        let known = self.shown.as_ref().filter(|(id, _)| *id == active.identity);
        let is_edited = known.is_none_or(|(_, edit)| *edit != active.edit);
        if known.is_none() {
            self.viewport = FieldViewport::default();
        }
        if is_edited {
            self.shown = Some((active.identity, active.edit.clone()));
        }
        let hint = active.prefix == 0 && active.edit.text().is_empty();
        let placement = FieldBox {
            area,
            multiline: false,
            mirrored: false,
            hint,
            margin: 0.,
            scroll: 0.,
            shift: self.viewport.shift,
            rounding: 0.,
        }
        .place(width, height, shape.glyph_x(0, end));
        let layout = FieldLayout {
            edit: &active.edit,
            bytes: FieldBytes::Plain { prefix: active.prefix },
            shape,
            lines: &[Line { end, ..Line::default() }],
            placement,
            ascent: 0.,
            descent: 0.,
            hint_at_end: false,
            wraps: false,
            spot: None,
        };
        let mode = FieldMode {
            kind: Kind::TextField,
            multiline: false,
            hint,
            mirrored: false,
            wraps: false,
            align: Align::Start,
        };
        self.viewport.reveal(&layout, mode, height, has_suffix, is_edited);
        self.viewport.shift
    }
}
