use loom_strings::{canonical, equal, less, order, precedence};
use std::cmp::Ordering;

const NEW_IN_SWIFT_6_4: [u32; 34] = [
    0x1ACF, 0x1AD0, 0x1AD1, 0x1AD2, 0x1AD3, 0x1AD4, 0x1AD5, 0x1AD6, 0x1AD7, 0x1AD8, 0x1AD9, 0x1ADA, 0x1ADB, 0x1ADC,
    0x1ADD, 0x1AE0, 0x1AE1, 0x1AE2, 0x1AE3, 0x1AE4, 0x1AE5, 0x1AE6, 0x1AE7, 0x1AE8, 0x1AE9, 0x1AEA, 0x1AEB, 0x10EFA,
    0x10EFB, 0x1E6E3, 0x1E6E6, 0x1E6EE, 0x1E6EF, 0x1E6F5,
];

fn check(a: &str, b: &str, same: bool, before: bool, after: bool) {
    assert_eq!((equal(a, b), less(a, b), less(b, a)), (same, before, after), "{a:?} {b:?}");
    assert_eq!(canonical(a) == canonical(b), same, "{a:?} {b:?}");
    let expected = (before, after);
    let found = precedence(a, b);
    assert_eq!((found.is_lt(), found.is_gt()), expected, "{a:?} {b:?}");
}

#[test]
fn mac_file_names_decompose_and_order_marks_but_keep_the_excluded_symbols() {
    let name = "Café/한/à\u{316}Å≠神\u{105c9}\u{2f804}.loom";
    let shown = "Cafe\u{301}/\u{1112}\u{1161}\u{11ab}/a\u{316}\u{300}Å≠神\u{105c9}\u{2f804}.loom";
    assert_eq!(loom_strings::macos_file_name(name), shown);
    assert_eq!(loom_strings::macos_file_name(shown), shown);
    assert_eq!(loom_strings::macos_file_name("á\u{20d3}"), "a\u{20d3}\u{301}");
}

#[test]
fn equality_of_views_into_one_text() {
    let text = format!("{}e\u{301}\u{e9}", "x".repeat(128));
    let (prefix, tail) = text.split_at(128);
    assert!(equal(prefix, &text[..128]));
    assert!(equal(tail, &text[128..]));
    for shorter in [&text[..0], prefix, &text[..129]] {
        assert!(!equal(shorter, &text));
        assert!(!equal(&text, shorter));
    }
    assert!(equal(&tail[..3], &tail[3..]));
    assert!(!equal(&prefix[..2], &tail[3..]));
}

#[test]
fn equality_at_the_first_different_byte() {
    for prefix in ["", "1234567", "12345678", "字"] {
        let same = |a: &str, b: &str| equal(&format!("{prefix}{a}"), &format!("{prefix}{b}"));
        assert!(!same("e\u{301}", "f\u{301}"));
        assert!(!same("\r\n", "\n\r"));
        assert!(same("e\u{301}", "\u{e9}"));
        assert!(same("\u{212a}", "K"));
        assert!(same("\u{301}\u{323}e", "\u{323}\u{301}e"));
    }
}

#[test]
fn both_forms_of_a_letter_are_one() {
    for (a, b) in [
        ("\u{e9}", "e\u{301}"),
        ("\u{439}", "\u{438}\u{306}"),
        ("\u{ac01}", "\u{1100}\u{1161}\u{11a8}"),
        ("\u{ac01}", "\u{ac00}\u{11a8}"),
        ("\u{212b}", "A\u{30a}"),
        ("q\u{307}\u{323}", "q\u{323}\u{307}"),
        ("\u{1e69}", "s\u{307}\u{323}"),
    ] {
        check(a, b, true, false, false);
    }
    check("\u{fb01}", "fi", false, false, true);
    check("e\u{301}", "f", false, false, true);
    check("e", "e\u{301}", false, true, false);
}

#[test]
fn text_that_is_already_composed_is_borrowed() {
    for text in ["", "walk", "caf\u{e9}", "\u{439}\u{43e}\u{434}", "\u{6839}\u{ac00}"] {
        assert!(matches!(canonical(text), std::borrow::Cow::Borrowed(_)));
    }
    assert_eq!(canonical("cafe\u{301}"), "caf\u{e9}");
}

#[test]
fn marks_that_unicode_17_added_are_reordered_as_in_swift_6_4_and_not_as_in_6_2() {
    for mark in NEW_IN_SWIFT_6_4.map(|value| char::from_u32(value).unwrap()) {
        check(&format!("a{mark}\u{334}"), &format!("a\u{334}{mark}"), true, false, false);
    }
}

#[test]
fn a_text_that_begins_with_the_other_is_ordered_by_its_bytes_as_in_swift() {
    check("A\u{300}", "\u{c0}a", false, false, false);
    check("A\u{300}", "\u{c0}ab", false, true, false);
    check("A\u{300}b", "\u{c0}", false, false, true);
}

#[test]
fn three_tibetan_vowels_keep_the_marks_before_them_as_in_swift() {
    check("\u{fb1}\u{f81}", "\u{fb1}\u{f71}\u{f80}", true, false, false);
    check("\u{f80}\u{f81}", "\u{f71}\u{f80}\u{f80}", false, false, true);
}

#[test]
fn a_letter_that_begins_with_a_joining_part_joins_the_letter_before() {
    check("\u{113c2}\u{113c5}", "\u{113c5}\u{113c2}", true, false, false);
}

#[test]
fn a_long_row_of_marks_takes_no_quadratic_time() {
    let marks = |a: &str, b: &str| format!("a{}{}", a.repeat(500_000), b.repeat(500_000));
    assert!(equal(&marks("\u{301}", "\u{323}"), &marks("\u{323}", "\u{301}")));
}

#[test]
fn less_goes_in_a_ring_as_in_swift_and_order_does_not() {
    let ring = ["\u{ac00}b", "\u{1100}\u{1161}", "\u{1100}\u{1161}a"];
    for i in 0..3 {
        check(ring[i], ring[(i + 1) % 3], false, true, false);
    }
    let mut sorted = ring;
    sorted.sort_by(|a, b| order(a, b));
    assert_eq!(sorted, [ring[1], ring[2], ring[0]]);
}

#[test]
fn order_sorts_a_thousand_texts_in_both_forms() {
    let letters = ["\u{ac00}", "\u{1100}\u{1161}", "\u{e9}", "e\u{301}", "a", "b"];
    let mut state = 3947_u32;
    let mut letter = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        letters[(state >> 16) as usize % letters.len()]
    };
    let texts: Vec<String> = (0..1000).map(|i| (0..1 + i % 4).map(|_| letter()).collect()).collect();
    let (mut stable, mut unstable) = (texts.clone(), texts);
    stable.sort_by(|a, b| order(a, b));
    unstable.sort_unstable_by(|a, b| order(a, b));
    for (a, b) in stable.iter().zip(&unstable) {
        assert!(equal(a, b));
    }
    for pair in stable.windows(2) {
        assert!(canonical(&pair[0]) <= canonical(&pair[1]));
        assert_eq!(order(&pair[0], &pair[1]) == Ordering::Equal, equal(&pair[0], &pair[1]));
    }
}

#[test]
fn only_korean_parts_inside_the_limits_join() {
    for (parts, whole) in [
        ("\u{1100}\u{1161}\u{11a8}", "\u{ac01}"),
        ("\u{1112}\u{1175}", "\u{d788}"),
        ("\u{1112}\u{1175}\u{11c2}", "\u{d7a3}"),
        ("\u{d788}\u{11c2}", "\u{d7a3}"),
    ] {
        assert_eq!(canonical(parts), whole);
    }
    for apart in [
        "\u{10ff}\u{1161}",
        "\u{1113}\u{1161}",
        "\u{1100}\u{1160}",
        "\u{1100}\u{1176}",
        "\u{ac00}\u{11a7}",
        "\u{ac00}\u{11c3}",
        "\u{ac01}\u{11a8}",
        "\u{d7a4}\u{11a8}",
    ] {
        assert_eq!(canonical(apart), apart);
    }
}

#[test]
fn a_mark_does_not_join_over_a_mark_of_its_class() {
    assert_eq!(canonical("a\u{305}\u{301}"), "a\u{305}\u{301}");
    assert_eq!(canonical("a\u{334}\u{301}"), "\u{e1}\u{334}");
    check("a\u{305}\u{301}", "\u{e1}\u{305}", false, true, false);
}

#[test]
fn marks_of_one_class_keep_their_places() {
    let marks = "\u{301}\u{300}\u{302}".repeat(40);
    assert_eq!(canonical(&format!("q{marks}\u{334}")), format!("q\u{334}{marks}"));
    check("q\u{301}\u{300}", "q\u{300}\u{301}", false, false, true);
}

#[test]
fn a_difference_in_a_mark_is_compared_with_its_letter() {
    check("a\u{306}", "a\u{308}", false, false, true);
    check("xa\u{306}", "xa\u{308}", false, false, true);
}

#[test]
fn a_common_letter_before_the_difference_does_not_hide_a_mark() {
    check("xe\u{301}", "x\u{e9}", true, false, false);
    check("xe\u{301}", "xf", false, false, true);
}

#[test]
fn a_difference_is_found_at_every_place() {
    for length in 0..150 {
        let text = "k".repeat(length);
        check(&text, &text, true, false, false);
        check(&text, &format!("{text}k"), false, true, false);
        for place in 0..length {
            let with = |letter: &str| format!("{}{letter}{}", &text[..place], &text[place + 1..]);
            check(&with("a"), &with("b"), false, true, false);
            check(&with("a\u{301}"), &with("\u{e1}"), true, false, false);
            check(&with("\u{438}\u{306}"), &with("\u{43a}"), false, true, false);
        }
    }
}

#[test]
fn a_letter_with_two_marks_is_one_letter_in_every_form() {
    for (whole, forms) in [
        ("\u{1ebf}", ["e\u{302}\u{301}", "\u{ea}\u{301}"]),
        ("\u{1ead}", ["a\u{302}\u{323}", "a\u{323}\u{302}"]),
        ("\u{1ead}", ["\u{e2}\u{323}", "\u{1ea1}\u{302}"]),
        ("\u{1fb7}", ["\u{3b1}\u{342}\u{345}", "\u{1fb6}\u{345}"]),
    ] {
        for form in forms {
            check(&format!("x{form}y"), &format!("x{whole}y"), true, false, false);
            check(&format!("{form}{form}a"), &format!("{whole}{whole}b"), false, true, false);
            assert_eq!(canonical(form), whole);
        }
    }
}

#[test]
fn two_marks_change_places_only_when_their_classes_differ() {
    check("a\u{308}\u{304}", "a\u{304}\u{308}", false, false, true);
    check("a\u{304}\u{308}", "\u{1df}", false, true, false);
    check("o\u{301}\u{323}", "\u{1ecd}\u{301}", true, false, false);
    check("a\u{302}\u{323}\u{301}", "\u{1ead}\u{301}", true, false, false);
    check("a\u{302}\u{323}\u{334}", "\u{1ead}\u{334}", true, false, false);
    check("\u{e2}\u{323}b", "\u{1ead}a", false, false, true);
}

#[test]
fn letters_that_stand_alone_meet_letters_that_change_into_them() {
    check("\u{f900}a", "\u{8c48}a", true, false, false);
    let (changing, alone) = ("\u{f900}\u{2126}".repeat(100_000), "\u{8c48}\u{3a9}".repeat(100_000));
    check(&changing, &alone, true, false, false);
    check(&format!("a{changing}a"), &format!("a{alone}b"), false, true, false);
    check(&format!("a{changing}"), &format!("a{alone}\u{301}"), false, false, true);
}

#[test]
fn a_text_that_ends_after_an_equal_letter_is_compared_with_the_mark_there() {
    check("\u{e9}\u{3cb}", "e\u{301}\u{3cb}\u{301}", false, false, true);
    check("\u{1100}\u{1161}", "\u{ac00}\u{334}", false, false, true);
}

#[test]
fn order_is_the_order_of_the_composed_forms() {
    let texts = ["", "\u{3b0}", "\u{3cb}", "\u{3cb}\u{301}", "\u{3cb}\u{301}a", "\u{3cb}a", "a\u{301}", "a", "\u{301}"];
    for (a, b) in texts.iter().flat_map(|a| texts.iter().map(move |b| (a, b))) {
        assert_eq!(order(a, b), canonical(a).cmp(&canonical(b)), "{a:?} {b:?}");
    }
}

#[test]
fn order_cannot_put_the_beginning_of_a_text_first_as_swift_does() {
    for (start, whole, same) in
        [("\u{f72}", "\u{f72}\u{f71}", "\u{f71}\u{f72}"), ("\u{3cb}", "\u{3cb}\u{301}", "\u{3b0}")]
    {
        check(start, whole, false, true, false);
        check(whole, same, true, false, false);
        check(same, start, false, true, false);
        assert_eq!((order(whole, start), order(same, start)), (Ordering::Less, Ordering::Less));
    }
}

#[test]
fn the_first_letter_decides_without_the_rest_of_the_text() {
    let rest = "\u{438}\u{306}".repeat(50_000);
    let (a, b) = (format!("\u{435}\u{308}{rest}"), format!("\u{438}\u{306}{rest}"));
    for _ in 0..20_000 {
        assert!(less(&b, &a) && !less(&a, &b) && !equal(&a, &b) && order(&a, &b) == Ordering::Greater);
    }
}
