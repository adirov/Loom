use super::changes::identical;
use super::kept_elements::{Elements, LOCALS, UNSURE};
use super::kept_rows::Uses;
use super::*;
use crate::dependencies::Reads;
use crate::document::Instruction;

pub(super) fn read_slots(doc: &Document<'_>, value: PropertyValue, slots: &mut Vec<SlotId>) -> Result<()> {
    let mut left = Vec::new();
    match value {
        PropertyValue::Expression(expression) => left.push(expression),
        PropertyValue::Binding(slot) => slots.push(slot),
        _ => (),
    }
    let mut at = 0;
    while let Some(&expression) = left.get(at) {
        at += 1;
        for op in Uses::code(doc, expression)? {
            match *op {
                Instruction::Slot(slot) => slots.push(slot),
                Instruction::Apply(next, _) | Instruction::Each(_, next, _) if !left.contains(&next) => left.push(next),
                _ => (),
            }
        }
    }
    Ok(())
}

enum Undo {
    Property(usize, Value),
    Local(usize, Value),
    Row(u32, Option<u32>),
}

struct Splice {
    owner: u32,
    end: u32,
    with: Vec<Range<u32>>,
}

struct NewList {
    id: InstanceId,
    count: u32,
    window: rows::Window,
    items: Value,
    patched: Option<(Value, Range<usize>)>,
}

struct NewConsumer {
    instance: u32,
    property: usize,
    source: PropertyValue,
    reads: Vec<SlotId>,
}

struct Revision {
    elements: Elements,
    due: Vec<(u32, usize, Option<usize>)>,
    undo: Vec<Undo>,
    reads: Vec<(usize, Reads)>,
    consumers: Vec<NewConsumer>,
    changed: Vec<u32>,
    splices: Vec<Splice>,
    lists: Vec<NewList>,
    list_patch: Option<(InstanceId, Value, Value, Range<usize>)>,
    places: bool,
    layout: bool,
    remaining: usize,
}

#[derive(Clone, Default)]
struct Moved {
    locals: u128,
    values: Vec<(u8, Value, Option<parts::LocalChange>)>,
}

impl Moved {
    fn put(&mut self, local: usize, value: Value, old: Value, values: Values<'_>) -> Result<()> {
        let local = u8::try_from(local).map_err(|_| Error::Limit("locals"))?;
        self.locals |= 1 << local.min(LOCALS);
        self.values.push((local, value, parts::LocalChange::between(values, old, value)));
        Ok(())
    }
}

impl Revision {
    fn new(plans: &mut kept_rows::Plans) -> Self {
        Self {
            elements: plans.elements.take(),
            due: Vec::new(),
            undo: Vec::new(),
            reads: Vec::new(),
            consumers: Vec::new(),
            changed: Vec::new(),
            splices: Vec::new(),
            lists: Vec::new(),
            list_patch: None,
            places: false,
            layout: false,
            remaining: crate::values::STRING_BYTES,
        }
    }

    fn due(&self, range: Range<u32>) -> Range<usize> {
        let first = self.due.partition_point(|due| due.0 < range.start);
        first..first + self.due[first..].partition_point(|due| due.0 < range.end)
    }

    fn order(&self, range: Range<u32>, before: u32, order: &mut Vec<Range<u32>>) {
        let mut from = range.start;
        loop {
            let at = self.splices.partition_point(|splice| splice.owner < from);
            let Some(splice) = self.splices.get(at).filter(|splice| splice.owner < range.end) else { break };
            join(order, from..splice.owner + 1, before);
            for rows in &splice.with {
                if rows.start < before {
                    self.order(rows.clone(), before, order);
                } else {
                    join(order, rows.clone(), before);
                }
            }
            from = splice.end;
        }
        join(order, from..range.end, before);
    }
}

fn join(order: &mut Vec<Range<u32>>, range: Range<u32>, before: u32) {
    match order.last_mut() {
        _ if range.is_empty() => (),
        Some(last) if last.end == range.start && range.start != before => last.end = range.end,
        _ => order.push(range),
    }
}

fn outside_window_identical(
    values: Values<'_>,
    before: &[Value],
    after: &[Value],
    mut cursor: usize,
    window: &rows::Window,
    remaining: &mut usize,
) -> bool {
    let len = before.len().min(after.len());
    let win_start = (window.range.start as usize).min(len);
    let win_end = (window.range.end as usize).min(len);
    let mut ret_idx = window.retained.partition_point(|&r| (r as usize) < cursor);
    while cursor < len {
        if cursor >= win_start && cursor < win_end {
            cursor = win_end;
            continue;
        }
        while ret_idx < window.retained.len() && (window.retained[ret_idx] as usize) < cursor {
            ret_idx += 1;
        }
        if window.retained.get(ret_idx).is_some_and(|&r| r as usize == cursor) {
            cursor += 1;
            ret_idx += 1;
            continue;
        }
        let next_win = if cursor < win_start && win_start < win_end { win_start } else { len };
        let next_ret = window.retained.get(ret_idx).map_or(len, |&r| (r as usize).min(len));
        let seg_end = next_win.min(next_ret);
        if changes::first_diff(values, &before[cursor..seg_end], &after[cursor..seg_end], remaining) != Some(None) {
            return false;
        }
        cursor = seg_end;
    }
    true
}

impl Turn<'_, '_> {
    fn end_of(&self, at: u32) -> u32 {
        let inner = self.state.instances[at as usize + 1..].iter();
        at + 1 + inner.take_while(|i| i.parent.is_some_and(|parent| parent >= at)).count() as u32
    }

    fn depth_of(&self, at: u32) -> usize {
        let mut depth = 0;
        let mut above = self.state.instances[at as usize].parent;
        while let Some(parent) = above {
            let instance = &self.state.instances[parent as usize];
            depth += usize::from(instance.row_index.is_none());
            above = instance.parent;
        }
        depth
    }

    fn with_ids<T>(&mut self, ids: Identities, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let outer = std::mem::replace(&mut self.ids, ids);
        let result = work(self);
        let next = self.ids.next();
        self.ids = outer;
        self.ids.advance(next);
        result
    }

    fn revise(&mut self, revision: &mut Revision, written: &[SlotId], before: parts::Before<'_>) -> Result<bool> {
        let changes = parts::Changes::new(written, before, &self.state.slots);
        for &id in self.state.dependencies.affected_by(written).iter() {
            let consumer = self.state.dependencies.consumer(id);
            if changes.as_ref().is_none_or(|changes| changes.reaches_target(self.values(), &self.doc.program, self.state, consumer)) {
                revision.due.push((consumer.instance, consumer.property, Some(id)));
            }
        }
        if self.is_watched_change(revision) {
            return Ok(false);
        }
        self.ask_again(revision)?;
        revision.due.sort_unstable();
        revision.due.dedup();
        self.revise_all(revision, 0..self.state.instances.len() as u32, &Moved::default())
    }

    fn is_watched_change(&mut self, revision: &mut Revision) -> bool {
        (0..revision.due.len()).any(|due| {
            let (at, property, consumer) = revision.due[due];
            if self.state.properties[property].key != 276 {
                return false;
            }
            let instance = self.state.instances[at as usize];
            let offset = property - instance.properties.start as usize;
            let Some(&node) = self.doc.tree.node(instance.node) else { return true };
            let (reads, consumers) = (revision.reads.len(), revision.consumers.len());
            let value = self.revalue(revision, at, property, node, offset, consumer, None);
            revision.reads.truncate(reads);
            revision.consumers.truncate(consumers);
            !matches!(value, Ok(None))
        })
    }

    fn ask_again(&mut self, revision: &mut Revision) -> Result<()> {
        for (at, instance) in self.state.instances.iter().enumerate() {
            if instance.properties.count == 0 {
                continue;
            }
            let reads = revision.elements.reads(self.doc, instance.node)?;
            if !reads.outside {
                continue;
            }
            let first = reads.first;
            for offset in 0..instance.properties.count as usize {
                if revision.elements.properties[first + offset].slots & UNSURE != 0 {
                    let property = instance.properties.start as usize + offset;
                    revision.due.push((at as u32, property, self.state.dependencies.find(property)));
                }
            }
        }
        Ok(())
    }

    fn revise_all(&mut self, revision: &mut Revision, range: Range<u32>, moved: &Moved) -> Result<bool> {
        let mut at = range.start;
        while at < range.end {
            if moved.values.is_empty() {
                match revision.due.get(revision.due.partition_point(|due| due.0 < at)) {
                    Some(due) if due.0 < range.end => at = due.0,
                    _ => break,
                }
            }
            match self.revise_one(revision, at, moved)? {
                Some(next) => at = next,
                None => return Ok(false),
            }
        }
        Ok(true)
    }

    fn scope_of(&self, locals: TableRange) -> Result<Vec<Value>> {
        if locals.count == 0 {
            return Ok(Vec::new());
        }
        Ok(locals.slice(&self.state.locals).ok_or(Error::InvalidReference)?.to_vec())
    }

    fn put_locals(&mut self, revision: &mut Revision, at: u32, moved: &Moved) {
        let locals = self.state.instances[at as usize].locals;
        for &(local, value, _) in &moved.values {
            if u32::from(local) < locals.count {
                let place = locals.start as usize + usize::from(local);
                let old = std::mem::replace(&mut self.state.locals[place], value);
                revision.undo.push(Undo::Local(place, old));
            }
        }
    }

    fn revise_one(&mut self, revision: &mut Revision, at: u32, moved: &Moved) -> Result<Option<u32>> {
        let instance = self.state.instances[at as usize];
        let node = *self.doc.tree.node(instance.node).ok_or(Error::InvalidReference)?;
        if matches!(instance.kind, 16 | 28) && u32::from(node.locals) < instance.locals.count {
            return Ok(None);
        }
        let moves = !moved.values.is_empty();
        if moves {
            self.put_locals(revision, at, moved);
        }
        if instance.properties.count == 0 {
            return Ok(Some(at + 1));
        }
        let mut due = revision.due(at..at + 1);
        let reads_moved = moves && revision.elements.reads(self.doc, instance.node)?.locals & moved.locals != 0;
        if due.is_empty() && !reads_moved {
            return Ok(Some(at + 1));
        }
        match node.kind {
            28 => self.revise_scope(revision, at, node, moved, due),
            16 => self.revise_list(revision, at, node, moved, due),
            kind => {
                let start = instance.properties.start as usize;
                let mut flips = false;
                for offset in 0..instance.properties.count as usize {
                    if let Some(consumer) = self.is_due(revision, instance.node, start, offset, moved, &mut due)?
                        && let Some((old, new)) = self.revalue(revision, at, start + offset, node, offset, consumer, None)?
                    {
                        match self.state.properties[start + offset].key {
                            276 => return Ok(None),
                            38 if kind == 15 => flips = self.values().truth(old)? != self.values().truth(new)?,
                            _ => (),
                        }
                    }
                }
                if flips { self.flip(revision, at, node) } else { Ok(Some(at + 1)) }
            }
        }
    }

    fn is_due(
        &self,
        revision: &mut Revision,
        node: NodeId,
        start: usize,
        offset: usize,
        moved: &Moved,
        due: &mut Range<usize>,
    ) -> Result<Option<Option<usize>>> {
        let property = start + offset;
        while due.start < due.end && revision.due[due.start].1 < property {
            due.start += 1;
        }
        if due.start < due.end && revision.due[due.start].1 == property {
            return Ok(Some(revision.due[due.start].2));
        }
        let first = revision.elements.reads(self.doc, node)?.first;
        let affected = revision.elements.properties[first + offset].locals & moved.locals;
        if affected == 0 { return Ok(None); }
        if affected & (1 << LOCALS) == 0 {
            let node = self.doc.tree.node(node).ok_or(Error::InvalidReference)?;
            let props = node.properties.slice(&self.doc.tree.properties).ok_or(Error::InvalidReference)?;
            if let Some(PropertyValue::Expression(expr)) = props.get(offset).map(|p| p.value) {
                let mut required = affected;
                for (local, _, fields) in &moved.values {
                    let bit = 1 << (*local).min(LOCALS);
                    if affected & bit == 0 { continue; }
                    let Some(change) = fields else { break };
                    if change.reaches(self.doc, self.values(), expr, *local, &mut revision.remaining) { break; }
                    required &= !bit;
                }
                if required == 0 { return Ok(None); }
            }
        }
        Ok(Some(self.state.dependencies.find(property)))
    }

    #[allow(clippy::too_many_arguments)]
    fn revalue(
        &mut self,
        revision: &mut Revision,
        at: u32,
        property: usize,
        node: Node,
        offset: usize,
        consumer: Option<usize>,
        scope: Option<&[Value]>,
    ) -> Result<Option<(Value, Value)>> {
        let properties = node.properties.slice(&self.doc.tree.properties).ok_or(Error::InvalidReference)?;
        let source = properties.get(offset).ok_or(Error::InvalidReference)?;
        self.budget.charge(1)?;
        self.state.reads.clear();
        let mark = self.state.arena.mark();
        let value = match source.value {
            PropertyValue::Expression(expression) => match scope {
                Some(scope) => self.eval(expression, scope)?,
                None => {
                    let locals = self.state.instances[at as usize].locals;
                    self.eval_scope(expression, &[], Some(locals))?
                }
            },
            PropertyValue::Binding(slot) => {
                self.state.reads.push(slot);
                *self.state.slots.get(slot.0 as usize).ok_or(Error::InvalidReference)?
            }
            _ => return Ok(None),
        };
        let scope = self.state.instances[at as usize].locals.count as usize;
        if kept_rows::is_strict(node.kind, source.key) && !kept_rows::is_only_local(&node, scope, source.key) {
            self.state.dependencies.require_rebuild(&self.state.reads);
        }
        match consumer {
            Some(id) => {
                let known = self.state.dependencies.consumer(id);
                revision.reads.extend(known.updated_reads(&mut self.state.reads).map(|reads| (id, reads)));
            }
            None if self.state.reads.is_empty() => (),
            None => revision.consumers.push(NewConsumer {
                instance: at,
                property,
                source: source.value,
                reads: self.state.reads.clone(),
            }),
        }
        let known = self.state.properties[property].value;
        let mut list_diff = None;
        let list_check = node.kind == 16
            && source.key == 39
            && !properties.iter().any(|p| p.key == 290);
        let same = if list_check
            && let (Value::List(old), Value::List(new)) = (known, value)
            && old != new
            && old.count == new.count
            && let (Ok(before), Ok(after)) = (self.values().list(old), self.values().list(new))
        {
            if let Some(left) = revision.remaining.checked_sub(1) {
                revision.remaining = left;
                match changes::first_diff(self.values(), before, after, &mut revision.remaining) {
                    Some(None) => Some(true),
                    Some(Some(diff)) => {
                        list_diff = Some((old, new, diff));
                        Some(false)
                    }
                    None => None,
                }
            } else {
                None
            }
        } else {
            identical(self.values(), known, value, &mut revision.remaining)
        };
        if same == Some(true) {
            self.state.arena.rewind_to(mark);
            return Ok(None);
        }
        self.state.properties[property].value = value;
        revision.undo.push(Undo::Property(property, known));
        let identity = self.state.instances[at as usize].identity;
        let mut patched_range = None;
        let projected = list_check
            && self.state.lists.get(&identity).is_some_and(|list| {
                let (Value::List(old), Value::List(new)) = (known, value) else { return false };
                if old.count != new.count { return false; }
                let window = &list.window;
                let all_shown = window.range.len() + window.retained.len() == list.count as usize;
                let Some((_, _, diff)) = list_diff else {
                    return all_shown;
                };
                if all_shown {
                    if known == list.items && diff < old.count as usize {
                        patched_range = Some(diff..old.count as usize);
                    }
                    return true;
                }
                let in_window = window.range.contains(&(diff as u32))
                    || window.retained.binary_search(&(diff as u32)).is_ok();
                if !in_window {
                    if known == list.items && diff < old.count as usize {
                        patched_range = Some(diff..old.count as usize);
                    }
                    return false;
                }
                let (Ok(before), Ok(after)) = (self.values().list(old), self.values().list(new)) else { return false };
                let ok = outside_window_identical(
                    self.values(),
                    before,
                    after,
                    diff + 1,
                    window,
                    &mut revision.remaining,
                );
                if known == list.items && diff < old.count as usize {
                    let end = if ok {
                        window
                            .range
                            .end
                            .max(window.retained.last().map_or(0, |&r| r + 1))
                            .min(old.count) as usize
                    } else {
                        old.count as usize
                    };
                    if diff < end {
                        patched_range = Some(diff..end);
                    }
                }
                ok
            });
        if let Some(range) = patched_range {
            revision.list_patch = Some((identity, known, value, range));
        }
        if !projected { revision.layout |= crate::layout::page::resizes(node.kind, source.key); }
        if source.key != 38 && revision.changed.last() != Some(&at) {
            revision.changed.push(at);
        }
        Ok(Some((known, value)))
    }

    fn revise_scope(
        &mut self,
        revision: &mut Revision,
        at: u32,
        node: Node,
        moved: &Moved,
        mut due: Range<usize>,
    ) -> Result<Option<u32>> {
        let instance = self.state.instances[at as usize];
        let start = instance.properties.start as usize;
        let count = instance.properties.count as usize;
        let mut scope = self.scope_of(instance.locals)?;
        let base = node.locals as usize;
        scope.resize(base, Value::Null);
        let mut inner = std::borrow::Cow::Borrowed(moved);
        for offset in 0..count {
            if let Some(consumer) = self.is_due(revision, instance.node, start, offset, &inner, &mut due)?
                && let Some((old, new)) = self.revalue(revision, at, start + offset, node, offset, consumer, Some(&scope))?
            {
                inner.to_mut().put(base + offset, new, old, self.values())?;
            }
            scope.push(self.state.properties[start + offset].value);
        }
        let std::borrow::Cow::Owned(inner) = inner else { return Ok(Some(at + 1)) };
        let end = self.end_of(at);
        Ok(self.revise_all(revision, at + 1..end, &inner)?.then_some(end))
    }

    fn flip(&mut self, revision: &mut Revision, at: u32, node: Node) -> Result<Option<u32>> {
        let end = self.end_of(at);
        let from = self.state.instances.len() as u32;
        self.state.leaving += (end - at - 1) as usize;
        let depth = self.depth_of(at);
        let mut scope = self.scope_of(self.state.instances[at as usize].locals)?;
        let condition = self.state.instances[at as usize].properties.slice(&self.state.properties);
        let condition = condition.and_then(|all| all.iter().rfind(|p| p.key == 38)).map_or(Value::Null, |p| p.value);
        self.with_ids(Identities::new(self.ids.next()), |turn| turn.build_branch(at, node, condition, &mut scope, depth))?;
        let (known, new) = self.state.instances.split_at(from as usize);
        let nodes = |all: &'_ [Instance]| all.iter().filter(|i| i.parent == Some(at)).map(|i| i.node).collect::<Vec<_>>();
        let known = nodes(&known[at as usize + 1..end as usize]);
        if nodes(new).iter().any(|node| known.contains(node)) {
            return Ok(None);
        }
        revision.splices.push(Splice { owner: at, end, with: vec![from..self.state.instances.len() as u32] });
        Ok(Some(end))
    }

    fn revise_list(
        &mut self,
        revision: &mut Revision,
        at: u32,
        node: Node,
        moved: &Moved,
        mut due: Range<usize>,
    ) -> Result<Option<u32>> {
        let instance = self.state.instances[at as usize];
        let start = instance.properties.start as usize;
        let mut follows = false;
        for offset in 0..instance.properties.count as usize {
            let Some(consumer) = self.is_due(revision, instance.node, start, offset, moved, &mut due)? else {
                continue;
            };
            let key = self.state.properties[start + offset].key;
            follows |= key == 40
                || self.revalue(revision, at, start + offset, node, offset, consumer, None)?.is_some() && key == 39;
        }
        if !follows {
            return Ok(Some(at + 1));
        }
        let end = self.end_of(at);
        let mut old = Vec::new();
        for row in at + 1..end {
            if self.state.instances[row as usize].parent == Some(at) {
                old.push(row);
            }
        }
        old.push(end);
        let row = |(place, &row): (usize, &u32)| Instance {
            parent: (place > 0).then_some(0),
            ..self.state.instances[row as usize]
        };
        let known: Vec<_> = std::iter::once(&at).chain(&old[..old.len() - 1]).enumerate().map(row).collect();
        let mut ids = Identities::resume(self.ids.next(), &known, self.values(), None)?;
        ids.assign(&known, 0, self.values())?;
        let items = self.state.properties[start..start + instance.properties.count as usize].iter().rfind(|p| p.key == 39);
        let items = items.map_or(Value::Null, |p| p.value);
        let (items, count) = self.items(items)?;
        let scope = self.scope_of(instance.locals)?;
        let depth = self.depth_of(at);
        let with = self.with_ids(ids, |turn| {
            let list = turn.state.lists.get(&instance.identity).map(|list| (list.window.clone(), (list.count, list.items)));
            let window = match list {
                Some((window, before)) => {
                    let patched = revision
                        .list_patch
                        .take()
                        .filter(|(id, base, next, _)| *id == instance.identity && *base == before.1 && *next == items)
                        .map(|(_, base, _, range)| (base, range));
                    let window = turn.follow(at, node, items, &scope, window, before, count)?;
                    revision.lists.push(NewList { id: instance.identity, count, window: window.clone(), items, patched });
                    window
                }
                None => rows::Window { range: 0..count, ..Default::default() },
            };
            turn.revise_rows(revision, at, node, items, scope, depth, &window, &old, moved)
        })?;
        let Some(with) = with else { return Ok(None) };
        let known = old.windows(2).map(|rows| rows[0]..rows[1]);
        if !with.iter().cloned().eq(known) {
            revision.splices.push(Splice { owner: at, end, with });
        }
        Ok(Some(end))
    }

    #[allow(clippy::too_many_arguments)]
    fn revise_rows(
        &mut self,
        revision: &mut Revision,
        list: u32,
        node: Node,
        items: Value,
        mut scope: Vec<Value>,
        depth: usize,
        window: &rows::Window,
        old: &[u32],
        moved: &Moved,
    ) -> Result<Option<Vec<Range<u32>>>> {
        let children = node.children.slice(&self.doc.tree.children).ok_or(Error::InvalidReference)?;
        let index = self.state.instances[list as usize].node;
        let base = node.locals as usize;
        let mut with = Vec::with_capacity(old.len());
        for place in window.indices() {
            self.state.reads.clear();
            let key = self.row(node, items, place, &mut scope)?;
            self.state.dependencies.require_rebuild(&self.state.reads);
            let row = self.add(index, 19, Some(list), &scope, Some((place, key)))?;
            let Some(known) = self.ids.found() else {
                for &child in children {
                    self.build(child, Some(row), &mut scope, depth + 1)?;
                }
                with.push(row..self.state.instances.len() as u32);
                continue;
            };
            let locals = self.state.instances[row as usize].locals.start as usize;
            self.state.instances.truncate(row as usize);
            self.state.locals.truncate(locals);
            let rows = old[known - 1]..old[known];
            let before = self.state.instances[rows.start as usize];
            if before.locals.count as usize != scope.len() {
                return Ok(None);
            }
            if before.row_index != Some(place) {
                self.state.instances[rows.start as usize].row_index = Some(place);
                revision.undo.push(Undo::Row(rows.start, before.row_index));
                revision.places = true;
            }
            let mut inner = std::borrow::Cow::Borrowed(moved);
            for local in base..scope.len() {
                let known = self.state.locals[before.locals.start as usize + local];
                if identical(self.values(), known, scope[local], &mut revision.remaining) != Some(true) {
                    inner.to_mut().put(local, scope[local], known, self.values())?;
                }
            }
            if !inner.values.is_empty() {
                self.put_locals(revision, rows.start, &inner);
            }
            if !self.revise_all(revision, rows.start + 1..rows.end, &inner)? {
                return Ok(None);
            }
            with.push(rows);
        }
        Ok(Some(with))
    }
}

impl FrameState {
    fn undo(&mut self, revision: &mut Revision) {
        for change in revision.undo.drain(..).rev() {
            match change {
                Undo::Property(at, value) => self.properties[at].value = value,
                Undo::Local(at, value) => self.locals[at] = value,
                Undo::Row(at, index) => self.instances[at as usize].row_index = index,
            }
        }
    }

    fn accept(&mut self, revision: &mut Revision, before: u32) {
        for (id, reads) in revision.reads.drain(..) {
            self.dependencies.replace(id, reads);
        }
        let scattered = !revision.consumers.is_empty();
        for mut new in revision.consumers.drain(..) {
            self.dependencies.add(new.instance, new.property, new.source, &mut new.reads);
        }
        let mut changed = std::mem::take(&mut revision.changed);
        changed.sort_unstable();
        changed.dedup();
        self.local_plan = None;
        self.rearranged = None;
        self.reused.clear();
        self.kept.clear();
        if scattered {
            self.dependencies.sort();
        }
        if revision.splices.is_empty() && !revision.places {
            self.paint_only = !revision.layout;
            self.changed = Some(changed);
            self.altered = None;
        } else {
            revision.splices.sort_unstable_by_key(|splice| splice.owner);
            let mut order = Vec::new();
            revision.order(0..before, before, &mut order);
            self.note_kept(revision, &order, before);
            if !revision.splices.is_empty() {
                let map = self.arrange(&order, order.iter().map(|range| range.len()).sum());
                changed = changed.into_iter().filter_map(|at| map.place(at)).collect();
            }
            self.changed = None;
            self.altered = Some(changed);
        }
        for new in revision.lists.drain(..) {
            if let Some(list) = self.lists.get_mut(&new.id) {
                let had_pending = list.pending_edit.take().is_some();
                if had_pending && list.seen == Some((list.items, list.count)) {
                    list.seen = None;
                }
                list.pending_touched = None;
                let next_patched = if !had_pending
                    && new.count == list.count
                    && let Some((base, range)) = new.patched
                    && base == list.items
                    && let Some((seen_base, seen_count)) = list.seen
                    && seen_count == new.count
                {
                    match list.patched.take() {
                        None if seen_base == base => Some((seen_base, range)),
                        Some((prev_base, prev_range)) if prev_base == seen_base => Some((
                            seen_base,
                            prev_range.start.min(range.start)..prev_range.end.max(range.end),
                        )),
                        _ => None,
                    }
                } else {
                    None
                };
                (list.count, list.window, list.items, list.patched) = (new.count, new.window, new.items, next_patched);
            }
        }
    }

    fn note_kept(&mut self, revision: &Revision, order: &[Range<u32>], before: u32) {
        let mut opened = vec![false; before as usize];
        let lists = self.lists.values().map(|list| list.instance).filter(|&list| list < before);
        for owner in revision.splices.iter().map(|splice| splice.owner).chain(lists) {
            let mut above = Some(owner);
            while let Some(at) = above
                && !std::mem::replace(&mut opened[at as usize], true)
            {
                above = self.instances[at as usize].parent;
            }
        }
        let mut place = 0;
        for range in order {
            let mut at = range.start;
            while range.start < before && at < range.end {
                let root = at;
                at += 1;
                if opened[root as usize] {
                    continue;
                }
                while at < range.end && self.instances[at as usize].parent.is_some_and(|parent| parent >= root) {
                    at += 1;
                }
                if at > root + 1 {
                    self.kept.push(Kept {
                        start: (place + root + 1 - range.start) as usize,
                        from: root as usize + 1,
                        count: (at - root - 1) as usize,
                        lists: false,
                    });
                }
            }
            place += range.end - range.start;
        }
    }
}

impl Session<'_> {
    #[inline(never)]
    pub(super) fn revise_tree(&mut self, next: &mut FrameState, calls: &mut crate::vm::Calls) -> Result<bool> {
        let mut written = next.written.clone();
        written.sort_unstable_by_key(|slot| slot.0);
        written.dedup();
        let mut revision = Revision::new(&mut self.plans);
        self.frame.trade_values(next);
        let marks = self.frame.marks();
        let recorded = crate::journal::count();
        let before = self.frame.instances.len() as u32;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut budget = Budget::for_trust(self.trust);
            budget.swap_calls_with(calls);
            let mut turn = Turn {
                ids: Identities::new(self.next_identity),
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
                budget,
            };
            turn.state.arena.begin_build();
            let done = turn.revise(&mut revision, &written, &|slot| next.slots.get(slot.0 as usize).copied());
            turn.budget.swap_calls_with(calls);
            match done {
                Err(Error::Limit(_)) => Ok(None),
                done => done.map(|done| done.then(|| turn.ids.next())),
            }
        }))
        .unwrap_or(Err(Error::PageFault));
        self.frame.arena.end_build();
        self.frame.leaving = 0;
        match result {
            Ok(Some(next_identity)) => {
                self.next_identity = next_identity;
                if let Some(start) = self.projected_revision.get()
                    && revision.splices.iter().any(|s| self.frame.instances[s.owner as usize].kind == 16)
                    && let Ok(keys) = Identities::resume(next_identity, &self.frame.instances[..before as usize], self.values(), self.identities.take())
                {
                    self.projected_keys.set(Some((start, keys)));
                }
                self.frame.accept(&mut revision, before);
            }
            _ => {
                crate::journal::keep(recorded);
                self.frame.undo(&mut revision);
                self.frame.return_to(marks);
                self.frame.trade_values(next);
            }
        }
        self.plans.elements.replace(revision.elements);
        result.map(|done| done.is_some())
    }

    pub(super) fn finish_revision(&mut self) -> Result<()> {
        self.frame.find_moved_rows(&self.document.constants)?;
        let edited: Vec<_> = self
            .frame
            .lists
            .iter()
            .map(|(&id, list)| Ok((id, self.frame.is_edited_in_place(&self.document.constants, list.items)?)))
            .collect::<Result<_>>()?;
        for (id, is_edited_in_place) in edited {
            if let Some(list) = self.frame.lists.get_mut(&id) {
                list.is_edited_in_place = is_edited_in_place;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::{Constants, DecodeProfile};
    use crate::document::decode;
    use crate::values::Arena;

    #[test]
    fn outside_window_identical_handles_ranges_retained_and_distinct_handles() {
        let constants = Constants::from_strings(vec!["id", "text"]);
        let mut arena = Arena::default();
        arena.app = true;
        let make = |arena: &mut Arena, id: i64, text: &str| {
            Input::Record(&[("id", Input::Int(id)), ("text", Input::Text(text))])
                .value(&constants, arena)
                .unwrap()
        };
        let base: Vec<Value> = (0..12).map(|i| make(&mut arena, i, "same")).collect();
        let dup_out = make(&mut arena, 1, "same");
        let changed_in_win = make(&mut arena, 6, "changed");
        let changed_retained = make(&mut arena, 2, "changed");
        let changed_out = make(&mut arena, 10, "changed");
        let values = Values { constants: &constants, arena: &arena };

        let window = rows::Window {
            range: 5..9,
            retained: vec![2, 11],
            before: None,
        };

        let mut after_in = base.clone();
        after_in[1] = dup_out;
        after_in[2] = changed_retained;
        after_in[6] = changed_in_win;
        let mut rem = 1024;
        assert!(outside_window_identical(values, &base, &after_in, 0, &window, &mut rem));
        assert!(outside_window_identical(values, &base, &after_in, 7, &window, &mut rem));

        let mut after_out = after_in.clone();
        after_out[10] = changed_out;
        let mut rem = 1024;
        assert!(!outside_window_identical(values, &base, &after_out, 0, &window, &mut rem));
        assert!(!outside_window_identical(values, &base, &after_out, 7, &window, &mut rem));

        let empty_range_window = rows::Window {
            range: 0..0,
            retained: vec![2, 6],
            before: None,
        };
        let mut after_ret_only = base.clone();
        after_ret_only[2] = changed_retained;
        after_ret_only[6] = changed_in_win;
        let mut rem = 1024;
        assert!(outside_window_identical(values, &base, &after_ret_only, 0, &empty_range_window, &mut rem));

        let mut zero_rem = 0;
        assert!(!outside_window_identical(values, &base, &after_in, 0, &window, &mut zero_rem));
    }

    #[test]
    fn revised_list_preserves_and_invalidates_patched_range_for_row_edits() {
        let hex = include_str!("../../tests/fixtures/kept-rows.txt").trim();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let list_ids: Vec<InstanceId> = session.frame.lists.keys().copied().collect();
        let list_id = list_ids[0];
        let list_slot = SlotId(
            session
                .frame
                .slots
                .iter()
                .position(|v| matches!(v, Value::List(_)))
                .unwrap() as u32,
        );
        let total = session.frame.lists[&list_id].count;
        assert!(total >= 12);

        let win_start = total - 5;
        for &id in &list_ids {
            session.step(&[Event::RowsWith(id, win_start..total, &[1])]).unwrap();
            session.row_edits(id).unwrap();
        }

        let key_at = |session: &Session<'_>, idx: usize| -> i64 {
            let Value::List(range) = session.frame.slots[list_slot.0 as usize] else { panic!() };
            let Value::Record(rec) = session.values().list(range).unwrap()[idx] else { panic!() };
            let (keys, vals) = session.values().record(rec).unwrap();
            let pos = keys.iter().position(|&k| session.values().string(k).unwrap() == "id").unwrap();
            let Value::Int(id) = vals[pos] else { panic!() };
            id
        };

        let in_idx = (win_start + 2) as usize;
        let in_key = key_at(&session, in_idx);
        let patch_a = [("extra", Input::Int(701))];
        let op_a = [ListOp::Patch { key: Input::Int(in_key), fields: &patch_a, at: Some(in_idx) }];
        session
            .step(&[
                Event::Animate(loom_motion::Curve::named("easeOut", 0.25, 0.0)),
                Event::ListOps { slot: list_slot, field: None, generation: None, ops: &op_a },
            ])
            .unwrap();
        assert!(session.frame.paint_only);
        assert_eq!(
            session.frame.lists[&list_id].patched.as_ref().map(|(_, r)| r.clone()),
            Some(in_idx..total as usize)
        );

        let in_idx2 = (win_start + 3) as usize;
        let in_key2 = key_at(&session, in_idx2);
        let patch_b = [("tag", Input::Int(702))];
        let op_b = [ListOp::Patch { key: Input::Int(in_key2), fields: &patch_b, at: Some(in_idx2) }];
        session
            .step(&[
                Event::Animate(loom_motion::Curve::named("easeOut", 0.25, 0.0)),
                Event::ListOps { slot: list_slot, field: None, generation: None, ops: &op_b },
            ])
            .unwrap();
        assert!(session.frame.lists[&list_id].patched.is_some());
        let edits = session.row_edits(list_id).unwrap().unwrap();
        assert_eq!(edits.1, Edit { start: in_idx, old_end: in_idx2 + 1, new_end: in_idx2 + 1 });

        let out_idx = 3usize;
        let out_key = key_at(&session, out_idx);
        let patch_out = [("extra", Input::Int(703))];
        let op_out = [ListOp::Patch { key: Input::Int(out_key), fields: &patch_out, at: Some(out_idx) }];
        session
            .step(&[
                Event::Animate(loom_motion::Curve::named("easeOut", 0.25, 0.0)),
                Event::ListOps { slot: list_slot, field: None, generation: None, ops: &op_out },
            ])
            .unwrap();
        assert!(!session.frame.paint_only);
        let edits = session.row_edits(list_id).unwrap().unwrap();
        assert_eq!(edits.0, Edit { start: out_idx, old_end: out_idx + 1, new_end: out_idx + 1 });
        assert_eq!(edits.1, Edit { start: out_idx, old_end: out_idx + 1, new_end: out_idx + 1 });

        let inserted = [("id", Input::Int(999_999)), ("tag", Input::Int(704))];
        let op_ins = [ListOp::Insert { at: total as i64, record: Input::Record(&inserted) }];
        session
            .step(&[
                Event::Animate(loom_motion::Curve::named("easeOut", 0.25, 0.0)),
                Event::ListOps { slot: list_slot, field: None, generation: None, ops: &op_ins },
            ])
            .unwrap();
        assert!(session.frame.lists[&list_id].patched.is_none());
        let edits = session.row_edits(list_id).unwrap().unwrap();
        assert_eq!(
            edits.1,
            Edit { start: total as usize, old_end: total as usize, new_end: total as usize + 1 }
        );
    }
}
