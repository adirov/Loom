use super::{
    Cap, Command, Ink, Join, Paint, Rgba, Step, Stroke, Theme, effects::Fields, infinite::sweep,
    outline::Tracer, scene::Pen,
};
use crate::{
    layout::{page::PageLayout, tree::Kind},
    model::{Frame, Value},
    session::EvaluatedProperty,
    values::{Result, Values},
};
use loom_charts::{
    CountUp, PieItem, PieLayout, SHADE_BRIGHTNESS, SHADE_STOPS, Sector, Size, shade_amount,
};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
struct Look {
    ink: Ink,
    marks: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Pie {
    items: Vec<PieItem<Look>>,
    width: f64,
    text: String,
}

pub struct PieLabels<'a> {
    pub layout: PieLayout,
    pub percentages: Vec<(String, f64, [f64; 2])>,
    pub text: &'a str,
    pub foreground: Rgba,
    pub tint: Rgba,
}

pub(super) fn inks(paint: &Paint, theme: &Theme) -> [Rgba; 3] {
    [
        theme.color(paint.border_ink, "background"),
        theme.color(paint.foreground, "text"),
        theme.color(paint.tint, "white"),
    ]
}

#[derive(Default)]
pub(super) struct Motion {
    previous: Option<(Arc<Pie>, [Rgba; 3])>,
    count: CountUp,
    pub drawn: bool,
}

impl Motion {
    pub(super) fn sample(
        &mut self,
        pie: &Arc<Pie>,
        inks: [Rgba; 3],
        frame: Frame,
        now: Option<f64>,
    ) -> (Vec<Sector>, bool) {
        self.drawn = true;
        let changed = self
            .previous
            .as_ref()
            .is_none_or(|(old, was)| *was != inks || (!Arc::ptr_eq(old, pie) && old != pie));
        let previous = self
            .previous
            .as_ref()
            .map_or(&[][..], |(old, _)| old.items.as_slice());
        let time = now.unwrap_or_default();
        if now.is_none()
            || (changed && self.count.begin(&pie.items, previous, time).is_err())
            || self.count.advance(&pie.items, time).is_err()
        {
            self.count.cancel();
        }
        self.previous = Some((Arc::clone(pie), inks));
        let sectors = pie
            .layout(frame)
            .sectors(&pie.items, self.count.counts(), |_| 0.)
            .0;
        (sectors, self.count.is_running())
    }
}

impl Command {
    pub fn pie_labels<'a>(
        &self,
        page: &'a PageLayout,
        scene: &super::Scene,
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
        let motion = scene.pies.get(&page.identity(self.element))?;
        let (sectors, total) = layout.sectors(&pie.items, motion.count.counts(), |_| 0.);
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
        Some(PieLabels {
            layout,
            percentages,
            text: &pie.text,
            foreground: page.theme.color(paint.foreground, "text"),
            tint: page.theme.color(paint.tint, "white"),
        })
    }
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
                let marks = [fields.find("badge")?, fields.find("particle")?]
                    .map(|mark| mark.unwrap_or(Value::Null));
                let look = Look {
                    ink,
                    marks: crate::identity::encoded(values, &marks)?,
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

    fn layout(&self, frame: Frame) -> PieLayout {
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
    ) {
        if frame.width <= 1. || frame.height <= 1. {
            return;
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

#[test]
fn animated_pie_begins_at_the_mean_and_settles_at_the_live_counts() {
    let pie = Arc::new(Pie {
        items: [900, 100]
            .into_iter()
            .enumerate()
            .map(|(index, count)| PieItem {
                id: index.to_string(),
                count,
                look: Look {
                    ink: Ink::NONE,
                    marks: Vec::new(),
                },
            })
            .collect(),
        width: 1.,
        text: String::new(),
    });
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 300.,
        height: 200.,
    };
    let mut motion = Motion::default();
    let (sectors, running) = motion.sample(&pie, INKS, frame, Some(1.));
    assert!(running);
    let counts = |v: &[Sector]| v.iter().map(|s| s.count).collect::<Vec<_>>();
    assert_eq!(counts(&sectors), [501, 499]);
    assert_eq!(motion.sample(&pie, INKS, frame, Some(1.)).0, sectors);
    let (latest, running) = motion.sample(&pie, INKS, frame, Some(120.));
    assert!(!running);
    assert_eq!(counts(&latest), [900, 100]);
    assert_eq!(Motion::default().sample(&pie, INKS, frame, None).0, latest);
}

#[cfg(test)]
const INKS: [Rgba; 3] = [[0.; 4]; 3];

#[test]
fn a_new_total_or_colour_steps_a_running_count_once_more() {
    let pie = |text: &str| {
        Arc::new(Pie {
            items: [900, 100]
                .into_iter()
                .enumerate()
                .map(|(index, count)| PieItem {
                    id: index.to_string(),
                    count,
                    look: Look {
                        ink: Ink::NONE,
                        marks: Vec::new(),
                    },
                })
                .collect(),
            width: 1.,
            text: text.into(),
        })
    };
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 300.,
        height: 200.,
    };
    let mut motion = Motion::default();
    let mut first = |text, inks| motion.sample(&pie(text), inks, frame, Some(1.)).0[0].count;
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
        motion.sample(&pie(0), INKS, frame, Some(1.));
        motion.sample(&pie(mark), INKS, frame, Some(1.5)).0[0].count
    };
    assert!(later(1) < later(0));
}
