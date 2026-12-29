#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, find, keep};
use loom_charts::{
    ChartData, ChartKind, HitTest, Life, PieCount, PieLayout, PieSlice, PlotInput, PlotLayout,
    Point, Samples, Sector, Series, Size, Span, Unit, ValueTick, VerticalScale, XFormat, XTicks,
    cut_pie, decimate_bars, decimate_stacked, hit_angles, hit_test, range_title, resolved_x_format,
    simulate,
    strip::{self, Drag, Hit},
    tracks, vertical_scale, weight_at, x_ticks, y_range,
};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomChartFrame {
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) scale: f64,
    pub(crate) lower: f64,
    pub(crate) upper: f64,
    pub(crate) bottom: f64,
    pub(crate) top: f64,
    pub(crate) right_bottom: f64,
    pub(crate) right_top: f64,
    pub(crate) hovered: usize,
    pub(crate) kind: u32,
    pub(crate) highlights: bool,
    pub(crate) preview: bool,
}

fn kind(number: u32) -> Option<ChartKind> {
    use ChartKind::*;
    let kinds = [
        Line,
        Area,
        StackedArea,
        Bars,
        StackedBars,
        Percent,
        Step,
        Pie,
    ];
    kinds.get(number as usize).copied()
}

fn write(output: &mut [f64], numbers: &[f64]) -> bool {
    let is_whole = output.len() == numbers.len();
    if is_whole {
        output.copy_from_slice(numbers);
    }
    is_whole
}

pub(crate) fn series(values: Option<&[f64]>) -> LoomBridgeAnswer {
    keep(
        |_| values.map_or(0, <[f64]>::len),
        || Some(Samples::new(values?.to_vec())),
    )
}

fn kept_series(id: u64) -> Option<Series> {
    find::<Samples>(id).map(Series::from)
}

pub(crate) fn data(x: Option<&[f64]>, series: Option<&[u64]>) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let (x, ids) = (x?.to_vec(), series?);
            let mut kept = Vec::with_capacity(ids.len());
            for &id in ids {
                kept.push(match id {
                    0 => Series::new("", Vec::new()),
                    id => kept_series(id)?,
                });
            }
            Some(ChartData::new(x, kept))
        },
    )
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomChartRun {
    first: usize,
    end: usize,
}

impl From<std::ops::Range<usize>> for LoomChartRun {
    fn from(run: std::ops::Range<usize>) -> Self {
        Self {
            first: run.start,
            end: run.end,
        }
    }
}

pub(crate) fn runs(
    x: &[f64],
    window: std::ops::Range<usize>,
    lower: f64,
    upper: f64,
    columns: usize,
    output: &mut [LoomChartRun],
) -> usize {
    let mut count = 0;
    loom_charts::column_runs(None, x, window, lower, upper, columns, |run| {
        if let Some(out) = output.get_mut(count) {
            *out = run.into();
        }
        count += 1;
    });
    count
}

pub(crate) fn samples(
    y: &[f64],
    runs: &[LoomChartRun],
    endpoints: bool,
    output: &mut [usize],
) -> usize {
    loom_charts::sample_runs(
        None,
        y,
        runs.iter().map(|run| run.first..run.end),
        endpoints,
        output,
    )
}

pub(crate) fn limits(
    data: u64,
    number: u32,
    first: usize,
    end: usize,
    dual_axis: bool,
    weights: &[f64],
    output: &mut [f64],
) -> bool {
    let range = || {
        let (data, kind) = (find::<ChartData>(data)?, kind(number)?);
        y_range(&data, kind, &[], Some(weights), first..end, dual_axis).ok()
    };
    range().is_some_and(|(left, right)| {
        let right = right.unwrap_or(Span::new(0.0, 0.0));
        write(output, &[left.lower, left.upper, right.lower, right.upper])
    })
}

pub(crate) fn layout() -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(Drawing::default())))
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoomChartPoint {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

pub(crate) const LAST: LoomChartPoint = LoomChartPoint { x: -1.0, y: 0.0 };

fn following(layout: &PlotLayout) -> LoomChartPoint {
    layout.next_shape().map_or(LAST, |next| LoomChartPoint {
        x: next.series as f64,
        y: next.count as f64,
    })
}

fn add(layout: &mut PlotLayout, data: &ChartData, weights: &[f64], output: &mut [f64]) -> bool {
    layout.write_points::<[f64; 2]>(data, weights, output.as_chunks_mut().0)
        || layout.write_rects::<[f64; 4]>(data, weights, output.as_chunks_mut().0)
}

const LARGE: usize = 1 << 12;

#[derive(Default)]
struct Drawing {
    layout: PlotLayout,
    data: Option<Arc<ChartData>>,
}

thread_local! {
    static SHARED: RefCell<Drawing> = RefCell::default();
}

fn draw(layout: u64, work: impl FnOnce(&mut Drawing) -> bool) -> bool {
    if layout != 0 {
        return find::<Mutex<Drawing>>(layout)
            .is_some_and(|kept| work(&mut kept.lock().unwrap_or_else(PoisonError::into_inner)));
    }
    SHARED.with(|shared| {
        shared
            .try_borrow_mut()
            .is_ok_and(|mut shared| work(&mut shared))
    })
}

impl Drawing {
    fn keep(&mut self, data: &Arc<ChartData>, shared: bool) {
        if self.layout.next_shape().is_some() {
            self.data = Some(data.clone());
        } else if shared && data.len() > LARGE {
            *self = Self::default();
        }
    }
}

pub(crate) fn plot(
    layout: u64,
    data: u64,
    frame: LoomChartFrame,
    weights: &[f64],
    output: &mut [f64],
) -> bool {
    let (Some(data), Some(kind)) = (find::<ChartData>(data), kind(frame.kind)) else {
        return false;
    };
    let input = PlotInput {
        data: &data,
        kind,
        size: Size {
            width: frame.width,
            height: frame.height,
        },
        scale: frame.scale,
        range: Span::new(frame.lower, frame.upper),
        left: Span::new(frame.bottom, frame.top),
        right: Some(Span::new(frame.right_bottom, frame.right_top)),
        weights,
        hovered: frame.highlights.then_some(frame.hovered),
        preview: frame.preview,
    };
    draw(layout, |drawing| {
        drawing.data = None;
        let is_drawn = fill_sheet(&mut drawing.layout, &input, frame.highlights, output).is_some();
        drawing.keep(&data, layout == 0);
        is_drawn
    })
}

fn fill_sheet(
    layout: &mut PlotLayout,
    input: &PlotInput,
    only_hovered: bool,
    output: &mut [f64],
) -> Option<()> {
    layout.begin(input, only_hovered).ok()?;
    let unit = if input.kind.is_bar() { 4 } else { 2 };
    let (first, mut rest) = output.split_at_mut_checked(unit)?;
    let mut shapes = 0.0;
    loop {
        let next = following(layout);
        let (head, room) = rest.split_at_mut_checked(unit)?;
        head[..2].copy_from_slice(&[next.x, next.y]);
        let length = next.y as usize * unit;
        if next == LAST || room.len() < length + unit {
            first[..2].copy_from_slice(&[shapes, f64::from(layout.stroke())]);
            return Some(());
        }
        let (shape, left) = room.split_at_mut(length);
        add(layout, input.data, input.weights, shape).then_some(())?;
        shapes += 1.0;
        rest = left;
    }
}

pub(crate) fn next(layout: u64, weights: &[f64], output: &mut [f64]) -> Option<LoomChartPoint> {
    let mut next = LAST;
    let is_drawn = draw(layout, |drawing| {
        let Some(data) = drawing.data.take() else {
            return false;
        };
        let is_drawn = add(&mut drawing.layout, &data, weights, output);
        next = following(&drawing.layout);
        drawing.keep(&data, layout == 0);
        is_drawn
    });
    is_drawn.then_some(next)
}

pub(crate) fn buckets(
    data: u64,
    window: std::ops::Range<usize>,
    buckets: usize,
    step: f64,
    weights: &[f64],
    output: &mut [f64],
) -> bool {
    let bars = || decimate_bars(&*find::<ChartData>(data)?, weights, window, buckets, step).ok();
    bars().is_some_and(|bars| {
        let numbers = bars.iter().flat_map(|bar| {
            [bar.x, bar.width, bar.index as f64]
                .into_iter()
                .chain(bar.values.iter().copied())
        });
        write(output, &numbers.collect::<Vec<_>>())
    })
}

pub(crate) fn bands(
    data: u64,
    first: usize,
    end: usize,
    buckets: usize,
    normalized: bool,
    weights: &[f64],
    output: &mut [f64],
) -> bool {
    let mut bands = || {
        let data = find::<ChartData>(data)?;
        let bands = decimate_stacked(&data, weights, first..end, buckets, normalized).ok()?;
        let (count, rows) = output.split_first_mut()?;
        let width = rows.len() / (data.series().len() + 1);
        *count = bands.xs.len() as f64;
        let sources = std::iter::once(bands.xs.as_slice()).chain(bands.bands());
        for (row, source) in rows.chunks_exact_mut(width.max(1)).zip(sources) {
            row.get_mut(..source.len())?.copy_from_slice(source);
        }
        Some(())
    };
    bands().is_some()
}

pub(crate) fn spreads(
    series: u64,
    first: usize,
    end: usize,
    size: usize,
    output: &mut [f64],
) -> bool {
    let (rows, rest) = output.as_chunks_mut();
    let Some(series) = kept_series(series).filter(|_| size > 0 && first <= end) else {
        return false;
    };
    let is_whole = rows.len() == (end - first).div_ceil(size) && rest.is_empty();
    if is_whole {
        for (row, start) in rows.iter_mut().zip((first..).step_by(size)) {
            let (low, high) = series
                .min_max(start..end.min(start.saturating_add(size)))
                .unwrap_or((f64::INFINITY, f64::NEG_INFINITY));
            *row = [low, high];
        }
    }
    is_whole
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomChartScale {
    start: f64,
    step: f64,
    count: usize,
    intervals: usize,
    fraction_digits: usize,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct AxisCounts {
    left: usize,
    right: usize,
    intervals: usize,
}

pub(crate) fn aligned(left: usize, right: usize, show_left: bool, show_right: bool) -> AxisCounts {
    let scale = |count| VerticalScale { count, intervals: 0, ..Default::default() };
    let (a, b) = loom_charts::align_scales(scale(left), scale(right), show_left, show_right);
    AxisCounts { left: a.count, right: b.count, intervals: a.intervals }
}

pub(crate) fn number(kind: u8, value: f64, rate: f64) -> String {
    match kind {
        1 => loom_charts::scale_number(value),
        2 => loom_charts::currency_detail(value, "TON"),
        3 => loom_charts::usd_amount(value),
        4 => loom_charts::usd(value, "", rate),
        5 => loom_charts::usd(value, "TON", rate),
        6 => loom_charts::fixed(value, rate as u8 as usize),
        _ => loom_charts::detail_number(value),
    }
}

pub(crate) fn scale(range: Span, height: f64, percent: bool) -> LoomChartScale {
    let scale = vertical_scale(range, height, percent);
    LoomChartScale {
        start: scale.start,
        step: scale.step,
        count: scale.count,
        intervals: scale.intervals,
        fraction_digits: scale.fraction_digits,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomChartAxis {
    width: f64,
    inset: f64,
    step: f64,
    lower: f64,
    upper: f64,
    kind: u32,
    daily: bool,
}

pub(crate) fn ticks(x: &[f64], axis: LoomChartAxis, output: &mut [usize]) -> Option<usize> {
    let plan = XTicks {
        plot_width: axis.width,
        side_inset: axis.inset,
        format: if axis.daily {
            XFormat::Day
        } else {
            XFormat::Hour
        },
        step_interval: axis.step,
        range: Span::new(axis.lower, axis.upper),
        kind: kind(axis.kind)?,
    };
    Some(x_ticks(x, plan, |place, index| {
        if let Some(out) = output.get_mut(place) {
            *out = index;
        }
    }))
}

pub(crate) fn hit(x: &[f64], test: HitTest) -> LoomChartPoint {
    hit_test(x, test).map_or(LAST, |hit| LoomChartPoint {
        x: hit.index as f64,
        y: hit.normalized_x,
    })
}

pub(crate) fn slices(
    data: u64,
    range: Span,
    selected: usize,
    weights: &[f64],
    output: &mut [PieSlice],
) -> usize {
    let Some(data) = find::<ChartData>(data) else {
        return 0;
    };
    let weight = |index| weight_at(weights, index);
    cut_pie(&data, weight, range, Some(selected), output)
}

pub(crate) fn slice_hit(
    point: LoomChartPoint,
    center: LoomChartPoint,
    radius: f64,
    angles: &[LoomChartPoint],
) -> Option<usize> {
    let place = |LoomChartPoint { x, y }| Point { x, y };
    let angles = angles.iter().map(|angle| [angle.x, angle.y]);
    hit_angles(place(point), place(center), radius, angles)
}

impl From<Span> for LoomChartPoint {
    fn from(range: Span) -> Self {
        Self {
            x: range.lower,
            y: range.upper,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomChartValueAxis {
    start: f64,
    step: f64,
    lower: f64,
    upper: f64,
    rate: f64,
    fraction_digits: usize,
    unit: u32,
    converts: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomChartValueTicks {
    count: usize,
    fraction_digits: usize,
}

pub(crate) fn value_ticks(
    axis: LoomChartValueAxis,
    output: &mut [ValueTick],
) -> LoomChartValueTicks {
    let scale = VerticalScale {
        start: axis.start,
        step: axis.step,
        count: output.len(),
        intervals: 0,
        fraction_digits: axis.fraction_digits,
    };
    let unit = match axis.unit {
        0 => Unit::Plain,
        1 => Unit::Ton,
        _ => Unit::Currency,
    };
    let displayed = Span::new(axis.lower, axis.upper);
    let rate = axis.converts.then_some(axis.rate);
    let mut count = 0;
    let fraction_digits = loom_charts::value_ticks(scale, displayed, unit, rate, |tick| {
        output[count] = tick;
        count += 1;
    });
    LoomChartValueTicks {
        count,
        fraction_digits,
    }
}

const FORMATS: [XFormat; 5] = [
    XFormat::Auto,
    XFormat::Day,
    XFormat::Hour,
    XFormat::Minutes5,
    XFormat::TimeOfDay,
];

fn format(number: u32) -> XFormat {
    FORMATS
        .get(number as usize)
        .copied()
        .unwrap_or(XFormat::Auto)
}

pub(crate) fn shown_format(x: &[f64], number: u32, step: f64) -> u32 {
    let shown = resolved_x_format(format(number), x, step);
    FORMATS
        .iter()
        .position(|format| *format == shown)
        .unwrap_or(1) as u32
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomChartSpan {
    lower: f64,
    upper: f64,
    known: bool,
}

impl From<Span> for LoomChartSpan {
    fn from(range: Span) -> Self {
        Self {
            lower: range.lower,
            upper: range.upper,
            known: true,
        }
    }
}

pub(crate) fn title(
    x: &[f64],
    range: Span,
    number: u32,
    step: f64,
    chart: u32,
    dual_axis: bool,
) -> LoomChartSpan {
    kind(chart)
        .and_then(|kind| range_title(x, range, format(number), step, kind, dual_axis))
        .map_or_else(LoomChartSpan::default, |title| {
            Span::new(title.from, title.to).into()
        })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomChartStrip {
    x: f64,
    left: f64,
    width: f64,
    lower: f64,
    upper: f64,
    pages: usize,
    snaps: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomChartDrag {
    grip: u32,
    lower: f64,
    upper: f64,
    anchor: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomChartPress {
    drag: LoomChartDrag,
    range: LoomChartSpan,
    known: bool,
}

impl From<Drag> for LoomChartDrag {
    fn from(drag: Drag) -> Self {
        let (grip, lower, upper, anchor) = match drag {
            Drag::Lower(offset) => (1, 0.0, 0.0, offset),
            Drag::Upper(offset) => (2, 0.0, 0.0, offset),
            Drag::Pan(range, anchor) => (3, range.lower, range.upper, anchor),
        };
        Self {
            grip,
            lower,
            upper,
            anchor,
        }
    }
}

impl LoomChartStrip {
    fn range(&self) -> Span {
        Span::new(self.lower, self.upper)
    }

    fn snapped(&self, range: Span) -> Span {
        if self.snaps {
            strip::snapped(range, self.pages)
        } else {
            range
        }
    }

    pub(crate) fn hit(&self, paged: bool) -> u32 {
        match strip::hit(self.x, self.left, self.width, self.range(), paged) {
            Hit::Lower => 0,
            Hit::Upper => 1,
            Hit::Pan => 2,
            Hit::Recenter => 3,
        }
    }

    pub(crate) fn press(&self, clicks: usize, paged: bool) -> Option<LoomChartPress> {
        let clicks = clicks.min(2) as u32;
        let (drag, next) =
            strip::begin(self.x, self.left, self.width, self.range(), clicks, paged)?;
        let (drag, next) = match (drag, next) {
            (Some(Drag::Pan(_, anchor)), Some(next)) => {
                let next = self.snapped(next);
                (Some(Drag::Pan(next, anchor)), Some(next))
            }
            kept => kept,
        };
        Some(LoomChartPress {
            drag: drag.map_or_else(Default::default, Into::into),
            range: next.map_or_else(Default::default, Into::into),
            known: true,
        })
    }

    pub(crate) fn drag(&self, drag: LoomChartDrag, least: f64) -> Option<LoomChartSpan> {
        let drag = match drag.grip {
            1 => Drag::Lower(drag.anchor),
            2 => Drag::Upper(drag.anchor),
            3 => Drag::Pan(Span::new(drag.lower, drag.upper), drag.anchor),
            _ => return None,
        };
        let next = drag.next(self.x, self.left, self.width, self.range(), least)?;
        let next = self.snapped(next);
        strip::is_changed(self.range(), next).then(|| next.into())
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoomPieCount {
    value: i64,
    target: i64,
    time: f64,
    landed: i64,
}

pub(crate) fn pie_counts(rows: &mut [LoomPieCount], steps: i64) -> bool {
    rows.iter_mut().all(|row| {
        let mut count = PieCount {
            value: row.value,
            time: row.time,
        };
        let landed = count.advance(row.target, steps);
        (row.value, row.time) = (count.value, count.time);
        row.landed = landed.unwrap_or(None).unwrap_or(0);
        landed.is_ok()
    })
}

pub(crate) fn pie_hover(
    selection: &[f64],
    shrinks: &[f64],
    selected: usize,
    step: f64,
    output: &mut [f64],
) -> usize {
    let (selection, shrinks, frames) =
        simulate(selection.to_vec(), shrinks.to_vec(), Some(selected), step);
    let (left, right) = output.split_at_mut(output.len() / 2);
    if let (Some(left), Some(right)) = (
        left.get_mut(..selection.len()),
        right.get_mut(..shrinks.len()),
    ) {
        left.copy_from_slice(&selection);
        right.copy_from_slice(&shrinks);
    }
    frames
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LoomPieFrame {
    width: f64,
    height: f64,
    stroke: f64,
}

impl From<LoomPieFrame> for PieLayout {
    fn from(frame: LoomPieFrame) -> Self {
        Self {
            size: Size {
                width: frame.width,
                height: frame.height,
            },
            stroke_width: frame.stroke,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomPieTotal {
    total: f64,
    count: usize,
}

pub(crate) fn pie_sectors(frame: LoomPieFrame, sectors: &mut [Sector]) -> LoomPieTotal {
    let (count, total) = PieLayout::from(frame).lay(sectors);
    LoomPieTotal { total, count }
}

pub(crate) fn pie_hit(frame: LoomPieFrame, x: f64, y: f64, sectors: &[Sector]) -> Option<usize> {
    PieLayout::from(frame).place_at(Point { x, y }, sectors)
}

pub(crate) fn pie_tooltip(frame: LoomPieFrame, middle: f64) -> LoomChartPoint {
    let Point { x, y } = PieLayout::from(frame).tooltip_at(middle);
    LoomChartPoint { x, y }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomPieLabel {
    size: f64,
    x: f64,
    y: f64,
}

pub(crate) fn pie_label(middle: f64, radius: f64) -> LoomPieLabel {
    let (size, Point { x, y }) = PieLayout::label(middle, radius);
    LoomPieLabel { size, x, y }
}

pub(crate) fn pie_lives(output: &mut [Life]) -> bool {
    let lives = tracks().iter().flat_map(|track| &track.cycle);
    let is_whole = lives.clone().count() == output.len();
    for (place, life) in output.iter_mut().zip(lives) {
        *place = *life;
    }
    is_whole
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DONE, REFUSED, free};
    use loom_charts::{Rect, SeriesPath, Shape};
    use std::thread::scope;

    fn keep_data(x: &[f64], rows: &[Vec<f64>]) -> u64 {
        let ids: Vec<u64> = rows.iter().map(|row| series(Some(row)).id).collect();
        let kept = data(Some(x), Some(&ids));
        assert_eq!(kept.state, DONE);
        assert!(ids.into_iter().all(free));
        kept.id
    }

    fn noise(count: usize, series: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
        let mut state = 7u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 58) as f64 - 9.0
        };
        let x = (0..count).map(|index| index as f64).collect();
        (
            x,
            (0..series)
                .map(|_| (0..count).map(|_| next()).collect())
                .collect(),
        )
    }

    fn crate_data(x: &[f64], series: &[Vec<f64>]) -> ChartData {
        let series = series
            .iter()
            .map(|values| Series::new("", values.clone()))
            .collect();
        ChartData::new(x.to_vec(), series)
    }

    fn frame(kind: u32, hovered: Option<usize>, preview: bool) -> LoomChartFrame {
        LoomChartFrame {
            width: 40.0,
            height: 100.0,
            scale: 2.0,
            lower: 0.1,
            upper: 0.9,
            bottom: 0.0,
            top: 150.0,
            right_bottom: -10.0,
            right_top: 60.0,
            hovered: hovered.unwrap_or(0),
            kind,
            highlights: hovered.is_some(),
            preview,
        }
    }

    #[test]
    fn ticks_say_how_many_there_are_when_they_do_not_fit() {
        let x: Vec<f64> = (0..200).map(f64::from).collect();
        let axis = LoomChartAxis {
            width: 5000.0,
            inset: 0.0,
            step: 1.0,
            lower: 0.0,
            upper: 1.0,
            kind: 0,
            daily: true,
        };
        let mut all = [0; 200];
        let count = ticks(&x, axis, &mut all).unwrap();
        assert!(count > 64);
        let mut few = [0; 64];
        assert_eq!(ticks(&x, axis, &mut few), Some(count));
        assert_eq!(few, all[..64]);
        assert_eq!(ticks(&[], axis, &mut few), Some(0));
        assert_eq!(ticks(&x, LoomChartAxis { kind: 8, ..axis }, &mut few), None);
    }

    #[test]
    fn a_pointer_over_a_chart_without_points_hits_nothing() {
        let test = HitTest {
            range: Span::new(0.0, 1.0),
            normalized_x: 0.6,
            step_interval: 1.0,
            midpoint: false,
            leading_interval: 0.0,
        };
        assert_eq!(hit(&[], test), LAST);
        assert_eq!(
            hit(&[4.0, 5.0, 6.0], test),
            LoomChartPoint { x: 1.0, y: 0.5 }
        );
    }

    #[test]
    fn charts_share_a_series_and_refuse_one_that_is_gone() {
        assert_eq!(series(None).state, REFUSED);
        assert_eq!(data(None, Some(&[])).state, REFUSED);
        assert_eq!(data(Some(&[]), None).state, REFUSED);
        let row = series(Some(&[3.0, 5.0]));
        assert_eq!((row.length, row.state), (2, DONE));
        let charts = [&[row.id][..], &[0, row.id]].map(|ids| data(Some(&[1.0, 2.0]), Some(ids)).id);
        assert!(free(row.id));
        assert_eq!(data(Some(&[1.0, 2.0]), Some(&[row.id])).state, REFUSED);
        for (id, weights) in charts.into_iter().zip([&[1.0][..], &[1.0, 1.0]]) {
            let mut output = [0.0; 4];
            assert!(limits(id, 3, 0, 2, false, weights, &mut output));
            assert_eq!(output, [0.0, 5.0, 0.0, 0.0]);
            assert!(free(id));
            assert!(!limits(id, 3, 0, 2, false, weights, &mut output));
        }
    }

    #[test]
    fn a_chart_holds_the_kept_numbers_themselves() {
        let id = series(Some(&[3.0, 5.0])).id;
        let kept = find::<Samples>(id).unwrap();
        let charts = [(); 2].map(|_| data(Some(&[1.0, 2.0]), Some(&[id])).id);
        assert_eq!(Arc::strong_count(&kept), 4);
        assert!(free(id) && charts.into_iter().all(free));
        assert_eq!(Arc::strong_count(&kept), 1);
    }

    #[test]
    fn slices_need_room_for_every_series_and_take_missing_weights_as_one() {
        let id = keep_data(&[0.0, 1.0, 2.0], &[vec![1.0, 2.0, 3.0], vec![6.0]]);
        let mut out = [PieSlice::default(); 2];
        let ask = |selected, weights: &[f64], out: &mut [PieSlice]| {
            slices(id, Span::new(0.0, 1.0), selected, weights, out)
        };
        assert_eq!(ask(usize::MAX, &[], &mut out[..1]), 0);
        assert_eq!(ask(usize::MAX, &[], &mut out), 2);
        assert_eq!((out[0].sum, out[1].percent), (6.0, 50));
        assert_eq!(ask(usize::MAX, &[0.5], &mut out), 2);
        assert_eq!((out[0].sum, out[1].percent), (3.0, 67));
        assert_eq!(ask(2, &[1.0], &mut out), 1);
        assert_eq!((out[0].sum, out[0].percent), (3.0, 100));
        assert!(free(id));
        assert_eq!(ask(usize::MAX, &[], &mut out), 0);
    }

    #[test]
    fn limits_have_a_second_axis_only_when_the_chart_has_one() {
        let id = keep_data(&[1.0, 2.0], &[vec![3.0, 5.0], vec![-7.0, 2.0]]);
        let ask = |kind, first, end, dual_axis| {
            let mut output = [0.0; 4];
            limits(id, kind, first, end, dual_axis, &[1.0, 1.0], &mut output).then_some(output)
        };
        assert_eq!(ask(0, 0, 2, true), Some([3.0, 5.0, -7.0, 2.0]));
        assert_eq!(ask(0, 0, 2, false), Some([-7.0, 5.0, 0.0, 0.0]));
        assert_eq!(ask(0, 2, 2, true), Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(ask(5, 0, usize::MAX, true), Some([0.0, 100.0, 0.0, 0.0]));
        assert_eq!(ask(8, 0, 2, false), None);
        for length in [0, 3, 5] {
            assert!(!limits(
                id,
                0,
                0,
                2,
                false,
                &[1.0, 1.0],
                &mut vec![0.0; length]
            ));
        }
        assert!(free(id));
    }

    fn expected(data: &ChartData, number: u32, hovered: Option<usize>, preview: bool) -> Vec<f64> {
        let input = PlotInput {
            data,
            kind: kind(number).unwrap(),
            size: Size {
                width: 40.0,
                height: 100.0,
            },
            scale: 2.0,
            range: Span::new(0.1, 0.9),
            left: Span::new(0.0, 150.0),
            right: Some(Span::new(-10.0, 60.0)),
            weights: &[1.0, 0.0, 0.5],
            hovered,
            preview,
        };
        let is_bar = input.kind.is_bar();
        let mut numbers = vec![0.0; if is_bar { 4 } else { 2 }];
        let add = |path: SeriesPath| {
            numbers[0] += 1.0;
            let points: Vec<f64> = match path.shape {
                Shape::Line { points, stroke, .. } => {
                    numbers[1] = f64::from(stroke);
                    points.iter().flat_map(|point| [point.x, point.y]).collect()
                }
                Shape::Band { points } => {
                    points.iter().flat_map(|point| [point.x, point.y]).collect()
                }
                Shape::Bars { rects, highlight } => {
                    let shown = if hovered.is_some() {
                        highlight.as_slice()
                    } else {
                        rects
                    };
                    let sides = |rect: &Rect| [rect.x, rect.y, rect.width, rect.height];
                    shown.iter().flat_map(sides).collect()
                }
            };
            let unit = if is_bar { 4 } else { 2 };
            numbers.extend([path.series as f64, (points.len() / unit) as f64]);
            numbers.resize(numbers.len() + unit - 2, 0.0);
            numbers.extend(points);
        };
        PlotLayout::default().paths(&input, add).unwrap();
        numbers
    }

    fn drawn(
        layout: u64,
        data: u64,
        frame: LoomChartFrame,
        weights: &[f64],
        length: usize,
    ) -> Option<Vec<f64>> {
        let unit = if kind(frame.kind)?.is_bar() { 4 } else { 2 };
        let mut sheet = vec![0.0; length];
        plot(layout, data, frame, weights, &mut sheet).then_some(())?;
        let head = |series: f64, count: f64| {
            let mut head = vec![series, count];
            head.resize(unit, 0.0);
            head
        };
        let mut place = unit;
        for _ in 0..sheet[0] as usize {
            place += (1 + sheet[place + 1] as usize) * unit;
        }
        let mut pending = LoomChartPoint {
            x: sheet[place],
            y: sheet[place + 1],
        };
        let mut numbers = sheet[..place].to_vec();
        while pending != LAST {
            let mut shape = vec![0.0; pending.y as usize * unit];
            assert_eq!(
                next(layout, weights, &mut vec![0.0; shape.len() + unit]),
                None
            );
            let following = next(layout, weights, &mut shape).unwrap();
            numbers[0] += 1.0;
            numbers.extend(head(pending.x, pending.y));
            numbers.extend(shape);
            pending = following;
        }
        assert_eq!(next(layout, weights, &mut []), None);
        Some(numbers)
    }

    #[test]
    fn a_plot_is_the_same_as_in_the_crate_on_two_threads_at_once() {
        for count in [2, 9, 900] {
            let (x, series) = noise(count, 3);
            let (id, data) = (keep_data(&x, &series), crate_data(&x, &series));
            scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| {
                        let sheet = layout().id;
                        for (number, preview) in
                            (0..7).flat_map(|number| [(number, false), (number, true)])
                        {
                            let is_bar = kind(number).unwrap().is_bar();
                            let unit = if is_bar { 4 } else { 2 };
                            let places = [None, Some(count / 2), Some(count - 1), Some(usize::MAX)];
                            for hovered in places.into_iter().take(if is_bar { 4 } else { 1 }) {
                                let expected = expected(&data, number, hovered, preview);
                                let draw = |layout, length| {
                                    let frame = frame(number, hovered, preview);
                                    drawn(layout, id, frame, &[1.0, 0.0, 0.5], length)
                                };
                                let whole = expected.len() + unit;
                                for length in [whole, whole + 6] {
                                    assert_eq!(draw(0, length).as_ref(), Some(&expected));
                                    assert_eq!(draw(sheet, length).as_ref(), Some(&expected));
                                }
                                for length in [2 * unit, whole - unit, whole / 2] {
                                    let length = length.max(2 * unit);
                                    assert_eq!(draw(sheet, length).as_ref(), Some(&expected));
                                    assert_eq!(draw(0, length).as_ref(), Some(&expected));
                                }
                                assert_eq!(draw(0, 2 * unit - 1), None);
                                assert_eq!(draw(sheet, 2 * unit - 1), None);
                            }
                        }
                        assert!(free(sheet));
                    });
                }
            });
            let sheet = layout().id;
            let draw = |layout, number, weights: &[f64]| {
                drawn(layout, id, frame(number, None, false), weights, 8)
            };
            assert!(draw(sheet, 3, &[1.0; 3]).is_some());
            assert_eq!(draw(sheet, 8, &[1.0; 3]), None);
            assert_eq!(draw(sheet, 0, &[1.0]), None);
            assert_eq!(draw(sheet, 3, &[1.0]), None);
            assert_eq!(draw(id, 3, &[1.0; 3]), None);
            let mut head = [0.0; 8];
            assert!(plot(sheet, id, frame(3, None, false), &[1.0; 3], &mut head));
            let pending = head[5] as usize * 4;
            assert_eq!(next(sheet, &[1.0; 2], &mut [0.0; 4]), None);
            assert!(free(id));
            assert!(next(sheet, &[1.0; 3], &mut vec![0.0; pending]).is_some());
            assert_eq!(draw(sheet, 3, &[1.0; 3]), None);
            assert_eq!(next(sheet, &[1.0; 3], &mut [0.0; 4]), None);
            assert!(free(sheet));
        }
    }

    #[test]
    fn buckets_stand_in_rows() {
        let (x, series) = noise(40, 2);
        let id = keep_data(&x, &series);
        let ask = |window: std::ops::Range<usize>, length| {
            let mut numbers = vec![0.0; length];
            buckets(id, window, 10, 1.0, &[0.5], &mut numbers).then_some(numbers)
        };
        let expected = decimate_bars(&crate_data(&x, &series), &[0.5], 3..40, 10, 1.0).unwrap();
        let numbers = ask(3..40, 50).unwrap();
        assert_eq!(expected.len(), 10);
        for (row, bar) in numbers.chunks(5).zip(&expected) {
            assert_eq!(row[..3], [bar.x, bar.width, bar.index as f64]);
            assert_eq!(row[3..], bar.values);
        }
        assert_eq!(ask(3..40, 49), None);
        assert_eq!(ask(5..5, 0), Some(vec![]));
        assert!(free(id));
        assert_eq!(ask(3..40, 50), None);
    }

    #[test]
    fn bands_stand_in_rows_of_one_width() {
        let (x, series) = noise(400, 2);
        let (id, data) = (keep_data(&x, &series), crate_data(&x, &series));
        for (end, buckets, width) in [(400, 16, 16), (10, 16, 10), (400, 17, 20)] {
            let expected = decimate_stacked(&data, &[1.0], 3..end, buckets, true).unwrap();
            let mut numbers = vec![0.0; 1 + 3 * width];
            assert!(bands(id, 3, end, buckets, true, &[1.0], &mut numbers));
            let count = numbers[0] as usize;
            let row = |index: usize| &numbers[1 + index * width..][..count];
            assert_eq!(row(0), expected.xs);
            assert_eq!([row(1), row(2)], *expected.bands().collect::<Vec<_>>());
        }
        assert!(!bands(id, 0, 400, 16, false, &[], &mut [0.0; 46]));
        assert!(!bands(id, 0, 400, 16, false, &[], &mut []));
        assert!(free(id));
    }

    #[test]
    fn spreads_cover_the_last_short_piece() {
        let id = series(Some(&[4.0, 1.0, 2.0, f64::NAN, 9.0])).id;
        let ask = |first, end, size, length| {
            let mut output = vec![0.0; length];
            spreads(id, first, end, size, &mut output).then_some(output)
        };
        assert_eq!(ask(0, 5, 2, 6), Some(vec![1.0, 4.0, 2.0, 2.0, 9.0, 9.0]));
        assert_eq!(ask(1, 5, 4, 2), Some(vec![1.0, 9.0]));
        assert_eq!(
            ask(3, 4, usize::MAX, 2),
            Some(vec![f64::INFINITY, f64::NEG_INFINITY])
        );
        assert_eq!(ask(2, 2, 1, 0), Some(vec![]));
        for (end, size, length) in [(5, 0, 4), (5, 2, 2), (5, 2, 5), (5, 2, 6), (0, 1, 0)] {
            assert_eq!(ask(1, end, size, length), None);
        }
        assert!(free(id));
        assert_eq!(ask(0, 5, 5, 2), None);
    }
}
