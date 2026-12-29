#![forbid(unsafe_code)]

use loom_tools::{Value, json, protocol::Fields};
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
fn budget_reports_the_verdict_without_the_runtime_companion() {
    let path = env::temp_dir().join(format!(
        "loom-cli-budget-{}-{}",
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
    let page = fixture.0.join("page.loom");
    fs::write(&page, "state title = \"Rows\"\nText(title)").unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"scenarios":{"more":{"update":{"title":"More"}}}}"#,
    )
    .unwrap();
    let limits = page.with_extension("budget.json");
    let run = |args: &[&str], code| {
        let output = Command::new(&executable)
            .arg("budget")
            .arg(&page)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap()
    };

    fs::write(
        &limits,
        r#"{"cpuMs":1e9,"firstFrameMs":1e9,"frameMs":1e9,"hitches":1e9,"memoryMB":1e9,"prepareMs":1e9}"#,
    )
    .unwrap();
    let plain = run(&[], 0);
    assert_eq!(plain.field("ok"), &Value::Null);
    assert_eq!(plain.field("passed"), &Value::Bool(true));
    assert_eq!(plain.integer("samples"), Some(3));
    assert_eq!(plain.string("switch"), Some("reopen"));

    fs::write(&limits, r#"{"prepareMs":0}"#).unwrap();
    let over = run(&["--scenario", "more", "--json"], 1);
    assert_eq!(over.field("ok"), &Value::Bool(false));
    assert_eq!(over.field("passed"), &Value::Bool(false));
    assert_eq!(over.string("switch"), Some("mock update"));
    assert!(
        over.field("regressions")
            .as_list()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .any(|line| line.starts_with("prepareMs "))
    );

    fs::write(&limits, r#"{"prepareMs":-1}"#).unwrap();
    let error = run(&["--json"], 1);
    assert_eq!(
        error.string("error"),
        Some("Unknown or invalid screen budget: prepareMs")
    );

    let companion = fixture
        .0
        .join(format!("loomc-runtime{}", env::consts::EXE_SUFFIX));
    fs::create_dir(companion).unwrap();
    let broken = Command::new(&executable)
        .arg("budget")
        .arg(&page)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(broken.status.code(), Some(1));
    assert!(broken.stdout.is_empty(), "{broken:?}");
    assert!(broken.stderr.starts_with(b"loomc-runtime: "), "{broken:?}");
}
