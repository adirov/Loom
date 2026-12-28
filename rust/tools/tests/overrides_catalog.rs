//! Port of `OverrideCatalogPortableTests`: the screen id and file rules, the import graph and the
//! sensitivity rules, and the way the module catalog reads its sources again.

use loom_tools::overrides::{
    decoders::is_valid_screen_id,
    module_catalog::{SourceCatalog, Validate, is_sensitive, local_imports},
    rules::{DEFAULT_COALESCING, screen_id_of_file},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn screen_id_and_override_file_rules() {
    assert!(is_valid_screen_id("news.home"));
    assert!(!is_valid_screen_id("../news"));
    assert!(!is_valid_screen_id("components"));
    assert_eq!(
        screen_id_of_file("news.home.loom").as_deref(),
        Some("news.home")
    );
    assert_eq!(
        screen_id_of_file("news.home.loom.record.sig").as_deref(),
        Some("news.home")
    );
    assert_eq!(screen_id_of_file("news.home.default.loom"), None);
    assert_eq!(DEFAULT_COALESCING, 0.15);
}

#[test]
fn local_import_graph_and_sensitivity_rules() {
    assert_eq!(
        local_imports("import \"./a.loom\"\nimport \"./b.loom\"\nimport \"./a.loom\""),
        ["a", "b"]
    );
    assert!(is_sensitive("meta sensitive = true"));
    assert!(!is_sensitive("meta sensitive = false"));
}

#[test]
fn every_newline_and_space_separates_declarations() {
    let characters: Vec<char> = (0u32..=0xFFFF).filter_map(char::from_u32).collect();
    // The newlines Swift's `Character.isNewline` knows, and the whitespace of `CharacterSet.whitespaces`.
    let newlines = [
        "\n", "\u{B}", "\u{C}", "\r", "\u{85}", "\u{2028}", "\u{2029}", "\r\n",
    ];
    let spaces: Vec<char> = characters
        .iter()
        .copied()
        .filter(|c| {
            matches!(
                c,
                '\t' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
                    ..='\u{200B}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
            )
        })
        .collect();
    assert!(spaces.iter().any(|c| *c == '\u{2003}') && spaces.contains(&'\u{3000}'));
    for newline in newlines {
        let name = format!("{newline:?}");
        assert_eq!(
            local_imports(&format!(
                "Text(\"é\"){newline}import \"./a.loom\"{newline}import \"./b.loom\""
            )),
            ["a", "b"],
            "{name}"
        );
        assert_eq!(
            local_imports(&format!(
                "state x = 1{newline}import \"./a.loom\"{newline}Spacer()"
            )),
            ["a"],
            "{name}"
        );
        assert!(
            is_sensitive(&format!(
                "Spacer(){newline}  meta  sensitive=true{newline}Spacer()"
            )),
            "{name}"
        );
        assert!(
            !is_sensitive(&format!(
                "Spacer(){newline}meta sensitive = false{newline}Spacer()"
            )),
            "{name}"
        );
        assert_eq!(
            local_imports(&format!(
                "Spacer(){newline}\u{301}import \"./a.loom\"{newline}import \"./b.loom\""
            )),
            ["b"],
            "{name}"
        );
        assert!(
            !is_sensitive(&format!("Spacer(){newline}\u{301}meta sensitive = true")),
            "{name}"
        );
    }
    for space in spaces {
        assert_eq!(
            local_imports(&format!("Spacer()\n{space}{space}import \"./a.loom\"")),
            ["a"],
            "{:x}",
            space as u32
        );
    }
    assert!(
        local_imports("i\u{301}mport \"./a.loom\"\nText(\"import \\\"./b.loom\\\"\")\nimport ui")
            .is_empty()
    );
    assert!(!is_sensitive(
        "m\u{301}eta sensitive = true\nmetasensitivity = true\nText(\"meta sensitive = true\")"
    ));
}

fn write(sources: &[(&str, &str)]) -> BTreeMap<String, PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "catalog-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    sources
        .iter()
        .map(|(id, text)| {
            let path = folder.join(format!("{id}.loom"));
            fs::write(&path, text).unwrap();
            (id.to_string(), path)
        })
        .collect()
}

fn without(screens: BTreeMap<String, PathBuf>, hidden: &[&str]) -> BTreeMap<String, PathBuf> {
    screens
        .into_iter()
        .filter(|(id, _)| !hidden.contains(&id.as_str()))
        .collect()
}

fn id_of(path: &Path) -> String {
    path.file_stem().unwrap().to_string_lossy().into_owned()
}

#[test]
fn only_unread_sources_are_read_again() {
    let files = write(&[
        ("news", "import \"./row.loom\""),
        ("vault", "import \"./safe.loom\"\nmeta sensitive = true"),
        ("late", "import \"./row.loom\"\nmeta sensitive = true"),
        ("row", ""),
        ("safe", ""),
    ]);
    let reads = Arc::new(Mutex::new(Vec::<String>::new()));
    let refused = Arc::new(Mutex::new(vec!["late".to_owned()]));
    let catalog = SourceCatalog::new();
    let (seen, refusing) = (reads.clone(), refused.clone());
    let validate: Validate = Arc::new(move |path, _| {
        let id = id_of(path);
        seen.lock().unwrap().push(id.clone());
        if refusing.lock().unwrap().contains(&id) {
            return Err("not yet".into());
        }
        Ok(())
    });
    catalog.update(without(files, &["row", "safe"]), Some(validate));
    assert!(catalog.lock_reason("row").is_none());
    assert!(catalog.lock_reason("safe").is_some());
    reads.lock().unwrap().clear();
    assert!(catalog.lock_reason("row").is_none());
    assert!(catalog.lock_reason("safe").is_some());
    assert_eq!(catalog.importers_of("row"), ["news"]);
    assert_eq!(*reads.lock().unwrap(), ["late", "late", "late"]);
    refused.lock().unwrap().clear();
    assert!(catalog.lock_reason("row").is_some());
    assert_eq!(catalog.importers_of("row"), ["late", "news"]);
    reads.lock().unwrap().clear();
    assert!(catalog.lock_reason("row").is_some());
    assert!(reads.lock().unwrap().is_empty());
}

fn answers_about_row(
    screens: BTreeMap<String, PathBuf>,
    change: impl Fn(&SourceCatalog) -> Result<(), String> + Send + Sync + 'static,
) -> [Option<String>; 2] {
    let catalog = Arc::new(SourceCatalog::new());
    let reads = Arc::new(AtomicUsize::new(0));
    let inner = catalog.clone();
    let validate: Validate = Arc::new(move |path, _| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name == "late.loom" && reads.load(Ordering::SeqCst) < 2 {
            return Err("not yet".into());
        }
        if name != "news.loom" {
            return Ok(());
        }
        if reads.fetch_add(1, Ordering::SeqCst) + 1 == 2 {
            change(&inner)?;
        }
        Ok(())
    });
    catalog.update(screens, Some(validate));
    [catalog.lock_reason("row"), catalog.lock_reason("row")]
}

#[test]
fn a_screen_that_cannot_be_read_twice_is_asked_again() {
    let screens = without(
        write(&[
            ("news", "import \"./row.loom\"\nmeta sensitive = true"),
            ("row", ""),
        ]),
        &["row"],
    );
    let answers = answers_about_row(screens, |_| Err("not now".into()));
    assert!(answers[0].is_none());
    assert!(answers[1].is_some());
}

#[test]
fn answers_from_before_an_update_are_not_kept() {
    let screens = without(
        write(&[("news", "import \"./row.loom\""), ("row", "")]),
        &["row"],
    );
    let next = without(
        write(&[
            ("news", "import \"./row.loom\"\nmeta sensitive = true"),
            ("row", ""),
        ]),
        &["row"],
    );
    let answers = answers_about_row(screens, move |catalog| {
        catalog.update(next.clone(), None);
        assert_eq!(catalog.importers_of("row"), ["news"]);
        Ok(())
    });
    assert!(answers[0].is_none());
    assert!(answers[1].is_some());
}

#[test]
fn imports_from_before_an_update_are_not_kept() {
    let screens = without(
        write(&[("news", "import \"./row.loom\""), ("row", "")]),
        &["row"],
    );
    let next = without(
        write(&[
            ("news", "import \"./safe.loom\""),
            ("row", ""),
            ("safe", ""),
        ]),
        &["row", "safe"],
    );
    let catalog = Arc::new(SourceCatalog::new());
    let inner = catalog.clone();
    let validate: Validate = Arc::new(move |_, _| {
        inner.update(next.clone(), None);
        Ok(())
    });
    catalog.update(screens, Some(validate));
    assert_eq!(catalog.importers_of("row"), ["news"]);
    assert!(catalog.importers_of("row").is_empty());
    assert_eq!(catalog.importers_of("safe"), ["news"]);
}

#[test]
fn a_source_that_arrives_during_the_first_pass_is_not_lost() {
    let screens = without(
        write(&[
            ("late", "import \"./row.loom\"\nmeta sensitive = true"),
            ("news", "import \"./row.loom\""),
            ("row", ""),
        ]),
        &["row"],
    );
    let catalog = Arc::new(SourceCatalog::new());
    let inner = catalog.clone();
    let missing = Arc::new(Mutex::new(true));
    let validate: Validate = Arc::new(move |path, _| {
        let mut missing = missing.lock().unwrap();
        if !*missing {
            return Ok(());
        }
        if path.file_name().unwrap() == "late.loom" {
            return Err("not yet".into());
        }
        *missing = false;
        drop(missing);
        assert_eq!(inner.importers_of("row"), strings(&["late", "news"]));
        Ok(())
    });
    catalog.update(screens, Some(validate));
    assert!(catalog.lock_reason("row").is_none());
    assert_eq!(catalog.importers_of("row"), ["late", "news"]);
    assert!(catalog.lock_reason("row").is_some());
}

#[test]
fn answers_from_before_a_source_arrived_are_not_kept() {
    let screens = without(
        write(&[
            ("news", "import \"./row.loom\""),
            ("late", "import \"./row.loom\"\nmeta sensitive = true"),
            ("row", ""),
        ]),
        &["row"],
    );
    let answers = answers_about_row(screens, |catalog| {
        assert_eq!(catalog.importers_of("row"), ["late", "news"]);
        Ok(())
    });
    assert!(answers[0].is_none());
    assert!(answers[1].is_some());
}
