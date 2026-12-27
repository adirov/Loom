#![forbid(unsafe_code)]

use loom_tools::{check::Environment, repair::Change};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

const FADE: &str = "// é 🙂 日本\nVStack {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n";
struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "loom-fix-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn keyframes_are_repaired_and_every_other_byte_stays() {
    let dir = Folder::new();
    let env = Environment::default();
    for source in [
        FADE.to_owned(),
        FADE.replace('\n', "\r\n"),
        format!("\u{feff}{FADE}"),
    ] {
        let file = dir.write("screen.loom", &source);
        assert!(
            env.check(&file)
                .unwrap()
                .text(false, false)
                .contains("--fix can repair 1, 0 need a person")
        );
        let dry = env.run(&file, true, true).unwrap();
        let dry_text = dry.text(true, true);
        assert!(
            dry_text.contains("--fix would repair 1 findings in 1 files")
                && dry_text.contains("+        .opacity(0).keyframes")
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), source);
        let report = env.run(&file, true, false).unwrap();
        assert!(report.ok());
        let text = report.text(true, false);
        assert!(
            text.contains("Repaired 1 findings in 1 files")
                && text.contains("0 errors, 0 warnings")
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            source.replace(".keyframes", ".opacity(0).keyframes")
        );
        let before = fs::metadata(&file).unwrap().modified().unwrap();
        assert!(
            env.run(&file, true, false)
                .unwrap()
                .text(true, false)
                .contains("Repaired 0 findings")
        );
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
    }
}
#[test]
fn errors_stop_the_repairs_of_their_file_only() {
    let dir = Folder::new();
    let env = Environment::default();
    let bad = format!("{FADE}Text(missing)\n");
    let broken = dir.write("a.loom", &bad);
    let other = dir.write("b.loom", FADE);
    let mocked = dir.write("c.loom", FADE);
    dir.write("c.mock.json", r#"{"state":{"missing":1}}"#);
    assert!(!env.run(&dir.0, true, false).unwrap().ok());
    assert_eq!(fs::read_to_string(broken).unwrap(), bad);
    assert_eq!(
        fs::read_to_string(other).unwrap(),
        FADE.replace(".keyframes", ".opacity(0).keyframes")
    );
    assert_eq!(fs::read_to_string(mocked).unwrap(), FADE);
}
#[test]
fn json_names_what_was_repaired() {
    use loom_tools::{Value, json, protocol::Fields};
    let dir = Folder::new();
    let file = dir.write("screen.loom", FADE);
    let out = Environment::default()
        .run(&file, true, false)
        .unwrap()
        .json();
    let v = json::read(out.as_bytes(), 4096, 24, true).unwrap();
    let repaired = v.field("repaired").as_list().unwrap();
    assert_eq!(repaired.len(), 1);
    assert_eq!(repaired[0].integer("line"), Some(4));
    assert!(v.string("diff").unwrap().contains(".opacity(0)"));
    assert_eq!(v.field("ok"), &Value::Bool(true));
}
#[test]
fn stale_or_outside_changes_are_rejected() {
    let dir = Folder::new();
    let file = dir.write("outside.loom", FADE);
    let inside = Folder::new();
    let change = Change::new(&file, FADE.to_string(), "replaced".into());
    assert!(
        change
            .write(&inside.0)
            .unwrap_err()
            .contains("leads out of")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), FADE);
    fs::write(&file, "new text").unwrap();
    assert_eq!(
        change.write(&dir.0).unwrap_err(),
        "it changed during the check"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "new text");
}
#[cfg(unix)]
#[test]
fn links_out_of_the_folder_and_read_only_folders_refuse_changes() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = Folder::new();
    let file = dir.write("outside.loom", FADE);
    let project = dir.0.join("project");
    fs::create_dir(&project).unwrap();
    symlink(&file, project.join("link.loom")).unwrap();
    let report = Environment::default().run(&project, true, false).unwrap();
    assert!(!report.ok());
    assert!(report.text(true, false).contains("leads out of"));
    assert_eq!(fs::read_to_string(&file).unwrap(), FADE);
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(dir.0.join("probe"), "").is_err() {
        assert!(!Environment::default().run(&file, true, false).unwrap().ok());
        assert_eq!(fs::read_to_string(&file).unwrap(), FADE);
    }
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn cost_json_orders_screen_paths_by_punctuation_case_and_number() {
    let dir = Folder::new();
    let names = [
        "pane_aux",
        "pane-detail",
        "pane.detail",
        "pane2",
        "pane10",
        "PaneAlpha",
        "paneBeta",
    ];
    for name in names.iter().rev() {
        dir.write(&format!("{name}.loom"), "Text(1)");
    }
    let output = Environment::default().check(&dir.0).unwrap().json();
    let positions = names.map(|name| output.find(&format!("{name}.loom\"")).unwrap());
    assert!(positions.windows(2).all(|p| p[0] < p[1]), "{output}");
}

#[test]
fn screen_cost_attributes_expanded_layers_to_the_prelude() {
    let dir = Folder::new();
    let env = Environment {
        prelude: Some(
            loom_compiler::Prelude::parse("component Card() {\n    Rect().opacity(0.5)\n}")
                .unwrap(),
        ),
        ..Environment::default()
    };
    let file = dir.write("screen.loom", "Card()");
    let report = env.check(&file).unwrap().json();
    assert!(
        report.contains(r#""column":5,"file":"prelude""#),
        "{report}"
    );
    assert!(report.contains(r#""line":2"#), "{report}");
}

#[test]
fn check_reports_missing_localized_text_inside_interpolations() {
    let dir = Folder::new();
    let mut env = Environment::default();
    env.strings.insert("known".into(), "Known".into());
    let file = dir.write(
        "screen.loom",
        r#"VStack {
    Text(l10n("known"))
    Text("Total \(l10nPlural("count", 2))")
    Text(tr("missing"))
}"#,
    );
    let report = env.check(&file).unwrap().json();
    for (line, key) in [(3, "count_other"), (4, "missing")] {
        assert!(
            report.contains(&format!(
                r#""line":{line},"message":"unknown localization key {key}""#
            )),
            "{report}"
        );
    }
    assert!(!report.contains("unknown localization key known"));
}
