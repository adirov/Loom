mod common;

use common::units;
use loom_code_editor::{CodeEdit, CodeTyping, NsRange, Syntax};

struct Page {
    text: Vec<u16>,
    selection: NsRange,
}

impl Page {
    fn new(marked: &str) -> Self {
        let parts: Vec<&str> = marked.split('|').collect();
        let start = units(parts[0]).len();
        Self { text: units(&parts.concat()), selection: NsRange::new(start, if parts.len() > 2 { units(parts[1]).len() } else { 0 }) }
    }

    fn apply(&mut self, edit: CodeEdit) {
        if let Some(new) = &edit.text {
            let range = edit.range.unwrap_or(self.selection);
            let new = units(new);
            self.selection = NsRange::new(range.location + new.len(), 0);
            self.text.splice(range.location..range.max(), new);
        }
        if let Some(next) = edit.selection {
            self.selection = next;
        }
    }

    fn marked(&self) -> String {
        let part = |from: usize, to: usize| String::from_utf16_lossy(&self.text[from..to]);
        let selected = if self.selection.length > 0 { part(self.selection.location, self.selection.max()) + "|" } else { String::new() };
        part(0, self.selection.location) + "|" + &selected + &part(self.selection.max(), self.text.len())
    }
}

fn check(original: &str, keys: &str, expected: &str) {
    check_in(original, keys, expected, Syntax::Loom);
}

fn check_in(original: &str, keys: &str, expected: &str, syntax: Syntax) {
    let mut page = Page::new(original);
    for key in keys.chars() {
        let text = page.text.clone();
        let typing = CodeTyping::new(&text, syntax);
        let caret = page.selection.location;
        match key {
            '⌫' => page.apply(CodeEdit {
                text: Some(String::new()),
                range: Some(typing.empty_pair(caret).unwrap_or(NsRange::new(caret - 1, 1))),
                selection: None,
            }),
            '\n' => page.apply(typing.newline(caret)),
            _ => page.apply(typing.insertion(&key.to_string(), caret)),
        }
    }
    assert_eq!(page.marked(), expected, "{original:?} {keys:?}");
}

/// Typing a text of several characters one at a time, as the Swift test does with `"` three times.
fn check_text(original: &str, typed: &[&str], expected: &str) {
    let mut page = Page::new(original);
    for key in typed {
        let text = page.text.clone();
        let edit = CodeTyping::new(&text, Syntax::Loom).insertion(key, page.selection.location);
        page.apply(edit);
    }
    assert_eq!(page.marked(), expected);
}

#[test]
fn pairs_close_only_in_code_and_before_free_space() {
    check("Text|", "(\"", "Text(\"|\")");
    check("|", "[{", "[{|}]");
    check("|name", "(", "(|name");
    check("|, 2", "[", "[|], 2");
    check(r#"Text("a | b")"#, "(", r#"Text("a (| b")"#);
    check("// | x", "{", "// {| x");
    check_in("say |", "(", "say (|)", Syntax::Plain);
}

#[test]
fn typing_a_closing_character_steps_over_it_only_in_code() {
    check("Text(|)", ")", "Text()|");
    check(r#"Text("Hi|")"#, "\"", r#"Text("Hi"|)"#);
    check(r#"Text("Nice :|)")"#, ")", r#"Text("Nice :)|)")"#);
    check(r#"Text("Say \\|")"#, "\"", r#"Text("Say \\"|)"#);
    check(r#"Text("Say \|")"#, "\"", r#"Text("Say \"|")"#);
    check(r#"Text("Total: \(round(|))")"#, ")", r#"Text("Total: \(round()|)")"#);
    check_text("Text(\"\"\"hello|\"\"\")", &["\"", "\"", "\""], "Text(\"\"\"hello\"\"\"|)");
    check_in(r#"{"key":"|]"}"#, "]", r#"{"key":"]|]"}"#, Syntax::Json);
    check_in("{\"title\":\"draft\n,\"items\":[|]}", "]", "{\"title\":\"draft\n,\"items\":[]|}", Syntax::Json);
}

#[test]
fn a_closing_bracket_on_a_blank_line_loses_one_indent() {
    check("VStack {\n        |", "}", "VStack {\n    }|");
    check("VStack {\n  |", "}", "VStack {\n}|");
    check("VStack { a |", "}", "VStack { a }|");
    check("Text(\"\"\"\r\n    |\n\"\"\")", "}", "Text(\"\"\"\r\n    }|\n\"\"\")");
}

#[test]
fn delete_takes_an_empty_pair_in_code() {
    check("Text(|)", "⌫", "Text|");
    check(r#"Text("|")"#, "⌫", "Text(|)");
    check(r#"Text("Sizes (|)")"#, "⌫", r#"Text("Sizes |)")"#);
    check("/* x (|) */", "⌫", "/* x |) */");
    check("Text(\"|\"\"raw\"\"\")", "⌫", "Text(|\"\"raw\"\"\")");
    check_in("https://example.test (|)", "⌫", "https://example.test |", Syntax::Plain);
    assert_eq!(CodeTyping::new(&[], Syntax::Loom).empty_pair(0), None);
    assert_eq!(CodeTyping::new(&units("(]"), Syntax::Loom).empty_pair(1), None);
}

#[test]
fn return_keeps_the_indent_and_the_line_ending_and_opens_brackets() {
    check("  VStack {|}\r\nText()", "\n", "  VStack {\r\n      |\r\n  }\r\nText()");
    check("\tText()|", "\n", "\tText()\n\t|");
    check("VStack {|", "\n", "VStack {\n    |");
    check("Text(\"🌿\")\r\n  Text()|", "\n", "Text(\"🌿\")\r\n  Text()\r\n  |");
    check("Text()\r\nVStack {|}\n", "\n", "Text()\r\nVStack {\n    |\n}\n");
    check("  /* (|) */", "\n", "  /* (\n  |) */");
}

fn comment(original: &str) -> String {
    let mut page = Page::new(original);
    let edit = CodeTyping::new(&page.text.clone(), Syntax::Loom).comment_toggle(page.selection);
    page.apply(edit);
    page.marked()
}

#[test]
fn comments_keep_indents_blank_lines_and_endings() {
    for ending in ["\n", "\r\n", "\r"] {
        let block = ["  Text(\"🐈\")", "  ", "    Divider()", ""].join(ending);
        let commented = ["  // Text(\"🐈\")", "  ", "  //   Divider()", ""].join(ending);
        assert_eq!(comment(&format!("|{block}|next")), format!("|{commented}|next"));
        assert_eq!(comment(&format!("|{commented}|next")), format!("|{block}|next"));
    }
    assert_eq!(comment("a\n|// b\nc|"), "a\n|// // b\n// c|");
    assert_eq!(comment("a\n//b|"), "a\n|b|");
}

fn imported(original: &str) -> String {
    let mut page = Page::new(original);
    let edit = CodeTyping::new(&page.text.clone(), Syntax::Loom).library_import("Kit", page.selection);
    page.apply(edit);
    page.marked()
}

#[test]
fn an_import_goes_after_the_last_import_of_the_header() {
    assert_eq!(imported("|"), "import Kit\n|");
    assert_eq!(imported("Text(|)"), "import Kit\nText(|)");
    assert_eq!(imported("// top\nimport A\n\nimport B\nText(|)\nimport C"), "// top\nimport A\n\nimport B\nimport Kit\nText(|)\nimport C");
    assert_eq!(imported("import A\r\nText(|)"), "import A\r\nimport Kit\r\nText(|)");
    assert_eq!(imported("import A|"), "import A\nimport Kit\n|");
    assert_eq!(imported("import Kit|"), "import Kit\n|");
    assert_eq!(imported("imp|ort A\nText()"), "imp|ort A\nimport Kit\nText()");
    assert_eq!(imported("import Kit // sizes\nText(|)"), "import Kit // sizes\nText(|)");
    assert_eq!(imported("import A\r\nimport\tKit // sizes|"), "import A\r\nimport\tKit // sizes\r\n|");
    assert_eq!(imported("/*\nimport Kit\n*/\nText(|)"), "import Kit\n/*\nimport Kit\n*/\nText(|)");
    assert_eq!(
        imported("let example = \"\"\"\nimport Kit\n\"\"\"\nText(|)"),
        "import Kit\nlet example = \"\"\"\nimport Kit\n\"\"\"\nText(|)"
    );
    assert_eq!(imported("import A /* other\n library */\nText(|)"), "import Kit\nimport A /* other\n library */\nText(|)");
    assert_eq!(imported("import A\n|import Kit\nText()|"), "import A\nimport Kit\n|import Kit\nText()|");
}

#[test]
fn the_caret_goes_to_the_first_place_to_fill_in() {
    let cases: [(&str, Option<usize>); 6] = [
        (r#"Text("")"#, Some(6)),
        ("Slider(value: 1)", Some(14)),
        ("Divider()", Some(8)),
        ("VStack {  }", Some(9)),
        ("Text", None),
        (r#"Image(name: "")"#, Some(12)),
    ];
    for (snippet, expected) in cases {
        assert_eq!(CodeTyping::caret_in_inserted(snippet), expected, "{snippet}");
    }
}

fn matching(source: &str, caret: usize, ignoring: &[usize]) -> Option<[usize; 2]> {
    CodeTyping::new(&units(source), Syntax::Loom).matching_brackets(caret, |at| ignoring.contains(&at)).map(|(a, b)| [a, b])
}

#[test]
fn brackets_match_both_ways_and_skip_ignored_ones() {
    let source = "VStack { HStack([1, 2]) }";
    for (caret, expected) in [(7, Some([7, 24])), (25, Some([7, 24])), (16, Some([15, 22])), (17, Some([16, 21])), (0, None)] {
        assert_eq!(matching(source, caret, &[]), expected, "{caret}");
    }
    assert_eq!(matching("(((", 0, &[]), None);
    assert_eq!(matching("())", 0, &[1]), Some([0, 2]));
    assert_eq!(matching("())", 3, &[1]), Some([0, 2]));
    assert_eq!(matching("())", 1, &[0, 1]), None);
}

#[test]
fn the_bracket_search_stops_at_the_same_distance_both_ways() {
    for distance in 4095..=4097 {
        let source = format!("{{🌿{}}}", " ".repeat(distance - 3));
        for caret in [0, distance + 1] {
            let expected = (distance <= 4096).then_some([0, distance]);
            assert_eq!(matching(&source, caret, &[]), expected, "{distance} {caret}");
        }
    }
}

#[test]
fn an_import_is_found_in_a_document_that_is_not_finished() {
    let imports = |source: &str, library| {
        let source: Vec<u16> = source.encode_utf16().collect();
        CodeTyping::new(&source, Syntax::Loom).imports(library, NsRange::new(0, 0))
    };
    assert!(imports("Text(\"open\nimport ui\n", "ui"));
    assert!(imports("}/* import kit */\n[\nimport ui", "ui"));
    assert!(!imports("#import\tui\n/* import kit\n[", "kit"));
    assert!(!imports("import\"[state a = 1\nimport ui)(", "ui"));
    assert!(!imports("state import ui\n", "ui"));
    assert!(!imports("import kit from \"kit.loom\"\ncomponent A { import ui }", "ui"));
}
