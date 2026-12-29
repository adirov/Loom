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
fn run_writes_the_journal_without_a_runtime_companion() {
    let path = env::temp_dir().join(format!(
        "loom-cli-run-{}-{}",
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
    let page = fixture.0.join("counter.loom");
    fs::write(
        &page,
        r#"state count = 0
Button("Add") { count += 1; emit("added", count) }.id("add")"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"scenarios":{"tap":{"actions":[{"tap":"add"}]},"miss":{"actions":[{"tap":"absent"}]}}}"#,
    ).unwrap();
    let run = |args: &[&str]| {
        Command::new(&executable)
            .current_dir(&fixture.0)
            .args(["run", "counter.loom"])
            .args(args)
            .output()
            .unwrap()
    };
    let journal =
        |name: &str| json::parse(&fs::read_to_string(fixture.0.join(name)).unwrap()).unwrap();
    let tap = run(&["--scenario", "tap", "--journal", "tap log.json", "--json"]);
    assert!(tap.status.success(), "{tap:?}");
    assert!(tap.stderr.is_empty());
    let report = json::parse(std::str::from_utf8(&tap.stdout).unwrap()).unwrap();
    assert_eq!(report.field("ok"), &Value::Bool(true));
    assert_eq!(report.integer("entries"), Some(2));
    let log = journal("tap log.json");
    let entries = log.field("entries").as_list().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].string("kind"), Some("state"));
    assert_eq!(entries[0].string("name"), Some("count"));
    assert_eq!(entries[0].integer("value"), Some(1));
    assert_eq!(entries[1].string("kind"), Some("event"));
    assert_eq!(entries[1].string("name"), Some("added"));

    let miss = run(&["--scenario", "miss", "--journal", "failed.json"]);
    assert_eq!(miss.status.code(), Some(1));
    assert!(miss.stdout.is_empty());
    let message = std::str::from_utf8(&miss.stderr).unwrap().trim_end();
    assert!(message.contains("#absent"), "{message}");
    let failed = journal("failed.json");
    let errors = failed.field("entries").as_list().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].string("kind"), Some("error"));
    assert_eq!(errors[0].string("name"), Some(message));
}
