use super::*;
use std::collections::HashSet;

#[derive(Clone, Default)]
pub(super) struct MovedRows {
    replaced: Vec<SlotId>,
    edited: Vec<(SlotId, Option<Box<str>>)>,
    places: Vec<(SlotId, Option<Box<str>>, usize)>,
    rows: Vec<(SlotId, InstanceId)>,
    indexes: Vec<(SlotId, InstanceId, u32)>,
}

impl MovedRows {
    pub(super) fn replace(&mut self, slot: SlotId) {
        self.places.retain(|place| place.0 != slot);
        self.edited.retain(|list| list.0 != slot);
        self.rows.retain(|row| row.0 != slot);
        self.indexes.retain(|row| row.0 != slot);
        if !self.replaced.contains(&slot) {
            self.replaced.push(slot);
        }
    }

    pub(super) fn is_replaced(&self, slot: SlotId) -> bool {
        self.replaced.contains(&slot)
    }

    pub(super) fn take_places(&mut self, slot: SlotId, field: Option<&str>) -> Vec<usize> {
        let of_list = |place: &mut (SlotId, Option<Box<str>>, usize)| (place.0, place.1.as_deref()) == (slot, field);
        self.places.extract_if(.., of_list).map(|place| place.2).collect()
    }

    pub(super) fn put_places(&mut self, slot: SlotId, field: Option<&str>, places: Vec<usize>) {
        if !self.edited.iter().any(|list| (list.0, list.1.as_deref()) == (slot, field)) {
            self.edited.push((slot, field.map(Box::from)));
        }
        self.places.extend(places.into_iter().map(|at| (slot, field.map(Box::from), at)));
    }
}

impl FrameState {
    fn list_of(&self, values: Values<'_>, slot: SlotId, field: Option<&str>) -> Result<Option<Value>> {
        let (Value::Record(id), Some(name)) = (self.slots[slot.0 as usize], field) else {
            return Ok(Some(self.slots[slot.0 as usize]));
        };
        let (names, fields) = values.record(id)?;
        Ok(values.field_position(names, name)?.map(|at| fields[at]))
    }

    pub(super) fn is_edited_in_place(&self, constants: &crate::binary::Constants<'_>, items: Value) -> Result<bool> {
        let values = Values { constants, arena: &self.arena };
        for (slot, field) in &self.moved.edited {
            if self.list_of(values, *slot, field.as_deref())? == Some(items) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn find_moved_rows(&mut self, constants: &crate::binary::Constants<'_>) -> Result<()> {
        if self.moved.places.is_empty() {
            return Ok(());
        }
        let values = Values { constants, arena: &self.arena };
        let mut rows = self.moved.rows.clone();
        if !rows.is_empty() {
            let known: HashSet<_> = self.instances.iter().map(|instance| instance.identity).collect();
            rows.retain(|row| known.contains(&row.1));
        }
        let mut indexes = Vec::new();
        for (slot, field, at) in &self.moved.places {
            let items = self.list_of(values, *slot, field.as_deref())?;
            let lists = self.lists.iter().filter(|(id, list)| Some(list.items) == items && !self.orders.contains_key(id));
            for (&id, list) in lists {
                indexes.push((*slot, id, *at as u32));
                let row = self.instances[list.instance as usize..]
                    .iter()
                    .find(|row| row.parent == Some(list.instance) && row.row_index == Some(*at as u32));
                rows.extend(row.map(|row| (*slot, row.identity)).filter(|row| !rows.contains(row)));
            }
        }
        self.moved.rows = rows;
        self.moved.indexes = indexes;
        self.moved.places.clear();
        Ok(())
    }
}

impl Session<'_> {
    pub(crate) fn take_moved_rows(&mut self) -> (Vec<InstanceId>, Vec<(InstanceId, u32)>) {
        let MovedRows { rows, indexes, .. } = std::mem::take(&mut self.frame.moved);
        (rows.into_iter().map(|row| row.1).collect(), indexes.into_iter().map(|(_, list, at)| (list, at)).collect())
    }
}

impl Session<'_> {
    pub fn bound_lists(&self, slot: SlotId, field: Option<&str>) -> Result<Vec<u32>> {
        self.state().get(slot.0 as usize).ok_or(Error::InvalidReference)?;
        let value = self.frame.list_of(self.values(), slot, field)?;
        Ok(self.frame.lists.iter().filter(|(id, list)| Some(list.items) == value && !self.frame.orders.contains_key(id)).map(|(_, list)| list.instance).collect())
    }
}
