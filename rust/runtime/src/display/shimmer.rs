use super::effects::Fields;
use super::motion::FRAME;
use super::scene::{Effect, Pen, SceneGradient, Shell, Step, axial};
use super::theme::{Ink, Rgba, Theme};
use crate::model::{Frame, TableRange, Value};
use crate::values::Result;
use loom_motion::{Preset, TimingCurve};

const STILL_PERIOD: f64 = 2.0;
const WIDEST: f64 = 16384.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shimmer {
    base: Ink,
    shine: Ink,
    fill: Ink,
    outside: Option<Ink>,
    area: Option<[f64; 2]>,
    origin: [f64; 2],
    band: f64,
    duration: f64,
    is_static: bool,
    vertical: bool,
}

enum Moment {
    Moving { way: f64, until_next: f64 },
    Resting(f64),
}

fn clear(color: Rgba) -> Rgba {
    [color[0], color[1], color[2], 0.0]
}

impl Shimmer {
    pub(super) fn read(fields: &Fields<'_>, theme: &mut Theme) -> Result<Option<Self>> {
        let Some(colors) = fields.list("colors")?.filter(|colors| colors.len() >= 2) else { return Ok(None) };
        let mut ink = |at: usize| -> Result<Ink> { fields.ink(colors[at], theme) };
        let (base, shine) = (ink(0)?, ink(1)?);
        let fill = if colors.len() > 2 { ink(2)? } else { base };
        let outside = match fields.find("outside")? {
            None | Some(Value::Null) => None,
            Some(value) => Some(fields.ink(value, theme)?),
        };
        let vertical = fields.input("vertical")?.truthy();
        let is_static = fields.input("static")?.truthy();
        let area = if let Some(&[w, h]) = fields.list("within")?
            && let (Some(width), Some(height)) = (fields.values.double(w), fields.values.double(h))
            && width > 0.0
            && height > 0.0
        {
            Some([width.min(WIDEST), height.min(WIDEST)])
        } else {
            None
        };
        let origin = match fields.list("at")? {
            Some(&[x, y]) => [fields.coordinate(x)?, fields.coordinate(y)?],
            _ => [0.0; 2],
        };
        Ok(Some(Self {
            base,
            shine,
            fill,
            outside,
            area,
            origin,
            band: fields
                .input("band")?
                .double()
                .unwrap_or(if vertical { 250.0 } else { 320.0 })
                .max(1.0),
            duration: fields
                .input("duration")?
                .double()
                .unwrap_or(if is_static { 0.7 } else { 1.5 })
                .max(0.05),
            is_static,
            vertical,
        }))
    }

    fn moment(&self, size: [f64; 2], time: f64) -> Moment {
        let period = if self.is_static { STILL_PERIOD.max(self.duration) } else { self.duration };
        let passed = (time - 1.0) % period;
        let local = if passed < 0.0 { passed + period } else { passed };
        if !(local < self.duration) {
            return Moment::Resting(period - local);
        }
        let travel = self.area.unwrap_or(size)[usize::from(self.vertical)] + self.band;
        Moment::Moving {
            way: travel * TimingCurve::new(Preset::EaseOut.control_points()).value(local / self.duration),
            until_next: (period - local).max(FRAME),
        }
    }

    pub(super) fn draw(&self, theme: &Theme, shell: Shell, time: Option<f64>, moving: bool, pen: &mut Pen<'_>) {
        self.band(theme, shell, time, moving, pen);
        if let Some(ink) = self.outside.and_then(Ink::shown)
            && shell.radii != [0.; 4]
            && shell.frame.width > 0. && shell.frame.height > 0.
        {
            let color = theme.rgba(ink);
            if color[3] > 0. {
                let path = pen.trace(|tracer| trace_surround(shell, tracer));
                pen.put(Step::Path {
                    path, frame: shell.frame, fits: false, fill: Some(color), even_odd: true, stroke: None,
                });
            }
        }
    }

    fn reaches_band(&self, size: [f64; 2]) -> bool {
        if !(size[0] > 0.0 && size[1] > 0.0) {
            return false;
        }
        let area = self.area.unwrap_or(size);
        let [ox, oy] = self.origin.map(|at| -at);
        if self.vertical {
            ox + area[0] > 0.0
                && ox < size[0]
                && oy + area[1] + self.band > 0.0
                && oy - self.band < size[1]
        } else {
            oy + area[1] > 0.0
                && oy < size[1]
                && ox + area[0] + self.band > 0.0
                && ox - self.band < size[0]
        }
    }

    fn band(&self, theme: &Theme, shell: Shell, time: Option<f64>, moving: bool, pen: &mut Pen<'_>) {
        let shell = if self.outside.is_some() { Shell { radii: [0.0; 4], ..shell } } else { shell };
        let [base, shine, fill] = [self.base, self.shine, self.fill].map(|ink| theme.color(ink, "clear"));
        if base[3] > 0.0 {
            pen.put(Step::Fill { shell, color: base });
        }
        let bounds = shell.frame;
        let size = [bounds.width, bounds.height];
        let visible_sweep = shine[3] > 0.0 || (fill[3] > 0.0 && (fill != base || base[3] < 1.0));
        if !visible_sweep || !self.reaches_band(size) {
            return;
        }
        let Some(moment) = time.map(|time| self.moment(size, time)) else { return };
        let light = [(0.0, clear(shine)), (0.5, shine), (1.0, clear(shine))];
        if pen.scene().native_loops {
            if base[3] <= 0.0 {
                let to = if self.vertical { [0.0, self.band] } else { [self.band, 0.0] };
                shade(pen, shell, [0.0; 2], to, &light);
            }
            return;
        }
        let (way, until_next) = match moment {
            Moment::Resting(seconds) => {
                if moving {
                    pen.again(seconds);
                }
                return;
            }
            Moment::Moving { way, until_next } => (way, until_next),
        };
        let area = self.area.unwrap_or(size);
        let [mut x, mut y] = self.origin.map(|at| -at);
        let (width, height) = if self.vertical {
            y += way - self.band;
            (area[0], self.band)
        } else {
            x += way - self.band;
            (self.band, area[1])
        };
        if !(x + width > 0.0 && x < size[0] && y + height > 0.0 && y < size[1]) {
            let passed = if self.vertical { y >= size[1] } else { x >= size[0] };
            if moving {
                pen.again(if passed { until_next } else { FRAME });
            }
            return;
        }
        if moving {
            pen.again(FRAME);
        }
        let lit = if self.vertical { [x, 0.0, x + width, size[1]] } else { [0.0, y, size[0], y + height] };
        let above = pen.level();
        if lit[0] > 0.0 || lit[1] > 0.0 || lit[2] < size[0] || lit[3] < size[1] {
            let (left, top) = (lit[0].max(0.0), lit[1].max(0.0));
            let frame = Frame {
                x: bounds.x + left,
                y: bounds.y + top,
                width: lit[2].min(size[0]) - left,
                height: lit[3].min(size[1]) - top,
            };
            pen.open(Effect::Clip(Shell { frame, radii: [0.0; 4], smooth: false }));
        }
        let to = if self.vertical { [x, y + height] } else { [x + width, y] };
        if fill[3] > 0.0 && (fill != base || base[3] < 1.0) {
            let stops = [(0.0, clear(fill)), (0.0, fill), (1.0, fill), (1.0, clear(fill))];
            shade(pen, shell, [x, y], to, &stops);
        }
        shade(pen, shell, [x, y], to, &light);
        pen.close(above);
    }
}

fn shade(pen: &mut Pen<'_>, shell: Shell, from: [f64; 2], to: [f64; 2], colors: &[(f64, Rgba)]) {
    let stops = pen.stops();
    let first = stops.len();
    stops.extend_from_slice(colors);
    let shape = axial(from, to, [shell.frame.width, shell.frame.height], stops, first);
    let count = (stops.len() - first) as u32;
    let stops = TableRange { start: first as u32, count };
    let gradient = pen.shade(SceneGradient { shape, stops });
    pen.put(Step::Shade { shell, gradient });
}

fn trace_surround(shell: Shell, tracer: &mut super::outline::Tracer<'_>) {
    use loom_vectors::geometry::{Rect, contour};

    let bounds = Rect { x: 0., y: 0., width: shell.frame.width, height: shell.frame.height };
    for corners in [[0.; 4], shell.radii] {
        contour(bounds, corners, 0.5522847498, |verb, points| match verb {
            0 if points.len() >= 2 => tracer.start([points[0], points[1]]),
            1 if points.len() >= 2 => tracer.line([points[0], points[1]]),
            3 if points.len() >= 6 => {
                tracer.curve([points[0], points[1]], [points[2], points[3]], [points[4], points[5]])
            }
            _ => tracer.close(),
        });
    }
}

#[cfg(test)]
fn surround(shell: Shell) -> String {
    use loom_vectors::geometry::{Rect, contour};
    use std::fmt::Write;

    let bounds = Rect { x: 0., y: 0., width: shell.frame.width, height: shell.frame.height };
    let mut path = String::new();
    for corners in [[0.; 4], shell.radii] {
        contour(bounds, corners, 0.5522847498, |verb, points| {
            path.push(match verb { 0 => 'M', 1 => 'L', 3 => 'C', _ => 'Z' });
            for point in points {
                let _ = write!(path, " {point}");
            }
        });
    }
    path
}

#[test]
fn traced_surround_matches_parsed_svg_surround() {
    use super::outline::Outline;
    use super::scene::Scene;

    let shell = Shell {
        frame: Frame { x: 18., y: 72., width: 72., height: 40. },
        radii: [8., 0., 8., 4.],
        smooth: false,
    };
    let text = surround(shell);
    let (expected_path, expected_whole) = Outline::Text(&text).prefix().unwrap();
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    let path = pen.trace(|tracer| trace_surround(shell, tracer));
    let (actual_path, actual_whole) = scene.outline(path).unwrap().prefix().unwrap();
    assert_eq!(actual_path.verbs, expected_path.verbs);
    assert_eq!(actual_path.points, expected_path.points);
    assert_eq!(actual_whole, expected_whole);
}

#[test]
fn surround_leaves_the_rounded_interior_open_and_uses_local_coordinates() {
    let data = surround(Shell {
        frame: Frame { x: 18., y: 72., width: 72., height: 40. },
        radii: [8., 0., 8., 0.], smooth: false,
    });
    assert!(data.starts_with("M 0 0L 72 0L 72 40L 0 40L 0 0ZM 8 0L 72 0"));
    assert_eq!(data.matches('C').count(), 2);
    assert_eq!(data.matches('Z').count(), 2);
}

#[test]
fn unreachable_or_transparent_shimmer_band_requests_no_frames() {
    use super::scene::Scene;

    let mut theme = Theme::standard(false);
    let base = theme.ink("grayIcon", false);
    let shine = theme.ink("white", false);
    let clear_ink = theme.ink("clear", true);
    let shell = Shell {
        frame: Frame { x: 10., y: -79., width: 50., height: 50. },
        radii: [0.; 4],
        smooth: false,
    };
    let off_cross = Shimmer {
        base,
        shine,
        fill: base,
        outside: None,
        area: Some([1.0, 1.0]),
        origin: [10.0, -79.0],
        band: 320.0,
        duration: 1.5,
        is_static: false,
        vertical: false,
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    off_cross.draw(&theme, shell, Some(1.2), true, &mut pen);
    assert_eq!(scene.wake, None);

    let off_sweep = Shimmer {
        origin: [500.0, 0.0],
        area: Some([100.0, 50.0]),
        band: 40.0,
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    off_sweep.draw(&theme, shell, Some(1.2), true, &mut pen);
    assert_eq!(scene.wake, None);

    let off_sweep_right = Shimmer {
        origin: [-200.0, 0.0],
        area: Some([100.0, 50.0]),
        band: 40.0,
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    off_sweep_right.draw(&theme, shell, Some(1.2), true, &mut pen);
    assert_eq!(scene.wake, None);

    let clear_shine = Shimmer {
        base: clear_ink,
        shine: clear_ink,
        fill: clear_ink,
        area: None,
        origin: [0.0, 0.0],
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    clear_shine.draw(&theme, shell, Some(1.2), true, &mut pen);
    assert_eq!(scene.wake, None);

    let visible = Shimmer {
        area: Some([100.0, 50.0]),
        origin: [0.0, 0.0],
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    visible.draw(&theme, shell, Some(1.2), true, &mut pen);
    assert_eq!(scene.wake, Some(FRAME));

    let wide = Shimmer {
        area: Some([660.0, 80.0]),
        origin: [10.0, 0.0],
        band: 180.0,
        duration: 2.0,
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    wide.draw(&theme, shell, Some(2.0), true, &mut pen);
    assert!(scene.wake.is_some_and(|w| (w - 1.0).abs() < 1e-6));
}
