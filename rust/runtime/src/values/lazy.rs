use super::{DYNAMIC, Error, Result, STRING_BYTES, VALUE_DEPTH};
use crate::model::{StringId, TableRange, Value};
use crate::session::same_bytes;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

pub(crate) const CHUNKED: u32 = 1 << 30;
pub(crate) const LAZY_BASE: u32 = DYNAMIC | CHUNKED;
pub(crate) const LOCAL_BITS: u32 = 16;
pub(crate) const LOCAL_MASK: u32 = (1 << LOCAL_BITS) - 1;
pub(crate) const MAX_CHUNKS: usize = 1 << (30 - LOCAL_BITS);
pub(crate) const CHUNK_ROWS: usize = 32;
pub(crate) const BLOCK_ROWS: usize = 128;
pub(crate) const MAX_LOCAL: usize = 65_000;
const SMALL: usize = 32;
const LOCAL_SHAPES: usize = 16;

pub(crate) const TAG_EMPTY_STRING: u8 = 8;
pub(crate) const TAG_EMPTY_LIST: u8 = 9;
pub(crate) const TAG_INT_U8: u8 = 10;
pub(crate) const TAG_INT_I16: u8 = 11;
pub(crate) const TAG_SHORT_STRING: u8 = 12;
pub(crate) const TAG_SHAPED_RECORD: u8 = 13;
pub(crate) const TAG_PACKED_F64: u8 = 14;
pub(crate) const TAG_PACKED_F32: u8 = 15;
pub(crate) const TAG_PACKED_HUNDREDTHS: u8 = 16;

const MAX_HUNDREDTH_BITS: u64 = 0x4004_6666_6666_6666;

pub(crate) const HUNDREDTHS: [u64; 256] = {
    let mut table = [0u64; 256];
    let mut i = 0usize;
    while i < 256 {
        table[i] = (i as f64 / 100.0).to_bits();
        i += 1;
    }
    table
};

#[inline]
pub(crate) fn is_lazy(id: u32) -> bool {
    id >= LAZY_BASE
}

#[inline]
pub(crate) fn lazy_parts(id: u32) -> (usize, usize) {
    let offset = id - LAZY_BASE;
    ((offset >> LOCAL_BITS) as usize, (offset & LOCAL_MASK) as usize)
}

#[inline]
pub(crate) fn lazy_id(chunk: usize, local: usize) -> u32 {
    LAZY_BASE | ((chunk as u32) << LOCAL_BITS) | (local as u32)
}

#[derive(Clone)]
pub(crate) struct LazyWireShape {
    pub(crate) names: Box<[Box<str>]>,
    pub(crate) field_count: u16,
    pub(crate) ascii_unique: bool,
    pub(crate) sorted_input: bool,
    pub(crate) input_for_sorted: [u8; SMALL],
    pub(crate) sorted_for_input: [u8; SMALL],
}

pub(crate) struct CompactData {
    pub(crate) snapshot: Option<Box<crate::session::Snapshot>>,
    pub(crate) blocks: Box<[Vec<u8>]>,
    pub(crate) offsets: Box<[u32]>,
    pub(crate) wire_shapes: Box<[LazyWireShape]>,
    pub(crate) total_bytes: usize,
}

impl CompactData {
    pub(crate) fn empty() -> Self {
        Self {
            snapshot: None,
            blocks: Box::new([]),
            offsets: Box::new([]),
            wire_shapes: Box::new([]),
            total_bytes: 0,
        }
    }
}

pub(crate) struct LazyBacking {
    pub(crate) data: Arc<CompactData>,
    pub(crate) shape: TableRange,
    pub(crate) field_count: u16,
    pub(crate) input_for_sorted: [u8; SMALL],
    pub(crate) sorted_for_input: [u8; SMALL],
    pub(crate) sorted_input: bool,
}

#[derive(Default)]
pub(crate) struct ChunkData {
    pub(crate) text: String,
    pub(crate) ends: Vec<u32>,
    pub(crate) items: Vec<Value>,
    pub(crate) keys: Vec<StringId>,
    pub(crate) records: Vec<(TableRange, TableRange)>,
}

thread_local! {
    static CHUNK_BUFFERS: std::cell::RefCell<[Option<ChunkData>; 2]> = const { std::cell::RefCell::new([None, None]) };
}

pub(super) fn release_chunk_buffers(chunks: &mut [LazyChunk]) {
    let _ = CHUNK_BUFFERS.try_with(|pool| {
        let mut pool = pool.borrow_mut();
        let mut blocks = chunks.iter_mut().filter_map(|chunk| chunk.data.take());
        for slot in pool.iter_mut() {
            let Some(mut block) = blocks.next() else { break };
            let bytes = block.items.capacity() * size_of::<Value>()
                + block.records.capacity() * size_of::<(TableRange, TableRange)>()
                + block.ends.capacity() * size_of::<u32>();
            if bytes <= 96 * 1024 {
                block.items.clear();
                block.records.clear();
                block.ends.clear();
                *slot = Some(ChunkData {
                    items: block.items,
                    records: block.records,
                    ends: block.ends,
                    ..ChunkData::default()
                });
            }
        }
    });
}

pub(crate) struct LazyChunk {
    pub(crate) backing: Arc<LazyBacking>,
    pub(crate) first_row: u32,
    pub(crate) row_count: u16,
    pub(crate) data: OnceLock<Box<ChunkData>>,
}

impl LazyChunk {
    pub(crate) fn new(backing: Arc<LazyBacking>, first_row: u32, row_count: u16) -> Self {
        Self {
            backing,
            first_row,
            row_count,
            data: OnceLock::new(),
        }
    }

    #[inline]
    pub(crate) fn materialized(&self) -> Option<&ChunkData> {
        self.data.get().map(Box::as_ref)
    }

    #[inline]
    pub(crate) fn data(&self, chunk_idx: usize) -> &ChunkData {
        self.data.get_or_init(|| Box::new(decode_chunk(self, chunk_idx)))
    }

    pub(crate) fn string(&self, chunk_idx: usize, local: usize) -> Result<&str> {
        let data = self.data(chunk_idx);
        let end = *data.ends.get(local).ok_or(Error::InvalidReference)? as usize;
        let start = if local == 0 {
            0
        } else {
            data.ends[local - 1] as usize
        };
        data.text.get(start..end).ok_or(Error::InvalidReference)
    }

    pub(crate) fn list(&self, chunk_idx: usize, local: usize, count: usize) -> Result<&[Value]> {
        let data = self.data(chunk_idx);
        let end = local.checked_add(count).ok_or(Error::InvalidReference)?;
        data.items.get(local..end).ok_or(Error::InvalidReference)
    }

    pub(crate) fn record<'a>(
        &'a self,
        chunk_idx: usize,
        local: usize,
        arena_keys: &'a [StringId],
    ) -> Result<(&'a [StringId], &'a [Value])> {
        let data = self.data(chunk_idx);
        let &(keys_range, vals_range) = data.records.get(local).ok_or(Error::InvalidReference)?;
        let keys = if keys_range.start >= CHUNKED {
            TableRange {
                start: keys_range.start - CHUNKED,
                ..keys_range
            }
            .slice(&data.keys)
            .ok_or(Error::InvalidReference)?
        } else {
            keys_range
                .slice(arena_keys)
                .ok_or(Error::InvalidReference)?
        };
        let vals = vals_range
            .slice(&data.items)
            .ok_or(Error::InvalidReference)?;
        Ok((keys, vals))
    }
}

#[inline]
fn take_u8(cur: &mut &[u8]) -> Option<u8> {
    let (&b, rest) = cur.split_first()?;
    *cur = rest;
    Some(b)
}

#[inline]
fn take_u32(cur: &mut &[u8]) -> Option<usize> {
    let (&bytes, rest) = cur.split_first_chunk::<4>()?;
    *cur = rest;
    Some(u32::from_le_bytes(bytes) as usize)
}

#[inline]
fn take_bytes<'a>(cur: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = take_u32(cur)?;
    let (bytes, rest) = cur.split_at_checked(n)?;
    *cur = rest;
    Some(bytes)
}

#[inline]
fn skip_bytes(cur: &mut &[u8]) -> Option<()> {
    let n = take_u32(cur)?;
    *cur = cur.get(n..)?;
    Some(())
}

#[inline(always)]
fn skip_value_inline(cur: &mut &[u8], wire_shapes: &[LazyWireShape]) -> Option<()> {
    match *cur {
        [0..=2 | TAG_EMPTY_STRING | TAG_EMPTY_LIST, rest @ ..] => {
            *cur = rest;
            Some(())
        }
        [TAG_INT_U8, _, rest @ ..] => {
            *cur = rest;
            Some(())
        }
        [TAG_INT_I16, _, _, rest @ ..] => {
            *cur = rest;
            Some(())
        }
        [TAG_SHORT_STRING, n, rest @ ..] => {
            *cur = rest.get(*n as usize..)?;
            Some(())
        }
        [3 | 4, rest @ ..] => {
            *cur = rest.get(8..)?;
            Some(())
        }
        [5, b0, b1, b2, b3, rest @ ..] => {
            let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
            *cur = rest.get(n..)?;
            Some(())
        }
        [TAG_PACKED_HUNDREDTHS, b0, b1, b2, b3, rest @ ..] => {
            let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
            *cur = rest.get(n..)?;
            Some(())
        }
        [TAG_PACKED_F32, b0, b1, b2, b3, rest @ ..] => {
            let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
            *cur = rest.get(n.checked_mul(4)?..)?;
            Some(())
        }
        [TAG_PACKED_F64, b0, b1, b2, b3, rest @ ..] => {
            let n = u32::from_le_bytes([*b0, *b1, *b2, *b3]) as usize;
            *cur = rest.get(n.checked_mul(8)?..)?;
            Some(())
        }
        [tag, rest @ ..] => {
            *cur = rest;
            skip_compound(*tag, cur, wire_shapes)
        }
        [] => None,
    }
}

#[cold]
fn skip_compound(tag: u8, cur: &mut &[u8], wire_shapes: &[LazyWireShape]) -> Option<()> {
    match tag {
        6 => {
            let n = take_u32(cur)?;
            for _ in 0..n {
                skip_value_inline(cur, wire_shapes)?;
            }
            Some(())
        }
        7 => {
            let n = take_u32(cur)?;
            for _ in 0..n {
                skip_bytes(cur)?;
                skip_value_inline(cur, wire_shapes)?;
            }
            Some(())
        }
        TAG_SHAPED_RECORD => {
            let (&bytes, rest) = cur.split_first_chunk::<2>()?;
            *cur = rest;
            let id = u16::from_le_bytes(bytes) as usize;
            let n = wire_shapes.get(id)?.field_count as usize;
            for _ in 0..n {
                skip_value_inline(cur, wire_shapes)?;
            }
            Some(())
        }
        _ => None,
    }
}

#[inline(always)]
fn match_hundredth(bits: u64) -> Option<u8> {
    if bits <= MAX_HUNDREDTH_BITS {
        let k = (f64::from_bits(bits) * 100.0 + 0.5) as u8;
        if HUNDREDTHS[k as usize] == bits {
            return Some(k);
        }
    }
    None
}

pub(crate) struct CompactPacker {
    blocks: Vec<Vec<u8>>,
    offsets: Vec<u32>,
    buf: Vec<u8>,
    in_block: usize,
    total_bytes: usize,
}

impl CompactPacker {
    pub(crate) fn new(expected_rows: usize) -> Self {
        Self::with_capacity(expected_rows, 64 << 10)
    }

    pub(crate) fn with_capacity(expected_rows: usize, bytes: usize) -> Self {
        Self {
            blocks: Vec::with_capacity(expected_rows.div_ceil(BLOCK_ROWS)),
            offsets: Vec::with_capacity(expected_rows),
            buf: Vec::with_capacity(bytes.min(64 << 10)),
            in_block: 0,
            total_bytes: 0,
        }
    }

    #[inline(always)]
    pub(crate) fn buf_len(&self) -> usize {
        self.buf.len()
    }

    #[inline(always)]
    pub(crate) fn truncate_buf(&mut self, len: usize) {
        self.buf.truncate(len);
    }

    #[inline(always)]
    pub(crate) fn begin_row(&mut self) {
        self.offsets.push(self.buf.len() as u32);
    }

    #[inline(always)]
    pub(crate) fn end_row(&mut self) {
        self.in_block += 1;
        if self.in_block == BLOCK_ROWS {
            self.total_bytes += self.buf.len();
            self.blocks.push(self.buf.as_slice().into());
            self.buf.clear();
            self.in_block = 0;
        }
    }

    #[inline(always)]
    pub(crate) fn emit_tag(&mut self, tag: u8) {
        self.buf.push(tag);
    }

    #[inline(always)]
    pub(crate) fn emit_int(&mut self, bytes: [u8; 8]) {
        let v = i64::from_le_bytes(bytes);
        if (0..=255).contains(&v) {
            self.buf.extend_from_slice(&[TAG_INT_U8, v as u8]);
        } else if (i16::MIN as i64..=i16::MAX as i64).contains(&v) {
            let b = (v as i16).to_le_bytes();
            self.buf.extend_from_slice(&[TAG_INT_I16, b[0], b[1]]);
        } else {
            self.buf.push(3);
            self.buf.extend_from_slice(&bytes);
        }
    }

    #[inline(always)]
    pub(crate) fn emit_double(&mut self, bytes: [u8; 8]) {
        self.buf.extend_from_slice(&[
            4, bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
    }

    #[inline(always)]
    pub(crate) fn emit_text(&mut self, bytes: &[u8]) {
        let len = bytes.len();
        if len == 0 {
            self.buf.push(TAG_EMPTY_STRING);
        } else if len <= 255 {
            self.buf.extend_from_slice(&[TAG_SHORT_STRING, len as u8]);
            self.buf.extend_from_slice(bytes);
        } else {
            let n = (len as u32).to_le_bytes();
            self.buf.extend_from_slice(&[5, n[0], n[1], n[2], n[3]]);
            self.buf.extend_from_slice(bytes);
        }
    }

    #[inline(always)]
    pub(crate) fn emit_empty_list(&mut self) {
        self.buf.push(TAG_EMPTY_LIST);
    }

    #[inline(always)]
    pub(crate) fn emit_list_header(&mut self, n: usize) {
        let b = (n as u32).to_le_bytes();
        self.buf.extend_from_slice(&[6, b[0], b[1], b[2], b[3]]);
    }

    #[inline]
    pub(crate) fn try_emit_double_list(&mut self, body: &[u8], n: usize) -> bool {
        let (chunks, _) = body.as_chunks::<9>();
        if n <= 64 {
            let mut tmp = [0u8; 64];
            let mut broke = n;
            for (i, (slot, chunk)) in tmp[..n].iter_mut().zip(chunks).enumerate() {
                if chunk[0] != 4 {
                    return false;
                }
                let bits = u64::from_le_bytes([
                    chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7], chunk[8],
                ]);
                if let Some(h) = match_hundredth(bits) {
                    *slot = h;
                } else {
                    broke = i;
                    break;
                }
            }
            if broke == n {
                let b = (n as u32).to_le_bytes();
                self.buf
                    .extend_from_slice(&[TAG_PACKED_HUNDREDTHS, b[0], b[1], b[2], b[3]]);
                self.buf.extend_from_slice(&tmp[..n]);
                return true;
            }
            if !chunks[broke + 1..].iter().all(|c| c[0] == 4) {
                return false;
            }
        } else {
            let mut all_h = true;
            for chunk in chunks {
                if chunk[0] != 4 {
                    return false;
                }
                if all_h {
                    let bits = u64::from_le_bytes([
                        chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                        chunk[8],
                    ]);
                    if match_hundredth(bits).is_none() {
                        all_h = false;
                    }
                }
            }
            if all_h {
                let b = (n as u32).to_le_bytes();
                self.buf
                    .extend_from_slice(&[TAG_PACKED_HUNDREDTHS, b[0], b[1], b[2], b[3]]);
                self.buf.reserve(n);
                for chunk in chunks {
                    let bits = u64::from_le_bytes([
                        chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                        chunk[8],
                    ]);
                    self.buf.push(match_hundredth(bits).unwrap());
                }
                return true;
            }
        }
        self.emit_packed_floats(body, n);
        true
    }

    #[cold]
    fn emit_packed_floats(&mut self, body: &[u8], n: usize) {
        let all_f32 = body.chunks_exact(9).all(|chunk| {
            let bits = u64::from_le_bytes(chunk[1..9].try_into().unwrap());
            let f = f64::from_bits(bits) as f32;
            (f as f64).to_bits() == bits
        });
        if all_f32 {
            self.buf.reserve(n * 4 + 5);
            self.buf.push(TAG_PACKED_F32);
            self.buf.extend_from_slice(&(n as u32).to_le_bytes());
            for chunk in body.chunks_exact(9) {
                let bits = u64::from_le_bytes(chunk[1..9].try_into().unwrap());
                let f = f64::from_bits(bits) as f32;
                self.buf.extend_from_slice(&f.to_le_bytes());
            }
        } else {
            self.buf.reserve(n * 8 + 5);
            self.buf.push(TAG_PACKED_F64);
            self.buf.extend_from_slice(&(n as u32).to_le_bytes());
            for chunk in body.chunks_exact(9) {
                self.buf.extend_from_slice(&chunk[1..9]);
            }
        }
    }

    pub(crate) fn emit_numeric_list(&mut self, body: &[u8], n: usize) {
        self.buf.push(6);
        self.buf.extend_from_slice(&(n as u32).to_le_bytes());
        for chunk in body.chunks_exact(9) {
            let bytes: [u8; 8] = chunk[1..9].try_into().unwrap();
            if chunk[0] == 3 {
                self.emit_int(bytes);
            } else {
                self.emit_double(bytes);
            }
        }
    }

    #[inline(always)]
    pub(crate) fn emit_record_header(&mut self, n: usize) {
        let b = (n as u32).to_le_bytes();
        self.buf.extend_from_slice(&[7, b[0], b[1], b[2], b[3]]);
    }

    #[inline(always)]
    pub(crate) fn emit_record_key(&mut self, key: &[u8]) {
        self.buf.extend_from_slice(&(key.len() as u32).to_le_bytes());
        self.buf.extend_from_slice(key);
    }

    #[inline(always)]
    pub(crate) fn emit_raw_wire_key(&mut self, wire_key: &[u8]) {
        self.buf.extend_from_slice(wire_key);
    }

    #[inline(always)]
    pub(crate) fn emit_raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    #[inline(always)]
    pub(crate) fn emit_shaped_record(&mut self, id: u16) {
        let b = id.to_le_bytes();
        self.buf.extend_from_slice(&[TAG_SHAPED_RECORD, b[0], b[1]]);
    }

    pub(crate) fn finish(mut self, wire_shapes: Box<[LazyWireShape]>) -> Arc<CompactData> {
        if self.in_block > 0 {
            self.total_bytes += self.buf.len();
            if self.buf.capacity() > self.buf.len() + 4096 {
                self.buf.shrink_to_fit();
            }
            self.blocks.push(self.buf);
        }
        Arc::new(CompactData {
            snapshot: None,
            blocks: self.blocks.into_boxed_slice(),
            offsets: self.offsets.into_boxed_slice(),
            wire_shapes,
            total_bytes: self.total_bytes,
        })
    }
}

impl LazyBacking {
    #[inline]
    pub(crate) fn input_pos_for_sorted(&self, sorted_pos: u32) -> Option<usize> {
        if sorted_pos == u32::MAX {
            return None;
        }
        let pos = sorted_pos as usize;
        if self.sorted_input {
            (pos < self.field_count as usize).then_some(pos)
        } else {
            self.input_for_sorted.get(pos).map(|&i| i as usize)
        }
    }

    #[inline(always)]
    pub(crate) fn row_slice(&self, row_index: usize) -> Option<&[u8]> {
        let start = *self.data.offsets.get(row_index)? as usize;
        let block = self.data.blocks.get(row_index / BLOCK_ROWS)?;
        let next = row_index + 1;
        let end = if next % BLOCK_ROWS != 0 && next < self.data.offsets.len() {
            self.data.offsets[next] as usize
        } else {
            block.len()
        };
        block.get(start..end)
    }
}

#[inline(always)]
fn skip_fields(cur: &mut &[u8], count: usize, wire_shapes: &[LazyWireShape]) -> Option<()> {
    for _ in 0..count {
        skip_value_inline(cur, wire_shapes)?;
    }
    Some(())
}

#[inline(always)]
pub(crate) fn peek_two_slices<'a>(
    backing: &'a LazyBacking,
    row_index: usize,
    pos_a: Option<usize>,
    pos_b: Option<usize>,
) -> Option<(Option<&'a [u8]>, Option<&'a [u8]>)> {
    if let Some(snapshot) = &backing.data.snapshot {
        let get = |pos: Option<usize>| pos.and_then(|p| snapshot.field(row_index, p));
        return Some((get(pos_a), get(pos_b)));
    }
    let mut cur = backing.row_slice(row_index)?;
    let shapes = &backing.data.wire_shapes;
    match (pos_a, pos_b) {
        (None, None) => Some((None, None)),
        (Some(a), None) => {
            skip_fields(&mut cur, a, shapes)?;
            Some((Some(cur), None))
        }
        (None, Some(b)) => {
            skip_fields(&mut cur, b, shapes)?;
            Some((None, Some(cur)))
        }
        (Some(a), Some(b)) => {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            skip_fields(&mut cur, lo, shapes)?;
            let s_lo = cur;
            let s_hi = if hi == lo {
                s_lo
            } else {
                skip_fields(&mut cur, hi - lo, shapes)?;
                cur
            };
            if a <= b {
                Some((Some(s_lo), Some(s_hi)))
            } else {
                Some((Some(s_hi), Some(s_lo)))
            }
        }
    }
}

#[inline(always)]
pub(crate) fn slice_str_bytes<'a>(_backing: &'a LazyBacking, mut cur: &'a [u8]) -> Option<&'a [u8]> {
    let (&tag, rest) = cur.split_first()?;
    cur = rest;
    match tag {
        TAG_EMPTY_STRING => Some(b""),
        TAG_SHORT_STRING => {
            let n = take_u8(&mut cur)? as usize;
            cur.get(..n)
        }
        5 => take_bytes(&mut cur),
        _ => None,
    }
}

pub(crate) enum PeekKey<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    Text(&'a [u8]),
}

#[inline(always)]
pub(crate) fn peek_key_value<'a>(_backing: &'a LazyBacking, cur: &'a [u8]) -> Option<PeekKey<'a>> {
    let (&tag, rest) = cur.split_first()?;
    match tag {
        0 => Some(PeekKey::Null),
        1 => Some(PeekKey::Bool(false)),
        2 => Some(PeekKey::Bool(true)),
        TAG_INT_U8 => Some(PeekKey::Int(*rest.first()? as i64)),
        TAG_INT_I16 => {
            let (&bytes, _) = rest.split_first_chunk::<2>()?;
            Some(PeekKey::Int(i16::from_le_bytes(bytes) as i64))
        }
        3 => {
            let (&bytes, _) = rest.split_first_chunk::<8>()?;
            Some(PeekKey::Int(i64::from_le_bytes(bytes)))
        }
        4 => {
            let (&bytes, _) = rest.split_first_chunk::<8>()?;
            Some(PeekKey::Double(f64::from_le_bytes(bytes)))
        }
        TAG_EMPTY_STRING => Some(PeekKey::Text(b"")),
        TAG_SHORT_STRING => {
            let (&n, tail) = rest.split_first()?;
            Some(PeekKey::Text(tail.get(..n as usize)?))
        }
        5 => {
            let mut r = rest;
            Some(PeekKey::Text(take_bytes(&mut r)?))
        }
        _ => None,
    }
}

#[inline(always)]
pub(crate) fn peek_field_slice<'a>(
    backing: &'a LazyBacking,
    row_index: usize,
    sorted_pos: usize,
) -> Option<&'a [u8]> {
    let mut cur = backing.row_slice(row_index)?;
    let target = if backing.sorted_input {
        sorted_pos
    } else {
        *backing.input_for_sorted.get(sorted_pos)? as usize
    };
    skip_fields(&mut cur, target, &backing.data.wire_shapes)?;
    Some(cur)
}

#[inline(always)]
pub(crate) fn peek_str_bytes<'a>(
    backing: &'a LazyBacking,
    row_index: usize,
    sorted_pos: usize,
) -> Option<&'a [u8]> {
    let cur = peek_field_slice(backing, row_index, sorted_pos)?;
    slice_str_bytes(backing, cur)
}

#[inline(always)]
pub(crate) fn peek_str_at<'a>(
    backing: &'a LazyBacking,
    row_index: usize,
    sorted_pos: usize,
) -> Option<&'a str> {
    std::str::from_utf8(peek_str_bytes(backing, row_index, sorted_pos)?).ok()
}

pub(crate) enum Peeked {
    Ready(Value),
    Text,
    Complex,
}

#[inline(always)]
pub(crate) fn peek_field(
    backing: &LazyBacking,
    row_index: usize,
    sorted_pos: usize,
) -> Option<Peeked> {
    let cur = peek_field_slice(backing, row_index, sorted_pos)?;
    let (&tag, rest) = cur.split_first()?;
    match tag {
        0 => Some(Peeked::Ready(Value::Null)),
        1 => Some(Peeked::Ready(Value::Bool(false))),
        2 => Some(Peeked::Ready(Value::Bool(true))),
        TAG_INT_U8 => Some(Peeked::Ready(Value::Int(*rest.first()? as i64))),
        TAG_INT_I16 => {
            let (&bytes, _) = rest.split_first_chunk::<2>()?;
            Some(Peeked::Ready(Value::Int(i16::from_le_bytes(bytes) as i64)))
        }
        3 => {
            let (&bytes, _) = rest.split_first_chunk::<8>()?;
            Some(Peeked::Ready(Value::Int(i64::from_le_bytes(bytes))))
        }
        4 => {
            let (&bytes, _) = rest.split_first_chunk::<8>()?;
            Some(Peeked::Ready(Value::Double(f64::from_le_bytes(bytes))))
        }
        5 | TAG_EMPTY_STRING | TAG_SHORT_STRING => Some(Peeked::Text),
        _ => Some(Peeked::Complex),
    }
}

struct LocalShape<'a> {
    names: [&'a [u8]; SMALL],
    len: usize,
    dest: [u8; SMALL],
    shape: TableRange,
}

struct ChunkDecoder<'a> {
    base: u32,
    text: String,
    ends: Vec<u32>,
    items: Vec<Value>,
    keys: Vec<StringId>,
    records: Vec<(TableRange, TableRange)>,
    empty_string: Option<u32>,
    shapes: Vec<LocalShape<'a>>,
    wire_shapes: &'a [LazyWireShape],
    v2_shapes: Vec<Option<TableRange>>,
}

impl<'a> ChunkDecoder<'a> {
    fn push_str(&mut self, text: &str) -> Value {
        if text.is_empty() {
            if let Some(id) = self.empty_string {
                return Value::String(StringId(self.base | id));
            }
            let idx = self.ends.len() as u32;
            self.ends.push(self.text.len() as u32);
            self.empty_string = Some(idx);
            return Value::String(StringId(self.base | idx));
        }
        let idx = self.ends.len() as u32;
        self.text.push_str(text);
        self.ends.push(self.text.len() as u32);
        Value::String(StringId(self.base | idx))
    }

    #[inline]
    fn empty_list(&self) -> Value {
        Value::List(TableRange {
            start: self.base | self.items.len() as u32,
            count: 0,
        })
    }

    fn value(&mut self, cur: &mut &'a [u8], depth: usize) -> Value {
        if depth > VALUE_DEPTH {
            return Value::Null;
        }
        let Some((&tag, rest)) = cur.split_first() else {
            return Value::Null;
        };
        *cur = rest;
        match tag {
            0 => Value::Null,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            TAG_EMPTY_STRING => self.push_str(""),
            TAG_EMPTY_LIST => self.empty_list(),
            TAG_INT_U8 => {
                let Some(v) = take_u8(cur) else {
                    return Value::Null;
                };
                Value::Int(v as i64)
            }
            TAG_INT_I16 => {
                let Some((&bytes, rest)) = cur.split_first_chunk::<2>() else {
                    return Value::Null;
                };
                *cur = rest;
                Value::Int(i16::from_le_bytes(bytes) as i64)
            }
            3 => {
                let Some((&bytes, rest)) = cur.split_first_chunk::<8>() else {
                    return Value::Null;
                };
                *cur = rest;
                Value::Int(i64::from_le_bytes(bytes))
            }
            4 => {
                let Some((&bytes, rest)) = cur.split_first_chunk::<8>() else {
                    return Value::Null;
                };
                *cur = rest;
                Value::Double(f64::from_le_bytes(bytes))
            }
            TAG_SHORT_STRING => {
                let Some(n) = take_u8(cur) else {
                    return Value::Null;
                };
                let Some((bytes, rest)) = cur.split_at_checked(n as usize) else {
                    return Value::Null;
                };
                *cur = rest;
                let Ok(s) = std::str::from_utf8(bytes) else {
                    return Value::Null;
                };
                self.push_str(s)
            }
            5 => {
                let Some(bytes) = take_bytes(cur) else {
                    return Value::Null;
                };
                if bytes.len() > STRING_BYTES {
                    return Value::Null;
                }
                let Ok(s) = std::str::from_utf8(bytes) else {
                    return Value::Null;
                };
                self.push_str(s)
            }
            TAG_PACKED_HUNDREDTHS => {
                let Some(n) = take_u32(cur) else {
                    return self.empty_list();
                };
                let Some((body, rest)) = cur.split_at_checked(n) else {
                    return self.empty_list();
                };
                *cur = rest;
                let start = self.items.len() as u32;
                self.items.reserve(n);
                for &b in body {
                    self.items.push(Value::Double(f64::from_bits(HUNDREDTHS[b as usize])));
                }
                Value::List(TableRange {
                    start: self.base | start,
                    count: n as u32,
                })
            }
            TAG_PACKED_F32 => {
                let Some(n) = take_u32(cur) else {
                    return self.empty_list();
                };
                let Some(len) = n.checked_mul(4) else {
                    return self.empty_list();
                };
                let Some((body, rest)) = cur.split_at_checked(len) else {
                    return self.empty_list();
                };
                *cur = rest;
                let start = self.items.len() as u32;
                self.items.reserve(n);
                for chunk in body.chunks_exact(4) {
                    let f = f32::from_le_bytes(chunk.try_into().unwrap());
                    self.items.push(Value::Double(f as f64));
                }
                Value::List(TableRange {
                    start: self.base | start,
                    count: n as u32,
                })
            }
            TAG_PACKED_F64 => {
                let Some(n) = take_u32(cur) else {
                    return self.empty_list();
                };
                let Some(len) = n.checked_mul(8) else {
                    return self.empty_list();
                };
                let Some((body, rest)) = cur.split_at_checked(len) else {
                    return self.empty_list();
                };
                *cur = rest;
                let start = self.items.len() as u32;
                self.items.reserve(n);
                for chunk in body.chunks_exact(8) {
                    let d = f64::from_le_bytes(chunk.try_into().unwrap());
                    self.items.push(Value::Double(d));
                }
                Value::List(TableRange {
                    start: self.base | start,
                    count: n as u32,
                })
            }
            6 => self.list(cur, depth + 1),
            7 => self.nested_record(cur, depth + 1),
            TAG_SHAPED_RECORD => self.shaped_nested_record(cur, depth + 1),
            _ => Value::Null,
        }
    }

    fn list(&mut self, cur: &mut &'a [u8], depth: usize) -> Value {
        let Some(n) = take_u32(cur) else {
            return self.empty_list();
        };
        if n == 0 {
            return self.empty_list();
        }
        let start = self.items.len();
        self.items.resize(start + n, Value::Null);
        for i in 0..n {
            let item = self.value(cur, depth);
            self.items[start + i] = item;
        }
        Value::List(TableRange {
            start: self.base | start as u32,
            count: n as u32,
        })
    }

    fn nested_record(&mut self, cur: &mut &'a [u8], depth: usize) -> Value {
        let Some(n) = take_u32(cur) else {
            return Value::Null;
        };
        if n == 0 {
            let id = self.records.len() as u32;
            let empty = TableRange {
                start: CHUNKED | self.keys.len() as u32,
                count: 0,
            };
            let vals = TableRange {
                start: self.items.len() as u32,
                count: 0,
            };
            self.records.push((empty, vals));
            return Value::Record(self.base | id);
        }
        if n <= SMALL {
            let mut names = [&[][..]; SMALL];
            let mut vals = [Value::Null; SMALL];
            let mut ascii = true;
            let mut sorted = true;
            for i in 0..n {
                let Some(name) = take_bytes(cur) else {
                    return Value::Null;
                };
                if !name.is_ascii() {
                    ascii = false;
                }
                if i > 0 && names[i - 1] >= name {
                    sorted = false;
                }
                names[i] = name;
                vals[i] = self.value(cur, depth);
            }
            if ascii {
                if let Some(found) = self.shapes.iter().find(|s| {
                    s.len == n
                        && s.names[..n]
                            .iter()
                            .zip(&names[..n])
                            .all(|(a, b)| same_bytes(a, b))
                }) {
                    let shape = found.shape;
                    let dest = found.dest;
                    let mut ordered = [Value::Null; SMALL];
                    for i in 0..n {
                        ordered[dest[i] as usize] = vals[i];
                    }
                    let start = self.items.len() as u32;
                    self.items.extend_from_slice(&ordered[..n]);
                    let id = self.records.len() as u32;
                    self.records.push((
                        shape,
                        TableRange {
                            start,
                            count: n as u32,
                        },
                    ));
                    return Value::Record(self.base | id);
                }
                if sorted {
                    let keys_start = self.keys.len() as u32;
                    let mut dest = [0u8; SMALL];
                    for i in 0..n {
                        dest[i] = i as u8;
                        let s = std::str::from_utf8(names[i]).unwrap_or("");
                        let Value::String(sid) = self.push_str(s) else {
                            unreachable!()
                        };
                        self.keys.push(sid);
                    }
                    let shape = TableRange {
                        start: CHUNKED | keys_start,
                        count: n as u32,
                    };
                    if self.shapes.len() < LOCAL_SHAPES {
                        self.shapes.push(LocalShape {
                            names,
                            len: n,
                            dest,
                            shape,
                        });
                    }
                    let start = self.items.len() as u32;
                    self.items.extend_from_slice(&vals[..n]);
                    let id = self.records.len() as u32;
                    self.records.push((
                        shape,
                        TableRange {
                            start,
                            count: n as u32,
                        },
                    ));
                    return Value::Record(self.base | id);
                }
                let mut order = [0usize; SMALL];
                for i in 0..n {
                    order[i] = i;
                }
                order[..n].sort_by(|&a, &b| names[a].cmp(names[b]));
                if order[..n].windows(2).all(|w| names[w[0]] != names[w[1]]) {
                    let keys_start = self.keys.len() as u32;
                    let mut dest = [0u8; SMALL];
                    let mut ordered = [Value::Null; SMALL];
                    for (sorted_pos, &input_pos) in order[..n].iter().enumerate() {
                        dest[input_pos] = sorted_pos as u8;
                        ordered[sorted_pos] = vals[input_pos];
                        let s = std::str::from_utf8(names[input_pos]).unwrap_or("");
                        let Value::String(sid) = self.push_str(s) else {
                            unreachable!()
                        };
                        self.keys.push(sid);
                    }
                    let shape = TableRange {
                        start: CHUNKED | keys_start,
                        count: n as u32,
                    };
                    if self.shapes.len() < LOCAL_SHAPES {
                        self.shapes.push(LocalShape {
                            names,
                            len: n,
                            dest,
                            shape,
                        });
                    }
                    let start = self.items.len() as u32;
                    self.items.extend_from_slice(&ordered[..n]);
                    let id = self.records.len() as u32;
                    self.records.push((
                        shape,
                        TableRange {
                            start,
                            count: n as u32,
                        },
                    ));
                    return Value::Record(self.base | id);
                }
            }
            let mut fields = BTreeMap::new();
            for i in 0..n {
                let s = std::str::from_utf8(names[i]).unwrap_or("");
                let key = loom_strings::canonical(s);
                fields
                    .entry(key)
                    .and_modify(|pair: &mut (&str, Value)| pair.1 = vals[i])
                    .or_insert((s, vals[i]));
            }
            return self.finish_btree_record(fields);
        }
        let mut fields = BTreeMap::new();
        for _ in 0..n {
            let Some(name) = take_bytes(cur) else {
                return Value::Null;
            };
            let s = std::str::from_utf8(name).unwrap_or("");
            let val = self.value(cur, depth);
            let key = loom_strings::canonical(s);
            fields
                .entry(key)
                .and_modify(|pair: &mut (&str, Value)| pair.1 = val)
                .or_insert((s, val));
        }
        self.finish_btree_record(fields)
    }

    fn shaped_nested_record(&mut self, cur: &mut &'a [u8], depth: usize) -> Value {
        let Some((&bytes, rest)) = cur.split_first_chunk::<2>() else {
            return Value::Null;
        };
        *cur = rest;
        let id = u16::from_le_bytes(bytes) as usize;
        let Some(ws) = self.wire_shapes.get(id) else {
            return Value::Null;
        };
        let n = ws.field_count as usize;
        if n == 0 {
            let rec_id = self.records.len() as u32;
            let empty = TableRange {
                start: CHUNKED | self.keys.len() as u32,
                count: 0,
            };
            let vals = TableRange {
                start: self.items.len() as u32,
                count: 0,
            };
            self.records.push((empty, vals));
            return Value::Record(self.base | rec_id);
        }
        if ws.ascii_unique && n <= SMALL {
            let shape = if let Some(Some(s)) = self.v2_shapes.get(id) {
                *s
            } else {
                let keys_start = self.keys.len() as u32;
                for sp in 0..n {
                    let ip = if ws.sorted_input {
                        sp
                    } else {
                        ws.input_for_sorted[sp] as usize
                    };
                    let Value::String(sid) = self.push_str(&ws.names[ip]) else {
                        unreachable!()
                    };
                    self.keys.push(sid);
                }
                let s = TableRange {
                    start: CHUNKED | keys_start,
                    count: n as u32,
                };
                if id < self.v2_shapes.len() {
                    self.v2_shapes[id] = Some(s);
                }
                s
            };
            let mut ordered = [Value::Null; SMALL];
            if ws.sorted_input {
                for field in ordered.iter_mut().take(n) {
                    *field = self.value(cur, depth);
                }
            } else {
                for i in 0..n {
                    let at = ws.sorted_for_input[i] as usize;
                    ordered[at] = self.value(cur, depth);
                }
            }
            let start = self.items.len() as u32;
            self.items.extend_from_slice(&ordered[..n]);
            let rec_id = self.records.len() as u32;
            self.records.push((
                shape,
                TableRange {
                    start,
                    count: n as u32,
                },
            ));
            return Value::Record(self.base | rec_id);
        }
        let mut fields = BTreeMap::new();
        for i in 0..n {
            let s: &'a str = &ws.names[i];
            let val = self.value(cur, depth);
            let key = loom_strings::canonical(s);
            fields
                .entry(key)
                .and_modify(|pair: &mut (&str, Value)| pair.1 = val)
                .or_insert((s, val));
        }
        self.finish_btree_record(fields)
    }

    fn finish_btree_record(
        &mut self,
        fields: BTreeMap<std::borrow::Cow<'a, str>, (&'a str, Value)>,
    ) -> Value {
        let count = fields.len() as u32;
        let keys_start = self.keys.len() as u32;
        let vals_start = self.items.len() as u32;
        self.keys.reserve(fields.len());
        self.items.reserve(fields.len());
        for (_, (name, val)) in fields {
            let Value::String(sid) = self.push_str(name) else {
                unreachable!()
            };
            self.keys.push(sid);
            self.items.push(val);
        }
        let shape = TableRange {
            start: CHUNKED | keys_start,
            count,
        };
        let vals = TableRange {
            start: vals_start,
            count,
        };
        let id = self.records.len() as u32;
        self.records.push((shape, vals));
        Value::Record(self.base | id)
    }
}

fn decode_chunk(chunk: &LazyChunk, chunk_idx: usize) -> ChunkData {
    let backing = &chunk.backing;
    let first = chunk.first_row as usize;
    let local;
    let local_snapshot = backing.data.snapshot.is_some();
    let (backing, first, amounts) = if let Some(snapshot) = &backing.data.snapshot {
        let Some((data, amounts)) = snapshot.block(first, chunk.row_count as usize) else {
            return ChunkData::default();
        };
        local = LazyBacking { data, ..**backing };
        if !snapshot.matches(&local, first, chunk.row_count as usize) {
            return ChunkData::default();
        }
        (&local, 0, amounts)
    } else {
        (backing.as_ref(), first, crate::session::Amounts::default())
    };
    let count = chunk.row_count as usize;
    let field_count = backing.field_count as usize;
    let base = LAZY_BASE | ((chunk_idx as u32) << LOCAL_BITS);
    let wire_shapes = &backing.data.wire_shapes;
    let buffers = if local_snapshot {
        CHUNK_BUFFERS.try_with(|pool| pool.borrow_mut().iter_mut().find_map(Option::take)).ok().flatten()
    } else { None };
    let ChunkData { mut items, mut records, mut ends, .. } = buffers.unwrap_or_default();
    records.reserve_exact(amounts.records.max(count));
    ends.reserve_exact(amounts.texts);
    items.reserve_exact(amounts.values.max(count * field_count));
    records.resize(count, (TableRange::default(), TableRange::default()));
    let mut decoder = ChunkDecoder {
        base,
        text: String::with_capacity(amounts.bytes),
        ends,
        items,
        keys: Vec::new(),
        records,
        empty_string: None,
        shapes: Vec::new(),
        wire_shapes,
        v2_shapes: vec![None; wire_shapes.len()],
    };
    let mut fields = [Value::Null; SMALL];
    for r in 0..count {
        let Some(mut cur) = backing.row_slice(first + r) else {
            continue;
        };
        if backing.sorted_input {
            for field in fields.iter_mut().take(field_count) {
                *field = decoder.value(&mut cur, 2);
            }
        } else {
            for i in 0..field_count {
                let at = backing.sorted_for_input[i] as usize;
                fields[at] = decoder.value(&mut cur, 2);
            }
        }
        let vals_start = decoder.items.len() as u32;
        decoder.items.extend_from_slice(&fields[..field_count]);
        decoder.records[r] = (
            backing.shape,
            TableRange {
                start: vals_start,
                count: field_count as u32,
            },
        );
    }
    ChunkData {
        text: decoder.text,
        ends: decoder.ends,
        items: decoder.items,
        keys: decoder.keys,
        records: decoder.records,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::session::packet;
    use crate::values::{Arena, Values};

    fn push_str(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    fn push_double(out: &mut Vec<u8>, d: f64) {
        out.push(4);
        out.extend_from_slice(&d.to_le_bytes());
    }

    #[test]
    fn compact_blocks_roundtrip_all_value_shapes_losslessly() {
        let mut wire = b"LPI1".to_vec();
        wire.push(6);
        wire.extend_from_slice(&1u32.to_le_bytes());
        wire.push(6);
        wire.extend_from_slice(&1u32.to_le_bytes());
        wire.push(6);
        wire.extend_from_slice(&1u32.to_le_bytes());
        let rows = 300usize;
        wire.push(6);
        wire.extend_from_slice(&(rows as u32).to_le_bytes());
        let long_text = "x".repeat(300);
        let long_key = "k".repeat(60);
        for i in 0..rows {
            wire.push(7);
            wire.extend_from_slice(&10u32.to_le_bytes());
            push_str(&mut wire, "id");
            wire.push(3);
            let id_val = match i {
                0 => 0i64,
                1 => 255,
                2 => -32768,
                3 => 32767,
                4 => i64::MIN,
                5 => i64::MAX,
                _ => i as i64,
            };
            wire.extend_from_slice(&id_val.to_le_bytes());
            push_str(&mut wire, "day");
            wire.push(5);
            push_str(
                &mut wire,
                if i % 3 == 0 {
                    ""
                } else if i % 3 == 1 {
                    "Monday"
                } else {
                    &long_text
                },
            );
            push_str(&mut wire, "peaks");
            wire.push(6);
            wire.extend_from_slice(&4u32.to_le_bytes());
            match i % 4 {
                0 => {
                    for k in [0.0, 0.37, 1.0, 2.55] {
                        push_double(&mut wire, k);
                    }
                }
                1 => {
                    for k in [-0.0, 0.25, 0.5, 1.5] {
                        push_double(&mut wire, k);
                    }
                }
                2 => {
                    for k in [0.1, 1.0 / 3.0, f64::INFINITY, -1.23456789012345] {
                        push_double(&mut wire, k);
                    }
                }
                _ => {
                    wire.push(3);
                    wire.extend_from_slice(&7i64.to_le_bytes());
                    push_double(&mut wire, 0.5);
                    wire.push(3);
                    wire.extend_from_slice(&(-9i64).to_le_bytes());
                    push_double(&mut wire, 1.25);
                }
            }
            push_str(&mut wire, "empty");
            wire.push(6);
            wire.extend_from_slice(&0u32.to_le_bytes());
            push_str(&mut wire, "nested");
            wire.push(7);
            wire.extend_from_slice(&2u32.to_le_bytes());
            push_str(&mut wire, if i == 7 { &long_key } else { "emoji" });
            wire.push(5);
            push_str(&mut wire, "🔥");
            push_str(&mut wire, "count");
            wire.push(3);
            wire.extend_from_slice(&(i as i64).to_le_bytes());
            push_str(&mut wire, "flag");
            wire.push(if i % 2 == 0 { 2 } else { 1 });
            push_str(&mut wire, "none");
            wire.push(0);
            push_str(&mut wire, "short");
            wire.push(5);
            push_str(&mut wire, "ab");
            push_str(&mut wire, "dbl");
            push_double(&mut wire, -0.0);
            push_str(&mut wire, "arr");
            wire.push(6);
            wire.extend_from_slice(&2u32.to_le_bytes());
            wire.push(5);
            push_str(&mut wire, "photo:42");
            wire.push(1);
        }
        let constants = Constants::default();
        let mut arena = Arena::default();
        arena.app = true;
        let list = packet::page(&wire, |root| {
            let crate::session::Input::List([a]) = root else { return None };
            let crate::session::Input::List([b]) = *a else { return None };
            let crate::session::Input::List([c]) = *b else { return None };
            c.value(&constants, &mut arena).ok()
        })
        .flatten()
        .unwrap();
        let Value::List(range) = list else { panic!() };
        assert_eq!(range.count as usize, rows);
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let items = values.list(range).unwrap();
        for &check in &[0usize, 1, 2, 3, 4, 5, 7, 127, 128, 255, 299] {
            let Value::Record(rec_id) = items[check] else { panic!() };
            let (keys, vals) = values.record(rec_id).unwrap();
            let field = |name: &str| {
                let pos = keys
                    .iter()
                    .position(|&k| values.string(k).unwrap() == name)
                    .unwrap();
                vals[pos]
            };
            let expected_id = match check {
                0 => 0i64,
                1 => 255,
                2 => -32768,
                3 => 32767,
                4 => i64::MIN,
                5 => i64::MAX,
                _ => check as i64,
            };
            assert_eq!(field("id"), Value::Int(expected_id));
            let Value::String(day_sid) = field("day") else { panic!() };
            let expected_day = if check % 3 == 0 {
                ""
            } else if check % 3 == 1 {
                "Monday"
            } else {
                long_text.as_str()
            };
            assert_eq!(values.string(day_sid).unwrap(), expected_day);
            let Value::Double(d) = field("dbl") else { panic!() };
            assert_eq!(d.to_bits(), (-0.0f64).to_bits());
            let Value::List(pr) = field("peaks") else { panic!() };
            let pvals = values.list(pr).unwrap();
            match check % 4 {
                0 => assert_eq!(
                    pvals,
                    &[
                        Value::Double(0.0),
                        Value::Double(0.37),
                        Value::Double(1.0),
                        Value::Double(2.55)
                    ]
                ),
                1 => {
                    let Value::Double(z) = pvals[0] else { panic!() };
                    assert_eq!(z.to_bits(), (-0.0f64).to_bits());
                    assert_eq!(pvals[1], Value::Double(0.25));
                }
                2 => {
                    let Value::Double(third) = pvals[1] else { panic!() };
                    assert_eq!(third.to_bits(), (1.0f64 / 3.0).to_bits());
                    assert_eq!(pvals[2], Value::Double(f64::INFINITY));
                }
                _ => assert_eq!(
                    pvals,
                    &[
                        Value::Int(7),
                        Value::Double(0.5),
                        Value::Int(-9),
                        Value::Double(1.25)
                    ]
                ),
            }
            let Value::Record(nid) = field("nested") else { panic!() };
            let (nkeys, nvals) = values.record(nid).unwrap();
            let wanted_key = if check == 7 { long_key.as_str() } else { "emoji" };
            let kpos = nkeys
                .iter()
                .position(|&k| values.string(k).unwrap() == wanted_key)
                .unwrap();
            let Value::String(esid) = nvals[kpos] else { panic!() };
            assert_eq!(values.string(esid).unwrap(), "🔥");
        }
    }
}
