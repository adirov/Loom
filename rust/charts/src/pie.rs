use std::f64::consts::PI;
use std::ops::Range;

use crate::data::{ChartData, Series};
use crate::number::{max, min};
use crate::plot::Point;
use crate::scale::visible_window;
use crate::spread::BLOCK;
use crate::types::{Error, Span};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PieSlice {
    pub series: usize,
    pub sum: f64,
    pub fraction: f64,
    pub start_angle: f64,
    pub end_angle: f64,
    pub percent: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieCircle {
    pub center: Point,
    pub radius: f64,
    pub reach: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlicePlace {
    pub center: Point,
    pub label: Point,
    pub font_size: f64,
}

impl PieCircle {
    pub fn place(&self, [start, end]: [f64; 2], fraction: f64, count: usize, raised: f64) -> SlicePlace {
        let (down, across) = ((start + end) / 2.0).sin_cos();
        let along = |from: Point, distance: f64| Point { x: from.x + across * distance, y: from.y + down * distance };
        let shift = if count > 1 { raised * (self.radius - self.reach) } else { 0.0 };
        let center = along(self.center, shift);
        if fraction < 0.015 || fraction.is_nan() {
            return SlicePlace { center, ..SlicePlace::default() };
        }
        let share = min(1.0, fraction * 8.0);
        let label = along(center, self.reach * (1.0 - share / 2.0));
        SlicePlace { center, label, font_size: max(1.0, (4.0 + (self.radius / 7.0 - 4.0) * share).ceil()) }
    }
}

pub fn zoom_window(index: i64, count: usize) -> Result<Range<usize>, Error> {
    let width = count.min(7);
    let first = index.checked_sub(width as i64 / 2).ok_or(Error::OutOfRange)?;
    let start = first.clamp(0, (count - width) as i64) as usize;
    Ok(start..start + width)
}

pub fn pie_slices(
    data: &ChartData,
    visible: &[bool],
    weights: Option<&[f64]>,
    range: Span,
    selected: Option<usize>,
) -> Vec<PieSlice> {
    let shown = |index: usize| f64::from(visible.get(index).copied().unwrap_or(true));
    let weight = |index: usize| weights.map_or_else(|| shown(index), |weights| weight_at(weights, index));
    let mut slices = vec![PieSlice::default(); data.series().len()];
    let count = cut_pie(data, weight, range, selected, &mut slices);
    slices.truncate(count);
    slices
}

pub fn weight_at(weights: &[f64], index: usize) -> f64 {
    weights.get(index).copied().unwrap_or(1.0)
}

pub fn cut_pie(
    data: &ChartData,
    weight: impl Fn(usize) -> f64,
    range: Span,
    selected: Option<usize>,
    output: &mut [PieSlice],
) -> usize {
    if data.is_empty() || output.len() < data.series().len() {
        return 0;
    }
    let window = match selected {
        Some(index) if index < data.len() => index..index + 1,
        _ => visible_window(data.x(), range, 0, 0.0),
    };
    let layer = |slice: &PieSlice| {
        let series = &data.series()[slice.series];
        let values = series.values().get(window.start..window.end.min(series.values().len())).unwrap_or(&[]);
        Layer { weight: slice.fraction, series, values }
    };
    let mut count = 0;
    for series in 0..data.series().len() {
        let weight = weight(series);
        if weight.is_finite() && weight > 0.001 {
            output[count] = PieSlice { series, fraction: weight, ..PieSlice::default() };
            count += 1;
        }
    }
    let output = &mut output[..count];
    let (groups, rest) = output.as_chunks_mut::<8>();
    groups.iter_mut().for_each(|group| add_sums::<8>(group, window.start, layer));
    rest.chunks_mut(4).for_each(|group| match group.len() {
        1 => add_sums::<1>(group, window.start, layer),
        _ => add_sums::<4>(group, window.start, layer),
    });
    let mut shares = None;
    let mut total = output.iter().fold(0.0, |total, slice| total + slice.sum);
    if !total.is_finite() {
        let layers: Vec<Layer> = output.iter().map(layer).collect();
        output.iter_mut().zip(&layers).for_each(|(slice, layer)| slice.sum = layer.sum(1.0, 1.0));
        total = output.iter().fold(0.0, |total, slice| total + slice.sum);
        if !total.is_finite() {
            let peaks = Peaks::of(&layers);
            let scaled: Vec<f64> = layers.iter().map(|layer| layer.sum(peaks.value, peaks.weight)).collect();
            total = scaled.iter().fold(0.0, |total, sum| total + sum);
            shares = Some(scaled);
        }
    }
    let (mut angle, mut written) = (PI / 3.0, 0);
    for index in 0..count {
        let PieSlice { series, sum, .. } = output[index];
        let share = shares.as_ref().map_or(sum, |shares| shares[index]);
        if total > 0.0 && share > 0.0 {
            let fraction = share / total;
            let (start_angle, end_angle) = (angle, angle + fraction * PI * 2.0);
            let percent = (fraction * 100.0).round() as i64;
            output[written] = PieSlice { series, sum, fraction, start_angle, end_angle, percent };
            angle = end_angle;
            written += 1;
        }
    }
    written
}

struct Layer<'a> {
    weight: f64,
    series: &'a Series,
    values: &'a [f64],
}

impl Layer<'_> {
    fn sum(&self, value_divisor: f64, weight_divisor: f64) -> f64 {
        let (mut total, mut factor, mut multiplier) = (0.0, self.weight / weight_divisor, 1.0);
        for value in self.values.iter().map(|value| usable(*value)).filter(|value| *value > 0.0) {
            let term = value / value_divisor;
            let next = total + term * multiplier;
            if !next.is_finite() && factor < 1.0 {
                multiplier = factor;
                factor = 1.0;
                total = total * multiplier + term * multiplier;
            } else {
                total = next;
            }
        }
        total * factor
    }
}

struct Peaks {
    value: f64,
    weight: f64,
}

impl Peaks {
    fn of(layers: &[Layer]) -> Self {
        let mut peaks = Self { value: 0.0, weight: 0.0 };
        for layer in layers {
            let peak = layer.values.iter().fold(0.0, |peak, value| max(peak, usable(*value)));
            if peak > 0.0 {
                peaks.value = max(peaks.value, peak);
                peaks.weight = max(peaks.weight, layer.weight);
            }
        }
        peaks
    }
}

fn usable(value: f64) -> f64 {
    if value > 0.0 && value < f64::INFINITY { value } else { 0.0 }
}

const ZEROS: [f64; BLOCK] = [0.0; BLOCK];

fn add_sums<'a, const LANES: usize>(slices: &mut [PieSlice], start: usize, layer: impl Fn(&PieSlice) -> Layer<'a>) {
    let lanes: [Layer; LANES] = std::array::from_fn(|lane| layer(&slices[lane % slices.len()]));
    let common = lanes.iter().map(|layer| layer.values.len()).min().unwrap_or(0);
    let mut totals = [0.0; LANES];
    let mut index = 0;
    if common < BLOCK {
        add_rows(&mut totals, std::array::from_fn(|lane| &lanes[lane].values[..common]), usable);
        index = common;
    }
    while index < common {
        let next = common.min(index + BLOCK - (start + index) % BLOCK);
        let mut is_plain = true;
        let values = std::array::from_fn(|lane| {
            let layer = &lanes[lane];
            let summary = layer.series.block((start + index) / BLOCK);
            let block = summary.spread;
            let is_clear = !summary.has_gaps;
            if is_clear && block.high <= 0.0 {
                return &ZEROS[..next - index];
            }
            is_plain &= is_clear && block.low >= 0.0 && block.high < f64::INFINITY;
            &layer.values[index..next]
        });
        if is_plain {
            add_rows(&mut totals, values, |value| value);
        } else {
            add_rows(&mut totals, values, usable);
        }
        index = next;
    }
    for ((slice, layer), total) in slices.iter_mut().zip(&lanes).zip(totals) {
        let total = layer.values[common..].iter().fold(total, |total, value| total + usable(*value));
        slice.sum = total * layer.weight;
    }
}

fn add_rows<const LANES: usize>(totals: &mut [f64; LANES], values: [&[f64]; LANES], term: impl Fn(f64) -> f64) {
    let (rows, rest) = values[0].as_chunks::<8>();
    for index in 0..rows.len() {
        let rows = values.map(|values| &values.as_chunks::<8>().0[index]);
        for row in 0..8 {
            for (total, values) in totals.iter_mut().zip(&rows) {
                *total += term(values[row]);
            }
        }
    }
    for index in values[0].len() - rest.len()..values[0].len() {
        for (total, values) in totals.iter_mut().zip(&values) {
            *total += term(values[index]);
        }
    }
}

pub fn hit_pie(point: Point, center: Point, radius: f64, slices: &[PieSlice]) -> Option<usize> {
    hit_angles(point, center, radius, slices.iter().map(|slice| [slice.start_angle, slice.end_angle]))
}

pub fn hit_angles(
    point: Point,
    center: Point,
    radius: f64,
    mut angles: impl Iterator<Item = [f64; 2]> + Clone,
) -> Option<usize> {
    let (dx, dy) = (point.x - center.x, point.y - center.y);
    let [first, _] = angles.clone().next()?;
    let inside = dx.hypot(dy) <= radius;
    if !inside {
        return None;
    }
    let mut angle = dy.atan2(dx);
    if angle < first {
        angle += PI * 2.0;
    }
    angles.position(|[start, end]| angle >= start && angle <= end)
}
