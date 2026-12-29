#![forbid(unsafe_code)]
use loom_tools::{
    elements::{command, compare},
    json,
    protocol::Fields,
};
use std::fs;

#[test]
fn raw_and_wrapped_trees_with_tolerances_and_validation() {
    let dir = std::env::temp_dir().join(format!("loom-element-diff-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (key, text) in [
        (
            "before",
            r##"[{"id":"title","kind":"text","frame":[0,0,80,20],"text":"Old","style":{"foreground":"#101010"}}]"##,
        ),
        (
            "after",
            r##"{"elements":[{"id":"title","kind":"text","frame":[0.5,0,80,20],"text":"Old","style":{"foreground":"#121010"}}]}"##,
        ),
        (
            "changed",
            r##"[{"id":"title","kind":"text","frame":[5,0,90,20],"text":"New","style":{"foreground":"#FF0000"}}]"##,
        ),
        ("invalid", r#"{"notTrees":123}"#),
    ] {
        fs::write(dir.join(key), text).unwrap()
    }
    let diff = |old: &str, new: &str, flags: &[&str]| {
        let mut args = vec![
            dir.join(old).display().to_string(),
            dir.join(new).display().to_string(),
        ];
        args.extend(flags.iter().map(|s| s.to_string()));
        command(&args).map(|s| json::parse(&s).unwrap())
    };
    let tight = diff("before", "after", &["--json"]).unwrap();
    assert!(tight.field("ok").is_truthy());
    assert_eq!(tight.field("changes").as_list().unwrap().len(), 1);
    let tolerant = diff(
        "before",
        "after",
        &["--points", "0.5", "--color", "2", "--json"],
    )
    .unwrap();
    assert!(tolerant.field("changes").as_list().unwrap().is_empty());
    assert_eq!(
        diff(
            "before",
            "after",
            &["--points", "0x1p-1", "--color", "2", "--json"]
        )
        .unwrap(),
        tolerant
    );
    let plain = diff("before", "changed", &[]).unwrap();
    let changes = plain.as_list().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].string("element"), Some("title"));
    assert!(
        changes[0].contains("moved")
            && changes[0].contains("resized")
            && changes[0].contains("recolored")
    );
    for n in ["nan", "inf", "-1", "abc", "-0x1p-1", "0x1p1024"] {
        assert!(
            diff("before", "after", &["--points", n])
                .unwrap_err()
                .contains("--points")
        )
    }
    for n in ["-1", "0.5"] {
        assert!(
            diff("before", "after", &["--color", n])
                .unwrap_err()
                .contains("--color")
        )
    }
    assert_eq!(
        diff("invalid", "after", &[]).unwrap_err(),
        "Expected an element tree"
    );
    fs::remove_dir_all(dir).unwrap()
}

#[test]
fn duplicate_keys_and_truncated_results() {
    let rows = json::parse(r#"[{"id":"row"},{"id":"row"},{"id":"row"}]"#).unwrap();
    let diff = compare(&[], rows.as_list().unwrap(), 0., 0, 2);
    let changes = diff.as_list().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[1].string("element"), Some("row[1]"));
    assert!(changes[1].field("more").is_truthy())
}

#[test]
fn literal_suffixes_do_not_match_generated_occurrence_labels() {
    let rows = json::parse(
        r#"[{"id":"row","text":"A"},{"id":"row","text":"B"},{"id":"row[1]","text":"C"}]"#,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    let reordered = [rows[2].clone(), rows[0].clone(), rows[1].clone()];
    for other in [rows, &reordered] {
        assert!(
            compare(rows, other, 0., 0, 80)
                .as_list()
                .unwrap()
                .is_empty()
        );
    }

    let replacement =
        json::parse(r#"[{"id":"row","text":"A"},{"id":"row[1]","text":"B"}]"#).unwrap();
    let replacement = replacement.as_list().unwrap();
    assert_eq!(
        compare(&rows[..2], replacement, 0., 0, 80),
        json::parse(r#"[{"element":"row[1]","added":[]},{"element":"row[1]","removed":[]}]"#)
            .unwrap()
    );
    assert_eq!(
        compare(rows, replacement, 0., 0, 80),
        json::parse(r#"[{"element":"row[1]","text":["C","B"]},{"element":"row[1]","removed":[]}]"#)
            .unwrap()
    );
}

#[test]
fn equivalent_element_keys_keep_the_reported_spelling_and_occurrence() {
    let before = json::parse(
        r#"[{"id":"Caf\u00e9","text":"Old"},{"id":"Cafe\u0301","text":"Second"},{"kind":"Text","path":"Caf\u00e9"},{"id":"K"}]"#,
    ).unwrap();
    let after = json::parse(
        r#"[{"id":"Cafe\u0301","text":"New"},{"id":"Caf\u00e9","text":"Changed"},{"kind":"Text","path":"Cafe\u0301"},{"id":"\u212a"}]"#,
    ).unwrap();
    let old = before.as_list().unwrap();
    let new = after.as_list().unwrap();
    let diff = compare(old, new, 0., 0, 80);
    let changes = diff.as_list().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].string("element"), Some("Cafe\u{301}"));
    assert_eq!(changes[1].string("element"), Some("Café[1]"));
    assert_eq!(
        changes[0].field("text"),
        &json::parse(r#"["Old","New"]"#).unwrap()
    );
    assert_eq!(
        changes[1].field("text"),
        &json::parse(r#"["Second","Changed"]"#).unwrap()
    );
}

#[test]
fn distinct_keys_still_report_original_added_and_removed_names() {
    let old = json::parse(r#"[{"id":"Cafe\u0301"}]"#).unwrap();
    let new = json::parse(r#"[{"id":"Cafe"}]"#).unwrap();
    let diff = compare(old.as_list().unwrap(), new.as_list().unwrap(), 0., 0, 80);
    let changes = diff.as_list().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].string("element"), Some("Cafe"));
    assert!(changes[0].contains("added"));
    assert_eq!(changes[1].string("element"), Some("Cafe\u{301}"));
    assert!(changes[1].contains("removed"));
}
