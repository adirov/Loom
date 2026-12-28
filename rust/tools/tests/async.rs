#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    check::Environment,
    json,
    profile::library,
    protocol::Fields,
    runner::{self, Fonts, drive::tree},
};
use std::fs;

fn run(id: &str, files: &[(&str, &str)], passed: usize) {
    let dir = std::env::temp_dir().join(format!("loom-async-{id}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        fs::write(dir.join(name), text).unwrap();
    }
    let mut env = Environment::default();
    if dir.join("api.json").exists() {
        env.libraries
            .declare(library(&dir.join("api.json")).unwrap());
    }
    let report = runner::run(&dir, &env, None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), format!("{passed} passed, 0 failed"));
}

#[test]
fn async_mocks_route_each_sequence_entry_to_reply_or_catch() {
    run(
        "status",
        &[
            (
                "status.loom",
                r##"import api
state status = "initial"
on refresh() {
    try {
        let reply = await api.fetch()
        status = "reply: " + str(reply)
    } catch cause {
        status = "error: " + str(cause)
    }
}
Text(status).id("status")"##,
            ),
            (
                "status.test.loom",
                r##"test "recovers after the second request fails" {
    handle("refresh")
    advance(0)
    expect(element("status").text == "reply: loaded")
    handle("refresh")
    advance(0)
    expect(element("status").text == "error: offline")
    handle("refresh")
    advance(0)
    expect(element("status").text == "reply: recovered")
    expectCall("api.fetch", count: 3)
}
test "a standalone error still fails the request" {
    scenario("offline")
    handle("refresh")
    advance(0)
    expect(element("status").text == "error: offline")
}
test "an error key in a reply value is data" {
    scenario("record-value")
    handle("refresh")
    advance(0)
    expect(element("status").text == "reply: {error: display}")
}"##,
            ),
            (
                "status.mock.json",
                r##"{
  "libraries": {"api.fetch": {"sequence": [{"value": "loaded"}, {"error": "offline"}, {"value": "recovered"}]}},
  "scenarios": {
    "offline": {"libraries": {"api.fetch": {"error": "offline"}}},
    "record-value": {"libraries": {"api.fetch": {"sequence": [{"value": {"error": "display"}}]}}}
  }
}"##,
            ),
            (
                "api.json",
                r##"{
  "name": "api", "summary": "Test API",
  "functions": [{"name": "api.fetch", "parameters": [], "optional": 0, "kind": "async", "access": "public", "summary": "Fetch status"}]
}"##,
            ),
        ],
        3,
    );
}

#[test]
fn async_twin_of_an_action_takes_the_scenario_mock() {
    run(
        "picker",
        &[
            (
                "picker.loom",
                r##"import api
state picked = "none"
on show() { api.pick("didPick", ["a", "b"]) }
on didPick(value) { picked = value }
on open() {
    let value = await api.pick(["a", "b"])
    picked = value ?? "closed"
}
Text(picked).id("picked")"##,
            ),
            (
                "picker.test.loom",
                r##"test "the awaited twin answers from the mock" {
    handle("open")
    advance(0)
    expect(element("picked").text == "b")
    expectCall("api.pick", args: [["a", "b"]], count: 1)
}
test "a nil answer resumes the await" {
    scenario("closed")
    handle("open")
    advance(0)
    expect(element("picked").text == "closed")
}
test "the callback and the await work on the same screen" {
    handle("show")
    expectCall("api.pick", args: ["didPick", ["a", "b"]], count: 1)
    handle("open")
    advance(0)
    expect(element("picked").text == "b")
    expectCall("api.pick", args: [["a", "b"]], count: 1)
}"##,
            ),
            (
                "picker.mock.json",
                r##"{
  "libraries": {"api.pick": {"value": "b"}},
  "scenarios": {"closed": {"libraries": {"api.pick": {"value": null}}}}
}"##,
            ),
            (
                "api.json",
                r##"{
  "name": "api", "summary": "Test API",
  "functions": [
    {"name": "api.pick", "parameters": ["event", "items"], "optional": 0, "kind": "action", "access": "public", "summary": "Pick and run a handler"},
    {"name": "api.pick", "parameters": ["items"], "optional": 0, "kind": "async", "access": "public", "summary": "Pick and resolve"}
  ]
}"##,
            ),
        ],
        3,
    );
}

#[test]
fn awaited_sleep_runs_on_the_test_clock() {
    run(
        "toast",
        &[
            (
                "toast.loom",
                r##"import time
state status = "idle"
on save() {
    status = "saved"
    await time.sleep(500)
    status = "idle"
}
Text(status).id("status")"##,
            ),
            (
                "toast.test.loom",
                r##"test "the message hides after half a second" {
    handle("save")
    advance(499)
    expect(element("status").text == "saved")
    advance(1)
    expect(element("status").text == "idle")
    expectCall("time.sleep", args: [500])
}"##,
            ),
        ],
        1,
    );
}

#[test]
fn await_timeout_runs_on_the_test_clock() {
    run(
        "load",
        &[
            (
                "load.loom",
                r##"import time
state status = "idle"
on load(delay) {
    status = "loading"
    try {
        await(timeout: 2) time.sleep(delay)
        status = "loaded"
    } catch err {
        status = err
    }
}
Text(status).id("status")"##,
            ),
            (
                "load.test.loom",
                r##"test "a slow load times out" {
    handle("load", args: [3000])
    advance(1999)
    expect(element("status").text == "loading")
    advance(1)
    expect(element("status").text == "timeout")
    advance(5000)
    expect(element("status").text == "timeout")
}
test "a quick load does not" {
    handle("load", args: [1000])
    advance(5000)
    expect(element("status").text == "loaded")
}"##,
            ),
        ],
        2,
    );
}

#[test]
fn cancel_awaits_drops_pending_sleep_and_delayed_mock_reply() {
    run(
        "cancel",
        &[
            (
                "cancel.loom",
                r##"import time
import api
state status = "idle"
on wait() {
    status = "waiting"
    await time.sleep(500)
    status = "slept"
}
on load() {
    status = "loading"
    let reply = await api.fetch()
    status = "reply: " + str(reply)
}
on cancel() {
    time.cancelAwaits()
    status = "cancelled"
}
Text(status).id("status")"##,
            ),
            (
                "cancel.test.loom",
                r##"test "cancels an in-flight sleep before it completes" {
    handle("wait")
    advance(250)
    expect(element("status").text == "waiting")
    handle("cancel")
    expect(element("status").text == "cancelled")
    expectCall("time.cancelAwaits", count: 1)
    advance(500)
    expect(element("status").text == "cancelled")
}
test "cancels a delayed async mock reply" {
    handle("load")
    advance(200)
    expect(element("status").text == "loading")
    handle("cancel")
    expect(element("status").text == "cancelled")
    expectCall("time.cancelAwaits", count: 1)
    advance(1000)
    expect(element("status").text == "cancelled")
}"##,
            ),
            (
                "cancel.mock.json",
                r##"{
  "libraries": {"api.fetch": {"value": "loaded", "delayMs": 500}}
}"##,
            ),
            (
                "api.json",
                r##"{
  "name": "api", "summary": "Test API",
  "functions": [{"name": "api.fetch", "parameters": [], "optional": 0, "kind": "async", "access": "public", "summary": "Fetch status"}]
}"##,
            ),
        ],
        2,
    );
}

#[test]
fn non_finite_and_negative_sleep_reply_immediately() {
    run(
        "sleep-edge",
        &[
            (
                "sleep.loom",
                r##"import time
state status = "idle"
on waitNaN() {
    status = "waiting"
    await time.sleep(0.0 / 0.0)
    status = "done-nan"
}
on waitInf() {
    status = "waiting"
    await time.sleep(1.0 / 0.0)
    status = "done-inf"
}
on waitNegInf() {
    status = "waiting"
    await time.sleep(-1.0 / 0.0)
    status = "done-neg-inf"
}
on waitNeg() {
    status = "waiting"
    await time.sleep(-5)
    status = "done-neg"
}
Text(status).id("status")"##,
            ),
            (
                "sleep.test.loom",
                r##"test "NaN sleep replies immediately" {
    handle("waitNaN")
    advance(0)
    expect(element("status").text == "done-nan")
}
test "infinite sleep replies immediately" {
    handle("waitInf")
    advance(0)
    expect(element("status").text == "done-inf")
}
test "negative infinite sleep replies immediately" {
    handle("waitNegInf")
    advance(0)
    expect(element("status").text == "done-neg-inf")
}
test "negative sleep replies immediately" {
    handle("waitNeg")
    advance(0)
    expect(element("status").text == "done-neg")
}"##,
            ),
        ],
        4,
    );
}

#[test]
fn focusing_field_clears_active_state_from_tapped_button() {
    let dir = std::env::temp_dir().join(format!("loom-focus-active-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("page.loom");
    fs::write(
        &page,
        r##"state count = 0
state name = ""
VStack(spacing: 8) {
    Button("Add") { count = count + 1 }.id("add")
    TextField("Name", text: $name).id("field")
}"##,
    )
    .unwrap();
    fs::write(
        dir.join("page.mock.json"),
        r##"{"scenarios":{"tapped":{"actions":[{"tap":"add"}]},"focused":{"actions":[{"tap":"add"},{"focus":"field"}]},"cleared":{"actions":[{"tap":"add"},{"focus":"field"},{"key":"escape"}]}}}"##,
    )
    .unwrap();

    let focused = |scenario: &str, id: &str| {
        let words = [
            page.to_str().unwrap(),
            "--json",
            "--tokens",
            "64000",
            "--scenario",
            scenario,
        ]
        .map(str::to_owned);
        let answer = json::parse(&tree(&words, Fonts::Fixed).unwrap()).unwrap();
        let elements = answer.field("elements").as_list().unwrap();
        let element = elements
            .iter()
            .find(|row| row.string("id") == Some(id))
            .unwrap();
        element.field("focused").clone()
    };

    assert_eq!(focused("tapped", "add"), Value::Bool(true));
    assert_eq!(focused("tapped", "field"), Value::Null);
    assert_eq!(focused("focused", "add"), Value::Null);
    assert_eq!(focused("focused", "field"), Value::Bool(true));
    assert_eq!(focused("cleared", "add"), Value::Null);
    assert_eq!(focused("cleared", "field"), Value::Null);

    let _ = fs::remove_dir_all(&dir);
}
