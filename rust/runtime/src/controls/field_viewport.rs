use super::{
    Point,
    field_display::FieldGeometry,
    field_geometry::{FieldBytes, FieldLayout, Placement, ShapedField},
    field_style::FieldMode,
    text_drag::LONGEST_SCROLL,
};
use std::ops::RangeInclusive;

impl<S: ShapedField> FieldLayout<'_, S> {
    pub fn reach(&self, offset: usize, hint: bool, has_suffix: bool) -> RangeInclusive<f64> {
        let p = self.placement;
        let x = self.caret(offset, None).x - p.left;
        if self.wraps || hint {
            return x..=x;
        }
        let Some(first) = self.lines.first() else {
            return x..=x;
        };
        let edge = if offset == 0 && matches!(self.bytes,FieldBytes::Plain{prefix} if prefix>0) {
            0
        } else if has_suffix && offset == self.edit.length() {
            first.end
        } else {
            return x..=x;
        };
        let end = (p.left + p.hang + first.lead) - p.left + self.shape.glyph_x(0, edge);
        if (end - x).abs() + 2.0 <= p.area.width {
            x.min(end)..=x.max(end)
        } else {
            x..=x
        }
    }
}

#[derive(Default)]
pub struct FieldViewport {
    pub scroll: f64,
    pub shift: f64,
    revealed: Option<[f64; 4]>,
}

impl FieldViewport {
    pub fn pull(&mut self, placement: &mut Placement, multiline: bool, by: Point) -> bool {
        let moved = |offset: f64, by: f64, limit: f64| (offset + by.clamp(-LONGEST_SCROLL, LONGEST_SCROLL)).min(limit).max(0.0);
        let before = (self.scroll, self.shift);
        let shown = before.0.min(placement.overflow);
        if multiline {
            self.scroll = moved(self.scroll, by.y, placement.overflow);
        } else {
            let limit = (placement.text_width + 2.0 - placement.area.width).max(0.0);
            self.shift = moved(self.shift, by.x, limit);
        }
        placement.top += shown - self.scroll.min(placement.overflow);
        placement.left += before.1 - self.shift;
        before != (self.scroll, self.shift)
    }

    pub fn reveal(
        &mut self,
        layout: &FieldLayout<'_, impl ShapedField>,
        mode: FieldMode,
        block_height: f64,
        has_suffix: bool,
        always: bool,
    ) -> bool {
        let p = layout.placement;
        let sizes = [p.area.width, p.area.height, p.text_width, block_height];
        if !always && self.revealed == Some(sizes) {
            return false;
        }
        self.revealed = Some(sizes);
        let offset = layout.edit.caret();
        if mode.multiline {
            let caret = layout.caret(offset, None);
            let kept = self.scroll.min(p.overflow);
            let above = caret.y - 5.0;
            let below = (caret.y + caret.height - p.area.height) + 5.0;
            let scroll = (kept + if above < 0.0 { above } else { below.max(0.0) })
                .min(p.overflow)
                .max(0.0);
            let changed = scroll != self.scroll;
            self.scroll = scroll;
            return changed;
        }
        let width = p.area.width;
        let reach = layout.reach(offset, mode.hint, has_suffix);
        let desired = if *reach.start() < self.shift {
            *reach.start()
        } else {
            self.shift.max(*reach.end() + 2.0 - width)
        };
        let shift = desired.min((p.text_width + 2.0 - width).max(0.0)).max(0.0);
        let changed = shift != self.shift;
        self.shift = shift;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        controls::{
            field::TextEdit,
            field_geometry::{Line, Placement},
        },
        layout::{style::Align, tree::Kind},
        model::Frame,
    };
    use std::ops::Range;

    struct Monospace;
    impl ShapedField for Monospace {
        fn glyph_x(&self, _: usize, byte: usize) -> f64 {
            byte as f64 * 5.0
        }
        fn byte_at(&self, _: usize, x: f64) -> usize {
            (x / 5.0).round() as usize
        }
        fn extents(&self, _: usize, _: Range<usize>, _: impl FnMut(RangeInclusive<f64>)) {}
    }

    fn mode(multiline: bool) -> FieldMode {
        FieldMode {
            kind: Kind::TextField,
            multiline,
            wraps: multiline,
            mirrored: false,
            hint: false,
            align: Align::Start,
        }
    }

    #[test]
    fn a_long_value_shows_its_affixes_at_either_end() {
        let mut edit = TextEdit::new("0123456789", 0, false);
        let area = Frame {
            x: 0.,
            y: 0.,
            width: 28.,
            height: 18.,
        };
        let mut view = FieldViewport::default();
        for (caret, shift) in [(10, 64.), (0, 0.)] {
            edit.select(caret, caret);
            let l = FieldLayout {
                edit: &edit,
                bytes: FieldBytes::Plain { prefix: 4 },
                shape: &Monospace,
                lines: &[Line {
                    start: 0,
                    end: 18,
                    lead: 0.,
                    baseline: 8.,
                }],
                placement: Placement {
                    area,
                    clip: area,
                    left: -view.shift,
                    top: 0.,
                    hang: 0.,
                    text_width: 90.,
                    overflow: 0.,
                },
                ascent: 8.,
                descent: 2.,
                hint_at_end: false,
                wraps: false,
                spot: None,
            };
            assert!(view.reveal(&l, mode(false), 10., true, true));
            assert_eq!(view.shift, shift);
        }
    }

    #[test]
    fn resizing_reveals_a_multiline_caret_once_per_new_size() {
        let edit = TextEdit::new("abc", 0, true);
        let mut view = FieldViewport::default();
        for (height, over, changed, expected) in [
            (27., 20., true, 8.),
            (27., 20., false, 8.),
            (42., 5., true, 5.),
        ] {
            let area = Frame {
                x: 0.,
                y: 0.,
                width: 20.,
                height,
            };
            let top = 5. - view.scroll.min(over);
            let l = FieldLayout {
                edit: &edit,
                bytes: FieldBytes::Plain { prefix: 0 },
                shape: &Monospace,
                lines: &[Line {
                    start: 0,
                    end: 3,
                    lead: 0.,
                    baseline: 23.,
                }],
                placement: Placement {
                    area,
                    clip: area,
                    left: 0.,
                    top,
                    hang: 0.,
                    text_width: 15.,
                    overflow: over,
                },
                ascent: 8.,
                descent: 2.,
                hint_at_end: false,
                wraps: true,
                spot: None,
            };
            assert_eq!(view.reveal(&l, mode(true), 37., false, false), changed);
            assert_eq!(view.scroll, expected);
        }
    }
}
