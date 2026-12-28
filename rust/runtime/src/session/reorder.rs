use super::*;

#[derive(Clone)]
pub(super) struct Order {
    indices: Vec<u32>,
    raw: Value,
    keys: Value,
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

    pub fn move_display_row(&mut self, instance: u32, from: u32, to: u32) -> Result<()> {
        let id = self.instances().get(instance as usize).ok_or(Error::InvalidReference)?.identity;
        self.step(&[Event::Reorder { instance, from, to }])?;
        if let Some(order) = self.frame.orders.get_mut(&id) {
            order.is_held = false;
        }
        Ok(())
    }

    pub(crate) fn release_order(&mut self) {
        self.frame.orders.values_mut().for_each(|order| order.is_held = false);
    }
}

impl Turn<'_, '_> {
    fn import_old(&mut self, value: Value) -> Result<Value> {
        match self.prior {
            Some(prior) => prior.transfer(value, &mut self.state.arena, 0),
            None => Ok(value),
        }
    }

    fn order_keys(
        &mut self,
        node: Node,
        items: Value,
        count: u32,
        mut scope: Vec<Value>,
    ) -> Result<Value> {
        let mut keys = Vec::with_capacity(count as usize);
        self.state.reads.clear();
        for i in 0..count {
            keys.push(self.row(node, items, i, &mut scope)?);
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
                let locals = list
                    .locals
                    .slice(&old.locals)
                    .ok_or(Error::InvalidReference)?;
                let scope = locals
                    .iter()
                    .map(|&v| self.import_old(v))
                    .collect::<Result<Vec<_>>>()?;
                let keys = self.order_keys(node, items, count, scope)?;
                self.state.orders.insert(
                    id,
                    Order {
                        raw,
                        keys,
                        indices: (0..count).collect(),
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
        let keys = self.order_keys(node, items, count, scope.to_vec())?;
        if !self.values().equivalent(keys, order.keys)? {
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
