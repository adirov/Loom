use super::*;
use crate::document::Instruction;
use crate::values::{COLLECTION_LIMIT, VALUE_DEPTH, VALUE_NODES};

impl Turn<'_, '_> {
    pub(super) fn write_record(&mut self, id: u32, key: StringId, value: Value) -> Result<Value> {
        let v = self.values();
        let (keys, items) = v.record(id)?;
        let at = v.field_position(keys, v.string(key)?)?;
        if let Some(at) = at
            && id >= crate::values::DYNAMIC
        {
            let count = items.len();
            self.budget.charge(count)?;
            return self.state.arena.with_field(id, at, value);
        }
        let mut keys = keys.to_vec();
        let mut items = items.to_vec();
        if let Some(pos) = at {
            items[pos] = value;
        } else {
            if keys.len() == COLLECTION_LIMIT {
                return Ok(Value::Record(id));
            }
            keys.push(key);
            items.push(value);
        }
        self.budget.charge(items.len())?;
        self.state.arena.record(&self.doc.constants, &keys, &items)
    }

    fn count_nodes(&mut self, value: Value, depth: usize) -> Result<usize> {
        let nodes = self.values().consumed_at_depth(value, depth)?;
        self.budget.charge(nodes >> 4)?;
        Ok(nodes)
    }

    fn commit_list_edit(
        &mut self,
        slot: SlotId,
        items: &[Value],
        written: Value,
        removed: Option<Value>,
        added: Option<Value>,
    ) -> Result<()> {
        let current = self.state.slots[slot.0 as usize];
        let mut count = self.state.list_nodes.get(&slot).copied();
        let charged = added.is_some() && matches!(written, Value::List(_) | Value::Record(_));
        if self.trust == Trust::App && (charged || count.is_some()) {
            let before = match removed {
                Some(v) => self.count_nodes(v, VALUE_DEPTH - 1)?,
                None => 0,
            };
            let after = match added {
                Some(v) => self.count_nodes(v, VALUE_DEPTH - 1)?,
                None => 0,
            };
            if charged && after > before && count.is_none() {
                count = Some(if matches!(current, Value::List(_)) {
                    self.count_nodes(current, VALUE_DEPTH)?
                } else {
                    1
                });
            }
            count = count.and_then(|n| n.checked_sub(before)?.checked_add(after));
            if charged && after > before && count.is_none_or(|n| n > VALUE_NODES) {
                return Ok(());
            }
        }
        let value = self.state.arena.list(items)?;
        self.assign(slot, value)?;
        if let Some(n) = count.filter(|&n| n <= VALUE_NODES) {
            self.state.list_nodes.insert(slot, n);
        }
        Ok(())
    }

    pub(super) fn edit_member(
        &mut self,
        slot: SlotId,
        index: ExprId,
        field: Option<StringId>,
        expr: ExprId,
        locals: &[Value],
    ) -> Result<()> {
        let value = self.eval(expr, locals)?;
        let at = self.eval(index, locals)?;
        let current = self.state.slots[slot.0 as usize];
        let updated = match current {
            Value::List(range) => {
                let Some(i) = self
                    .values()
                    .integer(at)
                    .and_then(|i| usize::try_from(i).ok())
                    .filter(|&i| i < range.count as usize)
                else {
                    return Ok(());
                };
                let mut items = self.values().list(range)?.to_vec();
                self.budget.charge(items.len())?;
                let old = items[i];
                items[i] = if let Some(key) = field {
                    let Value::Record(id) = items[i] else {
                        return Ok(());
                    };
                    self.write_record(id, key, value)?
                } else {
                    value
                };
                return self.commit_list_edit(slot, &items, value, Some(old), Some(items[i]));
            }
            Value::Record(id) => {
                let program = &self.doc.program;
                let code = program.expressions[index.0 as usize]
                    .slice(&program.instructions)
                    .ok_or(Error::InvalidReference)?;
                if let Some(key) = field
                    && matches!(code, [Instruction::Push(Value::Null)])
                {
                    self.write_record(id, key, value)?
                } else {
                    let text = self.values().text(at)?;
                    let new = if let Some(key) = field {
                        let Value::Record(child) = self.values().lookup(current, &text)? else {
                            return Ok(());
                        };
                        self.write_record(child, key, value)?
                    } else {
                        value
                    };
                    let Value::String(key) = self.state.arena.string(text)? else {
                        return Ok(());
                    };
                    self.write_record(id, key, new)?
                }
            }
            _ => return Ok(()),
        };
        if self.trust == Trust::App
            && matches!(value, Value::List(_) | Value::Record(_))
            && self.count_nodes(updated, VALUE_DEPTH)? > VALUE_NODES
        {
            return Ok(());
        }
        self.assign(slot, updated)
    }

    pub(super) fn edit_list(
        &mut self,
        slot: SlotId,
        expr: ExprId,
        append: bool,
        locals: &[Value],
    ) -> Result<()> {
        let mut list = match self.state.slots[slot.0 as usize] {
            Value::List(range) => {
                if append && range.count as usize >= COLLECTION_LIMIT {
                    return Ok(());
                }
                self.budget.charge(range.count as usize)?;
                self.values().list(range)?.to_vec()
            }
            _ => Vec::new(),
        };
        let operand = self.eval(expr, locals)?;
        if append {
            list.push(operand);
            self.commit_list_edit(slot, &list, operand, None, Some(operand))
        } else {
            let Some(index) = self
                .values()
                .integer(operand)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < list.len())
            else {
                return Ok(());
            };
            let old = list.remove(index);
            self.commit_list_edit(slot, &list, Value::Null, Some(old), None)
        }
    }

    pub(super) fn edited(&mut self, slot: SlotId, head: usize, tail: usize, items: &[Input<'_>]) -> Result<Value> {
        let Some(&Value::List(list)) = self.state.slots.get(slot.0 as usize) else { return Err(Error::InvalidReference) };
        let mut rows = self.values().list(list)?.to_vec();
        let end = rows.len().checked_sub(tail).filter(|&end| head <= end).ok_or(Error::InvalidReference)?;
        if head + tail + items.len() > COLLECTION_LIMIT {
            return Err(Error::Limit("input value"));
        }
        let items = items.iter().map(|item| item.value(&self.doc.constants, &mut self.state.arena)).collect::<Result<Vec<_>>>()?;
        rows.splice(head..end, items);
        self.state.arena.list(&rows)
    }

    pub(super) fn assign(&mut self, slot: SlotId, value: Value) -> Result<()> {
        let before = self.state.written.len();
        self.put(slot, value)?;
        if self.state.written.len() != before {
            self.state.moved.replace(slot);
        }
        Ok(())
    }

    pub(super) fn put(&mut self, slot: SlotId, value: Value) -> Result<()> {
        let old = *self
            .state
            .slots
            .get(slot.0 as usize)
            .ok_or(Error::InvalidReference)?;
        if std::mem::discriminant(&old) == std::mem::discriminant(&value)
            && self.values().equivalent(old, value)?
        {
            return Ok(());
        }
        if self.trust != Trust::App {
            let values = Values {
                constants: &self.doc.constants,
                arena: &self.state.arena,
            };
            self.state.usage.replace(values, slot, value)?;
        }
        self.journal(Moment::State { slot, value, previous: old });
        self.state.list_nodes.remove(&slot);
        self.state.written.push(slot);
        self.state.slots[slot.0 as usize] = value;
        self.state.animation_ms = self.state.animation_ms.max(self.animation_ms);
        Ok(())
    }
}
