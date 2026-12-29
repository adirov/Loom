use super::*;
use crate::values::{ArenaMark, Sweep};

pub(super) struct Settled {
    mark: ArenaMark,
    bytes: usize,
    sweep_at: usize,
    swept: usize,
}

impl Settled {
    pub(super) fn is_due(&self, used: usize) -> bool {
        used >= self.sweep_at
    }

    pub(super) fn mark(&self) -> ArenaMark {
        self.mark
    }

    pub(super) fn prepare(&self, old: &Arena, next: &mut Arena) {
        next.reserve_for(old, self.mark);
    }

    pub(super) fn new(arena: &Arena, mark: ArenaMark, bytes: usize) -> Self {
        Self {
            mark,
            bytes,
            sweep_at: arena.sweep_threshold(),
            swept: 0,
        }
    }
}

impl FrameState {
    pub(super) fn sweep(&mut self, mark: ArenaMark) {
        self.sweep_with(mark, false);
    }

    fn compact(&mut self, reserve: ArenaMark) {
        self.sweep_with(reserve, true);
    }

    fn sweep_with(&mut self, mark: ArenaMark, full: bool) {
        let Self {
            hovered,
            views,
            local_plan,
            orders,
            lists,
            pending,
            timers,
            effects,
            subscriptions,
            arena,
            slots,
            instances,
            properties,
            deferred_changes,
            locals,
            ..
        } = self;
        *local_plan = None;
        let mut sweep: Sweep<'_> = if full {
            arena.compact(mark)
        } else {
            arena.sweep(mark)
        };
        sweep.values(slots);
        for list in lists.values_mut() {
            list.items = sweep.value(list.items);
            for value in list.seen.iter_mut().map(|seen| &mut seen.0) {
                *value = sweep.value(*value);
            }
            for value in list.patched.iter_mut().map(|patched| &mut patched.0) {
                *value = sweep.value(*value);
            }
            for value in list.window.before.iter_mut().map(|before| &mut before.1) {
                *value = sweep.value(*value);
            }
        }
        if let Some(changes) = deferred_changes {
            for value in changes.values_mut() {
                *value = sweep.value(*value);
            }
        }
        sweep.values(locals);
        for property in properties.iter_mut() {
            property.value = sweep.value(property.value);
        }
        for key in instances.iter_mut().filter_map(|instance| instance.row_key.as_mut()) {
            *key = sweep.value(*key);
        }
        for view in views.iter_mut().chain(hovered.views()) {
            sweep.values(&mut view.locals);
        }
        for order in orders.values_mut() {
            order.sweep(&mut sweep);
        }
        pending.sweep(&mut sweep);
        timers.sweep(&mut sweep);
        for effect in effects {
            if let Effect::Await { args, .. }
            | Effect::Action { args, .. }
            | Effect::Handled { args, .. }
            | Effect::Emit { args, .. }
            | Effect::Subscribe { args, .. } = effect
            {
                sweep.values(args);
            }
        }
        for subscription in subscriptions {
            sweep.values(&mut subscription.args);
        }
    }
}

impl Session<'_> {
    pub(super) fn settle(&mut self) {
        let used = self.frame.arena.used_bytes();
        if self.trust != Trust::App || !self.settled.is_due(used) {
            return;
        }
        self.frame.sweep(self.settled.mark);
        self.calls.clear();
        let settled = &mut self.settled;
        settled.swept += used.saturating_sub(self.frame.arena.used_bytes());
        if settled.swept >= settled.bytes.max(crate::values::STATE_BYTES / 4) {
            let reserve = settled.mark;
            self.frame.compact(reserve);
            let mark = self.frame.arena.mark();
            let bytes = self.frame.arena.used_bytes();
            self.compact_at = self.frame.arena.compaction_threshold();
            self.settled = settle::Settled::new(&self.frame.arena, mark, bytes);
        } else {
            settled.sweep_at = self.frame.arena.sweep_threshold();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::DecodeProfile;
    use crate::document::decode;

    fn written(session: &Session<'_>, value: Value, out: &mut String) {
        let values = session.values();
        match value {
            Value::List(range) => {
                *out += "[";
                values.list(range).unwrap().iter().for_each(|&item| written(session, item, out));
                *out += "]";
            }
            Value::Record(id) => {
                let (keys, items) = values.record(id).unwrap();
                *out += "{";
                for (&key, &item) in keys.iter().zip(items) {
                    *out += values.string(key).unwrap();
                    written(session, item, out);
                }
                *out += "}";
            }
            other => *out += &format!("{};", values.text(other).unwrap()),
        }
    }

    fn all(session: &Session<'_>) -> String {
        let mut out = String::new();
        let frame = &session.frame;
        let properties = frame.properties.iter().map(|p| p.value);
        let keys = frame.instances.iter().filter_map(|i| i.row_key);
        let lists = frame.instances.iter().filter_map(|i| frame.lists.get(&i.identity));
        let lists = lists.flat_map(|list| [Some(list.items), list.seen.map(|seen| seen.0)]).flatten();
        let values = frame.slots.iter().chain(frame.locals.iter()).copied();
        for value in values.chain(properties).chain(keys).chain(lists) {
            written(session, value, &mut out);
        }
        out
    }

    #[test]
    fn a_page_reads_the_same_after_its_young_values_are_swept() {
        let hex = include_str!("../../tests/fixtures/kept-rows.txt").trim();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let open = || Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut swept, mut plain) = (open(), open());
        let mut dice = 11u64;
        let mut below = |limit: i64| {
            dice = dice.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (dice >> 33) as i64 % limit
        };
        let mut reclaimed = 0;
        for step in 0..400 {
            let count = plain.frame.lists.values().map(|list| list.count).max().unwrap() as i64;
            let (at, to) = (below(count), below(count));
            let (name, args) = match below(if count > 20 { 9 } else { 7 }) {
                0 | 1 => ("insert", vec![at, 100 + step]),
                2 => ("move", vec![at, to]),
                3 => ("tag", vec![at, below(4)]),
                4 => ("tone", vec![below(8)]),
                5 => ("other", vec![below(8)]),
                6 => ("again", vec![]),
                _ => ("remove", vec![at]),
            };
            let args: Vec<_> = args.into_iter().map(Input::Int).collect();
            let rows = at as u32..(at + 9).min(count) as u32;
            for session in [&mut swept, &mut plain] {
                let lists: Vec<_> = session.frame.lists.keys().copied().collect();
                for id in lists {
                    session.step(&[Event::Rows(id, rows.clone())]).unwrap();
                    session.row_edit(id).unwrap();
                }
            }
            swept.settled.sweep_at = 0;
            let before = swept.settled.swept;
            for session in [&mut swept, &mut plain] {
                session.step(&[Event::Handler(name, &args)]).unwrap();
            }
            reclaimed += usize::from(swept.settled.swept > before);
            assert_eq!(all(&swept), all(&plain), "step {step} {name}");
        }
        assert!(reclaimed > 200, "{reclaimed}");
        assert!(swept.frame.arena.used_bytes() < plain.frame.arena.used_bytes());
    }

    #[test]
    fn sweeping_preserves_incremental_dirty_tracking_and_patched_list_edits() {
        let hex = include_str!("../../tests/fixtures/kept-rows.txt").trim();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let open = || Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut swept, mut plain) = (open(), open());
        let list_id = *plain.frame.lists.keys().next().unwrap();
        let list_slot = SlotId(
            plain
                .frame
                .slots
                .iter()
                .position(|v| matches!(v, Value::List(_)))
                .unwrap() as u32,
        );

        for session in [&mut swept, &mut plain] {
            session.step(&[Event::Rows(list_id, 0..6)]).unwrap();
            session.row_edits(list_id).unwrap();
        }

        swept.settled.sweep_at = 0;
        for session in [&mut swept, &mut plain] {
            session.step(&[Event::Rows(list_id, 1..7)]).unwrap();
        }
        assert!(swept.rearranged().is_some());
        assert_eq!(swept.reused_instances(), plain.reused_instances());

        let Value::List(range) = plain.frame.slots[list_slot.0 as usize] else { panic!() };
        let item = plain.values().list(range).unwrap()[2];
        let row_key = match item {
            Value::Record(id) => {
                let (keys, items) = plain.values().record(id).unwrap();
                let pos = keys
                    .iter()
                    .position(|&k| plain.values().string(k).unwrap() == "id")
                    .unwrap();
                match items[pos] {
                    Value::Int(n) => Input::Int(n),
                    _ => panic!(),
                }
            }
            _ => panic!(),
        };

        swept.settled.sweep_at = 0;
        let patch = [ListOp::Patch {
            key: row_key,
            at: Some(2),
            fields: &[("tag", Input::Int(999))],
        }];
        for session in [&mut swept, &mut plain] {
            session
                .step(&[Event::ListOps {
                    slot: list_slot,
                    field: None,
                    generation: None,
                    ops: &patch,
                }])
                .unwrap();
        }
        assert!(swept.changed().is_some() || swept.altered().is_some());
        assert_eq!(swept.changed(), plain.changed());
        assert_eq!(swept.altered(), plain.altered());
        assert_eq!(swept.row_edits(list_id).unwrap(), plain.row_edits(list_id).unwrap());
        assert!(swept.compact_at > 0);
        assert_eq!(all(&swept), all(&plain));

        swept.settled.sweep_at = 0;
        swept.settled.swept = crate::values::STATE_BYTES;
        for session in [&mut swept, &mut plain] {
            session
                .step(&[Event::Handler("tone", &[Input::Int(7)])])
                .unwrap();
        }
        assert!(swept.changed().is_some() || swept.altered().is_some());
        assert_eq!(swept.changed(), plain.changed());
        assert_eq!(swept.altered(), plain.altered());
        assert_eq!(swept.settled.swept, 0);
        assert!(swept.compact_at > 0);
        assert_eq!(all(&swept), all(&plain));
    }
}
