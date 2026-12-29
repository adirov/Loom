#![forbid(unsafe_code)]
//! `loomc record`, after the recording cases of ContractAndRecordingPortableTests.
use loom_tools::{
    Value, json,
    protocol::Fields,
    runner::{Fonts, drive::record},
};
use std::{fs, path::PathBuf};

const PAGE: &str = r#"state n = 1
state label = "Alice"
on advance() { n = n + 1 label = "Bob" }
on bump(k) { n = n + k }
VStack {
    Text(label).id("name")
    Rect().width(40).height(20).id("box").onTap { n = n + 1 }
}
"#;

fn folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("loom-record-{name}-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    root
}

fn page(name: &str, source: &str, scenarios: &str) -> PathBuf {
    let root = folder(name);
    let file = root.join("page.loom");
    fs::write(&file, source).unwrap();
    fs::write(
        file.with_extension("mock.json"),
        format!(r#"{{"scenarios":{scenarios}}}"#),
    )
    .unwrap();
    file
}

fn run(file: &PathBuf, more: &[&str]) -> Result<Value, String> {
    let mut args = vec![file.to_str().unwrap().to_owned()];
    args.extend(more.iter().map(|word| word.to_string()));
    record(&args, Fonts::Fixed).map(|text| json::parse(&text).unwrap())
}

fn advances(count: usize) -> String {
    let actions = vec![r#"{"handle":"advance"}"#; count].join(",");
    format!(r#"{{"three":{{"actions":[{actions}]}}}}"#)
}

#[test]
fn replays_the_last_frame_and_a_chosen_step() {
    let file = page("replay", PAGE, &advances(3));
    let last = run(&file, &["--scenario", "three"]).unwrap();
    assert_eq!(last.integer("step"), Some(3));
    assert_eq!(last.integer("frames"), Some(4));
    assert_eq!(last.field("matched"), &Value::Bool(true));
    assert_eq!(last.field("geometryMatched"), &Value::Bool(true));
    assert_eq!(last.field("complete"), &Value::Bool(true));
    assert_eq!(last.field("anonymized"), &Value::Bool(false));
    assert_eq!(last.field("recording"), &Value::Bool(false));
    assert_eq!(last.string("mode"), Some("mock"));
    assert_eq!(last.integer("seconds"), Some(30));
    assert_eq!(last.integer("dropped"), Some(0));
    assert_eq!(last.field("state").integer("n"), Some(4));
    assert_eq!(last.field("state").string("label"), Some("Bob"));
    let first = run(&file, &["--scenario", "three", "--step", "0"]).unwrap();
    assert_eq!(first.integer("step"), Some(0));
    assert_eq!(first.integer("ms"), Some(0));
    assert_eq!(first.field("state").integer("n"), Some(1));
    assert_eq!(first.field("state").string("label"), Some("Alice"));
    assert_eq!(first.field("events"), &Value::list(vec![]));
    let events = last.field("events").as_list().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].string("kind"), Some("input"));
    assert_eq!(
        events[0].field("arguments"),
        &Value::list(vec![Value::string("")])
    );
}

#[test]
fn replay_keeps_published_source_values_and_evaluates_pure_calls() {
    let root = folder("source-replay");
    let file = root.join("page.loom");
    fs::write(
        &file,
        r#"import api
state label = "initial" from api.load()
Text(api.title(label) + (env.rtl ? " RTL" : " LTR"))"#,
    )
    .unwrap();
    fs::write(
        file.with_extension("libraries.json"),
        r#"{"name":"api","summary":"Test","functions":[
            {"name":"api.load","kind":"source","parameters":[],"optional":0,"access":"public","summary":"Load"},
            {"name":"api.title","kind":"pure","parameters":["id"],"optional":0,"access":"public","summary":"Title"}
        ]}"#,
    )
    .unwrap();
    fs::write(
        file.with_extension("mock.json"),
        r#"{"libraries":{
            "api.load":{"value":"a","publish":[{"value":"b","delayMs":10}]},
            "api.title":{"byArgument":{"a":"First","b":"Second"}}
        },"scenarios":{
            "wait":{"actions":[{"advance":100}]},
            "rtl":{"direction":"rtl","actions":[{"advance":100}]}
        }}"#,
    )
    .unwrap();

    for (scenario, step, label, title) in [
        ("wait", "0", "a", "First LTR"),
        ("wait", "1", "b", "Second LTR"),
        ("rtl", "0", "a", "First RTL"),
        ("rtl", "1", "b", "Second RTL"),
    ] {
        let frame = run(&file, &["--scenario", scenario, "--step", step]).unwrap();
        assert_eq!(frame.field("state").string("label"), Some(label));
        let rows = frame.field("tree").as_list().unwrap();
        assert_eq!(rows[0].string("text"), Some(title));
        assert_eq!(frame.field("matched"), &Value::Bool(true));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn anonymized_replay_masks_state_events_and_the_tree() {
    let file = page(
        "anonymous",
        PAGE,
        r#"{"bump":{"actions":[{"handle":{"name":"bump","args":[5]}},{"tap":"box"}]}}"#,
    );
    let masked = run(
        &file,
        &["--scenario", "bump", "--step", "0", "--anonymize", "true"],
    )
    .unwrap();
    assert_eq!(masked.field("anonymized"), &Value::Bool(true));
    assert_eq!(masked.field("state").string("label"), Some("xxxxx"));
    assert_eq!(masked.field("state").integer("n"), Some(1));
    for row in masked.field("tree").as_list().unwrap() {
        let mut keys: Vec<_> = row.as_record().unwrap().iter().map(|(k, _)| &**k).collect();
        keys.sort();
        assert_eq!(keys, ["depth", "frame", "kind"]);
    }
    let handled = run(
        &file,
        &["--scenario", "bump", "--step", "1", "--anonymize", "true"],
    )
    .unwrap();
    let event = &handled.field("events").as_list().unwrap()[0];
    assert_eq!(event.string("kind"), Some("input"));
    assert_eq!(event.field("name"), &Value::Null);
    assert_eq!(
        event.field("arguments"),
        &Value::list(vec![Value::string(""), Value::Int(5)])
    );
    let tapped = run(&file, &["--scenario", "bump", "--anonymize", "true"]).unwrap();
    let event = &tapped.field("events").as_list().unwrap()[0];
    assert_eq!(
        event.field("arguments"),
        &Value::list(vec![Value::string("xxx")])
    );
    let plain = run(&file, &["--scenario", "bump"]).unwrap();
    let event = &plain.field("events").as_list().unwrap()[0];
    assert_eq!(event.string("name"), Some("0"));
    assert_eq!(plain.field("state").integer("n"), Some(7));
}

#[test]
fn masks_strings_lists_and_records_by_their_length() {
    let file = page(
        "values",
        "state who = null\nstate rows = null\nstate ok = true\nText(\"x\")\n",
        r#"{"default":{"state":{"who":{"name":"Zed","tags":["é","yy"]},"rows":[1,"ab",[2.5,null]]}}}"#,
    );
    let masked = run(&file, &["--anonymize", "true"]).unwrap();
    let state = masked.field("state");
    assert_eq!(
        json::parse(&loom_tools::protocol::printed(state.field("who"))).unwrap(),
        json::parse(r#"[["xxxx","xxx"],["xxxx",["x","xx"]]]"#).unwrap_or_default()
    );
    assert_eq!(
        state.field("rows"),
        &json::parse(r#"[1,"xx",[2.5,null]]"#).unwrap()
    );
    assert_eq!(state.field("ok"), &Value::Bool(true));
}

#[test]
fn keeps_the_last_600_frames() {
    let taps = vec![r#"{"tap":"box"}"#; 650].join(",");
    let file = page(
        "ring",
        PAGE,
        &format!(r#"{{"many":{{"actions":[{taps}]}}}}"#),
    );
    let first = run(&file, &["--scenario", "many", "--step", "0"]).unwrap();
    assert_eq!(first.integer("frames"), Some(600));
    assert_eq!(first.field("state").integer("n"), Some(52));
    let last = run(&file, &["--scenario", "many"]).unwrap();
    assert_eq!(last.integer("step"), Some(599));
    assert_eq!(last.field("state").integer("n"), Some(651));
    let message = run(&file, &["--scenario", "many", "--step", "600"]).unwrap_err();
    assert_eq!(message, "No frame at step 600, retained 600");
}

#[test]
fn a_width_adds_a_frame_at_that_width() {
    let file = page("width", PAGE, &advances(1));
    let wide = run(&file, &["--scenario", "three", "--width", "320"]).unwrap();
    assert_eq!(wide.integer("frames"), Some(3));
    assert_eq!(
        wide.field("size"),
        &Value::list(vec![Value::Int(320), Value::Int(700)])
    );
    assert_eq!(wide.field("matched"), &Value::Bool(true));
    let before = run(
        &file,
        &["--scenario", "three", "--width", "320", "--step", "1"],
    )
    .unwrap();
    assert_eq!(
        before.field("size"),
        &Value::list(vec![Value::Int(400), Value::Int(700)])
    );
    for width in ["0", "4097", "inf", "NaN", "-5"] {
        let message = run(&file, &["--width", width]).unwrap_err();
        assert_eq!(message, "Invalid width", "{width}");
    }
}

#[test]
fn a_page_that_binds_its_width_learns_the_width_of_the_recording() {
    let source = "meta widthState = \"w\"\nstate w = 0\nstate changes = 0\nText(w).onChange(of: w) { changes += 1 }";
    let file = page("bound-width", source, "{}");
    for (step, width, changes) in [("0", 400, 1), ("1", 320, 2)] {
        let frame = run(&file, &["--width", "320", "--step", step]).unwrap();
        assert_eq!(frame.integer("frames"), Some(2));
        assert_eq!(frame.field("state").integer("w"), Some(width));
        assert_eq!(frame.field("state").integer("changes"), Some(changes));
        assert_eq!(frame.field("matched"), &Value::Bool(true));
    }
}

#[test]
fn the_element_option_narrows_the_replayed_tree() {
    let file = page("element", PAGE, "{}");
    let all = run(&file, &[]).unwrap();
    let rows = all.field("tree").as_list().unwrap();
    assert_eq!(rows.len(), 3);
    let one = run(&file, &["--element", "box"]).unwrap();
    let rows = one.field("tree").as_list().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].string("id"), Some("box"));
    assert_eq!(rows[0].field("tappable"), &Value::Bool(true));
    assert!(
        run(&file, &["--element", "none"])
            .unwrap()
            .field("tree")
            .as_list()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn refuses_sensitive_and_secret_screens_and_bad_options() {
    let sensitive = page(
        "sensitive",
        "meta sensitive = true\nText(\"Secret\")\n",
        "{}",
    );
    let message = run(&sensitive, &[]).unwrap_err();
    assert!(
        message.starts_with("Recording requires a non-sensitive screen"),
        "{message}"
    );
    let secret = page(
        "secret",
        "state word = \"x\"\nTextField(\"Word\", text: $word).secure()\n",
        "{}",
    );
    assert!(
        run(&secret, &[])
            .unwrap_err()
            .starts_with("Recording requires")
    );
    let file = page("options", PAGE, "{}");
    assert_eq!(
        run(&file, &["--anonymize", "maybe"]).unwrap_err(),
        "--anonymize takes true or false"
    );
    assert_eq!(
        run(&file, &["--step", "x"]).unwrap_err(),
        "--step takes an integer"
    );
    assert_eq!(
        run(&file, &["--width", "x"]).unwrap_err(),
        "--width takes a number"
    );
    assert_eq!(
        run(&file, &["--step", "-2"]).unwrap_err(),
        "No frame at step -2, retained 1"
    );
    assert!(
        run(&file, &["--scenario", "absent"])
            .unwrap_err()
            .starts_with("unknown scenario absent")
    );
    assert!(
        run(&file, &["--profile", "x"])
            .unwrap_err()
            .contains("unknown option --profile")
    );
    let both = record(&["a".into(), "b".into()], Fonts::Fixed).unwrap_err();
    assert_eq!(
        both,
        "wrong number of arguments for loomc record. Run loomc help."
    );
}

#[test]
fn json_mode_adds_the_verdict() {
    let file = page("json", PAGE, "{}");
    let text = record(
        &[file.to_str().unwrap().into(), "--json".into()],
        Fonts::Fixed,
    )
    .unwrap();
    assert_eq!(json::parse(&text).unwrap().field("ok"), &Value::Bool(true));
}

#[test]
fn refuses_mixed_and_dynamic_secure_text_fields() {
    let mixed = page(
        "secret-mixed",
        "state word = \"x\"\nTextField(\"Word\", text: $word).secure(false).secure(true)\n",
        "{}",
    );
    assert_eq!(
        run(&mixed, &[]).unwrap_err(),
        "Recording requires a non-sensitive screen and a duration of 1 to 60 seconds"
    );
    let dynamic = page(
        "secret-dynamic",
        "state word = \"x\"\nstate hidden = false\nTextField(\"Word\", text: $word).secure(hidden)\n",
        "{}",
    );
    assert_eq!(
        run(&dynamic, &[]).unwrap_err(),
        "Recording requires a non-sensitive screen and a duration of 1 to 60 seconds"
    );
}

#[test]
fn refuses_live_secure_non_text_field_control() {
    let search = page(
        "secret-search",
        "state query = \"x\"\nSearchField(\"Query\", text: $query).secure(true)\n",
        "{}",
    );
    assert_eq!(
        run(&search, &[]).unwrap_err(),
        "Cannot record a secure or already recorded view"
    );
}

#[test]
fn skips_hidden_scroll_when_capturing_and_restoring() {
    let source = r#"VStack {
    VStack {
        Scroll {
            VStack {
                Rect().width(100).height(400)
            }
        }.height(200)
    }.hidden(true)
    Scroll {
        VStack {
            Text("R0").height(50).id("r0")
            Text("R1").height(50).id("r1")
            Text("R2").height(50).id("r2")
            Text("R3").height(50).id("r3")
            Text("R4").height(50).id("r4")
            Text("R5").height(50).id("r5")
        }
    }.height(200)
}
"#;
    let file = page(
        "hidden-scroll",
        source,
        r#"{"default":{"actions":[{"scroll":80}]}}"#,
    );
    let y_of = |report: &Value, id: &str| -> f64 {
        report
            .field("tree")
            .as_list()
            .unwrap()
            .iter()
            .find(|row| row.string("id") == Some(id))
            .unwrap_or_else(|| panic!("row {id} should be in replayed tree"))
            .field("frame")
            .as_list()
            .unwrap()[1]
            .as_double()
            .unwrap()
    };
    let before = run(&file, &["--step", "0"]).unwrap();
    let after = run(&file, &[]).unwrap();
    assert_eq!(after.field("matched"), &Value::Bool(true));
    assert_eq!(after.field("geometryMatched"), &Value::Bool(true));
    let delta = y_of(&before, "r2") - y_of(&after, "r2");
    assert!(
        (delta - 80.0).abs() < 0.01,
        "expected visible scroll delta 80, got {delta} (before={}, after={})",
        y_of(&before, "r2"),
        y_of(&after, "r2")
    );
}
