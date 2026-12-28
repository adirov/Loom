use crate::number::{max, scale_number, usd_amount};
use crate::scale::{VerticalScale, lower_bound, upper_bound};
use crate::types::{ChartKind, Span, XFormat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    MonthDay,
    Time,
    Medium,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Label {
    Text(String),
    Date { seconds: f64, style: DateStyle },
}

impl Label {
    pub fn text(&self, format: impl FnOnce(f64, DateStyle) -> String) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Date { seconds, style } => {
                let text = format(*seconds, *style);
                if text.is_empty() { scale_number(*seconds) } else { text }
            }
        }
    }

    fn date(seconds: f64, style: DateStyle) -> Self {
        if seconds.is_finite() { Self::Date { seconds, style } } else { Self::Text(scale_number(seconds)) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TickLabel {
    Text(String),
    Decimal { value: f64, suffix: &'static str },
}

#[derive(Clone, Debug, PartialEq)]
pub struct YTick {
    pub value: f64,
    pub normalized_y: f64,
    pub label: TickLabel,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct YTicks {
    pub groups_digits: bool,
    pub fraction_digits: usize,
    pub ticks: Vec<YTick>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Plain,
    Ton,
    Currency,
}

impl Unit {
    fn new(currency: &str) -> Self {
        match currency {
            "" => Self::Plain,
            "TON" => Self::Ton,
            _ => Self::Currency,
        }
    }

    fn parts(self, value: f64) -> (f64, u32, usize) {
        match value.abs() {
            _ if self == Self::Ton => (value / 1_000_000_000.0, 0, 9),
            size if self == Self::Plain && size >= 1_000_000.0 => (value / 1_000_000.0, 2, 6),
            size if self == Self::Plain && size >= 10_000.0 => (value / 1_000.0, 1, 3),
            _ => (value, 0, 0),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ValueTick {
    pub value: f64,
    pub normalized_y: f64,
    pub shown: f64,
    pub suffix: u32,
}

pub fn value_ticks(
    scale: VerticalScale,
    displayed: Span,
    unit: Unit,
    rate: Option<f64>,
    mut add: impl FnMut(ValueTick),
) -> usize {
    let span = displayed.upper - displayed.lower;
    if span <= 0.0 || span.is_nan() || scale.count == 0 {
        return 0;
    }
    let ton = unit == Unit::Ton;
    let last = scale.start + (scale.count - 1) as f64 * scale.step;
    let shift = unit.parts(max(scale.start.abs(), last.abs())).2;
    let mut fraction_digits = if ton { 9 } else { scale.fraction_digits };
    if !ton && shift > 0 && scale.step > 0.0 {
        let digits = shift as f64 - scale.step.log10();
        if digits > fraction_digits as f64 {
            fraction_digits = digits.ceil() as usize + 1;
        }
    }
    for value in (0..scale.count).map(|index| scale.start + index as f64 * scale.step) {
        if !ton || value == value.round() {
            let (shown, suffix, _) = match rate {
                Some(rate) => (if ton { value / 1_000_000_000.0 } else { value } * rate, 0, 0),
                None => unit.parts(value),
            };
            add(ValueTick { value, normalized_y: (value - displayed.lower) / span, shown, suffix });
        }
    }
    fraction_digits
}

pub fn vertical_ticks(scale: VerticalScale, displayed: Span, currency: &str, rate: Option<f64>) -> YTicks {
    let unit = Unit::new(currency);
    let mut ticks = Vec::new();
    let fraction_digits = value_ticks(scale, displayed, unit, rate, |tick| {
        let label = match rate {
            Some(_) => TickLabel::Text(usd_amount(tick.shown)),
            None => TickLabel::Decimal { value: tick.shown, suffix: ["", "K", "M"][tick.suffix as usize] },
        };
        ticks.push(YTick { value: tick.value, normalized_y: tick.normalized_y, label });
    });
    YTicks { groups_digits: unit != Unit::Ton, fraction_digits, ticks }
}

pub fn resolved_x_format(format: XFormat, x: &[f64], step_interval: f64) -> XFormat {
    let ([first, ..], [.., last]) = (x, x) else { return if format == XFormat::Auto { XFormat::Day } else { format } };
    if format != XFormat::Auto {
        format
    } else if *first >= 0.0 && *last <= 24.0 && step_interval <= 2.0 {
        XFormat::TimeOfDay
    } else if step_interval > 0.0 && step_interval <= 600.0 {
        XFormat::Minutes5
    } else if step_interval > 0.0 && step_interval < 43_200.0 {
        XFormat::Hour
    } else {
        XFormat::Day
    }
}

#[derive(Clone, Copy, Debug)]
pub struct XTicks {
    pub plot_width: f64,
    pub side_inset: f64,
    pub format: XFormat,
    pub step_interval: f64,
    pub range: Span,
    pub kind: ChartKind,
}

pub fn x_tick_indices(x: &[f64], plan: XTicks, indices: &mut Vec<usize>) {
    indices.clear();
    x_ticks(x, plan, |place, index| {
        indices.truncate(place);
        indices.push(index);
    });
}

pub fn x_ticks(x: &[f64], plan: XTicks, mut put: impl FnMut(usize, usize)) -> usize {
    let ([first, ..], [.., last]) = (x, x) else { return 0 };
    if !(plan.plot_width > 0.0 && plan.step_interval > 0.0) {
        return 0;
    }
    let start = first - plan.kind.leading_interval(plan.step_interval);
    let span = last - start;
    let lower = start + plan.range.lower * span;
    let upper = start + plan.range.upper * span;
    let visible = upper - lower;
    let daily = matches!(plan.format, XFormat::Day | XFormat::TimeOfDay);
    let most = plan.plot_width / if daily { 50.0 } else { 40.0 };
    let samples = sample_position(upper, x, plan.step_interval) - sample_position(lower, x, plan.step_interval);
    let target = samples / most;
    let mut stride = 1;
    while (stride as f64) < target && stride < x.len() {
        stride *= 2;
    }
    let bleed = plan.side_inset / plan.plot_width * visible;
    let first = upper_bound(x, lower - bleed);
    let anchor = x.len() - 1;
    if first > anchor {
        return 0;
    }
    let (mut count, mut previous) = (0, 0.0);
    let mut index = anchor - (anchor - first) / stride * stride;
    let distance = visible / most;
    let edge = upper + bleed;
    while index <= anchor {
        let value = x[index];
        let next = index + stride;
        let is_near = count > 0 && value - previous < distance;
        if !is_near || value <= edge && (next > anchor || x[next] > edge) {
            count += usize::from(!is_near);
            previous = value;
            put(count - 1, index);
        }
        if value > edge {
            break;
        }
        index = next;
    }
    count
}

fn sample_position(value: f64, x: &[f64], step_interval: f64) -> f64 {
    let next = lower_bound(x, value);
    if next == 0 {
        (value - x[0]) / step_interval
    } else if next == x.len() {
        (x.len() - 1) as f64
    } else {
        next as f64 - (x[next] - value) / (x[next] - x[next - 1])
    }
}

pub fn x_label(value: f64, format: XFormat) -> Label {
    if format == XFormat::TimeOfDay || (format == XFormat::Auto && (0.0..=24.0).contains(&value)) {
        let hour = value.trunc();
        return Label::Text(if (0.0..=24.0).contains(&hour) {
            format!("{}:00", hour as i64)
        } else {
            scale_number(value)
        });
    }
    let time = matches!(format, XFormat::Hour | XFormat::Minutes5);
    Label::date(value, if time { DateStyle::Time } else { DateStyle::MonthDay })
}

pub fn detail_date(value: f64, zoomed: bool) -> Label {
    Label::date(value, if zoomed { DateStyle::Time } else { DateStyle::Medium })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeTitle {
    pub from: f64,
    pub to: f64,
}

pub fn range_title(
    x: &[f64],
    range: Span,
    format: XFormat,
    step_interval: f64,
    kind: ChartKind,
    dual_axis: bool,
) -> Option<RangeTitle> {
    let (first, last) = (*x.first()?, *x.last()?);
    let hours = resolved_x_format(format, x, step_interval) == XFormat::TimeOfDay;
    if !first.is_finite() || !last.is_finite() || hours || (kind == ChartKind::Step && !dual_axis) {
        return None;
    }
    let leading = kind.leading_interval(step_interval);
    let start = first - leading;
    let span = last - start;
    let offset = match kind {
        ChartKind::Line | ChartKind::Area | ChartKind::Step => 3600.0,
        ChartKind::Bars | ChartKind::StackedBars => leading,
        ChartKind::Pie => 86_401.0,
        ChartKind::StackedArea | ChartKind::Percent => 1.0,
    };
    let lower = start + range.lower * span;
    let to = start + range.upper * span;
    Some(RangeTitle { from: if lower + offset <= to { lower + offset } else { lower }, to })
}
