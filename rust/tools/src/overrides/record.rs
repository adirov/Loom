//! Port of `Sources/LoomUI/Portable/OverrideRecord.swift`: the base a change was made against, the
//! versioning of the running build, and the signed record kept beside every override.

use super::{
    history::{report_date, stamp},
    signing::{OverrideError, hex},
};
use crate::{Record as Object, Value, json, protocol::printed};
use loom_strings::{canonical, characters};
use loom_wire_bytes::sha256;
use std::rc::Rc;

pub const FORMAT: &str = "loom-override-record-v1";
pub const FILE_EXTENSION: &str = "record";
pub const MAX_BYTES: usize = 3 << 20;
pub const MAX_REQUEST: usize = 4_000;
pub const MAX_REASON: usize = 1_000;

/// Seconds since 1970, as `Date.timeIntervalSince1970`.
pub type Date = f64;

pub fn object(pairs: Vec<(&str, Value)>) -> Object {
    Object::from_pairs(pairs.into_iter().map(|(key, value)| (Rc::from(key), value)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub flavour: String,
    pub build: String,
    pub revision: i64,
    pub abi: String,
    pub screen: String,
}

impl Base {
    pub fn is_same_screen(&self, other: &Base) -> bool {
        self.flavour == other.flavour
            && self.build == other.build
            && self.abi == other.abi
            && self.screen == other.screen
    }

    pub fn json(&self) -> Value {
        Value::Record(object(vec![
            ("flavour", Value::string(&self.flavour)),
            ("build", Value::string(&self.build)),
            ("revision", Value::Int(self.revision)),
            ("abi", Value::string(&self.abi)),
            ("screen", Value::string(&self.screen)),
        ]))
    }

    /// The base of a stored object; nil when a field is missing or longer than 128 bytes.
    pub fn from_json(value: Option<&Value>) -> Option<Base> {
        let object = value?.as_record()?;
        let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_owned);
        let (flavour, build, abi, screen) = (
            text("flavour")?,
            text("build")?,
            text("abi")?,
            text("screen")?,
        );
        let revision = number_int(object.get("revision")?)?;
        [&flavour, &build, &abi, &screen]
            .iter()
            .all(|field| field.len() <= 128)
            .then_some(Base {
                flavour,
                build,
                revision,
                abi,
                screen,
            })
    }

    pub fn summary(&self) -> String {
        let prefix = |text: &str| characters(text).take(12).collect::<String>();
        let mut parts = vec![format!("{} {}", self.flavour, self.build)];
        parts.push(if self.revision > 0 {
            format!("Loom r{}", self.revision)
        } else {
            "app screens".to_owned()
        });
        parts.push(format!("ABI {}", prefix(&self.abi)));
        if !self.screen.is_empty() {
            parts.push(format!("screen {}", prefix(&self.screen)));
        }
        parts.join(", ")
    }
}

/// `NSNumber.int64Value` of a JSON number (a Bool counts as 0 or 1).
pub(crate) fn number_int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(i) => Some(*i),
        Value::Double(d) => Some(*d as i64),
        Value::Bool(b) => Some(*b as i64),
        _ => None,
    }
}

pub(crate) fn number_date(value: Option<&Value>) -> Option<Date> {
    match value? {
        Value::Int(i) => Some(*i as f64),
        Value::Double(d) => Some(*d),
        Value::Bool(b) => Some(*b as i64 as f64),
        _ => None,
    }
}

/// What the running build says about itself, to tell whether a change still fits the screen.
#[derive(Clone)]
pub struct Versioning {
    pub flavour: String,
    pub build: String,
    pub abi: String,
    pub revision: Rc<dyn Fn() -> i64>,
    pub screen: Rc<dyn Fn(&str) -> String>,
    /// `baselineDocument`: the bundled screen of an id.
    pub baseline_document: Option<Rc<dyn Fn(&str) -> Option<loom_compiler::Document>>>,
    /// `baselineModules`: where the modules of the bundled screen are read from.
    pub baseline_modules: Option<Rc<dyn Fn(&str) -> Option<super::module_overrides::ModuleResolver>>>,
}

impl Versioning {
    pub fn new(flavour: &str, build: &str, abi: &str) -> Self {
        Self {
            flavour: flavour.into(),
            build: build.into(),
            abi: abi.into(),
            revision: Rc::new(|| 0),
            screen: Rc::new(|_| String::new()),
            baseline_document: None,
            baseline_modules: None,
        }
    }

    pub fn base(&self, id: &str) -> Base {
        Base {
            flavour: self.flavour.clone(),
            build: self.build.clone(),
            revision: (self.revision)(),
            abi: self.abi.clone(),
            screen: (self.screen)(id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Current,
    Reapplied,
    Pending,
    Failed,
}

impl State {
    pub const ALL: [State; 4] = [
        State::Current,
        State::Reapplied,
        State::Pending,
        State::Failed,
    ];

    pub fn raw_value(self) -> &'static str {
        match self {
            State::Current => "current",
            State::Reapplied => "reapplied",
            State::Pending => "pending",
            State::Failed => "failed",
        }
    }

    pub fn from_raw(text: &str) -> Option<State> {
        Self::ALL
            .into_iter()
            .find(|state| state.raw_value() == text)
    }

    pub fn is_active(self) -> bool {
        matches!(self, State::Current | State::Reapplied)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverrideRecord {
    pub id: String,
    pub base: Option<Base>,
    pub base_source: String,
    pub source: String,
    pub request: String,
    pub diff: String,
    pub created: Date,
    pub updated: Date,
    pub state: State,
    pub reason: String,
    pub redo_requested: Option<Date>,
    pub attempts: i64,
}

#[allow(clippy::too_many_arguments)]
impl OverrideRecord {
    pub fn new(
        id: &str,
        base: Option<Base>,
        base_source: &str,
        source: &str,
        request: &str,
        diff: &str,
        created: Date,
        updated: Date,
        state: State,
    ) -> Self {
        Self {
            id: id.into(),
            base,
            base_source: base_source.into(),
            source: source.into(),
            request: bounded(request, MAX_REQUEST),
            diff: diff.into(),
            created,
            updated,
            state,
            reason: String::new(),
            redo_requested: None,
            attempts: 0,
        }
    }

    pub fn with_reason(mut self, reason: &str) -> Self {
        self.reason = bounded(reason, MAX_REASON);
        self
    }

    pub fn json(&self) -> Object {
        let mut fields = vec![
            ("format", Value::string(FORMAT)),
            ("id", Value::string(&self.id)),
            ("baseSource", Value::string(&self.base_source)),
            ("source", Value::string(&self.source)),
            ("request", Value::string(&self.request)),
            ("diff", Value::string(&self.diff)),
            ("created", Value::Double(stamp(self.created))),
            ("updated", Value::Double(stamp(self.updated))),
            ("state", Value::string(self.state.raw_value())),
            ("reason", Value::string(&self.reason)),
            ("attempts", Value::Int(self.attempts)),
        ];
        if let Some(base) = &self.base {
            fields.push(("base", base.json()));
        }
        if let Some(date) = self.redo_requested {
            fields.push(("redoRequested", Value::Double(stamp(date))));
        }
        object(fields)
    }

    /// The bytes of the record file; a diff that would put it over the limit is stored as base 64.
    pub fn encoded(&self) -> Result<Vec<u8>, OverrideError> {
        let mut fields = self.json();
        let mut data = printed(&Value::Record(fields.clone())).into_bytes();
        if data.len() > MAX_BYTES {
            fields.remove("diff");
            fields.set("diffBase64", Value::string(&base64(self.diff.as_bytes())));
            data = printed(&Value::Record(fields)).into_bytes();
        }
        if data.len() > MAX_BYTES {
            return Err(OverrideError::new(format!(
                "the change record is over {MAX_BYTES} bytes"
            )));
        }
        Ok(data)
    }

    pub fn report(&self) -> Value {
        let mut fields = vec![
            ("id", Value::string(&self.id)),
            ("state", Value::string(self.state.raw_value())),
            ("request", Value::string(&self.request)),
            ("changed", Value::string(&report_date(self.updated))),
            ("made", Value::string(&report_date(self.created))),
            (
                "base",
                self.base
                    .as_ref()
                    .map_or_else(|| Value::string("unknown"), Base::json),
            ),
        ];
        if !self.reason.is_empty() {
            fields.push(("reason", Value::string(&self.reason)));
        }
        if self.attempts > 0 {
            fields.push(("redoAttempts", Value::Int(self.attempts)));
        }
        Value::Record(object(fields))
    }
}

/// The last `limit` characters (grapheme clusters) of a text.
pub fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let count = characters(text).count();
    if count <= limit {
        text.to_owned()
    } else {
        characters(text).skip(count - limit).collect()
    }
}

/// Adds a request to the ones before it, unless they already end with it.
pub fn join_requests(previous: &str, next: &str) -> String {
    let trimmed = next.trim_matches(char::is_whitespace);
    if trimmed.is_empty() {
        return previous.to_owned();
    }
    if previous.is_empty() {
        return bounded(trimmed, MAX_REQUEST);
    }
    if has_suffix(previous, trimmed) {
        return previous.to_owned();
    }
    bounded(&format!("{previous}\n{trimmed}"), MAX_REQUEST)
}

/// Swift's `hasSuffix`: the last Characters of the text equal the suffix, canonically.
fn has_suffix(text: &str, suffix: &str) -> bool {
    let wanted = characters(suffix).count();
    let all: Vec<&str> = characters(text).collect();
    all.len() >= wanted && canonical(&all[all.len() - wanted..].concat()) == canonical(suffix)
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&sha256::digest(data))
}

pub fn sha256_text(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

pub fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bits = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for position in 0..4 {
            if position <= chunk.len() {
                out.push(LETTERS[(bits >> (18 - 6 * position) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn read_object(data: &[u8]) -> Option<Object> {
    match json::read(data, 1 << 26, 512, false)? {
        Value::Record(record) => Some(record),
        _ => None,
    }
}
