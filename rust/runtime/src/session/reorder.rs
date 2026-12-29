use super::*;

#[derive(Clone)]
pub(super) struct Order {
    indices: Vec<u32>,
    raw: Value,
    keys: Value,
    by_item: bool,
    pub seen: bool,
    is_held: bool,
}

impl Order {
    pub(super) fn sweep(&mut self, sweep: &mut crate::values::Sweep<'_>) {
        self.raw = sweep.value(self.raw);
        self.keys = sweep.value(self.keys);
    }
}

impl Session<'_> {
    pub fn display_order(&self, list: InstanceId) -> Option<&[u32]> {
        self.frame.orders.get(&list).map(|order| order.indices.as_slice())
    }

    pub fn release_display_order(&mut self, id: InstanceId) {
        if let Some(order) = self.frame.orders.get_mut(&id) { order.is_held = false; }
    }

    pub(crate) fn release_order(&mut self) {
        self.frame.orders.values_mut().for_each(|order| order.is_held = false);
    }
}

impl Turn<'_, '_> {
    pub(super) fn import_old(&mut self, value: Value) -> Result<Value> {
        match self.prior {
            Some(prior) => prior.transfer(value, &mut self.state.arena, 0),
            None => Ok(value),
        }
    }

    fn order_keys(
        &mut self,
        node: Node,
        items: Value,
        order: &[u32],
        mut scope: Vec<Value>,
    ) -> Result<Value> {
        let mut keys = vec![Value::Null; order.len()];
        self.state.reads.clear();
        for &i in order {
            keys[i as usize] = self.row(node, items, i, &mut scope)?;
        }
        self.state.dependencies.require_rebuild(&self.state.reads);
        self.state.arena.list(&keys)
    }

    pub(super) fn prepare_moves(&mut self, old: &FrameState, events: &[Event<'_>]) -> Result<()> {
        let mut remaining = crate::values::VALUE_NODES;
        for (&id, previous) in &old.orders {
            self.budget.charge(previous.indices.len())?;
            remaining = remaining
                .checked_sub(previous.indices.len())
                .ok_or(Error::Limit("display order"))?;
            let mut order = previous.clone();
            order.raw = self.import_old(order.raw)?;
            order.keys = self.import_old(order.keys)?;
            order.seen = false;
            self.state.orders.insert(id, order);
        }
        for event in events {
            let (instance, from, to, is_held) = match *event {
                Event::Move { instance, from, to } => (instance, from, to, false),
                Event::Reorder { instance, from, to } => (instance, from, to, true),
                _ => continue,
            };
            let list = old
                .instances
                .get(instance as usize)
                .filter(|i| i.kind == 16)
                .ok_or(Error::InvalidReference)?;
            let id = list.identity;
            if !self.state.orders.contains_key(&id) {
                let props = list
                    .properties
                    .slice(&old.properties)
                    .ok_or(Error::InvalidReference)?;
                let raw = props
                    .iter()
                    .find(|p| p.key == 39)
                    .ok_or(Error::InvalidReference)?
                    .value;
                let raw = self.import_old(raw)?;
                let (items, count) = self.items(raw)?;
                if from >= count || to >= count || from == to {
                    return Err(Error::InvalidReference);
                }
                remaining = remaining
                    .checked_sub(count as usize)
                    .ok_or(Error::Limit("display order"))?;
                let node = *self
                    .doc
                    .tree
                    .node(list.node)
                    .ok_or(Error::InvalidReference)?;
                let props = node.properties.slice(&self.doc.tree.properties).ok_or(Error::InvalidReference)?;
                let by_item = match props.iter().find(|p| p.key == 40) {
                    Some(p) => !patch_rows::reads_local(self.doc, p.value, node.locals as usize + 1)?,
                    None => true,
                };
                let indices: Vec<_> = (0..count).collect();
                let keys = if matches!(events, [Event::Reorder { .. }]) {
                    Value::Null
                } else {
                    let locals = list.locals.slice(&old.locals).ok_or(Error::InvalidReference)?;
                    let scope = locals.iter().map(|&v| self.import_old(v)).collect::<Result<_>>()?;
                    self.order_keys(node, items, &indices, scope)?
                };
                self.state.orders.insert(
                    id,
                    Order {
                        raw,
                        keys,
                        indices,
                        by_item,
                        seen: false,
                        is_held,
                    },
                );
            }
            let order = self
                .state
                .orders
                .get_mut(&id)
                .ok_or(Error::InvalidReference)?;
            order.is_held = is_held;
            let (from, to) = (from as usize, to as usize);
            if from >= order.indices.len() || to >= order.indices.len() || from == to {
                return Err(Error::InvalidReference);
            }
            self.budget.charge(order.indices.len())?;
            let moved = order.indices.remove(from);
            order.indices.insert(to, moved);
            if order
                .indices
                .iter()
                .copied()
                .eq(0..order.indices.len() as u32)
            {
                self.state.orders.remove(&id);
            }
        }
        Ok(())
    }

    pub(super) fn displayed_row(
        &mut self, parent: InstanceId, node: Node, items: Value, row: u32, scope: &mut Vec<Value>,
    ) -> Result<Value> {
        if let Some(order) = self.state.orders.get(&parent)
            && order.by_item
            && let Value::List(keys) = order.keys
        {
            let at = *order.indices.get(row as usize).ok_or(Error::InvalidReference)?;
            self.place(node, items, row, scope)?;
            return self.values().list(keys)?.get(at as usize).copied().ok_or(Error::InvalidReference);
        }
        self.row(node, items, row, scope)
    }

    pub(super) fn ordered_items(
        &mut self,
        id: u32,
        node: Node,
        raw: Value,
        scope: &[Value],
    ) -> Result<(Value, u32)> {
        let (items, count) = self.items(raw)?;
        if self.state.orders.is_empty() {
            return Ok((items, count));
        }
        let identity = self.state.instances[id as usize].identity;
        let Some(mut order) = self.state.orders.remove(&identity) else {
            return Ok((items, count));
        };
        if order.indices.len() != count as usize
            || (!order.is_held && order.raw != raw && !self.values().equivalent(order.raw, raw)?)
        {
            return Ok((items, count));
        }
        let keys = self.order_keys(node, items, &order.indices, scope.to_vec())?;
        if order.keys != Value::Null && !self.values().equivalent(keys, order.keys)? {
            return Ok((items, count));
        }
        order.raw = raw;
        order.keys = keys;
        order.seen = true;
        self.budget.charge(count as usize)?;
        let mut rows = Vec::with_capacity(count as usize);
        if let Value::List(range) = items {
            let values = self.values().list(range)?;
            for &at in &order.indices {
                rows.push(*values.get(at as usize).ok_or(Error::InvalidReference)?);
            }
        } else {
            rows.extend(order.indices.iter().map(|&i| Value::Int(i64::from(i))));
        }
        self.state.orders.insert(identity, order);
        Ok((self.state.arena.list(&rows)?, count))
    }
}
