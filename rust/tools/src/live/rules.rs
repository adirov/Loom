use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::paths::{delete_extension, directory_of, enumerate, file_name, hidden, path_text, resolved_file};

/// `LoomLiveRules`: which files of a checkout the live registry watches.
#[derive(Clone, Debug, Default)]
pub struct LiveRules {
    pub theme_path: Option<String>,
    pub prelude_path: Option<String>,
    pub libraries_path: Option<String>,
    pub prelude_families_directory: Option<String>,
}

impl LiveRules {
    pub fn index_sources(&self, root: &Path) -> BTreeMap<String, String> {
        let packages = root.join("packages");
        let prelude = self.prelude_path.as_deref().map(|file| resolved_file(Path::new(file)));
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
                let path = path_text(file);
                if name.ends_with(".loom")
                    && name.len() > ".loom".len()
                    && !name.ends_with(".test.loom")
                    && !name.ends_with(".mock.loom")
                    && !self.is_prelude_family(&path)
                    && prelude.as_ref().is_none_or(|core| *core != resolved_file(file))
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
        indexed
    }

    pub fn is_watched(&self, path: &str) -> bool {
        if self.libraries_path.as_deref() == Some(path)
            || self.theme_path.as_deref() == Some(path)
            || self.prelude_path.as_deref() == Some(path)
        {
            return true;
        }
        if Self::is_strings(path) || Self::is_mock(path) {
            return !Self::contains_build_directory(path);
        }
        Self::is_screen_source(path) && !Self::contains_build_directory(path)
    }

    pub fn is_prelude_family(&self, path: &str) -> bool {
        match &self.prelude_families_directory {
            Some(directory) => {
                path.starts_with(directory.as_str()) && Self::has_suffix(path, ".loom")
            }
            None => false,
        }
    }

    pub fn is_strings(path: &str) -> bool {
        Self::has_suffix(path, "/Localizable.strings")
    }

    pub fn is_mock(path: &str) -> bool {
        Self::has_suffix(path, ".mock.json") || Self::has_suffix(path, ".mock.loom")
    }

    pub fn is_screen_source(path: &str) -> bool {
        Self::has_suffix(path, ".loom")
            && !Self::has_suffix(path, ".test.loom")
            && !Self::has_suffix(path, ".mock.loom")
    }

    /// The suffix is compared on the UTF-8 bytes, like the Swift code, not on characters.
    pub fn has_suffix(path: &str, suffix: &str) -> bool {
        path.as_bytes().ends_with(suffix.as_bytes())
    }

    pub fn contains_build_directory(path: &str) -> bool {
        const BUILD: &[u8] = b"/.build/";
        path.as_bytes()
            .windows(BUILD.len())
            .any(|window| window == BUILD)
    }
}

/// `LoomLiveChange`: what one batch of file events asks the registry to redo.
#[derive(Clone, Debug)]
pub struct LiveChange {
    pub rescan: bool,
    pub sources: BTreeSet<String>,
    pub reloads_prelude: bool,
    pub reloads_libraries: bool,
    pub reloads_appearance: bool,
    pub reloads_mocks: bool,
}

impl LiveChange {
    pub fn new(changes: &BTreeSet<String>, rescan: bool, rules: &LiveRules) -> Self {
        let sources = changes
            .iter()
            .filter(|path| LiveRules::is_screen_source(path) && !rules.is_prelude_family(path))
            .cloned()
            .collect();
        let has = |path: &Option<String>| path.as_ref().is_some_and(|path| changes.contains(path));
        Self {
            rescan,
            sources,
            reloads_prelude: rescan
                || has(&rules.prelude_path)
                || changes.iter().any(|path| rules.is_prelude_family(path)),
            reloads_libraries: rescan || has(&rules.libraries_path),
            reloads_appearance: rescan
                || changes.iter().any(|path| {
                    LiveRules::is_strings(path) || rules.theme_path.as_deref() == Some(path)
                }),
            reloads_mocks: rescan || changes.iter().any(|path| LiveRules::is_mock(path)),
        }
    }

    pub fn needs_index(&self, indexed_paths: &BTreeSet<String>) -> bool {
        self.rescan
            || self
                .sources
                .iter()
                .any(|path| !indexed_paths.contains(path))
    }

    /// The screen ids of the changed sources whose own file is the changed one; one id per changed path.
    pub fn source_ids(&self, location: impl Fn(&str) -> Option<String>) -> Vec<String> {
        self.sources
            .iter()
            .map(|path| file_name(&delete_extension(path)).to_string())
            .filter(|id| location(id).is_some_and(|file| self.sources.contains(&file)))
            .collect()
    }

    pub fn touches_imports(&self, source: &str) -> bool {
        // At the root this is "//", exactly as `URL.path + "/"` gives it in Swift.
        let directory = directory_of(source) + "/";
        self.sources.iter().any(|path| path.starts_with(&directory))
    }

    /// The screens to recompile and the failed ones to retry.
    pub fn recompiles(
        &self,
        known: &BTreeSet<String>,
        source_ids: &[String],
        dependents: &BTreeSet<String>,
        libraries_changed: bool,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let sources: BTreeSet<String> = source_ids.iter().cloned().collect();
        let ids = if self.reloads_prelude || libraries_changed {
            known.union(&sources).cloned().collect()
        } else {
            sources.union(dependents).cloned().collect()
        };
        (
            ids,
            if self.rescan {
                known.clone()
            } else {
                dependents.clone()
            },
        )
    }
}
