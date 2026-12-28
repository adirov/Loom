use std::collections::HashMap;
use std::sync::Mutex;

const MAX_VERSIONS: usize = 50;
const MAX_BYTES: usize = 16 << 20;
const MAX_SUMMARY: usize = 200;
const MAX_REQUEST: usize = 4_000;
const MAX_FILES: usize = 32;
const MAX_TOTAL_BYTES: usize = 32 << 20;

/// A step of a draft's history that could not be taken, or a draft that changed while it was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftError(pub String);

impl std::fmt::Display for DraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DraftError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryMove {
    Undo(i64),
    Redo(i64),
    Goto(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub version: i64,
    pub request: String,
    pub date: f64,
    pub summary: String,
    pub source: String,
    pub base_source: String,
    pub diff: String,
}

fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    if text.is_ascii() && !text.contains("\r\n") {
        return text[text.len() - limit..].to_string();
    }
    let skip = loom_strings::characters(text).count().saturating_sub(limit);
    let start: usize = loom_strings::characters(text).take(skip).map(str::len).sum();
    text[start..].to_string()
}

/// The versions of one draft. Version 0 is the original; `current` is the version the draft shows.
#[derive(Clone, Debug, PartialEq)]
pub struct History {
    pub id: String,
    pub current: i64,
    pub created: f64,
    pub versions: Vec<Version>,
}

/// What a history tells a caller: the cursor in the versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub version: i64,
    pub versions: usize,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportVersion {
    pub version: i64,
    pub request: String,
    pub date: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub current: i64,
    pub versions: Vec<ReportVersion>,
}

impl History {
    pub fn new(id: String, created: f64) -> Self {
        Self { id, current: 0, created, versions: Vec::new() }
    }

    pub fn numbers(&self) -> Vec<i64> {
        std::iter::once(0).chain(self.versions.iter().map(|version| version.version)).collect()
    }

    pub fn count(&self) -> usize {
        self.versions.len() + 1
    }

    fn index(&self) -> usize {
        self.numbers().iter().position(|&number| number == self.current).unwrap_or(0)
    }

    pub fn can_undo(&self) -> bool {
        self.current != 0
    }

    pub fn can_redo(&self) -> bool {
        self.index() < self.numbers().len() - 1
    }

    pub fn version(&self, number: i64) -> Option<&Version> {
        self.versions.iter().find(|version| version.version == number)
    }

    pub fn target(&self, step: HistoryMove) -> Result<i64, DraftError> {
        let numbers = self.numbers();
        let index = self.index();
        match step {
            HistoryMove::Undo(steps) => {
                if !self.can_undo() {
                    return Err(DraftError(format!("{} is already the original version; nothing to undo", self.id)));
                }
                Ok(numbers[(index as i64 - steps.max(1)).max(0) as usize])
            }
            HistoryMove::Redo(steps) => {
                if !self.can_redo() {
                    return Err(DraftError(format!("{} is already the newest version; nothing to redo", self.id)));
                }
                let left = (numbers.len() - 1 - index) as i64;
                Ok(numbers[index + steps.min(left).max(1) as usize])
            }
            HistoryMove::Goto(number) => {
                if !numbers.contains(&number) {
                    let list: Vec<String> = numbers.iter().map(i64::to_string).collect();
                    return Err(DraftError(format!("{} has no version {number}; versions: {}", self.id, list.join(", "))));
                }
                Ok(number)
            }
        }
    }

    pub fn append(&mut self, request: &str, summary: &str, source: &str, date: f64, base_source: &str, diff: &str) {
        let current = self.current;
        self.versions.retain(|version| version.version <= current);
        let number = self.versions.last().map_or(0, |version| version.version) + 1;
        self.versions.push(Version {
            version: number,
            request: bounded(request, MAX_REQUEST),
            date,
            summary: bounded(summary, MAX_SUMMARY),
            source: source.to_string(),
            base_source: base_source.to_string(),
            diff: diff.to_string(),
        });
        self.current = number;
        if self.versions.len() > MAX_VERSIONS {
            let extra = self.versions.len() - MAX_VERSIONS;
            self.versions.drain(..extra);
        }
    }

    pub fn cursor(&self) -> Cursor {
        Cursor { version: self.current, versions: self.count(), can_undo: self.can_undo(), can_redo: self.can_redo() }
    }

    pub fn report(&self) -> Report {
        let mut versions =
            vec![ReportVersion { version: 0, request: String::new(), date: iso8601(self.created), summary: "Original".into() }];
        versions.extend(self.versions.iter().map(|version| ReportVersion {
            version: version.version,
            request: version.request.clone(),
            date: iso8601(version.date),
            summary: version.summary.clone(),
        }));
        Report { current: self.current, versions }
    }
}

/// `ISO8601DateFormatter` with its defaults: UTC, whole seconds.
pub fn iso8601(seconds: f64) -> String {
    let total = seconds.floor() as i64;
    let (days, rest) = (total.div_euclid(86_400), total.rem_euclid(86_400));
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3_600, rest % 3_600 / 60, rest % 60)
}

#[derive(Clone)]
struct Entry {
    history: History,
    initial: String,
}

impl Entry {
    fn source(&self) -> &str {
        self.history.version(self.history.current).map_or(&self.initial, |version| &version.source)
    }

    fn bytes(&self) -> usize {
        self.history.versions.iter().fold(self.initial.len(), |total, version| total + version.source.len())
    }
}

#[derive(Default)]
struct Drafts {
    entries: HashMap<String, Entry>,
    order: Vec<String>,
}

/// The histories of the drafts the developer tools write, one for each file. The oldest are dropped past
/// 32 files or 32 MiB.
pub struct DraftHistory {
    drafts: Mutex<Drafts>,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
}

impl Default for DraftHistory {
    fn default() -> Self {
        Self::new()
    }
}

fn identifier(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn step(method: &str, params: &HashMap<String, String>) -> Option<HistoryMove> {
    let steps = params.get("steps").and_then(|text| text.parse().ok()).unwrap_or(1);
    match method {
        "skin_undo" => Some(HistoryMove::Undo(steps)),
        "skin_redo" => Some(HistoryMove::Redo(steps)),
        "skin_goto" => Some(HistoryMove::Goto(params.get("version").and_then(|text| text.parse().ok()).unwrap_or(-1))),
        _ => None,
    }
}

impl DraftHistory {
    pub fn new() -> Self {
        Self::with_clock(|| {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |elapsed| elapsed.as_secs_f64())
        })
    }

    /// A history that reads the date of a new version from `clock`, in seconds since 1970.
    pub fn with_clock(clock: impl Fn() -> f64 + Send + Sync + 'static) -> Self {
        Self { drafts: Mutex::new(Drafts::default()), clock: Box::new(clock) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Drafts> {
        self.drafts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn remove(&self, url: &str) {
        let mut drafts = self.lock();
        drafts.order.retain(|known| known != url);
        drafts.entries.remove(url);
    }

    fn entry(&self, url: &str, original: &str) -> Entry {
        if let Some(existing) = self.lock().entries.get(url).filter(|existing| existing.source() == original) {
            return existing.clone();
        }
        Entry { history: History::new(identifier(url), (self.clock)()), initial: original.to_string() }
    }

    pub fn report(&self, url: &str, original: &[u8]) -> Report {
        self.entry(url, &decode(original)).history.report()
    }

    /// The text a draft returns to: undo, redo and goto read it from the history. None for any other method.
    pub fn restore(
        &self,
        url: &str,
        original: &[u8],
        method: &str,
        params: &HashMap<String, String>,
        mut probe: impl FnMut(&str, &str),
    ) -> Result<Option<Vec<u8>>, DraftError> {
        let Some(movement) = step(method, params) else { return Ok(None) };
        let prior = self.entry(url, &decode(original));
        let target = prior.history.target(movement)?;
        if let Some(change) = prior.history.version(target.max(prior.history.current)) {
            if change.request == "skin_override" {
                probe("component", &change.summary);
            }
            if change.request == "skin_add_screen" {
                probe("screen", &change.summary);
            }
        }
        Ok(Some(prior.history.version(target).map_or(prior.initial.as_bytes(), |version| version.source.as_bytes()).to_vec()))
    }

    /// Records a draft after `write` stored it. A draft that `write` refuses leaves the history as it was.
    pub fn save(
        &self,
        url: &str,
        original: Option<&[u8]>,
        candidate: &[u8],
        method: &str,
        params: &HashMap<String, String>,
        write: impl FnOnce() -> Result<(), DraftError>,
    ) -> Result<Cursor, DraftError> {
        let source = decode(candidate);
        let mut next = match original {
            Some(original) => self.entry(url, &decode(original)),
            None => Entry { history: History::new(identifier(url), (self.clock)()), initial: source.clone() },
        };
        if let Some(movement) = step(method, params) {
            next.history.current = next.history.target(movement)?;
            if next.source() != source {
                return Err(DraftError("Draft history changed during validation".into()));
            }
        } else if original.is_some() && next.source() != source {
            let title = params.get("component").or_else(|| params.get("screen")).map_or("tokens", String::as_str);
            let date = (self.clock)();
            next.history.append(method, title, &source, date, "", "");
            while next.history.versions.len() > 1 && next.bytes() > MAX_BYTES {
                next.history.versions.remove(0);
            }
        }
        write()?;
        let mut drafts = self.lock();
        drafts.order.retain(|known| known != url);
        drafts.order.push(url.to_string());
        let cursor = next.history.cursor();
        drafts.entries.insert(url.to_string(), next);
        while drafts.order.len() > 1
            && (drafts.order.len() > MAX_FILES || drafts.entries.values().map(Entry::bytes).sum::<usize>() > MAX_TOTAL_BYTES)
        {
            let oldest = drafts.order.remove(0);
            drafts.entries.remove(&oldest);
        }
        Ok(cursor)
    }
}
