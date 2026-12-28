use super::paint::Bounds;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Mask {
    pub shape: Bounds,
    pub clip: Bounds,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    pub frame: Bounds,
    pub color: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Figure {
    pub full: Mask,
    pub left: Mask,
    pub right: Mask,
    pub middle: Bounds,
    pub head: Row,
    pub body: Row,
    pub tail: Row,
    pub split: bool,
}

impl Bounds {
    fn horizontal(self, left: f64, right: f64) -> Self {
        let x = self.x.max(left);
        Self {
            x,
            width: ((self.x + self.width).min(right) - x).max(0.),
            ..self
        }
    }

    fn row(self, y: f64, end: f64, alpha: f64, color: u32) -> Row {
        let a = (alpha as f32 * (color & 255) as f32).round() as u32;
        if a == 0 || self.width <= 0. || self.height <= 0. || end <= y {
            return Row::default();
        }
        Row {
            frame: Self {
                y,
                height: end - y,
                ..self
            },
            color: (color & !255) | a.min(255),
        }
    }

    pub fn figure(
        self,
        canvas: [f64; 2],
        scale: f64,
        radius: f64,
        columns: f64,
        header: bool,
        color: u32,
    ) -> Figure {
        let steps = f64::from((color & 255).max(8));
        let pixels = |value: f64| (value * scale * steps).round() / steps;
        let (left, right) = (pixels(self.x), pixels(self.x + self.width));
        let (top, bottom) = (pixels(self.y), pixels(self.y + self.height));
        let corner = radius * scale;
        let near = (left + corner).ceil();
        let far = (right - corner).floor();
        let area = Bounds {
            width: canvas[0].min(left + columns * scale).max(0.),
            height: if header {
                canvas[1].min(bottom).max(0.)
            } else {
                canvas[1]
            },
            ..Default::default()
        };
        let mask = |x: f64, end: f64, clip| Mask {
            shape: Bounds {
                x: x / scale,
                y: top / scale,
                width: (end - x) / scale,
                height: (bottom - top) / scale + if header { radius * 2. } else { 0. },
            },
            clip,
        };
        let y = top.max(0.);
        let end = area.height.min(bottom);
        let middle = Bounds {
            y,
            height: (end - y).max(0.),
            ..area.horizontal(near, far)
        };
        let (first, last) = (y.ceil(), end.floor());
        let reach = corner.ceil() + 1.;
        Figure {
            full: mask(left, right, area),
            left: mask(left, left + corner * 4., area.horizontal(near - reach, near)),
            right: mask(right - corner * 4., right, area.horizontal(far, far + reach)),
            middle,
            head: middle.row(first - 1., first, first - y, color),
            body: middle.row(first, last, 1., color),
            tail: middle.row(last, last + 1., end - last, color),
            split: far > near,
        }
    }
}

#[test]
fn header_squares_off_the_bottom_and_clips_side_masks_to_the_bar() {
    let frame = Bounds {
        x: 1.,
        y: 0.25,
        width: 28.,
        height: 9.,
    };
    let header = frame.figure([60., 60.], 2., 3., f64::INFINITY, true, 0x4422aa80);
    assert_eq!(header.full.shape.height, 15.);
    assert_eq!(header.full.clip.height, 18.5);
    assert_eq!(header.middle.width, 44.);
    assert_eq!(header.head.color, 0x4422aa40);
    assert_eq!(header.body.color, 0x4422aa80);
    assert_eq!(header.tail.color, 0x4422aa40);
    let bar = frame.figure([60., 60.], 2., 3., 3., false, 255);
    assert_eq!(bar.left.clip.width, 7.);
    assert_eq!(bar.right.clip.width, 0.);
    assert_eq!(bar.body.color, 0);
}

#[test]
fn a_narrow_figure_requires_a_single_mask() {
    let frame = Bounds {
        x: 2.,
        y: 2.,
        width: 6.,
        height: 12.,
    };
    let layout = frame.figure([20., 20.], 1., 3., f64::INFINITY, false, 255);
    assert!(!layout.split);
    assert_eq!(layout.full.shape, frame);
}
