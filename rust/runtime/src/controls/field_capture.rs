use crate::layout::tree::Kind;
use crate::model::Value;
use crate::session::{EvaluatedProperty, Session};
use crate::values::{Result, Values};

pub fn empty_host_slot(kind: u8, property: &EvaluatedProperty) -> bool {
    property.action.is_none()
        && matches!(property.value, Value::String(_))
        && matches!(
            (Kind::from_code(kind), property.key),
            (Some(Kind::TextField | Kind::CodeField), 241) | (Some(Kind::Text), 244)
        )
}

pub fn protected_ancestor(session: &Session<'_>, instance: usize) -> bool {
    let mut next = Some(instance);
    let values = session.values();
    while let Some(i) = next {
        let Some(item) = session.instances().get(i) else { return true };
        let Some(props) = item.properties.slice(session.properties()) else { return true };
        for key in [164, 241, 244] {
            if let Some(prop) = props.iter().rev().find(|p| p.key == key && p.action.is_none()) {
                let protected = match (key, prop.value) {
                    (164, value) => values.truth(value).unwrap_or(true),
                    (_, Value::Null) => false,
                    (_, Value::String(id)) => !values.string(id).is_ok_and(str::is_empty),
                    _ => true,
                };
                if protected { return true }
            }
        }
        next = item.parent.map(|at| at as usize);
    }
    false
}

pub fn uses_host_text(kind: u8, props: &[EvaluatedProperty], values: Values<'_>) -> Result<bool> {
    let key = if Kind::from_code(kind) == Some(Kind::CodeField) {
        241
    } else {
        244
    };
    props
        .iter()
        .rev()
        .find(|p| p.key == key && p.action.is_none())
        .map_or(Ok(false), |p| values.truth(p.value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StringId;

    fn property(key: u16, value: Value) -> EvaluatedProperty {
        EvaluatedProperty {
            key,
            value,
            action: None,
            binding: None,
        }
    }

    #[test]
    fn only_named_input_and_display_slots_can_use_an_empty_host() {
        for (kind, key) in [
            (Kind::TextField, 241),
            (Kind::CodeField, 241),
            (Kind::Text, 244),
        ] {
            assert!(empty_host_slot(
                kind as u8,
                &property(key, Value::String(StringId(1)))
            ));
            assert!(!empty_host_slot(
                Kind::Media as u8,
                &property(key, Value::String(StringId(1)))
            ));
            assert!(!empty_host_slot(kind as u8, &property(key, Value::Int(1))));
            assert!(!empty_host_slot(
                kind as u8,
                &property(164, Value::Bool(true))
            ));
            assert!(!empty_host_slot(
                kind as u8,
                &property(164, Value::String(StringId(1)))
            ));
        }
    }
}
