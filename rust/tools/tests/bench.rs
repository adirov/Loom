#![forbid(unsafe_code)]
use loom_tools::{json, protocol::Fields, runner::bench::command};
use std::fs;

#[test]
fn bench_times_every_phase_and_names_failures() {
    let root = std::env::temp_dir().join(format!("loom-bench-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("list.loom"),
        r#"
state title = "Rows"
ScrollView {
    VStack {
        Text(title)
        for row in [1, 2, 3, 4, 5, 6] key row { Text(str(row)).frame(height: 300) }
    }
}.grow()
"#,
    )
    .unwrap();
    fs::write(
        root.join("list.mock.json"),
        r#"{"scenarios":{"update":{"update":{"title":"More"}},"wrong":{"actions":[{"tap":"absent"}]}}}"#,
    )
    .unwrap();
    fs::write(root.join("broken.loom"), "Text(").unwrap();
    let path = |name: &str| root.join(name).to_str().unwrap().to_owned();
    let output = path("report.json");
    let words = [
        path("list.loom"),
        path("list.loom@update"),
        path("list.loom@wrong"),
        path("broken.loom"),
        "--runs".into(),
        "2".into(),
        "--output".into(),
        output.clone(),
    ];
    let summary = command(&words).unwrap();
    assert!(
        summary.starts_with("2 screens, 2 failed\nbroken: 1:6: "),
        "{summary}"
    );
    assert!(summary.contains("\nlist@wrong: cannot tap #absent"));
    let report = json::parse(&fs::read_to_string(&output).unwrap()).unwrap();
    for (name, updates) in [("list", false), ("list@update", true)] {
        let runs = report.field("screens").field(name).as_list().unwrap();
        assert_eq!(runs.len(), 2);
        for run in runs {
            let time = |key| run.field(key).as_double().unwrap();
            assert!(time("openMs") > 0. && time("openMs") <= time("firstFrameMs"));
            assert!(time("scrollMs") > 0. && time("settleMs") > 0.);
            assert_eq!(time("updateMs") > 0., updates);
            assert!(time("layers") > 0. && run.field("megaCycles").is_null());
        }
    }
    let refused = [path("list.loom"), "--snapshots".into(), path("shots")];
    assert!(command(&refused).unwrap_err().contains("--snapshots"));
    fs::remove_dir_all(root).unwrap();
}
