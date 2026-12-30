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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub shell: Shell,
    look: Shimmer,
    shine: Rgba,
    fill: Option<Rgba>,
    time: f64,
}

pub struct Light {
    pub clip: Option<Frame>,
    from: [f64; 2],
    to: [f64; 2],
    size: [f64; 2],
    shine: Rgba,
    fill: Option<Rgba>,
}

impl Light {
    pub fn shades(&self, stops: &mut Vec<(f64, Rgba)>) -> [Option<SceneGradient>; 2] {
        let Self { from, to, size, shine, .. } = *self;
        let fill = self.fill.map(|fill| {
            shade(from, to, size, &[(0.0, clear(fill)), (0.0, fill), (1.0, fill), (1.0, clear(fill))], stops)
        });
        [fill, Some(shade(from, to, size, &light(shine), stops))]
    }
}

impl Sweep {
    pub fn sample(&self, time: f64) -> (Option<Light>, f64) {
        let Self { look, shell, shine, fill, .. } = *self;
        let size = [shell.frame.width, shell.frame.height];
        let (way, until_next) = match look.moment(size, self.time + time) {
            Moment::Resting(seconds) => return (None, seconds),
            Moment::Moving { way, until_next } => (way, until_next),
        };
        let area = look.area.unwrap_or(size);
        let [mut x, mut y] = look.origin.map(|at| -at);
        let (width, height) = if look.vertical {
            y += way - look.band;
            (area[0], look.band)
        } else {
            x += way - look.band;
            (look.band, area[1])
        };
        if !(x + width > 0.0 && x < size[0] && y + height > 0.0 && y < size[1]) {
            let passed = if look.vertical { y >= size[1] } else { x >= size[0] };
            return (None, if passed { until_next } else { FRAME });
        }
        let lit = if look.vertical { [x, 0.0, x + width, size[1]] } else { [0.0, y, size[0], y + height] };
        let clip = (lit[0] > 0.0 || lit[1] > 0.0 || lit[2] < size[0] || lit[3] < size[1]).then(|| {
            let (left, top) = (lit[0].max(0.0), lit[1].max(0.0));
            Frame {
                x: shell.frame.x + left,
                y: shell.frame.y + top,
                width: lit[2].min(size[0]) - left,
                height: lit[3].min(size[1]) - top,
            }
        });
        let to = if look.vertical { [x, y + height] } else { [x + width, y] };
        (Some(Light { clip, from: [x, y], to, size, shine, fill }), FRAME)
    }
}

enum Moment {
    Moving { way: f64, until_next: f64 },
    Resting(f64),
}

impl super::SceneShader {
    pub fn shimmer(duration: f64, is_static: bool, travel: f64, time: f64) -> (f64, f64) {
        match Shimmer::phase(duration, is_static, travel, time) {
            Moment::Moving { way, .. } => (way, 0.),
            Moment::Resting(wait) => (0., wait),
        }
    }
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
        let travel = self.area.unwrap_or(size)[usize::from(self.vertical)] + self.band;
        Self::phase(self.duration, self.is_static, travel, time)
    }

    fn phase(duration: f64, is_static: bool, travel: f64, time: f64) -> Moment {
        let period = if is_static { STILL_PERIOD.max(duration) } else { duration };
        let passed = (time - 1.0) % period;
        let local = if passed < 0.0 { passed + period } else { passed };
        if !(local < duration) {
            return Moment::Resting(period - local);
        }
        Moment::Moving {
            way: travel * TimingCurve::new(Preset::EaseOut.control_points()).value(local / duration),
            until_next: (period - local).max(FRAME),
        }
    }

    pub(super) fn draw(&self, theme: &Theme, shell: Shell, time: Option<f64>, [moving, plays]: [bool; 2], pen: &mut Pen<'_>) {
        self.band(theme, shell, time, [moving, plays], pen);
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

    fn band(&self, theme: &Theme, shell: Shell, time: Option<f64>, [moving, plays]: [bool; 2], pen: &mut Pen<'_>) {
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
        let Some(time) = time else { return };
        let native = pen.scene().native_loops;
        if native && base[3] > 0.0 {
            return;
        }
        if native {
            let to = if self.vertical { [0.0, self.band] } else { [self.band, 0.0] };
            let gradient = shade([0.0; 2], to, size, &light(shine), pen.stops());
            return pen.lay(shell, gradient);
        }
        let fill = (fill[3] > 0.0 && (fill != base || base[3] < 1.0)).then_some(fill);
        let sweep = Sweep { shell, look: *self, shine, fill, time };
        let (light, wait) = sweep.sample(0.0);
        let (above, first) = (pen.level(), pen.scene().commands.len());
        if let Some(clip) = light.as_ref().and_then(|light| light.clip) {
            pen.open(Effect::Clip(Shell { frame: clip, radii: [0.0; 4], smooth: false }));
        }
        if let Some(light) = light {
            for gradient in light.shades(pen.stops()).into_iter().flatten() {
                pen.lay(shell, gradient);
            }
        }
        pen.close(above);
        if plays {
            pen.sweep(first, sweep, wait);
        } else if moving {
            pen.again(wait);
        }
    }
}

fn light(shine: Rgba) -> [(f64, Rgba); 3] {
    [(0.0, clear(shine)), (0.5, shine), (1.0, clear(shine))]
}

fn shade(from: [f64; 2], to: [f64; 2], size: [f64; 2], colors: &[(f64, Rgba)], stops: &mut Vec<(f64, Rgba)>) -> SceneGradient {
    let first = stops.len();
    stops.extend_from_slice(colors);
    let shape = axial(from, to, size, stops, first);
    SceneGradient { shape, stops: TableRange { start: first as u32, count: (stops.len() - first) as u32 } }
}

impl Pen<'_> {
    fn lay(&mut self, shell: Shell, gradient: SceneGradient) {
        let gradient = self.shade(gradient);
        self.put(Step::Shade { shell, gradient });
    }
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
fn shimmer_reads_the_area_origin_and_band_without_narrowing() {
    use crate::{binary::Constants, session::Input, values::{Arena, Values}};

    let read = |options: &[(&str, Input<'_>)]| {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(options).value(&constants, &mut arena).unwrap();
        let fields = Fields { values: Values { constants: &constants, arena: &arena }, record };
        Shimmer::read(&fields, &mut Theme::standard(false)).unwrap()
    };
    let colors = Input::List(&[Input::Text("#dddddd"), Input::Text("#ffffff")]);
    let plain = read(&[("colors", colors)]).unwrap();
    assert_eq!((plain.band, plain.duration, plain.area, plain.origin), (320., 1.5, None, [0., 0.]));
    assert_eq!(plain.fill, plain.base);
    assert!(plain.outside.is_none());
    assert!(!plain.is_static && !plain.vertical);
    assert!(read(&[]).is_none());
    assert!(read(&[("colors", Input::List(&[Input::Text("white")]))]).is_none());

    let vertical = read(&[("colors", colors), ("vertical", Input::Bool(true)), ("static", Input::Bool(true))]).unwrap();
    assert_eq!((vertical.band, vertical.duration), (250., 0.7));
    assert!(vertical.is_static && vertical.vertical);
    let wide = read(&[("colors", colors), ("vertical", Input::Bool(true)), ("band", Input::Double(1e20))]).unwrap();
    assert_eq!(wide.band, 1e20);
    assert!(wide.vertical);

    let bounded = read(&[
        ("colors", colors), ("band", Input::Int(0)), ("duration", Input::Int(0)),
        ("within", Input::List(&[Input::Int(20_000), Input::Int(100)])),
        ("at", Input::List(&[Input::Int(40), Input::Double(2.5)])),
    ]).unwrap();
    assert_eq!((bounded.band, bounded.duration), (1., 0.05));
    assert_eq!(bounded.area, Some([16384., 100.]));
    assert_eq!(bounded.origin, [40., 2.5]);
    let invalid = read(&[
        ("colors", colors), ("within", Input::List(&[Input::Int(0), Input::Int(100)])),
        ("at", Input::List(&[Input::Int(40)])),
    ]).unwrap();
    assert_eq!((invalid.area, invalid.origin), (None, [0., 0.]));
    for (x, y, expected) in [
        (Input::Text("nan"), Input::Int(4), [0., 4.]),
        (Input::Int(4), Input::Double(f64::NAN), [4., 0.]),
        (Input::Text("inf"), Input::Double(f64::NEG_INFINITY), [1e7, -1e7]),
    ] {
        let sweep = read(&[("colors", colors), ("at", Input::List(&[x, y]))]).unwrap();
        assert_eq!(sweep.origin, expected);
    }
}

#[test]
fn shimmer_tracks_one_band_across_two_blocks() {
    use super::scene::Scene;

    let mut theme = Theme::standard(false);
    let base = theme.ink("grayIcon", false);
    let sweep = Shimmer {
        base,
        shine: theme.ink("white", false),
        fill: base,
        outside: None,
        area: Some([300., 100.]),
        origin: [0., 0.],
        band: 50.,
        duration: 1.5,
        is_static: false,
        vertical: false,
    };
    let shell = Shell {
        frame: Frame { x: 0., y: 0., width: 300., height: 100. },
        radii: [0.; 4],
        smooth: false,
    };
    let draw = |shimmer: Shimmer, time| {
        let mut scene = Scene::default();
        shimmer.draw(&theme, shell, Some(time), [true, false], &mut scene.pen(0, 0));
        scene
    };
    let placed = Shimmer { area: Some([120., 60.]), origin: [5., 8.], band: 12., is_static: true, ..sweep };
    for (vertical, travel, start) in [(false, 132., [-17., -8.]), (true, 72., [-5., -20.])] {
        let placed = Shimmer { vertical, ..placed };
        let axis = usize::from(vertical);
        let Moment::Moving { way, .. } = placed.moment([300., 100.], 1.75) else { panic!() };
        assert!((way - travel * 0.684642).abs() < 0.001);
        let scene = draw(placed, 1.75);
        let span = [300., 100.][axis];
        assert!((scene.stops[0].0 * span - way - start[axis]).abs() < 1e-9);
        assert!(((scene.stops[2].0 - scene.stops[0].0) * span - 12.).abs() < 1e-9);
        let cross = 1 - axis;
        let extent = [120., 60.][cross] + start[cross];
        assert!(scene.commands.iter().any(|command| matches!(command.step,
            Step::Group { effect: Effect::Clip(clip), .. }
                if [clip.frame.width, clip.frame.height][cross] == extent
        )));
        assert!(matches!(placed.moment([300., 100.], 2.5), Moment::Resting(0.5)));
    }

    assert!(draw(sweep, 1.).stops.is_empty());
    let offset = Shimmer { origin: [180., 20.], ..sweep };
    let early = draw(sweep, 1.4);
    let Moment::Moving { way, .. } = offset.moment([300., 100.], 1.4) else { panic!() };
    let a = early.stops[0].0 * 300.;
    let b = way - offset.band - offset.origin[0];
    assert!((a - 180. - b).abs() < 1e-9);
    assert_eq!(-offset.origin[1], -20.);
    assert!((early.stops[2].0 * 300. - a - 50.).abs() < 1e-9);
    assert!(b + offset.band < 0.);
    assert!(draw(offset, 1.4).stops.is_empty());
    let left = draw(sweep, 1.75).stops;
    let shifted = draw(offset, 1.75);
    assert!(shifted.commands.iter().any(|command| matches!(command.step,
        Step::Group { effect: Effect::Clip(clip), .. } if clip.frame.height == 80.
    )));
    let right = shifted.stops;
    assert_eq!(left.len(), 3);
    assert_eq!(right.len(), 3);
    assert!(((left[2].0 - left[0].0) * 300. - 50.).abs() < 1e-9);
    for (a, b) in left.iter().zip(right) {
        assert!(((a.0 - b.0) * 300. - 180.).abs() < 1e-9);
        assert_eq!(a.1, b.1);
    }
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
    off_cross.draw(&theme, shell, Some(1.2), [true, false], &mut pen);
    assert_eq!(scene.wake, None);

    let off_sweep = Shimmer {
        origin: [500.0, 0.0],
        area: Some([100.0, 50.0]),
        band: 40.0,
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    off_sweep.draw(&theme, shell, Some(1.2), [true, false], &mut pen);
    assert_eq!(scene.wake, None);

    let off_sweep_right = Shimmer {
        origin: [-200.0, 0.0],
        area: Some([100.0, 50.0]),
        band: 40.0,
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    off_sweep_right.draw(&theme, shell, Some(1.2), [true, false], &mut pen);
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
    clear_shine.draw(&theme, shell, Some(1.2), [true, false], &mut pen);
    assert_eq!(scene.wake, None);

    let visible = Shimmer {
        area: Some([100.0, 50.0]),
        origin: [0.0, 0.0],
        ..off_cross
    };
    let mut scene = Scene::default();
    let mut pen = scene.pen(0, 0);
    visible.draw(&theme, shell, Some(1.2), [true, false], &mut pen);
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
    wide.draw(&theme, shell, Some(2.0), [true, false], &mut pen);
    assert!(scene.wake.is_some_and(|w| (w - 1.0).abs() < 1e-6));
}
