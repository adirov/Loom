use super::alphanumerics::RANGES;
use loom_compiler::{Record, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mockup {
    pub name: String,
    pub source: PathBuf,
    pub data: Option<PathBuf>,
}

#[derive(Debug)]
pub enum MockupError {
    Message(String),
    Unreadable(String),
}

impl fmt::Display for MockupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MockupError::Message(text) | MockupError::Unreadable(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for MockupError {}

/// File name to modification time; `None` is a file whose time cannot be read.
pub type Stamps = HashMap<String, Option<SystemTime>>;

fn is_alphanumeric(c: char) -> bool {
    let c = c as u32;
    RANGES.binary_search_by(|&(low, high)| if c < low { std::cmp::Ordering::Greater } else if c > high { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal }).is_ok()
}

pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && loom_strings::characters(name).count() <= 128
        && loom_strings::characters(name).next() != Some(".")
        && name.chars().all(|c| is_alphanumeric(c) || matches!(c, '-' | '_' | '.'))
}

fn extension(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or(file);
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    }
}

fn without_extension(file: &str) -> &str {
    let ext = extension(file);
    if ext.is_empty() { file } else { &file[..file.len() - ext.len() - 1] }
}

/// The names of the mockups a change of the folder touches: a changed `.loom` or `.json` file names its mockup, any other changed file all of them.
pub fn changed_names(old: &Stamps, new: &Stamps) -> BTreeSet<String> {
    changed_entries(old, new)
}

pub fn changed_entries<T: PartialEq>(old: &HashMap<String, T>, new: &HashMap<String, T>) -> BTreeSet<String> {
    let all: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    let mut names = BTreeSet::new();
    for file in &all {
        if old.get(*file) == new.get(*file) {
            continue;
        }
        match extension(file) {
            "loom" | "json" => {
                names.insert(without_extension(file).to_string());
            }
            _ => names.extend(all.iter().filter(|name| name.ends_with(".loom")).map(|name| without_extension(name).to_string())),
        }
    }
    names
}

fn standardized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    result.push("..");
                }
            }
            other => result.push(other),
        }
    }
    result
}

pub struct MockupFolder {
    directory: PathBuf,
}

impl MockupFolder {
    pub fn new(directory: impl AsRef<Path>) -> Self {
        MockupFolder { directory: standardized(directory.as_ref()) }
    }

    pub fn checkout(root: impl AsRef<Path>) -> Self {
        Self::new(root.as_ref().join("mockups"))
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    fn files(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = fs::read_dir(&self.directory) else { return Vec::new() };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
            .filter(|(name, _)| !name.starts_with('.'))
            .collect()
    }

    pub fn list(&self) -> Vec<Mockup> {
        let mut names: Vec<String> = self
            .files()
            .into_iter()
            .filter(|(file, _)| extension(file) == "loom")
            .map(|(file, _)| without_extension(&file).to_string())
            .filter(|name| is_valid_name(name))
            .collect();
        names.sort_by(|a, b| loom_strings::precedence(a, b));
        names.iter().filter_map(|name| self.mockup(name)).collect()
    }

    pub fn mockup(&self, name: &str) -> Option<Mockup> {
        if !is_valid_name(name) {
            return None;
        }
        let source = self.directory.join(format!("{name}.loom"));
        if !source.exists() {
            return None;
        }
        let data = self.directory.join(format!("{name}.json"));
        Some(Mockup { name: name.to_string(), source, data: data.exists().then_some(data) })
    }

    /// The fields of `<name>.json`; an empty record when the mockup has no data file.
    pub fn state(&self, name: &str) -> Result<Record, MockupError> {
        let mockup = self.mockup(name).ok_or_else(|| MockupError::Message(format!("No mockup named {name}.")))?;
        let Some(url) = mockup.data else { return Ok(Record::empty()) };
        let bytes = fs::read(&url).map_err(|error| MockupError::Unreadable(error.to_string()))?;
        let text = String::from_utf8(bytes).map_err(|error| MockupError::Unreadable(error.to_string()))?;
        match json::parse(&text) {
            Some(Value::Record(record)) => Ok(record),
            _ => Err(MockupError::Message(format!("{name}.json must be a JSON object."))),
        }
    }

    pub fn stamps(&self) -> Stamps {
        self.files().into_iter().map(|(name, path)| (name, fs::metadata(path).and_then(|m| m.modified()).ok())).collect()
    }

    /// Polls the folder and calls the handler, on the watching thread, with the names that changed. Dropping the watch stops it.
    pub fn watch(&self, interval: Duration, handler: impl Fn(BTreeSet<String>) + Send + 'static) -> Watch {
        let folder = MockupFolder { directory: self.directory.clone() };
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            let mut last = folder.stamps();
            while !flag.load(Ordering::Acquire) {
                thread::sleep(interval);
                let next = folder.stamps();
                if next == last {
                    continue;
                }
                let changed = changed_names(&last, &next);
                last = next;
                if !changed.is_empty() {
                    handler(changed);
                }
            }
        });
        Watch { stop, thread: Some(thread) }
    }
}

pub struct Watch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
