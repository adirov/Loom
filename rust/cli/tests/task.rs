#![forbid(unsafe_code)]

use loom_tools::{Value, json, protocol::Fields};
use std::{
    env, fs,
    process::{self, Command},
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn task_proposes_a_repair_without_a_runtime_companion_or_writing_the_screen() {
    let dir = env::temp_dir().join(format!(
        "loom-cli-task-{}-{}",
        process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let executable = dir.join(format!("loomc{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_loomc"), &executable).unwrap();
    let screen = dir.join("sample.loom");
    let source = r#"VStack(spacing: 7) {
    Rect().width(40).height(20).id("a")
    Rect().width(40).height(20)
}
"#;
    fs::write(&screen, source).unwrap();
    fs::write(
        dir.join("sample.budget.json"),
        r#"{"cpuMs":1e9,"firstFrameMs":1e9,"frameMs":1e9,"hitches":1000,"memoryMB":1e9,"prepareMs":1e9}"#,
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(&executable)
            .current_dir(&dir)
            .args(["task", "sample.loom", "spacing"])
            .args(args)
            .output()
            .unwrap()
    };
    let repair = run(&["3", "--json"]);
    let plain = run(&["invalid"]);
    let json_error = run(&["invalid", "--json"]);
    let unchanged = fs::read_to_string(&screen).unwrap();
    fs::remove_dir_all(&dir).unwrap();

    assert!(repair.status.success(), "{repair:?}");
    assert!(repair.stderr.is_empty());
    let report = json::parse(std::str::from_utf8(&repair.stdout).unwrap()).unwrap();
    assert_eq!(report.string("stop"), Some("success"));
    assert_eq!(report.field("installed"), &Value::Bool(false));
    assert!(
        report
            .string("diff")
            .unwrap()
            .contains("+VStack(spacing: 6)")
    );
    assert_eq!(unchanged, source);

    assert_eq!(plain.status.code(), Some(1));
    assert!(plain.stdout.is_empty());
    assert_eq!(plain.stderr, b"Expected numeric budgets\n");
    assert_eq!(json_error.status.code(), Some(1));
    assert!(json_error.stderr.is_empty());
    let error = json::parse(std::str::from_utf8(&json_error.stdout).unwrap()).unwrap();
    assert_eq!(error.field("ok"), &Value::Bool(false));
    assert_eq!(error.string("error"), Some("Expected numeric budgets"));
}
