use crate::{scroll::ControlRect, vectors::LoomVectorPoint};
use loom_runtime::{
    controls::{
        Point,
        segments::{self, Compact, Layout, Style},
    },
    model::Frame,
};

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Look {
    width: f64,
    height: f64,
    custom_height: f64,
    minimum: f64,
    inset: f64,
    selection: f64,
    compact: bool,
    custom: bool,
    overlapping: bool,
    right_to_left: bool,
    fills_height: bool,
}

fn point(p: LoomVectorPoint) -> Point {
    Point { x: p.x, y: p.y }
}

fn frames(slots: &[ControlRect]) -> Vec<Frame> {
    slots.iter().map(|&slot| slot.into()).collect()
}

impl Look {
    fn style(self) -> Style {
        Style {
            size: Point {
                x: self.width,
                y: self.height,
            },
            compact: self.compact,
            custom: self.custom.then_some(Compact {
                height: self.custom_height,
                minimum: self.minimum,
                inset: self.inset,
                selection: self.selection,
                spring: 0.,
                font: 0.,
                rtl: false,
            }),
            overlapping: self.overlapping,
            rtl: self.right_to_left,
            fills_height: self.fills_height,
        }
    }

    fn layout(self, labels: &[f64]) -> Layout {
        let mut layout = Layout::default();
        layout.set(self.style(), labels);
        layout
    }

    pub fn height(self) -> f64 {
        self.style().height()
    }

    pub fn widths(self, widths: &mut [f64]) {
        let separate = Self {
            overlapping: false,
            ..self
        };
        let layout = separate.layout(widths);
        for (width, slot) in widths.iter_mut().zip(layout.slots(0.)) {
            *width = slot.width;
        }
    }

    pub fn maximum(self, labels: &[f64]) -> f64 {
        self.layout(labels).maximum
    }

    pub fn slots(self, labels: &[f64], offset: f64, slots: &mut [ControlRect]) -> usize {
        let layout = self.layout(labels);
        let mut written = 0;
        for (slot, frame) in slots.iter_mut().zip(layout.slots(offset)) {
            *slot = frame.into();
            written += 1;
        }
        written
    }

    pub fn hit(self, x: f64, slots: &[ControlRect]) -> isize {
        self.layout(&[])
            .hit(x, &frames(slots))
            .map_or(-1, |index| index as isize)
    }

    pub fn label(self, size: LoomVectorPoint, slot: ControlRect, scale: f64) -> ControlRect {
        self.style()
            .label_frame(point(size), slot.into(), scale)
            .into()
    }

    pub fn text(self, size: LoomVectorPoint, label: LoomVectorPoint, scale: f64) -> ControlRect {
        self.style()
            .text_frame(point(size), point(label), scale)
            .into()
    }

    pub fn icon(
        self,
        index: isize,
        text_width: f64,
        label: LoomVectorPoint,
        scale: f64,
    ) -> ControlRect {
        let index = usize::try_from(index).unwrap_or_default();
        self.style()
            .icon_frame(index, text_width, point(label), scale)
            .into()
    }
}

pub fn fit(widths: &mut [f64], space: f64, allowance: f64) -> bool {
    segments::fit_widths(widths, space, allowance, &mut Vec::new())
}

pub fn selection(position: f64, slots: &[ControlRect]) -> ControlRect {
    segments::selection_in(&frames(slots), position)
        .map(Into::into)
        .unwrap_or_default()
}

pub fn position(x: f64, slots: &[ControlRect]) -> f64 {
    segments::position(x, &frames(slots))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(width: f64) -> Look {
        Look {
            width,
            height: 40.,
            ..Default::default()
        }
    }

    fn rect(x: f64, width: f64) -> ControlRect {
        ControlRect {
            x,
            y: 3.,
            width,
            height: 34.,
        }
    }

    #[test]
    fn slot_widths_of_an_overlapping_strip_keep_the_separate_rule() {
        let mut separate = [20., 30., 40.];
        look(306.).widths(&mut separate);
        let mut overlapping = [20., 30., 40.];
        Look {
            overlapping: true,
            ..look(306.)
        }
        .widths(&mut overlapping);
        assert_eq!(separate, [100., 100., 100.]);
        assert_eq!(overlapping, separate);
    }

    #[test]
    fn overlapping_slots_step_back_by_the_overlap() {
        let strip = Look {
            overlapping: true,
            ..look(306.)
        };
        let mut slots = [ControlRect::default(); 2];
        assert_eq!(strip.slots(&[20., 30.], 5., &mut slots), 2);
        assert_eq!(
            (slots[0].x, slots[0].width, slots[1].x, slots[1].width),
            (0., 44., 36., 54.)
        );
        assert_eq!((slots[0].y, slots[0].height), (0., 40.));
        assert_eq!(strip.maximum(&[20., 30.]), 0.);
    }

    #[test]
    fn a_custom_strip_uses_its_own_sizes() {
        let custom = Look {
            custom: true,
            custom_height: 28.,
            minimum: 50.,
            inset: 8.,
            selection: 2.,
            ..look(200.)
        };
        let mut widths = [10.5, 60.];
        custom.widths(&mut widths);
        assert_eq!(widths, [50., 76.]);
        assert_eq!(custom.height(), 28.);
        assert_eq!(custom.hit(60., &[rect(0., 50.), rect(50., 76.)]), 1);
        assert_eq!(custom.hit(200., &[rect(0., 50.), rect(50., 76.)]), -1);
    }

    #[test]
    fn fitting_refuses_only_past_the_allowance() {
        let mut none: [f64; 0] = [];
        assert!(fit(&mut none, 0., 0.));
        let mut wide = [60., 60.];
        assert!(!fit(&mut wide, 100., 6.));
        assert_eq!(wide, [60., 60.]);
        let mut tight = [52., 52.];
        assert!(fit(&mut tight, 100., 6.));
        assert_eq!(tight, [50., 50.]);
        let mut allowed = [60., 60.];
        assert!(fit(&mut allowed, 100., 20.));
        assert_eq!(allowed, [50., 50.]);
    }

    #[test]
    fn no_slots_give_no_hit_and_an_empty_selection() {
        assert_eq!(look(100.).hit(10., &[]), -1);
        let empty = selection(1., &[]);
        assert_eq!(
            (empty.x, empty.y, empty.width, empty.height),
            (0., 0., 0., 0.)
        );
        assert_eq!(position(10., &[]), 0.);
    }

    #[test]
    fn a_selection_between_two_slots_blends_them() {
        let slots = [rect(3., 100.), rect(103., 50.)];
        let half = selection(0.5, &slots);
        assert_eq!(
            (half.x, half.y, half.width, half.height),
            (53., 3., 75., 34.)
        );
        let past = selection(9., &slots);
        assert_eq!((past.x, past.width), (103., 50.));
        assert_eq!(position(90.5, &slots), 0.5);
    }

    #[test]
    fn a_negative_icon_index_reads_as_the_first_icon() {
        let size = LoomVectorPoint { x: 80., y: 18. };
        let first = look(100.).icon(0, 40., size, 2.);
        let negative = look(100.).icon(-3, 40., size, 2.);
        assert_eq!(
            (negative.x, negative.y, negative.width),
            (first.x, first.y, first.width)
        );
        assert_eq!(first.x, 42.);
    }
}
