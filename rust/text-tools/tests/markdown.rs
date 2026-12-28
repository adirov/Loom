#![allow(clippy::single_range_in_vec_init)]

use loom_text_tools::{Mark, Template, each_run, marks, needs_parsing, parse};
use std::borrow::Cow;
use std::ops::Range;

type Shown = (String, Vec<Range<usize>>, Vec<(Range<usize>, String)>);

fn parsed(text: &str) -> Shown {
    let found = parse(text, true);
    let links = found.links.into_iter().map(|link| (link.range, link.target.into_owned())).collect();
    (found.text.into_owned(), found.bold, links)
}

fn shown(text: &str, bold: &[Range<usize>], links: &[(Range<usize>, &str)]) -> Shown {
    (text.into(), bold.into(), links.iter().map(|(range, target)| (range.clone(), (*target).into())).collect())
}

#[test]
fn bold_and_links_keep_utf16_places() {
    let cases = [
        (
            "📌 **[See [e\u{301} [🐾]] now](wiki(a(b)))**[!](wiki(a(b))) [次](next)",
            shown("📌 See [e\u{301} [🐾]] now! 次", &[3..20], &[(3..21, "wiki(a(b))"), (22..23, "next")]),
        ),
        ("**a****b** **c", shown("ab c", &[0..2], &[])),
        ("*[*a](x)*[*](y)", shown("a", &[0..1], &[(0..1, "x")])),
        ("[a](<b c> 'title') [d]( e \"t\" )", shown("a d", &[], &[(0..1, "b c"), (2..3, "e")])),
        ("[a](b(c d) [e] [f(g)", shown("a [e] [f(g)", &[], &[(0..1, "b(c d")])),
    ];
    for (text, expected) in cases {
        assert_eq!(parsed(text), expected, "{text}");
    }
}

#[test]
fn escaped_and_joined_stars_stay_text() {
    let cases = [
        (r"🧮 [2\*\*3](power) is 8", shown("🧮 2**3 is 8", &[], &[(3..7, "power")])),
        (r"[a\*](x)* b", shown("a** b", &[], &[(0..2, "x")])),
        (r"[a\\**b**](x)", shown(r"a\b", &[2..3], &[(0..3, "x")])),
        (r"[C:\Users\me](file:\\server\share\)x)", shown(r"C:\Users\me", &[], &[(0..11, r"file:\server\share)x")])),
        ("**a** **\u{301}b", shown("a **\u{301}b", &[0..1], &[])),
        ("***\u{301}", shown("*\u{301}", &[], &[])),
    ];
    for (text, expected) in cases {
        assert_eq!(parsed(text), expected, "{text}");
    }
}

#[test]
fn a_single_bold_run_borrows_its_text_and_counts_utf16() {
    for (text, units) in [("**Hello \\ world!**", 14), ("**текст😀東京**", 9)] {
        let found = parse(text, true);
        assert!(matches!(found.text, Cow::Borrowed(body) if body == &text[2..text.len() - 2]));
        assert_eq!(found.bold.as_slice(), &[0..units]);
        assert!(found.links.is_empty());
        assert_eq!(parse(text, false).text, text);
    }
}

#[test]
fn text_without_marks_is_not_copied() {
    for text in ["", "plain", "2 * 3 * 4", "a [b] (c)", "**\u{301}"] {
        let found = parse(text, true);
        assert!(matches!(found.text, Cow::Borrowed(same) if same == text) && found.bold.is_empty(), "{text}");
    }
    assert!(needs_parsing("[", false) && needs_parsing("**", true) && !needs_parsing("**", false));
    assert_eq!(parse("**a** [b](c)", false).text, "**a** b");
}

#[test]
fn stars_inside_a_letter_do_not_need_parsing() {
    let needs = ["**", "***\u{903}", "**a\u{903}", "\u{600}***", "**\u{102B}"].map(|text| needs_parsing(text, true));
    assert_eq!(needs, [true; 5]);
    let needs = ["**\u{903}", "**\u{200D}", "**\u{E33}", "\u{600}**", "* *"].map(|text| needs_parsing(text, true));
    assert_eq!(needs, [false; 5]);
    assert_eq!(parse("**\u{903}", true).text, "**\u{903}");
    assert_eq!(parse("**\u{903}**", true).text, "\u{903}");
}

#[test]
fn runs_can_leave_unmatched_brackets_out() {
    let runs = |keep| {
        let mut runs = Vec::new();
        each_run("[a [b](c) d[", keep, |run, target| runs.push((run.to_owned(), target.map(str::to_owned))));
        runs
    };
    let run = |text: &str, target: Option<&str>| (text.to_owned(), target.map(str::to_owned));
    assert_eq!(runs(true), [run("[a ", None), run("b", Some("c")), run(" d[", None)]);
    assert_eq!(runs(false), [run("a ", None), run("b", Some("c")), run(" d", None)]);
}

#[test]
fn brackets_inside_code_do_not_make_links() {
    let text: Vec<u16> = "`[a](` [b](c)".encode_utf16().collect();
    let mark = Mark { open: 7, close: 9, target: 11..12, end: 12 };
    assert_eq!(marks(&text, &[0..6]), [mark]);
}

#[test]
fn templates_put_values_in_as_plain_text() {
    let mut template = Template::new("7F");
    let (name, count) = (template.insert("**Маша**"), template.insert("[3](x)"));
    let text = format!("**{name}** sent [{count} photos](open)");
    assert_eq!(template.substituted(&text), "****Маша**** sent [[3](x) photos](open)");
    let run = |text: &str, bold| (text.to_owned(), bold);
    assert_eq!(template.plain_runs(&text, false), [run("**Маша**", true), run(" sent [3](x) photos", false)]);
    assert_eq!(
        template.plain_runs(&text, true),
        [run("**Маша**", true), run(" sent ", false), run("[3](x) photos", true)]
    );
}

#[test]
fn a_template_holds_a_limited_amount() {
    let mut template = Template::new("7F");
    let first = template.insert(&"👍".repeat(199_999));
    let second = template.insert("a👍👍");
    assert_eq!(template.substituted(&second), "a\u{FFFD}");
    assert_eq!(template.insert("b"), "");
    assert_eq!(template.substituted(&(first.clone() + &first)).encode_utf16().count(), 400_000);
    let mut template = Template::new("7F");
    assert_eq!((0..300).filter(|_| !template.insert("a").is_empty()).count(), 256);
}

#[test]
fn hostile_texts_end() {
    for part in ["[", "**", "***\u{301}", "\\", "[](a(b)", "[](a\\(", "[](a \"", "[](<a", "*[*a](b)", "](", "[](a(b"] {
        let text = part.repeat(100_000);
        let found = parse(&text, true);
        assert!(found.text.len() <= text.len(), "{part}");
        assert_eq!(parse(&(text + ")"), false).bold, [], "{part}");
    }
}

#[test]
fn a_template_counts_its_marks_in_utf16_units() {
    let mut template = Template::new("ключ👍");
    let mark = template.insert("a");
    assert_eq!(template.substituted(&mark), "a");
    assert_eq!(template.substituted(&(mark.clone() + "é" + &mark)), "aéa");
}

#[test]
fn titles_stop_at_thirty_two_nested_parentheses() {
    for depth in [31, 32, 33] {
        let target = format!("a{}b{}", "(".repeat(depth), ")".repeat(depth));
        let text = format!("[x]({target} 'title')");
        let found = parse(&text, true);
        if depth <= 32 {
            assert_eq!(found.text, "x");
            assert_eq!(found.links[0].target, target);
        } else {
            assert_eq!(found.text, format!("x{} 'title')", ")".repeat(depth - 1)));
            assert_eq!(found.links[0].target, &target[..target.len() - depth]);
        }
    }
}

#[test]
fn plain_runs_share_one_output_limit_in_utf16() {
    for n in [399_998, 399_999, 400_000, 400_001] {
        let text = format!("**{}**👍", "a".repeat(n));
        let runs = Template::new("x").plain_runs(&text, false);
        assert_eq!(runs[0], ("a".repeat(n.min(400_000)), true));
        match n {
            399_998 => assert_eq!(runs[1], ("👍".into(), false)),
            399_999 => assert_eq!(runs[1], ("\u{FFFD}".into(), false)),
            _ => assert_eq!(runs.len(), 1),
        }
    }
}

#[test]
fn answers_from_swift() {
    fn decode(hex: &str) -> String {
        let bytes = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
        String::from_utf8(bytes.collect()).unwrap()
    }
    fn range(text: &str) -> Range<usize> {
        let (start, end) = text.split_once('-').unwrap();
        start.parse().unwrap()..end.parse().unwrap()
    }
    for line in include_str!("markdown.txt").lines() {
        let [bold, input, needs, text, spans, links]: [&str; 6] =
            line.split('|').collect::<Vec<_>>().try_into().unwrap();
        let (input, bold) = (decode(input), bold == "1");
        assert_eq!(needs_parsing(&input, bold), needs == "true", "{input:?}");
        let parsed = parse(&input, bold);
        assert_eq!(parsed.text, decode(text), "{input:?}");
        assert_eq!(parsed.bold, spans.split_terminator(',').map(range).collect::<Vec<_>>(), "{input:?}");
        let expected = links.split_terminator(',').map(|link| {
            let (place, target) = link.split_once('=').unwrap();
            (range(place), decode(target))
        });
        let actual = parsed.links.into_iter().map(|link| (link.range, link.target.into_owned()));
        assert_eq!(actual.collect::<Vec<_>>(), expected.collect::<Vec<_>>(), "{input:?}");
    }
}

#[test]
fn markers_follow_the_unicode_version_of_the_search() {
    use loom_text_tools::{MarkdownSearch, parse_marked};
    for (search, joins) in [(MarkdownSearch::Unicode16, false), (MarkdownSearch::Unicode17, true)] {
        let text = "**\u{1acf}a**";
        let parsed = parse_marked(text, true, search);
        assert_eq!(parsed.text, if joins { "**\u{1acf}a" } else { "\u{1acf}a" });
        let mut template = Template::with_search("x", search);
        let source = template.insert("a") + "\u{1acf}";
        assert_eq!(template.substituted(&source), if joins { &source } else { "a\u{1acf}" });
    }
}

#[test]
fn closing_stars_before_a_kannada_vowel_follow_foundation() {
    use loom_text_tools::{MarkdownSearch, parse_marked};
    let text = "**a**\u{1171e}";
    assert_eq!(parse_marked(text, true, MarkdownSearch::Unicode15).text, "a**\u{1171e}");
    assert_eq!(parse_marked(text, true, MarkdownSearch::Unicode16).text, "a\u{1171e}");

    let bold = parsed("**a**\u{cc7}");
    let link = parsed("[**](w)\u{cc7}");
    if cfg!(target_vendor = "apple") {
        assert_eq!(bold, shown("a**\u{cc7}", &[], &[]));
        assert_eq!(link, shown("**\u{cc7}", &[], &[(0..2, "w")]));
    } else {
        assert_eq!(bold, shown("a\u{cc7}", &[0..1], &[]));
        assert_eq!(link, shown("\u{cc7}", &[], &[]));
    }
}

#[test]
fn a_value_on_its_own_preserves_marker_order_and_spelling() {
    let mut template = Template::new("x");
    let first = template.insert("LMMDVALUExN1END");
    let second = template.insert("**Маша**");
    assert_eq!(template.substituted(&first), "**Маша**");
    assert_eq!(template.plain_runs(&format!("**{second}**"), false), [("**Маша**".to_owned(), true)]);
    for literal in ["LMMDVALUExN01END", "LMMDVALUExN+1END", "LMMDVALUExN2END"] {
        assert_eq!(template.substituted(literal), literal);
    }
}

#[test]
fn a_single_value_respects_the_space_left_in_the_run() {
    let mut template = Template::new("x");
    let marker = template.insert("👍");
    let text = format!("{}**{marker}**", "x".repeat(399_999));
    assert_eq!(template.plain_runs(&text, false)[1], ("\u{FFFD}".to_owned(), true));
}
