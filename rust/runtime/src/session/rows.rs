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

    pub(crate) fn keep(&mut self, row: u32) {
        if !self.range.contains(&row) && let Err(at) = self.retained.binary_search(&row) {
            self.retained.insert(at, row);
        }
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

impl<'a> Turn<'a, '_> {
    fn in_list(&self, id: u32) -> bool {
        if self.hosts.environment.as_ref().is_some_and(|env| env.eager_rows) { return false; }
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
            Some(key @ (PropertyValue::Expression(_) | PropertyValue::Constant(_))) => self.item_key(node.locals, key, item, scope),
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
            let key = turn.displayed_row(parent, node, items, row, &mut scope)?;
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
            waiting.reset();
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
        let is_lazy = !self.state.search_row && self.in_list(id);
        let drop_patched = is_lazy || (node.locals as usize) + 2 > 64;
        let held_patched = if drop_patched {
            self.patched.take()
        } else {
            None
        };
        let window = if is_lazy {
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
        let saved_patched = if (node.locals as usize) < saved {
            self.patched.as_mut().map(|(_, patched)| {
                let s = patched.save_scope(0, 0);
                let keep = patched_reads::low_bits(node.locals as usize);
                patched.whole_dirty &= keep;
                patched.field_dirty &= keep;
                s
            })
        } else {
            None
        };
        let built = if (node.locals as usize) >= saved {
            let res = self.add_rows(id, node, items, scope, depth, window.indices());
            scope.truncate(saved);
            res
        } else {
            let mut inner = scope[..node.locals as usize].to_vec();
            self.add_rows(id, node, items, &mut inner, depth, window.indices())
        };
        if let (Some((_, patched)), Some(s)) = (self.patched.as_mut(), saved_patched) {
            patched.restore_scope(s);
        }
        if let Some(p) = held_patched {
            self.patched = Some(p);
        }
        built
    }

    fn refresh_keys(&self, node: Node) -> Option<&'a FrameState> {
        use crate::document::Instruction;
        let old = self.before.filter(|old| old.refreshing)?;
        let props = node.properties.slice(&self.doc.tree.properties)?;
        let property = |key| props.iter().find(|p| p.key == key).map(|p| p.value);
        match property(39)? {
            PropertyValue::Binding(_) => (),
            PropertyValue::Expression(id) if matches!(kept_rows::Uses::code(self.doc, id).ok()?, [Instruction::Slot(_)]) => (),
            _ => return None,
        }
        let PropertyValue::Expression(id) = property(40)? else { return None };
        let code = kept_rows::Uses::code(self.doc, id).ok()?;
        code.iter().all(|op| match op {
            Instruction::Local(at) => *at == node.locals,
            Instruction::Push(_) | Instruction::Field(_) | Instruction::Concat(_) => true,
            _ => false,
        }).then_some(old.frame)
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
        let parent = self.state.instances[list as usize].identity;
        let old = self.refresh_keys(node);
        for i in rows {
            self.state.reads.clear();
            let key = if let Some(frame) = old
                && let Some(row) = self.ids.upcoming().and_then(|at| frame.instances.get(at))
                && row.node == index && row.row_index == Some(i)
                && row.parent.is_some_and(|at| frame.instances[at as usize].identity == parent)
                && let Some(key) = row.row_key
            {
                self.place(node, items, i, scope)?;
                self.import_old(key)?
            } else {
                self.displayed_row(parent, node, items, i, scope)?
            };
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
            let before = self.state.evaluations;
            if let Some((_, patched)) = self.patched.as_ref()
                && self.ids.found_origin() != Some(patched.old_start as usize)
            {
                self.build_patched_row_children(index, node, row, i, children, scope, depth)?;
            } else {
                for &child in children {
                    self.build(child, Some(row), scope, depth + 1)?;
                }
            }
            if before != self.state.evaluations {
                self.state.row_updates = self.state.row_updates.wrapping_add(1);
            }
        }
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn build_patched_row_children(
        &mut self,
        index: NodeId,
        node: Node,
        row: u32,
        i: u32,
        children: &[NodeId],
        scope: &mut Vec<Value>,
        depth: usize,
    ) -> Result<()> {
        let old_row = self.ids.found_origin();
        let (p_start, p_end) = {
            let p = &self.patched.as_ref().unwrap().1;
            (p.old_start as usize, p.old_end as usize)
        };
        if old_row == Some(p_start) {
            for &child in children {
                self.build(child, Some(row), scope, depth + 1)?;
            }
            return Ok(());
        }
        let nested_match = old_row.filter(|&oi| {
            oi > p_start
                && oi < p_end
                && self.state.instances[oi].kind == 19
                && self.state.instances[oi].node == index
                && self.state.instances[oi].locals.count as usize == scope.len()
                && (node.locals as usize) + 2 <= 64
        });
        if let Some(old_row_inst) = nested_match {
            let inside = |inst: &&Instance| {
                inst.parent.is_some_and(|parent| parent as usize >= old_row_inst)
            };
            let old_row_end = old_row_inst
                + 1
                + self.state.instances[old_row_inst + 1..p_end]
                    .iter()
                    .take_while(inside)
                    .count();
            let item_local = node.locals as usize;
            let ord_local = item_local + 1;
            let old_inst = self.state.instances[old_row_inst];
            let old_item = self.state.locals[old_inst.locals.start as usize + item_local];
            let new_item = scope[item_local];
            let ord_same = old_inst.row_index == Some(i);
            let saved = self.patched.as_mut().unwrap().1.save_scope(item_local, 2);
            if new_item == old_item {
                self.patched.as_mut().unwrap().1.set_clean(item_local);
            } else if matches!((old_item, new_item), (Value::Record(_), Value::Record(_))) {
                let values = Values {
                    constants: &self.doc.constants,
                    arena: &self.state.arena,
                };
                let (reads, patched) = self.patched.as_mut().unwrap();
                match patched_reads::diff_record_fields_into(
                    reads,
                    values,
                    old_item,
                    new_item,
                    patched,
                )? {
                    Some((false, _, _)) => patched.set_clean(item_local),
                    Some((true, ws, wl)) => patched.set_field(item_local, (ws, wl)),
                    None => patched.set_whole(item_local),
                }
            } else {
                let mut rem = crate::values::STRING_BYTES;
                let same =
                    changes::identical(self.values(), old_item, new_item, &mut rem) == Some(true);
                let patched = &mut self.patched.as_mut().unwrap().1;
                if same {
                    patched.set_clean(item_local);
                } else {
                    patched.set_whole(item_local);
                }
            }
            {
                let patched = &mut self.patched.as_mut().unwrap().1;
                if ord_same {
                    patched.set_clean(ord_local);
                } else {
                    patched.set_whole(ord_local);
                }
                patched.old_start = old_row_inst as u32;
                patched.old_end = old_row_end as u32;
            }
            let mut res = Ok(());
            for &child in children {
                if let Err(err) = self.build(child, Some(row), scope, depth + 1) {
                    res = Err(err);
                    break;
                }
            }
            self.patched.as_mut().unwrap().1.restore_scope(saved);
            return res;
        }
        let held = self.patched.take();
        let mut res = Ok(());
        for &child in children {
            if let Err(err) = self.build(child, Some(row), scope, depth + 1) {
                res = Err(err);
                break;
            }
        }
        self.patched = held;
        res
    }
}

impl Session<'_> {
    pub(crate) fn is_only_lazy_list(&self, id: InstanceId) -> bool {
        self.frame.lists.len() == 1 && self.frame.lists.contains_key(&id)
    }

    pub(crate) fn translated_text(&self, key: &str) -> Option<String> {
        self.hosts.environment.as_deref()?.translated_text(key)
    }

    pub(crate) fn translation(&self, key: &str) -> Option<&str> {
        self.hosts.environment.as_deref()?.translation(key)
    }

    pub fn lazy_items(&self, node: u32) -> Option<Value> {
        let mut lists = self.frame.lists.values().filter(|list| {
            self.frame.instances.get(list.instance as usize).is_some_and(|item| item.node.0 == node)
        });
        let items = lists.next()?.items;
        lists.next().is_none().then_some(items)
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
