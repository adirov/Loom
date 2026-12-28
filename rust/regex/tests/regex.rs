use loom_regex::{Cache, Filter, INPUT_LIMIT, Program, evaluation_cost, extract, find_all, matches, problem};

const TRIM: &str = r"[\p{L}\p{M}\p{N}]((.|\n|\r)*[\p{L}\p{M}\p{N}])?";

fn all<'a>(text: &'a str, pattern: &str) -> Vec<&'a str> {
    find_all(text, pattern, 64, 0).unwrap()
}

#[test]
fn letter_lookup_agrees_with_the_pattern_for_every_scalar() {
    let letters = Program::new(r"\p{L}", None).unwrap();
    for c in '\0'..=char::MAX {
        assert_eq!(letters.matches(c.encode_utf8(&mut [0; 4])), Some(loom_regex::is_letter(c)), "{c:?}");
    }
}

#[test]
fn matches_anywhere_in_the_text() {
    for (text, pattern, expected) in [
        ("say hello", "hello", true),
        ("say hello", "^hello", false),
        ("tab\tend", r"\s", true),
        ("abc", "a{2}", false),
        ("aab", "^a{2}b$", true),
        ("#12ABEF", "^#[0-9A-F]{6}$", true),
        ("name@example.com", r"^[^@\s]+@[a-z.]+$", true),
        ("a\nb", "a.b", false),
        ("a\nb", r"a\nb", true),
        ("", "", true),
        ("x", "(a|b)*c?x$", true),
        ("catalog", r"\bcat\b", false),
        ("a cat.", r"\bcat\b", true),
        ("catalog", r"\Bal\B", true),
        ("ba", "b+a$", true),
        ("bab", "b+a$", false),
    ] {
        assert_eq!(matches(text, pattern), Some(expected), "{pattern} on {text}");
    }
}

#[test]
fn finds_the_first_and_longest_repetition() {
    assert_eq!(all("a1 b22 c333", r"\d+"), ["1", "22", "333"]);
    assert_eq!(all("aaa", "a*"), ["aaa", ""]);
    assert_eq!(all("ab", "x*"), ["", "", ""]);
    assert_eq!(all("abcd", "ab|abcd"), ["ab"]);
    assert_eq!(all("aaaaa", "a{2,3}"), ["aaa", "aa"]);
    assert_eq!(all("one, two", TRIM), ["one, two"]);
    assert_eq!(extract("  two words  ", TRIM, 0), Some("two words"));
}

#[test]
fn returns_the_requested_group() {
    assert_eq!(extract("key=value; k2=v2", r"(\w+)=(\w+)", 2), Some("value"));
    assert_eq!(find_all("key=value; k2=v2", r"(\w+)=(\w+)", 32, 2), Some(vec!["value", "v2"]));
    assert_eq!(extract("aab", "(a)*b", 1), Some("a"));
    assert_eq!(extract("bx", "(x)*", 1), None);
    assert_eq!(find_all("bx", "(x)*", 32, 1), Some(vec!["x"]));
    assert_eq!(extract("abc", "(a|b*)*c", 1), Some(""));
    assert_eq!(find_all("aXbX", "(a)X|bX", 32, 1), Some(vec!["a"]));
    assert_eq!(find_all("ab", "(a)b", 32, 2), Some(vec![]));
    for (pattern, group, parts) in [
        ("[a-z]+(@)[a-z]+", 1, ["@", "@"]),
        ("[a-z]+(@)([a-z]*)", 1, ["@", "@"]),
        ("[a-z]+(@)([a-z]*)", 2, ["cd", "gh"]),
        ("([a-z]+)@[a-z]*", 1, ["ab", "ef"]),
    ] {
        assert_eq!(find_all("ab@cd @ ef@gh", pattern, 32, group), Some(parts.to_vec()), "{pattern}");
    }
}

#[test]
fn reads_whole_characters() {
    assert_eq!(all("Привет, мир! e\u{301}te\u{301}", r"[\p{L}\p{M}]+"), ["Привет", "мир", "e\u{301}te\u{301}"]);
    assert_eq!(all("😀😎🙂", "."), ["😀", "😎", "🙂"]);
    assert_eq!(all("a😀b", r"\P{L}"), ["😀"]);
    assert_eq!(all("ё٣²", r"\p{N}"), ["٣", "²"]);
    assert_eq!(all("жук", "[а-ж]"), ["ж"]);
    assert_eq!(all("жук", r"\w"), [""; 0]);
    assert_eq!(matches("👨\u{200d}👩", "^..$"), Some(false));
    assert_eq!(matches("👨\u{200d}👩", "^...$"), Some(true));
}

#[test]
fn refuses_what_is_over_a_limit() {
    let long = "a".repeat(INPUT_LIMIT);
    assert_eq!(matches("a", &"a".repeat(128)), Some(false));
    assert_eq!(matches("a", &"a".repeat(129)), None);
    assert_eq!(matches(&long, "a"), Some(true));
    assert_eq!(matches(&(long.clone() + "a"), "a"), None);
    assert_eq!(matches(&long, &"a".repeat(14)), Some(true));
    assert_eq!(matches(&long, &"a".repeat(15)), None);
    assert_eq!(matches("a", "a{128}"), Some(false));
    assert_eq!(matches("a", "a{129}"), None);
    assert_eq!(matches(&"a".repeat(507), "a{128}"), Some(true));
    assert_eq!(matches(&"a".repeat(508), "a{128}"), None);
    assert_eq!(matches("a", &("(".repeat(16) + "a" + &")".repeat(16))), Some(true));
    assert_eq!(matches("a", &("(".repeat(17) + "a" + &")".repeat(17))), None);
}

#[test]
fn refuses_groups_and_matches_over_the_limit() {
    let nine = "(a)".repeat(9);
    assert_eq!(extract("aaaaaaaaa", &nine, 8), Some("a"));
    for group in [-1, 9, i64::MAX, i64::MIN] {
        assert_eq!(extract("aaaaaaaaa", &nine, group), None);
        assert_eq!(find_all("aaaaaaaaa", &nine, 1, group), None);
    }
    for (limit, count) in [(i64::MIN, 1), (0, 1), (63, 63), (64, 64), (65, 64), (i64::MAX, 64)] {
        assert_eq!(find_all(&"a".repeat(100), "a", limit, 0).unwrap().len(), count);
    }
}

#[test]
fn stops_when_the_work_is_used_up() {
    let long = "a".repeat(INPUT_LIMIT);
    for (text, pattern, count) in
        [(&long[..], "a*b|a", 6), (&long, "(a*b)|a", 7), (&long, "(a?)*b|a", 3), (&long[..300], "(a?)*b|a", 25)]
    {
        assert_eq!(all(text, pattern).len(), count, "{pattern}");
    }
    assert_eq!(all(&(long[..4000].to_string() + "b"), "(a*)*b").len(), 1);
    let wide = "中".repeat(200) + &"ab".repeat(300);
    assert_eq!(all(&wide, "([\0-Ж]*x中)|[\0-Ж]").len(), 36);
    assert_eq!(all(&"é".repeat(150), &"^".repeat(128)), [""]);
    let entered = ["(b?)*".repeat(6), "()+".repeat(20), "c|a".to_string()].concat();
    assert_eq!(all(&long[..696], &entered).len(), 37);
}

#[test]
fn counts_the_cost_of_the_expanded_pattern() {
    assert_eq!(evaluation_cost(7, "^#[0-9A-F]{6}$"), 8 * 52);
    assert_eq!(evaluation_cost(7, "abc"), 32);
    assert_eq!(evaluation_cost(7, "a{2"), 32);
    assert_eq!(evaluation_cost(4096, &"a".repeat(15)), 0);
    assert_eq!(evaluation_cost(4097, "a"), 0);
    assert_eq!(evaluation_cost(1, &"a".repeat(129)), 0);
}

#[test]
fn says_what_is_wrong_with_a_pattern() {
    for (pattern, expected) in [
        ("a+?", "a lazy repetition is not supported (character 3)"),
        ("a++", "a possessive repetition is not supported (character 3)"),
        ("a{2}{3}", "two repetitions in a row are not supported (character 5)"),
        ("*a", "* has nothing to repeat (character 1)"),
        ("a{x}", r"a count is written {2}, {2,} or {2,5}, and a { as text \\{ (character 2)"),
        ("a}", r"a } as text is written \\} (character 2)"),
        ("(?=a)", "looking ahead is not supported (character 1)"),
        ("(?i)a", "flags such as (?i) are not supported (character 1)"),
        ("(?:a)", "groups without a capture (?:…) are not supported, write (…) (character 1)"),
        ("é(a", "a ( has no ) (character 2)"),
        ("a)", "a ) has no ( (character 2)"),
        ("[]", r"a class needs a character, and a ] in it is written \\] (character 1)"),
        ("[b-a]", "a range in a class goes from a lower to a higher character (character 4)"),
        ("[a", "a [ has no ] (character 1)"),
        (r"[\D]", r"\\D is not supported in a class, for any character write (.|\\n|\\r) (character 2)"),
        (r"\p{Lu}", r"only \\p{L}, \\p{M} and \\p{N} are supported (character 1)"),
        (r"(a)\1", r"references such as \\1 are not supported (character 4)"),
        (r"\q", r"\\q is not supported (character 1)"),
        (r"\é", "é needs no backslash (character 1)"),
        (r"a\", "a backslash at the end stands for nothing (character 2)"),
        ("a{129}", r"a count is written {2}, {2,} or {2,5}, and a { as text \\{ (character 2)"),
        ("(ab){64}", "its counts make it longer than 128 bytes"),
    ] {
        assert_eq!(problem(pattern).as_deref(), Some(expected), "{pattern}");
        assert_eq!(matches("a", pattern), None, "{pattern}");
    }
    assert_eq!(problem(&"a".repeat(129)).as_deref(), Some("it is longer than 128 bytes"));
    assert_eq!(problem(TRIM), None);
}

#[test]
fn a_cache_changes_no_result() {
    let cache = Cache::default();
    for _ in 0..2 {
        for index in 0..200 {
            let (text, pattern) = (format!("x{index}y"), format!("{index}(y)"));
            assert_eq!(cache.matches(&text, &pattern), Some(true));
            assert_eq!(cache.extract(&text, &pattern, 0), Some(&text[1..]));
            assert_eq!(cache.find_all(&text, &pattern, 9, 1), Some(vec!["y"]));
            assert_eq!(cache.matches(&text, "("), None);
        }
    }
}

#[test]
fn a_program_gives_the_same_results_as_its_pattern() {
    for pattern in ["(a|b*)*c", "([0-9]+)-x", "a(b)?|c", "a{100}"] {
        for text in ["", "abac", "12-x 3-x", "ca", &"ab".repeat(400), &"a".repeat(INPUT_LIMIT + 1)] {
            for group in [None, Some(0), Some(1), Some(2)] {
                let program = Program::new(pattern, group).unwrap();
                assert_eq!(program.matches(text), matches(text, pattern), "{pattern} {group:?}");
                assert_eq!(program.extract(text), extract(text, pattern, group.unwrap_or(9)), "{pattern} {group:?}");
                if let Some(group) = group {
                    assert_eq!(program.find_all(text, 64), find_all(text, pattern, 64, group), "{pattern} {group}");
                }
            }
        }
    }
    for (pattern, group) in [("(", None), ("a", Some(9)), ("a", Some(-1)), (&"a".repeat(129), None)] {
        assert!(Program::new(pattern, group).is_none(), "{pattern} {group:?}");
    }
}

#[test]
fn a_kept_pattern_finds_a_word_anywhere_in_a_long_text() {
    let cache = Cache::default();
    for (word, other) in [("cat", "cap"), ("café", "cafe"), ("x12", "x1y")] {
        let pattern = format!(r"\b({word}|bird[0-9]+)(\B|$|[^a-z0-9])");
        for at in (0..600).step_by(7) {
            let text =
                |word: &str| format!("{} {word} {}", "bé ".repeat(at / 4) + &"-".repeat(at % 4), "dog ".repeat(200));
            assert_eq!(cache.matches(&text(word), &pattern), Some(true), "{word} at {at}");
            assert_eq!(cache.matches(&text(other), &pattern), Some(false), "{other} at {at}");
        }
    }
}

#[test]
fn a_kept_pattern_with_too_many_states_stays_right() {
    let cache = Cache::default();
    let mut seed = 1u32;
    for length in 300..340 {
        let text: String = (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                if seed >> 16 & 1 == 0 { 'a' } else { 'b' }
            })
            .collect();
        let expected = text.as_bytes()[length - 10] == b'a';
        assert_eq!(cache.matches(&text, "(a|x)[ab]{9}$"), Some(expected), "{length}");
    }
}

#[test]
fn a_needed_letter_is_found_anywhere_in_the_text() {
    let cache = Cache::default();
    for (pattern, part) in [
        ("(.+)@(.+)", "@"),
        ("^(.+)@(.+)$", "@"),
        ("((a|b)*x{2,}|c)?(.+)(@|@)[0-9](.*)", "@7"),
        ("(.+)[0-9](.+)", "5"),
        ("(.+)[Жa](.+)", "Ж"),
        ("(.+)((.|x)*y)*#+(.+)", "#"),
    ] {
        for length in [20, 23, 24, 63, 64, 65, 127, 128, 200] {
            let none = "é".repeat(length / 2) + &"-".repeat(length % 2);
            assert_eq!(cache.matches(&none, pattern), Some(false), "{pattern} in {length}");
            assert_eq!(cache.find_all(&none, pattern, 64, 0), Some(vec![]), "{pattern} in {length}");
            assert_eq!(cache.extract(&none, pattern, 0), None, "{pattern} in {length}");
            for at in 1..length / 2 {
                let text = format!("{}{part}{}", "é".repeat(at), "é".repeat(length / 2 - at));
                assert_eq!(cache.matches(&text, pattern), Some(true), "{pattern} at {at} of {length}");
                assert_eq!(cache.find_all(&text, pattern, 64, 0), Some(vec![&text[..]]), "{pattern} at {at}");
            }
        }
    }
    let long = "-".repeat(100);
    for pattern in ["(@|-)+", "(@)?(-|x)+", "(@*-|x)+", "(@{0,3}-)+", "(@{0}-)+"] {
        assert_eq!(all(&long, pattern), [&long[..]], "{pattern}");
    }
}

#[test]
fn a_word_of_any_alphabet_is_found_anywhere() {
    let pattern = "(ёж|߿|ࠀ|中文|\u{ffff}|😀|[\u{e000}-\u{e0ff}]|zoo)+";
    for word in ["ёж", "߿", "ࠀ", "中文", "\u{ffff}", "😀", "\u{e000}", "\u{e0ff}", "zoo"] {
        for other in ["жо", "ߏ", "ࡀ", "文字", "\u{fffe}", "😁", "\u{d7ff}\u{e100}", "oz", "\u{80}\u{10ffff}"] {
            let text = format!("{}{word}{other}", other.repeat(9));
            assert_eq!(all(&text, pattern), [word], "{word} after {other}");
            assert_eq!(matches(&text, pattern), Some(true), "{word} after {other}");
            assert_eq!(matches(&other.repeat(9), pattern), Some(false), "{other}");
        }
    }
    for (pattern, word) in [(r"(\p{N}я|Ж2|zoo)+", "٣я"), ("([^Ж]2|Ж1|zoo)+", "中2"), ("([а-яa]+Z|Ж1)", "ёяaZ")]
    {
        assert_eq!(all(&format!("ЖЖ {word}"), pattern), [word.trim_start_matches('ё')], "{pattern}");
    }
}

#[test]
fn a_filter_reads_the_whole_text() {
    let digits = Filter::new("[0-9]").unwrap();
    assert!(digits.matches(&"0123456789".repeat(400)) && digits.matches(""));
    assert!(!digits.matches("12a4") && !digits.matches("1234٣"));
    let pairs = Filter::new("ab|c").unwrap();
    assert!(pairs.matches("abcab") && !pairs.matches("aba"));
    assert!(digits.admits(INPUT_LIMIT) && !digits.admits(INPUT_LIMIT + 1));
    assert!(Filter::new("[").is_none());
}

#[test]
fn empty_loop_patterns_match_across_bitset_and_map_paths() {
    let cache = Cache::default();
    let long = format!("{}c", "ab".repeat(1000));
    assert_eq!(cache.extract(&long, "(a|b*)*c", 0), Some(long.as_str()));
    assert_eq!(cache.extract(&"ab".repeat(1000), "(a|b*)*c", 0), None);
    assert_eq!(cache.find_all("abcbacbbc", "(a|b*)*c", 64, 0), Some(vec!["abc", "bac", "bbc"]));
    assert_eq!(cache.find_all("aabb", "((a*)b)*", 64, 2), Some(vec![""]));
    assert_eq!(cache.extract("abbc", "((a|b*)*)(c)", 1), Some("abb"));
    assert_eq!(cache.extract("abbc", "((a|b*)*)(c)", 3), Some("c"));
    let many_loops = format!("{}(b?)*c|d", "a*".repeat(17));
    assert_eq!(cache.extract("xxdxc", &many_loops, 0), Some("d"));
    assert_eq!(cache.extract("aaabbbc", &many_loops, 0), Some("aaabbbc"));
    assert_eq!(cache.find_all("dxdabbc", &many_loops, 64, 0), Some(vec!["d", "d", "abbc"]));
    assert_eq!(cache.extract("xxxx", &many_loops, 0), None);
    let wide_loops = format!("{}(b?)*c", "a*".repeat(10));
    let wide_text = format!("{}abbc", "x".repeat(400));
    assert_eq!(cache.extract(&wide_text, &wide_loops, 0), Some("abbc"));
    assert_eq!(cache.extract(&"x".repeat(400), &wide_loops, 0), None);
}
