#![forbid(unsafe_code)]

use loom_tools::{Value, check::Environment, json, protocol::Fields, runner::drive::serve};
use std::{fs, process::Command};

mod support;

#[test]
fn drive_uses_the_nearest_desktop_strings_unless_overridden() {
    let dir = support::Folder::new();
    let folder = dir.join("app/one/two/three");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("ok.loom");
    fs::write(&file, r#"Text(l10n("Modal.OK")).id("label")"#).unwrap();
    let read = |desktop: bool, args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
        if desktop {
            cmd.arg(&file).arg("--drive");
        } else {
            cmd.arg("drive").arg(&file).arg("--json");
        }
        let output = cmd.args(args).output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        let report = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
        let rows = report.field(if desktop { "rows" } else { "elements" });
        rows.as_list().unwrap()[0].field("text").text()
    };
    let write = |folder: &std::path::Path, value: &str| {
        let path = folder.join("Localizable.strings");
        fs::write(&path, format!(r#""Modal.OK" = "{value}";"#)).unwrap();
        path
    };
    write(&dir, "too far");
    assert_eq!(read(false, &[]), "Modal.OK");
    let far = write(&dir.join("app"), "parent");
    assert_eq!(read(false, &[]), "parent");
    fs::create_dir(folder.join("assets")).unwrap();
    write(&folder.join("assets"), "assets");
    assert_eq!(read(true, &[]), "assets");
    write(&folder, "beside");
    assert_eq!(read(false, &[]), "beside");
    assert_eq!(read(true, &["--strings", far.to_str().unwrap()]), "parent");
    assert_eq!(
        read(false, &["--strings", r#"{"Modal.OK":"custom"}"#]),
        "custom"
    );
    assert_eq!(read(false, &["--trust", "untrusted"]), "Modal.OK");
}

#[test]
fn drive_keeps_each_new_finding_once_in_step_order() {
    let dir = support::Folder::new();
    let file = dir.join("steps.loom");
    fs::write(
        &file,
        r#"state n = 0
VStack(spacing: 20) {
    Button("Go") { n = n + 1 }.frame(width: 100, height: 50).id("go")
    Button("X") { }.frame(width: 18, height: 16).id("initial")
    if n == 1 { Button("Y") { }.frame(width: 18, height: 16).id("first") }
    if n == 2 { Button("Z") { }.frame(width: 18, height: 16).id("second") }
}"#,
    )
    .unwrap();
    let steps = r#"[{"press":"go"},{"advance":0},{"press":"go"},{"press":"go"}]"#;
    let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .arg("drive")
        .arg(file)
        .args(["--steps", steps, "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let report = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let findings = report.field("findings").as_list().unwrap();
    let elements: Vec<_> = findings
        .iter()
        .map(|f| f.string("element").unwrap())
        .collect();
    assert_eq!(elements, ["first", "second"]);
}

#[test]
fn both_drivers_place_nested_rows_at_the_requested_scale() {
    let dir = support::Folder::new();
    let file = dir.join("rows.loom");
    fs::write(
        &file,
        r#"meta width = 100
meta height = 40
HStack(spacing: 0, alignment: .center) {
    HStack(spacing: 0, alignment: .center) {
        Text("Hi").frame(width: 20, height: 20).id("label")
    }.frame(width: 40, height: 29).pixelCenter()
}.frame(height: 40).pixelCenter().fillWidth()"#,
    )
    .unwrap();
    for desktop in [false, true] {
        let run = |scale: Option<&str>| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
            if desktop {
                cmd.arg(&file).arg("--drive");
            } else {
                cmd.arg("drive").arg(&file).args(["--frames", "--json"]);
            }
            if let Some(scale) = scale {
                cmd.args(["--scale", scale]);
            }
            cmd.output().unwrap()
        };
        for (scale, y) in [
            (None, 10),
            (Some("0.5"), 9),
            (Some("1"), 9),
            (Some("1.25"), 8),
            (Some("0x1.4"), 8),
            (Some("1.5"), 9),
            (Some("2"), 10),
            (Some("4"), 10),
        ] {
            let out = run(scale);
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let report = json::parse(std::str::from_utf8(&out.stdout).unwrap()).unwrap();
            let rows = report.field(if desktop { "rows" } else { "elements" });
            let label = rows
                .as_list()
                .unwrap()
                .iter()
                .find(|r| r.string("id") == Some("label"))
                .unwrap();
            assert_eq!(
                label.field("frame").as_list().unwrap()[1],
                Value::Int(y),
                "{desktop} {scale:?}"
            );
        }
        for scale in ["0.49", "4.01", "NaN", "inf", "bad"] {
            let out = run(Some(scale));
            assert!(!out.status.success());
            assert!(String::from_utf8_lossy(&out.stderr).contains("--scale"));
        }
    }
}

fn drive(id: &str, source: &str, steps: &str) -> Result<Vec<Value>, String> {
    let file = std::env::temp_dir().join(format!("loom-drive-{id}-{}.loom", std::process::id()));
    fs::write(&file, source).unwrap();
    let mut replies = vec![];
    let result = serve(
        &file,
        &Environment::default(),
        "default",
        steps.as_bytes(),
        &mut replies,
    );
    fs::remove_file(file).unwrap();
    result?;
    Ok(String::from_utf8(replies)
        .unwrap()
        .lines()
        .map(|s| json::parse(s).unwrap())
        .collect())
}

#[test]
fn press_and_advance_report_only_new_effects() {
    let replies = drive(
        "changes",
        r#"state ticks = 0
Button("Start") { emit("started"); after(0.1) { ticks = 1 } }.id("action")
"#,
        r#"{}
{"action":"tap","target":"@0"}
{"action":"advance","value":99}
{"action":"advance","value":1}
"#,
    )
    .unwrap();
    assert_eq!(replies.len(), 4);
    assert_eq!(replies[0].field("events").as_list().unwrap().len(), 0);
    assert_eq!(
        replies[1].field("events").as_list().unwrap(),
        &[Value::string("started")]
    );
    assert_eq!(replies[2].field("changed").as_list().unwrap().len(), 0);
    assert_eq!(
        replies[3].field("changed").as_list().unwrap(),
        &[Value::string("ticks")]
    );
}
#[test]
fn secrets_are_omitted_even_when_reused_as_a_label() {
    let replies = drive(
        "secure",
        r#"state phrase = "sensitive"
VStack {
    TextField("Passcode", text: $phrase).secure(true)
    Text("Showing " + phrase)
}"#,
        "{}\n",
    )
    .unwrap();
    let text = loom_tools::protocol::encode(&replies[0]);
    assert!(!text.contains("sensitive"), "{text}");
    assert!(text.contains("<redacted>"));
}
#[test]
fn rows_tell_where_an_element_is_drawn_and_what_can_be_pressed() {
    let replies = drive(
        "drawn",
        r#"VStack(spacing: 20) {
    ZStack {
        Rect().frame(width: 160, height: 90).offset(x: 12, y: 5).id("front")
        Rect().frame(width: 160, height: 90).rotation(90).id("next")
    }.cube(["progress": 0.4]).offset(y: 7)
    ScrollView {
        List(spacing: 0) {
            for i in range(0, 9) key i { Rect().frame(width: 60, height: 30).id("row-\(i)") }
        }
    }.scale(0.5).frame(width: 100, height: 80).id("page")
    HStack(spacing: 6) {
        Rect().frame(width: 40, height: 20).onLongPress { emit("held") }.id("hold")
        Button("") { emit("off") }.frame(width: 40, height: 30).disabled(true).id("off")
        Rect().frame(width: 40, height: 20).offset(x: -300).id("away")
    }
}
"#,
        "{}\n",
    )
    .unwrap();
    let rows = replies[0].field("rows").as_list().unwrap();
    let shown = |id: &str| {
        let row = rows
            .iter()
            .find(|row| row.string("id") == Some(id))
            .unwrap();
        let is = |name: &str| row.field(name).is_truthy();
        let frame = row.field("frame").as_list().unwrap();
        (
            [0, 1, 2, 3].map(|i| frame[i].as_double().unwrap()),
            is("visible"),
            is("offscreen"),
            is("tappable"),
        )
    };
    assert_eq!(
        shown("front"),
        ([132., 242., 160., 90.], true, false, false)
    );
    assert_eq!(shown("next"), ([155., 202., 90., 160.], true, false, false));
    assert_eq!(shown("page"), ([175., 360., 50., 40.], true, false, false));
    assert_eq!(shown("row-2"), ([175., 390., 50., 15.], true, false, false));
    assert_eq!(
        shown("row-3"),
        ([175., 405., 50., 15.], false, false, false)
    );
    assert_eq!(shown("hold"), ([134., 445., 40., 20.], true, false, true));
    assert_eq!(shown("off"), ([180., 440., 40., 30.], true, false, false));
    assert_eq!(shown("away"), ([-74., 445., 40., 20.], false, true, false));
}
#[test]
fn malformed_setup_and_stale_targets_fail() {
    for (command, error) in [
        ("[]", "expected a JSON object"),
        ("{\"state\":{},\"state\":{}}", "expected a JSON object"),
        ("{\"actions\":[]}", "supply actions as driver steps"),
        (
            "{\"state\":{\"absent\":3}}",
            "unknown scenario state slot absent",
        ),
        (
            "{}\n{\"action\":\"tap\",\"target\":\"@0.0\"}",
            "stale element @0.0",
        ),
    ] {
        assert!(
            drive("invalid", r#"Text("Safe")"#, command)
                .unwrap_err()
                .starts_with(error)
        );
    }
}

#[test]
fn findings_refer_to_the_source_and_change_with_scrolling() {
    let replies = drive(
        "clips",
        r#"meta width = 300
meta height = 200
Scroll {
    VStack(spacing: 0) {
        Rect().width(80).height(120).id("one")
        Rect().width(120).height(200).id("two")
        Rect().width(80).height(120).id("three")
    }.id("content")
}.id("scroll")"#,
        r#"{}
{"action":"scroll","target":"@0","value":90}
"#,
    )
    .unwrap();
    let clipped = |i: usize| {
        replies[i]
            .field("findings")
            .as_list()
            .unwrap()
            .iter()
            .filter(|f| f.string("rule") == Some("clipping"))
            .map(|f| f.string("element").unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(clipped(0), ["content", "two", "three"]);
    assert_eq!(clipped(1), ["content", "one", "two", "three"]);
    assert!(
        replies[1].field("findings").as_list().unwrap()[1]
            .string("source")
            .unwrap()
            .ends_with(":5:9")
    );
}

#[test]
fn reports_small_targets_and_nonstandard_spacing() {
    let replies = drive(
        "spacing",
        r#"VStack(spacing: 11) {
    Button("Small") { emit("x") }.frame(width: 18,height: 16).id("ok")
}"#,
        "{}",
    )
    .unwrap();
    let findings = replies[0].field("findings").as_list().unwrap();
    let label = replies[0]
        .field("rows")
        .as_list()
        .unwrap()
        .iter()
        .find(|r| r.string("text") == Some("Small"))
        .unwrap();
    assert!(!label.field("visible").is_truthy());
    assert_eq!(findings[0].string("rule"), Some("spacing"));
    assert_eq!(findings[1].string("rule"), Some("target"));
    assert_eq!(findings[1].string("detail"), Some("18.0 × 16.0 pt"));
}

#[test]
fn contrast_uses_the_composited_theme_behind_text() {
    let source = r#"VStack { Button("Save") { emit("saved") }.id("save") }"#;
    let dark = drive("dark", source, r#"{"theme":"dark"}"#).unwrap();
    let light = drive("light", source, r#"{"theme":"light"}"#).unwrap();
    for (reply, detail) in [(dark, "3.46 below 4.5"), (light, "4.13 below 4.5")] {
        let notices = reply[0].field("findings").as_list().unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].string("rule"), Some("contrast"));
        assert_eq!(notices[0].string("element"), Some("@0.0.0"));
        assert_eq!(notices[0].string("detail"), Some(detail));
    }
}
#[test]
fn the_focus_stays_on_its_element_when_rows_before_it_go() {
    let source = r#"state gone = false
state name = ""
VStack {
    Button("Cut") { gone = true }
    if !gone { for i in range(6) key i { Text("row \(i)") } }
    TextField("Name", text: $name).onTap { gone = true }.onFocus { if focused { emit("in") } else { emit("out") } }
    Button("Last") { emit("last") }
}"#;
    let events = |id, steps| {
        let replies = drive(id, source, steps).unwrap();
        let events = |reply: &Value| reply.field("events").as_list().unwrap().to_vec();
        replies.iter().flat_map(events).collect::<Vec<_>>()
    };
    let tapped = r#"{}
{"action":"focus","target":"@0.2"}
{"action":"key","value":"tab"}
{"action":"tap","target":"@0.0"}
{"action":"key","value":"space"}
"#;
    let entered = r#"{}
{"action":"focus","target":"@0.2"}
{"action":"key","value":"enter"}
{"action":"key","value":"tab"}
"#;
    let words = |list: &[&str]| list.iter().map(|&s| Value::string(s)).collect::<Vec<_>>();
    assert_eq!(events("tapped", tapped), words(&["in", "out", "last"]));
    assert_eq!(events("entered", entered), words(&["in", "out"]));
}

fn path_of<'a>(reply: &'a Value, id: &str) -> &'a str {
    reply
        .field("rows")
        .as_list()
        .unwrap()
        .iter()
        .find(|row| row.string("id") == Some(id))
        .unwrap()
        .string("path")
        .unwrap()
}

#[test]
fn desktop_drive_saves_only_the_final_screen_at_one_pixel_per_point() {
    let dir = support::Folder::new();
    let file = dir.join("tile.loom");
    let image = dir.join("tile.png");
    let steps = dir.join("steps.jsonl");
    let source = r##"meta width = 120
meta height = 90
state picked = false
Rect().fill(picked ? "#266ac4" : "#dc4242").fillWidth().fillHeight().id("tile").onTap { picked = true }"##;
    fs::write(&file, source).unwrap();
    let run = |input: &str, output: Option<&std::path::Path>| {
        fs::write(&steps, input).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
        cmd.arg(&file).args(["--drive", "--scale", "2"]);
        if let Some(path) = output {
            cmd.arg("--out").arg(path);
        }
        cmd.stdin(fs::File::open(&steps).unwrap()).output().unwrap()
    };
    let tap = "{}\n{\"action\":\"tap\",\"target\":\"@0\"}\n";
    let plain = run(tap, None);
    assert!(plain.status.success(), "{:?}", plain.stderr);
    let initial = run("{}\n", Some(&image));
    assert!(initial.status.success(), "{:?}", initial.stderr);
    let before = fs::read(&image).unwrap();
    let replay = run(tap, Some(&image));
    assert!(replay.status.success(), "{:?}", replay.stderr);
    assert_eq!(replay.stdout, plain.stdout);
    assert_eq!(replay.stderr, plain.stderr);
    let after = fs::read(&image).unwrap();
    assert_eq!(&after[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&after[16..24], &[0, 0, 0, 120, 0, 0, 0, 90]);
    assert_ne!(before, after);
    assert!(!run(&format!("{tap}bad\n"), Some(&image)).status.success());
    assert_eq!(fs::read(&image).unwrap(), after);
    for invalid in [&file, &dir.join("absent/tile.png"), &dir.join("tile.txt")] {
        assert!(!run("{}\n", Some(invalid)).status.success());
    }
    assert_eq!(fs::read_to_string(file).unwrap(), source);
}

#[test]
fn desktop_drive_hits_the_front_control_at_the_visible_center() {
    let dir = support::Folder::new();
    let file = dir.join("cover.loom");
    let steps = dir.join("steps.jsonl");
    fs::write(&steps, "{}\n{\"action\":\"tap\",\"target\":\"@0.0\"}\n").unwrap();
    for (overlay, blocked) in [
        ("", true),
        (".offset(x: 70)", false),
        (".hidden(true)", false),
        (".disabled(true)", false),
        (".hitThrough()", true),
    ] {
        fs::write(
            &file,
            format!(
                r#"ZStack {{
    Button("Bottom") {{ emit("bottom") }}.frame(width: 200, height: 100).id("bottom")
    VStack {{ Button("Top") {{ emit("top") }}.frame(width: 60, height: 36){overlay} }}
}}"#
            ),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg(&file)
            .arg("--drive")
            .stdin(fs::File::open(&steps).unwrap())
            .output()
            .unwrap();
        let replies: Vec<_> = std::str::from_utf8(&out.stdout)
            .unwrap()
            .lines()
            .map(|s| json::parse(s).unwrap())
            .collect();
        assert_eq!(path_of(&replies[0], "bottom"), "@0.0");
        assert!(replies[0].field("events").as_list().unwrap().is_empty());
        if blocked {
            assert!(!out.status.success());
            assert_eq!(
                String::from_utf8_lossy(&out.stderr).trim(),
                "covered by another element"
            );
            assert_eq!(replies.len(), 1);
        } else {
            assert!(out.status.success(), "{overlay}");
            assert_eq!(
                replies[1].field("events").as_list().unwrap(),
                &[Value::string("bottom")]
            );
        }
    }
}

#[test]
fn drive_uses_the_scrolled_piece_of_the_button() {
    let source = r#"ZStack {
    ScrollView {
        VStack(spacing: 0) {
            Button("Bottom") { emit("bottom") }.frame(width: 200, height: 100)
            Rect().frame(width: 200, height: 100)
        }
    }.frame(width: 200, height: 100)
    Button("Top") {}.frame(width: 60, height: 20).offset(y: -25)
}"#;
    let steps = r#"{}
{"action":"scroll","target":"@0.0","value":50}
{"action":"tap","target":"@0.0.0.0"}
"#;
    assert_eq!(
        drive("scroll-covered", source, steps).unwrap_err(),
        "covered by another element"
    );
    for free in [
        source.replace("-25", "-45"),
        source.replace("-25)", "-25).zIndex(-1)"),
    ] {
        let replies = drive("scroll-open", &free, steps).unwrap();
        assert_eq!(
            replies[2].field("events").as_list().unwrap(),
            &[Value::string("bottom")]
        );
    }
}

#[test]
fn busy_subtree_rejects_drive_actions_after_disabled() {
    let source = r#"state text = ""
state choice = 0
state moves = []
state items = ["x", "y"]
VStack {
    VStack {
        Button("Tap") { emit("tap") }.id("tap")
        TextField("Input", text: $text).id("field")
        Segments(titles: ["A", "B"], binding: $choice).id("pick")
        for item in items key item {
            Text(item).id("row-\(item)")
        }.onMove {
            moves = moves + ["\(from)->\(to)"]
        }
        Button("Disabled") { emit("off") }.disabled(true).id("disabled")
    }.busy(true)
}
"#;
    let initial = &drive("busy-init", source, "{}\n").unwrap()[0];
    let tap = path_of(initial, "tap");
    let field = path_of(initial, "field");
    let pick = path_of(initial, "pick");
    let row_x = path_of(initial, "row-x");
    let row_y = path_of(initial, "row-y");
    let disabled = path_of(initial, "disabled");
    for (name, step, expected) in [
        ("tap", format!(r#"{{"action":"tap","target":"{tap}"}}"#), "busy"),
        (
            "type",
            format!(r#"{{"action":"type","target":"{field}","value":"hi"}}"#),
            "busy",
        ),
        (
            "select",
            format!(r#"{{"action":"select","target":"{pick}","value":1}}"#),
            "busy",
        ),
        (
            "focus",
            format!(r#"{{"action":"focus","target":"{field}"}}"#),
            "busy",
        ),
        (
            "move",
            format!(r#"{{"action":"move","target":"{row_x}","to":"{row_y}"}}"#),
            "busy",
        ),
        (
            "disabled-first",
            format!(r#"{{"action":"tap","target":"{disabled}"}}"#),
            "disabled",
        ),
    ] {
        let err = drive(&format!("busy-{name}"), source, &format!("{{}}\n{step}\n")).unwrap_err();
        assert_eq!(err, expected, "case {name}");
    }
}

#[test]
fn move_requires_reorderable_rows_from_the_same_on_move_loop() {
    let source = r#"state outer = ["o0", "o1"]
state inner = ["i0", "i1"]
state other = ["p0", "p1"]
state moves = []
state otherMoves = []
VStack {
    for item in outer key item {
        VStack {
            Text(item).id("outer-\(item)")
            for sub in inner key sub {
                Text("\(item)-\(sub)").id("\(item)-\(sub)")
            }
        }
    }.onMove {
        moves = moves + ["\(from)->\(to)"]
    }
    for item in other key item {
        Text(item).id("other-\(item)")
    }.onMove {
        otherMoves = otherMoves + ["\(from)->\(to)"]
    }
    for item in inner key item {
        Text(item).id("static-\(item)")
    }
}
"#;
    let initial = &drive("move-init", source, "{}\n").unwrap()[0];
    let o0 = path_of(initial, "outer-o0");
    let o1 = path_of(initial, "outer-o1");
    let o0_i0 = path_of(initial, "o0-i0");
    let o0_i1 = path_of(initial, "o0-i1");
    let o1_i0 = path_of(initial, "o1-i0");
    let p0 = path_of(initial, "other-p0");
    let s0 = path_of(initial, "static-i0");
    let s1 = path_of(initial, "static-i1");

    let replies = drive(
        "move-ok",
        source,
        &format!(
            "{{}}\n{{\"action\":\"move\",\"target\":\"{o0}\",\"to\":\"{o1}\"}}\n"
        ),
    )
    .unwrap();
    assert_eq!(
        replies[1].field("changed").as_list().unwrap(),
        &[Value::string("moves")]
    );

    let nested_same_row = drive(
        "move-nested-same-row",
        source,
        &format!(
            "{{}}\n{{\"action\":\"move\",\"target\":\"{o0_i0}\",\"to\":\"{o0_i1}\"}}\n"
        ),
    )
    .unwrap();
    assert!(
        nested_same_row[1].field("changed").as_list().unwrap().is_empty(),
        "nested non-reorderable items in the same outer row must resolve to that outer row (no-op)"
    );

    let nested_other_row = drive(
        "move-nested-other-row",
        source,
        &format!(
            "{{}}\n{{\"action\":\"move\",\"target\":\"{o0_i1}\",\"to\":\"{o1_i0}\"}}\n"
        ),
    )
    .unwrap();
    assert_eq!(
        nested_other_row[1].field("changed").as_list().unwrap(),
        &[Value::string("moves")]
    );

    for (name, from, to) in [
        ("different-loops", o0, p0),
        ("non-reorderable-loop", s0, s1),
        ("reorderable-to-static", o0, s0),
    ] {
        let err = drive(
            &format!("move-{name}"),
            source,
            &format!("{{}}\n{{\"action\":\"move\",\"target\":\"{from}\",\"to\":\"{to}\"}}\n"),
        )
        .unwrap_err();
        assert_eq!(
            err, "drag requires two rows in the same reorderable list",
            "case {name}"
        );
    }
}

#[test]
fn target_reports_hidden_empty_outside_and_clipped_reasons() {
    let hidden_source = r#"VStack(spacing: 0, alignment: .leading) {
    Button("Hidden") {}.hidden(true).id("hidden-self")
    Button("Zero") {}.opacity(0).id("zero-self")
    VStack(spacing: 0, alignment: .leading) {
        Button("InPanel") {}.id("in-panel")
    }.opacity(0).id("panel")
    VStack(spacing: 0, alignment: .leading) {
        Button("InAnon") {}.id("in-anon")
    }.hidden(true)
    Rect().frame(width: 40, height: 20)
    Button("Empty") {}.frame(width: 0, height: 0).id("empty-btn")
    Button("Moved") {}.frame(width: 40, height: 20).offset(x: -300).id("moved-away")
    Spacer()
}
"#;
    let hidden_init = &drive("reach-hidden-init", hidden_source, "{}\n").unwrap()[0];
    let hidden_self = path_of(hidden_init, "hidden-self");
    let zero_self = path_of(hidden_init, "zero-self");
    let in_panel = path_of(hidden_init, "in-panel");
    let in_anon = path_of(hidden_init, "in-anon");
    let empty_btn = path_of(hidden_init, "empty-btn");
    let moved_away = path_of(hidden_init, "moved-away");

    for (name, target, expected) in [
        (
            "hidden-self",
            hidden_self,
            "it is hidden or fully transparent",
        ),
        (
            "zero-self",
            zero_self,
            "it is hidden or fully transparent",
        ),
        (
            "in-panel",
            in_panel,
            "#panel around it is hidden or fully transparent",
        ),
        (
            "in-anon",
            in_anon,
            "a view around it is hidden or fully transparent",
        ),
        ("moved-away", moved_away, "it is hidden"),
    ] {
        let err = drive(
            &format!("reach-{name}"),
            hidden_source,
            &format!("{{}}\n{{\"action\":\"tap\",\"target\":\"{target}\"}}\n"),
        )
        .unwrap_err();
        assert_eq!(err, expected, "case {name}");
    }

    let empty_err = drive(
        "reach-empty",
        hidden_source,
        &format!("{{}}\n{{\"action\":\"tap\",\"target\":\"{empty_btn}\"}}\n"),
    )
    .unwrap_err();
    assert!(
        empty_err.starts_with("it has no size (x ") && empty_err.ends_with(", 0×0)"),
        "unexpected empty error: {empty_err}"
    );

    let outside_source = r#"meta width = 200
meta height = 200
VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 100, height: 220)
    Button("Off") {}.frame(width: 80, height: 30).id("off-btn")
    Spacer()
}
"#;
    let outside_init = &drive("reach-outside-init", outside_source, "{}\n").unwrap()[0];
    let off_btn = path_of(outside_init, "off-btn");
    let outside_err = drive(
        "reach-outside",
        outside_source,
        &format!("{{}}\n{{\"action\":\"tap\",\"target\":\"{off_btn}\"}}\n"),
    )
    .unwrap_err();
    assert_eq!(
        outside_err,
        "it is outside the 200×200 viewport (x 0, y 220, 80×30); scroll to it with scroll(…) or set width and height in the mock file"
    );

    let clipped_source = r#"VStack(spacing: 0, alignment: .leading) {
    ScrollView {
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 100, height: 140)
            Button("Low") {}.frame(width: 80, height: 30).id("in-named-scroll")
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
"#;
    let clipped_init = &drive("reach-clipped-init", clipped_source, "{}\n").unwrap()[0];
    for (name, id, expected) in [
        (
            "named-scroll",
            "in-named-scroll",
            "it is clipped by #scroller (x 0, y 140, 80×30); scroll to it with scroll(…, id:)",
        ),
        (
            "anon-scroll",
            "in-anon-scroll",
            "it is clipped by its scroll view (x 0, y 220, 80×30); scroll to it with scroll(…, id:)",
        ),
        (
            "named-clip",
            "in-named-clip",
            "it is clipped by #clipper (x 0, y 280, 80×30); scroll to it with scroll(…, id:)",
        ),
        (
            "anon-clip",
            "in-anon-clip",
            "it is clipped by a clipping view around it (x 0, y 360, 80×30); scroll to it with scroll(…, id:)",
        ),
    ] {
        let target = path_of(clipped_init, id);
        let err = drive(
            &format!("reach-clip-{name}"),
            clipped_source,
            &format!("{{}}\n{{\"action\":\"tap\",\"target\":\"{target}\"}}\n"),
        )
        .unwrap_err();
        assert_eq!(err, expected, "case {name}");
    }
}

#[test]
fn sample_captures_60fps_frames_and_resets_afterwards() {
    let source = r#"state label = "start"
VStack {
    Text(label).id("status")
    Button("Go") {
        after(0.025) {
            label = "done"
            emit("tick")
        }
    }.id("go")
}
"#;
    let replies = drive(
        "sample-frames",
        source,
        r#"{}
{"action":"tap","target":"@0.1"}
{"action":"sample","value":3}
{"action":"advance","value":0}
"#,
    )
    .unwrap();
    assert_eq!(replies.len(), 4);
    assert!(replies[0].field("frames").as_list().unwrap().is_empty());
    assert!(replies[1].field("frames").as_list().unwrap().is_empty());
    let frames = replies[2].field("frames").as_list().unwrap();
    assert_eq!(frames.len(), 3);
    let mut contents = Vec::with_capacity(3);
    for frame in frames {
        assert_eq!(frame.field("visible").as_record().unwrap().len(), 0);
        let content = frame.field("content");
        assert!(
            matches!(content, Value::Int(_)),
            "expected integer content, got {content:?}"
        );
        contents.push(content.clone());
    }
    assert_eq!(contents[1], contents[2]);
    assert_ne!(contents[0], contents[1]);
    assert_eq!(
        replies[2].field("changed").as_list().unwrap(),
        &[Value::string("label")]
    );
    assert_eq!(
        replies[2].field("events").as_list().unwrap(),
        &[Value::string("tick")]
    );
    assert!(replies[3].field("frames").as_list().unwrap().is_empty());
    assert!(replies[3].field("changed").as_list().unwrap().is_empty());
    assert!(replies[3].field("events").as_list().unwrap().is_empty());
}

#[test]
fn sample_rejects_out_of_range_and_non_integer_values() {
    let source = r#"Text("Ready").id("ready")"#;
    for (name, value) in [
        ("zero", "0"),
        ("negative", "-1"),
        ("too-large", "121"),
        ("float", "1.5"),
        ("string", "\"3\""),
        ("bool", "true"),
    ] {
        let err = drive(
            &format!("sample-invalid-{name}"),
            source,
            &format!("{{}}\n{{\"action\":\"sample\",\"target\":\"@0\",\"value\":{value}}}\n"),
        )
        .unwrap_err();
        assert_eq!(err, "unsupported action sample", "case {name}");
    }
    let missing_target = drive(
        "sample-invalid-no-target",
        source,
        "{}\n{\"action\":\"sample\",\"value\":0}\n",
    )
    .unwrap_err();
    assert_eq!(missing_target, "missing target");
}

#[test]
fn zero_delay_reply_drains_before_report() {
    let source = r#"import time
state label = "no"
VStack {
    Text(label).id("status")
    Button("Arm") {
        await time.sleep(0)
        label = "yes"
        emit("armed")
    }.id("arm")
}
"#;
    let replies = drive(
        "zero-delay",
        source,
        r#"{}
{"action":"tap","target":"@0.1"}
"#,
    )
    .unwrap();
    assert_eq!(replies.len(), 2);
    assert_eq!(
        replies[1].field("changed").as_list().unwrap(),
        &[Value::string("label")]
    );
    assert_eq!(
        replies[1].field("events").as_list().unwrap(),
        &[Value::string("armed")]
    );
}

#[test]
fn desktop_drive_opens_the_telegram_prelude_folder() {
    let dir = support::Folder::new();
    let prelude = dir.join("prelude.loom");
    let file = dir.join("screen.loom");
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg(&file)
            .arg("--drive")
            .arg("--prelude")
            .arg(&prelude)
            .args(extra)
            .output()
            .unwrap()
    };
    fs::create_dir(dir.join("modules")).unwrap();
    fs::create_dir(dir.join("families")).unwrap();
    fs::write(
        dir.join("modules/titles.loom"),
        r#"func title() = "Loaded""#,
    )
    .unwrap();
    fs::write(dir.join("TelegramLibraries.json"), r#"[
        {"name":"demo","summary":"Demo","functions":[{"name":"open","kind":"action","access":"app","summary":"Open"}]},
        {"name":"internalOnly","scope":"host","summary":"Host","functions":[{"name":"open","kind":"action","access":"app","summary":"Open"}]}
    ]"#).unwrap();
    fs::write(
        dir.join("contracts.json"),
        r#"{"contracts":{
        "Title":{"base":"Base","parameters":["label"],"map":{"label":"text"},"variant":"compact"},
        "Base":{"component":"RowTitle"}
    }}"#,
    )
    .unwrap();
    let family = r#"component RowTitle(text, variant) { Text(text).id("label") }"#;
    fs::write(dir.join("families/rows.loom"), family).unwrap();
    fs::write(&prelude, "component Fade() { VStack {}.gradient(colors: {{barFadeColors}}, angle: 90, stops: {{barFadeStops}}) }").unwrap();
    fs::write(
        &file,
        r#"import demo
import titles from "telegram:titles"
VStack {
    Fade()
    Title(label: titles.title()).onTap { demo.open() }
}"#,
    )
    .unwrap();
    let out = run(&[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Loaded"));
    fs::write(&prelude, format!("//@family rows\n{family}")).unwrap();
    fs::write(dir.join("families/rows.loom"), "broken {").unwrap();
    fs::write(&file, r#"RowTitle(text: "Ready", variant: .compact)"#).unwrap();
    assert!(run(&[]).status.success());
    fs::write(
        &file,
        r#"import internalOnly
Text("Demo").onTap { internalOnly.open() }"#,
    )
    .unwrap();
    let hidden = run(&[]);
    assert!(!hidden.status.success());
    assert!(String::from_utf8_lossy(&hidden.stderr).contains("unknown library internalOnly"));
    fs::write(dir.join("TelegramLibraries.json"), "invalid").unwrap();
    fs::write(&file, r#"Text("Demo")"#).unwrap();
    assert!(run(&["--trust", "untrusted"]).status.success());
    assert!(!run(&[]).status.success());
}

#[test]
fn desktop_drive_uses_the_selected_palette_for_sources_and_contrast() {
    let dir = support::Folder::new();
    let file = dir.join("screen.loom");
    let themes = dir.join("colors.JSON");
    fs::write(
        &file,
        r#"import theme
state colors = [] from theme.components([.accent, .link])
VStack { Text(str(colors)).color(.text).id("label") }.background(.background)"#,
    )
    .unwrap();
    fs::write(
        file.with_extension("mock.json"),
        r#"{"scenarios":{"night":{"theme":"dark"},"scripted":{"libraries":{"theme.components":{"value":[0,1,0,1]}}}}}"#,
    )
    .unwrap();
    fs::write(
        &themes,
        r##"{
            "order":["Night","Day"],
            "Day":{"colors":{"accent":"#ff0000"},"fonts":{},"isDark":false},
            "Night":{"colors":{"accent":"#00ff0080","link":"#0000ff","background":"#ffffff","text":"#eeeeee"},"fonts":{"body":[16,"regular"]},"isDark":true},
            "Broken":{"colors":{"link":"#xyz"},"fonts":{},"isDark":false}
        }"##,
    )
    .unwrap();
    let run = |case: &str, theme: &str| {
        Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg(&file)
            .args(["--drive", "--scenario", case, "--theme", theme])
            .output()
            .unwrap()
    };
    let report = |case: &str, theme: &str| {
        let out = run(case, theme);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        json::parse(std::str::from_utf8(&out.stdout).unwrap()).unwrap()
    };
    let label = |page: &Value| {
        page.field("rows").as_list().unwrap()[1]
            .field("text")
            .text()
    };
    let path = themes.to_str().unwrap();
    let day = report("default", path);
    assert_eq!(label(&day), "[[1, 0, 0, 1], [1, 0, 0, 1]]");
    assert!(day.field("findings").as_list().unwrap().is_empty());
    let night = report("night", path);
    assert_eq!(
        label(&night),
        "[[0, 1, 0, 0.5019607843137255], [0, 0, 1, 1]]"
    );
    let findings = night.field("findings").as_list().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].string("rule"), Some("contrast"));
    assert_eq!(findings[0].string("detail"), Some("1.16 below 4.5"));
    assert_eq!(label(&report("night", &format!("{path}:Day"))), label(&day));
    assert_eq!(
        label(&report("default", &format!("{path}:Night"))),
        label(&night)
    );
    assert_eq!(label(&report("scripted", path)), "[0, 1, 0, 1]");
    assert_eq!(
        label(&report("default", "Night")),
        label(&report("default", "dark"))
    );
    assert_ne!(
        label(&report("default", "Night")),
        label(&report("default", "Day"))
    );
    for (name, reason) in [
        ("Missing", "available: Broken, Day, Night"),
        ("Broken", "bad color #xyz for link"),
    ] {
        let out = run("default", &format!("{path}:{name}"));
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(reason));
    }
    fs::write(&themes, "{").unwrap();
    assert!(!run("default", path).status.success());
    fs::remove_file(&themes).unwrap();
    assert!(!run("default", path).status.success());
}
