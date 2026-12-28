use super::row_edit::equal_rows;
use super::*;
use crate::identity::Waiting;

#[derive(Debug, PartialEq, Eq)]
pub struct HostRows {
    pub node: u32,
    pub range: Range<u32>,
    pub retained: Vec<u32>,
}

impl HostRows {
    pub fn sparse(node: u32, mut indices: Vec<u32>) -> Option<Self> {
        indices.sort_unstable();
        if indices.last() == Some(&u32::MAX) || indices.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        let Window { range, retained, .. } = Window::of(indices);
        Some(Self { node, range, retained })
    }
}

#[derive(Clone, Default)]
pub(super) struct Window {
    pub range: Range<u32>,
    pub retained: Vec<u32>,
    pub before: Option<(u32, Value)>,
}

impl Window {
    pub fn checked(count: u32, range: Range<u32>, retained: &[u32]) -> Result<Self> {
        if range.start > range.end
            || range.end > count
            || retained.len() > crate::values::COLLECTION_LIMIT
            || retained.iter().any(|&row| row >= count)
        {
            return Err(Error::InvalidReference);
        }
        let mut retained: Vec<_> = retained
            .iter()
            .copied()
            .filter(|i| !range.contains(i))
            .collect();
        retained.sort_unstable();
        retained.dedup();
        Ok(Self {
            range,
            retained,
            before: None,
        })
    }

    pub fn carried(&self, count: u32, items: Value) -> Self {
        Self {
            before: Some((count, items)),
            ..self.clone()
        }
    }

    pub(super) fn of(rows: Vec<u32>) -> Self {
        let mut best = 0..0;
        let mut start = 0;
        for at in 1..=rows.len() {
            if at == rows.len() || rows[at] != rows[at - 1] + 1 {
                if at - start > best.len() {
                    best = start..at;
                }
                start = at;
            }
        }
        let range = rows.get(best.start).map_or(0..0, |&first| first..first + best.len() as u32);
        let mut retained = rows;
        retained.drain(best);
        Self {
            range,
            retained,
            before: None,
        }
    }

    fn clamp(mut self, count: u32) -> Self {
        self.range = self.range.start.min(count)..self.range.end.min(count);
        self.retained
            .truncate(self.retained.partition_point(|i| *i < count));
        self
    }

    pub(super) fn indices(&self) -> impl Iterator<Item = u32> + '_ {
        let (before, after) = self
            .retained
            .split_at(self.retained.partition_point(|i| *i < self.range.start));
        before
            .iter()
            .copied()
            .chain(self.range.clone())
            .chain(after.iter().copied())
    }
}

#[derive(Clone)]
pub(super) struct List {
    pub(super) count: u32,
    pub(super) window: Window,
    pub(super) instance: u32,
    pub(super) seen: Option<(Value, u32)>,
    pub(super) patched: Option<(Value, Range<usize>)>,
    pub(super) pending_edit: Option<(Edit, Edit)>,
    pub(super) pending_touched: Option<Vec<u32>>,
    pub(super) items: Value,
    pub(super) is_edited_in_place: bool,
}

impl Turn<'_, '_> {
    fn in_list(&self, id: u32) -> bool {
        let mut parent = self.state.instances[id as usize].parent;
        while let Some(p) = parent {
            let ancestor = &self.state.instances[p as usize];
            match ancestor.kind {
                15 | 16 | 19 | 28 => parent = ancestor.parent,
                kind => return matches!(kind, 13 | 33),
            }
        }
        false
    }

    pub(super) fn place(
        &mut self,
        node: Node,
        items: Value,
        index: u32,
        scope: &mut Vec<Value>,
    ) -> Result<Value> {
        self.budget.charge(1)?;
        let ordinal = Value::Int(i64::from(index));
        let item = if let Value::List(range) = items {
            *self
                .values()
                .list(range)?
                .get(index as usize)
                .ok_or(Error::InvalidReference)?
        } else {
            ordinal
        };
        scope.resize(node.locals as usize, Value::Null);
        scope.extend_from_slice(&[item, ordinal]);
        Ok(item)
    }

    pub(super) fn row(
        &mut self,
        node: Node,
        items: Value,
        index: u32,
        scope: &mut Vec<Value>,
    ) -> Result<Value> {
        let item = self.place(node, items, index, scope)?;
        self.key(node, item, scope)
    }

    fn key(&mut self, node: Node, item: Value, scope: &[Value]) -> Result<Value> {
        let props = node
            .properties
            .slice(&self.doc.tree.properties)
            .ok_or(Error::InvalidReference)?;
        match props.iter().find(|p| p.key == 40).map(|p| p.value) {
            Some(PropertyValue::Expression(expr)) => self.eval(expr, scope),
            Some(PropertyValue::Constant(value)) => Ok(value),
            _ => Ok(item),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow(
        &mut self,
        list: u32,
        node: Node,
        items: Value,
        scope: &[Value],
        window: Window,
        before: (u32, Value),
        count: u32,
    ) -> Result<Window> {
        let parent = self.state.instances[list as usize].identity;
        let id = self.state.instances[list as usize].node;
        let mut scope = scope.to_vec();
        let built = window.range.len() + window.retained.len();
        if built == 0 {
            return Ok(Window::default());
        }
        let (edit, changed) = {
            let same = equal_rows(self.prior.unwrap_or(self.values()), before.1, self.values(), items);
            let edit = Edit::find(before.0 as usize, count as usize, &same);
            let is_changed = |&row: &u32| edit.place(row as usize).is_some_and(|at| !same(row as usize, at));
            (edit, window.indices().filter(is_changed).collect::<Vec<_>>())
        };
        let mut keys = scope.clone();
        let mut waiting = self.ids.waiting(parent, id);
        let mut waits = |turn: &mut Self, waiting: &mut Waiting, row: u32| -> Result<bool> {
            turn.state.reads.clear();
            let key = turn.row(node, items, row, &mut scope)?;
            turn.state.dependencies.require_rebuild(&turn.state.reads);
            Ok(waiting.claims(&turn.ids, key, turn.values()))
        };
        let mut kept = Vec::with_capacity(built);
        let mut steady = edit.is_local(before.0 as usize, count as usize);
        let followed = if steady { built } else { 0 };
        for row in window.indices().take(followed) {
            let Some(at) = edit.place(row as usize) else { continue };
            if changed.contains(&row) && !self.keeps_key(node, before.1, row, items, at as u32, &mut keys)? {
                steady = false;
                break;
            }
            steady = waits(self, &mut waiting, at as u32)?;
            if !steady {
                break;
            }
            kept.push(at as u32);
        }
        let among = if steady {
            edit.start as u32..edit.new_end as u32
        } else {
            waiting = self.ids.waiting(parent, id);
            kept.clear();
            0..count
        };
        for row in among {
            if kept.len() == built {
                break;
            }
            if waits(self, &mut waiting, row)? {
                kept.push(row);
            }
        }
        kept.sort_unstable();
        if kept.is_empty() {
            let start = window.range.start.min(count);
            return Ok(Window {
                range: start..start,
                ..Window::default()
            });
        }
        Ok(Window::of(kept))
    }

    fn keeps_key(
        &mut self,
        node: Node,
        before: Value,
        row: u32,
        items: Value,
        at: u32,
        scope: &mut Vec<Value>,
    ) -> Result<bool> {
        let prior = self.prior.unwrap_or(self.values());
        let Value::List(range) = before else { return Ok(true) };
        let old = *prior.list(range)?.get(row as usize).ok_or(Error::InvalidReference)?;
        let new = self.row(node, items, at, scope)?;
        let old = match self.prior {
            Some(prior) => prior.transfer(old, &mut self.state.arena, 0)?,
            None => old,
        };
        scope.truncate(node.locals as usize);
        scope.extend_from_slice(&[old, Value::Int(i64::from(row))]);
        let old = self.key(node, old, scope)?;
        self.values().equivalent(old, new)
    }

    pub(super) fn items(&mut self, mut items: Value) -> Result<(Value, u32)> {
        if matches!(items, Value::Record(_)) {
            self.budget
                .charge(crate::builtins::cost(self.values(), 111, &[items])?)?;
            items = crate::builtin_table::call(
                &self.doc.constants,
                &mut self.state.arena,
                111,
                &[items],
            )?;
        }
        let count = match items {
            Value::List(range) => range.count,
            other => self.values().integer(other).unwrap_or(0).clamp(0, 100_000) as u32,
        };
        Ok((items, count))
    }

    pub(super) fn build_rows(
        &mut self,
        id: u32,
        node: Node,
        items: Value,
        scope: &mut Vec<Value>,
        depth: usize,
    ) -> Result<()> {
        let (items, count) = self.ordered_items(id, node, items, scope)?;
        let instance = &self.state.instances[id as usize];
        let window = if !self.state.search_row && self.in_list(id) {
            let key = instance.identity;
            let requested = self.windows.remove(&key).unwrap_or_default();
            let window = match requested.before {
                Some(before) => self.follow(id, node, items, scope, requested, before, count)?,
                None => requested.clamp(count),
            };
            let is_edited_in_place = self.state.is_edited_in_place(&self.doc.constants, items)?;
            self.state.lists.insert(
                key,
                List {
                    count,
                    window: window.clone(),
                    instance: id,
                    items,
                    seen: None,
                    patched: None,
                    pending_edit: None,
                    pending_touched: None,
                    is_edited_in_place,
                },
            );
            window
        } else {
            Window {
                range: 0..count,
                ..Window::default()
            }
        };
        let saved = scope.len();
        if (node.locals as usize) >= saved {
            let built = self.add_rows(id, node, items, scope, depth, window.indices());
            scope.truncate(saved);
            built
        } else {
            let mut inner = scope[..node.locals as usize].to_vec();
            self.add_rows(id, node, items, &mut inner, depth, window.indices())
        }
    }

    pub(super) fn add_rows(
        &mut self,
        list: u32,
        node: Node,
        items: Value,
        scope: &mut Vec<Value>,
        depth: usize,
        rows: impl Iterator<Item = u32>,
    ) -> Result<()> {
        let index = self.state.instances[list as usize].node;
        let children = node
            .children
            .slice(&self.doc.tree.children)
            .ok_or(Error::InvalidReference)?;
        for i in rows {
            self.state.reads.clear();
            let key = self.row(node, items, i, scope)?;
            self.state.dependencies.require_rebuild(&self.state.reads);
            let row = self.add(index, 19, Some(list), scope, Some((i, key)))?;
            if self.hosts.leased_lists.contains(&index.0) {
                if let Some(host) = self.hosts.environment.as_ref().and_then(|env| env.library_host.as_ref()) {
                    host.prepare_row(index.0, self.state.instances[row as usize].identity.0, key, scope[node.locals as usize], self.values())?;
                }
            }
            if self.keep_row(row, scope)? {
                continue;
            }
            for &child in children {
                self.build(child, Some(row), scope, depth + 1)?;
            }
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(crate) fn is_only_lazy_list(&self, id: InstanceId) -> bool {
        self.frame.lists.len() == 1 && self.frame.lists.contains_key(&id)
    }

    pub(crate) fn translation(&self, key: &str) -> Option<&str> {
        self.hosts.environment.as_deref()?.translation(key)
    }

    pub fn lazy_rows(&self, id: InstanceId) -> Option<(u32, Range<u32>)> {
        self.frame
            .lists
            .get(&id)
            .map(|l| (l.count, l.window.range.clone()))
    }

    pub(crate) fn builds_rows_later(&self, id: InstanceId, at_end: bool) -> bool {
        (!self.loads_more || at_end)
            && self.list_node(id).is_some_and(|node| {
                !self.has_appearance || !self.document.tree.holds(NodeId(node), |key| matches!(key, 267 | 268))
            })
    }

    pub fn retained_rows(&self, id: InstanceId) -> Option<&[u32]> {
        self.frame
            .lists
            .get(&id)
            .map(|l| l.window.retained.as_slice())
    }

    pub fn lease_lists(&mut self, nodes: Vec<u32>) -> Result<()> {
        if self.trust != crate::model::Trust::App || nodes.iter().any(|&n| self.document.tree.node(crate::model::NodeId(n)).is_none_or(|node| node.kind != 16)) {
            return Err(Error::InvalidReference);
        }
        if let Some(host) = self.hosts.environment.as_ref().and_then(|env| env.library_host.as_ref()) {
            for (at, instance) in self.instances().iter().enumerate() {
                let Some(key) = instance.row_key else { continue };
                if instance.kind != 19 || !nodes.contains(&instance.node.0) || self.hosts.leased_lists.contains(&instance.node.0) { continue; }
                let locals = self.instance_locals(at as u32).ok_or(Error::InvalidReference)?;
                let item = locals.get(locals.len().checked_sub(2).ok_or(Error::InvalidReference)?).ok_or(Error::InvalidReference)?;
                host.prepare_row(instance.node.0, instance.identity.0, key, *item, self.values())?;
            }
        }
        self.hosts.leased_lists = nodes;
        Ok(())
    }

    pub fn with_row_keys<R>(
        &mut self,
        id: InstanceId,
        range: Range<u32>,
        visit: impl FnOnce(Values<'_>, &[Value]) -> R,
    ) -> Result<R> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        if range.start > range.end || range.end > list.count {
            return Err(Error::InvalidReference);
        }
        let items = list.items;
        let instance = &self.frame.instances[list.instance as usize];
        let node = *self
            .document
            .tree
            .node(instance.node)
            .ok_or(Error::InvalidReference)?;
        let mut scope = instance
            .locals
            .slice(&self.frame.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            let mut keys = Vec::with_capacity(range.len());
            for i in range {
                turn.state.reads.clear();
                keys.push(turn.row(node, items, i, &mut scope)?);
            }
            Ok(visit(turn.values(), &keys))
        });
        self.frame.arena.rewind(mark);
        result
    }

    pub(super) fn with_turn<R>(
        &mut self,
        work: impl FnOnce(&mut Turn<'_, '_>) -> Result<R>,
    ) -> Result<R> {
        let mut turn = Turn {
            ids: Identities::new(1),
            windows: HashMap::new(),
            animation_ms: 0,
            action_steps: 0,
            handler_depth: 0,
            exclusive: None,
            prior: None,
            target: None,
            before: None,
            patched: None,
            doc: &self.document,
            hosts: &self.hosts,
            trust: self.trust,
            state: &mut self.frame,
            budget: Budget::for_trust(self.trust),
        };
        work(&mut turn)
    }
}
