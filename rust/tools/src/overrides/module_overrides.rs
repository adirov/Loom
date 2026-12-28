//! Port of `Sources/LoomUI/Portable/ModuleOverrides.swift` and of the part of `ScreenResolver.swift` it leans on:
//! overrides of shared modules, which reach a screen through its imports, and the checks of a changed screen.
//!
//! The compiler is a trait (`Compiler`); the module catalog, the clock and the folder are fields, not globals.

use super::{
    compile_cache::{Answer, CompileCache, Failure, Inputs, Modules},
    module_catalog::SourceCatalog,
    record::Versioning,
    signing::Signer,
    storage::Folder,
};
use crate::live::paths::{path_text, resolved_file};
use loom_compiler::{ModuleSource, Trust};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    time::SystemTime,
};

const MEBIBYTE: u64 = 1_048_576;

/// What the screen resolver needs from the Loom compiler and the libraries.
pub trait Compiler {
    type Doc: Clone;

    /// `LoomCompilation.document`: the modules are only given when the source may import some.
    fn compile(
        &self,
        source: &str,
        prelude: Option<&str>,
        trust: Trust,
        refuses_sensitive: bool,
        modules: Option<Modules>,
        source_id: Option<&str>,
    ) -> Result<Self::Doc, Failure>;

    /// `libraries.violation(document, trust:)`.
    fn violation(&self, doc: &Self::Doc, trust: Trust, refuses_sensitive: bool) -> Option<String>;

    /// The names of the state a document keeps.
    fn state_names(&self, doc: &Self::Doc) -> Vec<String>;

    /// Whether the document says `meta sensitive`.
    fn is_sensitive(&self, doc: &Self::Doc) -> bool;

    /// `LoomScreenContract(bundled).accepts(LoomScreenContract(candidate))`.
    fn accepts(&self, bundled: &Self::Doc, candidate: &Self::Doc) -> bool;

    /// The candidate with the bundled screen's `meta` and title (what a skin's page takes over).
    fn keep_identity(&self, candidate: Self::Doc, bundled: &Self::Doc) -> Self::Doc;

    /// A comparable form of the libraries in use, for the compile cache.
    fn libraries(&self, refuses_sensitive: bool) -> BTreeMap<String, String>;
}

/// `LoomScreenOrigin`, the cases the override checks produce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Bundled,
    Skin,
    Override(PathBuf),
    RejectedOverride(PathBuf, String),
    UserPrelude(PathBuf),
    UserPreludeFallback(PathBuf, String),
}

impl Origin {
    pub fn user_change_url(&self) -> Option<&Path> {
        match self {
            Origin::Override(url) | Origin::UserPrelude(url) => Some(url),
            _ => None,
        }
    }

    pub fn is_user_change(&self) -> bool {
        self.user_change_url().is_some()
    }

    pub fn is_outdated(&self) -> bool {
        matches!(self, Origin::RejectedOverride(_, reason) if reason.starts_with(super::storage::OUTDATED_PREFIX))
    }
}

pub type ModuleResolver = Rc<dyn Fn(&str, Option<&str>) -> Answer>;
pub type Active = BTreeMap<String, (PathBuf, Vec<u8>)>;

pub fn may_import_modules(source: &str) -> bool {
    source.contains(".loom") && source.contains("import")
}

fn error_text(error: &std::io::Error) -> String {
    error.to_string()
}

/// `LoomModules.fileResolver`: modules are read below `root`; a missing `.loom` file falls back, and a file
/// `use_local` refuses is answered by the fallback too.
pub fn file_resolver(
    root: &Path,
    fallback: Option<ModuleResolver>,
    use_local: Rc<dyn Fn(&str) -> bool>,
    validate: Option<Rc<dyn Fn(&Path, &[u8]) -> Result<(), String>>>,
) -> ModuleResolver {
    let root = resolved_file(root);
    let mut prefix = path_text(&root);
    if !prefix.ends_with('/') {
        prefix.push('/');
    }
    Rc::new(move |path: &str, importer: Option<&str>| -> Answer {
        let base = match importer {
            Some(importer) => {
                let Some(relative) = importer.strip_prefix(&prefix) else {
                    return Err("module importer leaves the source directory".into());
                };
                root.join(relative)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default()
            }
            None => root.clone(),
        };
        let file = resolved_file(&base.join(path));
        let Some(relative) = path_text(&file)
            .strip_prefix(prefix.as_str())
            .map(String::from)
        else {
            return Err("module path leaves the source directory".into());
        };
        let info = match fs::metadata(&file) {
            Ok(info) => info,
            Err(error) => {
                let is_loom = file
                    .extension()
                    .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("loom"));
                if error.kind() == std::io::ErrorKind::NotFound {
                    if let (Some(fallback), true) = (&fallback, is_loom) {
                        return Ok(ModuleSource {
                            id: path_text(&file),
                            text: fallback(&relative, None)?.text,
                        });
                    }
                }
                return Err(error_text(&error));
            }
        };
        if !info.is_file() || info.len() > MEBIBYTE {
            return Err("module must be a regular file of at most 1 MiB".into());
        }
        let bytes = fs::read(&file).map_err(|e| error_text(&e))?;
        if bytes.len() as u64 > MEBIBYTE {
            return Err("module must be at most 1 MiB".into());
        }
        let binary = file.extension().is_some_and(|e| {
            let e = e.to_string_lossy().to_lowercase();
            e == "ase" || e == "aseprite"
        });
        let text = if binary {
            String::new()
        } else {
            String::from_utf8(bytes.clone())
                .map_err(|_| "module must be UTF-8 and at most 1 MiB".to_string())?
        };
        if let Some(validate) = &validate {
            validate(&file, &bytes)?;
        }
        if !use_local(&relative) {
            let Some(fallback) = &fallback else {
                return Err(format!("no baseline module for {relative}"));
            };
            let baseline = fallback(&relative, None)?;
            return Ok(ModuleSource {
                id: path_text(&file),
                text: baseline.text,
            });
        }
        Ok(ModuleSource {
            id: path_text(&file),
            text,
        })
    })
}

type Listing = (SystemTime, u64, Vec<String>);
static LISTINGS: Mutex<BTreeMap<PathBuf, Listing>> = Mutex::new(BTreeMap::new());

/// `LoomScreenResolver`: the override folder with the compiler, the components prelude and the module catalog.
pub struct ScreenResolver<C: Compiler> {
    pub folder: Folder,
    pub compiler: C,
    pub prelude: Option<String>,
    pub override_trust: Trust,
    pub grants_app_access: bool,
    pub cache: Option<CompileCache<C::Doc>>,
    pub sources: Option<Arc<SourceCatalog>>,
    pub locked_screen: Option<Rc<dyn Fn(&str) -> bool>>,
    pub baseline_source: Option<Rc<dyn Fn(&str) -> Option<PathBuf>>>,
    pub versioning: Option<Versioning>,
    /// `LoomScreenResolver.activeSkin`
    pub active_skin: Option<Rc<dyn Fn() -> Option<super::resolver::Skin<C::Doc>>>>,
    /// `preludeLookup`
    pub prelude_lookup: Option<Rc<dyn super::resolver::PreludeLookup<C>>>,
}

impl<C: Compiler> ScreenResolver<C> {
    pub fn new(
        directory: Option<PathBuf>,
        prelude: Option<&str>,
        signer: Option<Rc<Signer>>,
        require_signatures: bool,
        compiler: C,
    ) -> Self {
        let mut folder = Folder::default();
        folder.directory = directory;
        folder.signer = signer;
        folder.require_signatures = require_signatures;
        Self {
            folder,
            compiler,
            prelude: prelude.map(str::to_owned),
            override_trust: Trust::User,
            grants_app_access: false,
            cache: None,
            sources: None,
            locked_screen: None,
            baseline_source: None,
            versioning: None,
            active_skin: None,
            prelude_lookup: None,
        }
    }

    pub fn directory(&self) -> Option<&Path> {
        self.folder.directory.as_deref()
    }

    pub fn document_trust(&self) -> Trust {
        if self.grants_app_access {
            Trust::App
        } else {
            self.override_trust
        }
    }

    pub fn refuses_sensitive(&self) -> bool {
        self.override_trust != Trust::App
    }

    /// Whether versions are tracked: not for an app-trusted resolver, and only with a versioning set.
    pub fn tracks_versions(&self) -> bool {
        self.override_trust != Trust::App && self.versioning.is_some()
    }

    pub fn current_base(&self, id: &str) -> Option<super::Base> {
        if self.override_trust == Trust::App {
            return None;
        }
        self.versioning
            .as_ref()
            .map(|versioning| versioning.base(id))
    }

    /// Copies the resolver's settings into the folder: versioning, and the locks (screens and modules).
    /// Call it again after changing `versioning`, `override_trust`, `sources` or `locked_screen`.
    pub fn sync_folder(&mut self) {
        self.folder.versioning = if self.override_trust == Trust::App {
            None
        } else {
            self.versioning.clone()
        };
        let trust = self.override_trust;
        let screen = self.locked_screen.clone();
        let sources = self.sources.clone();
        self.folder.locked = Some(Rc::new(move |id: &str| {
            if trust == Trust::App {
                return false;
            }
            screen.as_ref().is_some_and(|locked| locked(id))
                || sources.as_ref().is_some_and(|catalog| {
                    catalog.is_module(id) && catalog.lock_reason(id).is_some()
                })
        }));
    }

    pub fn is_locked(&self, id: &str) -> bool {
        self.folder.is_locked(id)
    }

    pub fn is_module(&self, id: &str) -> bool {
        self.sources
            .as_ref()
            .is_some_and(|catalog| catalog.is_module(id))
    }

    pub fn module_lock(&self, id: &str) -> Option<String> {
        let catalog = self
            .sources
            .as_ref()
            .filter(|catalog| catalog.is_module(id))?;
        catalog.lock_reason(id)
    }

    pub fn base_prelude(&self) -> Option<&str> {
        self.prelude.as_deref()
    }

    /// The signed `components.loom` joined to the prelude.
    pub fn user_components(&self) -> Option<String> {
        let path = self.folder.components_path()?;
        let data = self.folder.read_source(&path).ok()?;
        if self.folder.rejection(&path, &data).is_some() {
            return None;
        }
        let source = String::from_utf8(data).ok()?;
        let parts: Vec<&str> = self
            .base_prelude()
            .into_iter()
            .chain([source.as_str()])
            .collect();
        Some(parts.join("\n"))
    }

    pub fn effective_prelude(&self) -> Option<String> {
        self.user_components()
            .or_else(|| self.base_prelude().map(str::to_owned))
    }

    fn compile_document(
        &self,
        source: &str,
        prelude: Option<&str>,
        modules: Option<Modules>,
        source_id: Option<&str>,
    ) -> Result<C::Doc, Failure> {
        let modules = modules.filter(|_| may_import_modules(source));
        self.compiler.compile(
            source,
            prelude,
            self.document_trust(),
            self.refuses_sensitive(),
            modules,
            source_id,
        )
    }

    /// `LoomScreenResolver.compile`.
    pub fn compile(&self, source: &str) -> Result<C::Doc, Failure> {
        let prelude = self.effective_prelude();
        self.compile_document(source, prelude.as_deref(), None, None)
    }

    pub fn contract_violation(&self, candidate: &C::Doc, bundled: &C::Doc) -> Option<String> {
        let names = self.compiler.state_names(candidate);
        let missing: Vec<String> = self
            .compiler
            .state_names(bundled)
            .into_iter()
            .filter(|name| !names.contains(name))
            .collect();
        (!missing.is_empty()).then(|| format!("missing state: {}", missing.join(", ")))
    }

    pub fn change_refusal(&self, id: &str, bundled: Option<&C::Doc>) -> Option<String> {
        if self.is_locked(id) {
            return Some(format!("{id} is a locked screen and can't be changed"));
        }
        if self.override_trust != Trust::App
            && bundled.is_some_and(|doc| self.compiler.is_sensitive(doc))
        {
            return Some(format!("{id} is a sensitive screen and can't be changed"));
        }
        None
    }

    /// `LoomScreenResolver.validate`: why a changed source may not replace the bundled screen, or nil.
    pub fn validate(&self, id: &str, source: &str, bundled: &C::Doc) -> Option<String> {
        if let Some(problem) = self.change_refusal(id, Some(bundled)) {
            return Some(problem);
        }
        let prelude = self.effective_prelude();
        let candidate = match self.compile_override_source(id, source, prelude.as_deref(), false) {
            Ok(candidate) => candidate,
            Err(error) => return Some(error.message),
        };
        if let Some(problem) =
            self.compiler
                .violation(&candidate, self.document_trust(), self.refuses_sensitive())
        {
            return Some(problem);
        }
        self.contract_violation(&candidate, bundled)
    }

    fn source_id(&self, id: &str) -> Option<String> {
        self.directory().map(|directory| {
            path_text(&resolved_file(&directory.join(format!("{id}.loom"))))
        })
    }

    fn compile_override_source(
        &self,
        id: &str,
        source: &str,
        prelude: Option<&str>,
        cached: bool,
    ) -> Result<C::Doc, Failure> {
        let modules = may_import_modules(source)
            .then(|| self.override_module_resolver(Some(id), None))
            .flatten();
        let source_id = self.source_id(id);
        let compile = |modules: Option<Modules>| {
            self.compile_document(source, prelude, modules, source_id.as_deref())
        };
        let modules_ref = modules.as_deref().map(|resolver| resolver as Modules);
        match (&self.cache, cached) {
            (Some(cache), true) => {
                let libraries = self.compiler.libraries(self.refuses_sensitive());
                let inputs = Inputs {
                    source: source.as_bytes(),
                    prelude,
                    trust: self.document_trust(),
                    refuses_sensitive: self.refuses_sensitive(),
                    libraries: &libraries,
                    source_id: source_id.as_deref(),
                };
                cache.document(id, &inputs, modules_ref, compile)
            }
            _ => compile(modules_ref),
        }
    }

    /// `LoomScreenResolver.compileOverride`.
    pub fn compile_override(&self, id: &str, data: &[u8]) -> Result<C::Doc, Failure> {
        let source =
            super::module_catalog::source_text(data, &format!("{id}.loom")).map_err(|message| {
                Failure {
                    message,
                    transient: false,
                }
            })?;
        let prelude = self.effective_prelude();
        self.compile_override_source(id, &source, prelude.as_deref(), true)
    }

    pub fn baseline_modules(&self, id: &str, bundled: Option<&Path>) -> Option<ModuleResolver> {
        let catalog = self.sources.as_ref();
        let path = bundled
            .map(Path::to_path_buf)
            .or_else(|| catalog.and_then(|catalog| catalog.path_of(id)))
            .or_else(|| self.baseline_source.as_ref().and_then(|lookup| lookup(id)))?;
        let validate = catalog.and_then(|catalog| catalog.validate()).map(|check| {
            Rc::new(move |path: &Path, data: &[u8]| check(path, data))
                as Rc<dyn Fn(&Path, &[u8]) -> Result<(), String>>
        });
        Some(file_resolver(
            path.parent().unwrap_or(Path::new("")),
            None,
            Rc::new(|_| true),
            validate,
        ))
    }

    pub fn override_module_resolver(
        &self,
        id: Option<&str>,
        bundled: Option<&Path>,
    ) -> Option<ModuleResolver> {
        let baseline = id.and_then(|id| self.baseline_modules(id, bundled));
        let Some(directory) = self.directory().map(Path::to_path_buf) else {
            return baseline;
        };
        let catalog = self.sources.clone();
        let active = self.active_module_overrides();
        let has_id = id.is_some();
        let folder = self.folder.clone();
        let use_local: Rc<dyn Fn(&str) -> bool> = Rc::new(move |relative: &str| {
            let Some(catalog) = catalog.as_ref().filter(|_| has_id) else {
                return true;
            };
            if relative.contains('/') || !relative.ends_with(".loom") {
                return true;
            }
            let module = &relative[..relative.len() - ".loom".len()];
            catalog.path_of(module).is_none() || active.contains_key(module)
        });
        let validate: Rc<dyn Fn(&Path, &[u8]) -> Result<(), String>> = Rc::new(
            move |path: &Path, data: &[u8]| match folder.rejection(path, data) {
                Some(problem) => Err(problem),
                None => Ok(()),
            },
        );
        Some(file_resolver(
            &directory,
            baseline,
            use_local,
            Some(validate),
        ))
    }

    /// `moduleOverrideIDs`: the module files of the override folder, listed again when its modification time or
    /// the catalog's generation changes.
    fn module_override_ids(&self, dir: &Path, catalog: &SourceCatalog) -> Vec<String> {
        let stamp = fs::metadata(dir).and_then(|info| info.modified()).ok();
        let generation = catalog.generation();
        if let Some(stamp) = stamp {
            let listings = LISTINGS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((cached, version, ids)) = listings.get(dir) {
                if *cached == stamp && *version == generation {
                    return ids.clone();
                }
            }
        }
        let names: Vec<String> = fs::read_dir(dir)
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
            .filter(|id| catalog.is_module(id))
            .collect();
        ids.sort();
        if let Some(stamp) = stamp {
            LISTINGS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(dir.to_path_buf(), (stamp, generation, ids.clone()));
        }
        ids
    }

    pub fn active_module_overrides(&self) -> Active {
        let (Some(dir), Some(catalog)) = (self.directory(), self.sources.as_ref()) else {
            return Active::new();
        };
        if !catalog.has_modules() {
            return Active::new();
        }
        let mut active = Active::new();
        for id in self.module_override_ids(dir, catalog) {
            if self.is_locked(&id) {
                continue;
            }
            let path = dir.join(format!("{id}.loom"));
            let Ok(data) = self.folder.read_source(&path) else {
                continue;
            };
            if self.folder.rejection(&path, &data).is_some()
                || self.folder.version_problem(&id, &data).is_some()
            {
                continue;
            }
            active.insert(id, (path, data));
        }
        active
    }

    /// `moduleResolver`: the resolver for a screen of a bundled folder; `substitute` replaces one module's text.
    pub fn module_resolver(
        &self,
        folder: Option<&Path>,
        active: Active,
        substitute: Option<(String, String)>,
    ) -> Option<ModuleResolver> {
        let directory = self.directory().map(Path::to_path_buf);
        let rejects = self.folder.clone();
        let override_files = directory.as_ref().map(|dir| {
            let rejects = rejects.clone();
            let validate: Rc<dyn Fn(&Path, &[u8]) -> Result<(), String>> = Rc::new(
                move |path: &Path, data: &[u8]| match rejects.rejection(path, data) {
                    Some(problem) => Err(problem),
                    None => Ok(()),
                },
            );
            file_resolver(dir, None, Rc::new(|_| true), Some(validate))
        });
        let bundled_files = folder.map(|folder| {
            let validate = self
                .sources
                .as_ref()
                .and_then(|catalog| catalog.validate())
                .map(|check| {
                    Rc::new(move |path: &Path, data: &[u8]| check(path, data))
                        as Rc<dyn Fn(&Path, &[u8]) -> Result<(), String>>
                });
            file_resolver(folder, None, Rc::new(|_| true), validate)
        });
        if override_files.is_none() && bundled_files.is_none() {
            return None;
        }
        let substitute_root = folder.map(Path::to_path_buf).or(directory);
        Some(Rc::new(
            move |path: &str, importer: Option<&str>| -> Answer {
                let relative = path.strip_prefix("./").unwrap_or(path);
                if !relative.ends_with(".loom") || relative.contains('/') {
                    if let Some(bundled) = &bundled_files {
                        return bundled(path, None);
                    }
                    let Some(overrides) = &override_files else {
                        return Err("no module folder".into());
                    };
                    return overrides(path, importer);
                }
                let id = &relative[..relative.len() - ".loom".len()];
                if let Some((target, text)) = &substitute {
                    if target == id {
                        let source_id = substitute_root
                            .as_ref()
                            .map(|root| {
                                resolved_file(root)
                                    .join(relative)
                                    .to_string_lossy()
                                    .into_owned()
                            })
                            .unwrap_or_else(|| relative.to_owned());
                        return Ok(ModuleSource {
                            id: source_id,
                            text: text.clone(),
                        });
                    }
                }
                if active.contains_key(id) {
                    if let Some(overrides) = &override_files {
                        return overrides(relative, None);
                    }
                }
                if let Some(bundled) = &bundled_files {
                    return bundled(relative, None);
                }
                let Some(overrides) = &override_files else {
                    return Err("no module folder".into());
                };
                overrides(relative, None)
            },
        ))
    }

    /// `checked`: the candidate when it passes the library and contract checks, else the bundled screen.
    pub fn checked(
        &self,
        path: &Path,
        bundled: &C::Doc,
        compile: impl FnOnce() -> Result<C::Doc, String>,
    ) -> (C::Doc, Origin) {
        match compile() {
            Ok(candidate) => {
                let problem = self
                    .compiler
                    .violation(&candidate, self.document_trust(), self.refuses_sensitive())
                    .or_else(|| self.contract_violation(&candidate, bundled));
                match problem {
                    Some(problem) => (
                        bundled.clone(),
                        Origin::RejectedOverride(path.to_path_buf(), problem),
                    ),
                    None => (candidate, Origin::Override(path.to_path_buf())),
                }
            }
            Err(error) => (
                bundled.clone(),
                Origin::RejectedOverride(path.to_path_buf(), error),
            ),
        }
    }

    /// `LoomScreenResolver.resolve` without skins and the prelude lookup: the override when it passes, else the
    /// bundled screen and why.
    pub fn resolve(&self, id: &str, bundled: &C::Doc) -> (C::Doc, Origin) {
        self.resolve_page(id, bundled, false)
    }

    /// `resolvePage`: the bundled screen, a skin's, the user's components', or the override of the screen.
    pub fn resolve_page(&self, id: &str, bundled: &C::Doc, opening: bool) -> (C::Doc, Origin) {
        if self.override_trust != Trust::App && self.compiler.is_sensitive(bundled) {
            if let Some(lookup) = &self.prelude_lookup {
                lookup.refuse(id);
            }
            return (bundled.clone(), Origin::Bundled);
        }
        let Some(path) = self.folder.override_path(id) else {
            if let Some(changed) = self.module_overridden(id, bundled) {
                return changed;
            }
            if let Some(skin) = self.active_skin.as_ref().and_then(|skin| skin()) {
                if self.skin_refusal(id, Some(bundled), &skin).is_some() {
                    return (bundled.clone(), Origin::Bundled);
                }
                if !self.takes_only_protected_components(&skin, id)
                    && let Some(candidate) = (skin.replacement)(id)
                {
                    if !self.compiler.accepts(bundled, &candidate) {
                        return (bundled.clone(), Origin::Bundled);
                    }
                    return (self.compiler.keep_identity(candidate, bundled), Origin::Skin);
                }
            }
            return self
                .prelude_lookup
                .as_ref()
                .and_then(|lookup| lookup.lookup(id, bundled, self, opening))
                .unwrap_or_else(|| (bundled.clone(), Origin::Bundled));
        };
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref()
            != Some("loom")
        {
            return (
                bundled.clone(),
                Origin::RejectedOverride(path, "only .loom source files are accepted".into()),
            );
        }
        self.checked(&path, bundled, || {
            let data = self.folder.read_source(&path).map_err(|e| e.to_string())?;
            if let Some(problem) = self
                .folder
                .rejection(&path, &data)
                .or_else(|| self.folder.version_problem(id, &data))
            {
                return Err(problem);
            }
            self.compile_override(id, &data)
                .map_err(|failure| failure.message)
        })
    }

    pub fn module_overridden(&self, id: &str, bundled: &C::Doc) -> Option<(C::Doc, Origin)> {
        let catalog = self
            .sources
            .as_ref()
            .filter(|catalog| catalog.has_modules())?;
        if self.is_locked(id) {
            return None;
        }
        let active = self.active_module_overrides();
        if active.is_empty() {
            return None;
        }
        let mut used: Vec<String> = catalog
            .closure(id)
            .into_iter()
            .filter(|module| active.contains_key(module))
            .collect();
        used.sort();
        let path = active.get(used.first()?)?.0.clone();
        let Some(served) = catalog.source_of(id) else {
            return Some((
                bundled.clone(),
                Origin::RejectedOverride(path, format!("the source of {id} is not available yet")),
            ));
        };
        let folder = served
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let prelude = self.effective_prelude();
        let source_id = path_text(&served.path);
        let modules = self.module_resolver(Some(&folder), active, None);
        let modules_ref = modules.as_deref().map(|resolver| resolver as Modules);
        let compile = |modules: Option<Modules>| {
            self.compile_document(&served.text, prelude.as_deref(), modules, Some(&source_id))
        };
        Some(self.checked(&path, bundled, || {
            match &self.cache {
                Some(cache) => {
                    let libraries = self.compiler.libraries(self.refuses_sensitive());
                    let inputs = Inputs {
                        source: served.text.as_bytes(),
                        prelude: prelude.as_deref(),
                        trust: self.document_trust(),
                        refuses_sensitive: self.refuses_sensitive(),
                        libraries: &libraries,
                        source_id: Some(&source_id),
                    };
                    cache.document(&format!("modules:{id}"), &inputs, modules_ref, compile)
                }
                None => compile(modules_ref),
            }
            .map_err(|failure| failure.message)
        }))
    }

    /// The screens that import a module, compiled with the module's new source in place of the file.
    pub fn compile_importers(
        &self,
        module: &str,
        source: &str,
        limit: usize,
    ) -> Vec<(String, Result<C::Doc, String>)> {
        let Some(catalog) = self.sources.as_ref() else {
            return Vec::new();
        };
        let active = self.active_module_overrides();
        let mut out = Vec::new();
        for screen in catalog.importers_of(module).into_iter().take(limit) {
            let Some(served) = catalog.source_of(&screen) else {
                continue;
            };
            let own = self.active_override_source(&screen);
            let folder = served
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let modules = self.module_resolver(
                Some(&folder),
                active.clone(),
                Some((module.to_owned(), source.to_owned())),
            );
            let source_id = match &own {
                None => Some(path_text(&served.path)),
                Some(_) => self.source_id(&screen),
            };
            let prelude = self.effective_prelude();
            let modules_ref = modules.as_deref().map(|resolver| resolver as Modules);
            let text = own.as_deref().unwrap_or(&served.text);
            let result = self
                .compile_document(text, prelude.as_deref(), modules_ref, source_id.as_deref())
                .map_err(|failure| failure.message);
            out.push((screen, result));
        }
        out
    }

    pub fn active_override_source(&self, id: &str) -> Option<String> {
        self.folder.active_override_source(id)
    }

    pub fn validate_module(&self, id: &str, source: &str) -> Option<String> {
        if let Some(problem) = self.module_lock(id) {
            return Some(problem);
        }
        let compiled = self.compile_importers(id, source, 8);
        if compiled.is_empty() {
            return Some(format!("no screen imports {id}"));
        }
        for (screen, result) in compiled {
            match result {
                Ok(document) => {
                    if let Some(problem) = self.compiler.violation(
                        &document,
                        self.document_trust(),
                        self.refuses_sensitive(),
                    ) {
                        return Some(format!("{screen}: {problem}"));
                    }
                }
                Err(error) => return Some(format!("{screen} does not compile with it: {error}")),
            }
        }
        None
    }

    pub fn module_dependents(
        &self,
        ids: &std::collections::BTreeSet<String>,
        screens: &std::collections::BTreeSet<String>,
    ) -> std::collections::BTreeSet<String> {
        SourceCatalog::module_dependents(ids, screens, self.sources.as_deref())
    }
}
