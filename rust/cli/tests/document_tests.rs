#![forbid(unsafe_code)]

use loom_tools::{json, protocol::Fields};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn widget_tests_run_without_the_runtime_companion() {
    let path = env::temp_dir().join(format!(
        "loom-cli-test-{}-{}",
        process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    let fixture = Fixture(path);
    let executable = fixture.0.join(format!("loomc{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_loomc"), &executable).unwrap();
    let widget = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Devkit/Templates/widget")
        .canonicalize()
        .unwrap();
    let run = |input: &Path, args: &[&str]| {
        Command::new(&executable)
            .arg("test")
            .arg(input)
            .arg("--library")
            .arg(widget.join("host.json"))
            .args(["--trust", "user"])
            .args(args)
            .output()
            .unwrap()
    };
    let all = run(&widget, &["--json"]);
    assert!(all.status.success(), "{all:?}");
    assert!(all.stderr.is_empty());
    let report = json::parse(std::str::from_utf8(&all.stdout).unwrap()).unwrap();
    assert_eq!(report.field("passed").as_double(), Some(3.));
    assert_eq!(report.field("failed").as_double(), Some(0.));
    for name in ["counter.loom", "counter.test.loom"] {
        let file = run(&widget.join(name), &["--json"]);
        assert_eq!(file, all);
    }

    let filtered = run(&widget, &["--filter", "share"]);
    assert!(filtered.status.success(), "{filtered:?}");
    assert_eq!(filtered.stdout, b"1 passed, 0 failed\n");
    let failed = run(&widget, &["--scenario", "large"]);
    assert_eq!(failed.status.code(), Some(1));
    let summary = std::str::from_utf8(&failed.stdout).unwrap();
    assert!(summary.starts_with("1 passed, 2 failed\n"), "{summary}");
    assert!(summary.contains("counter.test.loom:4"), "{summary}");
    let unknown = run(&widget, &["--unsupported"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(unknown.stdout.is_empty());
    assert_eq!(
        unknown.stderr,
        b"unknown option --unsupported for loomc test\n"
    );
}
