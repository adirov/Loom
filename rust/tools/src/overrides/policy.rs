//! Port of `Sources/LoomUI/Portable/OverrideReconciliationPolicy.swift`: what to do with a screen override
//! when the screen it changes has moved on. Pure: the stored record, the hash of the file and the new base
//! are arguments.

use super::merge::{self, MergeResult};
use super::record::{Base, Date, MAX_REASON, OverrideRecord, State, bounded, sha256_text};

pub const MAX_OVERRIDES: usize = 64;
pub const SOURCE_UNAVAILABLE: &str = "the new screen's source is not available yet";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Current,
    Reapplied,
    Pending(String),
    Failed(String),
    Skipped(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Candidate {
    Apply(String),
    Pending(String),
}

#[derive(Clone, Debug)]
pub struct ReconciliationPolicy {
    pub stored: Option<OverrideRecord>,
    pub hash: String,
}

impl ReconciliationPolicy {
    pub fn new(stored: Option<OverrideRecord>, hash: &str) -> Self {
        Self {
            stored,
            hash: hash.to_owned(),
        }
    }

    fn record(&self) -> Option<&OverrideRecord> {
        self.stored
            .as_ref()
            .filter(|stored| stored.source == self.hash)
    }

    /// The answer when the stored record already settles the screen; `None` when work is needed.
    pub fn outcome(&self, current: &Base) -> Option<Outcome> {
        let record = self.record()?;
        if record.state == State::Failed {
            return Some(Outcome::Failed(record.reason.clone()));
        }
        if record.state.is_active()
            && record
                .base
                .as_ref()
                .is_some_and(|base| base.is_same_screen(current))
        {
            return Some(Outcome::Current);
        }
        None
    }

    pub fn candidate(&self, text: &str, new_base: &str) -> Candidate {
        let unknown =
            || Candidate::Pending("the change's base is unknown, so it can't be merged".into());
        let Some(record) = self.record() else {
            return unknown();
        };
        if record.base.is_none() || record.base_source.is_empty() {
            return unknown();
        }
        if record.base_source == sha256_text(new_base) {
            return Candidate::Apply(text.to_owned());
        }
        let Some(old_base) = merge::reverse(&record.diff, text) else {
            return unknown();
        };
        if sha256_text(&old_base) != record.base_source {
            return unknown();
        }
        match merge::merge(&old_base, text, new_base) {
            MergeResult::Merged(merged) => Candidate::Apply(merged),
            MergeResult::Conflict(count) => {
                let parts = if count == 1 {
                    "1 part".to_owned()
                } else {
                    format!("{count} parts")
                };
                Candidate::Pending(format!(
                    "the change conflicts with {parts} of the new screen"
                ))
            }
            MergeResult::TooDifferent => {
                Candidate::Pending("the new screen is too different to merge the change".into())
            }
        }
    }

    /// The record to store for a change that waits; `None` when the stored one already says so.
    pub fn pending_record(&self, id: &str, reason: &str, at: Date) -> Option<OverrideRecord> {
        let mut next = match self.record() {
            Some(record) => record.clone(),
            None => OverrideRecord::new(
                id,
                None,
                "",
                &self.hash,
                self.stored
                    .as_ref()
                    .map_or("", |stored| stored.request.as_str()),
                "",
                self.stored.as_ref().map_or(at, |stored| stored.created),
                at,
                State::Pending,
            ),
        };
        if let Some(stored) = &self.stored {
            if *stored == next && stored.state == State::Pending && stored.reason == reason {
                return None;
            }
        }
        next.state = State::Pending;
        next.reason = bounded(reason, MAX_REASON);
        next.updated = at;
        Some(next)
    }
}
