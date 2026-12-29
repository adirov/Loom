use crate::runtime::Snapshot;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Scope {
    Item,
    Group,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Change {
    session: u64,
    revision: u64,
    resources: u64,
}

impl From<&Snapshot<'_, '_>> for Change {
    fn from(s: &Snapshot<'_, '_>) -> Self {
        Self { session: s.session_id, revision: s.session.revision(), resources: s.resources }
    }
}

#[derive(Default)]
pub struct Failures {
    change: Change,
    revision: u64,
    counts: HashMap<(u64, Scope, &'static str), (u32, bool)>,
}

impl Failures {
    pub fn begin(&mut self, snapshot: &Snapshot<'_, '_>) {
        let change = Change::from(snapshot);
        if self.change != change {
            self.change = change;
            self.counts.clear();
        }
        self.revision = snapshot.revision;
    }

    pub fn finish(&mut self) {
        if !self.counts.is_empty() { self.counts.retain(|_, entry| std::mem::take(&mut entry.1)); }
    }

    pub fn note(&mut self, id: u64, scope: Scope, reason: &'static str, report: impl FnOnce(&str, &str)) {
        let key = (id, scope, reason);
        if let Some((count, seen)) = self.counts.get_mut(&key) {
            *seen = true;
            *count = count.saturating_add(1);
            return;
        }
        if self.counts.len() >= 4096 { return }
        self.counts.insert(key, (1, true));
        let (kind, recovery) = match scope {
            Scope::Item => ("item", "omit"),
            Scope::Group => ("group", "hide"),
        };
        report(
            &format!("{}@{}", self.change.session, self.revision),
            &format!("present {kind} {id}: {reason}, {recovery} until next change"),
        );
    }

    pub fn len(&self) -> usize { self.counts.len() }
    pub fn is_empty(&self) -> bool { self.counts.is_empty() }
    pub fn occurrences(&self) -> u64 { self.counts.values().map(|&(v, _)| u64::from(v)).sum() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_count_without_reporting_motion_or_raw_arguments() {
        let mut failures = Failures { change: Change { session: 4, revision: 5, resources: 6 }, revision: 8, ..Default::default() };
        let mut log = Vec::new();
        for revision in 8..11 {
            failures.revision = revision;
            failures.note(2, Scope::Group, "missing mask", |page, reason| log.push(format!("{page} {reason}")));
        }
        assert_eq!(failures.occurrences(), 3);
        assert_eq!(log, ["4@8 present group 2: missing mask, hide until next change"]);
    }
}
