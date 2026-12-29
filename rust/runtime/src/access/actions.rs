use super::key;
use crate::controls::scroll::{PageDirection, ScrollPosition};
use crate::controls::{reorder, reveal};
use crate::layout::page::PageLayout;
use crate::layout::request::{Aim, ScrollRequest};
use crate::layout::tree::NIL;
use crate::model::Value;
use crate::page::AccessAction;
use crate::session::{EvaluatedProperty, Event, Input, Session};
use crate::values::{Error, Result};
use std::ops::RangeInclusive;

#[derive(Clone, Debug, PartialEq)]
pub struct OfferedAction {
    pub action: AccessAction,
    pub name: String,
}

struct Swipe {
    row: u32,
    options: Vec<(u32, reveal::Item)>,
}

pub(crate) struct Move {
    pub list: u32,
    pub row: u32,
    pub from: u32,
    pub range: RangeInclusive<usize>,
}

pub(super) fn properties<'a>(session: &'a Session<'_>, instance: u32) -> Result<&'a [EvaluatedProperty]> {
    let found = session.instances().get(instance as usize);
    found
        .and_then(|i| i.properties.slice(session.properties()))
        .ok_or(Error::InvalidReference)
}

pub(super) fn last(properties: &[EvaluatedProperty], key: u16) -> Option<&EvaluatedProperty> {
    properties.iter().rev().find(|p| p.key == key)
}

pub(crate) fn holds(session: &Session<'_>, instance: u32, key: u16) -> Result<bool> {
    last(properties(session, instance)?, key).map_or(Ok(false), |p| session.values().truth(p.value))
}

pub(super) fn acts(session: &Session<'_>, instance: u32, key: u16) -> Result<bool> {
    Ok(last(properties(session, instance)?, key).is_some_and(|p| p.action.is_some()))
}

pub(crate) fn waits(session: &Session<'_>, instance: u32) -> Result<bool> {
    let mut at = Some(instance);
    while let Some(instance) = at {
        if holds(session, instance, key::BUSY)? {
            return Ok(true);
        }
        at = session.instances()[instance as usize].parent;
    }
    Ok(false)
}

fn named(session: &Session<'_>, instance: u32) -> Result<Vec<OfferedAction>> {
    let (values, properties) = (session.values(), properties(session, instance)?);
    let Some(names) = last(properties, key::ACTION) else { return Ok(Vec::new()) };
    if !acts(session, instance, key::ON_ACTION)? || holds(session, instance, key::DISABLED)? {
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
            offered.push(OfferedAction { action: AccessAction::Named(index), name });
        }
    }
    Ok(offered)
}

fn swipe(session: &Session<'_>, instance: u32, named: &[OfferedAction]) -> Result<Option<Swipe>> {
    let mut row = instance;
    while !acts(session, row, key::ON_REVEAL)? {
        let Some(parent) = session.instances()[row as usize].parent else { return Ok(None) };
        row = parent;
    }
    let values = session.values();
    let Some(offer) = reveal::Offer::read(values, properties(session, row)?)?.filter(|o| !o.drag) else {
        return Ok(None);
    };
    let mut options = Vec::new();
    let mut place = 0;
    for entries in [offer.leading, offer.trailing].into_iter().filter_map(|side| side.entries) {
        for &entry in values.list(entries)? {
            if let Some(item) = reveal::Item::read(values, entry)?
                && !item.title.is_empty()
                && !named.iter().any(|action| action.name == item.title)
            {
                options.push((place, item));
            }
            place += 1;
        }
    }
    Ok(Some(Swipe { row, options }))
}

pub(crate) fn is_movable(session: &Session<'_>, layout: &PageLayout, e: u32) -> Result<bool> {
    if holds(session, layout.instance_of(e), key::MOVE_DISABLED)? {
        return Ok(false);
    }
    for &child in layout.layout.children(e) {
        let held = if reorder::descends(layout.layout.n(child).kind) {
            !is_movable(session, layout, child)?
        } else {
            holds(session, layout.instance_of(child), key::MOVE_DISABLED)?
        };
        if held {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn list_and_row(session: &Session<'_>, instance: u32) -> Result<Option<(u32, u32)>> {
    let instances = session.instances();
    let mut row = instance;
    while let Some(parent) = instances[row as usize].parent {
        if reorder::row_group(instances[row as usize].kind, instances[parent as usize].kind)
            && acts(session, parent, key::ON_MOVE)?
        {
            return Ok(Some((parent, row)));
        }
        row = parent;
    }
    Ok(None)
}

pub(crate) fn moving(session: &Session<'_>, layout: &PageLayout, instance: u32, reach: usize) -> Result<Option<Move>> {
    let instances = session.instances();
    let Some((list, row)) = list_and_row(session, instance)? else { return Ok(None) };
    let (Some(from), Some(e)) = (instances[row as usize].row_index, layout.element(list as usize)) else {
        return Ok(None);
    };
    let tree = &layout.layout.tree;
    let lazy = tree.is_lazy(e).then(|| tree.rows(e));
    let rows = lazy.map_or(tree.children(e), |rows| &rows.elements);
    let at = from as usize;
    let headers = lazy.map(|rows| rows.headers.as_slice());
    let range = reorder::movable_range(at, rows.len(), reach, headers, |index| {
        let row = rows.get(index).copied().filter(|&row| row != NIL)?;
        Some(is_movable(session, layout, row).unwrap_or(false))
    });
    Ok(range.map(|range| Move { list, row, from, range }))
}

pub fn offered_actions(
    session: &Session<'_>,
    layout: &PageLayout,
    instance: u32,
) -> Result<Vec<OfferedAction>> {
    Ok(identified_actions(session, layout, instance)?.into_iter().map(|(action, _)| action).collect())
}

pub(super) fn identified_actions(
    session: &Session<'_>,
    layout: &PageLayout,
    instance: u32,
) -> Result<Vec<(OfferedAction, Option<String>)>> {
    let mut offered = Vec::new();
    visit_actions(session, layout, instance, |action, swipe| offered.push((action, swipe.map(|(_, id)| id))))?;
    let at = offered.iter().take_while(|(offered, _)| !matches!(offered.action, AccessAction::Named(_))).count();
    let steps = layout.spoken_chart_commands(session, instance)?.into_iter().zip(0..);
    offered.splice(at..at, steps.map(|(name, index)| (OfferedAction { action: AccessAction::Chart(index), name }, None)));
    Ok(offered)
}

pub fn visit_actions(
    session: &Session<'_>,
    layout: &PageLayout,
    instance: u32,
    mut visit: impl FnMut(OfferedAction, Option<(u32, String)>),
) -> Result<()> {
    if waits(session, instance)? {
        return Ok(());
    }
    if let Some(Move { list, from, range, .. }) = moving(session, layout, instance, 1)? {
        let host = layout.element(list as usize).and_then(|e| layout.layout.tree.host_kind(e));
        let horizontal = host.is_some_and(reorder::horizontal);
        let moves = reorder::actions(from as usize, range, horizontal, |key| session.translation(key));
        for (name, by) in moves {
            visit(OfferedAction {
                action: if by < 0 { AccessAction::MoveBack } else { AccessAction::MoveForward },
                name: name.to_owned(),
            }, None);
        }
    }
    let named = named(session, instance)?;
    if let Some(swipe) = swipe(session, instance, &named)? {
        for (place, item) in swipe.options {
            visit(OfferedAction { action: AccessAction::Swipe(place), name: item.title }, Some((swipe.row, item.id)));
        }
    }
    for action in named {
        visit(action, None);
    }
    Ok(())
}

pub(crate) fn turn(
    session: &Session<'_>,
    layout: &mut PageLayout,
    e: u32,
    position: ScrollPosition,
    action: AccessAction,
) -> bool {
    let target = match action {
        AccessAction::Increment | AccessAction::Decrement => {
            let direction = match (position.horizontal, action == AccessAction::Increment) {
                (true, true) => PageDirection::Right,
                (true, false) => PageDirection::Left,
                (false, true) => PageDirection::Down,
                (false, false) => PageDirection::Up,
            };
            position.turning(direction, layout.scroll_goal(e))
        }
        AccessAction::ScrollTo(percent) if percent.is_finite() => Some(position.at_percent(percent)),
        _ => None,
    };
    let Some(offset) = target else { return false };
    let request = ScrollRequest {
        id: layout.id(session, e),
        aim: Aim::Offset(position.clamp(offset)),
        animated: true,
    };
    layout.glide(e, request);
    true
}

pub(crate) fn perform(
    session: &mut Session<'_>,
    layout: &mut PageLayout,
    instance: u32,
    action: AccessAction,
) -> Result<bool> {
    if !offered_actions(session, layout, instance)?.iter().any(|offered| offered.action == action) {
        return Ok(false);
    }
    let (instance, property, argument) = match action {
        AccessAction::Named(index) => (instance, key::ON_ACTION, Input::Int(index.into())),
        AccessAction::Swipe(place) => {
            let swipe = swipe(session, instance, &[])?.ok_or(Error::InvalidReference)?;
            let option = swipe.options.into_iter().find(|&(at, _)| at == place);
            let id = option.ok_or(Error::InvalidReference)?.1.id;
            session.step(&[Event::ActivateWith {
                instance: swipe.row,
                property: key::ON_REVEAL,
                arguments: &[Input::Text(&id)],
            }])?;
            return Ok(true);
        }
        AccessAction::MoveBack => return shift(session, layout, instance, -1),
        AccessAction::MoveForward => return shift(session, layout, instance, 1),
        AccessAction::Press | AccessAction::Menu(_) | AccessAction::SetSlider(_) | AccessAction::Increment | AccessAction::Decrement | AccessAction::ScrollTo(_) | AccessAction::Link(_)
        | AccessAction::Segment(_) | AccessAction::StepField(..) | AccessAction::SetField(..) | AccessAction::Token(_) | AccessAction::Reveal(_) | AccessAction::Chart(_) => {
            return Ok(false);
        }
    };
    session.step(&[Event::ActivateWith { instance, property, arguments: &[argument] }])?;
    Ok(true)
}

fn shift(session: &mut Session<'_>, layout: &mut PageLayout, instance: u32, by: isize) -> Result<bool> {
    let row = session.instances()[instance as usize].identity;
    let Some(asked) = moving(session, layout, instance, 1)? else { return Ok(false) };
    let Some(to) = reorder::offset(asked.from as usize, by, &asked.range) else { return Ok(false) };
    let list = session.instances()[asked.list as usize].identity;
    layout.build_row_at(session, list, to as u32)?;
    let instance = layout.live(row).map(|e| layout.instance_of(e)).ok_or(Error::InvalidReference)?;
    if let Some(Move { list, from, range, .. }) = moving(session, layout, instance, 1)?
        && let Some(to) = reorder::offset(from as usize, by, &range)
    {
        session.step(&[Event::Move { instance: list, from, to: to as u32 }])?;
    }
    Ok(true)
}
