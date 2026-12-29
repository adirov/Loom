use crate::binary::Constants;
use crate::model::{StringId, TableRange, Value};
use crate::number;
use std::borrow::Cow;

use crate::session::{Amounts, same_bytes};
pub(crate) mod lazy;
mod shapes;
mod sweep;
pub(crate) use lazy::{
    CHUNK_ROWS, CHUNKED, LAZY_BASE, LazyBacking, LazyChunk, MAX_CHUNKS, MAX_LOCAL, is_lazy,
    lazy_id, lazy_parts,
};
pub(crate) use sweep::Sweep;

pub const STRING_BYTES: usize = 1 << 20;
pub const VALUE_NODES: usize = 1 << 20;
pub const VALUE_DEPTH: usize = 32;
pub const STATE_BYTES: usize = 16 << 20;
const APP_ARENA_BYTES: usize = 64 << 20;
pub const COLLECTION_LIMIT: usize = 100_000;
pub(crate) const DYNAMIC: u32 = 1 << 31;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidReference,
    Limit(&'static str),
    Unsupported(&'static str),
    Builtin(u8),
    UnboundFunction(u32),
    MissingReply(u32),
    AccessDenied,
    PageFault,
}

pub type Result<T> = std::result::Result<T, Error>;

const KNOWN_ORDERS: usize = 16;

struct KnownOrder {
    packed: Box<str>,
    ends: Box<[u32]>,
    order: Box<[usize]>,
    dest: Box<[u16]>,
    shape: Option<TableRange>,
    used: u64,
    made: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct Known {
    at: usize,
    made: u64,
}

impl KnownOrder {
    #[inline]
    fn name(&self, i: usize) -> Option<&[u8]> {
        let start = if i == 0 { 0 } else { *self.ends.get(i - 1)? };
        self.packed.as_bytes().get(start as usize..*self.ends.get(i)? as usize)
    }

    #[inline]
    fn matches<'s>(&self, names: impl ExactSizeIterator<Item = &'s str>) -> bool {
        if self.ends.len() != names.len() {
            return false;
        }
        let packed = self.packed.as_bytes();
        let mut start = 0usize;
        for (&end, name) in self.ends.iter().zip(names) {
            let end = end as usize;
            if !same_bytes(&packed[start..end], name.as_bytes()) {
                return false;
            }
            start = end;
        }
        true
    }
}

#[derive(Default)]
struct KnownOrders {
    known: Vec<KnownOrder>,
    seen: [u64; KNOWN_ORDERS],
    by_len: [u8; 32],
    next: usize,
    last: usize,
    clock: u64,
    made: u64,
    keys: Vec<StringId>,
    items: Vec<Value>,
}

impl KnownOrders {
    #[inline(always)]
    fn note_last(&mut self, idx: usize, len: usize) {
        self.last = idx;
        if len < self.by_len.len() {
            self.by_len[len] = (idx + 1) as u8;
        }
    }

    #[inline]
    fn position<'s>(&self, names: impl ExactSizeIterator<Item = &'s str> + Clone) -> Option<usize> {
        let len = names.len();
        let hinted = if len < self.by_len.len() {
            let slot = self.by_len[len];
            if slot > 0 {
                let idx = (slot - 1) as usize;
                if let Some(known) = self.known.get(idx)
                    && known.matches(names.clone())
                {
                    return Some(idx);
                }
                Some(idx)
            } else {
                None
            }
        } else {
            None
        };
        if hinted != Some(self.last)
            && let Some(recent) = self.known.get(self.last)
            && recent.matches(names.clone())
        {
            return Some(self.last);
        }
        self.known
            .iter()
            .enumerate()
            .find(|&(idx, known)| {
                idx != self.last && hinted != Some(idx) && known.matches(names.clone())
            })
            .map(|(idx, _)| idx)
    }
}

#[derive(Clone, Copy)]
struct FieldSlot {
    keys_start: u32,
    pos: u32,
}

const EMPTY_FIELD_SLOT: FieldSlot = FieldSlot {
    keys_start: u32::MAX,
    pos: u32::MAX,
};

const FIELD_CACHE_WAYS: usize = 4;

pub(crate) fn room<T>(table: &mut Vec<T>, more: usize) {
    if table.capacity() - table.len() < more {
        table.reserve_exact(more.max(table.len() / 8).max(64));
    }
}

fn text_room(text: &mut String, more: usize) {
    if text.capacity() - text.len() < more {
        text.reserve_exact(more.max(text.len() / 8).max(256));
    }
}

const SAMPLED_ROWS: usize = 64;
const HELD_BYTES: usize = 1 << 20;

impl Amounts {
    fn add(&mut self, value: crate::session::Input<'_>, depth: usize) {
        use crate::session::Input;
        if depth > VALUE_DEPTH {
            return;
        }
        match value {
            Input::List(items) => {
                self.values += items.len();
                for &item in items {
                    self.add(item, depth + 1);
                }
            }
            Input::Record(fields) => {
                self.values += fields.len();
                self.records += 1;
                for &(_, item) in fields {
                    self.add(item, depth + 1);
                }
            }
            Input::Text(text) if !text.is_empty() => {
                self.texts += 1;
                self.bytes += text.len();
            }
            Input::Rows(rows) => self.values += rows.count(),
            _ => {}
        }
    }
}

#[derive(Default)]
struct Copies {
    source: usize,
    records: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct Arena {
    copies: Copies,
    pub(crate) rewinds: u64,
    builds: u64,
    building: Option<u64>,
    held: Option<ArenaMark>,
    spare: usize,
    orders: KnownOrders,
    shapes: shapes::Shapes,
    field_cache: Vec<[FieldSlot; FIELD_CACHE_WAYS]>,
    pub(crate) pending: Vec<Value>,
    moved: Vec<u32>,
    pub(crate) app: bool,
    pub(crate) string_field: Option<(StringId, u8, Value)>,
    empty_string: Option<u32>,
    pub(crate) forms: Option<std::sync::Arc<crate::builtins::canonical::Forms>>,
    pub(crate) spans: crate::span_storage::SpanStorage,
    chunks: Vec<LazyChunk>,
    list_slack: Option<(u32, u32)>,
    mutated_old_lists: Vec<u32>,
    text: String,
    ends: Vec<u32>,
    items: Vec<Value>,
    keys: Vec<StringId>,
    records: Vec<(TableRange, TableRange)>,
    bytes: usize,
    sweep_scratch: Option<Box<sweep::SweepScratch>>,
}

impl Arena {
    pub(crate) fn has_lazy_rows(&self) -> bool {
        self.app && !self.chunks.is_empty()
    }

    pub(crate) fn with_row_items(items: Vec<Value>) -> Self {
        Self { items, ..Self::default() }
    }

    pub(crate) fn release_row_items(&mut self) -> Vec<Value> {
        lazy::release_chunk_buffers(&mut self.chunks);
        if self.items.capacity() * size_of::<Value>() > 256 * 1024 {
            return Vec::new();
        }
        self.items.clear();
        std::mem::take(&mut self.items)
    }

    pub(crate) fn limit(&self) -> usize {
        if self.app {
            APP_ARENA_BYTES
        } else {
            STATE_BYTES
        }
    }

    pub(crate) fn charge(&mut self, size: usize) -> Result<()> {
        if size > self.limit() - self.bytes {
            return Err(Error::Limit("value arena"));
        }
        self.bytes += size;
        Ok(())
    }

    pub(crate) fn string(&mut self, text: String) -> Result<Value> {
        self.push_text(&text)
    }

    pub(crate) fn push_text(&mut self, text: &str) -> Result<Value> {
        if text.len() > STRING_BYTES {
            return Ok(Value::Null);
        }
        self.charge(text.len() + size_of::<u32>())?;
        if text.is_empty() {
            if let Some(id) = self.empty_string {
                return Ok(Value::String(StringId(DYNAMIC | id)));
            }
            let idx = self.ends.len() as u32;
            room(&mut self.ends, 1);
            self.ends.push(self.text.len() as u32);
            self.empty_string = Some(idx);
            return Ok(Value::String(StringId(DYNAMIC | idx)));
        }
        if text.len() >= size_of::<Value>() && !self.ends.is_empty() {
            let last = self.ends.len() - 1;
            let start = if last == 0 {
                0
            } else {
                self.ends[last - 1] as usize
            };
            if self.text.len() - start == text.len() && &self.text[start..] == text {
                return Ok(Value::String(StringId(DYNAMIC | last as u32)));
            }
        }
        let id = StringId(DYNAMIC | self.ends.len() as u32);
        text_room(&mut self.text, text.len());
        self.text.push_str(text);
        room(&mut self.ends, 1);
        self.ends.push(self.text.len() as u32);
        Ok(Value::String(id))
    }

    pub(crate) fn tail(&mut self, more: usize) -> &mut String {
        text_room(&mut self.text, more);
        &mut self.text
    }

    pub(crate) fn written(&mut self, write: impl FnOnce(&mut Self) -> Result<()>) -> Result<Value> {
        let start = self.text.len();
        let made = write(self).and_then(|()| self.keep_written(start));
        if !matches!(made, Ok(Value::String(_))) {
            self.text.truncate(start);
        }
        made
    }

    fn keep_written(&mut self, start: usize) -> Result<Value> {
        let size = self.text.len() - start;
        if size > STRING_BYTES {
            return Ok(Value::Null);
        }
        if size == 0 {
            return self.push_text("");
        }
        self.charge(size + size_of::<u32>())?;
        if size >= size_of::<Value>()
            && let Some(last) = self.ends.len().checked_sub(1)
        {
            let before = if last == 0 { 0 } else { self.ends[last - 1] as usize };
            if start - before == size && self.text[before..start] == self.text[start..] {
                self.text.truncate(start);
                return Ok(Value::String(StringId(DYNAMIC | last as u32)));
            }
        }
        let id = StringId(DYNAMIC | self.ends.len() as u32);
        room(&mut self.ends, 1);
        self.ends.push(self.text.len() as u32);
        Ok(Value::String(id))
    }

    pub(crate) fn write(&mut self, constants: &Constants<'_>, value: Value) -> Result<()> {
        if let Some(whole) = whole(value) {
            push_int(self.tail(20), whole);
            return Ok(());
        }
        match value {
            Value::Null => (),
            Value::String(id) => {
                if let Some((from, to)) = self.dynamic_str_span(id) {
                    self.tail(to - from).extend_from_within(from..to);
                } else {
                    let text = if id.0 < DYNAMIC {
                        constants.string(id)
                    } else if is_lazy(id.0) {
                        let (chunk_idx, local) = lazy_parts(id.0);
                        self.chunks.get(chunk_idx).and_then(|chunk| chunk.string(chunk_idx, local).ok())
                    } else {
                        None
                    };
                    let text = text.ok_or(Error::InvalidReference)?;
                    text_room(&mut self.text, text.len());
                    self.text.push_str(text);
                }
            }
            _ => {
                let text = Values { constants, arena: self }.text(value)?;
                self.tail(text.len()).push_str(&text);
            }
        }
        Ok(())
    }

    pub(crate) fn reserve_rows(&mut self, rows: &[crate::session::Input<'_>]) {
        if !self.items.is_empty() {
            return;
        }
        let mut all = Amounts::default();
        let step = rows.len().div_ceil(SAMPLED_ROWS);
        for &row in rows.iter().step_by(step) {
            all.add(row, 0);
        }
        let sampled = rows.len().div_ceil(step);
        for count in [&mut all.values, &mut all.records, &mut all.texts, &mut all.bytes] {
            *count = (*count as u64 * rows.len() as u64 / sampled as u64) as usize;
        }
        self.reserve(&all, rows.len());
    }

    pub(crate) fn reserve(&mut self, all: &Amounts, rows: usize) {
        if !self.items.is_empty() {
            return;
        }
        let grown = |count: usize| count.saturating_add(count / 8);
        let room = self.limit() - self.bytes;
        let slots = room / size_of::<Value>();
        let records = grown(all.records).min(slots / 2);
        let items = grown(all.values.saturating_add(rows));
        self.items.reserve_exact(items.min(slots - records));
        self.records.reserve_exact(records);
        if self.text.is_empty() {
            self.text.reserve_exact(grown(all.bytes).min(room));
        }
        if self.ends.is_empty() {
            self.ends.reserve_exact(grown(all.texts).min(room / size_of::<u32>()));
        }
    }

    pub(crate) fn import_plain(
        &mut self,
        count: usize,
        next: impl FnMut() -> Option<Value>,
    ) -> Result<Option<Value>> {
        let size = count * size_of::<Value>();
        self.charge(size)?;
        let start = self.items.len();
        room(&mut self.items, count);
        self.items.extend(std::iter::from_fn(next).take(count));
        if self.items.len() - start < count {
            self.items.truncate(start);
            self.bytes -= size;
            return Ok(None);
        }
        Ok(Some(Value::List(TableRange {
            start: DYNAMIC | start as u32,
            count: count as u32,
        })))
    }

    pub(crate) fn known_record(&self, count: usize, first: &[u8]) -> Option<Known> {
        let fits = |known: &KnownOrder| {
            count <= 32
                && known.dest.len() == count
                && known.shape.is_some()
                && known.name(0).is_some_and(|name| same_bytes(name, first))
        };
        let orders = &self.orders;
        let at = if orders.known.get(orders.last).is_some_and(fits) {
            orders.last
        } else {
            orders.known.iter().position(fits)?
        };
        Some(Known {
            at,
            made: orders.known[at].made,
        })
    }

    #[inline]
    pub(crate) fn known_place(&self, known: Known, i: usize, name: &[u8]) -> Option<usize> {
        let order = self.orders.known.get(known.at)?;
        (order.made == known.made && same_bytes(order.name(i)?, name))
            .then(|| order.dest[i].into())
    }

    pub(crate) fn known_made(&mut self, known: Known, fields: &[Value]) -> Result<Option<Value>> {
        let orders = &mut self.orders;
        let order = orders.known.get_mut(known.at);
        let Some(order) = order.filter(|order| order.made == known.made) else {
            return Ok(None);
        };
        let Some(shape) = order.shape else {
            return Ok(None);
        };
        orders.clock += 1;
        order.used = orders.clock;
        orders.last = known.at;
        self.charge(size_of::<(TableRange, TableRange)>() + size_of_val(fields))?;
        Ok(Some(self.push_record_slice(shape, fields)))
    }

    #[inline]
    pub(crate) fn empty_list(&self) -> Value {
        Value::List(TableRange {
            start: DYNAMIC | self.items.len() as u32,
            count: 0,
        })
    }

    #[inline]
    pub(crate) fn push_record_slice(&mut self, shape: TableRange, values: &[Value]) -> Value {
        let start = self.items.len() as u32;
        room(&mut self.items, values.len());
        self.items.extend_from_slice(values);
        let id = DYNAMIC | self.records.len() as u32;
        room(&mut self.records, 1);
        self.records.push((
            shape,
            TableRange {
                start,
                count: values.len() as u32,
            },
        ));
        Value::Record(id)
    }

    pub(crate) fn import_items(
        &mut self,
        shape: Option<TableRange>,
        count: usize,
        mut item: impl FnMut(&mut Self, usize) -> Result<Value>,
    ) -> Result<Value> {
        if count > COLLECTION_LIMIT {
            return Err(Error::Limit("input value"));
        }
        self.charge(count * size_of::<Value>())?;
        let start = self.items.len();
        room(&mut self.items, count);
        self.items.resize(start + count, Value::Null);
        for i in 0..count {
            let value = item(self, i)?;
            self.items[start + i] = value;
        }
        let range = TableRange {
            start: start as u32,
            count: count as u32,
        };
        if let Some(shape) = shape {
            self.charge(size_of::<(TableRange, TableRange)>())?;
            let id = DYNAMIC | self.records.len() as u32;
            room(&mut self.records, 1);
            self.records.push((shape, range));
            Ok(Value::Record(id))
        } else {
            Ok(Value::List(TableRange {
                start: DYNAMIC | range.start,
                ..range
            }))
        }
    }

    pub(crate) fn list(&mut self, items: &[Value]) -> Result<Value> {
        if items.len() > COLLECTION_LIMIT {
            return Ok(Value::Null);
        }
        self.charge(size_of_val(items))?;
        let start = DYNAMIC | self.items.len() as u32;
        room(&mut self.items, items.len());
        self.items.extend_from_slice(items);
        Ok(Value::List(TableRange {
            start,
            count: items.len() as u32,
        }))
    }

    pub(crate) fn clone_list_with_slack(
        &mut self,
        constants: &Constants<'_>,
        range: TableRange,
        slack: usize,
    ) -> Result<(Value, usize)> {
        let count = range.count as usize;
        if count > COLLECTION_LIMIT {
            return Err(Error::Limit("list"));
        }
        let slack = slack.min(COLLECTION_LIMIT - count);
        self.charge(count * size_of::<Value>())?;
        let dst = self.items.len();
        room(&mut self.items, count + slack);
        if range.start >= LAZY_BASE {
            let (chunk_idx, local) = lazy_parts(range.start);
            let chunk = self.chunks.get(chunk_idx).ok_or(Error::InvalidReference)?;
            let src = chunk.list(chunk_idx, local, count)?;
            self.items.extend_from_slice(src);
        } else if range.start >= DYNAMIC {
            let src = (range.start - DYNAMIC) as usize;
            let end = src
                .checked_add(count)
                .filter(|&end| end <= self.items.len())
                .ok_or(Error::InvalidReference)?;
            self.items.extend_from_within(src..end);
        } else {
            let src = constants.list(range).ok_or(Error::InvalidReference)?;
            self.items.extend_from_slice(src);
        }
        let start = DYNAMIC | dst as u32;
        if slack > 0 {
            self.items.resize(dst + count + slack, Value::Null);
            self.list_slack = Some((start, (count + slack) as u32));
        }
        Ok((
            Value::List(TableRange {
                start,
                count: range.count,
            }),
            dst,
        ))
    }

    pub(crate) fn reversed_list(
        &mut self,
        constants: &Constants<'_>,
        range: TableRange,
    ) -> Result<Value> {
        let (copy, start) = self.clone_list_with_slack(constants, range, 0)?;
        self.items[start..].reverse();
        Ok(copy)
    }

    #[inline]
    pub(crate) fn list_append_room(&self, range: TableRange) -> usize {
        if let Some((start, cap)) = self.list_slack
            && start == range.start
            && cap >= range.count
        {
            (cap - range.count) as usize
        } else {
            0
        }
    }

    #[inline]
    pub(crate) fn list_item(&self, start: usize, index: usize) -> Value {
        self.items[start + index]
    }

    #[inline]
    pub(crate) fn set_list_item(&mut self, start: usize, index: usize, value: Value) {
        self.items[start + index] = value;
    }

    pub(crate) fn record(
        &mut self,
        constants: &Constants<'_>,
        keys: &[StringId],
        values: &[Value],
    ) -> Result<Value> {
        if keys.len() != values.len() || keys.len() > COLLECTION_LIMIT {
            return Err(Error::InvalidReference);
        }
        const SMALL: usize = 16;
        let view = Values {
            constants,
            arena: self,
        };
        if keys.len() <= SMALL {
            let mut fields = [("", 0); SMALL];
            let fields = &mut fields[..keys.len()];
            for (i, &key) in keys.iter().enumerate() {
                let name = view.string(key)?;
                if !name.is_ascii() {
                    return self.record_by_name(constants, keys, values);
                }
                fields[i] = (name, i);
            }
            fields.sort_unstable_by_key(|&(name, _)| name);
            if fields.windows(2).all(|pair| pair[0].0 != pair[1].0) {
                let mut ordered = [StringId(0); SMALL];
                let mut items = [Value::Null; SMALL];
                for (to, &(_, from)) in fields.iter().enumerate() {
                    ordered[to] = keys[from];
                    items[to] = values[from];
                }
                return self.record_ordered(
                    constants,
                    &ordered[..keys.len()],
                    &items[..keys.len()],
                );
            }
        }
        self.record_by_name(constants, keys, values)
    }

    fn record_by_name(
        &mut self,
        constants: &Constants<'_>,
        keys: &[StringId],
        values: &[Value],
    ) -> Result<Value> {
        let view = Values {
            constants,
            arena: self,
        };
        let mut fields = std::collections::BTreeMap::new();
        for (&key, &value) in keys.iter().zip(values) {
            let name = view.key(key)?;
            fields
                .entry(name)
                .and_modify(|pair: &mut (StringId, Value)| pair.1 = value)
                .or_insert((key, value));
        }
        let (keys, values): (Vec<_>, Vec<_>) = fields.into_values().unzip();
        self.record_ordered(constants, &keys, &values)
    }

    pub(crate) fn record_named<'s>(
        &mut self,
        constants: &Constants<'_>,
        keys: &[StringId],
        values: &[Value],
        names: impl ExactSizeIterator<Item = &'s str> + Clone,
    ) -> Result<Value> {
        let found = self.orders.position(names.clone());
        let Some(found) = found else {
            let made = self.record(constants, keys, values)?;
            self.learn_order(names);
            return Ok(made);
        };
        self.orders.clock += 1;
        self.orders.note_last(found, keys.len());
        let known = &mut self.orders.known[found];
        known.used = self.orders.clock;
        if known.order.len() != keys.len() {
            return self.record(constants, keys, values);
        }
        let mut ordered = std::mem::take(&mut self.orders.keys);
        let mut items = std::mem::take(&mut self.orders.items);
        ordered.clear();
        ordered.extend(known.order.iter().map(|&at| keys[at]));
        items.clear();
        items.extend(known.order.iter().map(|&at| values[at]));
        let made = self.record_ordered(constants, &ordered, &items);
        self.orders.keys = ordered;
        self.orders.items = items;
        if made.is_ok() {
            self.orders.known[found].shape = self.records.last().map(|&(shape, _)| shape);
        }
        made
    }

    #[inline]
    pub(crate) fn known_direct<'s>(
        &mut self,
        names: impl ExactSizeIterator<Item = &'s str> + Clone,
    ) -> Option<(TableRange, [u16; 32], usize)> {
        if self.orders.known.is_empty() {
            return None;
        }
        let found = self.orders.position(names)?;
        let known = &mut self.orders.known[found];
        let count = known.dest.len();
        if count == 0 || count > 32 || count != known.ends.len() {
            return None;
        }
        let shape = known.shape?;
        self.orders.clock += 1;
        known.used = self.orders.clock;
        let mut dest = [0u16; 32];
        dest[..count].copy_from_slice(&known.dest);
        self.orders.note_last(found, count);
        Some((shape, dest, count))
    }

    pub(crate) fn record_kept<'s>(
        &mut self,
        names: impl ExactSizeIterator<Item = &'s str> + Clone,
        from: usize,
    ) -> Result<Option<Value>> {
        let Some(found) = self.orders.position(names) else {
            return Ok(None);
        };
        let known = &self.orders.known[found];
        let count = self.pending.len() - from;
        let Some(shape) = known.shape.filter(|_| known.order.len() == count) else {
            return Ok(None);
        };
        let size = size_of::<(TableRange, TableRange)>() + count * size_of::<Value>();
        if let Err(error) = self.charge(size) {
            self.pending.truncate(from);
            return Err(error);
        }
        self.orders.clock += 1;
        self.orders.note_last(found, count);
        let known = &mut self.orders.known[found];
        known.used = self.orders.clock;
        let values = TableRange {
            start: self.items.len() as u32,
            count: shape.count,
        };
        let pending = &self.pending[from..];
        room(&mut self.items, known.order.len());
        self.items.extend(known.order.iter().map(|&at| pending[at]));
        self.pending.truncate(from);
        let id = DYNAMIC | self.records.len() as u32;
        room(&mut self.records, 1);
        self.records.push((shape, values));
        Ok(Some(Value::Record(id)))
    }

    pub(crate) fn learn_kept<'s>(
        &mut self,
        shape: TableRange,
        names: impl ExactSizeIterator<Item = &'s str> + Clone,
    ) {
        if self.orders.position(names.clone()).is_none() {
            self.learn_order(names.clone());
        }
        if let Some(found) = self.orders.position(names) {
            let known = &mut self.orders.known[found];
            if !known.order.is_empty() {
                known.shape = Some(shape);
            }
        }
    }

    fn learn_order<'s>(&mut self, names: impl ExactSizeIterator<Item = &'s str> + Clone) {
        let mut mark = 0xcbf2_9ce4_8422_2325u64;
        for name in names.clone() {
            for &byte in name.as_bytes().iter().chain(&[0xff]) {
                mark = (mark ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
        let orders = &mut self.orders;
        if !orders.seen.contains(&mark) {
            orders.seen[orders.next] = mark;
            orders.next = (orders.next + 1) % KNOWN_ORDERS;
            return;
        }
        orders.made += 1;
        let names: Vec<&str> = names.collect();
        let mut order: Vec<usize> = (0..names.len()).collect();
        order.sort_by(|&a, &b| names[a].cmp(names[b]));
        if !names.iter().all(|name| name.is_ascii())
            || order
                .windows(2)
                .any(|pair| names[pair[0]] == names[pair[1]])
        {
            order.clear();
        }
        let mut dest = Vec::new();
        if !order.is_empty() && order.len() <= u16::MAX as usize {
            dest.resize(order.len(), 0);
            for (sorted_pos, &input_pos) in order.iter().enumerate() {
                dest[input_pos] = sorted_pos as u16;
            }
        }
        let total_len: usize = names.iter().map(|n| n.len()).sum();
        let mut packed = String::with_capacity(total_len);
        let mut ends = Vec::with_capacity(names.len());
        for &name in &names {
            packed.push_str(name);
            ends.push(packed.len() as u32);
        }
        let learnt = KnownOrder {
            packed: packed.into_boxed_str(),
            ends: ends.into_boxed_slice(),
            order: order.into_boxed_slice(),
            dest: dest.into_boxed_slice(),
            shape: None,
            used: orders.clock,
            made: orders.made,
        };
        if orders.known.len() < KNOWN_ORDERS {
            orders.last = orders.known.len();
            orders.known.push(learnt);
        } else if let Some((idx, oldest)) = orders
            .known
            .iter_mut()
            .enumerate()
            .min_by_key(|(_, known)| known.used)
        {
            *oldest = learnt;
            orders.last = idx;
        }
    }

    pub(crate) fn shared_shape<'s>(
        &self,
        constants: &Constants<'_>,
        names: impl ExactSizeIterator<Item = Result<&'s str>>,
    ) -> Result<Option<TableRange>> {
        let Some(&(range, _)) = self.records.last() else {
            return Ok(None);
        };
        if range.count as usize != names.len() {
            return Ok(None);
        }
        range.slice(&self.keys).ok_or(Error::InvalidReference)?;
        Ok(self.has_names(constants, range, names)?.then_some(range))
    }

    pub(crate) fn forget_moves(&mut self) {
        self.moved = Default::default();
        self.copies = Default::default();
    }

    pub(crate) fn share_copies_of(&mut self, source: &Self) {
        self.copies = Copies {
            source: std::ptr::from_ref(source).addr(),
            records: vec![u32::MAX; source.records.len()],
        };
    }

    fn copy_of(&self, source: &Self, record: u32) -> Option<u32> {
        (record < LAZY_BASE && self.copies.source == std::ptr::from_ref(source).addr())
            .then(|| self.copies.records.get((record - DYNAMIC) as usize))
            .flatten()
            .copied()
            .filter(|&copy| copy != u32::MAX)
    }

    fn has_names<'s>(
        &self,
        constants: &Constants<'_>,
        shape: TableRange,
        names: impl ExactSizeIterator<Item = Result<&'s str>>,
    ) -> Result<bool> {
        let Some(keys) = shape.slice(&self.keys) else {
            return Ok(false);
        };
        if keys.len() != names.len() {
            return Ok(false);
        }
        let view = Values {
            constants,
            arena: self,
        };
        for (&key, name) in keys.iter().zip(names) {
            if view.string(key)? != name? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn record_ordered(
        &mut self,
        constants: &Constants<'_>,
        keys: &[StringId],
        items: &[Value],
    ) -> Result<Value> {
        if keys.len() != items.len() || keys.len() > COLLECTION_LIMIT {
            return Err(Error::InvalidReference);
        }
        if let Some(shape) = self.recent_shape(keys) {
            return self.shaped(shape, items);
        }
        let view = Values {
            constants,
            arena: self,
        };
        for &key in keys {
            view.string(key)?;
        }
        if let Some(shape) = self.shared_shape(constants, keys.iter().map(|&id| view.string(id)))? {
            return self.shaped(shape, items);
        }
        self.charge(size_of_val(keys))?;
        let shape = TableRange {
            start: self.keys.len() as u32,
            count: keys.len() as u32,
        };
        self.keys.extend_from_slice(keys);
        self.shapes.learn(shape);
        self.shaped(shape, items)
    }

    pub(crate) fn with_field(&mut self, id: u32, at: usize, value: Value) -> Result<Value> {
        if is_lazy(id) {
            return self.with_lazy_field(id, at, value);
        }
        let known = id.checked_sub(DYNAMIC).and_then(|id| self.records.get(id as usize));
        let &(shape, fields) = known.ok_or(Error::InvalidReference)?;
        let mut fields = fields.slice(&self.items).ok_or(Error::InvalidReference)?.to_vec();
        *fields.get_mut(at).ok_or(Error::InvalidReference)? = value;
        self.shaped(shape, &fields)
    }

    fn with_lazy_field(&mut self, id: u32, at: usize, value: Value) -> Result<Value> {
        let (chunk_idx, local) = lazy_parts(id);
        let (keys_range, mut fields, copied_keys) = {
            let chunk = self.chunks.get(chunk_idx).ok_or(Error::InvalidReference)?;
            let data = chunk.data(chunk_idx);
            let &(keys_range, vals_range) = data.records.get(local).ok_or(Error::InvalidReference)?;
            let fields = vals_range
                .slice(&data.items)
                .ok_or(Error::InvalidReference)?
                .to_vec();
            let copied_keys = if keys_range.start >= CHUNKED {
                let raw = TableRange {
                    start: keys_range.start - CHUNKED,
                    ..keys_range
                }
                .slice(&data.keys)
                .ok_or(Error::InvalidReference)?;
                let mut owned = Vec::with_capacity(raw.len());
                for &k in raw {
                    if is_lazy(k.0) {
                        let (kc, kl) = lazy_parts(k.0);
                        let s = self
                            .chunks
                            .get(kc)
                            .ok_or(Error::InvalidReference)?
                            .string(kc, kl)?;
                        owned.push(s.to_owned());
                    } else {
                        owned.push(String::new());
                    }
                }
                Some((raw.to_vec(), owned))
            } else {
                None
            };
            (keys_range, fields, copied_keys)
        };
        *fields.get_mut(at).ok_or(Error::InvalidReference)? = value;
        if let Some((raw, owned)) = copied_keys {
            let mut keys = Vec::with_capacity(raw.len());
            for (k, s) in raw.into_iter().zip(owned) {
                if is_lazy(k.0) {
                    let Value::String(sid) = self.push_text(&s)? else {
                        return Err(Error::InvalidReference);
                    };
                    keys.push(sid);
                } else {
                    keys.push(k);
                }
            }
            if let Some(shape) = self.recent_shape(&keys) {
                return self.shaped(shape, &fields);
            }
            self.charge(size_of_val(keys.as_slice()))?;
            let shape = TableRange {
                start: self.keys.len() as u32,
                count: keys.len() as u32,
            };
            self.keys.extend_from_slice(&keys);
            self.shapes.learn(shape);
            return self.shaped(shape, &fields);
        }
        self.shaped(keys_range, &fields)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_lazy_rows(
        &mut self,
        constants: &Constants<'_>,
        data: std::sync::Arc<lazy::CompactData>,
        chunks: &[(u32, u16)],
        shape_names: &[&str],
        input_for_sorted: [u8; 32],
        sorted_for_input: [u8; 32],
        sorted_input: bool,
        arena_charge: usize,
    ) -> Result<Option<Value>> {
        if self.chunks.len() + chunks.len() > MAX_CHUNKS {
            return Ok(None);
        }
        let mark = self.mark();
        let outcome = (|| -> Result<Value> {
            let shape = if let Some(shape) =
                self.shared_shape(constants, shape_names.iter().map(|&name| Ok(name)))?
            {
                shape
            } else {
                let mut keys = Vec::with_capacity(shape_names.len());
                for &name in shape_names {
                    let Value::String(sid) = self.push_text(name)? else {
                        return Err(Error::Limit("input value"));
                    };
                    keys.push(sid);
                }
                self.charge(size_of_val(keys.as_slice()))?;
                let shape = TableRange {
                    start: self.keys.len() as u32,
                    count: keys.len() as u32,
                };
                self.keys.extend_from_slice(&keys);
                self.shapes.learn(shape);
                shape
            };
            self.charge(arena_charge)?;
            let count = data.snapshot.as_ref().map_or(data.offsets.len(), |s| s.count);
            let backing = std::sync::Arc::new(LazyBacking {
                data,
                shape,
                field_count: shape_names.len() as u16,
                input_for_sorted,
                sorted_for_input,
                sorted_input,
            });
            let first_chunk = self.chunks.len();
            self.chunks.reserve(chunks.len());
            for &(first_row, row_count) in chunks {
                self.chunks
                    .push(LazyChunk::new(backing.clone(), first_row, row_count));
            }
            let list_start = self.items.len();
            let slack = if count >= 64 { 128 } else { 16 }.min(COLLECTION_LIMIT - count);
            room(&mut self.items, count + slack);
            for (i, &(_, row_count)) in chunks.iter().enumerate() {
                let chunk_idx = first_chunk + i;
                for r in 0..row_count as usize {
                    self.items.push(Value::Record(lazy_id(chunk_idx, r)));
                }
            }
            let start = DYNAMIC | list_start as u32;
            if slack > 0 {
                self.items.resize(list_start + count + slack, Value::Null);
                self.list_slack = Some((start, (count + slack) as u32));
            }
            Ok(Value::List(TableRange {
                start,
                count: count as u32,
            }))
        })();
        match outcome {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                self.rewind(mark);
                Err(error)
            }
        }
    }

    pub(crate) fn shaped(&mut self, shape: TableRange, items: &[Value]) -> Result<Value> {
        if shape.count as usize != items.len() || shape.slice(&self.keys).is_none() {
            return Err(Error::InvalidReference);
        }
        self.charge(size_of::<(TableRange, TableRange)>() + size_of_val(items))?;
        let values = TableRange {
            start: self.items.len() as u32,
            count: shape.count,
        };
        room(&mut self.items, items.len());
        self.items.extend_from_slice(items);
        let id = DYNAMIC | self.records.len() as u32;
        room(&mut self.records, 1);
        self.records.push((shape, values));
        Ok(Value::Record(id))
    }
}

#[derive(Clone, Copy)]
pub struct Values<'a> {
    pub(crate) constants: &'a Constants<'a>,
    pub(crate) arena: &'a Arena,
}

impl<'a> Values<'a> {
    #[inline]
    pub fn string(self, id: StringId) -> Result<&'a str> {
        self.known_string(id).ok_or(Error::InvalidReference)
    }

    #[inline]
    pub(crate) fn string_size(self, id: StringId) -> Result<usize> {
        match self.arena.dynamic_str_span(id) {
            Some((start, end)) => Ok(end - start),
            None => Ok(self.string(id)?.len()),
        }
    }

    fn known_string(self, id: StringId) -> Option<&'a str> {
        if id.0 < DYNAMIC {
            return self.constants.string(id);
        }
        if is_lazy(id.0) {
            let (chunk_idx, local) = lazy_parts(id.0);
            return self.arena.chunks.get(chunk_idx)?.string(chunk_idx, local).ok();
        }
        let i = (id.0 - DYNAMIC) as usize;
        let end = *self.arena.ends.get(i)?;
        let start = if i == 0 { 0 } else { self.arena.ends[i - 1] };
        self.arena.text.get(start as usize..end as usize)
    }

    pub(crate) fn canonical<'s>(self, text: &'s str) -> Result<Cow<'s, str>>
    where
        'a: 's,
    {
        if text.is_ascii() {
            return Ok(Cow::Borrowed(text));
        }
        match self.arena.forms.as_deref() {
            Some(forms) => Ok(forms.key(text)),
            None => Ok(loom_strings::canonical(text)),
        }
    }

    pub(crate) fn key(self, id: StringId) -> Result<Cow<'a, str>> {
        self.canonical(self.string(id)?)
    }

    pub fn list(self, range: TableRange) -> Result<&'a [Value]> {
        if range.start < DYNAMIC {
            return self.constants.list(range).ok_or(Error::InvalidReference);
        }
        if is_lazy(range.start) {
            let (chunk_idx, local) = lazy_parts(range.start);
            return self
                .arena
                .chunks
                .get(chunk_idx)
                .ok_or(Error::InvalidReference)?
                .list(chunk_idx, local, range.count as usize);
        }
        TableRange {
            start: range.start - DYNAMIC,
            ..range
        }
        .slice(&self.arena.items)
        .ok_or(Error::InvalidReference)
    }

    pub fn record(self, id: u32) -> Result<(&'a [StringId], &'a [Value])> {
        if id < DYNAMIC {
            return self.constants.record(id).ok_or(Error::InvalidReference);
        }
        if is_lazy(id) {
            let (chunk_idx, local) = lazy_parts(id);
            return self
                .arena
                .chunks
                .get(chunk_idx)
                .ok_or(Error::InvalidReference)?
                .record(chunk_idx, local, &self.arena.keys);
        }
        let (keys, values) = self
            .arena
            .records
            .get((id - DYNAMIC) as usize)
            .ok_or(Error::InvalidReference)?;
        Ok((
            keys.slice(&self.arena.keys)
                .ok_or(Error::InvalidReference)?,
            values
                .slice(&self.arena.items)
                .ok_or(Error::InvalidReference)?,
        ))
    }

    pub(crate) fn consumed(self, value: Value) -> Result<usize> {
        self.consumed_at_depth(value, VALUE_DEPTH)
    }

    pub(crate) fn consumed_at_depth(self, value: Value, depth: usize) -> Result<usize> {
        let mut remaining = VALUE_NODES - 1;
        Ok(if self.consume_children(value, &mut remaining, depth)? {
            VALUE_NODES - remaining
        } else {
            VALUE_NODES + 1
        })
    }

    fn consume_children(self, value: Value, remaining: &mut usize, depth: usize) -> Result<bool> {
        let items = match value {
            Value::List(range) => self.list(range)?,
            Value::Record(id) => self.record(id)?.1,
            _ => return Ok(true),
        };
        if items.is_empty() {
            return Ok(true);
        }
        if depth == 0 || items.len() > *remaining {
            return Ok(false);
        }
        *remaining -= items.len();
        for &child in items {
            if matches!(child, Value::List(_) | Value::Record(_))
                && !self.consume_children(child, remaining, depth - 1)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn truth(self, v: Value) -> Result<bool> {
        Ok(match v {
            Value::Null => false,
            Value::Bool(b) => b,
            Value::Int(i) => i != 0,
            Value::Double(d) => d != 0.0,
            Value::String(id) => !self.string(id)?.is_empty(),
            Value::List(range) => !self.list(range)?.is_empty(),
            Value::Record(id) => !self.record(id)?.0.is_empty(),
            Value::Spans(id) => {
                let spans = self.spans(id)?;
                !spans.plain || !self.string(spans.text)?.is_empty()
            }
        })
    }

    pub(crate) fn number(self, v: Value) -> loom_numbers::Number {
        v.scalar()
            .or_else(|| self.double(v).map(loom_numbers::Number::Double))
            .unwrap_or_default()
    }

    pub fn double(self, v: Value) -> Option<f64> {
        match v {
            Value::Int(i) => Some(i as f64),
            Value::Double(d) => Some(d),
            Value::Bool(b) => Some(u8::from(b) as f64),
            Value::String(id) => number::parse_double(self.string(id).ok()?),
            _ => None,
        }
    }

    pub fn integer(self, v: Value) -> Option<i64> {
        match v {
            Value::Int(i) => Some(i),
            Value::Double(d) if d.abs() < 9.2e18 => Some(d as i64),
            Value::Bool(b) => Some(i64::from(b)),
            Value::String(id) => number::parse_int(self.string(id).ok()?),
            _ => None,
        }
    }

    pub fn text(self, value: Value) -> Result<String> {
        let mut out = String::new();
        self.append(value, &mut out, 0)?;
        Ok(out)
    }

    pub(crate) fn write_text(self, value: Value, out: &mut String) -> Result<()> {
        out.clear();
        self.append(value, out, 0)
    }

    fn append(self, value: Value, out: &mut String, depth: usize) -> Result<()> {
        if depth > 128 {
            return Err(Error::Limit("value depth"));
        }
        if out.len() >= STRING_BYTES {
            return Ok(());
        }
        match value {
            Value::Null => (),
            Value::Bool(b) => emit(out, if b { "true" } else { "false" }),
            Value::Int(i) => emit(out, &i.to_string()),
            Value::Double(d) if d.trunc() == d && d.abs() < 9.2e18 => {
                emit(out, &(d as i64).to_string())
            }
            Value::Double(d) => emit(out, &number::double_text(d)),
            Value::String(id) => emit(out, self.string(id)?),
            Value::List(range) => {
                emit(out, "[");
                for (i, &item) in self.list(range)?.iter().enumerate() {
                    if out.len() >= STRING_BYTES {
                        break;
                    }
                    if i != 0 {
                        emit(out, ", ");
                    }
                    self.append(item, out, depth + 1)?;
                }
                emit(out, "]");
            }
            Value::Record(id) => {
                emit(out, "{");
                let (keys, values) = self.record(id)?;
                for (i, (&key, &item)) in keys.iter().zip(values).enumerate() {
                    if out.len() >= STRING_BYTES {
                        break;
                    }
                    if i != 0 {
                        emit(out, ", ");
                    }
                    emit(out, self.string(key)?);
                    emit(out, ": ");
                    self.append(item, out, depth + 1)?;
                }
                emit(out, "}");
            }
            Value::Spans(id) => emit(out, self.string(self.spans(id)?.text)?),
        }
        Ok(())
    }

    pub(crate) fn charge_state(self, v: Value, remaining: &mut usize, depth: usize) -> Result<()> {
        let limit = Error::Limit("state memory limit");
        if depth > VALUE_DEPTH {
            return Err(limit);
        }
        *remaining = remaining.checked_sub(16).ok_or(limit.clone())?;
        let items = match v {
            Value::String(id) => {
                *remaining = remaining.checked_sub(self.string(id)?.len()).ok_or(limit)?;
                return Ok(());
            }
            Value::List(range) => self.list(range)?,
            Value::Record(id) => {
                let (keys, values) = self.record(id)?;
                for &key in keys {
                    *remaining = remaining
                        .checked_sub(self.string(key)?.len())
                        .ok_or(limit.clone())?;
                }
                values
            }
            Value::Spans(id) => {
                let spans = self.spans(id)?;
                *remaining = remaining
                    .checked_sub(self.string(spans.text)?.len())
                    .ok_or(limit.clone())?;
                for run in spans.runs {
                    *remaining = remaining
                        .checked_sub(32 + run.attribute_bytes as usize)
                        .ok_or(limit.clone())?;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if items.len() > COLLECTION_LIMIT {
            return Err(limit);
        }
        for &item in items {
            if depth < VALUE_DEPTH && is_plain(item) {
                *remaining = remaining.checked_sub(16).ok_or(limit.clone())?;
            } else {
                self.charge_state(item, remaining, depth + 1)?;
            }
        }
        Ok(())
    }
}

fn is_plain(value: Value) -> bool {
    matches!(value, Value::Null | Value::Bool(_) | Value::Int(_) | Value::Double(_))
}

fn whole(value: Value) -> Option<i64> {
    match value {
        Value::Int(i) => Some(i),
        Value::Double(d) if d.trunc() == d && d.abs() < 9.2e18 => Some(d as i64),
        _ => None,
    }
}

pub(crate) fn push_int(out: &mut String, value: i64) {
    if value < 0 {
        out.push('-');
    }
    push_digits(out, value.unsigned_abs());
}

fn push_digits(out: &mut String, value: u64) {
    if value >= 10 {
        push_digits(out, value / 10);
    }
    out.push(char::from(b'0' + (value % 10) as u8));
}

fn emit(out: &mut String, s: &str) {
    let remaining = STRING_BYTES.saturating_sub(out.len());
    if s.len() <= remaining {
        out.push_str(s);
    } else if remaining > 0 {
        out.push_str(&String::from_utf8_lossy(&s.as_bytes()[..remaining]));
    }
}

impl Values<'_> {
    pub(crate) fn transfer(self, value: Value, into: &mut Arena, depth: usize) -> Result<Value> {
        if depth > 128 {
            return Err(Error::Limit("value depth"));
        }
        match value {
            Value::String(id) if id.0 >= DYNAMIC => into.push_text(self.string(id)?),
            Value::List(range) if range.start >= DYNAMIC => {
                let items = self.list(range)?;
                if depth < 128 && items.iter().all(|&item| is_plain(item)) {
                    return into.list(items);
                }
                let mut copies = Vec::with_capacity(items.len());
                for &item in items {
                    copies.push(self.transfer(item, into, depth + 1)?);
                }
                into.list(&copies)
            }
            Value::Record(id) if id >= DYNAMIC => {
                if let Some(copy) = into.copy_of(self.arena, id) {
                    return Ok(Value::Record(copy));
                }
                let made = self.transfer_record(id, into, depth)?;
                if !is_lazy(id)
                    && let Value::Record(copy) = made
                    && into.copies.source == std::ptr::from_ref(self.arena).addr()
                    && let Some(known) = into.copies.records.get_mut((id - DYNAMIC) as usize)
                {
                    *known = copy;
                }
                Ok(made)
            }
            Value::Spans(id) => self.transfer_spans(id, into, depth),
            v => Ok(v),
        }
    }

    fn transfer_record(self, id: u32, into: &mut Arena, depth: usize) -> Result<Value> {
        let (keys, items) = self.record(id)?;
        let mut few = [Value::Null; 32];
        let mut many = Vec::new();
        let copies = match few.get_mut(..items.len()) {
            Some(few) => few,
            None => {
                many.resize(items.len(), Value::Null);
                &mut many[..]
            }
        };
        for (copy, &item) in copies.iter_mut().zip(items) {
            *copy = self.transfer(item, into, depth + 1)?;
        }
        let items = &*copies;
        let names = keys.iter().map(|&key| self.string(key));
        if let Some(shape) = into.shared_shape(self.constants, names.clone())? {
            return into.shaped(shape, items);
        }
        let from_at = if !is_lazy(id) {
            let &(from, _) = self
                .arena
                .records
                .get((id - DYNAMIC) as usize)
                .ok_or(Error::InvalidReference)?;
            let at = from.start as usize;
            if let Some(&start) = into.moved.get(at) {
                let shape = TableRange {
                    start,
                    count: from.count,
                };
                if into.has_names(self.constants, shape, names)? {
                    return into.shaped(shape, items);
                }
            }
            Some(at)
        } else {
            None
        };
        let keys = keys
            .iter()
            .map(|&key| {
                let Value::String(key) =
                    self.transfer(Value::String(key), into, depth + 1)?
                else {
                    return Err(Error::InvalidReference);
                };
                Ok(key)
            })
            .collect::<Result<Vec<_>>>()?;
        let made = into.record_ordered(self.constants, &keys, items)?;
        if let Some(at) = from_at
            && let Some(&(shape, _)) = into.records.last()
        {
            if into.moved.len() <= at {
                into.moved
                    .resize(self.arena.keys.len().max(at + 1), u32::MAX);
            }
            into.moved[at] = shape.start;
        }
        Ok(made)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct ArenaMark {
    ends: usize,
    items: usize,
    keys: usize,
    records: usize,
    spans: (usize, usize),
    chunks: usize,
    bytes: usize,
}

impl Arena {
    pub(crate) fn compaction_threshold(&self) -> usize {
        self.bytes + ((self.limit() - self.bytes) / 2).min(STATE_BYTES / 4)
    }

    pub(crate) fn reserve_for(&mut self, old: &Self, mark: ArenaMark) {
        let text = old.ends[..mark.ends].last().map_or(0, |&end| end as usize);
        self.text.reserve_exact(text + text / 16);
        self.ends.reserve_exact(mark.ends + mark.ends / 16);
        self.items.reserve_exact(mark.items + mark.items / 16);
        self.records.reserve_exact(mark.records + mark.records / 16);
    }

    pub(crate) fn sweep_threshold(&self) -> usize {
        self.bytes + ((self.limit() - self.bytes) / 8).min(STATE_BYTES / 128)
    }

    pub(crate) fn is_in_place_list(&self, range: TableRange, mark: ArenaMark) -> bool {
        range.start >= DYNAMIC
            && range.start < LAZY_BASE
            && ((range.start - DYNAMIC) as usize >= mark.items
                || self.list_slack.is_some_and(|(start, _)| start == range.start))
    }

    pub(crate) fn note_old_list_mutated(&mut self, range: TableRange, mark: ArenaMark) {
        if range.start >= DYNAMIC && range.start < LAZY_BASE {
            let first = range.start - DYNAMIC;
            if (first as usize) < mark.items && !self.mutated_old_lists.contains(&first) {
                self.mutated_old_lists.push(first);
            }
        }
    }

    pub(crate) fn list_mut(&mut self, range: TableRange) -> Option<&mut [Value]> {
        if range.start < DYNAMIC || range.start >= LAZY_BASE {
            return None;
        }
        let first = (range.start - DYNAMIC) as usize;
        let end = first.checked_add(range.count as usize)?;
        self.items.get_mut(first..end)
    }

    pub(crate) fn last_shape(&self) -> Option<TableRange> {
        self.records.last().map(|r| r.0)
    }

    pub(crate) fn same_shape(&self, prior: Option<TableRange>) -> bool {
        let current = self.last_shape();
        current == prior || matches!((current, prior), (Some(a), Some(b))
            if a.count <= 16 && a.count == b.count && a.slice(&self.keys) == b.slice(&self.keys))
    }

    #[cfg(test)]
    pub(crate) fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    #[cfg(test)]
    pub(crate) fn materialized_chunks(&self) -> usize {
        self.chunks
            .iter()
            .filter(|chunk| chunk.materialized().is_some())
            .count()
    }

    pub(crate) fn used_bytes(&self) -> usize {
        self.bytes
    }
    pub(crate) fn mark(&self) -> ArenaMark {
        ArenaMark {
            ends: self.ends.len(),
            items: self.items.len(),
            keys: self.keys.len(),
            records: self.records.len(),
            spans: self.spans.mark(),
            chunks: self.chunks.len(),
            bytes: self.bytes,
        }
    }

    fn keeps_after(&self, mark: ArenaMark, value: Value) -> bool {
        match value {
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Double(_) => false,
            Value::String(id) => {
                if is_lazy(id.0) {
                    lazy_parts(id.0).0 >= mark.chunks
                } else {
                    id.0 >= DYNAMIC && (id.0 - DYNAMIC) as usize >= mark.ends
                }
            }
            Value::List(range) => {
                if is_lazy(range.start) {
                    lazy_parts(range.start).0 >= mark.chunks
                } else {
                    range.start >= DYNAMIC
                        && (range.start - DYNAMIC) as usize + range.count as usize > mark.items
                }
            }
            Value::Record(id) => {
                if is_lazy(id) {
                    lazy_parts(id).0 >= mark.chunks
                } else {
                    id >= DYNAMIC && (id - DYNAMIC) as usize >= mark.records
                }
            }
            Value::Spans(id) => id >= DYNAMIC && (id - DYNAMIC) as usize >= mark.spans.0,
        }
    }

    pub(crate) fn reclaim_since(
        &mut self,
        constants: &Constants<'_>,
        mark: ArenaMark,
        value: Value,
    ) -> Result<Value> {
        let value = match value {
            Value::List(TableRange { start, count: 0 }) if start >= DYNAMIC => {
                Value::List(TableRange {
                    start: DYNAMIC | mark.items as u32,
                    count: 0,
                })
            }
            other => other,
        };
        if !self.keeps_after(mark, value) {
            if self.bytes > mark.bytes {
                self.rewind(mark);
            }
            return Ok(value);
        }
        let wasted = self.bytes.saturating_sub(mark.bytes);
        if wasted < 4096 {
            return Ok(value);
        }
        if let Value::String(id) = value {
            let text = Values {
                constants,
                arena: self,
            }
            .string(id)?;
            if text.len().saturating_mul(2) < wasted {
                let copy = text.to_owned();
                self.rewind(mark);
                return self.push_text(&copy);
            }
            return Ok(value);
        }
        let mut remaining = (wasted / 4).min(4096);
        let small = Values {
            constants,
            arena: self,
        }
        .charge_state(value, &mut remaining, 0)
        .is_ok();
        if small {
            let mut scratch = Arena {
                app: self.app,
                ..Default::default()
            };
            let saved = Values {
                constants,
                arena: self,
            }
            .transfer(value, &mut scratch, 0)?;
            if scratch.used_bytes().saturating_mul(2) < wasted {
                self.rewind(mark);
                let moved = std::mem::take(&mut self.moved);
                let restored = Values {
                    constants,
                    arena: &scratch,
                }
                .transfer(saved, self, 0);
                self.moved = moved;
                return restored;
            }
        }
        Ok(value)
    }
    #[inline]
    fn resolve_shape_field(
        &mut self,
        constants: &Constants<'_>,
        keys_range: TableRange,
        field_id: StringId,
    ) -> Result<Option<usize>> {
        let pos = self.resolve_field_pos(constants, keys_range, field_id)?;
        Ok((pos != u32::MAX).then_some(pos as usize))
    }

    #[inline]
    pub(crate) fn compare_lazy_field_eq(
        &mut self,
        constants: &Constants<'_>,
        a_rec: u32,
        b_rec: u32,
        field_id: StringId,
    ) -> Result<Option<(bool, usize)>> {
        if !is_lazy(a_rec) || !is_lazy(b_rec) || field_id.0 >= DYNAMIC {
            return Ok(None);
        }
        let (ac, al) = lazy_parts(a_rec);
        let (bc, bl) = lazy_parts(b_rec);
        let (shape_a, row_a, shape_b, row_b) = {
            let ca = self.chunks.get(ac).ok_or(Error::InvalidReference)?;
            let cb = self.chunks.get(bc).ok_or(Error::InvalidReference)?;
            if ca.materialized().is_some()
                || cb.materialized().is_some()
                || al >= ca.row_count as usize
                || bl >= cb.row_count as usize
            {
                return Ok(None);
            }
            (
                ca.backing.shape,
                ca.first_row as usize + al,
                cb.backing.shape,
                cb.first_row as usize + bl,
            )
        };
        let pos_a = self.resolve_shape_field(constants, shape_a, field_id)?;
        let pos_b = if shape_a == shape_b {
            pos_a
        } else {
            self.resolve_shape_field(constants, shape_b, field_id)?
        };
        let (Some(pa), Some(pb)) = (pos_a, pos_b) else {
            return Ok(None);
        };
        let ca = &self.chunks[ac];
        let cb = &self.chunks[bc];
        let (Some(sa), Some(sb)) = (
            lazy::peek_str_bytes(&ca.backing, row_a, pa),
            lazy::peek_str_bytes(&cb.backing, row_b, pb),
        ) else {
            return Ok(None);
        };
        let extra = (sa.len() >> 5) + (sb.len() >> 5);
        if same_bytes(sa, sb) {
            return Ok(Some((true, extra)));
        }
        if sa.is_ascii() && sb.is_ascii() {
            return Ok(Some((false, extra)));
        }
        Ok(None)
    }

    fn lookup_lazy_record_field(
        &mut self,
        constants: &Constants<'_>,
        rec_id: u32,
        field_id: StringId,
    ) -> Result<Value> {
        let (chunk_idx, local) = lazy_parts(rec_id);
        let state = {
            let chunk = self.chunks.get(chunk_idx).ok_or(Error::InvalidReference)?;
            if chunk.backing.data.snapshot.is_some() || chunk.materialized().is_some() {
                let data = chunk.data(chunk_idx);
                let &(keys_range, vals_range) =
                    data.records.get(local).ok_or(Error::InvalidReference)?;
                Ok((keys_range, vals_range))
            } else {
                if local >= chunk.row_count as usize {
                    return Err(Error::InvalidReference);
                }
                Err((chunk.backing.shape, chunk.first_row as usize + local))
            }
        };
        match state {
            Ok((keys_range, vals_range)) => {
                if keys_range.start < CHUNKED {
                    let Some(pos) = self.resolve_shape_field(constants, keys_range, field_id)?
                    else {
                        return Ok(Value::Null);
                    };
                    let data = self.chunks[chunk_idx].data(chunk_idx);
                    return data
                        .items
                        .get(vals_range.start as usize + pos)
                        .copied()
                        .ok_or(Error::InvalidReference);
                }
                let field = constants.string(field_id).ok_or(Error::InvalidReference)?;
                let (keys, vals) = self.chunks[chunk_idx].record(chunk_idx, local, &self.keys)?;
                let pos = Values {
                    constants,
                    arena: self,
                }
                .field_position(keys, field)?;
                Ok(pos.map_or(Value::Null, |i| vals[i]))
            }
            Err((shape, row_index)) => {
                let Some(sorted_pos) = self.resolve_shape_field(constants, shape, field_id)?
                else {
                    return Ok(Value::Null);
                };
                let is_text = match lazy::peek_field(&self.chunks[chunk_idx].backing, row_index, sorted_pos)
                    .ok_or(Error::InvalidReference)?
                {
                    lazy::Peeked::Ready(value) => return Ok(value),
                    lazy::Peeked::Text => true,
                    lazy::Peeked::Complex => false,
                };
                if is_text {
                    let backing = std::sync::Arc::clone(&self.chunks[chunk_idx].backing);
                    let Some(s) = lazy::peek_str_at(&backing, row_index, sorted_pos) else {
                        return Err(Error::InvalidReference);
                    };
                    return self.push_text(s);
                }
                let data = self.chunks[chunk_idx].data(chunk_idx);
                let &(_, vals_range) = data.records.get(local).ok_or(Error::InvalidReference)?;
                data.items
                    .get(vals_range.start as usize + sorted_pos)
                    .copied()
                    .ok_or(Error::InvalidReference)
            }
        }
    }

    #[inline]
    pub(crate) fn lookup_record_field(
        &mut self,
        constants: &Constants<'_>,
        rec_id: u32,
        field_id: StringId,
    ) -> Result<Value> {
        if is_lazy(rec_id) && field_id.0 < DYNAMIC {
            return self.lookup_lazy_record_field(constants, rec_id, field_id);
        }
        if rec_id >= DYNAMIC && field_id.0 < DYNAMIC {
            let &(keys_range, vals_range) = self
                .records
                .get((rec_id - DYNAMIC) as usize)
                .ok_or(Error::InvalidReference)?;
            if keys_range.count == 0 {
                constants.string(field_id).ok_or(Error::InvalidReference)?;
                return Ok(Value::Null);
            }
            let tag = keys_range.start;
            let idx = field_id.0 as usize;
            if let Some(slots) = self.field_cache.get_mut(idx) {
                if slots[0].keys_start == tag {
                    let pos = slots[0].pos;
                    if pos == u32::MAX {
                        return Ok(Value::Null);
                    }
                    return self
                        .items
                        .get(vals_range.start as usize + pos as usize)
                        .copied()
                        .ok_or(Error::InvalidReference);
                }
                for way in 1..FIELD_CACHE_WAYS {
                    if slots[way].keys_start == tag {
                        let hit = slots[way];
                        slots.swap(0, way);
                        let pos = hit.pos;
                        if pos == u32::MAX {
                            return Ok(Value::Null);
                        }
                        return self
                            .items
                            .get(vals_range.start as usize + pos as usize)
                            .copied()
                            .ok_or(Error::InvalidReference);
                    }
                }
            }
            return self.lookup_record_field_miss(constants, keys_range, vals_range, field_id);
        }
        self.lookup_record_field_fallback(constants, rec_id, field_id)
    }

    #[cold]
    fn lookup_record_field_miss(
        &mut self,
        constants: &Constants<'_>,
        keys_range: TableRange,
        vals_range: TableRange,
        field_id: StringId,
    ) -> Result<Value> {
        let field = constants.string(field_id).ok_or(Error::InvalidReference)?;
        let keys = keys_range
            .slice(&self.keys)
            .ok_or(Error::InvalidReference)?;
        let values = vals_range
            .slice(&self.items)
            .ok_or(Error::InvalidReference)?;
        let pos = Values {
            constants,
            arena: self,
        }
        .field_position(keys, field)?;
        let out = pos.map_or(Value::Null, |i| values[i]);
        let stored_pos = pos.map_or(u32::MAX, |i| i as u32);
        let idx = field_id.0 as usize;
        if idx >= self.field_cache.len() {
            self.field_cache
                .resize(idx + 1, [EMPTY_FIELD_SLOT; FIELD_CACHE_WAYS]);
        }
        let slots = &mut self.field_cache[idx];
        slots.copy_within(0..FIELD_CACHE_WAYS - 1, 1);
        slots[0] = FieldSlot {
            keys_start: keys_range.start,
            pos: stored_pos,
        };
        Ok(out)
    }

    #[cold]
    fn lookup_record_field_fallback(
        &self,
        constants: &Constants<'_>,
        rec_id: u32,
        field_id: StringId,
    ) -> Result<Value> {
        let field = constants.string(field_id).ok_or(Error::InvalidReference)?;
        Values {
            constants,
            arena: self,
        }
        .lookup(Value::Record(rec_id), field)
    }

    #[inline]
    pub(crate) fn lazy_row(&self, rec_id: u32) -> Option<(&std::sync::Arc<lazy::LazyBacking>, usize)> {
        if !is_lazy(rec_id) {
            return None;
        }
        let (chunk_idx, local) = lazy_parts(rec_id);
        let chunk = self.chunks.get(chunk_idx)?;
        (local < chunk.row_count as usize)
            .then_some((&chunk.backing, chunk.first_row as usize + local))
    }

    #[inline]
    pub(crate) fn lazy_chunk_rows(&self, chunk_idx: usize) -> usize {
        self.chunks[chunk_idx].row_count as usize
    }

    #[inline]
    pub(crate) fn dynamic_record_parts(&self, rec_id: u32) -> Option<(TableRange, TableRange)> {
        (rec_id >= DYNAMIC && rec_id < LAZY_BASE)
            .then(|| self.records.get((rec_id - DYNAMIC) as usize).copied())
            .flatten()
    }

    #[inline]
    pub(crate) fn item_at(&self, vals: TableRange, pos: u32) -> Option<Value> {
        if pos == u32::MAX {
            return Some(Value::Null);
        }
        (pos < vals.count)
            .then(|| self.items.get(vals.start as usize + pos as usize).copied())
            .flatten()
    }

    #[inline]
    pub(crate) fn dynamic_list_base(&self, range: TableRange, need: usize) -> Option<usize> {
        if range.start >= LAZY_BASE {
            return None;
        }
        let base = range.start.checked_sub(DYNAMIC)? as usize;
        (need <= range.count as usize && base.checked_add(need).is_some_and(|end| end <= self.items.len()))
            .then_some(base)
    }

    #[inline]
    pub(crate) fn item_direct(&self, index: usize) -> Value {
        self.items[index]
    }

    #[inline]
    pub(crate) fn dynamic_str_span(&self, id: StringId) -> Option<(usize, usize)> {
        if id.0 >= LAZY_BASE {
            return None;
        }
        let i = id.0.checked_sub(DYNAMIC)? as usize;
        let end = *self.ends.get(i)? as usize;
        let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        (start <= end && end <= self.text.len()).then_some((start, end))
    }

    #[inline]
    pub(crate) fn text_bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    pub(crate) fn resolve_field_pos(
        &mut self,
        constants: &Constants<'_>,
        keys_range: TableRange,
        field_id: StringId,
    ) -> Result<u32> {
        if keys_range.count == 0 {
            constants.string(field_id).ok_or(Error::InvalidReference)?;
            return Ok(u32::MAX);
        }
        let tag = keys_range.start;
        let idx = field_id.0 as usize;
        if let Some(slots) = self.field_cache.get_mut(idx) {
            if slots[0].keys_start == tag {
                return Ok(slots[0].pos);
            }
            for way in 1..FIELD_CACHE_WAYS {
                if slots[way].keys_start == tag {
                    let hit = slots[way];
                    slots.swap(0, way);
                    return Ok(hit.pos);
                }
            }
        }
        let field = constants.string(field_id).ok_or(Error::InvalidReference)?;
        let keys = keys_range
            .slice(&self.keys)
            .ok_or(Error::InvalidReference)?;
        let pos = Values {
            constants,
            arena: self,
        }
        .field_position(keys, field)?;
        let stored_pos = pos.map_or(u32::MAX, |i| i as u32);
        if idx >= self.field_cache.len() {
            self.field_cache
                .resize(idx + 1, [EMPTY_FIELD_SLOT; FIELD_CACHE_WAYS]);
        }
        let slots = &mut self.field_cache[idx];
        slots.copy_within(0..FIELD_CACHE_WAYS - 1, 1);
        slots[0] = FieldSlot {
            keys_start: tag,
            pos: stored_pos,
        };
        Ok(stored_pos)
    }

    pub(crate) fn begin_build(&mut self) {
        self.builds += 1;
        self.building = Some(self.rewinds);
    }

    pub(crate) fn end_build(&mut self) {
        self.building = None;
        self.held = None;
        self.bytes = (self.bytes + std::mem::take(&mut self.spare)).min(self.limit());
    }

    pub(crate) fn current_build(&self) -> Option<u64> {
        self.building.map(|_| self.builds)
    }

    pub(crate) fn holds(&self, rewinds: u64) -> bool {
        self.building.is_some_and(|start| rewinds >= start)
    }

    pub(crate) fn hold(&mut self, bytes: usize) -> bool {
        let holds = self.building.is_some() && self.spare + bytes <= HELD_BYTES;
        if holds {
            self.held = Some(self.mark());
        }
        holds
    }

    pub(crate) fn rewind_to(&mut self, mark: ArenaMark) {
        if self.mark() != mark {
            self.rewind(mark);
        }
    }

    pub(crate) fn rewind(&mut self, mut m: ArenaMark) {
        self.rewinds = self.rewinds.wrapping_add(1);
        if let Some(held) = &mut self.held
            && m.bytes <= held.bytes
        {
            self.spare += held.bytes - m.bytes;
            held.bytes = m.bytes;
            m = ArenaMark {
                ends: m.ends.max(held.ends),
                items: m.items.max(held.items),
                keys: m.keys.max(held.keys),
                records: m.records.max(held.records),
                spans: (m.spans.0.max(held.spans.0), m.spans.1.max(held.spans.1)),
                chunks: m.chunks.max(held.chunks),
                bytes: m.bytes,
            };
        }
        self.string_field = None;
        let kept = DYNAMIC | m.records as u32;
        if self.records.len() > m.records {
            for copy in &mut self.copies.records {
                if *copy >= kept {
                    *copy = u32::MAX;
                }
            }
        }
        if self.empty_string.is_some_and(|id| id as usize >= m.ends) {
            self.empty_string = None;
        }
        self.ends.truncate(m.ends);
        self.text
            .truncate(self.ends.last().copied().unwrap_or(0) as usize);
        self.items.truncate(m.items);
        if let Some((start, cap)) = self.list_slack
            && (start - DYNAMIC) as usize + cap as usize > m.items
        {
            self.list_slack = None;
        }
        self.mutated_old_lists.retain(|&first| (first as usize) < m.items);
        if self.keys.len() > m.keys && !self.field_cache.is_empty() {
            self.field_cache.clear();
        }
        self.keys.truncate(m.keys);
        for known in &mut self.orders.known {
            known.shape = known
                .shape
                .filter(|shape| (shape.start + shape.count) as usize <= m.keys);
        }
        self.records.truncate(m.records);
        self.spans.rewind(m.spans);
        self.chunks.truncate(m.chunks);
        self.bytes = m.bytes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Input;

    fn contents(arena: &Arena) -> Vec<Vec<(String, Value)>> {
        let constants = Constants::default();
        let view = Values {
            constants: &constants,
            arena,
        };
        (0..arena.records.len())
            .map(|i| {
                let (keys, values) = view.record(DYNAMIC | i as u32).unwrap();
                let names = keys.iter().map(|&key| view.string(key).unwrap().to_owned());
                names.zip(values.iter().map(|&v| plain(v))).collect()
            })
            .collect()
    }

    fn plain(value: Value) -> Value {
        match value {
            Value::Int(n) => Value::Int(n),
            _ => Value::Null,
        }
    }

    fn same(fast: &Arena, slow: &Arena) -> bool {
        contents(fast) == contents(slow)
            && fast.bytes <= slow.bytes
            && fast.keys.len() <= slow.keys.len()
    }

    fn import(a: &mut Arena, forget: bool, names: &[&str], at: usize) -> Result<Value> {
        if forget {
            a.orders = Default::default();
        }
        let fields: Vec<(&str, Input)> = names
            .iter()
            .enumerate()
            .map(|(i, name)| (*name, Input::Int((at * 10 + i) as i64)))
            .collect();
        Input::Record(&fields).value(&Constants::default(), a)
    }

    fn pick(seed: &mut u64, below: usize) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % below as u64) as usize
    }

    #[test]
    fn texts_are_found_by_their_places_and_nothing_else_is() {
        let written = ["", "a", "é", "a", "e\u{301}", "🙂", "", "longer than one value"];
        let plain = Constants::of_texts(&written);
        let owned = Constants::of_texts(&written).into_owned();
        let mut arena = Arena::default();
        for text in written {
            arena.push_text(text).unwrap();
        }
        let kept = ["", "a", "é", "a", "e\u{301}", "🙂", "longer than one value"];
        for constants in [&plain, &owned] {
            let view = Values { constants, arena: &arena };
            for at in 0..12 {
                let expected = |texts: &[&'static str]| texts.get(at).copied().ok_or(Error::InvalidReference);
                assert_eq!(view.string(StringId(at as u32)), expected(&written), "{at}");
                assert_eq!(view.string(StringId(DYNAMIC | at as u32)), expected(&kept), "{at}");
                for id in [at as u32, DYNAMIC | at as u32].map(StringId) {
                    assert_eq!(view.string_size(id), view.string(id).map(str::len), "{at}");
                }
            }
            for id in [DYNAMIC - 1, LAZY_BASE - 1, LAZY_BASE, u32::MAX] {
                assert_eq!(view.string(StringId(id)), Err(Error::InvalidReference), "{id}");
                assert_eq!(view.string_size(StringId(id)), Err(Error::InvalidReference), "{id}");
            }
        }
    }

    #[test]
    fn nested_row_storage_has_space_for_frame_values_without_doubling() {
        let mut arena = Arena::default();
        let samples = [Input::Double(0.5); 60];
        let fields = [("peaks", Input::List(&samples)), ("id", Input::Int(1))];
        let rows = vec![Input::Record(&fields); 1024];
        Input::List(&rows)
            .value(&Constants::default(), &mut arena)
            .unwrap();
        let allocated = arena.items.capacity();
        assert_eq!(arena.items.len(), 63 * rows.len());
        assert!(allocated < 72 * rows.len());
        arena.list(&[Value::Null; 256]).unwrap();
        assert_eq!(arena.items.capacity(), allocated);
    }

    #[test]
    fn a_refused_record_of_a_known_kind_leaves_no_values_waiting() {
        let c = Constants::default();
        let one: &[(&str, Input)] = &[("a", Input::Int(1)), ("b", Input::Int(2))];
        let two: &[(&str, Input)] = &[("c", Input::Int(3)), ("d", Input::Int(4))];
        let mut arena = Arena::default();
        for _ in 0..3 {
            Input::Record(one).value(&c, &mut arena).unwrap();
            Input::Record(two).value(&c, &mut arena).unwrap();
        }
        arena.bytes = arena.limit() - 8;
        for _ in 0..100 {
            assert!(Input::Record(one).value(&c, &mut arena).is_err());
        }
        assert!(arena.pending.is_empty());
    }

    #[test]
    fn record_fields_keep_their_values_across_the_small_record_limit() {
        for count in [0, 1, 15, 16, 17] {
            let mut arena = Arena::default();
            let names: Vec<_> = (0..count).rev().map(|i| format!("k{i:02}")).collect();
            let fields: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.as_str(), Input::Int(i as i64)))
                .collect();
            Input::Record(&fields)
                .value(&Constants::default(), &mut arena)
                .unwrap();
            let expected: Vec<_> = names
                .into_iter()
                .enumerate()
                .rev()
                .map(|(i, name)| (name, Value::Int(i as i64)))
                .collect();
            assert_eq!(contents(&arena), [expected]);
        }
    }

    #[test]
    fn records_with_known_keys_are_built_as_the_sorting_way_builds_them() {
        let pool = [
            "id", "hue", "tags", "bounce", "premium", "a", "b", "Id", "é", "e\u{301}", "", "zz",
            "id",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let (mut fast, mut slow) = (Arena::default(), Arena::default());
        let mut names: Vec<&str> = pool[..5].to_vec();
        for at in 0..4000 {
            if pick(&mut seed, 10) == 0 {
                let count = pick(&mut seed, 7);
                names = (0..count)
                    .map(|_| pool[pick(&mut seed, pool.len())])
                    .collect();
            }
            let a = import(&mut fast, false, &names, at);
            let b = import(&mut slow, true, &names, at);
            assert_eq!(a, b, "record {at} {names:?}");
            assert!(same(&fast, &slow), "record {at} {names:?}");
        }
    }

    #[test]
    fn a_thousand_equal_records_then_a_missing_an_extra_and_an_empty_one() {
        let base = ["premium", "id", "tags", "hue"];
        let shapes: [&[&str]; 5] = [
            &base,
            &base[..3],
            &["premium", "id", "tags", "hue", "extra"],
            &[],
            &["id", "premium", "tags", "hue"],
        ];
        let (mut fast, mut slow) = (Arena::default(), Arena::default());
        for at in 0..1000 {
            assert_eq!(
                import(&mut fast, false, &base, at),
                import(&mut slow, true, &base, at)
            );
        }
        for (at, shape) in shapes.iter().enumerate() {
            for again in 0..3 {
                assert_eq!(
                    import(&mut fast, false, shape, at + again),
                    import(&mut slow, true, shape, at + again)
                );
                assert!(same(&fast, &slow), "{shape:?}");
            }
        }
        assert_eq!(
            import(&mut fast, false, &base, 1),
            import(&mut slow, true, &base, 1)
        );
        assert!(same(&fast, &slow));
    }

    #[test]
    fn rows_of_several_kinds_in_turns_keep_their_orders() {
        let kinds: [&[&str]; 11] = [
            &["b", "a"],
            &["premium", "id", "tags"],
            &["id", "hue"],
            &["z", "y", "x", "w"],
            &["é", "a"],
            &["twice", "a", "twice"],
            &["weight", "text"],
            &["text", "bold"],
            &["text", "italic"],
            &["text", "code"],
            &["text", "link"],
        ];
        for turns in 1..=kinds.len() {
            for first in 0..kinds.len() {
                let (mut fast, mut slow) = (Arena::default(), Arena::default());
                for at in 0..60 {
                    let shape = kinds[(first + at % turns) % kinds.len()];
                    assert_eq!(
                        import(&mut fast, false, shape, at),
                        import(&mut slow, true, shape, at)
                    );
                    assert!(same(&fast, &slow), "{turns} {first} {at}");
                }
                assert_eq!(fast.orders.known.len(), turns, "{turns} {first}");
            }
        }
        let names: Vec<String> = (0..=KNOWN_ORDERS).map(|i| format!("kind{i}")).collect();
        let (mut fast, mut slow) = (Arena::default(), Arena::default());
        for at in 0..60 {
            let shape = ["text", names[at % names.len()].as_str()];
            assert_eq!(
                import(&mut fast, false, &shape, at),
                import(&mut slow, true, &shape, at)
            );
            assert!(same(&fast, &slow), "{at}");
        }
        assert!(fast.orders.known.is_empty());
    }

    #[test]
    fn the_arena_limit_refuses_a_known_record_no_earlier_than_the_sorting_way() {
        let names = ["id", "hue", "tags", "bounce", "premium"];
        let accepted = |forget: bool| {
            let mut arena = Arena::default();
            arena.bytes = arena.limit() - 5000;
            let refused = (0..400)
                .map(|at| import(&mut arena, forget, &names, at))
                .position(|made| made == Err(Error::Limit("value arena")));
            assert!(arena.bytes <= arena.limit());
            refused.unwrap()
        };
        assert!(accepted(false) >= accepted(true));
        assert!(accepted(true) > 0);
    }

    #[test]
    fn kinds_in_turns_share_their_keys_and_a_rewind_forgets_them() {
        let (first, second): (&[&str], &[&str]) = (&["b", "a"], &["d", "c"]);
        let mut arena = Arena::default();
        let mut early = 0;
        for at in 0..100 {
            let shape = if at % 2 == 0 { first } else { second };
            import(&mut arena, false, shape, at).unwrap();
            if at == 9 {
                early = arena.keys.len();
            }
        }
        assert_eq!(arena.keys.len(), early);
        let mut arena = Arena::default();
        let mark = arena.mark();
        for at in 0..3 {
            import(&mut arena, false, first, at).unwrap();
        }
        arena.rewind(mark);
        import(&mut arena, false, second, 0).unwrap();
        import(&mut arena, false, first, 1).unwrap();
        assert_eq!(
            contents(&arena),
            [
                vec![("c".into(), Value::Int(1)), ("d".into(), Value::Int(0))],
                vec![("a".into(), Value::Int(11)), ("b".into(), Value::Int(10))],
            ]
        );
    }

    #[test]
    fn compaction_keeps_the_keys_of_kinds_in_turns_shared() {
        let constants = Constants::default();
        let kinds: [&[&str]; 3] = [&["b", "a"], &["premium", "id"], &["é", "text"]];
        let mut arena = Arena::default();
        let made: Vec<Value> = (0..30)
            .map(|at| import(&mut arena, false, kinds[at % 2], at).unwrap())
            .collect();
        let view = Values {
            constants: &constants,
            arena: &arena,
        };
        let mut next = Arena::default();
        let mark = next.mark();
        for &value in &made {
            view.transfer(value, &mut next, 0).unwrap();
        }
        assert!(next.bytes <= arena.bytes);
        assert!(next.keys.len() <= arena.keys.len());
        assert_eq!(contents(&next), contents(&arena));
        next.rewind(mark);
        for at in 0..3 {
            import(&mut next, false, kinds[2], at).unwrap();
        }
        let before = contents(&next).len();
        for &value in &made {
            view.transfer(value, &mut next, 0).unwrap();
        }
        assert_eq!(contents(&next)[before..], contents(&arena));
    }

    #[test]
    fn composed_keys_and_text_match_without_changing_link_bytes() {
        let c = Constants::default();
        let mut a = Arena::default();
        let record = Input::Record(&[("é", Input::Int(1)), ("e\u{301}", Input::Int(2))])
            .value(&c, &mut a)
            .unwrap();
        let x = a.push_text("é").unwrap();
        let y = a.push_text("e\u{301}").unwrap();
        let v = Values {
            constants: &c,
            arena: &a,
        };
        assert_eq!(v.lookup(record, "e\u{301}").unwrap(), Value::Int(2));
        assert_eq!(v.text(record).unwrap(), "{é: 2}");
        assert!(v.equivalent(x, y).unwrap());
        assert!(!v.equal(x, y).unwrap());
    }

    #[test]
    fn nested_imports_do_not_split_rows_or_leak_unfinished_ranges() {
        let c = Constants::default();
        let mut a = Arena::default();
        let nested = Input::List(&[Input::Int(2), Input::Record(&[("name", Input::Text("a"))])]);
        let row = Input::Record(&[("a", nested), ("b", Input::Bool(true))]);
        let rows = vec![row; 300];
        let Value::List(range) = Input::List(&rows).value(&c, &mut a).unwrap() else {
            panic!()
        };
        let mark = a.mark();
        let too_large = "x".repeat(STRING_BYTES + 1);
        let bad = Input::List(&[row, Input::Text(&too_large)]);
        assert_eq!(bad.value(&c, &mut a), Err(Error::Limit("input string")));
        a.rewind(mark);
        let v = Values {
            constants: &c,
            arena: &a,
        };
        let list = v.list(range).unwrap();
        assert_eq!(list.len(), 300);
        for &item in list {
            assert_eq!(v.text(item).unwrap(), "{a: [2, {name: a}], b: true}");
        }
    }

    #[test]
    fn repeated_large_strings_share_storage_but_pay_for_each_result() {
        let mut arena = Arena::default();
        let text = "é".repeat(2560);
        let first = arena.push_text(&text).unwrap();
        let before = arena.mark();
        for _ in 1..1000 {
            assert_eq!(arena.push_text(&text).unwrap(), first);
        }
        assert_eq!(arena.text.len(), text.len());
        assert_eq!(arena.ends.len(), 1);
        assert_eq!(arena.used_bytes(), 1000 * (text.len() + size_of::<u32>()));
        let different = "è".repeat(2560);
        assert_ne!(arena.push_text(&different).unwrap(), first);
        arena.rewind(before);
        assert_eq!(arena.push_text(&text).unwrap(), first);
        assert_eq!(arena.used_bytes(), 2 * (text.len() + size_of::<u32>()));
    }

    #[test]
    fn adjacent_host_records_share_keys_and_keep_duplicate_resolution() {
        let c = Constants::default();
        let mut a = Arena::default();
        let fields = [("age", Input::Int(7)), ("name", Input::Text("Zoë"))];
        for _ in 0..5000 {
            Input::Record(&fields).value(&c, &mut a).unwrap();
        }
        assert_eq!(a.keys.len(), 2);
        assert_eq!(a.ends.len(), 5002);
        let last = Input::Record(&[
            ("name", Input::Text("1")),
            ("age", Input::Int(3)),
            ("name", Input::Text("2")),
        ])
        .value(&c, &mut a)
        .unwrap();
        let v = Values {
            constants: &c,
            arena: &a,
        };
        assert_eq!(v.text(last).unwrap(), "{age: 3, name: 2}");
        assert_eq!(
            v.text(Value::Record(DYNAMIC)).unwrap(),
            "{age: 7, name: Zoë}"
        );
        assert_eq!(a.keys.len(), 2);
    }

    #[test]
    fn ordered_keys_keep_their_original_spelling_across_arena_transfer_and_rollback() {
        let c = Constants::default();
        let mut a = Arena::default();
        let Value::String(key) = a.push_text("e\u{301}").unwrap() else {
            panic!()
        };
        let item = a.push_text("猫").unwrap();
        let record = a.record_ordered(&c, &[key], &[item]).unwrap();
        let src = Values {
            constants: &c,
            arena: &a,
        };
        let mut b = Arena::default();
        let saved = src.transfer(record, &mut b, 0).unwrap();
        let checkpoint = b.mark();
        b.push_text("🌎").unwrap();
        b.push_text("").unwrap();
        b.rewind(checkpoint);
        let second = src.transfer(record, &mut b, 0).unwrap();
        let dest = Values {
            constants: &c,
            arena: &b,
        };
        assert_eq!(b.keys.len(), 1);
        for value in [saved, second] {
            assert_eq!(dest.text(value).unwrap(), "{e\u{301}: 猫}");
        }
        assert_eq!(
            dest.string(StringId(u32::MAX)),
            Err(Error::InvalidReference)
        );
    }

    #[test]
    fn field_cache_hits_evicts_and_returns_null_for_missing_fields() {
        let c = Constants::from_strings(vec!["a", "b", "c", "d", "missing"]);
        let mut a = Arena::default();
        let Value::Record(r0) = Input::Record(&[]).value(&c, &mut a).unwrap() else {
            panic!()
        };
        let Value::Record(r1) = Input::Record(&[("a", Input::Int(10)), ("b", Input::Int(20))])
            .value(&c, &mut a)
            .unwrap()
        else {
            panic!()
        };
        let Value::Record(r2) = Input::Record(&[("b", Input::Int(30)), ("c", Input::Int(40))])
            .value(&c, &mut a)
            .unwrap()
        else {
            panic!()
        };
        let Value::Record(r3) = Input::Record(&[
            ("a", Input::Int(50)),
            ("b", Input::Int(60)),
            ("c", Input::Int(70)),
        ])
        .value(&c, &mut a)
        .unwrap() else {
            panic!()
        };
        let Value::Record(r4) = Input::Record(&[("c", Input::Int(80)), ("d", Input::Int(90))])
            .value(&c, &mut a)
            .unwrap()
        else {
            panic!()
        };
        let Value::Record(r5) = Input::Record(&[("a", Input::Int(100)), ("d", Input::Int(110))])
            .value(&c, &mut a)
            .unwrap()
        else {
            panic!()
        };
        let (id_a, id_b, id_c, id_d, id_m) = (
            StringId(0),
            StringId(1),
            StringId(2),
            StringId(3),
            StringId(4),
        );
        for _ in 0..3 {
            assert_eq!(a.lookup_record_field(&c, r0, id_a).unwrap(), Value::Null);
            assert_eq!(a.lookup_record_field(&c, r1, id_a).unwrap(), Value::Int(10));
            assert_eq!(a.lookup_record_field(&c, r1, id_b).unwrap(), Value::Int(20));
            assert_eq!(a.lookup_record_field(&c, r1, id_c).unwrap(), Value::Null);
            assert_eq!(a.lookup_record_field(&c, r1, id_m).unwrap(), Value::Null);
            assert_eq!(a.lookup_record_field(&c, r2, id_a).unwrap(), Value::Null);
            assert_eq!(a.lookup_record_field(&c, r2, id_b).unwrap(), Value::Int(30));
            assert_eq!(a.lookup_record_field(&c, r2, id_c).unwrap(), Value::Int(40));
            assert_eq!(a.lookup_record_field(&c, r3, id_a).unwrap(), Value::Int(50));
            assert_eq!(a.lookup_record_field(&c, r3, id_b).unwrap(), Value::Int(60));
            assert_eq!(a.lookup_record_field(&c, r3, id_c).unwrap(), Value::Int(70));
            assert_eq!(a.lookup_record_field(&c, r4, id_a).unwrap(), Value::Null);
            assert_eq!(a.lookup_record_field(&c, r4, id_c).unwrap(), Value::Int(80));
            assert_eq!(a.lookup_record_field(&c, r4, id_d).unwrap(), Value::Int(90));
            assert_eq!(
                a.lookup_record_field(&c, r5, id_a).unwrap(),
                Value::Int(100)
            );
            assert_eq!(
                a.lookup_record_field(&c, r5, id_d).unwrap(),
                Value::Int(110)
            );
            assert_eq!(a.lookup_record_field(&c, r0, id_a).unwrap(), Value::Null);
        }
        assert_eq!(
            a.lookup_record_field(&c, r0, StringId(99)),
            Err(Error::InvalidReference)
        );
        assert_eq!(
            a.lookup_record_field(&c, r1, StringId(99)),
            Err(Error::InvalidReference)
        );
        assert_eq!(
            a.lookup_record_field(&c, DYNAMIC | 999, id_a),
            Err(Error::InvalidReference)
        );
    }

    #[test]
    fn field_cache_invalidates_when_rewind_truncates_keys() {
        let c = Constants::from_strings(vec!["alpha", "beta", "gamma"]);
        let mut a = Arena::default();
        let mark = a.mark();
        let Value::Record(first) =
            Input::Record(&[("alpha", Input::Int(1)), ("beta", Input::Int(2))])
                .value(&c, &mut a)
                .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            a.lookup_record_field(&c, first, StringId(1)).unwrap(),
            Value::Int(2)
        );
        assert!(!a.field_cache.is_empty());
        a.rewind(mark);
        assert!(a.field_cache.is_empty());
        let Value::Record(second) =
            Input::Record(&[("beta", Input::Int(99)), ("gamma", Input::Int(77))])
                .value(&c, &mut a)
                .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            a.lookup_record_field(&c, second, StringId(1)).unwrap(),
            Value::Int(99)
        );
        assert_eq!(
            a.lookup_record_field(&c, second, StringId(0)).unwrap(),
            Value::Null
        );
    }

    #[test]
    fn empty_string_deduplicates_storage_charges_each_and_resets_on_rewind() {
        let c = Constants::default();
        let mut a = Arena::default();
        let first = a.push_text("hello").unwrap();
        let mark = a.mark();
        let e1 = a.push_text("").unwrap();
        let bytes_after_one = a.bytes;
        let ends_after_one = a.ends.len();
        let e2 = a.push_text("").unwrap();
        assert_eq!(e1, e2);
        assert_eq!(a.ends.len(), ends_after_one);
        assert!(a.bytes > bytes_after_one);
        let v = Values {
            constants: &c,
            arena: &a,
        };
        assert_eq!(v.text(first).unwrap(), "hello");
        assert_eq!(v.text(e1).unwrap(), "");
        a.rewind(mark);
        assert!(a.empty_string.is_none());
        let after = a.push_text("world").unwrap();
        let e3 = a.push_text("").unwrap();
        let v = Values {
            constants: &c,
            arena: &a,
        };
        assert_eq!(v.text(after).unwrap(), "world");
        assert_eq!(v.text(e3).unwrap(), "");
    }

    #[test]
    fn known_direct_handles_nested_lists_empty_lists_and_limit_errors_cleanly() {
        let c = Constants::default();
        let mut a = Arena::default();
        let empty = Input::List(&[]);
        let nested = Input::List(&[Input::Text("x"), Input::Text(""), Input::Int(42)]);
        let row = Input::Record(&[
            ("z", Input::Text("")),
            ("a", nested),
            ("m", empty),
            ("b", Input::Bool(true)),
        ]);
        for _ in 0..5 {
            let val = row.value(&c, &mut a).unwrap();
            let v = Values {
                constants: &c,
                arena: &a,
            };
            assert_eq!(v.lookup(val, "b").unwrap(), Value::Bool(true));
            assert_eq!(v.text(v.lookup(val, "z").unwrap()).unwrap(), "");
            assert_eq!(v.text(v.lookup(val, "m").unwrap()).unwrap(), "[]");
            assert_eq!(v.text(v.lookup(val, "a").unwrap()).unwrap(), "[x, , 42]");
        }
        let mark = a.mark();
        let oversized = "a".repeat(STRING_BYTES + 1);
        let bad = Input::Record(&[
            ("z", Input::Text(&oversized)),
            ("a", empty),
            ("m", empty),
            ("b", Input::Bool(false)),
        ]);
        assert_eq!(bad.value(&c, &mut a), Err(Error::Limit("input string")));
        a.rewind(mark);
        assert!(a.pending.is_empty());
    }

    #[test]
    fn reclaim_since_drops_temporary_allocations_and_compacts_small_results() {
        let c = Constants::from_strings(vec!["k", "v", "keep"]);
        let mut a = Arena {
            app: true,
            ..Default::default()
        };
        let kept_before = a.push_text("earlier").unwrap();
        let mark = a.mark();
        for i in 0..200 {
            let pair = [("k", Input::Int(i)), ("v", Input::Text("temporary payload"))];
            Input::Record(&pair).value(&c, &mut a).unwrap();
        }
        assert!(a.used_bytes() > mark.bytes + 8_000);
        assert_eq!(a.reclaim_since(&c, mark, Value::Int(7)).unwrap(), Value::Int(7));
        assert_eq!(a.used_bytes(), mark.bytes);

        for i in 0..200 {
            let pair = [("k", Input::Int(i)), ("v", Input::Text("temporary payload"))];
            Input::Record(&pair).value(&c, &mut a).unwrap();
        }
        assert_eq!(a.reclaim_since(&c, mark, kept_before).unwrap(), kept_before);
        assert_eq!(a.used_bytes(), mark.bytes);

        for i in 0..200 {
            let pair = [("k", Input::Int(i)), ("v", Input::Text("temporary payload"))];
            Input::Record(&pair).value(&c, &mut a).unwrap();
        }
        let empty = a.empty_list();
        let empty = a.reclaim_since(&c, mark, empty).unwrap();
        assert_eq!(a.used_bytes(), mark.bytes);
        let v = Values { constants: &c, arena: &a };
        assert_eq!(v.text(empty).unwrap(), "[]");

        for i in 0..200 {
            let pair = [("k", Input::Int(i)), ("v", Input::Text("temporary payload"))];
            Input::Record(&pair).value(&c, &mut a).unwrap();
        }
        let fresh_text = a.push_text("tiny").unwrap();
        let fresh_text = a.reclaim_since(&c, mark, fresh_text).unwrap();
        assert!(a.used_bytes() < mark.bytes + 64);
        let v = Values { constants: &c, arena: &a };
        assert_eq!(v.text(fresh_text).unwrap(), "tiny");

        let mark = a.mark();
        for i in 0..200 {
            let pair = [("k", Input::Int(i)), ("v", Input::Text("temporary payload"))];
            Input::Record(&pair).value(&c, &mut a).unwrap();
        }
        let small_rec = Input::Record(&[("keep", Input::Int(42))])
            .value(&c, &mut a)
            .unwrap();
        let small_rec = a.reclaim_since(&c, mark, small_rec).unwrap();
        assert!(a.used_bytes() < mark.bytes + 256);
        let v = Values { constants: &c, arena: &a };
        assert_eq!(v.text(small_rec).unwrap(), "{keep: 42}");
        assert_eq!(v.text(kept_before).unwrap(), "earlier");
        assert_eq!(v.text(fresh_text).unwrap(), "tiny");
    }

    #[test]
    fn known_orders_by_len_hint_handles_interleaved_and_colliding_arities() {
        let c = Constants::from_strings(vec!["a", "b", "c", "d", "e", "f", "x", "y"]);
        let mut a = Arena {
            app: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        for i in 0..6 {
            let two = Input::Record(&[("b", Input::Int(i)), ("a", Input::Int(i + 1))])
                .value(&c, &mut a)
                .unwrap();
            let four_a = Input::Record(&[
                ("d", Input::Int(i)),
                ("b", Input::Int(2)),
                ("c", Input::Int(3)),
                ("a", Input::Int(1)),
            ])
            .value(&c, &mut a)
            .unwrap();
            let four_b = Input::Record(&[
                ("y", Input::Int(i)),
                ("x", Input::Int(20)),
                ("b", Input::Int(30)),
                ("a", Input::Int(10)),
            ])
            .value(&c, &mut a)
            .unwrap();
            let six = Input::Record(&[
                ("f", Input::Int(6)),
                ("e", Input::Int(5)),
                ("d", Input::Int(4)),
                ("c", Input::Int(3)),
                ("b", Input::Int(2)),
                ("a", Input::Int(i)),
            ])
            .value(&c, &mut a)
            .unwrap();
            out.push((two, four_a, four_b, six));
        }
        let v = Values { constants: &c, arena: &a };
        for (i, &(two, four_a, four_b, six)) in out.iter().enumerate() {
            let i = i as i64;
            assert_eq!(v.text(two).unwrap(), format!("{{a: {}, b: {}}}", i + 1, i));
            assert_eq!(v.text(four_a).unwrap(), format!("{{a: 1, b: 2, c: 3, d: {}}}", i));
            assert_eq!(v.text(four_b).unwrap(), format!("{{a: 10, b: 30, x: 20, y: {}}}", i));
            assert_eq!(v.text(six).unwrap(), format!("{{a: {}, b: 2, c: 3, d: 4, e: 5, f: 6}}", i));
        }
    }
}
