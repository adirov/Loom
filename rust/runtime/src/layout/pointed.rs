use super::page::PageLayout;
use super::style::flag;
use super::tree::{Kind, NIL};
use crate::builtins::color::Color;
use crate::display::Paint;
use crate::identity::InstanceId;
use crate::model::Value;
use crate::session::{EvaluatedProperty, Instance, Session};
use crate::values::{Error, Result};

const TAP: u16 = 35;
const ROLE: u16 = 69;
const DISABLED: u16 = 58;
const PRESS_COLOR: u16 = 59;
const PATH: u16 = 80;
const HOVER_COLOR: u16 = 115;
const HOVER_IMAGE: u16 = 177;
const PRESS_IMAGE: u16 = 178;
const HOVER_TINT: u16 = 179;
const PRESS_TINT: u16 = 180;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointed {
    pub pressed: Option<InstanceId>,
    pub colored: Option<InstanceId>,
    pub content: Option<InstanceId>,
}

impl Pointed {
    fn all(&self) -> [Option<InstanceId>; 3] {
        [self.pressed, self.colored, self.content]
    }
}

fn value(props: &[EvaluatedProperty], key: u16) -> Value {
    props.iter().rev().find(|p| p.key == key && p.action.is_none()).map_or(Value::Null, |p| p.value)
}

fn properties<'a>(session: &'a Session<'_>, instance: &Instance) -> Result<&'a [EvaluatedProperty]> {
    instance.properties.slice(session.properties()).ok_or(Error::InvalidReference)
}

fn takes_state(session: &Session<'_>, instance: &Instance) -> Result<bool> {
    Ok(instance.kind == Kind::Button as u8
        || properties(session, instance)?.iter().any(|p| p.key == TAP && p.action.is_some()))
}

fn state_target<'a>(session: &'a Session<'_>, instance: &'a Instance) -> Result<Option<&'a Instance>> {
    let mut at = instance;
    loop {
        if takes_state(session, at)? {
            return Ok(Some(at));
        }
        let Some(parent) = at.parent else { return Ok(None) };
        at = session.instances().get(parent as usize).ok_or(Error::InvalidReference)?;
    }
}

impl crate::page::ButtonFeedback {
    pub(crate) fn applies(self, session: &Session<'_>, kind: Kind, props: &[EvaluatedProperty]) -> Result<bool> {
        Ok(self.enabled && (kind == Kind::Button
            || (matches!(value(props, ROLE), Value::String(id) if session.values().string(id)? == "button")
                && props.iter().any(|p| p.key == TAP && p.action.is_some()))))
    }
}

impl PageLayout {
    pub fn highlighted(&self) -> Option<u32> {
        self.mounted_instance(self.pointed.colored?)
    }


    pub fn state_image(&self, element: u32) -> Option<u16> {
        self.state_images.get(&element).copied()
    }

    pub(super) fn wear_state(
        &mut self,
        session: &Session<'_>,
        instance: &Instance,
        e: u32,
        kind: Kind,
        props: &[EvaluatedProperty],
        paint: &mut Paint,
    ) -> Result<()> {
        self.state_images.remove(&e);
        let pointed = self.pointed;
        let values = session.values();
        let id = Some(instance.identity);
        if (pointed.pressed == id || pointed.colored == id) && values.text(value(props, PATH))?.is_empty() {
            let mut ink = None;
            let press = Color::named(values, value(props, PRESS_COLOR))?;
            if pointed.pressed == id
                && let Some(name) = press
            {
                let theme = &mut self.theme;
                ink = Some(theme.ink(name, false).shown().unwrap_or_else(|| theme.ink("highlight", false)));
            }
            if ink.is_none()
                && pointed.colored == id
                && !values.truth(value(props, DISABLED))?
            {
                if let Some(name) = Color::named(values, value(props, HOVER_COLOR))? {
                    ink = self.theme.ink(name, false).shown();
                } else if self.button_feedback.hover && press.is_none()
                    && self.button_feedback.applies(session, kind, props)?
                {
                    ink = self.theme.ink("highlight", false).shown();
                }
            }
            if let Some(ink) = ink {
                (paint.background, paint.has_state) = (ink, true);
            }
        }
        let Some((image, tint)) = self.pointed_content(session, instance, kind, props)? else { return Ok(()) };
        if !values.text(value(props, image))?.is_empty() {
            if kind == Kind::Image {
                self.state_images.insert(e, image);
            }
            return Ok(());
        }
        if let Value::String(name) = value(props, tint)
            && let Some(ink) = self.theme.ink(values.string(name)?, false).shown()
        {
            if kind == Kind::Image {
                paint.tint = ink;
            } else if !self.layout.tree.style(e).has(flag::COUNTER) {
                paint.foreground = ink;
            }
        }
        Ok(())
    }

    fn pointed_content(&self, session: &Session<'_>, instance: &Instance, kind: Kind, props: &[EvaluatedProperty]) -> Result<Option<(u16, u16)>> {
        let pointed = self.pointed;
        let values = session.values();
        if !matches!(kind, Kind::Text | Kind::Image) || !props.iter().any(|p| (HOVER_IMAGE..=PRESS_TINT).contains(&p.key)) {
            return Ok(None);
        }
        let Some(target) = state_target(session, instance)? else { return Ok(None) };
        let (image, tint) = match Some(target.identity) {
            id if id == pointed.pressed => (PRESS_IMAGE, PRESS_TINT),
            id if id == pointed.content => (HOVER_IMAGE, HOVER_TINT),
            _ => return Ok(None),
        };
        if values.truth(value(properties(session, target)?, DISABLED))? {
            return Ok(None);
        }
        Ok(Some((image, tint)))
    }

    pub fn content_override(&self, session: &Session<'_>, instance: &Instance) -> Option<(u16, Value)> {
        if self.pointed.pressed.is_none() && self.pointed.content.is_none() {
            return None;
        }
        let props = properties(session, instance).ok()?;
        let kind = Kind::from_code(instance.kind)?;
        let (image, tint) = self.pointed_content(session, instance, kind, props).ok()??;
        if !session.values().text(value(props, image)).ok()?.is_empty() {
            return (kind == Kind::Image).then(|| (29, value(props, image)));
        }
        let color = value(props, tint);
        Color::named(session.values(), color).ok()?.map(|_| (if kind == Kind::Image { 50 } else { 18 }, color))
    }

    pub(crate) fn point(&mut self, session: &Session<'_>, pointed: Pointed) -> Result<()> {
        if pointed == self.pointed {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.pointed, pointed);
        self.ensure_by_identity();
        let mut stack = Vec::new();
        for id in old.all().into_iter().chain(pointed.all()).flatten() {
            stack.extend(self.by_identity.get(&id).map(|&e| (e, true)));
        }
        let mut worn = Vec::new();
        while let Some((e, is_target)) = stack.pop() {
            let index = self.bound[e as usize].instance;
            let instance = session.instances().get(index as usize).ok_or(Error::InvalidReference)?;
            if !is_target && takes_state(session, instance)? {
                continue;
            }
            if (is_target && self.button_feedback.hover || properties(session, instance)?.iter().any(|p| {
                matches!(p.key, PRESS_COLOR | HOVER_COLOR | HOVER_IMAGE..=PRESS_TINT)
            })) && !worn.contains(&index)
            {
                worn.push(index);
            }
            stack.extend(self.layout.tree.children(e).iter().filter(|&&child| child != NIL).map(|&child| (child, false)));
        }
        if !worn.is_empty() {
            self.is_pointed = true;
            for index in worn {
                self.refresh(session, index as usize)?;
            }
            self.redraw();
        }
        self.is_pointed = pointed != Pointed::default();
        if !self.is_pointed {
            self.state_images.clear();
        }
        Ok(())
    }
}
