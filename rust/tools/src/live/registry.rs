use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::paths::{delete_extension, directory_of, file_name, resolved_file};
use super::revisions::{LiveRevisions, Subscription};
use super::rules::{LiveChange, LiveRules};

const APPEARANCE_ID: &str = ".appearance";
const PRELUDE_ID: &str = ".prelude";
const LIBRARIES_ID: &str = ".libraries";
const MOCKS_ID: &str = ".mocks";
const SOURCE_PREFIX: &str = ".source:";
const MEBIBYTE: u64 = 1_048_576;

/// Language, then key, then text: `[String: [String: String]]`.
pub type Strings = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub size: f64,
    pub weight: String,
}

/// The theme file of a checkout: color and font overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Appearance {
    pub colors: Option<BTreeMap<String, String>>,
    pub fonts: Option<BTreeMap<String, Font>>,
}

impl Appearance {
    /// Reads the file as `JSONDecoder` does: a wrong type anywhere, or a missing font field, rejects it.
    fn decode(bytes: &[u8]) -> Option<Self> {
        use loom_compiler::Value;
        let Value::Record(root) = crate::json::read(bytes, usize::MAX, usize::MAX, false)? else {
            return None;
        };
        let colors = match root.get("colors") {
            None | Some(Value::Null) => None,
            Some(Value::Record(record)) => {
                let mut colors = BTreeMap::new();
                for (key, value) in record.iter() {
                    let Value::String(text) = value else {
                        return None;
                    };
                    colors.insert(key.to_string(), text.to_string());
                }
                Some(colors)
            }
            Some(_) => return None,
        };
        let fonts = match root.get("fonts") {
            None | Some(Value::Null) => None,
            Some(Value::Record(record)) => {
                let mut fonts = BTreeMap::new();
                for (key, value) in record.iter() {
                    let Value::Record(font) = value else {
                        return None;
                    };
                    let size = match font.get("size")? {
                        Value::Int(number) => *number as f64,
                        Value::Double(number) => *number,
                        _ => return None,
                    };
                    let Value::String(weight) = font.get("weight")? else {
                        return None;
                    };
                    fonts.insert(
                        key.to_string(),
                        Font {
                            size,
                            weight: weight.to_string(),
                        },
                    );
                }
                Some(fonts)
            }
            Some(_) => return None,
        };
        Some(Self { colors, fonts })
    }
}

/// `LoomModuleSource`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSource {
    pub id: String,
    pub text: String,
    pub bytes: Option<Vec<u8>>,
}

/// `LoomCompilation.Failure`: a transient one means the compile service was unreachable, not that the
/// source is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileFailure {
    pub message: String,
    pub transient: bool,
}

/// `LoomModuleResolver`: a module path and the id of the importing module, or the screen itself.
pub type Resolver<'a> = dyn FnMut(&str, Option<&str>) -> Result<ModuleSource, String> + 'a;

/// What the registry asks of a compiler. `in_process` is the second try after the compile service failed.
pub trait Compiler {
    fn compile(
        &mut self,
        source: &str,
        source_id: &str,
        prelude: &str,
        libraries: &[u8],
        in_process: bool,
        modules: &mut Resolver,
    ) -> Result<Vec<u8>, CompileFailure>;

    /// `LoomCompiler.loadsOnlyModules`: the source only loads modules (it declares no screen of its own).
    fn loads_only_modules(
        &mut self,
        _source: &str,
        _source_id: &str,
        _modules: &mut Resolver,
    ) -> bool {
        false
    }
}

/// The contract check of an override against its bundled baseline: `Err` carries the message of the problem.
pub type BaselineCheck = Box<dyn FnMut(&str, &[u8], &Path) -> Result<(), String>>;

pub struct Options {
    pub prelude: String,
    pub prelude_path: Option<String>,
    pub prelude_families_path: Option<String>,
    pub libraries: Vec<u8>,
    pub libraries_path: Option<String>,
    pub read_prelude: Box<dyn FnMut() -> Option<String>>,
    pub read_libraries: Box<dyn FnMut() -> Option<Vec<u8>>>,
    pub read_strings: Box<dyn FnMut() -> Option<Strings>>,
    pub source_directories: Vec<String>,
    pub localization_directory: Option<String>,
    pub theme_override_path: Option<String>,
    pub debounce: Duration,
    pub longest_delay: Duration,
    pub baseline_check: Option<BaselineCheck>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            prelude: String::new(),
            prelude_path: None,
            prelude_families_path: None,
            libraries: Vec::new(),
            libraries_path: None,
            read_prelude: Box::new(|| None),
            read_libraries: Box::new(|| None),
            read_strings: Box::new(|| None),
            source_directories: vec!["packages".to_string()],
            localization_directory: None,
            theme_override_path: None,
            debounce: Duration::from_millis(150),
            longest_delay: Duration::from_secs(1),
            baseline_check: None,
        }
    }
}

struct Input {
    source: Vec<u8>,
    prelude: String,
    libraries: u64,
    modules: BTreeMap<String, Vec<u8>>,
    failed: bool,
}

#[derive(Clone, PartialEq)]
struct FileStamp {
    number: Option<u64>,
    size: u64,
    date: Option<SystemTime>,
}

impl FileStamp {
    fn of(path: &str) -> Option<Self> {
        let facts = fs::metadata(path).ok()?;
        #[cfg(unix)]
        let number = {
            use std::os::unix::fs::MetadataExt;
            Some(facts.ino())
        };
        #[cfg(not(unix))]
        let number = None;
        Some(Self {
            number,
            size: facts.len(),
            date: facts.modified().ok(),
        })
    }
}

/// `LoomLiveRegistry`: the checkout's screens, compiled again when the files under them change.
pub struct LiveRegistry<C: Compiler> {
    pub revisions: LiveRevisions,
    root: PathBuf,
    rules: LiveRules,
    compiler: C,
    options: Options,
    current_prelude: String,
    strings: Strings,
    appearance: Appearance,
    current_libraries: Vec<u8>,
    libraries_revision: u64,
    libraries_are_bundled: bool,
    service_refused: bool,
    registered: BTreeMap<String, PathBuf>,
    paths: BTreeMap<String, String>,
    previous_inputs: BTreeMap<String, Input>,
    notified_sources: BTreeMap<String, Vec<u8>>,
    polled_files: BTreeMap<String, FileStamp>,
    poll_shared: Vec<String>,
    pending_paths: BTreeSet<String>,
    pending_rescan: bool,
    pending_since: Option<Duration>,
    flush_at: Option<Duration>,
    compile_counts: BTreeMap<String, u64>,
}

impl<C: Compiler> LiveRegistry<C> {
    /// Creates the registry and runs its first pass, the one Swift queues right after `init`: index the
    /// sources, read the prelude, libraries and appearance, and tell the observers of sources.
    pub fn new(root: &Path, mut options: Options, compiler: C) -> Self {
        let root = canonical(root);
        let absolute = |path: &str| join(&root, path);
        let rules = LiveRules {
            theme_path: options.theme_override_path.as_deref().map(absolute),
            prelude_path: options.prelude_path.as_deref().map(absolute),
            libraries_path: options.libraries_path.as_deref().map(absolute),
            prelude_families_directory: options
                .prelude_families_path
                .as_deref()
                .map(|path| absolute(path) + "/"),
        };
        let mut registry = Self {
            revisions: LiveRevisions::new(),
            rules,
            compiler,
            current_prelude: options.prelude.clone(),
            strings: Strings::new(),
            appearance: Appearance::default(),
            current_libraries: options.libraries.clone(),
            libraries_revision: 0,
            libraries_are_bundled: true,
            service_refused: false,
            registered: BTreeMap::new(),
            paths: BTreeMap::new(),
            previous_inputs: BTreeMap::new(),
            notified_sources: BTreeMap::new(),
            polled_files: BTreeMap::new(),
            poll_shared: Vec::new(),
            pending_paths: BTreeSet::new(),
            pending_rescan: false,
            pending_since: None,
            flush_at: None,
            compile_counts: BTreeMap::new(),
            root,
            options: {
                options.longest_delay = options.longest_delay.max(options.debounce);
                options
            },
        };
        registry.index_sources();
        registry.reload_prelude();
        if registry.reload_libraries() {
            let ids: BTreeSet<String> = registry
                .registered
                .keys()
                .cloned()
                .chain(registry.revisions.snapshot_ids())
                .collect();
            registry.reload(&ids, &BTreeSet::new());
        }
        for id in registry.revisions.observed_ids() {
            if id.starts_with(SOURCE_PREFIX) {
                registry.revisions.notify(&id);
            }
        }
        registry.reload_appearance();
        registry.poll_shared = registry.shared_poll_paths();
        registry
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn compiler(&self) -> &C {
        &self.compiler
    }

    pub fn prelude(&self) -> &str {
        &self.current_prelude
    }

    pub fn libraries(&self) -> &[u8] {
        &self.current_libraries
    }

    pub fn declarations_changed(&self) -> bool {
        !self.libraries_are_bundled
    }

    pub fn libraries_revision(&self) -> u64 {
        self.libraries_revision
    }

    pub fn appearance(&self) -> &Appearance {
        &self.appearance
    }

    pub fn source_url(&self, id: &str) -> Option<&str> {
        self.paths.get(id).map(String::as_str)
    }

    pub fn checkout_source(&self, id: &str) -> Option<String> {
        self.source_url(id)
            .and_then(|path| self.read_source(Path::new(path)))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn observe_libraries(&self, handler: impl FnMut() + 'static) -> Subscription {
        self.revisions.subscribe(LIBRARIES_ID, handler)
    }

    pub fn observe_mocks(&self, handler: impl FnMut() + 'static) -> Subscription {
        self.revisions.subscribe(MOCKS_ID, handler)
    }

    pub fn observe_appearance(&self, handler: impl FnMut() + 'static) -> Subscription {
        self.revisions.subscribe(APPEARANCE_ID, handler)
    }

    pub fn observe_prelude(&self, handler: impl FnMut() + 'static) -> Subscription {
        self.revisions.subscribe(PRELUDE_ID, handler)
    }

    /// Subscribes to the text of a source file (`.source:id`), as the editor does.
    pub fn observe_source(&self, id: &str, handler: impl FnMut() + 'static) -> Subscription {
        self.revisions
            .subscribe(&format!("{SOURCE_PREFIX}{id}"), handler)
    }

    pub fn open_screen_ids(&self) -> Vec<String> {
        self.revisions
            .observed_ids()
            .into_iter()
            .filter(|id| !id.starts_with('.'))
            .collect()
    }

    pub fn mock_url(&self, id: &str) -> Option<PathBuf> {
        let source = self.source_url(id)?;
        let stem = delete_extension(source);
        ["mock.json", "mock.loom"]
            .iter()
            .map(|extension| PathBuf::from(format!("{stem}.{extension}")))
            .find(|path| path.exists())
    }

    pub fn localization_keys(&self, language: &str) -> Vec<String> {
        self.strings
            .get(language)
            .map(|keys| keys.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn localized(&self, key: &str, language: &str) -> Option<&str> {
        self.strings.get(language)?.get(key).map(String::as_str)
    }

    pub fn compilations(&self, id: &str) -> u64 {
        self.compile_counts.get(id).copied().unwrap_or(0)
    }

    /// Registers a bundled screen and compiles its checkout, if it is new.
    pub fn register(&mut self, id: &str, bundled_source: &Path) {
        if self.registered.contains_key(id) {
            return;
        }
        self.registered
            .insert(id.to_string(), bundled_source.to_path_buf());
        self.reload(&BTreeSet::from([id.to_string()]), &BTreeSet::new());
    }

    /// File events as the host gets them. The batch is flushed once it is quiet for the debounce, or the
    /// longest delay after the first event of the burst.
    pub fn deliver(&mut self, changed_paths: &[String], rescan: bool, now: Duration) {
        let relevant: Vec<&String> = changed_paths
            .iter()
            .filter(|path| self.rules.is_watched(path))
            .collect();
        if !rescan && relevant.is_empty() {
            return;
        }
        self.pending_paths.extend(relevant.into_iter().cloned());
        self.pending_rescan = self.pending_rescan || rescan;
        let first = *self.pending_since.get_or_insert(now);
        self.flush_at = Some((now + self.options.debounce).min(first + self.options.longest_delay));
    }

    /// When the scheduled flush is due, if one is.
    pub fn next_flush(&self) -> Option<Duration> {
        self.flush_at
    }

    /// Runs the scheduled flush if it is due at `now`.
    pub fn run_due(&mut self, now: Duration) {
        if self.flush_at.is_some_and(|due| due <= now) {
            self.flush_pending();
        }
    }

    pub fn flush_pending(&mut self) {
        let paths = std::mem::take(&mut self.pending_paths);
        let rescan = std::mem::take(&mut self.pending_rescan);
        self.pending_since = None;
        self.flush_at = None;
        self.changed(&paths, rescan);
    }

    /// One pass of the polling that stands in for file events: stamps of the shared files, the open
    /// screens and the modules they may import, against the stamps of the pass before.
    pub fn poll(&mut self, now: Duration) {
        let watched: Vec<String> = self
            .revisions
            .observed_ids()
            .iter()
            .filter_map(|id| id.strip_prefix(SOURCE_PREFIX))
            .map(str::to_string)
            .collect();
        let mut ids: BTreeSet<&String> = self.registered.keys().collect();
        ids.extend(watched.iter());
        let sources: Vec<String> = ids
            .into_iter()
            .filter_map(|id| self.paths.get(id).cloned())
            .collect();
        let directories: BTreeSet<String> = sources
            .iter()
            .filter(|path| {
                let id = file_name(&delete_extension(path)).to_string();
                self.previous_inputs.get(&id).is_some_and(|input| {
                    may_import_modules(&String::from_utf8_lossy(&input.source))
                })
            })
            .map(|path| directory_of(path))
            .collect();
        let mut modules = Vec::new();
        for directory in &directories {
            enumerate(Path::new(directory), &mut |path, _| {
                if path
                    .extension()
                    .is_some_and(|extension| extension == "loom")
                {
                    modules.push(path.to_string_lossy().into_owned());
                }
            });
        }
        let mut next = BTreeMap::new();
        for path in self.poll_shared.iter().chain(&sources).chain(&modules) {
            if let Some(stamp) = FileStamp::of(path) {
                next.insert(path.clone(), stamp);
            }
        }
        let known: BTreeSet<&String> = next.keys().chain(self.polled_files.keys()).collect();
        let changes: Vec<String> = known
            .into_iter()
            .filter(|path| next.get(*path) != self.polled_files.get(*path))
            .cloned()
            .collect();
        self.polled_files = next;
        if !changes.is_empty() {
            self.deliver(&changes, false, now);
        }
    }

    fn shared_poll_paths(&self) -> Vec<String> {
        let localizations: Vec<PathBuf> = self
            .options
            .localization_directory
            .as_ref()
            .and_then(|directory| fs::read_dir(join(&self.root, directory)).ok())
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        let families: Vec<String> = self
            .rules
            .prelude_families_directory
            .as_ref()
            .map(|directory| {
                let mut names: Vec<String> = fs::read_dir(directory)
                    .map(|entries| {
                        entries
                            .flatten()
                            .map(|entry| entry.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                names.retain(|name| LiveRules::has_suffix(name, ".loom"));
                names.sort();
                names
                    .into_iter()
                    .map(|name| format!("{directory}{name}"))
                    .collect()
            })
            .unwrap_or_default();
        let strings = localizations
            .iter()
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "lproj")
            })
            .map(|path| {
                path.join("Localizable.strings")
                    .to_string_lossy()
                    .into_owned()
            });
        [&self.rules.theme_path, &self.rules.prelude_path]
            .into_iter()
            .flatten()
            .cloned()
            .chain(families)
            .chain(self.rules.libraries_path.clone())
            .chain(strings)
            .collect()
    }

    fn theme_path(&self) -> Option<PathBuf> {
        self.options
            .theme_override_path
            .as_ref()
            .map(|path| PathBuf::from(join(&self.root, path)))
    }

    fn reload_appearance(&mut self) {
        let next = match self.theme_path().filter(|path| path.exists()) {
            Some(path) => fs::read(path)
                .ok()
                .and_then(|bytes| Appearance::decode(&bytes)),
            None => Some(Appearance::default()),
        };
        let next_strings = (self.options.read_strings)();
        let changed = next.as_ref().is_some_and(|next| self.appearance != *next)
            || next_strings
                .as_ref()
                .is_some_and(|next| self.strings != *next);
        if let Some(next) = next {
            self.appearance = next;
        }
        if let Some(next) = next_strings {
            self.strings = next;
        }
        if changed {
            self.revisions.notify(APPEARANCE_ID);
        }
    }

    fn index_sources(&mut self) {
        let packages = self.root.join("packages");
        let mut indexed: BTreeMap<String, String> = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        let mut entries: Vec<PathBuf> = fs::read_dir(&packages)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| !hidden(path))
                    .collect()
            })
            .unwrap_or_default();
        entries.sort();
        for package in entries {
            enumerate(&package.join("Sources"), &mut |file, _| {
                let name = file
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let path = file.to_string_lossy().into_owned();
                if name.ends_with(".loom")
                    && name.len() > ".loom".len()
                    && !name.ends_with(".test.loom")
                    && !name.ends_with(".mock.loom")
                    && !self.rules.is_prelude_family(&path)
                {
                    let id = file_name(&delete_extension(&path)).to_string();
                    if indexed.insert(id.clone(), path).is_some() {
                        ambiguous.insert(id);
                    }
                }
            });
        }
        for id in ambiguous {
            indexed.remove(&id);
        }
        self.paths = indexed;
    }

    fn reload_prelude(&mut self) {
        let next = (self.options.read_prelude)().unwrap_or_else(|| self.options.prelude.clone());
        let changed = self.current_prelude != next;
        self.current_prelude = next;
        if changed {
            self.revisions.notify(PRELUDE_ID);
        }
    }

    fn reload_libraries(&mut self) -> bool {
        if self.rules.libraries_path.is_none() {
            return false;
        }
        let Some(next) = (self.options.read_libraries)() else {
            return false;
        };
        let changed = self.current_libraries != next;
        if changed {
            self.libraries_are_bundled = next == self.options.libraries;
            self.current_libraries = if self.libraries_are_bundled {
                self.options.libraries.clone()
            } else {
                next
            };
            self.libraries_revision += 1;
            self.revisions.notify(LIBRARIES_ID);
        }
        changed
    }

    fn changed(&mut self, changed_paths: &BTreeSet<String>, rescan: bool) {
        let change = LiveChange::new(changed_paths, rescan, &self.rules);
        if change.reloads_prelude {
            self.reload_prelude();
        }
        let libraries_changed = change.reloads_libraries && self.reload_libraries();
        if change.reloads_appearance {
            self.reload_appearance();
        }
        if change.reloads_mocks {
            self.revisions.notify(MOCKS_ID);
        }

        let indexed = self.paths.clone();
        let ids: BTreeSet<String> = self
            .registered
            .keys()
            .cloned()
            .chain(self.revisions.snapshot_ids())
            .collect();
        if change.needs_index(&indexed.values().cloned().collect()) {
            self.index_sources();
        }
        let location = |id: &str| self.paths.get(id).or_else(|| indexed.get(id)).cloned();
        let source_ids = change.source_ids(location);
        let dependents: BTreeSet<String> = ids
            .iter()
            .filter(|id| {
                let Some(input) = self.previous_inputs.get(*id) else {
                    return false;
                };
                if !may_import_modules(&String::from_utf8_lossy(&input.source)) {
                    return false;
                }
                let Some(source) = self.paths.get(*id).or_else(|| indexed.get(*id)) else {
                    return false;
                };
                change.touches_imports(source)
            })
            .cloned()
            .collect();
        for id in self.revisions.observed_ids() {
            let Some(source_id) = id.strip_prefix(SOURCE_PREFIX) else {
                continue;
            };
            if !(rescan || source_ids.iter().any(|candidate| candidate == source_id)) {
                continue;
            }
            let bytes = self
                .source_url(source_id)
                .and_then(|path| self.read_source(Path::new(path)));
            if bytes.is_some() && self.notified_sources.get(source_id) == bytes.as_ref() {
                continue;
            }
            match bytes {
                Some(bytes) => {
                    self.notified_sources.insert(source_id.to_string(), bytes);
                }
                None => {
                    self.notified_sources.remove(source_id);
                }
            }
            self.revisions.notify(&id);
        }
        let (next, retrying) = change.recompiles(&ids, &source_ids, &dependents, libraries_changed);
        self.reload(&next, &retrying);
    }

    fn read_source(&self, path: &Path) -> Option<Vec<u8>> {
        let file = canonical(path);
        let prefix = format!("{}/", self.root.to_string_lossy());
        if !file.to_string_lossy().starts_with(&prefix) {
            return None;
        }
        let info = fs::metadata(&file).ok()?;
        if !info.is_file() || info.len() > MEBIBYTE {
            return None;
        }
        let data = fs::read(&file).ok()?;
        (data.len() as u64 <= MEBIBYTE).then_some(data)
    }

    fn reload(&mut self, ids: &BTreeSet<String>, retrying_failures: &BTreeSet<String>) {
        if ids.is_empty() {
            return;
        }
        let prelude = self.current_prelude.clone();
        let libraries = self.current_libraries.clone();
        let libraries_revision = self.libraries_revision;
        let compiles_in_process = !self.libraries_are_bundled || self.service_refused;
        let observed = self.revisions.observed_ids();
        let order: Vec<String> = ids
            .intersection(&observed)
            .chain(ids.difference(&observed))
            .cloned()
            .collect();
        for id in order {
            let path = self.source_url(&id).map(PathBuf::from);
            let bundled = self.registered.get(&id).cloned();
            let has_snapshot = self
                .revisions
                .snapshot(&id)
                .is_some_and(|snapshot| snapshot.has_document());
            let Some(path) = path.filter(|path| path.exists()) else {
                self.previous_inputs.remove(&id);
                if has_snapshot {
                    self.revisions.publish_retained(&id, false);
                }
                continue;
            };
            let Some(data) = self.read_source(&path) else {
                continue;
            };
            if let Some(previous) = self.previous_inputs.get(&id)
                && previous.source == data
                && previous.prelude == prelude
                && previous.libraries == libraries_revision
                && !(previous.failed && retrying_failures.contains(&id))
                && current_modules(&previous.modules) == previous.modules
            {
                continue;
            }
            let source = String::from_utf8_lossy(&data).into_owned();
            if prelude == self.options.prelude
                && let Some(bundled) = &bundled
                && fs::read(bundled).ok().as_ref() == Some(&data)
                && let Some(modules) = self.bundled_modules(&source, &path, bundled)
            {
                self.previous_inputs.insert(
                    id.clone(),
                    Input {
                        source: data,
                        prelude: prelude.clone(),
                        libraries: libraries_revision,
                        modules,
                        failed: false,
                    },
                );
                if has_snapshot {
                    self.revisions.publish_retained(&id, false);
                }
                continue;
            }
            let mut recorded = BTreeMap::new();
            *self.compile_counts.entry(id.clone()).or_default() += 1;
            let directory = PathBuf::from(directory_of(&path.to_string_lossy()));
            let source_id = canonical(&path).to_string_lossy().into_owned();
            let outcome = self.compile(
                &source,
                &source_id,
                &prelude,
                &libraries,
                compiles_in_process,
                &directory,
                &mut recorded,
            );
            let outcome =
                outcome.and_then(
                    |document| match (&bundled, &mut self.options.baseline_check) {
                        (Some(bundled), Some(check)) => check(&id, &document, bundled)
                            .map(|()| document)
                            .map_err(|message| CompileFailure {
                                message,
                                transient: false,
                            }),
                        _ => Ok(document),
                    },
                );
            match outcome {
                Ok(document) => {
                    self.previous_inputs.insert(
                        id.clone(),
                        Input {
                            source: data,
                            prelude: prelude.clone(),
                            libraries: libraries_revision,
                            modules: recorded,
                            failed: false,
                        },
                    );
                    self.revisions.publish_compiled(&id, document);
                }
                Err(failure) if failure.transient => {
                    self.previous_inputs.remove(&id);
                }
                Err(_) => {
                    self.previous_inputs.insert(
                        id.clone(),
                        Input {
                            source: data,
                            prelude: prelude.clone(),
                            libraries: libraries_revision,
                            modules: recorded,
                            failed: true,
                        },
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn compile(
        &mut self,
        source: &str,
        source_id: &str,
        prelude: &str,
        libraries: &[u8],
        in_process: bool,
        directory: &Path,
        recorded: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<Vec<u8>, CompileFailure> {
        let mut resolver = file_resolver(directory, recorded);
        let first = self.compiler.compile(
            source,
            source_id,
            prelude,
            libraries,
            in_process,
            &mut resolver,
        );
        match first {
            Err(failure) if failure.transient && !in_process => {
                self.service_refused = true;
                self.compiler
                    .compile(source, source_id, prelude, libraries, true, &mut resolver)
            }
            other => other,
        }
    }

    fn bundled_modules(
        &mut self,
        source: &str,
        path: &Path,
        bundled: &Path,
    ) -> Option<BTreeMap<String, Vec<u8>>> {
        if !may_import_modules(source) {
            return Some(BTreeMap::new());
        }
        let root = PathBuf::from(directory_of(&path.to_string_lossy()));
        let built = PathBuf::from(directory_of(&bundled.to_string_lossy()));
        let prefix = format!("{}/", resolved_file(&root).to_string_lossy());
        let mut recorded = BTreeMap::new();
        let source_id = canonical(path).to_string_lossy().into_owned();
        let loads = {
            let mut resolver = file_resolver(&root, &mut recorded);
            self.compiler
                .loads_only_modules(source, &source_id, &mut resolver)
        };
        if !loads {
            return None;
        }
        recorded
            .iter()
            .all(|(file, bytes)| {
                file.strip_prefix(&prefix)
                    .and_then(|relative| fs::read(built.join(relative)).ok())
                    .as_ref()
                    == Some(bytes)
            })
            .then_some(recorded)
    }
}

fn may_import_modules(source: &str) -> bool {
    source.contains(".loom") && source.contains("import")
}

fn current_modules(recorded: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    recorded
        .keys()
        .filter_map(|path| fs::read(path).ok().map(|bytes| (path.clone(), bytes)))
        .collect()
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// `FileManager.enumerator(skipsHiddenFiles)`: every entry below the directory, symbolic links not followed.
fn enumerate(directory: &Path, visit: &mut dyn FnMut(&Path, bool)) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !hidden(path))
        .collect();
    entries.sort();
    for entry in entries {
        let is_directory = fs::symlink_metadata(&entry).is_ok_and(|info| info.is_dir());
        visit(&entry, is_directory);
        if is_directory {
            enumerate(&entry, visit);
        }
    }
}

fn join(root: &Path, relative: &str) -> String {
    format!(
        "{}/{}",
        root.to_string_lossy().trim_end_matches('/'),
        relative
    )
}

/// `LoomLiveRegistry.canonicalURL`: the real path, or the standardized one when it does not exist.
fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        let mut normal = PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::ParentDir => {
                    normal.pop();
                }
                std::path::Component::CurDir => {}
                other => normal.push(other.as_os_str()),
            }
        }
        normal
    })
}

/// `LoomModules.fileResolver`: modules are read below the screen's directory, and each one read is recorded.
fn file_resolver<'a>(
    root: &Path,
    recorded: &'a mut BTreeMap<String, Vec<u8>>,
) -> impl FnMut(&str, Option<&str>) -> Result<ModuleSource, String> + 'a {
    let root = resolved_file(root);
    let mut prefix = root.to_string_lossy().into_owned();
    if !prefix.ends_with('/') {
        prefix.push('/');
    }
    move |path, importer| {
        let base = match importer {
            Some(importer) => {
                let Some(relative) = importer.strip_prefix(&prefix) else {
                    return Err("module importer leaves the source directory".to_string());
                };
                PathBuf::from(directory_of(&join(&root, relative)))
            }
            None => root.clone(),
        };
        let file = resolved_file(&PathBuf::from(join(&base, path)));
        let Some(relative) = file
            .to_string_lossy()
            .strip_prefix(&prefix)
            .map(str::to_string)
        else {
            return Err("module path leaves the source directory".to_string());
        };
        let info = match fs::metadata(&file) {
            Ok(info) => info,
            Err(error) => return Err(error.to_string()),
        };
        if !info.is_file() || info.len() > MEBIBYTE {
            return Err("module must be a regular file of at most 1 MiB".to_string());
        }
        let bytes = fs::read(&file).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MEBIBYTE {
            return Err("module must be at most 1 MiB".to_string());
        }
        let binary = file.extension().is_some_and(|extension| {
            let extension = extension.to_string_lossy().to_lowercase();
            extension == "ase" || extension == "aseprite"
        });
        let text = if binary {
            String::new()
        } else {
            String::from_utf8(bytes.clone())
                .map_err(|_| "module must be UTF-8 and at most 1 MiB".to_string())?
        };
        recorded.insert(file.to_string_lossy().into_owned(), bytes.clone());
        let _ = relative;
        Ok(ModuleSource {
            id: file.to_string_lossy().into_owned(),
            text,
            bytes: binary.then_some(bytes),
        })
    }
}
