use super::{
    Point,
    characters::Characters,
    field::{FieldError, TextEdit},
    field_display::FieldSpot,
    field_geometry::{FieldBytes, FieldLayout, ShapedField},
    field_viewport::FieldViewport,
    hover::CursorName,
    keyboard::SHIFT,
    search,
    text_drop::{Action, Offer, inside},
};
use crate::{identity::InstanceId, model::Frame};
use std::{borrow::Cow, ops::Range};

const THRESHOLD: f64 = 3.0;
const LABEL_LENGTH: usize = 60;
const EDGE: f64 = 12.0;
pub(crate) const SCROLL_INTERVAL: f64 = 0.05;
pub(crate) const LONGEST_SCROLL: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landing {
    pub field: InstanceId,
    pub spot: FieldSpot,
}

pub struct TextDrag {
    source: InstanceId,
    pressed: FieldSpot,
    edit: TextEdit,
    label: String,
    start: Point,
    pointer: Point,
    is_active: bool,
    offer: Offer,
    is_over_itself: bool,
    landing: Option<Landing>,
    scrolls_at: Option<f64>,
}

pub fn flattened(text: &str) -> Cow<'_, str> {
    if !text.contains(['\n', '\r']) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.replace("\r\n", " ").replace(['\n', '\r'], " "))
}

fn label(text: &str) -> String {
    let line = flattened(text);
    let mut characters = loom_strings::characters(&line);
    let shown: String = characters.by_ref().take(LABEL_LENGTH).collect();
    if characters.next().is_some() { shown + "\u{2026}" } else { shown }
}

fn pull(point: Point, area: Frame) -> Point {
    let distance = |at: f64, low: f64, length: f64| {
        let (high, zone) = (low + length, EDGE.min(length / 4.0));
        if at < low + zone { at - low - zone } else { (at - high + zone).max(0.0) }
    };
    Point { x: distance(point.x, area.x, area.width), y: distance(point.y, area.y, area.height) }
}

pub fn dropped(
    edit: &TextEdit,
    rules: &impl Characters,
    text: &str,
    offset: usize,
    moving: Option<Range<usize>>,
    is_search: bool,
) -> Result<Option<TextEdit>, FieldError> {
    let text = if is_search { flattened(text) } else { Cow::Borrowed(text) };
    if is_search && !search::accepts(Some(&text), edit.selection(), edit.text().is_empty()) {
        return Ok(None);
    }
    let mut next = edit.clone();
    Ok(next.drop_text(rules, &text, offset, moving)?.then_some(next))
}

impl TextDrag {
    pub fn begin(
        source: InstanceId,
        layout: &FieldLayout<'_, impl ShapedField>,
        rules: &impl Characters,
        local: Point,
        start: Point,
        clicks: usize,
        modifiers: u32,
    ) -> Result<Option<Self>, FieldError> {
        let selects = clicks > 1 || modifiers & SHIFT != 0 || matches!(layout.bytes, FieldBytes::Secure { .. });
        if selects || !layout.holds_selection(local) {
            return Ok(None);
        }
        Ok(Some(Self::new(source, layout.spot_at(rules, local)?, start, layout.edit)))
    }

    pub(super) fn new(source: InstanceId, pressed: FieldSpot, start: Point, edit: &TextEdit) -> Self {
        Self {
            source,
            pressed,
            label: label(edit.selected()),
            edit: edit.clone(),
            start,
            pointer: start,
            is_active: false,
            offer: Offer::default(),
            is_over_itself: false,
            landing: None,
            scrolls_at: None,
        }
    }

    pub fn text(&self) -> &str {
        self.edit.selected()
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn pressed(&self) -> FieldSpot {
        self.pressed
    }

    pub fn pointer(&self) -> Point {
        self.pointer
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    pub fn landing(&self) -> Option<Landing> {
        self.landing
    }

    pub fn is_current(&self, focused: Option<(InstanceId, &TextEdit)>) -> bool {
        focused.is_some_and(|(field, edit)| field == self.source && *edit == self.edit)
    }

    pub fn lift(&mut self, point: Point) -> bool {
        self.is_active = self.is_active || (point.x - self.start.x).hypot(point.y - self.start.y) >= THRESHOLD;
        self.is_active
    }

    pub fn leave(&mut self, point: Point, modifiers: u32) {
        (self.pointer, self.offer) = (point, Offer::local(modifiers));
        (self.is_over_itself, self.landing, self.scrolls_at) = (false, None, None);
    }

    pub fn scrolls_at(&self) -> Option<f64> {
        self.scrolls_at
    }

    pub fn scroll(&mut self, layout: &mut FieldLayout<'_, impl ShapedField>, viewport: &mut FieldViewport, local: Point, now: f64) {
        let by = pull(local, layout.placement.area);
        let moves = viewport.pull(&mut layout.placement, layout.edit.multiline, by);
        self.scrolls_at = moves.then_some(now + SCROLL_INTERVAL);
    }

    pub fn aim(&mut self, landing: Landing) {
        let is_own = landing.field == self.source;
        self.is_over_itself = is_own && inside(landing.spot.offset, Some(&self.edit.selection()));
        self.landing = (!self.is_over_itself).then_some(landing);
    }

    pub fn moved(&self) -> Option<Range<usize>> {
        let is_own = self.landing?.field == self.source;
        (self.offer.action(is_own) == Action::Move).then(|| self.edit.selection())
    }

    pub fn cursor(&self) -> CursorName {
        match self.landing {
            None if self.is_over_itself => CursorName::Arrow,
            None => CursorName::OperationNotAllowed,
            Some(_) if self.moved().is_some() => CursorName::Arrow,
            Some(_) => CursorName::DragCopy,
        }
    }
}

#[cfg(test)]
#[path = "text_drag_tests.rs"]
mod tests;
