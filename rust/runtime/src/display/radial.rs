use super::{
    Affine, Effect, Grid, Loop, Mixing, Paint, Rgba, Shell, Step, Theme, effects::Fields, infinite::arc_path, keyframes::Channel,
    motion::FRAME, scene::Pen,
};
use crate::{
    model::{Frame, Value},
    session::EvaluatedProperty,
    values::{Result, Values},
};
use super::outline::Tracer;
use loom_motion::policy::PausedLoop;
use loom_motion::{Content, FlowPath, Glyph, KeyframeOptions, RadialProgress, RadialState, RingCurve, Spin, Timing};
use std::sync::Arc;
use std::f64::consts::{FRAC_PI_2, TAU};

const ARC: f64 = 0.5522847498;
const SHORTEST_ARC: f64 = 0.001;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Meter {
    icon: Option<Icon>,
    cancel: Option<Icon>,
    offset: [f64; 2],
    state: RadialState,
    update: Option<i64>,
    animated: bool,
    twist: bool,
    clockwise: bool,
    finish: bool,
    width: f64,
    holes: Holes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Holes {
    cutout: bool,
    badge: Option<Frame>,
}

#[derive(Clone, Debug, PartialEq)]
struct Icon {
    id: u32,
    name: Arc<str>,
}

impl Icon {
    fn read(values: Values<'_>, value: Value) -> Result<Option<Self>> {
        let Value::String(name) = value else {
            return Ok(None);
        };
        let name = values.string(name)?;
        let id = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        }) >> 1;
        Ok((!name.is_empty()).then(|| Self { id, name: name.into() }))
    }
}

#[derive(Clone, Debug)]
pub struct PlacedIcon {
    pub name: Arc<str>,
    disc: Frame,
    offset: [f64; 2],
    pub opacity: f64,
    scale: f64,
}

impl PlacedIcon {
    pub fn frame(&self, size: crate::layout::box_model::Size) -> Frame {
        let d = self.disc.width;
        let place = |side: f64, offset: f64| {
            let start = ((d - side) / 2.).round() + offset;
            d / 2. + (start - d / 2.) * self.scale
        };
        Frame {
            x: self.disc.x + place(size.width, self.offset[0]),
            y: self.disc.y + place(size.height, self.offset[1]),
            width: size.width * self.scale,
            height: size.height * self.scale,
        }
    }
}

impl super::Scene {
    pub fn control_icons(&self, element: u32) -> &[PlacedIcon] {
        self.icons.get(&element).map_or(&[][..], Vec::as_slice)
    }
}

impl Meter {
    pub(crate) fn uses_host_mask(&self) -> bool {
        self.holes.cutout || self.holes.badge.is_some() || self.icon.is_some() || self.cancel.is_some()
    }

    pub fn read(values: Values<'_>, props: &[EvaluatedProperty]) -> Result<Self> {
        let property = |key| {
            props
                .iter()
                .rev()
                .find(|p| p.action.is_none() && p.key == key)
                .map(|p| p.value)
        };
        let get = |key| property(key).unwrap_or(Value::Null);
        let flag = |key, default| property(key).map_or(Ok(default), |v| values.truth(v));
        let fields = Fields {
            values,
            record: get(118),
        };
        let icon = Icon::read(values, get(29))?;
        let glyph = match get(0) {
            Value::String(id) => Glyph::named(values.string(id)?, icon.as_ref().map(|icon| icon.id)),
            _ => Glyph::None,
        };
        let progress = fields
            .find("value")?
            .and_then(|v| values.double(v))
            .or_else(|| values.double(get(118)))
            .or_else(|| values.double(get(30)))
            .filter(|x| x.is_finite())
            .unwrap_or_default()
            .clamp(0., 1.);
        let mut offset = [0.; 2];
        if let Value::List(list) = get(123) {
            for (at, &value) in offset.iter_mut().zip(values.list(list)?) {
                *at = values.double(value).filter(|x| x.is_finite()).unwrap_or_default();
            }
        }
        let mut badge = None;
        if let Value::List(list) = get(142)
            && let &[x, y, width, height] = values.list(list)?
        {
            let [x, y, width, height] =
                [x, y, width, height].map(|v| values.double(v).filter(|v| v.is_finite()).unwrap_or_default());
            badge = Some(Frame { x, y, width, height });
        }
        Ok(Self {
            icon,
            cancel: Icon::read(values, get(122))?,
            offset,
            state: RadialState {
                glyph,
                progress,
                force: flag(144, false)?,
            },
            update: fields.find("updateID")?.and_then(|v| values.integer(v)),
            animated: flag(143, true)?,
            twist: flag(120, true)?,
            clockwise: flag(121, true)?,
            finish: values.truth(fields.find("finishFadeOnUpdate")?.unwrap_or(Value::Null))?,
            width: values
                .double(get(119))
                .filter(|x| x.is_finite() && *x >= 0.)
                .unwrap_or(2.),
            holes: Holes { cutout: flag(141, false)?, badge },
        })
    }
}

#[derive(Default)]
pub(super) struct Motion {
    model: RadialProgress,
    last: Option<Meter>,
    icons: Vec<Icon>,
    spin_begin: Option<f64>,
    pause: PausedLoop,
}

pub(super) struct Icons {
    known: Vec<Icon>,
    cancel: Option<u32>,
    offset: [f64; 2],
}

const KEPT_ICONS: usize = 3;

impl Motion {
    pub fn sample(
        &mut self,
        meter: Meter,
        diameter: f64,
        grid: Grid,
        now: Option<f64>,
        paused: bool,
    ) -> (RadialProgress, f64, bool) {
        let time = now.unwrap_or_default();
        let model = &mut self.model;
        let shape = |model: &RadialProgress| {
            let flags = (model.twist, model.clockwise, model.has_cancel_icon);
            (model.diameter, model.line_width, flags)
        };
        let before = shape(model);
        model.diameter = diameter;
        model.line_width = meter.width;
        model.twist = meter.twist;
        model.clockwise = meter.clockwise;
        model.scale = grid.density().max(1.);
        model.finishes_ring_fade = meter.finish;
        model.has_cancel_icon = meter.cancel.is_some();
        if self
            .last
            .as_ref()
            .is_none_or(|old| old.state != meter.state || old.update != meter.update)
        {
            let animated = self.last.is_some() && meter.animated;
            model.set(meter.state, animated, time, animated && now.is_none());
        } else if shape(model) != before {
            model.advance(time);
        }
        for icon in meter.icon.iter().chain(&meter.cancel) {
            self.icons.retain(|known| known.id != icon.id);
            self.icons.push(icon.clone());
        }
        let extra = self.icons.len().saturating_sub(KEPT_ICONS);
        self.icons.drain(..extra);
        self.last = Some(meter);
        let mut shown = *model;
        shown.advance(time);
        let spin = Spin::new(&shown.frames(time));
        if spin.map(|s| s.begin) != self.spin_begin {
            self.spin_begin = spin.map(|s| s.begin);
            self.pause = PausedLoop::default();
        }
        self.pause.follow(paused && spin.is_some_and(|s| s.duration.is_infinite()), time);
        let spin_time = self.pause.time(time);
        let spins = !self.pause.is_paused() && spin.is_some_and(|s| time < s.begin + s.duration);
        (shown, spin_time, spins)
    }

    pub fn holes(&self) -> Holes {
        self.last.as_ref().map(|meter| meter.holes).unwrap_or_default()
    }

    pub fn icons(&self) -> Icons {
        let last = self.last.as_ref();
        Icons {
            known: self.icons.clone(),
            cancel: last.and_then(|meter| meter.cancel.as_ref()).map(|icon| icon.id),
            offset: last.map_or([0.; 2], |meter| meter.offset),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    model: RadialProgress,
    spin_time: f64,
    spins: bool,
    icons: &Icons,
    holes: Holes,
    bounds: Frame,
    paint: &Paint,
    theme: &Theme,
    now: Option<f64>,
    pen: &mut Pen<'_>,
) {
    let d = bounds.width;
    if !(d > 0. && d.is_finite()) {
        return;
    }
    let frame = Frame {
        height: d,
        ..bounds
    };
    let level = pen.level();
    let has_holes = holes.cutout || holes.badge.is_some();
    if has_holes {
        pen.open(Effect::Composite(frame));
    }
    if let Some(bg) = paint.background.shown() {
        if pen.scene().native_loops && !model.twist {
            let path = pen.trace(|tracer| ellipse(Frame { x: 0., y: 0., ..frame }, tracer));
            pen.put(Step::Path { path, frame, fits: false, fill: Some(theme.rgba(bg)), even_odd: false, stroke: None });
        } else {
            pen.put(Step::Fill {
                shell: Shell {
                    frame,
                    radii: [d / 2.; 4],
                    smooth: false,
                },
                color: theme.rgba(bg),
            });
        }
    }
    let mut color = theme.color(paint.foreground.or(paint.tint), "white");
    if has_holes && holes.cutout {
        pen.open(Effect::Mix(Mixing::DestinationOut));
        color = [0., 0., 0., 1.];
    }
    let time = now.unwrap_or_else(|| model.horizon());
    let shot = model.frame(time);
    let body = shot.body;
    let inner = model.inner_radius();
    if let Some(old) = body.old {
        glyph(
            icons,
            old,
            frame,
            inner,
            color,
            body.old_alpha,
            body.old_scale,
            pen,
        );
        glyph(
            icons,
            body.content,
            frame,
            inner,
            color,
            body.alpha,
            body.scale,
            pen,
        );
    } else {
        glyph(icons, body.content, frame, inner, color, 1., 1., pen);
    }
    pen.put_icons(frame);
    if let Some(value) = body.flow {
        let path = FlowPath::new(d, model.ring_center(), model.ring_radius());
        let start = value * path.measure.entry_distance;
        let end = start + path.measure.stem_length;
        let point = |at: f64| {
            let k = path
                .distances
                .partition_point(|x| *x < at)
                .clamp(1, path.points.len() - 1);
            let a = path.points[k - 1];
            let b = path.points[k];
            let span = path.distances[k] - path.distances[k - 1];
            let t = if span > 0. {
                ((at - path.distances[k - 1]) / span).clamp(0., 1.)
            } else {
                0.
            };
            (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
        };
        let (x, y) = point(start);
        let trace = pen.trace(|tracer| {
            tracer.start([x, y]);
            for (p, s) in path.points.iter().zip(&path.distances) {
                if start < *s && *s < end {
                    tracer.line([p.x, p.y]);
                }
            }
            let (x, y) = point(end);
            tracer.line([x, y]);
        });
        let arrow = if d < 24. { 1.3 } else { 2. };
        pen.round_stroke(
            frame,
            trace,
            arrow + (model.line_width - arrow) * value,
            color,
        );
    }
    let spin = now.filter(|_| model.twist).and_then(|_| Spin::new(&model.frames(time)));
    let native = pen.native_cycle() && now.is_some()
        && (spin.is_some() || !model.state().force || model.ring().progress_track().is_some());
    if native && shot.ring_alpha > 0. && model.ring_radius() > 0. {
        let mut ink = color;
        ink[3] *= shot.ring_alpha;
        native_arc(&model, spin, frame, ink, pen);
    } else if shot.ring_alpha > 0. && shot.progress > 0. && model.ring_radius() > 0. {
        let turn = spin.as_ref().map_or(0., |s| s.angle(spin_time)) - FRAC_PI_2;
        let end = shot.progress * TAU;
        let (start, stop) = if model.clockwise {
            (turn, turn + end)
        } else {
            (turn + end, turn + TAU)
        };
        let shape = Frame {
            height: model.ring_center().y * 2.,
            ..frame
        };
        let mut ink = color;
        ink[3] *= shot.ring_alpha;
        let radius = model.ring_radius();
        if (stop - start).abs() > SHORTEST_ARC {
            let ring = pen.trace(|tracer| arc_path(shape, radius, start, stop, tracer));
            pen.round_stroke(frame, ring, model.line_width, ink);
        }
    }
    if has_holes {
        if !holes.cutout {
            pen.open(Effect::Mix(Mixing::DestinationOut));
        }
        if let Some(badge) = holes.badge.filter(|badge| badge.width > 0. && badge.height > 0.) {
            let path = pen.trace(|tracer| ellipse(badge, tracer));
            pen.put(Step::Path {
                frame,
                path,
                fits: false,
                fill: Some([0., 0., 0., 1.]),
                stroke: None,
                even_odd: false,
            });
        }
        pen.close(level);
    }
    if now.is_some() {
        if model.morph_track().is_some() || model.swap_track().is_some() || model.flow_track().is_some() || model.ring().alpha_track().is_some() {
            pen.again(FRAME);
        } else if spin.is_some() && spins || model.ring().progress_track().is_some() {
            pen.endless(FRAME);
        }
    }
}

fn native_arc(model: &RadialProgress, spin: Option<Spin>, frame: Frame, ink: Rgba, pen: &mut Pen<'_>) {
    let level = pen.level();
    let center = model.ring_center();
    if let Some(spin) = spin {
        let from = spin.from.to_degrees();
        let options = KeyframeOptions { duration: Spin::TURN, repeat_count: f32::INFINITY, ..Default::default() };
        let turn = Loop::tween(Channel::Rotation, [from, from + 360.], spin.begin, options);
        pen.play(turn, [frame.x + center.x, frame.y + center.y]);
        pen.open(Effect::Transform(Affine::moved(0., 0.)));
    }
    let shape = Frame { height: center.y * 2., ..frame };
    let ring = pen.trace(|tracer| arc_path(shape, model.ring_radius(), -FRAC_PI_2, TAU - FRAC_PI_2, tracer));
    let progress = if let Some(track) = model.ring().progress_track() {
        let channel = if model.clockwise { Channel::StrokeEnd } else { Channel::StrokeStart };
        let timing = match track.curve {
            RingCurve::EaseOut => Timing::Bezier([1. / 3., 1., 2. / 3., 1.]),
            _ => Timing::LINEAR,
        };
        let options = KeyframeOptions { duration: track.duration, timing, ..Default::default() };
        pen.play(Loop::tween(channel, [track.from, track.to], track.start + track.delay, options), [0.; 2]);
        track.to
    } else {
        model.ring().shown_progress()
    };
    let trim = if model.clockwise { [0., progress] } else { [progress, 1.] };
    pen.round_trim(frame, ring, model.line_width, ink, Some(trim));
    pen.close(level);
}

fn ellipse(frame: Frame, tracer: &mut Tracer<'_>) {
    let (rx, ry) = (frame.width / 2., frame.height / 2.);
    let (x, y) = (frame.x + rx, frame.y + ry);
    let (kx, ky) = (rx * ARC, ry * ARC);
    tracer.start([x + rx, y]);
    tracer.curve([x + rx, y + ky], [x + kx, y + ry], [x, y + ry]);
    tracer.curve([x - kx, y + ry], [x - rx, y + ky], [x - rx, y]);
    tracer.curve([x - rx, y - ky], [x - kx, y - ry], [x, y - ry]);
    tracer.curve([x + kx, y - ry], [x + rx, y - ky], [x + rx, y]);
    tracer.close();
}

fn glyph(
    icons: &Icons,
    content: Content,
    frame: Frame,
    inner: f64,
    mut color: Rgba,
    alpha: f64,
    scale: f64,
    pen: &mut Pen<'_>,
) {
    if alpha <= 0. || scale <= 0. {
        return;
    }
    let shown = match content {
        Content::Glyph(Glyph::Icon(id)) => Some(id),
        Content::Glyph(Glyph::Fetching) => icons.cancel,
        _ => None,
    };
    if let Some(id) = shown {
        if let Some(icon) = icons.known.iter().find(|icon| icon.id == id) {
            pen.icon(PlacedIcon {
                name: icon.name.clone(),
                disc: frame,
                offset: icons.offset,
                opacity: alpha,
                scale,
            });
        }
        return;
    }
    color[3] *= alpha;
    let d = frame.width;
    let h = d / 2.;
    let at = |x: f64| h + (x - h) * scale;
    let mut stroke = |width: f64, points: &[[f64; 2]]| {
        let path = pen.trace(|tracer| {
            for (index, &[x, y]) in points.iter().enumerate() {
                let to = [at(x), at(y)];
                if index == 0 { tracer.start(to) } else { tracer.line(to) }
            }
        });
        pen.round_stroke(frame, path, width * scale, color);
    };
    let k = d / 50.;
    let width = if d < 24. { 1.3 } else { 2. };
    let cross =
        (if d < 40. { 9_f64 } else { 14_f64 }).min((inner - 2.).max(0.) * 2_f64.sqrt()) / 2.;
    let tip = h + 18. * k / 2. + k;
    let head = 15. * k / 2.;
    let arrow = [
        [[h, h - 18. * k / 2. + k], [h, h + 18. * k / 2. - 1. + k]],
        [[h - head, h + 18. * k / 2. - head + k], [h, tip]],
        [[h + head, h + 18. * k / 2. - head + k], [h, tip]],
    ];
    let cancel = [
        [[h, h]; 2],
        [[h - cross, h - cross], [h + cross, h + cross]],
        [[h + cross, h - cross], [h - cross, h + cross]],
    ];
    match content {
        Content::Glyph(Glyph::Remote) => {
            stroke(width, &arrow[0]);
            stroke(width, &[arrow[1][0], arrow[1][1], arrow[2][0]]);
        }
        Content::Glyph(Glyph::Fetching) => {
            stroke(2., &cancel[1]);
            stroke(2., &cancel[2]);
        }
        Content::Morph { value, stem } => {
            for (i, (a, b)) in arrow.into_iter().zip(cancel).enumerate() {
                let line: [[_; 2]; 2] = std::array::from_fn(|j| {
                    std::array::from_fn(|q| a[j][q] + (b[j][q] - a[j][q]) * value)
                });
                if i != 0 || (stem && (line[0][1] - line[1][1]).abs() > 0.01) {
                    stroke(width + (2. - width) * value, &line);
                }
            }
        }
        Content::Glyph(Glyph::Success) => {
            let (left, down, dx, dy) = if d < 36. {
                (7., 4.5, 10., -11.)
            } else {
                (10., 7., 15., -16.)
            };
            let start = [h - left, h + 1.];
            let corner = [start[0] + down, start[1] + down];
            let reach = (1. - 0.33) * 1.5;
            stroke(
                if (d - 32.).abs() < 0.1 { 2. } else { 2.5 },
                &[
                    [corner[0] + dx * reach, corner[1] + dy * reach],
                    corner,
                    start,
                ],
            );
        }
        Content::Glyph(Glyph::Play) => {
            let factor = if d < 40. { k } else { 1. };
            let x = |u: f64| at((d - 15.) / 2. + 1.5 + 7.5 + (u - 7.5) * factor);
            let y = |v: f64| at((d - 18.) / 2. + 9. + (v - 9.) * factor);
            let path = pen.trace(|tracer| {
                tracer.start([x(1.71891969), y(0.209353049)]);
                tracer.curve(
                    [x(0.769586558), y(-0.350676705)],
                    [x(0.), y(0.0908839327)],
                    [x(0.), y(1.18800046)],
                );
                tracer.line([x(0.), y(16.8564753)]);
                tracer.curve(
                    [x(0.), y(17.9569971)],
                    [x(0.750549162), y(18.357187)],
                    [x(1.67393713), y(17.7519379)],
                );
                tracer.line([x(14.1073836), y(9.60224049)]);
                tracer.curve(
                    [x(15.0318735), y(8.99626906)],
                    [x(15.0094718), y(8.04970371)],
                    [x(14.062401), y(7.49100858)],
                );
                tracer.close();
            });
            pen.put(Step::Path {
                frame,
                path,
                fits: false,
                fill: Some(color),
                stroke: None,
                even_odd: false,
            });
        }
        Content::Glyph(Glyph::None | Glyph::Icon(_) | Glyph::Impossible) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn download() -> Meter {
        Meter {
            state: RadialState {
                glyph: Glyph::Remote,
                ..Default::default()
            },
            update: None,
            animated: true,
            twist: false,
            clockwise: true,
            finish: true,
            width: 2.,
            icon: None,
            cancel: None,
            offset: [0.; 2],
            holes: Holes::default(),
        }
    }

    fn icon(name: &str, id: u32) -> Meter {
        let mut meter = download();
        meter.state.glyph = Glyph::Icon(id);
        meter.icon = Some(Icon { id, name: name.into() });
        meter
    }

    fn shown(motion: &mut Motion, meter: Meter, time: f64) -> Vec<(String, f64, Frame)> {
        let mut scene = crate::display::Scene::default();
        let disc = Frame { x: 10., y: 20., width: 40., height: 40. };
        let (model, spin_time, spins) = motion.sample(meter, 40., Grid::default(), Some(time), false);
        let icons = motion.icons();
        let (paint, theme) = (Paint::default(), Theme::standard(false));
        draw(model, spin_time, spins, &icons, motion.holes(), disc, &paint, &theme, Some(time), &mut scene.pen(7, 3));
        let pictures = scene.commands.iter().filter(|c| matches!(c.step, Step::Content(_))).count();
        let icons = scene.control_icons(7);
        assert_eq!(pictures, usize::from(!icons.is_empty()));
        let size = crate::layout::box_model::Size { width: 15., height: 18. };
        icons.iter().map(|icon| (icon.name.to_string(), icon.opacity, icon.frame(size))).collect()
    }

    #[test]
    fn an_icon_stands_in_the_middle_of_the_disc_at_its_own_size() {
        let mut meter = icon("play", 1);
        meter.offset = [1., 0.];
        let shown = shown(&mut Motion::default(), meter, 0.);
        let frame = Frame { x: 24., y: 31., width: 15., height: 18. };
        assert_eq!(shown, [("play".into(), 1., frame)]);
    }

    #[test]
    fn the_old_icon_leaves_while_the_new_one_comes() {
        let mut motion = Motion::default();
        shown(&mut motion, icon("play", 1), 0.);
        shown(&mut motion, icon("pause", 2), 1.);
        let middle = shown(&mut motion, icon("pause", 2), 1.05);
        let names: Vec<_> = middle.iter().map(|icon| icon.0.as_str()).collect();
        assert_eq!(names, ["play", "pause"]);
        assert!(middle.iter().all(|icon| icon.1 > 0. && icon.1 < 1.));
        assert_eq!(shown(&mut motion, icon("pause", 2), 3.).len(), 1);
    }

    #[test]
    fn first_frame_shows_the_requested_glyph_without_a_swap() {
        let mut motion = Motion::default();
        let (model, _, _) = motion.sample(download(), 40., Grid::default(), Some(0.), false);
        assert!(model.swap_track().is_none());
        assert_eq!(model.frame(0.).body.content, Content::Glyph(Glyph::Remote));
    }

    fn loading(progress: f64) -> Meter {
        let mut meter = download();
        meter.state = RadialState { glyph: Glyph::Fetching, progress, force: false };
        meter
    }

    fn strokes(motion: &mut Motion, meter: Meter, time: f64) -> usize {
        let mut scene = crate::display::Scene::default();
        let disc = Frame { x: 10., y: 20., width: 44., height: 44. };
        let (model, spin_time, spins) = motion.sample(meter, 44., Grid::default(), Some(time), false);
        let (paint, theme) = (Paint::default(), Theme::standard(false));
        draw(model, spin_time, spins, &motion.icons(), motion.holes(), disc, &paint, &theme, Some(time), &mut scene.pen(7, 3));
        scene.commands.iter().filter(|command| matches!(command.step, Step::Path { .. })).count()
    }

    #[test]
    fn a_ring_is_gone_as_soon_as_its_download_is_cancelled() {
        let mut motion = Motion::default();
        assert_eq!(strokes(&mut motion, download(), 0.), 2);
        for time in [1., 1.2, 2.] {
            strokes(&mut motion, loading(0.5), time);
        }
        assert_eq!(strokes(&mut motion, loading(0.5), 2.5), 3);
        assert_eq!(strokes(&mut motion, download(), 3.), 2);
        assert_eq!(strokes(&mut motion, download(), 3.1), 3);
        assert_eq!(strokes(&mut motion, download(), 4.), 2);
    }

    #[test]
    fn a_ring_that_turns_backwards_leaves_no_dot_when_it_is_full() {
        let mut meter = loading(0.62);
        meter.clockwise = false;
        let mut motion = Motion::default();
        strokes(&mut motion, meter.clone(), 1.);
        assert_eq!(strokes(&mut motion, meter.clone(), 2.), 3);
        meter.state.progress = 1.;
        strokes(&mut motion, meter.clone(), 3.);
        assert_eq!(strokes(&mut motion, meter, 4.), 2);
    }

    #[test]
    fn an_instant_update_from_a_loading_ring_restores_the_arrow() {
        let mut motion = Motion::default();
        let mut load = download();
        load.state.glyph = Glyph::Impossible;
        load.state.progress = 0.48;
        let (model, _, _) = motion.sample(load, 40., Grid::default(), Some(0.), false);
        assert_eq!(model.frame(0.).progress, 0.);
        assert_eq!(model.frame(1.).progress, 0.48);
        let (model, _, _) = motion.sample(
            Meter {
                animated: false,
                ..download()
            },
            40.,
            Grid::default(),
            Some(0.),
            false,
        );
        assert_eq!(model.frame(0.).body.content, Content::Glyph(Glyph::Remote));
        assert!(model.frame(0.).body.old.is_none());
    }
}
