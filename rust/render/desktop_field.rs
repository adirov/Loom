use super::super::resources::{LineGrid, Row};
use crate::desktop::text;
use loom_render::{
    Frame,
    drawing::Ink,
    list::TextLine,
    page_text::{
        TextOutput,
        caret_places::{CaretPlaces, FieldText},
        field::TextEdit,
        field_display::{FieldInks, FieldPaint},
        field_geometry::{FieldBytes, FieldLayout, Line, Placement, ShapedField},
    },
    runtime::{Align, DisplayLayer, Op, PageLayout, Rgba, Size},
};
use std::ops::{Range, RangeInclusive};

const MISSPELLED: Rgba = [1., 59. / 255., 48. / 255., 1.];
const MISSPELLED_DARK: Rgba = [1., 69. / 255., 58. / 255., 1.];

pub(in crate::desktop) struct Shape<'a> {
    rows: &'a [TextLine],
    text: FieldText<'a>,
}

impl<'a> Shape<'a> {
    pub(in crate::desktop) fn new(rows: &'a [TextLine], lines: &'a [Line], prefix: &'a str, edit: &'a TextEdit) -> Self {
        Self { rows, text: FieldText { prefix, edit, lines } }
    }
}

impl ShapedField for Shape<'_> {
    fn glyph_x(&self, line: usize, byte: usize) -> f64 {
        let row = self.rows[line];
        text::loom_text_x(row.block, row.line, byte as u32).into()
    }

    fn byte_at(&self, line: usize, x: f64) -> usize {
        let row = self.rows[line];
        text::loom_text_byte(row.block, row.line, x as f32) as usize
    }

    fn caret_places(&self, line: usize) -> Option<CaretPlaces> {
        if !self.rows.iter().any(|row| text::loom_text_right_to_left(row.block, row.line)) {
            return None;
        }
        let glyph = |byte| text::batch::glyph_edges(self.rows[line], byte);
        self.text.caret_places(line, |byte| self.glyph_x(line, byte), glyph)
    }

    fn is_right_to_left(&self, line: usize) -> bool {
        self.text.is_right_to_left(line)
    }

    fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
        let row = self.rows[line];
        let (start, end) = (bytes.start as u32, bytes.end as u32);
        for i in 0..text::loom_text_extents(row.block, row.line, start, end) {
            let edge = |right| {
                f64::from(text::loom_text_extent_edge(
                    row.block, row.line, start, end, i, right,
                ))
            };
            emit(edge(false)..=edge(true));
        }
    }
}

pub(in crate::desktop) fn shift(
    output: &mut TextOutput<'_>,
    area: Frame,
    size: Size,
    block: u32,
    rows: &[Row],
    grid: &LineGrid,
    has_suffix: bool,
) -> [f64; 2] {
    let Some(active) = output.active_field() else {
        return [0.; 2];
    };
    let (mut lines, mut drawn) = (Vec::with_capacity(rows.len()), Vec::with_capacity(rows.len()));
    for (index, row) in rows.iter().enumerate() {
        let (start, baseline) = (row.bytes.start as usize, grid.baseline(index));
        lines.push(Line { start, end: start + row.bytes.count as usize, lead: 0., baseline });
        drawn.push(TextLine { block, line: index as u32, x: 0., baseline: baseline as f32, scale: 1., opacity: 1., tint: None });
    }
    let height = [text::loom_text_ascent(block), text::loom_text_descent(block)].map(f64::from);
    output.field_shift(area, size, &Shape::new(&drawn, &lines, &active.prefix, &active.edit), &lines, height, has_suffix)
}

pub(super) fn paint(
    layout: &PageLayout,
    layer: &DisplayLayer,
    area: Frame,
    glyphs: Op,
    rows: &[TextLine],
) -> Option<Vec<Op>> {
    let active = layout.active_field(layer.instance);
    let misspelled = layout.misspelled(layer.element);
    let (edit, prefix) = match (active, misspelled) {
        (Some(active), _) => (&active.edit, &active.prefix),
        (None, Some(field)) => (&field.edit, &field.prefix),
        (None, None) => return None,
    };
    let rows = if layout.layout.tree.n(layer.element).kind == loom_render::Kind::TokenField {
        &rows[rows.partition_point(|row| row.tint.is_some())..]
    } else {
        rows
    };
    let first = rows.first()?;
    let Op::Text { color, align, .. } = glyphs else {
        return None;
    };
    let lines: Vec<_> = rows
        .iter()
        .map(|row| {
            let left = text::loom_text_byte(row.block, row.line, -f32::MAX) as usize;
            let right = text::loom_text_byte(row.block, row.line, f32::MAX) as usize;
            Line {
                start: left.min(right),
                end: left.max(right),
                lead: f64::from(row.x) - area.x,
                baseline: row.baseline.into(),
            }
        })
        .collect();
    let hint = prefix.is_empty() && edit.text().is_empty();
    let field = FieldLayout {
        edit,
        bytes: FieldBytes::Plain {
            prefix: prefix.len(),
        },
        shape: &Shape::new(rows, &lines, prefix, edit),
        lines: &lines,
        placement: Placement {
            area,
            clip: area,
            left: area.x,
            top: 0.,
            hang: 0.,
            text_width: area.width,
            overflow: 0.,
        },
        ascent: text::loom_text_ascent(first.block).into(),
        descent: text::loom_text_descent(first.block).into(),
        hint_at_end: hint && align == Align::End,
        wraps: edit.multiline,
        spot: None,
    };
    let mut inks = FieldInks::from_theme(&layout.theme, Ink::NONE, Ink::NONE);
    inks.foreground = color;
    if let Some(caret) = active.and_then(|active| active.caret) {
        inks.caret = caret;
    }
    let mut text = vec![glyphs];
    if let Some(misspelled) = misspelled {
        let color = if layout.theme.dark { MISSPELLED_DARK } else { MISSPELLED };
        field.dots(&misspelled.marks, |frame| {
            text.push(Op::Fill { frame, color, radius: frame.width / 2., ellipse: false });
        });
    }
    let mut ops = Vec::new();
    let mut blink = active.map(|active| active.blink);
    FieldPaint {
        active: active.zip(blink.as_mut()).map(|(active, blink)| (&active.edit, blink)),
        drop: None,
        key_window: active.is_some_and(|active| active.key_window),
        time: layout.field_time().unwrap_or(0.),
        inks: &inks,
    }
    .paint(&field, &text, &mut ops);
    Some(ops)
}
