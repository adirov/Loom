mod common;

use common::{Dice, units};
use loom_code_editor::{CodeBuffer, CodeMatches, Move, NsRange, Syntax};

fn buffer(text: &str, at: usize, syntax: Syntax) -> CodeBuffer {
    let mut buffer = CodeBuffer::new(text, syntax);
    buffer.select(NsRange::new(at, 0));
    buffer
}

fn loom(text: &str, at: usize) -> CodeBuffer {
    buffer(text, at, Syntax::Loom)
}

fn type_each(code: &mut CodeBuffer, text: &str) {
    for letter in text.chars() {
        code.type_text(&letter.to_string());
    }
}

#[test]
fn typing_pairs_brackets_and_steps_over_the_closer() {
    let mut code = loom("", 0);
    type_each(&mut code, "VStack(");
    assert_eq!(code.text(), "VStack()");
    assert_eq!(code.head(), 7);
    code.type_text(")");
    assert_eq!(code.text(), "VStack()");
    assert_eq!(code.head(), 8);
    code.type_text("{");
    code.newline();
    assert_eq!(code.text(), "VStack(){\n    \n}");
    assert_eq!(code.head(), 14);
}

#[test]
fn backspace_removes_an_empty_pair_and_whole_characters() {
    let mut code = loom("()", 1);
    code.delete(Move::Left);
    assert_eq!(code.text(), "");
    code = loom("a👩‍👩‍👧é", 9);
    code.delete(Move::Left);
    assert_eq!(code.text(), "aé");
    code.delete(Move::Right);
    assert_eq!(code.text(), "a");
}

#[test]
fn insertion_before_a_mark_leaves_the_caret_after_the_joined_character() {
    let mut code = loom("\u{301}z", 0);
    code.insert("e", None);
    assert_eq!(code.selection(), NsRange::new(2, 0));
    code.undo();
    assert_eq!(code.text(), "\u{301}z");
    code.redo();
    assert_eq!(code.selection(), NsRange::new(2, 0));
}

#[test]
fn caret_steps_separate_controls_from_following_marks() {
    for (control, mark) in [('\n', '\u{301}'), ('\u{85}', '\u{fe0f}'), ('\n', '\u{200d}')] {
        let mut code = loom(&format!("\u{10400}{control}{mark}x"), 2);
        code.move_caret(Move::Right, false);
        assert_eq!(code.selection(), NsRange::new(3, 0), "{control:?}{mark:?}");
        code.delete(Move::Left);
        assert_eq!(code.text(), format!("\u{10400}{mark}x"));
    }
}

#[test]
fn a_virama_after_latin_text_does_not_join_the_next_letter() {
    let mut code = loom("x\r\n\u{10400}a\u{94d}b", 6);
    assert_eq!(code.selection(), NsRange::new(5, 2));
    code.move_head(8, false);
    assert_eq!(code.destination(Move::Left), 7);
}

#[test]
fn typed_letters_undo_together_and_a_caret_move_splits_them() {
    let mut code = loom("x", 1);
    type_each(&mut code, "abc");
    code.move_caret(Move::Left, false);
    code.type_text("d");
    assert_eq!(code.text(), "xabdc");
    code.undo();
    assert_eq!(code.text(), "xabc");
    code.undo();
    assert_eq!(code.text(), "x");
    assert!(!code.can_undo());
    code.redo();
    assert_eq!(code.text(), "xabc");
    assert_eq!(code.head(), 4);
    code.type_text("e");
    assert!(!code.can_redo());
    assert_eq!(code.text(), "xabce");
}

#[test]
fn undo_takes_back_only_what_joined_a_letter() {
    for (letter, mark) in [("e", "\u{301}"), ("👍", "🏽"), ("❤", "\u{FE0F}"), ("👩", "\u{200D}👧"), ("🇫", "🇷")] {
        let mut code = loom(&format!("a{letter}"), 1 + letter.encode_utf16().count());
        code.insert(mark, None);
        assert_eq!(code.units(), units(&format!("a{letter}{mark}")));
        code.undo();
        assert_eq!(code.units(), units(&format!("a{letter}")));
        code.redo();
        assert_eq!(code.units(), units(&format!("a{letter}{mark}")));
    }
}

#[test]
fn every_edit_is_undone_and_redone_exactly() {
    let words = ["a", "e\u{301}", "\u{301}", "👍", "🏽", "\u{200D}", "🇫", "\u{FE0F}", " ", "\n", "\r\n", "क", "\u{94D}", "word"];
    let mut dice = Dice(7);
    for _ in 0..60 {
        let mut order: Vec<&str> = words.to_vec();
        for at in (1..order.len()).rev() {
            order.swap(at, dice.range(0, at));
        }
        let start = order.concat();
        let mut code = CodeBuffer::new(&start, Syntax::Loom);
        let mut texts = vec![units(&start)];
        for _ in 0..25 {
            let location = dice.range(0, code.length());
            code.select(NsRange::new(location, dice.range(0, 3)));
            match dice.range(0, 3) {
                0 => code.delete(*dice.pick(&[Move::Left, Move::Right, Move::WordLeft, Move::WordRight])),
                _ => code.insert(dice.pick(&words), None),
            }
            assert_eq!(code.length(), code.units().len());
            if texts.last().is_none_or(|last| last != code.units()) {
                texts.push(code.units().to_vec());
            }
        }
        let mut back = vec![code.units().to_vec()];
        while code.can_undo() {
            code.undo();
            if back.last().is_none_or(|last| last != code.units()) {
                back.push(code.units().to_vec());
            }
        }
        texts.reverse();
        assert_eq!(back, texts);
        texts.reverse();
        while code.can_redo() {
            code.redo();
        }
        assert_eq!(Some(code.units()), texts.last().map(Vec::as_slice));
    }
}

#[test]
fn a_word_is_deleted_with_the_marks_of_its_last_letter() {
    let mut code = loom("cafe\u{301} x", 0);
    code.delete(Move::WordRight);
    assert_eq!(code.text(), " x");
}

#[test]
fn undo_restores_the_selection_that_was_replaced() {
    let mut code = loom("one two", 0);
    code.select(NsRange::new(4, 3));
    code.type_text("2");
    assert_eq!(code.text(), "one 2");
    code.undo();
    assert_eq!(code.selected_text(), "two");
    code.reset("fresh");
    assert!(!code.can_undo() && !code.can_redo());
}

#[test]
fn moves_by_word_line_and_document() {
    let mut code = loom("let first_name = 1\n    next", 0);
    code.move_caret(Move::WordRight, false);
    assert_eq!(code.head(), 3);
    code.move_caret(Move::WordRight, true);
    assert_eq!(code.selected_text(), " first_name");
    code.move_caret(Move::Right, false);
    assert_eq!(code.selection(), NsRange::new(14, 0));
    code.move_caret(Move::End, false);
    code.move_caret(Move::LineStart, false);
    assert_eq!(code.head(), 23);
    code.move_caret(Move::LineStart, false);
    assert_eq!(code.head(), 19);
    code.move_caret(Move::LineEnd, true);
    assert_eq!(code.selected_text(), "    next");
    code.move_caret(Move::Start, true);
    assert_eq!(code.selection(), NsRange::new(0, 19));
}

#[test]
fn a_line_ends_before_its_carriage_return() {
    let mut code = loom("ab\r\ncd", 0);
    code.move_caret(Move::LineEnd, false);
    assert_eq!(code.head(), 2);
    code.move_caret(Move::Right, false);
    assert_eq!(code.head(), 4);
    code.newline();
    assert_eq!(code.text(), "ab\r\n\r\ncd");
}

#[test]
fn clicks_select_a_word_and_a_line() {
    let code = CodeBuffer::new("one two\nthree", Syntax::Loom);
    assert_eq!(code.unit(1, 5), NsRange::new(5, 0));
    assert_eq!(code.unit(2, 5), NsRange::new(4, 3));
    assert_eq!(code.unit(3, 5), NsRange::new(0, 8));
    assert_eq!(code.unit(3, 13), NsRange::new(8, 5));
}

#[test]
fn an_import_keeps_the_caret_and_a_snippet_places_it() {
    let mut code = loom("Text()", 6);
    code.import_library("ui");
    assert_eq!(code.text(), "import ui\nText()");
    assert_eq!(code.head(), 16);
    code.insert_snippet("Button(\"\")", None);
    assert_eq!(code.head(), 24);
    code.undo();
    code.undo();
    assert_eq!(code.text(), "Text()");
}

#[test]
fn commenting_toggles_the_selected_lines() {
    let mut code = loom("a\nb", 0);
    code.select(NsRange::new(0, 3));
    code.toggle_comment();
    assert_eq!(code.text(), "// a\n// b");
    code.toggle_comment();
    assert_eq!(code.text(), "a\nb");
}

const LOOM: &str = "import ui\nstate total = 1\nstate name = \"a\"\n\ncomponent Card(title, note) {\n    VStack(spacing: 5%) {\n        Text(\"\\(title) of \\(total + 1)\").color(\"#FF8800\").padding(4.5)\n        ui.card(total, $name).padding(true) // total and name\n        /* note\n           over lines */\n        Text(\"漢字 \\\"quoted\\\" 👩‍👩‍👧 e\u{301}\").font(.body)\n    }\n}\nlet שלום = [total, 1_000, .left]\n";
const PARTS: [&str; 39] = [
    "a", "total", "name", " ", "\t", "\"", "\"\"\"", "/*", "*/", "//", "\\", "\\(", "(", ")", "{", "}", ".", "$", "5%", "#", "\n", "\r\n", "\r",
    "state ", "state\n", "state a", "ui.", ";", "漢", "👩‍👩‍👧", "\u{301}", "e\u{301}", "שלום", "السلام", "1.5", "\u{2028}",
    "\n\nstate total\n\n", "Text(\"x\")\nstate b = 2\n// c\n", "x",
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

#[test]
fn changes_keep_the_lines_and_the_length_of_a_whole_pass() {
    for seed in 1..=6 {
        let mut dice = Dice(seed);
        let mut code = CodeBuffer::new(&LOOM.repeat(6), Syntax::Loom);
        for step in 0..250 {
            let before = code.units().to_vec();
            change(&mut code, &PARTS, &mut dice);
            if code.length() > 9000 {
                code.insert("", Some(NsRange::new(2000, 6000)));
            }
            if code.length() < 1500 {
                code.insert(&LOOM.repeat(2000 / LOOM.encode_utf16().count()), Some(NsRange::new(code.length() / 2, 0)));
            }
            if code.take_change().is_none() {
                assert_eq!(before, code.units(), "seed {seed} step {step}");
            }
            let mut lines = loom_code_editor::LineOffsetIndex::default();
            lines.rebuild(code.units());
            assert_eq!(code.lines().starts(), lines.starts(), "seed {seed} step {step}");
            assert_eq!(code.length(), lines.total_length());
        }
    }
}

#[test]
fn changes_keep_the_matches_of_a_whole_search() {
    for (seed, query) in ["total", "T", "e", "\"", "漢", "\n", "5%"].into_iter().enumerate() {
        let mut dice = Dice(seed as u64);
        let mut code = CodeBuffer::new(&LOOM.repeat(4), Syntax::Loom);
        let mut matches = CodeMatches::new(query, &code);
        for step in 0..150 {
            change(&mut code, &PARTS, &mut dice);
            if let Some(change) = code.take_change() {
                matches.replace(change, &code);
            }
            assert_eq!(matches.ranges(), CodeMatches::new(query, &code).ranges(), "{query} step {step}");
        }
    }
    let mut code = CodeBuffer::new(&"a".repeat(CodeMatches::LIMIT - 1), Syntax::Loom);
    let mut matches = CodeMatches::new("a", &code);
    for (range, text) in [(NsRange::new(0, 0), "aaa"), (NsRange::new(3, 1), ""), (NsRange::new(9, 7), "b")] {
        code.insert(text, Some(range));
        if let Some(change) = code.take_change() {
            matches.replace(change, &code);
        }
        assert_eq!(matches.ranges(), CodeMatches::new("a", &code).ranges());
    }
}

#[test]
fn the_selection_is_counted_in_characters() {
    let mut code = loom("a👩‍👩‍👧é\nb\u{301}c", 0);
    code.select(NsRange::new(0, code.length()));
    assert_eq!(code.selected_characters(), 0..6);
    code.select(NsRange::new(1, 8));
    assert_eq!(code.selected_characters(), 1..2);
    code.select(NsRange::new(1, 9));
    assert_eq!(code.selected_characters(), 1..3);
    code.insert("xy\nz", Some(NsRange::new(0, 1)));
    code.select(NsRange::new(0, code.length()));
    assert_eq!(code.selected_characters(), 0..9);
}
