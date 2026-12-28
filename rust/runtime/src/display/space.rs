use super::effects::Fields;
use super::scene::{GradientShape, Pen, SceneGradient, Shell, Step};
use super::theme::Rgba;
use crate::model::TableRange;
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

pub(crate) type GradientSpaces = HashMap<Box<str>, GradientSpace>;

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

    pub(super) fn draw(&self, spaces: &GradientSpaces, shell: Shell, pen: &mut Pen<'_>) {
        let Some(space) = spaces.get(&*self.name) else {
            if pen.into.native_loops {
                let gradient = pen.shade(SceneGradient { shape: GradientShape::Linear { angle: 180.0 }, stops: TableRange::default() });
                pen.put(Step::Shade { shell, gradient });
            }
            return;
        };
        let (top, height) = (space.offset + shell.frame.y, shell.frame.height);
        let color = |y: f64| space.color(y).unwrap_or_default();
        if let Some(at) = self.sample_at {
            return pen.put(Step::Fill { shell, color: color(top + at) });
        }
        let last = (self.samples - 1) as f64;
        let stops = pen.stops();
        let start = stops.len() as u32;
        stops.extend((0..self.samples).map(|at| {
            let place = at as f64 / last;
            (place, color(top + height * place))
        }));
        let stops = TableRange { start, count: self.samples as u32 };
        let gradient = pen.shade(SceneGradient { shape: GradientShape::Linear { angle: 180.0 }, stops });
        pen.put(Step::Shade { shell, gradient });
    }
}
