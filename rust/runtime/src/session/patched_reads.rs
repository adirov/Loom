use super::changes::identical;
use super::{Instance, Turn};
use crate::document::{Document, Instruction};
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

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PropRead {
    pub(crate) whole_locals: u64,
    pub(crate) slots: u64,
    pub(crate) fields_start: u32,
    pub(crate) fields_len: u16,
    pub(crate) alias_of: u8,
    pub(crate) outside: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NodeRead {
    pub(crate) whole_locals: u64,
    pub(crate) slots: u64,
    pub(crate) fields_start: u32,
    pub(crate) fields_len: u16,
    pub(crate) unsafe_sub: bool,
}

#[derive(Debug, Default)]
pub(crate) struct RowFieldReads {
    field_names: Vec<StringId>,
    overflow: bool,
    pub(crate) props: Vec<PropRead>,
    pub(crate) nodes: Vec<NodeRead>,
    fields: Vec<(u8, u64)>,
}

pub(crate) struct PatchedRow<'a> {
    pub(crate) reads: &'a RowFieldReads,
    pub(crate) old_start: u32,
    pub(crate) old_end: u32,
    pub(crate) written_slot_bit: u64,
    pub(crate) alias_mask: u64,
    pub(crate) changed_locals: u64,
    pub(crate) changed_fields: u64,
    pub(crate) after_item: Value,
    pub(crate) kept_new: Vec<Range<u32>>,
}

impl PatchedRow<'_> {
    #[inline]
    pub(crate) fn node_dirty(&self, node: NodeId) -> bool {
        let Some(nr) = self.reads.nodes.get(node.0 as usize) else {
            return true;
        };
        if nr.unsafe_sub || (nr.slots & self.written_slot_bit) != 0 {
            return true;
        }
        let dirty_locals = self.changed_locals | self.alias_mask;
        if (nr.whole_locals & dirty_locals) != 0 {
            return true;
        }
        let start = nr.fields_start as usize;
        let end = start + nr.fields_len as usize;
        for &(local, mask) in &self.reads.fields[start..end] {
            if local >= 64 {
                return true;
            }
            let bit = 1u64 << local;
            if self.alias_mask & bit != 0 {
                if (mask & self.changed_fields) != 0 {
                    return true;
                }
            } else if self.changed_locals & bit != 0 {
                return true;
            }
        }
        false
    }

    #[inline]
    pub(crate) fn prop_dirty(&self, prop_idx: usize) -> bool {
        let Some(pr) = self.reads.props.get(prop_idx) else {
            return true;
        };
        if pr.outside || (pr.slots & self.written_slot_bit) != 0 {
            return true;
        }
        let dirty_locals = self.changed_locals | self.alias_mask;
        if (pr.whole_locals & dirty_locals) != 0 {
            return true;
        }
        let start = pr.fields_start as usize;
        let end = start + pr.fields_len as usize;
        for &(local, mask) in &self.reads.fields[start..end] {
            if local >= 64 {
                return true;
            }
            let bit = 1u64 << local;
            if self.alias_mask & bit != 0 {
                if (mask & self.changed_fields) != 0 {
                    return true;
                }
            } else if self.changed_locals & bit != 0 {
                return true;
            }
        }
        false
    }
}

fn add_field(map: &mut Vec<(u8, u64)>, local: u8, bit: u64) {
    if bit == 0 {
        return;
    }
    for entry in map.iter_mut() {
        if entry.0 == local {
            entry.1 |= bit;
            return;
        }
    }
    map.push((local, bit));
}

fn intern_field(names: &mut Vec<StringId>, overflow: &mut bool, id: StringId) -> u64 {
    if let Some(pos) = names.iter().position(|&known| known == id) {
        return 1u64 << pos;
    }
    if names.len() < 63 {
        let pos = names.len();
        names.push(id);
        return 1u64 << pos;
    }
    *overflow = true;
    1u64 << 63
}

struct ExprScan<'a, 'd> {
    doc: &'a Document<'d>,
    field_names: Vec<StringId>,
    overflow: bool,
    callee_cache: Vec<Option<(u64, bool)>>,
    callee_visiting: Vec<bool>,
}

impl<'a, 'd> ExprScan<'a, 'd> {
    fn new(doc: &'a Document<'d>) -> Self {
        let count = doc.program.expressions.len();
        Self {
            doc,
            field_names: Vec::new(),
            overflow: false,
            callee_cache: vec![None; count],
            callee_visiting: vec![false; count],
        }
    }

    fn callee_effects(&mut self, expr: ExprId) -> (u64, bool) {
        let idx = expr.0 as usize;
        if idx >= self.callee_cache.len() {
            return (0, true);
        }
        if let Some(cached) = self.callee_cache[idx] {
            return cached;
        }
        if self.callee_visiting[idx] {
            return (0, false);
        }
        self.callee_visiting[idx] = true;
        let mut slots = 0u64;
        let mut outside = false;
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
                    Instruction::Host(..) | Instruction::Call(IMAGE_SIZE, _) => outside = true,
                    Instruction::Apply(next, _) | Instruction::Each(_, next, _) => {
                        let (ns, no) = self.callee_effects(next);
                        slots |= ns;
                        outside |= no;
                    }
                    _ => {}
                }
            }
        } else {
            outside = true;
        }
        self.callee_visiting[idx] = false;
        self.callee_cache[idx] = Some((slots, outside));
        (slots, outside)
    }

    fn scan_expr(
        &mut self,
        expr: ExprId,
        whole: &mut u64,
        slots: &mut u64,
        outside: &mut bool,
        fmap: &mut Vec<(u8, u64)>,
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
                        let bit = intern_field(&mut self.field_names, &mut self.overflow, *f);
                        add_field(fmap, k, bit);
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
                Instruction::Host(..) | Instruction::Call(IMAGE_SIZE, _) => *outside = true,
                Instruction::Apply(callee, _) => {
                    let (cs, co) = self.callee_effects(callee);
                    *slots |= cs;
                    *outside |= co;
                }
                Instruction::Each(_, body, _) => {
                    self.scan_expr(body, whole, slots, outside, fmap, seen);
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
        let mut fields: Vec<(u8, u64)> = Vec::new();
        let mut fmap: Vec<(u8, u64)> = Vec::new();
        let mut seen: Vec<ExprId> = Vec::new();

        for prop in &doc.tree.properties {
            fmap.clear();
            let mut whole = 0u64;
            let mut slots = 0u64;
            let mut outside = false;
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
                    scan.scan_expr(expr, &mut whole, &mut slots, &mut outside, &mut fmap, &mut seen);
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
            fields: &mut Vec<(u8, u64)>,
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
            let mut fmap: Vec<(u8, u64)> = Vec::new();

            if let Some(children) = node.children.slice(&doc.tree.children) {
                for &child in children {
                    visit(child, doc, props, nodes, fields, state);
                    if let Some(&cn) = nodes.get(child.0 as usize) {
                        whole |= cn.whole_locals;
                        slots |= cn.slots;
                        unsafe_sub |= cn.unsafe_sub;
                        let s = cn.fields_start as usize;
                        let e = s + cn.fields_len as usize;
                        for &(l, m) in &fields[s..e] {
                            add_field(&mut fmap, l, m);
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
                fmap.retain(|&(l, _)| l < node.locals);
            }

            let p_start = node.properties.start as usize;
            let p_end = p_start + node.properties.count as usize;
            if let Some(raw_props) = doc.tree.properties.get(p_start..p_end) {
                for (off, raw) in raw_props.iter().enumerate() {
                    if raw.key == 276 {
                        unsafe_sub = true;
                    }
                    let pr = props[p_start + off];
                    slots |= pr.slots;
                    unsafe_sub |= pr.outside;
                    let mask_locals = node.kind == 28 || (node.kind == 16 && raw.key == 40);
                    let keep = if mask_locals {
                        low_bits(node.locals as usize)
                    } else {
                        u64::MAX
                    };
                    whole |= pr.whole_locals & keep;
                    let s = pr.fields_start as usize;
                    let e = s + pr.fields_len as usize;
                    for &(l, m) in &fields[s..e] {
                        if !mask_locals || l < node.locals {
                            add_field(&mut fmap, l, m);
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
            };
            state[idx] = 2;
        }

        for i in 0..node_count {
            if state[i] == 0 {
                visit(NodeId(i as u32), doc, &props, &mut nodes, &mut fields, &mut state);
            }
        }

        Self {
            field_names: scan.field_names,
            overflow: scan.overflow,
            props,
            nodes,
            fields,
        }
    }

    pub(crate) fn field_bit(&self, values: Values<'_>, key: StringId) -> Result<u64> {
        if key.0 < DYNAMIC
            && let Some(pos) = self.field_names.iter().position(|&id| id == key)
        {
            return Ok(1u64 << pos);
        }
        let name = values.key(key)?;
        for (pos, &id) in self.field_names.iter().enumerate() {
            if values.constants.string(id) == Some(name.as_ref()) {
                return Ok(1u64 << pos);
            }
        }
        Ok(if self.overflow { 1u64 << 63 } else { 0 })
    }
}

pub(crate) fn diff_record_fields(
    values: Values<'_>,
    before: Value,
    after: Value,
    reads: &RowFieldReads,
) -> Result<Option<u64>> {
    let (Value::Record(a), Value::Record(b)) = (before, after) else {
        return Ok(None);
    };
    let (ak, av) = values.record(a)?;
    let (bk, bv) = values.record(b)?;
    let mut changed = 0u64;
    let mut rem = STRING_BYTES;
    if ak.len() == bk.len() {
        let mut aligned = true;
        for i in 0..ak.len() {
            if ak[i] != bk[i] && values.key(ak[i])? != values.key(bk[i])? {
                aligned = false;
                break;
            }
            if av[i] != bv[i] && identical(values, av[i], bv[i], &mut rem) != Some(true) {
                changed |= reads.field_bit(values, ak[i])?;
            }
        }
        if aligned {
            return Ok(Some(changed));
        }
    }
    changed = 0;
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
            Some(vb) if av[i] == vb || identical(values, av[i], vb, &mut rem) == Some(true) => {}
            _ => changed |= reads.field_bit(values, k)?,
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
            changed |= reads.field_bit(values, kb)?;
        }
    }
    Ok(Some(changed))
}

impl<'a> Turn<'a, '_> {
    pub(super) fn patched_old_instance(&self, index: NodeId, scope_len: usize, prop_count: usize) -> Option<usize> {
        let patched = self.patched.as_ref()?;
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
        let patched = self.patched.as_ref()?;
        if patched.prop_dirty(doc_prop) {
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
        let (old_start, old_end, root_mask, alias_mask, after_item) = {
            let Some(patched) = self.patched.as_ref() else {
                return Ok(false);
            };
            if patched.node_dirty(index) {
                return Ok(false);
            }
            (
                patched.old_start as usize,
                patched.old_end as usize,
                (patched.alias_mask | patched.changed_locals) & low_bits(scope.len()),
                patched.alias_mask,
                patched.after_item,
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
                    self.state.locals[locals.start as usize + at] =
                        if alias_mask & (1u64 << at) != 0 {
                            after_item
                        } else {
                            scope[at]
                        };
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
        if let Some(patched) = self.patched.as_mut() {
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
        let patched_probe = PatchedRow {
            reads,
            old_start: 0,
            old_end: 0,
            written_slot_bit: slot_bit(SlotId(0)),
            alias_mask: (1u64 << 0) | (1u64 << 1),
            changed_locals: 0,
            changed_fields: reads.field_bit(
                Values {
                    constants: &doc.constants,
                    arena: &crate::values::Arena::default(),
                },
                StringId(3),
            ).unwrap(),
            after_item: Value::Null,
            kept_new: Vec::new(),
        };
        assert!(!patched_probe.node_dirty(avatar_let));
        assert!(patched_probe.node_dirty(badge));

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
}
