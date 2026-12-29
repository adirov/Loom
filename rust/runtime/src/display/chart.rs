use super::{Command, Step};
use crate::access::named;
use crate::controls::charts::Charts;
use crate::layout::page::PageLayout;
use crate::layout::tree::Kind;
use crate::model::Value;
use crate::session::Session;
use crate::values::{Error, Result, Values};
use loom_charts::{ChartData, ChartKind};

#[derive(Clone)]
pub struct ChartSource<'a> {
    pub motion: Option<&'a scale_motion::ChartMotion>,
    shown: Option<scale_motion::Shown>,
    chosen_range: Option<loom_charts::Span>,
    picked: Option<Vec<String>>,
    hovered: Option<[f64; 2]>,
    chip_shake: Option<(usize, f64)>,
    pie_zoom: Option<(std::ops::Range<usize>, loom_charts::Span)>,
    values: Values<'a>,
    pub kind: ChartKind,
    pub axis: &'a [Value],
    pub series: &'a [Value],
    pub options: Value,
    pub range: Value,
    pub visible: Value,
}

pub struct ChartSeriesStyle<'a> {
    pub id: String,
    pub name: String,
    pub color: Value,
    pub dark_color: Value,
    pub samples: &'a [Value],
}

fn list(values: Values<'_>, value: Value) -> Result<&[Value]> {
    match value {
        Value::List(range) => values.list(range),
        _ => Ok(&[]),
    }
}

fn text(values: Values<'_>, value: Value) -> Result<Option<&str>> {
    match value {
        Value::String(id) => values.string(id).map(Some),
        _ => Ok(None),
    }
}

impl Command {
    pub fn chart<'a>(
        &self,
        session: &'a Session<'_>,
        layout: &'a PageLayout,
    ) -> Result<Option<ChartSource<'a>>> {
        let Step::Control {
            kind: kind @ (Kind::Chart | Kind::ChartPreview | Kind::ChartLegend),
            ..
        } = self.step
        else {
            return Ok(None);
        };
        let instance = session
            .instances()
            .get(self.instance as usize)
            .ok_or(Error::InvalidReference)?;
        if instance.kind != kind as u8
            || layout.element(self.instance as usize) != Some(self.element)
        {
            return Err(Error::InvalidReference);
        }
        let properties = instance
            .properties
            .slice(session.properties())
            .ok_or(Error::InvalidReference)?;
        let mut source = ChartSource::read(session.values(), properties)?;
        source.shown = layout.step_scales.shown(self.element);
        source.motion = layout.step_scales.view(self.element);
        source.choose(&layout.charts, self.element);
        Ok(Some(source))
    }
}

impl PageLayout {
    pub fn chart_placeholder(&self, element: u32) -> (bool, bool, Option<f64>) {
        (self.step_scales.loading(element), self.step_scales.reduces_motion,
            self.step_scales.leaving_placeholder(element).map(|(_, progress)| progress))
    }
}

pub(crate) struct ChartSettings {
    pub minimum: f64,
    pub dual_axis: bool,
    pub header: bool,
    pub loading: bool,
    pub zoomable: bool,
    pub zoomed: bool,
    pub zoom_to_pie: bool,
    pub paged: bool,
}

impl<'a> ChartSource<'a> {
    pub(crate) fn choose(&mut self, charts: &Charts, element: u32) {
        self.chosen_range = charts.range(element);
        self.picked = charts.picked(element).map(<[String]>::to_vec);
        self.hovered = charts.hovered(element);
        self.chip_shake = charts.chip_shake(element);
        self.pie_zoom = charts.pie_zoom(element).map(|zoom| (zoom.window.clone(), zoom.range));
    }

    pub(crate) fn read(values: Values<'a>, properties: &[crate::session::EvaluatedProperty]) -> Result<Self> {
        let get = |key| {
            properties
                .iter()
                .rev()
                .find(|p| p.key == key)
                .map_or(Value::Null, |p| p.value)
        };
        let series = list(values, get(207))?;
        Ok(Self {
            shown: None,
            chosen_range: None,
            motion: None,
            picked: None,
            hovered: None,
            chip_shake: None,
            pie_zoom: None,
            values,
            kind: ChartKind::parse(text(values, get(206))?.unwrap_or("line")),
            axis: list(values, get(208))?,
            series: &series[..series.len().min(ChartData::SERIES_LIMIT)],
            range: get(209),
            visible: get(210),
            options: get(211),
        })
    }
}

impl<'a> ChartSource<'a> {
    pub fn series_style(&self, index: usize) -> Result<Option<ChartSeriesStyle<'a>>> {
        let Some(&record @ Value::Record(_)) = self.series.get(index) else {
            return Ok(None);
        };
        let get = |key| named(self.values, record, key).map(|v| v.unwrap_or(Value::Null));
        let id = text(self.values, get("id")?)?.map_or_else(|| format!("y{index}"), str::to_owned);
        let name = text(self.values, get("name")?)?
            .or(text(self.values, get("title")?)?)
            .unwrap_or(&id)
            .to_owned();
        Ok(Some(ChartSeriesStyle {
            id,
            name,
            color: get("color")?,
            dark_color: get("darkColor")?,
            samples: list(self.values, get("values")?)?,
        }))
    }

    pub fn data(&self, max_samples: usize) -> Result<ChartData> {
        let mut styles = Vec::new();
        for index in 0..self.series.len() {
            if let Some(style) = self.series_style(index)? {
                styles.push(style);
            }
        }
        let count = if self.axis.is_empty() {
            styles.iter().map(|s| s.samples.len()).max().unwrap_or(0)
        } else {
            self.axis.len()
        };
        if count
            .checked_mul(styles.len() + 1)
            .is_none_or(|n| n > max_samples)
        {
            return Err(Error::Limit("prepared chart samples"));
        }
        let number = |&v: &Value| self.values.double(v).unwrap_or(0.);
        let x = self.axis.iter().map(number).collect();
        let series = styles
            .into_iter()
            .map(|s| (s.name, s.samples.iter().take(count).map(number).collect()))
            .collect();
        Ok(ChartData::from_samples(x, series))
    }
}

#[derive(Debug, PartialEq)]
pub enum ChartStage {
    Plot,
    Skeleton,
    Error(String),
}

pub struct ChartSelection {
    pub weights: Vec<f64>,
    pub range: loom_charts::Span,
    pub visible: Vec<bool>,
    pub dual_axis: bool,
    pub header: bool,
    pub stage: ChartStage,
}

impl ChartSource<'_> {
    pub fn target_range(&self) -> Result<loom_charts::Span> {
        self.shown_range(self.settings()?.minimum)
    }

    pub fn axes(&self) -> Option<(loom_charts::Span, Option<loom_charts::Span>)> {
        self.shown.map(|s| (s.left, s.right))
    }

    pub fn zoomed_to_pie(&self) -> bool { self.pie_zoom.is_some() }

    pub fn previous(&self, layout: &PageLayout, element: u32) -> Option<(Self, f64)> {
        let (zoom, progress) = layout.step_scales.previous(element)?;
        let mut old = self.clone();
        old.pie_zoom = zoom.map(|z| (z.window.clone(), z.range));
        old.hovered = None;
        old.motion = None;
        old.shown = None;
        Some((old, progress))
    }

    pub fn shows_pie(&self) -> bool { self.kind == ChartKind::Pie || self.pie_zoom.is_some() }

    pub fn error_message(&self) -> Result<Option<&str>> {
        let mut base = self.options;
        for _ in 0..crate::values::VALUE_DEPTH {
            if !matches!(base, Value::Record(_)) {
                return Ok(None);
            }
            if let Some(value) = named(self.values, base, "error")?
                && let Some(message) = text(self.values, value)?
            {
                return Ok((!message.is_empty()).then_some(message));
            }
            base = named(self.values, base, "_base")?.unwrap_or(Value::Null);
        }
        if matches!(base, Value::Record(_)) {
            return Err(Error::Limit("chart options depth"));
        }
        Ok(None)
    }

    pub(crate) fn settings(&self) -> Result<ChartSettings> {
        let mut base = self.options;
        let mut options = Vec::new();
        while matches!(base, Value::Record(_)) {
            if options.len() == crate::values::VALUE_DEPTH {
                return Err(Error::Limit("chart options depth"));
            }
            options.push(base);
            base = named(self.values, base, "_base")?.unwrap_or(Value::Null);
        }
        let mut found = ChartSettings {
            minimum: 0.05,
            dual_axis: false,
            header: true,
            loading: false,
            zoomable: false,
            zoomed: false,
            zoom_to_pie: false,
            paged: false,
        };
        for options in options.into_iter().rev() {
            if let Some(value) = named(self.values, options, "minRange")?
                && let Some(n) = self.values.double(value).filter(|n| n.is_finite())
            {
                found.minimum = n.clamp(0.005, 1.);
            }
            for (name, flag) in [
                ("header", &mut found.header),
                ("loading", &mut found.loading),
                ("dualAxis", &mut found.dual_axis),
                ("zoomable", &mut found.zoomable),
                ("zoomed", &mut found.zoomed),
                ("zoomToPie", &mut found.zoom_to_pie),
                ("paged", &mut found.paged),
            ] {
                if let Some(value) = named(self.values, options, name)? {
                    *flag = self.values.truth(value)?;
                }
            }
        }
        Ok(found)
    }

    pub(crate) fn bound_range(&self, minimum: f64) -> Result<loom_charts::Span> {
        let bound = |keys: [&str; 3]| -> Result<Option<f64>> {
            for key in keys {
                if let Some(value) = named(self.values, self.range, key)? {
                    return Ok(self.values.double(value));
                }
            }
            Ok(None)
        };
        let (low, high) = match list(self.values, self.range)? {
            [low, high, ..] => (self.values.double(*low), self.values.double(*high)),
            _ => (
                bound(["lower", "min", "start"])?,
                bound(["upper", "max", "end"])?,
            ),
        };
        Ok(loom_charts::clamped_range(low.unwrap_or(0.), high.unwrap_or(1.), minimum))
    }

    pub(crate) fn shown_range(&self, minimum: f64) -> Result<loom_charts::Span> {
        self.chosen_range.map_or_else(|| self.bound_range(minimum), Ok)
    }

    pub(crate) fn stage(&self, settings: &ChartSettings) -> Result<ChartStage> {
        Ok(if let Some(error) = self.error_message()? {
            ChartStage::Error(error.to_owned())
        } else if settings.loading {
            ChartStage::Skeleton
        } else {
            ChartStage::Plot
        })
    }

    pub(crate) fn plot_frame(&self, bounds: crate::model::Frame, header: bool) -> crate::model::Frame {
        let top = if header { 40. } else { 12. };
        crate::model::Frame {
            x: bounds.x + 16.,
            y: bounds.y + top,
            width: (bounds.width - 32.).max(1.),
            height: (bounds.height - top - 35.).max(1.),
        }
    }

    fn styles(&self) -> Result<Vec<ChartSeriesStyle<'_>>> {
        (0..self.series.len()).filter_map(|index| self.series_style(index).transpose()).collect()
    }

    pub(crate) fn ids(&self) -> Result<Vec<String>> {
        Ok(self.styles()?.into_iter().map(|style| style.id).collect())
    }

    pub(crate) fn names(&self) -> Result<Vec<String>> {
        Ok(self.styles()?.into_iter().map(|style| style.name).collect())
    }

    pub fn selection(&self, data: &ChartData) -> Result<ChartSelection> {
        let settings = self.settings()?;
        let range = self.shown_range(settings.minimum)?;
        let ids = self.ids()?;
        let shown: Vec<_> = ids.iter().take(data.series().len()).map(String::as_str).collect();
        let visible = self.visibility(&shown)?;
        Ok(ChartSelection {
            weights: self.motion.map_or_else(|| visible.iter().copied().map(f64::from).collect(), |motion| motion.weights.clone()),
            range: self.motion.map_or(range, |motion| motion.range),
            visible,
            dual_axis: settings.dual_axis,
            header: settings.header,
            stage: self.stage(&settings)?,
        })
    }

    pub(crate) fn visibility(&self, ids: &[&str]) -> Result<Vec<bool>> {
        let mut visible = vec![true; ids.len()];
        if let Some(picked) = &self.picked {
            if !picked.is_empty() {
                for (slot, id) in visible.iter_mut().zip(ids) {
                    *slot = picked.iter().any(|chosen| chosen == id);
                }
                if !visible.contains(&true) {
                    visible.fill(true);
                }
            }
            return Ok(visible);
        }
        match self.visible {
            Value::List(table) => {
                let items = self.values.list(table)?;
                if matches!(items.first(), Some(Value::Bool(_))) {
                    for (slot, &value) in visible.iter_mut().zip(items) {
                        *slot = self.values.truth(value)?;
                    }
                } else if !items.is_empty() {
                    let mut chosen = std::collections::HashSet::new();
                    for &value in items {
                        if let Some(id) = text(self.values, value)? {
                            chosen.insert(id);
                        }
                    }
                    for (slot, id) in visible.iter_mut().zip(ids) {
                        *slot = chosen.contains(id);
                    }
                    if !visible.contains(&true) {
                        visible.fill(true);
                    }
                }
            }
            Value::Record(_) => {
                for (slot, id) in visible.iter_mut().zip(ids) {
                    if let Some(value) = named(self.values, self.visible, id)? {
                        *slot = self.values.truth(value)?;
                    }
                }
                if !visible.contains(&true) {
                    visible.fill(true);
                }
            }
            _ => {}
        }
        Ok(visible)
    }
}

impl ChartSelection {
    pub fn y_range(
        &self,
        data: &ChartData,
        kind: ChartKind,
        weights: Option<&[f64]>,
    ) -> std::result::Result<(loom_charts::Span, Option<loom_charts::Span>), loom_charts::Error>
    {
        let window = loom_charts::scale_window(data.x(), self.range, data.leading_interval(kind));
        loom_charts::y_range(data, kind, &self.visible, weights, window, self.dual_axis)
    }

    pub fn pie(
        &self,
        data: &ChartData,
        weights: Option<&[f64]>,
        selected: Option<usize>,
    ) -> Vec<loom_charts::PieSlice> {
        loom_charts::pie_slices(data, &self.visible, weights, self.range, selected)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChartMark<'a> {
    Series(loom_charts::SeriesPath<'a>),
    Pie(loom_charts::PieSlice),
}

#[derive(Default)]
pub struct ChartPlot {
    shown: Option<scale_motion::Shown>,
    layout: loom_charts::PlotLayout,
}

impl ChartPlot {
    pub fn draw(
        &mut self,
        data: &ChartData,
        kind: ChartKind,
        selection: &ChartSelection,
        bounds: crate::model::Frame,
        scale: f64,
        mut emit: impl FnMut(crate::model::Frame, ChartMark<'_>),
    ) -> std::result::Result<(), loom_charts::Error> {
        use loom_charts::{PlotInput, Size, align_scales, vertical_scale};
        if selection.stage != ChartStage::Plot || data.is_empty() {
            return Ok(());
        }
        if !scale.is_finite()
            || scale <= 0.
            || ![bounds.x, bounds.y, bounds.width, bounds.height]
                .into_iter()
                .all(f64::is_finite)
        {
            return Err(loom_charts::Error::OutOfRange);
        }
        let top = if selection.header { 40. } else { 12. };
        let frame = crate::model::Frame {
            x: bounds.x + 16.,
            y: bounds.y + top,
            width: (bounds.width - 32.).max(1.),
            height: (bounds.height - top - 35.).max(1.),
        };
        if kind == ChartKind::Pie {
            for slice in selection.pie(data, None, None) {
                emit(frame, ChartMark::Pie(slice));
            }
            return Ok(());
        }
        let (left, right) = selection.y_range(data, kind, Some(&selection.weights))?;
        let left = vertical_scale(left, frame.height, kind == ChartKind::Percent);
        let (left, right) = match right {
            Some(r) => {
                let (l, r) = align_scales(
                    left,
                    vertical_scale(r, frame.height, false),
                    selection.visible.first().copied().unwrap_or(true),
                    selection.visible.get(1).copied().unwrap_or(true),
                );
                (l, Some(r.range()))
            }
            None => (left, None),
        };
        let input = PlotInput {
            data,
            kind,
            size: Size {
                width: frame.width,
                height: frame.height,
            },
            scale,
            range: selection.range,
            left: self.shown.map_or(left.range(), |s| s.left),
            right: self.shown.map_or(right, |s| s.right),
            weights: &selection.weights,
            hovered: None,
            preview: false,
        };
        self.layout
            .paths(&input, |path| emit(frame, ChartMark::Series(path)))
    }
}

mod step;
mod scale_motion;
pub use step::{ChartTooltipInk, ChartTooltipMark};
pub(crate) use scale_motion::StepScales;
