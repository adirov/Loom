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

pub fn valid_name(name: &str, limit: usize, dotted: bool) -> bool {
    !name.is_empty()
        && name.len() <= limit
        && (!dotted || name.contains('.'))
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || dotted && b == b'.')
}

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

    pub(crate) fn string_count(&self) -> usize {
        self.strings.len()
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

#[derive(Clone, Copy)]
pub(crate) struct Cursor<'a> {
    pub(crate) input: &'a [u8],
    pub(crate) position: usize,
}

struct Open {
    shape: u32,
    left: u32,
    start: u32,
}

pub(crate) struct Reader<'a> {
    pub(crate) cursor: Cursor<'a>,
    pub(crate) version: u16,
    pub(crate) profile: DecodeProfile,
    pub(crate) constants: Constants<'a>,
    pending: Vec<Value>,
    open: Vec<Open>,
    pub(crate) pending_ops: Vec<crate::document::ActionOp>,
    pub(crate) values_left: usize,
    pub(crate) instructions_left: usize,
}

impl<'a> std::ops::Deref for Reader<'a> {
    type Target = Cursor<'a>;

    fn deref(&self) -> &Cursor<'a> {
        &self.cursor
    }
}

impl std::ops::DerefMut for Reader<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.cursor
    }
}

#[cold]
#[inline(never)]
fn failure(offset: usize, message: &str) -> DecodeError {
    DecodeError { offset, message: message.into() }
}

#[cold]
#[inline(never)]
fn over_limit(offset: usize, value: u64, limit: u32) -> DecodeError {
    DecodeError { offset, message: format!("value {value} over limit {limit}") }
}

#[cold]
#[inline(never)]
fn out_of_range(offset: usize, index: u32, count: u32) -> DecodeError {
    DecodeError { offset, message: format!("index {index} out of range {count}") }
}

#[cold]
#[inline(never)]
fn unknown(offset: usize, what: &str, value: u32) -> DecodeError {
    DecodeError { offset, message: format!("{what} {value}") }
}

#[inline(never)]
pub fn long_varint(input: &[u8], start: usize) -> Result<(u64, usize)> {
    let mut value = 0;
    let mut position = start;
    for shift in (0..64).step_by(7) {
        let Some(&byte) = input.get(position) else {
            return Err(failure(position, "unexpected end"));
        };
        position += 1;
        if shift == 63 && byte > 1 {
            return Err(failure(position, "varint overflow"));
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Ok((value, position));
        }
    }
    Err(failure(position, "varint too long"))
}

pub fn child_indices(input: &[u8], position: usize, nodes: u32, count: usize, out: &mut [i32]) -> Result<(u64, usize)> {
    let mut at = Cursor { input, position };
    if !out.is_empty() {
        if out.len() != count {
            return Err(at.error("bad child count"));
        }
        for slot in out {
            *slot = at.index(nodes)? as i32;
        }
        return Ok((0, at.position));
    }
    if count == 0 || count > u16::MAX as usize {
        return Ok((0, position));
    }
    let first = at.index(nodes)?;
    for i in 1..count as u32 {
        if at.index(nodes)? != first + i {
            return Ok((0, position));
        }
    }
    Ok((u64::from(first) + 1, at.position))
}

#[test]
fn child_lists_use_the_wire_indices_and_offsets() {
    assert_eq!(child_indices(&[27, 2, 3, 4], 1, 5, 3, &mut []), Ok((3, 4)));
    assert_eq!(child_indices(&[27, 2, 4, 3], 1, 5, 3, &mut []), Ok((0, 1)));
    let mut out = [0; 3];
    assert_eq!(child_indices(&[27, 2, 4, 3], 1, 5, 3, &mut out), Ok((0, 4)));
    assert_eq!(out, [2, 4, 3]);
    assert_eq!(child_indices(&[2, 3, 5], 0, 5, 3, &mut []).unwrap_err(), out_of_range(3, 5, 5));
    assert_eq!(child_indices(&[2, 3, 128], 0, 5, 3, &mut []).unwrap_err(), failure(3, "unexpected end"));
}

#[inline(never)]
fn longest_text(input: &[u8], start: usize) -> &str {
    let rest = &input[start..];
    str::from_utf8(rest)
        .or_else(|e| str::from_utf8(&rest[..e.valid_up_to()]))
        .unwrap_or_default()
}

impl Cursor<'_> {
    #[inline(always)]
    pub(crate) fn error(&self, message: &str) -> DecodeError {
        failure(self.position, message)
    }

    #[inline(always)]
    pub(crate) fn byte(&mut self) -> Result<u8> {
        let Some(&byte) = self.input.get(self.position) else {
            return Err(self.error("unexpected end"));
        };
        self.position += 1;
        Ok(byte)
    }

    #[inline(always)]
    fn varint(&mut self) -> Result<u64> {
        match self.input.get(self.position..) {
            Some(&[low @ 0..=127, ..]) => {
                self.position += 1;
                Ok(u64::from(low))
            }
            Some(&[low, high @ 0..=127, ..]) => {
                self.position += 2;
                Ok(u64::from(low & 127) | u64::from(high) << 7)
            }
            _ => {
                let (value, position) = long_varint(self.input, self.position)?;
                self.position = position;
                Ok(value)
            }
        }
    }

    pub(crate) fn room(self, count: u32) -> usize {
        (count as usize).min(self.input.len() - self.position)
    }

    #[inline(always)]
    pub(crate) fn uint(&mut self, limit: u32) -> Result<u32> {
        let value = self.varint()?;
        if value > u64::from(limit) {
            return Err(over_limit(self.position, value, limit));
        }
        Ok(value as u32)
    }

    #[inline(always)]
    pub(crate) fn index(&mut self, count: u32) -> Result<u32> {
        let index = self.uint(i32::MAX as u32)?;
        if index >= count {
            return Err(out_of_range(self.position, index, count));
        }
        Ok(index)
    }

    #[inline(always)]
    pub(crate) fn string_id(&mut self, count: usize) -> Result<StringId> {
        let index = self.uint(i32::MAX as u32)?;
        if index as usize >= count {
            return Err(unknown(self.position, "string index", index));
        }
        Ok(StringId(index))
    }

    #[inline(always)]
    pub(crate) fn scalar(&mut self, tag: u8, strings: usize, put: impl FnOnce(Value)) -> Result<()> {
        if tag == 3 {
            let v = self.varint()?;
            put(Value::Int(((v >> 1) as i64) ^ -((v & 1) as i64)));
        } else if tag == 4 {
            let Some(&bits) = self.input.get(self.position..).and_then(|left| left.first_chunk()) else {
                return Err(self.error("unexpected end"));
            };
            self.position += 8;
            put(Value::Double(f64::from_le_bytes(bits)));
        } else if tag == 5 {
            put(Value::String(self.string_id(strings)?));
        } else if tag == 0 {
            put(Value::Null);
        } else {
            put(Value::Bool(tag == 2));
        }
        Ok(())
    }
}

impl<'a> Reader<'a> {
    #[inline(always)]
    pub(crate) fn apart<T>(&mut self, at: &mut Cursor<'_>, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.position = at.position;
        let value = read(self)?;
        at.position = self.position;
        Ok(value)
    }

    #[inline(always)]
    pub(crate) fn string_id(&mut self) -> Result<StringId> {
        self.cursor.string_id(self.constants.strings.len())
    }

    pub(crate) fn new(input: &'a [u8], profile: DecodeProfile) -> Result<Self> {
        let mut r = Self {
            cursor: Cursor { input, position: 0 },
            version: 0,
            profile,
            constants: Constants::default(),
            pending: Vec::new(),
            open: Vec::new(),
            pending_ops: Vec::new(),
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
            return Err(unknown(r.position, "unsupported version", r.version.into()));
        }
        r.read_strings()?;
        if r.version >= 6 {
            r.read_shapes()?;
        }
        Ok(r)
    }

    fn read_strings(&mut self) -> Result<()> {
        let count = self.uint(200_000)?;
        let longest = (self.input.len() as u32).min(1 << 20);
        let mut at = self.cursor;
        let mut strings = Vec::with_capacity(self.room(count));
        let mut checked = "";
        let mut checked_from = 0;
        for _ in 0..count {
            let len = at.uint(longest)? as usize;
            let start = at.position;
            let end = start + len;
            let mut text = checked.get(start - checked_from..end - checked_from);
            if text.is_none() && len < 128 {
                checked = longest_text(at.input, start);
                checked_from = start;
                text = checked.get(..len);
            } else if text.is_none() {
                text = at.input.get(start..end).and_then(|bytes| str::from_utf8(bytes).ok());
            }
            let Some(text) = text else {
                return Err(at.error(if end > at.input.len() { "string past end" } else { "bad utf8" }));
            };
            strings.push(match text.as_bytes() {
                [0xef, 0xbb, 0xbf, ..] => &text[3..],
                _ => text,
            });
            at.position = end;
        }
        self.constants.strings = strings;
        self.position = at.position;
        Ok(())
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
        if !valid_name(name, limit, dotted) {
            return Err(self.error(if dotted {
                "bad function name"
            } else {
                "bad handler name"
            }));
        }
        Ok(id)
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

    #[inline(always)]
    pub(crate) fn value(&mut self, depth: usize) -> Result<Value> {
        self.values_left = self
            .values_left
            .checked_sub(1)
            .ok_or_else(|| self.error("too many constant values"))?;
        if depth >= self.profile.depth() {
            return Err(self.error("value too deep"));
        }
        let tag = self.byte()?;
        if tag > 5 {
            return self.nested(tag, depth + 1);
        }
        let mut scalar = Value::Null;
        self.cursor.scalar(tag, self.constants.strings.len(), |value| scalar = value)?;
        Ok(scalar)
    }

    #[inline(never)]
    pub(crate) fn nested(&mut self, first: u8, depth: usize) -> Result<Value> {
        if first == 7 {
            return self.legacy_record(depth);
        }
        let deepest = self.profile.depth();
        let strings = self.constants.strings.len();
        let mut at = self.cursor;
        let mut values_left = self.values_left;
        let mut level = depth;
        let mut list = self.list(&mut at, first, level < deepest, values_left)?;
        loop {
            while list.left > 0 {
                list.left -= 1;
                if values_left == 0 {
                    self.cursor = at;
                    self.values_left = 0;
                    return Err(self.error("too many constant values"));
                }
                values_left -= 1;
                let tag = at.byte()?;
                if tag <= 5 {
                    at.scalar(tag, strings, |value| self.pending.push(value))?;
                } else if tag == 7 {
                    self.values_left = values_left;
                    let record = self.apart(&mut at, |r| r.legacy_record(level + 1))?;
                    self.pending.push(record);
                    values_left = self.values_left;
                } else {
                    level += 1;
                    let inner = self.list(&mut at, tag, level < deepest, values_left)?;
                    self.open.push(std::mem::replace(&mut list, inner));
                }
            }
            let start = self.constants.values.len() as u32;
            let held = &self.pending[list.start as usize..];
            let values = TableRange { start, count: held.len() as u32 };
            self.constants.values.extend_from_slice(held);
            self.pending.truncate(list.start as usize);
            let value = match self.constants.shapes.get(list.shape as usize) {
                Some(&keys) => self.record_value(keys, values),
                None => Value::List(values),
            };
            if level == depth {
                self.position = at.position;
                self.values_left = values_left;
                return Ok(value);
            }
            level -= 1;
            self.pending.push(value);
            if let Some(outer) = self.open.pop() {
                list = outer;
            }
        }
    }

    #[inline(always)]
    fn list(&self, at: &mut Cursor<'_>, tag: u8, is_allowed: bool, values_left: usize) -> Result<Open> {
        let (shape, left) = match tag {
            6 => (u32::MAX, at.uint(100_000)?),
            8 => {
                let shape = at.uint(i32::MAX as u32)?;
                let Some(keys) = self.constants.shapes.get(shape as usize) else {
                    return Err(unknown(at.position, "shape index", shape));
                };
                (shape, keys.count)
            }
            _ => return Err(at.error("bad value tag")),
        };
        if left > 0 && !is_allowed {
            return Err(at.error(if values_left == 0 { "too many constant values" } else { "value too deep" }));
        }
        Ok(Open { shape, left, start: self.pending.len() as u32 })
    }

    pub(crate) fn read_state(&mut self) -> Result<(StringId, Vec<StateSlot>, Vec<StringId>)> {
        let title = self.string_id()?;
        let count = self.uint(4096)?;
        let mut slots = Vec::with_capacity(self.room(count));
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
            cursor: Cursor { input, position: 0 },
            version: 4,
            profile: DecodeProfile::Standard,
            constants: Constants::default(),
            pending: Vec::new(),
            open: Vec::new(),
            pending_ops: Vec::new(),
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
    fn constants_stop_at_the_deepest_level_and_an_empty_list_may_sit_on_it() {
        let nest = |lists: usize, last: &[u8]| [&[6, 1].repeat(lists), last].concat();
        for (lists, last) in [(63, &[0][..]), (63, &[6, 0]), (62, &[7, 0])] {
            let bytes = nest(lists, last);
            let mut r = reader(&bytes);
            assert!(matches!(r.value(0), Ok(Value::List(_))));
            assert_eq!((r.position, r.values_left), (bytes.len(), (1 << 20) - lists - 1));
        }
        for last in [&[0][..], &[6, 0], &[]] {
            let e = reader(&nest(64, last)).value(0).unwrap_err();
            assert_eq!((e.message.as_str(), e.offset), ("value too deep", 128));
        }
        let bytes = nest(64, &[0]);
        let mut r = reader(&bytes);
        r.values_left = 64;
        assert_eq!(r.value(0).unwrap_err().message, "too many constant values");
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

    #[test]
    fn numbers_of_every_length_keep_their_messages_and_offsets() {
        for (bytes, value) in [(&[5][..], 5), (&[133, 1], 133), (&[133, 0], 5), (&[129, 128, 1], 16_385)] {
            let end = bytes.len();
            for cut in 0..end {
                let e = reader(&bytes[..cut]).uint(u32::MAX).unwrap_err();
                assert_eq!((e.message.as_str(), e.offset), ("unexpected end", cut));
            }
            assert_eq!(reader(bytes).uint(value).unwrap(), value);
            let e = reader(bytes).uint(value - 1).unwrap_err();
            assert_eq!((e.message, e.offset), (format!("value {value} over limit {}", value - 1), end));
            assert_eq!(reader(bytes).index(value + 1).unwrap(), value);
            let e = reader(bytes).index(value).unwrap_err();
            assert_eq!((e.message, e.offset), (format!("index {value} out of range {value}"), end));
            let e = reader(bytes).string_id().unwrap_err();
            assert_eq!((e.message, e.offset), (format!("string index {value}"), end));
            let e = reader(&[&[8], bytes].concat()).value(0).unwrap_err();
            assert_eq!((e.message, e.offset), (format!("shape index {value}"), end + 1));
        }
        let e = reader(&[4, 1, 2, 3, 4, 5, 6, 7]).value(0).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), ("unexpected end", 1));
    }

    #[test]
    fn a_large_string_count_reserves_no_more_than_the_document_can_hold() {
        let bytes = b"LOOM\x04\0\xc0\x9a\x0c\0\0";
        let e = Reader::new(bytes, DecodeProfile::Standard).err().unwrap();
        assert_eq!((e.message.as_str(), e.offset), ("unexpected end", bytes.len()));
        let mut r = reader(bytes);
        assert_eq!((r.room(200_000), r.room(3)), (bytes.len(), 3));
        r.position = bytes.len();
        assert_eq!(r.room(1), 0);
    }

    #[test]
    fn text_checked_in_one_run_keeps_every_string_and_the_first_failure() {
        let strings = |parts: &[&[u8]]| {
            let mut bytes = [b"LOOM\x04\0", &[parts.len() as u8][..]].concat();
            for part in parts {
                if part.len() >= 128 {
                    bytes.push(part.len() as u8 | 128);
                }
                bytes.push((part.len() >> (if part.len() >= 128 { 7 } else { 0 })) as u8);
                bytes.extend_from_slice(part);
            }
            bytes
        };
        let long = "é".repeat(100);
        let texts = ["a", "", "é", long.as_str(), "日本", long.as_str(), "z"];
        let bytes = strings(&texts.map(str::as_bytes));
        assert_eq!(Reader::new(&bytes, DecodeProfile::Standard).unwrap().constants.strings, texts);
        for (parts, offset) in [
            (&[&b"a"[..], b"\xc3", b"\xa9"][..], 10),
            (&[b"\xc3\xa9", b"\xa9"], 11),
            (&[long.as_bytes(), b"ok", b"\xe6\x97"], 213),
        ] {
            let e = Reader::new(&strings(parts), DecodeProfile::Standard).err().unwrap();
            assert_eq!((e.message.as_str(), e.offset), ("bad utf8", offset));
        }
        let mut cut = strings(&[b"a", b"bcd"]);
        cut.pop();
        let e = Reader::new(&cut, DecodeProfile::Standard).err().unwrap();
        assert_eq!((e.message.as_str(), e.offset), ("string past end", 10));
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
