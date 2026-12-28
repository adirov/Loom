use super::page::{BINDING, ID};
use crate::{controls::field_label::SECRET_FIELD, identity::InstanceId, session::EvaluatedProperty, values::Values};

const ON_CHANGE: u16 = 36;

#[derive(PartialEq)]
pub struct Draft {
    pub field: DraftField,
    pub text: String,
}

#[derive(PartialEq)]
pub enum DraftField {
    Named(String),
    Nameless(InstanceId),
}

impl DraftField {
    pub fn of(values: Values<'_>, identity: InstanceId, props: &[EvaluatedProperty]) -> Self {
        let is_kept_elsewhere = props.iter().any(|p| match p.key {
            BINDING => p.binding.is_some(),
            ON_CHANGE => p.action.is_some(),
            key => key == SECRET_FIELD,
        });
        let id = props.iter().rev().find(|p| p.key == ID && !is_kept_elsewhere);
        match id.and_then(|p| values.text(p.value).ok()) {
            Some(name) if !name.is_empty() => Self::Named(name),
            _ => Self::Nameless(identity),
        }
    }
}
