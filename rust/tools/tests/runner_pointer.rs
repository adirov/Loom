#![forbid(unsafe_code)]

use loom_tools::{check::Environment, runner};
use std::fs;

#[test]
fn simulated_pointer_preserves_local_and_window_points() {
    let dir = std::env::temp_dir().join(format!("loom-runner-pointer-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (name, child, parent, tap, center, menu, menu_center) in [
        (
            "plain",
            "",
            "",
            "160.0, 340.0",
            "200.0, 350.0",
            "160.0, 340.0",
            "200.0, 350.0",
        ),
        (
            "offset",
            ".offset(x: 10, y: 20)",
            "",
            "170.0, 360.0",
            "210.0, 370.0",
            "170.0, 360.0",
            "210.0, 370.0",
        ),
        (
            "scale",
            ".scale(0.5)",
            "",
            "180.0, 345.0",
            "200.0, 350.0",
            "180.0, 345.0",
            "200.0, 350.0",
        ),
        (
            "rotate",
            ".rotation(180)",
            "",
            "240.0, 360.0",
            "200.0, 350.0",
            "240.0, 360.0",
            "200.0, 350.0",
        ),
        (
            "nested",
            ".offset(x: 10, y: 20)",
            ".scale(0.5).offset(x: 5, y: 10)",
            "190.0, 365.0",
            "210.0, 370.0",
            "170.0, 360.0",
            "210.0, 370.0",
        ),
    ] {
        let screen = format!(
            r#"state pos = [-1]
ZStack {{
    Text("target").frame(width: 100, height: 60).id("btn"){child}
        .onTap {{ pos = [x, y, rootX, rootY] }}
}}{parent}.onMenu {{ pos = [x, y, rootX, rootY] }}
"#
        );
        let tests = format!(
            r#"test "tap" {{
    tap("btn", x: 10, y: 20)
    expect(pos == [10.0, 20.0, {tap}])
    tap("btn")
    expect(pos == [50.0, 30.0, {center}])
}}
test "menu on parent" {{
    menu("btn", x: 10, y: 20)
    expect(pos == [{menu}, {tap}])
    menu("btn")
    expect(pos == [{menu_center}, {center}])
}}
"#
        );
        fs::write(dir.join(format!("{name}.loom")), screen).unwrap();
        fs::write(dir.join(format!("{name}.test.loom")), tests).unwrap();
    }
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.0.len(), 10);
    assert_eq!(report.failed(), 0, "{}", report.summary());
}

#[test]
fn menu_reports_the_segment_under_the_point_without_selecting_it() {
    let dir = std::env::temp_dir().join(format!("loom-runner-segment-menu-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("tabs.loom"),
        r#"state tab = 2
state picked = -99
VStack {
    Segments(titles: ["A", "B", "C"], binding: $tab)
        .frame(width: 216, height: 40).id("tabs")
        .onMenu { picked = segment }
    Segments(titles: ["A", "B", "C"], binding: $tab)
        .frame(width: 306, height: 40).scale(0.5).offset(x: 25, y: 10).id("wide")
        .onMenu { picked = segment }
    Segments(titles: ["A", "B", "C"], binding: $tab)
        .frame(width: 96, height: 40).id("narrow")
        .onMenu { picked = segment }
    Text("Other").id("other").onMenu { picked = segment }
}.padding(16)
"#,
    )
    .unwrap();
    fs::write(
        dir.join("tabs.test.loom"),
        r#"test "center, boundaries and insets" {
    menu("tabs")
    expect(picked == 1)
    menu("tabs", x: 1, y: 20)
    expect(picked == -1)
    menu("tabs", x: 3, y: 20)
    expect(picked == 0)
    menu("tabs", x: 73, y: 20)
    expect(picked == 1)
    menu("tabs", x: 143, y: 20)
    expect(picked == 2)
    menu("tabs", x: 213, y: 20)
    expect(picked == -1)
    expect(tab == 2)
}
test "use local width" {
    menu("wide", x: 90, y: 20)
    expect(picked == 0)
    menu("wide", x: 250, y: 20)
    expect(picked == 2)
}
test "selected title revealed in a narrow strip" {
    menu("narrow", x: 75, y: 20)
    expect(picked == 2)
}
test "ordinary menu" {
    menu("other")
    expect(picked == -1)
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed");
}

#[test]
fn menu_uses_layer_insets_and_the_gaps_between_glass_segments() {
    let dir = std::env::temp_dir().join(format!("loom-menu-geometry-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = r#"state picked = -99
state local = -1
VStack {
    Segments(titles: ["A", "B", "C"], selected: 0).frame(width: 216, height: 40)
        .padding(leading: 10).id("padded").onMenu { picked = segment local = x }
    Segments(titles: ["A", "B", "C"], selected: 0, glassSize: "xl")
        .frame(width: 216, height: 40).id("glass").onMenu { picked = segment }
    Segments(titles: ["A", "B", "C"], selected: 0, glassSize: "xl")
        .frame(width: 216, height: 40).opacity(0.5).id("flat").onMenu { picked = segment }
    VStack {
        Segments(titles: ["A", "B", "C"], selected: 0, glassSize: "xl")
            .frame(width: 216, height: 40).id("faded").onMenu { picked = segment }
    }.opacity(0.5)
    Segments(titles: ["A", "B", "C"], selected: 0, glassSize: "xl")
        .frame(width: 216, height: 40).rotation(180).id("turned").onMenu { picked = segment }
}
"#;
    for (direction, left, right, first) in [("ltr", -1, 2, 0), ("rtl", 2, -1, 2)] {
        let page = dir.join(format!("{direction}.loom"));
        fs::write(&page, source).unwrap();
        fs::write(
            page.with_extension("mock.json"),
            format!(r#"{{"direction":"{direction}"}}"#),
        )
        .unwrap();
        let tests = format!(
            r#"test "physical padding preserves the event coordinate" {{
    menu("padded", x: 10, y: 20)
    expect(local == 10)
    expect(picked == {left})
    menu("padded", x: 206, y: 20)
    expect(local == 206)
    expect(picked == {right})
}}
test "glass gaps and fallback" {{
    menu("glass", x: 35, y: 20)
    expect(picked == -1)
    menu("glass", x: 88, y: 20)
    expect(picked == 0)
    menu("glass", x: 89, y: 20)
    expect(picked == -1)
    menu("glass", x: 108, y: 20)
    expect(picked == 1)
    menu("flat", x: 35, y: 20)
    expect(picked == {first})
    menu("faded", x: 35, y: 20)
    expect(picked == {first})
    menu("turned", x: 35, y: 20)
    expect(picked == {first})
}}
"#
        );
        fs::write(page.with_extension("test.loom"), tests).unwrap();
    }
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed");
}
