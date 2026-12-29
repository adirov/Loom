use super::effects::Fields;
use super::scene::{GradientShape, Pen, SceneGradient, Shell, Step};
use super::theme::Rgba;
use crate::layout::page::PageLayout;
use crate::model::{Frame, TableRange};
use crate::values::Result;
use std::collections::HashMap;
use std::sync::Arc;

const SAMPLES: f64 = 8.0;
const MOST_SAMPLES: f64 = 64.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Spaced {
    name: Arc<str>,
    samples: usize,
    sample_at: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GradientSpace {
    pub offset: f64,
    pub ramp: Vec<(f64, Rgba)>,
}

type Sample = dyn Fn(&str, &[f64]) -> Option<Vec<Rgba>> + Send + Sync;

pub(crate) enum Source {
    Ramp(GradientSpace),
    Host { offset: f64, generation: i64, version: i64, sample: Arc<Sample> },
}

pub(crate) type GradientSpaces = HashMap<Box<str>, Source>;

#[derive(Default)]
pub(super) struct Sampled {
    laid: Frame,
    version: i64,
    extent: [f64; 2],
    binding: Option<Spaced>,
    generation: i64,
    sampled: [f64; 2],
    colors: Vec<Rgba>,
}

impl PageLayout {
    pub(crate) fn host_gradient_spaces(&mut self, version: i64, spaces: Vec<(&str, f64, i64)>, sample: Arc<Sample>) {
        self.spaces = spaces.into_iter().map(|(name, offset, generation)| {
            (name.into(), Source::Host { offset, generation, version, sample: sample.clone() })
        }).collect();
    }
}

impl GradientSpace {
    fn color(&self, y: f64) -> Option<Rgba> {
        let next = self.ramp.partition_point(|stop| stop.0 <= y);
        let (Some(low), high) = (self.ramp.get(next.saturating_sub(1)), self.ramp.get(next)) else { return None };
        let Some(high) = high.filter(|high| y > low.0 && high.0 > low.0) else { return Some(low.1) };
        let by = (y - low.0) / (high.0 - low.0);
        Some(std::array::from_fn(|at| low.1[at] + (high.1[at] - low.1[at]) * by))
    }
}

impl Spaced {
    pub(super) fn read(fields: &Fields<'_>) -> Result<Option<Self>> {
        let name = fields.input("space")?;
        let Some(name) = name.text().filter(|name| !name.is_empty()) else { return Ok(None) };
        let number = |name| -> Result<_> { Ok(fields.input(name)?.double().filter(|v| v.is_finite())) };
        let samples = number("samples")?.unwrap_or(SAMPLES).clamp(2.0, MOST_SAMPLES) as usize;
        Ok(Some(Self { name: name.into(), samples, sample_at: number("sampleAt")? }))
    }

    pub(super) fn binding(&self) -> (&str, usize, Option<f64>) {
        (&self.name, self.samples, self.sample_at)
    }

    pub(super) fn draw_viewport(&self, page: &PageLayout, frame: Frame, spacing: f64, pen: &mut Pen<'_>) {
        let height = pen.screen()[1];
        let samples = (height / spacing).ceil().clamp(1., 255.) as usize + 1;
        let shell = Shell { frame: Frame { y: 0., height, ..frame }, radii: [0.; 4], smooth: false };
        let gradient = pen.into.gradients.len() as u32;
        Self { samples, ..self.clone() }.draw(page, shell, shell.frame.y, pen);
        if pen.into.gradients.len() > gradient as usize {
            pen.into.viewport_gradients.push((gradient, samples));
        }
    }

    fn points(&self, top: f64, height: f64) -> impl Iterator<Item = f64> {
        let count = if self.sample_at.is_some() { 1 } else { self.samples };
        (0..count).map(move |i| top + self.sample_at.unwrap_or_else(|| height * i as f64 / (self.samples - 1) as f64))
    }

    fn put_colors(&self, stops: &mut Vec<(f64, Rgba)>, mut colors: impl Iterator<Item = Rgba>) -> Option<Rgba> {
        if self.sample_at.is_some() { return colors.next() }
        let last = (self.samples - 1) as f64;
        stops.extend(colors.enumerate().map(|(i, color)| (i as f64 / last, color)));
        None
    }

    pub(super) fn draw(&self, page: &PageLayout, shell: Shell, top: f64, pen: &mut Pen<'_>) {
        let Some(space) = page.spaces.get(&*self.name) else {
            if pen.into.native_loops {
                let gradient = pen.shade(SceneGradient { shape: GradientShape::Linear { angle: 180.0 }, stops: TableRange::default() });
                pen.put(Step::Shade { shell, gradient });
            }
            return;
        };
        let stops = &mut pen.into.stops;
        let start = stops.len() as u32;
        let solid = match space {
            Source::Ramp(ramp) => {
                let points = self.points(ramp.offset + shell.frame.y, shell.frame.height);
                self.put_colors(stops, points.map(|y| ramp.color(y).unwrap_or_default()))
            }
            Source::Host { offset, generation, version, sample } => {
                let e = pen.element;
                let [x, y] = page.element_origin(e);
                let laid = Frame { x, y, ..page.layout.tree.n(e).frame };
                let kept = pen.into.spaced.of(page.view(e));
                if kept.laid != laid || kept.version != *version {
                    kept.laid = laid;
                    kept.version = *version;
                    kept.extent = [top, shell.frame.height];
                }
                let [y, height] = kept.extent;
                let sampled = [offset + y, height];
                if kept.binding.as_ref() != Some(self) || kept.generation != *generation || kept.sampled != sampled {
                    let points: Vec<_> = self.points(sampled[0], height).collect();
                    let Some(colors) = sample(&self.name, &points).filter(|c| c.len() == points.len()) else { return };
                    kept.colors = colors;
                    kept.binding = Some(self.clone());
                    kept.generation = *generation;
                    kept.sampled = sampled;
                }
                self.put_colors(stops, kept.colors.iter().copied())
            }
        };
        if let Some(color) = solid { return pen.put(Step::Fill { shell, color }) }
        let stops = TableRange { start, count: self.samples as u32 };
        let gradient = pen.shade(SceneGradient { shape: GradientShape::Linear { angle: 180.0 }, stops });
        pen.put(Step::Shade { shell, gradient });
    }
}
