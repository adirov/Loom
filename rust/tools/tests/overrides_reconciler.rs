//! Port of `OverrideReconcilerTests`: the real Loom compiler, a signed override folder, and a clock that
//! only moves when the test says so.

use loom_compiler::Trust;
use loom_tools::overrides::{
    Outcome, OverrideRecord, State, Versioning,
    loom_compiler_host::LoomCompiler,
    module_overrides::{Origin, ScreenResolver},
    reconciler::Reconciler,
    record::sha256_text,
    signing::Signer,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

const V1: &str = "state on = false
VStack {
    Text(\"title\")
    Text(\"one\")
    Text(\"two\")
    Text(\"three\")
    Text(\"four\")
    Text(\"five\")
    Toggle(value: on)
}";

struct Shared {
    build: String,
    abi: String,
    revision: i64,
    served: BTreeMap<String, String>,
    bases: BTreeMap<String, String>,
    clock: f64,
}

fn directory() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "reconciler-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

struct Fixture {
    shared: Rc<RefCell<Shared>>,
    reconciler: Reconciler<LoomCompiler>,
}

fn compile(source: &str) -> Option<loom_compiler::Document> {
    let libraries = loom_compiler::libraries::Libraries::standard();
    let options = loom_compiler::Options {
        trust: Trust::User,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .ok()
        .map(|c| c.document)
}

impl Fixture {
    fn new() -> Self {
        let shared = Rc::new(RefCell::new(Shared {
            build: "100".into(),
            abi: "a".repeat(64),
            revision: 0,
            served: BTreeMap::new(),
            bases: BTreeMap::from([("s".to_owned(), V1.to_owned())]),
            clock: 1_700_000_000.0,
        }));
        let key: Vec<u8> = (0..32u8)
            .map(|i| i.wrapping_mul(5).wrapping_add(1))
            .collect();
        let signer = Rc::new(Signer::new(move || Some(key.clone())));
        let mut resolver = ScreenResolver::new(
            Some(directory()),
            None,
            Some(signer),
            true,
            LoomCompiler::default(),
        );
        let clock = shared.clone();
        resolver.folder.now = Some(Rc::new(move || {
            let mut shared = clock.borrow_mut();
            shared.clock += 1.0;
            shared.clock
        }));
        let bases = shared.clone();
        let bundled = shared.clone();
        let now = shared.clone();
        let reconciler = Reconciler::new(
            resolver,
            move |id| bases.borrow().bases.get(id).cloned(),
            move |id| {
                bundled
                    .borrow()
                    .bases
                    .get(id)
                    .and_then(|source| compile(source))
            },
            move || {
                let mut shared = now.borrow_mut();
                shared.clock += 1.0;
                shared.clock
            },
        );
        let mut fixture = Self { shared, reconciler };
        fixture.refresh();
        fixture
    }

    fn resolver(&self) -> &ScreenResolver<LoomCompiler> {
        &self.reconciler.resolver
    }

    fn refresh(&mut self) {
        let (build, abi) = {
            let shared = self.shared.borrow();
            (shared.build.clone(), shared.abi.clone())
        };
        let mut versioning = Versioning::new("beta", &build, &abi);
        let revision = self.shared.clone();
        versioning.revision = Rc::new(move || revision.borrow().revision);
        let served = self.shared.clone();
        versioning.screen =
            Rc::new(move |id| served.borrow().served.get(id).cloned().unwrap_or_default());
        self.reconciler.resolver.versioning = Some(versioning);
        self.reconciler.resolver.sync_folder();
    }

    fn write(&self, id: &str, source: &str, request: &str, base: &str) {
        self.resolver()
            .folder
            .write_override(id, source, request, Some(base), State::Current)
            .unwrap();
    }

    fn bundled(&self, id: &str) -> loom_compiler::Document {
        let source = self
            .shared
            .borrow()
            .bases
            .get(id)
            .cloned()
            .unwrap_or_else(|| V1.into());
        compile(&source).expect("the bundled source compiles")
    }

    fn origin(&self, id: &str) -> Origin {
        self.resolver().resolve(id, &self.bundled(id)).1
    }

    fn shown(&self, id: &str) -> bool {
        matches!(self.origin(id), Origin::Override(_))
    }

    fn set_build(&mut self, build: &str) {
        self.shared.borrow_mut().build = build.into();
        self.refresh();
    }

    fn set_abi(&mut self, abi: String) {
        self.shared.borrow_mut().abi = abi;
        self.refresh();
    }

    fn record(&self, id: &str) -> Option<OverrideRecord> {
        self.resolver().folder.record(id)
    }
}

fn mine(base: &str) -> String {
    base.replace("Text(\"title\")", "Text(\"my title\")")
}

#[test]
fn never_shows_a_change_whose_base_changed() {
    let mut f = Fixture::new();
    f.write("s", &mine(V1), "", V1);
    assert!(f.shown("s"));
    f.set_build("101");
    let origin = f.origin("s");
    let Origin::RejectedOverride(_, why) = &origin else {
        panic!("a stale copy was shown")
    };
    assert!(why.contains("beta 100"), "{why}");
    assert!(
        origin.is_outdated(),
        "hosts switch to the new screen for an outdated copy"
    );
    assert!(
        !Origin::RejectedOverride("/x".into(), "signature does not match".into()).is_outdated()
    );
    f.set_build("100");
    f.shared
        .borrow_mut()
        .served
        .insert("s".into(), "c".repeat(64));
    f.shared.borrow_mut().revision = 7;
    assert!(
        !f.shown("s"),
        "a channel revision that changed the screen hides the stale copy"
    );
    f.shared.borrow_mut().served.remove("s");
    assert!(
        f.shown("s"),
        "a revision that didn't touch the screen keeps it"
    );
    f.set_abi("b".repeat(64));
    assert!(
        !f.shown("s"),
        "an ABI change hides the copy until it is checked again"
    );
}

#[test]
fn unknown_base_is_hidden_and_queued() {
    let mut f = Fixture::new();
    let versioning = f.reconciler.resolver.versioning.take();
    f.reconciler.resolver.sync_folder();
    f.resolver()
        .folder
        .write_override("s", &mine(V1), "", None, State::Current)
        .unwrap();
    f.reconciler.resolver.versioning = versioning;
    f.reconciler.resolver.sync_folder();
    assert!(f.record("s").is_none());
    let Origin::RejectedOverride(_, why) = f.origin("s") else {
        panic!("an override without a record was shown")
    };
    assert!(why.contains("unknown"), "{why}");
    assert!(
        matches!(f.reconciler.reconcile("s"), Outcome::Pending(_)),
        "an unknown base must queue a redo"
    );
    let record = f.record("s").unwrap();
    assert_eq!(record.state, State::Pending);
    assert!(record.base.is_none());
    assert_eq!(
        f.reconciler
            .pending()
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>(),
        ["s"]
    );
    assert!(!f.shown("s"));
}

#[test]
fn clean_merge_is_reapplied() {
    let mut f = Fixture::new();
    f.write("s", &mine(V1), "rename the title", V1);
    assert_eq!(f.reconciler.reconcile("s"), Outcome::Current);
    assert!(f.reconciler.stale_ids(None).is_empty());
    let v2 = V1.replace("Text(\"five\")", "Text(\"five, fixed\")");
    f.shared.borrow_mut().bases.insert("s".into(), v2.clone());
    f.set_build("101");
    assert!(!f.shown("s"));
    assert_eq!(f.reconciler.stale_ids(None), ["s"]);
    assert_eq!(
        f.reconciler.reconcile_all(None),
        BTreeMap::from([("s".to_owned(), Outcome::Reapplied)])
    );
    assert!(f.reconciler.stale_ids(None).is_empty());
    assert_eq!(f.reconciler.previous_source("s").unwrap(), mine(&v2));
    let record = f.record("s").unwrap();
    assert_eq!(record.state, State::Reapplied);
    assert_eq!(record.base.as_ref().map(|b| b.build.as_str()), Some("101"));
    assert_eq!(record.request, "rename the title");
    assert_eq!(record.base_source, sha256_text(&v2));
    assert!(f.shown("s"));
    assert_eq!(f.reconciler.reconcile("s"), Outcome::Current);
}

#[test]
fn unchanged_source_follows_a_build_or_abi_change() {
    let mut f = Fixture::new();
    f.write("s", &mine(V1), "", V1);
    let abi = "d".repeat(64);
    f.shared.borrow_mut().abi = abi.clone();
    f.set_build("102");
    assert_eq!(f.reconciler.reconcile("s"), Outcome::Reapplied);
    assert_eq!(f.record("s").unwrap().base.unwrap().abi, abi);
    assert!(f.shown("s"));
}

#[test]
fn abi_change_that_breaks_the_change_queues_a_redo() {
    let mut f = Fixture::new();
    let ours = V1.replace("Text(\"title\")", "Text(\"title \\(on)\")");
    f.write("s", &ours, "", V1);
    let v2 = V1.replace("state on = false", "state on = false\nstate count = 0");
    f.shared.borrow_mut().bases.insert("s".into(), v2.clone());
    f.set_abi("e".repeat(64));
    assert_eq!(
        f.reconciler.reconcile("s"),
        Outcome::Reapplied,
        "a new state slot merges cleanly"
    );
    assert!(
        f.reconciler
            .previous_source("s")
            .unwrap()
            .contains("state count = 0")
    );

    let v3 = v2
        .replace("state on = false", "state enabled = false")
        .replace("Toggle(value: on)", "Toggle(value: enabled)");
    f.shared.borrow_mut().bases.insert("s".into(), v3);
    f.set_abi("f".repeat(64));
    let Outcome::Pending(reason) = f.reconciler.reconcile("s") else {
        panic!("a merge that no longer compiles must not be shown")
    };
    assert!(reason.contains("fails the checks"), "{reason}");
    assert!(!f.shown("s"));
}

#[test]
fn conflict_queues_a_redo_and_the_redo_completes_it() {
    let mut f = Fixture::new();
    f.write("s", &mine(V1), "rename the title", V1);
    let v2 = V1.replace("Text(\"title\")", "Text(\"Title\")");
    f.shared.borrow_mut().bases.insert("s".into(), v2.clone());
    f.set_build("101");
    let Outcome::Pending(reason) = f.reconciler.reconcile("s") else {
        panic!("a conflict must queue a redo")
    };
    assert!(reason.contains("conflicts"), "{reason}");
    assert!(!f.shown("s"));
    assert_eq!(
        f.reconciler.reconcile("s"),
        Outcome::Pending(reason.clone())
    );
    let queued = f.reconciler.pending();
    assert_eq!(
        queued.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["s"]
    );
    assert_eq!(queued[0].request, "rename the title");
    assert_eq!(queued[0].base.as_ref().unwrap().build, "100");

    f.reconciler.mark_redo_requested("s");
    assert_eq!(f.record("s").unwrap().attempts, 1);
    assert!(f.record("s").unwrap().redo_requested.is_some());

    f.reconciler
        .mark_failed("s", "could not find the title")
        .unwrap();
    assert_eq!(f.record("s").unwrap().state, State::Failed);
    assert_eq!(
        f.reconciler.reconcile("s"),
        Outcome::Failed("could not find the title".into())
    );
    assert!(f.reconciler.pending().is_empty());
    f.reconciler.retry("s").unwrap();
    assert_eq!(
        f.reconciler
            .pending()
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["s"]
    );

    let redone = v2.replace("Text(\"Title\")", "Text(\"my title\")");
    f.write("s", &redone, "rename the title", &v2);
    let record = f.record("s").unwrap();
    assert_eq!(record.state, State::Current);
    assert_eq!(record.attempts, 0);
    assert_eq!(record.request, "rename the title");
    assert_eq!(record.base.unwrap().build, "101");
    assert!(f.shown("s"));
    assert!(f.reconciler.pending().is_empty());
}

#[test]
fn missing_new_source_keeps_the_new_screen() {
    let f = Fixture::new();
    f.write("s", &mine(V1), "", V1);
    f.shared
        .borrow_mut()
        .served
        .insert("s".into(), "9".repeat(64));
    f.shared.borrow_mut().revision = 12;
    f.shared.borrow_mut().bases.remove("s");
    let Outcome::Pending(reason) = f.reconciler.reconcile("s") else {
        panic!("expected a pending change")
    };
    assert!(reason.contains("not available"), "{reason}");
    assert!(!f.shown("s"));
    f.shared.borrow_mut().served.remove("s");
    f.shared.borrow_mut().bases.insert("s".into(), V1.into());
    assert_eq!(
        f.reconciler.reconcile("s"),
        Outcome::Reapplied,
        "when the old screen returns, the change comes back"
    );
    assert!(f.shown("s"));
}

#[test]
fn locked_screens_stay_locked() {
    let mut f = Fixture::new();
    f.shared
        .borrow_mut()
        .bases
        .insert("auth.phone".into(), V1.into());
    f.write("auth.phone", &mine(V1), "", V1);
    f.reconciler.resolver.locked_screen = Some(Rc::new(|id: &str| id.starts_with("auth.")));
    f.set_build("101");
    assert_eq!(
        f.reconciler.reconcile("auth.phone"),
        Outcome::Skipped("locked screen".into())
    );
    assert_eq!(f.origin("auth.phone"), Origin::Bundled);
}

#[test]
fn legacy_pending_record_recovers_when_new_build_has_the_same_base_source() {
    let mut f = Fixture::new();
    f.write("s", &mine(V1), "", V1);
    let mut record = f.record("s").unwrap();
    record.diff = String::new();
    record.state = State::Pending;
    f.resolver().folder.write_record(&record).unwrap();
    f.set_build("101");
    assert_eq!(f.reconciler.reconcile("s"), Outcome::Reapplied);
    assert_eq!(f.resolver().active_override_source("s"), Some(mine(V1)));
    assert!(!f.record("s").unwrap().diff.is_empty());
}
