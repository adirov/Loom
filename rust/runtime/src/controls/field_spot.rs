use super::{
    Point,
    caret_places::{Place, content},
    characters::Characters,
    field::FieldError,
    field_display::{FieldGeometry, FieldSpot},
    field_geometry::{FieldBytes, FieldLayout, ShapedField},
};
use crate::model::Frame;

pub(super) fn contains(frame: Frame, point: Point) -> bool {
    point.x >= frame.x && point.x < frame.x + frame.width && point.y >= frame.y && point.y < frame.y + frame.height
}

impl<S: ShapedField> FieldLayout<'_, S> {
    fn line_at(&self, y: f64) -> usize {
        let Some(last) = self.lines.len().checked_sub(1) else {
            return 0;
        };
        let height = self.lines.get(1).map_or(1.0, |line| (line.baseline - self.lines[0].baseline).max(1.0));
        (((y - self.placement.top) / height) as usize).min(last)
    }

    fn unit_at(&self, rules: &impl Characters, line: usize, byte: usize) -> Result<usize, FieldError> {
        let prefix = match self.bytes {
            FieldBytes::Secure { grapheme_ends } => {
                return Ok((byte / 3).checked_sub(1).map_or(0, |last| grapheme_ends.get(last).copied().unwrap_or(self.edit.length())));
            }
            FieldBytes::Plain { prefix } => prefix,
        };
        let end = content(self.edit.text(), prefix, self.lines, line).map(|content| prefix + content.end);
        let byte = end.map_or(byte, |end| byte.min(end));
        self.edit.grapheme_boundary(rules, self.edit.utf16_for_byte(byte.saturating_sub(prefix)), false)
    }

    pub fn spot_at(&self, rules: &impl Characters, point: Point) -> Result<FieldSpot, FieldError> {
        let line = self.line_at(point.y);
        let Some(row) = self.lines.get(line).filter(|_| !self.edit.text().is_empty()) else {
            return Ok(FieldSpot { offset: 0, line: 0, at_glyph: false });
        };
        let area = self.placement.area;
        let x = if self.wraps && self.shape.is_right_to_left(line) { point.x.min(area.x + area.width) } else { point.x };
        let local = x - self.lead(*row);
        let offset = self.unit_at(rules, line, self.shape.byte_at(line, local))?;
        let glyph = FieldSpot { offset, line, at_glyph: true };
        if matches!(self.bytes, FieldBytes::Secure { .. }) {
            return Ok(glyph);
        }
        let distance = |place: &Place| (place.x - local).abs();
        let places = self.shape.caret_places(line);
        let Some((places, nearest)) = places.as_ref().and_then(|places| {
            let nearest = places.places().iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
            Some((places, nearest))
        }) else {
            return Ok(glyph);
        };
        if distance(nearest) + 0.5 >= (self.shape.glyph_x(line, self.byte(offset)) - local).abs() {
            return Ok(glyph);
        }
        let is_near = places.place(offset).is_some_and(|place| distance(&place) <= distance(nearest) + 0.5);
        Ok(FieldSpot { offset: if is_near { offset } else { nearest.unit }, line, at_glyph: false })
    }

    pub fn holds_selection(&self, point: Point) -> bool {
        let mut held = false;
        if contains(self.placement.area, point) {
            self.rects(self.edit.selection(), |frame| held |= contains(frame, point));
        }
        held
    }
}

#[cfg(test)]
#[path = "field_spot_tests.rs"]
mod tests;
