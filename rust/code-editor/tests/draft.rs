use loom_code_editor::{DraftError, DraftHistory, History, HistoryMove, iso8601};
use std::collections::HashMap;

fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn disk_error() -> Result<(), DraftError> {
    Err(DraftError("disk".into()))
}

#[test]
fn a_draft_moves_only_after_it_was_written() -> Result<(), DraftError> {
    let history = DraftHistory::with_clock(|| 1_000.0);
    let file = "/tmp/folder/draft.tgskin";
    let (a, b) = (b"a", b"b");
    let component = params(&[("component", "Label")]);
    assert!(history.save(file, Some(a), b, "skin_override", &component, disk_error).is_err());
    assert_eq!(history.report(file, a).current, 0);
    history.save(file, Some(a), b, "skin_override", &component, || Ok(()))?;
    let mut focused = String::new();
    let restored = history.restore(file, b, "skin_undo", &params(&[]), |kind, name| focused = format!("{kind}.{name}"))?;
    assert_eq!(restored.as_deref(), Some(&a[..]));
    assert_eq!(focused, "component.Label");
    assert!(history.save(file, Some(b), b, "skin_undo", &params(&[]), || Ok(())).is_err());
    history.save(file, Some(b), a, "skin_undo", &params(&[]), || Ok(()))?;
    assert_eq!(history.restore(file, a, "skin_redo", &params(&[]), |_, _| {})?.as_deref(), Some(&b[..]));
    assert_eq!(history.restore(file, a, "skin_override", &component, |_, _| {})?, None);
    assert!(history.restore(file, b"external", "skin_goto", &params(&[("version", "1")]), |_, _| {}).is_err());
    history.remove(file);
    assert!(history.restore(file, a, "skin_redo", &params(&[]), |_, _| {}).is_err());
    Ok(())
}

#[test]
fn a_history_moves_by_steps_and_names_what_it_cannot_do() -> Result<(), DraftError> {
    let mut history = History::new("draft".into(), 0.0);
    assert_eq!(history.target(HistoryMove::Undo(1)), Err(DraftError("draft is already the original version; nothing to undo".into())));
    for (number, source) in ["one", "two", "three"].into_iter().enumerate() {
        history.append(&format!("request {number}"), "Changed 1 line", source, 5.0, "", "");
    }
    assert_eq!(history.numbers(), [0, 1, 2, 3]);
    assert_eq!(history.target(HistoryMove::Undo(2))?, 1);
    assert_eq!(history.target(HistoryMove::Undo(99))?, 0);
    assert_eq!(history.target(HistoryMove::Undo(0))?, 2);
    assert_eq!(history.target(HistoryMove::Redo(1)), Err(DraftError("draft is already the newest version; nothing to redo".into())));
    history.current = 1;
    assert_eq!(history.target(HistoryMove::Redo(99))?, 3);
    assert_eq!(history.target(HistoryMove::Goto(2))?, 2);
    assert_eq!(history.target(HistoryMove::Goto(7)), Err(DraftError("draft has no version 7; versions: 0, 1, 2, 3".into())));
    history.append("branch", "Changed 1 line", "four", 6.0, "", "");
    assert_eq!(history.numbers(), [0, 1, 2]);
    assert!(history.can_undo() && !history.can_redo());
    Ok(())
}

#[test]
fn a_history_keeps_fifty_versions_and_bounds_its_texts() {
    let mut history = History::new("draft".into(), 0.0);
    for number in 0..60 {
        history.append(&"é".repeat(5000), &"s".repeat(300), &format!("source {number}"), 0.0, "", "");
    }
    assert_eq!((history.versions.len(), history.versions[0].version, history.current), (50, 11, 60));
    assert_eq!(history.versions[0].request.chars().count(), 4000);
    assert_eq!(history.versions[0].summary.len(), 200);
}

#[test]
fn dates_are_written_as_iso_8601() {
    assert_eq!(iso8601(0.0), "1970-01-01T00:00:00Z");
    assert_eq!(iso8601(1_709_164_800.9), "2024-02-29T00:00:00Z");
    assert_eq!(iso8601(1_798_329_600.0 + 3_661.0), "2026-12-27T01:01:01Z");
    assert_eq!(iso8601(-1.0), "1969-12-31T23:59:59Z");
}

#[test]
fn the_report_lists_the_original_first() {
    let mut history = History::new("draft".into(), 86_400.0);
    history.append("make it red", "Changed 1 line", "x", 172_800.0, "", "");
    let report = history.report();
    assert_eq!(report.current, 1);
    assert_eq!(report.versions[0].summary, "Original");
    assert_eq!(report.versions[0].date, "1970-01-02T00:00:00Z");
    assert_eq!(report.versions[1].date, "1970-01-03T00:00:00Z");
    assert_eq!(history.cursor().versions, 2);
}

#[test]
fn history_tail_limits_count_whole_characters() {
    let mut history = History::new("x".into(), 0.0);
    let request = format!("👨‍👩‍👧‍👦{}", "x".repeat(3999));
    let summary = format!("\r\ne\u{301}{}", "a".repeat(198));
    history.append(&format!("abc{request}"), &format!("old{summary}"), "", 1.0, "", "");
    assert_eq!(history.versions[0].request, request);
    assert_eq!(history.versions[0].summary, summary);
}
