use super::{English, refused};
use loom_runtime::values::Result;

const NAMES: &str = include_str!("../../../resources/english-names.txt");

pub(super) fn named(kind: &str, code: &str, english: English) -> Result<Option<&'static str>> {
    let plain = |tag: &str| !tag.is_empty() && tag.bytes().all(|b| b.is_ascii_alphanumeric());
    let code = match code.split_once(['-', '_']) {
        Some((language, rest)) if kind == "language" && rest.split(['-', '_']).all(plain) => {
            language
        }
        _ => code,
    };
    if !plain(code) {
        return refused();
    }
    let found = NAMES.lines().find_map(|line| {
        let mut parts = line.split('\t');
        let found = parts.next() == Some(kind) && parts.next()?.eq_ignore_ascii_case(code);
        found.then_some(parts)
    });
    Ok(found.and_then(|mut names| {
        let world = names.next();
        names
            .next()
            .filter(|_| english == English::American)
            .or(world)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_of_foundation() {
        for (kind, code, american, world) in [
            ("language", "de", Some("German"), Some("German")),
            ("language", "zh_Hant-TW", Some("Chinese"), Some("Chinese")),
            ("language", "xx", None, None),
            ("region", "us", Some("United States"), Some("United States")),
            (
                "region",
                "419",
                Some("Latin America"),
                Some("Latin America"),
            ),
            ("region", "LC", Some("St. Lucia"), Some("St Lucia")),
            ("region", "XX1", None, None),
            ("script", "cyrl", Some("Cyrillic"), Some("Cyrillic")),
            (
                "currency",
                "RUB",
                Some("Russian Ruble"),
                Some("Russian Rouble"),
            ),
            ("currency", "TON", None, None),
        ] {
            assert_eq!(
                named(kind, code, English::American).unwrap(),
                american,
                "{code}"
            );
            assert_eq!(named(kind, code, English::World).unwrap(), world, "{code}");
        }
        for (kind, code) in [("language", "en@x=y"), ("region", "US-GB")] {
            assert!(named(kind, code, English::World).is_err(), "{code}");
        }
    }
}
