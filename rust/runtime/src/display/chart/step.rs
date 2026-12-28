use super::{ChartKind, ChartMark, ChartPlot, ChartSource, ChartStage, Value, Values, named, text};
use crate::model::Frame;
use crate::values::{Arena, Error, Result};
use loom_charts::{
    ChartOptions, ChartStrings, DateStyle, HitTest, Point, Shape, TickLabel, Tooltip, VisualStyle,
    XFormat, XTicks, hit_pie, hit_test, range_title, resolved_x_format, vertical_ticks, x_label,
    x_tick_indices,
};

pub struct Sector {
    pub series: usize,
    pub path: loom_vectors::path::Path,
    pub label: Option<(String, f64, [f64; 2])>,
}

impl Sector {
    fn new(area: Frame, slice: loom_charts::PieSlice, count: usize, pop: f64) -> Option<Self> {
        let radius = area.width.min(area.height) / 2.;
        let reach = radius - radius / 15.;
        let (start, end) = (slice.start_angle, slice.end_angle);
        let angle = (start + end) / 2.;
        let shift = if count > 1 { pop * (radius - reach) } else { 0. };
        let [x, y] = [
            area.x + area.width / 2. + angle.cos() * shift,
            area.y + area.height / 2. + angle.sin() * shift,
        ];
        let path = super::super::outline::Traces::path(|pen| {
            pen.start([x, y]);
            pen.line([x + reach * start.cos(), y + reach * start.sin()]);
            super::super::infinite::sweep([x, y], reach, start, end, pen);
            pen.close();
        })?;
        let label = (slice.fraction >= 0.015).then(|| {
            let share = (slice.fraction * 8.).min(1.);
            let distance = reach * (1. - share / 2.);
            let size = (4. + (radius / 7. - 4.) * share).ceil().max(1.);
            let center = [x + distance * angle.cos(), y + distance * angle.sin()];
            (format!("{}%", slice.percent), size, center)
        });
        Some(Self { series: slice.series, path, label })
    }
}

pub struct ChartBullet {
    pub series: usize,
    pub frame: Frame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartTooltipInk {
    Text,
    SoftText,
    Secondary,
    Series(usize),
}

pub enum ChartTooltipMark {
    Text {
        text: String,
        bold: bool,
        ink: ChartTooltipInk,
        baseline: [f64; 2],
    },
    Currency {
        currency: String,
        ink: ChartTooltipInk,
        origin: [f64; 2],
    },
}

pub struct ChartTooltipPlan {
    pub x: f64,
    pub width: f64,
    pub height: f64,
    pub corner_radius: f64,
    pub marks: Vec<ChartTooltipMark>,
}

pub struct ChartTooltipInfo {
    pub tooltip: Tooltip,
    pub title: String,
    pub anchor_x: f64,
    pub glass: bool,
}

impl ChartTooltipInfo {
    pub fn plan(
        &self,
        container_width: f64,
        scale: f64,
        text_width: impl FnMut(&str, bool) -> f64,
    ) -> ChartTooltipPlan {
        let drawing = loom_charts::TooltipDrawing::new(&self.tooltip, &self.title, self.glass, text_width);
        let origin_x = loom_charts::TooltipLayout::origin_x(
            self.anchor_x,
            drawing.layout.size.width,
            container_width,
        );
        let map_ink = |ink: loom_charts::Ink| match ink {
            loom_charts::Ink::Text => ChartTooltipInk::Text,
            loom_charts::Ink::SoftText => ChartTooltipInk::SoftText,
            loom_charts::Ink::Secondary => ChartTooltipInk::Secondary,
            loom_charts::Ink::Series(i) => ChartTooltipInk::Series(i),
        };
        let marks = drawing
            .marks
            .into_iter()
            .map(|mark| match mark {
                loom_charts::Mark::Text { text, bold, ink, baseline } => ChartTooltipMark::Text {
                    text,
                    bold,
                    ink: map_ink(ink),
                    baseline: [baseline.x, baseline.y],
                },
                loom_charts::Mark::Currency { currency, ink, origin } => ChartTooltipMark::Currency {
                    currency,
                    ink: map_ink(ink),
                    origin: [origin.x, origin.y],
                },
            })
            .collect();
        ChartTooltipPlan {
            x: (origin_x * scale).floor() / scale,
            width: drawing.layout.size.width,
            height: drawing.layout.size.height,
            corner_radius: drawing.layout.corner_radius,
            marks,
        }
    }
}

pub struct ChartOverlay {
    pub crosshair: Option<Frame>,
    pub bullets: Vec<ChartBullet>,
    pub tooltip: Option<ChartTooltipInfo>,
}

pub struct StepChart {
    pub sectors: Vec<Sector>,
    pub title: String,
    pub zoom: Option<(String, bool)>,
    pub plot: Frame,
    pub colors: Vec<String>,
    pub bands: Vec<(usize, Vec<loom_charts::Point>)>,
    pub strokes: Vec<(usize, Vec<loom_charts::Point>)>,
    pub dual_axis: bool,
    pub currency: String,
    pub horizontal: Vec<(f64, String)>,
    pub vertical: Vec<(f64, String, bool, Option<usize>)>,
    pub overlay: Option<ChartOverlay>,
}

struct Date {
    year: i64,
    month: &'static str,
    day: i64,
    weekday: &'static str,
    hour: i64,
    minute: i64,
}

impl Date {
    fn read(values: Values<'_>, seconds: f64) -> Option<Self> {
        let mut arena = Arena::default();
        let constants = values.constants;
        let parts = crate::builtins::format_host::finish(
            constants,
            &mut arena,
            81,
            &[Value::Double(seconds)],
            &[Value::Int(0)],
        )
        .ok()?;
        let values = Values {
            constants,
            arena: &arena,
        };
        let get = |key| values.integer(named(values, parts, key).ok()??);
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let weekdays = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        Some(Self {
            year: get("year")?,
            month: months.get((get("month")? - 1) as usize)?,
            day: get("day")?,
            weekday: weekdays.get((get("weekday")? - 1) as usize)?,
            hour: get("hour")?,
            minute: get("minute")?,
        })
    }

    fn format(&self, style: DateStyle) -> String {
        match style {
            DateStyle::Time => format!("{:02}:{:02}", self.hour, self.minute),
            DateStyle::MonthDay => format!("{} {}", self.day, &self.month[..3]),
            DateStyle::Medium => format!("{} {} {}", self.day, &self.month[..3], self.year),
        }
    }
}

fn number(value: f64, digits: usize, grouped: bool) -> String {
    let mut result = format!("{value:.precision$}", precision = digits.min(12));
    let mut index = result.find('.').unwrap_or(result.len());
    if index < result.len() {
        while result.ends_with('0') {
            result.pop();
        }
        if result.ends_with('.') {
            result.pop();
        }
    }
    if grouped {
        while index > 3 + usize::from(value < 0.) {
            index -= 3;
            result.insert(index, ' ');
        }
    }
    result
}

impl ChartSource<'_> {
    pub(super) fn option_value(&self, key: &str) -> Result<Option<Value>> {
        let mut base = self.options;
        for _ in 0..crate::values::VALUE_DEPTH {
            if !matches!(base, Value::Record(_)) {
                break;
            }
            if let Some(value) = named(self.values, base, key)? {
                return Ok(Some(value));
            }
            base = named(self.values, base, "_base")?.unwrap_or(Value::Null);
        }
        Ok(None)
    }

    fn option(&self, key: &str) -> Result<Option<&str>> {
        text(self.values, self.option_value(key)?.unwrap_or(Value::Null))
    }

    fn glass(&self) -> Result<bool> {
        Ok(VisualStyle::parse(self.option("style")?.unwrap_or("")).is_glass())
    }

    fn chart_options(&self, settings: &super::ChartSettings, currency: &str, rate: Option<f64>) -> Result<ChartOptions> {
        let mut strings = ChartStrings::default();
        if let Some(record) = self.option_value("strings")? {
            let read = |key: &str, slot: &mut String| -> Result<()> {
                if let Some(value) = named(self.values, record, key)?
                    && let Some(raw) = text(self.values, value)?
                    && !raw.is_empty()
                {
                    *slot = raw.to_owned();
                }
                Ok(())
            };
            read("total", &mut strings.total)?;
            read("revenueTon", &mut strings.revenue_ton)?;
            read("revenueXtr", &mut strings.revenue_xtr)?;
            read("revenueUsd", &mut strings.revenue_usd)?;
        }
        Ok(ChartOptions {
            x_format: XFormat::parse(self.option("xFormat")?.unwrap_or("")),
            dual_axis: settings.dual_axis,
            zoomable: settings.zoomable,
            zoom_to_pie: settings.zoom_to_pie,
            currency: currency.to_owned(),
            rate: rate.unwrap_or(0.),
            strings,
        })
    }

    pub(crate) fn zoom_label(&self) -> Result<Option<(String, bool)>> {
        self.zoom_label_with_pie(self.pie_zoom.is_some())
    }

    pub(crate) fn zoom_label_with_pie(&self, shows_pie: bool) -> Result<Option<(String, bool)>> {
        let zoomed = self.option_value("zoomed")?.unwrap_or(Value::Null);
        if !shows_pie && !self.values.truth(zoomed)? {
            return Ok(None);
        }
        let strings = self.option_value("strings")?.unwrap_or(Value::Null);
        let label = named(self.values, strings, "zoomOut")?.unwrap_or(Value::Null);
        let label = text(self.values, label)?
            .filter(|s| !s.is_empty())
            .unwrap_or("Zoom Out");
        Ok(Some((format!("‹ {label}"), self.glass()?)))
    }

    pub fn area_fill_alpha(&self) -> Option<f64> {
        (self.kind == ChartKind::Area).then_some(loom_charts::PlotPlan::FILL_ALPHA)
    }

    pub fn mitered_stroke(&self) -> bool {
        self.kind == ChartKind::Step
    }

    pub fn uses_bar_grid(&self, dual_axis: bool) -> bool {
        matches!(
            self.kind,
            ChartKind::Bars | ChartKind::StackedBars | ChartKind::Percent
        ) || (self.kind == ChartKind::Step && !dual_axis)
    }

    pub fn step_chart(&self, bounds: Frame, scale: f64, dark: bool) -> Result<Option<StepChart>> {
        if self.kind != ChartKind::Step {
            return Ok(None);
        }
        self.stroke_chart(bounds, scale, dark)
    }

    pub fn stroke_chart(&self, bounds: Frame, scale: f64, dark: bool) -> Result<Option<StepChart>> {
        if !matches!(
            self.kind,
            ChartKind::Step
                | ChartKind::Line
                | ChartKind::Area
                | ChartKind::StackedArea
                | ChartKind::Percent
                | ChartKind::Pie
        ) || bounds.width <= 32.
        {
            return Ok(None);
        }
        let full_data = self.data(1 << 20)?;
        let settings = self.settings()?;
        let selection = self.selection(&full_data)?;
        if selection.stage != ChartStage::Plot || full_data.is_empty() {
            return Ok(None);
        }
        let pie_zoom = self.pie_zoom.clone();
        let effective_kind = if pie_zoom.is_some() { ChartKind::Pie } else { self.kind };
        let (data, selected_pie) = if let Some((window, zoom_range)) = &pie_zoom {
            let sliced = slice_data(&full_data, window.clone());
            let selected = crate::controls::charts::PieZoom::paged_index(
                (zoom_range.lower + zoom_range.upper) * 0.5,
                sliced.len(),
            );
            (sliced, Some(selected))
        } else {
            (full_data, None)
        };
        let format = resolved_x_format(
            XFormat::parse(self.option("xFormat")?.unwrap_or("")),
            data.x(),
            data.step_interval(),
        );
        let mut title = self.option("title")?.unwrap_or("").to_owned();
        if !selection.header {
            title.clear();
        }
        if title.is_empty() && selection.header {
            if let Some(selected) = selected_pie
                && let Some(&day) = data.x().get(selected)
                && let Some(date) = Date::read(self.values, day)
            {
                title = format!("{}, {} {} {}", date.weekday, date.day, date.month, date.year);
            } else if let Some(range) = range_title(
                data.x(),
                selection.range,
                format,
                data.step_interval(),
                effective_kind,
                selection.dual_axis,
            ) && let (Some(a), Some(b)) = (
                Date::read(self.values, range.from),
                Date::read(self.values, range.to),
            ) {
                title = if (a.year, a.month, a.day) == (b.year, b.month, b.day) {
                    format!("{}, {} {} {}", a.weekday, a.day, a.month, a.year)
                } else {
                    format!(
                        "{} - {}",
                        a.format(DateStyle::Medium),
                        b.format(DateStyle::Medium)
                    )
                };
            }
        }
        let colors = self.series_colors(dark)?;
        let mut bands = Vec::new();
        let mut strokes = Vec::new();
        let mut pie_slices = Vec::new();
        let mut plot = Frame::default();
        if effective_kind == ChartKind::Pie {
            plot = self.plot_frame(bounds, selection.header);
            pie_slices = selection.pie(&data, None, selected_pie);
        } else {
            ChartPlot {
                shown: self.shown,
                ..Default::default()
            }
            .draw(&data, effective_kind, &selection, bounds, scale, |area, mark| {
                plot = area;
                if let ChartMark::Pie(slice) = mark {
                    pie_slices.push(slice);
                }
                if let ChartMark::Series(series) = mark {
                    match series.shape {
                        Shape::Line { points, .. } => strokes.push((series.series, points.to_vec())),
                        Shape::Band { points } => bands.push((series.series, points.to_vec())),
                        Shape::Bars { .. } => {}
                    }
                }
            })
            .map_err(|_| Error::InvalidReference)?;
        }
        if plot.width <= 0. {
            return Ok(None);
        }
        let currency = self.option("currency")?.unwrap_or("");
        let rate = self
            .option_value("rate")?
            .and_then(|v| self.values.double(v))
            .filter(|r| r.is_finite() && *r > 0.);
        let chart_options = self.chart_options(&settings, currency, rate)?;
        let glass = self.glass()?;
        let local_plot = Frame {
            x: plot.x - bounds.x,
            y: plot.y - bounds.y,
            width: plot.width,
            height: plot.height,
        };
        if effective_kind == ChartKind::Pie {
            let hovered_slice = self.hovered.and_then(|[hx, hy]| {
                let point = Point { x: hx - local_plot.x, y: hy - local_plot.y };
                let center = Point { x: plot.width / 2., y: plot.height / 2. };
                hit_pie(point, center, plot.width.min(plot.height) / 2., &pie_slices)
            });
            let slice_count = pie_slices.len();
            let mut sectors = Vec::with_capacity(slice_count);
            for (index, &slice) in pie_slices.iter().enumerate() {
                let pop = if hovered_slice == Some(index) { 1. } else { 0. };
                if let Some(sector) = Sector::new(plot, slice, slice_count, pop) {
                    sectors.push(sector);
                }
            }
            let zoomed = settings.zoomed || pie_zoom.is_some();
            let overlay = hovered_slice.and_then(|index| {
                let slice = pie_slices.get(index)?;
                let tooltip = Tooltip::pie(&data, &chart_options, zoomed, slice.series, slice.sum)?;
                Some(ChartOverlay {
                    crosshair: None,
                    bullets: Vec::new(),
                    tooltip: Some(ChartTooltipInfo {
                        tooltip,
                        title: String::new(),
                        anchor_x: plot.width / 4.,
                        glass,
                    }),
                })
            });
            return Ok(Some(StepChart {
                sectors,
                title,
                zoom: if selection.header {
                    self.zoom_label()?
                } else {
                    None
                },
                plot,
                colors,
                bands,
                strokes,
                dual_axis: selection.dual_axis,
                currency: currency.to_owned(),
                horizontal: Vec::new(),
                vertical: Vec::new(),
                overlay,
            }));
        }
        let mut chart = StepChart {
            sectors: Vec::new(),
            title,
            zoom: if selection.header {
                self.zoom_label()?
            } else {
                None
            },
            plot,
            colors,
            bands,
            strokes,
            dual_axis: selection.dual_axis,
            currency: currency.to_owned(),
            horizontal: Vec::new(),
            vertical: Vec::new(),
            overlay: None,
        };
        let mut indices = Vec::new();
        x_tick_indices(
            data.x(),
            XTicks {
                plot_width: plot.width,
                side_inset: 16.,
                format,
                step_interval: data.step_interval(),
                range: selection.range,
                kind: self.kind,
            },
            &mut indices,
        );
        let start = data.x_min() - data.leading_interval(self.kind);
        let span = (data.x_max() - start).max(1e-9);
        let low = start + selection.range.lower * span;
        let width = (start + selection.range.upper * span - low).max(1e-9);
        for index in indices {
            let x = data.x()[index];
            let label = x_label(x, format)
                .text(|t, s| Date::read(self.values, t).map_or_else(String::new, |d| d.format(s)));
            chart.horizontal.push((plot.x + (x - low) / width * plot.width, label));
        }
        let (left, right) = selection
            .y_range(&data, self.kind, None)
            .map_err(|_| Error::InvalidReference)?;
        let visible = std::array::from_fn(|i| selection.visible.get(i).copied().unwrap_or(true));
        let (left, right) = super::scale_motion::scales(
            left,
            right,
            plot.height,
            visible,
            self.kind == ChartKind::Percent,
        );
        let mut push_ticks = |ticks: loom_charts::YTicks, is_right: bool| {
            let index = usize::from(is_right);
            for tick in ticks.ticks {
                let label = match tick.label {
                    TickLabel::Text(value) => value,
                    TickLabel::Decimal { value, suffix } => {
                        number(value, ticks.fraction_digits, ticks.groups_digits) + suffix
                    }
                };
                let y = plot.y + plot.height - tick.normalized_y * plot.height;
                chart.vertical.push((
                    y,
                    label,
                    is_right,
                    (selection.dual_axis && index < chart.colors.len()).then_some(index),
                ));
            }
        };
        let shown_left = self.shown.map_or_else(|| left.range(), |range| range.left);
        let shown_right = right.map(|s| {
            self.shown
                .and_then(|range| range.right)
                .unwrap_or_else(|| s.range())
        });
        push_ticks(vertical_ticks(left, shown_left, currency, None), false);
        if !currency.is_empty() && rate.is_some() {
            push_ticks(vertical_ticks(left, shown_left, currency, rate), true);
        } else if let Some(s) = right {
            push_ticks(vertical_ticks(s, shown_right.unwrap_or_else(|| s.range()), "", None), true);
        }
        if let Some([hx, hy]) = self.hovered
            && hx >= local_plot.x - 8.
            && hx <= local_plot.x + local_plot.width + 8.
            && hy >= local_plot.y
            && hy <= local_plot.y + local_plot.height
        {
            let hit = hit_test(
                data.x(),
                HitTest {
                    range: selection.range,
                    normalized_x: (hx - local_plot.x) / local_plot.width,
                    step_interval: data.step_interval(),
                    midpoint: self.kind.is_bar() || self.kind == ChartKind::Step && selection.dual_axis,
                    leading_interval: data.leading_interval(self.kind),
                },
            );
            if let Some(hit) = hit.filter(|hit| hit.index < data.len()) {
                let index = hit.index;
                let end = data.x()[index];
                let vis_hi = start + selection.range.upper * span;
                let mut x_value = end;
                let mut visible_point = true;
                if self.kind == ChartKind::Step {
                    let prev = if index == 0 { start } else { data.x()[index - 1] };
                    if prev > vis_hi {
                        visible_point = false;
                    } else if end < low
                        && (selection.dual_axis
                            || index + 1 >= data.len()
                            || low - end > data.x()[index + 1] - low)
                    {
                        visible_point = false;
                    } else {
                        let anchor = if selection.dual_axis { prev + (end - prev) * 0.5 } else { end };
                        x_value = anchor.clamp(low, vis_hi);
                    }
                }
                if visible_point {
                    let px = (x_value - low) / width * plot.width;
                    let line_x = if self.kind == ChartKind::Step {
                        px.floor().min((plot.width - 1.).max(0.))
                    } else {
                        px.floor()
                    };
                    let crosshair = (!self.kind.is_bar()).then_some(Frame {
                        x: line_x,
                        y: 0.,
                        width: 1.,
                        height: plot.height,
                    });
                    let mut bullets = Vec::new();
                    if matches!(self.kind, ChartKind::Line | ChartKind::Area | ChartKind::Step) {
                        for (series_index, series) in data.series().iter().enumerate() {
                            if !selection.visible.get(series_index).copied().unwrap_or(true) {
                                continue;
                            }
                            let Some(&val) = series.values().get(index) else {
                                continue;
                            };
                            let y_range = if selection.dual_axis && series_index == 1 {
                                shown_right.unwrap_or(shown_left)
                            } else {
                                shown_left
                            };
                            let denom = (y_range.upper - y_range.lower).max(1e-9);
                            let py = plot.height - (val - y_range.lower) / denom * plot.height;
                            bullets.push(ChartBullet {
                                series: series_index,
                                frame: Frame {
                                    x: px - 4.,
                                    y: py - 4.,
                                    width: 8.,
                                    height: 8.,
                                },
                            });
                        }
                    }
                    let tooltip = Tooltip::new(
                        &data,
                        self.kind,
                        &chart_options,
                        &selection.visible,
                        settings.zoomed,
                        index,
                    )
                    .map(|tip| {
                        let title = tip.title.text(|t, s| {
                            Date::read(self.values, t).map_or_else(String::new, |d| d.format(s))
                        });
                        ChartTooltipInfo {
                            tooltip: tip,
                            title,
                            anchor_x: local_plot.x + px,
                            glass,
                        }
                    });
                    chart.overlay = Some(ChartOverlay {
                        crosshair,
                        bullets,
                        tooltip,
                    });
                }
            }
        }
        Ok(Some(chart))
    }
}

fn slice_data(data: &loom_charts::ChartData, window: std::ops::Range<usize>) -> loom_charts::ChartData {
    let start = window.start.min(data.len());
    let end = window.end.min(data.len());
    let x = data.x()[start..end].to_vec();
    let series = data
        .series()
        .iter()
        .map(|s| {
            let s_start = start.min(s.values().len());
            let s_end = end.min(s.values().len());
            (s.name().to_owned(), s.values()[s_start..s_end].to_vec())
        })
        .collect();
    loom_charts::ChartData::from_samples(x, series)
}

pub struct StepPreview {
    pub colors: Vec<String>,
    pub bands: Vec<(usize, Vec<loom_charts::Point>)>,
    pub strokes: Vec<(usize, Vec<loom_charts::Point>)>,
    pub bars: Vec<(usize, Vec<loom_charts::Rect>)>,
    pub lower: f64,
    pub upper: f64,
    pub glass: bool,
}

pub struct LegendChip {
    pub title: String,
    pub color: String,
    pub active: bool,
    pub shift: f64,
}

pub struct ChartLegend {
    pub chips: Vec<LegendChip>,
    pub glass: bool,
}

impl ChartSource<'_> {
    pub fn chart_legend(&self, dark: bool) -> Result<Option<ChartLegend>> {
        let mut styles = Vec::new();
        for index in 0..self.series.len() {
            if let Some(style) = self.series_style(index)? {
                styles.push(style);
            }
        }
        if styles.len() < 2 {
            return Ok(None);
        }
        let ids: Vec<_> = styles.iter().map(|s| s.id.as_str()).collect();
        let visible = self.visibility(&ids)?;
        let mut chips = Vec::with_capacity(styles.len());
        for (index, (style, active)) in styles.into_iter().zip(visible).enumerate() {
            let color = if dark && style.dark_color != Value::Null {
                style.dark_color
            } else {
                style.color
            };
            let shift = self
                .chip_shake
                .filter(|(shaken, _)| *shaken == index)
                .map_or(0., |(_, offset)| offset);
            chips.push(LegendChip {
                title: style.name,
                color: text(self.values, color)?.unwrap_or("").to_owned(),
                active,
                shift,
            });
        }
        Ok(Some(ChartLegend {
            chips,
            glass: self.glass()?,
        }))
    }

    fn series_colors(&self, dark: bool) -> Result<Vec<String>> {
        let mut colors = Vec::new();
        for index in 0..self.series.len() {
            if let Some(style) = self.series_style(index)? {
                let color = if dark && style.dark_color != Value::Null {
                    style.dark_color
                } else {
                    style.color
                };
                colors.push(text(self.values, color)?.unwrap_or("").to_owned());
            }
        }

        Ok(colors)
    }

    pub fn step_preview(&self, area: Frame, scale: f64, dark: bool) -> Result<Option<StepPreview>> {
        if self.kind != ChartKind::Step {
            return Ok(None);
        }
        self.stroke_preview(area, scale, dark)
    }

    pub fn stroke_preview(&self, area: Frame, scale: f64, dark: bool) -> Result<Option<StepPreview>> {
        use loom_charts::{PlotInput, PlotLayout, Size, Span, y_range};
        if !matches!(
            self.kind,
            ChartKind::Step
                | ChartKind::Line
                | ChartKind::Area
                | ChartKind::StackedArea
                | ChartKind::Percent
                | ChartKind::Pie
        ) || area.width <= 1.
            || area.height <= 1.
        {
            return Ok(None);
        }
        let full_data = self.data(1 << 20)?;
        let selection = self.selection(&full_data)?;
        if selection.stage != ChartStage::Plot || full_data.is_empty() {
            return Ok(None);
        }
        let (data, preview_kind, range) = if let Some((window, zoom_range)) = &self.pie_zoom {
            (slice_data(&full_data, window.clone()), ChartKind::StackedBars, *zoom_range)
        } else {
            let kind = if self.kind == ChartKind::Pie { ChartKind::Percent } else { self.kind };
            (full_data, kind, selection.range)
        };
        let colors = self.series_colors(dark)?;
        let weights: Vec<_> = selection.visible.iter().map(|&v| f64::from(v)).collect();
        let (left, right) = y_range(
            &data,
            preview_kind,
            &selection.visible,
            Some(&weights),
            0..data.len(),
            selection.dual_axis,
        )
        .map_err(|_| Error::InvalidReference)?;
        let mut bands = Vec::new();
        let mut strokes = Vec::new();
        let mut bars = Vec::new();
        let input = PlotInput {
            data: &data,
            kind: preview_kind,
            size: Size {
                width: area.width,
                height: area.height,
            },
            scale,
            range: Span::new(0., 1.),
            left,
            right,
            weights: &weights,
            hovered: None,
            preview: true,
        };
        PlotLayout::default()
            .paths(&input, |path| match path.shape {
                Shape::Line { points, .. } => strokes.push((path.series, points.to_vec())),
                Shape::Band { points } => bands.push((path.series, points.to_vec())),
                Shape::Bars { rects, .. } => bars.push((path.series, rects.to_vec())),
            })
            .map_err(|_| Error::InvalidReference)?;
        let glass = self.glass()?;
        Ok(Some(StepPreview {
            colors,
            bands,
            strokes,
            bars,
            lower: range.lower,
            upper: range.upper,
            glass,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn grouped_axis_numbers_use_space_separators() {
        assert_eq!(number(5000., 2, true), "5 000");
        assert_eq!(number(-1234567.5, 2, true), "-1 234 567.5");
        assert_eq!(number(5000., 2, false), "5000");
    }
}
