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
fn survey_runs_without_the_runtime_companion() {
    let path = env::temp_dir().join(format!(
        "loom-cli-survey-{}-{}",
        process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    let fixture = Fixture(path);
    let executable = fixture.0.join(format!("loomc{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_loomc"), &executable).unwrap();
    fs::write(fixture.0.join("simple.loom"), r#"Text("Title")"#).unwrap();
    fs::write(
        fixture.0.join("walk.loom"),
        r#"
state show = true
VStack {
    Button("Change") { show = false }.id("change")
    if show { Button("First") { emit("first") }.id("first") }
    else { Button("Second") { emit("second") }.id("second") }
}
"#,
    )
    .unwrap();
    fs::write(fixture.0.join("walk.test.loom"), "").unwrap();
    fs::write(fixture.0.join("simple.mock.loom"), "").unwrap();

    let run = |args: &[&str]| {
        Command::new(&executable)
            .arg("survey")
            .arg(&fixture.0)
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&[
        "--all", "--json", "--cases", "default,long,loading", "--duration", "100",
    ]);
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty(), "{:?}", output);
    let text = std::str::from_utf8(&output.stdout).unwrap();
    let mut lines = text.lines();
    let summary = json::parse(lines.next_back().unwrap()).unwrap();
    for (key, n) in [
        ("screens", 2),
        ("cases", 6),
        ("actions", 3),
        ("findings", 4),
        ("unavailable", 2),
    ] {
        assert_eq!(summary.field(key).as_double(), Some(n as f64), "{text}");
    }

    let rows: Vec<_> = lines.map(|line| json::parse(line).unwrap()).collect();
    assert_eq!(rows.len(), 6, "{text}");
    for screen in ["simple.loom", "walk.loom"] {
        assert!(
            rows.iter().any(|row| {
                row.field("screen").as_str() == Some(screen)
                    && row.field("case").as_str() == Some("loading")
                    && row.field("problem").as_str() == Some("no matching mock data or named case")
            }),
            "{text}"
        );
    }
    for case in ["default", "long"] {
        for element in ["@0.0.0", "@0.1.0.0"] {
            assert!(
                rows.iter().any(|row| {
                    row.field("screen").as_str() == Some("walk.loom")
                        && row.field("case").as_str() == Some(case)
                        && row.field("element").as_str() == Some(element)
                        && row.field("problem").as_str() == Some("contrast 4.13 below 4.5")
                }),
                "{text}"
            );
        }
    }

    let output = run(&["--list", "walk.loom", "--cases", "default", "--duration", "100"]);
    assert!(output.status.success(), "{:?}", output);
    let text = std::str::from_utf8(&output.stdout).unwrap();
    assert!(text.starts_with("Screen\tCase\tFinding\tElement\tSource\n"));
    let summary = json::parse(text.lines().last().unwrap()).unwrap();
    assert_eq!(summary.field("screens").as_double(), Some(1.));
    assert_eq!(summary.field("actions").as_double(), Some(3.));

    let output = run(&["--all", "--jobs", "13"]);
    assert_eq!(output.status.code(), Some(2), "{:?}", output);
    assert!(output.stdout.is_empty());
    assert_eq!(
        std::str::from_utf8(&output.stderr).unwrap().trim(),
        "use 1 to 12 workers and 100 to 2000 virtual milliseconds"
    );
}
