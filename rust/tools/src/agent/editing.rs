//! The editing tools of `loomc tool`: `loom_write_screen`, `loom_edit_screen`, `loom_revert_screen`,
//! `loom_history`, `loom_undo`, `loom_redo`, `loom_goto`, `loom_version` and `loom_pending_changes`.
//!
//! Port of `Sources/LoomTools/Portable/PortableEditingTools.swift` and `EditingDirectoryHost.swift` for the
//! command line host: no editor drafts, no signing key, no module catalog and no running build whose
//! version could be recorded. The versions, the files and the clock come from `loom_tools::overrides`.

use super::{Host, Result, count, read, required};
use crate::{
    Record, Value,
    overrides::{
        Folder, History, HistoryStore, Move, State,
        decoders::is_valid_screen_id,
        history::{COMPONENTS_ID, summary},
        record::{MAX_REASON, bounded},
        rules::is_template,
    },
    protocol::{Fields, object},
};
use loom_compiler::Trust;
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_OVERRIDES: usize = 64;
const MAX_REPORTED_TEXT: usize = 64 * 1024;

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

fn failure(error: impl ToString) -> String {
    error.to_string()
}

/// `"\(error)"` of a compile failure: its place, then what is wrong.
fn described(error: &loom_compiler::CompileError) -> String {
    format!("{}:{}: {}", error.line, error.column, error.message)
}

fn record_of(value: Value) -> Record {
    match value {
        Value::Record(record) => record,
        _ => Record::empty(),
    }
}

impl Host {
    pub(super) fn store(&self) -> HistoryStore {
        HistoryStore::new(Folder::new(&self.overrides, None, false), now)
    }

    /// Why a screen can't be changed (a sensitive screen), as `LoomScreenResolver.changeRefusal` says.
    pub(super) fn refusal(&self, id: &str) -> Option<String> {
        let sensitive = self.baseline(id)?.meta.get("sensitive")?.is_truthy();
        sensitive.then(|| format!("{id} is a sensitive screen and can't be changed"))
    }

    fn bundled_source(&self, id: &str) -> Option<String> {
        self.bundled.get(id).and_then(|path| read(path))
    }

    /// What the screen shows now (or the components), `""` when there is nothing.
    fn shown(&self, id: &str) -> String {
        if id == COMPONENTS_ID {
            self.components()
        } else {
            self.source(id).unwrap_or_default()
        }
    }

    fn history_id<'a>(&self, args: &'a Value) -> Result<&'a str> {
        let id = required(args, "id")?;
        if id == COMPONENTS_ID {
            return Ok(id);
        }
        let id = self.id(args)?;
        match self.refusal(id) {
            Some(problem) => Err(problem),
            None => Ok(id),
        }
    }

    /// The report of a change that went in: where the history stands and the diff.
    fn applied(&self, id: &str, diff: &str) -> Record {
        let mut out = self
            .store()
            .history(id)
            .map(|history| record_of(history.cursor()))
            .unwrap_or_else(|_| Record::empty());
        out.set("diff", Value::string(diff));
        out
    }

    fn short_diff(&self, id: &str, before: &str, after: &str) -> String {
        crate::diff::short(before, after, &format!("{id}.loom"))
    }

    /// `loom_write_screen` and `loom_edit_screen`.
    pub(super) fn write(&self, name: &str, args: &Value) -> Result<Value> {
        let id = self.id(args)?;
        let source = if name == "loom_write_screen" {
            required(args, "source")?.to_owned()
        } else {
            self.patch(args)?
        };
        let Value::Record(mut report) = self.check(Some(id), &source)? else {
            return Err("no report".into());
        };
        report.set("installed", Value::Bool(false));
        if report.get("errors").is_some() || report.get("contract").is_some() {
            return Ok(Value::Record(report));
        }
        // The command line has no render check; Swift says so on every platform that lacks one.
        report.set("renderCheck", Value::string("skipped"));
        report.set(
            "note",
            Value::string("Render check did not run on this platform."),
        );
        if matches!(args.field("dry_run"), Value::Bool(true)) {
            return Ok(Value::Record(report));
        }
        let request = args.string("request").unwrap_or("");
        self.install(id, &source, request)?;
        let diff = report.get("diff").and_then(Value::as_str).unwrap_or("");
        let mut installed = self.applied(id, diff);
        for key in ["findings", "renderCheck", "note"] {
            if let Some(value) = report.get(key) {
                installed.set(key, value.clone())
            }
        }
        Ok(Value::Record(installed))
    }

    /// `writeScreen(id:source:request:)`: the override file, then the next version of the history.
    fn install(&self, id: &str, source: &str, request: &str) -> Result<()> {
        if !is_valid_screen_id(id) {
            return Err("bad screen id".into());
        }
        let store = self.store();
        let prior = store.prepare(id);
        let previous = self.shown(id);
        let base = self.bundled_source(id);
        store
            .folder
            .write_override(id, source, request, base.as_deref(), State::Current)
            .map_err(failure)?;
        let _ = store.installed(
            &prior,
            source,
            request,
            &summary(&previous, source),
            base.as_deref(),
        );
        Ok(())
    }

    /// `loom_revert_screen`: back to version 0; without a usable history the override is simply removed.
    pub(super) fn revert(&self, args: &Value) -> Result<Value> {
        let id = self.id(args)?;
        let before = self.source(id).unwrap_or_default();
        if !is_valid_screen_id(id) {
            return Err("bad screen id".into());
        }
        if self.move_history(id, Move::Goto(0)).is_err() {
            self.store().folder.remove_override(id).map_err(failure)?;
        }
        let after = self.source(id).unwrap_or_default();
        let diff = self.short_diff(id, &before, &after);
        Ok(Value::Record(self.applied(id, &diff)))
    }

    pub(super) fn history(&self, args: &Value) -> Result<Value> {
        let id = self.history_id(args)?;
        if !crate::overrides::decoders::is_valid_id(id) {
            return Err("bad screen id".into());
        }
        Ok(self.store().history(id).map_err(failure)?.report())
    }

    /// `loom_undo`, `loom_redo` and `loom_goto`.
    pub(super) fn step(&self, name: &str, args: &Value) -> Result<Value> {
        let id = self.history_id(args)?;
        if name == "loom_goto"
            && let Some(element) = args.string("element")
        {
            return self.restore_element(id, element, args);
        }
        if args.contains("property") {
            return Err("Specify an element to restore".into());
        }
        let step = match name {
            "loom_undo" => Move::Undo(count(args, "steps", 1)?),
            "loom_redo" => Move::Redo(count(args, "steps", 1)?),
            _ => {
                if !args.contains("version") {
                    return Err("missing version; see loom_history".into());
                }
                Move::Goto(count(args, "version", 0)?)
            }
        };
        let (moved, diff) = self.move_history(id, step)?;
        let mut out = record_of(moved.cursor());
        out.set("diff", Value::string(&diff));
        Ok(Value::Record(out))
    }

    /// `loom_goto` with an element: that element (or one property of it) as it was in a version, as a new change.
    fn restore_element(&self, id: &str, element: &str, args: &Value) -> Result<Value> {
        let current = self
            .source(id)
            .map_err(|_| "Save the screen first".to_owned())?;
        if !args.contains("version") {
            return Err("Missing version".into());
        }
        let number = count(args, "version", 0)?;
        let prior = match self.bundled_source(id) {
            Some(bundled) if number == 0 => bundled,
            _ => self
                .store()
                .history(id)
                .map_err(failure)?
                .version(number)
                .ok_or("No such version")?
                .source
                .clone(),
        };
        let source =
            crate::runner::ast::restore(&current, element, args.string("property"), &prior)?;
        let edit = object([
            ("old", Value::string(&current)),
            ("new", Value::string(&source)),
        ]);
        let request = object([
            ("id", Value::string(id)),
            ("edits", Value::list(vec![edit])),
            ("request", Value::string(&format!("Restore {element}"))),
            ("apply", Value::Bool(true)),
        ]);
        self.write("loom_edit_screen", &request)
    }

    /// `moveHistory`: installs the version a move lands on and says what changed.
    fn move_history(&self, id: &str, step: Move) -> Result<(History, String)> {
        if !crate::overrides::decoders::is_valid_id(id) {
            return Err("bad screen id".into());
        }
        let components = id == COMPONENTS_ID;
        if !components && let Some(problem) = self.refusal(id) {
            return Err(problem);
        }
        let store = self.store();
        let before = self.shown(id);
        let current = match store.history(id) {
            Ok(current) => current,
            Err(error) => {
                if step != Move::Goto(0) {
                    return Err(failure(error));
                }
                store.remove_shown(id).map_err(failure)?;
                let fresh = History::new(id, now());
                store.save(&fresh).map_err(failure)?;
                let diff = self.short_diff(id, &before, &self.shown(id));
                return Ok((fresh, diff));
            }
        };
        let target = current.target(step).map_err(failure)?;
        let base = if components {
            None
        } else {
            self.bundled_source(id)
        };
        let baseline = if components { None } else { self.baseline(id) };
        let moved = store
            .restore(id, target, base.as_deref(), |candidate| {
                if components {
                    return self.components_problem(candidate);
                }
                baseline
                    .as_ref()
                    .and_then(|bundled| self.fits(id, candidate, bundled))
            })
            .map_err(failure)?;
        let diff = self.short_diff(id, &before, &self.shown(id));
        Ok((moved, diff))
    }

    /// `LoomScreenResolver.validate`: a reason when `source` no longer fits the bundled screen.
    fn fits(&self, id: &str, source: &str, bundled: &loom_compiler::Document) -> Option<String> {
        match self.compile(source, Some(id), Trust::User) {
            Err(error) => Some(described(&error)),
            Ok(document) => {
                let missing = bundled
                    .state
                    .iter()
                    .filter(|item| !document.state.iter().any(|s| s.name == item.name))
                    .map(|s| &*s.name)
                    .collect::<Vec<_>>();
                (!missing.is_empty()).then(|| format!("missing state: {}", missing.join(", ")))
            }
        }
    }

    /// `LoomEditingTools.componentsProblem`: the library must compile.
    fn components_problem(&self, source: &str) -> Option<String> {
        self.compile(&format!("{source}\nText(\"\")"), None, Trust::User)
            .err()
            .map(|error| format!("components do not compile: {}", described(&error)))
    }

    /// `loom_version`: a command line has no running build to compare with, so nothing is tracked.
    pub(super) fn version(&self) -> Value {
        object([("tracked", Value::Bool(false))])
    }

    fn override_ids(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.overrides) else {
            return Vec::new();
        };
        let mut ids = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| {
                name.ends_with(".loom") && !is_template(name) && name != "components.loom"
            })
            .map(|name| name[..name.len() - ".loom".len()].to_owned())
            .filter(|id| is_valid_screen_id(id))
            .collect::<Vec<_>>();
        ids.sort();
        ids.truncate(MAX_OVERRIDES);
        ids
    }

    fn records(&self) -> Vec<crate::overrides::OverrideRecord> {
        let folder = self.store().folder;
        self.override_ids()
            .iter()
            .filter_map(|id| folder.record(id))
            .collect()
    }

    /// `loom_pending_changes`: the changes that could not follow a newer screen; `failed` and `retry` move one on.
    pub(super) fn pending(&self, args: &Value) -> Result<Value> {
        let folder = self.store().folder;
        if let Some(id) = args.string("failed").filter(|id| !id.is_empty()) {
            let mut record = folder
                .record(id)
                .ok_or_else(|| format!("{id} has no change waiting to be redone"))?;
            if !matches!(record.state, State::Pending | State::Failed) {
                return Err(format!(
                    "{id} is {}, not waiting to be redone",
                    record.state.raw_value()
                ));
            }
            let reason = args.string("reason").unwrap_or("");
            record.state = State::Failed;
            record.reason = bounded(
                if reason.is_empty() {
                    "the redo did not succeed"
                } else {
                    reason
                },
                MAX_REASON,
            );
            record.updated = now();
            folder.write_record(&record).map_err(failure)?;
        }
        if let Some(id) = args.string("retry").filter(|id| !id.is_empty()) {
            let mut record = folder
                .record(id)
                .filter(|record| record.state == State::Failed)
                .ok_or_else(|| format!("{id} has no failed change to retry"))?;
            record.state = State::Pending;
            record.redo_requested = None;
            record.updated = now();
            folder.write_record(&record).map_err(failure)?;
        }
        let changes = self
            .records()
            .into_iter()
            .filter(|record| !record.state.is_active())
            .map(|record| {
                let mut entry = record_of(record.report());
                if !record.diff.is_empty() {
                    let text = record
                        .diff
                        .chars()
                        .take(MAX_REPORTED_TEXT)
                        .collect::<String>();
                    entry.set("diff", Value::string(&text));
                } else if let Some(previous) = self.source_file(&record.id) {
                    let text = previous.chars().take(MAX_REPORTED_TEXT).collect::<String>();
                    entry.set("previousSource", Value::string(&text));
                }
                Value::Record(entry)
            })
            .collect();
        Ok(object([("changes", Value::list(changes))]))
    }

    fn source_file(&self, id: &str) -> Option<String> {
        let path: PathBuf = self.overrides.join(format!("{id}.loom"));
        String::from_utf8(self.store().folder.read_source(&path).ok()?).ok()
    }
}
