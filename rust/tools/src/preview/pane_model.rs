use super::swift::Rect;
pub use crate::editor_window::literal;
use crate::Value;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateSlot {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Seconds since 1970, the `timeIntervalSince1970` of the Swift `Date`.
    pub time: f64,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeRow {
    pub index: i64,
    pub depth: i64,
    pub kind: String,
    pub identifier: String,
    pub frame: Rect,
    pub layers: i64,
    pub flags: String,
}

pub struct EventLog {
    events: Vec<Event>,
    max_events: i64,
}

impl Default for EventLog {
    fn default() -> Self {
        Self::new(200)
    }
}

impl EventLog {
    pub fn new(max_events: i64) -> Self {
        EventLog { events: vec![], max_events }
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn max_events(&self) -> i64 {
        self.max_events
    }

    pub fn set_max_events(&mut self, value: i64) {
        self.max_events = value;
        self.trim();
    }

    /// `time` is the time of the event; `None` takes the clock.
    pub fn append(&mut self, name: &str, arguments: &[Value], redact: Option<&dyn Fn(&Value) -> Option<Value>>, time: Option<f64>) {
        let formatted = arguments
            .iter()
            .map(|a| literal(&redact.and_then(|r| r(a)).unwrap_or_else(|| a.clone())))
            .collect::<Vec<_>>()
            .join(", ");
        let time = time.unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()));
        self.events.push(Event { time, name: name.to_string(), arguments: formatted });
        self.trim();
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    fn trim(&mut self) {
        let limit = self.max_events.max(0) as usize;
        if self.events.len() > limit {
            self.events.drain(..self.events.len() - limit);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsentState {
    Allowed,
    Blocked { title: String, detail: String },
}

pub trait CompilationFailure {
    fn message(&self) -> &str;
    fn line(&self) -> i64;
    fn column(&self) -> i64;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionTransition {
    Show,
    Blocked { title: String, detail: String },
    Error(String),
    Recompile,
}

pub struct SessionState<Compilation> {
    source_of: Box<dyn Fn(&Compilation) -> String>,
    compilation: Option<Compilation>,
    blocked_compilation: Option<Compilation>,
    blocked: Option<(String, String)>,
    error: Option<String>,
}

impl<Compilation> SessionState<Compilation> {
    pub fn new(source: impl Fn(&Compilation) -> String + 'static) -> Self {
        SessionState { source_of: Box::new(source), compilation: None, blocked_compilation: None, blocked: None, error: None }
    }

    pub fn compilation(&self) -> Option<&Compilation> {
        self.compilation.as_ref()
    }

    pub fn blocked_compilation(&self) -> Option<&Compilation> {
        self.blocked_compilation.as_ref()
    }

    pub fn blocked(&self) -> Option<(&str, &str)> {
        self.blocked.as_ref().map(|(title, detail)| (title.as_str(), detail.as_str()))
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn source(&self, fallback: &str) -> String {
        match self.compilation.as_ref().or(self.blocked_compilation.as_ref()) {
            Some(compilation) => (self.source_of)(compilation),
            None => fallback.to_string(),
        }
    }

    /// An error that is a `LoomPreviewCompilationFailure` reads `line:column: message`, the others as their text.
    pub fn fail(&mut self, failure: &dyn CompilationFailure) {
        self.error = Some(if failure.line() > 0 {
            format!("{}:{}: {}", failure.line(), failure.column(), failure.message())
        } else {
            failure.message().to_string()
        });
    }

    pub fn fail_text(&mut self, text: &str) {
        self.error = Some(text.to_string());
    }

    pub fn evaluate(
        &mut self,
        pending: Compilation,
        validates_before_preview: bool,
        pre_validation_error: Option<&str>,
        consent: &ConsentState,
    ) -> SessionTransition {
        if let (true, Some(problem)) = (validates_before_preview, pre_validation_error) {
            self.error = Some(problem.to_string());
            return SessionTransition::Error(problem.to_string());
        }
        match consent {
            ConsentState::Blocked { title, detail } => {
                self.blocked_compilation = Some(pending);
                self.blocked = Some((title.clone(), detail.clone()));
                self.compilation = None;
                self.error = None;
                SessionTransition::Blocked { title: title.clone(), detail: detail.clone() }
            }
            ConsentState::Allowed => SessionTransition::Show,
        }
    }

    pub fn activate(&mut self, pending: Compilation) {
        self.blocked_compilation = None;
        self.blocked = None;
        self.compilation = Some(pending);
        self.error = None;
    }

    pub fn review_consent(&mut self, pending: Compilation) -> SessionTransition {
        match &self.blocked_compilation {
            Some(blocked) if (self.source_of)(blocked) == (self.source_of)(&pending) => {}
            _ => return SessionTransition::Recompile,
        }
        self.blocked_compilation = None;
        self.blocked = None;
        self.compilation = Some(pending);
        SessionTransition::Show
    }

    pub fn pending_recheck(&self) -> Option<&Compilation> {
        self.blocked_compilation.as_ref().or(self.compilation.as_ref())
    }

    pub fn stop_preview(&mut self) {
        self.compilation = None;
    }

    pub fn release(&mut self) {
        self.blocked_compilation = None;
        self.blocked = None;
        self.compilation = None;
        self.error = None;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSymbol {
    pub name: String,
    pub size: f64,
    pub color: String,
}

impl PreviewSymbol {
    pub fn parse(key: &str) -> Option<PreviewSymbol> {
        if !key.starts_with("symbol:") || key.len() > 128 {
            return None;
        }
        let parts: Vec<&str> = key.split(':').filter(|p| !p.is_empty()).collect();
        if parts.len() != 4 {
            return None;
        }
        let size = super::swift::parse_double(parts[2]).filter(|s| (1.0..=128.0).contains(s))?;
        let color = if parts[3] == "gray" { "secondary" } else { parts[3] };
        Some(PreviewSymbol { name: parts[1].to_string(), size, color: color.to_string() })
    }
}
