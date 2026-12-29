use super::scene::{GradientShape, Pen, SceneGradient};
use super::theme::{from_hsb, hsb};
use super::{Cap, Effect, Join, Rgba, Shell, Step, Stroke};
use crate::controls::pickers::{ColorComponents, ColorGeometry, ColorPicker, ColorTouch, Hsv};
use crate::model::{Frame, TableRange};

const WHITE: Rgba = [1.; 4];
const BLACK: Rgba = [0., 0., 0., 1.];
const KNOB: f64 = 45.;

fn unpacked(rgb: u32) -> Hsv {
    let part = |shift: u32| f64::from(rgb >> shift & 0xff) / 255.;
    let [hue, saturation, brightness] = hsb([part(16), part(8), part(0), 1.]);
    Hsv { hue, saturation, brightness }
}

fn packed(color: Hsv) -> u32 {
    from_hsb([color.hue, color.saturation, color.brightness])
        .into_iter()
        .fold(0, |rgb, part| rgb << 8 | (part.clamp(0., 1.) * 255.).round() as u32)
}

fn ink(hue: f64, saturation: f64, brightness: f64) -> Rgba {
    let [r, g, b] = from_hsb([hue, saturation, brightness]);
    [r, g, b, 1.]
}

pub(super) fn read(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#').unwrap_or(text).get(..6)?;
    let known = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    known.then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

pub struct RGB;

impl ColorComponents for RGB {
    fn pack(&self, hsv: Hsv) -> u32 { packed(hsv) }
    fn unpack(&self, rgb: u32) -> Hsv { unpacked(rgb) }
}

#[derive(Default)]
pub(super) struct Picker {
    state: ColorPicker,
}

impl Picker {
    pub fn show(&mut self, next: Option<u32>) -> Hsv {
        if let Some(rgb) = next { self.state.show_rgb(rgb, &RGB); }
        self.state.color
    }

    pub fn touch(&mut self, frame: Frame, touch: ColorTouch) -> Option<u32> {
        let geometry = ColorGeometry::new(frame.width, frame.height);
        match touch {
            ColorTouch::Press(p) => Some(self.state.press(p, &geometry, None, &RGB)),
            ColorTouch::Drag(p) => self.state.drag(p, &geometry, &RGB),
            ColorTouch::Release => self.state.release(&RGB),
            ColorTouch::Cancel => {
                self.state.cancel();
                None
            }
        }
    }
}

fn shade(pen: &mut Pen<'_>, shell: Shell, angle: f64, colors: impl IntoIterator<Item = (f64, Rgba)>) {
    let start = pen.stops().len();
    pen.stops().extend(colors);
    let count = (pen.stops().len() - start) as u32;
    let stops = TableRange { start: start as u32, count };
    let gradient = pen.shade(SceneGradient { shape: GradientShape::Linear { angle }, stops });
    pen.put(Step::Shade { shell, gradient });
}

fn line(width: f64) -> Stroke {
    Stroke {
        width,
        color: WHITE,
        dash: TableRange::default(),
        phase: 0.,
        trim: None,
        cap: Cap::Round,
        join: Join::Miter,
    }
}

pub(super) fn draw(color: Hsv, bounds: Frame, pen: &mut Pen<'_>) {
    let geometry = ColorGeometry::new(bounds.width, bounds.height);
    let (plane, bar) = (geometry.plane, geometry.bar);
    let Hsv { hue, saturation, brightness } = color;
    let shell = |frame: Frame, radius: f64| Shell {
        frame: Frame { x: bounds.x + frame.x, y: bounds.y + frame.y, ..frame },
        radii: [radius.min(frame.width / 2.).min(frame.height / 2.); 4],
        smooth: false,
    };
    let level = pen.level();
    let gray = [brightness, brightness, brightness, 1.];
    let below = Frame { x: 0., y: plane.height, width: bounds.width, height: bounds.height - plane.height };
    pen.put(Step::Fill { shell: shell(below, 0.), color: gray });
    if plane.height > 0. {
        let hues = (0..=6).map(|part| f64::from(part) / 6.).map(|at| (at, ink(at, 1., brightness)));
        shade(pen, shell(plane, 0.), 90., hues);
        let clear = [brightness, brightness, brightness, 0.];
        shade(pen, shell(plane, 0.), 180., [(0., clear), (1., gray)]);
    }
    if bar.width > 0. {
        let shell = shell(bar, bar.height / 2.);
        shade(pen, shell, 90., [(0., ink(hue, saturation, 1.)), (1., BLACK)]);
        pen.put(Step::Border { shell, stroke: line(1.) });
    }
    if plane.height > 0. {
        let place = |at: f64, side: f64| (side * at - KNOB / 2.).min(side - KNOB).max(0.);
        let (x, y) = (place(hue, plane.width), place(1. - saturation, plane.height));
        let disc = |inset: f64| {
            let side = KNOB - inset * 2.;
            shell(Frame { x: x + inset, y: y + inset, width: side, height: side }, side / 2.)
        };
        pen.put(Step::Shadow { shell: disc(4.), offset: [0., 0.75], radius: 1.125, color: [0., 0., 0., 0.25] });
        let shell = disc(3.);
        pen.put(Step::Fill { shell, color: ink(hue, saturation, brightness) });
        pen.put(Step::Border { shell, stroke: line(1.) });
    }
    if bar.width > 0. {
        let pointer = shell(geometry.pointer(brightness), 0.);
        pen.open(Effect::Clip(pointer));
        let frame = pointer.frame;
        let (left, right, middle) = (0.5, frame.width - 0.5, frame.width / 2.);
        for (base, tip) in [(0.5, 6.5), (frame.height - 0.5, frame.height - 6.5)] {
            let path = pen.trace(|tracer| {
                tracer.start([left, base]);
                tracer.line([right, base]);
                tracer.line([middle, tip]);
                tracer.close();
            });
            pen.put(Step::Path {
                path,
                frame,
                fits: false,
                fill: Some(BLACK),
                even_odd: false,
                stroke: Some(line(1.)),
            });
        }
    }
    pen.close(level);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_picker_keeps_the_chosen_part_and_exact_hsv_between_reports() {
        use crate::controls::Point;
        let mut picker = Picker::default();
        let bounds = Frame { width: 350., height: 122., ..Frame::default() };
        let press = |x, y| ColorTouch::Press(Point { x, y });
        let drag = |x, y| ColorTouch::Drag(Point { x, y });
        picker.show(read("#ff0000"));
        assert_eq!(picker.touch(bounds, press(175., 41.)), Some(0x80ffff));
        assert_eq!(picker.state.color, Hsv { hue: 0.5, saturation: 0.5, brightness: 1. });
        assert_eq!(picker.touch(bounds, drag(175., 41.)), None);
        assert_eq!(picker.touch(bounds, ColorTouch::Release), Some(0x80ffff));

        let start = picker.show(read("#2481cc"));
        picker.touch(bounds, press(241.5, 97.));
        assert_eq!(picker.state.color, Hsv { brightness: 0.25, ..start });
        picker.touch(bounds, press(100., 97.));
        assert_eq!(picker.touch(bounds, drag(500., 97.)), Some(0));
        assert_eq!(picker.state.color, Hsv { brightness: 0., ..start });
        assert_eq!(picker.show(read("#000000")), Hsv { brightness: 0., ..start });
        picker.touch(bounds, press(100., 97.));
        picker.touch(bounds, drag(150., 10.));
        assert_eq!(picker.state.color, Hsv { brightness: 1. - 108. / 266., ..start });
        picker.touch(bounds, press(150., 78.));
        picker.touch(bounds, drag(42., 30.));
        assert_eq!(picker.state.color, Hsv { brightness: 1., ..start });
        picker.touch(bounds, press(70., 30.));
        picker.touch(bounds, drag(140., 100.));
        assert_eq!(picker.state.color, Hsv { hue: 0.4, saturation: 0., brightness: 1. });
        picker.touch(bounds, drag(-40., -10.));
        assert_eq!(picker.state.color, Hsv { hue: 1. / 350., saturation: 1., brightness: 1. });
        picker.touch(bounds, drag(900., 300.));
        assert_eq!(picker.state.color, Hsv { hue: 1., saturation: 0., brightness: 1. });
        picker.touch(bounds, press(0., 30.));
        assert_eq!(picker.state.color.hue, 0.);
    }

    #[test]
    fn color_picker_ignores_unchanged_input_and_repaints_a_shared_color() {
        use crate::controls::Point;
        let bounds = Frame { width: 350., height: 122., ..Frame::default() };
        let (mut first, mut second) = (Picker::default(), Picker::default());
        let initial = read("#2481cc");
        assert_eq!(packed(first.show(initial)), 0x2481cc);
        let before = second.show(initial);
        let pick = first.touch(bounds, ColorTouch::Press(Point { x: 175., y: 41. }));
        assert_eq!(pick, Some(0x66cccc));
        let picked = first.state.color;
        assert_eq!(first.show(initial), picked);
        assert_eq!(first.show(pick), picked);
        assert_eq!(second.show(pick), picked);
        assert_ne!(before, picked);
        assert_eq!(packed(first.show(read("#ff6a00"))), 0xff6a00);
        assert_eq!(packed(first.show(read("not a colour"))), 0xff6a00);
    }

    #[test]
    fn color_picker_draws_bounded_gradients_a_disc_and_two_pointer_paths_without_a_wakeup() {
        let bounds = Frame { width: 350., height: 122., ..Frame::default() };
        let geometry = ColorGeometry::new(350., 122.);
        for brightness in [0., 0.5, 1.] {
            let color = Hsv { hue: 0.5, saturation: 0.5, brightness };
            let mut scene = crate::display::Scene::default();
            draw(color, bounds, &mut scene.pen(1, 1));
            let shades: Vec<_> = scene.commands.iter().filter_map(|command| match command.step {
                Step::Shade { shell, .. } => Some(shell.frame),
                _ => None,
            }).collect();
            assert_eq!(shades, [geometry.plane, geometry.plane, geometry.bar]);
            assert_eq!(scene.stops[0], (0., [brightness, 0., 0., 1.]));
            assert_eq!(scene.stops[7], (0., [brightness, brightness, brightness, 0.]));
            assert_eq!(scene.stops[8], (1., [brightness, brightness, brightness, 1.]));
            assert_eq!(scene.stops[9..], [(0., [0.5, 1., 1., 1.]), (1., BLACK)]);
            let disc = Frame { x: 155.5, y: 21.5, width: 39., height: 39. };
            assert!(scene.commands.iter().any(|c| matches!(c.step, Step::Fill { shell, color: ink } if shell.frame == disc && ink == [brightness / 2., brightness, brightness, 1.])));
            let pointer = geometry.pointer(brightness);
            assert!(scene.commands.iter().any(|c| matches!(c.step, Step::Group { effect: Effect::Clip(shell), .. } if shell.frame == pointer)));
            assert_eq!(scene.commands.iter().filter(|c| matches!(c.step, Step::Path { frame, .. } if frame == pointer)).count(), 2);
            assert_eq!(scene.next_wake(), None);
        }
    }

    #[test]
    fn a_picker_keeps_its_color_for_text_that_is_not_a_color() {
        let mut picker = Picker::default();
        assert_eq!(packed(picker.show(read("#"))), 0xff0000);
        assert_eq!(packed(picker.show(read("#3390ec"))), 0x3390ec);
        assert_eq!(packed(picker.show(read("3390e"))), 0x3390ec);
        let hue = picker.state.color.hue;
        picker.state.color.brightness = 0.;
        assert_eq!(picker.show(read("#000000")).hue, hue);
        assert_eq!([read("#33\u{e9}0ec"), read("#+12345")], [None; 2]);
    }

    #[test]
    fn the_brightness_bar_and_knob_keep_their_white_borders_on_the_fill() {
        let mut scene = crate::display::Scene::default();
        let bounds = Frame { width: 305., height: 130., ..Frame::default() };
        draw(unpacked(0xc3e0e5), bounds, &mut scene.pen(1, 1));
        let mut widths = Vec::new();
        for pair in scene.commands.windows(2) {
            let Step::Border { shell, stroke } = pair[1].step else { continue };
            let (Step::Shade { shell: fill, .. } | Step::Fill { shell: fill, .. }) = pair[0].step else { panic!() };
            assert_eq!(fill, shell);
            assert_eq!((stroke.width, stroke.color), (1., WHITE));
            widths.push(shell.frame.width);
        }
        assert_eq!(widths, [221., 39.]);
    }

    #[test]
    fn the_knob_and_the_pointer_stand_at_the_color() {
        let mut scene = crate::display::Scene::default();
        let bounds = Frame { x: 10., y: 20., width: 350., height: 122. };
        let color = Hsv { hue: 0.5, saturation: 0.5, brightness: 1. };
        draw(color, bounds, &mut scene.pen(1, 1));
        let shadow = scene.commands.iter().find_map(|command| match command.step {
            Step::Shadow { shell, .. } => Some(shell.frame),
            _ => None,
        });
        assert_eq!(shadow, Some(Frame { x: 166.5, y: 42.5, width: 37., height: 37. }));
        let pointer = scene.commands.iter().find_map(|command| match command.step {
            Step::Path { frame, .. } => Some(frame),
            _ => None,
        });
        assert_eq!(pointer, Some(Frame { x: 46., y: 96., width: 12., height: 42. }));
    }
}
