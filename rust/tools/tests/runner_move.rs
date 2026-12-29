#![forbid(unsafe_code)]

use loom_tools::{check::Environment, runner};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

fn temp_dir(name: &str) -> std::path::PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "loom-runner-move-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    dir
}

fn run_case(name: &str, doc: &str, test: &str) -> runner::Report {
    let dir = temp_dir(name);
    let path = dir.join("case.loom");
    fs::write(&path, doc).unwrap();
    fs::write(path.with_extension("test.loom"), test).unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    report
}

fn assert_error(report: &runner::Report, test_name: &str, expected: &str) {
    let summary = report.summary();
    let line = format!("{test_name}: {expected}");
    assert!(summary.contains(&line), "missing `{line}` in:\n{summary}");
}

#[test]
fn move_guards_busy_move_disabled_and_non_reorderable_rows() {
    let doc = r#"state items = ["a", "b", "c", "d"]
state moves = []
state lockRow = false
state busyList = false
state busyRow = false
VStack {
    Text("Plain").id("plain")
    for item in items key item {
        Text(item).id("static-\(item)")
    }
    VStack {
        for item in items key item {
            if item == "d" {
                Text(item).id("row-\(item)").moveDisabled(true)
            } else {
                Text(item)
                    .id("row-\(item)")
                    .moveDisabled(item == "c" || (lockRow && item == "a"))
                    .busy(busyRow && item == "a")
            }
        }.onMove {
            moves = moves + ["\(from)->\(to)"]
        }
    }.busy(busyList)
}
"#;
    let test = r#"test "busy row refuses move" {
    set(busyRow: true)
    move("row-a", to: 1)
}
test "busy ancestor refuses move" {
    set(busyList: true)
    move("row-a", to: 1)
}
test "row outside onMove loop fails with Swift message" {
    move("plain", to: 0)
}
test "row in loop without onMove fails with Swift message" {
    move("static-a", to: 1)
}
test "moveDisabled row cannot move" {
    move("row-c", to: 1)
}
test "conditional moveDisabled row cannot move" {
    set(lockRow: true)
    move("row-a", to: 1)
}
test "nested conditional moveDisabled row cannot move" {
    move("row-d", to: 1)
}
"#;
    let report = run_case("guards", doc, test);
    let summary = report.summary();
    assert!(summary.starts_with("0 passed, 7 failed"), "{summary}");
    assert_error(&report, "busy row refuses move", "cannot move #row-a: it is busy");
    assert_error(&report, "busy ancestor refuses move", "cannot move #row-a: it is busy");
    assert_error(
        &report,
        "row outside onMove loop fails with Swift message",
        "cannot move #plain: neither it nor a row around it is in a loop with .onMove { … }",
    );
    assert_error(
        &report,
        "row in loop without onMove fails with Swift message",
        "cannot move #static-a: neither it nor a row around it is in a loop with .onMove { … }",
    );
    assert_error(
        &report,
        "moveDisabled row cannot move",
        "cannot move #row-c: its row cannot move (.moveDisabled)",
    );
    assert_error(
        &report,
        "conditional moveDisabled row cannot move",
        "cannot move #row-a: its row cannot move (.moveDisabled)",
    );
    assert_error(
        &report,
        "nested conditional moveDisabled row cannot move",
        "cannot move #row-d: its row cannot move (.moveDisabled)",
    );
}

#[test]
fn move_respects_movable_range_and_skips_same_index() {
    let doc = r#"state items = ["a", "b", "c", "d", "e"]
state moves = []
VStack {
    for item in items key item {
        Text(item)
            .id("row-\(item)")
            .moveDisabled(item == "c")
    }.onMove {
        moves = moves + ["\(from)->\(to)"]
    }
}
"#;
    let test = r#"test "same index is a no-op" {
    move("row-a", to: 0)
    move("row-b", to: 1)
    expect(moves == [])
}
test "move within allowed segment fires onMove" {
    move("row-a", to: 1)
    move("row-d", to: 4)
    expect(moves == ["0->1", "3->4"])
}
test "cannot move across moveDisabled barrier" {
    move("row-a", to: 2)
}
test "cannot move below lower bound" {
    move("row-d", to: 2)
}
test "cannot move to negative index" {
    move("row-a", to: -1)
}
test "cannot move past list end" {
    move("row-e", to: 5)
}
"#;
    let report = run_case("range", doc, test);
    let summary = report.summary();
    assert!(summary.starts_with("2 passed, 4 failed"), "{summary}");
    assert_error(
        &report,
        "cannot move across moveDisabled barrier",
        "cannot move #row-a: index 2 is outside 0…1, where its row can move",
    );
    assert_error(
        &report,
        "cannot move below lower bound",
        "cannot move #row-d: index 2 is outside 3…4, where its row can move",
    );
    assert_error(
        &report,
        "cannot move to negative index",
        "cannot move #row-a: index -1 is outside 0…1, where its row can move",
    );
    assert_error(
        &report,
        "cannot move past list end",
        "cannot move #row-e: index 5 is outside 3…4, where its row can move",
    );
}

#[test]
fn move_respects_sticky_headers_in_lazy_list() {
    let doc = r#"state items = [
    ["id": "h1", "header": true],
    ["id": "a", "header": false],
    ["id": "b", "header": false],
    ["id": "h2", "header": true],
    ["id": "c", "header": false],
    ["id": "d", "header": false]
]
state moves = []
ScrollView {
    List {
        for item in items key item.id {
            if item.header {
                Text(item.id).frame(height: 30).fillWidth().sticky().id("row-\(item.id)")
            } else {
                Text(item.id).frame(height: 30).fillWidth().id("row-\(item.id)")
            }
        }.onMove {
            moves = moves + ["\(from)->\(to)"]
        }
    }
}.frame(width: 300, height: 300)
"#;
    let test = r#"test "same section move succeeds" {
    move("row-a", to: 2)
    move("row-d", to: 4)
    expect(moves == ["1->2", "5->4"])
}
test "header cannot move" {
    move("row-h1", to: 1)
}
test "cannot move before section header" {
    move("row-c", to: 2)
}
test "cannot move past next section header" {
    move("row-a", to: 3)
}
"#;
    let report = run_case("headers", doc, test);
    let summary = report.summary();
    assert!(summary.starts_with("1 passed, 3 failed"), "{summary}");
    assert_error(
        &report,
        "header cannot move",
        "cannot move #row-h1: its row cannot move (.moveDisabled)",
    );
    assert_error(
        &report,
        "cannot move before section header",
        "cannot move #row-c: index 2 is outside 4…5, where its row can move",
    );
    assert_error(
        &report,
        "cannot move past next section header",
        "cannot move #row-a: index 3 is outside 1…2, where its row can move",
    );
}

#[test]
fn move_tracks_the_displayed_index_without_changing_the_source_list() {
    let doc = r#"state items = [1, 2, 3]
ScrollView {
    List {
        for it in items key it {
            Text("Row \(it)").frame(height: 30).fillWidth().id("row-\(it)")
        }.onMove { emit("moved", from, to) }
    }
}.id("list").grow()
"#;
    let test = r#"test "move the same row back" {
    move("row-1", to: 1)
    move("row-1", to: 1)
    expectEvent("moved", count: 1)
    move("row-1", to: 0)
    expectEvent("moved", count: 2)
    expectEvent("moved", args: [0, 1])
    expectEvent("moved", args: [1, 0])
    expect(items == [1, 2, 3])
}
"#;
    let summary = run_case("display-order", doc, test).summary();
    assert!(summary.starts_with("1 passed, 0 failed"), "{summary}");
}
