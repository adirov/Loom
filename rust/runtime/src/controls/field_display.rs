use super::{field::TextEdit, field_drag::FieldHold};
use crate::display::{Display, DisplayLayer, Ink, Op, Rgba, Theme};
use crate::model::Frame;
use std::ops::Range;

pub(crate) fn surface(kind: crate::layout::tree::Kind, ink: Ink, theme: &Theme) -> Option<Rgba> {
    use crate::layout::tree::Kind;
    match kind {
        Kind::TextField => Some(theme.color(ink, "surface")),
        Kind::TokenField => Some(theme.color(Ink::NONE, "surface")),
        Kind::SearchField => Some(theme.color_or(ink, "searchField", "surface")),
        _ => None,
    }
}

pub(crate) fn default_radius(kind: crate::layout::tree::Kind, frame: Frame) -> f64 {
    use crate::layout::tree::Kind;
    match kind {
        Kind::TextField => (frame.width.min(frame.height) / 2.0).clamp(0.0, 6.0),
        Kind::SearchField => frame.height / 2.0,
        Kind::TokenField => (frame.width.min(frame.height) / 2.).clamp(0., 10.),
        _ => 0.0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldSpot {
    pub offset: usize,
    pub line: usize,
    pub at_glyph: bool,
}

pub trait FieldGeometry {
    fn caret(&self, offset: usize, place: Option<FieldSpot>) -> Frame;
    fn rects(&self, units: Range<usize>, emit: impl FnMut(Frame));
}

pub struct FieldInks {
    pub selection: Rgba,
    pub inactive: Rgba,
    pub caret: Rgba,
    pub foreground: Rgba,
}

impl FieldInks {
    pub fn from_theme(theme: &Theme, caret: Ink, foreground: Ink) -> Self {
        let mut selection = theme.token("accent");
        selection[3] *= 0.3;
        let gray = if theme.dark { 70.0 } else { 220.0 } / 255.0;
        Self {
            selection,
            inactive: [gray, gray, gray, 1.0],
            caret: theme.color(caret, "accent"),
            foreground: theme.color(foreground, "text"),
        }
    }
}

#[derive(Clone, Copy)]
pub struct FieldUpdate<'a> {
    pub identity: crate::identity::InstanceId,
    pub edit: &'a TextEdit,
    pub key_window: bool,
}

impl std::fmt::Debug for FieldUpdate<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldUpdate")
            .field("identity", &self.identity)
            .field("key_window", &self.key_window)
            .finish_non_exhaustive()
    }
}

#[derive(PartialEq)]
pub struct ActiveField {
    pub identity: crate::identity::InstanceId,
    pub edit: TextEdit,
    pub key_window: bool,
    pub blink: Blink,
    pub prefix: String,
    pub caret: Option<Rgba>,
    pub token: Option<super::token_input::TokenKey>,
    pub hold: FieldHold,
}

impl ActiveField {
    pub(crate) fn put_token(&mut self, token: Option<super::token_input::TokenKey>) {
        self.edit = TextEdit::new(self.edit.committed_text(), 0, self.edit.multiline);
        if token.is_some() {
            self.edit.select(0, 0);
        }
        self.token = token;
    }

    pub(crate) fn wake(&self, time: f64) -> Option<f64> {
        (self.key_window && self.edit.selection().is_empty())
            .then(|| Blink::delay((time - self.blink.since).max(0.)))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Blink {
    front: bool,
    since: f64,
}

impl Blink {
    pub fn new(time: f64) -> Self {
        Self {
            front: true,
            since: time,
        }
    }

    pub fn restart(&mut self, time: f64) {
        self.since = time;
    }

    pub fn delay(phase: f64) -> f64 {
        0.5 - phase % 0.5 + 0.01
    }

    fn phase(&mut self, front: bool, time: f64) -> f64 {
        if self.front != front {
            self.front = front;
            self.since = time;
        }
        (time - self.since).max(0.0)
    }
}

pub struct FieldPaint<'a> {
    pub active: Option<(&'a TextEdit, &'a mut Blink)>,
    pub drop: Option<FieldSpot>,
    pub key_window: bool,
    pub time: f64,
    pub inks: &'a FieldInks,
}

fn fill(frame: Frame, color: Rgba) -> Op {
    Op::Fill {
        frame,
        color,
        radius: 0.0,
        ellipse: false,
    }
}

impl FieldPaint<'_> {
    pub fn paint(
        self,
        geometry: &impl FieldGeometry,
        glyphs_and_spelling: &[Op],
        ops: &mut Vec<Op>,
    ) -> Option<f64> {
        let (caret, phase) = self.paint_contents(geometry, glyphs_and_spelling, ops)?;
        if phase % 1.0 < 0.5 { ops.push(caret); }
        Some(Blink::delay(phase))
    }

    pub fn paint_contents(
        self,
        geometry: &impl FieldGeometry,
        glyphs_and_spelling: &[Op],
        ops: &mut Vec<Op>,
    ) -> Option<(Op, f64)> {
        if let Some((edit, _)) = &self.active {
            let range = edit.selection();
            if !range.is_empty() {
                let ink = if self.key_window {
                    self.inks.selection
                } else {
                    self.inks.inactive
                };
                geometry.rects(range, |r| ops.push(fill(r, ink)));
            }
        }
        ops.extend_from_slice(glyphs_and_spelling);
        if let Some(spot) = self.drop {
            ops.push(fill(
                geometry.caret(spot.offset, Some(spot)),
                self.inks.caret,
            ));
        }
        let (edit, blink) = self.active?;
        let phase = blink.phase(self.key_window, self.time);
        if let Some(marked) = edit.marked() {
            geometry.rects(marked, |r| {
                let underline = Frame {
                    y: r.y + r.height - 1.0,
                    height: 1.0,
                    ..r
                };
                ops.push(fill(underline, self.inks.foreground));
            });
        }
        if !edit.selection().is_empty() || self.drop.is_some() || !self.key_window {
            return None;
        }
        Some((fill(geometry.caret(edit.caret(), None), self.inks.caret), phase))
    }
}

#[derive(Default)]
pub struct FieldDisplay {
    display: Display,
}

impl FieldDisplay {
    pub fn draw(
        &mut self,
        mut layer: DisplayLayer,
        field_clip: Frame,
        paint: FieldPaint<'_>,
        geometry: &impl FieldGeometry,
        glyphs_and_spelling: &[Op],
    ) -> (&Display, Option<f64>) {
        let clip = layer.clip;
        let x = clip.x.max(field_clip.x);
        let y = clip.y.max(field_clip.y);
        layer.clip = Frame {
            x,
            y,
            width: ((clip.x + clip.width).min(field_clip.x + field_clip.width) - x).max(0.0),
            height: ((clip.y + clip.height).min(field_clip.y + field_clip.height) - y).max(0.0),
        };
        self.display.ops.clear();
        self.display.layers.clear();
        layer.ops = 0;
        let again = paint.paint(geometry, glyphs_and_spelling, &mut self.display.ops);
        self.display.layers.push(layer);
        (&self.display, again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::style::Align;

    struct Row;
    impl FieldGeometry for Row {
        fn caret(&self, offset: usize, _: Option<FieldSpot>) -> Frame {
            Frame {
                x: 2.0 + offset as f64 * 5.0,
                y: 0.5,
                width: 1.0,
                height: 10.0,
            }
        }

        fn rects(&self, range: Range<usize>, mut emit: impl FnMut(Frame)) {
            emit(Frame {
                width: range.len() as f64 * 5.0,
                ..self.caret(range.start, None)
            });
        }
    }

    #[test]
    fn selection_precedes_glyphs_and_drop_precedes_the_mark() {
        let inks = FieldInks::from_theme(&Theme::standard(false), Ink::NONE, Ink::NONE);
        let mut edit = TextEdit::new("word", 0, false);
        edit.select(0, 4);
        edit.mark("word", Some(1..3));
        let glyph = Op::Text {
            frame: Frame::default(),
            color: inks.foreground,
            align: Align::Start,
        };
        let mut blink = Blink::new(0.0);
        let mut field = FieldDisplay::default();
        let bounds = Frame {
            x: 2.0,
            y: 1.0,
            width: 25.0,
            height: 9.0,
        };
        let layer = DisplayLayer {
            element: 7,
            instance: 2,
            frame: bounds,
            clip: bounds,
            opacity: 0.5,
            ops: 92,
        };
        let paint = FieldPaint {
            active: Some((&edit, &mut blink)),
            drop: Some(FieldSpot {
                offset: 3,
                line: 0,
                at_glyph: true,
            }),
            key_window: false,
            time: 3.0,
            inks: &inks,
        };
        let local = Frame {
            x: 0.0,
            width: 20.0,
            ..bounds
        };
        let (display, again) = field.draw(layer, local, paint, &Row, &[glyph]);
        assert_eq!(
            display.layers,
            [DisplayLayer {
                clip: Frame {
                    width: 18.0,
                    ..bounds
                },
                ops: 0,
                ..layer
            }]
        );
        assert_eq!(
            display.ops(0),
            [
                fill(
                    Frame {
                        x: 7.0,
                        width: 10.0,
                        ..Row.caret(0, None)
                    },
                    inks.inactive
                ),
                glyph,
                fill(Row.caret(3, None), inks.caret),
                fill(
                    Frame {
                        x: 2.0,
                        y: 9.5,
                        width: 20.0,
                        height: 1.0
                    },
                    inks.foreground
                ),
            ]
        );
        assert_eq!(again, None);
    }

    #[test]
    fn blink_restarts_on_key_window_and_uses_the_current_theme() {
        let edit = TextEdit::new("", 0, false);
        let mut blink = Blink::new(3.0);
        let mut ops = Vec::new();
        for (time, front, visible, delay) in [
            (3.0, true, true, Some(0.51)),
            (3.5, true, false, Some(0.51)),
            (3.75, false, false, None),
            (3.875, true, true, Some(0.51)),
        ] {
            let dark = time > 3.75;
            let mut theme = Theme::standard(dark);
            let caret = theme.ink("text", false);
            let inks = FieldInks::from_theme(&theme, caret, Ink::NONE);
            assert_eq!(inks.caret, theme.token("text"));
            assert_eq!(
                FieldInks::from_theme(&theme, Ink::NONE, Ink::NONE).caret,
                theme.token("accent")
            );
            ops.clear();
            let again = FieldPaint {
                active: Some((&edit, &mut blink)),
                drop: None,
                key_window: front,
                time,
                inks: &inks,
            }
            .paint(&Row, &[], &mut ops);
            assert_eq!(again, delay);
            assert_eq!(ops.len(), usize::from(visible));
            if visible {
                assert_eq!(ops[0], fill(Row.caret(0, None), inks.caret));
            }
        }
    }
}

pub struct FieldContent<'a> {
    pub clip: Frame,
    pub ops: &'a [Op],
}

impl FieldDisplay {
    pub fn draw_local(
        &mut self,
        layer: DisplayLayer,
        search_shift: f64,
        geometry: &super::field_geometry::FieldLayout<'_, impl super::field_geometry::ShapedField>,
        paint: FieldPaint<'_>,
        glyphs_and_spelling: &[Op],
    ) -> Option<f64> {
        let x = layer.frame.x + search_shift;
        let y = layer.frame.y;
        let clip = geometry.placement.clip;
        let clip = Frame {
            x: clip.x + x,
            y: clip.y + y,
            ..clip
        };
        let (_, delay) = self.draw(layer, clip, paint, geometry, glyphs_and_spelling);
        for op in &mut self.display.ops {
            let frame = match op {
                Op::Fill { frame, .. }
                | Op::Corners { frame, .. }
                | Op::Stroke { frame, .. }
                | Op::Text { frame, .. }
                | Op::Picture { frame, .. }
                | Op::Vector { frame, .. } => frame,
            };
            frame.x += x;
            frame.y += y;
        }
        delay
    }

    pub fn content(&self) -> Option<FieldContent<'_>> {
        let layer = self.display.layers.first()?;
        Some(FieldContent {
            clip: layer.clip,
            ops: self.display.ops(0),
        })
    }
}

impl crate::page::Snapshot<'_, '_> {
    pub fn visit_field_content<'a>(
        &self,
        mut field: impl FnMut(&DisplayLayer) -> Option<FieldContent<'a>>,
        mut layer: impl FnMut(&DisplayLayer, &[Op], Option<FieldContent<'a>>),
    ) {
        use crate::layout::tree::Kind;
        for (index, visible) in self.display.layers.iter().enumerate() {
            let kind = self.layout.layout.tree.n(visible.element).kind;
            let part = match kind {
                Kind::TextField | Kind::SearchField | Kind::TokenField => field(visible),
                _ => None,
            };
            layer(visible, self.display.ops(index), part);
        }
    }
}
