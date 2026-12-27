use super::actions::acts;
use super::allowed::{Allowed, control};
use super::{AccessNode, Role, key};
use crate::controls::token_input::{steps, token_keys};
use crate::controls::tokens::{read, title};
use crate::layout::page::PageLayout;
use crate::model::{Frame, Trust};
use crate::session::Session;
use crate::values::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub title: String,
    pub is_selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tokens {
    pub allowed: Allowed,
    pub items: Vec<Token>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TokenFrames {
    pub tokens: Vec<Frame>,
    pub input: Frame,
}

pub(crate) fn answers_press(session: &Session<'_>, instance: u32) -> Result<bool> {
    Ok(session.trust() == Trust::App && acts(session, instance, key::ON_PRESS)?)
}

pub(super) fn has_tokens(session: &Session<'_>, instance: u32) -> Result<bool> {
    Ok(read(session.values(), steps(session, instance)?)?.len() > 0)
}

pub fn tokens(session: &Session<'_>, page: &PageLayout, node: &AccessNode) -> Result<Tokens> {
    if node.role != Role::Tokens {
        return Ok(Tokens::default());
    }
    let values = session.values();
    let chosen = page.chosen_token(node.instance);
    let keys = token_keys(session, node.instance)?;
    let items = read(values, steps(session, node.instance)?)?.zip(keys).map(|(token, key)| {
        Ok(Token {
            title: title(&values.text(token?.title)?),
            is_selected: chosen == Some(key),
        })
    });
    let mut allowed = control(session, node)?.only(&[Allowed::REVEAL]);
    if node.enabled {
        allowed.0 |= Allowed::PRESS.0;
    }
    Ok(Tokens { allowed, items: items.collect::<Result<_>>()? })
}
