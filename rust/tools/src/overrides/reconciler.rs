//! Port of `Sources/LoomUI/Portable/OverrideReconciler.swift`: after the build or the screen has moved on, each
//! stored change is kept, merged onto the new screen, or queued to be redone.
//!
//! The screen resolver, the sources of the new screens and the clock are arguments.

use super::{
    decoders::is_valid_screen_id,
    module_overrides::{Compiler, ScreenResolver},
    policy::{Candidate, MAX_OVERRIDES, Outcome, ReconciliationPolicy, SOURCE_UNAVAILABLE},
    record::{Date, MAX_REASON, OverrideRecord, State, bounded, sha256_hex},
    signing::OverrideError,
};
use std::{collections::BTreeMap, collections::BTreeSet, fs};

pub struct Reconciler<C: Compiler> {
    pub resolver: ScreenResolver<C>,
    pub base_source: Box<dyn Fn(&str) -> Option<String>>,
    pub bundled_document: Box<dyn Fn(&str) -> Option<C::Doc>>,
    pub now: Box<dyn Fn() -> Date>,
}

impl<C: Compiler> Reconciler<C> {
    pub fn new(
        resolver: ScreenResolver<C>,
        base_source: impl Fn(&str) -> Option<String> + 'static,
        bundled_document: impl Fn(&str) -> Option<C::Doc> + 'static,
        now: impl Fn() -> Date + 'static,
    ) -> Self {
        Self {
            resolver,
            base_source: Box::new(base_source),
            bundled_document: Box::new(bundled_document),
            now: Box::new(now),
        }
    }

    pub fn override_ids(&self) -> Vec<String> {
        let Some(directory) = self.resolver.directory() else {
            return Vec::new();
        };
        let names: Vec<String> = fs::read_dir(directory)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        let mut ids: Vec<String> = names
            .into_iter()
            .filter(|name| {
                name.ends_with(".loom")
                    && !super::rules::is_template(name)
                    && name != "components.loom"
            })
            .map(|name| name[..name.len() - ".loom".len()].to_owned())
            .filter(|id| is_valid_screen_id(id))
            .collect();
        ids.sort();
        ids.truncate(MAX_OVERRIDES);
        ids
    }

    pub fn needs_work(&self, id: &str) -> bool {
        let folder = &self.resolver.folder;
        if !self.resolver.tracks_versions() {
            return false;
        }
        let Some(current) = self.resolver.current_base(id) else {
            return false;
        };
        let Some(directory) = self.resolver.directory() else {
            return false;
        };
        if self.resolver.is_locked(id) {
            return false;
        }
        let Ok(data) = folder.read_source(&directory.join(format!("{id}.loom"))) else {
            return false;
        };
        let policy = ReconciliationPolicy::new(folder.record(id), &sha256_hex(&data));
        policy.outcome(&current).is_none()
    }

    pub fn stale_ids(&self, ids: Option<&BTreeSet<String>>) -> Vec<String> {
        self.override_ids()
            .into_iter()
            .filter(|id| ids.is_none_or(|ids| ids.contains(id)) && self.needs_work(id))
            .collect()
    }

    pub fn reconcile_all(&self, ids: Option<&BTreeSet<String>>) -> BTreeMap<String, Outcome> {
        let mut outcomes = BTreeMap::new();
        for id in self.override_ids() {
            if ids.is_none_or(|ids| ids.contains(&id)) {
                let outcome = self.reconcile(&id);
                outcomes.insert(id, outcome);
            }
        }
        outcomes
    }

    pub fn reconcile(&self, id: &str) -> Outcome {
        let folder = &self.resolver.folder;
        if !self.resolver.tracks_versions() {
            return Outcome::Skipped("versions are not tracked".into());
        }
        let Some(current) = self.resolver.current_base(id) else {
            return Outcome::Skipped("versions are not tracked".into());
        };
        if self.resolver.is_locked(id) {
            return Outcome::Skipped("locked screen".into());
        }
        let Some(directory) = self.resolver.directory() else {
            return Outcome::Skipped("no override folder".into());
        };
        let path = directory.join(format!("{id}.loom"));
        let Ok(data) = folder.read_source(&path) else {
            return Outcome::Skipped("no readable change".into());
        };
        if folder.rejection(&path, &data).is_some() {
            return Outcome::Skipped("the change is not signed".into());
        }
        let Ok(text) = String::from_utf8(data.clone()) else {
            return Outcome::Skipped("the change is not UTF-8".into());
        };
        let policy = ReconciliationPolicy::new(folder.record(id), &sha256_hex(&data));
        if let Some(outcome) = policy.outcome(&current) {
            return outcome;
        }
        let pending = |reason: &str| -> Outcome {
            if let Some(next) = policy.pending_record(id, reason, (self.now)()) {
                let _ = folder.write_record(&next);
            }
            Outcome::Pending(reason.to_owned())
        };
        let Some(new_base) = (self.base_source)(id) else {
            return pending(SOURCE_UNAVAILABLE);
        };
        let bundled = (self.bundled_document)(id);
        if bundled.is_none() && !self.resolver.is_module(id) {
            return pending(&format!("this app has no screen {id}"));
        }
        let candidate = match policy.candidate(&text, &new_base) {
            Candidate::Apply(source) => source,
            Candidate::Pending(reason) => return pending(&reason),
        };
        let problem = match &bundled {
            Some(bundled) => self.resolver.validate(id, &candidate, bundled),
            None => self.resolver.validate_module(id, &candidate),
        };
        if let Some(problem) = problem {
            return pending(&format!("the merged screen fails the checks: {problem}"));
        }
        if let Err(error) =
            folder.write_override(id, &candidate, "", Some(&new_base), State::Reapplied)
        {
            return pending(&format!("can't save the merged screen: {error}"));
        }
        Outcome::Reapplied
    }

    pub fn records(&self) -> Vec<OverrideRecord> {
        self.override_ids()
            .iter()
            .filter_map(|id| self.resolver.folder.record(id))
            .collect()
    }

    pub fn pending(&self) -> Vec<OverrideRecord> {
        self.records()
            .into_iter()
            .filter(|record| record.state == State::Pending)
            .collect()
    }

    pub fn previous_source(&self, id: &str) -> Option<String> {
        let directory = self.resolver.directory()?;
        if !is_valid_screen_id(id) {
            return None;
        }
        let data = self
            .resolver
            .folder
            .read_source(&directory.join(format!("{id}.loom")))
            .ok()?;
        String::from_utf8(data).ok()
    }

    pub fn mark_redo_requested(&self, id: &str) {
        let Some(mut record) = self.resolver.folder.record(id) else {
            return;
        };
        if record.state != State::Pending {
            return;
        }
        let date = (self.now)();
        record.redo_requested = Some(date);
        record.attempts += 1;
        record.updated = date;
        let _ = self.resolver.folder.write_record(&record);
    }

    pub fn mark_failed(&self, id: &str, reason: &str) -> Result<(), OverrideError> {
        let Some(mut record) = self.resolver.folder.record(id) else {
            return Err(OverrideError::new(format!(
                "{id} has no change waiting to be redone"
            )));
        };
        if record.state != State::Pending && record.state != State::Failed {
            return Err(OverrideError::new(format!(
                "{id} is {}, not waiting to be redone",
                record.state.raw_value()
            )));
        }
        record.state = State::Failed;
        let reason = if reason.is_empty() {
            "the redo did not succeed"
        } else {
            reason
        };
        record.reason = bounded(reason, MAX_REASON);
        record.updated = (self.now)();
        self.resolver.folder.write_record(&record)
    }

    pub fn retry(&self, id: &str) -> Result<(), OverrideError> {
        let Some(mut record) = self
            .resolver
            .folder
            .record(id)
            .filter(|record| record.state == State::Failed)
        else {
            return Err(OverrideError::new(format!(
                "{id} has no failed change to retry"
            )));
        };
        record.state = State::Pending;
        record.redo_requested = None;
        record.updated = (self.now)();
        self.resolver.folder.write_record(&record)
    }
}
