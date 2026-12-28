#![forbid(unsafe_code)]

use loom_tools::{check::Environment, runner};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "loom-runner-reach-{name}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_case(name: &str, view: &str, tests: &str, mock: Option<&str>) -> String {
    let dir = temp_dir(name);
    let path = dir.join("case.loom");
    fs::write(&path, view).unwrap();
    fs::write(path.with_extension("test.loom"), tests).unwrap();
    if let Some(mock) = mock {
        fs::write(path.with_extension("mock.json"), mock).unwrap();
    }
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let _ = fs::remove_dir_all(&dir);
    summary
}

#[test]
fn hidden_and_transparent_ancestors_report_reason() {
    let summary = run_case(
        "hidden-opacity",
        r#"state text = ""
state choice = 0
VStack(spacing: 0, alignment: .leading) {
    Button("Hidden") {}.hidden(true).id("hidden-self")
    Button("Zero") {}.opacity(0).id("zero-self")
    VStack(spacing: 0, alignment: .leading) {
        Button("Named") {}.id("in-named")
    }.opacity(0).id("fade-box")
    VStack(spacing: 0, alignment: .leading) {
        Button("Anon") {}.id("in-anon")
    }.hidden(true)
    TextField("Field", text: $text).id("visible-field")
    Segments(titles: ["A", "B"], binding: $choice).id("visible-seg")
    Button("Ok") {}.id("visible-btn").onMenu {}
}
"#,
        r#"test "hidden self" { tap("hidden-self") }
test "opacity zero self" { tap("zero-self") }
test "opacity zero named ancestor" { tap("in-named") }
test "hidden anonymous ancestor" { tap("in-anon") }
test "visible controls succeed" {
    tap("visible-btn")
    menu("visible-btn")
    focus("visible-field")
    type("visible-field", "hi")
    expect(text == "hi")
    select("visible-seg", 1)
    expect(choice == 1)
}
"#,
        None,
    );
    assert!(summary.starts_with("1 passed, 4 failed"), "{summary}");
    for expected in [
        "hidden self: cannot tap #hidden-self: it is hidden or fully transparent",
        "opacity zero self: cannot tap #zero-self: it is hidden or fully transparent",
        "opacity zero named ancestor: cannot tap #in-named: #fade-box around it is hidden or fully transparent",
        "hidden anonymous ancestor: cannot tap #in-anon: a view around it is hidden or fully transparent",
    ] {
        assert!(
            summary.contains(expected),
            "missing {expected:?} in:\n{summary}"
        );
    }
}

#[test]
fn empty_frame_reports_no_size_with_coordinates() {
    let summary = run_case(
        "empty-frame",
        r#"VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 40, height: 20)
    Button("Empty") {}.frame(width: 0, height: 0).id("empty-btn")
    Spacer()
}
"#,
        r#"test "empty tap" { tap("empty-btn") }
"#,
        None,
    );
    assert!(summary.starts_with("0 passed, 1 failed"), "{summary}");
    assert!(
        summary.contains("cannot tap #empty-btn: it has no size (x 0, y 20, 0×0)"),
        "{summary}"
    );
}

#[test]
fn outside_viewport_reports_reason_for_all_interactive_commands() {
    let summary = run_case(
        "outside-viewport",
        r#"state text = ""
state choice = 0
VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 100, height: 220)
    Button("Btn") {}.frame(width: 80, height: 30).id("off-btn").onMenu {}
    TextField("Name", text: $text).frame(width: 100, height: 30).id("off-field")
    Segments(titles: ["A", "B"], binding: $choice).frame(width: 100, height: 30).id("off-seg")
    Spacer()
}
"#,
        r#"test "tap outside" { tap("off-btn") }
test "menu outside" { menu("off-btn") }
test "focus outside" { focus("off-btn") }
test "type outside" { type("off-field", "a") }
test "select outside" { select("off-seg", 1) }
"#,
        Some(r#"{"width": 200, "height": 200}"#),
    );
    assert!(summary.starts_with("0 passed, 5 failed"), "{summary}");
    for expected in [
        "tap outside: cannot tap #off-btn: it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file",
        "menu outside: cannot open the menu of #off-btn: it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file",
        "focus outside: cannot focus #off-btn: it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file",
        "type outside: cannot type into #off-field: it is outside the 200×200 viewport (x 0, y 250, 100×30); scroll to it with scroll(…) or set width and height in the mock file",
        "select outside: cannot select in #off-seg: it is outside the 200×200 viewport (x 0, y 280, 100×30); scroll to it with scroll(…) or set width and height in the mock file",
    ] {
        assert!(
            summary.contains(expected),
            "missing {expected:?} in:\n{summary}"
        );
    }
}

#[test]
fn clipped_by_scroll_and_clip_containers_report_ancestor_name() {
    let summary = run_case(
        "clipped-ancestors",
        r#"state tapped = false
VStack(spacing: 0, alignment: .leading) {
    ScrollView {
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 100, height: 140)
            Button("Low") { tapped = true }.frame(width: 80, height: 30).id("in-named-scroll")
        }
    }.frame(width: 200, height: 80).id("scroller")
    ScrollView {
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 100, height: 140)
            Button("Low") {}.frame(width: 80, height: 30).id("in-anon-scroll")
        }
    }.frame(width: 200, height: 80)
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 100, height: 120)
        Button("Cut") {}.frame(width: 80, height: 30).id("in-named-clip")
        Spacer()
    }.frame(width: 200, height: 80).clip().id("clipper")
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 100, height: 120)
        Button("Cut") {}.frame(width: 80, height: 30).id("in-anon-clip")
        Spacer()
    }.frame(width: 200, height: 80).clip()
    Spacer()
}
"#,
        r#"test "clipped by named scroll" { tap("in-named-scroll") }
test "clipped by unnamed scroll" { tap("in-anon-scroll") }
test "clipped by named clip container" { tap("in-named-clip") }
test "clipped by unnamed clip container" { tap("in-anon-clip") }
test "scrolling into view makes button tappable" {
    scroll(100, id: "scroller")
    tap("in-named-scroll")
    expect(tapped)
}
"#,
        None,
    );
    assert!(summary.starts_with("1 passed, 4 failed"), "{summary}");
    for expected in [
        "clipped by named scroll: cannot tap #in-named-scroll: it is clipped by #scroller (x 0, y 140, 80×30); scroll to it with scroll(…, id:)",
        "clipped by unnamed scroll: cannot tap #in-anon-scroll: it is clipped by its scroll view (x 0, y 220, 80×30); scroll to it with scroll(…, id:)",
        "clipped by named clip container: cannot tap #in-named-clip: it is clipped by #clipper (x 0, y 280, 80×30); scroll to it with scroll(…, id:)",
        "clipped by unnamed clip container: cannot tap #in-anon-clip: it is clipped by a clipping view around it (x 0, y 360, 80×30); scroll to it with scroll(…, id:)",
    ] {
        assert!(
            summary.contains(expected),
            "missing {expected:?} in:\n{summary}"
        );
    }
}

#[test]
fn canonical_ids_share_the_first_sized_element_and_duplicate_count() {
    let summary = run_case(
        "canonical-ids",
        r#"state count = 0
VStack {
    Text("Save").id("café").onTap { count = 1 }
    Text("First").id("Чай").onTap { count = 2 }
    Text("Second").id("Чай").onTap { count = 3 }
    Text("Empty").frame(width: 0, height: 0).id("ë").onTap { count = 4 }
    Text("Visible").id("ë").onTap { count = 5 }
    VStack {
        Text("One").id("Key").onTap { count = 6 }
        Text("Two").id("Key").onTap { count = 7 }
    }.opacity(0).id("ghost")
}
"#,
        r#"test "single" {
    expect(element("café").text == "Save")
    tap("café")
    expect(count == 1)
    expect(!element("cafe").exists)
    expect(!element("Café").exists)
}
test "first" {
    expect(element("Чай").text == "First")
    tap("Чай")
    expect(count == 2)
}
test "sized" {
    expect(element("ë").text == "Visible")
    tap("ë")
    expect(count == 5)
}
test "duplicate" { tap("Key") }
"#,
        None,
    );
    assert!(summary.starts_with("3 passed, 1 failed"), "{summary}");
    assert!(
        summary.ends_with("duplicate: cannot tap #Key: #ghost around it is hidden or fully transparent; 2 elements have id Key and the first one with a size is used, so give each one its own id"),
        "{summary}"
    );
}

#[test]
fn transformed_targets_use_drawn_bounds_for_reach_and_layout_bounds_for_frame() {
    let check = |child: &str, parent: &str, reason: Option<&str>| {
        let source = format!(
            r#"meta width = 200
meta height = 200
state n = 0
VStack(spacing: 0, alignment: .leading) {{
    VStack(spacing: 0, alignment: .leading) {{
        Button("Tap") {{ n = 1 }}.frame(width: 40, height: 20){child}.id("btn")
    }}.frame(width: 40, height: 20){parent}.id("box")
    Spacer()
}}
"#
        );
        let visible = reason.is_none();
        let tests = format!(
            r#"test "inspect" {{
    expect(element("btn").visible == {visible})
    expect(element("btn").frame.x == 0)
    expect(element("btn").frame.width == 40)
}}
test "tap" {{ tap("btn") expect(n == 1) }}
"#
        );
        let summary = run_case("transforms", &source, &tests, None);
        if let Some(reason) = reason {
            assert!(summary.starts_with("1 passed, 1 failed"), "{summary}");
            assert!(
                summary.ends_with(&format!("tap: cannot tap #btn: {reason}")),
                "{summary}"
            );
        } else {
            assert_eq!(summary, "2 passed, 0 failed");
        }
    };
    check(
        ".offset(x: -300)",
        "",
        Some(
            "it is outside the 200×200 viewport (x -300, y 0, 40×20); scroll to it with scroll(…) or set width and height in the mock file",
        ),
    );
    let matrix = ".transform([1,0,0,1,300,0])";
    for (child, parent) in [(matrix, ""), ("", matrix)] {
        check(
            child,
            parent,
            Some(
                "it is outside the 200×200 viewport (x 300, y 0, 40×20); scroll to it with scroll(…) or set width and height in the mock file",
            ),
        );
    }
    check("", ".scale(0)", Some("it has no size (x 20, y 10, 0×0)"));
    check(
        ".offset(x: 65)",
        ".clip().offset(x: 5)",
        Some("it is clipped by #box (x 70, y 0, 40×20); scroll to it with scroll(…, id:)"),
    );
    check(".offset(x: 35)", ".clip()", None);
    check(".offset(x: -20)", "", None);
    check(".offset(x: -300)", ".offset(x: 300)", None);
    check(
        ".offset(x: -30)",
        ".clip().offset(x: 210)",
        Some("it is not visible (x 180, y 0, 40×20)"),
    );
}

#[test]
fn a_shifted_button_is_clipped_by_a_horizontal_scroll_but_not_a_plain_list() {
    for (container, x, visible) in [
        ("List", 60, true),
        ("ScrollView(.horizontal)", 60, false),
        ("ScrollView(.horizontal)", 40, false),
        ("ScrollView(.horizontal)", 39, true),
    ] {
        let source = format!(
            r#"meta width = 200
meta height = 200
state n = 0
VStack(spacing: 0, alignment: .leading) {{
    {container} {{
        Button("Tap") {{ n = 1 }}.frame(width: 40, height: 20).offset(x: {x}).id("btn")
    }}.frame(width: 40, height: 20).id("box")
    Spacer()
}}
"#
        );
        let tests = format!(
            r#"test "inspect" {{ expect(element("btn").visible == {visible}) }}
test "tap" {{ tap("btn") expect(n == 1) }}
"#
        );
        let summary = run_case("scroll-clip", &source, &tests, None);
        if visible {
            assert_eq!(summary, "2 passed, 0 failed", "{container} at {x}");
        } else {
            assert!(summary.starts_with("1 passed, 1 failed"), "{summary}");
            assert!(
                summary.ends_with(&format!("tap: cannot tap #btn: it is clipped by #box (x {x}, y 0, 40×20); scroll to it with scroll(…, id:)")),
                "{summary}"
            );
        }
    }
}

#[test]
fn duplicate_ids_append_note_for_tap_and_type_only() {
    let summary = run_case(
        "duplicates",
        r#"state text = ""
VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 100, height: 220)
    Button("A") {}.frame(width: 80, height: 30).id("dup-btn").onMenu {}
    Button("B") {}.frame(width: 80, height: 30).id("dup-btn")
    TextField("A", text: $text).frame(width: 100, height: 30).id("dup-field")
    TextField("B", text: $text).frame(width: 100, height: 30).id("dup-field")
    Spacer()
}
"#,
        r#"test "tap dup" { tap("dup-btn") }
test "type dup" { type("dup-field", "x") }
test "menu dup" { menu("dup-btn") }
test "focus dup" { focus("dup-btn") }
"#,
        Some(r#"{"width": 200, "height": 200}"#),
    );
    assert!(summary.starts_with("0 passed, 4 failed"), "{summary}");
    for expected in [
        "tap dup: cannot tap #dup-btn: it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file; 2 elements have id dup-btn and the first one with a size is used, so give each one its own id",
        "type dup: cannot type into #dup-field: it is outside the 200×200 viewport (x 0, y 280, 100×30); scroll to it with scroll(…) or set width and height in the mock file; 2 elements have id dup-field and the first one with a size is used, so give each one its own id",
    ] {
        assert!(
            summary.contains(expected),
            "missing {expected:?} in:\n{summary}"
        );
    }
    let menu_line = summary
        .lines()
        .find(|line| line.contains("menu dup:"))
        .unwrap_or("");
    assert!(
        menu_line.ends_with("it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file"),
        "unexpected menu line: {menu_line:?}"
    );
    let focus_line = summary
        .lines()
        .find(|line| line.contains("focus dup:"))
        .unwrap_or("");
    assert!(
        focus_line.ends_with("it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file"),
        "unexpected focus line: {focus_line:?}"
    );
}

#[test]
fn unsized_image_button_is_tappable_while_zero_frame_reports_no_size() {
    let summary = run_case(
        "unsized-image-button",
        r#"state tapped = false
VStack(spacing: 0, alignment: .leading) {
    Button { Image("chevron.right") }.id("next")
    Button { Image("chevron.right") }.frame(width: 0, height: 0).id("zero-img")
    Button("Go") { tapped = true }.id("go")
    Spacer()
}
"#,
        r#"test "image button tappable" {
    tap("next")
    tap("go")
    expect(tapped)
}
test "zero frame image button fails" {
    tap("zero-img")
}
"#,
        None,
    );
    assert!(summary.starts_with("1 passed, 1 failed"), "{summary}");
    assert!(
        !summary.contains("cannot tap #next: it has no size"),
        "unexpected no-size failure for #next:\n{summary}"
    );
    assert!(
        summary.contains("cannot tap #zero-img: it has no size"),
        "missing no-size failure for #zero-img:\n{summary}"
    );
}
