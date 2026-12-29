use crate::{Rect, rect_ops};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub progress: f64,
    pub scale: f64,
    pub resting_opacity: f64,
    pub valid: bool,
}

pub fn input(frame: Rect, progress: f64, scale: f64) -> Input {
    if ![frame.x, frame.y, frame.width, frame.height, progress, scale].into_iter().all(f64::is_finite) {
        return Input::default();
    }
    let progress = progress.clamp(0., 1.);
    Input { progress, scale: scale.max(1.), resting_opacity: 1. - progress, valid: true }
}

pub fn visible(frame: Rect, amount: f64) -> bool {
    amount > 0. && frame.width > 0. && frame.height > 0.
}

pub fn render_bounds(canvas: Rect, frame: Rect, outset: f64) -> Rect {
    rect_ops::inset(rect_ops::union(canvas, frame), -outset, -outset)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mask {
    pub outer: Rect,
    pub corner_radius: f64,
}

pub fn mask(canvas: Rect, frame: Rect) -> Mask {
    Mask { outer: render_bounds(canvas, frame, 128.), corner_radius: frame.height / 2. }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Stage {
    pub generation: isize,
    pub closing: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    pub now: bool,
    pub delayed: bool,
}

impl Stage {
    pub fn advance(self, progress: Option<f64>) -> Self {
        Self { generation: self.generation.wrapping_add(1), closing: progress == Some(0.) }
    }

    pub fn removal(self, duration: f64, has_surface: bool) -> Removal {
        let delayed = self.closing && duration > 0. && has_surface;
        Removal { now: self.closing && !delayed, delayed }
    }

    pub fn removes(self, generation: isize) -> bool {
        self.closing && self.generation == generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_require_finite_values_and_visible_area() {
        let frame = Rect::new(1.25, -2., 4., 8.);
        for (progress, scale, expected) in [(-0.2, 0.5, (0., 1.)), (0.25, 1.5, (0.25, 1.5)), (2., 3., (1., 3.))] {
            let reading = input(frame, progress, scale);
            assert!(reading.valid);
            assert_eq!((reading.progress, reading.scale), expected);
            assert_eq!(reading.resting_opacity, 1. - expected.0);
            assert_eq!(visible(frame, reading.progress), progress > 0.);
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for i in 0..6 {
                let mut values = [frame.x, frame.y, frame.width, frame.height, 0.5, 2.];
                values[i] = bad;
                let [x, y, width, height, progress, scale] = values;
                assert!(!input(Rect::new(x, y, width, height), progress, scale).valid);
            }
        }
        assert!(!visible(Rect { width: 0., ..frame }, 1.));
        assert!(!visible(Rect { height: 0., ..frame }, 1.));
        assert!(!visible(frame, f64::NAN));
    }

    #[test]
    fn bounds_and_mask_cover_the_lens_beyond_the_canvas() {
        let canvas = Rect::new(0., 0., 80., 40.);
        let frame = Rect::new(60., 20., 40., 30.5);
        assert_eq!(render_bounds(canvas, frame, 32.), Rect::new(-32., -32., 164., 114.5));
        assert_eq!(mask(canvas, frame), Mask {
            outer: Rect::new(-128., -128., 356., 306.5),
            corner_radius: 15.25,
        });
    }

    #[test]
    fn a_reset_or_another_close_invalidates_the_scheduled_removal() {
        let empty = Stage::default();
        let open = empty.advance(Some(0.1));
        let closing = open.advance(Some(0.));
        let later = closing.advance(Some(0.));
        let reset = later.advance(None);
        for stage in [empty, open, reset] {
            assert_eq!(stage.removal(0.25, true), Removal::default());
            assert!(!stage.removes(stage.generation));
        }
        assert!(closing.removal(0.25, true).delayed);
        assert!(closing.removal(0.25, false).now);
        assert!(closing.removal(0., true).now);
        assert!(closing.removes(closing.generation));
        assert!(!later.removes(closing.generation));
        assert!(!reset.removes(later.generation));
        assert_eq!(reset.generation, 4);
    }
}
