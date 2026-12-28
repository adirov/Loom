//! Ports of `OverrideReconciliationPolicyTests` and `OverrideWatcherPolicyTests`.

use loom_tools::overrides::{
    Base, OverrideRecord, State, merge,
    policy::{Candidate, Outcome, ReconciliationPolicy, SOURCE_UNAVAILABLE},
    record::sha256_text,
    watcher_policy::{RevisionTracker, SnapshotTracker},
};
use std::collections::{BTreeMap, BTreeSet};

fn base() -> Base {
    Base {
        flavour: "app".into(),
        build: "1".into(),
        revision: 1,
        abi: "a".into(),
        screen: "s".into(),
    }
}

const OLD: &str = "a\nb\nc";
const TEXT: &str = "A\nb\nc";

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn matching_record_and_changed_source() {
    let now = 1_000.0;
    let mut record = OverrideRecord::new(
        "s",
        Some(base()),
        &sha256_text(OLD),
        &sha256_text(TEXT),
        "edit",
        "",
        now,
        now,
        State::Reapplied,
    );
    let active = ReconciliationPolicy::new(Some(record.clone()), &record.source);
    assert_eq!(active.outcome(&base()), Some(Outcome::Current));
    assert_eq!(active.candidate(TEXT, OLD), Candidate::Apply(TEXT.into()));
    let mut changed = base();
    changed.build = "2".into();
    assert_eq!(active.outcome(&changed), None);
    record.state = State::Failed;
    record.reason = "failed".into();
    assert_eq!(
        ReconciliationPolicy::new(Some(record.clone()), &record.source).outcome(&changed),
        Some(Outcome::Failed("failed".into()))
    );

    let edit = ReconciliationPolicy::new(Some(record), &sha256_text(OLD));
    assert_eq!(edit.outcome(&base()), None);
    let pending = edit
        .pending_record("s", SOURCE_UNAVAILABLE, now)
        .expect("a pending record");
    assert!(pending.base.is_none());
    assert_eq!(pending.request, "edit");
    assert_eq!(pending.source, edit.hash);
    assert_eq!(pending.state, State::Pending);
    assert!(
        ReconciliationPolicy::new(Some(pending), &edit.hash)
            .pending_record("s", SOURCE_UNAVAILABLE, now)
            .is_none()
    );
}

#[test]
fn merge_requires_verified_base() {
    let diff = merge::unified_diff(OLD, TEXT, "s.loom", 3).expect("a diff");
    let mut record = OverrideRecord::new(
        "s",
        Some(base()),
        &sha256_text(OLD),
        &sha256_text(TEXT),
        "",
        &diff,
        1.0,
        1.0,
        State::Pending,
    );
    let policy = ReconciliationPolicy::new(Some(record.clone()), &record.source);
    assert_eq!(
        policy.candidate(TEXT, "a\nb\nC"),
        Candidate::Apply("A\nb\nC".into())
    );
    assert_eq!(
        policy.candidate(TEXT, "X\nb\nc"),
        Candidate::Pending("the change conflicts with 1 part of the new screen".into())
    );
    record.base_source = sha256_text("other");
    let mismatch = ReconciliationPolicy::new(Some(record.clone()), &record.source);
    assert_eq!(
        mismatch.candidate(TEXT, OLD),
        Candidate::Pending("the change's base is unknown, so it can't be merged".into())
    );
}

#[test]
fn revision_tracks_reloads_and_rejects_stale_versions() {
    let mut tracker = RevisionTracker::new();
    let initial = tracker.current();
    assert!(tracker.is_latest(initial));
    tracker.reload();
    assert!(!tracker.is_latest(initial));
    assert!(tracker.is_latest(tracker.current()));
    let mut wrapping = RevisionTracker::default();
    for _ in 0..3 {
        wrapping.reload();
    }
    assert_eq!(wrapping.current(), 3);
}

#[test]
fn snapshot_diffs_changed_screens_and_filters_components_warm() {
    let files =
        |name: &str, text: &str| BTreeMap::from([(name.to_owned(), text.as_bytes().to_vec())]);
    let mut tracker = SnapshotTracker::new();
    let first = files("screen.loom", "one");
    assert_eq!(tracker.changed(first.clone()), set(&["screen"]));
    assert!(tracker.changed(first).is_empty());
    assert_eq!(
        tracker.changed(files("screen.loom", "two")),
        set(&["screen"])
    );
    assert_eq!(
        tracker.changed(files("components.loom", "one")),
        set(&["screen", "components"])
    );
    assert_eq!(
        SnapshotTracker::warm_ids(&set(&["screen", "components"])),
        set(&["screen"])
    );
}
