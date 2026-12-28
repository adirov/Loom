use crate::range::NsRange;
use std::ops::Range;

pub(crate) const LF: u16 = 10;
pub(crate) const CR: u16 = 13;

pub(crate) fn string(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

pub(crate) fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The unit as a character; a half of a surrogate pair is none.
pub(crate) fn character_at(units: &[u16], index: usize) -> Option<char> {
    units.get(index).and_then(|&unit| char::from_u32(unit.into()))
}

fn is_line_end(unit: u16) -> bool {
    matches!(unit, 10 | 13 | 0x85 | 0x2028 | 0x2029)
}

/// `NSString.lineRange(for:)`: the whole lines an range touches, with their line endings.
pub(crate) fn line_range(units: &[u16], range: NsRange) -> NsRange {
    let length = units.len();
    let location = range.location.min(length);
    let mut start = location;
    if start > 0 && start < length && units[start - 1] == CR && units[start] == LF {
        start -= 1;
    }
    while start > 0 && !is_line_end(units[start - 1]) {
        start -= 1;
    }
    let mut end = if range.length > 0 { (range.max()).min(length).saturating_sub(1).max(location) } else { location };
    while end < length && !is_line_end(units[end]) {
        end += 1;
    }
    if end < length {
        end += if units[end] == CR && end + 1 < length && units[end + 1] == LF { 2 } else { 1 };
    }
    NsRange::new(start, end - start)
}

/// `NSString.rangeOfComposedCharacterSequence(at:)`.
pub(crate) fn composed(units: &[u16], at: usize) -> Range<usize> {
    loom_text_tools::composed_sequence(units, at)
}

/// `CharacterSet.whitespaces`.
pub(crate) fn is_blank(letter: char) -> bool {
    matches!(letter, '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// `CharacterSet.whitespacesAndNewlines`.
pub(crate) fn is_blank_or_newline(letter: char) -> bool {
    is_blank(letter) || matches!(letter, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

pub(crate) fn trim(text: &str, is_trimmed: fn(char) -> bool) -> &str {
    text.trim_matches(is_trimmed)
}

/// `Character.isNewline`.
pub(crate) fn is_newline(character: &str) -> bool {
    let mut letters = character.chars();
    match (letters.next(), letters.next(), letters.next()) {
        (Some('\r'), Some('\n'), None) => true,
        (Some('\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}'), None, _) => true,
        _ => false,
    }
}

pub(crate) fn is_uppercase(character: &str) -> bool {
    if let [byte] = character.as_bytes() {
        return byte.is_ascii_uppercase();
    }
    character.chars().flat_map(char::to_uppercase).eq(character.chars())
        && character.chars().flat_map(char::to_lowercase).ne(character.chars())
}

pub(crate) fn has_prefix(text: &str, prefix: &str) -> bool {
    let mut parts = loom_strings::characters(text);
    loom_strings::characters(prefix).all(|expected| parts.next() == Some(expected))
}

pub(crate) fn has_suffix(text: &str, suffix: &str) -> bool {
    let parts: Vec<&str> = loom_strings::characters(text).collect();
    let expected: Vec<&str> = loom_strings::characters(suffix).collect();
    parts.len() >= expected.len() && parts[parts.len() - expected.len()..] == expected[..]
}

/// The first place of `needle` in `units` at or after `from`.
pub(crate) fn find(units: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() || units.len() < needle.len() {
        return None;
    }
    (from..=units.len() - needle.len()).find(|&at| units[at..at + needle.len()] == *needle)
}
