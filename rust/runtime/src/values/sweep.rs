use super::{
    Arena, ArenaMark, CHUNKED, DYNAMIC, KNOWN_ORDERS, LazyBacking, LazyChunk, TableRange, is_lazy,
    lazy_parts,
};
use crate::hashing::Map;
use crate::model::{StringId, Value};
use crate::span_storage::SpanStorage;
use std::sync::Arc;

const UNKNOWN: u32 = u32::MAX;
const MAX_PRESERVED_KEYS: usize = 4096;
const MAX_PRESERVED_TEXT: usize = 64 * 1024;
const MAX_SCRATCH_TEXT: usize = 128 * 1024;
const MAX_SCRATCH_VEC: usize = 8_192;
const MAX_SCRATCH_MAP: usize = 2_048;

#[inline(always)]
fn pack_range(start: u32, count: u32) -> u64 {
    (u64::from(start) << 32) | u64::from(count)
}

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

#[derive(Default)]
pub(super) struct SweepScratch {
    text: String,
    ends: Vec<u32>,
    items: Vec<Value>,
    keys: Vec<StringId>,
    records: Vec<(TableRange, TableRange)>,
    strings: Vec<u32>,
    record_map: Vec<u32>,
    spans_map: Vec<u32>,
    lists: Map<u64, u32>,
    shapes: Map<u64, u32>,
}

impl SweepScratch {
    fn clear_and_trim(&mut self) {
        self.text.clear();
        if self.text.capacity() > MAX_SCRATCH_TEXT {
            self.text.shrink_to(MAX_SCRATCH_TEXT);
        }
        self.ends.clear();
        if self.ends.capacity() > MAX_SCRATCH_VEC {
            self.ends.shrink_to(MAX_SCRATCH_VEC);
        }
        self.items.clear();
        if self.items.capacity() > MAX_SCRATCH_VEC {
            self.items.shrink_to(MAX_SCRATCH_VEC);
        }
        self.keys.clear();
        if self.keys.capacity() > MAX_SCRATCH_VEC {
            self.keys.shrink_to(MAX_SCRATCH_VEC);
        }
        self.records.clear();
        if self.records.capacity() > MAX_SCRATCH_VEC {
            self.records.shrink_to(MAX_SCRATCH_VEC);
        }
        self.strings.clear();
        if self.strings.capacity() > MAX_SCRATCH_VEC {
            self.strings.shrink_to(MAX_SCRATCH_VEC);
        }
        self.record_map.clear();
        if self.record_map.capacity() > MAX_SCRATCH_VEC {
            self.record_map.shrink_to(MAX_SCRATCH_VEC);
        }
        self.spans_map.clear();
        if self.spans_map.capacity() > MAX_SCRATCH_VEC {
            self.spans_map.shrink_to(MAX_SCRATCH_VEC);
        }
        self.lists.clear();
        if self.lists.capacity() > MAX_SCRATCH_MAP {
            self.lists.shrink_to(MAX_SCRATCH_MAP);
        }
        self.shapes.clear();
        if self.shapes.capacity() > MAX_SCRATCH_MAP {
            self.shapes.shrink_to(MAX_SCRATCH_MAP);
        }
    }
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
    lists: Map<u64, u32>,
    shapes: Map<u64, u32>,
    last_shapes: [(u64, u32); 4],
    saved_shapes: [(u32, u32); KNOWN_ORDERS],
    has_saved_shapes: bool,
    chunk_strings: Map<u32, u32>,
    chunk_records: Map<u32, u32>,
    chunk_lists: Map<u64, u32>,
    chunk_shapes: Map<(usize, u32, u32), u32>,
    seen_chunks: Vec<bool>,
    list_slack: Option<u32>,
    mutated_old: Vec<(u32, u32)>,
    scratch: Option<Box<SweepScratch>>,
}

impl Arena {
    pub(crate) fn sweep(&mut self, mark: ArenaMark) -> Sweep<'_> {
        let list_slack = self.list_slack.map(|(start, _)| start);
        let mutated_old = std::mem::take(&mut self.mutated_old_lists)
            .into_iter()
            .filter(|&first| (first as usize) < mark.items)
            .map(|first| (first, 0u32))
            .collect();
        let mut saved_shapes = [(UNKNOWN, 0u32); KNOWN_ORDERS];
        let mut has_saved_shapes = false;
        for (slot, known) in saved_shapes.iter_mut().zip(self.orders.known.iter()) {
            if let Some(shape) = known.shape
                && (shape.start + shape.count) as usize > mark.keys
            {
                *slot = (shape.start, shape.count);
                has_saved_shapes = true;
            }
        }
        let text = self.ends[..mark.ends].last().copied().unwrap_or(0) as usize;
        let chunks = self.chunks.split_off(mark.chunks);
        let mut scratch = self.sweep_scratch.take().unwrap_or_default();
        scratch.text.clear();
        scratch.text.push_str(&self.text[text..]);
        scratch.ends.clear();
        let base_text = text as u32;
        scratch
            .ends
            .extend(self.ends[mark.ends..].iter().map(|&end| end - base_text));
        let items = &self.items[mark.items..];
        let items = if items.len() > MAX_SCRATCH_VEC {
            items.to_vec()
        } else {
            scratch.items.extend_from_slice(items);
            std::mem::take(&mut scratch.items)
        };
        scratch.keys.clear();
        scratch.keys.extend_from_slice(&self.keys[mark.keys..]);
        scratch.records.clear();
        scratch
            .records
            .extend_from_slice(&self.records[mark.records..]);
        let spans = self.spans.after(mark.spans);
        scratch.strings.clear();
        scratch.strings.resize(scratch.ends.len(), UNKNOWN);
        scratch.record_map.clear();
        scratch.record_map.resize(scratch.records.len(), UNKNOWN);
        scratch.spans_map.clear();
        scratch.spans_map.resize(spans.count(), UNKNOWN);
        scratch.lists.clear();
        scratch.shapes.clear();
        let young = Young {
            text: std::mem::take(&mut scratch.text),
            ends: std::mem::take(&mut scratch.ends),
            items,
            keys: std::mem::take(&mut scratch.keys),
            records: std::mem::take(&mut scratch.records),
            spans,
            chunks,
        };
        let strings = std::mem::take(&mut scratch.strings);
        let records = std::mem::take(&mut scratch.record_map);
        let spans_map = std::mem::take(&mut scratch.spans_map);
        let lists = std::mem::take(&mut scratch.lists);
        let shapes = std::mem::take(&mut scratch.shapes);
        self.rewind(mark);
        Sweep {
            strings,
            records,
            spans: spans_map,
            lists,
            shapes,
            last_shapes: [(u64::MAX, UNKNOWN); 4],
            saved_shapes,
            has_saved_shapes,
            chunk_strings: Map::default(),
            chunk_records: Map::default(),
            chunk_lists: Map::default(),
            chunk_shapes: Map::default(),
            seen_chunks: Vec::new(),
            list_slack,
            mutated_old,
            scratch: Some(scratch),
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
            lists: Map::default(),
            shapes: Map::default(),
            last_shapes: [(u64::MAX, UNKNOWN); 4],
            saved_shapes: [(UNKNOWN, 0); KNOWN_ORDERS],
            has_saved_shapes: false,
            chunk_strings: Map::default(),
            chunk_records: Map::default(),
            chunk_lists: Map::default(),
            chunk_shapes: Map::default(),
            seen_chunks,
            list_slack: old.list_slack.map(|(start, _)| start),
            mutated_old: Vec::new(),
            scratch: None,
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
        if !self.seen_chunks.is_empty() {
            if let Some(last_seen) = self.seen_chunks.iter().rposition(|&seen| seen) {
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
            } else {
                self.arena.chunks.clear();
            }
        }
        if self.has_saved_shapes {
            for (known, &(start, count)) in self
                .arena
                .orders
                .known
                .iter_mut()
                .zip(self.saved_shapes.iter())
            {
                if start != UNKNOWN
                    && known.shape.is_none()
                    && let Some(&moved) = self.shapes.get(&pack_range(start, count))
                {
                    known.shape = Some(TableRange { start: moved, count });
                }
            }
        }
        if let Some(mut scratch) = self.scratch.take() {
            scratch.text = std::mem::take(&mut self.young.text);
            scratch.ends = std::mem::take(&mut self.young.ends);
            if self.young.items.len() <= MAX_SCRATCH_VEC {
                scratch.items = std::mem::take(&mut self.young.items);
            }
            scratch.keys = std::mem::take(&mut self.young.keys);
            scratch.records = std::mem::take(&mut self.young.records);
            scratch.strings = std::mem::take(&mut self.strings);
            scratch.record_map = std::mem::take(&mut self.records);
            scratch.spans_map = std::mem::take(&mut self.spans);
            scratch.lists = std::mem::take(&mut self.lists);
            scratch.shapes = std::mem::take(&mut self.shapes);
            scratch.clear_and_trim();
            self.arena.sweep_scratch = Some(scratch);
        }
    }
}

impl Sweep<'_> {
    #[inline(always)]
    fn count(&mut self, bytes: usize) {
        self.arena.bytes = (self.arena.bytes + bytes).min(self.arena.limit());
    }

    #[inline(always)]
    fn string(&mut self, id: StringId) -> StringId {
        if id.0 < DYNAMIC {
            return id;
        }
        if is_lazy(id.0) {
            return self.lazy_string(id);
        }
        let Some(at) = id.0.checked_sub(DYNAMIC + self.mark.ends as u32) else {
            return id;
        };
        let at = at as usize;
        let mapped = self.strings[at];
        if mapped != UNKNOWN {
            return StringId(DYNAMIC | mapped);
        }
        let start = if at == 0 { 0 } else { self.young.ends[at - 1] };
        let text = &self.young.text[start as usize..self.young.ends[at] as usize];
        let next = self.arena.ends.len() as u32;
        self.strings[at] = next;
        self.arena.text.push_str(text);
        self.arena.ends.push(self.arena.text.len() as u32);
        self.count(text.len() + size_of::<u32>());
        StringId(DYNAMIC | next)
    }

    #[cold]
    #[inline(never)]
    fn lazy_string(&mut self, id: StringId) -> StringId {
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
        StringId(DYNAMIC | kept)
    }

    #[inline(always)]
    fn items(&mut self, range: TableRange) -> TableRange {
        self.items_with_slack(range, 0)
    }

    #[inline(always)]
    fn copy_young_string(
        young: &Young,
        mark_ends: usize,
        strings: &mut [u32],
        arena: &mut Arena,
        id: StringId,
    ) -> StringId {
        let Some(at) = id.0.checked_sub(DYNAMIC + mark_ends as u32) else {
            return id;
        };
        let at = at as usize;
        let mapped = strings[at];
        if mapped != UNKNOWN {
            return StringId(DYNAMIC | mapped);
        }
        let start = if at == 0 { 0 } else { young.ends[at - 1] };
        let text = &young.text[start as usize..young.ends[at] as usize];
        let next = arena.ends.len() as u32;
        strings[at] = next;
        arena.text.push_str(text);
        arena.ends.push(arena.text.len() as u32);
        arena.bytes = (arena.bytes + text.len() + size_of::<u32>()).min(arena.limit());
        StringId(DYNAMIC | next)
    }

    fn items_with_slack(&mut self, range: TableRange, slack: usize) -> TableRange {
        let from = range.start as usize - self.mark.items;
        let count = range.count as usize;
        let start = self.arena.items.len();
        self.arena.items.reserve(count + slack);
        let mut first_nested = count;
        for (at, &item) in self.young.items[from..from + count].iter().enumerate() {
            match item {
                Value::String(id) if id.0 >= DYNAMIC && !is_lazy(id.0) => {
                    let moved = Self::copy_young_string(
                        &self.young,
                        self.mark.ends,
                        &mut self.strings,
                        self.arena,
                        id,
                    );
                    self.arena.items.push(Value::String(moved));
                }
                Value::String(id) if id.0 >= DYNAMIC => {
                    first_nested = at;
                    break;
                }
                Value::List(inner) if inner.start >= DYNAMIC => {
                    first_nested = at;
                    break;
                }
                Value::Record(id) if id >= DYNAMIC => {
                    first_nested = at;
                    break;
                }
                Value::Spans(id) if id >= DYNAMIC => {
                    first_nested = at;
                    break;
                }
                plain => self.arena.items.push(plain),
            }
        }
        if first_nested < count {
            self.arena
                .items
                .extend_from_slice(&self.young.items[from + first_nested..from + count]);
            if slack > 0 {
                self.arena.items.resize(start + count + slack, Value::Null);
            }
            for at in first_nested..count {
                match self.young.items[from + at] {
                    Value::String(id) if id.0 >= DYNAMIC => {
                        self.arena.items[start + at] = Value::String(self.string(id));
                    }
                    Value::List(inner) if inner.start >= DYNAMIC => {
                        self.arena.items[start + at] = Value::List(self.list(inner));
                    }
                    Value::Record(id) if id >= DYNAMIC => {
                        self.arena.items[start + at] = Value::Record(self.record(id));
                    }
                    Value::Spans(id) if id >= DYNAMIC => {
                        self.arena.items[start + at] = Value::Spans(self.span(id));
                    }
                    _ => {}
                }
            }
        } else if slack > 0 {
            self.arena.items.resize(start + count + slack, Value::Null);
        }
        self.count(count * size_of::<Value>());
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
        let packed = pack_range(range.start, range.count);
        for slot in &self.last_shapes {
            if slot.0 == packed {
                return TableRange { start: slot.1, ..range };
            }
        }
        let start = if let Some(&known) = self.shapes.get(&packed) {
            known
        } else {
            let base = range.start as usize;
            let count = range.count as usize;
            let start = self.arena.keys.len() as u32;
            self.arena.keys.reserve(count);
            for at in 0..count {
                let idx = base + at;
                let key = if idx < self.mark.keys {
                    self.arena.keys[idx]
                } else {
                    self.young.keys[idx - self.mark.keys]
                };
                let moved = self.string(key);
                self.arena.keys.push(moved);
            }
            self.count(count * size_of::<StringId>());
            self.shapes.insert(packed, start);
            start
        };
        self.last_shapes[3] = self.last_shapes[2];
        self.last_shapes[2] = self.last_shapes[1];
        self.last_shapes[1] = self.last_shapes[0];
        self.last_shapes[0] = (packed, start);
        TableRange { start, ..range }
    }

    fn record(&mut self, id: u32) -> u32 {
        if id < DYNAMIC {
            return id;
        }
        if is_lazy(id) {
            return self.lazy_record(id);
        }
        let Some(at) = id.checked_sub(DYNAMIC + self.mark.records as u32) else {
            return id;
        };
        let at = at as usize;
        let mapped = self.records[at];
        if mapped != UNKNOWN {
            return DYNAMIC | mapped;
        }
        let (keys, values) = self.young.records[at];
        let made = (self.shape(keys), self.items(values));
        let next = self.arena.records.len() as u32;
        self.records[at] = next;
        self.arena.records.push(made);
        self.count(size_of::<(TableRange, TableRange)>());
        DYNAMIC | next
    }

    #[cold]
    #[inline(never)]
    fn lazy_record(&mut self, id: u32) -> u32 {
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
                let s = self.arena.keys.len() as u32;
                self.arena.keys.reserve(lk.len());
                for k in lk {
                    let moved = self.string(k);
                    self.arena.keys.push(moved);
                }
                self.count(keys_range.count as usize * size_of::<StringId>());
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
        self.arena.items.reserve(vals_copy.len());
        self.arena.items.extend_from_slice(&vals_copy);
        for (i, v) in vals_copy.into_iter().enumerate() {
            match v {
                Value::String(id) if id.0 >= DYNAMIC => {
                    self.arena.items[start + i] = Value::String(self.string(id));
                }
                Value::List(inner) if inner.start >= DYNAMIC => {
                    self.arena.items[start + i] = Value::List(self.list(inner));
                }
                Value::Record(id) if id >= DYNAMIC => {
                    self.arena.items[start + i] = Value::Record(self.record(id));
                }
                Value::Spans(id) if id >= DYNAMIC => {
                    self.arena.items[start + i] = Value::Spans(self.span(id));
                }
                _ => {}
            }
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
        DYNAMIC | kept
    }

    fn list(&mut self, range: TableRange) -> TableRange {
        if range.start < DYNAMIC {
            return range;
        }
        if is_lazy(range.start) {
            return self.lazy_list(range);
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
        let packed = pack_range(first, range.count);
        let start = if let Some(&known) = self.lists.get(&packed) {
            known
        } else {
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
            self.lists.insert(packed, start);
            start
        };
        TableRange { start: DYNAMIC | start, ..range }
    }

    #[cold]
    #[inline(never)]
    fn lazy_list(&mut self, range: TableRange) -> TableRange {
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
        let packed = pack_range(range.start, range.count);
        if let Some(&kept) = self.chunk_lists.get(&packed) {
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
        self.arena.items.reserve(vals.len());
        self.arena.items.extend_from_slice(&vals);
        for (i, v) in vals.into_iter().enumerate() {
            match v {
                Value::String(id) if id.0 >= DYNAMIC => {
                    self.arena.items[start + i] = Value::String(self.string(id));
                }
                Value::List(inner) if inner.start >= DYNAMIC => {
                    self.arena.items[start + i] = Value::List(self.list(inner));
                }
                Value::Record(id) if id >= DYNAMIC => {
                    self.arena.items[start + i] = Value::Record(self.record(id));
                }
                Value::Spans(id) if id >= DYNAMIC => {
                    self.arena.items[start + i] = Value::Spans(self.span(id));
                }
                _ => {}
            }
        }
        self.count(range.count as usize * size_of::<Value>());
        self.chunk_lists.insert(packed, start as u32);
        TableRange {
            start: DYNAMIC | start as u32,
            ..range
        }
    }

    fn span(&mut self, id: u32) -> u32 {
        if id < DYNAMIC {
            return id;
        }
        let Some(at) = id.checked_sub(DYNAMIC + self.mark.spans.0 as u32) else {
            return id;
        };
        let at = at as usize;
        if self.spans[at] == UNKNOWN {
            let (text, mut runs, plain) = self.young.spans.taken(at, self.mark.spans.1);
            let text = self.string(text);
            for run in &mut runs {
                run.attributes = self.value(run.attributes);
            }
            let (made, bytes) = self.arena.spans.keep(text, &runs, plain);
            self.spans[at] = made;
            self.count(bytes);
        }
        DYNAMIC | self.spans[at]
    }

    #[inline(always)]
    pub(crate) fn value(&mut self, value: Value) -> Value {
        match value {
            Value::String(id) if id.0 >= DYNAMIC => Value::String(self.string(id)),
            Value::List(range) if range.start >= DYNAMIC => Value::List(self.list(range)),
            Value::Record(id) if id >= DYNAMIC => Value::Record(self.record(id)),
            Value::Spans(id) if id >= DYNAMIC => Value::Spans(self.span(id)),
            other => other,
        }
    }

    pub(crate) fn values(&mut self, values: &mut [Value]) {
        for value in values {
            match *value {
                Value::String(id) if id.0 >= DYNAMIC => *value = Value::String(self.string(id)),
                Value::List(range) if range.start >= DYNAMIC => *value = Value::List(self.list(range)),
                Value::Record(id) if id >= DYNAMIC => *value = Value::Record(self.record(id)),
                Value::Spans(id) if id >= DYNAMIC => *value = Value::Spans(self.span(id)),
                _ => {}
            }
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
    fn a_text_of_a_lazy_chunk_is_written_like_any_other() {
        let constants = Constants::default();
        let mut arena = Arena {
            app: true,
            ..Default::default()
        };
        let Value::List(rows) = import_test_lazy(&mut arena, &constants, 100, 64) else { panic!() };
        let view = Values { constants: &constants, arena: &arena };
        let Value::Record(row) = view.list(rows).unwrap()[40] else { panic!() };
        let label = view.record(row).unwrap().1[1];
        let made = arena.written(|arena| {
            arena.write(&constants, label)?;
            arena.write(&constants, label)
        });
        let view = Values { constants: &constants, arena: &arena };
        assert_eq!(view.text(made.unwrap()).unwrap(), "row-140row-140");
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

    #[test]
    fn large_sweeps_leave_the_small_item_buffer_in_place() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mark = arena.mark();
        let small = [Value::Int(1); 32];
        let mut roots = [arena.list(&small).unwrap()];
        arena.sweep(mark).values(&mut roots);
        let capacity = arena.sweep_scratch.as_ref().unwrap().items.capacity();
        assert!(capacity >= small.len() && capacity < MAX_SCRATCH_VEC);
        let large: Vec<_> = (0..20_000).map(Value::Int).collect();
        roots[0] = arena.list(&large).unwrap();
        for _ in 0..3 {
            arena.sweep(mark).values(&mut roots);
            let spare = &arena.sweep_scratch.as_ref().unwrap().items;
            assert!(spare.is_empty());
            assert_eq!(spare.capacity(), capacity);
            let Value::List(range) = roots[0] else {
                panic!()
            };
            let view = Values {
                constants: &constants,
                arena: &arena,
            };
            assert_eq!(view.list(range).unwrap(), large);
        }
        arena.sweep(mark).values(&mut []);
        roots[0] = arena.list(&small).unwrap();
        arena.sweep(mark).values(&mut roots);
        assert_eq!(
            arena.sweep_scratch.as_ref().unwrap().items.capacity(),
            capacity
        );
    }

    #[test]
    fn sweep_reuses_scratch_preserves_known_order_shapes_and_compact_drops_scratch() {
        let constants = Constants::from_strings(vec!["id", "title", "meta", "tag"]);
        let mut arena = Arena {
            app: true,
            ..Default::default()
        };
        let mark = arena.mark();
        let make_row = |arena: &mut Arena, i: i64| {
            let meta = Input::Record(&[
                ("tag", Input::Text("news")),
                ("score", Input::Int(i * 10)),
            ]);
            let extra = Input::Record(&[
                ("a", Input::Int(1)),
                ("b", Input::Bool(true)),
                ("c", Input::Text("leaf")),
            ]);
            let badge = Input::Record(&[
                ("x", Input::Int(i)),
                ("y", Input::Int(i + 1)),
                ("z", Input::Int(i + 2)),
                ("w", Input::Text("ok")),
            ]);
            Input::Record(&[
                ("id", Input::Int(i)),
                ("title", Input::Text("hello")),
                ("meta", meta),
                ("extra", extra),
                ("badge", badge),
            ])
            .value(&constants, arena)
            .unwrap()
        };
        let mut rows = Vec::new();
        for i in 0..8 {
            rows.push(make_row(&mut arena, i));
        }
        let mut list = arena.list(&rows).unwrap();
        let wanted = Values { constants: &constants, arena: &arena }.text(list).unwrap();

        let mut held = [list];
        arena.sweep(mark).values(&mut held);
        list = held[0];
        assert!(arena.sweep_scratch.is_some());
        assert_eq!(Values { constants: &constants, arena: &arena }.text(list).unwrap(), wanted);
        assert!(arena.orders.known.iter().any(|k| k.shape.is_some()));

        let next_row = make_row(&mut arena, 99);
        let Value::List(list_range) = list else { panic!() };
        let old_learned = Values { constants: &constants, arena: &arena }
            .list(list_range)
            .unwrap()[7];
        let (Value::Record(old_id), Value::Record(new_id)) = (old_learned, next_row) else {
            panic!()
        };
        let view = Values { constants: &constants, arena: &arena };
        let (old_keys, _) = view.record(old_id).unwrap();
        let (new_keys, _) = view.record(new_id).unwrap();
        assert!(std::ptr::eq(old_keys.as_ptr(), new_keys.as_ptr()));

        let mut held2 = [list, next_row];
        let wanted_next = view.text(next_row).unwrap();
        arena.sweep(mark).values(&mut held2);
        assert!(arena.sweep_scratch.is_some());
        let view = Values { constants: &constants, arena: &arena };
        assert_eq!(view.text(held2[0]).unwrap(), wanted);
        assert_eq!(view.text(held2[1]).unwrap(), wanted_next);

        arena.compact(mark).values(&mut held2);
        assert!(arena.sweep_scratch.is_none());
        let view = Values { constants: &constants, arena: &arena };
        assert_eq!(view.text(held2[0]).unwrap(), wanted);
        assert_eq!(view.text(held2[1]).unwrap(), wanted_next);
    }
}
