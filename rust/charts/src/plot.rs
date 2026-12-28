use std::mem::{swap, take};
use std::ops::Range;

use crate::data::{ChartData, Series};
use crate::number::{max, positive, prefix_end, to_int};
use crate::sample::{BarSlot, BarSlots, Columns, Stack, check_length, samples};
use crate::scale::visible_window;
use crate::spread::BLOCK;
use crate::types::{ChartKind, Error, Span};

const FAINT: f64 = 0.005;
const OUTLINED_SAMPLES: usize = 128;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<Point> for [f64; 2] {
    fn from(point: Point) -> Self {
        [point.x, point.y]
    }
}

impl From<Rect> for [f64; 4] {
    fn from(rect: Rect) -> Self {
        [rect.x, rect.y, rect.width, rect.height]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextShape {
    pub series: usize,
    pub count: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct PlotInput<'a> {
    pub data: &'a ChartData,
    pub kind: ChartKind,
    pub size: Size,
    pub scale: f64,
    pub range: Span,
    pub left: Span,
    pub right: Option<Span>,
    pub weights: &'a [f64],
    pub hovered: Option<usize>,
    pub preview: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeriesPath<'a> {
    pub series: usize,
    pub shape: Shape<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape<'a> {
    Line { points: &'a [Point], stroke: bool, underlay: Option<[Point; 2]> },
    Band { points: &'a [Point] },
    Bars { rects: &'a [Rect], highlight: Option<Rect> },
}

struct BarKey {
    revision: u64,
    columns: usize,
    range: Span,
    weights: Vec<f64>,
}

struct Plan {
    revision: u64,
    kind: ChartKind,
    step: f64,
    window: Range<usize>,
    columns: usize,
    sampling: Option<Columns>,
    maps: [Map; 2],
    stroke: bool,
    shown: Option<Range<usize>>,
    slots: Range<usize>,
    hovered: Option<usize>,
    order: usize,
    is_tall: bool,
}

#[derive(Default)]
pub struct PlotLayout {
    plan: Option<Plan>,
    next: Option<NextShape>,
    runs: Vec<usize>,
    own_runs: Vec<usize>,
    samples: Vec<usize>,
    points: Vec<Point>,
    stack: Stack,
    columns: Vec<f64>,
    lines: [Vec<f64>; 2],
    bars: BarSlots,
    bar_key: Option<BarKey>,
    spans: Vec<BarSpan>,
    values: Vec<f64>,
    tops: Vec<(f64, f64)>,
    rects: Vec<Rect>,
}

#[derive(Clone, Copy)]
struct BarSpan {
    left: f64,
    width: f64,
    stride: f64,
}

#[derive(Clone, Copy)]
struct Map {
    height: f64,
    bottom: f64,
    y_scale: f64,
    left: f64,
    x_scale: f64,
}

impl Map {
    fn x(&self, x: f64) -> f64 {
        (x - self.left) * self.x_scale
    }

    fn y(&self, y: f64) -> f64 {
        self.height - (y - self.bottom) * self.y_scale
    }
}

impl PlotLayout {
    pub fn paths(&mut self, input: &PlotInput, mut visit: impl FnMut(SeriesPath)) -> Result<(), Error> {
        self.begin(input, false)?;
        let (mut points, mut rects) = (take(&mut self.points), take(&mut self.rects));
        while let Some(NextShape { series, count }) = self.next {
            if input.kind.is_bar() {
                rects.resize(count, Rect::default());
                let highlight = self.place_rects(input.data, input.weights, &mut rects);
                visit(SeriesPath {
                    series,
                    shape: Shape::Bars { rects: &rects, highlight: highlight.map(|place| rects[place]) },
                });
                continue;
            }
            points.resize(count, Point::default());
            self.write_points(input.data, input.weights, &mut points);
            let shape = match (input.kind, &points[..]) {
                (ChartKind::Line | ChartKind::Area | ChartKind::Step, [first, .., last]) => {
                    let floor = |x: f64| Point { x, y: input.size.height };
                    let filled = input.kind == ChartKind::Area && !input.preview;
                    let underlay = filled.then(|| [floor(last.x), floor(first.x)]);
                    Shape::Line { points: &points, stroke: self.stroke(), underlay }
                }
                _ => Shape::Band { points: &points },
            };
            visit(SeriesPath { series, shape });
        }
        (self.points, self.rects) = (points, rects);
        Ok(())
    }

    pub fn next_shape(&self) -> Option<NextShape> {
        self.next
    }

    pub fn stroke(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| plan.stroke)
    }

    pub fn begin(&mut self, input: &PlotInput, only_hovered: bool) -> Result<(), Error> {
        (self.plan, self.next) = (None, None);
        let (data, size) = (input.data, input.size);
        let leading = data.leading_interval(input.kind);
        let start = data.x_min() - leading;
        let span = max(1e-9, data.x_max() - start);
        let lower = start + input.range.lower * span;
        let upper = start + input.range.upper * span;
        let x_scale = size.width / max(1e-9, upper - lower);
        let window = visible_window(data.x(), input.range, 1, leading);
        let columns = to_int((size.width * input.scale).ceil())?.max(1) as usize;
        let map = |range: Span| Map {
            height: size.height,
            bottom: range.lower,
            y_scale: size.height / max(1e-9, range.upper - range.lower),
            left: lower,
            x_scale,
        };
        let mut plan = Plan {
            revision: data.revision(),
            kind: input.kind,
            step: data.step_interval(),
            window: window.clone(),
            columns,
            sampling: None,
            maps: [map(input.left), map(input.right.unwrap_or(input.left))],
            stroke: false,
            shown: None,
            slots: 0..0,
            hovered: None,
            order: 0,
            is_tall: false,
        };
        if !input.kind.is_bar() {
            self.bar_key = None;
        }
        match input.kind {
            ChartKind::Pie => return Ok(()),
            ChartKind::Line | ChartKind::Area | ChartKind::Step => {
                check_weights(input)?;
                plan.sampling = Columns::new(lower, upper, columns).filter(|_| window.len() > columns);
                plan.stroke = input.preview || window.len() > columns.min(OUTLINED_SAMPLES);
                if let Some(sampling) = plan.sampling {
                    sampling.runs(data, window, &mut self.runs);
                }
            }
            ChartKind::StackedArea | ChartKind::Percent => {
                let normalized = input.kind == ChartKind::Percent;
                self.stack.begin(data, input.weights, window, columns, normalized)?;
                if self.stack.indices.len() < 2 {
                    return Ok(());
                }
                check_weights(input)?;
                let map = map(if normalized { Span::new(0.0, 100.0) } else { input.left });
                plan.maps = [map; 2];
                self.columns.clear();
                self.columns.extend(self.stack.indices.iter().map(|index| map.x(data.x()[*index])));
                self.lines[1].clear();
                self.lines[1].resize(self.columns.len(), map.y(0.0));
            }
            ChartKind::Bars | ChartKind::StackedBars => self.place_bars(input, only_hovered, &mut plan)?,
        }
        self.plan = Some(plan);
        self.advance(data, input.weights, 0);
        Ok(())
    }

    fn place_bars(&mut self, input: &PlotInput, only_hovered: bool, plan: &mut Plan) -> Result<(), Error> {
        let data = input.data;
        let is_known = self.bar_key.as_ref().is_some_and(|key| {
            key.revision == plan.revision
                && key.columns == plan.columns
                && key.range == input.range
                && key.weights == input.weights
        });
        if !is_known {
            self.bar_key = None;
            self.bars.fill(data, input.weights, plan.window.clone(), plan.columns, plan.step)?;
            check_weights(input)?;
            if let Some(last) = self.bars.slots.last() {
                check_length(data, input.weights, FAINT, last.index + 1)?;
            }
            self.bar_key = Some(BarKey {
                revision: plan.revision,
                columns: plan.columns,
                range: input.range,
                weights: input.weights.to_vec(),
            });
        }
        let slots = &self.bars.slots;
        let hovered = input
            .hovered
            .filter(|index| *index < data.len())
            .and_then(|index| slot_holding(data.x()[index], index, slots));
        (plan.slots, plan.hovered) = match hovered {
            Some(place) if only_hovered => (place..place + 1, None),
            None if only_hovered => (0..0, None),
            _ => (0..slots.len(), hovered),
        };
        let map = plan.maps[0];
        let stacked = input.kind == ChartKind::StackedBars;
        let extra = if input.preview { 0.3 } else { 0.35 };
        let count = input.weights[..data.series().len()].iter().filter(|weight| **weight > FAINT).count() as f64;
        self.spans.clear();
        self.spans.extend(slots[plan.slots.clone()].iter().map(|slot| {
            let left = map.x(slot.x - slot.width);
            let width = max(1.0, map.x(slot.x) - left);
            if stacked {
                return BarSpan { left, width: width + extra, stride: 0.0 };
            }
            let gap = if width > 4.0 { 1.0 } else { 0.0 };
            let bar = max(1.0, (width - gap * (count + 1.0)) / max(1.0, count));
            BarSpan { left: left + gap, width: bar, stride: bar + gap }
        }));
        self.tops.clear();
        self.tops.resize(if stacked { plan.slots.len() } else { 0 }, (0.0, map.y(0.0)));
        Ok(())
    }

    fn advance(&mut self, data: &ChartData, weights: &[f64], from: usize) {
        self.next = None;
        let Some(plan) = &mut self.plan else { return };
        for (index, series) in data.series().iter().enumerate().skip(from) {
            let (weight, values) = (weights[index], series.values());
            let is_shown = weight > FAINT;
            let count = match plan.kind {
                ChartKind::StackedArea | ChartKind::Percent => {
                    let [base, line] = &mut self.lines;
                    swap(base, line);
                    self.stack.add(series, weight);
                    line.clear();
                    line.extend(self.stack.heights.iter().map(|height| plan.maps[0].y(*height)));
                    line.len() * 2
                }
                _ if !is_shown => continue,
                ChartKind::Bars | ChartKind::StackedBars => {
                    let slots = &self.bars.slots[plan.slots.clone()];
                    self.values.clear();
                    plan.is_tall = is_tall(series, slots);
                    match slots {
                        _ if plan.is_tall => {}
                        [first, .., last] if last.index - first.index == slots.len() - 1 => {
                            let shown = &values[first.index..=last.index];
                            self.values.extend(shown.iter().map(|value| positive(*value) * weight));
                        }
                        _ => self.values.extend(slots.iter().map(|slot| positive(values[slot.index]) * weight)),
                    }
                    if plan.is_tall { slots.len() } else { self.values.iter().filter(|value| **value > 0.0).count() }
                }
                _ => {
                    let end = plan.window.end.min(values.len());
                    let shown = plan.window.start.min(end)..end;
                    let runs = match plan.sampling {
                        Some(sampling) if end < plan.window.end && shown.len() > plan.columns => {
                            sampling.runs(data, shown.clone(), &mut self.own_runs);
                            Some(&self.own_runs)
                        }
                        Some(_) if end == plan.window.end => Some(&self.runs),
                        _ => None,
                    };
                    let is_step = plan.kind == ChartKind::Step;
                    let samples = runs.map(|runs| samples(series, runs, is_step, &mut self.samples));
                    let count = samples.map_or(shown.len(), <[usize]>::len) * if is_step { 2 } else { 1 };
                    plan.shown = runs.is_none().then_some(shown);
                    if count < 2 {
                        continue;
                    }
                    count
                }
            };
            if is_shown {
                self.next = Some(NextShape { series: index, count });
                return;
            }
        }
    }

    fn pending(&self, data: &ChartData, weights: &[f64], bars: bool, length: usize) -> Option<(&Plan, usize)> {
        let (plan, next) = (self.plan.as_ref()?, self.next?);
        let is_same = plan.revision == data.revision() && weights.len() >= data.series().len();
        let fits = is_same && plan.kind.is_bar() == bars && next.count == length;
        fits.then_some((plan, next.series))
    }

    pub fn write_points<P: From<Point>>(&mut self, data: &ChartData, weights: &[f64], points: &mut [P]) -> bool {
        let Some((plan, index)) = self.pending(data, weights, false, points.len()) else { return false };
        if matches!(plan.kind, ChartKind::StackedArea | ChartKind::Percent) {
            let (top, bottom) = points.split_at_mut(self.columns.len());
            let [base, line] = &self.lines;
            for ((point, x), y) in top.iter_mut().zip(&self.columns).zip(line) {
                *point = Point { x: *x, y: *y }.into();
            }
            for ((point, x), y) in bottom.iter_mut().rev().zip(&self.columns).zip(base) {
                *point = Point { x: *x, y: *y }.into();
            }
        } else {
            let (x, y) = (data.x(), data.series()[index].values());
            let map = plan.maps[usize::from(index == 1)];
            let step = (plan.kind == ChartKind::Step).then_some(plan.step);
            match &plan.shown {
                Some(shown) => {
                    let spots = x[shown.clone()].iter().zip(&y[shown.clone()]);
                    draw_line(points, map, step, spots.map(|(x, y)| (*x, *y)));
                }
                None => draw_line(points, map, step, self.samples.iter().map(|index| (x[*index], y[*index]))),
            }
        }
        self.advance(data, weights, index + 1);
        true
    }

    pub fn write_rects<R: From<Rect>>(&mut self, data: &ChartData, weights: &[f64], rects: &mut [R]) -> bool {
        let is_next = self.pending(data, weights, true, rects.len()).is_some();
        if is_next {
            self.place_rects(data, weights, rects);
        }
        is_next
    }

    fn place_rects<R: From<Rect>>(&mut self, data: &ChartData, weights: &[f64], rects: &mut [R]) -> Option<usize> {
        let (plan, next) = (self.plan.as_mut()?, self.next?);
        let (weight, values) = (weights[next.series], data.series()[next.series].values());
        let slots = &self.bars.slots[plan.slots.clone()];
        let tops = (plan.kind == ChartKind::StackedBars).then_some(&mut self.tops[..]);
        let shift = plan.order as f64;
        let highlight = if plan.is_tall {
            let values = slots.iter().map(|slot| values[slot.index] * weight);
            draw_bars(rects, values, &self.spans, tops, plan.maps[0], shift);
            plan.hovered
        } else {
            draw_bars(rects, self.values.iter().copied(), &self.spans, tops, plan.maps[0], shift);
            let is_shown = |place: &usize| self.values[*place] > 0.0;
            plan.hovered.filter(is_shown).map(|place| (0..place).filter(is_shown).count())
        };
        plan.order += 1;
        self.advance(data, weights, next.series + 1);
        highlight
    }
}

fn is_tall(series: &Series, slots: &[BarSlot]) -> bool {
    let [first, .., last] = slots else { return false };
    (first.index / BLOCK..=last.index / BLOCK).all(|index| {
        let block = series.block(index);
        !block.has_gaps && block.spread.low > 1e-300
    })
}

type Stacked<'a> = ((f64, &'a BarSpan), &'a mut (f64, f64));

fn draw_bars<R: From<Rect>>(
    rects: &mut [R],
    values: impl ExactSizeIterator<Item = f64>,
    spans: &[BarSpan],
    tops: Option<&mut [(f64, f64)]>,
    map: Map,
    shift: f64,
) {
    let is_whole = rects.len() == values.len();
    let bars = values.zip(spans);
    let rect = |span: &BarSpan, x: f64, top: f64, bottom: f64| -> R {
        Rect { x, y: top, width: span.width, height: max(0.5, bottom - top) }.into()
    };
    let grouped = |(spot, (value, span)): (&mut R, (f64, &BarSpan))| {
        *spot = rect(span, span.left + shift * span.stride, map.y(value), map.height);
    };
    let stacked = |(spot, ((value, span), (sum, bottom))): (&mut R, Stacked)| {
        *sum += value;
        let top = map.y(*sum);
        *spot = rect(span, span.left, top, *bottom);
        *bottom = top;
    };
    match tops {
        None if is_whole => rects.iter_mut().zip(bars).for_each(grouped),
        None => rects.iter_mut().zip(bars.filter(|(value, _)| *value > 0.0)).for_each(grouped),
        Some(tops) if is_whole => rects.iter_mut().zip(bars.zip(tops)).for_each(stacked),
        Some(tops) => rects.iter_mut().zip(bars.zip(tops).filter(|((value, _), _)| *value > 0.0)).for_each(stacked),
    }
}

fn draw_line<P: From<Point>>(
    points: &mut [P],
    map: Map,
    step: Option<f64>,
    spots: impl Iterator<Item = (f64, f64)> + Clone,
) {
    let place = |(x, y): (f64, f64)| Point { x: map.x(x), y: map.y(y) };
    let Some(step) = step else {
        for (point, spot) in points.iter_mut().zip(spots) {
            *point = place(spot).into();
        }
        return;
    };
    let mut previous = spots.clone().next().map_or(0.0, |(x, _)| map.x(x - step));
    for (pair, spot) in points.as_chunks_mut::<2>().0.iter_mut().zip(spots) {
        let point = place(spot);
        *pair = [Point { x: previous, y: point.y }.into(), point.into()];
        previous = point.x;
    }
}

fn check_weights(input: &PlotInput) -> Result<(), Error> {
    if input.weights.len() < input.data.series().len() { Err(Error::MissingWeight) } else { Ok(()) }
}

fn slot_holding(x: f64, index: usize, slots: &[BarSlot]) -> Option<usize> {
    let place = prefix_end(0, slots.len(), |place| slots[place].x < x);
    slots.get(place).filter(|slot| slot.index == index || x > slot.x - slot.width).map(|_| place)
}
