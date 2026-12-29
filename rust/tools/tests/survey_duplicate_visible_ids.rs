#![forbid(unsafe_code)]

use loom_tools::{json, protocol::Fields, runner::drive::survey};
use std::fs;

#[test]
fn survey_exercises_each_repeated_visible_id_by_its_unique_path() {
    let root = std::env::temp_dir().join(format!("loom-survey-duplicate-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("page.loom"),
        r#"
VStack {
    Button("One") { emit("one") }.id("message.10.0.101")
    Button("Two") { emit("two") }.id("message.10.0.101")
    Button("Three") { emit("three") }.id("message.10.0.101")
}
"#,
    )
    .unwrap();
    fs::write(root.join("page.test.loom"), "").unwrap();
    let result = survey(&[
        root.to_string_lossy().into_owned(),
        "--json".into(),
        "--list".into(),
        "page.loom".into(),
        "--cases".into(),
        "default".into(),
        "--duration".into(),
        "100".into(),
    ])
    .unwrap();
    let summary = json::parse(result.lines().last().unwrap()).unwrap();
    assert_eq!(summary.integer("actions"), Some(3), "{result}");
    assert_eq!(summary.integer("findings"), Some(3), "{result}");
    let contrasts = result.matches("contrast 4.13 below 4.5").count();
    assert_eq!(contrasts, 3, "{result}");
    assert!(!result.contains("ambiguous"), "{result}");
    fs::remove_dir_all(root).unwrap();
}
