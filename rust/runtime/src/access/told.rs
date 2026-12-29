use super::actions::{acts, identified_actions, last, properties, waits};
use super::allowed::{Allowed, allowed};
use super::links::linked_text;
use super::segments::segments;
use super::time_fields::word;
use super::{AccessNode, Role, items, key, trim};
use crate::controls::Point;
use crate::display::Scene;
use crate::layout::page::{PageLayout, TextHost};
use crate::layout::tree::Kind;
use crate::model::{Frame, Trust, Value};
use crate::session::Session;
use crate::values::Result;
use std::collections::HashMap;

const MIN_VALUE: u16 = 31;
const MAX_VALUE: u16 = 32;
const UNCLIPPED_FRAME: u16 = 222;
const ON_TEXT_ACTION: u16 = 263;
const VERTICAL: u16 = 188;
const LINE_WIDTH: u16 = 119;
const LINEAR: u16 = 169;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum ToldRole {
    #[default]
    Group,
    Button,
    CheckBox,
    RadioButton,
    Text,
    Link,
    Image,
    Slider,
    Progress,
    Meter,
    Field,
    Area,
    Search,
    Secret,
    RadioGroup = 14,
    Row,
    MenuItem,
    TabGroup,
    Toggle = 19,
    ScrollBar,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub instance: u32,
    pub part: u32,
    pub role: ToldRole,
    pub frame: Frame,
    pub label: String,
    pub value: String,
    pub help: String,
    pub link: Option<String>,
    pub text_action: Option<Box<crate::controls::text_actions::TextActionHit>>,
    pub media: Option<String>,
    pub is_enabled: bool,
    pub is_focused: bool,
    pub secret: bool,
    pub localized: bool,
    pub on: Option<bool>,
    pub is_selected: Option<bool>,
    pub range: Option<[f64; 3]>,
    pub scroll: Option<(f64, bool)>,
    pub allowed: Allowed,
    pub actions: Vec<(String, Option<String>)>,
}

pub(crate) trait ToldPlaces {
    fn frame(&self, instance: u32, part: Option<Frame>) -> Option<(Frame, Option<Frame>)>;
    fn is_interactive(&self, instance: u32) -> bool;
    fn text_action_owner(&self, instance: u32) -> Option<u32>;
}

pub(crate) struct Teller<'a, 'd, P> {
    pub session: &'a Session<'d>,
    pub layout: &'a PageLayout,
    pub scene: Option<&'a Scene>,
    pub places: P,
    pub host: &'a dyn super::AccessHost,
}

impl<P: ToldPlaces> Teller<'_, '_, P> {
    pub fn tell(&self, nodes: &[AccessNode], text: &mut impl TextHost) -> Result<Option<Vec<Told>>> {
        let mut rows = Vec::with_capacity(nodes.len());
        if self.host.hides_text() {
            for node in nodes {
                let instance = node.instance;
                let kind = self.layout.layout.tree.n(node.element).kind;
                let explicit = |key| self.session.values().text(self.value(instance, key)?);
                let mut label = explicit(key::LABEL)?;
                if label.is_empty() && kind.is_input() {
                    label = explicit(key::PLACEHOLDER)?;
                }
                if label.is_empty() && !kind.is_input() {
                    continue;
                }
                rows.push(Told {
                    instance,
                    role: ToldRole::Secret,
                    secret: true,
                    frame: self.part_frame(instance, None)?,
                    label,
                    help: explicit(key::HELP)?,
                    is_enabled: node.enabled,
                    ..Told::default()
                });
            }
            return Ok(Some(rows));
        }
        for node in nodes {
            if matches!(node.role, Role::TimePicker | Role::CodeField) {
                self.tell_fields(node, &mut rows, text)?;
            } else if !self.tell_node(node, &mut rows, text)? {
                return Ok(None);
            }
        }
        name_by_headings(&mut rows);
        Ok(Some(rows))
    }

    fn value(&self, instance: u32, key: u16) -> Result<Value> {
        let found = last(properties(self.session, instance)?, key).filter(|property| property.action.is_none());
        Ok(found.map_or(Value::Null, |property| property.value))
    }

    fn number(&self, instance: u32, key: u16) -> Result<Option<f64>> {
        Ok(self.session.values().double(self.value(instance, key)?).filter(|number| number.is_finite()))
    }

    fn truth(&self, instance: u32, key: u16) -> Result<bool> {
        self.session.values().truth(self.value(instance, key)?)
    }

    fn is_trusted(&self) -> bool {
        self.session.trust() == Trust::App
    }

    fn insets_layer(&self, instance: u32, kind: Kind) -> Result<bool> {
        Ok(match kind {
            Kind::Divider | Kind::Image | Kind::Spinner | Kind::Svg | Kind::Media | Kind::Segments | Kind::Toggle | Kind::Progress | Kind::ColorPicker => true,
            Kind::Slider => {
                let is_linear = self.value(instance, LINE_WIDTH)? != Value::Null && self.value(instance, LINEAR)? != Value::Null;
                !self.truth(instance, VERTICAL)? && !is_linear
            }
            _ => false,
        })
    }

    fn layer(&self, node: &AccessNode, kind: Kind) -> Result<Option<Frame>> {
        if !self.insets_layer(node.instance, kind)? {
            return Ok(None);
        }
        Ok(Some(self.inner(node)))
    }

    fn inner(&self, node: &AccessNode) -> Frame {
        let (frame, padding) = (self.layout.layout.tree.n(node.element).frame, self.layout.insets(node.element));
        let (width, height) = ((frame.width - padding.horizontal()).max(0.), (frame.height - padding.vertical()).max(0.));
        Frame { x: padding.leading, y: padding.top, width, height }
    }

    fn frame(&self, node: &AccessNode, kind: Kind) -> Result<Frame> {
        self.part_frame(node.instance, self.layer(node, kind)?)
    }

    fn part_frame(&self, instance: u32, part: Option<Frame>) -> Result<Frame> {
        let is_whole = self.is_trusted() && self.truth(instance, UNCLIPPED_FRAME)?;
        let Some((frame, Some(visible))) = self.places.frame(instance, part) else { return Ok(Frame::default()) };
        Ok(if is_whole { frame } else { visible })
    }

    fn segment_frame(&self, instance: u32, segment: Frame) -> Frame {
        let Some((frame, visible)) = self.places.frame(instance, Some(segment)) else { return Frame::default() };
        if self.is_trusted() { frame } else { visible.unwrap_or_default() }
    }

    fn role(&self, node: &AccessNode, kind: Kind) -> Result<Option<ToldRole>> {
        let named = self.session.values().text(self.value(node.instance, key::ROLE)?)?;
        if Role::named(&named).is_none() {
            match kind {
                Kind::Toggle => return Ok(Some(ToldRole::Toggle)),
                Kind::Image if acts(self.session, node.instance, key::ON_TAP)? && !self.has_checkmark(node.instance)? => {
                    return Ok(Some(ToldRole::Button));
                }
                Kind::Text if node.role == Role::Group => return Ok(Some(ToldRole::Text)),
                _ => {}
            }
        }
        Ok(Some(match node.role {
            Role::Button => ToldRole::Button,
            Role::CheckBox => ToldRole::CheckBox,
            Role::RadioButton => ToldRole::RadioButton,
            Role::Toggle => ToldRole::Toggle,
            Role::StaticText => ToldRole::Text,
            Role::Link => ToldRole::Link,
            Role::Image => ToldRole::Image,
            Role::Slider => ToldRole::Slider,
            Role::LevelIndicator => ToldRole::Meter,
            Role::ProgressIndicator => ToldRole::Progress,
            Role::Group => ToldRole::Group,
            Role::Row => ToldRole::Row,
            Role::MenuItem => ToldRole::MenuItem,
            Role::TabGroup => ToldRole::TabGroup,
            Role::RadioGroup => ToldRole::RadioGroup,
            Role::ScrollBar => ToldRole::ScrollBar,
            Role::TextField if kind == Kind::KeyEntry => ToldRole::Field,
            Role::TextField if super::is_secret(self.session, node.instance)? => ToldRole::Secret,
            Role::TextField if kind == Kind::SearchField => ToldRole::Search,
            Role::TextField if kind == Kind::TextField && self.number(node.instance, crate::controls::field_label::LINE_LIMIT)?.is_some_and(|n| n > 1.) => ToldRole::Area,
            Role::TextField => ToldRole::Field,
            Role::CodeField | Role::TimePicker | Role::Tokens => return Ok(None),
        }))
    }

    fn has_checkmark(&self, instance: u32) -> Result<bool> {
        let Value::String(name) = self.value(instance, key::CHECKMARK)? else { return Ok(false) };
        Ok(!self.session.values().string(name)?.is_empty())
    }

    fn range(&self, node: &AccessNode, kind: Kind) -> Result<Option<[f64; 3]>> {
        if kind == Kind::StepSlider {
            let last_step = items(self.session.values(), self.value(node.instance, key::STEPS)?)?.len().saturating_sub(1) as f64;
            return Ok(Some([node.number.unwrap_or(0.), 0., last_step]));
        }
        let Some(number) = node.number else { return Ok(None) };
        let ends = if kind == Kind::Slider { [self.number(node.instance, MIN_VALUE)?, self.number(node.instance, MAX_VALUE)?] } else { [None; 2] };
        Ok(Some([number, ends[0].unwrap_or(0.), ends[1].unwrap_or(1.)]))
    }

    fn tell_fields(&self, node: &AccessNode, rows: &mut Vec<Told>, text: &mut impl TextHost) -> Result<()> {
        let instance = node.instance;
        let protected = super::is_secret(self.session, instance)?;
        let start = rows.len();
        rows.push(Told {
            instance,
            role: ToldRole::Group,
            localized: node.role == Role::TimePicker && self.session.values().text(self.value(instance, key::LABEL)?)?.is_empty(),
            secret: protected,
            frame: self.part_frame(instance, None)?,
            label: node.label.clone(),
            value: if protected { String::new() } else { node.value.clone().unwrap_or_default() },
            help: node.help.clone(),
            is_enabled: node.enabled,
            allowed: Allowed::REVEAL,
            ..Told::default()
        });
        if node.role == Role::TimePicker {
            let fields = super::time_fields(self.session, self.layout, node)?;
            let frames = super::time_frames(self.session, self.layout, node, text)?;
            for (i, (field, frame)) in fields.items.into_iter().zip(frames).enumerate() {
                rows.push(Told {
                    instance,
                    part: i as u32 + 1,
                    role: ToldRole::Slider,
                    frame: self.part_frame(instance, Some(frame))?,
                    label: field.label,
                    value: field.value.to_string(),
                    range: Some([field.value as f64, 0., field.limit as f64]),
                    is_enabled: node.enabled,
                    is_focused: field.is_focused,
                    localized: true,
                    allowed: fields.allowed,
                    ..Told::default()
                });
            }
        } else {
            let cells = super::code_cells(self.session, self.layout, node)?;
            for (i, cell) in cells.items.into_iter().enumerate() {
                rows.push(Told {
                    instance,
                    part: i as u32 + 1,
                    role: ToldRole::Field,
                    frame: self.part_frame(instance, Some(cell.frame))?,
                    label: cell.label,
                    value: cell.value.filter(|_| !protected).map(|v| v.to_string()).unwrap_or_default(),
                    is_enabled: node.enabled,
                    is_focused: cell.is_focused,
                    secret: protected,
                    allowed: cells.allowed,
                    ..Told::default()
                });
            }
        }
        if waits(self.session, instance)? {
            for row in &mut rows[start..] {
                self.wait(row, self.layout.layout.tree.n(node.element).kind);
            }
        }
        Ok(())
    }

    fn tell_node(&self, node: &AccessNode, rows: &mut Vec<Told>, text: &mut impl TextHost) -> Result<bool> {
        let instance = node.instance;
        let Some(kind) = Kind::from_code(self.session.instances()[instance as usize].kind) else { return Ok(false) };
        if node.role == Role::Tokens {
            let Some(frames) = self.layout.token_frames(self.session, instance) else { return Ok(false) };
            let split = super::tokens(self.session, self.layout, node)?;
            let keys = crate::controls::token_input::token_keys(self.session, instance)?;
            let field = self.session.instances()[instance as usize].identity;
            for ((token, key), frame) in split.items.into_iter().zip(keys).zip(frames.tokens) {
                let Some(part) = self.layout.token_part(field, key) else { return Ok(false) };
                rows.push(Told {
                    instance,
                    part,
                    role: ToldRole::Button,
                    frame: self.part_frame(instance, Some(frame))?,
                    label: token.title,
                    allowed: split.allowed,
                    is_enabled: node.enabled,
                    is_selected: Some(token.is_selected),
                    ..Told::default()
                });
            }
            return Ok(true);
        }
        if kind == Kind::Segments {
            self.tell_segments(node, rows)?;
            return Ok(true);
        }
        if kind == Kind::Media && node.role == Role::Group
            && self.value(instance, key::LABEL)? == Value::Null && self.value(instance, key::ROLE)? == Value::Null
        {
            let mut name = self.session.values().text(self.value(instance, key::IMAGE)?)?;
            if name.is_empty() {
                name = self.session.values().text(self.value(instance, key::TEXT)?)?;
            }
            if !name.is_empty() {
                rows.push(Told {
                    instance,
                    media: Some(name),
                    frame: self.frame(node, kind)?,
                    is_enabled: !waits(self.session, instance)?,
                    ..Told::default()
                });
            }
            return Ok(true);
        }
        let Some(role) = self.role(node, kind)? else { return Ok(false) };
        let direct = kind == Kind::Text && acts(self.session, instance, ON_TEXT_ACTION)?;
        let mut links = Vec::new();
        if kind == Kind::Text {
            if direct && (!self.is_trusted() || crate::controls::field_capture::protected_ancestor(self.session, instance as usize)) {
                return Ok(false);
            }
            if node.link.is_none() {
                let (words, found) = linked_text(self.session, self.layout, node)?;
                links = found;
                if !matches!(role, ToldRole::Button | ToldRole::Slider) && trim(&words).is_empty() {
                    let explicit = self.value(instance, key::ROLE)?;
                    let name = self.session.values().text(explicit)?;
                    if Role::named(&name).is_none() {
                        return Ok(true);
                    }
                }
            }
        }
        let mut row = Told {
            instance,
            role,
            frame: self.frame(node, kind)?,
            label: node.label.clone(),
            value: node.value.clone().unwrap_or_default(),
            help: node.help.clone(),
            link: node.link.clone(),
            is_enabled: node.enabled,
            on: node.on,
            allowed: allowed(self.session, node)?,
            is_focused: node.focused,
            secret: super::is_secret(self.session, instance)?,
            ..Told::default()
        };
        if role == ToldRole::Secret || row.secret { row.value.clear(); }
        if kind == Kind::TokenField && node.role == Role::TextField {
            let Some(frames) = self.layout.token_frames(self.session, instance) else { return Ok(false) };
            row.frame = self.part_frame(instance, Some(frames.input))?;
        }
        if let Some(position) = node.scroll_bar(self.layout) {
            row.part = u32::MAX;
            row.range = node.number.map(|value| [value, 0., 100.]);
            row.scroll = Some((position.page_percent(), position.horizontal));
        } else {
            let selected = self.value(instance, key::SELECTED)?;
            row.is_selected = if selected == Value::Null { None } else { Some(self.session.values().truth(selected)?) };
            row.range = self.range(node, kind)?;
            row.actions = identified_actions(self.session, self.layout, instance)?.into_iter().map(|(action, id)| (action.name, id)).collect();
        }
        if role == ToldRole::Text && !row.value.is_empty() {
            let value = std::mem::take(&mut row.value);
            if row.label.is_empty() {
                row.label = value;
            } else if row.label != value {
                row.label = format!("{}, {value}", row.label);
            }
        }
        if waits(self.session, instance)? {
            self.wait(&mut row, kind);
        }
        let enabled = row.is_enabled;
        if kind == Kind::Text && role == ToldRole::Text && self.is_trusted() && row.link.is_none() {
            let hosted = self.tell_hosted_links(node, row, rows)?;
            let owner = if direct {
                Some(instance)
            } else if hosted {
                self.places.text_action_owner(instance)
                    .filter(|_| !crate::controls::field_capture::protected_ancestor(self.session, instance as usize))
            } else {
                None
            };
            if let Some(owner) = owner {
                let enabled = enabled && !self.truth(owner, key::DISABLED)?;
                for (label, hit) in self.host.hosted_actions(self.session, instance, self.inner(node)) {
                    let Ok(index) = u32::try_from(hit.index) else { continue };
                    if index >= 1 << 31 { continue }
                    rows.push(Told {
                        instance,
                        part: (1 << 31) | index,
                        role: ToldRole::Link,
                        frame: self.part_frame(instance, Some(hit.frame))?,
                        label,
                        is_enabled: enabled,
                        allowed: if enabled { Allowed(Allowed::REVEAL.0 | Allowed::PRESS.0 | Allowed::MENU.0) } else { Allowed::REVEAL },
                        text_action: Some(Box::new(hit)),
                        ..Told::default()
                    });
                }
            }
        } else {
            rows.push(row);
        }
        if !links.is_empty() && let Some(spot) = self.layout.text_spot(self.session, instance, Point::default())? {
            let frames = text.link_frames(spot, &links, self.session);
            let shown = (1..).zip(links.into_iter().zip(frames)).filter_map(|(part, (link, frame))| Some((part, link.text, link.target, frame?)));
            self.tell_links(node, shown, enabled, rows)?;
        }
        Ok(true)
    }

    fn tell_links(&self, node: &AccessNode, links: impl Iterator<Item = (u32, String, String, Frame)>, is_enabled: bool, rows: &mut Vec<Told>) -> Result<()> {
        let allowed = Allowed::for_item(self.session, node.instance, node.focused, true)?.only(&[Allowed::PRESS, Allowed::REVEAL]);
        for (part, label, target, frame) in links {
            rows.push(Told {
                instance: node.instance,
                part,
                role: ToldRole::Link,
                frame: self.part_frame(node.instance, Some(frame))?,
                label,
                link: Some(target),
                is_enabled,
                allowed,
                ..Told::default()
            });
        }
        Ok(())
    }

    fn tell_hosted_links(&self, node: &AccessNode, mut row: Told, rows: &mut Vec<Told>) -> Result<bool> {
        let instance = node.instance;
        let values = self.session.values();
        let spans = items(values, self.value(instance, key::SPANS)?)?;
        let hosted = if let [span] = spans && let Some(Value::String(host)) = super::named(values, *span, "host")? && !values.string(host)?.is_empty() {
            let links = self.host.hosted_links(self.session, instance, self.inner(node));
            if !links.is_empty() {
                if let [(label, target, _)] = links.as_slice()
                    && !acts(self.session, instance, key::ON_TAP)?
                    && let Some(Value::String(text)) = super::named(values, *span, "text")?
                    && super::is_whole_link(values.string(text)?, label)
                {
                    row.role = ToldRole::Link;
                    row.link = Some(target.clone());
                    row.allowed = Allowed::for_item(self.session, instance, node.focused, true)?;
                } else {
                    let is_enabled = row.is_enabled;
                    rows.push(row);
                    let shown = (1..).zip(links).map(|(part, (label, target, frame))| (part, label, target, frame));
                    self.tell_links(node, shown, is_enabled, rows)?;
                    return Ok(true);
                }
            }
            true
        } else {
            false
        };
        rows.push(row);
        Ok(hosted)
    }

    fn wait(&self, row: &mut Told, kind: Kind) {
        row.is_enabled = false;
        row.allowed = Allowed::default();
        row.actions.clear();
        let tells = row.range.is_none() || kind == Kind::StepSlider || row.part == 0 && !row.value.is_empty();
        if row.on.is_none() && tells && self.places.is_interactive(row.instance) {
            let loading = word(self.session, "Loading");
            row.value = if row.value.is_empty() { loading } else { format!("{}, {loading}", row.value) };
        }
    }

    fn tell_segments(&self, node: &AccessNode, rows: &mut Vec<Told>) -> Result<()> {
        let instance = node.instance;
        let split = segments(self.session, self.layout, self.scene, node)?;
        let is_waiting = waits(self.session, instance)?;
        let given = self.session.values().text(self.value(instance, key::LABEL)?)?;
        let blank = Told {
            instance,
            help: self.session.values().text(self.value(instance, key::HELP)?)?,
            is_enabled: !self.truth(instance, key::DISABLED)?,
            ..Told::default()
        };
        if !given.is_empty() {
            let picked = split.items.iter().find(|segment| segment.is_selected);
            let mut group = Told {
                part: split.items.len() as u32,
                role: ToldRole::RadioGroup,
                frame: self.frame(node, Kind::Segments)?,
                label: given,
                value: picked.map_or_else(String::new, |segment| segment.title.clone()),
                allowed: Allowed::REVEAL,
                ..blank.clone()
            };
            if is_waiting {
                self.wait(&mut group, Kind::Segments);
            }
            rows.push(group);
        }
        let focused = split.items.iter().position(|item| item.is_selected).unwrap_or(0);
        for (part, segment) in (0..).zip(split.items) {
            let mut button = Told {
                part,
                role: ToldRole::RadioButton,
                frame: segment.frame.map(|frame| self.segment_frame(instance, frame)).unwrap_or_default(),
                label: segment.title,
                on: Some(segment.is_selected),
                is_focused: node.focused && part as usize == focused,
                allowed: split.allowed,
                ..blank.clone()
            };
            if is_waiting {
                self.wait(&mut button, Kind::Segments);
            }
            rows.push(button);
        }
        Ok(())
    }
}

fn name_by_headings(rows: &mut [Told]) {
    let names = rows.iter().map(|row| {
        let control = !matches!(row.role, ToldRole::Text | ToldRole::Link | ToldRole::Group) && row.part == 0;
        (None, row.label.as_str(), control, row.role == ToldRole::Text)
    });
    for (index, label) in heading_labels(names) {
        rows[index].label = label;
    }
}

pub(crate) fn label_controls(rows: &mut [AccessNode]) {
    let names = rows.iter().map(|row| {
        let control = !matches!(row.role, Role::StaticText | Role::Link | Role::Group);
        (row.parent, row.label.as_str(), control, row.role == Role::StaticText)
    });
    for (index, label) in heading_labels(names) {
        rows[index].label = label;
    }
}

fn heading_labels<'a>(rows: impl Iterator<Item = (Option<u32>, &'a str, bool, bool)> + Clone) -> Vec<(usize, String)> {
    use std::collections::hash_map::Entry;

    if !rows.clone().any(|(_, label, _, text)| text && !label.is_empty()) {
        return Vec::new();
    }
    let mut first = HashMap::new();
    let mut root = None;
    let mut headings = HashMap::new();
    let mut named = Vec::new();
    let mut name = |(index, title, label): (usize, &str, &str)| {
        let title = if title == title.to_uppercase() { loom_strings::capitalized(title) } else { title.into() };
        named.push((index, format!("{title}, {label}")));
    };
    for (index, (parent, label, control, text)) in rows.enumerate() {
        let heading = match parent {
            Some(id) => headings.entry(id).or_default(),
            None => &mut root,
        };
        let title = std::mem::replace(heading, (text && !label.is_empty()).then_some(label));
        if control && !label.is_empty() {
            let candidate = title.map(|title| (index, title, label));
            match first.entry((parent, loom_strings::canonical(label))) {
                Entry::Vacant(slot) => { slot.insert(candidate); }
                Entry::Occupied(mut slot) => {
                    if let Some(previous) = slot.get_mut().take() { name(previous); }
                    if let Some(current) = candidate { name(current); }
                }
            }
        }
    }
    named
}
