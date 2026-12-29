#![forbid(unsafe_code)]

use loom_tools::{check::Environment, json, protocol::Fields, runner};
use std::{fs, process::Command};

mod support;

fn cli_tests(folder: &std::path::Path, args: &[&str]) -> loom_tools::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .current_dir(folder)
        .args(["test", "--json"])
        .args(args)
        .output()
        .unwrap();
    json::read(&output.stdout, 8192, 24, true).unwrap()
}

#[cfg(unix)]
#[test]
fn cli_tests_keep_the_screen_and_fixture_beside_the_supplied_name() {
    use std::os::unix::fs::symlink;

    let dir = support::Folder::new();
    let pages = dir.join("packages/App/Sources/App/Loom");
    fs::create_dir_all(&pages).unwrap();
    symlink(&pages, dir.join("link")).unwrap();
    let empty = cli_tests(&dir, &["link"]);
    let error = empty.string("error").unwrap();
    assert!(error.ends_with("/link"), "{error}");
    fs::write(pages.join("page.loom"), r#"Text("Page").id("title")"#).unwrap();
    fs::write(
        pages.join("page.test.loom"),
        r#"test "page" { expect(element("title").text == "Page") }"#,
    )
    .unwrap();
    symlink("page.loom", pages.join("preview.loom")).unwrap();
    let missing = cli_tests(&dir, &["link/preview.loom"]);
    let error = missing.string("error").unwrap();
    assert!(error.ends_with("/link/preview.test.loom"), "{error}");
    fs::write(
        pages.join("preview.test.loom"),
        r#"test "preview" { expect(true) }"#,
    )
    .unwrap();
    for args in [
        &["link/preview.loom"][..],
        &["link/missing/../preview.loom"],
        &["preview", "--repo", "."],
    ] {
        let report = cli_tests(&dir, args);
        let tests = report.field("tests").as_list().unwrap();
        assert_eq!(tests[0].string("name"), Some("preview"), "{args:?}");
        let file = std::path::Path::new(tests[0].string("file").unwrap());
        assert!(file.is_absolute(), "{args:?}: {file:?}");
        assert_eq!(
            file.canonicalize().unwrap(),
            pages.join("preview.test.loom").canonicalize().unwrap()
        );
    }
    fs::write(pages.join("other.loom"), r#"Text("Other").id("title")"#).unwrap();
    symlink("page.test.loom", pages.join("other.test.loom")).unwrap();
    let report = cli_tests(&dir, &["link/other.test.loom"]);
    let tests = report.field("tests").as_list().unwrap();
    let file = tests[0].string("file").unwrap();
    assert!(file.ends_with("/link/other.test.loom"), "{file}");
    assert!(tests[0].string("error").unwrap().contains("Other"));
}

#[test]
fn cli_tests_report_named_files_and_directory_entries_separately() {
    let dir = support::Folder::new();
    let pages = dir.join("Café");
    fs::create_dir(&pages).unwrap();
    fs::write(pages.join("page.loom"), r#"Text("Page")"#).unwrap();
    let test = pages.join("page.test.loom");
    fs::write(&test, r#"test "page" { expect(true) }"#).unwrap();
    let physical = test.canonicalize().unwrap();
    let named = if cfg!(target_os = "macos") {
        let path = dir
            .canonicalize()
            .unwrap()
            .join("Cafe\u{301}/page.test.loom");
        let text = path.to_str().unwrap();
        std::path::PathBuf::from(text.strip_prefix("/private").unwrap_or(text))
    } else {
        test.clone()
    };
    for (input, expected) in [
        ("Café/page.loom", &named),
        ("Café/page.test.loom", &named),
        ("Café", &physical),
    ] {
        let report = cli_tests(&dir, &[input]);
        let tests = report.field("tests").as_list().unwrap();
        assert_eq!(tests[0].string("file"), expected.to_str(), "{input}");
    }
    fs::write(pages.join("page.loom"), "import \"./badge.loom\"\nBadge()").unwrap();
    fs::write(pages.join("badge.loom"), "component Badge() { Text(+) }").unwrap();
    let report = cli_tests(&dir, &["Café"]);
    let tests = report.field("tests").as_list().unwrap();
    let module = if cfg!(target_os = "macos") {
        named
    } else {
        physical
    };
    assert_eq!(
        tests[0].string("file"),
        module.with_file_name("badge.loom").to_str()
    );
}

#[test]
fn runner_isolates_cases_and_preserves_failed_command_locations() {
    let dir = std::env::temp_dir().join(format!("loom-run-tests-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("counter.loom");
    fs::write(
        &path,
        r#"state count = 1
on add(n) { count = count + n }
Text(count).id("title").onTap { count = count + 1 }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "handler" {
    handle("add", args: [2])
    expect(count == 3)
    expect(element("title").text == "3")
}
test "tap" { tap("title") expect(count == 2) }
test "setup" { scenario("large") expect(count == 10) }
test "comparison" { expect(count == 4) }
test "query" { expect(!element("absent").exists) }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"large":{"state":{"count":10}}}}"#,
    )
    .unwrap();
    let env = Environment::default();
    let report = runner::run(&dir, &env, None, None).unwrap();
    assert_eq!(
        report.summary(),
        format!(
            "4 passed, 1 failed\n{}:8 comparison: expectation failed: count == 4: count is 1, expected 4",
            path.with_extension("test.loom").display()
        )
    );
    assert!(report.json().contains(r#""scenario":"large""#));
    assert_eq!(
        runner::run(&path, &env, Some("TAP"), None)
            .unwrap()
            .summary(),
        "1 passed, 0 failed"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn runner_reads_binary_sprite_sheets_alongside_svg_files() {
    let dir = std::env::temp_dir().join(format!("loom-run-assets-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let page = dir.join("main.loom");
    let sheet = dir.join("hero.aseprite");
    fs::write(
        &sheet,
        include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite"),
    )
    .unwrap();
    fs::write(
        dir.join("badge.svg"),
        r#"<svg viewBox="0 0 4 4"><path d="M0 0L4 4" stroke="currentColor"/></svg>"#,
    )
    .unwrap();
    fs::write(
        &page,
        r#"title "Art"
spritesheet hero(aseprite: "hero.aseprite")
VStack { Sprite("hero").id("sheet"); Svg("badge.svg").id("badge") }"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "assets" { expect(element("sheet").exists && element("badge").exists) }"#,
    )
    .unwrap();
    let run = || {
        runner::run(&page, &Environment::default(), None, None)
            .unwrap()
            .summary()
    };
    let valid = run();
    fs::remove_file(sheet).unwrap();
    let missing = run();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(valid, "1 passed, 0 failed");
    assert!(missing.contains("main.loom:2 "), "{missing}");
    assert!(missing.contains("spritesheet aseprite:"), "{missing}");
}

#[test]
fn cli_test_filter_matches_case_and_canonical_equivalence() {
    let dir = std::env::temp_dir().join(format!("loom-test-filter-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("receipts.loom");
    let fixture = dir.join("receipts.test.loom");
    fs::write(&page, r#"Text("Receipts")"#).unwrap();
    let names = [
        "Café receipt",
        "Straße receipt",
        "Oﬃce receipt",
        "Zu\u{308}rich receipt",
    ];
    let source: String = names
        .iter()
        .map(|name| format!("test \"{name}\" {{ expect(true) }}\n"))
        .collect();
    fs::write(&fixture, source).unwrap();

    for (filter, wanted) in [
        ("RECEIPT", &names[..]),
        ("", &names[..]),
        ("CAFÉ", &names[0..1]),
        ("CAFE\u{301}", &names[0..1]),
        ("STRASSE", &names[1..2]),
        ("OFFICE", &names[2..3]),
        ("ZÜRICH", &names[3..4]),
        ("CAFE", &names[..0]),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg("test")
            .arg(&fixture)
            .args(["--filter", filter, "--json"])
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            output.status.success(),
            !wanted.is_empty(),
            "{filter:?}: {stdout}"
        );
        let report = json::parse(&stdout).unwrap();
        let selected: Vec<_> = report
            .field("tests")
            .as_list()
            .unwrap_or_default()
            .iter()
            .map(|test| test.string("name").unwrap())
            .collect();
        assert_eq!(selected, wanted, "{filter:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn actions_match_equivalent_handler_names_and_swipe_options() {
    let dir = std::env::temp_dir().join(format!("loom-action-names-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("row.loom");
    fs::write(
        &path,
        r#"state total = 1
state picked = ""
on Kick(n) { total = total - n }
HStack { Text(total).id("title") }.id("row")
    .reveal(leading: [["id": "café", "title": "Archive"]]) { picked = action }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "handler" { handle("Kick", args: [1]) expect(total == 0) }
test "option" { swipe("title", "café") expect(picked == "café") }
test "case" { handle("kick") }
test "accent" { swipe("row", "cafe") }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let summary = report.summary();
    assert!(summary.starts_with("2 passed, 2 failed\n"), "{summary}");
    assert!(summary.contains("case: unknown handler kick"), "{summary}");
    assert!(
        summary.contains(r#"accent: #row has no swipe action "cafe"; its actions: café"#),
        "{summary}"
    );
}

#[test]
fn expectations_match_equivalent_text_without_coercing_arguments() {
    let dir = std::env::temp_dir().join(format!("loom-expect-text-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("chat.loom");
    fs::write(
        &path,
        r#"import text
state rtl = false
on send(message) {
    rtl = text.rightToLeft(message)
    emit("envoyé", message, ["body": [message]], 42)
}
Text(str(rtl))
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "sent" {
    handle("send", args: ["café"])
    expectCall("text.rightToLeft", args: ["café"])
    expectCall("text.rightToLeft", args: ["cafe"], count: 0)
    expectEvent("envoyé", args: ["café", ["body": ["café"]], 42])
    expectEvent("envoyé", args: ["Café", ["body": ["café"]], 42], count: 0)
    expectEvent("envoyé", args: ["café", ["body": ["café"]], 42.0], count: 0)
    expectEvent("envoyé", args: ["café"], count: 0)
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn cli_expect_call_counts_native_and_mocked_pure_functions() {
    let dir = std::env::temp_dir().join(format!("loom-expect-call-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let fixture = dir.join("receipt.test.loom");
    fs::write(
        dir.join("receipt.loom"),
        r#"import format
import text
import time
state expected = "42"
state shown = ""
state rtl = nil
state timestamp = nil
on show() {
    shown = format.number(42)
    rtl = text.rightToLeft("abc")
    timestamp = time.media()
}
Text(shown)
"#,
    )
    .unwrap();
    fs::write(
        dir.join("receipt.mock.json"),
        r#"{"scenarios":{"mocked":{"state":{"expected":"mock"},"libraries":{"format.number":"mock"}}}}"#,
    )
    .unwrap();
    fs::write(
        &fixture,
        r#"test "presence" {
    handle("show")
    expect(shown == expected && rtl == false && timestamp != nil)
    expectCall("format.number", args: [42], count: 1)
    expectCall("text.rightToLeft", args: ["abc"], count: 1)
    expectCall("time.media", args: [], count: 1)
}
test "absence" {
    handle("show")
    expectCall("format.number", args: [42], count: 0)
}
test "idle" {
    expectCall("format.number", args: [42], count: 0)
}
"#,
    )
    .unwrap();

    for scenario in ["default", "mocked"] {
        for (filter, code, error) in [
            ("presence", 0, None),
            ("absence", 1, Some("expectCall format.number: expected 0, got 1")),
            ("idle", 0, None),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
                .arg("test")
                .arg(&fixture)
                .args(["--scenario", scenario, "--filter", filter, "--json"])
                .env("LOOM_LOCALE", "en_US")
                .output()
                .unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert_eq!(
                output.status.code(),
                Some(code),
                "{scenario}/{filter}: {stdout}"
            );
            let report = json::parse(&stdout).unwrap();
            let [test] = report.field("tests").as_list().unwrap() else {
                panic!("{scenario}/{filter}: {stdout}");
            };
            assert_eq!(test.string("name"), Some(filter));
            assert_eq!(test.string("error"), error);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn set_applies_named_values_in_order() {
    let dir = std::env::temp_dir().join(format!("loom-set-order-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("page.loom"),
        r#"import time
state first = 0
state second = 0
state current = 0 from time.now(first + second, true)
Text("\(current)")
"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.test.loom"),
        r#"test "set values" {
    set(second: 2, first: 1)
    expect(current == 3)
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.mock.json"),
        r#"{"libraries":{"time.now":{"sequence":[0,1,3]}}}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn set_defers_element_changes_until_the_last_value() {
    let dir = std::env::temp_dir().join(format!("loom-set-change-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("page.loom"),
        r#"state first = 0
state second = 0
Text("\(first + second)").onChange(of: [first, second]) { emit("changed") }
"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.test.loom"),
        r#"test "set values" {
    set(second: 2, first: 1)
    expectEvent("changed", count: 1)
    set(first: 3)
    expectEvent("changed", count: 2)
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn computed_translation_keys_use_scenario_strings_before_the_catalog() {
    let dir = std::env::temp_dir().join(format!("loom-test-strings-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("sidebar.loom");
    fs::write(
        &path,
        r#"state item = "New"
Text(l10n("Sidebar." + item)).id("title")"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"custom":{"strings":{"Sidebar.New":"Start"}}}}"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "override" {
    scenario("custom")
    expect(element("title").text == "Start")
    expect(element("title").text == l10n("Sidebar." + item))
    set(item: "More")
    expect(element("title").text == "Show more")
    expect(tr("Sidebar.More") == "Show more")
    expect(l10n("Sidebar.Missing") == "Sidebar.Missing")
    expect(l10nPlural("items", 2) == "2 items")
}
test "original" { expect(element("title").text == "New chat") }"#,
    )
    .unwrap();
    let mut env = Environment::default();
    env.strings.insert("Sidebar.New".into(), "New chat".into());
    env.strings.insert("items_other".into(), "%d items".into());
    env.strings
        .insert("Sidebar.More".into(), "Show more".into());
    let report = runner::run(&dir, &env, None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed");
}

#[test]
fn fixture_only_calls_keep_local_and_imported_functions_without_exposing_handlers() {
    let dir = std::env::temp_dir().join(format!("loom-test-functions-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("math.loom"), "func product(a,b) = a*b").unwrap();
    fs::write(
        dir.join("test.loom"),
        r#"import "./math.loom"
state amount = 2
func tally(a,b) = amount + a + b
func name() = "user"
func clear() { amount = 0 }
on changeAmount(x) { amount = x }
Text(amount)"#,
    )
    .unwrap();
    fs::write(
        dir.join("test.test.loom"),
        r#"test "document" {
        expect(tally(1,2) == 5)
        handle("changeAmount",args:[8])
        expect(call("tally",[1,2]) == 11)
        expect(product(3,4) == 12)
        expect(name() == "user")
    }
    test "action" { expect(clear() == nil) }
    test "arity" { expect(tally(1) == 3) }
    "#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.starts_with("1 passed, 2 failed"), "{report}");
    assert!(report.contains("tally takes 2 arguments, the test passes 1"));
    assert!(report.contains("clear is an action function"));
}

#[test]
fn document_calls_match_equivalent_names_and_keep_the_function_kind() {
    let dir = std::env::temp_dir().join(format!("loom-function-names-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("math.loom"), "func Kilo(n) = n * 1000").unwrap();
    fs::write(
        dir.join("main.loom"),
        "import \"./math.loom\"\nstate n = 1\nfunc café(x) = x + n\nfunc ändern() { n = 2 }\nText(n)",
    )
    .unwrap();
    fs::write(
        dir.join("main.test.loom"),
        "test \"local\" { expect(cafe\u{301}(2) == 3) expect(call(\"cafe\u{301}\", [2]) == 3) }
         test \"imported\" { expect(Kilo(2) == 2000) expect(call(\"Kilo\", [2]) == 2000) }
         test \"distinct\" { expect(call(\"cafe\", [2]) == 3) }
         test \"action\" { expect(call(\"a\u{308}ndern\") == nil) }",
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.starts_with("2 passed, 2 failed"), "{report}");
    assert!(
        report.contains("unknown function cafe in a test"),
        "{report}"
    );
    assert!(
        report.contains("a\u{308}ndern is an action function"),
        "{report}"
    );
}

#[test]
fn built_in_functions_of_an_expression_check_the_number_of_their_arguments() {
    let dir = std::env::temp_dir().join(format!("loom-counts-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        "func size() = imageSize(\"symbol:bolt:15\")\nText(\"page\")",
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "right" {
    expect(imageSize("symbol:bolt:15") == size())
    expect((imageSize("symbol:bolt:15") ?? [16])[0] == 16)
    expect(upper("a") == "A" && join([1, 2]) == "1, 2" && join([1, 2], "-") == "1-2")
    expect(slice([1, 2, 3], 1) == [2, 3] && clamp(5, 0, 3) == 3)
}
test "none" { expect(upper() == nil) }
test "too many" { expect(imageSize("a", "b") == nil) }
test "too few" { expect(clamp(5, 0) == nil) }
test "words" { expect(oklch(0.7, 0.1, 200) == nil) }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.starts_with("1 passed, 4 failed"), "{report}");
    for message in [
        "7:22: upper takes one argument",
        "imageSize takes one image name",
        "9:25: clamp takes three arguments",
        "10:23: oklch takes an sRGB colour [r, g, b]",
    ] {
        assert!(report.contains(message), "{message}: {report}");
    }
}

#[test]
fn geometry_and_visibility_follow_the_clamped_scroll_position() {
    let dir = std::env::temp_dir().join(format!("loom-test-scroll-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("page.loom"),
        r#"meta width = 300
meta height = 200
Scroll {
    VStack(spacing: 0) {
        Rect().width(80).height(120).id("one")
        Rect().width(120).height(200).id("two")
        Rect().width(80).height(120).id("three")
    }
}.id("scroll")"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.test.loom"),
        r#"test "scroll" {
    expect(element("one").frame.x == 20)
    expect(!element("three").visible)
    scroll(150)
    expect(element("three").frame.y == 170)
    expect(!element("one").visible)
    scroll(id: "scroll", to: 2000)
    expect(element("scroll").scrollOffset == 240)
    scroll(-1000)
    expect(element("scroll").scrollOffset == 0)
}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report, "1 passed, 0 failed");
}

#[test]
fn manual_scroll_stops_an_animated_scroll_request() {
    let dir = std::env::temp_dir().join(format!("loom-interrupt-scroll-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import scroll
meta width = 300
meta height = 200
on fly() { scroll.toOffset("rows", 100, true) }
Scroll { Rect().width(80).height(800) }.id("rows")"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "manual scroll interrupts a moving flight" {
    handle("fly")
    advance(30)
    expect(element("rows").scrollOffset > 0)
    expect(element("rows").scrollOffset < 100)
    scroll(id: "rows", to: 40)
    advance(1000)
    expect(element("rows").scrollOffset == 40)
}
test "scrolling to the current position stops the flight" {
    handle("fly")
    expect(element("rows").scrollOffset == 0)
    scroll(id: "rows", to: 0)
    advance(1000)
    expect(element("rows").scrollOffset == 0)
}
test "an uninterrupted flight reaches its target" {
    handle("fly")
    advance(1000)
    expect(element("rows").scrollOffset == 100)
}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed", "{}", report.json());
}

#[test]
fn keyboard_traverses_and_activates_buttons_before_page_handlers() {
    let dir = std::env::temp_dir().join(format!("loom-controls-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("pick.loom");
    fs::write(
        &path,
        r#"state chosen = ""
state last = ""
on key(name, modifiers, repeated) { last = name }
VStack {
    Button("One") { chosen = "one" }.id("one")
    Button("Two") { chosen = "two" }.id("two")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "button" { focus("one") key("space") expect(chosen == "one") }
test "next" { focus("one") key("tab") key("return") expect(chosen == "two") }
test "previous" { focus("two") key("shift+tab") key("space") expect(chosen == "one") }
test "navigation" { key("left") expect(last == "left") key("pageDown") expect(last == "pageDown") }
test "escape" { focus("one") key("escape") key("space") expect(chosen == "") }
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.summary(), "5 passed, 0 failed");
}

#[test]
fn focus_callbacks_are_limited_to_supported_fields() {
    let dir = std::env::temp_dir().join(format!("loom-focus-tests-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("focus.loom");
    fs::write(
        &path,
        r#"state name = ""
state focus_events = 0
state activated = 0
VStack {
    Button("Activate") { activated = activated + 1 }.id("button").onFocus { focus_events = focus_events + 100 }
    TextField("Name", text: $name).id("field").onFocus { if focused { focus_events = focus_events + 1 } else { focus_events = focus_events + 10 } }
}

"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "direct button focus is not a field callback" { focus("button") expect(focus_events == 0) }
test "tab to a button skips the callback without losing activation" { key("tab") expect(focus_events == 0) key("return") expect(activated == 1) }
test "tab focus reaches field" { focus("button") key("tab") expect(focus_events == 1) }
test "field focus loss retains its callback payload" { focus("field") focus("button") expect(focus_events == 11) }
test "button remains activatable" { focus("button") key("space") expect(activated == 1) }
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report, "5 passed, 0 failed");
}

#[test]
fn theme_components_source_has_the_standard_light_colour() {
    let dir = std::env::temp_dir().join(format!("loom-theme-components-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("theme.loom");
    fs::write(
        &path,
        r#"import theme
state accent = [] from theme.components(.accent)
Text(accent.count).id("accent")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "theme source" { expect(element("accent").text == "4") }"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report, "1 passed, 0 failed");
}

#[test]
fn unmocked_media_clock_is_monotonic_and_a_scenario_can_replace_it() {
    let dir = std::env::temp_dir().join(format!("loom-media-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("clock.loom");
    fs::write(
        &path,
        r#"import time
state instant = -1.0
state prior = -1.0
on read() { prior = instant instant = time.media() }
Text(instant)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "clock" { handle("read") handle("read") expect(prior >= 0 && instant >= prior) }
test "mock" { scenario("fixed") advance(1000) handle("read") expect(instant == 7) }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"fixed":{"libraries":{"time.media":7}}}}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed", "{}", report.json());
}

#[test]
fn motion_curves_have_values_and_a_scenario_can_replace_them() {
    let dir = std::env::temp_dir().join(format!("loom-motion-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let window = dir.join("window.loom");
    fs::write(
        &window,
        include_str!("../../../Tests/Fixtures/window-transition.loom"),
    )
    .unwrap();
    fs::write(
        window.with_extension("test.loom"),
        r#"test "opening" {
    expect("\(samples(source, frame).count) \(fixed(samples(source, frame).duration, 6))" == "72 0.583333")
    expect(fixed(samples(source, frame).rows[10].cx, 6) == "121.409627")
    expect(fixed(samples(source, frame).rows[10].w, 6) == "273.639149")
    expect(fixed(samples(source, frame).rows[10].h, 6) == "338.066621")
    expect(fixed(samples(source, frame).rows[10].o, 6) == "0.514587")
    expect(fixed(reveal(samples(source, frame).rows, 0.5).scale[40], 6) == "1.027242")
}
test "closing" {
    set(opening: false)
    expect("\(samples(frame, source).count) \(fixed(samples(frame, source).duration, 6))" == "55 0.441667")
    expect(fixed(samples(frame, source).rows[10].w, 6) == "191.112108")
    expect(fixed(reveal(samples(frame, source).rows, 0.5).scale[60], 6) == "1.024586")
}
"#,
    )
    .unwrap();
    let ease = dir.join("ease.loom");
    fs::write(
        &ease,
        "import motion\nText(fixed(motion.ease(0.25, \"easeInOut\"), 6)).id(\"ease\")",
    )
    .unwrap();
    fs::write(
        ease.with_extension("test.loom"),
        r#"test "own" { expect(element("ease").text == "0.129162") }
test "mock" { scenario("half") expect(element("ease").text == "0.500000") }
"#,
    )
    .unwrap();
    fs::write(
        ease.with_extension("mock.json"),
        r#"{"scenarios":{"half":{"libraries":{"motion.ease":0.5}}}}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed", "{}", report.json());
}

#[test]
fn a_page_gets_the_colors_of_its_theme_unless_a_scenario_gives_others() {
    let dir = std::env::temp_dir().join(format!("loom-theme-colors-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("inks.loom");
    fs::write(
        &path,
        r##"import theme
state chosen = "#219949"
state one = nil from theme.components(chosen)
state many = nil from theme.components([.text, .background, "#0088ff|#30a1f5", "accent@0.5", "clear", "no such color", 5])
state none = 1 from theme.components([])
state crowd = 1 from theme.components(map(range(0, 65), i => "#000000"))
Text("page")
"##,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r##"test "light" {
    expect(state("one") == [33 / 255, 153 / 255, 73 / 255, 1.0])
    expect(state("many")[0] == [0.0, 0.0, 0.0, 1.0])
    expect(state("many")[1] == [1.0, 1.0, 1.0, 1.0])
    expect(state("many")[2] == [0.0, 136 / 255, 1.0, 1.0])
    expect(state("many")[3] == [36 / 255, 129 / 255, 204 / 255, 0.5])
    expect(state("many")[4] == [0.0, 0.0, 0.0, 0.0])
    expect(state("many")[5] == nil)
    expect(state("many")[6] == nil)
    expect(count(state("many")) == 7)
    expect(state("none") == [])
    expect(state("crowd") == nil)
    set(chosen: "#ffffff")
    expect(state("one") == [1.0, 1.0, 1.0, 1.0])
}
test "dark" {
    scenario("dark")
    expect(state("many")[0] == [1.0, 1.0, 1.0, 1.0])
    expect(state("many")[2] == [48 / 255, 161 / 255, 245 / 255, 1.0])
}
test "scripted" {
    scenario("scripted")
    expect(state("one") == [0, 1, 0, 1])
}
test "silent" {
    scenario("silent")
    expect(state("one") == nil)
}
"##,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"dark":{"theme":"dark"},"scripted":{"libraries":{"theme.components":{"value":[0,1,0,1]}}},"silent":{"libraries":{"theme.components":{"byArgument":{}}}}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typing_extends_the_shown_text_and_opacity_hides_descendants() {
    let dir = std::env::temp_dir().join(format!("loom-field-opacity-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"state title = "Ada"
state alpha = 0
VStack {
    TextField("Name", text: $title).id("name")
    VStack { Text(title).id("preview") }.opacity(alpha)
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "append and reveal" {
    type("name", "Again")
    expect(title == "AdaAgain")
    expect(!element("preview").visible)
    set(alpha: 1)
    expect(element("preview").visible)
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn element_text_follows_spans_and_duplicate_ids_across_state_changes() {
    let dir = std::env::temp_dir().join(format!("loom-lookup-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("lookup.loom");
    fs::write(
        &path,
        r#"state first = true
VStack {
    Text("empty").frame(width: 0, height: 0).id("same")
    Text("numeric").id(42)
    if first { Text(spans: [["text":"First"]]).id("same") }
    HStack { Text(spans: [["text":"Sec"], ["text":"ond"]]) }.id("same")
    Text("Outside")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "lookup" {
    expect(element("").exists)
    expect(element("42").text == "numeric")
    expect(element("same").text == "First")
    set(first: false)
    expect(element("same").text == "Second")
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn advance_delivers_timer_driven_mock_replies_before_later_timers() {
    let dir = std::env::temp_dir().join(format!("loom-timer-mock-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("timeline.loom");
    fs::write(
        &page,
        r#"import haptic
state trace = ""
state pending = nil
on start() {
    pending = after(0.03) { trace += "X" }
    after(0.01) { trace += "A"; haptic.tap("levelChange") }
}
on ack() {
    trace += "B"
    pending.cancel()
    after(0.005) { trace += "C"; haptic.tap("selection") }
}
on finish() { trace += "D" }
Text(trace)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"libraries":{"haptic.tap":{"byArgument":{
            "levelChange":{"reply":{"handler":"ack","delayMs":10}},
            "selection":{"reply":{"handler":"finish","delayMs":4}}
        }}}}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "one advance" {
    handle("start")
    advance(35)
    expect(trace == "ABCD")
}
test "split advances" {
    handle("start")
    advance(10)
    expect(trace == "A")
    advance(9)
    expect(trace == "A")
    advance(1)
    expect(trace == "AB")
    advance(5)
    expect(trace == "ABC")
    advance(4)
    expect(trace == "ABCD")
    advance(6)
    expect(trace == "ABCD")
}
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed");
}

#[test]
fn advance_delivers_tied_timers_and_mock_replies_in_scheduling_order() {
    let dir = std::env::temp_dir().join(format!("loom-clock-order-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("ordering.loom");
    fs::write(
        &page,
        r#"import haptic
import time
state trace = ""
state handle = nil
on mockFirst() {
    haptic.tap("same")
    after(0.01) { trace += "T" }
}
on timerFirst() {
    after(0.01) { trace += "T" }
    haptic.tap("pair")
}
on interleaved() {
    after(0.01) { trace += "A" }
    haptic.tap("same")
    after(0.01) { trace += "B" }
}
on repeating() {
    every(0.01) { trace += "T" }
    haptic.tap("repeat")
}
on cancel() {
    haptic.tap("cancel")
    handle = after(0.01) { trace += "T" }
}
on immediate() {
    after(0.01) { trace += "A"; haptic.tap("zero") }
    after(0.01) { trace += "B" }
}
on timerThenTimeout() {
    after(0.01) { trace += "T" }
    try {
        await(timeout: 0.01) time.sleep(50)
    } catch err {
        trace += "X"
    }
}
on waitThenTimer() {
    handle = after(0.01) { trace += "T" }
}
on waitFirst(timeout, delay) {
    try {
        await(timeout: timeout) time.sleep(delay)
        trace += "R"
    } catch err {
        trace += "X"
    }
}
on ack() { trace += "M" }
on first() { trace += "1" }
on second() { trace += "2" }
on stop() { handle.cancel(); trace += "M" }
Text(trace)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"libraries":{"haptic.tap":{"byArgument":{
            "same":{"reply":{"handler":"ack","delayMs":10}},
            "pair":{"replies":[{"handler":"first","delayMs":10},{"handler":"second","delayMs":10}]},
            "repeat":{"reply":{"handler":"ack","delayMs":20}},
            "cancel":{"reply":{"handler":"stop","delayMs":10}},
            "zero":{"reply":{"handler":"ack","delayMs":0}}
        }}}}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "mock registered first" { handle("mockFirst") advance(10) expect(trace == "MT") }
test "timer before two mock replies" { handle("timerFirst") advance(10) expect(trace == "T12") }
test "mock between timers" { handle("interleaved") advance(10) expect(trace == "AMB") }
test "repeat requeues after mock" { handle("repeating") advance(20) expect(trace == "TMT") }
test "mock cancels same-deadline timer" { handle("cancel") advance(10) expect(trace == "M") }
test "zero delay follows already queued timer" { handle("immediate") advance(10) expect(trace == "ABM") }
test "timer before await timeout" {
    handle("timerThenTimeout")
    advance(10)
    expect(trace == "TX")
}
test "timeout before equal timer and reply" {
    handle("waitFirst", args: [0.01, 10])
    handle("waitThenTimer")
    advance(10)
    expect(trace == "XT")
}
test "sleep reply before equal timer" {
    handle("waitFirst", args: [0.05, 10])
    handle("waitThenTimer")
    advance(10)
    expect(trace == "RT")
}
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "9 passed, 0 failed", "{}", report.json());
}

#[test]
fn advance_counts_all_timer_firings_at_a_shared_deadline() {
    let dir = std::env::temp_dir().join(format!("loom-timer-budget-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("paired.loom");
    fs::write(
        &path,
        r#"state ticks = 0
on start() {
    every(0.125) { ticks += 1 }
    every(0.125) { ticks += 1 }
}
Text(ticks)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "exact" { handle("start") advance(625000) expect(ticks == 10000) }
test "over" { handle("start") advance(625125) expect(ticks == 10002) }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.summary().starts_with("1 passed, 1 failed\n"), "{}", report.summary());
    assert!(
        report.summary().contains("over: mock delivery limit exceeded: more than 10000 replies and timer firings in one advance"),
        "{}",
        report.summary()
    );
}

#[test]
fn a_repeated_timer_fires_on_the_millisecond_it_is_due() {
    let dir = std::env::temp_dir().join(format!("loom-repeated-timer-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ticks.loom");
    let page = "state ticks = 0\non start() { every(0.01) { ticks += 1 } }\nText(ticks)\n";
    fs::write(&path, page).unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "at once" { handle("start") advance(60) expect(ticks == 6) }
test "in steps" { handle("start") advance(50) expect(ticks == 5) advance(9.5) expect(ticks == 5) advance(0.5) expect(ticks == 6) }
test "long" { handle("start") advance(40000) expect(ticks == 4000) }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_exact_millisecond_timer_reaches_the_delivery_limit_on_time() {
    let dir = std::env::temp_dir().join(format!("loom-timer-millisecond-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("ticks.loom");
    fs::write(
        &page,
        r#"state ticks = 0
on start() { every(0.01) { ticks += 1 } }
on fractional() { after(0.0105) { ticks += 1 } }
Text(ticks)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "at the limit" { handle("start") advance(100000) expect(ticks == 10000) }
test "beyond the limit" { handle("start") advance(100010) expect(ticks == 10001) }
test "fractional delay" {
    handle("fractional")
    advance(10.49)
    expect(ticks == 0)
    advance(0.01)
    expect(ticks == 1)
}
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let summary = report.summary();
    assert!(summary.starts_with("2 passed, 1 failed\n"), "{summary}");
    assert!(
        summary.contains("beyond the limit: mock delivery limit exceeded"),
        "{summary}"
    );
}

#[test]
fn a_function_that_cannot_run_in_an_expression_says_why() {
    let dir = std::env::temp_dir().join(format!("loom-function-error-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cells.loom");
    fs::write(
        &path,
        "func cells(n) = map(range(0, n), y => map(range(0, n), x => x * y))\nText(\"page\")\n",
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"cells\" { expect(cells(3000) == nil) }\n",
    )
    .unwrap();
    let summary = runner::run(&path, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(summary.starts_with("0 passed, 1 failed"), "{summary}");
    assert!(
        summary.ends_with("cells could not run in this test: Limit(\"instruction limit\")"),
        "{summary}"
    );
}

#[test]
fn unicode_text_digits_and_number_run_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-unicode-digits-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("digits.loom");
    fs::write(
        &path,
        r#"import text
state a = ""
state b = ""
state c = 0
on compute(x, y) {
    a = text.digits(x)
    b = text.digits(y)
    c = text.number(x)
}
Text(a)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "unicode digits" {
    handle("compute", args: ["۵۰", "Цена: 1,234 ₽"])
    expect(a == "50")
    expect(b == "1234")
    expect(c == 50)
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn text_right_to_left_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-rtl-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rtl.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(label).id("label").disabled(text.rightToLeft(label))
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"direction\" {\n\
            set(label: \"שלום עולם\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"12 עוד\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"Show more\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{200F}more\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"\u{200E}\u{05D0}\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{2067}\u{05D0}\u{2069} more\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{10D00}\u{10D01}\")\n\
            expect(element(\"label\").disabled)\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_glyph_count_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-glyph-count-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("glyph.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(label).id("label").disabled(text.glyphCount(label) == 1)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"skin tones\" {\n\
            set(label: \"\u{1F44D}\u{1F3FB}\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"\u{270C}\u{1F3FB}\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"\u{2764}\u{1F3FB}\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{1F9D1}\u{1F3FB}\u{200D}\u{1F91D}\u{1F3FB}\u{200D}\u{1F9D1}\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"a\u{1F3FB}\")\n\
            expect(!element(\"label\").disabled)\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_without_emoji_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-without-emoji-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("emoji.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(text.withoutEmoji(label)).id("label")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"without emoji\" {\n\
            set(label: \"Hello 123 #tag *star*\")\n\
            expect(element(\"label\").text == \"Hello 123 #tag *star*\")\n\
            set(label: \"Hi 😀🚀 world\")\n\
            expect(element(\"label\").text == \"Hi  world\")\n\
            set(label: \"A❤️B👨‍👩‍👧‍👦C🇺🇸D\")\n\
            expect(element(\"label\").text == \"ABCD\")\n\
            set(label: \"1️⃣2#️⃣3©️4©5\")\n\
            expect(element(\"label\").text == \"234©5\")\n\
            set(label: \"Привет 🌍\")\n\
            expect(element(\"label\").text == \"Привет \")\n\
            set(label: \"A\u{261D}\u{1F3FD}B\u{270C}\u{1F3FB}C\u{270D}\u{1F3FF}D\")\n\
            expect(element(\"label\").text == \"ABCD\")\n\
            set(label: \"1\u{1F3FD}\")\n\
            expect(element(\"label\").text == \"1\u{1F3FD}\")\n\
            set(label: \"A\u{303D}\u{FE0F}B\u{1FAEB}C\u{1FAF9}\u{1F3FD}D\")\n\
            expect(element(\"label\").text == \"ABCD\")\n\
            set(label: \"A\u{303D}B\")\n\
            expect(element(\"label\").text == \"A\u{303D}B\")\n\
            set(label: \"A\u{1F9D4}\u{200D}\u{2642}B\u{1F469}\u{1F3FD}\u{200D}\u{2695}C\")\n\
            expect(element(\"label\").text == \"ABC\")\n\
            set(label: \"A\u{2642}B\u{2764}C\")\n\
            expect(element(\"label\").text == \"A\u{2642}B\u{2764}C\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_find_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-find-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("find.loom");
    fs::write(
        &path,
        r#"import text
state source = ""
state needle = ""
Text(text.find(source, needle) ?? -1).id("offset")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"find\" {\n\
            set(source: \"a\\n\\n\\nb\", needle: \"\\n\\n\\n\")\n\
            expect(element(\"offset\").text == \"1\")\n\
            set(source: \"Привет мир\", needle: \"мир\")\n\
            expect(element(\"offset\").text == \"7\")\n\
            set(source: \"😀x\", needle: \"x\")\n\
            expect(element(\"offset\").text == \"2\")\n\
            set(source: \"a\r\nb\", needle: \"\\n\")\n\
            expect(element(\"offset\").text == \"-1\")\n\
            set(source: \"a\r\nb\", needle: \"\r\n\")\n\
            expect(element(\"offset\").text == \"1\")\n\
            set(source: \"caf\u{00E9}\", needle: \"e\u{0301}\")\n\
            expect(element(\"offset\").text == \"3\")\n\
            set(source: \"abc\", needle: \"\")\n\
            expect(element(\"offset\").text == \"-1\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_trim_characters_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-trim-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trim.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(text.trimCharacters(label) ?? "").id("label")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"trim\" {\n\
            set(label: \"x \u{301}\")\n\
            expect(element(\"label\").text == \"x\")\n\
            set(label: \"\u{2028}a\u{2028}\")\n\
            expect(element(\"label\").text == \"a\")\n\
            set(label: \"a\u{2028}b\")\n\
            expect(element(\"label\").text == \"a\\nb\")\n\
            set(label: \"x \u{301}\u{302}\")\n\
            expect(element(\"label\").text == \"x\")\n\
            set(label: \"  \u{301}  \")\n\
            expect(element(\"label\").text == \"\u{301}\")\n\
            set(label: \"\u{3000}日本\u{3000}\")\n\
            expect(element(\"label\").text == \"日本\")\n\
            set(label: \"a\u{200B}\")\n\
            expect(element(\"label\").text == \"a\")\n\
            set(label: \"\u{FEFF}a\")\n\
            expect(element(\"label\").text == \"\u{FEFF}a\")\n\
            set(label: \"🇺🇸 \u{301}\")\n\
            expect(element(\"label\").text == \"🇺🇸\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_replacing_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-replacing-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("replacing.loom");
    fs::write(
        &path,
        r#"import text
state source = ""
state needle = ""
state replacement = ""
Text(text.replacing(source, needle, replacement) ?? "").id("result")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"replacing\" {\n\
            set(source: \"caf\u{00E9}\", needle: \"e\u{0301}\", replacement: \"e\")\n\
            expect(element(\"result\").text == \"cafe\")\n\
            set(source: \"Привет мир\", needle: \"мир\", replacement: \"всем\")\n\
            expect(element(\"result\").text == \"Привет всем\")\n\
            set(source: \"a\r\nb\", needle: \"\\n\", replacement: \" \")\n\
            expect(element(\"result\").text == \"a\r\nb\")\n\
            set(source: \"a\r\nb\", needle: \"\r\n\", replacement: \" \")\n\
            expect(element(\"result\").text == \"a b\")\n\
            set(source: \"👨‍👩‍👧 👨\", needle: \"👨\", replacement: \"M\")\n\
            expect(element(\"result\").text == \"👨‍👩‍👧 M\")\n\
            set(source: \"🇺🇸🇺🇸\", needle: \"🇸🇺\", replacement: \"X\")\n\
            expect(element(\"result\").text == \"🇺🇸🇺🇸\")\n\
            set(source: \"ééé\", needle: \"e\u{0301}e\u{0301}\", replacement: \"x\")\n\
            expect(element(\"result\").text == \"xé\")\n\
            set(source: \"aaa\", needle: \"aa\", replacement: \"ba\")\n\
            expect(element(\"result\").text == \"baa\")\n\
            set(source: \"abc\", needle: \"\", replacement: \"x\")\n\
            expect(element(\"result\").text == \"abc\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn lines_and_clusters_of_a_text_agree_with_its_size() {
    let dir = std::env::temp_dir().join(format!("loom-rows-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import text
state words = "one two three four"
func lines(source, width) = text.lines(source, 13, width)
func agrees(source, width) {
    let size = text.measure(source, 13, width)
    let rows = lines(source, width)
    let parts = text.clusters(source, 13, width)
    let joined = map(range(count(rows)), i => sum(map(filter(parts, c => c.line == i), c => c.width)))
    return count(rows) == size[2] && max(map(rows, l => l.width)) == size[0] && str(joined) == str(map(rows, l => l.width))
}
func row(source, width, i) {
    let l = lines(source, width)[i]
    return "\(l.index) \(l.length) \(l.width) \(l.baseline) \(str(l.ink)) [\(l.text)]"
}
func cluster(source, font, width, limit, i) {
    let c = text.clusters(source, font, width, limit)[i]
    return "\(c.index) \(c.length) \(c.line) \(c.x) \(c.width) \(c.top) \(c.baseline) \(c.size) \(c.glyphIndex) \(c.truncation) [\(c.text)]"
}
func written(source, width, limit) = join(map(text.clusters(source, 13, width, limit), c => c.text), "|")
func emoji(source) = map(text.clusters(source), c => c.font == "ColorEmoji")
Text(words)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "agree" {
    expect(agrees(words, nil) && agrees(words, 60) && agrees(words, 7))
    expect(agrees("a\n\nb  \n", 14) && agrees("é👩‍👧 мир", 21))
    expect(agrees([["text": "one "], ["text": "two", "size": 20]], 30))
}
test "lines" {
    expect(count(lines(words, 60)) == 3)
    expect(row(words, 60, 0) == "0 8 56 16 [0, -16, 49, 16] [one two ]")
    expect(row(words, 60, 2) == "16 2 14 16 [0, -16, 14, 16] [ur]")
    expect(row(" 👍a\nb", nil, 0) == "0 5 21 16 [7, -16, 14, 16] [ 👍a\n]")
    expect(row(" 👍a\nb", nil, 1) == "5 1 7 16 [0, -16, 7, 16] [b]")
    expect(lines(" \n", nil)[0].ink == nil)
    expect(str(lines("", nil)) == "[]" && str(lines(nil, nil)) == "[]" && str(lines([], nil)) == "[]")
    expect(count(lines(padStart("", 16384, "a"), nil)) == 1)
    expect(lines(padStart("", 16385, "a"), nil) == nil)
}
test "clusters" {
    expect(written("a👩‍👧 b\nc", nil, nil) == "a|👩‍👧| |b|\n|c")
    expect(cluster("a👍b\nc", 15, nil, nil, 2) == "3 1 0 14 7 0 16 15 2 false [b]")
    expect(cluster("a👍b\nc", 15, nil, nil, 4) == "5 1 1 0 7 16 32 15 0 false [c]")
    expect(cluster([["text": "ab"], ["text": "c", "size": 20]], ["size": 11], nil, nil, 1) == "1 1 0 7 7 0 16 11 1 false [b]")
    expect(cluster([["text": "ab"], ["text": "c", "size": 20]], ["size": 11], nil, nil, 2) == "2 1 0 14 7 0 16 20 2 false [c]")
    expect(written(words, 60, 2) == "o|n|e| |t|w|o| |t|h|r|e|e| |f|…")
    expect(cluster(words, 13, 60, 2, 15) == "-1 0 1 49 7 16 32 13 7 true […]")
    expect(written(words, 60, 3) == written(words, 60, nil))
    expect(written("ab\ncd", nil, 1) == "a|b|…")
    expect(str(emoji("a👍")) == "[false, true]")
    expect(written("", nil, nil) == "")
}
test "script" { scenario("own") expect(str(lines("a", nil)) == "[7]") }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"own":{"libraries":{"text.lines":[7]}}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed", "{}", report.json());
}

#[test]
fn a_text_is_measured_with_the_letters_it_is_laid_out_with() {
    let dir = std::env::temp_dir().join(format!("loom-measured-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import text
meta width = 400
state words = "one two three four"
func full(source, font) = text.measure(source, font)
func measured(source, width, limit) = text.measure(source, 13, width, limit)
func shown(source, width, limit) = str(measured(source, width, limit))
func sized(source, width, limit) = str(text.size(source, 13, width, limit))
func drawn(source) = str(text.drawingSize(source, 13))
VStack(alignment: .leading) {
    Text(words).id("free")
    Text(words).frame(width: 60).id("narrow")
    Text(words).lineLimit(2).frame(width: 60).id("cut")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "laid out" {
    expect(shown(words, nil, nil) == "[126, 16, 1]")
    expect(element("free").frame.width == measured(words, nil, nil)[0])
    expect(element("free").frame.height == measured(words, nil, nil)[1])
    expect(shown(words, 60, nil) == "[56, 48, 3]")
    expect(element("narrow").frame.height == measured(words, 60, nil)[1])
    expect(shown(words, 60, 2) == "[56, 32, 2]")
    expect(element("cut").frame.height == measured(words, 60, 2)[1])
}
test "edges" {
    expect(shown("abcd", 0, 0) == "[28, 16, 1]")
    expect(shown("abcd", -5, -1) == "[28, 16, 1]")
    expect(shown("abcd", "wide", "all") == "[28, 16, 1]")
    expect(shown("a\nb", nil, 0) == "[7, 32, 2]")
    expect(shown("", 60, 1) == "[0, 0, 0]")
    expect(shown(nil, 60, 1) == "[0, 0, 0]")
    expect(shown([], 60, 1) == "[0, 0, 0]")
    expect(shown([["text": ""]], 60, 1) == "[0, 0, 0]")
    expect(shown([["text": "ab"], ["text": "cd", "size": 20]], nil, nil) == "[28, 16, 1]")
    expect(shown(12, nil, nil) == "[14, 16, 1]")
    expect(shown("abcd", 4.5, nil) == "[5, 64, 4]")
    expect(sized("abcd", 4.5, nil) == "[4.5, 64, 4]")
    expect(drawn("ab ") == "[21, 16]")
    expect(drawn("") == "[0, 0]")
    expect(full("a **bold** b", ["size": 13, "markdown": "bold"])[0] == 56)
}
test "script" { scenario("wide") expect(shown("a", nil, nil) == "[90, 20, 1]") }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"wide":{"libraries":{"text.measure":[90,20,1]}}}}"#,
    )
    .unwrap();
    let missing = dir.join("missing.loom");
    fs::write(
        &missing,
        r#"import format
import text
Text(str(text.measure("a")[0]))
Text(format.languageName("de", "fr") ?? "")
"#,
    )
    .unwrap();
    fs::write(
        missing.with_extension("test.loom"),
        r#"test "stops" { expect(true) }"#,
    )
    .unwrap();
    let env = Environment::default();
    let report = runner::run(&path, &env, None, None).unwrap();
    let stopped = runner::run(&missing, &env, None, None).unwrap().summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed", "{}", report.json());
    assert!(stopped.starts_with("0 passed, 1 failed"), "{stopped}");
    assert!(
        stopped.contains(r#"Unsupported("Foundation formatter")"#),
        "{stopped}"
    );
}

#[test]
fn an_action_runs_once_when_its_list_exchanges_rows() {
    let dir = std::env::temp_dir().join(format!("loom-once-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("list.loom");
    fs::write(
        &path,
        r#"import scroll
meta width = 200
meta height = 200
state answers = 0
state moves = 0
state at = 0
state tall = 20
state box = nil
on go(y) {
    emit("went", y)
    scroll.reveal("rows")
    scroll.toOffset("rows", y, false)
}
on answered() { answers += 1 }
on grow() {
    tall = 40
    emit("grew")
    scroll.reveal("rows")
}
ScrollView(offset: $at) {
    List(spacing: 0) {
        for i in range(200) key i { Rect().width(80).height(20).id("row-" + i) }
    }
}.frame(width: 200, height: 200).id("rows").onChange { moves += 1; emit("moved", str(newValue)) }
Rect().width(80).height(tall).geometry($box).onChange { if box.height == 40 { emit("resized") } }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "once" {
    handle("go", args: [1000])
    expect(element("row-50").visible)
    expect(!element("row-0").exists)
    expectEvent("went", count: 1)
    expectCall("scroll.toOffset", count: 1)
    expectCall("scroll.reveal", count: 1)
    expect(answers == 1)
    expectEvent("moved", args: ["1000"], count: 1)
    expect(moves == 1)
}
test "during layout" {
    handle("grow")
    expectEvent("grew", count: 1)
    expectCall("scroll.reveal", count: 1)
    expect(answers == 1)
    expectEvent("resized", count: 1)
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"libraries":{"scroll.reveal":{"sequence":[{"reply":{"handler":"answered"}}]}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed", "{}", report.json());
}

#[test]
fn the_handler_after_a_flight_or_an_effect_runs_after_the_one_that_started_it() {
    let dir = std::env::temp_dir().join(format!("loom-landed-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("flight.loom");
    fs::write(
        &path,
        r#"import effects
state n = 0
state log = []
func say(what) { log = log + [what] }
on fly() { effects.fly("x", [0, 0, 9, 9], "target", ["then": "landed"]) n += 1 say("fly") }
on far() { effects.fly(7, nil, "nowhere", ["then": "landed"]) say("far") }
on both() {
    effects.play("x", "target", ["then": "landed"])
    effects.play("y", "target", ["then": "waits"])
    say("both")
}
on silent() {
    effects.fly("x", nil, "target")
    effects.fly("x", nil, "target", ["then": ""])
    effects.fly("x", nil, "target", ["then": "missing"])
    effects.fly("x", nil, 5, ["then": "landed"])
    effects.play(7, "target", ["then": "landed"])
    effects.play("x", 5, ["then": "landed"])
    say("silent")
}
on chain() { effects.play("x", "target", ["then": "fly"]) say("chain") }
on late() { after(1) { effects.play("x", "target", ["then": "landed"]) say("late") } }
on mixed() {
    effects.fly("x", nil, "target", ["then": "landed"])
    effects.play("x", "target", ["then": "fly"])
    say("mixed")
}
on landed(value) { say("landed " + n + (value == nil ? "" : "!")) }
on waits() { say("waits") }
Text("page").id("target").onTap { effects.fly("x", nil, "target", ["then": "landed"]) n = 5 }
    .onAppear { effects.play("x", "target", ["then": "waits"]) }
    .onChange(of: n) { if n == 50 { effects.play("x", "target", ["then": "fly"]) } }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "opening" {
    expect(log == [])
    expect(log == ["waits"])
}
test "after the handler" {
    handle("fly")
    expect(log == ["fly", "waits", "landed 1"])
    expectCall("effects.fly", count: 1)
    advance(5000)
    expect(count(log) == 3)
}
test "a place that is not there" { handle("far") expect(log == ["far", "waits", "landed 0"]) }
test "in order" { handle("both") expect(log == ["both", "waits", "landed 0", "waits"]) }
test "no handler" { handle("silent") expect(log == ["silent", "waits"]) }
test "one step for each command" {
    handle("chain")
    expect(log == ["chain", "waits", "fly"])
    expect(log == ["chain", "waits", "fly", "landed 1"])
}
test "after a timer" {
    handle("late")
    advance(1000)
    expect(log == ["waits", "late", "landed 0"])
}
test "a tap" { tap("target") expect(log == ["waits", "landed 5"]) }
test "a new state" {
    set(n: 50)
    expect(log == ["waits", "fly"])
    expect(log == ["waits", "fly", "landed 51"])
}
test "an answer of the scenario" {
    scenario("scripted")
    handle("mixed")
    expect(log == ["mixed", "waits", "fly", "waits"])
}
test "a table without this name" {
    scenario("table")
    handle("both")
    expect(log == ["both"])
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"scripted":{"libraries":{"effects.fly":{"sequence":[{"reply":{"handler":"waits"}},{"value":null}]}}},"table":{"libraries":{"effects.play":{"byArgument":{"z":{"value":null}}}}}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "11 passed, 0 failed", "{}", report.json());
}

#[test]
fn load_more_fires_during_layout_and_scroll_respecting_guards() {
    let dir = std::env::temp_dir().join(format!("loom-load-more-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let short = dir.join("short.loom");
    fs::write(
        &short,
        r#"import scroll
meta width = 300
meta height = 200
state items = [1, 2]
state more = true
state loading = false
state note = ""
state loads = 0
state lastId = ""
on loadMore(id) {
    loads += 1
    lastId = id
    emit("asked", id)
    scroll.reveal(id)
}
ScrollView {
    List(spacing: 0) {
        for i in items key i { Rect().width(80).height(40).id("row-" + i) }
    }
}.frame(width: 300, height: 200).loadMore(hasMore: more, loading: loading, token: count(items))
"#,
    )
    .unwrap();
    fs::write(
        short.with_extension("mock.json"),
        r#"{
            "libraries": {
                "scroll.reveal": {"value": null}
            },
            "scenarios": {
                "loading": {"state": {"loading": true}},
                "done": {"state": {"more": false}}
            }
        }"#,
    )
    .unwrap();
    fs::write(
        short.with_extension("test.loom"),
        r#"test "short list fires on open, skips unchanged token or loading, and re-arms on new token" {
    expect(loads == 1)
    expect(lastId == "list")
    expectEvent("asked", args: ["list"], count: 1)
    expectCall("scroll.reveal", args: ["list"], count: 1)
    set(note: "unrelated")
    expect(loads == 1)
    expectCall("scroll.reveal", count: 1)
    set(loading: true, items: [1, 2, 3])
    expect(loads == 1)
    expectCall("scroll.reveal", count: 1)
    set(loading: false)
    expect(loads == 2)
    expectCall("scroll.reveal", count: 2)
    set(items: [1, 2, 3, 4])
    expect(loads == 3)
    expectCall("scroll.reveal", count: 3)
    set(more: false, items: [1, 2, 3, 4, 5])
    expect(loads == 3)
    expectCall("scroll.reveal", count: 3)
}
test "does not fire when loading is true on open" {
    scenario("loading")
    expect(loads == 0)
    expectEvent("asked", count: 0)
    expectCall("scroll.reveal", count: 0)
    set(note: "still loading")
    expect(loads == 0)
}
test "does not fire when hasMore is false on open" {
    scenario("done")
    expect(loads == 0)
    expectEvent("asked", count: 0)
    expectCall("scroll.reveal", count: 0)
    set(items: [1, 2, 3])
    expect(loads == 0)
}
"#,
    )
    .unwrap();

    let long = dir.join("long.loom");
    fs::write(
        &long,
        r#"meta width = 300
meta height = 200
state items = range(10)
state loads = 0
state lastId = ""
on loadMore(id) {
    loads += 1
    lastId = id
    emit("asked", id)
}
ScrollView {
    VStack(spacing: 0) {
        for i in items key i { Rect().width(80).height(100).id("row-" + i) }
    }
}.frame(width: 300, height: 200).id("scroller").loadMore(id: "feed", threshold: 100, hasMore: true, loading: false, token: count(items))
"#,
    )
    .unwrap();
    fs::write(
        long.with_extension("test.loom"),
        r#"test "long list waits until scroll enters threshold and emits custom id" {
    expect(loads == 0)
    expectEvent("asked", count: 0)
    scroll(id: "scroller", to: 650)
    expect(loads == 0)
    expectEvent("asked", count: 0)
    scroll(id: "scroller", to: 710)
    expect(loads == 1)
    expect(lastId == "feed")
    expectEvent("asked", args: ["feed"], count: 1)
    scroll(id: "scroller", to: 750)
    expect(loads == 1)
}
"#,
    )
    .unwrap();

    let env = Environment::default();
    let short_report = runner::run(&short, &env, None, None).unwrap();
    let long_report = runner::run(&long, &env, None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(
        short_report.summary(),
        "3 passed, 0 failed",
        "{}",
        short_report.json()
    );
    assert_eq!(
        long_report.summary(),
        "1 passed, 0 failed",
        "{}",
        long_report.json()
    );
}

#[test]
fn fields_of_several_lines_grow_with_their_text() {
    let dir = std::env::temp_dir().join(format!("loom-field-lines-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import text
meta width = 400
state words = ""
state none = ""
func inner(id) = id == "padded" ? 84 : 80
func high(source, width, limit) = max(28, text.measure(source, 13, width, limit)[1] + 12)
VStack(alignment: .leading) {
    TextField("Name", text: $words).frame(width: 100).id("single")
    TextField("Name", text: $words).lineLimit(3).frame(width: 100).id("three")
    TextField("Name", text: $words).lineLimit(3).padding(h: 12).frame(width: 100).id("padded")
    TextField("Name", text: $words).lineLimit(9).frame(width: 100, minHeight: 40, maxHeight: 60).id("held")
    TextField("one\ntwo\nthree", text: $none).lineLimit(9).frame(width: 100).id("hint")
    TextField("one two three four five", text: $words).lineLimit(9).placeholderLines(0).frame(width: 100).id("wraps")
    TextField("one two three four five", text: $words).placeholderLines(2).frame(width: 100).id("cut")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "empty" {
    expect(element("single").frame.height == 28)
    expect(element("three").frame.height == 28)
    expect(element("held").frame.height == 40)
    expect(element("hint").frame.height == 60)
    expect(element("wraps").frame.height == high("one two three four five", inner("wraps"), 0))
    expect(element("wraps").frame.height == 60)
    expect(element("cut").frame.height == 44)
}
test "line breaks" {
    set(words: "a\nb")
    expect(element("single").frame.height == 28)
    expect(element("three").frame.height == 44)
    expect(element("held").frame.height == 44)
    set(words: "a\nb\n")
    expect(element("three").frame.height == 60)
    set(words: "a\nb\nc\nd\ne")
    expect(element("three").frame.height == 60)
    expect(element("held").frame.height == 60)
    expect(element("wraps").frame.height == 92)
    expect(element("cut").frame.height == 44)
    set(words: "")
    expect(element("three").frame.height == 28)
    expect(element("held").frame.height == 40)
    expect(element("wraps").frame.height == 60)
}
test "long lines" {
    set(words: "one two three four")
    expect(element("three").frame.height == high(words, inner("three"), 3))
    expect(element("three").frame.height == 44)
    expect(element("padded").frame.height == high(words, inner("padded"), 3))
    set(words: "one two three four one two three four one two three four")
    expect(element("three").frame.height == high(words, inner("three"), 3))
    expect(element("three").frame.height == 60)
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed", "{}", report.json());
}

#[test]
fn sticky_rows_and_mixed_headers_keep_pinned_bounds_and_visibility() {
    let dir = std::env::temp_dir().join(format!("loom-sticky-bounds-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let path = dir.join("sticky.loom");
    fs::write(
        &path,
        r#"state tab = 0
state rows = [["id": 0, "tabs": true]] + map(range(40), i => ["id": i + 1, "tabs": false])

VStack(spacing: 0) {
    Text("Header").frame(height: 80).fillWidth().id("header")
    ScrollView {
        VStack(spacing: 0, alignment: .leading) {
            Text("Intro").frame(height: 120).fillWidth().id("intro")
            List(spacing: 0) {
                for r in rows key r.id {
                    if r.tabs {
                        HStack(spacing: 0) {
                            Text("Tab 0").frame(height: 40).fillWidth().onTap { tab = 0 }.id("tab-0")
                            Text("Tab 1").frame(height: 40).fillWidth().onTap { tab = 1 }.id("tab-1")
                        }.fillWidth().sticky().id("tabs")
                        Text("Section note").frame(height: 36).fillWidth().id("note")
                    } else {
                        Text("Row \(tab) \(r.id)").frame(height: 40).fillWidth().id("row-\(r.id)")
                    }
                }
            }
        }
    }.grow().id("scroll")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "sticky header pins at scroll top and non-sticky sibling scrolls away" {
    expect(element("tabs").visible && element("tabs").frame.y == 200)
    expect(element("note").visible && element("note").frame.y == 240)
    scroll(400, id: "scroll")
    expect(element("tabs").visible && element("tabs").frame.y == element("scroll").frame.y)
    expect(element("tab-1").visible && element("tab-1").frame.y == element("scroll").frame.y)
    expect(!element("note").visible)
    expect(!element("intro").visible)
    tap("tab-1")
    expect(element("tabs").frame.y == element("scroll").frame.y && contains(element("row-12").text, "Row 1 12"))
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn type_select_focus_tap_and_menu_share_hidden_and_secret_code_guards() {
    let dir = std::env::temp_dir().join(format!("loom-command-guards-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let path = dir.join("guards.loom");
    fs::write(
        &path,
        r#"state text = ""
state code = ""
state choice = 0
state locked = true
VStack {
    TextField("Hidden", text: $text).hidden(true).id("hidden-field")
    VStack {
        TextField("Fade", text: $text).id("fade-field")
        TextField("Dup", text: $text).id("dup-field")
        TextField("Dup2", text: $text).id("dup-field")
        Button("Fade") {}.id("fade-btn").onMenu {}
        Button("Dup") {}.id("dup-btn").onMenu {}
        Button("Dup2") {}.id("dup-btn").onMenu {}
        Segments(titles: ["A", "B"], binding: $choice).id("fade-seg")
    }.opacity(0).id("ghost")
    VStack {
        TextField("Anon", text: $text).id("anon-field")
        Button("Anon") {}.id("anon-btn")
    }.opacity(0)
    Button("Hidden") {}.hidden(true).id("hidden-btn")
    Segments(titles: ["A", "B"], binding: $choice).hidden(true).id("hidden-seg")
    Segments(titles: ["A", "B"], binding: $choice).id("live-seg")
    CodeField(count: 4, code: $code).id("plain-code")
    CodeField(count: 4).secretField("").id("empty-secret-code")
    CodeField(count: 4).secretField("auth.code").id("secret-code")
    CodeField(count: 4).secretField("auth.pin").disabled(locked).id("disabled-secret-code")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "type hidden self" { type("hidden-field", "a") }
test "type hidden named ancestor" { type("fade-field", "a") }
test "type hidden anonymous ancestor" { type("anon-field", "a") }
test "type hidden duplicate" { type("dup-field", "a") }
test "type plain code field" { type("plain-code", "1") }
test "type empty secret code field" { type("empty-secret-code", "1") }
test "type secret code field reaches enter" { type("secret-code", "1") }
test "type disabled secret code field" { type("disabled-secret-code", "1") }
test "select hidden self" { select("hidden-seg", 1) }
test "select hidden named ancestor" { select("fade-seg", 1) }
test "select non segments checked first" { select("hidden-field", 0) }
test "select live segments" { select("live-seg", 1) expect(choice == 1) }
test "focus hidden self" { focus("hidden-btn") }
test "focus hidden named ancestor" { focus("fade-btn") }
test "focus hidden anonymous ancestor" { focus("anon-btn") }
test "tap hidden duplicate" { tap("dup-btn") }
test "menu hidden omits duplicates" { menu("dup-btn") }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(summary.starts_with("1 passed, 16 failed"), "{summary}");
    for expected in [
        "type hidden self: cannot type into #hidden-field: it is hidden or fully transparent",
        "type hidden named ancestor: cannot type into #fade-field: #ghost around it is hidden or fully transparent",
        "type hidden anonymous ancestor: cannot type into #anon-field: a view around it is hidden or fully transparent",
        "type hidden duplicate: cannot type into #dup-field: #ghost around it is hidden or fully transparent; 2 elements have id dup-field and the first one with a size is used, so give each one its own id",
        "type plain code field: cannot type into #plain-code: it is not a TextField or SearchField",
        "type empty secret code field: cannot type into #empty-secret-code: it is not a TextField or SearchField",
        "type secret code field reaches enter: cannot type into #secret-code: it has no text: $binding or onChange, or its secret field is not on screen",
        "type disabled secret code field: cannot type into #disabled-secret-code: it is disabled",
        "select hidden self: cannot select in #hidden-seg: it is hidden or fully transparent",
        "select hidden named ancestor: cannot select in #fade-seg: #ghost around it is hidden or fully transparent",
        "select non segments checked first: cannot select in #hidden-field: it is not a Segments control",
        "focus hidden self: cannot focus #hidden-btn: it is hidden or fully transparent",
        "focus hidden named ancestor: cannot focus #fade-btn: #ghost around it is hidden or fully transparent",
        "focus hidden anonymous ancestor: cannot focus #anon-btn: a view around it is hidden or fully transparent",
        "tap hidden duplicate: cannot tap #dup-btn: #ghost around it is hidden or fully transparent; 2 elements have id dup-btn and the first one with a size is used, so give each one its own id",
    ] {
        assert!(summary.contains(expected), "missing {expected:?} in:\n{summary}");
    }
    let menu_line = summary
        .lines()
        .find(|line| line.contains("menu hidden omits duplicates:"))
        .unwrap_or("");
    assert!(
        menu_line.ends_with("menu hidden omits duplicates: cannot open the menu of #dup-btn: #ghost around it is hidden or fully transparent"),
        "unexpected menu line: {menu_line:?} in:\n{summary}"
    );
}

#[test]
fn cli_check_rejects_trailing_tokens_in_mock_expectations() {
    let dir = std::env::temp_dir().join(format!("loom-mock-expect-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let page = dir.join("card.loom");
    fs::write(&page, "state count = 0\nText(count)\n").unwrap();
    let check = |mock: &str| {
        fs::write(page.with_extension("mock.json"), mock).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg("check")
            .arg(&page)
            .arg("--json")
            .output()
            .unwrap();
        let report = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
        (output.status.code(), report)
    };
    let (bad_status, bad) = check(r#"{"actions":[{"expect":"true)"}]}"#);
    let (good_status, good) = check(r#"{"actions":[{"expect":"(count == 0)"}]}"#);
    fs::remove_dir_all(dir).unwrap();

    assert_eq!(bad_status, Some(1));
    assert_eq!(bad.field("ok"), &loom_tools::Value::Bool(false));
    let issues = bad.field("issues").as_list().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].string("message"),
        Some("default: 1:5: unexpected token after test expression")
    );
    assert_eq!(good_status, Some(0));
    assert_eq!(good.field("ok"), &loom_tools::Value::Bool(true));
    assert_eq!(good.integer("checked"), Some(2));
}

#[test]
fn scenario_handle_actions_accept_valid_forms_and_reject_invalid_objects() {
    let dir = std::env::temp_dir().join(format!("loom-handle-action-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("saved.loom");
    fs::write(
        &page,
        r#"state count = 0
on saved(n) { count = count + (n ?? 1) }
Text(count).id("count")
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"scenarios":{
            "valid":{"actions":[{"handle":"saved"},{"handle":{"name":"saved"}},{"handle":{"name":"saved","args":[2]}}]},
            "unknown_key":{"actions":[{"handle":{"name":"saved","arg":[1]}}]},
            "missing_name":{"actions":[{"handle":{"args":[1]}}]}
        }}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "valid" { scenario("valid") expect(count == 4) }
test "unknown key" { scenario("unknown_key") expect(count == 0) }
test "missing name" { scenario("missing_name") expect(count == 0) }
"#,
    )
    .unwrap();
    let summary = runner::run(&page, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    let expected =
        r#"scenario action handle has the wrong form; write {"handle": "name"} or {"handle": {"name": "name", "args": […]}}"#;
    assert!(summary.starts_with("1 passed, 2 failed\n"), "{summary}");
    assert!(summary.contains(&format!("unknown key: {expected}")), "{summary}");
    assert!(summary.contains(&format!("missing name: {expected}")), "{summary}");
}

#[test]
fn document_menus_ignore_busy_but_not_disabled() {
    let dir = std::env::temp_dir().join(format!("loom-busy-menu-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let env = Environment::default();
    let mut reports = Vec::new();
    for (name, body, command, succeeds) in [
        (
            "busy",
            r#"Button("Tap") {}.id("btn").busy(true).onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            true,
        ),
        (
            "busy_parent",
            r#"VStack { Button("Tap") {}.id("btn").onMenu { calls += 1 } }.busy(true)"#,
            r#"menu("btn") expect(calls == 1)"#,
            true,
        ),
        (
            "ordinary",
            r#"Button("Tap") {}.id("btn").onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            true,
        ),
        (
            "disabled",
            r#"Button("Tap") {}.id("btn").disabled(true).onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            false,
        ),
        (
            "busy_disabled",
            r#"Button("Tap") {}.id("btn").busy(true).disabled(true).onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            false,
        ),
        (
            "busy_tap",
            r#"Button("Tap") { calls += 1 }.id("btn").busy(true)"#,
            r#"tap("btn") expect(calls == 0)"#,
            true,
        ),
    ] {
        let path = dir.join(format!("{name}.loom"));
        fs::write(&path, format!("state calls = 0\nVStack {{ {body} }}\n")).unwrap();
        fs::write(
            path.with_extension("test.loom"),
            format!("test \"{name}\" {{ {command} }}\n"),
        )
        .unwrap();
        let report = runner::run(&path, &env, None, None).unwrap();
        reports.push((name, succeeds, report.summary()));
    }
    fs::remove_dir_all(dir).unwrap();
    for (name, succeeds, summary) in reports {
        if succeeds {
            assert_eq!(summary, "1 passed, 0 failed", "{name}");
        } else {
            assert!(
                summary.starts_with("0 passed, 1 failed\n")
                    && summary.contains("neither it nor a view around it has .onMenu"),
                "{name}: {summary}"
            );
        }
    }
}

#[test]
fn a_page_learns_its_size_before_its_first_layout() {
    let dir = support::Folder::new();
    let page = dir.join("page.loom");
    fs::write(
        &page,
        r#"import shop
meta widthState = "w"
meta heightState = "h"
state w = 0
state h = 0
state stock = 0 from shop.stock()
state rows = [] from shop.rows(w)
state widths = 0
state heights = 0
state found = nil
VStack {
    Text("\(w)x\(h)").id("size")
    for row in rows key row { Text(row).id(row) }
    if w > 500 { Text("wide").id("wide") }
    Text("end").id("end")
}
.onAppear { emit("shown", w, h) }
.onChange(of: w) { widths += 1 found = stock }
.onChange(of: h) { heights += 1 }
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("libraries.json"),
        r#"{"name":"shop","summary":"Shop","functions":[
{"name":"shop.stock","parameters":[],"optional":0,"kind":"source","access":"app","summary":"Stock"},
{"name":"shop.rows","parameters":["width"],"optional":0,"kind":"source","access":"app","summary":"Rows"}]}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"libraries":{"shop.stock":5,"shop.rows":{"byArgument":{"0":["zero"],"400":["a","b"],"800":["a","b","c"]}}},"scenarios":{
"wide":{"width":800,"height":500},"given":{"width":800,"height":500,"state":{"w":300,"h":200}},
"same":{"width":800,"height":500,"state":{"w":800,"h":500}},"part":{"width":400.6,"height":300.4}}}"#,
    )
    .unwrap();
    let cases = [
        ("default", 400, 700, 1),
        ("wide", 800, 500, 1),
        ("given", 800, 500, 1),
        ("same", 800, 500, 0),
        ("part", 400, 300, 1),
    ];
    let tests = cases.map(|(name, w, h, changes)| {
        let last = if w == 800 { "wide" } else { "b" };
        let found = if changes == 0 { "nil" } else { "5" };
        format!(
            r#"test "{name}" {{
    scenario("{name}")
    expect(element("size").text == "{w}x{h}")
    expect(widths == {changes} && heights == {changes} && found == {found})
    expectEvent("shown", args: [{w}, {h}])
    expect(element("wide").exists == ({w} > 500))
    expect(element("b").frame.y > element("a").frame.y)
    expect(element("end").frame.y > element("{last}").frame.y)
    expectCall("shop.rows", args: [{w}])
}}
"#
        )
    });
    fs::write(page.with_extension("test.loom"), tests.concat()).unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "5 passed, 0 failed", "{}", report.json());
    let args = [page.to_str().unwrap(), "--size", "800x300", "--json"].map(str::to_owned);
    let report = json::parse(&runner::drive::command(&args).unwrap()).unwrap();
    let rows = report.field("elements").as_list().unwrap();
    assert_eq!(rows[0].string("text"), Some("800x300"));
}
