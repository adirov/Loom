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
fn validate_runs_without_the_runtime_companion() {
    let path = env::temp_dir().join(format!(
        "loom-cli-validate-{}-{}",
        process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    let fixture = Fixture(path);
    let executable = fixture.0.join(format!("loomc{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_loomc"), &executable).unwrap();
    let page = fixture.0.join("contrast.loom");
    fs::write(&page, r##"Text("hidden").color("#fff").background("#fff")"##).unwrap();
    let run = |args: &[&str]| {
        Command::new(&executable)
            .arg("validate")
            .arg(&page)
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&["--json"]);
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty(), "{:?}", output);
    let report = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let findings = report.field("findings").as_list().unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(
        findings.iter().filter_map(|f| f.string("theme")).collect::<Vec<_>>(),
        ["light", "dark"]
    );
    for finding in findings {
        assert_eq!(finding.string("rule"), Some("contrast"));
        assert_eq!(finding.string("detail"), Some("1.00 below 4.5"));
    }
    let plain = run(&[]);
    assert!(plain.status.success(), "{:?}", plain);
    assert_eq!(
        json::parse(std::str::from_utf8(&plain.stdout).unwrap()).unwrap().as_list().unwrap().len(),
        2
    );
    let invalid = run(&["--json", "--width", "0"]);
    assert_eq!(invalid.status.code(), Some(1), "{:?}", invalid);
    assert!(invalid.stderr.is_empty(), "{:?}", invalid);
    let error = json::parse(std::str::from_utf8(&invalid.stdout).unwrap()).unwrap();
    assert_eq!(error.string("error"), Some("Invalid width or inset"));
}
