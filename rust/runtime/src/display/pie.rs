use super::{
    BackdropFilter, Cap, Command, Ink, Join, Paint, Rgba, Step, Stroke, Theme, effects::Fields,
    infinite::sweep, outline::Tracer, scene::Pen,
};
use crate::{
    layout::{page::PageLayout, tree::Kind},
    model::{Frame, TableRange, Value},
    session::EvaluatedProperty,
    values::{Result, Values},
};
use loom_charts::{
    CountUp, Hover, PARTICLE_DELAY, PARTICLE_INSTANCES, PARTICLE_LEAD, PieItem, PieLayout, Point,
    SHADE_BRIGHTNESS, SHADE_STOPS, Sector, Size, shade_amount, tracks,
};
use loom_motion::{Preset, TimingCurve};
use std::f64::consts::PI;
use std::sync::Arc;

const BUBBLE_FADE_DURATION: f64 = 0.2;

#[derive(Debug, PartialEq)]
struct Look {
    ink: Ink,
    marks: Vec<u8>,
    badge: Option<Arc<Badge>>,
    particle: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
struct Badge {
    text: String,
    spans: Vec<BadgeSpan>,
}

#[derive(Debug, PartialEq)]
pub struct BadgeSpan {
    pub bytes: TableRange,
    pub weight: Option<String>,
    pub size: Option<f64>,
    pub ink: Ink,
    pub flags: u32,
    pub kern: f32,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Pie {
    items: Vec<PieItem<Look>>,
    width: f64,
    pub(crate) text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieBubble<'a> {
    pub text: &'a str,
    pub spans: &'a [BadgeSpan],
    pub origin: [f64; 2],
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieParticle {
    pub sector: Sector,
    pub art: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieParticlePlacement {
    pub rotation: f64,
    pub position: [f64; 2],
    pub size: [f64; 2],
    pub alpha: f64,
}

pub struct PieTextLayout {
    pub width: f64,
    pub size: f32,
    pub cells: Vec<[f64; 2]>,
    pub rolling: Option<Vec<(String, f64)>>,
}

pub struct PieLabels<'a> {
    pub total: f64,
    pub badge: Option<(&'a str, f64)>,
    pub leaving: bool,
    pub fitted: &'a std::sync::OnceLock<Box<PieTextLayout>>,
    pub layout: PieLayout,
    pub percentages: Vec<(String, f64, [f64; 2])>,
    pub text: &'a str,
    pub rolls: bool,
    pub foreground: Rgba,
    pub tint: Rgba,
    pub hovered: Option<&'a str>,
    pub bubbles: Vec<PieBubble<'a>>,
    pub bubble_backdrop: BackdropFilter,
    pub bubble_plate: Rgba,
    pub particles: Vec<PieParticle>,
    pub drifted: f64,
}

pub(super) fn inks(paint: &Paint, theme: &Theme) -> [Rgba; 3] {
    [
        theme.color(paint.border_ink, "background"),
        theme.color(paint.foreground, "text"),
        theme.color(paint.tint, "white"),
    ]
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Drift {
    drifted: Option<f64>,
    last: Option<f64>,
}

impl Drift {
    fn time(&mut self, now: f64, runs: bool) -> f64 {
        let step = if runs {
            self.last.map_or(0., |last| (now - last).max(0.))
        } else {
            0.
        };
        let next = self.drifted.unwrap_or(now) + step;
        self.drifted = Some(next);
        self.last = runs.then_some(now);
        next
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Bubble {
    badge: Arc<Badge>,
    origin: [f64; 2],
    from: f64,
    to: f64,
    start: f64,
}

impl Bubble {
    fn opacity(&self, time: f64) -> f64 {
        let elapsed = time - self.start;
        let progress = if elapsed <= 0. {
            0.
        } else if elapsed >= BUBBLE_FADE_DURATION {
            1.
        } else {
            TimingCurve::new(Preset::EaseOut.control_points()).value(elapsed / BUBBLE_FADE_DURATION)
        };
        self.from + (self.to - self.from) * progress
    }

    fn is_fading(&self, time: f64) -> bool {
        self.from != self.to && time < self.start + BUBBLE_FADE_DURATION
    }
}

pub(super) struct Motion {
    previous: Option<(Arc<Pie>, [Rgba; 3])>,
    count: CountUp,
    hover: Hover,
    hovered: Option<String>,
    pointer: Option<[f64; 2]>,
    follows: bool,
    size: [f64; 2],
    bubble: Option<Bubble>,
    leaving: Option<Bubble>,
    drift: Drift,
    drifted: f64,
    time: f64,
    arts: Vec<(usize, u32)>,
    fitted: std::sync::OnceLock<Box<PieTextLayout>>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            previous: None,
            count: CountUp::default(),
            hover: Hover::default(),
            hovered: None,
            pointer: None,
            follows: true,
            size: [0., 0.],
            bubble: None,
            leaving: None,
            drift: Drift::default(),
            drifted: 0.,
            time: 0.,
            arts: Vec::new(),
            fitted: Default::default(),
        }
    }
}

impl Motion {
    fn aim(&mut self, pie: &Pie, time: f64) {
        let ids = pie.items.iter().map(|item| item.id.clone()).collect();
        self.hover.retarget(ids, self.hovered.as_deref(), time);
    }

    fn lay(&self, pie: &Pie, frame: Frame, time: f64) -> (Vec<Sector>, f64) {
        let hover_frame = self.hover.frame(time);
        pie.layout(frame)
            .sectors(&pie.items, self.count.counts(), |i| self.hover.shrink(i, hover_frame))
    }

    pub(super) fn sample(
        &mut self,
        pie: &Arc<Pie>,
        inks: [Rgba; 3],
        frame: Frame,
        pointer: Option<[f64; 2]>,
        now: Option<f64>,
        active: bool,
    ) -> (Vec<Sector>, bool) {
        let still = now.is_none();
        let time = now.unwrap_or_default();
        self.time = time;
        self.fitted.take();
        let is_new = self
            .previous
            .as_ref()
            .is_none_or(|(old, was)| *was != inks || (!Arc::ptr_eq(old, pie) && old != pie));
        let moved = pointer != self.pointer;
        let size = [frame.width, frame.height];
        let fades = moved || (!is_new && size == self.size);
        self.size = size;
        if is_new {
            let previous = self
                .previous
                .as_ref()
                .map_or(&[][..], |(old, _)| old.items.as_slice());
            if !still && self.count.begin(&pie.items, previous, time).is_err() {
                self.count.cancel();
            }
            self.previous = Some((Arc::clone(pie), inks));
            let same_ids = self.hover.ids().len() == pie.items.len()
                && self.hover.ids().iter().zip(&pie.items).all(|(a, b)| a == &b.id);
            if !same_ids {
                self.aim(pie, time);
            }
        }
        if still || self.count.advance(&pie.items, time).is_err() {
            self.count.cancel();
        }
        let layout = pie.layout(frame);
        let (mut sectors, _) = self.lay(pie, frame, time);
        if moved {
            self.pointer = pointer;
            self.follows = true;
        }
        let sector = if self.follows {
            pointer.and_then(|[x, y]| layout.sector_at(Point { x, y }, &sectors))
        } else {
            None
        };
        let item = sector.and_then(|s| pie.items.get(s.index));
        if self.follows && item.map(|i| i.id.as_str()) != self.hovered.as_deref() {
            self.hovered = item.map(|i| i.id.clone());
            self.aim(pie, time);
            if still {
                self.hover.finish(time);
                sectors = self.lay(pie, frame, time).0;
            }
        }
        if self.leaving.as_ref().is_some_and(|b| !b.is_fading(time)) {
            self.leaving = None;
        }
        if let (Some(sector), Some(badge)) = (sector, item.and_then(|i| i.look.badge.as_ref())) {
            let origin = layout.tooltip_origin(&sector);
            let (from, start) = self
                .bubble
                .as_ref()
                .map_or((if fades && !still { 0. } else { 1. }, time), |b| (b.from, b.start));
            self.bubble = Some(Bubble {
                badge: Arc::clone(badge),
                origin: [origin.x, origin.y],
                from,
                to: 1.,
                start,
            });
        } else if let Some(bubble) = self.bubble.take()
            && !still
        {
            let from = bubble.opacity(time);
            self.leaving = Some(Bubble {
                badge: bubble.badge,
                origin: bubble.origin,
                from,
                to: 0.,
                start: time,
            });
        }
        let has_particles = pie.items.iter().any(|item| item.look.particle.is_some());
        let drifts = !still && active && has_particles;
        self.drifted = if still { 0. } else { self.drift.time(time, drifts) };
        let moving = !still
            && (self.count.is_running()
                || self.hover.is_running(time)
                || self.bubble.as_ref().is_some_and(|b| b.is_fading(time))
                || self.leaving.as_ref().is_some_and(|b| b.is_fading(time))
                || drifts);
        (sectors, moving)
    }

    pub(super) fn follows(&self) -> bool {
        self.follows
    }

    pub(super) fn set_arts(&mut self, arts: Vec<(usize, u32)>) {
        self.arts = arts;
    }

    pub(super) fn click(&mut self, pie: &Pie, frame: Frame, local: [f64; 2], time: f64) -> Option<String> {
        self.follows = false;
        let (sectors, _) = self.lay(pie, frame, time);
        let sector = pie.layout(frame).sector_at(Point { x: local[0], y: local[1] }, &sectors)?;
        pie.items.get(sector.index).map(|item| item.id.clone())
    }
}

pub fn pie_particle_places(
    sector: Sector,
    base: [f64; 2],
    drifted: f64,
) -> Vec<PieParticlePlacement> {
    if !(base[0] > 0. && base[1] > 0.) || !drifted.is_finite() {
        return Vec::new();
    }
    let turn = 2. * PI / PARTICLE_INSTANCES as f64;
    let mut places = Vec::new();
    for copy in 0..PARTICLE_INSTANCES {
        let rotation = copy as f64 * turn;
        for track in tracks() {
            let (life, distance) = track.at(drifted + PARTICLE_LEAD - copy as f64 * PARTICLE_DELAY);
            let width = base[0] * life.scale;
            let height = base[1] * life.scale;
            let reach = width.max(height) / 2.;
            let angle = rotation + track.direction.y.atan2(track.direction.x);
            if !shade_holds(sector, angle, distance, reach) {
                continue;
            }
            let place = track.point(distance);
            places.push(PieParticlePlacement {
                rotation,
                position: [place.x, place.y],
                size: [width, height],
                alpha: f64::from(life.alpha),
            });
        }
    }
    places
}

fn shade_holds(sector: Sector, angle: f64, distance: f64, reach: f64) -> bool {
    if distance + reach > sector.radius || distance <= 0. {
        return false;
    }
    let margin = reach / distance;
    let start = sector.start + margin;
    let end = sector.end - margin;
    if sector.end - sector.start >= 2. * PI - 1e-6 {
        return true;
    }
    if start >= end {
        return false;
    }
    (-1..=2).any(|turn| {
        let place = angle + 2. * PI * f64::from(turn);
        place >= start && place <= end
    })
}

pub struct PieRing {
    pub sector: Sector,
    pub stops: [(f64, Rgba); 5],
    pub stroke: Rgba,
    pub width: f64,
}

impl Command {
    pub fn pie_labels<'a>(
        &self,
        page: &'a PageLayout,
        scene: &'a super::Scene,
    ) -> Option<PieLabels<'a>> {
        self.pie_layers(page, scene, |_| {})
    }

    pub fn pie_layers<'a>(
        &self,
        page: &'a PageLayout,
        scene: &'a super::Scene,
        mut ring: impl FnMut(PieRing),
    ) -> Option<PieLabels<'a>> {
        let Step::Control {
            kind: Kind::PieChart,
            frame,
        } = self.step
        else {
            return None;
        };
        let pie = page.effects.get(&self.element)?.pie()?;
        let paint = page.paints.get(self.element as usize)?;
        let layout = pie.layout(frame);
        let origin = layout.chart_frame();
        let motion = scene.pies.get(page.identity(self.element))?;
        let hover_frame = motion.hover.frame(motion.time);
        let (sectors, total) = layout.sectors(&pie.items, motion.count.counts(), |i| {
            motion.hover.shrink(i, hover_frame)
        });
        for &sector in &sectors {
            let color = page.theme.color(pie.items.get(sector.index)?.look.ink, "accent");
            let dark = super::theme::shaded(color, SHADE_BRIGHTNESS);
            ring(PieRing {
                sector,
                stops: SHADE_STOPS.map(|(at, amount)| (at, if amount > 0. { dark } else { color })),
                stroke: page.theme.color(paint.border_ink, "background"),
                width: pie.width,
            });
        }
        let particles = sectors
            .iter()
            .filter_map(|&sector| {
                let &(_, art) = motion.arts.iter().find(|&&(idx, _)| idx == sector.index)?;
                Some(PieParticle { sector, art })
            })
            .collect();
        let percentages = sectors
            .into_iter()
            .filter_map(|sector| {
                let number = PieLayout::percentage(sector.count, total)?;
                let (size, center) = PieLayout::label(sector.middle(), sector.radius);
                Some((
                    format!("{number}%"),
                    size,
                    [origin.x + center.x, origin.y + center.y],
                ))
            })
            .collect();
        let bubbles = [motion.leaving.as_ref(), motion.bubble.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|bubble| {
                let opacity = bubble.opacity(motion.time);
                (opacity > 0.).then_some(PieBubble {
                    text: &bubble.badge.text,
                    spans: &bubble.badge.spans,
                    origin: bubble.origin,
                    opacity,
                })
            })
            .collect();
        let bubble_backdrop = BackdropFilter::window_card(&page.theme);
        let bubble_plate = bubble_backdrop.plate().unwrap_or_else(|| page.theme.token("card"));
        Some(PieLabels {
            total,
            badge: motion.bubble.as_ref().map(|b| (b.badge.text.as_str(), b.opacity(motion.time))),
            leaving: motion.leaving.is_some(),
            fitted: &motion.fitted,
            layout,
            percentages,
            text: &pie.text,
            rolls: page.counters.rolls(self.element),
            foreground: page.theme.color(paint.foreground, "text"),
            tint: page.theme.color(paint.tint, "white"),
            hovered: motion.hovered.as_deref(),
            bubbles,
            bubble_backdrop,
            bubble_plate,
            particles,
            drifted: motion.drifted,
        })
    }
}

fn read_badge(values: Values<'_>, value: Value, theme: &mut Theme) -> Result<Option<Arc<Badge>>> {
    let mut badge = Badge::default();
    match value {
        Value::String(_) => badge.text = values.text(value)?,
        Value::List(range) => {
            for &entry in values.list(range)?.iter().take(512) {
                let piece = crate::layout::page::span_text(values, entry)?;
                if piece.is_empty() {
                    continue;
                }
                let start = badge.text.len();
                if start + piece.len() > crate::values::STRING_BYTES {
                    return Err(crate::values::Error::Limit("span text"));
                }
                badge.text.push_str(&piece);
                let fields = Fields { values, record: entry };
                let find = |name| fields.find(name).map(|v| v.unwrap_or(Value::Null));
                let flag = |name, bit| -> Result<u32> {
                    Ok(if values.truth(find(name)?)? { bit } else { 0 })
                };
                let weight = find("weight")?;
                badge.spans.push(BadgeSpan {
                    bytes: TableRange { start: start as u32, count: piece.len() as u32 },
                    weight: (weight != Value::Null).then(|| values.text(weight)).transpose()?,
                    size: values.double(find("size")?).filter(|n| n.is_finite()).map(|n| n.clamp(1., 200.)),
                    ink: fields.ink(find("color")?, theme)?,
                    flags: flag("italic", 1)? | flag("underline", 2)? | flag("strike", 4)?,
                    kern: values.double(find("kern")?).filter(|n| n.is_finite())
                        .unwrap_or_default().clamp(-100., 100.) as f32,
                });
            }
        }
        _ => return Ok(None),
    }
    Ok((!badge.text.is_empty()).then(|| Arc::new(badge)))
}

impl Pie {
    pub(super) fn read(
        values: Values<'_>,
        props: &[EvaluatedProperty],
        theme: &mut Theme,
    ) -> Result<Self> {
        let prop = |key| {
            props
                .iter()
                .rev()
                .find(|p| p.action.is_none() && p.key == key)
                .map_or(Value::Null, |p| p.value)
        };
        let mut items = Vec::new();
        if let Value::List(range) = prop(65) {
            for (index, &record) in values.list(range)?.iter().enumerate() {
                if !matches!(record, Value::Record(_)) {
                    continue;
                }
                let fields = Fields { values, record };
                let count = fields
                    .find("count")?
                    .and_then(|v| values.double(v))
                    .filter(|v| v.is_finite())
                    .unwrap_or_default()
                    .clamp(0., 9.2e18) as i64;
                let ink = fields.ink(fields.find("color")?.unwrap_or(Value::Null), theme)?;
                let badge_value = fields.find("badge")?.unwrap_or(Value::Null);
                let particle_value = fields.find("particle")?.unwrap_or(Value::Null);
                let marks = [badge_value, particle_value];
                let badge = read_badge(values, badge_value, theme)?;
                let particle = match particle_value {
                    Value::String(_) => {
                        let name = values.text(particle_value)?;
                        (!name.is_empty()).then_some(name)
                    }
                    _ => None,
                };
                let look = Look {
                    ink,
                    marks: crate::identity::encoded(values, &marks)?,
                    badge,
                    particle,
                };
                let id = fields
                    .find("id")?
                    .map_or_else(|| Ok(index.to_string()), |v| values.text(v))?;
                items.push(PieItem { id, count, look });
            }
        }
        let width = values
            .double(prop(119))
            .filter(|v| v.is_finite())
            .unwrap_or(1.);
        let text = match prop(0) {
            Value::Null => String::new(),
            value => values.text(value)?,
        };
        Ok(Self { items, width, text })
    }

    pub(super) fn layout(&self, frame: Frame) -> PieLayout {
        PieLayout {
            size: Size {
                width: frame.width,
                height: frame.height,
            },
            stroke_width: self.width,
        }
    }

    pub(super) fn draw(
        &self,
        sectors: Vec<Sector>,
        frame: Frame,
        paint: &Paint,
        theme: &Theme,
        pen: &mut Pen<'_>,
    ) -> Vec<(usize, u32)> {
        let mut arts = Vec::new();
        if frame.width <= 1. || frame.height <= 1. {
            return arts;
        }
        let layout = self.layout(frame);
        let rect = layout.chart_frame();
        let origin = Frame {
            x: frame.x + rect.x,
            y: frame.y + rect.y,
            width: rect.width,
            height: rect.height,
        };
        let stroke = theme.color(paint.border_ink, "background");
        for sector in sectors {
            let Some(item) = self.items.get(sector.index) else {
                continue;
            };
            if let Some(name) = item.look.particle.as_deref() {
                let art = pen
                    .into
                    .arts
                    .iter()
                    .position(|known| known.as_ref() == name)
                    .unwrap_or_else(|| {
                        pen.into.arts.push(Arc::from(name));
                        pen.into.arts.len() - 1
                    }) as u32;
                arts.push((sector.index, art));
            }
            let color = theme.color(item.look.ink, "accent");
            let slice = Slice {
                sector,
                inner: layout.inner_radius(),
                frame: origin,
            };
            if color[3] * paint.opacity < 1. {
                slice.ring(sector.radius, color, pen);
            } else {
                let dark = super::theme::shaded(color, SHADE_BRIGHTNESS);
                for (radius, amount) in bands(sector.radius) {
                    slice.ring(
                        radius,
                        std::array::from_fn(|i| color[i] + (dark[i] - color[i]) * amount),
                        pen,
                    );
                }
            }
            if self.width > 0. {
                slice.outline(self.width / 2., stroke, pen);
            }
        }
        pen.put(Step::Control {
            kind: Kind::PieChart,
            frame,
        });
        arts
    }
}

fn bands(outer: f64) -> Vec<(f64, f64)> {
    let mut edges = Vec::with_capacity(11);
    for pair in SHADE_STOPS.windows(2) {
        let [from, to] = pair else { continue };
        if from.1 == to.1 {
            continue;
        }
        for i in 0..=4 {
            let radius = 100. * (from.0 + (to.0 - from.0) * f64::from(i) / 4.);
            if radius < outer {
                edges.push(radius);
            }
        }
    }
    edges.push(outer);
    let mut previous = None;
    let mut result = Vec::with_capacity(edges.len());
    for radius in edges {
        let middle = previous.map_or(radius, |last: f64| (last + radius) / 2.);
        result.push((radius, shade_amount(middle / 100.)));
        previous = Some(radius);
    }
    result.reverse();
    result
}

struct Slice {
    sector: Sector,
    inner: f64,
    frame: Frame,
}

impl Slice {
    fn path(&self, draw: impl FnOnce(&mut Tracer<'_>), fill: Option<Rgba>, stroke: Option<Stroke>, pen: &mut Pen<'_>) {
        let path = pen.trace(draw);
        pen.put(Step::Path {
            path,
            frame: self.frame,
            fits: false,
            fill,
            even_odd: false,
            stroke,
        });
    }

    fn ring(&self, radius: f64, color: Rgba, pen: &mut Pen<'_>) {
        if radius <= self.inner {
            return;
        }
        let Sector { start, end, .. } = self.sector;
        let draw = |tracer: &mut Tracer<'_>| {
            tracer.start([100. + start.cos() * radius, 100. + start.sin() * radius]);
            sweep([100.; 2], radius, start, end, tracer);
            tracer.line([100. + end.cos() * self.inner, 100. + end.sin() * self.inner]);
            sweep([100.; 2], self.inner, end, start, tracer);
            tracer.close();
        };
        self.path(draw, Some(color), None, pen);
    }

    fn outline(&self, width: f64, color: Rgba, pen: &mut Pen<'_>) {
        let Sector {
            start, end, radius, ..
        } = self.sector;
        let stroke = |join| {
            Some(Stroke {
                width,
                color,
                dash: Default::default(),
                phase: 0.,
                trim: None,
                cap: Cap::Butt,
                join,
            })
        };
        for (angle, side) in [(start, 1.), (end, -1.)] {
            let dx = -angle.sin() * side * width / 2.;
            let dy = angle.cos() * side * width / 2.;
            let at = |far: f64| [100. + angle.cos() * far + dx, 100. + angle.sin() * far + dy];
            let draw = |tracer: &mut Tracer<'_>| {
                tracer.start(at(self.inner));
                tracer.line(at(radius));
            };
            self.path(draw, None, stroke(Join::Miter), pen);
        }
        let outer = radius - width / 2.;
        let draw = |tracer: &mut Tracer<'_>| {
            tracer.start([100. + start.cos() * outer, 100. + start.sin() * outer]);
            sweep([100.; 2], outer, start, end, tracer);
        };
        self.path(draw, None, stroke(Join::Round), pen);
    }
}

#[cfg(test)]
const INKS: [Rgba; 3] = [[0.; 4]; 3];

#[cfg(test)]
fn sample_pie(items: &[(&str, i64, Option<&str>, Option<&str>)], text: &str) -> Arc<Pie> {
    Arc::new(Pie {
        items: items
            .iter()
            .map(|&(id, count, badge, particle)| PieItem {
                id: id.into(),
                count,
                look: Look {
                    ink: Ink::NONE,
                    marks: Vec::new(),
                    badge: badge.map(|text| Arc::new(Badge { text: text.into(), ..Badge::default() })),
                    particle: particle.map(str::to_owned),
                },
            })
            .collect(),
        width: 1.,
        text: text.into(),
    })
}

#[test]
fn animated_pie_begins_at_the_mean_and_settles_at_the_live_counts() {
    let pie = sample_pie(&[("0", 900, None, None), ("1", 100, None, None)], "");
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 300.,
        height: 200.,
    };
    let mut motion = Motion::default();
    let (sectors, running) = motion.sample(&pie, INKS, frame, None, Some(1.), true);
    assert!(running);
    let counts = |v: &[Sector]| v.iter().map(|s| s.count).collect::<Vec<_>>();
    assert_eq!(counts(&sectors), [501, 499]);
    assert_eq!(motion.sample(&pie, INKS, frame, None, Some(1.), true).0, sectors);
    let (latest, running) = motion.sample(&pie, INKS, frame, None, Some(120.), true);
    assert!(!running);
    assert_eq!(counts(&latest), [900, 100]);
    assert_eq!(Motion::default().sample(&pie, INKS, frame, None, None, true).0, latest);
}

#[test]
fn a_new_total_or_colour_steps_a_running_count_once_more() {
    let pie = |text: &str| sample_pie(&[("0", 900, None, None), ("1", 100, None, None)], text);
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 300.,
        height: 200.,
    };
    let mut motion = Motion::default();
    let mut first = |text, inks| motion.sample(&pie(text), inks, frame, None, Some(1.), true).0[0].count;
    let started = first("1 GB", INKS);
    assert_eq!(first("1 GB", INKS), started);
    let retitled = first("2 GB", INKS);
    assert!(retitled > started);
    assert!(first("2 GB", [[1.; 4]; 3]) > retitled);
}

#[test]
fn a_new_badge_restarts_the_count_of_its_sector() {
    let pie = |mark: u8| {
        Arc::new(Pie {
            items: [(900, 0), (100, mark)]
                .into_iter()
                .enumerate()
                .map(|(index, (count, mark))| PieItem {
                    id: index.to_string(),
                    count,
                    look: Look {
                        ink: Ink::NONE,
                        marks: vec![mark],
                        badge: None,
                        particle: None,
                    },
                })
                .collect(),
            width: 1.,
            text: String::new(),
        })
    };
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 300.,
        height: 200.,
    };
    let later = |mark| {
        let mut motion = Motion::default();
        motion.sample(&pie(0), INKS, frame, None, Some(1.), true);
        motion.sample(&pie(mark), INKS, frame, None, Some(1.5), true).0[0].count
    };
    assert!(later(1) < later(0));
}

#[test]
fn hover_shrinks_other_sectors_shows_and_fades_badge_and_click_hides_until_move() {
    let pie = sample_pie(
        &[
            ("a", 50, Some("Photos"), None),
            ("b", 30, None, None),
            ("c", 20, None, None),
        ],
        "1.2 GB",
    );
    let frame = Frame { x: 0., y: 0., width: 300., height: 200. };
    let mut motion = Motion::default();
    let settle = |motion: &mut Motion, pointer: Option<[f64; 2]>, from: f64, to: f64| {
        let steps = ((to - from) * 60.).round() as i32;
        let mut last = Vec::new();
        for step in 1..=steps {
            last = motion.sample(&pie, INKS, frame, pointer, Some(from + f64::from(step) / 60.), true).0;
        }
        last
    };
    let sectors = settle(&mut motion, None, 0., 4.);
    let point_of = |sector: Sector| {
        let angle = sector.middle();
        [150. + angle.cos() * 65., 100. + angle.sin() * 65.]
    };
    let p0 = point_of(sectors[0]);
    let hovered = settle(&mut motion, Some(p0), 4., 5.);
    assert_eq!(motion.hovered.as_deref(), Some("a"));
    assert_eq!(hovered.iter().map(|s| s.radius).collect::<Vec<_>>(), [91., 86., 86.]);
    assert_eq!(motion.bubble.as_ref().map(|b| (b.badge.text.as_str(), b.opacity(5.))), Some(("Photos", 1.)));

    assert_eq!(motion.click(&pie, frame, p0, 5.).as_deref(), Some("a"));
    let (_, running) = motion.sample(&pie, INKS, frame, Some(p0), Some(5.05), true);
    assert!(running);
    assert!(motion.bubble.is_none());
    assert!(motion.leaving.is_some());
    let settled = settle(&mut motion, Some(p0), 5.05, 6.);
    assert_eq!(motion.hovered.as_deref(), Some("a"));
    assert_eq!(settled.iter().map(|s| s.radius).collect::<Vec<_>>(), [91., 86., 86.]);
    assert!(motion.leaving.is_none());

    let p1 = point_of(sectors[1]);
    let moved = settle(&mut motion, Some(p1), 6., 7.);
    assert_eq!(motion.hovered.as_deref(), Some("b"));
    assert_eq!(moved.iter().map(|s| s.radius).collect::<Vec<_>>(), [86., 91., 86.]);
    assert!(motion.bubble.is_none());

    let hole = settle(&mut motion, Some([150., 100.]), 7., 8.);
    assert!(motion.hovered.is_none());
    assert_eq!(hole.iter().map(|s| s.radius).collect::<Vec<_>>(), [91., 91., 91.]);
}

#[test]
fn particle_drift_pauses_in_inactive_window_and_places_inside_sector() {
    let pie = sample_pie(&[("a", 3, None, Some("star")), ("b", 1, None, None)], "4");
    let frame = Frame { x: 0., y: 0., width: 300., height: 200. };
    let mut motion = Motion::default();
    let mut sectors = Vec::new();
    for step in 1..=240 {
        sectors = motion.sample(&pie, INKS, frame, None, Some(f64::from(step) / 60.), true).0;
    }
    let (_, active_running) = motion.sample(&pie, INKS, frame, None, Some(4.5), true);
    assert!(active_running);
    let before = motion.drifted;
    let (_, inactive_running) = motion.sample(&pie, INKS, frame, None, Some(5.0), false);
    assert!(!inactive_running);
    assert_eq!(motion.drifted, before);
    let (_, resumed_running) = motion.sample(&pie, INKS, frame, None, Some(65.0), true);
    assert!(resumed_running);
    assert!((motion.drifted - before).abs() < 1e-9);
    let places = pie_particle_places(sectors[0], [40., 40.], motion.drifted);
    assert!(!places.is_empty());
    for place in &places {
        let dx = place.position[0] - 100.;
        let dy = place.position[1] - 100.;
        let distance = dx.hypot(dy);
        let reach = place.size[0].max(place.size[1]) / 2.;
        assert!(distance + reach <= sectors[0].radius + 1e-6);
    }
}
