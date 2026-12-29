use super::allowed::{Allowed, control};
use super::{AccessNode, Role, actions, key};
use crate::controls::pickers::{TimeLayout, TimePicker, TimeValue};
use crate::controls::Point;
use crate::layout::page::{PageLayout, TextHost};
use crate::model::{Frame, Value};
use crate::page::AccessAction;
use crate::session::{Event, Session};
use crate::values::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct TimeField {
    pub label: String,
    pub value: i64,
    pub limit: i64,
    pub is_focused: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeFields {
    pub allowed: Allowed,
    pub items: Vec<TimeField>,
}

pub(crate) fn word(session: &Session<'_>, word: &str) -> String {
    let key = format!("VoiceOver.Common.{word}");
    session.translation(&key).filter(|&name| name != key).unwrap_or(word).to_owned()
}

pub(crate) fn time(session: &Session<'_>, instance: u32) -> Result<TimeValue> {
    let markers = actions::last(actions::properties(session, instance)?, key::MARKERS);
    TimeValue::read(session.values(), markers.map_or(Value::Null, |p| p.value))
}

pub fn time_fields(session: &Session<'_>, page: &PageLayout, node: &AccessNode) -> Result<TimeFields> {
    if node.role != Role::TimePicker {
        return Ok(TimeFields::default());
    }
    let focused = page.time_field(node.instance);
    let fields = time(session, node.instance)?.fields().zip(["Hours", "Minutes", "Seconds"]);
    let items = fields.enumerate().map(|(index, (value, name))| TimeField {
        label: word(session, name),
        value,
        limit: TimeValue::limit(index),
        is_focused: focused == Some(index),
    });
    let mut allowed = control(session, node)?.only(&[Allowed::REVEAL]);
    if node.enabled {
        allowed.0 |= Allowed::FOCUS.0 | Allowed::ADJUST.0 | Allowed::EDIT.0;
    }
    Ok(TimeFields { allowed, items: items.collect() })
}

pub(crate) fn time_frames(
    session: &Session<'_>,
    page: &PageLayout,
    node: &AccessNode,
    host: &mut impl TextHost,
) -> Result<Vec<Frame>> {
    if node.role != Role::TimePicker {
        return Ok(Vec::new());
    }
    Ok(time_layout(session, page, node.instance, host)?.map_or(Vec::new(), |layout| layout.fields))
}

pub(crate) fn time_layout(
    session: &Session<'_>,
    page: &PageLayout,
    instance: u32,
    host: &mut impl TextHost,
) -> Result<Option<TimeLayout>> {
    let Some(element) = page.element(instance as usize) else { return Ok(None) };
    let frame = page.layout.tree.n(element).frame;
    let size = Point { x: frame.width, y: frame.height };
    let line = |text: &str| host.line_size(text, TimeLayout::FONT_SIZE, TimeLayout::FONT_WEIGHT, None).ok_or(());
    Ok(TimeLayout::measured(time(session, instance)?, size, line).ok())
}

pub(crate) fn change_time(session: &mut Session<'_>, instance: u32, action: AccessAction) -> Result<bool> {
    if !actions::acts(session, instance, key::ON_CHANGE)? {
        return Ok(false);
    }
    let mut picker = TimePicker::default();
    picker.show(time(session, instance)?);
    let next = match action {
        AccessAction::StepField(field, up) => picker.step(field as usize, up, false, true),
        AccessAction::SetField(field, value) => picker.set_field(field as usize, value, false, true),
        _ => None,
    };
    let Some(next) = next else { return Ok(false) };
    next.with_record(|time| {
        session.step(&[Event::ActivateWith { instance, property: key::ON_CHANGE, arguments: &[time] }]).map(|_| true)
    })
}
