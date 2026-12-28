use loom_code_editor::{CodeDiagnosticMarks, CodeJsonCompletion, CodeLineChanges, Diagnostic, NsRange};
use std::collections::{BTreeMap, BTreeSet};

fn diagnostic(line: usize, column: usize, message: &str, is_error: bool) -> Diagnostic {
    Diagnostic { line, column, message: message.into(), is_error }
}

#[test]
fn marks_skip_unlocated_diagnostics_and_keep_the_worst_severity_per_line() {
    let source = "VStack {\n    Text(title)\n}";
    let marked = CodeDiagnosticMarks::new(
        &[
            diagnostic(3, 0, "Warning", false),
            diagnostic(0, 1, "Global", true),
            diagnostic(2, 5, "Error", true),
            diagnostic(2, 10, "Another", false),
        ],
        source,
    );
    assert_eq!(marked.marks().iter().map(|mark| mark.message.as_str()).collect::<Vec<_>>(), ["Warning", "Error", "Another"]);
    assert_eq!(marked.marks().iter().map(|mark| mark.column).collect::<Vec<_>>(), [0, 5, 10]);
    assert_eq!(marked.lines(), &BTreeMap::from([(2, true), (3, false)]));
    assert_eq!(marked.error_line(), Some(2));
    assert_eq!(CodeDiagnosticMarks::new(&[], source).error_line(), None);
}

#[test]
fn missing_lines_share_the_utf16_end_without_hiding_earlier_lines() {
    let diagnostics = [7, 2, 8, 1].map(|line| diagnostic(line, 1, "warning", false));
    for text in ["😀\r\nitem", "😀\r\nitem\n"] {
        let marks = CodeDiagnosticMarks::new(&diagnostics, text);
        let end = NsRange::new(length(text), 1);
        assert_eq!(marks.marks()[0].range, end);
        assert_eq!(marks.marks()[1].range, NsRange::new(4, 4));
        assert_eq!(marks.marks()[2].range, end);
        assert_eq!(marks.marks()[3].range, NsRange::new(0, 2));
    }
}

#[test]
fn diagnostic_identifiers_include_marked_letters_and_digits_but_not_marked_punctuation() {
    for (base, length) in [('l', 4), ('x', 4), ('1', 4), ('_', 1), ('@', 1)] {
        let source = format!("a{base}\u{301}b");
        let marked = CodeDiagnosticMarks::new(&[diagnostic(1, 1, "Error", true)], &source);
        assert_eq!(marked.marks()[0].range, NsRange::new(0, length), "{source:?}");
    }
}

#[test]
fn changed_lines_cover_only_the_differing_middle() {
    assert_eq!(CodeLineChanges::lines("a\nb\nc", "a\nc"), BTreeSet::from([2]));
    assert_eq!(CodeLineChanges::lines("a\nb", "a\nb\nc"), BTreeSet::from([3]));
    assert_eq!(CodeLineChanges::lines("", "\n\n"), BTreeSet::from([2, 3]));
    assert_eq!(CodeLineChanges::lines("a", "a"), BTreeSet::new());
}

fn complete(text: &str, cursor: i64, labels: &[&str]) -> (NsRange, Vec<String>) {
    let items: Vec<String> = labels.iter().map(|label| label.to_string()).collect();
    let (range, kept) = CodeJsonCompletion::complete(text, cursor, &items, |item| item.as_str());
    (range, kept)
}

fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

#[test]
fn escaped_quotes_do_not_start_json_completions() {
    let closed = r#"{"name":"12\"""#;
    let outside = complete(closed, length(closed) as i64, &["title"]);
    assert!(outside.1.is_empty());
    assert_eq!(outside.0, NsRange::new(length(closed), 0));

    let head = "{\r\n  \"name\":\"";
    let value = r#"👋 say \"hi\"tit"#;
    let text = format!("{head}{value}");
    let inside = complete(&text, length(&text) as i64, &["title"]);
    assert!(inside.1.is_empty());
    assert_eq!(inside.0, NsRange::new(length(head), length(value)));
}

#[test]
fn json_completion_resets_at_cr_and_lf_but_keeps_unicode_separators_in_strings() {
    let labels = ["title", "time", "other"];
    for head in ["\"unfinished\r\"", "\"unfinished\n\"", "\"unfinished\r\n\"", "\"📐\u{2028}12\": \""] {
        let empty = complete(head, length(head) as i64, &labels);
        assert_eq!(empty.1, labels);
        let text = format!("{head}Ti");
        let result = complete(&text, length(&text) as i64, &labels);
        assert_eq!(result.1, ["title", "time"]);
        assert_eq!(result.0, NsRange::new(length(head), 2));
    }
}

#[test]
fn json_completion_rejects_out_of_bounds_cursors() {
    let head = r#"{"key":""#;
    for cursor in [-1, length(head) as i64 + 1] {
        let invalid = complete(head, cursor, &["title"]);
        assert!(invalid.1.is_empty());
        assert_eq!(invalid.0, NsRange::new(if cursor < 0 { 0 } else { length(head) }, 0));
    }
}

#[test]
fn completion_offsets_stay_in_document_units() {
    let text = "😀\r\n  \"cou\n\"other\"";
    let (range, keys) = complete(text, 10, &["count", "color"]);
    assert_eq!(range, NsRange::new(7, 3));
    assert_eq!(keys, ["count"]);
    assert_eq!(complete("x\n\"😀", 4, &[]).0, NsRange::new(3, 1));
    assert_eq!(complete("x\n\"ab", 5, &[]).0, NsRange::new(3, 2));
}
