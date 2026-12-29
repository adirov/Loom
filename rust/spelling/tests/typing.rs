use loom_spelling::{QuoteMarks, Script, Substitution, dashes, quotes};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

struct Marks([Vec<u16>; 4]);

impl Marks {
    fn new(marks: &str) -> Self {
        let mut marks = marks.chars().map(|mark| units(&mark.to_string()));
        Self([(); 4].map(|_| marks.next().unwrap()))
    }

    fn marks(&self) -> QuoteMarks<'_> {
        let [open, close, inner_open, inner_close] = &self.0;
        QuoteMarks { open, close, inner_open, inner_close }
    }
}

fn changed(letters: &[u16], language: &str, quote: bool, dash: bool) -> Vec<(usize, usize, Vec<u16>)> {
    let (english, russian, german, hebrew) = (Marks::new("“”‘’"), Marks::new("«»„“"), Marks::new("„“‚‘"), Marks::new("”“’‘"));
    let marks = |script: Option<Script>| match (script, language) {
        (Some(Script::Cyrillic), _) | (None, "ru") => russian.marks(),
        (Some(Script::Hebrew), _) => hebrew.marks(),
        (Some(Script::Latin) | None, "de") => german.marks(),
        _ => english.marks(),
    };
    let mut found: Vec<Substitution> = if quote { quotes(letters, marks) } else { Vec::new() };
    if dash {
        found.extend(dashes(letters));
    }
    found.iter().map(|change| (change.location, change.length, change.replacement.to_vec())).collect()
}

fn applied(text: &str, language: &str, quote: bool, dash: bool) -> String {
    let mut letters = units(text);
    let mut found = changed(&letters, language, quote, dash);
    found.sort_by_key(|change| std::cmp::Reverse(change.0));
    for (location, length, replacement) in found {
        letters.splice(location..location + length, replacement);
    }
    String::from_utf16(&letters).unwrap()
}

#[test]
fn quotes_open_and_close() {
    for (text, wanted) in [
        ("\"Yes,\" they said (\"now\").", "“Yes,” they said (“now”)."),
        ("\"The word 'yes' is short\"", "“The word ‘yes’ is short”"),
        ("It's the dogs' dinner, don't", "It’s the dogs’ dinner, don’t"),
        ("\"She said \"hi\" to me\"", "“She said “hi” to me”"),
        ("\"rock 'n roll\" and \"jazz\"", "“rock ‘n roll” and “jazz”"),
        ("\"one\"\n\"two\"", "“one”\n“two”"),
        ("👍 \"👍\"", "👍 “👍”"),
        ("\"", "“"),
        ("a\"", "a”"),
        ("", ""),
        ("no marks", "no marks"),
    ] {
        assert_eq!(applied(text, "en", true, false), wanted, "{text}");
    }
}

#[test]
fn quotes_follow_the_script_of_the_text() {
    assert_eq!(applied("Он сказал \"да\"", "en", true, false), "Он сказал «да»");
    assert_eq!(applied("«Фильм \"Дом\"»", "ru", true, false), "«Фильм „Дом“»");
    assert_eq!(applied("\"Фильм \"Дом\" и 'Лес'\", \"да\"", "ru", true, false), "«Фильм „Дом“ и „Лес“», «да»");
    assert_eq!(applied("Sie sagt \"ja 'nein' ja\"", "de", true, false), "Sie sagt „ja ‚nein‘ ja“");
    assert_eq!(applied("She says \"yes\"", "ru", true, false), "She says “yes”");
}

#[test]
fn measures_and_hebrew_abbreviations_stay() {
    for text in ["It is 6'2\" tall", "a 27\" screen", "צה\"ל", "abc צה\"ל def"] {
        assert_eq!(applied(text, "en", true, false), text);
    }
}

#[test]
fn places_count_utf16_units_after_emoji_and_composed_letters() {
    let letters = units("👍🏽 e\u{301} \"x\"");
    let found = changed(&letters, "en", true, false);
    assert_eq!(found, [(8, 1, units("“")), (10, 1, units("”"))]);
    let dash = units("👍--👍");
    assert_eq!(changed(&dash, "en", false, true), [(2, 2, units("—"))]);
}

#[test]
fn two_hyphens_become_a_dash() {
    assert_eq!(applied("wait--what", "en", false, true), "wait—what");
    assert_eq!(applied("wait -- what", "en", false, true), "wait — what");
    assert_eq!(applied("שלום--abc", "en", false, true), "שלום—abc");
    for text in ["git log --oneline", "--help", "-- \nBob", "a --> b", "<!-- a", "a --- b", "-----", "a -", "one\n-- two", "a--", "", "--"] {
        assert_eq!(applied(text, "en", false, true), text, "{text}");
    }
}

#[test]
fn both_kinds_are_found_in_one_pass_quotes_first() {
    let letters = units("\"a\" -- \"b\"");
    let found = changed(&letters, "en", true, true);
    assert_eq!(found.iter().map(|change| change.0).collect::<Vec<_>>(), [0, 2, 7, 9, 4]);
}
