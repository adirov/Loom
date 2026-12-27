mod actions;
mod charts;
mod content;
mod role;

pub(crate) use actions::perform;
pub use actions::{NamedAction, named_actions};
pub use role::Role;

use crate::layout::page::PageLayout;
use crate::layout::style::flag;
use crate::layout::tree::{Kind, NIL};
use crate::model::Value;
use crate::session::{EvaluatedProperty, Session};
use crate::values::{Error, Result, Values};
use content::Content;

const MAX_NODES: usize = 200_000;

mod key {
    pub const TEXT: u16 = 0;
    pub const VALUE: u16 = 30;
    pub const PLACEHOLDER: u16 = 33;
    pub const ON_TAP: u16 = 35;
    pub const BINDING: u16 = 37;
    pub const LABEL: u16 = 49;
    pub const DISABLED: u16 = 58;
    pub const SECURE: u16 = 63;
    pub const STEPS: u16 = 65;
    pub const ROLE: u16 = 69;
    pub const SPOKEN: u16 = 70;
    pub const HELP: u16 = 71;
    pub const SPANS: u16 = 125;
    pub const ACTION: u16 = 129;
    pub const ON_ACTION: u16 = 130;
    pub const CHECKMARK: u16 = 140;
    pub const CHART_TYPE: u16 = 206;
    pub const SERIES: u16 = 207;
    pub const CHART_RANGE: u16 = 209;
    pub const CHART_OPTIONS: u16 = 211;
    pub const SELECTED: u16 = 218;
    pub const ON_PRESS: u16 = 223;
    pub const OVERLAPPING: u16 = 224;
    pub const SECRET_TEXT: u16 = 244;
    pub const ON_ADJUST: u16 = 255;
    pub const BUSY: u16 = 259;
}

pub trait AccessHost {
    fn reads_sensitive(&self) -> bool {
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
    plain: Option<String>,
}

struct Link {
    range: std::ops::Range<usize>,
    target: String,
}

struct Reader<'a, 'd, H> {
    page: &'a mut PageLayout,
    session: &'a Session<'d>,
    host: &'a H,
    focus: Option<u32>,
    around_focus: Vec<u32>,
    nodes: Vec<AccessNode>,
}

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
                (key::ON_PRESS, true) => found.press = true,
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

    fn links(&self, spans: Value) -> Result<Vec<Link>> {
        let values = self.session.values();
        let mut links: Vec<Link> = Vec::new();
        let mut add = |target: Option<Value>, range: std::ops::Range<usize>| -> Result<()> {
            let target = target.map_or(Ok(String::new()), |t| values.text(t))?;
            if target.is_empty() || range.is_empty() {
                return Ok(());
            }
            match links.last_mut() {
                Some(last) if last.range.end == range.start && last.target == target => {
                    last.range.end = range.end;
                }
                _ => links.push(Link { range, target }),
            }
            Ok(())
        };
        match spans {
            Value::Spans(id) => {
                for run in values.spans(id)?.runs {
                    let start = run.location as usize;
                    let target = named(values, run.attributes, "link")?;
                    add(target, start..start + run.length as usize)?;
                }
            }
            Value::List(range) => {
                let mut at = 0;
                for &item in values.list(range)? {
                    let words = match item {
                        Value::Record(_) => named(values, item, "text")?.unwrap_or(Value::Null),
                        other => other,
                    };
                    let end = at + values.text(words)?.encode_utf16().count();
                    add(named(values, item, "link")?, at..end)?;
                    at = end;
                }
            }
            _ => {}
        }
        Ok(links)
    }

    fn span_text(&self, e: u32, text: String, spans: Value) -> Result<String> {
        let source = self.properties(e)?.iter().rev().find(|p| {
            p.action.is_none() && matches!(p.key, key::TEXT | key::BINDING | key::SPANS)
        });
        if source.is_some_and(|p| p.key == key::SPANS) {
            Ok(text)
        } else {
            crate::layout::page::plain_text(self.session.values(), spans)
        }
    }

    fn single_link(&self, e: u32, text: &str, links: &[Link]) -> Result<bool> {
        let [link] = links else { return Ok(false) };
        if self.acts(e, key::ON_TAP)? {
            return Ok(false);
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let Some(part) = units.get(link.range.clone()) else { return Ok(false) };
        let part = String::from_utf16_lossy(part);
        let whole = trim(text);
        Ok(!whole.is_empty() && trim(&part) == whole)
    }

    fn role(&mut self, e: u32, traits: &mut Traits) -> Result<Option<Role>> {
        if let Some(role) = Role::named(&traits.role) {
            return Ok(Some(role));
        }
        if traits.adjust && !traits.tap && !traits.press {
            return Ok(Some(Role::Slider));
        }
        Ok(match self.kind(e) {
            Kind::Text => {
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
                if traits.press {
                    return Ok(Some(Role::Button));
                }
                let (text, spans) = self.page.content(self.session, self.page.instance_of(e))?;
                if matches!(spans, Value::Null) {
                    if !traits.has_label && !traits.describes_text {
                        traits.plain = Some(text);
                    }
                    return Ok(Some(Role::StaticText));
                }
                let text = self.span_text(e, text, spans)?;
                let links = self.links(spans)?;
                let role = if links.is_empty() {
                    Some(Role::StaticText)
                } else if self.single_link(e, &text, &links)? {
                    Some(Role::Link)
                } else {
                    Some(Role::Group)
                };
                if !traits.has_label && !traits.describes_text {
                    traits.plain = Some(text);
                }
                role
            }
            Kind::Button => Some(Role::Button),
            Kind::Toggle => Some(Role::CheckBox),
            Kind::Slider | Kind::StepSlider | Kind::ChartPreview => Some(Role::Slider),
            Kind::Progress => Some(Role::ProgressIndicator),
            Kind::Image => {
                if self.checks(e)? {
                    Some(Role::CheckBox)
                } else if self.string(e, key::LABEL)?.is_empty() {
                    None
                } else {
                    Some(Role::Image)
                }
            }
            Kind::TextField | Kind::SearchField | Kind::TokenField => Some(Role::TextField),
            Kind::Segments => Some(Role::RadioGroup),
            Kind::Chart => Some(Role::Image),
            Kind::ChartLegend => Some(Role::Group),
            _ if traits.tap || traits.press => Some(Role::Button),
            _ if !traits.has_label => None,
            _ => {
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
        let mut owner = e;
        while self.kind(owner).transparent() {
            owner = self.page.layout.host(owner)?;
        }
        let tree = &mut self.page.layout.tree;
        let at = match tree.n(owner).kind {
            Kind::Fits => tree.n(owner).choice as usize,
            _ if tree.is_pager(owner) => tree.selected_page(owner),
            _ => return None,
        };
        let laid = tree.laid(owner);
        Some(if at < laid.len() { tree.id(laid, at) } else { NIL })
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
            let (text, spans) = self.page.content(self.session, instance)?;
            match spans {
                Value::Null => text,
                spans => self.span_text(e, text, spans)?,
            }
        };
        Ok(Self::trim_text(raw))
    }

    fn trim_text(raw: String) -> String {
        let solid = |c: char| matches!(c, '!'..='~') || c.is_alphabetic();
        let whole = raw.chars().next().is_none_or(solid) && raw.chars().next_back().is_none_or(solid);
        if whole { raw } else { trim(&raw).to_owned() }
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
                if unnamed && let Some(&child) = self.page.layout.children(e).first() {
                    let sensitive = self.string(child, key::ROLE)? == "sensitive";
                    if !sensitive || self.host.reads_sensitive() {
                        view.label = self.text(child)?;
                    }
                }
                view.on = Some(self.number(e)? != 0.0);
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
            Kind::TextField | Kind::SearchField | Kind::TokenField => {
                if unnamed {
                    view.label = self.string(e, key::PLACEHOLDER)?;
                }
                if !self.truth(e, key::SECURE)? {
                    let instance = self.page.instance_of(e);
                    view.value = Some(self.page.content(self.session, instance)?.0);
                }
            }
            Kind::Segments => {
                view.value = self.segment(e)?.filter(|title| !title.is_empty());
            }
            kind @ (Kind::Chart | Kind::ChartPreview | Kind::ChartLegend) => {
                let (label, value) = match kind {
                    Kind::ChartPreview => charts::range(values, self.value(e, key::CHART_RANGE)?, self.page.charts.range(e))?,
                    Kind::ChartLegend => charts::legend(values, self.value(e, key::SERIES)?)?,
                    _ => {
                        let options = self.value(e, key::CHART_OPTIONS)?;
                        charts::plot(values, options, &self.string(e, key::CHART_TYPE)?)?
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
        view.value = match given {
            Some(given) => Some(given),
            None => {
                let value = self.number(e)?;
                let last = options.len().saturating_sub(1) as f64;
                let index = if value.is_finite() { value.round().clamp(0.0, last) as usize } else { 0 };
                options.get(index).map(label).transpose()?
            }
        };
        Ok(())
    }

    fn segment(&self, e: u32) -> Result<Option<String>> {
        let values = self.session.values();
        let options = items(values, self.value(e, key::STEPS)?)?;
        let value = self.number(e)?;
        let last = options.len().saturating_sub(1) as f64;
        let picked = if self.truth(e, key::OVERLAPPING)? || value == -1.0 {
            let exact = value.trunc();
            (exact >= 0.0 && exact <= last).then_some(exact as usize)
        } else {
            Some(value.clamp(0.0, last) as usize)
        };
        let Some(&option) = picked.and_then(|at| options.get(at)) else {
            return Ok(None);
        };
        let field = |name| named(values, option, name).and_then(|v| v.map_or(Ok(None), |v| as_string(values, v)));
        if let (Some(_), Some(title)) = (field("id")?, field("title")?) {
            return Ok(Some(title));
        }
        values.text(option).map(Some)
    }

    fn read_content(&mut self, e: u32, role: Role, name: &str, explicit: Value, view: &mut Spoken) -> Result<()> {
        let values = self.session.values();
        let is_named = Role::named(name).is_some();
        let mut content = Content::default();
        self.gather(e, &mut content)?;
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
                    content.state = Some((role, self.number(child)? != 0.0));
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
                node.label.clone_from(&above[at - 1].label);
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
        let mut parent = parent;
        if let Some(role) = self.role(e, &mut traits)? {
            if self.nodes.len() >= MAX_NODES {
                return Err(Error::Limit("access nodes"));
            }
            let spoken = match traits.plain {
                Some(text) => Spoken { label: Self::trim_text(text), ..Spoken::default() },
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
            });
            if !Role::exposes_children(&traits.role) {
                return match self.focus {
                    Some(focus) if self.around_focus.contains(&e) => self.visit_inside(focus),
                    _ => Ok(()),
                };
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
        let root = self.root();
        let focus = focus.and_then(|instance| self.element(instance as usize));
        let mut reader = Reader {
            page: self,
            session,
            host,
            focus,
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
        for node in nodes.iter_mut() {
            node.focused = false;
        }
        let parent = |&e: &u32| Some(self.layout.n(e).parent).filter(|&parent| parent != NIL);
        for e in std::iter::successors(Some(current), parent) {
            let is_held = |node: &AccessNode| {
                if Some(e) == spoken {
                    node.role != Role::StaticText
                        && std::iter::successors(Some(node.element), parent).any(|above| above == e)
                } else {
                    node.element == e
                }
            };
            let first = nodes.iter().position(is_held);
            let chosen = nodes.iter().position(|node| node.on == Some(true) && is_held(node));
            if let Some(index) = chosen.or(first) {
                nodes[index].focused = true;
                return;
            }
        }
    }
}
