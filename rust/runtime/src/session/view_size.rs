use super::{Event, Input, Session};
use crate::layout::box_model::Size;
use crate::model::{SlotId, Value};
use crate::values::{Error, Result};

impl Session<'_> {
    pub(crate) fn state_named(&self, name: &str) -> Option<Value> {
        let document = &self.document;
        let index = document.slots.iter().position(|slot| document.constants.string(slot.name) == Some(name))?;
        self.state().get(index).copied()
    }

    pub(crate) fn keep_view_size(&mut self, size: Size) {
        self.published_size.get_or_insert(size);
    }

    pub(super) fn publish_view_size(&mut self, size: Size) -> Result<()> {
        if self.published_size == Some(size) {
            return Ok(());
        }
        if let Some(Value::Record(meta)) = self.document.meta {
            let mut slots = [None; 2];
            let values = self.values();
            let (keys, fields) = values.record(meta)?;
            for (&key, &field) in keys.iter().zip(fields) {
                let axis = match values.string(key)? {
                    "widthState" => 0,
                    "heightState" => 1,
                    _ => continue,
                };
                if let Value::String(name) = field {
                    let name = values.string(name)?;
                    slots[axis] = self.document.slots.iter().position(|s| self.document.constants.string(s.name) == Some(name));
                }
            }
            for (slot, length) in slots.into_iter().zip([size.width, size.height]) {
                let Some(index) = slot else { continue };
                if !length.is_finite() || length < 0. || length >= i64::MAX as f64 {
                    return Err(Error::InvalidReference);
                }
                let value = length as i64;
                if self.state().get(index) != Some(&Value::Int(value)) {
                    self.step_measured(&[Event::Set(SlotId(index as u32), Input::Int(value))])?;
                }
            }
        }
        self.published_size = Some(size);
        Ok(())
    }
}
