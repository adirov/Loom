#![forbid(unsafe_code)]

use loom_tools::{Value, check::Environment, json, protocol::Fields, runner::drive::serve};
use std::fs;

fn drive(id: &str, source: &str, steps: &str) -> Result<Vec<Value>, String> {
    let file = std::env::temp_dir().join(format!(
        "loom-inspect-secrets-{id}-{}.loom",
        std::process::id()
    ));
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

fn row<'a>(reply: &'a Value, id: &str) -> &'a Value {
    reply
        .field("rows")
        .as_list()
        .unwrap()
        .iter()
        .find(|r| r.string("id") == Some(id))
        .unwrap()
}

#[test]
fn live_secure_code_field_redacts_its_value_everywhere() {
    let replies = drive(
        "codefield",
        r#"state pin = "987654"
VStack {
    CodeField(count: 6, code: $pin).secure(true).id("code")
    Text("Echo " + pin).id("echo")
    Text("Caption").accessibility(label: "PIN " + pin).id("caption")
}"#,
        "{}\n",
    )
    .unwrap();
    let encoded = loom_tools::protocol::encode(&replies[0]);
    assert!(!encoded.contains("987654"), "{encoded}");
    assert_eq!(row(&replies[0], "code").string("text"), Some("<redacted>"));
    assert!(row(&replies[0], "code").field("secure").is_truthy());
    assert_eq!(row(&replies[0], "echo").string("text"), Some("<redacted>"));
    assert_eq!(
        row(&replies[0], "caption").string("label"),
        Some("<redacted>")
    );
}

#[test]
fn live_secure_search_field_respects_dynamic_secure_flag() {
    let replies = drive(
        "searchfield-dynamic",
        r#"state query = "hunter2"
state masked = false
VStack {
    SearchField("Find", text: $query).secure(masked).id("search")
    Text("Recent " + query).id("recent")
    Button("Mask") { masked = true }.id("mask")
}"#,
        r#"{}
{"action":"tap","target":"@0.2"}
"#,
    )
    .unwrap();
    let unmasked = loom_tools::protocol::encode(&replies[0]);
    assert!(unmasked.contains("hunter2"), "{unmasked}");
    assert_eq!(
        row(&replies[0], "recent").string("text"),
        Some("Recent hunter2")
    );
    let masked = loom_tools::protocol::encode(&replies[1]);
    assert!(!masked.contains("hunter2"), "{masked}");
    assert_eq!(
        row(&replies[1], "search").string("text"),
        Some("<redacted>")
    );
    assert_eq!(
        row(&replies[1], "recent").string("text"),
        Some("<redacted>")
    );
}

#[test]
fn unmounted_secure_text_field_still_redacts_document_secret_slot() {
    let replies = drive(
        "unmounted-secret",
        r#"state phrase = "topsecret"
state show = false
VStack {
    if show {
        TextField("Passcode", text: $phrase).secure(true).id("hidden-pass")
    }
    Text("Shown " + phrase).id("shown")
    Text("Note").accessibility(label: phrase).id("note")
}"#,
        "{}\n",
    )
    .unwrap();
    let encoded = loom_tools::protocol::encode(&replies[0]);
    assert!(!encoded.contains("topsecret"), "{encoded}");
    assert_eq!(row(&replies[0], "shown").string("text"), Some("<redacted>"));
    assert_eq!(row(&replies[0], "note").string("label"), Some("<redacted>"));
}

#[test]
fn dynamic_secure_text_field_keeps_slot_redacted_even_when_revealed() {
    let replies = drive(
        "dynamic-textfield",
        r#"state secret = "passphrase"
state revealed = true
VStack {
    TextField("Password", text: $secret).secure(!revealed).id("pw")
    Text("Copy " + secret).id("copy")
}"#,
        "{}\n",
    )
    .unwrap();
    let encoded = loom_tools::protocol::encode(&replies[0]);
    assert!(!encoded.contains("passphrase"), "{encoded}");
    assert_eq!(row(&replies[0], "pw").string("text"), Some("<redacted>"));
    assert_eq!(row(&replies[0], "copy").string("text"), Some("<redacted>"));
}

#[test]
fn constant_false_secure_text_field_is_not_redacted() {
    let replies = drive(
        "const-false",
        r#"state draft = "visibleword"
VStack {
    TextField("Draft", text: $draft).secure(false).id("draft")
    Text("Copy " + draft).id("copy")
}"#,
        "{}\n",
    )
    .unwrap();
    let encoded = loom_tools::protocol::encode(&replies[0]);
    assert!(encoded.contains("visibleword"), "{encoded}");
    assert_eq!(
        row(&replies[0], "draft").string("text"),
        Some("visibleword")
    );
}

#[test]
fn short_secret_uses_grapheme_count_not_scalar_count() {
    let secret = "a\u{0301}b";
    let replies = drive(
        "grapheme-count",
        &format!(
            r#"state token = "{secret}"
VStack {{
    TextField("Token", text: $token).secure(true).id("tok")
    Text("exact").id("ok")
    Text("{secret}").id("exact")
    Text("prefix {secret} suffix").id("contains")
}}"#
        ),
        "{}\n",
    )
    .unwrap();
    assert_eq!(row(&replies[0], "tok").string("text"), Some("<redacted>"));
    assert_eq!(row(&replies[0], "exact").string("text"), Some("<redacted>"));
    assert_eq!(
        row(&replies[0], "contains").string("text"),
        Some(&format!("prefix {secret} suffix")[..])
    );
}
