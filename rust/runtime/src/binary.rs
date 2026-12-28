use std::fmt;
use std::str;

use crate::model::{StringId, TableRange, Value};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodeError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "loom decode error at {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for DecodeError {}

pub type Result<T> = std::result::Result<T, DecodeError>;

#[derive(Clone, Copy, Debug)]
pub enum DecodeProfile {
    Standard,
    Bundled,
}

impl DecodeProfile {
    pub(crate) fn depth(self) -> usize {
        match self {
            Self::Standard => 64,
            Self::Bundled => 128,
        }
    }
}

#[derive(Debug, Default)]
pub struct Constants<'a> {
    pub(crate) vectors: Vec<loom_vectors::vector::Picture<'a>>,
    strings: Vec<&'a str>,
    owned_strings: Option<(String, Vec<u32>)>,
    values: Vec<Value>,
    keys: Vec<StringId>,
    shapes: Vec<TableRange>,
    records: Vec<(TableRange, TableRange)>,
}

impl<'a> Constants<'a> {
    #[cfg(test)]
    pub(crate) fn of_texts(texts: &[&'a str]) -> Self {
        Self { strings: texts.to_vec(), ..Self::default() }
    }

    pub fn string(&self, id: StringId) -> Option<&str> {
        if let Some((text, ends)) = &self.owned_strings {
            let index = id.0 as usize;
            return text.get(*ends.get(index)? as usize..*ends.get(index + 1)? as usize);
        }
        self.strings.get(id.0 as usize).copied()
    }

    pub(crate) fn has_string(&self, text: &str) -> bool {
        self.any_string(|string| string == text)
    }

    pub(crate) fn any_string(&self, is_wanted: impl Fn(&str) -> bool) -> bool {
        let count = self.owned_strings.as_ref().map_or(self.strings.len(), |(_, ends)| ends.len().saturating_sub(1));
        (0..count as u32).any(|index| self.string(StringId(index)).is_some_and(&is_wanted))
    }

    pub(crate) fn into_owned(self) -> Constants<'static> {
        let strings = self.owned_strings.unwrap_or_else(|| {
            let mut text = String::with_capacity(self.strings.iter().map(|s| s.len()).sum());
            let mut offsets = Vec::with_capacity(self.strings.len() + 1);
            offsets.push(0);
            for string in self.strings {
                text.push_str(string);
                offsets.push(text.len() as u32);
            }
            (text, offsets)
        });
        Constants {
            vectors: self
                .vectors
                .into_iter()
                .map(|picture| picture.into_owned())
                .collect(),
            strings: Vec::new(),
            owned_strings: Some(strings),
            values: self.values,
            keys: self.keys,
            shapes: self.shapes,
            records: self.records,
        }
    }

    pub fn list(&self, range: TableRange) -> Option<&[Value]> {
        range.slice(&self.values)
    }

    pub fn record(&self, id: u32) -> Option<(&[StringId], &[Value])> {
        let (keys, values) = self.records.get(id as usize)?;
        Some((keys.slice(&self.keys)?, values.slice(&self.values)?))
    }

    #[cfg(test)]
    pub(crate) fn from_strings(strings: Vec<&'a str>) -> Self {
        Self {
            strings,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StateSlot {
    pub name: StringId,
    pub initial: Value,
}

#[derive(Debug)]
pub struct StateTable<'a> {
    pub constants: Constants<'a>,
    pub title: StringId,
    pub slots: Vec<StateSlot>,
    pub functions: Vec<StringId>,
}

pub(crate) struct Reader<'a> {
    pub(crate) input: &'a [u8],
    pub(crate) position: usize,
    pub(crate) version: u16,
    pub(crate) profile: DecodeProfile,
    pub(crate) constants: Constants<'a>,
    pending: Vec<Value>,
    pub(crate) values_left: usize,
    pub(crate) instructions_left: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn error(&self, message: impl Into<String>) -> DecodeError {
        DecodeError {
            offset: self.position,
            message: message.into(),
        }
    }

    pub(crate) fn byte(&mut self) -> Result<u8> {
        let byte = self
            .input
            .get(self.position)
            .ok_or_else(|| self.error("unexpected end"))?;
        self.position += 1;
        Ok(*byte)
    }

    fn varint(&mut self) -> Result<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            if shift == 63 && byte > 1 {
                return Err(self.error("varint overflow"));
            }
            value |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return Ok(value);
            }
        }
        Err(self.error("varint too long"))
    }

    pub(crate) fn uint(&mut self, limit: u32) -> Result<u32> {
        let value = self.varint()?;
        if value > u64::from(limit) {
            return Err(self.error(format!("value {value} over limit {limit}")));
        }
        Ok(value as u32)
    }

    pub(crate) fn index(&mut self, count: u32) -> Result<u32> {
        let index = self.uint(i32::MAX as u32)?;
        if index >= count {
            return Err(self.error(format!("index {index} out of range {count}")));
        }
        Ok(index)
    }

    pub(crate) fn string_id(&mut self) -> Result<StringId> {
        let index = self.uint(i32::MAX as u32)?;
        if index as usize >= self.constants.strings.len() {
            return Err(self.error(format!("string index {index}")));
        }
        Ok(StringId(index))
    }

    pub(crate) fn new(input: &'a [u8], profile: DecodeProfile) -> Result<Self> {
        let mut r = Self {
            input,
            position: 0,
            version: 0,
            profile,
            constants: Constants::default(),
            pending: Vec::new(),
            values_left: 1 << 20,
            instructions_left: 1 << 20,
        };
        if input.len() > 16 << 20 {
            return Err(r.error("too large"));
        }
        if input.len() < 6 || !input.starts_with(b"LOOM") {
            return Err(r.error("bad magic"));
        }
        r.position = 6;
        r.version = u16::from_le_bytes([input[4], input[5]]);
        if !(1..=10).contains(&r.version) {
            return Err(r.error(format!("unsupported version {}", r.version)));
        }
        let count = r.uint(200_000)?;
        for _ in 0..count {
            let len = r.uint((input.len() as u32).min(1 << 20))? as usize;
            let end = r.position + len;
            let bytes = input
                .get(r.position..end)
                .ok_or_else(|| r.error("string past end"))?;
            let text = str::from_utf8(bytes).map_err(|_| r.error("bad utf8"))?;
            r.constants
                .strings
                .push(text.strip_prefix('\u{feff}').unwrap_or(text));
            r.position = end;
        }
        if r.version >= 6 {
            r.read_shapes()?;
        }
        Ok(r)
    }

    fn read_shapes(&mut self) -> Result<()> {
        let count = self.uint(16_384)?;
        let mut left = 200_000u32;
        for _ in 0..count {
            let count = self.uint(100_000)?;
            if count == 0 || count > left {
                return Err(self.error("bad shape"));
            }
            left -= count;
            let start = self.constants.keys.len() as u32;
            let mut last: Option<&str> = None;
            for _ in 0..count {
                let key = self.string_id()?;
                let text = self.constants.strings[key.0 as usize];
                if let Some(previous) = last
                    && !loom_strings::less(previous, text)
                {
                    return Err(self.error("shape keys not sorted"));
                }
                self.constants.keys.push(key);
                last = Some(text);
            }
            self.constants.shapes.push(TableRange { start, count });
        }
        Ok(())
    }

    pub(crate) fn name(&mut self, limit: usize, dotted: bool) -> Result<StringId> {
        let id = self.string_id()?;
        let name = self.constants.strings[id.0 as usize];
        if !name.is_ascii() {
            return Err(self.error("unsupported Unicode identifier"));
        }
        if name.is_empty()
            || name.len() > limit
            || dotted && !name.contains('.')
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || dotted && b == b'.')
        {
            return Err(self.error(if dotted {
                "bad function name"
            } else {
                "bad handler name"
            }));
        }
        Ok(id)
    }

    fn values(&mut self, count: u32, depth: usize) -> Result<TableRange> {
        let base = self.pending.len();
        for _ in 0..count {
            let value = self.value(depth)?;
            self.pending.push(value);
        }
        let start = self.constants.values.len() as u32;
        self.constants
            .values
            .extend_from_slice(&self.pending[base..]);
        self.pending.truncate(base);
        Ok(TableRange { start, count })
    }

    fn record_value(&mut self, keys: TableRange, values: TableRange) -> Value {
        let id = self.constants.records.len() as u32;
        self.constants.records.push((keys, values));
        Value::Record(id)
    }

    fn legacy_record(&mut self, depth: usize) -> Result<Value> {
        let count = self.uint(100_000)?;
        let mut fields = std::collections::BTreeMap::new();
        for _ in 0..count {
            let key = self.string_id()?;
            let text = self.constants.strings[key.0 as usize];
            let value = self.value(depth)?;
            fields
                .entry(loom_strings::canonical(text))
                .and_modify(|pair: &mut (StringId, Value)| pair.1 = value)
                .or_insert((key, value));
        }
        let count = fields.len() as u32;
        let keys = TableRange {
            start: self.constants.keys.len() as u32,
            count,
        };
        let values = TableRange {
            start: self.constants.values.len() as u32,
            count,
        };
        for (_, (key, value)) in fields {
            self.constants.keys.push(key);
            self.constants.values.push(value);
        }
        Ok(self.record_value(keys, values))
    }

    pub(crate) fn value(&mut self, depth: usize) -> Result<Value> {
        self.values_left = self
            .values_left
            .checked_sub(1)
            .ok_or_else(|| self.error("too many constant values"))?;
        if depth >= self.profile.depth() {
            return Err(self.error("value too deep"));
        }
        Ok(match self.byte()? {
            0 => Value::Null,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => {
                let v = self.varint()?;
                Value::Int(((v >> 1) as i64) ^ -((v & 1) as i64))
            }
            4 => {
                let bytes = self
                    .input
                    .get(self.position..self.position + 8)
                    .ok_or_else(|| self.error("unexpected end"))?;
                self.position += 8;
                let mut bits = [0; 8];
                bits.copy_from_slice(bytes);
                Value::Double(f64::from_le_bytes(bits))
            }
            5 => Value::String(self.string_id()?),
            6 => {
                let count = self.uint(100_000)?;
                Value::List(self.values(count, depth + 1)?)
            }
            7 => self.legacy_record(depth + 1)?,
            8 => {
                let shape = self.uint(i32::MAX as u32)?;
                let keys = self
                    .constants
                    .shapes
                    .get(shape as usize)
                    .copied()
                    .ok_or_else(|| self.error(format!("shape index {shape}")))?;
                let values = self.values(keys.count, depth + 1)?;
                self.record_value(keys, values)
            }
            _ => return Err(self.error("bad value tag")),
        })
    }

    pub(crate) fn read_state(&mut self) -> Result<(StringId, Vec<StateSlot>, Vec<StringId>)> {
        let title = self.string_id()?;
        let count = self.uint(4096)?;
        let mut slots = Vec::new();
        for _ in 0..count {
            slots.push(StateSlot {
                name: self.string_id()?,
                initial: self.value(0)?,
            });
        }
        let mut functions = Vec::new();
        if self.version >= 2 {
            let count = self.uint(1024)?;
            for _ in 0..count {
                functions.push(self.name(128, true)?);
            }
        }
        Ok((title, slots, functions))
    }
}

pub fn read_state_table(bytes: &[u8], profile: DecodeProfile) -> Result<StateTable<'_>> {
    let mut r = Reader::new(bytes, profile)?;
    let (title, slots, functions) = r.read_state()?;
    Ok(StateTable {
        constants: r.constants,
        title,
        slots,
        functions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(input: &[u8]) -> Reader<'_> {
        Reader {
            input,
            position: 0,
            version: 4,
            profile: DecodeProfile::Standard,
            constants: Constants::default(),
            pending: Vec::new(),
            values_left: 1 << 20,
            instructions_left: 1 << 20,
        }
    }

    #[test]
    fn unicode_shapes_use_swift_order_and_legacy_duplicates_keep_the_first_spelling() {
        let mut valid = reader(&[1, 2, 0, 1]);
        valid.constants.strings = vec!["z", "é"];
        valid.read_shapes().unwrap();
        for names in [["é", "z"], ["é", "e\u{301}"], ["K", "K"]] {
            let mut invalid = reader(&[1, 2, 0, 1]);
            invalid.constants.strings = names.to_vec();
            assert_eq!(
                invalid.read_shapes().unwrap_err().message,
                "shape keys not sorted"
            );
        }
        let mut r = reader(&[7, 2, 0, 3, 2, 1, 3, 4]);
        r.constants.strings = vec!["e\u{301}", "é"];
        let Value::Record(id) = r.value(0).unwrap() else {
            panic!()
        };
        let (keys, values) = r.constants.record(id).unwrap();
        assert_eq!(keys, &[StringId(0)]);
        assert_eq!(values, &[Value::Int(2)]);
    }

    #[test]
    fn nested_constants_keep_siblings_and_charge_each_value_in_wire_order() {
        let bytes = [6, 3, 3, 2, 8, 0, 6, 1, 2, 3, 1];
        for (budget, offset) in [0, 2, 4, 6, 8, 9, 11].into_iter().enumerate() {
            let mut r = reader(&bytes);
            r.constants.keys.push(StringId(0));
            r.constants.shapes.push(TableRange { start: 0, count: 1 });
            r.values_left = budget;
            let value = r.value(0);
            assert_eq!(r.position, offset);
            assert_eq!(r.values_left, 0);
            if budget < 6 {
                assert_eq!(value.unwrap_err(), r.error("too many constant values"));
                continue;
            }
            let child = TableRange { start: 0, count: 1 };
            assert_eq!(r.constants.list(child).unwrap(), &[Value::Bool(true)]);
            assert_eq!(r.constants.record(0).unwrap().1, &[Value::List(child)]);
            let parent = TableRange { start: 2, count: 3 };
            assert_eq!(value.unwrap(), Value::List(parent));
            assert_eq!(
                r.constants.list(parent).unwrap(),
                &[Value::Int(1), Value::Record(0), Value::Int(-1)]
            );
        }
    }

    #[test]
    fn varint_values_and_failure_offsets() {
        for b in 0..=u8::MAX {
            let bytes = if b < 128 { vec![b, 85] } else { vec![b, 1, 85] };
            let mut r = reader(&bytes);
            assert_eq!(r.varint().unwrap(), u64::from(b));
            assert_eq!(r.byte().unwrap(), 85);
        }
        for len in 2..=10 {
            let mut bytes = vec![128; len];
            bytes[len - 1] = 0;
            let mut r = reader(&bytes);
            assert_eq!(r.varint().unwrap(), 0);
            assert_eq!(r.position, len);
        }
        let mut padded = [128; 10];
        padded[0] = 129;
        padded[9] = 0;
        assert_eq!(reader(&padded).varint().unwrap(), 1);
        padded[0] = 128;
        padded[9] = 1;
        assert_eq!(reader(&padded).varint().unwrap(), 1 << 63);
        for len in 0..10 {
            let bytes = vec![128; len];
            let e = reader(&bytes).varint().unwrap_err();
            assert_eq!((e.message.as_str(), e.offset), ("unexpected end", len));
        }
        for b in 2..=u8::MAX {
            let mut bytes = [128; 11];
            bytes[9] = b;
            let e = reader(&bytes).varint().unwrap_err();
            assert_eq!((e.message.as_str(), e.offset), ("varint overflow", 10));
        }
    }

    fn prefix(text: &[u8]) -> Vec<u8> {
        let mut bytes = b"LOOM\x04\0\x01".to_vec();
        let mut length = text.len();
        while length >= 128 {
            bytes.push(length as u8 | 128);
            length >>= 7;
        }
        bytes.push(length as u8);
        bytes.extend_from_slice(text);
        bytes
    }

    #[test]
    fn string_table_bytes_and_bom() {
        let long = "x".repeat(1 << 17);
        for text in [
            "",
            "abc\0def",
            "e\u{301}",
            "é",
            "�",
            "a\u{feff}b",
            "𐐀",
            &long,
            "\u{feff}",
            "\u{feff}a",
            "\u{feff}\u{feff}",
        ] {
            let bytes = prefix(text.as_bytes());
            let r = Reader::new(&bytes, DecodeProfile::Standard).unwrap();
            assert_eq!(
                r.constants.string(StringId(0)),
                Some(text.strip_prefix('\u{feff}').unwrap_or(text))
            );
        }
        for s in [
            &[0x80][..],
            &[0xff],
            &[0xc0, 0x80],
            &[0xe0, 0x80, 0x80],
            &[0xf0, 0x80, 0x80, 0x80],
            &[0xed, 0xa0, 0x80],
            &[0xf4, 0x90, 0x80, 0x80],
            &[0xef, 0xbb],
            &[0xef, 0xbb, 0xbf, 0x80],
            &[0xef, 0xbb, 0xbf, 0xe0, 0x80, 0x80],
        ] {
            let bytes = prefix(s);
            let e = Reader::new(&bytes, DecodeProfile::Standard).err().unwrap();
            assert_eq!((e.message.as_str(), e.offset), ("bad utf8", 8));
        }
    }

    #[test]
    fn integer_extremes_and_double_bits() {
        for i in [i64::MIN, -65, -64, -1, 0, 63, 64, i64::MAX] {
            let mut v = ((i << 1) ^ (i >> 63)) as u64;
            let mut input = vec![3];
            while v >= 128 {
                input.push(v as u8 | 128);
                v >>= 7;
            }
            input.push(v as u8);
            assert_eq!(reader(&input).value(0).unwrap(), Value::Int(i));
        }
        for bits in [
            0u64,
            0x8000_0000_0000_0000,
            0x7ff8_0000_0000_0017,
            0xfff0_0000_0000_0000,
        ] {
            let mut input = vec![4];
            input.extend(bits.to_le_bytes());
            let Value::Double(v) = reader(&input).value(0).unwrap() else {
                panic!()
            };
            assert_eq!(v.to_bits(), bits);
        }
    }
}
