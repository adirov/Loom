use super::*;
use crate::document::Instruction;
use crate::values::COLLECTION_LIMIT;
use std::hash::{BuildHasher, RandomState};

#[derive(Clone, Copy, Debug)]
pub enum ListOp<'a> {
    Insert {
        at: i64,
        record: Input<'a>,
    },
    Update {
        key: Input<'a>,
        record: Input<'a>,
        at: Option<usize>,
    },
    Patch {
        key: Input<'a>,
        fields: &'a [(&'a str, Input<'a>)],
        at: Option<usize>,
    },
    Remove {
        key: Input<'a>,
        at: Option<usize>,
    },
    Move {
        key: Input<'a>,
        to: i64,
        from: Option<usize>,
    },
    Splice {
        at: usize,
        count: usize,
        records: &'a [Input<'a>],
    },
}

#[derive(Clone, Copy)]
pub(super) enum Extractor {
    Id,
    Identity,
    Constant(Value),
    LocalField(StringId, ExprId, usize),
    Expression(ExprId, usize),
}

impl Document<'_> {
    pub fn list_source(&self, items: PropertyValue) -> Option<(SlotId, Option<&str>)> {
        match items {
            PropertyValue::Binding(id) => Some((id, None)),
            PropertyValue::Expression(expr) => {
                let range = self.program.expressions.get(expr.0 as usize)?;
                match range.slice(&self.program.instructions)? {
                    [Instruction::Slot(id)] => Some((*id, None)),
                    [Instruction::Slot(id), Instruction::Field(name)] => {
                        Some((*id, Some(self.constants.string(*name)?)))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

impl Extractor {
    pub(super) fn for_slot(doc: &Document<'_>, slot: SlotId, field: Option<&str>) -> Result<Self> {
        for node in doc.tree.nodes.iter().filter(|n| n.kind == 16) {
            let props = node
                .properties
                .slice(&doc.tree.properties)
                .ok_or(Error::InvalidReference)?;
            let Some(items) = props.iter().find(|p| p.key == 39) else {
                continue;
            };
            if doc.list_source(items.value) == Some((slot, field)) {
                return Ok(match props.iter().find(|p| p.key == 40).map(|p| p.value) {
                    Some(PropertyValue::Constant(v)) => Self::Constant(v),
                    Some(PropertyValue::Expression(e)) => {
                        let code = doc
                            .program
                            .expressions
                            .get(e.0 as usize)
                            .and_then(|r| r.slice(&doc.program.instructions))
                            .ok_or(Error::InvalidReference)?;
                        match code {
                            [Instruction::Local(at), Instruction::Field(name)]
                                if *at == node.locals =>
                            {
                                Self::LocalField(*name, e, node.locals as usize)
                            }
                            _ => Self::Expression(e, node.locals as usize),
                        }
                    }
                    _ => Self::Identity,
                });
            }
        }
        Ok(Self::Id)
    }
}

impl Extractor {
    pub(super) fn reads_only_the_row(&self, doc: &Document<'_>) -> bool {
        let Self::Expression(expr, base) = *self else { return true };
        let code = doc.program.expressions[expr.0 as usize].slice(&doc.program.instructions);
        code.unwrap_or_default().iter().all(|step| match *step {
            Instruction::Local(at) => at as usize == base,
            Instruction::Slot(_) | Instruction::Host(..) | Instruction::Apply(..) | Instruction::Each(..) => false,
            _ => true,
        })
    }
}

pub(super) struct Keys {
    pub(super) extractor: Extractor,
    pub(super) scope: Vec<Value>,
    pub(super) hashes: Option<RandomState>,
    pub(super) index: Option<HashMap<u64, usize>>,
}

impl Keys {
    pub(super) fn key(&mut self, turn: &mut Turn<'_, '_>, row: Value, index: usize) -> Result<Value> {
        turn.budget.charge(1)?;
        match self.extractor {
            Extractor::Id => turn.values().lookup(row, "id"),
            Extractor::Identity => Ok(row),
            Extractor::Constant(v) => Ok(v),
            Extractor::LocalField(field, expr, base) => match row {
                Value::Record(id) => turn
                    .state
                    .arena
                    .lookup_record_field(&turn.doc.constants, id, field),
                _ => {
                    self.scope.resize(base, Value::Null);
                    self.scope
                        .extend_from_slice(&[row, Value::Int(index as i64)]);
                    turn.state.reads.clear();
                    turn.eval(expr, &self.scope)
                }
            },
            Extractor::Expression(expr, base) => {
                self.scope.resize(base, Value::Null);
                self.scope
                    .extend_from_slice(&[row, Value::Int(index as i64)]);
                turn.state.reads.clear();
                turn.eval(expr, &self.scope)
            }
        }
    }

    fn hash(&mut self, values: Values<'_>, key: Value) -> Result<Option<u64>> {
        Ok(match key {
            Value::Int(n) => Some(n as u64),
            Value::String(s) => {
                let hashes = self.hashes.get_or_insert_with(RandomState::new);
                Some(hashes.hash_one(values.key(s)?))
            }
            _ => None,
        })
    }

    pub(super) fn matches(
        &mut self,
        turn: &mut Turn<'_, '_>,
        row: Value,
        at: usize,
        key: Value,
    ) -> Result<bool> {
        let actual = self.key(turn, row, at)?;
        Ok(
            std::mem::discriminant(&actual) == std::mem::discriminant(&key)
                && turn.values().equivalent(actual, key)?,
        )
    }

    pub(super) fn find(
        &mut self,
        turn: &mut Turn<'_, '_>,
        rows: &[Value],
        key: Value,
        hint: Option<usize>,
        batch: bool,
    ) -> Result<Option<usize>> {
        if let Some(i) = hint
            && i < rows.len()
            && self.matches(turn, rows[i], i, key)?
        {
            return Ok(Some(i));
        }
        if batch && let Some(hash) = self.hash(turn.values(), key)? {
            if self.index.is_none() {
                let mut index = HashMap::with_capacity(rows.len());
                for (i, &row) in rows.iter().enumerate() {
                    let item = self.key(turn, row, i)?;
                    if let Some(h) = self.hash(turn.values(), item)? {
                        index.entry(h).or_insert(i);
                    }
                }
                self.index = Some(index);
            }
            let Some(&i) = self.index.as_ref().and_then(|index| index.get(&hash)) else {
                return Ok(None);
            };
            if self.matches(turn, rows[i], i, key)? {
                return Ok(Some(i));
            }
        }
        for (i, &row) in rows.iter().enumerate() {
            if self.matches(turn, row, i, key)? {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
}

pub(super) fn same_item(values: Values<'_>, a: Value, b: Value) -> Result<bool> {
    Ok(a == b
        || (std::mem::discriminant(&a) == std::mem::discriminant(&b)
            && values.equivalent(a, b)?))
}

const STAGED_ROWS: usize = 64;

fn edit_range(ops: &[ListOp<'_>], count: usize) -> Range<usize> {
    if ops.is_empty() || ops.len() >= count || count > COLLECTION_LIMIT {
        return 0..count;
    }
    let mut first = count;
    let mut end = 0;
    for op in ops {
        let at = match *op {
            ListOp::Patch { at: Some(i), .. } | ListOp::Update { at: Some(i), .. } if i < count => {
                i
            }
            _ => return 0..count,
        };
        first = first.min(at);
        end = end.max(at + 1);
        if end - first > STAGED_ROWS.min(count / 2) {
            return 0..count;
        }
    }
    first..end
}

impl Turn<'_, '_> {
    fn edited_list(
        &mut self,
        list: TableRange,
        range: Range<usize>,
        rows: &[Value],
    ) -> Result<Option<Value>> {
        let original = self.values().list(list)?;
        if range.len() == original.len() {
            if original == rows {
                return Ok(None);
            }
            return self.state.arena.list(rows).map(Some);
        }
        let edited = original[..range.start]
            .iter()
            .chain(rows)
            .chain(&original[range.end..]);
        if &original[range.clone()] == rows && original.iter().eq(edited) {
            return Ok(None);
        }
        let (value, start) =
            self.state
                .arena
                .clone_list_with_slack(&self.doc.constants, list, 0)?;
        for (i, &row) in range.zip(rows) {
            self.state.arena.set_list_item(start, i, row);
        }
        Ok(Some(value))
    }

    pub(super) fn list_ops(
        &mut self,
        slot: SlotId,
        field: Option<&str>,
        ops: &[ListOp<'_>],
    ) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        self.budget.charge(ops.len())?;
        let current = *self
            .state
            .slots
            .get(slot.0 as usize)
            .ok_or(Error::InvalidReference)?;
        let (list, parent) = match (current, field) {
            (Value::List(list), None) => (list, None),
            (Value::Record(id), Some(name)) => {
                let values = self.values();
                let (names, fields) = values.record(id)?;
                let Some(i) = values.field_position(names, name)? else {
                    return Ok(());
                };
                let Value::List(list) = fields[i] else {
                    return Ok(());
                };
                (list, Some((id, names[i])))
            }
            _ => return Ok(()),
        };
        let mut keys = Keys {
            extractor: Extractor::for_slot(self.doc, slot, field)?,
            scope: Vec::new(),
            hashes: None,
            index: None,
        };
        self.budget.charge(list.count as usize)?;
        let old_len = self.values().list(list)?.len();
        let mut moved = self.state.moved.take_places(slot, field);
        let follows = !self.state.moved.is_replaced(slot)
            && keys.extractor.reads_only_the_row(self.doc)
            && (ops.len() <= 64 || ops.len() * 2 <= old_len);
        let front = ops
            .iter()
            .take(COLLECTION_LIMIT.saturating_sub(old_len))
            .enumerate()
            .take_while(|(i, op)| matches!(op, ListOp::Insert { at, .. } if *at == *i as i64))
            .count();
        let mut range = edit_range(ops, old_len);
        let (prefix, ops) = ops.split_at(front);
        if let Some(positions) = &mut self.state.edit_positions { positions.extend(0..front); }
        moved.iter_mut().for_each(|at| *at += front);
        let mut staged = [Value::Null; STAGED_ROWS];
        let mut rows = Vec::new();
        if range.len() == old_len {
            rows.reserve_exact(old_len + front);
            for op in prefix {
                if let ListOp::Insert { record, .. } = op {
                    self.budget.charge(old_len)?;
                    rows.push(record.value(&self.doc.constants, &mut self.state.arena)?);
                }
            }
            rows.extend_from_slice(self.values().list(list)?);
        } else {
            staged[..range.len()].copy_from_slice(&self.values().list(list)?[range.clone()]);
        }
        for &op in ops {
            let (key, hint) = match op {
                ListOp::Insert { at, record } => {
                    if rows.len() < COLLECTION_LIMIT {
                        let i = at.clamp(0, rows.len() as i64) as usize;
                        self.budget.charge(rows.len() - i)?;
                        rows.insert(i, record.value(&self.doc.constants, &mut self.state.arena)?);
                        moved.iter_mut().filter(|at| **at >= i).for_each(|at| *at += 1);
                        if let Some(positions) = &mut self.state.edit_positions { positions.push(i); }
                        keys.index = None;
                    }
                    continue;
                }
                ListOp::Splice { at, count, records } => {
                    let end = at
                        .checked_add(count)
                        .filter(|&end| end <= rows.len())
                        .ok_or(Error::InvalidReference)?;
                    if rows.len() - count + records.len() > COLLECTION_LIMIT {
                        return Err(Error::Limit("list"));
                    }
                    if count != records.len() {
                        self.budget.charge(rows.len() - at)?;
                    }
                    let records = records
                        .iter()
                        .map(|record| record.value(&self.doc.constants, &mut self.state.arena))
                        .collect::<Result<Vec<_>>>()?;
                    let added = records.len();
                    rows.splice(at..end, records);
                    moved.retain(|row| !(at..end).contains(row));
                    moved.iter_mut().filter(|row| **row >= end).for_each(|row| *row = *row - count + added);
                    keys.index = None;
                    continue;
                }
                ListOp::Patch { key, at, .. }
                | ListOp::Update { key, at, .. }
                | ListOp::Remove { key, at } => (key, at),
                ListOp::Move { key, from, .. } => (key, from),
            };
            let key = key.value(&self.doc.constants, &mut self.state.arena)?;
            let found = if range.len() == old_len {
                keys.find(self, &rows, key, hint, ops.len() > 1)?
            } else if let Some(i) = hint
                && keys.matches(self, staged[i - range.start], i, key)?
            {
                Some(i)
            } else {
                rows.extend_from_slice(self.values().list(list)?);
                rows[range.clone()].copy_from_slice(&staged[..range.len()]);
                range = 0..old_len;
                keys.find(self, &rows, key, None, ops.len() > 1)?
            };
            let Some(i) = found else {
                continue;
            };
            let row = if range.len() == old_len {
                &mut rows[i]
            } else {
                &mut staged[i - range.start]
            };
            match op {
                ListOp::Remove { .. } => {
                    self.budget.charge(rows.len() - i)?;
                    rows.remove(i);
                    if let Some(positions) = &mut self.state.edit_positions { positions.push(i); }
                    moved.retain(|&at| at != i);
                    moved.iter_mut().filter(|at| **at > i).for_each(|at| *at -= 1);
                    keys.index = None;
                    continue;
                }
                ListOp::Move { to, .. } => {
                    let dest = to.clamp(0, rows.len() as i64 - 1) as usize;
                    if i != dest {
                        self.budget.charge(i.abs_diff(dest))?;
                        if let Some(positions) = &mut self.state.edit_positions { positions.extend([i, dest]); }
                        if i < dest {
                            rows[i..=dest].rotate_left(1);
                        } else {
                            rows[dest..=i].rotate_right(1);
                        }
                        moved.retain(|&at| at != i);
                        for at in &mut moved {
                            *at -= usize::from(*at > i);
                            *at += usize::from(*at >= dest);
                        }
                        if follows {
                            moved.push(dest);
                        }
                        keys.index = None;
                    }
                    continue;
                }
                ListOp::Update { record, .. } => {
                    *row = record.value(&self.doc.constants, &mut self.state.arena)?
                }
                ListOp::Patch { fields, .. } => {
                    self.budget.charge(fields.len())?;
                    for &(field, value) in fields {
                        let Value::Record(id) = *row else {
                            break;
                        };
                        let Value::String(name) = self.state.arena.push_text(field)? else {
                            return Err(Error::Limit("input string"));
                        };
                        let value = value.value(&self.doc.constants, &mut self.state.arena)?;
                        *row = self.write_record(id, name, value)?;
                    }
                }
                ListOp::Insert { .. } | ListOp::Splice { .. } => return Err(Error::InvalidReference),
            }
            if keys.index.is_some() || self.state.edit_positions.is_some() {
                if !keys.matches(self, *row, i, key)? {
                    keys.index = None;
                    self.state.edit_positions = None;
                } else if let Some(positions) = &mut self.state.edit_positions {
                    positions.push(i);
                }
            }
        }
        let edited = if range.len() == old_len {
            rows.as_slice()
        } else {
            &staged[..range.len()]
        };
        let Some(mut value) = self.edited_list(list, range, edited)? else {
            return Ok(());
        };
        if let Some((id, name)) = parent {
            value = self.write_record(id, name, value)?;
        }
        if follows {
            self.state.moved.put_places(slot, field, moved);
        } else {
            self.state.moved.replace(slot);
        }
        self.put(slot, value)
    }
}

impl Session<'_> {
    pub fn apply_list_ops(
        &mut self,
        slot: SlotId,
        field: Option<&str>,
        ops: &[ListOp<'_>],
    ) -> Result<bool> {
        if ops.is_empty() {
            return Ok(false);
        }
        let before = self.slot_revision(slot).ok_or(Error::InvalidReference)?;
        self.step(&[Event::ListOps {
            slot,
            field,
            generation: None,
            ops,
        }])?;
        Ok(self.slot_revision(slot) != Some(before))
    }
}
