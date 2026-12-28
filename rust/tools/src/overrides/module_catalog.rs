//! Port of `Sources/LoomUI/Portable/ModuleCatalog.swift`: which screens and shared modules a source folder
//! holds, what each one imports, and which modules are locked because a locked or sensitive screen uses them.
//!
//! The catalog never holds its lock while it reads a file or calls the validator, as in Swift, so a callback
//! may call back into the catalog. Answers computed from an older generation are not kept.

use super::decoders::is_valid_screen_id;
use crate::live::paths::resolved_file;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

pub const SOURCE_BYTES: u64 = 1 << 20;
pub const MAX_DEPTH: usize = 32;

pub type Validate = Arc<dyn Fn(&Path, &[u8]) -> Result<(), String> + Send + Sync>;
pub type LockedScreen = Arc<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServedSource {
    pub id: String,
    pub text: String,
    pub path: PathBuf,
}

#[derive(Default)]
struct State {
    screens: BTreeMap<String, PathBuf>,
    modules: BTreeMap<String, PathBuf>,
    imports: BTreeMap<String, Vec<String>>,
    reverse: Option<BTreeMap<String, Vec<String>>>,
    lock_reasons: Option<BTreeMap<String, String>>,
    unread: BTreeSet<String>,
    check: Option<Validate>,
    version: u64,
}

#[derive(Default)]
pub struct SourceCatalog {
    state: Mutex<State>,
}

static LOCKED_SCREEN: Mutex<Option<LockedScreen>> = Mutex::new(None);

/// `LoomSourceCatalog.lockedScreen`.
pub fn locked_screen() -> Option<LockedScreen> {
    LOCKED_SCREEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn set_locked_screen(next: Option<LockedScreen>) {
    *LOCKED_SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = next;
}

/// `URL.standardizedFile`: the path without `.` and `..` parts, links left alone.
fn standardized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn directory_of(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

impl SourceCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn generation(&self) -> u64 {
        self.lock().version
    }

    pub fn update(&self, next: BTreeMap<String, PathBuf>, validate: Option<Validate>) {
        let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
        let mut ambiguous: BTreeSet<String> = BTreeSet::new();
        let folders: BTreeSet<PathBuf> = next
            .values()
            .map(|path| standardized(&directory_of(path)))
            .collect();
        for folder in folders {
            let mut names: Vec<String> = fs::read_dir(&folder)
                .map(|entries| {
                    entries
                        .flatten()
                        .filter_map(|entry| entry.file_name().into_string().ok())
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            for name in names {
                if !name.ends_with(".loom")
                    || name.starts_with('.')
                    || name.ends_with(".default.loom")
                    || name.ends_with(".test.loom")
                    || name.ends_with(".mock.loom")
                {
                    continue;
                }
                let id = &name[..name.len() - ".loom".len()];
                if next.contains_key(id) || !is_valid_screen_id(id) {
                    continue;
                }
                if found.contains_key(id) {
                    ambiguous.insert(id.to_owned());
                }
                found.insert(id.to_owned(), folder.join(&name));
            }
        }
        for id in ambiguous {
            found.remove(&id);
        }
        let mut state = self.lock();
        if state.screens != next || state.modules != found {
            state.screens = next;
            state.modules = found;
            state.imports.clear();
            state.reverse = None;
            state.lock_reasons = None;
            state.unread.clear();
            state.version += 1;
        }
        state.check = validate;
    }

    pub fn module_ids(&self) -> Vec<String> {
        self.lock().modules.keys().cloned().collect()
    }

    pub fn has_modules(&self) -> bool {
        !self.lock().modules.is_empty()
    }

    pub fn is_module(&self, id: &str) -> bool {
        self.lock().modules.contains_key(id)
    }

    pub fn path_of(&self, id: &str) -> Option<PathBuf> {
        let state = self.lock();
        state
            .screens
            .get(id)
            .or_else(|| state.modules.get(id))
            .cloned()
    }

    pub fn validate(&self) -> Option<Validate> {
        self.lock().check.clone()
    }

    pub fn source_of(&self, id: &str) -> Option<ServedSource> {
        let file = resolved_file(&self.path_of(id)?);
        let info = fs::metadata(&file)
            .ok()
            .filter(|info| info.is_file() && info.len() <= SOURCE_BYTES)?;
        let _ = info;
        let data = fs::read(&file).ok()?;
        if let Some(validate) = self.validate() {
            validate(&file, &data).ok()?;
        }
        let text = String::from_utf8(data).ok()?;
        Some(ServedSource {
            id: id.to_owned(),
            text,
            path: file,
        })
    }

    pub fn direct_imports(&self, id: &str) -> Vec<String> {
        let started;
        {
            let state = self.lock();
            started = state.version;
            if let Some(cached) = state.imports.get(id) {
                return cached.clone();
            }
        }
        let Some(served) = self.source_of(id) else {
            let mut state = self.lock();
            if state.version == started
                && (state.screens.contains_key(id) || state.modules.contains_key(id))
            {
                state.unread.insert(id.to_owned());
            }
            return Vec::new();
        };
        let known: Vec<String> = local_imports(&served.text)
            .into_iter()
            .filter(|found| self.is_module(found))
            .collect();
        let mut state = self.lock();
        if state.version == started {
            state.imports.insert(id.to_owned(), known.clone());
        }
        known
    }

    pub fn closure(&self, id: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut queue: std::collections::VecDeque<String> = self.direct_imports(id).into();
        let mut steps = 0;
        while steps < MAX_DEPTH * 8 {
            let Some(next) = queue.pop_front() else { break };
            steps += 1;
            if !seen.insert(next.clone()) {
                continue;
            }
            queue.extend(self.direct_imports(&next));
        }
        seen
    }

    pub fn importers(&self) -> BTreeMap<String, Vec<String>> {
        let missing = self.lock().unread.clone();
        let arrived = missing.iter().any(|id| self.source_of(id).is_some());
        let (ids, started);
        {
            let mut state = self.lock();
            if arrived {
                state.reverse = None;
                state.lock_reasons = None;
                state.unread.clear();
                state.version += 1;
            }
            if let Some(reverse) = &state.reverse {
                return reverse.clone();
            }
            ids = state.screens.keys().cloned().collect::<Vec<_>>();
            started = state.version;
        }
        let mut built: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for screen in ids {
            for module in self.closure(&screen) {
                built.entry(module).or_default().push(screen.clone());
            }
        }
        let mut state = self.lock();
        if state.version == started {
            state.reverse = Some(built.clone());
        }
        built
    }

    pub fn importers_of(&self, module: &str) -> Vec<String> {
        self.importers().remove(module).unwrap_or_default()
    }

    pub fn lock_reason(&self, module: &str) -> Option<String> {
        let table = self.importers();
        let started;
        {
            let state = self.lock();
            started = state.version;
            if let Some(cached) = &state.lock_reasons {
                return cached.get(module).cloned();
            }
        }
        let locked = locked_screen();
        let mut reasons: BTreeMap<String, String> = BTreeMap::new();
        let mut sensitive: BTreeMap<String, bool> = BTreeMap::new();
        let mut missing: BTreeSet<String> = BTreeSet::new();
        for (id, screens) in &table {
            for screen in screens {
                if locked.as_ref().is_some_and(|locked| locked(screen)) {
                    reasons.insert(
                        id.clone(),
                        format!("{id} is part of {screen}, a locked screen, and can't be changed"),
                    );
                    break;
                }
                if !sensitive.contains_key(screen) {
                    let served = self.source_of(screen);
                    if served.is_none() {
                        missing.insert(screen.clone());
                    }
                    sensitive.insert(
                        screen.clone(),
                        served.is_some_and(|served| is_sensitive(&served.text)),
                    );
                }
                if sensitive[screen] {
                    reasons.insert(
                        id.clone(),
                        format!(
                            "{id} is part of {screen}, a sensitive screen, and can't be changed"
                        ),
                    );
                    break;
                }
            }
        }
        let mut state = self.lock();
        if state.reverse.as_ref() == Some(&table) && state.version == started {
            state.lock_reasons = Some(reasons.clone());
            state.unread.extend(missing);
        }
        reasons.remove(module)
    }

    /// `moduleDependents`: the screens among `screens` whose imports reach one of the modules in `ids`.
    pub fn module_dependents(
        ids: &BTreeSet<String>,
        screens: &BTreeSet<String>,
        catalog: Option<&SourceCatalog>,
    ) -> BTreeSet<String> {
        let Some(catalog) = catalog else {
            return BTreeSet::new();
        };
        let modules: BTreeSet<&String> = ids.iter().filter(|id| catalog.is_module(id)).collect();
        if modules.is_empty() {
            return BTreeSet::new();
        }
        screens
            .iter()
            .filter(|screen| {
                catalog
                    .closure(screen)
                    .iter()
                    .any(|module| modules.contains(module))
            })
            .cloned()
            .collect()
    }
}

/// The lines of a source that may start with `first`: split on `\n`, `\v`, `\f`, `\r`, then on the other
/// Unicode line ends; a line made only of ASCII is dropped unless its first character is `first`.
fn lines_starting_with(source: &str, first: u8) -> Vec<&str> {
    let mut out = Vec::new();
    for line in source.split(|c: char| ('\n'..='\r').contains(&c)) {
        if line.is_empty() {
            continue;
        }
        let head = line.bytes().find(|&b| b != 32 && b != 9);
        if head != Some(first) && !line.bytes().any(|b| b >= 128) {
            continue;
        }
        out.extend(
            line.split(|c: char| matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}'))
                .filter(|part| !part.is_empty()),
        );
    }
    out
}

/// `CharacterSet.whitespaces` as CoreFoundation has it: tab, the space separators and U+200B.
fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200B}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

/// Whether the text after a matched prefix continues the prefix's last character (a mark or joiner).
fn extends(rest: &str) -> bool {
    rest.chars()
        .next()
        .is_some_and(|c| loom_compiler::is_mark(c) || matches!(c, '\u{200C}' | '\u{200D}'))
}

fn has_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(prefix)?;
    (!extends(rest)).then_some(rest)
}

pub fn local_imports(source: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in lines_starting_with(source, b'i') {
        let trimmed = line.trim_matches(is_whitespace);
        if has_prefix(trimmed, "import ").is_none() {
            continue;
        }
        let Some(open) = trimmed.find("\"./") else {
            continue;
        };
        let rest = &trimmed[open + 3..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let path = &rest[..close];
        if !path.ends_with(".loom") || path.contains('/') {
            continue;
        }
        let id = path[..path.len() - ".loom".len()].to_owned();
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

pub fn is_sensitive(source: &str) -> bool {
    lines_starting_with(source, b'm').into_iter().any(|line| {
        let compact: String = line.replace(' ', "");
        has_prefix(&compact, "metasensitive=").is_some()
            && has_prefix(&compact, "metasensitive=false").is_none()
    })
}

/// `LoomFile.source`: the text of a source file, when it is a `.loom` file of at most 1 MiB in UTF-8.
pub fn source_text(data: &[u8], file_name: &str) -> Result<String, String> {
    if !file_name.to_lowercase().ends_with(".loom") {
        return Err("only .loom source files are accepted".into());
    }
    if data.len() as u64 > SOURCE_BYTES {
        return Err("bad source".into());
    }
    String::from_utf8(data.to_vec()).map_err(|_| "bad source".into())
}
