mod snapshot;
pub(crate) use snapshot::Snapshot;
use crate::binary::Constants;
use crate::model::{TableRange, Value};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use crate::values::{
    Arena, CHUNK_ROWS, COLLECTION_LIMIT, Error, Known, MAX_CHUNKS, MAX_LOCAL, Result,
    STRING_BYTES, VALUE_DEPTH,
    lazy::{
        BLOCK_ROWS, CompactData, CompactPacker, HUNDREDTHS, LazyWireShape, TAG_EMPTY_LIST,
        TAG_EMPTY_STRING, TAG_INT_I16, TAG_INT_U8, TAG_PACKED_F32, TAG_PACKED_F64,
        TAG_PACKED_HUNDREDTHS, TAG_SHORT_STRING,
    },
};

const LIMIT: Error = Error::Limit("input value");
const MALFORMED: Error = Error::Unsupported("malformed rows");
const SMALL: usize = 32;
pub(super) const MAX_WIRE_SHAPES: usize = 1024;

#[derive(Clone)]
pub(super) struct WireShapeDef<'a> {
    pub(super) names: Vec<&'a str>,
    pub(super) total_name_bytes: usize,
    pub(super) keys_bytes: usize,
    pub(super) ascii_unique: bool,
    pub(super) sorted_input: bool,
    pub(super) input_for_sorted: [u8; SMALL],
    pub(super) sorted_for_input: [u8; SMALL],
    pub(super) sorted_names: [&'a str; SMALL],
    pub(super) global_id: u16,
}

#[derive(Clone, Default)]
pub(super) struct WireShapes<'a> {
    defs: Vec<WireShapeDef<'a>>,
    global: Option<Vec<LazyWireShape>>,
}

impl<'a> WireShapes<'a> {
    fn with_global(global: Vec<LazyWireShape>) -> Self {
        Self {
            defs: Vec::new(),
            global: Some(global),
        }
    }

    fn take_global(mut self) -> Vec<LazyWireShape> {
        self.global.take().unwrap_or_default()
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.defs.len()
    }

    #[inline]
    pub(super) fn get(&self, id: usize) -> Option<&WireShapeDef<'a>> {
        self.defs.get(id)
    }

    pub(super) fn define(&mut self, id: usize, names: Vec<&'a str>) -> Option<usize> {
        if id != self.defs.len() || self.defs.len() >= MAX_WIRE_SHAPES {
            return None;
        }
        let n = names.len();
        let mut total_name_bytes = 0usize;
        let mut keys_bytes = 0usize;
        let mut ascii = true;
        let mut sorted = true;
        for (i, &name) in names.iter().enumerate() {
            total_name_bytes += name.len();
            keys_bytes += name.len() + size_of::<u32>() + size_of::<u32>();
            if !name.is_ascii() {
                ascii = false;
            }
            if i > 0 && names[i - 1] >= name {
                sorted = false;
            }
        }
        let mut sorted_names = [""; SMALL];
        let mut input_for_sorted = [0u8; SMALL];
        let mut sorted_for_input = [0u8; SMALL];
        let mut ascii_unique = false;
        if ascii && n > 0 && n <= SMALL {
            if sorted {
                sorted_names[..n].copy_from_slice(&names[..n]);
                for i in 0..n {
                    input_for_sorted[i] = i as u8;
                    sorted_for_input[i] = i as u8;
                }
                ascii_unique = true;
            } else {
                let mut order = [0usize; SMALL];
                for i in 0..n {
                    order[i] = i;
                }
                order[..n].sort_by(|&a, &b| names[a].cmp(names[b]));
                if order[..n].windows(2).all(|w| names[w[0]] != names[w[1]]) {
                    for (sp, &ip) in order[..n].iter().enumerate() {
                        sorted_names[sp] = names[ip];
                        input_for_sorted[sp] = ip as u8;
                        sorted_for_input[ip] = sp as u8;
                    }
                    ascii_unique = true;
                }
            }
        }
        let global_id = if let Some(global) = self.global.as_mut() {
            if let Some(found) = global.iter().position(|g| {
                g.names.len() == names.len()
                    && g.names.iter().zip(&names).all(|(a, b)| a.as_ref() == *b)
            }) {
                found as u16
            } else {
                if global.len() >= MAX_WIRE_SHAPES {
                    return None;
                }
                let gid = global.len() as u16;
                global.push(LazyWireShape {
                    names: names.iter().map(|&s| s.into()).collect(),
                    field_count: n as u16,
                    ascii_unique,
                    sorted_input: sorted,
                    input_for_sorted,
                    sorted_for_input,
                });
                gid
            }
        } else {
            id as u16
        };
        self.defs.push(WireShapeDef {
            names,
            total_name_bytes,
            keys_bytes,
            ascii_unique,
            sorted_input: sorted,
            input_for_sorted,
            sorted_for_input,
            sorted_names,
            global_id,
        });
        Some(id)
    }

    #[inline]
    pub(super) fn truncate(&mut self, len: usize) {
        self.defs.truncate(len);
    }

    fn to_lazy(&self) -> Box<[LazyWireShape]> {
        self.defs
            .iter()
            .map(|def| LazyWireShape {
                names: def.names.iter().map(|&s| s.into()).collect(),
                field_count: def.names.len() as u16,
                ascii_unique: def.ascii_unique,
                sorted_input: def.sorted_input,
                input_for_sorted: def.input_for_sorted,
                sorted_for_input: def.sorted_for_input,
            })
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Amounts {
    pub(crate) values: usize,
    pub(crate) records: usize,
    pub(crate) texts: usize,
    pub(crate) bytes: usize,
}

struct RowShape<'a> {
    n: usize,
    names: [&'a str; SMALL],
    input_for_sorted: [u8; SMALL],
    sorted_for_input: [u8; SMALL],
    sorted_input: bool,
}

pub struct Rows<'a> {
    data: &'a [u8],
    count: usize,
    amounts: Amounts,
    compact: Option<Arc<CompactData>>,
    chunks: Vec<(u32, u16)>,
    shape: Option<RowShape<'a>>,
    v2: bool,
    v2_shapes: WireShapes<'a>,
    v2_shapes_before: usize,
    input_bytes: usize,
    nested_shape_bytes: usize,
    max_rel_depth: u8,
    max_collection: u32,
    lazy_ok: bool,
    broken: AtomicBool,
}

impl std::fmt::Debug for Rows<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut data = self.data;
        let mut shapes = self.v2_shapes.clone();
        shapes.truncate(self.v2_shapes_before);
        let mut list = f.debug_list();
        while super::packet::one_with_shapes(&mut data, self.v2, &mut shapes, |row| {
            list.entry(&row);
        })
        .is_some()
        {}
        list.finish()
    }
}

const NESTED_KEYS: usize = 8;
const NESTED_SHAPES: usize = 4;

#[derive(Clone, Copy)]
struct WireKeyMatch {
    len: u16,
    span_start: u16,
    w0: u64,
    w1: u64,
}

impl WireKeyMatch {
    const EMPTY: Self = Self {
        len: 0,
        span_start: 0,
        w0: 0,
        w1: 0,
    };

    #[inline]
    fn from_wire(wire: &[u8], span_start: u16) -> Self {
        let len = wire.len();
        let (w0, w1) = if len <= 8 && len >= 4 {
            (
                u32::from_ne_bytes(*wire.first_chunk::<4>().unwrap()) as u64,
                u32::from_ne_bytes(*wire.last_chunk::<4>().unwrap()) as u64,
            )
        } else if len > 8 && len <= 16 {
            (
                u64::from_ne_bytes(*wire.first_chunk::<8>().unwrap()),
                u64::from_ne_bytes(*wire.last_chunk::<8>().unwrap()),
            )
        } else {
            (0, 0)
        };
        Self {
            len: len as u16,
            span_start,
            w0,
            w1,
        }
    }

    #[inline(always)]
    fn matches_and_advance<'a>(&self, cur: &mut &'a [u8], wire_keys: &[u8]) -> bool {
        let len = self.len as usize;
        let Some((got, after)) = cur.split_at_checked(len) else {
            return false;
        };
        let ok = if len <= 8 {
            let a0 = u32::from_ne_bytes(*got.first_chunk::<4>().unwrap());
            let a1 = u32::from_ne_bytes(*got.last_chunk::<4>().unwrap());
            ((a0 ^ self.w0 as u32) | (a1 ^ self.w1 as u32)) == 0
        } else if len <= 16 {
            let a0 = u64::from_ne_bytes(*got.first_chunk::<8>().unwrap());
            let a1 = u64::from_ne_bytes(*got.last_chunk::<8>().unwrap());
            ((a0 ^ self.w0) | (a1 ^ self.w1)) == 0
        } else {
            let s = self.span_start as usize;
            got == &wire_keys[s..s + len]
        };
        if ok {
            *cur = after;
        }
        ok
    }

    #[inline(always)]
    fn matches_short<'a>(&self, cur: &mut &'a [u8]) -> bool {
        let len = self.len as usize;
        let Some((got, after)) = cur.split_at_checked(len) else {
            return false;
        };
        let ok = if len <= 8 {
            let a0 = u32::from_ne_bytes(*got.first_chunk::<4>().unwrap());
            let a1 = u32::from_ne_bytes(*got.last_chunk::<4>().unwrap());
            ((a0 ^ self.w0 as u32) | (a1 ^ self.w1 as u32)) == 0
        } else {
            let a0 = u64::from_ne_bytes(*got.first_chunk::<8>().unwrap());
            let a1 = u64::from_ne_bytes(*got.last_chunk::<8>().unwrap());
            ((a0 ^ self.w0) | (a1 ^ self.w1)) == 0
        };
        if ok {
            *cur = after;
        }
        ok
    }
}

#[derive(Clone, Copy)]
struct NestedWireShape {
    n: u8,
    keys: [WireKeyMatch; NESTED_KEYS],
    total_name_bytes: usize,
}

impl NestedWireShape {
    const EMPTY: Self = Self {
        n: 0,
        keys: [WireKeyMatch::EMPTY; NESTED_KEYS],
        total_name_bytes: 0,
    };
}

struct NestedShapes {
    shapes: [NestedWireShape; NESTED_SHAPES],
    len: usize,
}

impl Default for NestedShapes {
    fn default() -> Self {
        Self {
            shapes: [NestedWireShape::EMPTY; NESTED_SHAPES],
            len: 0,
        }
    }
}

struct PassStats {
    amounts: Amounts,
    input_bytes: usize,
    nested_keys: usize,
    nested_shape_bytes: usize,
    seen_shapes: [u64; 16],
    seen_next: usize,
    seen_v2: [u64; 16],
    max_rel_depth: u8,
    max_collection: u32,
}

impl Default for PassStats {
    fn default() -> Self {
        Self {
            amounts: Amounts::default(),
            input_bytes: 0,
            nested_keys: 0,
            nested_shape_bytes: 0,
            seen_shapes: [0; 16],
            seen_next: 0,
            seen_v2: [0; 16],
            max_rel_depth: 0,
            max_collection: 0,
        }
    }
}

struct MatchShape {
    n: usize,
    wire_keys: Vec<u8>,
    key_matches: [WireKeyMatch; SMALL],
    total_name_bytes: usize,
}

struct WireShape<'a> {
    shape: RowShape<'a>,
    matcher: MatchShape,
}

impl<'a> Rows<'a> {
    pub(super) fn read(
        data: &mut &'a [u8],
        count: usize,
        level: usize,
        left: &mut usize,
        shapes: &mut WireShapes<'a>,
        v2: bool,
    ) -> Option<Self> {
        let base_len = data.len();
        let v2_shapes_before = shapes.len();
        let mut stats = PassStats::default();
        let mut nested = NestedShapes::default();
        let mut cursor = Cursor(data);
        let mut chunks = Vec::with_capacity(count.div_ceil(CHUNK_ROWS));
        let mut chunk_first = 0u32;
        let mut chunk_rows = 0u16;
        let mut chunk_values = 0usize;
        let mut chunk_texts = 0usize;
        let mut chunk_records = 0usize;
        let mut lazy_ok = count <= COLLECTION_LIMIT && base_len <= u32::MAX as usize;
        let mut wire_shape: Option<WireShape<'a>> = None;
        let mut v2_row_shape: Option<(usize, usize, usize)> = None;
        let mut packer = lazy_ok.then(|| CompactPacker::with_capacity(count, base_len));

        for row_idx in 0..count {
            let row_start = base_len - cursor.0.len();
            let prev_values = stats.amounts.values;
            let prev_texts = stats.amounts.texts + stats.nested_keys;
            let prev_records = stats.amounts.records;
            if row_idx == 0 {
                if let Some(p) = packer.as_mut() {
                    p.begin_row();
                }
                if v2 && cursor.0.first().is_some_and(|&t| t == 17 || t == 18) {
                    v2_row_shape = cursor.pass_first_v2_row(
                        level,
                        left,
                        &mut stats,
                        &mut nested,
                        shapes,
                        packer.as_mut(),
                    )?;
                    if v2_row_shape.is_none() {
                        lazy_ok = false;
                        packer = None;
                    } else if let Some(p) = packer.as_mut() {
                        p.end_row();
                    }
                } else {
                    wire_shape = cursor.pass_first_row(
                        level,
                        left,
                        &mut stats,
                        &mut nested,
                        shapes,
                        v2,
                        packer.as_mut(),
                    )?;
                    if wire_shape.is_none() {
                        lazy_ok = false;
                        packer = None;
                    } else if let Some(p) = packer.as_mut() {
                        p.end_row();
                    }
                }
            } else if let Some((expected_id, n, name_bytes)) = v2_row_shape {
                if let Some((&header, rest)) = cursor.0.split_first_chunk::<5>()
                    && header[0] == 18
                    && u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize
                        == expected_id
                {
                    if n > rest.len() {
                        return None;
                    }
                    *left = left.checked_sub(n)?;
                    cursor.0 = rest;
                    stats.amounts.values += n;
                    stats.amounts.records += 1;
                    stats.input_bytes = stats.input_bytes.saturating_add(16 + name_bytes);
                    if let Some(p) = packer.as_mut() {
                        p.begin_row();
                    }
                    cursor.pass_v2_fields(
                        n,
                        level + 1,
                        left,
                        &mut stats,
                        &mut nested,
                        shapes,
                        packer.as_mut(),
                    )?;
                    if let Some(p) = packer.as_mut() {
                        p.end_row();
                    }
                } else {
                    v2_row_shape = None;
                    lazy_ok = false;
                    packer = None;
                    cursor.pass(level, 1, left, &mut stats, &mut nested, shapes, v2, None)?;
                }
            } else if let Some(ref ws) = wire_shape {
                if let Some(p) = packer.as_mut() {
                    p.begin_row();
                }
                if !cursor.pass_shaped_row(
                    &ws.matcher,
                    level,
                    left,
                    &mut stats,
                    &mut nested,
                    shapes,
                    v2,
                    packer.as_mut(),
                )? {
                    wire_shape = None;
                    lazy_ok = false;
                    packer = None;
                    cursor = Cursor(&data[row_start..]);
                    stats.amounts.values = prev_values;
                    stats.amounts.records = prev_records;
                    cursor.pass(level, 1, left, &mut stats, &mut nested, shapes, v2, None)?;
                } else if let Some(p) = packer.as_mut() {
                    p.end_row();
                }
            } else {
                cursor.pass(level, 1, left, &mut stats, &mut nested, shapes, v2, None)?;
            }
            if lazy_ok {
                let dv = stats.amounts.values - prev_values;
                let dt = (stats.amounts.texts + stats.nested_keys) - prev_texts;
                let dr = stats.amounts.records - prev_records;
                if dv > MAX_LOCAL || dt > MAX_LOCAL || dr > MAX_LOCAL {
                    lazy_ok = false;
                    packer = None;
                } else if chunk_rows > 0
                    && (chunk_rows as usize >= CHUNK_ROWS
                        || chunk_values + dv > MAX_LOCAL
                        || chunk_texts + dt > MAX_LOCAL
                        || chunk_records + dr > MAX_LOCAL)
                {
                    chunks.push((chunk_first, chunk_rows));
                    chunk_first = row_idx as u32;
                    chunk_rows = 1;
                    chunk_values = dv;
                    chunk_texts = dt;
                    chunk_records = dr;
                } else {
                    chunk_rows += 1;
                    chunk_values += dv;
                    chunk_texts += dt;
                    chunk_records = dr + chunk_records;
                }
            }
        }
        if lazy_ok && chunk_rows > 0 {
            chunks.push((chunk_first, chunk_rows));
        }
        let rows_len = base_len - cursor.0.len();
        let (rows, rest) = data.split_at(rows_len);
        *data = rest;
        let lazy_ok = lazy_ok && chunks.len() <= MAX_CHUNKS;
        let shape = if let Some((sid, _, _)) = v2_row_shape {
            let def = shapes.get(sid)?;
            Some(RowShape {
                n: def.names.len(),
                names: def.sorted_names,
                input_for_sorted: def.input_for_sorted,
                sorted_for_input: def.sorted_for_input,
                sorted_input: def.sorted_input,
            })
        } else {
            wire_shape.map(|ws| ws.shape)
        };
        let wire_shapes_lazy = if lazy_ok && v2 {
            shapes.to_lazy()
        } else {
            Box::new([])
        };
        let compact = lazy_ok
            .then(|| packer.map(|p| p.finish(wire_shapes_lazy)))
            .flatten();
        let v2_shapes = if v2 {
            shapes.clone()
        } else {
            WireShapes::default()
        };
        Some(Self {
            data: rows,
            count,
            amounts: stats.amounts,
            compact,
            chunks,
            shape,
            v2,
            v2_shapes,
            v2_shapes_before,
            input_bytes: stats.input_bytes,
            nested_shape_bytes: stats.nested_shape_bytes,
            max_rel_depth: stats.max_rel_depth,
            max_collection: stats.max_collection,
            lazy_ok,
            broken: AtomicBool::new(false),
        })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn bytes(&self) -> &'a [u8] {
        self.data
    }

    pub(super) fn is_broken(&self) -> bool {
        self.broken.load(Relaxed)
    }

    pub(super) fn import(
        &self,
        constants: &Constants<'_>,
        arena: &mut Arena,
        left: &mut usize,
        depth: usize,
    ) -> Result<Value> {
        if self.count > COLLECTION_LIMIT {
            return Err(LIMIT);
        }
        if let Some(shape) = &self.shape
            && let Some(compact) = &self.compact
            && self.lazy_ok
            && (self.max_collection as usize) <= COLLECTION_LIMIT
            && depth + self.max_rel_depth as usize <= VALUE_DEPTH
        {
            let Some(remaining) = left.checked_sub(self.input_bytes) else {
                return Err(LIMIT);
            };
            let arena_charge = self.count * size_of::<Value>()
                + self.amounts.values * size_of::<Value>()
                + self.amounts.records * size_of::<(TableRange, TableRange)>()
                + self.amounts.texts * size_of::<u32>()
                + self.amounts.bytes
                + self.nested_shape_bytes;
            if let Some(made) = arena.import_lazy_rows(
                constants,
                Arc::clone(compact),
                &self.chunks,
                &shape.names[..shape.n],
                shape.input_for_sorted,
                shape.sorted_for_input,
                shape.sorted_input,
                arena_charge,
            )? {
                *left = remaining;
                return Ok(made);
            }
        }
        arena.reserve(&self.amounts, self.count);
        let mut row = Cursor(self.data);
        let mut shapes = self.v2_shapes.clone();
        shapes.truncate(self.v2_shapes_before);
        let v2 = self.v2;
        let made = arena.import_items(None, self.count, |arena, _| {
            row.import(constants, arena, left, depth + 1, v2, &mut shapes)
        });
        if made == Err(MALFORMED) {
            self.broken.store(true, Relaxed);
        }
        made
    }
}

pub(crate) fn import_streamed_list(
    constants: &Constants<'_>,
    arena: &mut Arena,
    total: usize,
    mut fetch: impl FnMut(usize, usize, &mut Vec<u8>) -> bool,
) -> Result<Value> {
    if total == 0 {
        return Ok(arena.empty_list());
    }
    if total > COLLECTION_LIMIT {
        return Err(LIMIT);
    }
    let left_start = arena.limit().checked_sub(16).ok_or(LIMIT)?;
    let mut left_values = 2_000_000usize.saturating_sub(2).checked_sub(total).ok_or(MALFORMED)?;
    let mut stats = PassStats::default();
    let mut nested = NestedShapes::default();
    let mut chunks = Vec::with_capacity(total.div_ceil(CHUNK_ROWS));
    let mut chunk_first = 0u32;
    let mut chunk_rows = 0u16;
    let mut chunk_values = 0usize;
    let mut chunk_texts = 0usize;
    let mut chunk_records = 0usize;
    let mut lazy_ok = true;
    let mut owned_names: Vec<String> = Vec::new();
    let mut shape_meta: Option<([u8; SMALL], [u8; SMALL], bool)> = None;
    let mut matcher: Option<MatchShape> = None;
    let mut v2_row_global: Option<u16> = None;
    let mut global_shapes: Vec<LazyWireShape> = Vec::new();
    let mut packer = Some(CompactPacker::new(total));
    let mut chunk_buf = Vec::new();
    let mut start = 0usize;

    while start < total && lazy_ok {
        let want = BLOCK_ROWS.min(total - start);
        if !fetch(start, want, &mut chunk_buf) {
            return Err(MALFORMED);
        }
        let (v2, body) = if let Some(b) = chunk_buf.strip_prefix(b"LPI2\x06") {
            (true, b)
        } else if let Some(b) = chunk_buf.strip_prefix(b"LPI1\x06") {
            (false, b)
        } else if chunk_buf.starts_with(b"LPI2") && matches!(chunk_buf.get(4), Some(14..=16)) {
            lazy_ok = false;
            packer = None;
            break;
        } else {
            return Err(MALFORMED);
        };
        let Some((&count_bytes, mut rest)) = body.split_first_chunk::<4>() else {
            return Err(MALFORMED);
        };
        if u32::from_le_bytes(count_bytes) as usize != want {
            return Err(MALFORMED);
        }
        let mut chunk_shapes = WireShapes::with_global(std::mem::take(&mut global_shapes));
        let mut chunk_v2_row: Option<(usize, usize, usize)> = None;
        let mut cursor = Cursor(rest);
        for offset in 0..want {
            let row_idx = start + offset;
            let prev_values = stats.amounts.values;
            let prev_texts = stats.amounts.texts + stats.nested_keys;
            let prev_records = stats.amounts.records;
            if v2 && offset == 0 && cursor.0.first().is_some_and(|&t| t == 17 || t == 18) {
                if let Some(p) = packer.as_mut() {
                    p.begin_row();
                }
                let Some(info) = cursor.pass_first_v2_row(
                    4,
                    &mut left_values,
                    &mut stats,
                    &mut nested,
                    &mut chunk_shapes,
                    packer.as_mut(),
                ) else {
                    return Err(MALFORMED);
                };
                let Some((sid, n, name_bytes)) = info else {
                    lazy_ok = false;
                    packer = None;
                    break;
                };
                let def = chunk_shapes.get(sid).ok_or(MALFORMED)?;
                if row_idx == 0 {
                    owned_names = def.sorted_names[..n].iter().map(|&s| s.to_string()).collect();
                    shape_meta = Some((def.input_for_sorted, def.sorted_for_input, def.sorted_input));
                    v2_row_global = Some(def.global_id);
                } else if v2_row_global != Some(def.global_id) {
                    lazy_ok = false;
                    packer = None;
                    break;
                }
                if let Some(p) = packer.as_mut() {
                    p.end_row();
                }
                chunk_v2_row = Some((sid, n, name_bytes));
            } else if let Some((expected_id, n, name_bytes)) = chunk_v2_row {
                if let Some((&header, tail)) = cursor.0.split_first_chunk::<5>()
                    && header[0] == 18
                    && u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize
                        == expected_id
                {
                    if n > tail.len() {
                        return Err(MALFORMED);
                    }
                    let Some(next_left) = left_values.checked_sub(n) else {
                        return Err(MALFORMED);
                    };
                    left_values = next_left;
                    cursor.0 = tail;
                    stats.amounts.values += n;
                    stats.amounts.records += 1;
                    stats.input_bytes = stats.input_bytes.saturating_add(16 + name_bytes);
                    if let Some(p) = packer.as_mut() {
                        p.begin_row();
                    }
                    cursor
                        .pass_v2_fields(
                            n,
                            5,
                            &mut left_values,
                            &mut stats,
                            &mut nested,
                            &mut chunk_shapes,
                            packer.as_mut(),
                        )
                        .ok_or(MALFORMED)?;
                    if let Some(p) = packer.as_mut() {
                        p.end_row();
                    }
                } else {
                    lazy_ok = false;
                    packer = None;
                    break;
                }
            } else if row_idx == 0 {
                if let Some(p) = packer.as_mut() {
                    p.begin_row();
                }
                let Some(ws) = cursor.pass_first_row(
                    4,
                    &mut left_values,
                    &mut stats,
                    &mut nested,
                    &mut chunk_shapes,
                    v2,
                    packer.as_mut(),
                ) else {
                    return Err(MALFORMED);
                };
                let Some(ws) = ws else {
                    lazy_ok = false;
                    packer = None;
                    break;
                };
                if let Some(p) = packer.as_mut() {
                    p.end_row();
                }
                owned_names = ws.shape.names[..ws.shape.n]
                    .iter()
                    .map(|&s| s.to_string())
                    .collect();
                shape_meta = Some((
                    ws.shape.input_for_sorted,
                    ws.shape.sorted_for_input,
                    ws.shape.sorted_input,
                ));
                matcher = Some(ws.matcher);
            } else if let Some(ref ms) = matcher {
                if let Some(p) = packer.as_mut() {
                    p.begin_row();
                }
                let Some(matched) = cursor.pass_shaped_row(
                    ms,
                    4,
                    &mut left_values,
                    &mut stats,
                    &mut nested,
                    &mut chunk_shapes,
                    v2,
                    packer.as_mut(),
                ) else {
                    return Err(MALFORMED);
                };
                if !matched {
                    lazy_ok = false;
                    packer = None;
                    break;
                }
                if let Some(p) = packer.as_mut() {
                    p.end_row();
                }
            } else {
                lazy_ok = false;
                packer = None;
                break;
            }
            let dv = stats.amounts.values - prev_values;
            let dt = (stats.amounts.texts + stats.nested_keys) - prev_texts;
            let dr = stats.amounts.records - prev_records;
            if dv > MAX_LOCAL || dt > MAX_LOCAL || dr > MAX_LOCAL {
                lazy_ok = false;
                packer = None;
                break;
            }
            if chunk_rows > 0
                && (chunk_rows as usize >= CHUNK_ROWS
                    || chunk_values + dv > MAX_LOCAL
                    || chunk_texts + dt > MAX_LOCAL
                    || chunk_records + dr > MAX_LOCAL)
            {
                chunks.push((chunk_first, chunk_rows));
                chunk_first = row_idx as u32;
                chunk_rows = 1;
                chunk_values = dv;
                chunk_texts = dt;
                chunk_records = dr;
            } else {
                chunk_rows += 1;
                chunk_values += dv;
                chunk_texts += dt;
                chunk_records += dr;
            }
        }
        global_shapes = chunk_shapes.take_global();
        rest = cursor.0;
        if lazy_ok && !rest.is_empty() {
            return Err(MALFORMED);
        }
        start += want;
    }

    if lazy_ok && chunk_rows > 0 {
        chunks.push((chunk_first, chunk_rows));
    }

    if lazy_ok
        && chunks.len() <= MAX_CHUNKS
        && (stats.max_collection as usize) <= COLLECTION_LIMIT
        && (stats.max_rel_depth as usize) <= VALUE_DEPTH
        && let Some((input_for_sorted, sorted_for_input, sorted_input)) = shape_meta
        && let Some(p) = packer.take()
    {
        if left_start.checked_sub(stats.input_bytes).is_none() {
            return Err(LIMIT);
        }
        let arena_charge = total * size_of::<Value>()
            + stats.amounts.values * size_of::<Value>()
            + stats.amounts.records * size_of::<(TableRange, TableRange)>()
            + stats.amounts.texts * size_of::<u32>()
            + stats.amounts.bytes
            + stats.nested_shape_bytes;
        let mut name_refs = [""; SMALL];
        for (dst, src) in name_refs.iter_mut().zip(&owned_names) {
            *dst = src.as_str();
        }
        let compact = p.finish(global_shapes.into_boxed_slice());
        if let Some(made) = arena.import_lazy_rows(
            constants,
            compact,
            &chunks,
            &name_refs[..owned_names.len()],
            input_for_sorted,
            sorted_for_input,
            sorted_input,
            arena_charge,
        )? {
            return Ok(made);
        }
    }

    drop(packer);
    let mut left_input = left_start;
    let mut chunk_pos = 0usize;
    let mut chunk_v2 = false;
    let mut chunk_end = 0usize;
    let mut chunk_items: Vec<Value> = Vec::new();
    let made = arena.import_items(None, total, |arena, i| {
        if i % BLOCK_ROWS == 0 {
            let want = BLOCK_ROWS.min(total - i);
            if !fetch(i, want, &mut chunk_buf) {
                return Err(MALFORMED);
            }
            let (v2, tag, body) = if let Some(b) = chunk_buf.strip_prefix(b"LPI2") {
                let Some((&tag, rest)) = b.split_first() else {
                    return Err(MALFORMED);
                };
                if tag != 6 && !(14..=16).contains(&tag) {
                    return Err(MALFORMED);
                }
                (true, tag, rest)
            } else if let Some(b) = chunk_buf.strip_prefix(b"LPI1\x06") {
                (false, 6, b)
            } else {
                return Err(MALFORMED);
            };
            let Some((&count_bytes, tail)) = body.split_first_chunk::<4>() else {
                return Err(MALFORMED);
            };
            if u32::from_le_bytes(count_bytes) as usize != want {
                return Err(MALFORMED);
            }
            chunk_v2 = v2;
            chunk_pos = 9;
            chunk_end = chunk_buf.len();
            if v2 {
                chunk_items.clear();
                match tag {
                    6 => {
                        let mut cursor = Cursor(tail);
                        let mut shapes = WireShapes::default();
                        for _ in 0..want {
                            chunk_items.push(cursor.import(
                                constants,
                                arena,
                                &mut left_input,
                                1,
                                true,
                                &mut shapes,
                            )?);
                        }
                        if !cursor.0.is_empty() {
                            return Err(MALFORMED);
                        }
                    }
                    14 => {
                        let bytes = want.checked_mul(8).ok_or(MALFORMED)?;
                        if tail.len() != bytes {
                            return Err(MALFORMED);
                        }
                        left_input = left_input.checked_sub(16 * want).ok_or(LIMIT)?;
                        for c in tail.chunks_exact(8) {
                            chunk_items.push(Value::Double(f64::from_le_bytes([
                                c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7],
                            ])));
                        }
                    }
                    15 => {
                        let bytes = want.checked_mul(4).ok_or(MALFORMED)?;
                        if tail.len() != bytes {
                            return Err(MALFORMED);
                        }
                        left_input = left_input.checked_sub(16 * want).ok_or(LIMIT)?;
                        for c in tail.chunks_exact(4) {
                            chunk_items.push(Value::Double(f32::from_le_bytes([
                                c[0], c[1], c[2], c[3],
                            ]) as f64));
                        }
                    }
                    16 => {
                        if tail.len() != want {
                            return Err(MALFORMED);
                        }
                        left_input = left_input.checked_sub(16 * want).ok_or(LIMIT)?;
                        for &b in tail {
                            chunk_items.push(Value::Double(f64::from_bits(HUNDREDTHS[b as usize])));
                        }
                    }
                    _ => return Err(MALFORMED),
                }
                chunk_pos = chunk_end;
            }
        }
        if chunk_v2 {
            return Ok(chunk_items[i % BLOCK_ROWS]);
        }
        let mut cursor = Cursor(&chunk_buf[chunk_pos..]);
        let mut shapes = WireShapes::default();
        let item = cursor.import(constants, arena, &mut left_input, 1, false, &mut shapes)?;
        chunk_pos = chunk_end - cursor.0.len();
        if (i + 1) % BLOCK_ROWS == 0 || i + 1 == total {
            if chunk_pos != chunk_end {
                return Err(MALFORMED);
            }
        }
        Ok(item)
    })?;
    Ok(made)
}

#[inline]
fn chunk<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

#[inline]
pub(crate) fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    let n = a.len();
    if n != b.len() {
        return false;
    }
    match n {
        0..4 => a.iter().zip(b).all(|(a, b)| a == b),
        4..8 => {
            chunk::<4>(a, 0) == chunk::<4>(b, 0) && chunk::<4>(a, n - 4) == chunk::<4>(b, n - 4)
        }
        8..=16 => {
            chunk::<8>(a, 0) == chunk::<8>(b, 0) && chunk::<8>(a, n - 8) == chunk::<8>(b, n - 8)
        }
        _ => a == b,
    }
}

#[inline(always)]
fn valid_utf8(bytes: &[u8]) -> bool {
    let n = bytes.len();
    if n == 0 {
        return true;
    }
    if n < 8 {
        if n >= 4 {
            let a = u32::from_ne_bytes(*bytes.first_chunk::<4>().unwrap());
            let b = u32::from_ne_bytes(*bytes.last_chunk::<4>().unwrap());
            if (a | b) & 0x8080_8080 == 0 {
                return true;
            }
        } else if (bytes[0] | bytes[n >> 1] | bytes[n - 1]) < 0x80 {
            return true;
        }
        return valid_utf8_slow(bytes);
    }
    if n <= 16 {
        let a = u64::from_ne_bytes(*bytes.first_chunk::<8>().unwrap());
        let b = u64::from_ne_bytes(*bytes.last_chunk::<8>().unwrap());
        if (a | b) & 0x8080_8080_8080_8080 == 0 {
            return true;
        }
        return valid_utf8_slow(bytes);
    }
    let mut rest = bytes;
    while let Some((chunk, tail)) = rest.split_first_chunk::<16>() {
        let a = u64::from_ne_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        let b = u64::from_ne_bytes([
            chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14], chunk[15],
        ]);
        if (a | b) & 0x8080_8080_8080_8080 != 0 {
            return valid_utf8_slow(rest);
        }
        rest = tail;
    }
    if rest.len() >= 8 {
        let a = u64::from_ne_bytes(*rest.first_chunk::<8>().unwrap());
        let b = u64::from_ne_bytes(*rest.last_chunk::<8>().unwrap());
        if (a | b) & 0x8080_8080_8080_8080 == 0 {
            return true;
        }
        return valid_utf8_slow(rest);
    }
    let mut acc = 0u8;
    for &b in rest {
        acc |= b;
    }
    if acc < 0x80 {
        return true;
    }
    valid_utf8_slow(rest)
}

#[inline(never)]
fn valid_utf8_slow(bytes: &[u8]) -> bool {
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        let b0 = bytes[i];
        if b0 < 0x80 {
            i += 1;
            if i < n && bytes[i] < 0x80 {
                i += 1;
                while i + 8 <= n {
                    let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
                    if w & 0x8080_8080_8080_8080 != 0 {
                        break;
                    }
                    i += 8;
                }
            }
            continue;
        }
        if b0 < 0xE0 {
            if b0 >= 0xD0 {
                while i + 8 <= n {
                    let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
                    if (w & 0xC0F0_C0F0_C0F0_C0F0) != 0x80D0_80D0_80D0_80D0 {
                        break;
                    }
                    i += 8;
                }
                while i + 4 <= n {
                    let w = u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
                    if (w & 0xC0F0_C0F0) != 0x80D0_80D0 {
                        break;
                    }
                    i += 4;
                }
                if i >= n {
                    return true;
                }
                let b0 = bytes[i];
                if b0 < 0x80 || b0 >= 0xE0 {
                    continue;
                }
                if b0 < 0xC2 || i + 1 >= n || (bytes[i + 1] as i8) >= -64 {
                    return false;
                }
                i += 2;
                continue;
            }
            if b0 < 0xC2 || i + 1 >= n || (bytes[i + 1] as i8) >= -64 {
                return false;
            }
            i += 2;
        } else if b0 < 0xF0 {
            if i + 2 >= n {
                return false;
            }
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            if (b1 as i8) >= -64 || (b2 as i8) >= -64 {
                return false;
            }
            if (b0 == 0xE0 && b1 < 0xA0) || (b0 == 0xED && b1 >= 0xA0) {
                return false;
            }
            i += 3;
        } else if b0 <= 0xF4 {
            if i + 3 >= n {
                return false;
            }
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            let b3 = bytes[i + 3];
            if (b1 as i8) >= -64 || (b2 as i8) >= -64 || (b3 as i8) >= -64 {
                return false;
            }
            if (b0 == 0xF0 && b1 < 0x90) || (b0 == 0xF4 && b1 >= 0x90) {
                return false;
            }
            i += 4;
        } else {
            return false;
        }
    }
    true
}

#[inline(always)]
fn key_word_hash(key: &[u8]) -> u64 {
    let n = key.len();
    let first = if n >= 4 {
        u32::from_le_bytes(chunk::<4>(key, 0).unwrap()) as u64
    } else {
        key.first().copied().unwrap_or(0) as u64
    };
    let last = if n >= 4 {
        u32::from_le_bytes(chunk::<4>(key, n - 4).unwrap()) as u64
    } else {
        key.last().copied().unwrap_or(0) as u64
    };
    ((n as u64) << 48) ^ (first << 16) ^ last
}

#[derive(Clone, Copy)]
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        let (&byte, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(byte)
    }

    #[inline]
    fn eight(&mut self) -> Option<[u8; 8]> {
        let (&bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(bytes)
    }

    #[inline]
    fn count(&mut self) -> Option<usize> {
        let (&bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(bytes) as usize)
    }

    #[inline]
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.count()?;
        let (bytes, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(bytes)
    }

    fn pass_v2_fields(
        &mut self,
        n: usize,
        level: usize,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        mut packer: Option<&mut CompactPacker>,
    ) -> Option<()> {
        let mut run = self.0;
        for _ in 0..n {
            if matches!(self.0.first(), Some(6 | 7 | 17 | 18)) {
                if let Some(p) = packer.as_deref_mut() {
                    p.emit_raw(&run[..run.len() - self.0.len()]);
                }
                self.pass(level, 2, left, stats, nested, shapes, true, packer.as_deref_mut())?;
                run = self.0;
            } else {
                self.pass_inline_value(level, 2, left, stats, nested, shapes, true, None)?;
            }
        }
        if let Some(p) = packer {
            p.emit_raw(&run[..run.len() - self.0.len()]);
        }
        Some(())
    }

    fn pass_first_v2_row(
        &mut self,
        level: usize,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        mut packer: Option<&mut CompactPacker>,
    ) -> Option<Option<(usize, usize, usize)>> {
        if level >= 64 {
            return None;
        }
        let tag = self.byte()?;
        let id = self.count()?;
        let (n, total_name_bytes, ascii_unique) = if tag == 17 {
            let n = self.items(left, 5)?;
            if n > 0 && level == 63 {
                return None;
            }
            let mut names = Vec::with_capacity(n);
            for _ in 0..n {
                let key = self.bytes()?;
                if key.len() > STRING_BYTES {
                    return None;
                }
                names.push(std::str::from_utf8(key).ok()?);
            }
            shapes.define(id, names)?;
            let def = shapes.get(id)?;
            (n, def.total_name_bytes, def.ascii_unique)
        } else if tag == 18 {
            let def = shapes.get(id)?;
            let n = def.names.len();
            if n > self.0.len() || (n > 0 && level == 63) {
                return None;
            }
            *left = left.checked_sub(n)?;
            (n, def.total_name_bytes, def.ascii_unique)
        } else {
            return None;
        };
        stats.amounts.values += n;
        stats.amounts.records += 1;
        stats.input_bytes = stats.input_bytes.saturating_add(16 + total_name_bytes);
        stats.max_collection = stats.max_collection.max(n as u32);
        stats.max_rel_depth = stats.max_rel_depth.max(if n > 0 { 2 } else { 1 });
        let info = (ascii_unique && n > 0 && n <= SMALL).then_some((id, n, total_name_bytes));
        if info.is_none() {
            packer = None;
        }
        self.pass_v2_fields(n, level + 1, left, stats, nested, shapes, packer)?;
        Some(info)
    }

    fn pass_first_row(
        &mut self,
        level: usize,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        v2: bool,
        mut packer: Option<&mut CompactPacker>,
    ) -> Option<Option<WireShape<'a>>> {
        let save = *self;
        let save_left = *left;
        if level >= 63 || self.byte()? != 7 {
            *self = save;
            *left = save_left;
            self.pass(level, 1, left, stats, nested, shapes, v2, None)?;
            return Some(None);
        }
        let n = self.items(left, 5)?;
        if n == 0 || n > SMALL {
            *self = save;
            *left = save_left;
            self.pass(level, 1, left, stats, nested, shapes, v2, None)?;
            return Some(None);
        }
        stats.amounts.values += n;
        stats.amounts.records += 1;
        stats.input_bytes = stats.input_bytes.saturating_add(16);
        stats.max_collection = stats.max_collection.max(n as u32);
        stats.max_rel_depth = stats.max_rel_depth.max(2);
        let mut raw_names = [""; SMALL];
        let mut wire_keys = Vec::with_capacity(n * 12);
        let mut key_matches = [WireKeyMatch::EMPTY; SMALL];
        let mut total_name_bytes = 0usize;
        let mut ascii = true;
        let mut sorted = true;
        let mut keys_fit = true;
        for i in 0..n {
            let before_key = self.0;
            let key_bytes = self.bytes()?;
            if key_bytes.len() > STRING_BYTES {
                return None;
            }
            let name = std::str::from_utf8(key_bytes).ok()?;
            stats.input_bytes = stats.input_bytes.saturating_add(key_bytes.len());
            total_name_bytes += key_bytes.len();
            if !key_bytes.is_ascii() {
                ascii = false;
            }
            if i > 0 && raw_names[i - 1] >= name {
                sorted = false;
            }
            raw_names[i] = name;
            let wire_len = 4 + key_bytes.len();
            if wire_keys.len() + wire_len <= u16::MAX as usize {
                let s = wire_keys.len() as u16;
                let wire = &before_key[..wire_len];
                wire_keys.extend_from_slice(wire);
                key_matches[i] = WireKeyMatch::from_wire(wire, s);
            } else {
                keys_fit = false;
            }
            self.pass_inline_value(
                level + 1,
                2,
                left,
                stats,
                nested,
                shapes,
                v2,
                packer.as_deref_mut(),
            )?;
        }
        if !ascii || !keys_fit {
            return Some(None);
        }
        let mut names = [""; SMALL];
        let mut input_for_sorted = [0u8; SMALL];
        let mut sorted_for_input = [0u8; SMALL];
        if sorted {
            names[..n].copy_from_slice(&raw_names[..n]);
            for i in 0..n {
                input_for_sorted[i] = i as u8;
                sorted_for_input[i] = i as u8;
            }
        } else {
            let mut order = [0usize; SMALL];
            for i in 0..n {
                order[i] = i;
            }
            order[..n].sort_by(|&a, &b| raw_names[a].cmp(raw_names[b]));
            if !order[..n].windows(2).all(|w| raw_names[w[0]] != raw_names[w[1]]) {
                return Some(None);
            }
            for (sorted_pos, &input_pos) in order[..n].iter().enumerate() {
                names[sorted_pos] = raw_names[input_pos];
                input_for_sorted[sorted_pos] = input_pos as u8;
                sorted_for_input[input_pos] = sorted_pos as u8;
            }
        }
        Some(Some(WireShape {
            shape: RowShape {
                n,
                names,
                input_for_sorted,
                sorted_for_input,
                sorted_input: sorted,
            },
            matcher: MatchShape {
                n,
                wire_keys,
                key_matches,
                total_name_bytes,
            },
        }))
    }

    #[inline(always)]
    fn pass_shaped_row(
        &mut self,
        ms: &MatchShape,
        level: usize,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        v2: bool,
        mut packer: Option<&mut CompactPacker>,
    ) -> Option<bool> {
        let save_left = *left;
        let save_input = stats.input_bytes;
        let save_texts = stats.amounts.texts;
        let save_bytes = stats.amounts.bytes;
        let save_nested_keys = stats.nested_keys;
        let save_nested_shape = stats.nested_shape_bytes;
        let save_depth = stats.max_rel_depth;
        let save_coll = stats.max_collection;
        let save_shapes_len = shapes.len();
        let Some((&header, rest)) = self.0.split_first_chunk::<5>() else {
            return None;
        };
        if header[0] != 7 {
            return Some(false);
        }
        let n = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
        if n != ms.n {
            return Some(false);
        }
        if n > rest.len() / 5 {
            return None;
        }
        *left = left.checked_sub(n)?;
        let mut cur = Cursor(rest);
        stats.amounts.values += n;
        stats.amounts.records += 1;
        stats.input_bytes = stats.input_bytes.saturating_add(16 + ms.total_name_bytes);
        let wire_keys = ms.wire_keys.as_slice();
        for km in &ms.key_matches[..n] {
            if !km.matches_and_advance(&mut cur.0, wire_keys) {
                *left = save_left;
                stats.input_bytes = save_input;
                stats.amounts.texts = save_texts;
                stats.amounts.bytes = save_bytes;
                stats.nested_keys = save_nested_keys;
                stats.nested_shape_bytes = save_nested_shape;
                stats.max_rel_depth = save_depth;
                stats.max_collection = save_coll;
                shapes.truncate(save_shapes_len);
                return Some(false);
            }
            cur.pass_inline_value(
                level + 1,
                2,
                left,
                stats,
                nested,
                shapes,
                v2,
                packer.as_deref_mut(),
            )?;
        }
        self.0 = cur.0;
        Some(true)
    }

    #[inline(always)]
    fn pass_inline_value(
        &mut self,
        level: usize,
        rel_depth: u8,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        v2: bool,
        packer: Option<&mut CompactPacker>,
    ) -> Option<()> {
        match self.0 {
            [tag @ 0..=2, rest @ ..] => {
                self.0 = rest;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_tag(*tag);
                }
                Some(())
            }
            [TAG_EMPTY_STRING, rest @ ..] if v2 => {
                self.0 = rest;
                stats.amounts.texts += 1;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_tag(TAG_EMPTY_STRING);
                }
                Some(())
            }
            [TAG_EMPTY_LIST, rest @ ..] if v2 && level < 64 => {
                self.0 = rest;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_tag(TAG_EMPTY_LIST);
                }
                Some(())
            }
            [TAG_INT_U8, b, rest @ ..] if v2 => {
                let raw = [TAG_INT_U8, *b];
                self.0 = rest;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_raw(&raw);
                }
                Some(())
            }
            [TAG_INT_I16, b0, b1, rest @ ..] if v2 => {
                let raw = [TAG_INT_I16, *b0, *b1];
                self.0 = rest;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_raw(&raw);
                }
                Some(())
            }
            [TAG_SHORT_STRING, len, rest @ ..] if v2 => {
                let n = *len as usize;
                let (bytes, tail) = rest.split_at_checked(n)?;
                if !valid_utf8(bytes) {
                    return None;
                }
                let raw = &self.0[..2 + n];
                self.0 = tail;
                stats.amounts.texts += 1;
                stats.amounts.bytes += n;
                stats.input_bytes = stats.input_bytes.saturating_add(16 + n);
                if let Some(p) = packer {
                    if n == 0 {
                        p.emit_tag(TAG_EMPTY_STRING);
                    } else {
                        p.emit_raw(raw);
                    }
                }
                Some(())
            }
            [tag @ (3 | 4), rest @ ..] => {
                let (&bytes, tail) = rest.split_first_chunk::<8>()?;
                self.0 = tail;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    if *tag == 3 {
                        p.emit_int(bytes);
                    } else {
                        p.emit_double(bytes);
                    }
                }
                Some(())
            }
            [5, rest @ ..] => {
                self.0 = rest;
                self.pass_text(stats, packer)
            }
            [6, 0, 0, 0, 0, rest @ ..] if level < 64 => {
                self.0 = rest;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_empty_list();
                }
                Some(())
            }
            [TAG_PACKED_HUNDREDTHS, b0, b1, b2, b3, rest @ ..] if v2 && level < 64 => {
                let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
                *left = left.checked_sub(n)?;
                let raw = self.0.get(..5 + n)?;
                self.0 = rest.get(n..)?;
                stats.amounts.values += n;
                stats.max_collection = stats.max_collection.max(n as u32);
                stats.input_bytes = stats.input_bytes.saturating_add(16 + n * 16);
                if n > 0 {
                    if level == 63 {
                        return None;
                    }
                    stats.max_rel_depth = stats.max_rel_depth.max(rel_depth.saturating_add(1));
                }
                if let Some(p) = packer {
                    if n == 0 {
                        p.emit_empty_list();
                    } else {
                        p.emit_raw(raw);
                    }
                }
                Some(())
            }
            [TAG_PACKED_F64, b0, b1, b2, b3, rest @ ..] if v2 && level < 64 => {
                let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
                *left = left.checked_sub(n)?;
                let total = n.checked_mul(8)?;
                let raw = self.0.get(..5 + total)?;
                self.0 = rest.get(total..)?;
                stats.amounts.values += n;
                stats.max_collection = stats.max_collection.max(n as u32);
                stats.input_bytes = stats.input_bytes.saturating_add(16 + n * 16);
                if n > 0 {
                    if level == 63 {
                        return None;
                    }
                    stats.max_rel_depth = stats.max_rel_depth.max(rel_depth.saturating_add(1));
                }
                if let Some(p) = packer {
                    if n == 0 {
                        p.emit_empty_list();
                    } else {
                        p.emit_raw(raw);
                    }
                }
                Some(())
            }
            [TAG_PACKED_F32, b0, b1, b2, b3, rest @ ..] if v2 && level < 64 => {
                let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
                *left = left.checked_sub(n)?;
                let total = n.checked_mul(4)?;
                let raw = self.0.get(..5 + total)?;
                self.0 = rest.get(total..)?;
                stats.amounts.values += n;
                stats.max_collection = stats.max_collection.max(n as u32);
                stats.input_bytes = stats.input_bytes.saturating_add(16 + n * 16);
                if n > 0 {
                    if level == 63 {
                        return None;
                    }
                    stats.max_rel_depth = stats.max_rel_depth.max(rel_depth.saturating_add(1));
                }
                if let Some(p) = packer {
                    if n == 0 {
                        p.emit_empty_list();
                    } else {
                        p.emit_raw(raw);
                    }
                }
                Some(())
            }
            _ => self.pass(level, rel_depth, left, stats, nested, shapes, v2, packer),
        }
    }

    #[inline(always)]
    fn pass_cached_nested(
        &mut self,
        n: usize,
        level: usize,
        child_depth: u8,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        v2: bool,
        mut packer: Option<&mut CompactPacker>,
    ) -> Option<bool> {
        let len = nested.len;
        for idx in 0..len {
            if nested.shapes[idx].n as usize != n {
                continue;
            }
            let key0_src = self.0;
            let mut probe = self.0;
            if !nested.shapes[idx].keys[0].matches_short(&mut probe) {
                continue;
            }
            let key0_len = nested.shapes[idx].keys[0].len as usize;
            let save_cur = *self;
            let save_left = *left;
            let save_values = stats.amounts.values;
            let save_records = stats.amounts.records;
            let save_texts = stats.amounts.texts;
            let save_bytes = stats.amounts.bytes;
            let save_input = stats.input_bytes;
            let save_nested_keys = stats.nested_keys;
            let save_nested_shape = stats.nested_shape_bytes;
            let save_depth = stats.max_rel_depth;
            let save_coll = stats.max_collection;
            let save_shapes_len = shapes.len();
            let save_out = packer.as_deref().map(CompactPacker::buf_len);
            if let Some(p) = packer.as_deref_mut() {
                p.emit_record_header(n);
                p.emit_raw_wire_key(&key0_src[..key0_len]);
            }
            let mut cur = Cursor(probe);
            cur.pass_inline_value(
                level + 1,
                child_depth,
                left,
                stats,
                nested,
                shapes,
                v2,
                packer.as_deref_mut(),
            )?;
            let mut matched = true;
            for k in 1..n {
                let key_src = cur.0;
                if !nested.shapes[idx].keys[k].matches_short(&mut cur.0) {
                    matched = false;
                    break;
                }
                if let Some(p) = packer.as_deref_mut() {
                    let key_len = nested.shapes[idx].keys[k].len as usize;
                    p.emit_raw_wire_key(&key_src[..key_len]);
                }
                cur.pass_inline_value(
                    level + 1,
                    child_depth,
                    left,
                    stats,
                    nested,
                    shapes,
                    v2,
                    packer.as_deref_mut(),
                )?;
            }
            if matched {
                stats.input_bytes = stats
                    .input_bytes
                    .saturating_add(nested.shapes[idx].total_name_bytes);
                stats.nested_keys += n;
                self.0 = cur.0;
                return Some(true);
            }
            if let (Some(p), Some(out)) = (packer.as_deref_mut(), save_out) {
                p.truncate_buf(out);
            }
            *self = save_cur;
            *left = save_left;
            stats.amounts.values = save_values;
            stats.amounts.records = save_records;
            stats.amounts.texts = save_texts;
            stats.amounts.bytes = save_bytes;
            stats.input_bytes = save_input;
            stats.nested_keys = save_nested_keys;
            stats.nested_shape_bytes = save_nested_shape;
            stats.max_rel_depth = save_depth;
            stats.max_collection = save_coll;
            shapes.truncate(save_shapes_len);
        }
        Some(false)
    }

    fn pass(
        &mut self,
        level: usize,
        rel_depth: u8,
        left: &mut usize,
        stats: &mut PassStats,
        nested: &mut NestedShapes,
        shapes: &mut WireShapes<'a>,
        v2: bool,
        mut packer: Option<&mut CompactPacker>,
    ) -> Option<()> {
        if level >= 64 {
            return None;
        }
        stats.max_rel_depth = stats.max_rel_depth.max(rel_depth);
        let raw_start = self.0;
        match self.byte()? {
            tag @ 0..=2 => {
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_tag(tag);
                }
            }
            tag @ (3 | 4) => {
                let bytes = self.eight()?;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    if tag == 3 {
                        p.emit_int(bytes);
                    } else {
                        p.emit_double(bytes);
                    }
                }
            }
            5 => self.pass_text(stats, packer)?,
            6 => {
                let n = self.items(left, 1)?;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                stats.amounts.values += n;
                stats.max_collection = stats.max_collection.max(n as u32);
                if n == 0 {
                    if let Some(p) = packer {
                        p.emit_empty_list();
                    }
                    return Some(());
                }
                if level == 63 {
                    return None;
                }
                let child_depth = rel_depth.saturating_add(1);
                stats.max_rel_depth = stats.max_rel_depth.max(child_depth);
                if self.0[0].wrapping_sub(3) <= 1
                    && let Some(total) = n.checked_mul(9)
                    && let Some(body) = self.0.get(..total)
                {
                    if body[0] == 4
                        && let Some(p) = packer.as_deref_mut()
                        && p.try_emit_double_list(body, n)
                    {
                        self.0 = &self.0[total..];
                        stats.input_bytes = stats.input_bytes.saturating_add(n * 16);
                        return Some(());
                    }
                    let mut ok = true;
                    let chunks36 = body.chunks_exact(36);
                    let rem = chunks36.remainder();
                    for c in chunks36 {
                        if (c[0].wrapping_sub(3)
                            | c[9].wrapping_sub(3)
                            | c[18].wrapping_sub(3)
                            | c[27].wrapping_sub(3))
                            > 1
                        {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        for c in rem.chunks_exact(9) {
                            if c[0].wrapping_sub(3) > 1 {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok {
                        if let Some(p) = packer {
                            p.emit_numeric_list(body, n);
                        }
                        self.0 = &self.0[total..];
                        stats.input_bytes = stats.input_bytes.saturating_add(n * 16);
                        return Some(());
                    }
                }
                if let Some(p) = packer.as_deref_mut() {
                    p.emit_list_header(n);
                }
                for _ in 0..n {
                    self.pass_inline_value(
                        level + 1,
                        child_depth,
                        left,
                        stats,
                        nested,
                        shapes,
                        v2,
                        packer.as_deref_mut(),
                    )?;
                }
            }
            7 => {
                let n = self.items(left, 5)?;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                stats.amounts.values += n;
                stats.amounts.records += 1;
                stats.max_collection = stats.max_collection.max(n as u32);
                if n > 0 && level == 63 {
                    return None;
                }
                let child_depth = rel_depth.saturating_add(1);
                if n > 0 {
                    stats.max_rel_depth = stats.max_rel_depth.max(child_depth);
                }
                if rel_depth > 1
                    && n > 0
                    && n <= NESTED_KEYS
                    && nested.len > 0
                    && self.pass_cached_nested(
                        n,
                        level,
                        child_depth,
                        left,
                        stats,
                        nested,
                        shapes,
                        v2,
                        packer.as_deref_mut(),
                    )?
                {
                    return Some(());
                }
                if let Some(p) = packer.as_deref_mut() {
                    p.emit_record_header(n);
                }
                let mut hash = n as u64;
                let mut keys_bytes = 0usize;
                let mut total_name_bytes = 0usize;
                let mut can_cache = rel_depth > 1
                    && n > 0
                    && n <= NESTED_KEYS
                    && nested.len < NESTED_SHAPES;
                let mut cached_keys = [WireKeyMatch::EMPTY; NESTED_KEYS];
                for i in 0..n {
                    let before_key = self.0;
                    let key = self.bytes()?;
                    if key.len() > STRING_BYTES || !valid_utf8(key) {
                        return None;
                    }
                    stats.input_bytes = stats.input_bytes.saturating_add(key.len());
                    total_name_bytes += key.len();
                    if rel_depth > 1 {
                        keys_bytes += key.len() + size_of::<u32>() + size_of::<u32>();
                        hash = hash.rotate_left(7) ^ key_word_hash(key);
                        if can_cache {
                            let wire_len = 4 + key.len();
                            if wire_len <= 16 {
                                cached_keys[i] =
                                    WireKeyMatch::from_wire(&before_key[..wire_len], 0);
                            } else {
                                can_cache = false;
                            }
                        }
                    }
                    if let Some(p) = packer.as_deref_mut() {
                        p.emit_record_key(key);
                    }
                    self.pass_inline_value(
                        level + 1,
                        child_depth,
                        left,
                        stats,
                        nested,
                        shapes,
                        v2,
                        packer.as_deref_mut(),
                    )?;
                }
                if rel_depth > 1 && n > 0 {
                    stats.nested_keys += n;
                    if !stats.seen_shapes.contains(&hash) {
                        stats.seen_shapes[stats.seen_next] = hash;
                        stats.seen_next = (stats.seen_next + 1) % stats.seen_shapes.len();
                        stats.nested_shape_bytes += keys_bytes;
                    }
                    if can_cache && nested.len < NESTED_SHAPES {
                        nested.shapes[nested.len] = NestedWireShape {
                            n: n as u8,
                            keys: cached_keys,
                            total_name_bytes,
                        };
                        nested.len += 1;
                    }
                }
            }
            TAG_EMPTY_STRING if v2 => {
                stats.amounts.texts += 1;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_tag(TAG_EMPTY_STRING);
                }
            }
            TAG_EMPTY_LIST if v2 => {
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_tag(TAG_EMPTY_LIST);
                }
            }
            TAG_INT_U8 if v2 => {
                let b = self.byte()?;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_raw(&[TAG_INT_U8, b]);
                }
            }
            TAG_INT_I16 if v2 => {
                let (&bytes, rest) = self.0.split_first_chunk::<2>()?;
                self.0 = rest;
                stats.input_bytes = stats.input_bytes.saturating_add(16);
                if let Some(p) = packer {
                    p.emit_raw(&[TAG_INT_I16, bytes[0], bytes[1]]);
                }
            }
            TAG_SHORT_STRING if v2 => {
                let n = self.byte()? as usize;
                let (bytes, rest) = self.0.split_at_checked(n)?;
                if !valid_utf8(bytes) {
                    return None;
                }
                self.0 = rest;
                stats.amounts.texts += 1;
                stats.amounts.bytes += n;
                stats.input_bytes = stats.input_bytes.saturating_add(16 + n);
                if let Some(p) = packer {
                    if n == 0 {
                        p.emit_tag(TAG_EMPTY_STRING);
                    } else {
                        p.emit_raw(&raw_start[..2 + n]);
                    }
                }
            }
            tag @ (TAG_PACKED_F64 | TAG_PACKED_F32 | TAG_PACKED_HUNDREDTHS) if v2 => {
                let stride = match tag {
                    TAG_PACKED_F64 => 8,
                    TAG_PACKED_F32 => 4,
                    _ => 1,
                };
                let n = self.count()?;
                *left = left.checked_sub(n)?;
                let total = n.checked_mul(stride)?;
                self.0 = self.0.get(total..)?;
                stats.amounts.values += n;
                stats.max_collection = stats.max_collection.max(n as u32);
                stats.input_bytes = stats.input_bytes.saturating_add(16 + n * 16);
                if n > 0 {
                    if level == 63 {
                        return None;
                    }
                    stats.max_rel_depth = stats.max_rel_depth.max(rel_depth.saturating_add(1));
                }
                if let Some(p) = packer {
                    if n == 0 {
                        p.emit_empty_list();
                    } else {
                        p.emit_raw(&raw_start[..5 + total]);
                    }
                }
            }
            17 if v2 => {
                let id = self.count()?;
                let n = self.items(left, 5)?;
                if n > 0 && level == 63 {
                    return None;
                }
                let mut names = Vec::with_capacity(n);
                for _ in 0..n {
                    let key = self.bytes()?;
                    if key.len() > STRING_BYTES {
                        return None;
                    }
                    names.push(std::str::from_utf8(key).ok()?);
                }
                shapes.define(id, names)?;
                let def = shapes.get(id)?;
                let total_name_bytes = def.total_name_bytes;
                let keys_bytes = def.keys_bytes;
                let gid = def.global_id as usize;
                stats.input_bytes = stats.input_bytes.saturating_add(16 + total_name_bytes);
                stats.amounts.values += n;
                stats.amounts.records += 1;
                stats.max_collection = stats.max_collection.max(n as u32);
                let child_depth = rel_depth.saturating_add(1);
                if n > 0 {
                    stats.max_rel_depth = stats.max_rel_depth.max(child_depth);
                    if rel_depth > 1 {
                        stats.nested_keys += n;
                        let word = &mut stats.seen_v2[gid >> 6];
                        let mask = 1u64 << (gid & 63);
                        if *word & mask == 0 {
                            *word |= mask;
                            stats.nested_shape_bytes += keys_bytes;
                        }
                    }
                }
                if let Some(p) = packer.as_deref_mut() {
                    p.emit_shaped_record(gid as u16);
                }
                for _ in 0..n {
                    self.pass_inline_value(
                        level + 1,
                        child_depth,
                        left,
                        stats,
                        nested,
                        shapes,
                        true,
                        packer.as_deref_mut(),
                    )?;
                }
            }
            18 if v2 => {
                let id = self.count()?;
                let def = shapes.get(id)?;
                let n = def.names.len();
                let total_name_bytes = def.total_name_bytes;
                let keys_bytes = def.keys_bytes;
                let gid = def.global_id as usize;
                if n > self.0.len() || (n > 0 && level == 63) {
                    return None;
                }
                *left = left.checked_sub(n)?;
                stats.input_bytes = stats.input_bytes.saturating_add(16 + total_name_bytes);
                stats.amounts.values += n;
                stats.amounts.records += 1;
                stats.max_collection = stats.max_collection.max(n as u32);
                let child_depth = rel_depth.saturating_add(1);
                if n > 0 {
                    stats.max_rel_depth = stats.max_rel_depth.max(child_depth);
                    if rel_depth > 1 {
                        stats.nested_keys += n;
                        let word = &mut stats.seen_v2[gid >> 6];
                        let mask = 1u64 << (gid & 63);
                        if *word & mask == 0 {
                            *word |= mask;
                            stats.nested_shape_bytes += keys_bytes;
                        }
                    }
                }
                if let Some(p) = packer.as_deref_mut() {
                    p.emit_shaped_record(gid as u16);
                }
                for _ in 0..n {
                    self.pass_inline_value(
                        level + 1,
                        child_depth,
                        left,
                        stats,
                        nested,
                        shapes,
                        true,
                        packer.as_deref_mut(),
                    )?;
                }
            }
            _ => return None,
        }
        Some(())
    }

    #[inline(always)]
    fn pass_text(&mut self, stats: &mut PassStats, packer: Option<&mut CompactPacker>) -> Option<()> {
        let bytes = self.bytes()?;
        let size = bytes.len();
        if size > STRING_BYTES || !valid_utf8(bytes) {
            return None;
        }
        stats.amounts.texts += 1;
        stats.amounts.bytes += size;
        stats.input_bytes = stats.input_bytes.saturating_add(16 + size);
        if let Some(p) = packer {
            p.emit_text(bytes);
        }
        Some(())
    }

    fn items(&mut self, left: &mut usize, minimum: usize) -> Option<usize> {
        let n = self.count()?;
        *left = left.checked_sub(n)?;
        (n <= self.0.len() / minimum).then_some(n)
    }

    #[inline]
    fn plain(&mut self) -> Option<Value> {
        let (&tag, rest) = self.0.split_first()?;
        if tag < 3 {
            self.0 = rest;
            return Some(if tag == 0 { Value::Null } else { Value::Bool(tag == 2) });
        }
        if tag > 4 {
            return None;
        }
        let (&bytes, rest) = rest.split_first_chunk()?;
        self.0 = rest;
        Some(if tag == 3 {
            Value::Int(i64::from_le_bytes(bytes))
        } else {
            Value::Double(f64::from_le_bytes(bytes))
        })
    }

    fn import(
        &mut self,
        constants: &Constants<'_>,
        arena: &mut Arena,
        left: &mut usize,
        depth: usize,
        v2: bool,
        shapes: &mut WireShapes<'a>,
    ) -> Result<Value> {
        if depth > VALUE_DEPTH {
            return Err(LIMIT);
        }
        let before = *left;
        *left = left.checked_sub(16).ok_or(LIMIT)?;
        if let Some(value) = self.plain() {
            return Ok(value);
        }
        let whole = self.0;
        match self.byte().ok_or(MALFORMED)? {
            5 => {
                let text = self.bytes().and_then(|bytes| std::str::from_utf8(bytes).ok()).ok_or(MALFORMED)?;
                if text.len() > STRING_BYTES {
                    return Err(Error::Limit("input string"));
                }
                *left = left.checked_sub(text.len()).ok_or(LIMIT)?;
                arena.push_text(text)
            }
            6 => {
                let n = self.count().ok_or(MALFORMED)?;
                if n == 0 {
                    return Ok(arena.empty_list());
                }
                if n > COLLECTION_LIMIT {
                    return Err(LIMIT);
                }
                let items = *self;
                if let Some(list) = arena.import_plain(n, || self.plain())? {
                    *left = left.checked_sub(16 * n).ok_or(LIMIT)?;
                    return Ok(list);
                }
                *self = items;
                arena.import_items(None, n, |a, _| self.import(constants, a, left, depth + 1, v2, shapes))
            }
            7 => {
                let n = self.count().ok_or(MALFORMED)?;
                let mut names = *self;
                let first = names.bytes();
                let mark = arena.mark();
                if let Some(known) = first.and_then(|first| arena.known_record(n, first)) {
                    if let Some(made) = self.record(known, n, constants, arena, left, depth, v2, shapes)? {
                        return Ok(made);
                    }
                }
                arena.rewind(mark);
                (self.0, *left) = (whole, before);
                super::packet::one_with_shapes(&mut self.0, v2, shapes, |row| {
                    row.import(constants, arena, left, depth)
                })
                .ok_or(MALFORMED)?
            }
            TAG_EMPTY_STRING if v2 => arena.push_text(""),
            TAG_EMPTY_LIST if v2 => Ok(arena.empty_list()),
            TAG_INT_U8 if v2 => Ok(Value::Int(self.byte().ok_or(MALFORMED)? as i64)),
            TAG_INT_I16 if v2 => {
                let (&bytes, rest) = self.0.split_first_chunk::<2>().ok_or(MALFORMED)?;
                self.0 = rest;
                Ok(Value::Int(i16::from_le_bytes(bytes) as i64))
            }
            TAG_SHORT_STRING if v2 => {
                let n = self.byte().ok_or(MALFORMED)? as usize;
                let (bytes, rest) = self.0.split_at_checked(n).ok_or(MALFORMED)?;
                self.0 = rest;
                let text = std::str::from_utf8(bytes).map_err(|_| MALFORMED)?;
                *left = left.checked_sub(n).ok_or(LIMIT)?;
                arena.push_text(text)
            }
            tag @ (TAG_PACKED_F64 | TAG_PACKED_F32 | TAG_PACKED_HUNDREDTHS) if v2 => {
                let n = self.count().ok_or(MALFORMED)?;
                if n == 0 {
                    return Ok(arena.empty_list());
                }
                if n > COLLECTION_LIMIT || depth + 1 > VALUE_DEPTH {
                    return Err(LIMIT);
                }
                let stride = match tag {
                    TAG_PACKED_F64 => 8,
                    TAG_PACKED_F32 => 4,
                    _ => 1,
                };
                let total = n.checked_mul(stride).ok_or(MALFORMED)?;
                let (body, rest) = self.0.split_at_checked(total).ok_or(MALFORMED)?;
                self.0 = rest;
                *left = left.checked_sub(16 * n).ok_or(LIMIT)?;
                match stride {
                    8 => {
                        let mut chunks = body.chunks_exact(8);
                        arena
                            .import_plain(n, || {
                                let c = chunks.next()?;
                                Some(Value::Double(f64::from_le_bytes(c.try_into().unwrap())))
                            })?
                            .ok_or(MALFORMED)
                    }
                    4 => {
                        let mut chunks = body.chunks_exact(4);
                        arena
                            .import_plain(n, || {
                                let c = chunks.next()?;
                                Some(Value::Double(f32::from_le_bytes(c.try_into().unwrap()) as f64))
                            })?
                            .ok_or(MALFORMED)
                    }
                    _ => {
                        let mut iter = body.iter();
                        arena
                            .import_plain(n, || {
                                let &b = iter.next()?;
                                Some(Value::Double(f64::from_bits(HUNDREDTHS[b as usize])))
                            })?
                            .ok_or(MALFORMED)
                    }
                }
            }
            17 | 18 if v2 => {
                (self.0, *left) = (whole, before);
                super::packet::one_with_shapes(&mut self.0, true, shapes, |row| {
                    row.import(constants, arena, left, depth)
                })
                .ok_or(MALFORMED)?
            }
            _ => Err(MALFORMED),
        }
    }

    fn record(
        &mut self,
        known: Known,
        n: usize,
        constants: &Constants<'_>,
        arena: &mut Arena,
        left: &mut usize,
        depth: usize,
        v2: bool,
        shapes: &mut WireShapes<'a>,
    ) -> Result<Option<Value>> {
        let mut fields = [Value::Null; SMALL];
        for i in 0..n {
            let name = self.bytes().ok_or(MALFORMED)?;
            let Some(at) = arena.known_place(known, i, name) else {
                return Ok(None);
            };
            *left = left.checked_sub(name.len()).ok_or(LIMIT)?;
            fields[at] = self.import(constants, arena, left, depth + 1, v2, shapes)?;
        }
        arena.known_made(known, &fields[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, packet};
    use crate::binary::Constants;
    use crate::model::Value;
    use crate::values::{Arena, Error, STRING_BYTES, Values};

    struct Writer(Vec<u8>, u64);

    impl Writer {
        fn pick(&mut self, below: u64) -> usize {
            self.1 ^= self.1 << 13;
            self.1 ^= self.1 >> 7;
            self.1 ^= self.1 << 17;
            (self.1 % below) as usize
        }

        fn text(&mut self, text: &str) {
            self.0.extend((text.len() as u32).to_le_bytes());
            self.0.extend(text.bytes());
        }

        fn head(&mut self, tag: u8, count: usize) {
            self.0.push(tag);
            self.0.extend((count as u32).to_le_bytes());
        }

        fn value(&mut self, depth: usize) {
            match self.pick(if depth > 4 { 7 } else { 10 }) {
                0 => self.0.push(0),
                1 | 2 => {
                    let flag = self.pick(2) as u8;
                    self.0.push(1 + flag);
                }
                3 => {
                    self.0.push(3);
                    self.0.extend(self.1.to_le_bytes());
                }
                4 => {
                    self.0.push(4);
                    self.0.extend((self.1 as f64 / 7.0).to_le_bytes());
                }
                5 | 6 => {
                    let texts = ["", "a", "Übergröße und mehr davon", "a text of some length", "日本"];
                    let at = self.pick(texts.len() as u64);
                    self.0.push(5);
                    self.text(texts[at]);
                }
                7 => {
                    let count = self.pick(6);
                    self.head(6, count);
                    let tag = self.pick(3);
                    for _ in 0..count {
                        if tag == 0 {
                            self.value(depth + 1);
                        } else {
                            self.0.push(tag as u8);
                        }
                    }
                }
                _ => self.record(depth),
            }
        }

        fn record(&mut self, depth: usize) {
            const KINDS: [&[&str]; 7] = [
                &["id", "name", "a long name of a field", "tags"],
                &["name", "id", "tags", "a long name of a field"],
                &["count", "emoji", "id", "mine"],
                &["sender", "text"],
                &["id", "größe"],
                &["id", "id", "text"],
                &[],
            ];
            let kind = self.pick(40);
            if kind == 39 {
                self.head(7, 40);
                for i in 0..40 {
                    self.text(&format!("field {i}"));
                    self.0.push(0);
                }
                return;
            }
            let names = KINDS[if kind < 25 { depth.min(3) } else { kind % KINDS.len() }];
            self.head(7, names.len());
            for name in names {
                self.text(name);
                self.value(depth + 1);
            }
        }

        fn rows(seed: u64, count: usize) -> Self {
            let mut w = Self(b"LPI1".to_vec(), seed);
            for _ in 0..3 {
                w.head(6, 1);
            }
            w.head(6, count);
            for _ in 0..count {
                w.record(0);
            }
            w
        }
    }

    fn inner<T>(root: Input<'_>, work: impl FnOnce(Input<'_>) -> T) -> T {
        let Input::List(&[Input::List(&[Input::List(&[value])])]) = root else {
            panic!()
        };
        work(value)
    }

    type Made = Result<(String, usize, usize), Error>;

    fn import(value: Input<'_>, room: usize) -> Made {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let full = arena.limit() - room;
        arena.charge(full).unwrap();
        let mut left = room;
        let made = value.import(&constants, &mut arena, &mut left, 0)?;
        let view = Values {
            constants: &constants,
            arena: &arena,
        };
        let Value::List(range) = made else { panic!() };
        let list = view.list(range)?.iter().map(|&row| view.text(row).unwrap());
        Ok((list.collect::<Vec<_>>().join("\n"), left, arena.used_bytes()))
    }

    fn both(data: &[u8], room: usize) -> (Option<Made>, Option<Made>) {
        let packed = packet::page(data, |root| {
            inner(root, |value| {
                assert!(matches!(value, Input::Rows(_)));
                import(value, room)
            })
        });
        let mut rest = &data[4..];
        let read = packet::one(&mut rest, |root| inner(root, |value| import(value, room)));
        (packed, read)
    }

    #[test]
    fn long_lists_give_the_values_and_the_charges_of_the_read_tree() {
        let mut refused = 0;
        for seed in 1..60u64 {
            let mut w = Writer::rows(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15), 300);
            let (packed, read) = both(&w.0, 8 << 20);
            assert!(packed.as_ref().unwrap().is_ok());
            assert_eq!(packed, read, "seed {seed}");
            let room = 1000 + w.pick(60_000);
            let (packed, read) = both(&w.0, room);
            assert_eq!(packed.as_ref().unwrap().is_ok(), read.as_ref().unwrap().is_ok());
            refused += usize::from(packed.unwrap().is_err());
        }
        assert!(refused > 5);
    }

    #[test]
    fn only_a_value_and_the_records_in_it_hold_packed_rows() {
        fn packed(value: Input<'_>) -> bool {
            match value {
                Input::Rows(rows) => rows.count() == 256,
                Input::List(items) => items.first().is_some_and(|&item| packed(item)),
                Input::Record(fields) => fields.first().is_some_and(|&(_, item)| packed(item)),
                _ => false,
            }
        }
        for (path, expected) in [
            (&[][..], false),
            (&[6, 6], false),
            (&[6, 6, 6], true),
            (&[6, 6, 6, 6], false),
            (&[6, 6, 6, 6, 6], false),
            (&[7, 7, 7, 6], false),
            (&[6, 6, 6, 7], true),
            (&[6, 6, 6, 6, 6, 7], true),
            (&[6, 6, 6, 7, 6], true),
        ] {
            let mut w = Writer(b"LPI1".to_vec(), 1);
            for &tag in path {
                w.head(tag, 1);
                if tag == 7 {
                    w.text("field");
                }
            }
            w.head(6, 256);
            for _ in 0..256 {
                w.head(7, 0);
            }
            assert_eq!(packet::page(&w.0, packed), Some(expected), "{path:?}");
        }
    }

    #[test]
    fn broken_rows_refuse_the_whole_packet() {
        let mut w = Writer(b"LPI1".to_vec(), 1);
        for _ in 0..3 {
            w.head(6, 1);
        }
        w.head(6, 256);
        for _ in 0..256 {
            w.head(7, 1);
            w.text("name");
            w.0.push(5);
            w.text("text");
        }
        assert!(both(&w.0, 1 << 20).0.unwrap().is_ok());
        for cut in [1, 5, 100, 2000] {
            assert!(packet::page(&w.0[..w.0.len() - cut], |_| ()).is_none());
        }
        for at in [w.0.len() - 1, w.0.len() - 10] {
            let mut bad = w.0.clone();
            bad[at] = 0xff;
            assert_eq!(both(&bad, 1 << 20), (None, None));
        }
        let last = w.0.len() - 8;
        w.0.truncate(last);
        w.0.extend((STRING_BYTES as u32 + 1).to_le_bytes());
        w.0.resize(w.0.len() + STRING_BYTES + 1, b'a');
        assert!(packet::page(&w.0, |_| ()).is_none());
    }

    #[test]
    fn homogeneous_lazy_rows_match_eager_and_peek_without_materializing() {
        let mut w = Writer(b"LPI1".to_vec(), 99);
        for _ in 0..3 {
            w.head(6, 1);
        }
        let count = 320;
        w.head(6, count);
        for i in 0..count {
            w.head(7, 6);
            w.text("day");
            w.0.push(5);
            w.text(if i < 160 { "Monday" } else { "Today" });
            w.text("id");
            w.0.push(3);
            w.0.extend((i as i64 + 1).to_le_bytes());
            w.text("peaks");
            w.head(6, 8);
            for k in 0..8 {
                w.0.push(4);
                w.0.extend(((k as f64) * 0.25).to_le_bytes());
            }
            w.text("quote");
            if i % 5 == 0 {
                w.head(7, 2);
                w.text("sender");
                w.0.push(5);
                w.text("Marta");
                w.text("text");
                w.0.push(5);
                w.text("привет 🎉");
            } else {
                w.0.push(0);
            }
            w.text("tags");
            w.head(6, 2);
            w.0.push(5);
            w.text("photo:1");
            w.0.push(5);
            w.text("photo:2");
            w.text("text");
            w.0.push(5);
            w.text(if i % 3 == 0 { "日本語 テスト" } else { "plain ascii text" });
        }
        let (packed, read) = both(&w.0, 8 << 20);
        let (packed_text, packed_left, _) = packed.unwrap().unwrap();
        let (read_text, read_left, _) = read.unwrap().unwrap();
        assert_eq!(packed_text, read_text);
        assert_eq!(packed_left, read_left);
        assert_eq!(both(&w.0, 4000).0.unwrap().is_err(), true);
        assert_eq!(both(&w.0, 4000).1.unwrap().is_err(), true);

        let constants = Constants::from_strings(vec!["day", "id", "text", "missing"]);
        packet::page(&w.0, |root| {
            inner(root, |value| {
                let mut arena = Arena::default();
                let list = value.value(&constants, &mut arena).unwrap();
                let Value::List(range) = list else { panic!() };
                assert!(arena.chunk_count() >= 10);
                assert_eq!(arena.materialized_chunks(), 0);
                let items = Values { constants: &constants, arena: &arena }.list(range).unwrap().to_vec();
                for (i, &item) in items.iter().enumerate() {
                    let Value::Record(rec) = item else { panic!() };
                    assert_eq!(
                        arena.lookup_record_field(&constants, rec, crate::model::StringId(1)).unwrap(),
                        Value::Int(i as i64 + 1),
                    );
                    assert_eq!(
                        arena.lookup_record_field(&constants, rec, crate::model::StringId(3)).unwrap(),
                        Value::Null,
                    );
                    if i > 0 {
                        let Value::Record(prev) = items[i - 1] else { panic!() };
                        let cmp = arena
                            .compare_lazy_field_eq(&constants, rec, prev, crate::model::StringId(0))
                            .unwrap();
                        assert_eq!(cmp, Some((i != 160, 0)));
                    }
                }
                assert_eq!(arena.materialized_chunks(), 0);
                let Value::Record(first_rec) = items[0] else { panic!() };
                let patched = arena.with_field(first_rec, 1, Value::Int(999)).unwrap();
                assert_eq!(arena.materialized_chunks(), 1);
                let view = Values { constants: &constants, arena: &arena };
                assert_eq!(view.lookup(patched, "id").unwrap(), Value::Int(999));
                assert_eq!(view.lookup(patched, "day").unwrap(), view.lookup(items[0], "day").unwrap());
                let mark = arena.mark();
                arena.push_text("garbage").unwrap();
                let mut kept = [list, patched];
                arena.sweep(mark).values(&mut kept);
                assert_eq!(arena.materialized_chunks(), 1);
                let mut copied = Arena::default();
                let transferred = Values { constants: &constants, arena: &arena }
                    .transfer(items[0], &mut copied, 0)
                    .unwrap();
                assert_eq!(
                    Values { constants: &constants, arena: &copied }.text(transferred).unwrap(),
                    Values { constants: &constants, arena: &arena }.text(items[0]).unwrap(),
                );
            });
        })
        .unwrap();
    }

    #[test]
    fn valid_utf8_matches_std_on_boundaries() {
        for b0 in 0u8..=255 {
            assert_eq!(super::valid_utf8(&[b0]), std::str::from_utf8(&[b0]).is_ok(), "{b0:#x}");
            for b1 in [0x00u8, 0x7f, 0x80, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xff] {
                let s2 = [b0, b1];
                assert_eq!(super::valid_utf8(&s2), std::str::from_utf8(&s2).is_ok(), "{s2:x?}");
                for b2 in [0x7fu8, 0x80, 0xbf, 0xc0] {
                    let s3 = [b0, b1, b2];
                    assert_eq!(super::valid_utf8(&s3), std::str::from_utf8(&s3).is_ok(), "{s3:x?}");
                    for b3 in [0x7fu8, 0x80, 0xbf, 0xc0] {
                        let s4 = [b0, b1, b2, b3];
                        assert_eq!(super::valid_utf8(&s4), std::str::from_utf8(&s4).is_ok(), "{s4:x?}");
                    }
                }
            }
        }
        for prefix in [0usize, 1, 3, 4, 7, 8, 15, 16, 24, 33] {
            for sample in [
                "hello",
                "привет мир",
                "日本語テスト",
                "🎉🚀✨",
                "mix привет 🎉 end ascii run 1234567890",
            ] {
                let mut buf = vec![b'a'; prefix];
                buf.extend_from_slice(sample.as_bytes());
                assert!(super::valid_utf8(&buf));
                buf.push(0xff);
                assert!(!super::valid_utf8(&buf));
            }
        }
    }

    #[test]
    fn streamed_rows_match_whole_packet_for_lazy_and_heterogeneous_lists() {
        let constants = Constants::from_strings(vec!["day", "id", "text", "missing"]);
        let make_row = |w: &mut Writer, i: usize, heterogeneous: bool| {
            if heterogeneous && i == 150 {
                w.0.push(3);
                w.0.extend((i as i64).to_le_bytes());
                return;
            }
            w.head(7, 4);
            w.text("day");
            w.0.push(5);
            w.text(if i < 160 { "Monday" } else { "Today" });
            w.text("id");
            w.0.push(3);
            w.0.extend((i as i64 + 1).to_le_bytes());
            w.text("peaks");
            w.head(6, 4);
            for k in 0..4 {
                w.0.push(4);
                w.0.extend(((k as f64) * 0.25).to_le_bytes());
            }
            w.text("text");
            w.0.push(5);
            w.text(if i % 3 == 0 { "日本語" } else { "plain" });
        };

        for heterogeneous in [false, true] {
            let total = 300;
            let mut whole = Writer(b"LPI1".to_vec(), 1);
            for _ in 0..3 {
                whole.head(6, 1);
            }
            whole.head(6, total);
            for i in 0..total {
                make_row(&mut whole, i, heterogeneous);
            }
            let expected = packet::page(&whole.0, |root| {
                inner(root, |value| {
                    let mut arena = Arena::default();
                    let list = value.value(&constants, &mut arena).unwrap();
                    let Value::List(range) = list else { panic!() };
                    let view = Values { constants: &constants, arena: &arena };
                    view.list(range)
                        .unwrap()
                        .iter()
                        .map(|&v| view.text(v).unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .unwrap();

            let mut arena = Arena::default();
            let list = super::import_streamed_list(
                &constants,
                &mut arena,
                total,
                |start, count, buf| {
                    let mut w = Writer(b"LPI1".to_vec(), 1);
                    w.head(6, count);
                    for i in start..start + count {
                        make_row(&mut w, i, heterogeneous);
                    }
                    buf.clear();
                    buf.extend_from_slice(&w.0);
                    true
                },
            )
            .unwrap();
            if !heterogeneous {
                assert!(arena.chunk_count() >= 9);
                assert_eq!(arena.materialized_chunks(), 0);
            }
            let Value::List(range) = list else { panic!() };
            let view = Values { constants: &constants, arena: &arena };
            let got: Vec<_> = view
                .list(range)
                .unwrap()
                .iter()
                .map(|&v| view.text(v).unwrap())
                .collect();
            assert_eq!(got, expected);

            let mut arena2 = Arena::default();
            let list2 = super::import_streamed_list(
                &constants,
                &mut arena2,
                total,
                |start, count, buf| {
                    let mut w = Writer(b"LPI2".to_vec(), 1);
                    w.head(6, count);
                    let mut defined = false;
                    for i in start..start + count {
                        if heterogeneous && i == 150 {
                            w.0.push(11);
                            w.0.extend((i as i16).to_le_bytes());
                            continue;
                        }
                        if !defined {
                            defined = true;
                            w.head(17, 0);
                            w.0.extend(4u32.to_le_bytes());
                            for k in ["day", "id", "peaks", "text"] {
                                w.text(k);
                            }
                        } else {
                            w.head(18, 0);
                        }
                        let day = if i < 160 { "Monday" } else { "Today" };
                        w.0.push(12);
                        w.0.push(day.len() as u8);
                        w.0.extend(day.bytes());
                        w.0.push(11);
                        w.0.extend(((i + 1) as i16).to_le_bytes());
                        w.head(16, 4);
                        w.0.extend([0, 25, 50, 75]);
                        let text = if i % 3 == 0 { "日本語" } else { "plain" };
                        w.0.push(12);
                        w.0.push(text.len() as u8);
                        w.0.extend(text.bytes());
                    }
                    buf.clear();
                    buf.extend_from_slice(&w.0);
                    true
                },
            )
            .unwrap();
            if !heterogeneous {
                assert!(arena2.chunk_count() >= 9);
                assert_eq!(arena2.materialized_chunks(), 0);
            }
            let Value::List(range2) = list2 else { panic!() };
            let view2 = Values { constants: &constants, arena: &arena2 };
            let got2: Vec<_> = view2
                .list(range2)
                .unwrap()
                .iter()
                .map(|&v| view2.text(v).unwrap())
                .collect();
            assert_eq!(got2, expected);
        }

        let mut arena = Arena::default();
        assert_eq!(
            super::import_streamed_list(&constants, &mut arena, 0, |_, _, _| false).unwrap(),
            arena.empty_list(),
        );
        {
            let mut arena_d = Arena::default();
            let list_d = super::import_streamed_list(&constants, &mut arena_d, 300, |start, want, buf| {
                buf.clear();
                buf.extend_from_slice(b"LPI2\x10");
                buf.extend_from_slice(&(want as u32).to_le_bytes());
                for i in start..start + want {
                    buf.push((i % 101) as u8);
                }
                true
            })
            .unwrap();
            let Value::List(range_d) = list_d else { panic!() };
            let view_d = Values { constants: &constants, arena: &arena_d };
            let got_d = view_d.list(range_d).unwrap();
            assert_eq!(got_d.len(), 300);
            assert_eq!(got_d[0], Value::Double(0.0));
            assert_eq!(got_d[42], Value::Double(0.42));
            assert_eq!(got_d[299], Value::Double(0.97));
        }
        assert!(super::import_streamed_list(&constants, &mut arena, 4, |_, _, _| false).is_err());
        assert!(
            super::import_streamed_list(&constants, &mut arena, 4, |_, _, buf| {
                buf.clear();
                buf.extend_from_slice(b"LPI1\x06\x03\x00\x00\x00\x00\x00\x00");
                true
            })
            .is_err()
        );
        assert!(
            super::import_streamed_list(&constants, &mut arena, 2, |_, _, buf| {
                buf.clear();
                buf.extend_from_slice(b"LPI1\x06\x02\x00\x00\x00\x00\x00\x99");
                true
            })
            .is_err()
        );
    }

    #[test]
    fn lpi2_compact_rows_match_lpi1_and_refuse_corrupt() {
        let count = 320;
        let mut w1 = Writer(b"LPI1".to_vec(), 7);
        let mut w2 = Writer(b"LPI2".to_vec(), 7);
        for w in [&mut w1, &mut w2] {
            for _ in 0..3 {
                w.head(6, 1);
            }
            w.head(6, count);
        }
        let mut quote_defined = false;
        let mut react_defined = false;
        for i in 0..count {
            w1.head(7, 7);
            if i == 0 {
                w2.head(17, 0);
                w2.0.extend(7u32.to_le_bytes());
                for k in ["day", "empty", "id", "peaks", "quote", "reactions", "text"] {
                    w2.text(k);
                }
            } else {
                w2.head(18, 0);
            }
            let day = if i == 0 {
                ""
            } else if i < 160 {
                "Monday"
            } else {
                "Today"
            };
            w1.text("day");
            w1.0.push(5);
            w1.text(day);
            if day.is_empty() {
                w2.0.push(8);
            } else {
                w2.0.push(12);
                w2.0.push(day.len() as u8);
                w2.0.extend(day.bytes());
            }

            w1.text("empty");
            w1.head(6, 0);
            w2.0.push(9);

            let id_val: i64 = match i {
                0 => 0,
                1 => 255,
                2 => -32768,
                3 => 32767,
                4 => 1_000_000,
                _ => i as i64,
            };
            w1.text("id");
            w1.0.push(3);
            w1.0.extend(id_val.to_le_bytes());
            if (0..=255).contains(&id_val) {
                w2.0.push(10);
                w2.0.push(id_val as u8);
            } else if (i16::MIN as i64..=i16::MAX as i64).contains(&id_val) {
                w2.0.push(11);
                w2.0.extend((id_val as i16).to_le_bytes());
            } else {
                w2.0.push(3);
                w2.0.extend(id_val.to_le_bytes());
            }

            w1.text("peaks");
            w1.head(6, 12);
            match i % 3 {
                0 => {
                    w2.head(16, 12);
                    for k in 0..12 {
                        let b = ((i + k * 7) % 256) as u8;
                        let d = b as f64 / 100.0;
                        w1.0.push(4);
                        w1.0.extend(d.to_le_bytes());
                        w2.0.push(b);
                    }
                }
                1 => {
                    w2.head(15, 12);
                    for k in 0..12 {
                        let f = (k as f32) * 0.25 - 1.5;
                        let d = f as f64;
                        w1.0.push(4);
                        w1.0.extend(d.to_le_bytes());
                        w2.0.extend(f.to_le_bytes());
                    }
                }
                _ => {
                    w2.head(14, 12);
                    for k in 0..12 {
                        let d = (k as f64) / 3.0 + (i as f64) * 0.001;
                        w1.0.push(4);
                        w1.0.extend(d.to_le_bytes());
                        w2.0.extend(d.to_le_bytes());
                    }
                }
            }

            w1.text("quote");
            if i % 4 == 0 {
                w1.head(7, 2);
                w1.text("sender");
                w1.0.push(5);
                w1.text("Marta");
                w1.text("text");
                w1.0.push(5);
                w1.text("привет 🎉");
                if !quote_defined {
                    quote_defined = true;
                    w2.head(17, 1);
                    w2.0.extend(2u32.to_le_bytes());
                    w2.text("sender");
                    w2.text("text");
                } else {
                    w2.head(18, 1);
                }
                w2.0.push(12);
                w2.0.push(5);
                w2.0.extend(b"Marta");
                let qt = "привет 🎉";
                w2.0.push(12);
                w2.0.push(qt.len() as u8);
                w2.0.extend(qt.bytes());
            } else {
                w1.0.push(0);
                w2.0.push(0);
            }

            w1.text("reactions");
            w1.head(6, 2);
            w2.head(6, 2);
            for r in 0..2 {
                let emoji = if r == 0 { "😀" } else { "🔥" };
                w1.head(7, 2);
                w1.text("count");
                w1.0.push(3);
                w1.0.extend((r as i64 + 1).to_le_bytes());
                w1.text("emoji");
                w1.0.push(5);
                w1.text(emoji);
                if !react_defined {
                    react_defined = true;
                    w2.head(17, 2);
                    w2.0.extend(2u32.to_le_bytes());
                    w2.text("count");
                    w2.text("emoji");
                } else {
                    w2.head(18, 2);
                }
                w2.0.push(10);
                w2.0.push((r + 1) as u8);
                w2.0.push(12);
                w2.0.push(emoji.len() as u8);
                w2.0.extend(emoji.bytes());
            }

            let text = if i % 3 == 0 { "Привет мир 日本語 🎉" } else { "plain ascii text" };
            w1.text("text");
            w1.0.push(5);
            w1.text(text);
            w2.0.push(12);
            w2.0.push(text.len() as u8);
            w2.0.extend(text.bytes());
        }
        assert!(w2.0.len() * 2 < w1.0.len());

        let (p1, r1) = both(&w1.0, 8 << 20);
        let p2 = packet::page(&w2.0, |root| inner(root, |value| import(value, 8 << 20)));
        assert_eq!(p2, p1);
        let (t2, left2, _) = p2.unwrap().unwrap();
        let (tr, leftr, _) = r1.unwrap().unwrap();
        assert_eq!(t2, tr);
        assert_eq!(left2, leftr);

        let constants = Constants::from_strings(vec!["day", "id", "text", "missing"]);
        packet::page(&w2.0, |root| {
            inner(root, |value| {
                let mut arena = Arena::default();
                let list = value.value(&constants, &mut arena).unwrap();
                let Value::List(range) = list else { panic!() };
                assert!(arena.chunk_count() >= 10);
                assert_eq!(arena.materialized_chunks(), 0);
                let items = Values { constants: &constants, arena: &arena }.list(range).unwrap().to_vec();
                for (i, &item) in items.iter().enumerate() {
                    let Value::Record(rec) = item else { panic!() };
                    let expected_id: i64 = match i {
                        0 => 0,
                        1 => 255,
                        2 => -32768,
                        3 => 32767,
                        4 => 1_000_000,
                        _ => i as i64,
                    };
                    assert_eq!(
                        arena.lookup_record_field(&constants, rec, crate::model::StringId(1)).unwrap(),
                        Value::Int(expected_id),
                    );
                }
                assert_eq!(arena.materialized_chunks(), 0);
                let view = Values { constants: &constants, arena: &arena };
                assert!(view.text(items[0]).unwrap().contains("Marta"));
                assert!(view.text(items[1]).unwrap().contains("🔥"));
            });
        })
        .unwrap();

        for cut in [1, 5, 50, 500] {
            assert!(packet::page(&w2.0[..w2.0.len() - cut], |_| ()).is_none());
        }
        let mut bad_v1 = w2.0.clone();
        bad_v1[3] = b'1';
        assert!(packet::page(&bad_v1, |_| ()).is_none());
        let mut bad_id = b"LPI2".to_vec();
        bad_id.extend([18, 0, 0, 0, 0]);
        assert!(packet::page(&bad_id, |_| ()).is_none());
        let mut bad_def = b"LPI2".to_vec();
        bad_def.extend([17, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(packet::page(&bad_def, |_| ()).is_none());
        let mut bad_utf8 = w2.0.clone();
        *bad_utf8.last_mut().unwrap() = 0xff;
        assert!(packet::page(&bad_utf8, |_| ()).is_none());

        let mut mixed1 = Writer(b"LPI1".to_vec(), 1);
        let mut mixed2 = Writer(b"LPI2".to_vec(), 1);
        for w in [&mut mixed1, &mut mixed2] {
            w.head(6, 2);
            if w.0[3] == b'2' {
                w.head(17, 0);
                w.0.extend(2u32.to_le_bytes());
                w.text("a");
                w.text("b");
                w.0.extend([10, 7]);
                w.head(16, 2);
                w.0.extend([25, 150]);
            } else {
                w.head(7, 2);
                w.text("a");
                w.0.push(3);
                w.0.extend(7i64.to_le_bytes());
                w.text("b");
                w.head(6, 2);
                w.0.push(4);
                w.0.extend(0.25f64.to_le_bytes());
                w.0.push(4);
                w.0.extend(1.5f64.to_le_bytes());
            }
            w.head(6, 1);
            w.head(6, 1);
            w.head(6, 260);
            for i in 0..260 {
                if i % 2 == 0 {
                    if w.0[3] == b'2' {
                        w.head(18, 0);
                        w.0.extend([11]);
                        w.0.extend((i as i16).to_le_bytes());
                        w.0.extend([12, 4, b'e', b'v', b'e', b'n']);
                    } else {
                        w.head(7, 2);
                        w.text("a");
                        w.0.push(3);
                        w.0.extend((i as i64).to_le_bytes());
                        w.text("b");
                        w.0.push(5);
                        w.text("even");
                    }
                } else if i == 1 {
                    if w.0[3] == b'2' {
                        w.head(17, 1);
                        w.0.extend(1u32.to_le_bytes());
                        w.text("c");
                        w.0.push(8);
                    } else {
                        w.head(7, 1);
                        w.text("c");
                        w.0.push(5);
                        w.text("");
                    }
                } else if w.0[3] == b'2' {
                    w.head(18, 1);
                    w.0.push(9);
                } else {
                    w.head(7, 1);
                    w.text("c");
                    w.head(6, 0);
                }
            }
        }
        let m1 = packet::page(&mixed1.0, |root| {
            let constants = Constants::default();
            let mut arena = Arena::default();
            let mut left = 8 << 20;
            let v = root.import(&constants, &mut arena, &mut left, 0).unwrap();
            (Values { constants: &constants, arena: &arena }.text(v).unwrap(), left)
        });
        let m2 = packet::page(&mixed2.0, |root| {
            let constants = Constants::default();
            let mut arena = Arena::default();
            let mut left = 8 << 20;
            let v = root.import(&constants, &mut arena, &mut left, 0).unwrap();
            (Values { constants: &constants, arena: &arena }.text(v).unwrap(), left)
        });
        assert_eq!(m2, m1);
    }
}
