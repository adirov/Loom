//! Port of `ScreenResolverTests` (the cases outside the module catalog and the compile cache, which
//! `overrides_modules.rs` and `overrides_cache.rs` hold): a change wins over the prelude, only signed copies
//! are shown, broken, outdated, locked and sensitive screens stay served, skins, protected components.

use loom_compiler::{Document, Trust};
use loom_tools::overrides::{
    State, Versioning,
    loom_compiler_host::LoomCompiler,
    module_catalog::set_locked_screen,
    module_overrides::{Origin, ScreenResolver},
    resolver::{PreludeLookup, Skin},
    signing::Signer,
};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

static SERIAL: Mutex<()> = Mutex::new(());

const BASE: &str = "state query = \"\"\nText(\"served\")";
const CHANGED: &str = "state query = \"\"\nText(\"changed\")";

type Resolver = ScreenResolver<LoomCompiler>;

#[derive(Default)]
struct Prelude {
    answer: RefCell<Option<(Document, Origin)>>,
    asked: RefCell<Vec<String>>,
    refused: RefCell<Vec<String>>,
}

impl PreludeLookup<LoomCompiler> for Prelude {
    fn refuse(&self, id: &str) {
        self.refused.borrow_mut().push(id.to_owned());
    }
    fn lookup(&self, id: &str, _: &Document, _: &Resolver, _: bool) -> Option<(Document, Origin)> {
        self.asked.borrow_mut().push(id.to_owned());
        self.answer.borrow().clone()
    }
}

struct Fixture {
    root: PathBuf,
    overrides: PathBuf,
    prelude: Rc<Prelude>,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    fn new() -> Self {
        let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "resolver-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        let overrides = root.join("overrides");
        fs::create_dir_all(&overrides).unwrap();
        set_locked_screen(None);
        Fixture {
            root,
            overrides,
            prelude: Rc::new(Prelude::default()),
            _guard: guard,
        }
    }

    fn resolver(&self) -> Resolver {
        let key: Vec<u8> = (0..32u8).collect();
        let signer = Rc::new(Signer::new(move || Some(key.clone())));
        let mut resolver = ScreenResolver::new(
            Some(self.overrides.clone()),
            None,
            Some(signer),
            true,
            LoomCompiler::default(),
        );
        resolver.prelude_lookup = Some(self.prelude.clone());
        resolver.folder.now = Some(Rc::new(|| 1_700_000_000.0));
        resolver.sync_folder();
        resolver
    }

    fn change(&self) -> PathBuf {
        self.overrides.join("news.loom")
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.overrides)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn compile(source: &str) -> Document {
    loom_compiler::compile(
        source,
        &loom_compiler::Options {
            trust: Trust::User,
            prelude: None,
            libraries: &loom_compiler::libraries::Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
}

fn same(a: &Document, b: &Document) -> bool {
    a.encoded().unwrap() == b.encoded().unwrap()
}

fn origin(resolver: &Resolver) -> Origin {
    let bundled = compile(BASE);
    let (document, origin) = resolver.resolve("news", &bundled);
    if origin.user_change_url().is_none() {
        assert!(same(&document, &bundled));
    }
    origin
}

fn rejected(path: &Path, why: &str) -> Origin {
    Origin::RejectedOverride(path.to_path_buf(), why.into())
}

#[test]
fn a_change_wins_over_the_prelude_and_the_prelude_over_the_served_screen() {
    let f = Fixture::new();
    let resolver = f.resolver();
    assert_eq!(origin(&resolver), Origin::Bundled);
    *f.prelude.answer.borrow_mut() = Some((
        compile("state query = \"\"\nText(\"styled\")"),
        Origin::UserPrelude(f.root.clone()),
    ));
    assert_eq!(origin(&resolver), Origin::UserPrelude(f.root.clone()));
    assert_eq!(*f.prelude.asked.borrow(), ["news", "news"]);
    resolver
        .folder
        .write_override("news", CHANGED, "", None, State::Current)
        .unwrap();
    let (document, shown) = resolver.resolve("news", &compile(BASE));
    assert_eq!(shown, Origin::Override(f.change()));
    assert!(same(&document, &compile(CHANGED)));
    assert_eq!(f.prelude.asked.borrow().len(), 2);
    resolver.folder.remove_override("news").unwrap();
    assert_eq!(origin(&resolver), Origin::UserPrelude(f.root.clone()));
    assert!(f.names().is_empty());
}

#[test]
fn only_a_signed_copy_is_shown() {
    let f = Fixture::new();
    let mut resolver = f.resolver();
    let write = |r: &Resolver| {
        r.folder
            .write_override("news", CHANGED, "", None, State::Current)
    };
    write(&resolver).unwrap();
    fs::write(f.change(), BASE).unwrap();
    assert_eq!(
        origin(&resolver),
        rejected(&f.change(), "signature does not match")
    );
    resolver.folder.signer = None;
    assert_eq!(origin(&resolver), rejected(&f.change(), "no signing key"));
    assert!(write(&resolver).is_err());
    fs::remove_file(f.overrides.join("news.loom.sig")).unwrap();
    assert_eq!(origin(&resolver), rejected(&f.change(), "not signed"));
    resolver.folder.require_signatures = false;
    assert_eq!(origin(&resolver), Origin::Override(f.change()));
}

#[test]
fn a_broken_change_keeps_the_served_screen_and_says_why() {
    let f = Fixture::new();
    let resolver = f.resolver();
    let write = |source: &str| {
        resolver
            .folder
            .write_override("news", source, "", None, State::Current)
    };
    write("Text(\"changed\")").unwrap();
    assert_eq!(
        origin(&resolver),
        rejected(&f.change(), "missing state: query")
    );
    write("Text(").unwrap();
    let Origin::RejectedOverride(url, reason) = origin(&resolver) else {
        panic!("a change that does not compile is shown")
    };
    assert_eq!(url, f.change());
    assert!(!reason.is_empty());
    write(&" ".repeat((1 << 20) + 1)).unwrap();
    assert_eq!(
        origin(&resolver),
        rejected(
            &f.change(),
            "expected a regular Loom source file of at most 1 MiB"
        )
    );
    resolver.folder.remove_override("news").unwrap();
    let binary = f.overrides.join("news.loomb");
    fs::write(&binary, [1]).unwrap();
    assert_eq!(
        origin(&resolver),
        rejected(&binary, "only .loom source files are accepted")
    );
    assert_eq!(
        resolver.write_override_binary("news", &[1]),
        Err("only .loom source files are accepted".into())
    );
    assert!(
        resolver
            .folder
            .write_override("../news", CHANGED, "", None, State::Current)
            .is_err()
    );
}

#[test]
fn a_change_of_another_version_of_the_screen_is_outdated() {
    let f = Fixture::new();
    let screen = Rc::new(RefCell::new("1".to_owned()));
    let mut resolver = f.resolver();
    let mut versioning = Versioning::new("beta", "100", "abi");
    let seen = screen.clone();
    versioning.screen = Rc::new(move |_| seen.borrow().clone());
    resolver.versioning = Some(versioning);
    resolver.sync_folder();
    resolver
        .folder
        .write_override("news", CHANGED, "bigger", Some(BASE), State::Current)
        .unwrap();
    assert_eq!(origin(&resolver), Origin::Override(f.change()));
    let mut record = resolver.folder.record("news").unwrap();
    assert_eq!(record.request, "bigger");
    assert_eq!(
        record.base_source,
        loom_tools::overrides::record::sha256_text(BASE)
    );
    *screen.borrow_mut() = "2".into();
    assert!(origin(&resolver).is_outdated());
    assert_eq!(resolver.active_override_source("news"), None);
    *screen.borrow_mut() = "1".into();
    record.state = State::Pending;
    resolver.folder.write_record(&record).unwrap();
    assert_eq!(
        origin(&resolver),
        rejected(
            &f.change(),
            "outdated: the change is waiting to be redone (pending)"
        )
    );
    fs::remove_file(resolver.folder.record_path("news")).unwrap();
    assert_eq!(
        origin(&resolver),
        rejected(
            &f.change(),
            "outdated: the change has no version record, so its base is unknown"
        )
    );
    assert!(!rejected(&f.change(), "not signed").is_outdated());
}

#[test]
fn locked_and_sensitive_screens_stay_served() {
    let f = Fixture::new();
    let mut resolver = f.resolver();
    let write = |r: &Resolver, source: &str| {
        r.folder
            .write_override("news", source, "", None, State::Current)
    };
    write(&resolver, CHANGED).unwrap();
    resolver.locked_screen = Some(Rc::new(|id: &str| id == "news"));
    resolver.sync_folder();
    assert_eq!(origin(&resolver), Origin::Bundled);
    assert!(write(&resolver, BASE).is_err());
    resolver.locked_screen = None;
    resolver.sync_folder();
    let sensitive = compile(&format!("meta sensitive = true\n{BASE}"));
    assert_eq!(resolver.resolve("news", &sensitive).1, Origin::Bundled);
    assert_eq!(*f.prelude.refused.borrow(), ["news"]);
    assert_eq!(
        resolver.validate("news", CHANGED, &sensitive),
        Some("news is a sensitive screen and can't be changed".into())
    );
    resolver.override_trust = Trust::App;
    resolver.sync_folder();
    assert_eq!(
        resolver.resolve("news", &sensitive).1,
        Origin::Override(f.change())
    );
    assert_eq!(f.prelude.refused.borrow().len(), 1);
}

fn skin(
    f: &Fixture,
    replacement: Rc<RefCell<Option<Document>>>,
    failed: Rc<RefCell<bool>>,
    locked: Rc<RefCell<bool>>,
) -> Skin<Document> {
    Skin {
        prelude: None,
        protected_prelude: None,
        source: f.root.join("ocean.skin"),
        is_locked: Rc::new(move |_| *locked.borrow()),
        is_protected: Rc::new(|_| false),
        replacement: Rc::new(move |_| replacement.borrow().clone()),
        failed: Rc::new(move |_| *failed.borrow()),
        official: false,
    }
}

#[test]
fn a_skin_replaces_only_a_screen_with_the_same_contract() {
    let f = Fixture::new();
    let replacement = Rc::new(RefCell::new(Some(compile(
        "state query = \"\"\nVStack { Text(\"styled\") }",
    ))));
    let (failed, locked) = (Rc::new(RefCell::new(false)), Rc::new(RefCell::new(false)));
    let skin = skin(&f, replacement.clone(), failed.clone(), locked.clone());
    let mut resolver = f.resolver();
    resolver.active_skin = Some(Rc::new(move || Some(skin.clone())));
    let bundled = compile(&format!("meta width = 320\n{BASE}"));
    let (document, shown) = resolver.resolve("news", &bundled);
    assert_eq!(shown, Origin::Skin);
    assert_eq!(document.meta, bundled.meta);
    assert_eq!(document.nodes, replacement.borrow().as_ref().unwrap().nodes);
    let bundled_origin = |resolver: &Resolver| origin(resolver);
    *failed.borrow_mut() = true;
    assert_eq!(bundled_origin(&resolver), Origin::Bundled);
    *failed.borrow_mut() = false;
    *locked.borrow_mut() = true;
    assert_eq!(bundled_origin(&resolver), Origin::Bundled);
    *locked.borrow_mut() = false;
    *replacement.borrow_mut() = Some(compile("Text(\"styled\")"));
    assert_eq!(bundled_origin(&resolver), Origin::Bundled);
    assert!(f.prelude.asked.borrow().is_empty());
    *replacement.borrow_mut() = None;
    assert_eq!(bundled_origin(&resolver), Origin::Bundled);
    assert_eq!(*f.prelude.asked.borrow(), ["news"]);
}

#[test]
fn a_protected_screen_takes_only_the_protected_components_of_a_skin() {
    let f = Fixture::new();
    let replacement = Rc::new(RefCell::new(Some(compile(CHANGED))));
    let mut skin = skin(
        &f,
        replacement,
        Rc::new(RefCell::new(false)),
        Rc::new(RefCell::new(false)),
    );
    skin.is_protected = Rc::new(|id| id == "news");
    skin.official = true;
    skin.protected_prelude = Some("b".into());
    let resolver = {
        let mut resolver = f.resolver();
        let shown = skin.clone();
        resolver.active_skin = Some(Rc::new(move || Some(shown.clone())));
        resolver
    };
    assert_eq!(origin(&resolver), Origin::Bundled);
    assert_eq!(*f.prelude.asked.borrow(), ["news"]);
    let bundled = compile(BASE);
    assert_eq!(resolver.skin_refusal("news", Some(&bundled), &skin), None);
    skin.protected_prelude = None;
    assert_eq!(
        resolver.skin_refusal("news", Some(&bundled), &skin),
        Some("news takes only the protected components of an official skin".into())
    );
    assert_eq!(resolver.skin_refusal("chat", Some(&bundled), &skin), None);
    assert_eq!(
        resolver.skin_refusal(
            "chat",
            Some(&compile(&format!("meta sensitive = true\n{BASE}"))),
            &skin
        ),
        Some("chat is a sensitive screen and never takes a skin".into())
    );
}

#[test]
fn accepted_components_follow_the_prelude() {
    let f = Fixture::new();
    let mut resolver = f.resolver();
    resolver.prelude = Some("let pad = 8".into());
    assert_eq!(resolver.effective_prelude().as_deref(), Some("let pad = 8"));
    resolver.folder.write_components("let pad = 20").unwrap();
    assert_eq!(
        resolver.effective_prelude().as_deref(),
        Some("let pad = 8\nlet pad = 20")
    );
    fs::write(f.overrides.join("components.loom"), "let pad = 30").unwrap();
    assert_eq!(resolver.user_components(), None);
    assert!(resolver.components_problem().is_some());
    assert_eq!(resolver.effective_prelude().as_deref(), Some("let pad = 8"));
    resolver.folder.remove_components().unwrap();
    assert!(f.names().is_empty());
    resolver.folder.directory = None;
    assert!(resolver.folder.write_components("let pad = 20").is_err());
}

#[test]
fn the_baseline_text_comes_from_the_bundled_folder() {
    let f = Fixture::new();
    let served = f.root.join("served");
    fs::create_dir_all(&served).unwrap();
    fs::write(served.join("news.loom"), BASE).unwrap();
    let mut resolver = f.resolver();
    assert_eq!(
        resolver
            .baseline_text("news", &served.join("news.loom"))
            .unwrap(),
        BASE
    );
    assert!(
        resolver
            .baseline_text("news", &served.join("gone.loom"))
            .is_err()
    );
    resolver.versioning = Some({
        let mut versioning = Versioning::new("beta", "1", "abi");
        versioning.baseline_modules = Some(Rc::new(|_| None));
        versioning
    });
    assert_eq!(
        resolver.baseline_text("news", &served.join("news.loom")),
        Err("no baseline source for news".into())
    );
}
