#![forbid(unsafe_code)]

use loom_compiler::{Options, Trust, compile, libraries::Libraries};
use loom_tools::{Value, protocol::Fields, scenario::Scenarios};

#[test]
fn named_scenarios_inherit_the_base_of_a_json_mock() {
    let f=Scenarios::json(br#"{"theme":"dark","width":320,"state":{"user":{"name":"Ann","age":30},"open":false},"scenarios":{"wide":{"width":640,"state":{"user":{"age":31}}},"alone":{"actions":[]}}}"#).unwrap();
    assert_eq!(f.names().collect::<Vec<_>>(), ["default", "alone", "wide"]);
    assert_eq!(f.resolve("default").unwrap().width, Some(320.));
    let wide = f.resolve("wide").unwrap();
    assert_eq!(wide.theme.as_deref(), Some("dark"));
    assert_eq!(wide.width, Some(640.));
    assert_eq!(wide.state["open"], Value::Bool(false));
    assert_eq!(wide.state["user"].string("name"), Some("Ann"));
    assert_eq!(wide.state["user"].integer("age"), Some(31));
    assert_eq!(
        f.resolve("tall").unwrap_err(),
        "unknown scenario tall. Available: default, alone, wide"
    );
}
#[test]
fn loom_mock_reads_named_arguments_records_and_libraries() {
    let f = Scenarios::loom(
        r#"scenario "default" { state(count: 1, title: "A") state(count: 2) theme("light") }
        scenario "offline" { library("net.load", null) direction("rtl") }"#,
    )
    .unwrap();
    let base = f.resolve("default").unwrap();
    assert_eq!(base.state.len(), 2);
    assert_eq!(base.state["count"], Value::Int(2));
    assert_eq!(base.state["title"], Value::string("A"));
    assert_eq!(base.theme.as_deref(), Some("light"));
    let offline = f.resolve("offline").unwrap();
    assert_eq!(offline.state, base.state);
    assert_eq!(offline.direction.as_deref(), Some("rtl"));
    assert_eq!(offline.libraries["net.load"], Value::Null);
    assert_eq!(
        Scenarios::loom(r#"scenario "a" { state(1) }"#).unwrap_err(),
        "line 1: expected named arguments or a record"
    );
    assert_eq!(
        Scenarios::loom(r#"scenario "a" { theme("dark", "light") }"#).unwrap_err(),
        "line 1: expected one argument"
    );
}
#[test]
fn invalid_fields_are_refused() {
    for (input, msg) in [
        ("1", "expected a scenario object"),
        (
            r#"{"scenarios":{"a":1}}"#,
            "scenarios must be named objects",
        ),
        (r#"{"colour":"red"}"#, "unknown scenario field colour"),
        (r#"{"theme":"sepia"}"#, "theme must be light or dark"),
        (r#"{"direction":"up"}"#, "direction must be ltr or rtl"),
        (r#"{"width":0}"#, "width must be between 1 and 2048"),
        (r#"{"height":2049}"#, "height must be between 1 and 2048"),
        (r#"{"strings":{"a":1}}"#, "strings must contain strings"),
    ] {
        assert_eq!(Scenarios::json(input.as_bytes()).unwrap_err(), msg)
    }
}
#[test]
fn validation_checks_slots_actions_and_mocked_libraries() {
    let libraries = Libraries::standard();
    let doc = compile(
        "Text(\"OK\")",
        &Options {
            trust: Trust::App,
            libraries: &libraries,
            prelude: None,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document;
    let validate = |input: &str| {
        Scenarios::json(input.as_bytes())
            .unwrap()
            .resolve("default")
            .unwrap()
            .validate(&doc, &libraries)
    };
    validate(r#"{"actions":[{"tap":"save"},{"select":["tabs",1]},{"advance":25},{"handle":{"name":"move","args":[2]}}]}"#).unwrap();
    for (input, msg) in [
        (
            r#"{"state":{"missing":1}}"#,
            "unknown scenario state slot missing",
        ),
        (
            r#"{"libraries":{"net.load":1}}"#,
            "unknown mocked library function net.load",
        ),
        (
            r#"{"actions":[{"tap":1}]}"#,
            r#"scenario action tap has the wrong form; write {"tap": "id"}"#,
        ),
        (
            r#"{"actions":[{"select":["tabs"]}]}"#,
            r#"scenario action select has the wrong form; write {"select": ["id", 1]}"#,
        ),
    ] {
        assert_eq!(validate(input).unwrap_err(), msg)
    }
    assert!(validate(r#"{"actions":[{"jump":1}]}"#).is_err());
    assert!(validate(r#"{"actions":[{"tap":"a","key":"down"}]}"#).is_err());
    assert!(
        validate(r#"{"actions":[{"expect":"true false"}]}"#)
            .unwrap_err()
            .contains("unexpected token after test expression")
    );
}

#[test]
fn equivalent_slot_names_merge_records_across_scenario_layers() {
    let mocks = Scenarios::json(
        br#"{
            "state":{"caf\u00e9":{"name":"Ann","age":30}},
            "update":{"\u212a":{"open":true}},
            "scenarios":{"wide":{
                "state":{"cafe\u0301":{"age":31}},
                "update":{"K":{"count":2}}
            }}
        }"#,
    )
    .unwrap();
    let wide = mocks.resolve("wide").unwrap();
    assert_eq!(wide.state.len(), 1);
    assert_eq!(wide.state["café"].string("name"), Some("Ann"));
    assert_eq!(wide.state["café"].integer("age"), Some(31));
    assert_eq!(wide.update.len(), 1);
    assert_eq!(wide.update["\u{212a}"].field("open"), &Value::Bool(true));
    assert_eq!(wide.update["\u{212a}"].integer("count"), Some(2));
}

#[test]
fn equivalent_slot_names_apply_at_open_and_update() {
    use loom_tools::{json, runner::profile::command};
    use std::fs;

    let root = std::env::temp_dir().join(format!("loom-scenario-slots-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("page.loom");
    fs::write(
        &file,
        "state café = 100\nstate K = 200\nScrollView { Rect().frame(height: café + K) }.grow()",
    )
    .unwrap();
    let mock = file.with_extension("mock.json");
    fs::write(
        &mock,
        r#"{"state":{"cafe\u0301":300},"update":{"\u212a":600}}"#,
    )
    .unwrap();
    let args = [file.to_str().unwrap().to_owned(), "--json".into()];
    let report = json::parse(&command(&args).unwrap()).unwrap();
    let phases = report.field("phases").as_list().unwrap();
    assert_eq!(phases[2].field("scrollDistance").as_double(), Some(200.));
    fs::write(&mock, r#"{"update":{"cafe":600}}"#).unwrap();
    assert_eq!(
        command(&args).unwrap_err(),
        "unknown scenario state slot cafe"
    );
    fs::remove_dir_all(root).unwrap();
}
