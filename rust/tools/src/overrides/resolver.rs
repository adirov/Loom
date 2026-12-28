//! The rest of `Sources/LoomUI/Portable/ScreenResolver.swift` that `module_overrides` does not hold: skins and
//! `skinRefusal`, the user's components prelude, the version checks of a shown copy, the baseline text of a
//! screen and the refusal of binary (`.loomb`) overrides.
//!
//! Left out: the file watcher and the app's skin loader (a `Skin` is given by `ScreenResolver::active_skin`).

use super::module_overrides::{Compiler, Origin, ScreenResolver};
use loom_compiler::Trust;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

/// `LoomScreenResolver.Skin`.
#[derive(Clone)]
pub struct Skin<Doc> {
    pub prelude: Option<String>,
    pub protected_prelude: Option<String>,
    pub source: PathBuf,
    pub is_locked: Rc<dyn Fn(&str) -> bool>,
    pub is_protected: Rc<dyn Fn(&str) -> bool>,
    pub replacement: Rc<dyn Fn(&str) -> Option<Doc>>,
    pub failed: Rc<dyn Fn(&str) -> bool>,
    pub official: bool,
}

/// `LoomPreludeLookup`: the user's own components, tried when a screen has no override.
pub trait PreludeLookup<C: Compiler> {
    fn refuse(&self, id: &str);
    fn lookup(
        &self,
        id: &str,
        bundled: &C::Doc,
        resolver: &ScreenResolver<C>,
        opening: bool,
    ) -> Option<(C::Doc, Origin)>;
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl<C: Compiler> ScreenResolver<C> {
    /// `LoomScreenResolver.versioning`'s `baselineModules`, else the bundled folder of the screen.
    pub fn baseline_modules_for(
        &self,
        id: &str,
        bundled: Option<&Path>,
    ) -> Option<super::module_overrides::ModuleResolver> {
        if let Some(modules) = self
            .versioning
            .as_ref()
            .and_then(|versioning| versioning.baseline_modules.as_ref())
        {
            return modules(id);
        }
        self.baseline_modules(id, bundled)
    }

    /// `baselineText`: the bundled source of a screen, with the baseline modules' view of it.
    pub fn baseline_text(&self, id: &str, bundled: &Path) -> Result<String, String> {
        let Some(modules) = self.baseline_modules_for(id, Some(bundled)) else {
            return Err(format!("no baseline source for {id}"));
        };
        modules(&file_name_of(bundled), None).map(|module| module.text)
    }

    /// `versionProblem`: why a shown copy no longer fits the running screen (`outdated: ...`), or nil.
    pub fn version_problem(&self, id: &str, data: &[u8]) -> Option<String> {
        self.folder.version_problem(id, data)
    }

    /// `writeOverride(id:binary:)`: only source files are kept.
    pub fn write_override_binary(&self, _id: &str, _data: &[u8]) -> Result<(), String> {
        Err("only .loom source files are accepted".into())
    }

    /// `Skin.takesOnlyProtectedComponents`
    pub fn takes_only_protected_components(&self, skin: &Skin<C::Doc>, id: &str) -> bool {
        (skin.is_locked)(id)
            || (skin.is_protected)(id)
            || self.locked_screen.as_ref().is_some_and(|locked| locked(id))
    }

    /// `skinRefusal`: why a screen takes no skin.
    pub fn skin_refusal(
        &self,
        id: &str,
        bundled: Option<&C::Doc>,
        skin: &Skin<C::Doc>,
    ) -> Option<String> {
        if self.module_lock(id).is_some() {
            return Some(format!("{id} is a locked module and can't be changed"));
        }
        if bundled.is_some_and(|doc| self.compiler.is_sensitive(doc)) {
            return Some(format!("{id} is a sensitive screen and never takes a skin"));
        }
        if (skin.failed)(id) {
            return Some(format!("{id} failed in the skin"));
        }
        if self.takes_only_protected_components(skin, id) && skin.protected_prelude.is_none() {
            return Some(format!(
                "{id} takes only the protected components of an official skin"
            ));
        }
        None
    }

    /// `componentsProblem`: why the user's `components.loom` is not used, or nil.
    pub fn components_problem(&self) -> Option<String> {
        let path = self.folder.components_path()?;
        std::fs::metadata(&path).ok()?;
        let data = match self.folder.read_source(&path) {
            Ok(data) => data,
            Err(error) => return Some(error.to_string()),
        };
        if let Some(problem) = self.folder.rejection(&path, &data) {
            return Some(problem);
        }
        super::module_catalog::source_text(&data, &file_name_of(&path)).err()
    }

    /// Whether the trust of the override folder gives the page the app's access.
    pub fn grants(&self) -> bool {
        self.document_trust() == Trust::App
    }
}
