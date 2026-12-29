use super::{
    Point,
    batch::{Change, Input, Scene, TimedInput},
    hit::HitWalk,
    widgets::Kind,
};
use crate::{
    display::{ChartSource, ChartStage},
    hashing::{Map, Set},
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::Layout,
        legend::{self, Shown},
        page::{PageLayout, TextHost},
        shapes,
        tree::{Kind as Element, Tree},
    },
    model::{Frame, Value},
    operations::character_count,
    session::{EvaluatedProperty, Session},
    values::{Error, Result, Values},
};
use loom_charts::{
    ChartData, ChartKind, HitTest, RangeSelection, Span, hit_test,
    strip::{self, Drag},
};

const SAMPLES: usize = 1 << 20;
const SOLO_DELAY: f64 = 0.4;
const SIDE: f64 = 16.;
const SHAKE_OFFSETS: [f64; 7] = [0., -5., 5., -3.5, 3.5, -1.5, 0.];
const SHAKE_DURATION: f64 = 0.28;

fn title_width(host: &mut impl TextHost, name: &str, letters: u32, shown: Shown) -> f64 {
    let mut wide = |title: &str| host.segment_width(title.trim_end(), 14.);
    match shown {
        Shown::Whole => wide(name).unwrap_or(letters as f64 * legend::LETTER),
        Shown::Prefix(count) => {
            let title: String = loom_strings::characters(name).take(count as usize).chain(["…"]).collect();
            wide(&title).unwrap_or((count as f64 + 1.) * legend::LETTER)
        }
        Shown::Nothing => 0.,
    }
}

pub(crate) fn size(
    kind: Element,
    values: Values<'_>,
    props: &[EvaluatedProperty],
    width: f64,
    host: &mut impl TextHost,
) -> Option<Size> {
    let source = ChartSource::read(values, props).ok()?;
    let (above, names) = if kind == Element::Chart {
        let legend = shapes::placeholder(values, source.options).ok()?.0?;
        (legend.above, vec!["Series".to_owned(); legend.letters.len()])
    } else {
        (0., source.names().ok()?)
    };
    let letters = names.iter().map(|name| u32::try_from(character_count(name).ok()?).ok());
    let letters: Vec<u32> = letters.collect::<Option<_>>()?;
    let (_, rows) =
        legend::chips(&letters, width, |index, shown| title_width(host, &names[index], letters[index], shown));
    Some(Size { width, height: above + rows })
}

pub(crate) enum ChartStep {
    Change(Change),
    Page([f64; 2]),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PieZoom {
    pub window: std::ops::Range<usize>,
    pub range: Span,
}

impl PieZoom {
    pub(crate) fn new(around: usize, count: usize) -> Option<Self> {
        let window = loom_charts::zoom_window(around as i64, count).ok()?;
        let len = window.len();
        if len == 0 {
            return None;
        }
        let range = Self::paged_range(around.saturating_sub(window.start), len);
        Some(Self { window, range })
    }

    pub(crate) fn paged_range(index: usize, count: usize) -> Span {
        if count == 0 {
            return Span::new(0., 1.);
        }
        let clamped = index.min(count - 1);
        Span::new(clamped as f64 / count as f64, (clamped + 1) as f64 / count as f64)
    }

    pub(crate) fn paged_index(center: f64, count: usize) -> usize {
        if count == 0 || !center.is_finite() {
            return 0;
        }
        ((center.clamp(0., 1.) * count as f64) as usize).min(count - 1)
    }

    pub(crate) fn snap(range: Span, count: usize) -> Span {
        Self::paged_range(Self::paged_index((range.lower + range.upper) * 0.5, count), count)
    }
}

struct Chosen {
    kind: ChartKind,
    ids: Vec<String>,
    data: ChartData,
    looks: [String; 3],
    range: RangeSelection,
    picked: Option<Vec<String>>,
    shows: bool,
    pie_zoom: Option<PieZoom>,
}

pub(crate) enum ToldChart {
    Count(usize),
    Range(Span),
    Names(Vec<String>),
}

fn looks(source: &ChartSource<'_>, values: Values<'_>) -> Result<[String; 3]> {
    Ok([values.text(source.options)?, values.text(source.range)?, values.text(source.visible)?])
}

impl Chosen {
    fn new(source: &ChartSource<'_>, values: Values<'_>) -> Result<Self> {
        let settings = source.settings()?;
        let mut range = RangeSelection::default();
        range.configure(source.bound_range(settings.minimum)?, settings.zoomed, true);
        Ok(Self {
            kind: source.kind,
            ids: source.ids()?,
            data: source.data(SAMPLES)?,
            looks: looks(source, values)?,
            range,
            picked: None,
            shows: false,
            pie_zoom: None,
        })
    }

    fn follow(&mut self, source: &ChartSource<'_>, values: Values<'_>) -> Result<bool> {
        let (data, looks, settings) = (source.data(SAMPLES)?, looks(source, values)?, source.settings()?);
        let ids = source.ids()?;
        let same_series = ids == self.ids;
        let changed = source.kind != self.kind
            || !same_series
            || data.x() != self.data.x()
            || data.series().iter().zip(self.data.series()).any(|(a, b)| a.values() != b.values());
        if changed {
            self.pie_zoom = None;
        }
        self.range.configure(source.bound_range(settings.minimum)?, settings.zoomed, changed);
        if changed || looks != self.looks {
            if !same_series {
                self.picked = None;
            }
            self.shows = self.picked.is_some() && source.visible == Value::Null;
        }
        (self.kind, self.ids, self.data, self.looks) = (source.kind, ids, data, looks);
        Ok(self.picked.is_some() || self.range.keeps_choice() || self.pie_zoom.is_some())
    }
}

enum Grip {
    Strip(Drag),
    Chip { index: usize, series: String, due: Option<f64>, soloed: bool },
    Gap,
}

struct Held {
    id: InstanceId,
    point: Point,
    grip: Grip,
}

struct Shake {
    index: usize,
    requested: f64,
    start: Option<f64>,
}

#[derive(Default)]
pub(crate) struct Charts {
    chosen: Map<u32, Chosen>,
    chips: Map<u32, Vec<Frame>>,
    previews: Set<u32>,
    buttons: Map<u32, Option<f64>>,
    held: Option<Held>,
    hovered: Option<(u32, Point)>,
    shakes: Map<u32, Shake>,
    now: f64,
}

impl Charts {
    pub(crate) fn update(&mut self, element: u32, kind: Element, values: Values<'_>, props: &[EvaluatedProperty]) {
        if kind == Element::ChartLegend {
            self.chips.entry(element).or_default();
        } else if kind == Element::ChartPreview {
            self.previews.insert(element);
        } else if kind == Element::Chart {
            self.buttons.entry(element).or_default();
        }
        if let Some(chosen) = self.chosen.get_mut(&element) {
            let keeps = ChartSource::read(values, props).and_then(|source| chosen.follow(&source, values));
            if !keeps.unwrap_or(false) {
                self.chosen.remove(&element);
            }
        }
    }

    pub(crate) fn forget(&mut self, element: u32) {
        self.chosen.remove(&element);
        self.chips.remove(&element);
        self.previews.remove(&element);
        self.buttons.remove(&element);
        self.shakes.remove(&element);
        if self.hovered.is_some_and(|(e, _)| e == element) {
            self.hovered = None;
        }
    }

    pub(crate) fn measure(
        &mut self,
        layout: &Layout,
        session: &Session<'_>,
        instance: impl Fn(u32) -> u32,
        host: &mut impl TextHost,
    ) {
        let read = |element| ChartSource::read(session.values(), properties(session, instance(element))?);
        for (&element, chips) in &mut self.chips {
            let names = read(element).and_then(|source| source.names()).unwrap_or_default();
            let letters = layout.legends.get(&element).map_or(&[][..], |l| &l.letters);
            let width = layout.tree.n(element).frame.width;
            chips.clear();
            if names.len() != letters.len() || !(width > 1.) {
                continue;
            }
            let (found, _) =
                legend::chips(letters, width, |index, shown| title_width(host, &names[index], letters[index], shown));
            chips.extend(found.into_iter().map(|chip| chip.frame));
        }
        for (&element, button) in &mut self.buttons {
            let label = read(element).and_then(|source| {
                let settings = source.settings()?;
                Ok(if settings.header {
                    source.zoom_label_with_pie(settings.zoom_to_pie)?
                } else {
                    None
                })
            });
            *button = label.ok().flatten().and_then(|(label, _)| host.weighted_width(&label, 12., "semibold"));
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.chips.is_empty() && self.previews.is_empty() && self.buttons.is_empty() && self.held.is_none() && self.hovered.is_none()
    }

    pub(crate) fn waits(&self) -> bool {
        matches!(self.held, Some(Held { grip: Grip::Chip { due: Some(_), .. }, .. }))
    }

    pub(crate) fn shaking(&self) -> bool {
        !self.shakes.is_empty()
    }

    pub(crate) fn tick(&mut self, time: f64) -> bool {
        self.now = time;
        if self.shakes.is_empty() {
            return false;
        }
        let steps = (SHAKE_OFFSETS.len() - 1) as f64;
        self.shakes.retain(|_, shake| {
            if shake.start.is_none() && time == shake.requested {
                return true;
            }
            let began = *shake.start.get_or_insert(time);
            let place = ((time - began).max(0.) / SHAKE_DURATION) * steps;
            (place as usize) < SHAKE_OFFSETS.len() - 1
        });
        true
    }

    pub(crate) fn hovered(&self, element: u32) -> Option<[f64; 2]> {
        self.hovered.and_then(|(e, point)| (e == element).then_some([point.x, point.y]))
    }

    pub(crate) fn chip_shake(&self, element: u32) -> Option<(usize, f64)> {
        self.shift_at(element, self.now)
    }

    pub(crate) fn shift_at(&self, element: u32, time: f64) -> Option<(usize, f64)> {
        let shake = self.shakes.get(&element)?;
        let index = shake.index;
        let Some(began) = shake.start else { return Some((index, 0.)) };
        let steps = (SHAKE_OFFSETS.len() - 1) as f64;
        let place = ((time - began).max(0.) / SHAKE_DURATION) * steps;
        let step = place as usize;
        if step >= SHAKE_OFFSETS.len() - 1 {
            return None;
        }
        let shift = SHAKE_OFFSETS[step] + (SHAKE_OFFSETS[step + 1] - SHAKE_OFFSETS[step]) * (place - step as f64);
        Some((index, shift))
    }

    pub(crate) fn range(&self, element: u32) -> Option<Span> {
        self.chosen.get(&element).map(|chosen| chosen.range.range())
    }

    pub(crate) fn pie_zoom(&self, element: u32) -> Option<&PieZoom> {
        self.chosen.get(&element)?.pie_zoom.as_ref()
    }

    pub(crate) fn picked(&self, element: u32) -> Option<&[String]> {
        self.chosen.get(&element).filter(|chosen| chosen.shows)?.picked.as_deref()
    }
}

fn properties<'a>(session: &'a Session<'_>, instance: u32) -> Result<&'a [EvaluatedProperty]> {
    session
        .instances()
        .get(instance as usize)
        .and_then(|item| item.properties.slice(session.properties()))
        .ok_or(Error::InvalidReference)
}

fn binding(props: &[EvaluatedProperty], key: u16) -> Option<crate::model::SlotId> {
    props.iter().find(|p| p.key == key).and_then(|p| p.binding)
}

fn find(tree: &Tree, element: u32, card: &mut [Option<u32>; 2]) {
    for &child in tree.children(element) {
        match tree.n(child).kind {
            kind if kind.transparent() => find(tree, child, card),
            Element::Chart => card[0] = card[0].or(Some(child)),
            Element::ChartPreview => card[1] = card[1].or(Some(child)),
            _ => (),
        }
    }
}

fn card(tree: &Tree, element: u32) -> [Option<u32>; 2] {
    let mut card = [None; 2];
    if let Some(host) = tree.host(element) {
        find(tree, host, &mut card);
    }
    card
}

fn spoken_period(range: Span, minimum: f64, index: usize) -> Option<Span> {
    let width = range.upper - range.lower;
    let span = match index {
        0 => (width * 0.7).max(minimum).min(1.),
        1 => (width / 0.7).min(1.),
        2 => return Some(Span::new(0., 1.)),
        _ => return None,
    };
    let lower = ((range.lower + range.upper - span) * 0.5).min(1. - span).max(0.);
    Some(Span::new(lower, lower + span))
}

#[test]
fn spoken_periods_clamp_to_the_domain_and_the_minimum() {
    let end = Span::new(0.75, 1.);
    assert_eq!(spoken_period(end, 0.25, 0), Some(end));
    assert_eq!(spoken_period(end, 0.25, 1).unwrap().upper, 1.);
    assert_eq!(spoken_period(end, 0.25, 2), Some(Span::new(0., 1.)));
    assert!(spoken_period(end, 0.25, 3).is_none());
}

fn contains(frame: Frame, point: Point) -> bool {
    point.x >= frame.x
        && point.x < frame.x + frame.width
        && point.y >= frame.y
        && point.y < frame.y + frame.height
}

impl PageLayout {
    pub fn chart_moves(&self, element: u32) -> bool { self.step_scales.moving(element) }

    pub fn chart_chips(&self, element: u32) -> &[Frame] {
        self.charts.chips.get(&element).map_or(&[], Vec::as_slice)
    }

    pub fn chart_shake(&self, element: u32, time: f64) -> Option<(usize, f64)> {
        self.charts.shift_at(element, time)
    }

    fn chart_source<'a>(&self, session: &'a Session<'_>, element: u32) -> Result<(ChartSource<'a>, &'a [EvaluatedProperty])> {
        let props = properties(session, self.instance_of(element))?;
        let mut source = ChartSource::read(session.values(), props)?;
        source.choose(&self.charts, element);
        Ok((source, props))
    }

    fn choose(&mut self, session: &Session<'_>, element: u32, change: impl FnOnce(&mut Chosen)) -> Result<()> {
        let (source, props) = self.chart_source(session, element)?;
        let values = session.values();
        if !self.charts.chosen.contains_key(&element) {
            let Ok(chosen) = Chosen::new(&source, values) else {
                return Ok(());
            };
            self.charts.chosen.insert(element, chosen);
        }
        if let Some(chosen) = self.charts.chosen.get_mut(&element) {
            change(chosen);
        }
        if self.layout.tree.n(element).kind == Element::Chart {
            self.step_scales.update(element, values, props, &self.charts);
        }
        self.redraw();
        Ok(())
    }

    fn show_pie(&mut self, session: &Session<'_>, element: u32, zoom: Option<PieZoom>) -> Result<()> {
        let [_, sibling_preview] = card(&self.layout.tree, element);
        for target in [Some(element), sibling_preview].into_iter().flatten() {
            let copy = zoom.clone();
            self.choose(session, target, |chosen| {
                chosen.pie_zoom = copy;
            })?;
        }
        self.invalidate_layout();
        Ok(())
    }

    pub fn spoken_chart_commands(&self, session: &Session<'_>, instance: u32) -> Result<Vec<String>> {
        let mut commands = Vec::new();
        let Some(element) = self.element(instance as usize) else { return Ok(commands) };
        if !crate::access::can_adjust(session, instance)? { return Ok(commands); }
        match self.layout.tree.n(element).kind {
            Element::ChartPreview if self.charts.pie_zoom(element).is_some() => {
                commands.extend(["Previous", "Next"].map(|word| crate::access::word(session, word)));
            }
            Element::ChartPreview => commands.extend(["Shorter Period", "Longer Period", "Reset Range"].map(String::from)),
            Element::ChartLegend => commands = self.chart_source(session, element)?.0.names()?,
            _ => (),
        }
        Ok(commands)
    }

    pub(crate) fn spoken_chart_step(
        &mut self, session: &Session<'_>, instance: u32, index: usize,
    ) -> Result<Option<crate::access::SpokenChartChange>> {
        use crate::access::SpokenChartChange;
        let change = self.chart_step(session, instance, index)?;
        Ok(match change {
            Some(ChartStep::Page(range) | ChartStep::Change(Change::ChartRange { range, .. })) => Some(SpokenChartChange::Range(range)),
            Some(ChartStep::Change(Change::ChartSeries { .. })) => {
                let ids = self.element(instance as usize).and_then(|element| self.charts.picked(element));
                ids.map(|ids| SpokenChartChange::Series(ids.to_vec()))
            }
            _ => None,
        })
    }

    pub(crate) fn chart_step(&mut self, session: &Session<'_>, instance: u32, index: usize) -> Result<Option<ChartStep>> {
        let element = self.element(instance as usize).ok_or(Error::InvalidReference)?;
        let mut changes = Vec::new();
        match self.layout.tree.n(element).kind {
            Element::ChartPreview if let Some(zoom) = self.charts.pie_zoom(element) => {
                let (count, shown) = (zoom.window.len(), zoom.range);
                let page = PieZoom::paged_index((shown.lower + shown.upper) * 0.5, count);
                let next = match index {
                    0 => page.checked_sub(1),
                    1 => Some(page + 1),
                    _ => None,
                };
                let next = next.map(|page| PieZoom::paged_range(page, count)).filter(|&next| next != shown);
                let Some(next) = next else { return Ok(None) };
                let _ = self.choose_range(session, instance, next, &mut changes)?;
                return Ok(Some(ChartStep::Page([next.lower, next.upper])));
            }
            Element::ChartPreview => {
                let (source, _) = self.chart_source(session, element)?;
                let minimum = source.settings()?.minimum;
                let range = source.shown_range(minimum)?;
                let Some(next) = spoken_period(range, minimum, index) else { return Ok(None) };
                let _ = self.choose_range(session, instance, next, &mut changes)?;
            }
            Element::ChartLegend => {
                self.choose_series(session, instance, index, false, self.charts.now, &mut changes)?;
            }
            _ => (),
        }
        Ok(changes.pop().map(ChartStep::Change))
    }

    pub(crate) fn told_chart(&self, session: &Session<'_>, element: u32) -> Result<ToldChart> {
        let (source, _) = self.chart_source(session, element)?;
        Ok(match self.layout.tree.n(element).kind {
            Element::ChartPreview => ToldChart::Range(match self.charts.pie_zoom(element) {
                Some(zoom) => zoom.range,
                None => source.shown_range(source.settings()?.minimum)?,
            }),
            Element::ChartLegend => {
                let ids = source.ids()?;
                let mask = source.visibility(&ids.iter().map(String::as_str).collect::<Vec<_>>())?;
                let shown = source.names()?.into_iter().zip(mask).filter(|(_, shown)| *shown);
                ToldChart::Names(shown.map(|(name, _)| name).collect())
            }
            _ => ToldChart::Count(source.ids()?.len()),
        })
    }

    pub(crate) fn tick_charts(&mut self, stage: &crate::display::Stage) -> bool {
        if self.charts.tick(stage.time) {
            self.redraw();
            return true;
        }
        false
    }

    fn choose_range(
        &mut self,
        session: &Session<'_>,
        instance: u32,
        range: Span,
        changes: &mut Vec<Change>,
    ) -> Result<bool> {
        let element = self.element(instance as usize).ok_or(Error::InvalidReference)?;
        let shows_pie = self.charts.pie_zoom(element).is_some();
        if shows_pie {
            self.choose(session, element, |chosen| {
                if let Some(zoom) = &mut chosen.pie_zoom {
                    zoom.range = range;
                }
            })?;
            if let [Some(chart), _] = card(&self.layout.tree, element) {
                if self.charts.hovered.is_some_and(|(e, _)| e == chart) {
                    self.charts.hovered = None;
                }
                self.choose(session, chart, |chosen| {
                    if let Some(zoom) = &mut chosen.pie_zoom {
                        zoom.range = range;
                    }
                })?;
            }
            return Ok(true);
        }
        self.choose(session, element, |chosen| chosen.range.select(range))?;
        let slot = binding(properties(session, instance)?, 209);
        if let [Some(chart), _] = card(&self.layout.tree, element)
            && binding(properties(session, self.instance_of(chart))?, 209) == slot
        {
            if self.charts.hovered.is_some_and(|(e, _)| e == chart) {
                self.charts.hovered = None;
            }
            self.choose(session, chart, |chosen| chosen.range.select(range))?;
            self.step_scales.snap(chart);
        }
        changes.push(Change::ChartRange { instance, range: [range.lower, range.upper] });
        Ok(true)
    }

    fn choose_series(
        &mut self,
        session: &Session<'_>,
        instance: u32,
        index: usize,
        solo: bool,
        time: f64,
        changes: &mut Vec<Change>,
    ) -> Result<bool> {
        let element = self.element(instance as usize).ok_or(Error::InvalidReference)?;
        let (source, props) = self.chart_source(session, element)?;
        let names = source.names()?;
        let ids: Vec<_> = source.ids()?;
        let mut mask = source.visibility(&ids.iter().map(String::as_str).collect::<Vec<_>>())?;
        if index >= mask.len() || names.len() != mask.len() {
            return Ok(false);
        }
        let only = mask[index] && mask.iter().filter(|&&shown| shown).count() == 1;
        if solo {
            mask.iter_mut().enumerate().for_each(|(at, shown)| *shown = only || at == index);
        } else if only {
            self.charts.shakes.insert(element, Shake { index, requested: time, start: None });
            self.redraw();
            return Ok(true);
        } else {
            mask[index] = !mask[index];
        }
        let picked: Vec<_> = ids.into_iter().zip(&mask).filter(|(_, shown)| **shown).map(|(id, _)| id).collect();
        let mut visible = [0u64; 4];
        for (at, _) in mask.iter().enumerate().filter(|(_, shown)| **shown) {
            visible[at / 64] |= 1 << (at % 64);
        }
        let bound = binding(props, 210).is_some();
        let siblings = if bound { [None; 2] } else { card(&self.layout.tree, element) };
        for element in [Some(element)].into_iter().chain(siblings).flatten() {
            self.choose(session, element, |chosen| {
                chosen.picked = Some(picked.clone());
                chosen.shows = true;
            })?;
        }
        changes.push(Change::ChartSeries { instance, visible });
        Ok(true)
    }

    fn press_strip(
        &mut self,
        session: &Session<'_>,
        id: InstanceId,
        instance: u32,
        (point, local, clicks): (Point, Point, u32),
        changes: &mut Vec<Change>,
    ) -> Result<bool> {
        let element = self.element(instance as usize).ok_or(Error::InvalidReference)?;
        let (source, _) = self.chart_source(session, element)?;
        let settings = source.settings()?;
        let pie_zoom = self.charts.pie_zoom(element).cloned();
        let range = pie_zoom.as_ref().map_or_else(
            || source.shown_range(settings.minimum),
            |zoom| Ok(zoom.range),
        )?;
        let paged = pie_zoom.is_some() || settings.paged;
        let width = (self.layout.tree.n(element).frame.width - SIDE * 2.).max(1.);
        let Some((drag, next)) = strip::begin(local.x, SIDE, width, range, clicks, paged) else {
            return Ok(false);
        };
        let snapped = next.map(|span| {
            pie_zoom.as_ref().map_or(span, |zoom| PieZoom::snap(span, zoom.window.len()))
        });
        if let Some(drag) = drag {
            let drag = match (drag, snapped) {
                (Drag::Pan(_, anchor), Some(snapped)) => Drag::Pan(snapped, anchor),
                (drag, _) => drag,
            };
            self.charts.held = Some(Held { id, point, grip: Grip::Strip(drag) });
        }
        match snapped {
            Some(next) if (next.lower - range.lower).abs() > 1e-5 || (next.upper - range.upper).abs() > 1e-5 => {
                self.choose_range(session, instance, next, changes)
            }
            _ => Ok(false),
        }
    }

    fn drag_strip(
        &mut self,
        session: &Session<'_>,
        instance: u32,
        drag: Drag,
        local: Point,
        changes: &mut Vec<Change>,
    ) -> Result<bool> {
        let element = self.element(instance as usize).ok_or(Error::InvalidReference)?;
        let (source, _) = self.chart_source(session, element)?;
        let minimum = source.settings()?.minimum;
        let pie_zoom = self.charts.pie_zoom(element).cloned();
        let range = pie_zoom.as_ref().map_or_else(|| source.shown_range(minimum), |zoom| Ok(zoom.range))?;
        let width = (self.layout.tree.n(element).frame.width - SIDE * 2.).max(1.);
        let Some(next) = drag.moved(local.x, SIDE, width, range, minimum) else {
            return Ok(false);
        };
        let next = pie_zoom.as_ref().map_or(next, |zoom| PieZoom::snap(next, zoom.window.len()));
        if (next.lower - range.lower).abs() > 1e-5 || (next.upper - range.upper).abs() > 1e-5 {
            self.choose_range(session, instance, next, changes)
        } else {
            Ok(false)
        }
    }

    fn chip_at(&self, instance: u32, local: Point) -> Option<usize> {
        let chips = self.charts.chips.get(&self.element(instance as usize)?)?;
        chips.iter().position(|&chip| contains(chip, local))
    }

    fn series_id(&self, session: &Session<'_>, instance: u32, index: usize) -> Result<Option<String>> {
        let source = ChartSource::read(session.values(), properties(session, instance)?)?;
        Ok(source.ids()?.into_iter().nth(index))
    }

    fn chart_pointer(&self, element: u32, point: Point) -> Point {
        if let Some((hovered, previous)) = self.charts.hovered
            && hovered == element
            && let Some(tooltip) = self.step_scales.view(element).and_then(|motion| motion.tooltip.get())
        {
            let [x, y] = self.element_origin(element);
            if contains(*tooltip, Point { x: point.x + x, y: point.y + y }) {
                return previous;
            }
        }
        point
    }

    fn click_chart(&mut self, session: &Session<'_>, instance: u32, local: Point) -> Result<Option<(Change, bool)>> {
        let element = self.element(instance as usize).ok_or(Error::InvalidReference)?;
        let (source, _) = self.chart_source(session, element)?;
        let settings = source.settings()?;
        let Ok(data) = source.data(SAMPLES) else {
            return Ok(None);
        };
        if source.stage(&settings)? != ChartStage::Plot || data.is_empty() {
            return Ok(None);
        }
        let shows_pie = self.charts.pie_zoom(element).is_some();
        if (shows_pie || settings.zoomed) && let Some(Some(label)) = self.charts.buttons.get(&element) {
            let button = Frame { x: 6., y: 1., width: label + 20. + 12., height: 26. + 12. };
            if contains(button, local) {
                if shows_pie {
                    self.show_pie(session, element, None)?;
                    return Ok(Some((Change::Consumed, true)));
                }
                return Ok(Some((Change::ChartZoomOut { instance }, false)));
            }
        }
        if shows_pie || source.kind == ChartKind::Pie {
            return Ok(None);
        }
        let frame = self.layout.tree.n(element).frame;
        let plot = source.plot_frame(Frame { x: 0., y: 0., ..frame }, settings.header);
        let local = self.chart_pointer(element, local);
        let near = Frame { x: plot.x - 8., width: plot.width + 16., ..plot };
        if !contains(near, local) {
            return Ok(None);
        }
        let hit = hit_test(data.x(), HitTest {
            range: source.shown_range(settings.minimum)?,
            normalized_x: (local.x - plot.x) / plot.width,
            step_interval: data.step_interval(),
            midpoint: source.kind.is_bar() || source.kind == ChartKind::Step && settings.dual_axis,
            leading_interval: data.leading_interval(source.kind),
        });
        let Some(hit) = hit.filter(|hit| hit.index < data.len()) else {
            return Ok(None);
        };
        if source.kind == ChartKind::Percent && settings.zoom_to_pie {
            if let Some(zoom) = PieZoom::new(hit.index, data.len()) {
                self.show_pie(session, element, Some(zoom))?;
                return Ok(Some((Change::Consumed, true)));
            }
            return Ok(Some((Change::Consumed, false)));
        }
        Ok((settings.zoomable && !settings.zoomed).then(|| {
            (
                Change::ChartZoom {
                    instance,
                    x: data.x()[hit.index],
                    index: hit.index,
                },
                false,
            )
        }))
    }
}

pub(super) fn click(
    page: &mut PageLayout,
    session: &Session<'_>,
    scene: &Scene<'_>,
    changes: &mut [Change],
) -> Result<bool> {
    let mut dirty = false;
    for change in changes {
        if let Change::Activate { instance, local: Some(local) } = *change
            && let Some(target) = scene.targets.get(instance as usize)
            && target.control.kind == Kind::Chart
            && !target.control.disabled
            && !target.control.busy
            && let Some((click, changed)) = page.click_chart(session, instance, local)?
        {
            *change = click;
            dirty |= changed;
        }
    }
    Ok(dirty)
}

pub(super) fn route(
    page: &mut PageLayout,
    session: &Session<'_>,
    scene: &Scene<'_>,
    walk: &mut HitWalk,
    input: &TimedInput<'_>,
    changes: &mut Vec<Change>,
) -> Result<bool> {
    let from = changes.len();
    if let Input::Hover { point, .. } = input.event {
        let hit = walk.first(&scene.tree, scene.root, point, |hit| {
            scene.targets.get(hit.instance as usize).is_some_and(|t| t.control.interactive())
        });
        let next = hit.and_then(|hit| {
            let control = scene.targets[hit.instance as usize].control;
            (control.kind == Kind::Chart && !control.disabled && !control.busy)
                .then(|| page.element(hit.instance as usize).map(|element| (element, page.chart_pointer(element, hit.point))))
                .flatten()
        });
        if page.charts.hovered != next {
            page.charts.hovered = next;
            page.redraw();
            return Ok(true);
        }
        return Ok(false);
    }
    if matches!(input.event, Input::Leave) {
        if page.charts.hovered.take().is_some() {
            page.redraw();
            return Ok(true);
        }
        return Ok(false);
    }
    let clicks = if let Input::ClickPress { clicks, .. } = input.event { clicks } else { 1 };
    if let Input::Press { point } | Input::ClickPress { point, .. } = input.event {
        page.charts.held = None;
        let hit = walk.first(&scene.tree, scene.root, point, |hit| {
            scene.targets.get(hit.instance as usize).is_some_and(|t| t.control.interactive())
        });
        let Some((hit, target)) = hit.map(|hit| (hit, scene.targets[hit.instance as usize])) else {
            return Ok(false);
        };
        if target.control.busy || target.control.disabled {
            return Ok(false);
        }
        let mut dirty = false;
        if target.control.kind == Kind::ChartPreview {
            dirty |= page.press_strip(session, target.identity, hit.instance, (point, hit.point, clicks), changes)?;
        } else if target.control.kind == Kind::ChartLegend {
            let mut grip = Grip::Gap;
            if let Some(index) = page.chip_at(hit.instance, hit.point)
                && let Some(series) = page.series_id(session, hit.instance, index)?
            {
                grip = Grip::Chip { index, series, due: Some(input.time + SOLO_DELAY), soloed: false };
            }
            page.charts.held = Some(Held { id: target.identity, point, grip });
        }
        return Ok(dirty || changes.len() > from);
    }
    let Some(mut held) = page.charts.held.take() else {
        return Ok(false);
    };
    let (point, released) = match input.event {
        Input::MovePress { point, .. } => (point, false),
        Input::Release { cancelled: true, .. } | Input::CancelPress => return Ok(false),
        Input::Release { point, .. } => (point, true),
        _ => (held.point, false),
    };
    let moved = matches!(input.event, Input::MovePress { .. });
    held.point = point;
    let place = scene.targets.iter().position(|t| t.identity == held.id).and_then(|at| {
        let control = scene.targets[at].control;
        let local = (!control.disabled && !control.busy).then(|| walk.local_point(&scene.tree, scene.root, at as u32, point));
        Some((at as u32, local??))
    });
    let mut dirty = false;
    match &mut held.grip {
        Grip::Strip(drag) => {
            if moved && let Some((instance, local)) = place {
                dirty |= page.drag_strip(session, instance, *drag, local, changes)?;
            }
        }
        Grip::Chip { index, series, due, soloed } => {
            let mut target = None;
            if let Some((instance, local)) = place
                && page.chip_at(instance, local) == Some(*index)
                && page.series_id(session, instance, *index)?.as_ref() == Some(series)
            {
                target = Some(instance);
            }
            if moved && target.is_none() {
                *due = None;
            }
            let solo = matches!(input.event, Input::ReportSteps) && due.is_some_and(|due| due <= input.time);
            if solo {
                (*due, *soloed) = (None, true);
            }
            if (solo || released && !*soloed)
                && let Some(instance) = target
            {
                dirty |= page.choose_series(session, instance, *index, solo, input.time, changes)?;
            }
        }
        Grip::Gap => {
            if released
                && let Some((instance, local)) = place
                && !scene.targets[instance as usize].control.tap_on_press
                && walk.first(&scene.tree, scene.root, point, |hit| hit.instance == instance).is_some()
                && let Some(index) = page.chip_at(instance, local)
            {
                dirty |= page.choose_series(session, instance, index, false, input.time, changes)?;
            }
        }
    }
    if !released {
        page.charts.held = Some(held);
    }
    Ok(dirty || changes.len() > from)
}
