use super::changes::identical;
use super::{Instance, Turn};
use crate::document::{Document, Instruction};
use crate::hashing::Map;
use crate::model::{ExprId, NodeId, PropertyValue, SlotId, StringId, TableRange, Value};
use crate::values::{DYNAMIC, Error, Result, STRING_BYTES, Values};
use crate::vm::IMAGE_SIZE;
use std::ops::Range;

#[inline]
pub(crate) fn low_bits(n: usize) -> u64 {
    if n >= 64 {
        u64::MAX
    } else {
        (1u64 << n) - 1
    }
}

#[inline]
pub(crate) fn slot_bit(slot: SlotId) -> u64 {
    1u64 << slot.0.min(63)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldRead {
    pub(crate) local: u8,
    pub(crate) word: u16,
    pub(crate) mask: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PropRead {
    pub(crate) whole_locals: u64,
    pub(crate) slots: u64,
    pub(crate) fields_start: u32,
    pub(crate) fields_len: u16,
    pub(crate) alias_of: u8,
    pub(crate) outside: bool,
    pub(crate) has_motion_math: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NodeRead {
    pub(crate) whole_locals: u64,
    pub(crate) slots: u64,
    pub(crate) fields_start: u32,
    pub(crate) fields_len: u16,
    pub(crate) unsafe_sub: bool,
    pub(crate) has_watch: bool,
    pub(crate) has_motion_math: bool,
}

#[derive(Debug, Default)]
pub(crate) struct RowFieldReads {
    small_fields: Vec<StringId>,
    field_by_id: Vec<u16>,
    field_by_name: Map<Box<str>, u16>,
    pub(crate) motion_math_fns: Vec<u32>,
    pub(crate) has_non_ascii_fields: bool,
    pub(crate) props: Vec<PropRead>,
    pub(crate) nodes: Vec<NodeRead>,
    fields: Vec<FieldRead>,
}

const INLINE_LOCALS: usize = 4;
const INLINE_WORDS: usize = 2;

#[derive(Clone, Copy)]
pub(crate) struct SavedPatched {
    old_start: u32,
    old_end: u32,
    whole_dirty: u64,
    field_dirty: u64,
    words_len: u16,
    saved_start: u16,
    slots_start: u8,
    slots_len: u8,
    overflow_dirty: bool,
}

#[derive(Default)]
struct PatchedOverflow {
    extra_locals: Vec<(u16, u16)>,
    extra_words: Vec<(u16, u64)>,
    saved_slots: Vec<(u16, u16)>,
}

pub(crate) struct PatchedRow {
    pub(crate) old_start: u32,
    pub(crate) old_end: u32,
    pub(crate) written_slot_bit: u64,
    pub(crate) whole_dirty: u64,
    pub(crate) field_dirty: u64,
    inline_locals: [(u16, u16); INLINE_LOCALS],
    inline_words: [(u16, u64); INLINE_WORDS],
    pub(crate) words_len: u16,
    pub(crate) overflow_dirty: bool,
    pub(crate) motion_overridden: bool,
    overflow: Option<Box<PatchedOverflow>>,
    pub(crate) kept_new: Vec<Range<u32>>,
}

impl PatchedRow {
    pub(crate) fn new(
        old_start: u32,
        old_end: u32,
        written_slot_bit: u64,
        motion_overridden: bool,
        kept_new: Vec<Range<u32>>,
    ) -> Self {
        Self {
            old_start,
            old_end,
            written_slot_bit,
            whole_dirty: 0,
            field_dirty: 0,
            inline_locals: [(0, 0); INLINE_LOCALS],
            inline_words: [(0, 0); INLINE_WORDS],
            words_len: 0,
            overflow_dirty: false,
            motion_overridden,
            overflow: None,
            kept_new,
        }
    }

    pub(crate) fn reset(
        &mut self,
        old_start: u32,
        old_end: u32,
        written_slot_bit: u64,
    ) {
        self.old_start = old_start;
        self.old_end = old_end;
        self.written_slot_bit = written_slot_bit;
        self.whole_dirty = 0;
        self.field_dirty = 0;
        self.words_len = 0;
        self.overflow_dirty = false;
        if let Some(ov) = self.overflow.as_mut() {
            ov.extra_words.clear();
            ov.saved_slots.clear();
        }
    }

    #[inline]
    fn overflow_mut(&mut self) -> &mut PatchedOverflow {
        self.overflow.get_or_insert_with(Box::default)
    }

    #[inline]
    fn local_word(&self, dst: usize) -> (u16, u16) {
        if dst < INLINE_LOCALS {
            self.inline_locals[dst]
        } else {
            self.overflow
                .as_ref()
                .and_then(|ov| ov.extra_locals.get(dst - INLINE_LOCALS).copied())
                .unwrap_or((0, 0))
        }
    }

    #[inline]
    fn set_local_word(&mut self, dst: usize, range: (u16, u16)) {
        if dst < INLINE_LOCALS {
            self.inline_locals[dst] = range;
        } else {
            let idx = dst - INLINE_LOCALS;
            let extra = &mut self.overflow_mut().extra_locals;
            if idx >= extra.len() {
                extra.resize(idx + 1, (0, 0));
            }
            extra[idx] = range;
        }
    }

    #[inline]
    pub(crate) fn push_word(&mut self, start: usize, word: u16, bit: u64) -> bool {
        let len = self.words_len as usize;
        let inline_end = len.min(INLINE_WORDS);
        if start < inline_end {
            for entry in &mut self.inline_words[start..inline_end] {
                if entry.0 == word {
                    entry.1 |= bit;
                    return true;
                }
            }
        }
        if len > INLINE_WORDS
            && let Some(ov) = self.overflow.as_mut()
        {
            let extra_start = start.saturating_sub(INLINE_WORDS);
            for entry in &mut ov.extra_words[extra_start..] {
                if entry.0 == word {
                    entry.1 |= bit;
                    return true;
                }
            }
        }
        if len >= u16::MAX as usize {
            return false;
        }
        if len < INLINE_WORDS {
            self.inline_words[len] = (word, bit);
        } else {
            self.overflow_mut().extra_words.push((word, bit));
        }
        self.words_len = (len + 1) as u16;
        true
    }

    #[inline]
    pub(crate) fn truncate_words(&mut self, len: usize) {
        self.words_len = len as u16;
        if let Some(ov) = self.overflow.as_mut() {
            ov.extra_words.truncate(len.saturating_sub(INLINE_WORDS));
        }
    }

    #[inline]
    fn word_matches(&self, ws: u16, wl: u16, target_word: u16, target_mask: u64) -> bool {
        let s = ws as usize;
        if wl == 1 && s < INLINE_WORDS {
            let (w, m) = self.inline_words[s];
            return w == target_word && (m & target_mask) != 0;
        }
        let e = s + wl as usize;
        let inline_end = e.min(INLINE_WORDS);
        if s < inline_end {
            for &(w, m) in &self.inline_words[s..inline_end] {
                if w == target_word && (m & target_mask) != 0 {
                    return true;
                }
            }
        }
        if e > INLINE_WORDS
            && let Some(ov) = self.overflow.as_ref()
        {
            let es = s.saturating_sub(INLINE_WORDS);
            let ee = e - INLINE_WORDS;
            for &(w, m) in &ov.extra_words[es..ee] {
                if w == target_word && (m & target_mask) != 0 {
                    return true;
                }
            }
        }
        false
    }

    #[inline]
    pub(crate) fn set_clean(&mut self, dst: usize) {
        if dst < 64 {
            let bit = 1u64 << dst;
            self.whole_dirty &= !bit;
            self.field_dirty &= !bit;
        }
    }

    #[inline]
    pub(crate) fn set_whole(&mut self, dst: usize) {
        if dst < 64 {
            let bit = 1u64 << dst;
            self.whole_dirty |= bit;
            self.field_dirty &= !bit;
        } else {
            self.overflow_dirty = true;
        }
    }

    #[inline]
    pub(crate) fn set_field(&mut self, dst: usize, range: (u16, u16)) {
        if dst < 64 {
            let bit = 1u64 << dst;
            self.whole_dirty &= !bit;
            self.field_dirty |= bit;
            self.set_local_word(dst, range);
        } else {
            self.overflow_dirty = true;
        }
    }

    #[inline]
    pub(crate) fn copy_alias(&mut self, dst: usize, src: usize) {
        if dst >= 64 {
            self.overflow_dirty = true;
            return;
        }
        if src >= 64 {
            self.set_whole(dst);
            return;
        }
        let sbit = 1u64 << src;
        if self.whole_dirty & sbit != 0 {
            self.set_whole(dst);
        } else if self.field_dirty & sbit != 0 {
            let range = self.local_word(src);
            self.set_field(dst, range);
        } else {
            self.set_clean(dst);
        }
    }

    pub(crate) fn save_scope(&mut self, from: usize, count: usize) -> SavedPatched {
        let start = from.min(64);
        let len = count.min(64 - start);
        let overflow_dirty = self.overflow_dirty;
        let saved_start = if len == 0 {
            self.overflow.as_ref().map_or(0, |ov| ov.saved_slots.len())
        } else {
            let cur_len = self.overflow_mut().saved_slots.len();
            if cur_len + len <= u16::MAX as usize {
                for i in start..start + len {
                    let entry = self.local_word(i);
                    self.overflow_mut().saved_slots.push(entry);
                }
                cur_len
            } else {
                self.overflow_dirty = true;
                cur_len.min(u16::MAX as usize)
            }
        };
        let stored_len = if self.overflow_dirty && !overflow_dirty { 0 } else { len };
        SavedPatched {
            old_start: self.old_start,
            old_end: self.old_end,
            whole_dirty: self.whole_dirty,
            field_dirty: self.field_dirty,
            words_len: self.words_len,
            saved_start: saved_start as u16,
            slots_start: start as u8,
            slots_len: stored_len as u8,
            overflow_dirty,
        }
    }

    pub(crate) fn restore_scope(&mut self, saved: SavedPatched) {
        self.old_start = saved.old_start;
        self.old_end = saved.old_end;
        self.whole_dirty = saved.whole_dirty;
        self.field_dirty = saved.field_dirty;
        self.overflow_dirty = saved.overflow_dirty;
        self.truncate_words(saved.words_len as usize);
        let start = saved.slots_start as usize;
        let len = saved.slots_len as usize;
        if len > 0 {
            let saved_start = saved.saved_start as usize;
            for off in 0..len {
                let entry = self.overflow.as_ref().unwrap().saved_slots[saved_start + off];
                self.set_local_word(start + off, entry);
            }
            if let Some(ov) = self.overflow.as_mut() {
                ov.saved_slots.truncate(saved_start);
            }
        }
    }

    #[inline]
    fn fields_dirty(&self, reads: &RowFieldReads, start: u32, len: u16) -> bool {
        if len == 0 {
            return false;
        }
        let s = start as usize;
        let e = s + len as usize;
        for entry in &reads.fields[s..e] {
            if entry.local >= 64 {
                return true;
            }
            let bit = 1u64 << entry.local;
            if self.whole_dirty & bit != 0 {
                return true;
            }
            if self.field_dirty & bit != 0 {
                let (ws, wl) = self.local_word(entry.local as usize);
                if self.word_matches(ws, wl, entry.word, entry.mask) {
                    return true;
                }
            }
        }
        false
    }

    #[inline]
    pub(crate) fn node_dirty(
        &self,
        reads: &RowFieldReads,
        node: NodeId,
        has_active_watches: bool,
    ) -> bool {
        if self.overflow_dirty {
            return true;
        }
        let Some(nr) = reads.nodes.get(node.0 as usize) else {
            return true;
        };
        if nr.unsafe_sub
            || (nr.has_motion_math && self.motion_overridden)
            || (nr.has_watch && has_active_watches)
            || (nr.slots & self.written_slot_bit) != 0
        {
            return true;
        }
        let dirty_locals = self.whole_dirty | self.field_dirty;
        if (nr.whole_locals & dirty_locals) != 0 {
            return true;
        }
        self.fields_dirty(reads, nr.fields_start, nr.fields_len)
    }

    #[inline]
    pub(crate) fn prop_dirty(&self, reads: &RowFieldReads, prop_idx: usize) -> bool {
        if self.overflow_dirty {
            return true;
        }
        let Some(pr) = reads.props.get(prop_idx) else {
            return true;
        };
        if pr.outside
            || (pr.has_motion_math && self.motion_overridden)
            || (pr.slots & self.written_slot_bit) != 0
        {
            return true;
        }
        let dirty_locals = self.whole_dirty | self.field_dirty;
        if (pr.whole_locals & dirty_locals) != 0 {
            return true;
        }
        self.fields_dirty(reads, pr.fields_start, pr.fields_len)
    }
}

fn add_field(map: &mut Vec<FieldRead>, local: u8, word: u16, bit: u64) {
    if bit == 0 {
        return;
    }
    for entry in map.iter_mut() {
        if entry.local == local && entry.word == word {
            entry.mask |= bit;
            return;
        }
    }
    map.push(FieldRead {
        local,
        word,
        mask: bit,
    });
}

fn is_motion_math_name(doc: &Document<'_>, fn_idx: u32) -> bool {
    let Some(&id) = doc.functions.get(fn_idx as usize) else {
        return false;
    };
    matches!(
        doc.constants.string(id),
        Some(
            "motion.ease"
                | "motion.springRemaining"
                | "motion.springImpulse"
                | "motion.springSettle"
                | "motion.springSamples"
        )
    )
}

struct ExprScan<'a, 'd> {
    doc: &'a Document<'d>,
    field_names: Vec<StringId>,
    field_by_id: Vec<u16>,
    name_to_pos: Map<&'a str, u16>,
    has_non_ascii_fields: bool,
    callee_cache: Vec<Option<(u64, bool, bool)>>,
    callee_seen: Vec<ExprId>,
}

impl<'a, 'd> ExprScan<'a, 'd> {
    fn new(doc: &'a Document<'d>) -> Self {
        let count = doc.program.expressions.len();
        Self {
            doc,
            field_names: Vec::new(),
            field_by_id: Vec::new(),
            name_to_pos: Map::default(),
            has_non_ascii_fields: false,
            callee_cache: vec![None; count],
            callee_seen: Vec::new(),
        }
    }

    fn intern_field(&mut self, id: StringId) -> Option<(u16, u64)> {
        let idx = id.0 as usize;
        if idx < self.field_by_id.len() && self.field_by_id[idx] != u16::MAX {
            let pos = self.field_by_id[idx];
            return Some((pos / 64, 1u64 << (pos % 64)));
        }
        let name = self.doc.constants.string(id)?;
        if !name.is_ascii() {
            self.has_non_ascii_fields = true;
        }
        if idx >= self.field_by_id.len() {
            self.field_by_id.resize(idx + 1, u16::MAX);
        }
        let pos = if let Some(&existing) = self.name_to_pos.get(name) {
            self.field_by_id[idx] = existing;
            existing
        } else if self.field_names.len() < u16::MAX as usize - 1 {
            let next = self.field_names.len() as u16;
            self.field_names.push(id);
            self.name_to_pos.insert(name, next);
            self.field_by_id[idx] = next;
            next
        } else {
            return None;
        };
        Some((pos / 64, 1u64 << (pos % 64)))
    }

    fn callee_dfs(&mut self, expr: ExprId) -> (u64, bool, bool, bool) {
        let idx = expr.0 as usize;
        if idx >= self.callee_cache.len() {
            return (0, true, false, false);
        }
        if let Some((s, o, m)) = self.callee_cache[idx] {
            return (s, o, m, false);
        }
        if self.callee_seen.contains(&expr) {
            return (0, false, false, true);
        }
        self.callee_seen.push(expr);
        let mut slots = 0u64;
        let mut outside = false;
        let mut motion = false;
        let mut hit_cycle = false;
        if let Some(code) = self
            .doc
            .program
            .expressions
            .get(idx)
            .and_then(|r| r.slice(&self.doc.program.instructions))
        {
            for op in code {
                match *op {
                    Instruction::Slot(s) => slots |= slot_bit(s),
                    Instruction::Host(f, _) => {
                        if is_motion_math_name(self.doc, f) {
                            motion = true;
                        } else {
                            outside = true;
                        }
                    }
                    Instruction::Call(IMAGE_SIZE, _) => outside = true,
                    Instruction::Apply(next, _) | Instruction::Each(_, next, _) => {
                        let (ns, no, nm, nc) = self.callee_dfs(next);
                        slots |= ns;
                        outside |= no;
                        motion |= nm;
                        hit_cycle |= nc;
                    }
                    _ => {}
                }
            }
        } else {
            outside = true;
        }
        if !hit_cycle {
            self.callee_cache[idx] = Some((slots, outside, motion));
        }
        (slots, outside, motion, hit_cycle)
    }

    fn callee_effects(&mut self, expr: ExprId) -> (u64, bool, bool) {
        let idx = expr.0 as usize;
        if idx >= self.callee_cache.len() {
            return (0, true, false);
        }
        if let Some(cached) = self.callee_cache[idx] {
            return cached;
        }
        self.callee_seen.clear();
        let (slots, outside, motion, _) = self.callee_dfs(expr);
        self.callee_cache[idx] = Some((slots, outside, motion));
        (slots, outside, motion)
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_expr(
        &mut self,
        expr: ExprId,
        whole: &mut u64,
        slots: &mut u64,
        outside: &mut bool,
        motion: &mut bool,
        fmap: &mut Vec<FieldRead>,
        seen: &mut Vec<ExprId>,
    ) {
        if seen.contains(&expr) {
            return;
        }
        seen.push(expr);
        let Some(code) = self
            .doc
            .program
            .expressions
            .get(expr.0 as usize)
            .and_then(|r| r.slice(&self.doc.program.instructions))
        else {
            *outside = true;
            return;
        };
        for (i, op) in code.iter().enumerate() {
            match *op {
                Instruction::Slot(s) => *slots |= slot_bit(s),
                Instruction::Local(k) => {
                    if k >= 64 {
                        *outside = true;
                    } else if let Some(Instruction::Field(f)) = code.get(i + 1) {
                        if let Some((word, bit)) = self.intern_field(*f) {
                            add_field(fmap, k, word, bit);
                        } else {
                            *outside = true;
                        }
                    } else {
                        *whole |= 1u64 << k;
                    }
                }
                Instruction::Store(k) => {
                    if k >= 64 {
                        *outside = true;
                    } else {
                        *whole |= 1u64 << k;
                    }
                }
                Instruction::Host(f, _) => {
                    if is_motion_math_name(self.doc, f) {
                        *motion = true;
                    } else {
                        *outside = true;
                    }
                }
                Instruction::Call(IMAGE_SIZE, _) => *outside = true,
                Instruction::Apply(callee, _) => {
                    let (cs, co, cm) = self.callee_effects(callee);
                    *slots |= cs;
                    *outside |= co;
                    *motion |= cm;
                }
                Instruction::Each(_, body, _) => {
                    self.scan_expr(body, whole, slots, outside, motion, fmap, seen);
                }
                _ => {}
            }
        }
    }
}

impl RowFieldReads {
    pub(crate) fn build(doc: &Document<'_>) -> Self {
        let mut scan = ExprScan::new(doc);
        let mut props = Vec::with_capacity(doc.tree.properties.len());
        let mut fields: Vec<FieldRead> = Vec::new();
        let mut fmap: Vec<FieldRead> = Vec::new();
        let mut seen: Vec<ExprId> = Vec::new();

        for prop in &doc.tree.properties {
            fmap.clear();
            let mut whole = 0u64;
            let mut slots = 0u64;
            let mut outside = false;
            let mut has_motion_math = false;
            let mut alias_of = u8::MAX;
            match prop.value {
                PropertyValue::Expression(expr) => {
                    if let Some(&[Instruction::Local(src)]) = doc
                        .program
                        .expressions
                        .get(expr.0 as usize)
                        .and_then(|r| r.slice(&doc.program.instructions))
                        && src < 64
                    {
                        alias_of = src;
                    }
                    seen.clear();
                    scan.scan_expr(
                        expr,
                        &mut whole,
                        &mut slots,
                        &mut outside,
                        &mut has_motion_math,
                        &mut fmap,
                        &mut seen,
                    );
                }
                PropertyValue::Binding(s) => {
                    slots |= slot_bit(s);
                }
                PropertyValue::Constant(_) | PropertyValue::Action(_) => {}
            }
            let fields_start = fields.len() as u32;
            fields.extend_from_slice(&fmap);
            let fields_len = fmap.len().min(u16::MAX as usize) as u16;
            if fmap.len() > u16::MAX as usize {
                outside = true;
            }
            props.push(PropRead {
                whole_locals: whole,
                slots,
                fields_start,
                fields_len,
                alias_of,
                outside,
                has_motion_math,
            });
        }

        let node_count = doc.tree.nodes.len();
        let mut nodes = vec![NodeRead::default(); node_count];
        let mut state = vec![0u8; node_count];

        fn visit(
            id: NodeId,
            doc: &Document<'_>,
            props: &[PropRead],
            nodes: &mut [NodeRead],
            fields: &mut Vec<FieldRead>,
            state: &mut [u8],
        ) {
            let idx = id.0 as usize;
            if idx >= nodes.len() || state[idx] == 2 {
                return;
            }
            if state[idx] == 1 {
                nodes[idx].unsafe_sub = true;
                return;
            }
            state[idx] = 1;
            let node = doc.tree.nodes[idx];
            let mut whole = 0u64;
            let mut slots = 0u64;
            let mut unsafe_sub = false;
            let mut has_watch = false;
            let mut has_motion_math = false;
            let mut fmap: Vec<FieldRead> = Vec::new();

            if (node.kind == 28 && node.locals as usize + node.properties.count as usize > 64)
                || (node.kind == 16 && node.locals as usize + 2 > 64)
            {
                unsafe_sub = true;
            }

            if let Some(children) = node.children.slice(&doc.tree.children) {
                for &child in children {
                    visit(child, doc, props, nodes, fields, state);
                    if let Some(&cn) = nodes.get(child.0 as usize) {
                        whole |= cn.whole_locals;
                        slots |= cn.slots;
                        unsafe_sub |= cn.unsafe_sub;
                        has_watch |= cn.has_watch;
                        has_motion_math |= cn.has_motion_math;
                        let s = cn.fields_start as usize;
                        let e = s + cn.fields_len as usize;
                        for entry in &fields[s..e] {
                            add_field(&mut fmap, entry.local, entry.word, entry.mask);
                        }
                    } else {
                        unsafe_sub = true;
                    }
                }
            } else {
                unsafe_sub = true;
            }

            if matches!(node.kind, 28 | 16) {
                let keep = low_bits(node.locals as usize);
                whole &= keep;
                fmap.retain(|entry| entry.local < node.locals);
            }

            let p_start = node.properties.start as usize;
            let p_end = p_start + node.properties.count as usize;
            if let Some(raw_props) = doc.tree.properties.get(p_start..p_end) {
                for (off, raw) in raw_props.iter().enumerate() {
                    if raw.key == 276 {
                        has_watch = true;
                    }
                    let pr = props[p_start + off];
                    slots |= pr.slots;
                    unsafe_sub |= pr.outside;
                    has_motion_math |= pr.has_motion_math;
                    let mask_locals = node.kind == 28 || (node.kind == 16 && raw.key == 40);
                    let keep = if mask_locals {
                        low_bits(node.locals as usize)
                    } else {
                        u64::MAX
                    };
                    whole |= pr.whole_locals & keep;
                    let s = pr.fields_start as usize;
                    let e = s + pr.fields_len as usize;
                    for entry in &fields[s..e] {
                        if !mask_locals || entry.local < node.locals {
                            add_field(&mut fmap, entry.local, entry.word, entry.mask);
                        }
                    }
                }
            } else {
                unsafe_sub = true;
            }

            let fields_start = fields.len() as u32;
            fields.extend_from_slice(&fmap);
            let fields_len = if fmap.len() > u16::MAX as usize {
                unsafe_sub = true;
                0
            } else {
                fmap.len() as u16
            };
            nodes[idx] = NodeRead {
                whole_locals: whole,
                slots,
                fields_start,
                fields_len,
                unsafe_sub,
                has_watch,
                has_motion_math,
            };
            state[idx] = 2;
        }

        for i in 0..node_count {
            if state[i] == 0 {
                visit(NodeId(i as u32), doc, &props, &mut nodes, &mut fields, &mut state);
            }
        }

        let motion_math_fns: Vec<u32> = (0..doc.functions.len() as u32)
            .filter(|&f| is_motion_math_name(doc, f))
            .collect();

        let (small_fields, mut field_by_name) = if scan.field_names.len() <= 16 {
            (scan.field_names, Map::default())
        } else {
            let mut map = Map::default();
            map.reserve(scan.field_names.len());
            for (pos, &id) in scan.field_names.iter().enumerate() {
                if let Some(name) = doc.constants.string(id) {
                    map.entry(name.into()).or_insert(pos as u16);
                }
            }
            (Vec::new(), map)
        };
        scan.field_by_id.shrink_to_fit();
        field_by_name.shrink_to_fit();
        fields.shrink_to_fit();

        Self {
            small_fields,
            field_by_id: scan.field_by_id,
            field_by_name,
            motion_math_fns,
            has_non_ascii_fields: scan.has_non_ascii_fields,
            props,
            nodes,
            fields,
        }
    }

    #[cfg(test)]
    pub(crate) fn memory_bytes(&self) -> (usize, usize, usize, usize, usize) {
        let by_id = self.field_by_id.capacity() * size_of::<u16>()
            + self.small_fields.capacity() * size_of::<StringId>();
        let by_name_keys: usize = self.field_by_name.keys().map(|k| k.len()).sum();
        let by_name = self.field_by_name.capacity() * (size_of::<Box<str>>() + size_of::<u16>() + 8) + by_name_keys;
        let props = self.props.capacity() * size_of::<PropRead>();
        let nodes = self.nodes.capacity() * size_of::<NodeRead>();
        let fields = self.fields.capacity() * size_of::<FieldRead>();
        (by_id, by_name, props, nodes, fields)
    }

    #[inline]
    pub(crate) fn field_word_bit(
        &self,
        values: Values<'_>,
        key: StringId,
    ) -> Result<Option<(u16, u64)>> {
        if key.0 < DYNAMIC {
            let p = self.field_by_id.get(key.0 as usize).copied().unwrap_or(u16::MAX);
            if p != u16::MAX {
                return Ok(Some((p / 64, 1u64 << (p % 64))));
            }
        }
        let name = values.key(key)?;
        if !self.small_fields.is_empty() {
            for (pos, &id) in self.small_fields.iter().enumerate() {
                if values.constants.string(id) == Some(name.as_ref()) {
                    return Ok(Some((0, 1u64 << pos)));
                }
            }
            return Ok(None);
        }
        let pos = self.field_by_name.get(name.as_ref()).copied();
        Ok(pos.map(|p| (p / 64, 1u64 << (p % 64))))
    }
}

pub(crate) fn diff_record_fields_into(
    reads: &RowFieldReads,
    values: Values<'_>,
    before: Value,
    after: Value,
    patched: &mut PatchedRow,
) -> Result<Option<(bool, u16, u16)>> {
    if reads.has_non_ascii_fields || values.arena.forms.is_some() {
        return Ok(None);
    }
    let (Value::Record(a), Value::Record(b)) = (before, after) else {
        return Ok(None);
    };
    let (ak, av) = values.record(a)?;
    let (bk, bv) = values.record(b)?;
    let start = patched.words_len as usize;
    let mut any_diff = false;
    let mut rem = STRING_BYTES;
    if ak.len() == bk.len() {
        let mut aligned = true;
        for i in 0..ak.len() {
            if ak[i] != bk[i] && values.key(ak[i])? != values.key(bk[i])? {
                aligned = false;
                break;
            }
            if av[i] != bv[i] {
                match identical(values, av[i], bv[i], &mut rem) {
                    Some(true) => {}
                    Some(false) => {
                        any_diff = true;
                        if let Some((word, bit)) = reads.field_word_bit(values, ak[i])?
                            && !patched.push_word(start, word, bit)
                        {
                            patched.truncate_words(start);
                            return Ok(None);
                        }
                    }
                    None => {
                        patched.truncate_words(start);
                        return Ok(None);
                    }
                }
            }
        }
        if aligned {
            let len = patched.words_len as usize - start;
            return Ok(Some((any_diff, start as u16, len as u16)));
        }
    }
    patched.truncate_words(start);
    any_diff = false;
    if ak.len() + bk.len() > 32 {
        let mut b_map: Map<std::borrow::Cow<'_, str>, (Value, bool)> = Map::default();
        b_map.reserve(bk.len());
        for (j, &kb) in bk.iter().enumerate() {
            b_map.insert(values.key(kb)?, (bv[j], false));
        }
        for (i, &k) in ak.iter().enumerate() {
            let name = values.key(k)?;
            match b_map.get_mut(&name) {
                Some((vb, seen)) => {
                    *seen = true;
                    if av[i] != *vb {
                        match identical(values, av[i], *vb, &mut rem) {
                            Some(true) => {}
                            Some(false) => {
                                any_diff = true;
                                if let Some((word, bit)) = reads.field_word_bit(values, k)?
                                    && !patched.push_word(start, word, bit)
                                {
                                    patched.truncate_words(start);
                                    return Ok(None);
                                }
                            }
                            None => {
                                patched.truncate_words(start);
                                return Ok(None);
                            }
                        }
                    }
                }
                None => {
                    any_diff = true;
                    if let Some((word, bit)) = reads.field_word_bit(values, k)?
                        && !patched.push_word(start, word, bit)
                    {
                        patched.truncate_words(start);
                        return Ok(None);
                    }
                }
            }
        }
        for &kb in bk {
            let name = values.key(kb)?;
            if b_map.get(&name).is_some_and(|&(_, seen)| !seen) {
                any_diff = true;
                if let Some((word, bit)) = reads.field_word_bit(values, kb)?
                    && !patched.push_word(start, word, bit)
                {
                    patched.truncate_words(start);
                    return Ok(None);
                }
            }
        }
    } else {
        for (i, &k) in ak.iter().enumerate() {
            let name = values.key(k)?;
            let mut found = None;
            for (j, &kb) in bk.iter().enumerate() {
                if kb == k || values.key(kb)? == name {
                    found = Some(bv[j]);
                    break;
                }
            }
            match found {
                Some(vb) if av[i] == vb => {}
                Some(vb) => match identical(values, av[i], vb, &mut rem) {
                    Some(true) => {}
                    Some(false) => {
                        any_diff = true;
                        if let Some((word, bit)) = reads.field_word_bit(values, k)?
                            && !patched.push_word(start, word, bit)
                        {
                            patched.truncate_words(start);
                            return Ok(None);
                        }
                    }
                    None => {
                        patched.truncate_words(start);
                        return Ok(None);
                    }
                },
                None => {
                    any_diff = true;
                    if let Some((word, bit)) = reads.field_word_bit(values, k)?
                        && !patched.push_word(start, word, bit)
                    {
                        patched.truncate_words(start);
                        return Ok(None);
                    }
                }
            }
        }
        for &kb in bk {
            let name = values.key(kb)?;
            let mut present = false;
            for &ka in ak {
                if ka == kb || values.key(ka)? == name {
                    present = true;
                    break;
                }
            }
            if !present {
                any_diff = true;
                if let Some((word, bit)) = reads.field_word_bit(values, kb)?
                    && !patched.push_word(start, word, bit)
                {
                    patched.truncate_words(start);
                    return Ok(None);
                }
            }
        }
    }
    let len = patched.words_len as usize - start;
    Ok(Some((any_diff, start as u16, len as u16)))
}

impl<'a> Turn<'a, '_> {
    pub(super) fn patched_old_instance(&self, index: NodeId, scope_len: usize, prop_count: usize) -> Option<usize> {
        let (_, patched) = self.patched.as_ref()?;
        let old_inst = self.ids.found_origin()?;
        if old_inst < patched.old_start as usize || old_inst >= patched.old_end as usize {
            return None;
        }
        let inst = self.state.instances[old_inst];
        (inst.node == index
            && inst.locals.count as usize == scope_len
            && inst.properties.count as usize == prop_count)
            .then_some(old_inst)
    }

    pub(super) fn keep_patched_property(
        &mut self,
        old_inst: Option<usize>,
        doc_prop: usize,
        at: usize,
    ) -> Option<Value> {
        let old_inst = old_inst?;
        let (reads, patched) = self.patched.as_ref()?;
        if patched.prop_dirty(reads, doc_prop) {
            return None;
        }
        let old_prop_idx = self.state.instances[old_inst].properties.start as usize + at;
        for consumer in self.state.dependencies.within(old_prop_idx..old_prop_idx + 1) {
            self.state.reads.extend_from_slice(consumer.slots());
        }
        Some(self.state.properties[old_prop_idx].value)
    }

    pub(super) fn keep_patched_subtree(
        &mut self,
        id: u32,
        index: NodeId,
        scope: &[Value],
    ) -> Result<bool> {
        let (old_start, old_end, root_mask) = {
            let Some((reads, patched)) = self.patched.as_ref() else {
                return Ok(false);
            };
            if scope.len() > 64 || patched.overflow_dirty {
                return Ok(false);
            }
            let has_active_watches = !self.state.watches.is_empty();
            if patched.node_dirty(reads, index, has_active_watches) {
                return Ok(false);
            }
            (
                patched.old_start as usize,
                patched.old_end as usize,
                (patched.whole_dirty | patched.field_dirty) & low_bits(scope.len()),
            )
        };
        let Some(known_at) = self.ids.found() else {
            return Ok(false);
        };
        let Some(old_inst) = self.ids.found_origin() else {
            return Ok(false);
        };
        if old_inst < old_start || old_inst >= old_end {
            return Ok(false);
        }
        let old_root = self.state.instances[old_inst];
        if old_root.node != index || old_root.locals.count as usize != scope.len() {
            return Ok(false);
        }
        let inside = |i: &&Instance| i.parent.is_some_and(|parent| parent as usize >= old_inst);
        let to = old_inst
            + 1
            + self.state.instances[old_inst + 1..old_end]
                .iter()
                .take_while(inside)
                .count();
        let count = to - old_inst;
        self.budget.charge(count - 1)?;
        if self.state.instances.len() + count - 1 > self.hosts.element_limit + self.state.leaving {
            return Err(Error::Limit("element count"));
        }
        let mut prop_start = usize::MAX;
        let mut prop_end = 0usize;
        for inst in &self.state.instances[old_inst..to] {
            if inst.properties.count > 0 {
                let s = inst.properties.start as usize;
                prop_start = prop_start.min(s);
                prop_end = prop_end.max(s + inst.properties.count as usize);
            }
        }
        let prop_span = if prop_start <= prop_end {
            prop_start..prop_end
        } else {
            0..0
        };
        let mut loc_start = usize::MAX;
        let mut loc_end = 0usize;
        for inst in &self.state.instances[old_inst + 1..to] {
            if inst.locals.count > 0 {
                let s = inst.locals.start as usize;
                loc_start = loc_start.min(s);
                loc_end = loc_end.max(s + inst.locals.count as usize);
            }
        }
        let loc_span = if loc_start <= loc_end {
            loc_start..loc_end
        } else {
            0..0
        };
        let prop_shift = self.state.properties.len() as i64 - prop_span.start as i64;
        let loc_shift = self.state.locals.len() as i64 - loc_span.start as i64;
        let inst_shift = i64::from(id) - old_inst as i64;
        let shifted = |range: TableRange, by: i64| TableRange {
            start: if range.count == 0 {
                0
            } else {
                (i64::from(range.start) + by) as u32
            },
            count: range.count,
        };
        if !prop_span.is_empty() {
            self.state.properties.extend_from_within(prop_span.clone());
        }
        if !loc_span.is_empty() {
            self.state.locals.extend_from_within(loc_span);
        }
        self.state.instances[id as usize].properties = shifted(old_root.properties, prop_shift);
        let mut stack_masks = [0u64; 64];
        let mut heap_masks = Vec::new();
        let masks: &mut [u64] = if count <= 64 {
            &mut stack_masks[..count]
        } else {
            heap_masks.resize(count, 0);
            &mut heap_masks
        };
        masks[0] = if matches!(old_root.kind, 28 | 16) {
            root_mask & low_bits(self.doc.tree.nodes[old_root.node.0 as usize].locals as usize)
        } else {
            root_mask
        };
        self.state.instances.reserve(count - 1);
        for off in 1..count {
            let src = old_inst + off;
            let inst = self.state.instances[src];
            let parent_off = inst.parent.unwrap() as usize - old_inst;
            let my_mask = masks[parent_off];
            masks[off] = if matches!(inst.kind, 28 | 16) {
                my_mask & low_bits(self.doc.tree.nodes[inst.node.0 as usize].locals as usize)
            } else {
                my_mask
            };
            let locals = shifted(inst.locals, loc_shift);
            let mut bits = my_mask;
            while bits != 0 {
                let at = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if at < locals.count as usize {
                    self.state.locals[locals.start as usize + at] = scope[at];
                }
            }
            self.state.instances.push(Instance {
                parent: inst.parent.map(|p| (i64::from(p) + inst_shift) as u32),
                properties: shifted(inst.properties, prop_shift),
                locals,
                ..inst
            });
        }
        if !prop_span.is_empty() {
            self.state
                .dependencies
                .copy_within(prop_span, inst_shift, prop_shift);
        }
        for at in id..self.state.instances.len() as u32 {
            let kept = self.state.instances[at as usize];
            if kept.kind == 16
                && let Some(list) = self.state.lists.get_mut(&kept.identity)
            {
                list.instance = at;
            }
        }
        self.ids.skip_known(known_at, count);
        if let Some((_, patched)) = self.patched.as_mut() {
            patched.kept_new.push(id..self.state.instances.len() as u32);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::{Constants, StateSlot};
    use crate::document::{Document, Instruction, Program};
    use crate::model::{Node, NodeTable, Property, Trust};
    use crate::session::{Event, Input, ListOp, Session};

    #[test]
    fn patched_row_skips_unchanged_subtrees_through_let_alias_and_matches_fresh_build() {
        let r = |start: u32, count: u32| TableRange { start, count };
        let constants = Constants::from_strings(vec!["chats", "id", "title", "unread", "online"]);
        let mut instructions = Vec::new();
        let mut expressions = Vec::new();
        let mut push_expr = |code: Vec<Instruction>| -> ExprId {
            let start = instructions.len() as u32;
            let len = code.len() as u32;
            instructions.extend(code);
            let id = ExprId(expressions.len() as u32);
            expressions.push(r(start, len));
            id
        };
        let e_chats = push_expr(vec![Instruction::Slot(SlotId(0))]);
        let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
        let e_alias = push_expr(vec![Instruction::Local(0)]);
        let e_title = push_expr(vec![Instruction::Local(1), Instruction::Field(StringId(2))]);
        let e_unread = push_expr(vec![Instruction::Local(1), Instruction::Field(StringId(3))]);
        let e_online = push_expr(vec![Instruction::Local(1), Instruction::Field(StringId(4))]);
        let e_inner_title = push_expr(vec![Instruction::Local(2)]);

        let mut properties = Vec::new();
        let mut children = Vec::new();
        let mut nodes = Vec::new();
        let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
            let p_start = properties.len() as u32;
            properties.extend_from_slice(props);
            let c_start = children.len() as u32;
            children.extend_from_slice(kids);
            let id = NodeId(nodes.len() as u32);
            nodes.push(Node {
                kind,
                locals,
                properties: r(p_start, props.len() as u32),
                children: r(c_start, kids.len() as u32),
            });
            id
        };

        let avatar_text = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_inner_title) }], &[]);
        let avatar_let = add_node(
            28,
            2,
            &[
                Property { key: 39, value: PropertyValue::Expression(e_title) },
                Property { key: 39, value: PropertyValue::Expression(e_online) },
            ],
            &[avatar_text],
        );
        let badge = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_unread) }], &[]);
        let row_stack = add_node(1, 0, &[], &[avatar_let, badge]);
        let row_let = add_node(28, 1, &[Property { key: 39, value: PropertyValue::Expression(e_alias) }], &[row_stack]);
        let foreach = add_node(
            16,
            0,
            &[
                Property { key: 39, value: PropertyValue::Expression(e_chats) },
                Property { key: 40, value: PropertyValue::Expression(e_key) },
            ],
            &[row_let],
        );
        let list = add_node(13, 0, &[], &[foreach]);
        let root = add_node(12, 0, &[], &[list]);

        let doc = Document {
            title: StringId(0),
            slots: vec![StateSlot {
                name: StringId(0),
                initial: Value::Null,
            }],
            functions: Vec::new(),
            constants,
            program: Program {
                expressions,
                instructions,
                ..Program::default()
            },
            tree: NodeTable { nodes, children, properties },
            root,
            handlers: Vec::new(),
            sources: Vec::new(),
            meta: None,
        };

        let reads = doc.row_reads();
        let row_let_prop = doc.tree.nodes[row_let.0 as usize].properties.start as usize;
        assert_eq!(reads.props[row_let_prop].alias_of, 0);
        let mut patched_probe = PatchedRow::new(0, 0, slot_bit(SlotId(0)), false, Vec::new());
        let (w, b) = reads
            .field_word_bit(
                Values {
                    constants: &doc.constants,
                    arena: &crate::values::Arena::default(),
                },
                StringId(3),
            )
            .unwrap()
            .unwrap();
        patched_probe.push_word(0, w, b);
        patched_probe.set_field(0, (0, 1));
        patched_probe.copy_alias(1, 0);
        assert!(!patched_probe.node_dirty(reads, avatar_let, false));
        assert!(patched_probe.node_dirty(reads, badge, false));

        let rows = [
            Input::Record(&[
                ("id", Input::Int(1)),
                ("title", Input::Text("Alice")),
                ("unread", Input::Int(0)),
                ("online", Input::Bool(false)),
            ]),
            Input::Record(&[
                ("id", Input::Int(2)),
                ("title", Input::Text("Bob")),
                ("unread", Input::Int(3)),
                ("online", Input::Bool(true)),
            ]),
        ];
        let mut session = Session::open_with_state(doc, Trust::App, &[(SlotId(0), Input::List(&rows))]).unwrap();
        let list_id = session.instances().iter().find(|i| i.kind == 16).unwrap().identity;
        session.step(&[Event::Rows(list_id, 0..2)]).unwrap();
        session
            .step(&[Event::ListOps {
                slot: SlotId(0),
                field: None,
                generation: None,
                ops: &[ListOp::Patch {
                    key: Input::Int(1),
                    fields: &[("unread", Input::Int(42))],
                    at: Some(0),
                }],
            }])
            .unwrap();
        let vals = session.values();
        let texts: Vec<String> = session
            .instances()
            .iter()
            .filter(|i| i.kind == 4)
            .map(|i| {
                let p = i.properties.slice(session.properties()).unwrap()[0].value;
                vals.text(p).unwrap()
            })
            .collect();
        assert_eq!(texts, vec!["Alice", "42", "Bob", "3"]);

        session
            .step(&[Event::ListOps {
                slot: SlotId(0),
                field: None,
                generation: None,
                ops: &[ListOp::Patch {
                    key: Input::Int(1),
                    fields: &[("title", Input::Text("Alicia"))],
                    at: Some(0),
                }],
            }])
            .unwrap();
        let vals = session.values();
        let texts2: Vec<String> = session
            .instances()
            .iter()
            .filter(|i| i.kind == 4)
            .map(|i| {
                let p = i.properties.slice(session.properties()).unwrap()[0].value;
                vals.text(p).unwrap()
            })
            .collect();
        assert_eq!(texts2, vec!["Alicia", "42", "Bob", "3"]);
    }

    #[test]
    fn patched_row_diffs_let_record_fields_beyond_63_and_reuses_nested_rows() {
        use crate::environment::Environment;
        use crate::host::{Binding, Kind as HostKind, LibraryCall, LibraryHost};
        use std::sync::{Arc, RwLock};

        #[derive(Clone)]
        struct RowData {
            f69: String,
            text: String,
            read: bool,
            chips: Vec<(String, String, i64)>,
        }

        struct Store(RwLock<RowData>);

        impl LibraryHost for Store {
            fn resolve(
                &self,
                name: &str,
                _args: &[Value],
                call: &mut LibraryCall<'_, '_>,
            ) -> Result<()> {
                if name != "app.rowData" {
                    return call.answer(Input::Null);
                }
                let data = self.0.read().unwrap().clone();
                let fnames: Vec<String> = (0..70).map(|i| format!("f{i}")).collect();
                let fvals: Vec<String> = (0..70)
                    .map(|i| if i == 69 { data.f69.clone() } else { format!("v{i}") })
                    .collect();
                let chip_fields: Vec<[(&str, Input<'_>); 3]> = data
                    .chips
                    .iter()
                    .map(|(id, emoji, count)| {
                        [
                            ("id", Input::Text(id.as_str())),
                            ("emoji", Input::Text(emoji.as_str())),
                            ("count", Input::Int(*count)),
                        ]
                    })
                    .collect();
                let chip_inputs: Vec<Input<'_>> =
                    chip_fields.iter().map(|f| Input::Record(f)).collect();
                let mut fields: Vec<(&str, Input<'_>)> = Vec::with_capacity(74);
                for i in 0..70 {
                    fields.push((fnames[i].as_str(), Input::Text(fvals[i].as_str())));
                }
                fields.push(("text", Input::Text(data.text.as_str())));
                fields.push(("read", Input::Bool(data.read)));
                fields.push(("chips", Input::List(&chip_inputs)));
                call.answer(Input::Record(&fields))
            }
        }

        let mut strings: Vec<String> = vec![
            "rows".into(),
            "k".into(),
            "r".into(),
            "app.rowData".into(),
            "text".into(),
            "read".into(),
            "chips".into(),
            "id".into(),
            "emoji".into(),
            "count".into(),
            "read-mark".into(),
        ];
        let f_start = strings.len();
        for i in 0..70 {
            strings.push(format!("f{i}"));
        }
        let make_doc = || {
            let r = |start: u32, count: u32| TableRange { start, count };
            let constants = Constants::from_strings(strings.iter().map(String::as_str).collect());
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let len = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, len));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_row_data = push_expr(vec![
                Instruction::Local(0),
                Instruction::Field(StringId(1)),
                Instruction::Local(0),
                Instruction::Field(StringId(2)),
                Instruction::Host(0, 2),
            ]);
            let e_b_alias = push_expr(vec![Instruction::Local(2)]);
            let e_b_text = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(4))]);
            let e_b_read = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(5))]);
            let e_b_chips = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(6))]);
            let e_chip_key = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(7))]);
            let e_chip_emoji = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(8))]);
            let e_chip_count = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(9))]);
            let f_exprs: Vec<ExprId> = (0..70)
                .map(|i| {
                    push_expr(vec![
                        Instruction::Local(3),
                        Instruction::Field(StringId((f_start + i) as u32)),
                    ])
                })
                .collect();

            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };

            let mut body_kids = Vec::new();
            for &fe in &f_exprs {
                body_kids.push(add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(fe) }], &[]));
            }
            body_kids.push(add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_b_text) }], &[]));
            let read_leaf = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Constant(Value::String(StringId(10))) }], &[]);
            body_kids.push(add_node(15, 0, &[Property { key: 38, value: PropertyValue::Expression(e_b_read) }], &[read_leaf]));

            let chip_emoji = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_chip_emoji) }], &[]);
            let chip_count = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_chip_count) }], &[]);
            let chip_box = add_node(1, 0, &[], &[chip_emoji, chip_count]);
            let chip_foreach = add_node(
                16,
                4,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_b_chips) },
                    Property { key: 40, value: PropertyValue::Expression(e_chip_key) },
                ],
                &[chip_box],
            );
            body_kids.push(chip_foreach);

            let bubble_stack = add_node(1, 0, &[], &body_kids);
            let alias_let = add_node(28, 3, &[Property { key: 39, value: PropertyValue::Expression(e_b_alias) }], &[bubble_stack]);
            let row_let = add_node(28, 2, &[Property { key: 39, value: PropertyValue::Expression(e_row_data) }], &[alias_let]);
            let outer_foreach = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_let],
            );
            let list = add_node(13, 0, &[], &[outer_foreach]);
            let root = add_node(12, 0, &[], &[list]);

            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: vec![StringId(3)],
                constants,
                program: Program {
                    expressions,
                    instructions,
                    ..Program::default()
                },
                tree: NodeTable {
                    nodes,
                    children,
                    properties,
                },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };

        let initial_chips: Vec<(String, String, i64)> = (0..10)
            .map(|i| (format!("c{i}"), format!("e{i}"), (i + 1) as i64))
            .collect();
        let store = Arc::new(Store(RwLock::new(RowData {
            f69: "v69".into(),
            text: "hello".into(),
            read: false,
            chips: initial_chips,
        })));
        let binding = [Binding {
            name: "app.rowData",
            kind: crate::host::Kind::Pure,
            access: Trust::App,
            min_arguments: 2,
            max_arguments: 2,
            replies: &[],
        }];
        let _ = HostKind::Pure;
        let row0 = [("k", Input::Int(1)), ("r", Input::Int(1))];
        let initial_rows = [Input::Record(&row0)];
        let open_one = || {
            let env = Environment::default().with_library_host(store.clone());
            let mut s = Session::open_with_environment(
                make_doc(),
                Trust::App,
                &[(SlotId(0), Input::List(&initial_rows))],
                &binding,
                env,
            )
            .unwrap();
            let list_id = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(list_id, 0..1)]).unwrap();
            s
        };
        let mut page = open_one();
        let mut fresh = open_one();

        let texts_of = |s: &Session<'_>| -> Vec<String> {
            let vals = s.values();
            s.instances()
                .iter()
                .filter(|i| i.kind == 4)
                .map(|i| {
                    let p = i.properties.slice(s.properties()).unwrap()[0].value;
                    vals.text(p).unwrap()
                })
                .collect()
        };

        let mut rev = 1i64;
        let mut step_both = |mutate: &dyn Fn(&mut RowData)| -> usize {
            rev += 1;
            mutate(&mut store.0.write().unwrap());
            let rec = [("k", Input::Int(1)), ("r", Input::Int(rev))];
            let ops = [ListOp::Update {
                key: Input::Int(1),
                record: Input::Record(&rec),
                at: Some(0),
            }];
            let ev = Event::ListOps {
                slot: SlotId(0),
                field: None,
                generation: None,
                ops: &ops,
            };
            let _ = crate::session::take_test_evals();
            page.step(&[ev.clone()]).unwrap();
            let evals = crate::session::take_test_evals();
            fresh.step(&[ev, Event::Refresh]).unwrap();
            assert_eq!(texts_of(&page), texts_of(&fresh));
            evals
        };

        let evals_f69 = step_both(&|d| d.f69 = "v69-next".into());
        assert!(evals_f69 <= 8, "expected <= 8 evals for field #69 change, got {evals_f69}");

        let evals_text = step_both(&|d| d.text = "world".into());
        assert!(evals_text <= 8, "expected <= 8 evals for text change, got {evals_text}");

        let evals_chip = step_both(&|d| d.chips[0].2 = 99);
        assert!(evals_chip <= 20, "expected <= 20 evals for 1 chip count change, got {evals_chip}");

        let evals_read = step_both(&|d| d.read = true);
        assert!(evals_read <= 8, "expected <= 8 evals for read toggle, got {evals_read}");

        let evals_reorder = step_both(&|d| {
            d.chips.remove(2);
            d.chips.swap(0, 4);
            d.chips.push(("c10".into(), "e10".into(), 50));
            d.chips[0].2 = 77;
        });
        assert!(evals_reorder < 60, "expected nested reorder/insert/remove to skip unchanged fields, got {evals_reorder}");
    }

    fn test_values_equal(va: Values<'_>, a: Value, vb: Values<'_>, b: Value, depth: usize) -> bool {
        if depth > 64 {
            return true;
        }
        match (a, b) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Int(x), Value::Int(y)) => x == y,
            (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
            (Value::String(x), Value::String(y)) => va.string(x).ok() == vb.string(y).ok(),
            (Value::List(x), Value::List(y)) => {
                let (Ok(xs), Ok(ys)) = (va.list(x), vb.list(y)) else {
                    return false;
                };
                xs.len() == ys.len()
                    && xs
                        .iter()
                        .zip(ys)
                        .all(|(&ax, &by)| test_values_equal(va, ax, vb, by, depth + 1))
            }
            (Value::Record(x), Value::Record(y)) => {
                let (Ok((ak, av)), Ok((bk, bv))) = (va.record(x), vb.record(y)) else {
                    return false;
                };
                ak.len() == bk.len()
                    && ak
                        .iter()
                        .zip(bk)
                        .all(|(&kx, &ky)| va.string(kx).ok() == vb.string(ky).ok())
                    && av
                        .iter()
                        .zip(bv)
                        .all(|(&vx, &vy)| test_values_equal(va, vx, vb, vy, depth + 1))
            }
            _ => false,
        }
    }

    fn assert_sessions_match(step: usize, patched: &Session<'_>, fresh: &Session<'_>) {
        let pi = patched.instances();
        let fi = fresh.instances();
        assert_eq!(pi.len(), fi.len(), "step {step}: instance count");
        let vp = patched.values();
        let vf = fresh.values();
        for (idx, (a, b)) in pi.iter().zip(fi).enumerate() {
            assert_eq!(a.node, b.node, "step {step} inst {idx}: node");
            assert_eq!(a.kind, b.kind, "step {step} inst {idx}: kind");
            assert_eq!(a.parent, b.parent, "step {step} inst {idx}: parent");
            assert_eq!(a.row_index, b.row_index, "step {step} inst {idx}: row_index");
            match (a.row_key, b.row_key) {
                (Some(ka), Some(kb)) => {
                    assert!(test_values_equal(vp, ka, vf, kb, 0), "step {step} inst {idx}: row_key");
                }
                (None, None) => {}
                _ => panic!("step {step} inst {idx}: row_key presence"),
            }
            let pa = a.properties.slice(patched.properties()).unwrap();
            let pb = b.properties.slice(fresh.properties()).unwrap();
            assert_eq!(pa.len(), pb.len(), "step {step} inst {idx}: prop count");
            for (p_idx, (x, y)) in pa.iter().zip(pb).enumerate() {
                assert_eq!(x.key, y.key, "step {step} inst {idx} prop {p_idx}: key");
                assert_eq!(x.action, y.action, "step {step} inst {idx} prop {p_idx}: action");
                assert_eq!(x.binding, y.binding, "step {step} inst {idx} prop {p_idx}: binding");
                assert!(
                    test_values_equal(vp, x.value, vf, y.value, 0),
                    "step {step} inst {idx} prop {p_idx}: value"
                );
            }
        }
    }

    #[test]
    fn patched_row_seeded_random_edits_match_full_refresh() {
        use crate::document::{Action, ActionOp};
        use crate::environment::Environment;
        use crate::host::{Binding, Kind as HostKind, LibraryCall, LibraryHost};
        use crate::model::ActionId;
        use std::collections::HashMap;
        use std::sync::{Arc, RwLock};

        #[derive(Clone)]
        struct Chip {
            id: String,
            count: i64,
            selected: bool,
            tip: Option<String>,
        }

        #[derive(Clone)]
        struct Row {
            key: i64,
            rev: i64,
            title: String,
            sub: Option<String>,
            flag: bool,
            f69: String,
            extra: Option<i64>,
            chips: Vec<Chip>,
        }

        struct Store(RwLock<HashMap<i64, Row>>);

        impl LibraryHost for Store {
            fn resolve(
                &self,
                name: &str,
                args: &[Value],
                call: &mut LibraryCall<'_, '_>,
            ) -> Result<()> {
                if name != "app.rowData" {
                    return call.answer(Input::Null);
                }
                let Some(Value::Int(key)) = args.first().copied() else {
                    return call.answer(Input::Null);
                };
                let Some(row) = self.0.read().unwrap().get(&key).cloned() else {
                    return call.answer(Input::Null);
                };
                let fnames: Vec<String> = (0..70).map(|i| format!("f{i}")).collect();
                let fvals: Vec<String> = (0..70)
                    .map(|i| if i == 69 { row.f69.clone() } else { format!("v{i}") })
                    .collect();
                let chip_fields: Vec<Vec<(&str, Input<'_>)>> = row
                    .chips
                    .iter()
                    .map(|c| {
                        let mut f = vec![
                            ("cid", Input::Text(c.id.as_str())),
                            ("cnt", Input::Int(c.count)),
                            ("sel", Input::Bool(c.selected)),
                        ];
                        if let Some(tip) = &c.tip {
                            f.push(("tip", Input::Text(tip.as_str())));
                        }
                        f
                    })
                    .collect();
                let chip_inputs: Vec<Input<'_>> =
                    chip_fields.iter().map(|f| Input::Record(f)).collect();
                let mut fields: Vec<(&str, Input<'_>)> = Vec::with_capacity(76);
                for i in 0..70 {
                    fields.push((fnames[i].as_str(), Input::Text(fvals[i].as_str())));
                }
                fields.push(("title", Input::Text(row.title.as_str())));
                fields.push((
                    "sub",
                    match &row.sub {
                        Some(s) => Input::Text(s.as_str()),
                        None => Input::Null,
                    },
                ));
                fields.push(("flag", Input::Bool(row.flag)));
                fields.push(("chips", Input::List(&chip_inputs)));
                if let Some(ex) = row.extra {
                    fields.push(("extra", Input::Int(ex)));
                }
                call.answer(Input::Record(&fields))
            }
        }

        let mut strings: Vec<String> = vec![
            "rows".into(),
            "mode".into(),
            "toggled".into(),
            "k".into(),
            "r".into(),
            "app.rowData".into(),
            "title".into(),
            "sub".into(),
            "flag".into(),
            "chips".into(),
            "cid".into(),
            "cnt".into(),
            "sel".into(),
            "tip".into(),
            "extra".into(),
            "on".into(),
        ];
        let f_start = strings.len();
        for i in 0..70 {
            strings.push(format!("f{i}"));
        }
        let make_doc = || {
            let r = |start: u32, count: u32| TableRange { start, count };
            let constants = Constants::from_strings(strings.iter().map(String::as_str).collect());
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let len = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, len));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_mode = push_expr(vec![Instruction::Slot(SlotId(1))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(3))]);
            let e_row_data = push_expr(vec![
                Instruction::Local(0),
                Instruction::Field(StringId(3)),
                Instruction::Local(0),
                Instruction::Field(StringId(4)),
                Instruction::Host(0, 2),
            ]);
            let e_alias = push_expr(vec![Instruction::Local(2)]);
            let e_title = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(6))]);
            let e_sub = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(7))]);
            let e_flag = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(8))]);
            let e_chips = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(9))]);
            let e_extra = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(14))]);
            let e_f69 = push_expr(vec![
                Instruction::Local(3),
                Instruction::Field(StringId((f_start + 69) as u32)),
            ]);
            let e_chip_key = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(10))]);
            let e_chip_cnt = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(11))]);
            let e_chip_sel = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(12))]);
            let e_chip_tip = push_expr(vec![Instruction::Local(4), Instruction::Field(StringId(13))]);
            let e_ord = push_expr(vec![Instruction::Local(5)]);

            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };

            let n_title = add_node(
                4,
                0,
                &[
                    Property { key: 0, value: PropertyValue::Expression(e_title) },
                    Property { key: 276, value: PropertyValue::Expression(e_flag) },
                    Property { key: 277, value: PropertyValue::Action(ActionId(0)) },
                ],
                &[],
            );
            let n_sub = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_sub) }], &[]);
            let n_extra = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_extra) }], &[]);
            let n_f69 = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_f69) }], &[]);
            let n_mode = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_mode) }], &[]);
            let on_leaf = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Constant(Value::String(StringId(15))) }], &[]);
            let n_if = add_node(15, 0, &[Property { key: 38, value: PropertyValue::Expression(e_flag) }], &[on_leaf]);

            let c_cnt = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_chip_cnt) }], &[]);
            let c_tip = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_chip_tip) }], &[]);
            let c_ord = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_ord) }], &[]);
            let c_sel_leaf = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Constant(Value::String(StringId(15))) }], &[]);
            let c_if = add_node(15, 0, &[Property { key: 38, value: PropertyValue::Expression(e_chip_sel) }], &[c_sel_leaf]);
            let chip_box = add_node(1, 0, &[], &[c_cnt, c_tip, c_ord, c_if]);
            let chip_foreach = add_node(
                16,
                4,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_chips) },
                    Property { key: 40, value: PropertyValue::Expression(e_chip_key) },
                ],
                &[chip_box],
            );

            let row_stack = add_node(1, 0, &[], &[n_title, n_sub, n_extra, n_f69, n_mode, n_if, chip_foreach]);
            let alias_let = add_node(28, 3, &[Property { key: 39, value: PropertyValue::Expression(e_alias) }], &[row_stack]);
            let row_let = add_node(28, 2, &[Property { key: 39, value: PropertyValue::Expression(e_row_data) }], &[alias_let]);
            let outer_foreach = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_let],
            );
            let list = add_node(13, 0, &[], &[outer_foreach]);
            let root = add_node(12, 0, &[], &[list]);

            Document {
                title: StringId(0),
                slots: vec![
                    StateSlot { name: StringId(0), initial: Value::Null },
                    StateSlot { name: StringId(1), initial: Value::Int(0) },
                    StateSlot { name: StringId(2), initial: Value::Bool(false) },
                ],
                functions: vec![StringId(5)],
                constants,
                program: Program {
                    expressions,
                    instructions,
                    actions: vec![Action { ops: r(0, 1), exclusive: false }],
                    operations: vec![ActionOp::Toggle(SlotId(2))],
                    ..Program::default()
                },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };

        let mut rng = 0x5EED_CAFEu64;
        let mut next_u = || -> usize {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (rng >> 33) as usize
        };
        let mut next_key = 1i64;
        let make_row = |k: i64| Row {
            key: k,
            rev: 1,
            title: format!("row-{k}"),
            sub: if k % 2 == 0 { Some(format!("sub-{k}")) } else { None },
            flag: k % 2 == 0,
            f69: format!("v69-{k}"),
            extra: None,
            chips: (0..3)
                .map(|j| Chip {
                    id: format!("c{j}"),
                    count: j + 1,
                    selected: j == 0,
                    tip: None,
                })
                .collect(),
        };
        let mut order: Vec<Row> = (0..8)
            .map(|_| {
                let k = next_key;
                next_key += 1;
                make_row(k)
            })
            .collect();
        let mut map = HashMap::new();
        for r in &order {
            map.insert(r.key, r.clone());
        }
        let store = Arc::new(Store(RwLock::new(map)));
        let binding = [Binding {
            name: "app.rowData",
            kind: HostKind::Pure,
            access: Trust::App,
            min_arguments: 2,
            max_arguments: 2,
            replies: &[],
        }];
        let make_env = |dark: bool| {
            let c = if dark { [0.1, 0.1, 0.1, 1.0] } else { [0.9, 0.9, 0.9, 1.0] };
            Environment::default()
                .with_library_host(store.clone())
                .with_palette([("bg", c)])
                .unwrap()
        };
        let init_fields: Vec<[(&str, Input<'_>); 2]> = order
            .iter()
            .map(|r| [("k", Input::Int(r.key)), ("r", Input::Int(r.rev))])
            .collect();
        let init_inputs: Vec<Input<'_>> = init_fields.iter().map(|f| Input::Record(f)).collect();

        let mut patched = Session::open_with_environment(
            make_doc(),
            Trust::App,
            &[(SlotId(0), Input::List(&init_inputs))],
            &binding,
            make_env(false),
        )
        .unwrap();
        let mut fresh = Session::open_with_environment(
            make_doc(),
            Trust::App,
            &[(SlotId(0), Input::List(&init_inputs))],
            &binding,
            make_env(false),
        )
        .unwrap();
        let lp = patched.instances().iter().find(|i| i.kind == 16).unwrap().identity;
        let lf = fresh.instances().iter().find(|i| i.kind == 16).unwrap().identity;
        patched.step(&[Event::Rows(lp, 1..6)]).unwrap();
        fresh.step(&[Event::Rows(lf, 1..6), Event::Refresh]).unwrap();
        assert_sessions_match(0, &patched, &fresh);

        let mut dark = false;
        let mut mode_val = 0i64;
        for step in 1..=300usize {
            let kind = next_u() % 14;
            if kind == 12 {
                dark = !dark;
                patched.refresh_environment(make_env(dark)).unwrap();
                fresh.refresh_environment(make_env(dark)).unwrap();
                assert_sessions_match(step, &patched, &fresh);
                continue;
            }
            if kind == 13 {
                let len = order.len() as u32;
                let a = (next_u() % len.max(1) as usize) as u32;
                let b = (a + 2 + (next_u() % 5) as u32).min(len);
                patched.step(&[Event::Rows(lp, a..b)]).unwrap();
                fresh.step(&[Event::Rows(lf, a..b), Event::Refresh]).unwrap();
                assert_sessions_match(step, &patched, &fresh);
                continue;
            }
            let op_count = if kind == 10 { 2 } else { 1 };
            let mut rec_buf: Vec<[(&str, Input<'_>); 2]> = Vec::new();
            let mut patch_buf: Vec<[(&str, Input<'_>); 1]> = Vec::new();
            enum Plan {
                Update(i64, usize, usize),
                Patch(i64, usize, usize),
                Insert(i64, usize),
                Remove(i64, usize),
                Move(i64, usize, i64),
            }
            let mut plans = Vec::new();
            for _ in 0..op_count {
                let opk = if op_count == 2 { next_u() % 9 } else { kind };
                match opk {
                    0..=4 => {
                        let idx = next_u() % order.len();
                        let row = &mut order[idx];
                        row.rev += 1;
                        let changes = 1 + next_u() % 3;
                        for _ in 0..changes {
                            match next_u() % 8 {
                                0 => row.title = format!("t-{}-{step}", row.key),
                                1 => row.sub = if row.sub.is_some() { None } else { Some(format!("s-{step}")) },
                                2 => row.flag = !row.flag,
                                3 => row.f69 = format!("f69-{step}"),
                                4 => row.extra = if row.extra.is_some() { None } else { Some(step as i64) },
                                5 => {
                                    if !row.chips.is_empty() {
                                        let ci = next_u() % row.chips.len();
                                        row.chips[ci].count += 1;
                                        row.chips[ci].selected = !row.chips[ci].selected;
                                        row.chips[ci].tip = if row.chips[ci].tip.is_some() {
                                            None
                                        } else {
                                            Some(format!("tip-{step}"))
                                        };
                                    }
                                }
                                6 => {
                                    if row.chips.len() < 6 && next_u() % 2 == 0 {
                                        let at = next_u() % (row.chips.len() + 1);
                                        row.chips.insert(
                                            at,
                                            Chip {
                                                id: format!("c{step}"),
                                                count: 1,
                                                selected: false,
                                                tip: None,
                                            },
                                        );
                                    } else if row.chips.len() > 1 {
                                        let at = next_u() % row.chips.len();
                                        row.chips.remove(at);
                                    }
                                }
                                _ => {
                                    if row.chips.len() >= 2 {
                                        let a = next_u() % row.chips.len();
                                        let b = next_u() % row.chips.len();
                                        row.chips.swap(a, b);
                                    }
                                }
                            }
                        }
                        store.0.write().unwrap().insert(row.key, row.clone());
                        if opk == 4 {
                            let pi = patch_buf.len();
                            patch_buf.push([("r", Input::Int(row.rev))]);
                            plans.push(Plan::Patch(row.key, pi, idx));
                        } else {
                            let ri = rec_buf.len();
                            rec_buf.push([("k", Input::Int(row.key)), ("r", Input::Int(row.rev))]);
                            plans.push(Plan::Update(row.key, ri, idx));
                        }
                    }
                    5 => {
                        if order.len() < 12 {
                            let k = next_key;
                            next_key += 1;
                            let row = make_row(k);
                            let at = next_u() % (order.len() + 1);
                            store.0.write().unwrap().insert(row.key, row.clone());
                            let ri = rec_buf.len();
                            rec_buf.push([("k", Input::Int(row.key)), ("r", Input::Int(row.rev))]);
                            order.insert(at, row);
                            plans.push(Plan::Insert(at as i64, ri));
                        }
                    }
                    6 => {
                        if order.len() > 4 {
                            let at = next_u() % order.len();
                            let k = order.remove(at).key;
                            plans.push(Plan::Remove(k, at));
                        }
                    }
                    7 => {
                        if order.len() >= 2 {
                            let from = next_u() % order.len();
                            let to = next_u() % order.len();
                            if from != to {
                                let item = order.remove(from);
                                let k = item.key;
                                order.insert(to, item);
                                plans.push(Plan::Move(k, from, to as i64));
                            }
                        }
                    }
                    _ => {
                        let idx = next_u() % order.len();
                        let row = &mut order[idx];
                        row.rev += 1;
                        row.flag = !row.flag;
                        store.0.write().unwrap().insert(row.key, row.clone());
                        let pi = patch_buf.len();
                        patch_buf.push([("r", Input::Int(row.rev))]);
                        plans.push(Plan::Patch(row.key, pi, idx));
                    }
                }
            }
            let ops: Vec<ListOp<'_>> = plans
                .iter()
                .map(|p| match *p {
                    Plan::Update(k, ri, at) => ListOp::Update {
                        key: Input::Int(k),
                        record: Input::Record(&rec_buf[ri]),
                        at: Some(at),
                    },
                    Plan::Patch(k, pi, at) => ListOp::Patch {
                        key: Input::Int(k),
                        fields: &patch_buf[pi],
                        at: Some(at),
                    },
                    Plan::Insert(at, ri) => ListOp::Insert {
                        at,
                        record: Input::Record(&rec_buf[ri]),
                    },
                    Plan::Remove(k, at) => ListOp::Remove {
                        key: Input::Int(k),
                        at: Some(at),
                    },
                    Plan::Move(k, from, to) => ListOp::Move {
                        key: Input::Int(k),
                        to,
                        from: Some(from),
                    },
                })
                .collect();
            let mut events: Vec<Event<'_>> = Vec::new();
            if kind == 11 {
                mode_val += 1;
                events.push(Event::Set(SlotId(1), Input::Int(mode_val)));
            }
            if !ops.is_empty() {
                events.push(Event::ListOps {
                    slot: SlotId(0),
                    field: None,
                    generation: None,
                    ops: &ops,
                });
            }
            if events.is_empty() {
                continue;
            }
            let has_move = ops.iter().any(|op| matches!(op, ListOp::Move { .. }));
            patched.step(&events).unwrap();
            events.push(Event::Refresh);
            fresh.step(&events).unwrap();
            if has_move && patched.instances().len() != fresh.instances().len() {
                let list_idx_p = patched.instances().iter().position(|i| i.identity == lp).unwrap() as u32;
                let (_, p_range) = patched.lazy_rows(lp).unwrap();
                let p_ret: Vec<u32> = patched
                    .instances()
                    .iter()
                    .filter(|i| i.kind == 19 && i.parent == Some(list_idx_p))
                    .filter_map(|i| i.row_index)
                    .filter(|r| !p_range.contains(r))
                    .collect();
                fresh.step(&[Event::RowsWith(lf, p_range, &p_ret), Event::Refresh]).unwrap();
            }
            assert_sessions_match(step, &patched, &fresh);
        }
    }

    #[test]
    fn patched_row_error_mid_nested_list_keeps_previous_state_intact() {
        use crate::environment::Environment;
        use crate::host::{Binding, Kind as HostKind, LibraryCall, LibraryHost};
        use std::sync::{Arc, RwLock};

        #[derive(Clone)]
        struct RowData {
            title: String,
            chips: Vec<(String, i64)>,
        }

        struct Store {
            row: RwLock<RowData>,
            fail_on: RwLock<Option<i64>>,
        }

        impl LibraryHost for Store {
            fn resolve(
                &self,
                name: &str,
                args: &[Value],
                call: &mut LibraryCall<'_, '_>,
            ) -> Result<()> {
                if name == "app.rowData" {
                    let data = self.row.read().unwrap().clone();
                    let chip_fields: Vec<[(&str, Input<'_>); 2]> = data
                        .chips
                        .iter()
                        .map(|(id, cnt)| [("cid", Input::Text(id.as_str())), ("cnt", Input::Int(*cnt))])
                        .collect();
                    let chip_inputs: Vec<Input<'_>> =
                        chip_fields.iter().map(|f| Input::Record(f)).collect();
                    let rec = [
                        ("title", Input::Text(data.title.as_str())),
                        ("chips", Input::List(&chip_inputs)),
                    ];
                    return call.answer(Input::Record(&rec));
                }
                if name == "app.checkChip" {
                    if let Some(Value::Int(v)) = args.first().copied() {
                        if *self.fail_on.read().unwrap() == Some(v) {
                            return Err(Error::Unsupported("chip error"));
                        }
                        return call.answer(Input::Int(v * 10));
                    }
                }
                call.answer(Input::Null)
            }
        }

        let make_doc = || {
            let r = |start: u32, count: u32| TableRange { start, count };
            let constants = Constants::from_strings(vec![
                "rows",
                "k",
                "r",
                "app.rowData",
                "app.checkChip",
                "title",
                "chips",
                "cid",
                "cnt",
            ]);
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let len = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, len));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_row_data = push_expr(vec![
                Instruction::Local(0),
                Instruction::Field(StringId(1)),
                Instruction::Local(0),
                Instruction::Field(StringId(2)),
                Instruction::Host(0, 2),
            ]);
            let e_title = push_expr(vec![Instruction::Local(2), Instruction::Field(StringId(5))]);
            let e_chips = push_expr(vec![Instruction::Local(2), Instruction::Field(StringId(6))]);
            let e_cid = push_expr(vec![Instruction::Local(3), Instruction::Field(StringId(7))]);
            let e_cnt = push_expr(vec![
                Instruction::Local(3),
                Instruction::Field(StringId(8)),
                Instruction::Host(1, 1),
            ]);

            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };

            let n_title = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_title) }], &[]);
            let c_cnt = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_cnt) }], &[]);
            let chip_box = add_node(1, 0, &[], &[c_cnt]);
            let chip_foreach = add_node(
                16,
                3,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_chips) },
                    Property { key: 40, value: PropertyValue::Expression(e_cid) },
                ],
                &[chip_box],
            );
            let stack = add_node(1, 0, &[], &[n_title, chip_foreach]);
            let row_let = add_node(28, 2, &[Property { key: 39, value: PropertyValue::Expression(e_row_data) }], &[stack]);
            let outer_foreach = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_let],
            );
            let list = add_node(13, 0, &[], &[outer_foreach]);
            let root = add_node(12, 0, &[], &[list]);

            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: vec![StringId(3), StringId(4)],
                constants,
                program: Program { expressions, instructions, ..Program::default() },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };

        let store = Arc::new(Store {
            row: RwLock::new(RowData {
                title: "before".into(),
                chips: vec![("c0".into(), 1), ("c1".into(), 2), ("c2".into(), 3)],
            }),
            fail_on: RwLock::new(None),
        });
        let bindings = [
            Binding {
                name: "app.rowData",
                kind: HostKind::Pure,
                access: Trust::App,
                min_arguments: 2,
                max_arguments: 2,
                replies: &[],
            },
            Binding {
                name: "app.checkChip",
                kind: HostKind::Pure,
                access: Trust::App,
                min_arguments: 1,
                max_arguments: 1,
                replies: &[],
            },
        ];
        let init_rec = [("k", Input::Int(1)), ("r", Input::Int(1))];
        let init_rows = [Input::Record(&init_rec)];

        let open_with_limit = |limit: usize| {
            let env = Environment::default()
                .with_library_host(store.clone())
                .with_element_limit(limit)
                .unwrap();
            let mut s = Session::open_with_environment(
                make_doc(),
                Trust::App,
                &[(SlotId(0), Input::List(&init_rows))],
                &bindings,
                env,
            )
            .unwrap();
            let lid = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(lid, 0..1)]).unwrap();
            s
        };

        let mut page = open_with_limit(24);
        let baseline = open_with_limit(24);
        assert_sessions_match(0, &page, &baseline);

        store.row.write().unwrap().chips = (0..12).map(|i| (format!("c{i}"), i + 1)).collect();
        let rec_limit = [("k", Input::Int(1)), ("r", Input::Int(2))];
        let ops_limit = [ListOp::Update {
            key: Input::Int(1),
            record: Input::Record(&rec_limit),
            at: Some(0),
        }];
        let err = page
            .step(&[Event::ListOps {
                slot: SlotId(0),
                field: None,
                generation: None,
                ops: &ops_limit,
            }])
            .unwrap_err();
        assert!(matches!(err, Error::Limit("element count")), "expected element count limit, got {err:?}");
        assert_sessions_match(1, &page, &baseline);

        {
            let mut data = store.row.write().unwrap();
            data.title = "mid-fail".into();
            data.chips = vec![("c0".into(), 1), ("c1".into(), 99), ("c2".into(), 3)];
        }
        *store.fail_on.write().unwrap() = Some(99);
        let rec_expr = [("k", Input::Int(1)), ("r", Input::Int(3))];
        let ops_expr = [ListOp::Update {
            key: Input::Int(1),
            record: Input::Record(&rec_expr),
            at: Some(0),
        }];
        let err = page
            .step(&[Event::ListOps {
                slot: SlotId(0),
                field: None,
                generation: None,
                ops: &ops_expr,
            }])
            .unwrap_err();
        assert!(matches!(err, Error::Unsupported("chip error")), "expected chip error, got {err:?}");
        assert_sessions_match(2, &page, &baseline);

        *store.fail_on.write().unwrap() = None;
        {
            let mut data = store.row.write().unwrap();
            data.title = "recovered".into();
            data.chips = vec![("c0".into(), 1), ("c1".into(), 5), ("c2".into(), 3)];
        }
        let rec_ok = [("k", Input::Int(1)), ("r", Input::Int(4))];
        let ops_ok = [ListOp::Update {
            key: Input::Int(1),
            record: Input::Record(&rec_ok),
            at: Some(0),
        }];
        let ev_ok = Event::ListOps {
            slot: SlotId(0),
            field: None,
            generation: None,
            ops: &ops_ok,
        };
        let mut fresh = open_with_limit(24);
        page.step(&[ev_ok.clone()]).unwrap();
        fresh.step(&[ev_ok, Event::Refresh]).unwrap();
        assert_sessions_match(3, &page, &fresh);
    }

    #[test]
    fn row_field_reads_and_patched_row_memory_stable_for_461_fields() {
        let mut strings: Vec<String> = vec!["rows".into(), "id".into()];
        let f_start = strings.len();
        for i in 0..461 {
            strings.push(format!("field_{i}"));
        }
        let r = |start: u32, count: u32| TableRange { start, count };
        let constants = Constants::from_strings(strings.iter().map(String::as_str).collect());
        let mut instructions = Vec::new();
        let mut expressions = Vec::new();
        let mut push_expr = |code: Vec<Instruction>| -> ExprId {
            let start = instructions.len() as u32;
            let len = code.len() as u32;
            instructions.extend(code);
            let id = ExprId(expressions.len() as u32);
            expressions.push(r(start, len));
            id
        };
        let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
        let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
        let f_exprs: Vec<ExprId> = (0..461)
            .map(|i| {
                push_expr(vec![
                    Instruction::Local(0),
                    Instruction::Field(StringId((f_start + i) as u32)),
                ])
            })
            .collect();
        let mut properties = Vec::new();
        let mut children = Vec::new();
        let mut nodes = Vec::new();
        let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
            let p_start = properties.len() as u32;
            properties.extend_from_slice(props);
            let c_start = children.len() as u32;
            children.extend_from_slice(kids);
            let id = NodeId(nodes.len() as u32);
            nodes.push(Node {
                kind,
                locals,
                properties: r(p_start, props.len() as u32),
                children: r(c_start, kids.len() as u32),
            });
            id
        };
        let leaves: Vec<NodeId> = f_exprs
            .iter()
            .map(|&e| add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e) }], &[]))
            .collect();
        let stack = add_node(1, 0, &[], &leaves);
        let foreach = add_node(
            16,
            0,
            &[
                Property { key: 39, value: PropertyValue::Expression(e_rows) },
                Property { key: 40, value: PropertyValue::Expression(e_key) },
            ],
            &[stack],
        );
        let list = add_node(13, 0, &[], &[foreach]);
        let root = add_node(12, 0, &[], &[list]);
        let doc = Document {
            title: StringId(0),
            slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
            functions: Vec::new(),
            constants,
            program: Program { expressions, instructions, ..Program::default() },
            tree: NodeTable { nodes, children, properties },
            root,
            handlers: Vec::new(),
            sources: Vec::new(),
            meta: None,
        };
        let before_mem = doc.row_reads().memory_bytes();
        let fnames: Vec<String> = (0..461).map(|i| format!("field_{i}")).collect();
        let mut init_fields: Vec<(&str, Input<'_>)> = Vec::with_capacity(462);
        init_fields.push(("id", Input::Int(1)));
        for name in &fnames {
            init_fields.push((name.as_str(), Input::Int(0)));
        }
        let init_rows = [Input::Record(&init_fields)];
        let mut session = Session::open_with_state(doc, Trust::App, &[(SlotId(0), Input::List(&init_rows))]).unwrap();
        let lid = session.instances().iter().find(|i| i.kind == 16).unwrap().identity;
        session.step(&[Event::Rows(lid, 0..1)]).unwrap();
        for step in 1..=10_000i64 {
            let f_idx = (step as usize) % 461;
            let patch = [(fnames[f_idx].as_str(), Input::Int(step))];
            let ops = [ListOp::Patch {
                key: Input::Int(1),
                fields: &patch,
                at: Some(0),
            }];
            session
                .step(&[Event::ListOps {
                    slot: SlotId(0),
                    field: None,
                    generation: None,
                    ops: &ops,
                }])
                .unwrap();
        }
        let after_mem = session.document.row_reads().memory_bytes();
        assert_eq!(before_mem, after_mem);
        assert!(size_of::<PatchedRow>() <= 256);
    }

    fn all_text_values(s: &Session<'_>) -> Vec<String> {
        let vals = s.values();
        s.instances()
            .iter()
            .filter(|i| i.kind == 4)
            .map(|i| {
                let p = i.properties.slice(s.properties()).unwrap()[0].value;
                vals.text(p).unwrap()
            })
            .collect()
    }

    fn emitted_values(s: &Session<'_>) -> Vec<String> {
        use crate::host::Effect;
        let vals = s.values();
        s.effects()
            .iter()
            .filter_map(|e| match e {
                Effect::Emit { args, .. } => Some(
                    args.iter()
                        .map(|&v| vals.text(v).unwrap())
                        .collect::<Vec<_>>()
                        .join(","),
                ),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn patched_row_rebuilds_when_locals_exceed_64_for_action() {
        use crate::document::{Action, ActionOp};
        use crate::model::ActionId;

        let r = |start: u32, count: u32| TableRange { start, count };
        let make_doc = || {
            let constants = Constants::from_strings(vec!["rows", "id", "secret", "tap", "static", "btn"]).into_owned();
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let count = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, count));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_secret = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(2))]);
            let e_read_64 = push_expr(vec![Instruction::Local(64)]);
            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };
            let t_static = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Constant(Value::String(StringId(4))) }], &[]);
            let btn = add_node(
                10,
                0,
                &[
                    Property { key: 0, value: PropertyValue::Constant(Value::String(StringId(5))) },
                    Property { key: 35, value: PropertyValue::Action(ActionId(0)) },
                ],
                &[],
            );
            let box_node = add_node(1, 0, &[], &[t_static, btn]);
            let mut let_props = Vec::new();
            for _ in 2..64 {
                let_props.push(Property { key: 39, value: PropertyValue::Constant(Value::Int(0)) });
            }
            let_props.push(Property { key: 39, value: PropertyValue::Expression(e_secret) });
            let let_node = add_node(28, 2, &let_props, &[box_node]);
            let fe = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[let_node],
            );
            let list = add_node(13, 0, &[], &[fe]);
            let root = add_node(12, 0, &[], &[list]);
            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: Vec::new(),
                constants,
                program: Program {
                    expressions,
                    instructions,
                    actions: vec![Action { ops: r(0, 1), exclusive: false }],
                    operations: vec![ActionOp::Emit(StringId(3), r(0, 1))],
                    arguments: vec![e_read_64],
                    ..Program::default()
                },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };
        let row0 = [("id", Input::Int(1)), ("secret", Input::Text("OLD_SECRET"))];
        let open_one = || {
            let mut s = Session::open_with_state(make_doc(), Trust::App, &[(SlotId(0), Input::List(&[Input::Record(&row0)]))]).unwrap();
            let lid = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(lid, 0..1)]).unwrap();
            s
        };
        let mut page = open_one();
        let mut fresh = open_one();
        let row1 = [("id", Input::Int(1)), ("secret", Input::Text("NEW_SECRET"))];
        let ops = [ListOp::Update { key: Input::Int(1), record: Input::Record(&row1), at: Some(0) }];
        let ev = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
        page.step(&[ev.clone()]).unwrap();
        fresh.step(&[ev, Event::Refresh]).unwrap();
        let p_btn = page.instances().iter().position(|i| i.kind == 10).unwrap() as u32;
        let f_btn = fresh.instances().iter().position(|i| i.kind == 10).unwrap() as u32;
        page.step(&[Event::Activate { instance: p_btn, property: 35 }]).unwrap();
        fresh.step(&[Event::Activate { instance: f_btn, property: 35 }]).unwrap();
        assert_eq!(emitted_values(&page), emitted_values(&fresh));
        assert_eq!(emitted_values(&page), vec!["NEW_SECRET"]);
    }

    #[test]
    fn patched_row_tracks_duplicate_constant_string_ids() {
        let r = |start: u32, count: u32| TableRange { start, count };
        let make_doc = || {
            let constants = Constants::from_strings(vec!["rows", "id", "title", "title"]).into_owned();
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let count = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, count));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_t1 = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(2))]);
            let e_t2 = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(3))]);
            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };
            let t1 = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_t1) }], &[]);
            let t2 = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_t2) }], &[]);
            let row_box = add_node(1, 0, &[], &[t1, t2]);
            let fe = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_box],
            );
            let list = add_node(13, 0, &[], &[fe]);
            let root = add_node(12, 0, &[], &[list]);
            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: Vec::new(),
                constants,
                program: Program { expressions, instructions, ..Program::default() },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };
        let row0 = [("id", Input::Int(1)), ("title", Input::Text("old"))];
        let open_one = || {
            let mut s = Session::open_with_state(make_doc(), Trust::App, &[(SlotId(0), Input::List(&[Input::Record(&row0)]))]).unwrap();
            let lid = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(lid, 0..1)]).unwrap();
            s
        };
        let mut page = open_one();
        let mut fresh = open_one();
        let row1 = [("id", Input::Int(1)), ("title", Input::Text("new"))];
        let ops = [ListOp::Update { key: Input::Int(1), record: Input::Record(&row1), at: Some(0) }];
        let ev = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
        page.step(&[ev.clone()]).unwrap();
        fresh.step(&[ev, Event::Refresh]).unwrap();
        assert_eq!(all_text_values(&page), all_text_values(&fresh));
        assert_eq!(all_text_values(&page), vec!["new", "new"]);
    }

    #[test]
    fn patched_row_handles_non_nfc_field_name_with_canonical_forms() {
        use crate::environment::Environment;

        let r = |start: u32, count: u32| TableRange { start, count };
        let make_doc = || {
            let constants = Constants::from_strings(vec!["rows", "id", "e\u{0301}"]).into_owned();
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let count = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, count));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_val = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(2))]);
            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };
            let t = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_val) }], &[]);
            let row_box = add_node(1, 0, &[], &[t]);
            let fe = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_box],
            );
            let list = add_node(13, 0, &[], &[fe]);
            let root = add_node(12, 0, &[], &[list]);
            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: Vec::new(),
                constants,
                program: Program { expressions, instructions, ..Program::default() },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };
        let row0 = [("id", Input::Int(1)), ("é", Input::Text("old"))];
        let open_one = || {
            let env = Environment::default().with_canonical_forms(&[("e\u{0301}", "é")]).unwrap();
            let mut s = Session::open_with_environment(
                make_doc(),
                Trust::App,
                &[(SlotId(0), Input::List(&[Input::Record(&row0)]))],
                &[],
                env,
            )
            .unwrap();
            let lid = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(lid, 0..1)]).unwrap();
            s
        };
        let mut page = open_one();
        let mut fresh = open_one();
        assert_eq!(all_text_values(&page), vec!["old"]);
        let row1 = [("id", Input::Int(1)), ("é", Input::Text("new"))];
        let ops = [ListOp::Update { key: Input::Int(1), record: Input::Record(&row1), at: Some(0) }];
        let ev = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
        page.step(&[ev.clone()]).unwrap();
        fresh.step(&[ev, Event::Refresh]).unwrap();
        assert_eq!(all_text_values(&page), all_text_values(&fresh));
        assert_eq!(all_text_values(&page), vec!["new"]);
    }

    #[test]
    fn patched_row_handles_mutual_recursion_callee_effects() {
        use crate::environment::Environment;
        use crate::host::{Binding, Kind as HostKind, LibraryCall, LibraryHost};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicI64, Ordering};

        struct Counter(AtomicI64);
        impl LibraryHost for Counter {
            fn resolve(&self, _name: &str, _args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
                call.answer(Input::Int(self.0.load(Ordering::Relaxed)))
            }
        }
        let counter = Arc::new(Counter(AtomicI64::new(10)));
        let r = |start: u32, count: u32| TableRange { start, count };
        let make_doc = || {
            let constants = Constants::from_strings(vec!["rows", "id", "rev", "app.val"]).into_owned();
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let count = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, count));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_a = ExprId(e_key.0 + 1);
            let e_b = ExprId(e_a.0 + 1);
            push_expr(vec![
                Instruction::Local(0),
                Instruction::Push(Value::Int(0)),
                Instruction::Binary(8),
                Instruction::JumpIfFalse(6),
                Instruction::Host(0, 0),
                Instruction::Jump(10),
                Instruction::Local(0),
                Instruction::Push(Value::Int(1)),
                Instruction::Binary(1),
                Instruction::Apply(e_b, 1),
            ]);
            push_expr(vec![Instruction::Local(0), Instruction::Apply(e_a, 1)]);
            let e_call_a = push_expr(vec![Instruction::Push(Value::Int(1)), Instruction::Apply(e_a, 1)]);
            let e_call_b = push_expr(vec![Instruction::Push(Value::Int(1)), Instruction::Apply(e_b, 1)]);
            let e_rev = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(2))]);
            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };
            let t_a = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_call_a) }], &[]);
            let t_b = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_call_b) }], &[]);
            let t_rev = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_rev) }], &[]);
            let row_box = add_node(1, 0, &[], &[t_a, t_b, t_rev]);
            let fe = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_box],
            );
            let list = add_node(13, 0, &[], &[fe]);
            let root = add_node(12, 0, &[], &[list]);
            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: vec![StringId(3)],
                constants,
                program: Program { expressions, instructions, ..Program::default() },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };
        let binding = [Binding {
            name: "app.val",
            kind: HostKind::Pure,
            access: Trust::App,
            min_arguments: 0,
            max_arguments: 0,
            replies: &[],
        }];
        let row0 = [("id", Input::Int(1)), ("rev", Input::Int(1))];
        let open_one = || {
            let env = Environment::default().with_library_host(counter.clone());
            let mut s = Session::open_with_environment(
                make_doc(),
                Trust::App,
                &[(SlotId(0), Input::List(&[Input::Record(&row0)]))],
                &binding,
                env,
            )
            .unwrap();
            let lid = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(lid, 0..1)]).unwrap();
            s
        };
        let mut page = open_one();
        let mut fresh = open_one();
        assert_eq!(all_text_values(&page), vec!["10", "10", "1"]);
        counter.0.store(99, Ordering::Relaxed);
        let row1 = [("id", Input::Int(1)), ("rev", Input::Int(2))];
        let ops = [ListOp::Update { key: Input::Int(1), record: Input::Record(&row1), at: Some(0) }];
        let ev = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
        page.step(&[ev.clone()]).unwrap();
        fresh.step(&[ev, Event::Refresh]).unwrap();
        assert_eq!(all_text_values(&page), all_text_values(&fresh));
        assert_eq!(all_text_values(&page), vec!["99", "99", "2"]);
    }

    #[test]
    fn patched_row_treats_host_overridden_motion_as_impure() {
        use crate::environment::Environment;
        use crate::host::{Binding, Kind as HostKind, LibraryCall, LibraryHost};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicI64, Ordering};

        struct ImpureMotion(AtomicI64);
        impl LibraryHost for ImpureMotion {
            fn resolve(&self, _name: &str, _args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
                call.answer(Input::Int(self.0.load(Ordering::Relaxed)))
            }
        }
        let host = Arc::new(ImpureMotion(AtomicI64::new(1)));
        let r = |start: u32, count: u32| TableRange { start, count };
        let make_doc = || {
            let constants = Constants::from_strings(vec!["rows", "id", "rev", "linear", "motion.ease"]).into_owned();
            let mut instructions = Vec::new();
            let mut expressions = Vec::new();
            let mut push_expr = |code: Vec<Instruction>| -> ExprId {
                let start = instructions.len() as u32;
                let count = code.len() as u32;
                instructions.extend(code);
                let id = ExprId(expressions.len() as u32);
                expressions.push(r(start, count));
                id
            };
            let e_rows = push_expr(vec![Instruction::Slot(SlotId(0))]);
            let e_key = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(1))]);
            let e_rev = push_expr(vec![Instruction::Local(0), Instruction::Field(StringId(2))]);
            let e_ease = push_expr(vec![
                Instruction::Push(Value::Double(0.5)),
                Instruction::Push(Value::String(StringId(3))),
                Instruction::Host(0, 2),
            ]);
            let mut properties = Vec::new();
            let mut children = Vec::new();
            let mut nodes = Vec::new();
            let mut add_node = |kind: u8, locals: u8, props: &[Property], kids: &[NodeId]| -> NodeId {
                let p_start = properties.len() as u32;
                properties.extend_from_slice(props);
                let c_start = children.len() as u32;
                children.extend_from_slice(kids);
                let id = NodeId(nodes.len() as u32);
                nodes.push(Node {
                    kind,
                    locals,
                    properties: r(p_start, props.len() as u32),
                    children: r(c_start, kids.len() as u32),
                });
                id
            };
            let t_ease = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_ease) }], &[]);
            let t_rev = add_node(4, 0, &[Property { key: 0, value: PropertyValue::Expression(e_rev) }], &[]);
            let row_box = add_node(1, 0, &[], &[t_ease, t_rev]);
            let fe = add_node(
                16,
                0,
                &[
                    Property { key: 39, value: PropertyValue::Expression(e_rows) },
                    Property { key: 40, value: PropertyValue::Expression(e_key) },
                ],
                &[row_box],
            );
            let list = add_node(13, 0, &[], &[fe]);
            let root = add_node(12, 0, &[], &[list]);
            Document {
                title: StringId(0),
                slots: vec![StateSlot { name: StringId(0), initial: Value::Null }],
                functions: vec![StringId(4)],
                constants,
                program: Program { expressions, instructions, ..Program::default() },
                tree: NodeTable { nodes, children, properties },
                root,
                handlers: Vec::new(),
                sources: Vec::new(),
                meta: None,
            }
        };
        let binding = [Binding {
            name: "motion.ease",
            kind: HostKind::Pure,
            access: Trust::App,
            min_arguments: 2,
            max_arguments: 2,
            replies: &[],
        }];
        let row0 = [("id", Input::Int(1)), ("rev", Input::Int(1))];
        let open_one = || {
            let env = Environment::default().with_library_host(host.clone());
            let mut s = Session::open_with_environment(
                make_doc(),
                Trust::App,
                &[(SlotId(0), Input::List(&[Input::Record(&row0)]))],
                &binding,
                env,
            )
            .unwrap();
            let lid = s.instances().iter().find(|i| i.kind == 16).unwrap().identity;
            s.step(&[Event::Rows(lid, 0..1)]).unwrap();
            s
        };
        let mut page = open_one();
        let mut fresh = open_one();
        assert_eq!(all_text_values(&page), vec!["1", "1"]);
        host.0.store(42, Ordering::Relaxed);
        let row1 = [("id", Input::Int(1)), ("rev", Input::Int(2))];
        let ops = [ListOp::Update { key: Input::Int(1), record: Input::Record(&row1), at: Some(0) }];
        let ev = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
        page.step(&[ev.clone()]).unwrap();
        fresh.step(&[ev, Event::Refresh]).unwrap();
        assert_eq!(all_text_values(&page), all_text_values(&fresh));
        assert_eq!(all_text_values(&page), vec!["42", "2"]);
    }

    #[test]
    fn patched_row_and_saved_scope_stay_compact() {
        assert!(size_of::<PatchedRow>() <= 128, "PatchedRow={}", size_of::<PatchedRow>());
        assert!(size_of::<SavedPatched>() <= 40, "SavedPatched={}", size_of::<SavedPatched>());
        assert!(size_of::<Option<(&RowFieldReads, &mut PatchedRow)>>() <= 16);
    }
}
