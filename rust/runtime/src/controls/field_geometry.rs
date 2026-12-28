use super::{
    caret_places::CaretPlaces,
    field::TextEdit,
    field_display::{FieldGeometry, FieldSpot},
    swift_max, swift_min,
};
use crate::model::Frame;
use std::ops::{Range, RangeInclusive};

#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub lead: f64,
    pub baseline: f64,
}

pub trait ShapedField {
    fn glyph_x(&self, line: usize, byte: usize) -> f64;
    fn byte_at(&self, line: usize, x: f64) -> usize;
    fn width(&self, line: usize, end: usize) -> f64 {
        self.glyph_x(line, end)
    }
    fn caret_places(&self, _line: usize) -> Option<CaretPlaces> {
        None
    }
    fn is_right_to_left(&self, _line: usize) -> bool {
        false
    }
    fn caret_x(&self, line: usize, unit: usize) -> Option<f64> {
        self.caret_places(line)?.place(unit).map(|place| place.x)
    }
    fn is_backwards(&self, _line: usize, _byte: usize) -> bool {
        false
    }
    fn extents(&self, line: usize, bytes: Range<usize>, emit: impl FnMut(RangeInclusive<f64>));
}

pub enum FieldBytes<'a> {
    Plain { prefix: usize },
    Secure { grapheme_ends: &'a [usize] },
}

const LINE_BREAK: f64 = 4.;

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub area: Frame,
    pub clip: Frame,
    pub left: f64,
    pub top: f64,
    pub hang: f64,
    pub text_width: f64,
    pub overflow: f64,
}

pub struct FieldBox {
    pub area: Frame,
    pub multiline: bool,
    pub mirrored: bool,
    pub hint: bool,
    pub margin: f64,
    pub scroll: f64,
    pub shift: f64,
    pub rounding: f64,
}

pub(super) fn field_top(
    area: Frame,
    height: f64,
    rounding: f64,
    multiline: bool,
    margin: f64,
    scroll: f64,
) -> f64 {
    if multiline {
        margin - scroll
    } else {
        area.y + (area.height - height - rounding) / 2.0
    }
}

impl FieldBox {
    pub fn place(&self, width: f64, height: f64, line_end_x: f64) -> Placement {
        let area = self.area;
        let end = if self.multiline { 0.0 } else { line_end_x };
        let hang = if self.hint { 0.0 } else { swift_max(0.0, -end) };
        let text_width = swift_max(width, end) + hang;
        let inset = if self.multiline {
            swift_min(self.margin, area.height / 2.0)
        } else {
            0.0
        };
        let overflow = if self.multiline {
            swift_max(0.0, height - area.height + self.margin * 2.0)
        } else {
            0.0
        };
        Placement {
            area,
            clip: Frame {
                y: area.y + inset,
                height: area.height - inset * 2.0,
                ..area
            },
            left: area.x
                + if self.mirrored {
                    swift_max(0.0, area.width - text_width - 1.0)
                } else {
                    0.0
                }
                - self.shift,
            top: field_top(
                area,
                height,
                self.rounding,
                self.multiline,
                self.margin,
                swift_min(overflow, self.scroll),
            ),
            hang,
            text_width,
            overflow,
        }
    }
}

pub struct FieldLayout<'a, S> {
    pub edit: &'a TextEdit,
    pub bytes: FieldBytes<'a>,
    pub shape: &'a S,
    pub lines: &'a [Line],
    pub placement: Placement,
    pub ascent: f64,
    pub descent: f64,
    pub hint_at_end: bool,
    pub wraps: bool,
    pub spot: Option<FieldSpot>,
}

impl<S> FieldLayout<'_, S> {
    pub(super) fn byte(&self, unit: usize) -> usize {
        match self.bytes {
            FieldBytes::Plain { prefix } => prefix.saturating_add(self.edit.byte(unit)),
            FieldBytes::Secure { grapheme_ends } => grapheme_ends
                .partition_point(|&end| end <= unit)
                .saturating_mul(3),
        }
    }

    pub(super) fn lead(&self, line: Line) -> f64 {
        self.placement.left + self.placement.hang + line.lead
    }
}

impl<S: ShapedField> FieldLayout<'_, S> {
    pub fn visible(&self) -> Range<usize> {
        let Some(first) = self.lines.first().filter(|_| !self.edit.text().is_empty()) else {
            return 0..0;
        };
        let last = self.lines.len() - 1;
        let advance = self.lines.get(1).map_or(1., |line| swift_max(1., line.baseline - first.baseline));
        let top = self.placement.top + first.baseline - self.ascent;
        let line = |y: f64, more: f64| swift_max(0., swift_min(last as f64, (y - top) / advance + more)) as usize;
        let area = self.placement.area;
        let [from, to] = [line(area.y, -2.), line(area.y + area.height, 2.)];
        let unit = |byte: usize| match self.bytes {
            FieldBytes::Plain { prefix } => self.edit.utf16_for_byte(byte.saturating_sub(prefix)),
            FieldBytes::Secure { grapheme_ends } => grapheme_ends.get(byte / 3).copied().unwrap_or(self.edit.length()),
        };
        let start = if from == 0 { 0 } else { unit(self.lines[from].start) };
        start..if to == last { self.edit.length() } else { unit(self.lines[to].end) }
    }

    pub fn dots(&self, marks: &[Range<usize>], mut emit: impl FnMut(Frame)) {
        let (seen, area) = (self.visible(), self.placement.area);
        for mark in marks.iter().filter(|mark| mark.start < seen.end && seen.start < mark.end) {
            self.rects(mark.clone(), |line| {
                if line.y + line.height <= area.y || area.y + area.height <= line.y {
                    return;
                }
                let y = swift_min(line.y + self.ascent + 2., line.y + line.height - 2.5);
                let mut x = line.x;
                while x + 2.5 <= line.x + line.width {
                    emit(Frame { x, y, width: 2.5, height: 2.5 });
                    x += 4.;
                }
            });
        }
    }
}

impl<S: ShapedField> FieldGeometry for FieldLayout<'_, S> {
    fn caret(&self, unit: usize, place: Option<FieldSpot>) -> Frame {
        let byte = self.byte(unit);
        let spot = place.or(self.spot).filter(|s| s.offset == unit);
        let row = spot
            .filter(|s| {
                self.lines
                    .get(s.line)
                    .is_some_and(|r| r.start <= byte && byte <= r.end)
            })
            .map_or_else(
                || {
                    let ends_line = self.edit.upstream && unit == self.edit.caret();
                    self.lines
                        .partition_point(|r| r.start < byte || r.start == byte && !ends_line)
                        .saturating_sub(1)
                },
                |s| s.line,
            );
        let line = self.lines.get(row).copied().unwrap_or_default();
        let area = self.placement.area;
        let right = area.x + area.width - 1.0;
        let x = if self.hint_at_end {
            right
        } else {
            let at_glyph = spot.is_some_and(|s| s.line == row && s.at_glyph);
            let along = if self.lines.is_empty() {
                0.0
            } else {
                let visual = if at_glyph
                    || matches!(self.bytes, FieldBytes::Secure { .. })
                    || self.edit.text().is_empty()
                {
                    None
                } else {
                    self.shape.caret_x(row, unit)
                };
                visual.unwrap_or_else(|| self.shape.glyph_x(row, byte))
            };
            self.lead(line) + along
        };
        Frame {
            x: if self.wraps {
                swift_max(self.placement.left, swift_min(x, right))
            } else {
                x
            },
            y: self.placement.top + line.baseline - self.ascent,
            width: 1.0,
            height: self.ascent + self.descent,
        }
    }

    fn rects(&self, units: Range<usize>, mut emit: impl FnMut(Frame)) {
        if units.is_empty() || self.edit.text().is_empty() {
            return;
        }
        let from = self.byte(units.start);
        let to = self.byte(units.end);
        let area = self.placement.area;
        let first = self.lines.partition_point(|line| line.end < from);
        for (i, &line) in self.lines.iter().enumerate().skip(first).take_while(|(_, line)| line.start < to) {
            let lead = self.lead(line);
            let y = self.placement.top + line.baseline - self.ascent;
            let mut mark = |x, width| emit(Frame { x: lead + x, y, width, height: self.ascent + self.descent });
            let bytes = from.max(line.start)..to.min(line.end);
            if !bytes.is_empty() {
                self.shape.extents(i, bytes, |part| mark(*part.start(), part.end() - part.start()));
            } else if to > line.end && self.lines.get(i + 1).is_some_and(|next| next.start > line.end) {
                let is_inward = self.shape.is_right_to_left(i)
                    || lead + self.shape.width(i, line.end) + LINE_BREAK > area.x + area.width;
                mark(self.shape.glyph_x(i, line.end) - if is_inward { LINE_BREAK } else { 0. }, LINE_BREAK);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Shape;
    impl ShapedField for Shape {
        fn glyph_x(&self, _: usize, byte: usize) -> f64 {
            byte as f64 * 3.0
        }
        fn byte_at(&self, _: usize, x: f64) -> usize {
            (x / 3.0).round() as usize
        }
        fn caret_x(&self, line: usize, _: usize) -> Option<f64> {
            (line == 1).then_some(3.25)
        }
        fn extents(
            &self,
            line: usize,
            bytes: Range<usize>,
            mut emit: impl FnMut(RangeInclusive<f64>),
        ) {
            emit(bytes.start as f64..=bytes.end as f64);
            if line == 1 {
                emit(20.5..=22.0);
            }
        }
    }

    fn box_in(area: Frame) -> FieldBox {
        FieldBox {
            area,
            multiline: false,
            mirrored: false,
            hint: false,
            margin: 4.0,
            scroll: 0.0,
            shift: 0.0,
            rounding: 0.0,
        }
    }

    #[test]
    fn a_selected_line_break_is_marked_inside_the_field() {
        struct Tens(bool);
        impl ShapedField for Tens {
            fn glyph_x(&self, line: usize, byte: usize) -> f64 {
                (byte - [0, 3, 4, 6][line]) as f64 * 10.
            }
            fn byte_at(&self, _: usize, _: f64) -> usize {
                unreachable!()
            }
            fn is_right_to_left(&self, _: usize) -> bool {
                self.0
            }
            fn extents(&self, line: usize, bytes: Range<usize>, mut emit: impl FnMut(RangeInclusive<f64>)) {
                emit(self.glyph_x(line, bytes.start)..=self.glyph_x(line, bytes.end));
            }
        }
        let lines = [(0, 2, 8.), (3, 3, 18.), (4, 6, 28.), (6, 8, 38.)].map(|(start, end, baseline)| Line { start, end, lead: 0., baseline });
        let edit = TextEdit::new("ab\n\ncdef", 0, true);
        let marks = |right_to_left, width, units: Range<usize>| {
            let area = Frame { x: 5., y: 0., width, height: 40. };
            let layout = FieldLayout {
                edit: &edit,
                bytes: FieldBytes::Plain { prefix: 0 },
                shape: &Tens(right_to_left),
                lines: &lines,
                placement: FieldBox { multiline: true, margin: 0., ..box_in(area) }.place(20., 40., 0.),
                ascent: 8.,
                descent: 2.,
                hint_at_end: false,
                wraps: true,
                spot: None,
            };
            let mut found = Vec::new();
            layout.rects(units, |mark| found.push((mark.x, mark.y, mark.width)));
            found
        };
        for (right_to_left, width, end, empty) in [(false, 24., 25., 5.), (false, 23., 21., 5.), (true, 40., 21., 1.)] {
            assert_eq!(marks(right_to_left, width, 2..3), [(end, 0., 4.)]);
            assert_eq!(marks(right_to_left, width, 3..4), [(empty, 10., 4.)]);
            assert_eq!(marks(right_to_left, width, 0..2), [(5., 0., 20.)]);
            assert_eq!(marks(right_to_left, width, 1..7), [(15., 0., 10.), (empty, 10., 4.), (5., 20., 20.), (5., 30., 10.)]);
        }
    }

    #[test]
    fn scroll_and_shift_move_marks_inside_a_stationary_clip() {
        let area = Frame {
            x: 3.0,
            y: 0.0,
            width: 12.0,
            height: 18.0,
        };
        let field = FieldBox {
            multiline: true,
            scroll: 40.0,
            shift: 1.5,
            ..box_in(area)
        };
        let p = field.place(12.0, 30.0, -5.0);
        assert_eq!(p.hang.to_bits(), (-0.0f64).to_bits());
        assert_eq!(
            p.clip,
            Frame {
                y: 4.0,
                height: 10.0,
                ..area
            }
        );
        assert_eq!((p.overflow, p.top, p.left, p.hang), (20.0, -16.0, 1.5, 0.0));
        let p = FieldBox {
            mirrored: true,
            rounding: 0.5,
            ..box_in(area)
        }
        .place(4.0, 10.0, -2.5);
        assert_eq!(
            (p.overflow, p.top, p.left, p.hang, p.text_width),
            (0.0, 3.75, 7.5, 2.5, 6.5)
        );
    }

    #[test]
    fn visual_caret_and_clicked_glyph_keep_their_wrapped_line_affinity() {
        let edit = TextEdit::new("ab😃", 0, true);
        let area = Frame {
            x: 0.,
            y: 0.,
            width: 8.,
            height: 16.,
        };
        let lines = [
            Line {
                start: 0,
                end: 2,
                lead: 0.,
                baseline: 6.,
            },
            Line {
                start: 2,
                end: 6,
                lead: 0.25,
                baseline: 14.,
            },
        ];
        let l = FieldLayout {
            edit: &edit,
            bytes: FieldBytes::Plain { prefix: 0 },
            shape: &Shape,
            lines: &lines,
            placement: box_in(area).place(12., 16., 12.),
            ascent: 6.,
            descent: 2.,
            hint_at_end: false,
            wraps: true,
            spot: None,
        };
        let upstream = FieldSpot {
            offset: 2,
            line: 0,
            at_glyph: true,
        };
        assert_eq!(
            l.caret(2, None),
            Frame {
                x: 3.5,
                y: 8.,
                width: 1.,
                height: 8.
            }
        );
        assert_eq!(
            l.caret(2, Some(upstream)),
            Frame {
                x: 6.,
                y: 0.,
                width: 1.,
                height: 8.
            }
        );
        assert_eq!(
            l.caret(
                4,
                Some(FieldSpot {
                    offset: 4,
                    line: 1,
                    at_glyph: true
                })
            )
            .x,
            7.
        );
        let mut parts = Vec::new();
        l.rects(1..4, |r| parts.push(r));
        assert_eq!(
            parts,
            [
                Frame {
                    x: 1.,
                    y: 0.,
                    width: 1.,
                    height: 8.
                },
                Frame {
                    x: 2.25,
                    y: 8.,
                    width: 4.,
                    height: 8.
                },
                Frame {
                    x: 20.75,
                    y: 8.,
                    width: 1.5,
                    height: 8.
                },
            ]
        );
        let mut ended = edit.clone();
        ended.select(2, 2);
        ended.upstream = true;
        let l = FieldLayout { edit: &ended, ..l };
        assert_eq!(l.caret(2, None), Frame { x: 6., y: 0., width: 1., height: 8. });
        assert_eq!(l.caret(4, None).y, 8.);
    }

    #[test]
    fn secure_offsets_count_complete_graphemes_and_ignore_visual_stops() {
        let edit = TextEdit::new("e\u{301}😃", 0, false);
        let area = Frame {
            x: 0.,
            y: 0.,
            width: 40.,
            height: 16.,
        };
        let lines = [
            Line {
                start: 0,
                end: 3,
                lead: 0.,
                baseline: 6.,
            },
            Line {
                start: 3,
                end: 6,
                lead: 0.,
                baseline: 14.,
            },
        ];
        let layout = FieldLayout {
            edit: &edit,
            bytes: FieldBytes::Secure {
                grapheme_ends: &[2, 4],
            },
            shape: &Shape,
            lines: &lines,
            placement: box_in(area).place(18., 16., 18.),
            ascent: 6.,
            descent: 2.,
            hint_at_end: false,
            wraps: false,
            spot: None,
        };
        for (unit, x) in [0., 0., 9., 9., 18.].into_iter().enumerate() {
            assert_eq!(layout.caret(unit, None).x, x);
        }
    }
}
