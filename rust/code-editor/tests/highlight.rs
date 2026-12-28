mod common;

use common::{Dice, units};
use loom_code_editor::{
    CodeBuffer, CodeHighlight, CodeLayout, CodeTokenPages, CodeToken, LineOffsetIndex, Move, NsRange, Syntax, classify, syntax_ranges,
};
use std::collections::HashSet;

fn libraries(names: &[&str]) -> HashSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn painted(range: NsRange, tokens: &[CodeToken], text: &[u16]) -> Vec<String> {
    tokens
        .iter()
        .map(|token| {
            let start = range.location + token.range.location;
            format!("{} {}", token.kind.name(), String::from_utf16_lossy(&text[start..start + token.range.length]))
        })
        .collect()
}

#[test]
fn classify_tells_states_libraries_and_members_apart() {
    let source = units("state total = 1\nui.card(total).padding(true)");
    let found = painted(NsRange::new(0, source.len()), &classify(&source, Syntax::Loom, &libraries(&["ui"])), &source);
    assert!(found.contains(&"library ui".to_string()));
    assert!(found.contains(&"member card".to_string()));
    assert!(found.contains(&"state total".to_string()));
    assert_eq!(classify(&source, Syntax::Plain, &libraries(&[])), []);
}

#[test]
fn classify_json_separates_keys_strings_numbers_and_literals() {
    let source = units(r#"{"a":"b\"c","n":-1.5e+3,"f":false,"x":nil}"#);
    let tokens = classify(&source, Syntax::Json, &libraries(&[]));
    assert_eq!(
        painted(NsRange::new(0, source.len()), &tokens, &source),
        [r#"key "a""#, r#"string "b\"c""#, r#"key "n""#, "number -1.5e+3", r#"key "f""#, "literal false", r#"key "x""#]
    );
}

#[test]
fn an_edit_repaints_only_around_the_changed_tokens() {
    let mut highlight = CodeHighlight::new();
    let before = units("Text(1)\nText(2)\nText(3)");
    let after = units("Text(1)\nText(25)\nText(3)");
    highlight.repaint_all(&before, Syntax::Loom, &libraries(&[]));
    assert_eq!(highlight.repaint_edit(&after, Syntax::Loom, &libraries(&[])), None);

    highlight.note_edit(NsRange::new(14, 1), 1, Syntax::Loom);
    let repaint = highlight.repaint_edit(&after, Syntax::Loom, &libraries(&[])).expect("a repaint");
    assert!(repaint.range.location >= 8);
    assert!(repaint.range.max() <= 17);
    assert_eq!(painted(repaint.range, &repaint.tokens, &after), ["number 25"]);
}

fn lines_of(text: &[u16]) -> LineOffsetIndex {
    let mut lines = LineOffsetIndex::default();
    lines.rebuild(text);
    lines
}

#[test]
fn one_json_edit_repaints_its_line_and_moves_the_index() {
    let mut highlight = CodeHighlight::new();
    let before = units("{\n\"a\": 1,\n\"b\": 2\n}");
    let after = units("{\n\"a\": 10,\n\"b\": 2\n}");
    let mut lines = lines_of(&before);
    highlight.repaint_all(&before, Syntax::Json, &libraries(&[]));
    highlight.note_edit(NsRange::new(8, 1), 1, Syntax::Json);
    let repaint = highlight.repaint_json_edit(&after, Syntax::Json, &mut lines).expect("a repaint");

    assert_eq!(repaint.range, NsRange::new(2, 9));
    assert_eq!(painted(NsRange::new(0, 0), &repaint.tokens, &after[2..]), [r#"key "a""#, "number 10"]);
    assert_eq!(lines.total_length(), after.len());
}

#[test]
fn several_json_edits_or_continued_lines_need_a_full_repaint() {
    let mut highlight = CodeHighlight::new();
    let text = units("[1, 2]");
    let mut lines = lines_of(&text);
    highlight.repaint_all(&text, Syntax::Json, &libraries(&[]));
    highlight.note_edit(NsRange::new(1, 1), 0, Syntax::Json);
    highlight.note_edit(NsRange::new(4, 1), 0, Syntax::Json);
    assert_eq!(highlight.repaint_json_edit(&text, Syntax::Json, &mut lines), None);

    let continued = units("\"a\\\nb\"");
    let mut lines = lines_of(&continued);
    highlight.repaint_all(&continued, Syntax::Json, &libraries(&[]));
    highlight.note_edit(NsRange::new(4, 1), 0, Syntax::Json);
    assert_eq!(highlight.repaint_json_edit(&continued, Syntax::Json, &mut lines), None);
}

const LOOM: &str = "import ui\nstate total = 1\nstate name = \"a\"\n\ncomponent Card(title, note) {\n    VStack(spacing: 5%) {\n        Text(\"\\(title) of \\(total + 1)\").color(\"#FF8800\").padding(4.5)\n        ui.card(total, $name).padding(true) // total and name\n        /* note\n           over lines */\n        Text(\"漢字 \\\"quoted\\\" 👩‍👩‍👧 e\u{301}\").font(.body)\n    }\n}\nlet שלום = [total, 1_000, .left]\n";
const JSON: &str = "{\n  \"key\": \"a\\\"b\", \"n\": -1.5e+3,\n  \"漢\": [true, null, \"👩‍👩‍👧\"]\n}\n";
const LOOM_PARTS: [&str; 39] = [
    "a", "total", "name", " ", "\t", "\"", "\"\"\"", "/*", "*/", "//", "\\", "\\(", "(", ")", "{", "}", ".", "$", "5%", "#", "\n", "\r\n", "\r",
    "state ", "state\n", "state a", "ui.", ";", "漢", "👩‍👩‍👧", "\u{301}", "e\u{301}", "שלום", "السلام", "1.5", "\u{2028}",
    "\n\nstate total\n\n", "Text(\"x\")\nstate b = 2\n// c\n", "x",
];
const JSON_PARTS: [&str; 18] = [
    "a", "\"", "\\", ":", ",", "1", "-", "true", "null", "\n", "\\\n", "\r\n", " ", "漢", "👩‍👩‍👧", "\u{301}", "שלום", "{\"a\": 1,\n\"b\": [2]}\n",
];

fn change(code: &mut CodeBuffer, parts: &[&str], dice: &mut Dice) {
    let at = dice.range(0, code.length());
    let cap = if dice.range(0, 19) == 0 { 700 } else { 12 };
    let length = if dice.flip() { 0 } else { dice.range(0, cap.min(code.length() - at)) };
    match dice.range(0, 15) {
        0 => code.undo(),
        1 => code.redo(),
        2 | 3 => {
            code.select(NsRange::new(at, 0));
            code.newline();
        }
        4 | 5 => {
            code.select(NsRange::new(at, length));
            code.delete(if dice.flip() { Move::Left } else { Move::Right });
        }
        6 => {
            code.select(NsRange::new(at, length));
            code.toggle_comment();
        }
        7..=9 => {
            code.select(NsRange::new(at, 0));
            for _ in 0..3 {
                code.type_text(dice.pick(parts));
            }
        }
        _ => code.insert(dice.pick(parts), Some(NsRange::new(at, length))),
    }
}

fn check_changes(source: &str, syntax: Syntax, parts: &[&str], seed: u64, count: usize) {
    let mut dice = Dice(seed);
    let mut code = CodeBuffer::new(&source.repeat(6), syntax);
    let ui = libraries(&["ui"]);
    let mut tokens = CodeTokenPages::new(code.units(), syntax, ui.clone());
    let mut layout = CodeLayout::new(&code, 300.0, 7.5);
    for step in 0..count {
        let before = code.units().to_vec();
        change(&mut code, parts, &mut dice);
        if code.length() > 9000 {
            code.insert("", Some(NsRange::new(2000, 6000)));
        }
        if code.length() < 1500 {
            code.insert(&source.repeat(2000 / source.encode_utf16().count()), Some(NsRange::new(code.length() / 2, 0)));
        }
        if let Some(change) = code.take_change() {
            tokens.replace(NsRange::new(change.location, change.removed), change.inserted, code.units());
            layout.replace(change, &code);
        } else {
            assert_eq!(before, code.units());
        }
        let lines = lines_of(code.units());
        assert_eq!(code.lines().starts(), lines.starts(), "seed {seed} step {step}");
        assert_eq!(code.length(), lines.total_length());
        let whole = CodeLayout::new(&code, 300.0, 7.5);
        assert_eq!(layout.rows(), whole.rows(), "seed {seed} step {step}");
        assert_eq!(layout.string(0..code.length()).encode_utf16().count(), code.length());
        for line in [1, lines.line_count() / 2 + 1, lines.line_count()] {
            let offset = lines.offset(line);
            assert_eq!(layout.caret(offset, line), whole.caret(offset, line), "seed {seed} step {step}");
        }
        assert_eq!(tokens.tokens(), classify(code.units(), syntax, &ui), "seed {seed} step {step}");
    }
}

#[test]
fn changes_colour_and_place_loom_like_a_whole_pass() {
    for seed in 1..=6 {
        check_changes(LOOM, Syntax::Loom, &LOOM_PARTS, seed, 250);
    }
}

#[test]
fn changes_colour_and_place_json_like_a_whole_pass() {
    for seed in 1..=3 {
        check_changes(JSON, Syntax::Json, &JSON_PARTS, seed, 400);
    }
}

#[test]
fn a_whole_pass_follows_the_tokens_of_the_language() {
    let mut dice = Dice(7);
    let mut code = CodeBuffer::new(&LOOM.repeat(4), Syntax::Loom);
    for _ in 0..300 {
        change(&mut code, &LOOM_PARTS, &mut dice);
        let (expected, names) = syntax_ranges(code.units());
        let names: HashSet<(usize, usize)> = names.iter().map(|r| (r.location, r.length)).collect();
        let found: Vec<NsRange> = classify(code.units(), Syntax::Loom, &libraries(&[]))
            .iter()
            .map(|token| token.range)
            .filter(|r| !names.contains(&(r.location, r.length)))
            .collect();
        assert_eq!(found, expected);
    }
}

#[test]
fn only_the_changed_lines_are_coloured_again() {
    let source: Vec<u16> = units(&LOOM.repeat(40));
    let mut tokens = CodeTokenPages::new(&source, Syntax::Loom, libraries(&[]));
    let card: Vec<u16> = units("Card");
    let from = source.len() / 2;
    let at = from + source[from..from + 2000].windows(4).position(|w| w == card).unwrap();
    let mut edited = source.clone();
    edited.insert(at, u16::from(b'x'));
    let change = tokens.replace(NsRange::new(at, 0), 1, &edited);
    assert!(change.range.length < 4 * CodeTokenPages::PAGE_LENGTH);
    assert!(change.range.location <= at && at < change.range.max());
    let mut slashed = source.clone();
    slashed.splice(at..at, units("/*"));
    let change = tokens.replace(NsRange::new(at, 1), 2, &slashed);
    assert!(change.range.length < 4 * CodeTokenPages::PAGE_LENGTH);
}

#[test]
fn a_new_state_colours_its_name_everywhere() {
    let filler = "Text(\"line of code\").padding(4)\n".repeat(40);
    let source = units(&format!("state tota\n{filler}Text(total)"));
    let mut tokens = CodeTokenPages::new(&source, Syntax::Loom, libraries(&[]));
    let later = |tokens: &CodeTokenPages| tokens.tokens().iter().any(|t| t.kind == loom_code_editor::TokenKind::State && t.range.location > 20);
    assert!(!later(&tokens));
    tokens.replace(NsRange::new(10, 0), 1, &units(&format!("state total\n{filler}Text(total)")));
    let last = tokens.tokens().iter().rev().find(|t| t.kind == loom_code_editor::TokenKind::State).map(|t| t.range.location);
    assert_eq!(last, Some(12 + filler.encode_utf16().count() + 5));
    tokens.replace(NsRange::new(10, 1), 0, &source);
    assert!(!later(&tokens));
}

#[test]
fn state_declarations_match_swift_unicode_whitespace_and_word_boundaries() {
    let states = |source: &str| {
        classify(&units(source), Syntax::Loom, &libraries(&[]))
            .into_iter()
            .filter(|t| t.kind == loom_code_editor::TokenKind::State)
            .map(|t| t.range)
            .collect::<Vec<_>>()
    };
    assert_eq!(states("state\u{000B}foo = 1\nText(foo)").len(), 2);
    assert_eq!(states("state\u{0085}foo = 1\nText(foo)").len(), 2);
    assert!(states("a\u{0951}state foo = 1\nText(foo)").is_empty());
    assert!(states("a\u{0E31}state foo = 1\nText(foo)").is_empty());
    assert!(states("a\u{09BE}state foo = 1\nText(foo)").is_empty());
    assert_eq!(states(" \u{0951}state foo = 1\nText(foo)").len(), 2);
    assert_eq!(states(" \u{09BE}state foo = 1\nText(foo)").len(), 2);
}
