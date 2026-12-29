use crate::screen_build::{Input, ScreenHeader, digest, digest_bytes};
use crate::{Prelude, Record, Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read},
    path::Path,
};

pub(super) struct CacheRecord {
    pub inputs: Vec<Input>,
    pub header: Option<ScreenHeader>,
    pub module: bool,
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(Record::from_pairs(fields.map(|(key, value)| (key.into(), value))))
}

impl Input {
    pub fn value(&self) -> Value {
        record([("path", self.path.as_str().into()), ("hash", self.hash.as_str().into()), ("size", self.size.into())])
    }

    pub fn decode(value: &Value) -> Option<Self> {
        let record = value.as_record()?;
        let Value::Int(size) = record.get("size")? else { return None };
        Some(Self {
            path: record.get("path")?.as_str()?.into(),
            size: *size,
            hash: record.get("hash")?.as_str()?.into(),
        })
    }

    fn matches_file(&self) -> bool {
        let read = || -> Option<bool> {
            let file = crate::command::driver::open(Path::new(&self.path)).ok()?;
            let info = file.metadata().ok()?;
            if !info.is_file() {
                return None;
            }
            let mut file = BufReader::new(file);
            let binary = self.hash.strip_prefix(Self::BINARY_PREFIX);
            let expected = binary.unwrap_or(&self.hash);
            let bom = binary.is_none() && file.fill_buf().ok()?.starts_with(&[0xef, 0xbb, 0xbf]);
            if bom {
                file.consume(3);
            }
            let size = info.len().saturating_sub(if bom { 3 } else { 0 });
            if self.size >= 0 && size != self.size as u64 {
                return Some(false);
            }
            let mut buffer = [0u8; 16384];
            let mut tail = 0;
            let mut count = 0u64;
            let mut hash = 0xcbf29ce484222325;
            loop {
                let n = file.read(&mut buffer[tail..]).ok()?;
                if n == 0 {
                    if tail != 0 {
                        return None;
                    }
                    return Some(self.size >= 0 && count == self.size as u64 && format!("{hash:x}") == expected);
                }
                count += n as u64;
                if count > size {
                    return Some(false);
                }
                hash = digest_bytes(hash, &buffer[tail..tail + n]);
                if binary.is_some() {
                    continue;
                }
                let end = tail + n;
                tail = match std::str::from_utf8(&buffer[..end]) {
                    Ok(_) => 0,
                    Err(error) if error.error_len().is_none() => {
                        buffer.copy_within(error.valid_up_to()..end, 0);
                        end - error.valid_up_to()
                    }
                    Err(_) => return None,
                };
            }
        };
        read().unwrap_or(self.size == -1 && self.hash.is_empty())
    }
}

impl ScreenHeader {
    fn decode(value: &Value) -> Option<Self> {
        let record = value.as_record()?;
        let names = |key| match record.get(key) {
            None | Some(Value::Null) => Some(Vec::new()),
            Some(value) => value.as_list()?.iter().map(|name| Some(name.as_str()?.to_owned())).collect(),
        };
        Some(Self {
            id: record.get("id")?.as_str()?.to_owned(),
            requires: names("requires")?,
            libraries: names("libraries")?,
        })
    }
}

impl CacheRecord {
    pub fn decode(path: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        let file = crate::command::driver::open(path).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        file.take((4 << 20) + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 4 << 20 {
            return None;
        }
        let json = json::read(&bytes, bytes.len(), 8, true)?;
        let record = json.as_record()?;
        let inputs = record.get("inputs")?.as_list()?.iter().map(Input::decode).collect::<Option<Vec<_>>>()?;
        let Value::Bool(module) = record.get("module")? else {
            return None;
        };
        let header = match record.get("header") {
            None | Some(Value::Null) => None,
            Some(value) => Some(ScreenHeader::decode(value)?),
        };
        Some(Self { inputs, module: *module, header })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut fields = vec![
            ("inputs".into(), Value::list(self.inputs.iter().map(Input::value).collect())),
            ("module".into(), self.module.into()),
        ];
        if let Some(header) = &self.header {
            fields.push(("header".into(), header.value()));
        }
        let mut out = String::new();
        json::write_value(&Value::Record(Record::from_pairs(fields)), &mut out);
        out.into_bytes()
    }

    pub fn matches(&self, file: &str, prelude: &HashMap<String, Input>) -> bool {
        self.inputs.first().is_some_and(|input| input.path == file)
            && self.inputs.iter().all(|input| {
                if input.path.starts_with("prelude:") {
                    prelude.get(&input.path) == Some(input)
                } else {
                    input.matches_file()
                }
            })
    }
}

pub fn prelude_inputs(identity: &str, prelude: Option<&Prelude>) -> (String, HashMap<String, Input>) {
    let mut inputs = HashMap::new();
    let mut sections = prelude.into_iter().flat_map(Prelude::build_sections);
    let core = sections.next().map_or("", |(_, text)| text);
    for (name, text) in sections {
        let path = format!("prelude:{name}");
        inputs.insert(path.clone(), Input::new(path, Some(text)));
    }
    if inputs.is_empty() {
        (format!("{identity}:{}", digest(core)), inputs)
    } else {
        inputs.insert("prelude:".into(), Input::new("prelude:", Some(core)));
        (format!("{identity}:families"), inputs)
    }
}
