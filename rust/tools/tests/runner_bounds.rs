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
        "loom-runner-bounds-{name}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_case(name: &str, view: &str, tests: &str) -> String {
    let dir = temp_dir(name);
    let path = dir.join("case.loom");
    fs::write(&path, view).unwrap();
    fs::write(path.with_extension("test.loom"), tests).unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let _ = fs::remove_dir_all(&dir);
    summary
}

#[test]
fn non_scroll_clip_hides_children_outside_container_but_keeps_frame() {
    let summary = run_case(
        "vertical-clip",
        r#"VStack(spacing: 0, alignment: .leading) {
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 100, height: 40).id("inside")
        Rect().frame(width: 100, height: 40).id("spacer")
        Rect().frame(width: 100, height: 40).id("partial")
        Rect().frame(width: 100, height: 40).id("outside")
        Spacer()
    }.frame(width: 200, height: 100).clip().id("box")
    Spacer()
}
"#,
        r#"test "vertical clip visibility" {
    expect(element("box").frame.y == 0)
    expect(element("inside").visible)
    expect(element("partial").visible)
    expect(element("outside").exists)
    expect(!element("outside").visible)
    expect(element("outside").frame.y == 120)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn horizontal_clip_hides_children_outside_container() {
    let summary = run_case(
        "horizontal-clip",
        r#"VStack(spacing: 0, alignment: .leading) {
    HStack(spacing: 0, alignment: .top) {
        Rect().frame(width: 80, height: 40).id("inside")
        Rect().frame(width: 40, height: 40).id("partial")
        Rect().frame(width: 40, height: 40).id("outside")
        Spacer()
    }.frame(width: 100, height: 40).clip().id("row")
    Spacer()
}
"#,
        r#"test "horizontal clip visibility" {
    expect(element("row").frame.x == 0)
    expect(element("inside").visible)
    expect(element("partial").visible)
    expect(element("outside").exists)
    expect(!element("outside").visible)
    expect(element("outside").frame.x == 120)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn unclipped_container_does_not_hide_overflowing_child_inside_viewport() {
    let summary = run_case(
        "unclipped",
        r#"VStack(spacing: 0, alignment: .leading) {
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 100, height: 120).id("first")
        Rect().frame(width: 100, height: 40).id("overflow")
        Spacer()
    }.frame(width: 200, height: 100).id("box")
    Spacer()
}
"#,
        r#"test "overflow stays visible without clip" {
    expect(element("box").frame.y == 0)
    expect(element("overflow").exists)
    expect(element("overflow").visible)
    expect(element("overflow").frame.y == 120)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn collapsing_clip_container_updates_child_visibility() {
    let summary = run_case(
        "collapse",
        r#"state h = 160
VStack(spacing: 0, alignment: .leading) {
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 100, height: 60).id("top")
        Rect().frame(width: 100, height: 40).id("gap")
        Rect().frame(width: 100, height: 60).id("bottom")
        Spacer()
    }.frame(width: 200, height: h).clip().id("header")
    Spacer()
}
"#,
        r#"test "collapse hides bottom child" {
    expect(element("top").visible)
    expect(element("bottom").visible)
    set(h: 80)
    expect(element("top").visible)
    expect(element("bottom").exists)
    expect(!element("bottom").visible)
    expect(element("bottom").frame.y == 100)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn nested_clip_and_scroll_track_cumulative_visibility() {
    let summary = run_case(
        "nested-clip-scroll",
        r#"state show = true
VStack(spacing: 0, alignment: .leading) {
    VStack(spacing: 0, alignment: .leading) {
        ScrollView {
            VStack(spacing: 0, alignment: .leading) {
                Rect().frame(width: 100, height: 140).id("lead")
                VStack(spacing: 0, alignment: .leading) {
                    if show {
                        Rect().frame(width: 100, height: 40).id("inner-top")
                        Rect().frame(width: 100, height: 60).id("inner-gap")
                        Rect().frame(width: 100, height: 40).id("inner-clipped")
                    }
                    Spacer()
                }.frame(width: 200, height: 60).clip().id("inner")
                Rect().frame(width: 100, height: 200).id("tail")
            }
        }.frame(width: 200, height: 220).id("scroll")
    }.frame(width: 200, height: 100).clip().id("outer")
    Spacer()
}
"#,
        r#"test "cumulative clip with scroll and transparent conditional" {
    expect(!element("inner-top").visible)
    expect(!element("inner-clipped").visible)
    scroll(100, id: "scroll")
    expect(element("inner-top").visible)
    expect(!element("inner-clipped").visible)
    scroll(180, id: "scroll")
    expect(!element("inner-top").visible)
    expect(!element("inner-clipped").visible)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn outer_clip_hides_child_visible_within_inner_clip() {
    let summary = run_case(
        "double-clip",
        r#"VStack(spacing: 0, alignment: .leading) {
    VStack(spacing: 0, alignment: .leading) {
        Rect().frame(width: 100, height: 60)
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 100, height: 30)
            Rect().frame(width: 100, height: 30).id("target")
            Spacer()
        }.frame(width: 200, height: 80).clip().id("inner")
        Spacer()
    }.frame(width: 200, height: 80).clip().id("outer")
    Spacer()
}
"#,
        r#"test "outer clip wins over inner clip" {
    expect(element("outer").frame.y == 0)
    expect(element("inner").frame.y == 60)
    expect(element("target").exists)
    expect(!element("target").visible)
    expect(element("target").frame.y == 90)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn scroll_path_updates_bounds_and_visibility() {
    let summary = run_case(
        "scroll-path-bounds",
        r#"state y = 0
ZStack(alignment: .topLeading) {
    ScrollView(offset: $y) { Rect().frame(height: 2000).fillWidth() }.id("list").fillWidth().fillHeight()
    Rect().frame(width: 30, height: 30)
        .scrollPath(offset: 0, at: [0, 200], y: [0, 900], scale: [1, 2]).id("mover")
}.fillWidth().fillHeight()
"#,
        r#"test "scroll path moves element out of view" {
    expect(element("mover").frame.y == 0)
    expect(element("mover").frame.width == 30)
    expect(element("mover").visible)
    scroll(id: "list", to: 100)
    expect(element("mover").frame.y == 450)
    expect(element("mover").frame.width == 45)
    expect(element("mover").visible)
    scroll(id: "list", to: 200)
    expect(element("mover").frame.y == 900)
    expect(element("mover").frame.width == 60)
    expect(!element("mover").visible)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn a_scrolled_pager_stays_between_its_pages() {
    let summary = run_case(
        "pager-between-pages",
        r#"state page = 0
state other = 0
VStack {
    Pager(selection: $page) {
        Text("A").frame(width: 320, height: 80)
        Text("B").frame(width: 320, height: 80)
    }.frame(width: 320, height: 80).id("pager")
    Rect().frame(width: 20 + other, height: 20)
}
"#,
        r#"test "between two pages" {
    scroll(240, id: "pager")
    expect(element("pager").scrollOffset == 240)
    scroll(to: 80, id: "pager")
    expect(element("pager").scrollOffset == 80)
    set(other: 5)
    advance(1000)
    expect(element("pager").scrollOffset == 80)
    expect(page == 0)
    set(page: 1)
    advance(1000)
    expect(element("pager").scrollOffset == 320)
}
"#,
    );
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn implicit_scroll_follows_the_chosen_view_that_fits() {
    let view = include_str!("../../../Tests/Fixtures/scroll-target-width.loom");
    for (width, id) in [(400, "narrow"), (600, "wide")] {
        let summary = run_case(
            "scroll-choice",
            &format!("meta width = {width}\n{view}"),
            &format!(
                r#"test "scroll" {{
    scroll(40)
    expect(element("{id}").scrollOffset == 40)
    scroll(to: 130)
    expect(element("{id}").scrollOffset == 130)
}}"#
            ),
        );
        assert_eq!(summary, "1 passed, 0 failed");
    }
}

#[test]
fn implicit_scroll_fails_when_only_an_unchosen_view_can_scroll() {
    let summary = run_case(
        "scroll-absent",
        r#"ViewThatFits {
    Rect().frame(width: 50, height: 50)
    ScrollView { Rect().frame(height: 900) }.frame(width: 100, height: 100)
}"#,
        r#"test "scroll" { scroll(40) }"#,
    );
    assert!(
        summary.ends_with("scroll: no matching scroll element"),
        "{summary}"
    );
}

#[test]
fn a_deep_page_fits_the_stack_of_an_unoptimized_build() {
    let dir = temp_dir("deep-page");
    let page = dir.join("page.loom");
    let levels = 70;
    let (open, close) = ("VStack { ".repeat(levels), " }".repeat(levels));
    fs::write(&page, format!("{open}Text(\"a\").id(\"deep\"){close}\n")).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .arg("tree")
        .arg(&page)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(output.status.success(), "{:?}", output.status);
    let shown = String::from_utf8(output.stdout).unwrap();
    assert_eq!(shown.lines().count(), levels + 1);
    assert!(shown.lines().last().unwrap().contains("text #deep"));
}
