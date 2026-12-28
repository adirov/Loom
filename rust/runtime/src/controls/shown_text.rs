use loom_strings::{canonical, characters};
use loom_text_tools::{Kind, WordPart, kind};
use std::ops::Range;

pub fn holds(start: isize, length: isize, limit: isize) -> bool {
    start >= 0 && start <= limit && length >= 0 && length <= limit - start
}

pub fn copy(text: &str, range: Range<usize>, utf16: bool) -> Option<&str> {
    if !utf16 {
        return text.get(range);
    }
    let mut low = None;
    let mut units = 0;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), '\0')))
    {
        if units == range.start {
            low = Some(i);
        }
        if units == range.end {
            return text.get(low?..i);
        }
        if units > range.end {
            break;
        }
        units += c.len_utf16();
    }
    None
}

pub fn paragraph(text: &str, offset: usize, utf16: bool) -> Range<usize> {
    fn find<T: PartialEq>(units: &[T], at: usize, lf: T) -> Range<usize> {
        if at >= units.len() {
            return units.len()..units.len();
        }
        if units[at] == lf {
            return at + 1..at + 1;
        }
        let start = units[..at]
            .iter()
            .rposition(|v| v == &lf)
            .map_or(0, |n| n + 1);
        let end = units[at..]
            .iter()
            .position(|v| v == &lf)
            .map_or(units.len(), |n| at + n);
        start..end
    }
    if utf16 {
        find(&text.encode_utf16().collect::<Vec<_>>(), offset, 10)
    } else {
        find(text.as_bytes(), offset, 10)
    }
}

pub fn word(text: &str, at: usize, utf16: bool) -> Option<Range<usize>> {
    fn classify(s: &str, first: char) -> WordPart<'_> {
        WordPart::classified(s, first.is_alphabetic(), first.is_numeric())
    }

    let mut parts = characters(text).peekable();
    let mut previous = None;
    let mut start = 0;
    let mut end = 0;
    let mut inside = false;
    while let Some(text) = parts.next() {
        let mut scalars = text.chars();
        let mut c = scalars.next()?;
        let part = classify(text, c);
        let cluster = end;
        loop {
            let next = if utf16 {
                end + c.len_utf16()
            } else {
                cluster + part.text.len()
            };
            let special = c == '\u{fffd}'
                || c.len_utf16() == 2
                || c.is_alphanumeric()
                || !c.is_ascii() && kind(c) == Kind::Word;
            if special
                || end == cluster
                    && part.is_word(
                        previous,
                        parts
                            .peek()
                            .and_then(|s| Some(classify(s, s.chars().next()?))),
                    )
            {
                if !utf16 && start == end {
                    start = cluster;
                }
                inside |= at < next;
            } else {
                if inside {
                    return Some(start..end);
                }
                if at < next {
                    return Some(end..next);
                }
                start = next;
            }
            end = next;
            let Some(next) = scalars.next() else { break };
            c = next;
        }
        previous = Some(part);
    }
    if inside {
        Some(start..end)
    } else if utf16 {
        None
    } else {
        Some(end..end)
    }
}

fn fold(cluster: &str, out: &mut String) {
    if let [byte] = cluster.as_bytes() {
        out.push(byte.to_ascii_lowercase() as char);
        return;
    }
    let start = out.len();
    for c in canonical(cluster).chars() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'ς' => out.push('σ'),
            'µ' => out.push('μ'),
            'և' | '\u{fb00}'..='\u{fb06}' | '\u{fb13}'..='\u{fb17}' => {
                out.extend(c.to_uppercase().flat_map(char::to_lowercase));
            }
            _ => out.extend(c.to_lowercase()),
        }
    }
    if let std::borrow::Cow::Owned(normalized) = canonical(&out[start..]) {
        out.truncate(start);
        out.push_str(&normalized);
    }
}

pub fn matches(text: &str, query: &str, mut emit: impl FnMut(Range<usize>)) {
    if query.is_empty() || text.is_empty() {
        return;
    }
    if text.is_ascii() && query.is_ascii() {
        for (at, found) in text
            .to_ascii_lowercase()
            .match_indices(&query.to_ascii_lowercase())
        {
            emit(at..at + found.len());
        }
        return;
    }
    let mut needle = String::new();
    for cluster in characters(query) {
        fold(cluster, &mut needle);
    }
    if needle.is_empty() {
        return;
    }
    let mut source = String::with_capacity(text.len());
    let mut boundaries = vec![(0, 0)];
    let mut units = 0;
    for cluster in characters(text) {
        units += cluster.encode_utf16().count();
        fold(cluster, &mut source);
        boundaries.push((source.len(), units));
    }
    let (mut start, mut base) = (0, 0);
    let mut hits = source.match_indices(&needle);
    while let Some((offset, _)) = hits.next() {
        let from = base + offset;
        let to = from + needle.len();
        while boundaries[start].0 < from {
            start += 1;
        }
        let mut end = start;
        while boundaries[end].0 < to {
            end += 1;
        }
        if boundaries[start].0 == from && boundaries[end].0 == to {
            emit(boundaries[start].1..boundaries[end].1);
            start = end;
        } else {
            start += usize::from(boundaries[start].0 == from);
            base = boundaries[start].0;
            hits = source[base..].match_indices(&needle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_stops_at_joiners_and_copies_whole_characters_on_desktop() {
        for (text, left, right, units_left, units_right) in [
            ("work👨‍💻home", "work👨‍💻", "👨‍💻home", 0..6, 7..13),
            ("می\u{200c}روم", "می\u{200c}", "روم", 0..2, 3..6),
            ("abc❤️def", "abc", "❤️def", 0..3, 4..8),
        ] {
            let selected = |at| copy(text, word(text, at, false).unwrap(), false).unwrap();
            assert_eq!(selected(0), left);
            assert_eq!(selected(text.len() - 1), right);
            assert_eq!(word(text, 0, true), Some(units_left));
            assert_eq!(
                word(text, text.encode_utf16().count() - 1, true),
                Some(units_right)
            );
        }
    }

    #[test]
    fn selections_keep_the_encoding_of_the_caller() {
        let text = "(l’e\u{301}té)\n🙂";
        for i in 1..7 {
            assert_eq!(word(text, i, true), Some(1..7));
        }
        assert_eq!(word("one,two", 3, false), Some(3..4));
        assert_eq!(word("1,234.5", 1, false), Some(0..7));
        assert_eq!(word(" x🙂y\u{fffd} ", 3, false), Some(1..10));
        assert_eq!(paragraph(text, 8, true), 9..9);
        assert_eq!(copy(text, 9..11, true), Some("🙂"));
        assert_eq!(copy(text, 9..10, true), None);
        assert_eq!(copy(text, 2..usize::MAX, false), None);
        assert!(!holds(isize::MAX, isize::MAX, isize::MAX));
    }

    #[test]
    fn find_keeps_whole_case_expansions_and_their_original_positions() {
        for (text, query, wanted) in [
            ("😀 Oﬃce oFFice", "office", vec![3..7, 8..14]),
            ("ofﬁce office", "oﬃce", vec![0..5, 6..12]),
            ("մն ﬓ", "մն", vec![0..2, 3..4]),
            ("և", "ԵՒ", vec![0..1]),
            ("sß", "ss", vec![1..2]),
            ("ﬃ", "fi", vec![]),
            ("ﬃ", "ff", vec![]),
            ("ı İ i", "I", vec![4..5]),
            ("µg", "μg", vec![0..2]),
            ("Μαΐου / ΜΑΪ́ΟΥ", "Μαΐου", vec![0..5, 8..15]),
        ] {
            let mut found = Vec::new();
            matches(text, query, |range| found.push(range));
            assert_eq!(found, wanted, "{text} / {query}");
        }
    }

    #[test]
    fn search_emits_original_nonoverlapping_utf16_ranges() {
        for (text, query, wanted) in [
            ("😀AaA", "aa", vec![2..4]),
            ("aaAA", "Aa", vec![0..2, 2..4]),
            ("E\u{301}té é", "É", vec![0..2, 3..4, 5..6]),
            ("Straße", "STRASSE", vec![0..6]),
            ("test", "", vec![]),
        ] {
            let mut results = vec![];
            matches(text, query, |r| results.push(r));
            assert_eq!(results, wanted);
        }
    }

    #[test]
    fn a_double_click_never_takes_a_part_of_a_keycap() {
        for (text, at, utf16, utf8) in [
            ("a1️⃣ b", 1, 0..4, 0..8),
            ("a 1️⃣", 2, 2..5, 2..9),
            ("1️⃣,2️⃣", 0, 0..3, 0..7),
        ] {
            assert_eq!(word(text, at, true), Some(utf16), "{text}");
            assert_eq!(word(text, at, false), Some(utf8), "{text}");
        }
    }
}
