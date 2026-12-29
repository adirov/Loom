#![forbid(unsafe_code)]

mod support;

use std::collections::{BTreeMap, BTreeSet};

use loom_tools::live::{LiveChange, LiveRules};

const THEME: &str = "/root/theme.json";
const PRELUDE: &str = "/root/Resources/prelude.loom";
const LIBRARIES: &str = "/root/libraries.json";

fn rules() -> LiveRules {
    LiveRules {
        theme_path: Some(THEME.into()),
        prelude_path: Some(PRELUDE.into()),
        libraries_path: Some(LIBRARIES.into()),
        prelude_families_directory: Some("/root/Resources/families/".into()),
    }
}

fn bare() -> LiveRules {
    LiveRules::default()
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

fn change(paths: &[&str], rescan: bool) -> LiveChange {
    LiveChange::new(&set(paths), rescan, &rules())
}

fn flags(change: &LiveChange) -> [bool; 4] {
    [
        change.reloads_prelude,
        change.reloads_libraries,
        change.reloads_appearance,
        change.reloads_mocks,
    ]
}

#[test]
fn suffix_matches_only_the_end_of_the_path() {
    assert!(LiveRules::has_suffix("/a/screen.loom", ".loom"));
    assert!(LiveRules::has_suffix(".loom", ".loom"));
    assert!(!LiveRules::has_suffix("loom", ".loom"));
    assert!(!LiveRules::has_suffix("", ".loom"));
    assert!(!LiveRules::has_suffix("/a/screen.loom.orig", ".loom"));
    assert!(!LiveRules::has_suffix("/a/screen.LOOM", ".loom"));
}

#[test]
fn screen_sources_and_mocks_are_told() {
    for source in [
        "/a/screen.loom",
        "/a b/экран one.loom",
        "/a/test.loom",
        "/a/mock.loom",
        "/a/screen.test.loom/real.loom",
    ] {
        assert!(LiveRules::is_screen_source(source), "{source}");
        assert!(!LiveRules::is_mock(source), "{source}");
    }
    for other in [
        "",
        "/a/screen.loomb",
        "/a/screen.test.loom",
        "/a/screen.Loom",
    ] {
        assert!(!LiveRules::is_screen_source(other), "{other}");
        assert!(!LiveRules::is_mock(other), "{other}");
    }
    for mock in ["/a/screen.mock.loom", "/a/screen.mock.json"] {
        assert!(!LiveRules::is_screen_source(mock), "{mock}");
        assert!(LiveRules::is_mock(mock), "{mock}");
    }
    assert!(LiveRules::is_strings("/a/ru.lproj/Localizable.strings"));
    assert!(!LiveRules::is_strings("/a/OldLocalizable.strings"));
    assert!(!LiveRules::is_strings("Localizable.strings"));
}

#[test]
fn build_directory_is_a_whole_component_at_any_depth() {
    for inside in [
        "/.build/a.loom",
        "/a/.build/debug/x/.build/a.loom",
        "a/.build/",
        "/пакет ы/.build/экран.loom",
    ] {
        assert!(LiveRules::contains_build_directory(inside), "{inside}");
    }
    for outside in [
        "",
        "/.build",
        ".build/a.loom",
        "/a.build/a.loom",
        "/a/.builds/a.loom",
        "/a/.Build/a.loom",
    ] {
        assert!(!LiveRules::contains_build_directory(outside), "{outside}");
    }
}

#[test]
fn watched_paths() {
    let rules = rules();
    for watched in [
        "/root/a.loom",
        "/root/a.mock.json",
        "/root/a.mock.loom",
        "/root/ru.lproj/Localizable.strings",
        THEME,
        PRELUDE,
        LIBRARIES,
        "/root/Resources/families/chat.loom",
    ] {
        assert!(rules.is_watched(watched), "{watched}");
    }
    for ignored in [
        "",
        "/root/a.swift",
        "/root/a.test.loom",
        "/root/other.json",
        "/root/Theme.json",
        "/root/.build/a.loom",
        "/root/.build/a.mock.json",
        "/root/.build/ru.lproj/Localizable.strings",
        "/root/.build/theme.json",
    ] {
        assert!(!rules.is_watched(ignored), "{ignored}");
    }
    for unset in ["", THEME, LIBRARIES] {
        assert!(!bare().is_watched(unset), "{unset}");
    }
}

#[test]
fn configured_files_are_watched_inside_a_build_directory() {
    let built = LiveRules {
        theme_path: Some("/r/.build/theme".into()),
        prelude_path: Some("/r/.build/prelude".into()),
        libraries_path: Some("/r/.build/libraries".into()),
        prelude_families_directory: None,
    };
    assert!(built.is_watched("/r/.build/theme"));
    assert!(built.is_watched("/r/.build/prelude"));
    assert!(built.is_watched("/r/.build/libraries"));
}

#[test]
fn prelude_families_are_loom_files_under_their_directory() {
    let rules = rules();
    assert!(rules.is_prelude_family("/root/Resources/families/chat.loom"));
    assert!(rules.is_prelude_family("/root/Resources/families/nested/chat.loom"));
    assert!(!rules.is_prelude_family("/root/Resources/families/chat.json"));
    assert!(!rules.is_prelude_family("/root/Resources/families.loom"));
    assert!(!rules.is_prelude_family("/root/Resources/familiesOld/chat.loom"));
    assert!(!bare().is_prelude_family("/root/Resources/families/chat.loom"));
}

#[test]
fn each_kind_of_change_reloads_its_own_part() {
    assert_eq!(flags(&change(&[], false)), [false, false, false, false]);
    assert_eq!(
        flags(&change(&["/root/a.loom"], false)),
        [false, false, false, false]
    );
    assert_eq!(
        flags(&change(&[PRELUDE], false)),
        [true, false, false, false]
    );
    assert_eq!(
        flags(&change(&["/root/Resources/families/chat.loom"], false)),
        [true, false, false, false]
    );
    assert_eq!(
        flags(&change(&[LIBRARIES], false)),
        [false, true, false, false]
    );
    assert_eq!(flags(&change(&[THEME], false)), [false, false, true, false]);
    assert_eq!(
        flags(&change(&["/root/ru.lproj/Localizable.strings"], false)),
        [false, false, true, false]
    );
    assert_eq!(
        flags(&change(&["/root/a.mock.json"], false)),
        [false, false, false, true]
    );
    assert_eq!(flags(&change(&[], true)), [true, true, true, true]);
    assert_eq!(
        flags(&LiveChange::new(
            &set(&[THEME, PRELUDE, LIBRARIES]),
            false,
            &bare()
        )),
        [false, false, false, false]
    );
}

#[test]
fn sources_leave_out_mocks_tests_and_families() {
    let paths = [
        "/root/a.loom",
        "/root/a.mock.loom",
        "/root/a.test.loom",
        "/root/Resources/families/chat.loom",
        THEME,
    ];
    assert_eq!(change(&paths, false).sources, set(&["/root/a.loom"]));
    assert_eq!(change(&paths, true).sources, set(&["/root/a.loom"]));
}

#[test]
fn an_unknown_source_or_a_rescan_needs_indexing() {
    assert!(!change(&["/root/a.loom"], false).needs_index(&set(&["/root/a.loom", "/root/b.loom"])));
    assert!(
        change(&["/root/a.loom", "/root/new.loom"], false).needs_index(&set(&["/root/a.loom"]))
    );
    assert!(change(&["/root/A.loom"], false).needs_index(&set(&["/root/a.loom"])));
    assert!(!change(&[THEME], false).needs_index(&set(&[])));
    assert!(change(&[], true).needs_index(&set(&[])));
}

#[test]
fn source_ids_name_only_the_files_their_screens_come_from() {
    let one = "/root/one/экран one.loom";
    let copy = "/root/two/экран one.loom";
    let other = "/root/one/other.loom";
    let unknown = "/root/one/unknown.loom";
    let locations: BTreeMap<&str, &str> =
        BTreeMap::from([("экран one", one), ("other", "/root/elsewhere/other.loom")]);
    let location = |id: &str| locations.get(id).map(|path| path.to_string());
    assert_eq!(
        change(&[one, other, unknown], false).source_ids(location),
        ["экран one"]
    );
    assert_eq!(
        change(&[copy], false).source_ids(location),
        Vec::<String>::new()
    );
    assert_eq!(
        change(&[one, copy], false).source_ids(location),
        ["экран one", "экран one"]
    );
}

#[test]
fn imports_are_touched_from_the_screen_directory_down() {
    let screen = "/root/one/screen.loom";
    assert!(change(&["/root/one/parts.loom"], false).touches_imports(screen));
    assert!(change(&["/root/one/deep/er/parts.loom"], false).touches_imports(screen));
    assert!(!change(&["/root/parts.loom"], false).touches_imports(screen));
    assert!(!change(&["/root/oneMore/parts.loom"], false).touches_imports(screen));
    assert!(!change(&["/root/one/parts.mock.loom"], false).touches_imports(screen));
}

#[test]
fn recompiles_sources_and_dependents_or_everything_known() {
    let ids = |change: LiveChange, libraries_changed: bool| {
        let (ids, retrying) = change.recompiles(
            &set(&["a", "b", "c"]),
            &["a".into(), "d".into(), "a".into()],
            &set(&["b"]),
            libraries_changed,
        );
        [ids, retrying]
    };
    assert_eq!(
        ids(change(&["/root/a.loom"], false), false),
        [set(&["a", "b", "d"]), set(&["b"])]
    );
    assert_eq!(
        ids(change(&[LIBRARIES], false), false),
        [set(&["a", "b", "d"]), set(&["b"])]
    );
    assert_eq!(
        ids(change(&[LIBRARIES], false), true),
        [set(&["a", "b", "c", "d"]), set(&["b"])]
    );
    assert_eq!(
        ids(change(&[PRELUDE], false), false),
        [set(&["a", "b", "c", "d"]), set(&["b"])]
    );
    assert_eq!(
        ids(change(&["/root/a.loom"], true), false),
        [set(&["a", "b", "c", "d"]), set(&["a", "b", "c"])]
    );
}

mod registry {
    use super::support::Folder;
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Duration;

    use loom_tools::live::{CompileFailure, Compiler, LiveRegistry, Options, Resolver};

    #[derive(Clone, Default)]
    struct Script {
        calls: Rc<RefCell<Vec<(String, bool)>>>,
    }

    impl Compiler for Script {
        fn compile(
            &mut self,
            source: &str,
            _: &str,
            _: &str,
            _: &[u8],
            in_process: bool,
            modules: &mut Resolver,
        ) -> Result<Vec<u8>, CompileFailure> {
            self.calls
                .borrow_mut()
                .push((source.to_string(), in_process));
            if source.contains("TRANSIENT") && !in_process {
                return Err(CompileFailure {
                    message: "service".into(),
                    transient: true,
                });
            }
            if source.contains("FAIL") {
                return Err(CompileFailure {
                    message: "bad".into(),
                    transient: false,
                });
            }
            if let Some(path) = source.strip_prefix("import ") {
                modules(path, None).map_err(|message| CompileFailure {
                    message,
                    transient: false,
                })?;
            }
            Ok(source.as_bytes().to_vec())
        }
    }

    fn checkout() -> Folder {
        let root = Folder::new();
        fs::create_dir_all(root.join("packages/App/Sources/App")).unwrap();
        root
    }

    fn screen(root: &Path, id: &str) -> String {
        root.canonicalize()
            .unwrap()
            .join(format!("packages/App/Sources/App/{id}.loom"))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn checkout_index_omits_shared_prelude_and_ambiguous_ids() {
        let root = checkout();
        for id in ["core", "screen", "shared", "screen.mock", "screen.test"] {
            fs::write(screen(&root, id), "").unwrap();
        }
        fs::create_dir_all(root.join("packages/Other/Sources")).unwrap();
        fs::write(root.join("packages/Other/Sources/shared.loom"), "").unwrap();
        let rules = loom_tools::live::LiveRules {
            prelude_path: Some(screen(&root, "core")),
            ..Default::default()
        };
        let paths = rules.index_sources(&root);
        assert_eq!(paths.keys().map(String::as_str).collect::<Vec<_>>(), ["screen"]);
    }

    fn start(root: &Path) -> (LiveRegistry<Script>, Script) {
        let script = Script::default();
        (
            LiveRegistry::new(root, Options::default(), script.clone()),
            script,
        )
    }

    fn deliver(registry: &mut LiveRegistry<Script>, paths: &[String], rescan: bool) {
        registry.deliver(paths, rescan, Duration::ZERO);
        registry.run_due(Duration::from_secs(60));
    }

    #[test]
    fn unchanged_source_is_not_compiled_again_and_a_change_publishes_once() {
        let root = checkout();
        let file = screen(&root, "home");
        fs::write(&file, "one").unwrap();
        let (mut registry, script) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        assert_eq!(registry.compilations("home"), 1);
        let first = registry.revisions.snapshot("home").unwrap().revision;
        deliver(&mut registry, &[file.clone()], false);
        deliver(&mut registry, &[], true);
        assert_eq!(registry.compilations("home"), 1);
        fs::write(&file, "two").unwrap();
        deliver(&mut registry, &[file], false);
        assert_eq!(registry.compilations("home"), 2);
        assert!(registry.revisions.snapshot("home").unwrap().revision > first);
        assert_eq!(script.calls.borrow().len(), 2);
    }

    #[test]
    fn a_failed_compile_is_retried_on_a_rescan_and_keeps_the_last_document() {
        let root = checkout();
        let file = screen(&root, "home");
        fs::write(&file, "good").unwrap();
        let (mut registry, _) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        fs::write(&file, "FAIL").unwrap();
        deliver(&mut registry, &[file.clone()], false);
        assert_eq!(registry.compilations("home"), 2);
        assert_eq!(
            registry
                .revisions
                .snapshot("home")
                .unwrap()
                .compiled
                .as_deref(),
            Some(&b"good"[..])
        );
        deliver(&mut registry, &[], false);
        assert_eq!(registry.compilations("home"), 2);
        deliver(&mut registry, &[], true);
        assert_eq!(registry.compilations("home"), 3);
    }

    #[test]
    fn a_module_change_recompiles_the_screens_that_import_it() {
        let root = checkout();
        let file = screen(&root, "home");
        let module = screen(&root, "parts");
        fs::write(&module, "m1").unwrap();
        fs::write(&file, "import \"./parts.loom\".loom").unwrap();
        let (mut registry, _) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        assert_eq!(registry.compilations("home"), 1);
        fs::write(&module, "m2").unwrap();
        deliver(&mut registry, &[module], false);
        assert_eq!(registry.compilations("home"), 2);
    }

    #[test]
    fn polling_imports_does_not_compile_the_directory_as_screens() {
        let root = checkout();
        let module = screen(&root, "parts");
        let later = screen(&root, "later");
        fs::write(screen(&root, "home"), "import ./parts.loom").unwrap();
        fs::write(&module, "one").unwrap();
        fs::write(&later, "old").unwrap();
        let (mut registry, _) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        registry.poll(Duration::ZERO);
        registry.run_due(Duration::from_secs(1));
        assert_eq!(registry.compilations("home"), 1);
        assert_eq!(registry.compilations("parts"), 0);
        assert_eq!(registry.compilations("later"), 0);

        fs::write(&module, "updated").unwrap();
        fs::write(&later, "newer").unwrap();
        registry.poll(Duration::from_secs(2));
        registry.run_due(Duration::from_secs(3));
        assert_eq!(registry.compilations("home"), 2);
        assert_eq!(registry.compilations("parts"), 0);
        assert_eq!(registry.compilations("later"), 0);
        registry.register("later", &root.join("later.loom"));
        let opened = registry.revisions.snapshot("later").unwrap();
        assert_eq!(opened.compiled.as_deref(), Some(&b"newer"[..]));
    }

    #[test]
    fn source_observers_get_the_edit_without_requesting_a_document() {
        let root = checkout();
        let file = screen(&root, "preview");
        fs::write(&file, "first").unwrap();
        let (mut registry, _) = start(&root);
        let edits = Rc::new(Cell::new(0));
        let out = edits.clone();
        let _source = registry.observe_source("preview", move || out.set(out.get() + 1));
        let paths = std::slice::from_ref(&file);
        deliver(&mut registry, paths, false);
        assert_eq!(edits.get(), 1);
        assert_eq!(registry.compilations("preview"), 0);

        let screen = registry.revisions.subscribe("preview", || {});
        fs::write(&file, "second").unwrap();
        deliver(&mut registry, paths, false);
        assert_eq!(edits.get(), 2);
        assert_eq!(registry.compilations("preview"), 1);

        drop(screen);
        fs::remove_file(&file).unwrap();
        deliver(&mut registry, paths, false);
        let removed = registry.revisions.snapshot("preview").unwrap();
        assert!(!removed.has_document());
        fs::write(&file, "third").unwrap();
        deliver(&mut registry, paths, false);
        let restored = registry.revisions.snapshot("preview").unwrap();
        assert_eq!(restored.compiled.as_deref(), Some(&b"third"[..]));
    }

    #[test]
    fn a_deleted_source_clears_its_document() {
        let root = checkout();
        let file = screen(&root, "home");
        fs::write(&file, "one").unwrap();
        let (mut registry, _) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        assert!(registry.revisions.snapshot("home").unwrap().has_document());
        fs::remove_file(&file).unwrap();
        deliver(&mut registry, &[file], false);
        assert!(!registry.revisions.snapshot("home").unwrap().has_document());
    }

    #[test]
    fn a_refused_service_moves_every_later_compile_in_process() {
        let root = checkout();
        let file = screen(&root, "home");
        fs::write(&file, "ok").unwrap();
        let (mut registry, script) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        fs::write(&file, "FAIL TRANSIENT").unwrap();
        deliver(&mut registry, &[file], false);
        let calls = script.calls.borrow();
        assert_eq!(calls.last().map(|call| call.1), Some(true));
        assert!(calls.iter().any(|call| !call.1));
    }

    #[test]
    fn events_in_a_burst_are_flushed_once_after_the_quiet_time() {
        let root = checkout();
        let file = screen(&root, "home");
        fs::write(&file, "one").unwrap();
        let (mut registry, _) = start(&root);
        registry.register("home", &root.join("bundle.loom"));
        fs::write(&file, "two").unwrap();
        registry.deliver(&[file.clone()], false, Duration::from_millis(0));
        registry.deliver(&[file.clone()], false, Duration::from_millis(100));
        assert_eq!(registry.next_flush(), Some(Duration::from_millis(250)));
        registry.deliver(&[file], false, Duration::from_millis(900));
        assert_eq!(registry.next_flush(), Some(Duration::from_millis(1000)));
        registry.run_due(Duration::from_millis(999));
        assert_eq!(registry.compilations("home"), 1);
        registry.run_due(Duration::from_millis(1000));
        assert_eq!(registry.compilations("home"), 2);
    }
}
