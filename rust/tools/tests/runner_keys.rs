#![forbid(unsafe_code)]

use loom_compiler::libraries::Library;
use loom_tools::{check::Environment, runner};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

fn env_with_ui() -> Environment {
    let mut env = Environment::default();
    env.libraries.declare(
        Library::from_json(
            r#"{"name":"ui","functions":[{"name":"ui.pass","kind":"action","access":"user"}]}"#,
        )
        .unwrap(),
    );
    env
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "loom-runner-keys-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn ctrl_shortcuts_dispatch_aliases_and_modifiers_matching_portable_swift() {
    let dir = temp_dir("shortcuts");
    let path = dir.join("keys.loom");
    fs::write(
        &path,
        r#"state seen = []
state mods = []
state fieldText = ""
on key(name, modifiers, repeated) {
    seen = seen + [name]
    mods = modifiers
}
VStack {
    TextField("Name", text: $fieldText).id("name")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "ctrl letter" {
    key("ctrl+k")
    expect(seen == ["k"])
    expect(mods == ["ctrl"])
}
test "ctrl f offers search alias first" {
    key("ctrl+f")
    expect(seen == ["search"])
    expect(mods == ["ctrl"])
}
test "ctrl r t and digits offer cmd alias first" {
    key("ctrl+r")
    key("ctrl+t")
    key("ctrl+1")
    expect(seen == ["cmdR", "cmdT", "cmd1"])
}
test "ctrl shift skips alias and includes shift modifier" {
    key("ctrl+shift+f")
    key("ctrl+shift+1")
    expect(seen == ["f", "1"])
    expect(mods == ["shift", "ctrl"])
}
test "ctrl editing shortcuts reach key only when not editing" {
    key("ctrl+a")
    key("ctrl+c")
    key("ctrl+x")
    key("ctrl+z")
    expect(seen == ["a", "c", "x", "z"])
}
test "ctrl editing shortcuts stay with focused field" {
    focus("name")
    key("ctrl+a")
    key("ctrl+c")
    key("ctrl+x")
    key("ctrl+z")
    expect(seen == [])
    key("ctrl+k")
    expect(seen == ["k"])
}
test "non ctrl chords and plain letters do not dispatch shortcuts" {
    key("k")
    key("1")
    key("shift+k")
    key("option+k")
    key("cmd+k")
    key("cmd+f")
    key("ctrl+option+k")
    key("ctrl+cmd+k")
    expect(seen == [])
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "7 passed, 0 failed", "{}", report.json());
}

#[test]
fn shortcuts_fall_back_on_ui_pass_and_tab_respects_ui_pass() {
    let dir = temp_dir("pass");
    let path = dir.join("pass.loom");
    fs::write(
        &path,
        r#"import ui
state seen = []
state picked = ""
on key(name, modifiers, repeated) {
    seen = seen + [name]
    if name == "search" || name == "cmd2" || (name == "tab" && modifiers == ["shift"]) {
        ui.pass()
    }
}
VStack {
    Button("One") { picked = "one" }.id("one")
    Button("Two") { picked = "two" }.id("two")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "passed alias falls back to raw shortcut name" {
    key("ctrl+f")
    key("ctrl+2")
    expect(seen == ["search", "f", "cmd2", "2"])
}
test "tab stops when on key handles it and traverses when passed" {
    key("tab")
    expect(seen == ["tab"])
    key("space")
    expect(picked == "")
    key("shift+tab")
    expect(seen == ["tab", "space", "tab"])
    key("space")
    expect(picked == "two")
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &env_with_ui(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed", "{}", report.json());
}

#[test]
fn focused_field_routes_field_key_and_ctrl_shortcuts() {
    let dir = temp_dir("fieldkey");
    let path = dir.join("field.loom");
    fs::write(
        &path,
        r#"import ui
state draft = ""
state events = []
state keys = []
on fieldKey(name, id, send, modifiers) {
    if send {
        events = events + [name + ":" + id + ":send"]
    } else {
        events = events + [name + ":" + id + ":keep"]
    }
    if name == "search" || name == "cmdR" || name == "escape" {
        ui.pass()
    }
}
on key(name, modifiers, repeated) {
    keys = keys + [name]
    if name == "cmdR" {
        ui.pass()
    }
}
VStack {
    TextField("Draft", text: $draft).id("composer")
    Button("Next") { keys = keys + ["btn"] }.id("next")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "fieldKey handles return shift return and ctrl return send flag" {
    focus("composer")
    key("return")
    key("shift+return")
    key("ctrl+return")
    expect(events == ["return:composer:send", "return:composer:keep", "return:composer:send"])
    expect(keys == [])
}
test "fieldKey handles tab and passes alias and escape to on key" {
    focus("composer")
    key("tab")
    expect(events == ["tab:composer:keep"])
    key("ctrl+f")
    expect(events == ["tab:composer:keep", "search:composer:keep"])
    expect(keys == ["search"])
    key("ctrl+r")
    expect(events == ["tab:composer:keep", "search:composer:keep", "cmdR:composer:keep", "r:composer:keep"])
    expect(keys == ["search", "cmdR"])
    key("escape")
    expect(keys == ["search", "cmdR", "escape"])
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &env_with_ui(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed", "{}", report.json());
}

#[test]
fn unsupported_keys_still_fail() {
    let dir = temp_dir("unsupported");
    let path = dir.join("plain.loom");
    fs::write(&path, "Text(\"ok\")\n").unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "f11" { key("f11") }"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(
        report.summary().starts_with("0 passed, 1 failed"),
        "{}",
        report.json()
    );
    assert!(
        report.json().contains("unsupported key f11"),
        "{}",
        report.json()
    );
}
