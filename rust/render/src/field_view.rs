use crate::Frame;
use loom_runtime::{
    controls::{
        field::TextEdit,
        field_display::ActiveField,
        field_drag::FieldRoom,
        field_geometry::{FieldBytes, FieldLayout, Line, ShapedField},
        field_style::FieldMode,
        field_viewport::FieldViewport,
    },
    identity::InstanceId,
    layout::{box_model::Size, style::Align, tree::Kind},
};

#[derive(Default)]
pub struct FieldView {
    shown: Option<(InstanceId, TextEdit, Option<[f64; 2]>)>,
    viewport: FieldViewport,
}

impl FieldView {
    pub(crate) fn leave(&mut self, id: InstanceId) {
        if self.shown.as_ref().is_some_and(|(shown, ..)| *shown == id) {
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
    ) -> FieldRoom {
        let known = self.shown.as_ref().filter(|(id, ..)| *id == active.identity);
        let asked = active.hold.view;
        let is_moved = known.is_none_or(|(_, edit, view)| *edit != active.edit || *view != asked);
        let view = asked.filter(|_| known.is_none_or(|(_, edit, _)| edit.text() == active.edit.text()));
        if known.is_none() {
            self.viewport = FieldViewport::default();
        }
        if let Some([shift, scroll]) = view.filter(|_| is_moved) {
            (self.viewport.shift, self.viewport.scroll) = (shift, scroll);
        }
        if is_moved {
            self.shown = Some((active.identity, active.edit.clone(), asked));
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
        self.viewport.reveal(&layout, mode, size.height, has_suffix, is_moved && view.is_none());
        FieldRoom { view: [self.viewport.shift, self.viewport.scroll.min(placement.overflow)], asked, placement }
    }
}
