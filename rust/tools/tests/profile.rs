#![forbid(unsafe_code)]
use loom_tools::{json, protocol::Fields, runner::profile::command};
use std::fs;

#[test]
fn profile_names_the_expressions_of_every_phase() {
    let root = std::env::temp_dir().join(format!("loom-profile-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("page.loom");
    fs::write(
        &file,
        r#"
state count = 0
state parts = [3, 1, 2]
func total(n) = n < 1 ? 0 : n + total(n - 1)
component Row(n) { Text("Row \(total(n))").frame(height: 300) }
ScrollView {
    VStack {
        Text("Count \(total(count))")
        Text(str(parts.map(n => n + 1)))
        for row in [1, 2, 3, 4, 5, 6] key row { Row(row) }
    }
}.grow()
"#,
    )
    .unwrap();
    let file = file.to_str().unwrap().to_owned();
    let report = command(&[file.clone(), "--json".into()]).unwrap();
    let report = json::parse(&report).unwrap();
    assert_eq!(report.field("updateSlots").as_list().unwrap()[0].as_str(), Some("count"));
    let tables = report.field("functions").as_list().unwrap();
    let row = |phase: usize, name: &str, line: i64| {
        let rows = tables[phase].field("rows").as_list().unwrap().iter();
        let row = rows.clone().find(|row| row.field("name").as_str() == Some(name))?;
        assert_eq!(row.field("site").field("file").as_str(), Some("page.loom"));
        assert_eq!(row.field("site").field("line").as_int(), Some(line));
        Some([row.field("calls"), row.field("evaluations")].map(|n| n.as_int().unwrap()))
    };
    let shown = row(0, "text.text in Row", 5).unwrap()[0];
    assert!(shown > 0);
    assert!(row(0, "total", 4).unwrap()[0] > shown);
    assert_eq!(row(0, "map lambda in view", 9), Some([1, 0]));
    assert_eq!(row(1, "total", 4), Some([1, 0]));
    assert_eq!(row(1, "text.text", 8), Some([1, 1]));
    assert_eq!(row(1, "text.text in Row", 5), None);
    let phases = report.field("phases").as_list().unwrap();
    assert_eq!(phases[2].field("scrollDistance").as_double(), Some(296.));
    let summary = command(&[file.clone(), "--top".into(), "1".into()]).unwrap();
    assert!(summary.contains("\nopen: ") && summary.contains(" more\n"), "{summary}");
    let refused = command(&[file, "--top".into(), "0".into()]).unwrap_err();
    assert_eq!(refused, "--top takes a positive number");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn changing_one_progress_value_keeps_the_other_rows_keys_and_heights() {
    let root = std::env::temp_dir().join(format!("loom-profile-list-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("list.loom");
    fs::write(
        &file,
        r#"
state rows = []
func height(row) = row.h ?? floor(row / 4294967296)
ScrollView {
    List {
        for row in rows key (row.k ?? row % 4294967296) {
            Rect().frame(width: row.p, height: height(row))
        }.rowHeight(height(row))
    }
}.grow()
"#,
    )
    .unwrap();
    let rows = |progress| {
        let values = (1..=512).map(|k| {
            let p = if k == 3 { progress } else { 0 };
            format!(r#"{{"k":{k},"h":50,"p":{p}}}"#)
        });
        format!(r#"{{"rows":[{}]}}"#, values.collect::<Vec<_>>().join(","))
    };
    fs::write(
        root.join("list.mock.json"),
        format!(
            r#"{{"scenarios":{{"default":{{"state":{},"update":{}}}}}}}"#,
            rows(10),
            rows(20)
        ),
    )
    .unwrap();
    let output = command(&[file.to_str().unwrap().into(), "--json".into()]).unwrap();
    fs::remove_dir_all(root).unwrap();
    let report = json::parse(&output).unwrap();
    let phases = report.field("functions").as_list().unwrap();
    let evaluations = |phase: usize| phases[phase].field("evaluations").as_int().unwrap();
    assert!(evaluations(0) >= 1024);
    assert!(
        (1..64).contains(&evaluations(1)),
        "update evaluated {} expressions",
        evaluations(1)
    );
}
