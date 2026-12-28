//! Port of `Sources/LoomUI/Portable/OverrideWatcherPolicy.swift`: the pure bookkeeping of the override folder watcher.

use super::rules::screen_id_of_file;
use std::collections::{BTreeMap, BTreeSet};

/// Counts reloads so a slow one that finished late can be told apart from the latest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevisionTracker {
    current: i64,
}

impl RevisionTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current(&self) -> i64 {
        self.current
    }

    pub fn reload(&mut self) {
        self.current = self.current.wrapping_add(1);
    }

    pub fn is_latest(&self, version: i64) -> bool {
        self.current == version
    }
}

/// The screens whose files changed between two listings of the override folder.
#[derive(Clone, Debug, Default)]
pub struct SnapshotTracker {
    snapshot: BTreeMap<String, Vec<u8>>,
}

impl SnapshotTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn changed(&mut self, next: BTreeMap<String, Vec<u8>>) -> BTreeSet<String> {
        let mut changed = BTreeSet::new();
        let names: BTreeSet<&String> = next.keys().chain(self.snapshot.keys()).collect();
        for name in names {
            if next.get(name) != self.snapshot.get(name) {
                if let Some(id) = screen_id_of_file(name) {
                    changed.insert(id);
                }
            }
        }
        self.snapshot = next;
        changed
    }

    pub fn warm_ids(ids: &BTreeSet<String>) -> BTreeSet<String> {
        ids.iter()
            .filter(|id| *id != "components")
            .cloned()
            .collect()
    }
}
