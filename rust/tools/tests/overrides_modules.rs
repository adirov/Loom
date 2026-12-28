//! Port of the cases of `ModuleOverrideTests` that don't go through the agent tools: the module catalog, the
//! module overrides a screen imports, the checks of a module change, the locks and the reapplication after an update.

use loom_compiler::{Document, Trust};
use loom_tools::overrides::{
    Outcome, State, Versioning,
    compile_cache::CompileCache,
    loom_compiler_host::LoomCompiler,
    module_catalog::{SourceCatalog, set_locked_screen},
    module_overrides::{Compiler, Origin, ScreenResolver, file_resolver},
    reconciler::Reconciler,
    signing::Signer,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

// Tests that set the process-wide locked screen run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

const HOME: &str = "import \"./list.loom\"
state rows = [\"Durov\", \"Telegram\"]
VStack {
    Text(\"News\")
    for row in rows {
        FeedRow(name: row)
    }
}";
const LIST: &str = "import \"./post.loom\"
component FeedRow(name) {
    VStack {
        PostHeader(name: name)
        Text(\"body\")
    }
}";
const POST: &str = "component PostHeader(name) {
    HStack {
        Text(\"AVATAR\")
        Text(name)
    }
}";
const VAULT: &str = "meta sensitive = true
import \"./vault.parts.loom\"
VStack {
    VaultRow()
}";
const VAULT_PARTS: &str = "component VaultRow() {
    Text(\"secret\")
}";
const LOCKED: &str = "import \"./locked.parts.loom\"
VStack {
    LockedRow()
}";
const LOCKED_PARTS: &str = "component LockedRow() {
    Text(\"passcode\")
}";

struct Host {
    resolver: Option<ScreenResolver<LoomCompiler>>,
    catalog: Arc<SourceCatalog>,
    folder: PathBuf,
    _guard: std::sync::MutexGuard<'static, ()>,
}

fn abi() -> String {
    "c".repeat(64)
}

impl Host {
    fn new() -> Host {
        let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "modules-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("NewsUI/Loom");
        fs::create_dir_all(&folder).unwrap();
        let files = [
            ("news.home", HOME),
            ("news.list", LIST),
            ("news.post", POST),
            ("vault", VAULT),
            ("vault.parts", VAULT_PARTS),
            ("locked", LOCKED),
            ("locked.parts", LOCKED_PARTS),
        ];
        let mut screens = BTreeMap::new();
        for (id, text) in files {
            let path = folder.join(format!("{id}.loom"));
            fs::write(
                &path,
                text.replace("./list.loom", "./news.list.loom")
                    .replace("./post.loom", "./news.post.loom"),
            )
            .unwrap();
            if ["news.home", "vault", "locked"].contains(&id) {
                screens.insert(id.to_owned(), path);
            }
        }
        let catalog = Arc::new(SourceCatalog::new());
        catalog.update(screens, None);
        set_locked_screen(Some(Arc::new(|id: &str| id == "locked")));
        let key: Vec<u8> = (0..32u8)
            .map(|i| i.wrapping_mul(5).wrapping_add(1))
            .collect();
        let signer = Rc::new(Signer::new(move || Some(key.clone())));
        let mut resolver = ScreenResolver::new(
            Some(root.join("overrides")),
            None,
            Some(signer),
            true,
            LoomCompiler::default(),
        );
        resolver.sources = Some(catalog.clone());
        resolver.locked_screen = Some(Rc::new(|id: &str| id == "locked"));
        resolver.versioning = Some(Versioning::new("beta", "100", &abi()));
        resolver.folder.now = Some(Rc::new(|| 1_700_000_000.0));
        resolver.sync_folder();
        Host {
            resolver: Some(resolver),
            catalog,
            folder,
            _guard: guard,
        }
    }

    fn resolver(&self) -> &ScreenResolver<LoomCompiler> {
        self.resolver.as_ref().unwrap()
    }

    fn bundled(&self, id: &str) -> Document {
        let served = self.catalog.source_of(id).expect("a source");
        let modules = file_resolver(&self.folder, None, Rc::new(|_| true), None);
        let resolver: &dyn Fn(&str, Option<&str>) -> _ = &*modules;
        LoomCompiler::default()
            .compile(
                &served.text,
                None,
                Trust::User,
                true,
                Some(resolver),
                Some(&served.path.to_string_lossy()),
            )
            .expect("the bundled screen compiles")
    }

    fn shown(&self, id: &str) -> (Document, Origin, Document) {
        let bundled = self.bundled(id);
        let (document, origin) = self.resolver().resolve(id, &bundled);
        (document, origin, bundled)
    }

    /// `loom_edit_screen` of a module: refused when the module is locked or breaks an importer, else written.
    fn edit(&self, id: &str, old: &str, new: &str) -> Result<(), String> {
        let resolver = self.resolver();
        if let Some(problem) = resolver.module_lock(id) {
            return Err(problem);
        }
        let current = resolver
            .active_override_source(id)
            .unwrap_or_else(|| self.catalog.source_of(id).unwrap().text);
        let next = current.replacen(old, new, 1);
        if let Some(problem) = resolver.validate_module(id, &next) {
            return Err(problem);
        }
        let base = self.catalog.source_of(id).unwrap().text;
        resolver
            .folder
            .write_override(id, &next, "remove the avatar", Some(&base), State::Current)
            .map_err(|e| e.to_string())
    }
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn an_unavailable_source_is_read_again_once_it_arrives() {
    let host = Host::new();
    let path = host.catalog.path_of("vault").unwrap();
    let catalog = Arc::new(SourceCatalog::new());
    let ready = Arc::new(Mutex::new(false));
    let flag = ready.clone();
    catalog.update(
        BTreeMap::from([("vault".to_owned(), path)]),
        Some(Arc::new(move |_, _| {
            if *flag.lock().unwrap() {
                Ok(())
            } else {
                Err("not yet".into())
            }
        })),
    );
    assert!(catalog.closure("vault").is_empty());
    assert!(catalog.importers_of("vault.parts").is_empty());
    assert!(catalog.lock_reason("vault.parts").is_none());
    *ready.lock().unwrap() = true;
    assert_eq!(catalog.closure("vault"), set(&["vault.parts"]));
    assert_eq!(catalog.importers_of("vault.parts"), ["vault"]);
    assert!(catalog.lock_reason("vault.parts").is_some());
}

#[test]
fn sources_with_crlf_line_endings_keep_their_imports_and_sensitivity() {
    use loom_tools::overrides::module_catalog::{is_sensitive, local_imports};
    assert_eq!(
        local_imports("import \"./a.loom\"\r\nimport \"./b.loom\"\r\nText(\"x\")"),
        ["a", "b"]
    );
    assert_eq!(local_imports("state x = 1\r\nimport \"./a.loom\""), ["a"]);
    assert!(is_sensitive(
        "import \"./a.loom\"\r\nmeta sensitive = true\r\nText(\"x\")"
    ));
}

#[test]
fn the_catalog_finds_modules_and_their_importers() {
    let host = Host::new();
    let catalog = &host.catalog;
    assert_eq!(
        catalog.module_ids(),
        ["locked.parts", "news.list", "news.post", "vault.parts"]
    );
    assert_eq!(
        catalog.closure("news.home"),
        set(&["news.list", "news.post"])
    );
    assert_eq!(catalog.importers_of("news.post"), ["news.home"]);
    let among = set(&["news.home", "vault"]);
    assert_eq!(
        host.resolver()
            .module_dependents(&set(&["news.post"]), &among),
        set(&["news.home"])
    );
    assert!(
        host.resolver()
            .module_dependents(&set(&["news.home"]), &among)
            .is_empty()
    );
    assert_eq!(
        loom_tools::overrides::module_catalog::local_imports(
            "import parts from \"./parts.loom\"\nimport \"./a.loom\"\nimport ui\nimport \"./x/y.loom\"\nText(\"import \\\"./no.loom\\\"\")"
        ),
        ["parts", "a"]
    );
}

#[test]
fn an_override_of_a_screen_that_imports_a_bundled_module_compiles() {
    let host = Host::new();
    let bundled = host.catalog.source_of("news.home").unwrap().text;
    let edited = bundled.replace("Text(\"News\")", "Text(\"Feed\")");
    assert_eq!(
        host.resolver()
            .validate("news.home", &edited, &host.bundled("news.home")),
        None
    );
    host.resolver()
        .folder
        .write_override("news.home", &edited, "", Some(&bundled), State::Current)
        .unwrap();
    let (document, origin, bundled) = host.shown("news.home");
    assert!(matches!(origin, Origin::Override(_)), "{origin:?}");
    assert!(document.nodes.len() == bundled.nodes.len());
}

#[test]
fn a_module_override_changes_the_importing_screen_and_removing_it_restores_it() {
    let host = Host::new();
    assert_eq!(host.catalog.importers_of("news.post"), ["news.home"]);
    let (before, origin, _) = host.shown("news.home");
    assert_eq!(origin, Origin::Bundled);
    host.edit("news.post", "Text(\"AVATAR\")\n", "").unwrap();
    let (changed, origin, bundled) = host.shown("news.home");
    let Origin::Override(path) = origin else {
        panic!("{origin:?}")
    };
    assert_eq!(path.file_name().unwrap(), "news.post.loom");
    assert!(
        changed.nodes.len() < bundled.nodes.len(),
        "the screen shows the edited module"
    );
    assert_eq!(before.nodes.len(), bundled.nodes.len());
    host.resolver().folder.remove_override("news.post").unwrap();
    let (restored, origin, bundled) = host.shown("news.home");
    assert_eq!(origin, Origin::Bundled);
    assert_eq!(restored.nodes.len(), bundled.nodes.len());
}

#[test]
fn override_imports_use_active_catalog_modules_and_recover_the_current_baseline() {
    let host = Host::new();
    let resolver = host.resolver();
    let baseline = host.catalog.source_of("news.post").unwrap().text;
    let custom = "component PostHeader(name) { Text(\"Custom\") }";
    resolver
        .folder
        .write_override("news.post", custom, "", Some(&baseline), State::Current)
        .unwrap();
    let imported = || -> Result<String, String> {
        let modules = resolver
            .override_module_resolver(Some("news.home"), None)
            .unwrap();
        modules("./news.post.loom", None).map(|source| source.text)
    };
    assert_eq!(imported().unwrap(), custom);
    let mut record = resolver.folder.record("news.post").unwrap();
    record.state = State::Pending;
    resolver.folder.write_record(&record).unwrap();
    assert_eq!(imported().unwrap(), baseline);
    let path = resolver.folder.override_path("news.post").unwrap();
    fs::remove_file(loom_tools::overrides::storage::signature_path(&path)).unwrap();
    assert!(imported().is_err());
}

#[test]
fn an_updated_bundled_module_reaches_a_screen_with_another_module_changed() {
    let mut host = Host::new();
    host.resolver.as_mut().unwrap().cache = Some(CompileCache::new());
    host.edit("news.post", "Text(\"AVATAR\")\n", "").unwrap();
    let bundled = host.bundled("news.home");
    let before = host.resolver().resolve("news.home", &bundled);
    let path = host.catalog.path_of("news.list").unwrap();
    fs::write(
        path,
        LIST.replace("./post.loom", "./news.post.loom")
            .replace("Text(\"body\")", "Text(\"body\")\nText(\"footer\")"),
    )
    .unwrap();
    let after = host.resolver().resolve("news.home", &bundled);
    assert_eq!(after.1, before.1);
    assert!(after.0.nodes.len() > before.0.nodes.len());
    assert!(host.resolver().cache.as_ref().unwrap().compiles() >= 2);
}

#[test]
fn a_module_edit_that_breaks_an_importer_is_refused() {
    let host = Host::new();
    let error = host
        .edit(
            "news.post",
            "component PostHeader(name)",
            "component Header(name)",
        )
        .unwrap_err();
    assert!(error.contains("news.home"), "{error}");
    assert_eq!(host.shown("news.home").1, Origin::Bundled);
}

#[test]
fn modules_inherit_the_lock_of_their_screens() {
    let host = Host::new();
    let locked = host
        .edit("locked.parts", "Text(\"passcode\")", "Text(\"pin\")")
        .unwrap_err();
    assert!(locked.contains("locked"), "{locked}");
    let sensitive = host
        .edit("vault.parts", "Text(\"secret\")", "Text(\"open\")")
        .unwrap_err();
    assert!(sensitive.contains("sensitive"), "{sensitive}");
    assert!(host.resolver().is_locked("locked.parts"));
    assert!(!host.resolver().is_locked("news.post"));
    assert!(
        host.resolver()
            .folder
            .write_override("locked.parts", LOCKED_PARTS, "", None, State::Current)
            .is_err()
    );
}

#[test]
fn a_module_change_is_reapplied_after_an_app_update() {
    let host = Host::new();
    host.edit("news.post", "Text(\"AVATAR\")\n", "").unwrap();
    let path = host.catalog.path_of("news.post").unwrap();
    fs::write(
        &path,
        format!("{POST}\ncomponent PostFooter() {{\n    Text(\"footer\")\n}}\n"),
    )
    .unwrap();
    let Host {
        resolver,
        catalog,
        folder,
        _guard,
    } = host;
    let mut resolver = resolver.unwrap();
    resolver.versioning = Some(Versioning::new("beta", "101", &abi()));
    resolver.sync_folder();
    let bases = catalog.clone();
    let reconciler = Reconciler::new(
        resolver,
        move |id| bases.source_of(id).map(|s| s.text),
        |_| None,
        || 1_700_000_100.0,
    );
    let host = Host {
        resolver: None,
        catalog,
        folder,
        _guard,
    };
    let _ = &host;
    assert_eq!(reconciler.reconcile("news.post"), Outcome::Reapplied);
    let merged = reconciler.previous_source("news.post").unwrap();
    assert!(!merged.contains("AVATAR"));
    assert!(merged.contains("PostFooter"));
}

#[test]
fn lock_reason_knows_locked_screens() {
    let host = Host::new();
    assert!(host.catalog.lock_reason("locked.parts").is_some());
    assert!(host.resolver().module_lock("locked.parts").is_some());
}
