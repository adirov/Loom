mod actions;
mod allowed;
mod charts;
mod code_cells;
mod content;
mod fields;
mod links;
mod role;
mod segments;
mod speech;
mod time_fields;
mod tokens;
mod told;

pub(crate) use actions::{holds, is_movable, list_and_row, moving, perform, turn};
pub use actions::{OfferedAction, identified_actions, offered_actions, visit_actions, waits};
pub use allowed::{Allowed, allowed};
pub use code_cells::{CodeCell, CodeCells, code_cells};
pub(crate) use fields::{has_secret_name, is_secret};
pub use fields::{SpokenField, spoken_field};
pub use links::{TextLink, text_links};
pub(crate) use links::answers_pointer;
pub use role::{Reading, Role};
pub use segments::{Segment, Segments, segments};
pub(crate) use speech::PageSpeech;
pub use speech::{Announcements, BusySpeech, BusyWord, Speech};
pub(crate) use time_fields::{change_time, time as shown_time, time_frames, time_layout, word};
pub use time_fields::{TimeField, TimeFields, time_fields};
pub(crate) use tokens::answers_press;
pub(crate) use told::{Teller, ToldPlaces, label_controls};
pub use told::{Told, ToldRole};
pub use tokens::{Token, TokenFrames, Tokens, tokens};

use crate::controls::{charts::ToldChart, page::scroll_position, scroll::ScrollPosition, batch::Controls};
use crate::layout::page::PageLayout;
use crate::layout::style::flag;
use crate::layout::tree::{Kind, NIL};
use crate::model::{Trust, Value};
use crate::session::{EvaluatedProperty, Session};
use crate::values::{Error, Result, Values};
use content::Content;
use links::Link;

const MAX_NODES: usize = 200_000;

pub(crate) mod key {
    pub const TEXT: u16 = 0;
    pub const IMAGE: u16 = 29;
    pub const VALUE: u16 = 30;
    pub const PLACEHOLDER: u16 = 33;
    pub const ON_TAP: u16 = 35;
    pub const ON_CHANGE: u16 = 36;
    pub const MARKERS: u16 = 66;
    pub const BINDING: u16 = 37;
    pub const HIDDEN: u16 = 41;
    pub const LABEL: u16 = 49;
    pub const DISABLED: u16 = 58;
    pub const ON_MENU: u16 = 61;
    pub const SECURE: u16 = 63;
    pub const STEPS: u16 = 65;
    pub const MARKDOWN: u16 = 67;
    pub const ROLE: u16 = 69;
    pub const SPOKEN: u16 = 70;
    pub const HELP: u16 = 71;
    pub const SPANS: u16 = 125;
    pub const ON_MOVE: u16 = 114;
    pub const HOLD: u16 = 168;
    pub const ON_LONG_PRESS: u16 = 117;
    pub const ACTION: u16 = 129;
    pub const ON_ACTION: u16 = 130;
    pub const ON_REVEAL: u16 = 138;
    pub const CHECKMARK: u16 = 140;
    pub const MOVE_DISABLED: u16 = 176;
    pub const CHART_TYPE: u16 = 206;
    pub const SERIES: u16 = 207;
    pub const CHART_RANGE: u16 = 209;
    pub const CHART_OPTIONS: u16 = 211;
    pub const SELECTED: u16 = 218;
    pub const ON_PRESS: u16 = 223;
    pub const SECRET_FIELD: u16 = 241;
    pub const SECRET_TEXT: u16 = 244;
    pub const ON_ADJUST: u16 = 255;
    pub const BUSY: u16 = 259;
}

pub trait AccessHost {
    fn inherited_label(&self, row: &AccessNode) -> String {
        row.label.clone()
    }

    fn hosted_actions(&self, _session: &Session<'_>, _instance: u32, _inner: crate::model::Frame) -> Vec<(String, crate::controls::text_actions::TextActionHit)> {
        Vec::new()
    }

    fn hosted_links(&self, _session: &Session<'_>, _instance: u32, _inner: crate::model::Frame) -> Vec<(String, String, crate::model::Frame)> {
        Vec::new()
    }

    fn reads_sensitive(&self) -> bool {
        false
    }

    fn hides_text(&self) -> bool {
        false
    }

    fn marks_media(&self) -> bool {
        false
    }

    fn offers_text_actions(&self, _instance: u32) -> bool {
        false
    }

    fn secret_text(&self, _instance: u32) -> Option<String> {
        None
    }

    fn spoken(&self) -> Option<u32> {
        None
    }
}

pub struct Unattended;

impl AccessHost for Unattended {}

#[derive(Clone, Debug, PartialEq)]
pub struct AccessNode {
    pub element: u32,
    pub instance: u32,
    pub parent: Option<u32>,
    pub role: Role,
    pub label: String,
    pub value: Option<String>,
    pub number: Option<f64>,
    pub on: Option<bool>,
    pub help: String,
    pub enabled: bool,
    pub focused: bool,
    pub link: Option<String>,
}

impl AccessNode {
    pub fn scroll_bar(&self, page: &PageLayout) -> Option<ScrollPosition> {
        (self.role == Role::ScrollBar).then(|| scroll_position(&page.layout.tree, self.element).0)
    }

    pub fn has_actions(&self) -> bool {
        !matches!(self.role, Role::ScrollBar | Role::CodeField | Role::TimePicker | Role::Tokens)
    }
}

#[derive(Default)]
struct Spoken {
    label: String,
    value: Option<String>,
    number: Option<f64>,
    on: Option<bool>,
    help: String,
    state: Option<Role>,
}

#[derive(Default)]
struct Traits {
    role: String,
    tap: bool,
    press: bool,
    adjust: bool,
    has_label: bool,
    describes_text: bool,
    link: Option<String>,
    plain: Option<String>,
}

struct Reader<'a, 'd, H> {
    page: &'a mut PageLayout,
    session: &'a Session<'d>,
    host: &'a H,
    focus: Option<u32>,
    controls: Option<&'a Controls>,
    drawn_controls: bool,
    around_focus: Vec<u32>,
    nodes: Vec<AccessNode>,
}

pub fn trim_text(raw: String) -> String {
    let solid = |c: char| matches!(c, '!'..='~') || c.is_alphabetic();
    let whole = raw.chars().next().is_none_or(solid) && raw.chars().next_back().is_none_or(solid);
    if whole { raw } else { trim(&raw).to_owned() }
}

pub fn is_single_link(text: &str, range: std::ops::Range<usize>) -> bool {
    let Some(part) = crate::controls::shown_text::copy(text,range,true) else {return false;};
    is_whole_link(text, part)
}

fn is_whole_link(text: &str, part: &str) -> bool {
    let whole = trim(text);
    !whole.is_empty() && trim(part) == whole
}

pub use content::{is_chevron, trimmed};

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}')
}

pub(crate) fn named(values: Values<'_>, record: Value, name: &str) -> Result<Option<Value>> {
    let Value::Record(id) = record else { return Ok(None) };
    let (keys, fields) = values.record(id)?;
    for (&key, &field) in keys.iter().zip(fields) {
        if values.string(key)? == name {
            return Ok(Some(field));
        }
    }
    Ok(None)
}

fn as_string(values: Values<'_>, value: Value) -> Result<Option<String>> {
    Ok(match value {
        Value::String(id) => Some(values.string(id)?.to_owned()),
        _ => None,
    })
}

pub(crate) fn can_adjust(session: &Session<'_>, instance: u32) -> Result<bool> {
    Ok(!actions::holds(session, instance, key::DISABLED)? && !actions::waits(session, instance)?)
}

pub enum ControlAction {
    Slider(bool),
    Segment { index: u32, changed: bool, title: String },
}

pub fn control_actions(session: &Session<'_>, layout: &PageLayout, instance: u32) -> Result<Vec<ControlAction>> {
    let props = actions::properties(session, instance)?;
    let kind = Kind::from_code(session.instances()[instance as usize].kind);
    let mut result = Vec::new();
    if kind == Some(Kind::Slider) && actions::last(props, 128).is_some_and(|p| !matches!(p.value, Value::Null))
        && Allowed::for_item(session, instance, false, false)?.has(Allowed::EDIT) {
        result.extend([ControlAction::Slider(true), ControlAction::Slider(false)]);
    }
    if kind == Some(Kind::Segments) && !actions::holds(session, instance, key::DISABLED)? && !actions::waits(session, instance)? {
        let Some((titles, _)) = layout.element(instance as usize).and_then(|e| layout.segment_titles(e)) else { return Ok(result) };
        let index = titles.picked();
        for (at, title) in titles.labels.iter().enumerate() {
            result.push(ControlAction::Segment { index: at as u32, changed: Some(at) != index, title: title.clone() });
        }
    }
    Ok(result)
}

fn items(values: Values<'_>, value: Value) -> Result<&[Value]> {
    match value {
        Value::List(range) => values.list(range),
        _ => Ok(&[]),
    }
}

fn spoken_state(
    values: Values<'_>,
    value: Value,
    selected: Option<bool>,
) -> Result<(Option<bool>, Option<String>)> {
    let words = as_string(values, value)?;
    if selected.is_some() {
        return Ok((selected, words));
    }
    Ok(match (value, words.as_deref()) {
        (Value::Null, _) => (None, None),
        (_, Some("0")) => (Some(false), None),
        (_, Some("1")) => (Some(true), None),
        _ => (Some(values.truth(value)?), words),
    })
}

impl<'d, H: AccessHost> Reader<'_, 'd, H> {
    fn kind(&self, e: u32) -> Kind {
        self.page.layout.n(e).kind
    }

    fn hidden(&self, e: u32) -> bool {
        self.page.layout.style(e).has(flag::HIDDEN)
            || !self.host.reads_sensitive() && crate::controls::field_capture::protected_ancestor(self.session, self.page.instance_of(e) as usize)
    }

    fn properties(&self, e: u32) -> Result<&[EvaluatedProperty]> {
        let instance = &self.session.instances()[self.page.instance_of(e) as usize];
        instance.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)
    }

    fn value(&self, e: u32, key: u16) -> Result<Value> {
        let props = self.properties(e)?;
        let found = props.iter().rev().find(|p| p.key == key && p.action.is_none());
        Ok(found.map_or(Value::Null, |p| p.value))
    }

    fn string(&self, e: u32, key: u16) -> Result<String> {
        self.session.values().text(self.value(e, key)?)
    }

    fn truth(&self, e: u32, key: u16) -> Result<bool> {
        self.session.values().truth(self.value(e, key)?)
    }

    fn acts(&self, e: u32, key: u16) -> Result<bool> {
        Ok(self.properties(e)?.iter().any(|p| p.key == key && p.action.is_some()))
    }

    fn number(&self, e: u32) -> Result<f64> {
        let props = self.properties(e)?;
        let found = props
            .iter()
            .rev()
            .find(|p| matches!(p.key, key::VALUE | key::BINDING) && p.action.is_none());
        let number = found.and_then(|p| self.session.values().double(p.value));
        Ok(number.filter(|v| !v.is_nan()).unwrap_or(0.0))
    }

    fn is_on(&self, e: u32) -> Result<bool> {
        let id = self.session.instances()[self.page.instance_of(e) as usize].identity;
        match self.controls.and_then(|c| c.switch_choices.iter().find(|choice| choice.id == id)) {
            Some(choice) => Ok(choice.side),
            None => Ok(self.number(e)? != 0.0),
        }
    }

    fn selected(&self, e: u32) -> Result<Option<bool>> {
        Ok(match self.value(e, key::SELECTED)? {
            Value::Null => None,
            value => Some(self.session.values().truth(value)?),
        })
    }

    fn withheld(&self, role: &str) -> bool {
        role == "none" || role == "sensitive" && !self.host.reads_sensitive()
    }

    fn traits(&self, e: u32) -> Result<Traits> {
        let mut found = Traits::default();
        let mut role = Value::Null;
        for property in self.properties(e)? {
            match (property.key, property.action.is_some()) {
                (key::ON_TAP, true) => found.tap = true,
                (key::ON_PRESS, true) => found.press = self.session.trust() == Trust::App,
                (key::ON_ADJUST, true) => found.adjust = true,
                (key::ROLE, false) => role = property.value,
                (key::LABEL, false) => found.has_label = true,
                (key::HELP | key::SPOKEN | key::SECRET_TEXT | key::SELECTED, false) => found.describes_text = true,
                _ => {}
            }
        }
        if role != Value::Null {
            found.role = self.session.values().text(role)?;
        }
        Ok(found)
    }

    fn styled(&self, e: u32) -> Result<(String, Vec<Link>)> {
        links::styled(self.session, self.page, self.page.instance_of(e), |text, spans, values| {
            Ok((text, links::read(values, spans)?))
        })
    }

    fn single_link(&self, e: u32, text: &str, links: &[Link]) -> Result<Option<String>> {
        let [link] = links else { return Ok(None) };
        if self.acts(e, key::ON_TAP)? {
            return Ok(None);
        }
        Ok(is_single_link(text, link.range.clone()).then(|| link.target.clone()))
    }

    fn whole_link(&self, e: u32) -> Result<Option<String>> {
        let (text, links) = self.styled(e)?;
        self.single_link(e, &text, &links)
    }

    fn role(&mut self, e: u32, traits: &mut Traits) -> Result<Option<Role>> {
        if let Some(role) = Role::named(&traits.role) {
            return Ok(Some(role));
        }
        let kind = self.kind(e);
        let labelled = if kind == Kind::Image { !self.string(e, key::LABEL)?.is_empty() } else { traits.has_label };
        let checkmark = kind == Kind::Image && self.checks(e)?;
        Ok(match Role::infer(kind, traits.adjust, traits.tap, traits.press, labelled, checkmark) {
            Reading::Role(role) => Some(role),
            Reading::Silent if kind == Kind::Media && traits.role.is_empty() && self.host.marks_media() => Some(Role::Group),
            Reading::Silent => ((self.drawn_controls || self.focus == Some(e)) && kind == Kind::Image && traits.tap).then_some(Role::Button),
            Reading::Text => {
                if self.host.offers_text_actions(self.page.instance_of(e)) {
                    return Ok(Some(Role::Group));
                }
                if let Some(owner) = self.page.layout.host(e)
                    && (self.kind(owner) == Kind::Button || self.acts(owner, key::ON_TAP)?)
                {
                    if self.focus != Some(e) {
                        return Ok(None);
                    }
                    if traits.tap {
                        return Ok(Some(Role::Button));
                    }
                }
                if traits.press || self.drawn_controls && traits.tap {
                    return Ok(Some(Role::Button));
                }
                let (text, links) = self.styled(e)?;
                let role = if links.is_empty() {
                    Some(Role::StaticText)
                } else if let Some(target) = self.single_link(e, &text, &links)? {
                    traits.link = Some(target);
                    Some(Role::Link)
                } else {
                    Some(Role::Group)
                };
                if !traits.has_label && !traits.describes_text {
                    traits.plain = Some(text);
                }
                role
            }
            Reading::Label => {
                let label = self.string(e, key::LABEL)?;
                let silent = label.is_empty() || self.holds_readable(e)?;
                (!silent).then_some(Role::Group)
            }
        })
    }

    fn checks(&self, e: u32) -> Result<bool> {
        let mark = as_string(self.session.values(), self.value(e, key::CHECKMARK)?)?;
        Ok(mark.is_some_and(|mark| !mark.is_empty()))
    }

    fn chosen(&mut self, e: u32) -> Option<u32> {
        self.page.chosen_part(e)
    }

    fn speaks(&self, child: u32, chosen: Option<u32>) -> bool {
        chosen.is_none_or(|chosen| self.page.holds(child, chosen))
    }

    fn holds_readable(&mut self, e: u32) -> Result<bool> {
        let chosen = self.chosen(e);
        for at in 0..self.page.layout.children(e).len() {
            let child = self.page.layout.children(e)[at];
            if self.hidden(child) {
                continue;
            }
            let mut traits = self.traits(child)?;
            if traits.role == "none" || !self.speaks(child, chosen) {
                continue;
            }
            let kind = self.kind(child);
            if matches!(kind, Kind::Scroll | Kind::HScroll)
                || crate::layout::page::is_field(kind)
                || (traits.has_label && !self.string(child, key::LABEL)?.is_empty())
                || self.role(child, &mut traits)?.is_some()
                || self.holds_readable(child)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn text(&self, e: u32) -> Result<String> {
        let instance = self.page.instance_of(e);
        let raw = if !self.string(e, key::SECRET_TEXT)?.is_empty() {
            let read = self.host.reads_sensitive();
            read.then(|| self.host.secret_text(instance)).flatten().unwrap_or_default()
        } else {
            self.styled(e)?.0
        };
        Ok(trim_text(raw))
    }

    fn given(&self, e: u32) -> Result<Value> {
        let values = self.session.values();
        let value = self.value(e, key::SPOKEN)?;
        let empty = as_string(values, value)?.is_some_and(|text| text.is_empty());
        Ok(if empty { Value::Null } else { value })
    }

    fn spoken(&mut self, e: u32, role: Role, name: &str) -> Result<Spoken> {
        let values = self.session.values();
        let explicit = self.given(e)?;
        let given = match explicit {
            Value::Null => None,
            value => Some(values.text(value)?),
        };
        let mut view = Spoken {
            label: self.string(e, key::LABEL)?,
            help: self.string(e, key::HELP)?,
            ..Spoken::default()
        };
        let unnamed = view.label.is_empty();
        match self.kind(e) {
            Kind::Text if name == "staticTextValue" => {
                view.value = Some(given.map_or_else(|| self.text(e), Ok)?);
            }
            Kind::Text => {
                if unnamed {
                    view.label = self.text(e)?;
                }
                let (on, words) = spoken_state(values, explicit, self.selected(e)?)?;
                if role.holds_state() && on.is_some() {
                    (view.on, view.value) = (on, words);
                } else {
                    view.value = given;
                }
            }
            Kind::Toggle => {
                if unnamed && let Some(&child) = self.page.layout.children(e).first() && !self.hidden(child) {
                    let sensitive = self.string(child, key::ROLE)? == "sensitive";
                    if !sensitive || self.host.reads_sensitive() {
                        view.label = self.text(child)?;
                    }
                }
                view.on = Some(self.is_on(e)?);
                view.value = as_string(values, explicit)?;
            }
            Kind::Image if self.checks(e)? => {
                view.on = Some(self.number(e)? != 0.0);
                view.value = as_string(values, explicit)?;
            }
            Kind::Slider | Kind::Progress => {
                view.number = Some(self.number(e)?);
                view.value = given;
            }
            Kind::StepSlider => self.steps(e, given, &mut view)?,
            Kind::KeyEntry => {
                if !is_secret(self.session, self.page.instance_of(e))? {
                    view.value = Some(self.string(e, key::TEXT)?);
                    if let Some(description) = given {
                        view.help = description;
                    }
                }
            }
            Kind::TextField | Kind::SearchField | Kind::TokenField => {
                if unnamed {
                    view.label = self.string(e, key::PLACEHOLDER)?;
                }
                if !self.truth(e, key::SECURE)? {
                    let instance = self.page.instance_of(e);
                    view.value = Some(if self.kind(e) == Kind::SearchField && !is_secret(self.session, instance)?
                        && let Some(active) = self.page.active_field(instance)
                    {
                        active.edit.text().to_owned()
                    } else {
                        self.page.content(self.session, instance)?.0
                    });
                }
            }
            Kind::Segments => {
                view.value = self.segment(e).filter(|title| !title.is_empty());
            }
            kind @ (Kind::Chart | Kind::ChartPreview | Kind::ChartLegend) => {
                let told = if self.drawn_controls { Some(self.page.told_chart(self.session, e)?) } else { None };
                let (label, value) = match kind {
                    Kind::ChartPreview => {
                        let shown = match told {
                            Some(ToldChart::Range(range)) => Some(range),
                            _ => self.page.charts.range(e),
                        };
                        charts::range(values, self.value(e, key::CHART_RANGE)?, shown)?
                    }
                    Kind::ChartLegend => match told {
                        Some(ToldChart::Names(names)) => charts::shown(&names),
                        _ => charts::legend(values, self.value(e, key::SERIES)?)?,
                    },
                    _ => {
                        let count = match told {
                            Some(ToldChart::Count(count)) => Some(count),
                            _ => None,
                        };
                        let options = self.value(e, key::CHART_OPTIONS)?;
                        let kind = if self.page.charts.pie_zoom(e).is_some() {
                            "pie".to_owned()
                        } else {
                            self.string(e, key::CHART_TYPE)?
                        };
                        charts::plot(values, options, &kind, count)?
                    }
                };
                if unnamed {
                    view.label = label;
                }
                view.value = Some(given.unwrap_or(value));
            }
            _ => self.read_content(e, role, name, explicit, &mut view)?,
        }
        Ok(view)
    }

    fn steps(&self, e: u32, given: Option<String>, view: &mut Spoken) -> Result<()> {
        let values = self.session.values();
        let options = items(values, self.value(e, key::STEPS)?)?;
        let label = |&step: &Value| -> Result<String> {
            if !matches!(step, Value::Record(_)) {
                return values.text(step);
            }
            let named = match named(values, step, "label")? {
                Some(label) => Some(label),
                None => named(values, step, "title")?,
            };
            named.map_or(Ok(String::new()), |label| values.text(label))
        };
        if view.label.is_empty() && let [first, .., last] = options {
            view.label = format!("{} \u{2013} {}", label(first)?, label(last)?);
        } else if view.label.is_empty() && let [only] = options {
            let only = label(only)?;
            view.label = format!("{only} \u{2013} {only}");
        }
        let id = self.session.instances()[self.page.instance_of(e) as usize].identity;
        let value = match self.controls.and_then(|c| c.step_thumb(id)) {
            Some(thumb) => thumb.target(),
            None => self.number(e)?,
        };
        let index = crate::controls::step_slider::StepSlider::index(value, options.len());
        if self.drawn_controls { view.number = Some(index as f64) }
        view.value = match given {
            Some(given) => Some(given),
            None => options.get(index).map(label).transpose()?,
        };
        Ok(())
    }

    fn segment(&self, e: u32) -> Option<String> {
        let (titles, _) = self.page.segment_titles(e)?;
        titles.labels.get(titles.picked()?).cloned()
    }

    fn read_content(&mut self, e: u32, role: Role, name: &str, explicit: Value, view: &mut Spoken) -> Result<()> {
        let values = self.session.values();
        let is_named = Role::named(name).is_some();
        let mut content = Content::default();
        if !self.drawn_controls || !Role::exposes_children(name) {
            self.gather(e, &mut content)?;
        }
        let (label, mut details) = content.named(std::mem::take(&mut view.label));
        while details.last().is_some_and(|last| last.chars().all(content::is_chevron)) {
            details.pop();
        }
        let state = content.state;
        if !is_named {
            view.state = state.map(|s| s.0);
        }
        let details = details.join(", ");
        view.value = Some(if role.holds_state() || view.state.is_some() {
            let selected = if role.holds_state() { self.selected(e)? } else { None };
            let (on, words) = spoken_state(values, explicit, selected)?;
            view.on = Some(on.or(state.map(|s| s.1)).unwrap_or(false));
            words.unwrap_or(details)
        } else if matches!(explicit, Value::Null) {
            details
        } else {
            values.text(explicit)?
        });
        view.label = content::trimmed(&label);
        let value = view.value.take().map(|value| content::trimmed(&value));
        view.value = value.filter(|value| !value.is_empty());
        if view.help.is_empty() {
            view.help = content.help;
        }
        Ok(())
    }

    fn gather(&mut self, e: u32, content: &mut Content) -> Result<()> {
        let chosen = self.chosen(e);
        for at in 0..self.page.layout.children(e).len() {
            let child = self.page.layout.children(e)[at];
            if self.hidden(child) || !self.speaks(child, chosen) {
                continue;
            }
            let role = self.string(child, key::ROLE)?;
            if self.withheld(&role) {
                continue;
            }
            let kind = self.kind(child);
            if content.state.is_none() {
                let checks = self.checks(child)?;
                if let Some(role) = Role::named(&role).filter(|role| role.holds_state()) {
                    let value = self.value(child, key::SPOKEN)?;
                    let (on, _) = spoken_state(self.session.values(), value, self.selected(child)?)?;
                    let marked = checks && self.number(child)? != 0.0;
                    content.state = Some((role, on.unwrap_or(marked)));
                } else if kind == Kind::Toggle || kind == Kind::Image && checks {
                    let role = if kind == Kind::Toggle { Role::Toggle } else { Role::CheckBox };
                    content.state = Some((role, self.is_on(child)?));
                }
            }
            if content.help.is_empty() {
                content.help = self.string(child, key::HELP)?;
            }
            let label = self.string(child, key::LABEL)?;
            if !label.is_empty() {
                content.parts.push(label);
            } else if kind == Kind::Text {
                let words = self.text(child)?;
                if !words.is_empty() {
                    content.parts.push(words);
                }
            } else {
                self.gather(child, content)?;
            }
        }
        Ok(())
    }

    fn enclose_focus(&mut self) -> Result<()> {
        let Some(mut e) = self.focus else { return Ok(()) };
        while !self.hidden(e) && !self.withheld(&self.string(e, key::ROLE)?) {
            let above = self.page.layout.n(e).parent;
            if above == NIL {
                break;
            }
            let chosen = self.chosen(above);
            if !self.speaks(e, chosen) {
                break;
            }
            self.around_focus.push(above);
            e = above;
        }
        Ok(())
    }

    #[cold]
    fn visit_inside(&mut self, focus: u32) -> Result<()> {
        let at = self.nodes.len();
        self.visit(focus, Some(at as u32 - 1))?;
        let (above, inside) = self.nodes.split_at_mut(at);
        for node in inside {
            if node.label.is_empty() && node.role != Role::Button {
                node.label = self.host.inherited_label(&above[at - 1]);
            }
        }
        Ok(())
    }

    fn scrolling(&mut self, e: u32, parent: Option<u32>) -> Result<()> {
        let tree = &self.page.layout.tree;
        if tree.is_pager(e) {
            return Ok(());
        }
        let position = scroll_position(tree, e).0;
        if position.furthest <= 0. {
            return Ok(());
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(Error::Limit("access nodes"));
        }
        let instance = self.page.instance_of(e);
        self.nodes.push(AccessNode {
            element: e,
            instance,
            parent,
            role: Role::ScrollBar,
            label: self.string(e, key::LABEL)?,
            value: None,
            number: Some(position.scrolled_percent()),
            on: None,
            help: self.string(e, key::HELP)?,
            enabled: !self.truth(e, key::DISABLED)? && !actions::waits(self.session, instance)?,
            focused: false,
            link: None,
        });
        Ok(())
    }

    fn tokens(&mut self, e: u32, parent: Option<u32>) -> Result<()> {
        let instance = self.page.instance_of(e);
        if !tokens::has_tokens(self.session, instance)? {
            return Ok(());
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(Error::Limit("access nodes"));
        }
        self.nodes.push(AccessNode {
            element: e,
            instance,
            parent,
            role: Role::Tokens,
            label: String::new(),
            value: None,
            number: None,
            on: None,
            help: String::new(),
            enabled: !self.truth(e, key::DISABLED)? && !actions::waits(self.session, instance)?,
            focused: false,
            link: None,
        });
        Ok(())
    }

    fn split_control(&mut self, e: u32, parent: Option<u32>) -> Result<()> {
        if self.nodes.len() >= MAX_NODES {
            return Err(Error::Limit("access nodes"));
        }
        let instance = self.page.instance_of(e);
        let mut label = self.string(e, key::LABEL)?;
        let (role, value) = if self.kind(e) == Kind::CodeField {
            (Role::CodeField, code_cells::entry(self.session, self.page, instance, e)?.code())
        } else {
            if label.is_empty() {
                label = time_fields::word(self.session, "Time");
            }
            let digits: Vec<_> = time_fields::time(self.session, instance)?.digits().collect();
            (Role::TimePicker, digits.join(":"))
        };
        self.nodes.push(AccessNode {
            element: e,
            instance,
            parent,
            role,
            label,
            value: Some(value).filter(|value| !value.is_empty()),
            number: None,
            on: None,
            help: self.string(e, key::HELP)?,
            enabled: !self.truth(e, key::DISABLED)? && !actions::waits(self.session, instance)?,
            focused: false,
            link: None,
        });
        Ok(())
    }

    fn visit_media(&mut self, e: u32, parent: Option<u32>, focus: Option<u32>) -> Result<()> {
        let chosen = self.chosen(e);
        for at in 0..self.page.layout.children(e).len() {
            let child = self.page.layout.children(e)[at];
            if Some(child) == focus || self.hidden(child) || !self.speaks(child, chosen) {
                continue;
            }
            if self.kind(child) == Kind::Media {
                let mut traits = self.traits(child)?;
                if traits.role.is_empty() && !traits.has_label && self.role(child, &mut traits)? == Some(Role::Group) {
                    self.visit(child, parent)?;
                }
            } else if !self.withheld(&self.string(child, key::ROLE)?) {
                self.visit_media(child, parent, focus)?;
            }
        }
        Ok(())
    }

    fn visit(&mut self, e: u32, parent: Option<u32>) -> Result<()> {
        if self.hidden(e) {
            return Ok(());
        }
        let mut traits = self.traits(e)?;
        if self.withheld(&traits.role) {
            return Ok(());
        }
        if self.drawn_controls && matches!(self.kind(e), Kind::CodeField | Kind::TimePicker) {
            return self.split_control(e, parent);
        }
        if self.drawn_controls && self.kind(e) == Kind::TokenField {
            self.tokens(e, parent)?;
        }
        if self.drawn_controls && traits.role.is_empty() && matches!(self.kind(e), Kind::Scroll | Kind::HScroll) {
            self.scrolling(e, parent)?;
        }
        let mut parent = parent;
        if let Some(role) = self.role(e, &mut traits)? {
            if self.nodes.len() >= MAX_NODES {
                return Err(Error::Limit("access nodes"));
            }
            let decided = !traits.role.is_empty() || traits.press || traits.adjust;
            let link = match traits.link.take() {
                None if decided && self.kind(e) == Kind::Text => self.whole_link(e)?,
                link => link,
            };
            let spoken = match traits.plain {
                Some(text) => Spoken { label: trim_text(text), ..Spoken::default() },
                None => self.spoken(e, role, &traits.role)?,
            };
            self.nodes.push(AccessNode {
                element: e,
                instance: self.page.instance_of(e),
                parent,
                role: spoken.state.unwrap_or(role),
                label: spoken.label,
                value: spoken.value,
                number: spoken.number,
                on: spoken.on,
                help: spoken.help,
                enabled: !self.truth(e, key::DISABLED)?,
                focused: false,
                link,
            });
            if !Role::exposes_children(&traits.role) {
                let focus = self.focus.filter(|_| self.around_focus.contains(&e));
                if let Some(focus) = focus {
                    self.visit_inside(focus)?;
                }
                if self.host.marks_media() {
                    self.visit_media(e, parent, focus)?;
                }
                return Ok(());
            }
            parent = Some(self.nodes.len() as u32 - 1);
        }
        let chosen = self.chosen(e);
        for at in 0..self.page.layout.children(e).len() {
            let child = self.page.layout.children(e)[at];
            if self.speaks(child, chosen) {
                self.visit(child, parent)?;
            }
        }
        Ok(())
    }
}

impl PageLayout {
    pub fn access(
        &mut self,
        session: &Session<'_>,
        host: &impl AccessHost,
        focus: Option<u32>,
    ) -> Result<Vec<AccessNode>> {
        self.access_rows(session, host, focus, None, false)
    }

    pub(crate) fn access_rows(
        &mut self,
        session: &Session<'_>,
        host: &impl AccessHost,
        focus: Option<u32>,
        controls: Option<&Controls>,
        drawn_controls: bool,
    ) -> Result<Vec<AccessNode>> {
        let root = self.root();
        let focus = focus.and_then(|instance| self.element(instance as usize));
        let mut reader = Reader {
            page: self,
            session,
            host,
            focus,
            controls,
            drawn_controls,
            around_focus: Vec::new(),
            nodes: Vec::new(),
        };
        if root != NIL {
            reader.enclose_focus()?;
            reader.visit(root, None)?;
        }
        Ok(reader.nodes)
    }

    pub fn mark_focus(&self, nodes: &mut [AccessNode], focus: Option<u32>, spoken: Option<u32>) {
        let shown = |instance: Option<u32>| self.element(instance? as usize);
        let spoken = shown(spoken);
        let Some(current) = shown(focus).or(spoken) else { return };
        let mut blocked = false;
        for node in nodes.iter_mut() {
            node.focused = false;
            if matches!(node.role, Role::CodeField | Role::TimePicker) && node.element == current {
                blocked = true;
            }
        }
        if blocked {
            return;
        }
        let parent = |&e: &u32| Some(self.layout.n(e).parent).filter(|&parent| parent != NIL);
        let ancestors: Vec<u32> = std::iter::successors(Some(current), parent).collect();
        let spoken_depth = spoken.and_then(|s| ancestors.iter().position(|&e| e == s));
        let mut best_depth = usize::MAX;
        let mut best_first = None;
        let mut best_on = None;
        for (index, node) in nodes.iter().enumerate() {
            if !node.has_actions() {
                continue;
            }
            let depth = ancestors
                .iter()
                .position(|&e| e == node.element)
                .filter(|_| Some(node.element) != spoken || node.role != Role::StaticText)
                .or_else(|| {
                    let sd = spoken_depth?;
                    (sd <= best_depth
                        && node.role != Role::StaticText
                        && std::iter::successors(Some(node.element), parent)
                            .any(|above| Some(above) == spoken))
                    .then_some(sd)
                });
            let Some(depth) = depth else { continue };
            if depth < best_depth {
                best_depth = depth;
                best_first = Some(index);
                best_on = (node.on == Some(true)).then_some(index);
            } else if depth == best_depth && best_on.is_none() && node.on == Some(true) {
                best_on = Some(index);
            }
        }
        if let Some(index) = best_on.or(best_first) {
            nodes[index].focused = true;
        }
    }
}
