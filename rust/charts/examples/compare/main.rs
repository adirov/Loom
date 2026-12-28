#![forbid(unsafe_code)]

mod bench;

use std::fmt::Write as _;
use std::str::Split;

use loom_charts::*;

struct Reader<'a> {
    tokens: std::iter::Peekable<Split<'a, char>>,
}

impl<'a> Reader<'a> {
    fn new(line: &'a str) -> Self {
        Self { tokens: line.split(' ').peekable() }
    }

    fn is_empty(&mut self) -> bool {
        self.tokens.peek().is_none()
    }

    fn token(&mut self) -> &'a str {
        self.tokens.next().expect("token")
    }

    fn int(&mut self) -> i64 {
        self.token().parse().expect("integer")
    }

    fn index(&mut self) -> usize {
        usize::try_from(self.int()).unwrap_or(0)
    }

    fn place(&mut self) -> Option<usize> {
        usize::try_from(self.int()).ok()
    }

    fn flag(&mut self) -> bool {
        self.token() == "1"
    }

    fn number(&mut self) -> f64 {
        self.numbers()[0]
    }

    fn span(&mut self) -> Span {
        Span::new(self.number(), self.number())
    }

    fn maybe<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.tokens.next_if_eq(&"-").is_some() { None } else { Some(read(self)) }
    }

    fn bytes(&mut self) -> Vec<u8> {
        let digits = &self.token().as_bytes()[1..];
        let digit = |byte: u8| if byte < 58 { byte - 48 } else { byte - 87 };
        digits.as_chunks::<2>().0.iter().map(|pair| digit(pair[0]) << 4 | digit(pair[1])).collect()
    }

    fn text(&mut self) -> String {
        String::from_utf8(self.bytes()).expect("text")
    }

    fn numbers(&mut self) -> Vec<f64> {
        self.bytes().as_chunks::<8>().0.iter().map(|bytes| f64::from_be_bytes(*bytes)).collect()
    }

    fn flags(&mut self) -> Vec<bool> {
        self.token()[1..].bytes().map(|byte| byte == b'1').collect()
    }

    fn texts(&mut self) -> Vec<String> {
        (0..self.int()).map(|_| self.text()).collect()
    }

    fn series(&mut self) -> Vec<(String, Vec<f64>)> {
        self.texts().into_iter().map(|name| (name, self.numbers())).collect()
    }

    fn kind(&mut self) -> ChartKind {
        KINDS[self.index()]
    }

    fn format(&mut self) -> XFormat {
        FORMATS[self.index()]
    }

    fn window(&mut self) -> std::ops::Range<usize> {
        self.index()..self.index()
    }
}

const KINDS: [ChartKind; 8] = [
    ChartKind::Line,
    ChartKind::Area,
    ChartKind::StackedArea,
    ChartKind::Bars,
    ChartKind::StackedBars,
    ChartKind::Percent,
    ChartKind::Step,
    ChartKind::Pie,
];
const FORMATS: [XFormat; 5] = [XFormat::Auto, XFormat::Day, XFormat::Hour, XFormat::Minutes5, XFormat::TimeOfDay];

#[derive(Default)]
struct Writer(String);

impl Writer {
    fn line(&mut self) {
        self.0.pop();
        self.0.push('\n');
    }

    fn number(&mut self, value: f64) {
        if value.is_nan() {
            self.0.push_str("nan ");
        } else {
            write!(self.0, "{:016x} ", value.to_bits()).expect("write");
        }
    }

    fn numbers(&mut self, values: &[f64]) {
        self.int(values.len() as i64);
        values.iter().for_each(|value| self.number(*value));
    }

    fn int(&mut self, value: i64) {
        write!(self.0, "{value} ").expect("write");
    }

    fn index(&mut self, value: Option<usize>) {
        self.int(value.map_or(-1, |value| value as i64));
    }

    fn flag(&mut self, value: bool) {
        self.int(value.into());
    }

    fn text(&mut self, text: &str) {
        self.0.push('s');
        text.bytes().for_each(|byte| write!(self.0, "{byte:02x}").expect("write"));
        self.0.push(' ');
    }

    fn span(&mut self, span: Option<Span>) {
        self.flag(span.is_some());
        if let Some(span) = span {
            self.numbers(&[span.lower, span.upper]);
        }
    }

    fn window(&mut self, window: std::ops::Range<usize>) {
        self.int(window.start as i64);
        self.int(window.end as i64);
    }

    fn point(&mut self, point: Point) {
        self.number(point.x);
        self.number(point.y);
    }

    fn points(&mut self, points: &[Point]) {
        self.int(points.len() as i64);
        points.iter().for_each(|point| self.point(*point));
    }

    fn rect(&mut self, rect: Rect) {
        [rect.x, rect.y, rect.width, rect.height].into_iter().for_each(|value| self.number(value));
    }

    fn label(&mut self, label: &Label) {
        match label {
            Label::Text(text) => self.text(text),
            Label::Date { seconds, style } => {
                let style = match style {
                    DateStyle::MonthDay => "day",
                    DateStyle::Time => "time",
                    DateStyle::Medium => "medium",
                };
                write!(self.0, "@{style}:{:016x} ", seconds.to_bits()).expect("write");
            }
        }
    }

    fn ticks(&mut self, ticks: &YTicks) {
        self.int(ticks.ticks.len() as i64);
        for tick in &ticks.ticks {
            self.numbers(&[tick.value, tick.normalized_y]);
            match &tick.label {
                TickLabel::Text(text) => self.text(text),
                TickLabel::Decimal { value, suffix } => {
                    let (digits, groups) = (ticks.fraction_digits, i64::from(ticks.groups_digits));
                    write!(self.0, "#{:016x}:{digits}:{groups}:{suffix} ", value.to_bits()).expect("write");
                }
            }
        }
    }

    fn ink(&mut self, ink: Ink) {
        match ink {
            Ink::Text => self.text("text"),
            Ink::SoftText => self.text("soft"),
            Ink::Secondary => self.text("secondary"),
            Ink::Series(index) => self.text(&format!("series{index}")),
        }
    }
}

fn width(text: &str, bold: bool) -> f64 {
    text.bytes().fold(0.0, |width, byte| width + f64::from(byte & 31) * 0.37) + if bold { 1.25 } else { 0.0 }
}

struct State {
    data: ChartData,
    layout: PlotLayout,
}

fn paths(state: &mut State, input: &mut Reader, out: &mut Writer) -> Result<(), Error> {
    let kind = input.kind();
    let size = Size { width: input.number(), height: input.number() };
    let (scale, range, left, right) = (input.number(), input.span(), input.span(), input.maybe(Reader::span));
    let weights = input.numbers();
    let preview = input.flag();
    while !input.is_empty() {
        let hovered = input.maybe(Reader::place).flatten();
        let plot =
            PlotInput { data: &state.data, kind, size, scale, range, left, right, weights: &weights, hovered, preview };
        let mut paths = Writer::default();
        let mut count = 0;
        state.layout.paths(&plot, |path| {
            count += 1;
            paths.int(path.series as i64);
            match path.shape {
                Shape::Line { points, stroke, underlay } => {
                    paths.text(if stroke { "line" } else { "outline" });
                    paths.points(points);
                    paths.flag(stroke);
                    underlay.iter().flatten().for_each(|point| paths.point(*point));
                }
                Shape::Band { points } => {
                    paths.text("band");
                    paths.points(points);
                    paths.flag(false);
                }
                Shape::Bars { rects, highlight } => {
                    paths.text("bars");
                    paths.int(rects.len() as i64);
                    rects.iter().for_each(|rect| paths.rect(*rect));
                    paths.flag(false);
                    highlight.into_iter().for_each(|rect| paths.rect(rect));
                }
            }
        })?;
        out.int(count);
        out.0.push_str(&paths.0);
    }
    Ok(())
}

fn tip(data: &ChartData, input: &mut Reader, out: &mut Writer) {
    let (kind, visible, zoomed, index, sum) =
        (input.kind(), input.flags(), input.flag(), input.place(), input.number());
    let mut options = ChartOptions {
        dual_axis: input.flag(),
        x_format: input.format(),
        currency: input.text(),
        rate: input.number(),
        zoomable: input.flag(),
        zoom_to_pie: input.flag(),
        ..ChartOptions::default()
    };
    options.strings.total = input.text();
    let glass = input.flag();
    let tip = index.and_then(|index| {
        if kind == ChartKind::Pie {
            Tooltip::pie(data, &options, zoomed, index, sum)
        } else {
            Tooltip::new(data, kind, &options, &visible, zoomed, index)
        }
    });
    let Some(tip) = tip else { return out.flag(false) };
    out.label(&tip.title);
    out.int(i64::from(tip.shows_arrow) + i64::from(tip.shows_shares));
    for row in &tip.rows {
        [&row.share, &row.label, &row.value, &row.currency].into_iter().for_each(|text| out.text(text));
    }
    let title = if tip.title == Label::Text(String::new()) { "" } else { "title" };
    let mut measured = 0;
    let drawing = TooltipDrawing::new(&tip, title, glass, |text, bold| {
        measured += 1;
        if measured != tip.rows.len() + 1 {
            width(text, bold)
        } else if title.is_empty() {
            0.0
        } else {
            70.5
        }
    });
    let place = drawing.layout;
    out.rect(Rect { x: place.title_x, y: place.title_y, width: place.size.width, height: place.size.height });
    out.numbers(&[
        place.corner_radius,
        place.arrow_x,
        place.label_x,
        place.share_trailing,
        place.value_trailing,
        place.row_y(0),
        place.row_y(3),
    ]);
    for mark in &drawing.marks {
        match mark {
            Mark::Text { text, bold, ink, baseline } => {
                out.text(text);
                out.flag(*bold);
                out.ink(*ink);
                out.point(*baseline);
            }
            Mark::Currency { currency, ink, origin } => {
                out.text(currency);
                out.ink(*ink);
                out.point(*origin);
            }
        }
    }
}

fn add_counts(counting: &CountUp, out: &mut Writer) {
    let mut counts: Vec<_> = counting.counts().iter().collect();
    counts.sort_by_key(|(id, _)| id.as_str());
    for (_, count) in counts {
        out.int(count.value);
        out.number(count.time);
    }
}

fn recount(input: &mut Reader, out: &mut Writer) -> Result<(), Error> {
    let items = |input: &mut Reader| -> Vec<PieItem<()>> {
        input.texts().into_iter().map(|id| PieItem { id, count: input.int(), look: () }).collect()
    };
    let mut counting = CountUp::default();
    counting.begin(&items(input), &[], 0.0)?;
    while !input.is_empty() {
        let items = items(input);
        out.flag(counting.advance(&items, input.number())?);
        out.int(counting.steps());
        add_counts(&counting, out);
    }
    Ok(())
}

fn count(input: &mut Reader, out: &mut Writer) -> Result<(), Error> {
    let (mut counting, mut hover, mut model) = (CountUp::default(), Hover::default(), Vec::new());
    let pie = PieLayout { size: Size { width: input.number(), height: input.number() }, stroke_width: input.number() };
    out.rect(pie.chart_frame());
    out.numbers(&[pie.inner_radius(), pie.base_radius(), pie.total_limit()]);
    out.rect(pie.total_frame(Size { width: 31.5, height: 12.25 }));
    while !input.is_empty() {
        let ids = input.texts();
        let next: Vec<PieItem<i64>> =
            ids.iter().map(|id| PieItem { id: id.clone(), count: input.int(), look: input.int() }).collect();
        let time = input.number();
        let selected = input.maybe(Reader::text);
        let later = input.numbers();
        counting.begin(&next, &model, time)?;
        hover.retarget(ids, selected.as_deref(), time);
        model = next;
        out.int(hover.frames() as i64);
        for &time in &later {
            out.flag(counting.advance(&model, time)?);
            out.int(counting.steps());
            out.int(hover.frame(time) as i64);
            out.flag(hover.is_running(time));
            add_counts(&counting, out);
            let (sectors, total) =
                pie.sectors(&model, counting.counts(), |index| hover.shrink(index, hover.frame(time)));
            out.number(total);
            for sector in &sectors {
                let (font_size, point) = PieLayout::label(sector.middle(), sector.radius);
                out.int(sector.index as i64);
                out.int(sector.count);
                out.numbers(&[sector.start, sector.end, sector.radius, font_size]);
                out.point(point);
                out.text(&PieLayout::percentage(sector.count, total).map_or(String::new(), |part| format!("{part}%")));
                out.point(pie.tooltip_origin(sector));
            }
            for step in 0..12 {
                let point = Point { x: 100.0 + f64::from(step * 7), y: 100.0 - f64::from(step * step) };
                out.index(pie.sector_at(point, &sectors).map(|sector| sector.index));
            }
        }
        if later.len() % 2 == 1 {
            hover.finish(time);
        }
    }
    Ok(())
}

fn run(state: &mut State, input: &mut Reader, out: &mut Writer) -> Result<(), Error> {
    let step = input.token();
    let data = &state.data;
    match step {
        "data" => {
            let x = input.numbers();
            let series = input.series().into_iter().map(|(name, values)| Series::new(name, values)).collect();
            *state = State { data: ChartData::new(x, series), layout: PlotLayout::default() };
            let data = &state.data;
            out.numbers(&[data.step_interval(), data.x_min(), data.x_max()]);
            for series in data.series() {
                let (low, high) = series.min_max(0..series.values().len()).unwrap_or_default();
                out.numbers(&[low, high]);
            }
        }
        "align" => {
            let data = ChartData::from_samples(input.numbers(), input.series());
            out.numbers(data.x());
            out.number(data.step_interval());
            data.series().iter().for_each(|series| out.numbers(series.values()));
        }
        "number" => {
            let (value, rate) = (input.number(), input.number());
            out.text(&scale_number(value));
            out.text(&detail_number(value));
            out.text(&currency_detail(value, "TON"));
            out.text(&usd(value, "TON", rate));
            out.text(&usd(value, "XTR", rate));
        }
        "label" => {
            let value = input.number();
            out.label(&x_label(value, input.format()));
            out.label(&detail_date(value, input.flag()));
        }
        "scale" => {
            let left = vertical_scale(input.span(), input.number(), input.flag());
            let right = vertical_scale(input.span(), input.number(), false);
            let aligned = align_scales(left, right, input.flag(), input.flag());
            let (shown, currency, rate) = (input.maybe(Reader::span), input.text(), input.maybe(Reader::number));
            for scale in [left, right, aligned.0, aligned.1] {
                out.numbers(&[scale.start, scale.step]);
                for value in [scale.count, scale.intervals, scale.fraction_digits] {
                    out.int(value as i64);
                }
                out.span(Some(scale.range()));
                out.ticks(&vertical_ticks(scale, shown.unwrap_or(scale.range()), &currency, rate));
            }
        }
        "axis" => {
            let (plot_width, side_inset, format, step_interval) =
                (input.number(), input.number(), input.format(), input.number());
            let (range, kind, dual) = (input.span(), input.kind(), input.flag());
            let resolved = resolved_x_format(format, data.x(), step_interval);
            let plan = XTicks { plot_width, side_inset, format: resolved, step_interval, range, kind };
            let mut indices = Vec::new();
            x_tick_indices(data.x(), plan, &mut indices);
            out.int(indices.len() as i64);
            for index in indices {
                out.int(index as i64);
                out.number(data.x()[index]);
                out.label(&x_label(data.x()[index], resolved));
            }
            match range_title(data.x(), range, format, step_interval, kind, dual) {
                Some(title) => {
                    write!(out.0, "~{:016x}:{:016x} ", title.from.to_bits(), title.to.to_bits()).expect("write");
                }
                None => out.text(""),
            }
        }
        "window" => {
            let (range, leading) = (input.span(), input.number());
            out.window(visible_window(data.x(), range, 0, leading));
            out.window(visible_window(data.x(), range, 1, leading));
            out.window(scale_window(data.x(), range, leading));
        }
        "limits" => {
            let (kind, visible, weights) = (input.kind(), input.flags(), input.maybe(Reader::numbers));
            let (window, dual) = (input.window(), input.flag());
            let (left, right) = y_range(data, kind, &visible, weights.as_deref(), window.clone(), dual)?;
            out.span(Some(left));
            out.span(right);
            for series in data.series() {
                let spread = series.min_max(window.clone());
                out.flag(spread.is_some());
                let (low, high) = spread.unwrap_or_default();
                out.numbers(&[low, high]);
            }
        }
        "columns" => {
            let (window, lower, upper, columns) = (input.window(), input.number(), input.number(), input.int());
            for series in 0..data.series().len() {
                for endpoints in [false, true] {
                    let count = usize::try_from(columns).unwrap_or(0);
                    let samples = column_samples(data, series, window.clone(), lower, upper, count, endpoints);
                    out.int(samples.len() as i64);
                    samples.iter().for_each(|sample| out.int(*sample as i64));
                }
            }
            out.int(columns);
        }
        "stack" => {
            let (weights, window, budget) = (input.numbers(), input.window(), input.index());
            let result = decimate_stacked(data, &weights, window, budget, input.flag())?;
            out.numbers(&result.xs);
            result.bands().for_each(|band| out.numbers(band));
        }
        "bars" => {
            let (weights, window, budget) = (input.numbers(), input.window(), input.index());
            let bars = decimate_bars(data, &weights, window, budget, input.number())?;
            out.int(bars.len() as i64);
            for bar in bars {
                out.numbers(&[bar.x, bar.width]);
                out.int(bar.index as i64);
                out.numbers(&bar.values);
            }
        }
        "paths" => paths(state, input, out)?,
        "hit" => {
            let test = HitTest {
                range: input.span(),
                normalized_x: input.number(),
                step_interval: input.number(),
                midpoint: input.flag(),
                leading_interval: input.number(),
            };
            let hit = hit_test(data.x(), test);
            out.index(hit.map(|hit| hit.index));
            out.numbers(&hit.map_or([0.0, 0.0], |hit| [hit.x, hit.normalized_x]));
        }
        "pie" => {
            let (visible, weights, range) = (input.flags(), input.maybe(Reader::numbers), input.span());
            let selected = input.maybe(Reader::place).flatten();
            let slices = pie_slices(data, &visible, weights.as_deref(), range, selected);
            out.int(slices.len() as i64);
            for slice in &slices {
                out.int(slice.series as i64);
                out.numbers(&[slice.sum, slice.fraction, slice.start_angle, slice.end_angle]);
                out.text(&format!("{}%", slice.percent));
            }
            while !input.is_empty() {
                let point = Point { x: input.number(), y: input.number() };
                out.index(hit_pie(point, Point { x: 100.0, y: 90.0 }, 80.0, &slices));
            }
        }
        "place" => {
            let (width, height) = (input.number(), input.number());
            let radius = if height < width { height } else { width } / 2.0;
            let center = Point { x: width / 2.0, y: height / 2.0 };
            let circle = PieCircle { center, radius, reach: radius - radius / 15.0 };
            let (start, end, fraction) = (input.number(), input.number(), input.number());
            let place = circle.place([start, end], fraction, input.index(), input.number());
            out.numbers(&[circle.reach, place.center.x, place.center.y]);
            if place.font_size > 0.0 {
                out.numbers(&[place.label.x, place.label.y, place.font_size]);
            }
        }
        "strip" => {
            let (x, left, width) = (input.number(), input.number(), input.number());
            let (left, width) = if width < 0.0 { (left + width, -width) } else { (left, width) };
            let mut range = input.span();
            let (clicks, paged, pages) = (input.index() as u32, input.flag(), input.maybe(Reader::index));
            let least = input.number();
            let snapped = |range| pages.map_or(range, |pages| strip::snapped(range, pages));
            out.int(strip::hit(x, left, width, range, paged) as i64);
            let start = strip::begin(x, left, width, range, clicks, paged);
            out.int(start.is_some().into());
            let (mut drag, next) = start.unwrap_or((None, None));
            if let Some(next) = next {
                range = if drag.is_some() { snapped(next) } else { next };
                out.span(Some(range));
                if let Some(strip::Drag::Pan(initial, _)) = &mut drag {
                    *initial = range;
                }
            }
            match drag {
                Some(strip::Drag::Lower(offset)) => out.numbers(&[1.0, offset]),
                Some(strip::Drag::Upper(offset)) => out.numbers(&[2.0, offset]),
                Some(strip::Drag::Pan(initial, anchor)) => out.numbers(&[3.0, initial.lower, initial.upper, anchor]),
                None => out.numbers(&[0.0]),
            }
            while !input.is_empty() {
                let x = input.number();
                let Some(drag) = drag else { continue };
                let next = drag.next(x, left, width, range, least).map(snapped);
                match next.filter(|next| strip::is_changed(range, *next)) {
                    Some(next) => {
                        out.span(Some(next));
                        range = next;
                    }
                    None => out.int(-1),
                }
            }
        }
        "tip" => tip(data, input, out),
        "origin" => out.number(TooltipLayout::origin_x(input.number(), input.number(), input.number())),
        "range" => out.span(Some(clamped_range(input.number(), input.number(), input.number()))),
        "select" => {
            let mut selection = RangeSelection::default();
            while !input.is_empty() {
                if input.flag() {
                    selection.select(input.span());
                } else {
                    selection.configure(input.span(), input.flag(), input.flag());
                }
                out.span(Some(selection.range()));
            }
        }
        "page" => {
            let (index, count) = (input.int(), input.index());
            out.window(zoom_window(index, count)?);
            out.span(Some(page_range(index, count)));
            out.int(page_index(input.number(), count) as i64);
        }
        "parse" => {
            let text = input.text();
            let (kind, style, format) = (ChartKind::parse(&text), VisualStyle::parse(&text), XFormat::parse(&text));
            out.index(KINDS.iter().position(|other| *other == kind));
            let flags = [kind.starts_at_zero(), kind.is_bar(), style.is_glass(), style == VisualStyle::GlassFill];
            out.numbers(&flags.map(f64::from));
            out.index(FORMATS.iter().position(|other| *other == format));
        }
        "count" => count(input, out)?,
        "recount" => recount(input, out)?,
        "tracks" => {
            for track in tracks() {
                out.point(track.direction);
                out.number(track.total);
                for life in &track.cycle {
                    out.numbers(&[life.velocity, f64::from(life.alpha), life.scale, life.duration()]);
                }
                for step in -40..400 {
                    let (life, distance) = track.at(f64::from(step) * 0.731);
                    out.numbers(&[life.velocity, distance]);
                    out.point(track.point(distance));
                }
            }
        }
        "ease" => {
            let value = input.number();
            out.number(ease_in_out(value));
            out.number(shade_amount(value));
        }
        "key" => {
            let (kind, weights, left, right) = (input.kind(), input.numbers(), input.span(), input.maybe(Reader::span));
            let input = PlotInput {
                data,
                kind,
                size: Size { width: 3.0, height: 4.0 },
                scale: 1.0,
                range: Span::new(0.0, 1.0),
                left,
                right,
                weights: &weights,
                hovered: input.maybe(Reader::place).flatten(),
                preview: false,
            };
            let key = |input: PlotInput| PlotKey::new(&input, false, VisualStyle::Glass, 0, 0);
            out.text(&quantized_stamp(&weights)?.to_string());
            let moved: Vec<f64> = weights.iter().map(|weight| weight + 0.0001).collect();
            out.flag(key(input)? == key(PlotInput { weights: &moved, ..input })?);
            let raised = Span::new(left.lower, left.upper + 0.0004);
            out.flag(key(input)? == key(PlotInput { left: raised, ..input })?);
            let plan = PlotPlan::new(input);
            out.rect(plan.frame());
            let flags = [plan.has_area(), plan.has_highlight(), plan.stroke_style() == StrokeStyle::Step];
            out.numbers(&flags.map(f64::from));
            out.int((plan.visible_areas(3) * 10 + plan.visible_highlights(3)) as i64);
            for index in 0..weights.len() {
                let opacity = |value: Option<f32>| f64::from(value.expect("weight"));
                out.numbers(&[opacity(plan.series_opacity(index)), opacity(plan.area_opacity(index))]);
            }
        }
        _ => panic!("unknown step"),
    }
    Ok(())
}

pub fn answers(cases: &str) -> String {
    let mut state = State { data: ChartData::new(Vec::new(), Vec::new()), layout: PlotLayout::default() };
    let mut out = Writer::default();
    for line in cases.lines() {
        let start = out.0.len();
        if let Err(error) = run(&mut state, &mut Reader::new(line), &mut out) {
            out.0.truncate(start);
            write!(out.0, "!{error:?} ").expect("write");
        }
        out.line();
    }
    out.0
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments[0] == "--bench" {
        return bench::run(&arguments[1..]);
    }
    let cases = std::fs::read_to_string(&arguments[0]).expect("cases");
    std::fs::write(&arguments[1], answers(&cases)).expect("results");
}
