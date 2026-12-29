use super::*;

pub(super) struct Watch {
    pub instance: u32,
    pub property: usize,
    pub action: ActionId,
    pub dependency: Option<SlotId>,
}

pub(super) type Prior = HashMap<(InstanceId, usize), Value>;

impl Session<'_> {
    pub(crate) fn has_pending_changes(&self) -> bool {
        self.frame.deferred_changes.as_ref().is_some_and(|prior| !prior.is_empty())
    }

    pub fn project_changes(&mut self, rows: &[HostRows]) -> Result<()> {
        self.project_list_changes(rows, None)
    }

    pub(crate) fn project_list_changes(&mut self, rows: &[HostRows], only: Option<InstanceId>) -> Result<()> {
        self.projects_changes = true;
        let mut events = Vec::new();
        if self.has_pending_changes() {
            events.push(Event::Refresh);
        }
        if !rows.is_empty() {
            let mut lists = HashMap::with_capacity(self.frame.lists.len());
            for (&id, list) in &self.frame.lists {
                if only.is_some_and(|wanted| wanted != id) { continue; }
                let node = self.frame.instances[list.instance as usize].node.0;
                lists.entry(node).and_modify(|entry| *entry = None).or_insert(Some((id, &list.window)));
            }
            for row in rows {
                let Some(Some((id, window))) = lists.remove(&row.node) else { continue };
                if window.range != row.range || window.retained != row.retained {
                    events.push(Event::RowsWith(id, row.range.clone(), &row.retained));
                }
            }
        }
        self.step(&events)
    }

    pub fn finish_project_changes(&mut self) -> Result<()> {
        let result = self.project_changes(&[]);
        self.projects_changes = false;
        result
    }

    pub fn cancel_project_changes(&mut self) {
        self.projects_changes = false;
        self.frame.deferred_changes = None;
    }

    pub(crate) fn step_measured(&mut self, events: &[Event<'_>]) -> Result<()> {
        if self.keeps_measured { return self.step(events) }
        let projects = std::mem::take(&mut self.projects_changes);
        let result = self.step(events);
        self.projects_changes = projects;
        result
    }
}

#[inline(always)]
pub(super) fn same_handle(a: Value, b: Value) -> bool {
    if let (Value::Record(x), Value::Record(y)) = (a, b) {
        return x == y;
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::List(x), Value::List(y)) => x == y,
        (Value::Spans(x), Value::Spans(y)) => x == y,
        _ => false,
    }
}

#[inline(always)]
fn eq_records_4(a: &[Value; 4], b: &[Value; 4]) -> bool {
    matches!(
        (a, b),
        (
            [Value::Record(a0), Value::Record(a1), Value::Record(a2), Value::Record(a3)],
            [Value::Record(b0), Value::Record(b1), Value::Record(b2), Value::Record(b3)],
        ) if (a0 == b0) & (a1 == b1) & (a2 == b2) & (a3 == b3)
    )
}

pub(super) fn matching_prefix(a: &[Value], b: &[Value]) -> usize {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let (ca, _) = a.as_chunks::<4>();
    let (cb, _) = b.as_chunks::<4>();
    let mut k = 0;
    while k < ca.len() && eq_records_4(&ca[k], &cb[k]) {
        k += 1;
    }
    let mut i = k * 4;
    while i < n && same_handle(a[i], b[i]) {
        i += 1;
    }
    i
}

pub(super) fn matching_suffix(a: &[Value], b: &[Value]) -> usize {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let (_, ca) = a.as_rchunks::<4>();
    let (_, cb) = b.as_rchunks::<4>();
    let mut k = ca.len();
    while k > 0 && eq_records_4(&ca[k - 1], &cb[k - 1]) {
        k -= 1;
    }
    let mut end = n - (ca.len() - k) * 4;
    while end > 0 && same_handle(a[end - 1], b[end - 1]) {
        end -= 1;
    }
    n - end
}

pub(super) fn identical(values: Values<'_>, a: Value, b: Value, remaining: &mut usize) -> Option<bool> {
    compare(values, a, values, b, remaining)
}

pub(super) fn first_diff(
    values: Values<'_>,
    a: &[Value],
    b: &[Value],
    remaining: &mut usize,
) -> Option<Option<usize>> {
    let n = a.len().min(b.len());
    if std::ptr::eq(a.as_ptr(), b.as_ptr()) {
        return match remaining.checked_sub(n) {
            Some(left) => {
                *remaining = left;
                Some(None)
            }
            None => {
                *remaining = 0;
                None
            }
        };
    }
    let mut i = 0;
    while i < n {
        let limit = n.min(i.saturating_add(*remaining));
        let matched = matching_prefix(&a[i..limit], &b[i..limit]);
        *remaining -= matched;
        i += matched;
        if i == n {
            return Some(None);
        }
        if *remaining == 0 {
            return None;
        }
        if !compare(values, a[i], values, b[i], remaining)? {
            return Some(Some(i));
        }
        i += 1;
    }
    Some(None)
}

fn compare(values: Values<'_>, a: Value, prior: Values<'_>, b: Value, remaining: &mut usize) -> Option<bool> {
    *remaining = remaining.checked_sub(1)?;
    let shared = std::ptr::eq(values.arena, prior.arena);
    if shared && same_handle(a, b) {
        return Some(true);
    }
    Some(match (a, b) {
        (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
        (Value::String(x), Value::String(y)) if !shared || x != y => {
            let (x, y) = (values.string(x).ok()?, prior.string(y).ok()?);
            if x.len() != y.len() {
                return Some(false);
            }
            *remaining = remaining.checked_sub(x.len())?;
            x == y
        }
        (Value::List(x), Value::List(y)) if !shared || x != y => {
            let (x, y) = (values.list(x).ok()?, prior.list(y).ok()?);
            x.len() == y.len() && all_identical(values, x, prior, y, remaining)?
        }
        (Value::Record(x), Value::Record(y)) if !shared || x != y => {
            let (x, y) = (values.record(x).ok()?, prior.record(y).ok()?);
            same_keys(values, x.0, prior, y.0, remaining)? && all_identical(values, x.1, prior, y.1, remaining)?
        }
        (Value::Spans(_), Value::Spans(_)) if !shared => false,
        _ => a == b,
    })
}

fn same_keys(
    values: Values<'_>,
    a: &[StringId],
    prior: Values<'_>,
    b: &[StringId],
    remaining: &mut usize,
) -> Option<bool> {
    let shared = std::ptr::eq(values.arena, prior.arena);
    if shared && (std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len() || a == b) {
        return Some(true);
    }
    if a.len() != b.len() {
        return Some(false);
    }
    for (&ka, &kb) in a.iter().zip(b) {
        if !shared || ka != kb {
            let (sa, sb) = (values.key(ka).ok()?, prior.key(kb).ok()?);
            *remaining = remaining.checked_sub(sa.len() + 1)?;
            if sa != sb {
                return Some(false);
            }
        }
    }
    Some(true)
}

fn all_identical(
    values: Values<'_>,
    a: &[Value],
    prior: Values<'_>,
    b: &[Value],
    remaining: &mut usize,
) -> Option<bool> {
    if std::ptr::eq(values.arena, prior.arena) {
        return first_diff(values, a, b, remaining).map(|diff| diff.is_none());
    }
    for (&a, &b) in a.iter().zip(b) {
        if !compare(values, a, prior, b, remaining)? {
            return Some(false);
        }
    }
    Some(true)
}

pub(super) fn same_property(
    values: Values<'_>,
    a: &EvaluatedProperty,
    b: &EvaluatedProperty,
    remaining: &mut usize,
) -> bool {
    property_matches(values, a, values, b, remaining)
}

fn property_matches(
    values: Values<'_>,
    a: &EvaluatedProperty,
    prior: Values<'_>,
    b: &EvaluatedProperty,
    remaining: &mut usize,
) -> bool {
    a.key == b.key
        && a.binding == b.binding
        && a.action == b.action
        && compare(values, a.value, prior, b.value, remaining).unwrap_or(false)
}

impl FrameState {
    pub(super) fn compare_tree(
        &mut self,
        prior: &mut Self,
        constants: &crate::binary::Constants<'_>,
        fresh: u64,
        places: &mut HashMap<InstanceId, usize>,
        compact: Option<u64>,
    ) {
        let values = Values {
            constants,
            arena: &self.arena,
        };
        let mut remaining = crate::values::STRING_BYTES;
        let before = if compact.is_some() { Values { constants, arena: &prior.arena } } else { values };
        let mut paint_only = true;
        let mut changed = prior.changed.take().unwrap_or_default();
        changed.clear();
        let mut same_shape = self.instances.len() == prior.instances.len()
            && self.properties.len() == prior.properties.len();
        let mut next = 0;
        let mut index = 0;
        let mut kept = self.kept.iter().peekable();
        while let Some(current) = self.instances.get(index) {
            if let Some(rows) = kept.next_if(|rows| rows.start == index) {
                debug_assert!((0..rows.count).all(|at| {
                    let (new, old) = (&self.instances[index + at], &prior.instances[rows.from + at]);
                    let new = (new.identity, new.properties.slice(&self.properties).unwrap());
                    let old = (old.identity, old.properties.slice(&prior.properties).unwrap());
                    let mut same = new.1.iter().zip(old.1).map(|(a, b)| same_property(values, a, b, &mut usize::MAX.clone()));
                    new.0 == old.0 && new.1.len() == old.1.len() && same.all(|same| same)
                }));
                same_shape &= rows.from == index;
                index += rows.count;
                next = rows.from + rows.count;
                continue;
            }
            index += 1;
            let mut old = prior.instances.get(next);
            if old.is_none_or(|old| old.identity != current.identity) {
                same_shape = false;
                if compact.is_some() { return; }
                if current.identity.0 >= fresh {
                    continue;
                }
                if places.is_empty() {
                    let rest = prior.instances.iter().enumerate().skip(next);
                    places.extend(rest.map(|(at, old)| (old.identity, at)));
                }
                let Some(&at) = places.get(&current.identity) else {
                    return;
                };
                next = at;
                old = prior.instances.get(at);
            }
            let Some(old) = old else { return };
            next += 1;
            if current.node != old.node
                || current.kind != old.kind
                || current.properties.count != old.properties.count
            {
                return;
            }
            same_shape &= current.parent == old.parent && current.row_index == old.row_index;
            if current.properties.count == 0 {
                continue;
            }
            let (Some(a), Some(b)) = (
                current.properties.slice(&self.properties),
                old.properties.slice(&prior.properties),
            ) else {
                return;
            };
            for (x, y) in a.iter().zip(b) {
                if !property_matches(values, x, before, y, &mut remaining) {
                    if changed.last() != Some(&(index as u32 - 1)) {
                        changed.push(index as u32 - 1);
                    }
                    paint_only &= !crate::layout::page::resizes(current.kind, x.key);
                    if !paint_only { break; }
                }
            }
        }
        if same_shape {
            self.paint_only = paint_only;
            if let Some(revision) = compact {
                self.compact_changes = Some((revision, changed));
            } else {
                self.changed = Some(changed);
            }
        } else if compact.is_none() {
            self.altered = Some(changed);
        }
    }

    fn observed(&self) -> Prior {
        self.watches
            .iter()
            .map(|w| {
                let i = &self.instances[w.instance as usize];
                let key = (i.identity, w.property - i.properties.start as usize);
                let first = self.deferred_changes.as_ref().and_then(|values| values.get(&key));
                (key, first.copied().unwrap_or(self.properties[w.property].value))
            })
            .collect()
    }
}

impl Turn<'_, '_> {
    pub(super) fn changes(
        &mut self,
        previous: &FrameState,
        values: Option<Values<'_>>,
    ) -> Result<()> {
        if previous.watches.is_empty() || self.state.watches.is_empty() {
            return Ok(());
        }
        let mut prior = previous.observed();
        for pass in 0..8 {
            let mut batch = Vec::new();
            for watch in &self.state.watches {
                self.budget.charge(1)?;
                let i = &self.state.instances[watch.instance as usize];
                let key = (i.identity, watch.property - i.properties.start as usize);
                let Some(&old) = prior.get(&key) else {
                    continue;
                };
                let old = if pass == 0
                    && let Some(values) = values
                {
                    values.transfer(old, &mut self.state.arena, 0)?
                } else {
                    old
                };
                let new = self.state.properties[watch.property].value;
                if std::mem::discriminant(&old) != std::mem::discriminant(&new)
                    || !self.values().equivalent(old, new)?
                {
                    if let Some(changes) = &mut self.state.deferred_changes {
                        changes.insert(key, old);
                    } else {
                        batch.push((watch.dependency, watch.instance, watch.action, new, old));
                    }
                }
            }
            if batch.is_empty() {
                break;
            }
            batch.sort_by_key(|(s, ..)| s.map(|s| s.0));
            let written = self.state.written.len();
            for (_, index, action, new, old) in batch {
                let instance = &self.state.instances[index as usize];
                self.target = Some(instance.identity);
                let mut locals = instance
                    .locals
                    .slice(&self.state.locals)
                    .ok_or(Error::InvalidReference)?
                    .to_vec();
                locals.extend_from_slice(&[new, old]);
                self.action(action, &mut locals, 0)?;
            }
            self.target = None;
            if !self.state.subscriptions.is_empty() {
                let subscriptions = std::mem::take(&mut self.state.subscriptions);
                self.sources(None, 0, false, Some((&subscriptions, None)))?;
            }
            if self.trust == Trust::App && self.update_tree(written) {
                break;
            }
            prior = self.state.observed();
            self.ids = Identities::resume(self.ids.next(), &self.state.instances, self.values(), None)?;
            self.prior = None;
            self.before = None;
            self.windows = self
                .state
                .lists
                .drain()
                .map(|(id, l)| (id, l.window.carried(l.count, l.items)))
                .collect();
            self.state.watches.clear();
            self.state.instances.clear();
            self.state.kept.clear();
            for order in self.state.orders.values_mut() {
                order.seen = false;
            }
            self.state.locals.clear();
            self.state.properties.clear();
            self.state.dependencies = Default::default();
            self.build_page()?;
        }
        Ok(())
    }

    fn update_tree(&mut self, written: usize) -> bool {
        let mut tree = std::mem::take(&mut *self.state);
        tree.trade_values(self.state);
        self.state.written = tree.written[written..].to_vec();
        let update = self.update_written(&tree);
        tree.trade_values(self.state);
        *self.state = tree;
        let Some(update) = update else { return false };
        self.state.apply(update, &self.doc.constants);
        self.state.changed = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::values::Arena;

    #[test]
    fn first_diff_matches_naive_compare_for_doubles_distinct_handles_and_budgets() {
        let constants = Constants::from_strings(vec!["id", "v"]);
        let mut arena = Arena::default();
        arena.app = true;

        let make_rec = |arena: &mut Arena, id: i64, v: f64| {
            Input::Record(&[("id", Input::Int(id)), ("v", Input::Double(v))])
                .value(&constants, arena)
                .unwrap()
        };
        let recs: Vec<Value> = (0..11).map(|i| make_rec(&mut arena, i, i as f64)).collect();
        let dup5 = make_rec(&mut arena, 5, 5.0);
        let diff9 = make_rec(&mut arena, 9, 99.0);
        let nan_a = f64::from_bits(0x7ff8_0000_0000_0001);
        let nan_b = f64::from_bits(0x7ff8_0000_0000_0002);

        let a_equal = recs.clone();
        let mut b_equal = recs.clone();
        b_equal[5] = dup5;

        let mut b_diff = recs.clone();
        b_diff[5] = dup5;
        b_diff[9] = diff9;

        let a_doubles = vec![
            Value::Double(0.0),
            Value::Double(nan_a),
            Value::Double(1.0),
            Value::Double(-0.0),
            Value::Double(nan_a),
        ];
        let b_doubles_zero = vec![
            Value::Double(-0.0),
            Value::Double(nan_a),
            Value::Double(1.0),
            Value::Double(-0.0),
            Value::Double(nan_a),
        ];
        let b_doubles_nan = vec![
            Value::Double(0.0),
            Value::Double(nan_a),
            Value::Double(1.0),
            Value::Double(-0.0),
            Value::Double(nan_b),
        ];
        let b_doubles_same = a_doubles.clone();

        let values = Values { constants: &constants, arena: &arena };
        let naive = |a: &[Value], b: &[Value], remaining: &mut usize| -> Option<Option<usize>> {
            for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
                if !compare(values, x, values, y, remaining)? {
                    return Some(Some(i));
                }
            }
            Some(None)
        };

        let cases: &[(&[Value], &[Value])] = &[
            (&a_equal, &a_equal),
            (&a_equal, &b_equal),
            (&a_equal, &b_diff),
            (&a_doubles, &b_doubles_same),
            (&a_doubles, &b_doubles_zero),
            (&a_doubles, &b_doubles_nan),
            (&recs[..0], &recs[..0]),
            (&recs[..1], &recs[..1]),
            (&recs[..3], &recs[..3]),
            (&recs[..4], &recs[..4]),
        ];

        for &(a, b) in cases {
            for budget in [0usize, 1, 2, 3, 4, 5, 6, 8, 10, 11, 15, 64, usize::MAX] {
                let mut r_fast = budget;
                let mut r_naive = budget;
                let got = first_diff(values, a, b, &mut r_fast);
                let want = naive(a, b, &mut r_naive);
                assert_eq!(got, want, "budget={budget}");
                assert_eq!(r_fast, r_naive, "remaining mismatch for budget={budget}");
            }
        }

        assert_eq!(matching_prefix(&a_equal, &b_diff), 5);
        assert_eq!(matching_suffix(&a_equal, &b_diff), 1);
        assert_eq!(matching_prefix(&a_equal, &a_equal), 11);
        assert_eq!(matching_suffix(&a_equal, &a_equal), 11);
    }
}
