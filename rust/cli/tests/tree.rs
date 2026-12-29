#![forbid(unsafe_code)]

use loom_tools::{json, protocol::Fields};
use std::{
    env, fs,
    path::PathBuf,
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
fn tree_runs_without_the_runtime_companion() {
    let path = env::temp_dir().join(format!(
        "loom-cli-tree-{}-{}",
        process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    let fixture = Fixture(path);
    let executable = fixture.0.join(format!("loomc{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_loomc"), &executable).unwrap();
    let page = fixture.0.join("tree.loom");
    fs::write(&page, r#"VStack { Text("one").id("first") }"#).unwrap();
    let run = |args: &[&str]| {
        Command::new(&executable)
            .arg("tree")
            .arg(&page)
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&["--json"]);
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty(), "{:?}", output);
    let report = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let rows = report.field("elements").as_list().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].string("kind"), Some("vstack"));
    assert_eq!(rows[0].string("path"), Some("@0"));
    assert_eq!(rows[1].string("kind"), Some("text"));
    assert_eq!(rows[1].string("id"), Some("first"));
    assert_eq!(rows[1].string("path"), Some("@0.0"));
    assert_eq!(rows[1].string("text"), Some("one"));
    let plain = run(&[]);
    assert!(plain.status.success(), "{:?}", plain);
    assert!(plain.stderr.is_empty(), "{:?}", plain);
    let plain = std::str::from_utf8(&plain.stdout).unwrap();
    assert!(plain.contains("vstack"));
    assert!(plain.contains("text #first"));
    assert!(plain.contains("\"one\""));
    let invalid = run(&["--json", "--width", "0"]);
    assert_eq!(invalid.status.code(), Some(1), "{:?}", invalid);
    assert!(invalid.stderr.is_empty(), "{:?}", invalid);
    let error = json::parse(std::str::from_utf8(&invalid.stdout).unwrap()).unwrap();
    assert_eq!(error.string("error"), Some("width must be 1...4096"));
}
