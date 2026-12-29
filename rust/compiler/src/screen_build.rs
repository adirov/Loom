mod folder;
pub use folder::{FolderResult, build_with, prelude_inputs};

use crate::{Record, Value};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub path: String,
    pub size: i64,
    pub hash: String,
}

impl Input {
    pub fn new(path: impl Into<String>, text: Option<&str>) -> Self {
        Self {
            path: path.into(),
            size: text.map_or(-1, |text| text.len() as i64),
            hash: text.map(digest).unwrap_or_default(),
        }
    }

    const BINARY_PREFIX: &'static str = "binary:";

    pub(crate) fn binary(path: String, bytes: &[u8]) -> Self {
        Self {
            path,
            size: bytes.len() as i64,
            hash: format!("{}{}", Self::BINARY_PREFIX, digest(bytes)),
        }
    }
}

pub fn digest(bytes: impl AsRef<[u8]>) -> String {
    let hash = digest_bytes(0xcbf29ce484222325, bytes.as_ref());
    format!("{hash:x}")
}

fn digest_bytes(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3))
}

pub fn cache_inputs(inputs: Vec<Input>) -> Vec<Input> {
    if inputs.len() <= 2 {
        return inputs;
    }
    let mut previous = HashMap::new();
    let keep: Vec<_> = inputs.iter().map(|input| previous.insert(&input.path, input) != Some(input)).collect();
    inputs.into_iter().zip(keep).filter_map(|(input, keep)| keep.then_some(input)).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenHeader {
    pub id: String,
    pub requires: Vec<String>,
    pub libraries: Vec<String>,
}

impl ScreenHeader {
    pub fn from_meta(id: impl Into<String>, meta: &Record) -> Self {
        let names = |key| {
            meta.get(key)
                .and_then(Value::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        Self { id: id.into(), requires: names("requires"), libraries: names("libraries") }
    }

    pub fn value(&self) -> Value {
        let mut fields = vec![("id".into(), self.id.as_str().into())];
        for (key, values) in [("libraries", &self.libraries), ("requires", &self.requires)] {
            if !values.is_empty() {
                fields.push((key.into(), Value::list(values.iter().map(|name| name.as_str().into()).collect())));
            }
        }
        Value::Record(Record::from_pairs(fields))
    }

    pub fn manifest(headers: &[Self]) -> Vec<u8> {
        let mut headers: Vec<_> = headers.iter().collect();
        headers.sort_by(|a, b| loom_strings::order(&a.id, &b.id));
        let mut out = String::from("[");
        for (index, header) in headers.into_iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            crate::json::write_value(&header.value(), &mut out);
        }
        out.push(']');
        out.into_bytes()
    }
}

#[derive(Debug)]
pub struct CompiledScreen {
    pub binary: Option<Vec<u8>>,
    pub inputs: Vec<Input>,
    pub families: Vec<String>,
    pub header: Option<ScreenHeader>,
}
