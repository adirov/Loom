use super::{
    Arena, ArenaMark, CHUNKED, DYNAMIC, LazyBacking, LazyChunk, TableRange, is_lazy, lazy_parts,
};
use crate::model::{StringId, Value};
use crate::span_storage::SpanStorage;
use std::collections::HashMap;
use std::sync::Arc;

const UNKNOWN: u32 = u32::MAX;
const MAX_PRESERVED_KEYS: usize = 4096;
const MAX_PRESERVED_TEXT: usize = 64 * 1024;

fn empty_lazy_backing() -> Arc<LazyBacking> {
    Arc::new(LazyBacking {
        data: Arc::new(super::lazy::CompactData::empty()),
        shape: TableRange::default(),
        field_count: 0,
        input_for_sorted: [0; 32],
        sorted_for_input: [0; 32],
        sorted_input: true,
    })
}

struct Young {
    text: String,
    ends: Vec<u32>,
    items: Vec<Value>,
    keys: Vec<StringId>,
    records: Vec<(TableRange, TableRange)>,
    spans: SpanStorage,
    chunks: Vec<LazyChunk>,
}

pub(crate) struct Sweep<'a> {
    arena: &'a mut Arena,
    mark: ArenaMark,
    young: Young,
    strings: Vec<u32>,
    records: Vec<u32>,
    spans: Vec<u32>,
    lists: HashMap<(u32, u32), u32>,
    shapes: HashMap<(u32, u32), u32>,
    chunk_strings: HashMap<u32, u32>,
    chunk_records: HashMap<u32, u32>,
    chunk_lists: HashMap<(u32, u32), u32>,
    chunk_shapes: HashMap<(usize, u32, u32), u32>,
    seen_chunks: Vec<bool>,
    list_slack: Option<u32>,
    mutated_old: Vec<(u32, u32)>,
}

impl Arena {
    pub(crate) fn sweep(&mut self, mark: ArenaMark) -> Sweep<'_> {
        let list_slack = self.list_slack.map(|(start, _)| start);
        let mutated_old = std::mem::take(&mut self.mutated_old_lists)
            .into_iter()
            .filter(|&first| (first as usize) < mark.items)
            .map(|first| (first, 0u32))
            .collect();
        let text = self.ends[..mark.ends].last().copied().unwrap_or(0) as usize;
        let chunks = self.chunks.split_off(mark.chunks);
        let young = Young {
            text: self.text[text..].to_owned(),
            ends: self.ends[mark.ends..].iter().map(|end| end - text as u32).collect(),
            items: self.items[mark.items..].to_vec(),
            keys: self.keys[mark.keys..].to_vec(),
            records: self.records[mark.records..].to_vec(),
            spans: self.spans.after(mark.spans),
            chunks,
        };
        self.rewind(mark);
        Sweep {
            strings: vec![UNKNOWN; young.ends.len()],
            records: vec![UNKNOWN; young.records.len()],
            spans: vec![UNKNOWN; young.spans.count()],
            lists: HashMap::new(),
            shapes: HashMap::new(),
            chunk_strings: HashMap::new(),
            chunk_records: HashMap::new(),
            chunk_lists: HashMap::new(),
            chunk_shapes: HashMap::new(),
            seen_chunks: Vec::new(),
            list_slack,
            mutated_old,
            arena: self,
            mark,
            young,
        }
    }

    pub(crate) fn compact(&mut self, reserve: ArenaMark) -> Sweep<'_> {
        let (keep_keys, keep_ends, keep_text, preserve_chunks) = if self.chunks.is_empty() {
            (0, 0, 0, false)
        } else {
            let keep_keys = self
                .chunks
                .iter()
                .map(|chunk| (chunk.backing.shape.start + chunk.backing.shape.count) as usize)
                .max()
                .unwrap_or(0);
            let mut keep_ends = 0usize;
            let mut ok = keep_keys <= self.keys.len() && keep_keys <= MAX_PRESERVED_KEYS;
            if ok {
                for &key in &self.keys[..keep_keys] {
                    if is_lazy(key.0) {
                        ok = false;
                        break;
                    }
                    if key.0 >= DYNAMIC {
                        let idx = (key.0 - DYNAMIC) as usize;
                        if idx >= self.ends.len() {
                            ok = false;
                            break;
                        }
                        keep_ends = keep_ends.max(idx + 1);
                    }
                }
            }
            let keep_text = if ok && keep_ends > 0 {
                self.ends[keep_ends - 1] as usize
            } else {
                0
            };
            if ok
                && keep_text <= self.text.len()
                && keep_text <= MAX_PRESERVED_TEXT
                && self.text.is_char_boundary(keep_text)
            {
                (keep_keys, keep_ends, keep_text, true)
            } else {
                (0, 0, 0, false)
            }
        };
        let mut fresh = Self {
            app: self.app,
            forms: self.forms.clone(),
            ..Default::default()
        };
        fresh.reserve_for(self, reserve);
        if preserve_chunks {
            if fresh.text.capacity() < keep_text {
                fresh.text.reserve(keep_text);
            }
            fresh.text.push_str(&self.text[..keep_text]);
            if fresh.ends.capacity() < keep_ends {
                fresh.ends.reserve(keep_ends);
            }
            fresh.ends.extend_from_slice(&self.ends[..keep_ends]);
            fresh.keys.reserve(keep_keys);
            fresh.keys.extend_from_slice(&self.keys[..keep_keys]);
            fresh.bytes = (keep_text
                + keep_ends * size_of::<u32>()
                + keep_keys * size_of::<StringId>())
            .min(fresh.limit());
        }
        let mut old = std::mem::replace(self, fresh);
        let (young, mark, seen_chunks) = if preserve_chunks {
            let chunk_count = old.chunks.len();
            self.chunks = std::mem::take(&mut old.chunks);
            let text = if keep_text == 0 {
                old.text
            } else {
                old.text[keep_text..].to_owned()
            };
            let ends = if keep_ends == 0 {
                old.ends
            } else {
                old.ends[keep_ends..]
                    .iter()
                    .map(|end| end - keep_text as u32)
                    .collect()
            };
            let keys = if keep_keys == 0 {
                old.keys
            } else {
                old.keys[keep_keys..].to_vec()
            };
            let young = Young {
                text,
                ends,
                items: old.items,
                keys,
                records: old.records,
                spans: old.spans,
                chunks: Vec::new(),
            };
            let mark = ArenaMark {
                ends: keep_ends,
                items: 0,
                keys: keep_keys,
                records: 0,
                spans: (0, 0),
                chunks: chunk_count,
                bytes: self.bytes,
            };
            (young, mark, vec![false; chunk_count])
        } else {
            let young = Young {
                text: old.text,
                ends: old.ends,
                items: old.items,
                keys: old.keys,
                records: old.records,
                spans: old.spans,
                chunks: old.chunks,
            };
            (young, ArenaMark::default(), Vec::new())
        };
        Sweep {
            strings: vec![UNKNOWN; young.ends.len()],
            records: vec![UNKNOWN; young.records.len()],
            spans: vec![UNKNOWN; young.spans.count()],
            lists: HashMap::new(),
            shapes: HashMap::new(),
            chunk_strings: HashMap::new(),
            chunk_records: HashMap::new(),
            chunk_lists: HashMap::new(),
            chunk_shapes: HashMap::new(),
            seen_chunks,
            list_slack: old.list_slack.map(|(start, _)| start),
            mutated_old: Vec::new(),
            arena: self,
            mark,
            young,
        }
    }
}

impl Drop for Sweep<'_> {
    fn drop(&mut self) {
        for &(first, swept) in &self.mutated_old {
            if swept > 0 && !self.arena.mutated_old_lists.contains(&first) {
                self.arena.mutated_old_lists.push(first);
            }
        }
        if self.seen_chunks.is_empty() {
            return;
        }
        let Some(last_seen) = self.seen_chunks.iter().rposition(|&seen| seen) else {
            self.arena.chunks.clear();
            return;
        };
        self.arena.chunks.truncate(last_seen + 1);
        let mut empty: Option<Arc<LazyBacking>> = None;
        let mut backings: Vec<usize> = Vec::new();
        let mut chunk_bytes = 0usize;
        for (idx, chunk) in self.arena.chunks.iter_mut().enumerate() {
            if !self.seen_chunks[idx] {
                if chunk.row_count != 0
                    || !chunk.backing.data.blocks.is_empty()
                    || chunk.materialized().is_some()
                {
                    let blank = empty.get_or_insert_with(empty_lazy_backing).clone();
                    *chunk = LazyChunk::new(blank, 0, 0);
                }
                continue;
            }
            let ptr = Arc::as_ptr(&chunk.backing) as usize;
            if !backings.contains(&ptr) {
                backings.push(ptr);
                chunk_bytes = chunk_bytes
                    .saturating_add(chunk.backing.data.total_bytes)
                    .saturating_add(chunk.backing.data.offsets.len() * size_of::<u32>());
            }
            if chunk.backing.data.snapshot.is_none()
                && let Some(data) = chunk.materialized()
            {
                chunk_bytes = chunk_bytes
                    .saturating_add(data.text.len())
                    .saturating_add(data.ends.len() * size_of::<u32>())
                    .saturating_add(data.items.len() * size_of::<Value>())
                    .saturating_add(data.keys.len() * size_of::<StringId>())
                    .saturating_add(data.records.len() * size_of::<(TableRange, TableRange)>());
            }
        }
        self.count(chunk_bytes);
    }
}

impl Sweep<'_> {
    fn count(&mut self, bytes: usize) {
        self.arena.bytes = (self.arena.bytes + bytes).min(self.arena.limit());
    }

    fn string(&mut self, id: StringId) -> StringId {
        if is_lazy(id.0) {
            let (chunk_idx, local) = lazy_parts(id.0);
            let Some(rel) = chunk_idx.checked_sub(self.mark.chunks) else {
                if let Some(seen) = self.seen_chunks.get_mut(chunk_idx) {
                    *seen = true;
                }
                return id;
            };
            if let Some(&kept) = self.chunk_strings.get(&id.0) {
                return StringId(DYNAMIC | kept);
            }
            let text = self.young.chunks[rel]
                .string(chunk_idx, local)
                .unwrap_or("")
                .to_owned();
            let kept = self.arena.ends.len() as u32;
            self.arena.text.push_str(&text);
            self.arena.ends.push(self.arena.text.len() as u32);
            self.count(text.len() + size_of::<u32>());
            self.chunk_strings.insert(id.0, kept);
            return StringId(DYNAMIC | kept);
        }
        let Some(at) = id.0.checked_sub(DYNAMIC + self.mark.ends as u32) else {
            return id;
        };
        let at = at as usize;
        if self.strings[at] == UNKNOWN {
            let start = if at == 0 { 0 } else { self.young.ends[at - 1] };
            let text = &self.young.text[start as usize..self.young.ends[at] as usize];
            self.strings[at] = self.arena.ends.len() as u32;
            self.arena.text.push_str(text);
            self.arena.ends.push(self.arena.text.len() as u32);
            let bytes = text.len() + size_of::<u32>();
            self.count(bytes);
        }
        StringId(DYNAMIC | self.strings[at])
    }

    fn items(&mut self, range: TableRange) -> TableRange {
        self.items_with_slack(range, 0)
    }

    fn items_with_slack(&mut self, range: TableRange, slack: usize) -> TableRange {
        let from = range.start as usize - self.mark.items;
        let start = self.arena.items.len();
        let end = start + range.count as usize + slack;
        self.arena.items.resize(end, Value::Null);
        for at in 0..range.count as usize {
            let value = self.value(self.young.items[from + at]);
            self.arena.items[start + at] = value;
        }
        self.count(range.count as usize * size_of::<Value>());
        TableRange { start: start as u32, ..range }
    }

    fn shape(&mut self, range: TableRange) -> TableRange {
        if range.count == 0 {
            let start = range.start.min(self.mark.keys as u32);
            return TableRange { start, count: 0 };
        }
        if ((range.start + range.count) as usize) <= self.mark.keys {
            return range;
        }
        let known = self.shapes.get(&(range.start, range.count)).copied();
        let start = known.unwrap_or_else(|| {
            let base = range.start as usize;
            let keys: Vec<_> = (0..range.count as usize)
                .map(|at| {
                    let idx = base + at;
                    let key = if idx < self.mark.keys {
                        self.arena.keys[idx]
                    } else {
                        self.young.keys[idx - self.mark.keys]
                    };
                    self.string(key)
                })
                .collect();
            let start = self.arena.keys.len() as u32;
            self.count(size_of_val(keys.as_slice()));
            self.arena.keys.extend(keys);
            self.shapes.insert((range.start, range.count), start);
            start
        });
        TableRange { start, ..range }
    }

    fn record(&mut self, id: u32) -> u32 {
        if is_lazy(id) {
            let (chunk_idx, local) = lazy_parts(id);
            let Some(rel) = chunk_idx.checked_sub(self.mark.chunks) else {
                if let Some(seen) = self.seen_chunks.get_mut(chunk_idx) {
                    *seen = true;
                }
                return id;
            };
            if let Some(&kept) = self.chunk_records.get(&id) {
                return DYNAMIC | kept;
            }
            let (keys_range, vals_copy, local_keys) = {
                let data = self.young.chunks[rel].data(chunk_idx);
                let (kr, vr) = data.records[local];
                let vals = data.items[vr.start as usize..(vr.start + vr.count) as usize].to_vec();
                let lk = if kr.start >= CHUNKED {
                    let s = (kr.start - CHUNKED) as usize;
                    Some(data.keys[s..s + kr.count as usize].to_vec())
                } else {
                    None
                };
                (kr, vals, lk)
            };
            let shape = if let Some(lk) = local_keys {
                let key = (rel, keys_range.start, keys_range.count);
                let start = if let Some(&s) = self.chunk_shapes.get(&key) {
                    s
                } else {
                    let moved: Vec<_> = lk.into_iter().map(|k| self.string(k)).collect();
                    let s = self.arena.keys.len() as u32;
                    self.count(size_of_val(moved.as_slice()));
                    self.arena.keys.extend(moved);
                    self.chunk_shapes.insert(key, s);
                    s
                };
                TableRange {
                    start,
                    count: keys_range.count,
                }
            } else {
                self.shape(keys_range)
            };
            let start = self.arena.items.len();
            self.arena.items.resize(start + vals_copy.len(), Value::Null);
            for (i, v) in vals_copy.into_iter().enumerate() {
                let moved = self.value(v);
                self.arena.items[start + i] = moved;
            }
            self.count(keys_range.count as usize * size_of::<Value>());
            let vals = TableRange {
                start: start as u32,
                count: keys_range.count,
            };
            let kept = self.arena.records.len() as u32;
            self.arena.records.push((shape, vals));
            self.count(size_of::<(TableRange, TableRange)>());
            self.chunk_records.insert(id, kept);
            return DYNAMIC | kept;
        }
        let Some(at) = id.checked_sub(DYNAMIC + self.mark.records as u32) else {
            return id;
        };
        if self.records[at as usize] == UNKNOWN {
            let (keys, values) = self.young.records[at as usize];
            let made = (self.shape(keys), self.items(values));
            self.records[at as usize] = self.arena.records.len() as u32;
            self.arena.records.push(made);
            self.count(size_of::<(TableRange, TableRange)>());
        }
        DYNAMIC | self.records[at as usize]
    }

    fn list(&mut self, range: TableRange) -> TableRange {
        if range.start < DYNAMIC {
            return range;
        }
        if is_lazy(range.start) {
            if range.count == 0 {
                return TableRange {
                    start: DYNAMIC | self.mark.items as u32,
                    count: 0,
                };
            }
            let (chunk_idx, local) = lazy_parts(range.start);
            let Some(rel) = chunk_idx.checked_sub(self.mark.chunks) else {
                if let Some(seen) = self.seen_chunks.get_mut(chunk_idx) {
                    *seen = true;
                }
                return range;
            };
            if let Some(&kept) = self.chunk_lists.get(&(range.start, range.count)) {
                return TableRange {
                    start: DYNAMIC | kept,
                    ..range
                };
            }
            let vals = {
                let data = self.young.chunks[rel].data(chunk_idx);
                data.items[local..local + range.count as usize].to_vec()
            };
            let start = self.arena.items.len();
            self.arena.items.resize(start + vals.len(), Value::Null);
            for (i, v) in vals.into_iter().enumerate() {
                let moved = self.value(v);
                self.arena.items[start + i] = moved;
            }
            self.count(range.count as usize * size_of::<Value>());
            self.chunk_lists.insert((range.start, range.count), start as u32);
            return TableRange {
                start: DYNAMIC | start as u32,
                ..range
            };
        }
        let first = range.start - DYNAMIC;
        if range.count == 0 {
            let start = DYNAMIC | first.min(self.mark.items as u32);
            return TableRange { start, count: 0 };
        }
        if (first as usize) < self.mark.items {
            if let Some((_, swept)) = self.mutated_old.iter_mut().find(|(start, _)| *start == first) {
                let from = *swept as usize;
                let end = range.count as usize;
                if from < end {
                    *swept = range.count;
                    for at in from..end {
                        let value = self.arena.items[first as usize + at];
                        let moved = self.value(value);
                        self.arena.items[first as usize + at] = moved;
                    }
                }
            }
            return range;
        }
        let known = self.lists.get(&(first, range.count)).copied();
        let start = known.unwrap_or_else(|| {
            let slack = if self.list_slack == Some(range.start) {
                let want = if range.count >= 64 { 128 } else { 16 };
                want.min(super::COLLECTION_LIMIT.saturating_sub(range.count as usize))
            } else {
                0
            };
            let start = self
                .items_with_slack(TableRange { start: first, ..range }, slack)
                .start;
            if slack > 0 {
                self.arena.list_slack = Some((DYNAMIC | start, range.count + slack as u32));
            }
            self.lists.insert((first, range.count), start);
            start
        });
        TableRange { start: DYNAMIC | start, ..range }
    }

    fn span(&mut self, id: u32) -> u32 {
        let Some(at) = id.checked_sub(DYNAMIC + self.mark.spans.0 as u32) else {
            return id;
        };
        if self.spans[at as usize] == UNKNOWN {
            let (text, mut runs, plain) = self.young.spans.taken(at as usize, self.mark.spans.1);
            let text = self.string(text);
            for run in &mut runs {
                run.attributes = self.value(run.attributes);
            }
            let (made, bytes) = self.arena.spans.keep(text, &runs, plain);
            self.spans[at as usize] = made;
            self.count(bytes);
        }
        DYNAMIC | self.spans[at as usize]
    }

    pub(crate) fn value(&mut self, value: Value) -> Value {
        match value {
            Value::String(id) => Value::String(self.string(id)),
            Value::List(range) => Value::List(self.list(range)),
            Value::Record(id) => Value::Record(self.record(id)),
            Value::Spans(id) => Value::Spans(self.span(id)),
            other => other,
        }
    }

    pub(crate) fn values(&mut self, values: &mut [Value]) {
        for value in values {
            *value = self.value(*value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::session::Input;
    use crate::values::Values;

    #[test]
    fn empty_nested_and_shared_values_survive_a_sweep_once() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(&[
            ("name", Input::Text("a")),
            ("none", Input::Record(&[])),
            ("tags", Input::List(&[Input::Text(""), Input::List(&[]), Input::Int(3)])),
        ]);
        let old = record.value(&constants, &mut arena).unwrap();
        let mark = arena.mark();
        arena.push_text("dropped").unwrap();
        let new = record.value(&constants, &mut arena).unwrap();
        let bare = Input::Record(&[]).value(&constants, &mut arena).unwrap();
        let Value::List(range) = arena.list(&[old, new, bare, new]).unwrap() else { panic!() };
        let tail = Value::List(TableRange { start: range.start + 1, count: 3 });
        let end = Value::List(TableRange { start: range.start + 4, count: 0 });
        let mut held = [Value::List(range), tail, end, new, old, bare, Value::List(range), Value::Int(4)];
        let read = |arena: &Arena, value| Values { constants: &constants, arena }.text(value).unwrap();
        let wanted = held.map(|value| read(&arena, value));
        let used = arena.used_bytes();
        arena.sweep(mark).values(&mut held);
        assert_eq!(held.map(|value| read(&arena, value)), wanted);
        assert_eq!((held[0], held[4]), (held[6], old));
        let Value::List(range) = held[0] else { panic!() };
        let items = Values { constants: &constants, arena: &arena }.list(range).unwrap();
        assert_eq!((items[1], items[3]), (held[3], held[3]));
        assert!(arena.used_bytes() < used + 3 * size_of::<Value>());
        arena.sweep(mark).values(&mut held[3..4]);
        assert_eq!(read(&arena, held[3]), wanted[3]);
        assert!(arena.used_bytes() < used);
    }

    fn import_test_lazy(arena: &mut Arena, constants: &Constants<'_>, base_id: i64, rows: usize) -> Value {
        let mut packer = crate::values::lazy::CompactPacker::new(rows);
        for i in 0..rows {
            packer.begin_row();
            packer.emit_int((base_id + i as i64).to_le_bytes());
            let label = format!("row-{}", base_id + i as i64);
            packer.emit_text(label.as_bytes());
            packer.end_row();
        }
        let data = packer.finish(Box::new([]));
        let mut chunks = Vec::new();
        let mut first = 0usize;
        while first < rows {
            let take = (rows - first).min(32);
            chunks.push((first as u32, take as u16));
            first += take;
        }
        let charge = data.total_bytes + data.offsets.len() * size_of::<u32>() + rows * size_of::<Value>();
        arena
            .import_lazy_rows(
                constants,
                data,
                &chunks,
                &["id", "label"],
                [0; 32],
                [0; 32],
                true,
                charge,
            )
            .unwrap()
            .unwrap()
    }

    #[test]
    fn compact_preserves_unmaterialized_lazy_chunks_and_reclaims_dead_ones() {
        let constants = Constants::default();
        let mut arena = Arena {
            app: true,
            ..Default::default()
        };
        let list_a = import_test_lazy(&mut arena, &constants, 100, 128);
        let list_b = import_test_lazy(&mut arena, &constants, 1000, 128);
        assert_eq!(arena.chunk_count(), 8);
        assert_eq!(arena.materialized_chunks(), 0);
        let reserve = arena.mark();

        let Value::List(range_a) = list_a else { panic!() };
        let items_a = Values { constants: &constants, arena: &arena }
            .list(range_a)
            .unwrap()
            .to_vec();
        let Value::Record(first_rec) = items_a[0] else { panic!() };
        let patched = arena.with_field(first_rec, 0, Value::Int(999)).unwrap();
        let lazy_str = Values { constants: &constants, arena: &arena }
            .record(first_rec)
            .unwrap()
            .1[1];
        assert_eq!(arena.materialized_chunks(), 1);
        for _ in 0..64 {
            arena.push_text("temporary young garbage payload").unwrap();
        }
        let _dead_b = list_b;

        let mut held = [list_a, patched];
        let before_compact = arena.used_bytes();
        arena.compact(reserve).values(&mut held);
        assert_eq!(arena.chunk_count(), 4);
        assert_eq!(arena.materialized_chunks(), 1);
        assert!(arena.used_bytes() < before_compact);

        let view = Values { constants: &constants, arena: &arena };
        assert_eq!(view.text(held[1]).unwrap(), "{id: 999, label: row-100}");
        let Value::List(new_range_a) = held[0] else { panic!() };
        let new_items_a = view.list(new_range_a).unwrap().to_vec();
        assert_eq!(new_items_a.len(), 128);
        assert_eq!(view.text(new_items_a[100]).unwrap(), "{id: 200, label: row-200}");
        assert_eq!(arena.materialized_chunks(), 2);

        let mut keep_tail = [new_items_a[100], lazy_str];
        arena.compact(ArenaMark::default()).values(&mut keep_tail);
        assert_eq!(arena.chunk_count(), 4);
        assert_eq!(arena.chunks[1].row_count, 0);
        assert_eq!(arena.chunks[2].row_count, 0);
        let view = Values { constants: &constants, arena: &arena };
        assert_eq!(view.text(keep_tail[0]).unwrap(), "{id: 200, label: row-200}");
        assert_eq!(view.text(keep_tail[1]).unwrap(), "row-100");

        let mut empty: [Value; 0] = [];
        arena.compact(ArenaMark::default()).values(&mut empty);
        assert_eq!(arena.chunk_count(), 0);
        assert!(arena.used_bytes() < 256);
    }

    #[test]
    fn old_mutated_lazy_list_survives_sweeps_and_keeps_append_slack() {
        let constants = Constants::default();
        let mut arena = Arena {
            app: true,
            ..Default::default()
        };
        let list = import_test_lazy(&mut arena, &constants, 10, 64);
        let Value::List(mut range) = list else { panic!() };
        assert!(arena.list_append_room(range) >= 64);
        let mark = arena.mark();
        let start = (range.start - DYNAMIC) as usize;
        let Value::Record(first_rec) = arena.list_item(start, 0) else { panic!() };
        let edited = arena.with_field(first_rec, 0, Value::Int(777)).unwrap();
        let appended = Input::Record(&[("id", Input::Int(999)), ("label", Input::Text("tail"))])
            .value(&constants, &mut arena)
            .unwrap();
        for _ in 0..32 {
            arena.push_text("discarded temporary string").unwrap();
        }
        arena.set_list_item(start, 0, edited);
        arena.set_list_item(start, range.count as usize, appended);
        range.count += 1;
        arena.note_old_list_mutated(range, mark);

        let mut held = [Value::List(range), Value::List(TableRange { count: 64, ..range })];
        arena.sweep(mark).values(&mut held);
        assert_eq!(held[0], Value::List(range));
        assert!(arena.list_append_room(range) >= 63);

        for _ in 0..32 {
            arena.push_text("more discarded temporary string").unwrap();
        }
        arena.sweep(mark).values(&mut held);

        let view = Values { constants: &constants, arena: &arena };
        let items = view.list(range).unwrap();
        assert_eq!(items.len(), 65);
        assert_eq!(view.text(items[0]).unwrap(), "{id: 777, label: row-10}");
        assert_eq!(view.text(items[1]).unwrap(), "{id: 11, label: row-11}");
        assert_eq!(view.text(items[64]).unwrap(), "{id: 999, label: tail}");

        arena.compact(mark).values(&mut held);
        let Value::List(compacted) = held[0] else { panic!() };
        let view = Values { constants: &constants, arena: &arena };
        let items = view.list(compacted).unwrap();
        assert_eq!(items.len(), 65);
        assert_eq!(view.text(items[0]).unwrap(), "{id: 777, label: row-10}");
        assert_eq!(view.text(items[64]).unwrap(), "{id: 999, label: tail}");
    }
}
