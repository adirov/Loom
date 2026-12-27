use super::actions::{acts, holds, last, properties, waits};
use super::{AccessNode, key};
use crate::layout::tree::Kind;
use crate::model::Trust;
use crate::session::Session;
use crate::values::Result;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed(pub u32);

impl Allowed {
    pub const PRESS: Self = Self(1 << 5);
    pub const MENU: Self = Self(1 << 6);
    pub const ADJUST: Self = Self(1 << 7);
    pub const FOCUS: Self = Self(1 << 9);
    pub const EDIT: Self = Self(1 << 11);
    pub const REVEAL: Self = Self(1 << 12);

    pub fn has(self, action: Self) -> bool {
        self.0 & action.0 == action.0
    }

    pub(super) fn only(self, actions: &[Self]) -> Self {
        Self(self.0 & actions.iter().fold(0, |all, action| all | action.0))
    }

    fn with(self, action: Self, offered: bool) -> Self {
        if offered { Self(self.0 | action.0) } else { self }
    }
}

fn opens_menu(session: &Session<'_>, instance: u32) -> Result<bool> {
    Ok(acts(session, instance, key::ON_MENU)? && !holds(session, instance, key::DISABLED)?)
}

fn stands_in_menu(session: &Session<'_>, instance: u32) -> Result<bool> {
    let mut at = Some(instance);
    while let Some(instance) = at {
        if opens_menu(session, instance)? {
            return Ok(true);
        }
        at = session.instances()[instance as usize].parent;
    }
    Ok(false)
}

fn takes_press(session: &Session<'_>, instance: u32, kind: Kind, disabled: bool) -> Result<bool> {
    let acts = |key| acts(session, instance, key);
    let bound = last(properties(session, instance)?, key::BINDING).is_some();
    if matches!(kind, Kind::ColorPicker | Kind::TimePicker) {
        return Ok(true);
    }
    if disabled && !acts(key::ON_TAP)? {
        return Ok(false);
    }
    Ok(match kind {
        Kind::Toggle => bound || acts(key::ON_TAP)? || acts(key::ON_CHANGE)?,
        Kind::Slider => bound || acts(key::ON_CHANGE)?,
        Kind::StepSlider => !disabled && (bound || acts(key::ON_CHANGE)?),
        Kind::PieChart => true,
        Kind::Segments | Kind::Button => !disabled,
        Kind::Chart | Kind::ChartPreview | Kind::ChartLegend => !disabled && acts(key::ON_TAP)?,
        _ => acts(key::ON_TAP)? || acts(key::ON_LONG_PRESS)?,
    })
}

pub fn allowed(session: &Session<'_>, node: &AccessNode) -> Result<Allowed> {
    let found = control(session, node)?;
    let kind = Kind::from_code(session.instances()[node.instance as usize].kind);
    let is_split = kind == Some(Kind::Segments) || matches!(node.role, super::Role::CodeField | super::Role::TimePicker | super::Role::Tokens);
    Ok(if is_split { found.only(&[Allowed::REVEAL]) } else { found })
}

pub(super) fn control(session: &Session<'_>, node: &AccessNode) -> Result<Allowed> {
    if node.role == super::Role::ScrollBar && !waits(session, node.instance)? {
        return Ok(Allowed(Allowed::REVEAL.0 | Allowed::ADJUST.0 | Allowed::EDIT.0));
    }
    Allowed::for_item(session, node.instance, node.focused, node.link.is_some())
}

impl Allowed {
    pub fn for_item(session: &Session<'_>, instance: u32, focused: bool, linked: bool) -> Result<Self> {
        if waits(session, instance)? {
            return Ok(Allowed::default());
        }
        let disabled = holds(session, instance, key::DISABLED)?;
        let kind = Kind::from_code(session.instances()[instance as usize].kind).unwrap_or(Kind::Group);
        let found = Allowed::REVEAL;
        if matches!(kind, Kind::TextField | Kind::SearchField | Kind::TokenField | Kind::CodeField | Kind::KeyEntry) {
            if disabled {
                return Ok(found);
            }
            let field = last(properties(session, instance)?, key::SECRET_FIELD);
            let named = field.map_or(Ok(String::new()), |p| session.values().text(p.value))?;
            let secret = holds(session, instance, key::SECURE)? || !named.is_empty();
            return Ok(found
                .with(Allowed::MENU, opens_menu(session, instance)?)
                .with(Allowed::PRESS, kind == Kind::SearchField && !focused)
                .with(Allowed::FOCUS, true)
                .with(Allowed::EDIT, !secret));
        }
        let interactive = takes_press(session, instance, kind, disabled)?;
        let pressed = session.trust() == Trust::App && acts(session, instance, key::ON_PRESS)?;
        let press = if pressed || linked { !disabled } else { interactive };
        let steps = interactive && !disabled && matches!(kind, Kind::Slider | Kind::StepSlider);
        let adjusts = !disabled && acts(session, instance, key::ON_ADJUST)?;
        Ok(found
            .with(Allowed::MENU, !disabled && stands_in_menu(session, instance)?)
            .with(Allowed::PRESS, press)
            .with(Allowed::ADJUST, steps || adjusts)
            .with(Allowed::EDIT, steps))
    }
}
