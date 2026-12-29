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

#[test]
fn focused_text_and_search_fields_edit_before_activating_controls() {
    let dir = temp_dir("edits");
    let path = dir.join("keys.loom");
    fs::write(
        &path,
        r#"state draft = ""
state query = "abc"
state fixed = "read only"
state changes = 0
state submits = 0
state active = false
state locked = false
VStack {
    TextField("Draft", text: $draft).id("draft").lineLimit(3).disabled(locked)
        .onTap { submits += 1 }.onChange { changes += 1 }
        .onFocus { active = focused }
    SearchField("Search", text: $query).id("search")
        .onTap { submits += 1 }.onChange { changes += 1 }
        .onFocus { active = focused }
    TextField("Readonly").id("fixed")
    TextField("Disabled", text: $fixed).disabled(true).id("disabled")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "space stays with the field and return still submits" {
    focus("draft")
    key("space")
    expect(draft == "" && changes == 0 && submits == 0)
    key("return")
    key("ctrl+return")
    expect(submits == 2)
}
test "modified return inserts lines only in multiline fields" {
    type("draft", "hi")
    focus("draft")
    key("shift+return")
    key("option+return")
    expect(draft == "hi\n\n" && changes == 3 && submits == 0)
    focus("search")
    key("shift+return")
    expect(query == "abc" && submits == 1)
}
test "repeated delete removes a character once per change" {
    type("draft", "a👩‍💻")
    focus("draft")
    key("delete")
    expect(draft == "a")
    key("delete")
    key("delete")
    expect(draft == "" && changes == 3)
}
test "movement and selection persist between keys" {
    type("draft", "one two")
    focus("draft")
    key("ctrl+left")
    key("forwardDelete")
    expect(draft == "one wo")
    key("end")
    key("shift+left")
    key("shift+left")
    key("delete")
    expect(draft == "one ")
    key("ctrl+a")
    key("delete")
    expect(draft == "" && changes == 4)
}
test "focus changes reset the caret even for identical text" {
    type("draft", "abc")
    focus("draft")
    key("left")
    focus("search")
    focus("draft")
    key("delete")
    key("escape")
    expect(draft == "ab" && query == "abc" && !active)
}
test "escape clears search once and leaves focus" {
    focus("search")
    key("escape")
    expect(query == "" && changes == 1 && !active)
    focus("search")
    key("escape")
    expect(changes == 1 && !active)
}
test "read only and disabled fields cannot change the value" {
    focus("fixed")
    key("delete")
    focus("disabled")
    key("delete")
    expect(fixed == "read only" && changes == 0)
}
test "tab selects the new field and typing resynchronizes it" {
    type("draft", "hi")
    focus("draft")
    key("tab")
    key("delete")
    expect(query == "")
    key("shift+tab")
    type("draft", "!")
    key("delete")
    expect(draft == "hi")
}
test "movement preserves graphemes and explicit lines" {
    type("draft", "áb\n👩‍💻c")
    focus("draft")
    key("left")
    key("delete")
    expect(draft == "áb\nc")
    key("up")
    key("forwardDelete")
    expect(draft == "b\nc")
}
test "editing aliases and undo belong to the focused field" {
    type("draft", "abc")
    focus("draft")
    key("a")
    key("x")
    expect(draft == "")
    key("cmd+z")
    expect(draft == "abc")
    key("end")
    key("delete")
    focus("search")
    key("cmd+z")
    expect(query == "abc" && draft == "ab")
}
test "a field disabled after focus cannot submit" {
    focus("draft")
    set(locked: true)
    key("space")
    key("return")
    expect(!active && submits == 0)
}
"#,
    )
    .unwrap();
    let path = dir.join("priority.loom");
    fs::write(
        &path,
        r#"state draft = "abc"
state seen = []
on fieldKey(name, id, send, modifiers) {
    seen = seen + [name]
}
VStack {
    TextField("Draft", text: $draft).id("draft").lineLimit(3)
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "fieldKey and shortcut aliases take precedence over edits" {
    focus("draft")
    key("delete")
    key("shift+return")
    key("ctrl+f")
    expect(seen == ["delete", "return", "search"])
    expect(draft == "abc")
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "12 passed, 0 failed", "{}", report.json());
}

#[test]
fn leaving_a_field_reports_its_own_row_once() {
    let dir = temp_dir("leaving");
    let path = dir.join("fields.loom");
    fs::write(
        &path,
        r#"state rows = [["id":"first", "label":"A"], ["id":"second", "label":"B"], ["id":"third", "label":"C"]]
state hidden = false
state button = true
state removeOnFocus = false
state left = ""
state text = ""
func manyRows() = map(range(48), i => ["id": i, "label": "Item \(i)"])
VStack {
    Text("Active: \(focusedField)").id("active")
    ScrollView {
        LazyVStack(spacing: 0) {
            for row in rows key row.id {
                TextField(row.label, text: $text).frame(width: 200, height: 40).id("\(row.id)").onFocus {
                    emit("field", row.id, focused)
                    if !focused { left = row.label } else if removeOnFocus { rows = [] }
                }
            }
        }
    }.frame(width: 200, height: 120).id("feed").hidden(hidden)
    if button { Button("Ok") { emit("ok") }.id("ok") }
    TextField("Final", text: $text).id("final")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "a move keeps focus but removal releases the old row" {
    focus("second")
    set(rows: [rows[1], rows[0], rows[2]])
    expect(left == "" && element("active").text == "Active: second")
    set(rows: [rows[1], rows[2]])
    expect(left == "B" && element("active").text == "Active: ")
    focus("third")
    type("third", "Hi")
    expect(text == "Hi" && element("active").text == "Active: third")
    expectEvent("field", args: ["second", false])
    expectEvent("field", args: ["third", false], count: 0)
}
test "a removed field reports the latest data for its key" {
    focus("second")
    set(rows: [["id":"second", "label":"Updated"], rows[0]])
    expect(left == "" && element("active").text == "Active: second")
    set(rows: [])
    expect(left == "Updated" && element("active").text == "Active: ")
    expectEvent("field", args: ["second", false])
}
test "a hidden parent releases its field" {
    focus("first")
    set(hidden: true)
    expect(left == "A" && element("active").text == "Active: ")
    set(hidden: false)
    expectEvent("field", args: ["first", false])
}
test "the focus action removes its own row" {
    set(removeOnFocus: true)
    focus("second")
    expect(left == "B" && element("active").text == "Active: ")
    expectEvent("field", args: ["second", true])
    expectEvent("field", args: ["second", false])
}
test "leaving the realized window" {
    set(rows: manyRows())
    focus("0")
    scroll(40, id: "feed")
    expect(!element("0").visible && element("0").exists)
    expectEvent("field", args: [0, false], count: 0)
    scroll(10000, id: "feed")
    expect(!element("0").exists)
    expect(element("active").text == "Active: ")
    scroll(-10000, id: "feed")
    focus("0")
    type("0", "Hi")
    expect(text == "Hi")
    expectEvent("field", args: [0, true], count: 2)
    expectEvent("field", args: [0, false])
}
test "a removed button is not a field" {
    focus("third")
    key("tab")
    expect(element("active").text == "Active: ")
    expectEvent("field", args: ["third", false])
    set(button: false)
    focus("final")
    expectEvent("field", args: ["third", false])
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "6 passed, 0 failed", "{}", report.json());
}
