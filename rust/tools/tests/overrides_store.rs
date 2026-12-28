//! Ports of `OverrideSigningTests`, `OverrideStorageDecodersTests` and the logic cases of
//! `OverrideHistoryTests` and `OverrideVersioningTests` (the ones that don't need the compiler or the agent tools).

use loom_tools::overrides::{
    History, HistoryStore, Move, OverrideRecord, Signature, Signer, State, Version, Versioning,
    decoders::{SOURCE_BYTES, file_name},
    history::{self, summary},
    merge,
    record::{self, Base, sha256_hex, sha256_text},
    rules::screen_id_of_file,
    signing::{self, KEY_LENGTH},
    storage::{Folder, signature_path},
};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

fn directory() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "overrides-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

// Signing

#[test]
fn sign_verify_and_tamper_detection() {
    let signer = Signer::new(|| Some(vec![0x42; KEY_LENGTH]));
    let payload = b"screen content";
    let sig = signer.signature("home.loom", payload).expect("signature");
    let sidecar = signing::encode(&sig);
    assert_eq!(signing::decode(&sidecar), Some(sig));
    assert_eq!(
        signer.verify("home.loom", payload, &sidecar),
        Signature::Signed
    );
    assert_eq!(
        signer.verify("other.loom", payload, &sidecar),
        Signature::Mismatch
    );
    assert_eq!(
        signer.verify("home.loom", b"tampered", &sidecar),
        Signature::Mismatch
    );
    assert_eq!(
        signer.verify("home.loom", payload, b"bad"),
        Signature::Mismatch
    );
}

#[test]
fn short_or_missing_key_reports_no_key() {
    let missing = Signer::new(|| None);
    let short = Signer::new(|| Some(vec![1; KEY_LENGTH - 1]));
    let valid = signing::encode(&[0xab; KEY_LENGTH]);
    assert_eq!(missing.signature("a.loom", b""), None);
    assert_eq!(short.signature("a.loom", b""), None);
    assert_eq!(missing.verify("a.loom", b"", &valid), Signature::NoKey);
    assert_eq!(short.verify("a.loom", b"", &valid), Signature::NoKey);
}

#[test]
fn constant_time_equal() {
    assert!(signing::equal(&[1, 2, 3], &[1, 2, 3]));
    assert!(!signing::equal(&[1, 2, 3], &[1, 2, 4]));
    assert!(!signing::equal(&[1, 2], &[1, 2, 3]));
}

#[test]
fn signature_sidecar_with_a_non_ascii_character_is_rejected() {
    let sidecar = ("0".repeat(62) + "é\n").into_bytes();
    assert_eq!(signing::decode(&sidecar), None);
    let signer = Signer::new(|| Some(vec![5; KEY_LENGTH]));
    assert_eq!(signer.verify("s.loom", b"", &sidecar), Signature::Mismatch);
}

#[test]
fn mac_matches_a_known_hmac() {
    // HMAC-SHA256 over "loom-override-v1\n4\nhome\n" + "x" with the key 0x42 * 32, computed independently.
    let key = [0x42u8; KEY_LENGTH];
    let message = b"loom-override-v1\n4\nhome\nx";
    assert_eq!(
        signing::mac(&key, "home", b"x"),
        loom_wire_bytes::sha256::hmac(&key, message).to_vec()
    );
}

// Decoders

const DATE: f64 = 123.5;

#[test]
fn record_diff_and_screen_id() {
    let mut record = OverrideRecord::new(
        "home",
        None,
        "a",
        "b",
        "edit",
        "+é",
        DATE,
        DATE,
        State::Pending,
    );
    record.redo_requested = Some(DATE);
    record.attempts = 2;
    let data = record.encoded().unwrap();
    assert_eq!(
        OverrideRecord::decode(&data, |id| id == "home").unwrap(),
        record
    );
    assert!(OverrideRecord::decode(&data, |_| false).is_err());
    let mut fields = record.json();
    fields.remove("diff");
    fields.set(
        "diffBase64",
        loom_tools::Value::string(&record::base64("+é".as_bytes())),
    );
    let encoded = loom_tools::protocol::printed(&loom_tools::Value::Record(fields));
    assert_eq!(
        OverrideRecord::decode(encoded.as_bytes(), |_| true).unwrap(),
        record
    );
    let mut padded = data.clone();
    padded.resize(record::MAX_BYTES + 1, b' ');
    assert!(OverrideRecord::decode(&padded, |_| true).is_err());
}

#[test]
fn a_big_diff_is_stored_as_base64_within_the_limit() {
    let mut record = OverrideRecord::new(
        "home",
        None,
        "a",
        "b",
        "edit",
        "",
        DATE,
        DATE,
        State::Current,
    );
    record.diff = "\"".repeat(1_600_000);
    let data = record.encoded().unwrap();
    assert!(
        data.len() <= record::MAX_BYTES && String::from_utf8_lossy(&data).contains("diffBase64")
    );
    assert_eq!(OverrideRecord::from_data(&data).unwrap().diff, record.diff);
    record.diff = "\"".repeat(2_400_000);
    assert!(record.encoded().is_err());
}

#[test]
fn history_versions_and_limits() {
    let version = Version::new(2, "edit", DATE, "change", "b");
    let mut history = History {
        id: "components".into(),
        current: 2,
        created: DATE,
        versions: vec![version.clone()],
    };
    let decode = |history: &History| History::decode(&history.encoded().unwrap(), |_| false);
    assert_eq!(decode(&history).unwrap(), history);
    assert_eq!(file_name(&history.id), "components.loom.history");
    history.id = "home".into();
    assert!(decode(&history).is_err());
    history.id = "components".into();
    history.current = 1;
    assert!(decode(&history).is_err());
    history.current = 0;
    history.versions.push(version.clone());
    assert!(decode(&history).is_err());
    history.versions = (1..=history::MAX_VERSIONS as i64)
        .map(|number| Version {
            version: number,
            ..version.clone()
        })
        .collect();
    assert_eq!(decode(&history).unwrap(), history);
    history.versions[0].version = 0;
    assert!(decode(&history).is_err());
    history.versions[0].version = 1;
    history.versions.push(Version {
        version: history::MAX_VERSIONS as i64 + 1,
        ..version.clone()
    });
    assert!(decode(&history).is_err());
    history.versions = vec![version];
    history.versions[0].source = "é".repeat(SOURCE_BYTES / 2 + 1);
    assert!(decode(&history).is_err());
}

#[test]
fn watcher_maps_record_files_to_their_screen() {
    assert_eq!(
        screen_id_of_file("main.split.loom.record").as_deref(),
        Some("main.split")
    );
    assert_eq!(
        screen_id_of_file("main.split.loom.record.sig").as_deref(),
        Some("main.split")
    );
    assert_eq!(
        screen_id_of_file("main.split.loom").as_deref(),
        Some("main.split")
    );
    assert_eq!(screen_id_of_file("main.split.record"), None);
    assert_eq!(screen_id_of_file("home.default.loom"), None);
    assert_eq!(screen_id_of_file(".home.loom"), None);
}

// History

#[test]
fn redo_by_more_steps_than_any_history_stops_at_the_newest_version() {
    let mut history = History::new("s", 0.0);
    for source in ["Text(\"a\")", "Text(\"b\")"] {
        history.append("", "", source, 0.0, None, "", "");
    }
    history.current = 1;
    assert_eq!(history.target(Move::Redo(i64::MAX)).unwrap(), 2);
    assert_eq!(history.target(Move::Undo(i64::MAX)).unwrap(), 0);
}

const BASE: &str = "state on = false\nVStack {\n    Text(\"title\")\n    Text(\"one\")\n    Text(\"two\")\n    Text(\"three\")\n    Text(\"four\")\n    Text(\"five\")\n    Toggle(value: on)\n}";

struct Setup {
    store: HistoryStore,
    clock: Rc<Cell<f64>>,
}

fn setup(dir: &Path, build: &str) -> Setup {
    let signer = Rc::new(Signer::new(|| {
        Some(
            (0..32u8)
                .map(|i| i.wrapping_mul(7).wrapping_add(3))
                .collect(),
        )
    }));
    let clock = Rc::new(Cell::new(1_700_000_000.0));
    let mut folder = Folder::new(dir, Some(signer), true);
    folder.versioning = Some(Versioning::new("beta", build, &"b".repeat(64)));
    let tick = clock.clone();
    folder.now = Some(Rc::new({
        let tick = tick.clone();
        move || tick.get()
    }));
    Setup {
        store: HistoryStore::new(folder, move || tick.get()),
        clock,
    }
}

impl Setup {
    /// What the agent tools do for an edit: write the override with its record, then add the version.
    fn edit(&self, base: &str, from: &str, to: &str, request: &str) -> History {
        self.clock.set(self.clock.get() + 1.0);
        let old = self
            .store
            .shown_source("s")
            .unwrap_or_else(|| base.to_owned());
        let new = old.replace(from, to);
        let prior = self.store.prepare("s");
        self.store
            .folder
            .write_override("s", &new, request, Some(base), State::Current)
            .unwrap();
        self.store
            .installed(&prior, &new, request, &summary(&old, &new), Some(base))
            .unwrap()
    }

    fn shown(&self) -> Option<String> {
        self.store.shown_source("s")
    }

    fn go(&self, step: Move, base: &str) -> Result<History, String> {
        self.store
            .step("s", step, Some(base), |_| None)
            .map_err(|e| e.0)
    }
}

#[test]
fn undo_redo_and_original_walk_the_versions() {
    let s = setup(&directory(), "100");
    let first = s.edit(
        BASE,
        "Text(\"title\")",
        "Text(\"Big title\")",
        "make the title bigger",
    );
    assert_eq!(
        (
            first.current,
            first.count(),
            first.can_undo(),
            first.can_redo()
        ),
        (1, 2, true, false)
    );
    let second = s.edit(BASE, "Text(\"one\")", "Text(\"uno\")", "translate one");
    assert_eq!((second.current, second.count()), (2, 3));
    assert!(s.shown().unwrap().contains("Text(\"uno\")"));

    let undo = s.go(Move::Undo(1), BASE).unwrap();
    assert_eq!((undo.current, undo.can_redo()), (1, true));
    let after = s.shown().unwrap();
    assert!(
        after.contains("Text(\"Big title\")") && after.contains("Text(\"one\")"),
        "{after}"
    );
    let path = s.store.folder.override_path("s").unwrap();
    assert_eq!(s.store.folder.signature_of_file(&path), Signature::Signed);

    let redo = s.go(Move::Redo(1), BASE).unwrap();
    assert_eq!((redo.current, redo.can_redo()), (2, false));
    assert!(s.shown().unwrap().contains("Text(\"uno\")"));

    let original = s.go(Move::Goto(0), BASE).unwrap();
    assert_eq!(
        (original.current, original.can_undo(), original.can_redo()),
        (0, false, true)
    );
    assert_eq!(s.shown(), None);
    assert_eq!(s.store.folder.override_path("s"), None);
    assert!(s.go(Move::Undo(1), BASE).is_err());

    assert_eq!(s.go(Move::Redo(2), BASE).unwrap().current, 2);
    assert!(s.shown().unwrap().contains("Text(\"uno\")"));
    assert_eq!(s.go(Move::Goto(1), BASE).unwrap().current, 1);
    assert!(
        s.go(Move::Goto(9), BASE)
            .unwrap_err()
            .contains("has no version 9; versions: 0, 1, 2")
    );

    let history = s.store.history("s").unwrap();
    assert_eq!(history.current, 1);
    let requests: Vec<&str> = history
        .versions
        .iter()
        .map(|v| v.request.as_str())
        .collect();
    assert_eq!(requests, ["make the title bigger", "translate one"]);
    assert_eq!(history.versions[0].summary, "Changed 1 line");
    let report = loom_tools::protocol::printed(&history.report());
    assert!(
        report.contains("\"summary\":\"Original\"") && report.contains("2023-11-14T22:13:21Z"),
        "{report}"
    );
}

#[test]
fn revert_removes_an_override_written_outside_the_history() {
    let s = setup(&directory(), "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "a");
    assert_eq!(s.go(Move::Goto(0), BASE).unwrap().current, 0);
    s.store
        .folder
        .write_override("s", &BASE.replace("one", "uno"), "", None, State::Current)
        .unwrap();
    s.go(Move::Goto(0), BASE).unwrap();
    assert_eq!(s.store.folder.override_path("s"), None);
}

#[test]
fn new_change_after_undo_drops_the_redo_branch() {
    let s = setup(&directory(), "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "a");
    s.edit(BASE, "Text(\"two\")", "Text(\"2\")", "b");
    s.edit(BASE, "Text(\"three\")", "Text(\"3\")", "c");
    assert_eq!(s.go(Move::Undo(2), BASE).unwrap().current, 1);
    let branch = s.edit(BASE, "Text(\"four\")", "Text(\"4\")", "d");
    assert_eq!(
        (branch.current, branch.count(), branch.can_redo()),
        (2, 3, false)
    );
    let source = s.shown().unwrap();
    assert!(
        source.contains("Text(\"1\")")
            && source.contains("Text(\"4\")")
            && !source.contains("Text(\"2\")"),
        "{source}"
    );
    let history = s.store.history("s").unwrap();
    assert_eq!(
        history
            .versions
            .iter()
            .map(|v| v.request.as_str())
            .collect::<Vec<_>>(),
        ["a", "d"]
    );
    assert_eq!(history.requests(2), "a\nd");
}

#[test]
fn history_keeps_the_last_fifty_versions() {
    let s = setup(&directory(), "100");
    let base = "Text(\"v0\")";
    for index in 1..=55 {
        let result = s.edit(
            base,
            &format!("v{}", index - 1),
            &format!("v{index}"),
            &format!("set {index}"),
        );
        assert_eq!(result.current, index);
    }
    let history = s.store.history("s").unwrap();
    assert_eq!(history.versions.len(), history::MAX_VERSIONS);
    assert_eq!(history.versions[0].version, 6);
    assert_eq!(history.count(), 51);
    assert_eq!(s.go(Move::Undo(100), base).unwrap().current, 0);
    assert_eq!(s.go(Move::Redo(1), base).unwrap().current, 6);
    assert!(s.shown().unwrap().contains("Text(\"v6\")"));
}

#[test]
fn tampered_history_is_refused_but_original_still_works() {
    let s = setup(&directory(), "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "a");
    s.edit(BASE, "Text(\"two\")", "Text(\"2\")", "b");
    let path = s.store.path("s").unwrap();
    assert_eq!(s.store.folder.signature_of_file(&path), Signature::Signed);
    let copied = s.store.path("other").unwrap();
    fs::copy(&path, &copied).unwrap();
    fs::copy(signature_path(&path), signature_path(&copied)).unwrap();
    assert!(s.store.load("other").is_err());
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replace("Text(\\\"1\\\")", "Text(\\\"injected\\\")"),
    )
    .unwrap();
    assert_eq!(s.store.folder.signature_of_file(&path), Signature::Mismatch);
    assert!(s.store.load("s").is_err());
    let undo = s.go(Move::Undo(1), BASE).unwrap_err();
    assert!(undo.contains("signature"), "{undo}");
    assert!(!s.shown().unwrap_or_default().contains("injected"));

    fs::remove_file(signature_path(&path)).unwrap();
    assert!(s.store.load("s").is_err());
    s.store.remove_shown("s").unwrap();
    let fresh = s.store.prepare("s");
    assert_eq!((fresh.current, fresh.versions.len()), (0, 0));
}

#[test]
fn restore_goes_through_the_signed_write_path_with_its_record() {
    let s = setup(&directory(), "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "first wish");
    s.edit(BASE, "Text(\"two\")", "Text(\"2\")", "second wish");
    assert_eq!(
        s.store.folder.record("s").unwrap().request,
        "first wish\nsecond wish"
    );
    assert_eq!(s.go(Move::Undo(1), BASE).unwrap().current, 1);
    let path = s.store.folder.override_path("s").unwrap();
    assert_eq!(s.store.folder.signature_of_file(&path), Signature::Signed);
    let record = s.store.folder.record("s").unwrap();
    assert_eq!(
        (record.request.as_str(), record.state),
        ("first wish", State::Current)
    );
    let data = fs::read(&path).unwrap();
    assert_eq!(record.source, sha256_hex(&data));
    assert_eq!(s.store.folder.version_problem("s", &data), None);
    assert!(s.shown().unwrap().contains("Text(\"1\")"));

    assert_eq!(s.go(Move::Goto(0), BASE).unwrap().current, 0);
    assert_eq!(s.store.folder.record("s"), None);
    assert_eq!(s.go(Move::Redo(1), BASE).unwrap().current, 1);
    assert_eq!(s.store.folder.record("s").unwrap().request, "first wish");
}

#[test]
fn reapply_after_a_base_change_keeps_the_current_version() {
    let dir = directory();
    let s = setup(&dir, "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "a");
    s.edit(BASE, "Text(\"two\")", "Text(\"2\")", "b");

    let newer = BASE.replace("Text(\"five\")", "Text(\"five\")\n    Text(\"six\")");
    let after = setup(&dir, "101");
    assert_eq!(
        after.store.folder.active_override_source("s"),
        None,
        "an override of another build is not shown"
    );
    // The reconciler reapplies version 2 onto the new source and writes it with its record.
    let history = after.store.history("s").unwrap();
    let merged = after
        .store
        .rebased(history.version(2).unwrap(), "s", Some(&newer))
        .unwrap();
    assert!(
        merged.contains("Text(\"2\")") && merged.contains("Text(\"six\")"),
        "{merged}"
    );
    after
        .store
        .folder
        .write_override("s", &merged, "", Some(&newer), State::Reapplied)
        .unwrap();
    assert_eq!(after.store.history("s").unwrap().current, 2);

    let undo = after.go(Move::Undo(1), &newer).unwrap();
    assert_eq!(undo.current, 1);
    let older = after.shown().unwrap();
    assert!(
        older.contains("Text(\"1\")")
            && older.contains("Text(\"two\")")
            && older.contains("Text(\"six\")"),
        "{older}"
    );
    assert_eq!(after.go(Move::Redo(1), &newer).unwrap().current, 2);
    let latest = after.shown().unwrap();
    assert!(
        latest.contains("Text(\"2\")") && latest.contains("Text(\"six\")"),
        "{latest}"
    );
}

#[test]
fn a_conflicting_or_unknown_base_refuses_the_move() {
    let dir = directory();
    let s = setup(&dir, "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "a");
    let after = setup(&dir, "101");
    let version = after.store.history("s").unwrap().versions[0].clone();
    let clash = BASE.replace("Text(\"one\")", "Text(\"uno\")");
    let error = after
        .store
        .rebased(&version, "s", Some(&clash))
        .unwrap_err()
        .0;
    assert_eq!(
        error,
        "version 1 of s conflicts with 1 part of the updated screen"
    );
    assert!(
        after
            .store
            .rebased(&version, "s", None)
            .unwrap_err()
            .0
            .contains("isn't available")
    );
    let mut unknown = version.clone();
    unknown.base_source = String::new();
    assert!(
        after
            .store
            .rebased(&unknown, "s", Some(&clash))
            .unwrap_err()
            .0
            .contains("earlier screen whose source is unknown")
    );
    assert_eq!(
        after.store.rebased(&version, "s", Some(BASE)).unwrap(),
        version.source
    );
}

#[test]
fn components_keep_their_own_history() {
    let s = setup(&directory(), "100");
    let install = |source: &str, request: &str| {
        let prior = s.store.prepare("components");
        s.store.folder.write_components(source).unwrap();
        s.store
            .installed(&prior, source, request, "x", None)
            .unwrap()
    };
    assert_eq!(
        install("component Badge(n) { Text(\"#\\(n)\") }", "a badge").current,
        1
    );
    assert_eq!(
        install("component Badge(n) { Text(\"No. \\(n)\") }", "longer badge").current,
        2
    );
    let components = |s: &Setup| s.store.shown_source("components");
    assert!(components(&s).unwrap().contains("No. "));
    assert_eq!(
        s.store
            .step("components", Move::Undo(1), None, |_| None)
            .unwrap()
            .current,
        1
    );
    assert!(components(&s).unwrap().contains('#'));
    let path = s.store.folder.components_path().unwrap();
    assert_eq!(s.store.folder.signature_of_file(&path), Signature::Signed);
    assert_eq!(
        s.store
            .step("components", Move::Goto(0), None, |_| None)
            .unwrap()
            .current,
        0
    );
    assert_eq!(components(&s), None);
    assert_eq!(
        s.store
            .step("components", Move::Redo(1), None, |_| None)
            .unwrap()
            .current,
        1
    );
    assert_eq!(s.store.history("components").unwrap().current, 1);
}

#[test]
fn an_earlier_override_becomes_the_first_version() {
    let s = setup(&directory(), "100");
    s.store
        .folder
        .write_override(
            "s",
            &BASE.replace("Text(\"one\")", "Text(\"earlier\")"),
            "earlier wish",
            Some(BASE),
            State::Current,
        )
        .unwrap();
    let history = s.store.prepare("s");
    assert_eq!(history.current, 1);
    assert_eq!(
        (
            history.versions[0].request.as_str(),
            history.versions[0].summary.as_str()
        ),
        ("earlier wish", "Earlier change")
    );
    let next = s.edit(BASE, "Text(\"two\")", "Text(\"2\")", "new wish");
    assert_eq!(next.current, 2);
    assert_eq!(s.go(Move::Undo(1), BASE).unwrap().current, 1);
    assert!(s.shown().unwrap().contains("Text(\"earlier\")"));
}

#[test]
fn validation_refuses_a_move_that_no_longer_fits() {
    let s = setup(&directory(), "100");
    s.edit(BASE, "Text(\"one\")", "Text(\"1\")", "a");
    s.edit(BASE, "Text(\"two\")", "Text(\"2\")", "b");
    let refused = s
        .store
        .step("s", Move::Undo(1), Some(BASE), |_| {
            Some("missing state: x".into())
        })
        .unwrap_err()
        .0;
    assert_eq!(
        refused,
        "version 1 of s no longer fits the screen: missing state: x"
    );
    assert_eq!(s.store.history("s").unwrap().current, 2);
}

// Versioning

#[test]
fn record_is_signed_and_bound_to_its_copy() {
    let dir = directory();
    let s = setup(&dir, "100");
    let folder = &s.store.folder;
    let mine = |base: &str| base.replace("Text(\"title\")", "Text(\"my title\")");
    folder
        .write_override(
            "s",
            &mine(BASE),
            "rename the title",
            Some(BASE),
            State::Current,
        )
        .unwrap();
    let record = folder.record("s").unwrap();
    assert_eq!(record.state, State::Current);
    assert_eq!(record.request, "rename the title");
    assert_eq!(
        record.base,
        Some(Base {
            flavour: "beta".into(),
            build: "100".into(),
            revision: 0,
            abi: "b".repeat(64),
            screen: String::new()
        })
    );
    assert_eq!(record.base_source, sha256_text(BASE));
    assert_eq!(
        merge::reverse(&record.diff, &mine(BASE)).as_deref(),
        Some(BASE)
    );
    assert!(signature_path(&folder.record_path("s")).exists());

    folder
        .write_override(
            "s",
            &mine(BASE),
            "make the toggle bigger",
            Some(BASE),
            State::Current,
        )
        .unwrap();
    assert_eq!(
        folder.record("s").unwrap().request,
        "rename the title\nmake the toggle bigger"
    );
    assert_eq!(folder.record("s").unwrap().created, record.created);

    let url = folder.record_path("s");
    let mut tampered = record.encoded().unwrap();
    tampered.push(32);
    fs::write(&url, tampered).unwrap();
    assert_eq!(folder.record("s"), None);
    fs::write(dir.join("s.loom"), mine(BASE) + "\n").unwrap();
    assert_eq!(
        folder.active_override_source("s"),
        None,
        "a copy that doesn't match its record is never shown"
    );

    folder
        .write_override("s", &mine(BASE), "", Some(BASE), State::Current)
        .unwrap();
    for suffix in ["loom", "loom.sig", "loom.record", "loom.record.sig"] {
        let target = suffix.replace("loom", "loom");
        fs::copy(
            dir.join(format!("s.{suffix}")),
            dir.join(format!("t.{target}")),
        )
        .unwrap();
    }
    assert_eq!(
        folder.record("t"),
        None,
        "a record moved to another screen does not verify"
    );

    folder.remove_override("s").unwrap();
    assert!(!url.exists() && !signature_path(&url).exists());
}

#[test]
fn large_override_records_and_merges_across_build_and_revision() {
    let dir = directory();
    let s = setup(&dir, "100");
    let padding = (0..2200)
        .map(|n| format!("// original line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let base = format!("{BASE}\n{padding}");
    let ours = base.replace("// original line", "// customized line");
    s.store
        .folder
        .write_override("s", &ours, "", Some(&base), State::Current)
        .unwrap();
    let record = s.store.folder.record("s").unwrap();
    assert!(!record.diff.is_empty());
    assert_eq!(
        merge::reverse(&record.diff, &ours).map(|text| sha256_text(&text)),
        Some(sha256_text(&base))
    );

    let revision = Rc::new(Cell::new(2));
    let mut later = setup(&dir, "101");
    let mut versioning = Versioning::new("beta", "101", &"b".repeat(64));
    let seen = revision.clone();
    versioning.revision = Rc::new(move || seen.get());
    versioning.screen = Rc::new(|_| "new-screen".into());
    later.store.folder.versioning = Some(versioning);
    let theirs = base.replace("Text(\"title\")", "Text(\"my title\")");
    let old_base = merge::reverse(&record.diff, &ours).unwrap();
    match merge::merge(&old_base, &ours, &theirs) {
        merge::MergeResult::Merged(text) => assert_eq!(
            sha256_text(&text),
            sha256_text(&theirs.replace("// original line", "// customized line"))
        ),
        other => panic!("{other:?}"),
    }
    later.clock.set(later.clock.get() + 1.0);
}

#[test]
fn large_escaped_diff_round_trips_within_the_signed_record_limit() {
    let dir = directory();
    let s = setup(&dir, "100");
    let base = format!("//{}\nText(\"old\")", "\"".repeat(850_000));
    let ours = format!("//{}\nText(\"old\")", "\\".repeat(850_000));
    s.store
        .folder
        .write_override("s", &ours, "", Some(&base), State::Current)
        .unwrap();
    let record = s.store.folder.record("s").unwrap();
    assert_eq!(
        merge::reverse(&record.diff, &ours).map(|text| sha256_text(&text)),
        Some(sha256_text(&base))
    );
}
