#![forbid(unsafe_code)]

use loom_tools::{Value, check::Environment, json, protocol::Fields, runner::drive::serve};
use std::fs;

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
    let notices = dark[0].field("findings").as_list().unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].string("rule"), Some("contrast"));
    assert_eq!(notices[0].string("detail"), Some("3.46 below 4.5"));
    assert!(light[0].field("findings").as_list().unwrap().is_empty());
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
