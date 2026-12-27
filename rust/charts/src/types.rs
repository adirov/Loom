use crate::number::{max, min};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    ShortSeries,
    MissingWeight,
    OutOfRange,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub lower: f64,
    pub upper: f64,
}

impl Span {
    pub const fn new(lower: f64, upper: f64) -> Self {
        Self { lower, upper }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChartKind {
    Line,
    Area,
    StackedArea,
    Bars,
    StackedBars,
    Percent,
    Step,
    Pie,
}

impl ChartKind {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "area" | "filled" | "lineArea" => Self::Area,
            "stackedArea" | "stacked_area" => Self::StackedArea,
            "bars" | "groupedBars" | "grouped_bars" => Self::Bars,
            "stackedBars" | "stacked_bars" | "bar" => Self::StackedBars,
            "percent" | "percentArea" | "percent_area" => Self::Percent,
            "step" | "stepBars" | "step_bars" | "hourlyStep" | "twoAxisStep" => Self::Step,
            "pie" => Self::Pie,
            _ => Self::Line,
        }
    }

    pub fn starts_at_zero(self) -> bool {
        matches!(self, Self::Bars | Self::StackedBars | Self::StackedArea | Self::Percent)
    }

    pub fn is_bar(self) -> bool {
        matches!(self, Self::Bars | Self::StackedBars)
    }

    pub fn leading_interval(self, step: f64) -> f64 {
        if self.is_bar() || self == Self::Step { step } else { 0.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum XFormat {
    #[default]
    Auto,
    Day,
    Hour,
    Minutes5,
    TimeOfDay,
}

impl XFormat {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "day" | "daily" | "date" => Self::Day,
            "hour" | "hourly" => Self::Hour,
            "minutes5" | "min5" | "5min" => Self::Minutes5,
            "timeOfDay" | "hourOfDay" | "hours" => Self::TimeOfDay,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VisualStyle {
    #[default]
    Glass,
    Classic,
    GlassFill,
}

impl VisualStyle {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "classic" => Self::Classic,
            "glassFill" | "glass_fill" => Self::GlassFill,
            _ => Self::Glass,
        }
    }

    pub fn is_glass(self) -> bool {
        self != Self::Classic
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChartStrings {
    pub total: String,
    pub revenue_ton: String,
    pub revenue_xtr: String,
    pub revenue_usd: String,
}

impl Default for ChartStrings {
    fn default() -> Self {
        Self {
            total: "Total".into(),
            revenue_ton: "Revenue (TON)".into(),
            revenue_xtr: "Revenue".into(),
            revenue_usd: "Revenue in USD".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartOptions {
    pub dual_axis: bool,
    pub x_format: XFormat,
    pub currency: String,
    pub rate: f64,
    pub zoomable: bool,
    pub zoom_to_pie: bool,
    pub strings: ChartStrings,
}

pub fn clamped_range(lower: f64, upper: f64, min_range: f64) -> Span {
    let unit = |value: f64, other: f64| max(0.0, min(1.0, if value.is_finite() { value } else { other }));
    let (mut lower, mut upper) = (unit(lower, 0.0), unit(upper, 1.0));
    if upper < lower {
        std::mem::swap(&mut lower, &mut upper);
    }
    let least = max(0.001, min(1.0, min_range));
    if upper - lower < least {
        if lower + least <= 1.0 {
            upper = lower + least;
        } else {
            lower = max(0.0, 1.0 - least);
            upper = 1.0;
        }
    }
    Span::new(lower, upper)
}

#[derive(Clone, Copy, Debug)]
pub struct RangeSelection {
    external: Span,
    interaction: Option<Span>,
    overview: Option<Span>,
    was_zoomed: bool,
}

impl Default for RangeSelection {
    fn default() -> Self {
        Self { external: Span::new(0.0, 1.0), interaction: None, overview: None, was_zoomed: false }
    }
}

impl RangeSelection {
    pub fn range(&self) -> Span {
        self.interaction.unwrap_or(self.external)
    }

    pub fn keeps_choice(&self) -> bool {
        self.interaction.is_some() || self.overview.is_some()
    }

    pub fn configure(&mut self, range: Span, zoomed: bool, changed_data: bool) {
        if zoomed != self.was_zoomed {
            if zoomed {
                self.overview = self.interaction.take();
            } else {
                self.interaction = self.overview.take();
            }
        } else if changed_data || range != self.external {
            self.interaction = None;
        }
        self.was_zoomed = zoomed;
        self.external = range;
    }

    pub fn select(&mut self, range: Span) {
        self.interaction = Some(range);
    }
}
