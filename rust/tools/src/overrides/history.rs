//! Port of `Sources/LoomUI/Portable/OverrideHistory.swift`: the numbered versions of one screen
//! (or of the shared components) with undo, redo and goto over them.

use super::{
    merge::changes_between,
    record::{Base, Date, MAX_REQUEST, bounded, join_requests, object},
    signing::OverrideError,
};
use crate::{Value, protocol::printed};

pub const FORMAT: &str = "loom-override-history-v1";
pub const FILE_EXTENSION: &str = "history";
pub const COMPONENTS_ID: &str = "components";
pub const MAX_VERSIONS: usize = 50;
pub const MAX_BYTES: usize = 16 << 20;
pub const MAX_SUMMARY: usize = 200;
pub const ORIGINAL_SUMMARY: &str = "Original";

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub version: i64,
    pub request: String,
    pub date: Date,
    pub summary: String,
    pub source: String,
    pub base: Option<Base>,
    pub base_source: String,
    pub diff: String,
}

impl Version {
    pub fn new(version: i64, request: &str, date: Date, summary: &str, source: &str) -> Self {
        Self {
            version,
            request: bounded(request, MAX_REQUEST),
            date,
            summary: bounded(summary, MAX_SUMMARY),
            source: source.into(),
            base: None,
            base_source: String::new(),
            diff: String::new(),
        }
    }

    pub fn with_base(mut self, base: Option<Base>, base_source: &str, diff: &str) -> Self {
        self.base = base;
        self.base_source = base_source.into();
        self.diff = diff.into();
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Undo(i64),
    Redo(i64),
    Goto(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct History {
    pub id: String,
    pub current: i64,
    pub created: Date,
    pub versions: Vec<Version>,
}

/// A date to the millisecond, as it is stored.
pub(crate) fn stamp(date: Date) -> f64 {
    (date * 1000.0).round() / 1000.0
}

impl History {
    pub fn new(id: &str, created: Date) -> Self {
        Self {
            id: id.into(),
            current: 0,
            created,
            versions: vec![],
        }
    }

    /// 0 (the original) and then every kept version.
    pub fn numbers(&self) -> Vec<i64> {
        std::iter::once(0)
            .chain(self.versions.iter().map(|v| v.version))
            .collect()
    }

    pub fn count(&self) -> usize {
        self.versions.len() + 1
    }

    fn index(&self) -> usize {
        self.numbers()
            .iter()
            .position(|&n| n == self.current)
            .unwrap_or(0)
    }

    pub fn can_undo(&self) -> bool {
        self.current != 0
    }

    pub fn can_redo(&self) -> bool {
        self.index() < self.numbers().len() - 1
    }

    pub fn version(&self, number: i64) -> Option<&Version> {
        self.versions.iter().find(|v| v.version == number)
    }

    /// The version a move lands on.
    pub fn target(&self, step: Move) -> Result<i64, OverrideError> {
        let numbers = self.numbers();
        let index = self.index() as i64;
        match step {
            Move::Undo(steps) => {
                if !self.can_undo() {
                    return Err(OverrideError::new(format!(
                        "{} is already the original version; nothing to undo",
                        self.id
                    )));
                }
                Ok(numbers[(index - steps.max(1)).max(0) as usize])
            }
            Move::Redo(steps) => {
                if !self.can_redo() {
                    return Err(OverrideError::new(format!(
                        "{} is already the newest version; nothing to redo",
                        self.id
                    )));
                }
                let last = numbers.len() as i64 - 1 - index;
                Ok(numbers[(index + 1.max(steps.min(last))) as usize])
            }
            Move::Goto(number) => {
                if !numbers.contains(&number) {
                    let list: Vec<String> = numbers.iter().map(i64::to_string).collect();
                    return Err(OverrideError::new(format!(
                        "{} has no version {number}; versions: {}",
                        self.id,
                        list.join(", ")
                    )));
                }
                Ok(number)
            }
        }
    }

    /// Adds a version after the current one, dropping the redo branch and the oldest versions over the limit.
    pub fn append(
        &mut self,
        request: &str,
        summary: &str,
        source: &str,
        date: Date,
        base: Option<Base>,
        base_source: &str,
        diff: &str,
    ) {
        let current = self.current;
        self.versions.retain(|v| v.version <= current);
        let number = self.versions.last().map_or(0, |v| v.version) + 1;
        self.versions.push(
            Version::new(number, request, date, summary, source).with_base(base, base_source, diff),
        );
        self.current = number;
        if self.versions.len() > MAX_VERSIONS {
            let extra = self.versions.len() - MAX_VERSIONS;
            self.versions.drain(..extra);
        }
    }

    /// The requests of the versions up to `number`, joined.
    pub fn requests(&self, up_to: i64) -> String {
        self.versions
            .iter()
            .filter(|v| v.version <= up_to)
            .fold(String::new(), |all, v| join_requests(&all, &v.request))
    }

    pub fn json(&self) -> Value {
        let versions = self
            .versions
            .iter()
            .map(|version| {
                let mut fields = vec![
                    ("version", Value::Int(version.version)),
                    ("request", Value::string(&version.request)),
                    ("date", Value::Double(stamp(version.date))),
                    ("summary", Value::string(&version.summary)),
                    ("source", Value::string(&version.source)),
                    ("baseSource", Value::string(&version.base_source)),
                    ("diff", Value::string(&version.diff)),
                ];
                if let Some(base) = &version.base {
                    fields.push(("base", base.json()));
                }
                Value::Record(object(fields))
            })
            .collect();
        Value::Record(object(vec![
            ("format", Value::string(FORMAT)),
            ("id", Value::string(&self.id)),
            ("current", Value::Int(self.current)),
            ("created", Value::Double(stamp(self.created))),
            ("versions", Value::list(versions)),
        ]))
    }

    /// The bytes of the history file; the oldest versions go until it fits (never the current one).
    pub fn encoded(&self) -> Result<Vec<u8>, OverrideError> {
        let mut trimmed = self.clone();
        loop {
            let data = printed(&trimmed.json()).into_bytes();
            if data.len() <= MAX_BYTES {
                return Ok(data);
            }
            match trimmed.versions.first() {
                Some(oldest) if oldest.version != trimmed.current => {
                    trimmed.versions.remove(0);
                }
                _ => {
                    return Err(OverrideError::new(format!(
                        "the change history is over {MAX_BYTES} bytes"
                    )));
                }
            }
        }
    }

    /// What a tool reports about the versions.
    pub fn report(&self) -> Value {
        let original = object(vec![
            ("version", Value::Int(0)),
            ("request", Value::string("")),
            ("date", Value::string(&report_date(self.created))),
            ("summary", Value::string(ORIGINAL_SUMMARY)),
        ]);
        let mut list = vec![Value::Record(original)];
        for version in &self.versions {
            list.push(Value::Record(object(vec![
                ("version", Value::Int(version.version)),
                ("request", Value::string(&version.request)),
                ("date", Value::string(&report_date(version.date))),
                ("summary", Value::string(&version.summary)),
            ])));
        }
        Value::Record(object(vec![
            ("current", Value::Int(self.current)),
            ("versions", Value::list(list)),
        ]))
    }

    pub fn cursor(&self) -> Value {
        Value::Record(object(vec![
            ("version", Value::Int(self.current)),
            ("versions", Value::Int(self.count() as i64)),
            ("canUndo", Value::Bool(self.can_undo())),
            ("canRedo", Value::Bool(self.can_redo())),
        ]))
    }
}

/// `ISO8601DateFormatter` in UTC: whole seconds of the date taken to the millisecond, on the Gregorian
/// calendar with Foundation's switch from the Julian one at 1582-10-15.
pub fn report_date(date: Date) -> String {
    let seconds = (date * 1000.0).round().div_euclid(1000.0) as i64;
    let days = seconds.div_euclid(86_400);
    let in_day = seconds.rem_euclid(86_400);
    let (year, month, day) = if days < -141_427 {
        julian(days)
    } else {
        gregorian(days)
    };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        in_day / 3600,
        in_day / 60 % 60,
        in_day % 60
    )
}

fn gregorian(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

fn julian(days: i64) -> (i64, i64, i64) {
    let c = days + 2_440_588 + 32_082;
    let d = (4 * c + 3).div_euclid(1461);
    let e = c - (1461 * d).div_euclid(4);
    let m = (5 * e + 2).div_euclid(153);
    (
        d - 4800 + m.div_euclid(10),
        m + 3 - 12 * m.div_euclid(10),
        e - (153 * m + 2).div_euclid(5) + 1,
    )
}

/// "Changed 3 lines" and the like: how big a change from `old` to `new` is.
pub fn summary(old: &str, new: &str) -> String {
    let Some(changes) = changes_between(old, new) else {
        return "Rewrote the screen".into();
    };
    let removed: usize = changes.iter().map(|c| c.old_end - c.old_start).sum();
    let added: usize = changes.iter().map(|c| c.new_end - c.new_start).sum();
    match removed.max(added) {
        0 => "No changes".into(),
        1 => "Changed 1 line".into(),
        changed => format!("Changed {changed} lines"),
    }
}
