use super::{ChartKind, ChartMark, ChartPlot, ChartSource, ChartStage, Value, Values, named, text};
use crate::model::Frame;
use crate::values::{Arena, Error, Result};
use loom_charts::{
    DateStyle, Shape, TickLabel, XFormat, XTicks, range_title, resolved_x_format, vertical_ticks,
    x_label, x_tick_indices,
};

pub struct StepChart {
    pub title: String,
    pub zoom: Option<(String, bool)>,
    pub plot: Frame,
    pub colors: Vec<String>,
    pub strokes: Vec<(usize, Vec<loom_charts::Point>)>,
    pub dual_axis: bool,
    pub horizontal: Vec<(f64, String)>,
    pub vertical: Vec<(f64, String, bool, Option<usize>)>,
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
        Ok(loom_charts::VisualStyle::parse(self.option("style")?.unwrap_or("")).is_glass())
    }

    pub(crate) fn zoom_label(&self) -> Result<Option<(String, bool)>> {
        let zoomed = self.option_value("zoomed")?.unwrap_or(Value::Null);
        if !self.values.truth(zoomed)? {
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

    pub fn step_chart(&self, bounds: Frame, scale: f64, dark: bool) -> Result<Option<StepChart>> {
        if self.kind != ChartKind::Step {
            return Ok(None);
        }
        self.stroke_chart(bounds, scale, dark)
    }

    pub fn stroke_chart(&self, bounds: Frame, scale: f64, dark: bool) -> Result<Option<StepChart>> {
        if !matches!(
            self.kind,
            ChartKind::Step | ChartKind::Line | ChartKind::Area
        ) || bounds.width <= 32.
        {
            return Ok(None);
        }
        let data = self.data(1 << 20)?;
        let selection = self.selection(&data)?;
        if selection.stage != ChartStage::Plot || data.is_empty() {
            return Ok(None);
        }
        let format = resolved_x_format(
            XFormat::parse(self.option("xFormat")?.unwrap_or("")),
            data.x(),
            data.step_interval(),
        );
        let mut title = self.option("title")?.unwrap_or("").to_owned();
        if !selection.header {
            title.clear();
        }
        if title.is_empty()
            && selection.header
            && let Some(range) = range_title(
                data.x(),
                selection.range,
                format,
                data.step_interval(),
                self.kind,
                selection.dual_axis,
            )
            && let (Some(a), Some(b)) = (
                Date::read(self.values, range.from),
                Date::read(self.values, range.to),
            )
        {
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
        let colors = self.series_colors(dark)?;
        let mut strokes = Vec::new();
        let mut plot = Frame::default();
        ChartPlot {
            shown: self.shown,
            ..Default::default()
        }
        .draw(&data, self.kind, &selection, bounds, scale, |area, mark| {
            plot = area;
            if let ChartMark::Series(series) = mark
                && let Shape::Line { points, .. } = series.shape
            {
                strokes.push((series.series, points.to_vec()));
            }
        })
        .map_err(|_| Error::InvalidReference)?;
        if plot.width <= 0. {
            return Ok(None);
        }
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
        let mut horizontal = Vec::new();
        let start = data.x_min() - data.leading_interval(self.kind);
        let span = (data.x_max() - start).max(1e-9);
        let low = start + selection.range.lower * span;
        let width = (start + selection.range.upper * span - low).max(1e-9);
        for index in indices {
            let x = data.x()[index];
            let label = x_label(x, format)
                .text(|t, s| Date::read(self.values, t).map_or_else(String::new, |d| d.format(s)));
            horizontal.push((plot.x + (x - low) / width * plot.width, label));
        }
        let (left, right) = selection
            .y_range(&data, self.kind, None)
            .map_err(|_| Error::InvalidReference)?;
        let visible = std::array::from_fn(|i| selection.visible.get(i).copied().unwrap_or(true));
        let (left, right) = super::scale_motion::scales(left, right, plot.height, visible);
        let currency = self.option("currency")?.unwrap_or("");
        let mut vertical = Vec::new();
        for (index, s) in [Some(left), right].into_iter().enumerate() {
            let Some(s) = s else {
                continue;
            };
            let current = self.shown.and_then(|range| {
                if index == 0 {
                    Some(range.left)
                } else {
                    range.right
                }
            });
            let ticks = vertical_ticks(s, current.unwrap_or_else(|| s.range()), currency, None);
            for tick in ticks.ticks {
                let label = match tick.label {
                    TickLabel::Text(value) => value,
                    TickLabel::Decimal { value, suffix } => {
                        number(value, ticks.fraction_digits, ticks.groups_digits) + suffix
                    }
                };
                let y = plot.y + plot.height - tick.normalized_y * plot.height;
                vertical.push((
                    y,
                    label,
                    index == 1,
                    (selection.dual_axis && index < colors.len()).then_some(index),
                ));
            }
        }
        Ok(Some(StepChart {
            title,
            zoom: if selection.header {
                self.zoom_label()?
            } else {
                None
            },
            plot,
            colors,
            strokes,
            dual_axis: selection.dual_axis,
            horizontal,
            vertical,
        }))
    }
}

pub struct StepPreview {
    pub colors: Vec<String>,
    pub strokes: Vec<(usize, Vec<loom_charts::Point>)>,
    pub lower: f64,
    pub upper: f64,
    pub glass: bool,
}

pub struct LegendChip {
    pub title: String,
    pub color: String,
    pub active: bool,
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
        for (style, active) in styles.into_iter().zip(visible) {
            let color = if dark && style.dark_color != Value::Null {
                style.dark_color
            } else {
                style.color
            };
            chips.push(LegendChip {
                title: style.name,
                color: text(self.values, color)?.unwrap_or("").to_owned(),
                active,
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
            ChartKind::Step | ChartKind::Line | ChartKind::Area
        ) || area.width <= 1.
            || area.height <= 1.
        {
            return Ok(None);
        }
        let data = self.data(1 << 20)?;
        let selection = self.selection(&data)?;
        if selection.stage != ChartStage::Plot || data.is_empty() {
            return Ok(None);
        }
        let colors = self.series_colors(dark)?;
        let weights: Vec<_> = selection.visible.iter().map(|&v| f64::from(v)).collect();
        let (left, right) = y_range(
            &data,
            self.kind,
            &selection.visible,
            Some(&weights),
            0..data.len(),
            selection.dual_axis,
        )
        .map_err(|_| Error::InvalidReference)?;
        let mut strokes = Vec::new();
        let input = PlotInput {
            data: &data,
            kind: self.kind,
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
            .paths(&input, |path| {
                if let Shape::Line { points, .. } = path.shape {
                    strokes.push((path.series, points.to_vec()));
                }
            })
            .map_err(|_| Error::InvalidReference)?;
        let glass = self.glass()?;
        Ok(Some(StepPreview {
            colors,
            strokes,
            lower: selection.range.lower,
            upper: selection.range.upper,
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
