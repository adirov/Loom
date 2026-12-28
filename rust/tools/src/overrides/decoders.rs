//! Port of `Sources/LoomUI/Portable/OverrideStorageDecoders.swift`: records and histories read back
//! from their files, checked the way the Swift decoders check them.

use super::{
    history::{self, COMPONENTS_ID, History, MAX_VERSIONS, Version},
    record::{self, Base, MAX_BYTES, OverrideRecord, State, number_date, number_int, read_object},
    signing::OverrideError,
};
use crate::Value;
use loom_wire_bytes::decode_base64;

/// `LoomRuntimeLimits.sourceBytes`: the biggest screen source.
pub const SOURCE_BYTES: usize = 1 << 20;

/// `LoomScreenID.isValid`: the name a screen may have.
pub fn is_valid_screen_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && !id.contains("..")
        && !id.starts_with('.')
        && id != "components"
        && !id.ends_with(".default")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn is_valid_id(id: &str) -> bool {
    id == COMPONENTS_ID || is_valid_screen_id(id)
}

pub fn file_name(id: &str) -> String {
    format!("{id}.loom.{}", history::FILE_EXTENSION)
}

fn text(object: &crate::Record, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_owned)
}

impl OverrideRecord {
    pub fn from_data(data: &[u8]) -> Result<OverrideRecord, OverrideError> {
        Self::decode(data, is_valid_screen_id)
    }

    /// Reads a record file; `is_valid_screen_id` says which ids are screens.
    pub fn decode(
        data: &[u8],
        is_valid_screen_id: impl Fn(&str) -> bool,
    ) -> Result<OverrideRecord, OverrideError> {
        let fail = || OverrideError::new("not a Loom change record");
        if data.len() > MAX_BYTES {
            return Err(fail());
        }
        let object = read_object(data).ok_or_else(fail)?;
        if text(&object, "format").as_deref() != Some(record::FORMAT) {
            return Err(fail());
        }
        let id = text(&object, "id")
            .filter(|id| is_valid_screen_id(id))
            .ok_or_else(fail)?;
        let base_source = text(&object, "baseSource").ok_or_else(fail)?;
        let source = text(&object, "source").ok_or_else(fail)?;
        let request = text(&object, "request").ok_or_else(fail)?;
        let created = number_date(object.get("created")).ok_or_else(fail)?;
        let updated = number_date(object.get("updated")).ok_or_else(fail)?;
        let state = text(&object, "state")
            .and_then(|s| State::from_raw(&s))
            .ok_or_else(fail)?;
        let diff = if let Some(diff) = text(&object, "diff") {
            diff
        } else if let Some(bytes) =
            text(&object, "diffBase64").and_then(|encoded| decode_base64(encoded.as_bytes()))
        {
            String::from_utf8(bytes).map_err(|_| OverrideError::new("not a Loom change diff"))?
        } else {
            return Err(OverrideError::new("not a Loom change diff"));
        };
        let mut found = OverrideRecord::new(
            &id,
            Base::from_json(object.get("base")),
            &base_source,
            &source,
            &request,
            &diff,
            created,
            updated,
            state,
        )
        .with_reason(&text(&object, "reason").unwrap_or_default());
        found.redo_requested = number_date(object.get("redoRequested"));
        found.attempts = object.get("attempts").and_then(number_int).unwrap_or(0);
        Ok(found)
    }
}

impl History {
    pub fn from_data(data: &[u8]) -> Result<History, OverrideError> {
        Self::decode(data, is_valid_screen_id)
    }

    /// Reads a history file; `is_valid_screen_id` says which ids are screens (the components always are).
    pub fn decode(
        data: &[u8],
        is_valid_screen_id: impl Fn(&str) -> bool,
    ) -> Result<History, OverrideError> {
        let fail = || OverrideError::new("not a Loom change history");
        if data.len() > history::MAX_BYTES {
            return Err(fail());
        }
        let object = read_object(data).ok_or_else(fail)?;
        if text(&object, "format").as_deref() != Some(history::FORMAT) {
            return Err(fail());
        }
        let id = text(&object, "id")
            .filter(|id| id == COMPONENTS_ID || is_valid_screen_id(id))
            .ok_or_else(fail)?;
        let current = object
            .get("current")
            .and_then(number_int)
            .ok_or_else(fail)?;
        let created = number_date(object.get("created")).ok_or_else(fail)?;
        let list = object
            .get("versions")
            .and_then(Value::as_list)
            .filter(|list| list.len() <= MAX_VERSIONS)
            .ok_or_else(fail)?;
        let entries: Vec<&crate::Record> = list
            .iter()
            .map(Value::as_record)
            .collect::<Option<_>>()
            .ok_or_else(fail)?;
        let mut versions: Vec<Version> = Vec::new();
        for entry in entries {
            let number = entry
                .get("version")
                .and_then(number_int)
                .filter(|n| *n > versions.last().map_or(0, |v| v.version))
                .ok_or_else(fail)?;
            let request = text(entry, "request").ok_or_else(fail)?;
            let date = number_date(entry.get("date")).ok_or_else(fail)?;
            let summary = text(entry, "summary").ok_or_else(fail)?;
            let source = text(entry, "source")
                .filter(|s| s.len() <= SOURCE_BYTES)
                .ok_or_else(fail)?;
            versions.push(
                Version::new(number, &request, date, &summary, &source).with_base(
                    Base::from_json(entry.get("base")),
                    &text(entry, "baseSource").unwrap_or_default(),
                    &text(entry, "diff").unwrap_or_default(),
                ),
            );
        }
        let found = History {
            id,
            current,
            created,
            versions,
        };
        if !found.numbers().contains(&current) {
            return Err(fail());
        }
        Ok(found)
    }
}
