use super::key;
use crate::model::Value;
use crate::session::{EvaluatedProperty, Event, Input, Session};
use crate::values::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct NamedAction {
    pub index: u32,
    pub name: String,
}

fn properties<'a>(session: &'a Session<'_>, instance: u32) -> Result<&'a [EvaluatedProperty]> {
    let found = session.instances().get(instance as usize);
    found
        .and_then(|i| i.properties.slice(session.properties()))
        .ok_or(Error::InvalidReference)
}

fn last(properties: &[EvaluatedProperty], key: u16) -> Option<&EvaluatedProperty> {
    properties.iter().rev().find(|p| p.key == key)
}

fn waits(session: &Session<'_>, instance: u32) -> Result<bool> {
    let mut at = Some(instance);
    while let Some(instance) = at {
        if let Some(busy) = last(properties(session, instance)?, key::BUSY)
            && session.values().truth(busy.value)?
        {
            return Ok(true);
        }
        at = session.instances()[instance as usize].parent;
    }
    Ok(false)
}

pub fn named_actions(session: &Session<'_>, instance: u32) -> Result<Vec<NamedAction>> {
    let (values, properties) = (session.values(), properties(session, instance)?);
    let handler = last(properties, key::ON_ACTION).and_then(|p| p.action);
    let (Some(_), Some(names)) = (handler, last(properties, key::ACTION)) else {
        return Ok(Vec::new());
    };
    let disabled = last(properties, key::DISABLED).map_or(Ok(false), |p| values.truth(p.value))?;
    if disabled || waits(session, instance)? {
        return Ok(Vec::new());
    }
    let names = match &names.value {
        Value::List(range) => values.list(*range)?,
        name => std::slice::from_ref(name),
    };
    let mut offered = Vec::new();
    for (index, &name) in (0..).zip(names) {
        let name = values.text(name)?;
        if !name.is_empty() {
            offered.push(NamedAction { index, name });
        }
    }
    Ok(offered)
}

pub(crate) fn perform(session: &mut Session<'_>, instance: u32, index: u32) -> Result<bool> {
    if !named_actions(session, instance)?
        .iter()
        .any(|action| action.index == index)
    {
        return Ok(false);
    }
    session.step(&[Event::ActivateWith {
        instance,
        property: key::ON_ACTION,
        arguments: &[Input::Int(index.into())],
    }])?;
    Ok(true)
}
