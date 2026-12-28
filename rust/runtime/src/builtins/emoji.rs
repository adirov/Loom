use crate::binary::Constants;
use crate::model::Value::{self, Null, String};
use crate::values::{Arena, Error, Result, STRING_BYTES, Values};

fn candidate(c: char) -> bool {
    matches!(c as u32, 0x23 | 0x2a | 0x30..=0x39 | 0xa9 | 0xae | 0x203c..=0x3299 | 0x1f000..)
}

pub(crate) fn normalize(
    c: &Constants<'_>,
    arena: &mut Arena,
    value: Value,
    facts: Option<&[u8]>,
) -> Result<Value> {
    let String(id) = value else { return Ok(Null) };
    let source = Values {
        constants: c,
        arena,
    }
    .string(id)?;
    let mut facts = facts.map(|f| f.iter());
    let mut out = std::string::String::new();
    let mut start = 0;
    let mut pending = false;
    for (index, ch) in source.char_indices() {
        let property = if let Some(facts) = &mut facts {
            let p = *facts.next().ok_or(Error::InvalidReference)?;
            if p > 7 {
                return Err(Error::InvalidReference);
            }
            p
        } else if ch.is_ascii() {
            u8::from(candidate(ch))
        } else if candidate(ch) || pending {
            loom_strings::emoji_properties(ch)
        } else {
            0
        };
        if pending && property & 4 == 0 && !matches!(ch as u32, 0x1f3fb..=0x1f3ff) {
            if out.len() + source.len() - start + 3 > STRING_BYTES {
                return Ok(Null);
            }
            out.push_str(&source[start..index]);
            out.push('\u{fe0f}');
            start = index;
        }
        pending = candidate(ch) && property & 3 == 1;
    }
    if facts.is_some_and(|mut f| f.next().is_some()) {
        return Err(Error::InvalidReference);
    }
    if !pending && out.is_empty() {
        return Ok(value);
    }
    if out.len() + source.len() - start + usize::from(pending) * 3 > STRING_BYTES {
        return Ok(Null);
    }
    out.push_str(&source[start..]);
    if pending {
        out.push('\u{fe0f}');
    }
    arena.string(out)
}

fn standalone(scalar: u32) -> bool {
    matches!(scalar, 0x20d0..=0x20ff | 0x238c..=0x2454 | 0x2603 | 0x265f | 0x267e | 0x2692 | 0x26c4 | 0x26c8 | 0x26ce..=0x26cf | 0x26d1..=0x26d3 | 0x26e9 | 0x26f0..=0x26f9 | 0x2705 | 0x270a..=0x270b | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0xfe00..=0xfe0f | 0x1f004 | 0x1f018..=0x1f0f5 | 0x1f18e | 0x1f191..=0x1f19a | 0x1f1e6..=0x1f270 | 0x1f300..=0x1f64f | 0x1f680..=0x1f6ff | 0x1f900..=0x1f9ff | 0x1fa70..=0x1faff | 0xe0020..=0xe007f)
}

fn optional(scalar: u32) -> bool {
    matches!(scalar, 0x23 | 0x2a | 0x30..=0x39 | 0xa9 | 0xae | 0x203c | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21a9..=0x21aa | 0x231a..=0x231b | 0x2328 | 0x24c2 | 0x25aa..=0x25ab | 0x25b6 | 0x25c0 | 0x25fb..=0x25fe | 0x2600..=0x27bf | 0x2934..=0x2935 | 0x2b05..=0x2b07 | 0x2b1b..=0x2b1e | 0x2b50 | 0x2b55 | 0x3030 | 0x303d | 0x3297 | 0x3299 | 0x1f100..=0x1f1ff)
}

#[derive(Default)]
struct Sequence {
    pending: bool,
    joined: bool,
    takes_tone: bool,
    text: bool,
}
impl Sequence {
    fn push(&mut self, scalar: u32, flags: u8) {
        if self.pending {
            if scalar != 0xfe0f && !(self.takes_tone && flags & 8 != 0) {
                self.text = true;
            }
            self.pending = false;
            return;
        }
        self.takes_tone = flags & 4 != 0;
        if flags & 2 == 0 && !standalone(scalar) {
            if optional(scalar) {
                self.pending = !self.joined;
            } else if scalar != 0x200d {
                self.text = true;
            }
        }
        self.joined = scalar == 0x200d;
    }

    fn keep(&self) -> bool {
        self.text || self.pending
    }
}
pub(super) fn without(source: &str, properties: &[u8]) -> Result<Option<std::string::String>> {
    let mut sequence = Sequence::default();
    let mut start = 0;
    let mut retained = 0;
    let mut output = std::string::String::new();
    let mut facts = properties.iter();
    for (i, ch) in source.char_indices() {
        let flags = facts
            .next()
            .and_then(|v| v.checked_sub(b'A'))
            .filter(|&f| f < 16)
            .ok_or(Error::InvalidReference)?;
        if i == 0 && flags & 1 == 0 {
            return Err(Error::InvalidReference);
        }
        if flags & 1 != 0 {
            if i > 0 && !sequence.keep() {
                output.push_str(&source[retained..start]);
                retained = i;
            }
            sequence = Sequence::default();
            start = i;
        }
        sequence.push(ch as u32, flags);
    }
    if facts.next().is_some() {
        return Err(Error::InvalidReference);
    }
    if !sequence.keep() {
        output.push_str(&source[retained..start]);
    } else if retained == 0 {
        return Ok(None);
    } else {
        output.push_str(&source[retained..]);
    }
    Ok(Some(output))
}

const EMOJI_MODIFIER_BASE: &[(u32, u32)] = &[
    (0x261d, 0x261d),
    (0x26f9, 0x26f9),
    (0x270a, 0x270d),
    (0x1f385, 0x1f385),
    (0x1f3c2, 0x1f3c4),
    (0x1f3c7, 0x1f3c7),
    (0x1f3ca, 0x1f3cc),
    (0x1f442, 0x1f443),
    (0x1f446, 0x1f450),
    (0x1f466, 0x1f478),
    (0x1f47c, 0x1f47c),
    (0x1f481, 0x1f483),
    (0x1f485, 0x1f487),
    (0x1f48f, 0x1f48f),
    (0x1f491, 0x1f491),
    (0x1f4aa, 0x1f4aa),
    (0x1f574, 0x1f575),
    (0x1f57a, 0x1f57a),
    (0x1f590, 0x1f590),
    (0x1f595, 0x1f596),
    (0x1f645, 0x1f647),
    (0x1f64b, 0x1f64f),
    (0x1f6a3, 0x1f6a3),
    (0x1f6b4, 0x1f6b6),
    (0x1f6c0, 0x1f6c0),
    (0x1f6cc, 0x1f6cc),
    (0x1f90c, 0x1f90c),
    (0x1f90f, 0x1f90f),
    (0x1f918, 0x1f91f),
    (0x1f926, 0x1f926),
    (0x1f930, 0x1f939),
    (0x1f93c, 0x1f93e),
    (0x1f977, 0x1f977),
    (0x1f9b5, 0x1f9b6),
    (0x1f9b8, 0x1f9b9),
    (0x1f9bb, 0x1f9bb),
    (0x1f9cd, 0x1f9cf),
    (0x1f9d1, 0x1f9dd),
    (0x1fac3, 0x1fac5),
    (0x1faf0, 0x1faf8),
];

fn is_emoji_modifier_base(scalar: char) -> bool {
    let code = scalar as u32;
    EMOJI_MODIFIER_BASE
        .binary_search_by(|&(start, end)| {
            if code < start {
                std::cmp::Ordering::Greater
            } else if code > end {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

pub fn glyph_count(text: &str) -> Option<usize> {
    if super::text::utf16_count(text) > 4096 {
        return None;
    }
    let mut total = 0;
    for character in loom_strings::characters(text) {
        let parts: Vec<&str> = character
            .split('\u{200D}')
            .filter(|part| !part.is_empty())
            .collect();
        let mut people = 0;
        let mut toned = 0;
        let mut loose = 0;
        for &part in &parts {
            let mut base = None;
            for scalar in part.chars() {
                let takes_tone = base.is_some_and(|b| {
                    is_emoji_modifier_base(b) && (parts.len() == 1 || b != '\u{1F91D}')
                });
                if matches!(scalar as u32, 0x1F3FB..=0x1F3FF) && base.is_some() {
                    if takes_tone {
                        toned += 1;
                    } else {
                        loose += 1;
                    }
                }
                base = Some(scalar);
            }
            if let Some(first) = part.chars().next()
                && first != '\u{1F91D}'
                && is_emoji_modifier_base(first)
            {
                people += 1;
            }
        }
        let joins = loose == 0 && (toned == 0 || parts.len() == 1 || (toned == people && people <= 2));
        total += if joins { 1 } else { parts.len() + loose };
    }
    Some(total)
}

fn is_emoji_modifier(scalar: u32) -> bool {
    matches!(scalar, 0x1f3fb..=0x1f3ff)
}

fn is_emoji_scalar(ch: char) -> bool {
    let scalar = u32::from(ch);
    (!ch.is_ascii() && loom_strings::emoji_properties(ch) & 3 == 3) || standalone(scalar)
}

fn is_only_emoji(character: &str) -> bool {
    let mut needs_variation_selector = false;
    let mut takes_skin_tone = false;
    let mut is_joined = false;
    for ch in character.chars() {
        let scalar = u32::from(ch);
        if needs_variation_selector {
            if scalar != 0xfe0f && !(takes_skin_tone && is_emoji_modifier(scalar)) {
                return false;
            }
            needs_variation_selector = false;
            continue;
        }
        takes_skin_tone = is_emoji_modifier_base(ch);
        let emoji = is_emoji_scalar(ch);
        if !emoji && optional(scalar) {
            needs_variation_selector = !is_joined;
        } else if !emoji && scalar != 0x200d {
            return false;
        }
        is_joined = scalar == 0x200d;
    }
    !needs_variation_selector
}

pub(super) fn without_native(source: &str) -> Option<std::string::String> {
    if source.is_ascii() {
        return None;
    }
    let mut output = std::string::String::new();
    let mut retained = 0;
    let mut offset = 0;
    for character in loom_strings::characters(source) {
        if is_only_emoji(character) {
            output.push_str(&source[retained..offset]);
            retained = offset + character.len();
        }
        offset += character.len();
    }
    if retained == 0 {
        return None;
    }
    output.push_str(&source[retained..]);
    Some(output)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_native_matches_swift_without_emoji() {
        for (source, expected) in [
            ("", None),
            ("Hello 123 #tag *star*", None),
            ("Привет", None),
            ("Hi 😀🚀 world", Some("Hi  world")),
            ("A❤️B👨‍👩‍👧‍👦C🇺🇸D", Some("ABCD")),
            ("1️⃣2#️⃣3©️4©5", Some("234©5")),
            ("Привет 🌍", Some("Привет ")),
            ("😀", Some("")),
            ("😀a", Some("a")),
            ("A\u{261D}\u{1F3FD}B\u{270C}\u{1F3FB}C\u{270D}\u{1F3FF}D", Some("ABCD")),
            ("1\u{1F3FD}", None),
            ("A\u{303D}\u{FE0F}B\u{1FAEB}C\u{1FAF9}\u{1F3FD}D", Some("ABCD")),
            ("A\u{303D}B", None),
            ("A\u{1F9D4}\u{200D}\u{2642}B\u{1F469}\u{1F3FD}\u{200D}\u{2695}C", Some("ABC")),
            ("A\u{2642}B\u{2764}C", None),
        ] {
            assert_eq!(without_native(source).as_deref(), expected, "{source:?}");
        }
    }

    #[test]
    fn normalization_uses_scalar_properties_without_host_facts() {
        let c = Constants::default();
        let mut arena = Arena::default();
        for (source, expected) in [
            ("✈a", "✈️a"),
            ("✈️", "✈️"),
            ("☝🏻", "☝🏻"),
            ("😀", "😀"),
            ("©字", "©️字"),
        ] {
            let value = arena.push_text(source).unwrap();
            let result = normalize(&c, &mut arena, value, None).unwrap();
            assert_eq!(
                Values {
                    constants: &c,
                    arena: &arena
                }
                .text(result)
                .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn glyph_count_matches_swift_emoji_and_utf16_limits() {
        assert_eq!(glyph_count(""), Some(0));
        assert_eq!(glyph_count("👍🏻"), Some(1));
        assert_eq!(glyph_count("ab"), Some(2));
        assert_eq!(glyph_count(&"a".repeat(4096)), Some(4096));
        assert_eq!(glyph_count(&"a".repeat(4097)), None);
        assert_eq!(glyph_count(&"a".repeat(5000)), None);
        assert_eq!(glyph_count(&"😀".repeat(2048)), Some(2048));
        assert_eq!(glyph_count(&format!("{}a", "😀".repeat(2048))), None);
        assert_eq!(glyph_count("👨‍👩‍👧"), Some(1));
        assert_eq!(glyph_count("Hi 👋🏽 e\u{301}"), Some(6));
        for joined in [
            "👨‍💻",
            "👩🏽‍💻",
            "🏃🏻‍♀️",
            "👩🏻‍❤️‍👨🏿",
            "🧑🏻‍🤝‍🧑🏿",
            "🤝🏽",
            "🫱🏻‍🫲🏿",
            "🏴‍☠️",
            "🇺🇸",
            "1️⃣",
            "🏻",
            "é",
        ] {
            assert_eq!(glyph_count(joined), Some(1), "{joined:?}");
        }
        for loose in [
            "👨🏻‍👩🏻‍👧",
            "👩🏻‍👦",
            "🐻🏻‍❄️",
            "👁️🏻‍🗨️",
            "🧑🏻‍🤝🏻‍🧑🏻",
            "a🏻",
            "👍👍",
            "ok",
        ] {
            assert!(glyph_count(loose).is_some_and(|n| n >= 2), "{loose:?}");
        }
    }
}
