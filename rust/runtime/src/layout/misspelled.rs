use super::{page::PageLayout, tree::Kind};
use crate::{
    controls::{
        field::TextEdit,
        field_label::{LINE_LIMIT, PREFIX, SECRET_FIELD, SECRET_TEXT, SECURE, affix},
    },
    identity::InstanceId,
    model::Value,
    session::Session,
    values::Result,
};
use std::ops::Range;

pub struct Misspelled {
    identity: InstanceId,
    pub edit: TextEdit,
    pub prefix: String,
    pub marks: Vec<Range<usize>>,
}

impl PageLayout {
    pub(crate) fn mark_misspelled(
        &mut self,
        session: &Session<'_>,
        identity: InstanceId,
        text: &str,
        marks: &[Range<usize>],
    ) -> Result<bool> {
        let known = self.misspelled.iter().position(|field| field.identity == identity);
        let old = known.map(|index| &self.misspelled[index]);
        if old.map_or(marks.is_empty(), |field| field.marks == marks && field.edit.text() == text) {
            return Ok(false);
        }
        let prefix = if marks.is_empty() { None } else { self.checked_field(session, identity)? };
        if known.is_none() && prefix.is_none() {
            return Ok(false);
        }
        if let Some(index) = known {
            self.misspelled.swap_remove(index);
        }
        if let Some(prefix) = prefix {
            let edit = TextEdit::new(text, 0, true);
            self.misspelled.push(Misspelled { identity, edit, prefix, marks: marks.to_vec() });
        }
        self.redraw();
        Ok(true)
    }

    pub(crate) fn follow_misspelled(&mut self, session: &Session<'_>) -> Result<()> {
        for mut field in std::mem::take(&mut self.misspelled) {
            let Some(prefix) = self.checked_field(session, field.identity)? else { continue };
            let instance = self.live(field.identity).map(|element| self.instance_of(element));
            let shown = match instance.and_then(|instance| self.active_field(instance)) {
                Some(active) => active.edit.text() == field.edit.text(),
                None => match instance {
                    Some(instance) => self.content(session, instance)?.0 == field.edit.text(),
                    None => false,
                },
            };
            if shown {
                field.prefix = prefix;
                self.misspelled.push(field);
            }
        }
        Ok(())
    }

    pub fn misspelled(&self, element: u32) -> Option<&Misspelled> {
        self.misspelled.iter().find(|field| self.live(field.identity) == Some(element))
    }

    fn checked_field(&self, session: &Session<'_>, identity: InstanceId) -> Result<Option<String>> {
        let Some(element) = self.live(identity).filter(|&element| self.layout.tree.n(element).kind == Kind::TextField) else {
            return Ok(None);
        };
        let node = &session.instances()[self.instance_of(element) as usize];
        let props = node.properties.slice(session.properties()).ok_or(crate::values::Error::InvalidReference)?;
        let values = session.values();
        let has = |key, holds: &dyn Fn(Value) -> bool| props.iter().rev().find(|p| p.key == key && p.action.is_none()).is_some_and(|p| holds(p.value));
        let truth = |value| values.truth(value).unwrap_or(true);
        if has(SECURE, &truth) || has(SECRET_FIELD, &truth) || has(SECRET_TEXT, &truth) || !has(LINE_LIMIT, &|value| values.integer(value).unwrap_or(1) > 1) {
            return Ok(None);
        }
        let prefix = props.iter().rev().find_map(|p| match p.value {
            Value::String(id) if p.key == PREFIX && p.action.is_none() => values.string(id).ok(),
            _ => None,
        });
        Ok(Some(affix(prefix.unwrap_or(""), true).into_owned()))
    }
}
