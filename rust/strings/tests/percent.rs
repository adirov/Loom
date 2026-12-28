use loom_strings::percent_encoded;

#[test]
fn parts_of_an_address_are_encoded_as_foundation_does() {
    for (text, part, expected) in [
        ("a:b:c/a:b", "path", "a%3Ab%3Ac/a:b"),
        ("a/b?c", "segment", "a%2Fb%3Fc"),
        ("a/b?c#d", "query", "a/b?c%23d"),
        ("a/b?c#d", "fragment", "a/b?c%23d"),
        ("пример.рф:80", "host", "%D0%BF%D1%80%D0%B8%D0%BC%D0%B5%D1%80.%D1%80%D1%84%3A80"),
        ("[::1]", "host", "[::1]"),
        ("[[::1]]", "host", "[%5B::1%5D]"),
        ("[a]b]", "host", "[a%5Db]"),
        ("[::1", "host", "%5B%3A%3A1"),
        ("a-b_c.d~e!", "unreserved", "a-b_c.d~e%21"),
    ] {
        assert_eq!(percent_encoded(text, part).as_deref(), Some(expected), "{text} {part}");
    }
    for part in ["user", "[host]", ""] {
        assert_eq!(percent_encoded("a", part), None);
    }
}

#[test]
fn unchanged_addresses_borrow_the_input() {
    for (text, part) in [
        ("gift/model:blue", "path"),
        ("model:blue", "segment"),
        ("color=blue&size=1", "query"),
        ("a/b?c", "fragment"),
        ("example.org", "host"),
        ("[2001:db8::1]", "host"),
        ("Dark_Blue-1", "unreserved"),
    ] {
        assert!(matches!(percent_encoded(text, part), Some(std::borrow::Cow::Borrowed(value)) if value == text));
    }
}
