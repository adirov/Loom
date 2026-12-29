use loom_code_editor::{CodeBuffer, CodeMatches, NsRange, Syntax};

fn found(text: &str, query: &str) -> Vec<NsRange> {
    CodeMatches::new(query, &CodeBuffer::new(text, Syntax::Loom)).ranges().to_vec()
}

#[test]
fn a_search_ignores_case_and_the_form_of_an_accent() {
    assert_eq!(found("Total total TOTAL", "total"), [NsRange::new(0, 5), NsRange::new(6, 5), NsRange::new(12, 5)]);
    assert_eq!(found("e\u{301} é", "é"), [NsRange::new(0, 2), NsRange::new(3, 1)]);
    assert_eq!(found("Straße", "ss"), [NsRange::new(4, 1)]);
    assert!(found("abc", "").is_empty());
}

#[test]
fn a_query_can_start_with_a_mark_outside_the_bmp() {
    assert_eq!(found("👍🏽 A🏽", "🏽"), [NsRange::new(2, 2), NsRange::new(6, 2)]);
    assert_eq!(found("葛\u{e0100}!", "\u{e0100}!"), [NsRange::new(1, 3)]);
    assert_eq!(found("e\u{301}", "\u{301}"), [NsRange::new(1, 1)]);
    assert!(found("👍🏽", "👍").is_empty());
}

#[test]
fn a_mark_at_the_start_of_a_line_matches_before_and_after_an_edit() {
    let mut code = CodeBuffer::new("x\r\n🏽 medium", Syntax::Plain);
    let mut matches = CodeMatches::new("🏽", &code);
    code.insert(".", Some(NsRange::new(code.length(), 0)));
    matches.replace(code.take_change().unwrap(), &code);
    assert_eq!(matches.ranges(), CodeMatches::new("🏽", &code).ranges());
    code.undo();
    matches.replace(code.take_change().unwrap(), &code);
    assert_eq!(matches.ranges(), [NsRange::new(3, 2)]);
    assert_eq!(matches.ranges(), CodeMatches::new("🏽", &code).ranges());
}

#[test]
fn a_search_stops_at_the_limit() {
    assert_eq!(found(&"a".repeat(CodeMatches::LIMIT + 10), "a").len(), CodeMatches::LIMIT);
}
