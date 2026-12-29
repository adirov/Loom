pub use loom_strings::characters;
use loom_strings::{canonical, character_length, splits_between, stands_alone};
use std::sync::OnceLock;

mod lowered;
pub(crate) use lowered::{contains_lowered, find_lowered, is_lowered_query};

pub(crate) const MAX_BYTES: usize = 1 << 16;
const MAX_TRIES: usize = 8;

static SINGLE: [OnceLock<u64>; 1024] = [const { OnceLock::new() }; 1024];

fn singles(block: u32) -> u64 {
    let is_single = |c| c != '\r' && stands_alone(c) && splits_between(c, c);
    let letters = (0..64).map(|place| char::from_u32(block * 64 + place));
    letters.rev().fold(0, |singles, letter| {
        singles << 1 | u64::from(letter.is_some_and(is_single))
    })
}

pub(crate) fn is_single(c: char) -> bool {
    let block = c as u32 / 64;
    SINGLE
        .get(block as usize)
        .is_some_and(|letters| letters.get_or_init(|| singles(block)) >> (c as u32 % 64) & 1 == 1)
}

fn single(text: &str) -> bool {
    text.len() <= MAX_BYTES && text.chars().all(is_single)
}

fn kept(text: &str) -> bool {
    text.len() <= MAX_BYTES && text.chars().all(stands_alone)
}

fn is_edge(text: &str, at: usize) -> bool {
    let mut after = text[at..].chars().next();
    let mut end = at;
    for before in text[..at].chars().rev() {
        if after.is_none_or(|after| splits_between(before, after)) {
            break;
        }
        end -= before.len_utf8();
        after = Some(before);
    }
    while end < at {
        end += character_length(&text[end..]);
    }
    end == at
}

fn length(text: &str) -> usize {
    text.bytes().filter(|&byte| byte as i8 >= -64).count()
}

fn offset(text: &str, count: usize) -> Option<usize> {
    text.char_indices().nth(count).map(|(at, _)| at)
}

pub(crate) fn count(text: &str) -> Option<usize> {
    if single(text) {
        return Some(length(text));
    }
    (text.len() <= crate::values::STRING_BYTES).then(|| characters(text).count())
}

pub fn letter_has_one_spelling(c: char) -> bool {
    match c {
        '\n' | '\r' | ';' | 'K' | '`' | '\u{419}' | '\u{439}' => false,
        _ => matches!(c, '\0'..='\u{7f}' | '\u{410}'..='\u{44f}'),
    }
}

fn has_one_spelling(part: &str) -> bool {
    part.len() <= MAX_BYTES && part.chars().all(letter_has_one_spelling)
}

fn position(text: &str, part: &str) -> Option<usize> {
    const BLOCK: usize = 32;
    let (bytes, needle) = (text.as_bytes(), part.as_bytes());
    let (&first, &last) = (needle.first()?, needle.last()?);
    let reach = needle.len() - 1;
    let mut misses = 0;
    let mut at = 0;
    while let (Some(heads), Some(tails)) = (
        bytes.get(at..).and_then(|rest| rest.first_chunk::<BLOCK>()),
        bytes
            .get(at + reach..)
            .and_then(|rest| rest.first_chunk::<BLOCK>()),
    ) {
        let hits = heads.iter().zip(tails).fold(0, |hits, (&head, &tail)| {
            hits | u8::from(head == first) & u8::from(tail == last)
        });
        if hits != 0 {
            for place in at..at + BLOCK {
                if bytes[place] == first && bytes[place + reach] == last {
                    if &bytes[place..=place + reach] == needle {
                        return Some(place);
                    }
                    misses += 1;
                }
            }
        }
        at += BLOCK;
        if misses > BLOCK {
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            return text[at..].find(part).map(|place| at + place);
        }
    }
    let mut rest = bytes[at..].windows(needle.len());
    rest.position(|place| place == needle)
        .map(|place| at + place)
}

fn is_compared_by_bytes(text: &str, part: &str) -> bool {
    has_one_spelling(part) || kept(part) && kept(text)
}

fn place(text: &str, part: &str) -> Option<Option<usize>> {
    if !is_compared_by_bytes(text, part) {
        return None;
    }
    let mut from = 0;
    for _ in 0..MAX_TRIES {
        let Some(at) = position(&text[from..], part).map(|at| from + at) else {
            return Some(None);
        };
        if is_edge(text, at) && is_edge(text, at + part.len()) {
            return Some(Some(at));
        }
        from = at + part.chars().next()?.len_utf8();
    }
    None
}

fn unicode_find(text: &str, part: &str, start: usize) -> Option<i64> {
    if text.len() > MAX_BYTES || part.len() > MAX_BYTES {
        return None;
    }
    if part.is_empty() {
        let total = characters(text).count();
        return Some(if start > total { -1 } else { start as i64 });
    }
    let needle: Vec<_> = characters(part).map(canonical).collect();
    let mut failure = vec![0; needle.len()];
    let mut prefix = 0;
    for i in 1..needle.len() {
        while prefix > 0 && needle[i] != needle[prefix] {
            prefix = failure[prefix - 1];
        }
        if needle[i] == needle[prefix] {
            prefix += 1;
        }
        failure[i] = prefix;
    }
    let mut matched = 0;
    for (seen, cluster) in characters(text).skip(start).enumerate() {
        let cluster = canonical(cluster);
        while matched > 0 && cluster != needle[matched] {
            matched = failure[matched - 1];
        }
        if cluster == needle[matched] {
            matched += 1;
            if matched == needle.len() {
                return Some((start + (seen + 1 - matched)) as i64);
            }
        }
    }
    Some(-1)
}

pub(crate) fn contains(text: &str, part: &str) -> Option<bool> {
    if part.is_empty() {
        return Some(true);
    }
    place(text, part)
        .map(|at| at.is_some())
        .or_else(|| unicode_find(text, part, 0).map(|at| at >= 0))
}

pub(crate) fn find(text: &str, part: &str, start: usize) -> Option<i64> {
    if part.is_empty() {
        return count(text).map(|count| if start > count { -1 } else { start as i64 });
    }
    if start == 0 {
        return match place(text, part) {
            Some(Some(at)) => count(&text[..at]).map(|count| count as i64),
            Some(None) => Some(-1),
            None => unicode_find(text, part, 0),
        };
    }
    if single(text) && kept(part) {
        let Some(from) = offset(text, start) else {
            return Some(-1);
        };
        let found = position(&text[from..], part);
        return Some(found.map_or(-1, |at| (start + length(&text[from..from + at])) as i64));
    }
    unicode_find(text, part, start)
}

fn unicode_borders(text: &str, part: &str, is_end: bool) -> Option<bool> {
    if part.is_empty() {
        return Some(true);
    }
    if text.len() > MAX_BYTES || part.len() > MAX_BYTES {
        return None;
    }
    if is_end {
        if text.ends_with(part) {
            let at = text.len() - part.len();
            if is_edge(text, at) {
                return Some(true);
            }
        }
        let part_count = characters(part).count();
        let mut lead = characters(text);
        for _ in 0..part_count {
            if lead.next().is_none() {
                return Some(false);
            }
        }
        let mut trail = characters(text);
        while lead.next().is_some() {
            trail.next();
        }
        Some(
            trail
                .zip(characters(part))
                .all(|(actual, expected)| loom_strings::equal(actual, expected)),
        )
    } else {
        let mut hay = characters(text);
        for expected in characters(part) {
            let Some(actual) = hay.next() else {
                return Some(false);
            };
            if !loom_strings::equal(actual, expected) {
                return Some(false);
            }
        }
        Some(true)
    }
}

pub(crate) fn borders(text: &str, part: &str, is_end: bool) -> Option<bool> {
    if !is_compared_by_bytes(text, part) {
        return unicode_borders(text, part, is_end);
    }
    let (rest, edge) = if is_end {
        let rest = text.strip_suffix(part);
        (rest, rest.map_or(0, str::len))
    } else {
        (text.strip_prefix(part), part.len())
    };
    if rest.is_none() {
        return Some(false);
    }
    if part.is_empty() {
        return Some(true);
    }
    Some(is_edge(text, edge))
}

pub(crate) fn slice(text: &str, from: usize, through: Option<usize>) -> Option<&str> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let mut chars = text.chars();
    if !chars.by_ref().take(from).all(is_single) {
        return None;
    }
    let rest = chars.as_str();
    let end = if let Some(limit) = through {
        let count = limit.saturating_sub(from);
        if !chars.by_ref().take(count).all(is_single) {
            return None;
        }
        rest.len() - chars.as_str().len()
    } else {
        rest.len()
    };
    if chars.next().is_some_and(|c| !is_single(c)) {
        return None;
    }
    Some(&rest[..end])
}

pub(crate) fn trimmed(text: &str) -> Option<&str> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let mut rest = text.trim_start_matches(char::is_whitespace);
    if !is_edge(text, text.len() - rest.len()) {
        rest = text;
        while rest.starts_with(char::is_whitespace) {
            rest = &rest[character_length(rest)..];
        }
    }
    let body = rest.trim_end_matches(char::is_whitespace);
    if !is_edge(rest, body.len()) {
        return None;
    }
    let mut end = body.len();
    let mut chars = body.char_indices().rev().peekable();
    while let Some((at, c)) = chars.next() {
        if chars.peek().is_some_and(|&(_, before)| !splits_between(before, c)) {
            continue;
        }
        if !c.is_whitespace() {
            break;
        }
        if character_length(&body[at..]) != end - at {
            return None;
        }
        end = at;
    }
    Some(&body[..end])
}

#[cfg(test)]
mod tests {
    use super::{MAX_BYTES, contains, contains_lowered, find, find_lowered, has_one_spelling, position, unicode_find};
    use crate::binary::Constants;
    use crate::builtin_table::call;
    use crate::builtins::batch::{Request, finish};
    use crate::model::Value;
    use crate::text_facts::reply;
    use crate::values::{Arena, STATE_BYTES, Values};

    #[rustfmt::skip]
    const PIECES: [&str; 51] = [
        "a", "b", "A", "K", " ", " ", "\t", "\n", "\r", "\r\n", ";", "é", "e\u{301}", "\u{301}", "П", "п", "и", "й",
        "и\u{306}", "ё", "Й", "日", "本", "か\u{3099}", "が", "ع", "ا", "آ", "ह\u{93f}", "한", "\u{1112}\u{1161}\u{11ab}",
        "\u{212a}", "\u{37e}", "\u{2028}", "\u{a0}", "\u{ad}", "\u{200d}", "👍", "👍🏽", "👩\u{200d}👧", "🇺🇦", "🇺",
        "☀\u{fe0f}", "ß", "\u{600}", "\u{f860}", "क", "\u{94d}", "\u{1100}", "น้ำ", "ำ",
    ];

    #[rustfmt::skip]
    const SEARCHED: [&str; 36] = [
        "a", "A", "m", "M", "k", "K", "i", "I", "п", "П", "р", "Р", "и", "И", "й", "Й", " ", "[", "@", "1", "日", "ع",
        "\u{130}", "ё", "Ё", "ß", "ẞ", "Å", "\u{11}", "\u{212a}", "\u{301}", "\u{306}", "🎉", "👩", "\u{200d}", "Ⓜ",
    ];

    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % limit
        }

        fn text(&mut self, longest: usize, pieces: &[&str]) -> String {
            let count = self.below(longest + 1);
            (0..count)
                .map(|_| pieces[self.below(pieces.len())])
                .collect()
        }
    }

    #[test]
    fn slice_checks_the_cut_but_skips_the_unused_tail() {
        let text = "Привет 👨‍👩‍👧‍👦";
        assert_eq!(super::slice(text, 0, Some(3)), Some("При"));
        assert_eq!(super::slice(text, 2, Some(5)), Some("иве"));
        assert_eq!(super::slice(text, 3, None), Some("вет 👨‍👩‍👧‍👦"));
        assert_eq!(super::slice("е\u{301}да", 0, Some(1)), None);
        assert_eq!(super::slice("е\u{301}да", 1, None), None);
        assert_eq!(super::slice("я\r\nты", 0, Some(2)), None);
        let oversized = "é".repeat(MAX_BYTES / 2 + 1);
        assert_eq!(super::slice(&oversized, 0, Some(1)), None);
    }

    #[test]
    fn trim_checks_cluster_boundaries_at_both_ends() {
        let body = "Привет 👋, 日本語 и 👨‍👩‍👧‍👦";
        assert_eq!(super::trimmed(body), Some(body));
        assert_eq!(super::trimmed(&format!("\r\n{body}\u{3000}")), Some(body));
        assert_eq!(super::trimmed(" \u{301}中\u{a0}\u{301} "), Some("中"));
        assert_eq!(super::trimmed("\r\n\u{301}中"), Some("\u{301}中"));
        assert_eq!(super::trimmed("x\u{600} "), None);
        assert_eq!(super::trimmed("x 🇺🇸"), None);
        assert_eq!(super::trimmed(&"é".repeat(MAX_BYTES / 2 + 1)), None);
    }

    #[test]
    fn single_letters_answer_like_whole_clusters() {
        let constants = Constants::default();
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for round in 0..40_000 {
            let pieces = match round % 8 {
                0 => &PIECES[..],
                1 => &PIECES[..44],
                2 => &PIECES[14..31],
                3 => &PIECES[13..44],
                4 => &PIECES[..6],
                5 | 6 => &PIECES[44..],
                _ => &PIECES[37..43],
            };
            let longest = if round % 7 == 0 { 90 } else { 9 };
            let source = random.text(longest, pieces);
            let part = if round % 3 == 0 {
                let mut letters = source.chars();
                let skipped = random.below(longest);
                letters.by_ref().take(skipped).count();
                letters.take(random.below(5)).collect()
            } else {
                random.text(if round % 11 == 0 { 40 } else { 2 }, pieces)
            };
            let mut arena = Arena::default();
            let values = [
                arena.push_text(&source).unwrap(),
                arena.push_text(&part).unwrap(),
            ];
            let numbers = [0; 2].map(|_| Value::Int(random.below(longest) as i64 - 1));
            for op in [0, 2, 3, 11, 20, 24, 31, 32, 33, 46, 47, 74, 96] {
                let args = match op {
                    31 if round % 3 == 0 => vec![values[0], numbers[0]],
                    31 => vec![values[0], numbers[0], numbers[1]],
                    32 | 33 => vec![values[0], numbers[0], values[1]],
                    11 | 46 | 47 => values.to_vec(),
                    74 => vec![values[0], values[1], Value::Int(random.below(4) as i64)],
                    _ => vec![values[0]],
                };
                let text = |arena: &Arena, value| {
                    Values {
                        constants: &constants,
                        arena,
                    }
                    .text(value)
                    .unwrap()
                };
                let found = call(&constants, &mut arena, op, &args)
                    .map(|value| (text(&arena, value), value == values[0]));
                if matches!(op, 2 | 3) {
                    continue;
                }
                let facts = reply(
                    Values {
                        constants: &constants,
                        arena: &arena,
                    },
                    op,
                    &args,
                    &mut { STATE_BYTES },
                );
                let request = Request {
                    opcode: op,
                    arguments: &args,
                };
                let slow = facts.and_then(|facts| finish(&constants, &mut arena, request, facts));
                let slow = slow.map(|value| (text(&arena, value), value == values[0]));
                assert!(
                    slow.is_err() || found == slow,
                    "{op} {source:?} {part:?} {numbers:?}"
                );
            }
        }
    }

    #[test]
    fn a_search_that_lowers_on_its_way_answers_like_one_in_lowered_text() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut answers = 0;
        for round in 0..20_000 {
            let pieces = [&SEARCHED[..22], &SEARCHED, &SEARCHED[32..], &PIECES][round % 4];
            let source = random.text([6, 30, 200][round % 3], pieces);
            let mut arena = Arena::default();
            let constants = Constants::default();
            let text = arena.push_text(&source).unwrap();
            let whole = call(&constants, &mut arena, 3, &[text]).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            let lowered = values.text(whole).unwrap();
            let part: String = if round % 5 == 0 {
                random.text(2, &SEARCHED)
            } else {
                let letters = lowered.chars().skip(random.below(lowered.len() + 1));
                letters.take(1 + random.below(4)).collect()
            };
            let needle = arena.push_text(&part).unwrap();
            for (op, found) in [
                (11, contains_lowered(&source, &part).map(Value::Bool)),
                (74, find_lowered(&source, &part).map(Value::Int)),
            ] {
                if let Some(found) = found {
                    answers += 1;
                    let expected = call(&constants, &mut arena, op, &[whole, needle]);
                    assert_eq!(expected, Ok(found), "{op} {source:?} {part:?}");
                }
            }
        }
        assert!(answers > 5_000, "{answers}");
    }

    #[test]
    fn a_search_that_lowers_on_its_way_leaves_hard_texts_alone() {
        let near = "a".repeat(20) + "b" + &"a".repeat(20);
        for (text, part) in [
            ("a".repeat(MAX_BYTES).as_str(), near.as_str()),
            (&"a".repeat(MAX_BYTES + 1), "b"),
            ("\u{212a}", "k"),
            ("Ⓜ\u{200d}👩", "👩"),
            ("Aé", "é"),
            ("a", "A"),
        ] {
            assert_eq!(contains_lowered(text, part), None);
        }
    }

    #[test]
    fn letters_with_one_spelling_are_never_another_spelling() {
        let check = |text: String| {
            let whole = loom_strings::canonical(&text);
            let is_letter = whole.chars().count() == 1;
            assert!(
                whole == text || !is_letter || !has_one_spelling(&whole),
                "{text:?}"
            );
        };
        ('\0'..=char::MAX).for_each(|c| check(c.to_string()));
        for letter in ('\0'..'\u{3100}').filter(|c| c.is_alphabetic() || c.is_ascii()) {
            ('\u{300}'..'\u{370}').for_each(|mark| check(format!("{letter}{mark}")));
        }
    }

    #[test]
    fn position_is_the_first_place() {
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        for round in 0..60_000 {
            let pieces = [
                &["a", "b"][..],
                &["a", "a", "a", "a", "a", "a", "a", "b"],
                &["п", "р", "a"],
            ][round % 3];
            let text = random.text([20, 140, 400][round / 3 % 3], pieces);
            let part = random.text([3, 8, 60][round / 9 % 3], pieces);
            let found = position(&text, &part);
            assert_eq!(
                found,
                text.find(&part).filter(|_| !part.is_empty()),
                "{text:?} {part:?}"
            );
        }
    }

    #[test]
    fn long_and_joining_text_keeps_its_limits() {
        let constants = Constants::default();
        let long = "é".repeat(MAX_BYTES / 2 + 1);
        for (source, contains_is_known) in [
            (long.clone(), false),
            (long + "a", false),
            ("é\u{600}".to_owned(), true),
        ] {
            let mut arena = Arena::default();
            let source = arena.push_text(&source).unwrap();
            let part = arena.push_text("日").unwrap();
            assert!(call(&constants, &mut arena, 0, &[source]).is_ok());
            assert_eq!(
                call(&constants, &mut arena, 11, &[source, part]).is_ok(),
                contains_is_known
            );
            let part = arena.push_text("б").unwrap();
            assert_eq!(
                call(&constants, &mut arena, 11, &[source, part]),
                Ok(Value::Bool(false))
            );
        }
    }

    #[test]
    fn letters_that_join_answer_like_swift() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut answer = |op: u8, texts: &[&str]| {
            let texts = texts.iter().map(|text| arena.push_text(text).unwrap());
            let args: Vec<Value> = texts.collect();
            let found = call(&constants, &mut arena, op, &args).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            values.text(found).unwrap()
        };
        assert_eq!(answer(0, &["น้ำ"]), "1");
        assert_eq!(answer(20, &["น้ำz"]), "zน้ำ");
        assert_eq!(answer(74, &["น้ำใจ", "ใ"]), "1");
        assert_eq!(answer(11, &["น้ำ", "น้"]), "false");
        assert_eq!(answer(0, &["\u{600}1\u{600}क"]), "2");
        assert_eq!(answer(0, &["\u{1000}\u{1039}\u{1000}"]), "2");
        assert_eq!(answer(0, &["\u{f860}a"]), "2");
        assert_eq!(answer(0, &["\u{1100}\u{1100}\u{1161}"]), "1");
        assert_eq!(answer(0, &["क्षत्रिय"]), "3");
        assert_eq!(answer(11, &["\u{600}éAا\u{200d}пп", "пп"]), "true");
        assert_eq!(answer(11, &["\u{600}é", "é"]), "false");
        assert_eq!(answer(47, &["é\u{600}", ""]), "true");
    }

    #[test]
    fn long_code_points_keep_their_other_spelling() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let source = arena.push_text("a\u{1d15e}").unwrap();
        let part = arena.push_text("\u{1d157}\u{1d165}").unwrap();
        let found = call(&constants, &mut arena, 11, &[source, part]);
        assert_eq!(found, Ok(Value::Bool(true)));
    }

    #[test]
    fn unicode_borders_handle_prefix_and_suffix_like_swift() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let prefix_cases = [
            ("café", "cafe\u{301}", true),
            ("cafe\u{301}", "café", true),
            ("e\u{301}", "e", false),
            ("e\u{301}", "\u{301}", false),
            ("\u{301}a", "\u{301}", true),
            ("a\u{301}", "\u{301}", false),
            ("\u{301}\u{302}", "\u{301}", false),
            ("привет", "при", true),
            ("йод", "и\u{306}о", true),
            ("йод", "и", false),
            ("한글", "\u{1112}\u{1161}\u{11ab}", true),
            ("\u{1112}\u{1161}\u{11ab}글", "한", true),
            ("\u{1100}\u{1161}", "\u{1100}", false),
            ("\u{1100}\u{1161}", "\u{ac00}", true),
            ("\u{37e}ok", ";", true),
            (";ok", "\u{37e}", true),
            ("\u{212a}abc", "K", true),
            ("\u{1d15e}x", "\u{1d157}\u{1d165}", true),
            ("\u{00c5}x", "\u{212b}", true),
            ("e\u{301}\u{323}", "e\u{323}\u{301}", true),
            ("e\u{301}\u{302}", "e\u{302}\u{301}", false),
            ("🇺🇸abc", "🇺", false),
            ("🇺🇸abc", "🇺🇸", true),
            ("👍🏽ok", "👍", false),
            ("👍🏽ok", "👍🏽", true),
            ("a\r\n", "a\r", false),
            ("a\r\n", "\n", false),
            ("a\r\n", "\r\n", false),
            ("\r\n\r", "\r\n", true),
            ("a\r\n\u{301}", "a\r\n", true),
            ("a\r\n\u{301}", "a\r", false),
            ("é\u{600}", "é", true),
            ("\u{600}é", "\u{600}", false),
            ("e\u{301}\u{200c}", "e\u{301}", false),
            ("e\u{301}\u{200d}", "e\u{301}", false),
            ("น้ำ", "น้", false),
            ("", "", true),
            ("abc", "", true),
            ("", "a", false),
            ("a", "ab", false),
        ];
        for (source, part, expected) in prefix_cases {
            assert_eq!(
                super::borders(source, part, false),
                Some(expected),
                "prefix {source:?} {part:?}"
            );
            let s = arena.push_text(source).unwrap();
            let p = arena.push_text(part).unwrap();
            assert_eq!(
                crate::builtins::call(&constants, &mut arena, 46, &[s, p]),
                Ok(Value::Bool(expected)),
                "op 46 {source:?} {part:?}"
            );
            assert_eq!(
                call(&constants, &mut arena, 46, &[s, p]),
                Ok(Value::Bool(expected)),
                "table op 46 {source:?} {part:?}"
            );
        }
        let suffix_cases = [
            ("café", "cafe\u{301}", true),
            ("café", "e\u{301}", true),
            ("cafe\u{301}", "é", true),
            ("e\u{301}", "e", false),
            ("e\u{301}", "\u{301}", false),
            ("a\u{301}", "\u{301}", false),
            ("привет", "вет", true),
            ("мой", "ои\u{306}", true),
            ("мой", "и", false),
            ("한글", "\u{1100}\u{1173}\u{11af}", true),
            ("글\u{1112}\u{1161}\u{11ab}", "한", true),
            ("ok\u{37e}", ";", true),
            ("ok;", "\u{37e}", true),
            ("abc\u{212a}", "K", true),
            ("x\u{1d15e}", "\u{1d157}\u{1d165}", true),
            ("e\u{301}\u{323}", "e\u{323}\u{301}", true),
            ("e\u{301}\u{302}", "e\u{302}\u{301}", false),
            ("abc🇺🇸", "🇸", false),
            ("abc🇺🇸", "🇺🇸", true),
            ("🇺🇸🇺🇦", "🇦🇺", false),
            ("🇺🇸🇺🇦", "🇺🇦", true),
            ("ok👍🏽", "👍", false),
            ("ok👍🏽", "🏽", false),
            ("ok👍🏽", "👍🏽", true),
            ("a\r\n", "\n", false),
            ("a\r\n", "\r\n", true),
            ("\r\nb", "\nb", false),
            ("\r\n\r", "\r\n", false),
            ("a\r\n\u{301}", "\r\n", false),
            ("\u{600}é", "é", false),
            ("é\u{600}", "\u{600}", true),
            ("é\u{600}", "", true),
            ("", "", true),
            ("abc", "", true),
            ("", "é", false),
        ];
        for (source, part, expected) in suffix_cases {
            assert_eq!(
                super::borders(source, part, true),
                Some(expected),
                "suffix {source:?} {part:?}"
            );
            let s = arena.push_text(source).unwrap();
            let p = arena.push_text(part).unwrap();
            assert_eq!(
                crate::builtins::call(&constants, &mut arena, 47, &[s, p]),
                Ok(Value::Bool(expected)),
                "op 47 {source:?} {part:?}"
            );
            assert_eq!(
                call(&constants, &mut arena, 47, &[s, p]),
                Ok(Value::Bool(expected)),
                "table op 47 {source:?} {part:?}"
            );
        }
        let max_decomposed = "e\u{301}".repeat(MAX_BYTES / 3);
        let over_decomposed = "e\u{301}".repeat(MAX_BYTES / 3 + 1);
        let over_ascii = "a".repeat(MAX_BYTES + 1);
        for is_end in [false, true] {
            assert_eq!(super::borders(&max_decomposed, "é", is_end), Some(true));
            assert_eq!(super::borders(&over_decomposed, "é", is_end), None);
            assert_eq!(super::borders("é", &over_decomposed, is_end), None);
            assert_eq!(super::borders(&over_ascii, "é", is_end), None);
        }
        let over = arena.push_text(&over_decomposed).unwrap();
        let needle = arena.push_text("é").unwrap();
        for op in [46, 47] {
            assert!(crate::builtins::call(&constants, &mut arena, op, &[over, needle]).is_err());
        }
    }

    #[test]
    fn letters_inside_other_letters_are_passed_over() {
        let constants = Constants::default();
        for count in [1, 7, 8, 9, 30] {
            for (other, letter) in [("👍🏽", "👍"), ("🇺🇦", "🇦🇺")] {
                let mut arena = Arena::default();
                let source = arena.push_text(&(other.repeat(count) + letter)).unwrap();
                let part = arena.push_text(letter).unwrap();
                let start = Value::Int(0);
                let found = call(&constants, &mut arena, 74, &[source, part, start]);
                assert_eq!(found, Ok(Value::Int(count as i64)));
                let source = arena.push_text(&other.repeat(count)).unwrap();
                let found = call(&constants, &mut arena, 11, &[source, part]);
                assert_eq!(found, Ok(Value::Bool(false)));
            }
        }
    }

    #[test]
    fn unicode_find_and_contains_match_swift_clusters() {
        let cases = [
            ("café", "cafe\u{301}", 0, Some(0), Some(true)),
            ("café", "e\u{301}", 0, Some(3), Some(true)),
            ("cafe\u{301}", "é", 0, Some(3), Some(true)),
            ("cafe\u{301}", "é", 3, Some(3), Some(true)),
            ("cafe\u{301}", "é", 4, Some(-1), Some(false)),
            ("йод", "и\u{306}о", 0, Some(0), Some(true)),
            ("аи\u{306}од", "йо", 0, Some(1), Some(true)),
            ("аи\u{306}од", "йо", 1, Some(1), Some(true)),
            ("аи\u{306}од", "йо", 2, Some(-1), Some(false)),
            ("한글", "\u{1112}\u{1161}\u{11ab}", 0, Some(0), Some(true)),
            ("a\u{1112}\u{1161}\u{11ab}b", "한", 0, Some(1), Some(true)),
            ("a\u{1112}\u{1161}\u{11ab}b", "b", 2, Some(2), Some(true)),
            ("a\u{1112}\u{1161}\u{11ab}b", "b", 3, Some(-1), Some(false)),
            ("a\u{37e}b", ";", 0, Some(1), Some(true)),
            ("a;b", "\u{37e}", 0, Some(1), Some(true)),
            ("a;b", "\u{37e}", 2, Some(-1), Some(false)),
            ("e\u{301}", "e", 0, Some(-1), Some(false)),
            ("e\u{301}", "\u{301}", 0, Some(-1), Some(false)),
            ("a\u{323}\u{301}", "a\u{301}\u{323}", 0, Some(0), Some(true)),
            ("a\u{300}\u{301}", "a\u{301}\u{300}", 0, Some(-1), Some(false)),
            ("🇺🇸", "🇺", 0, Some(-1), Some(false)),
            ("a🇺🇸b", "🇺🇸", 1, Some(1), Some(true)),
            ("a🇺🇸b", "🇺🇸", 2, Some(-1), Some(false)),
            ("🇺🇦🇺🇸", "🇦🇺", 0, Some(-1), Some(false)),
            ("👩\u{200d}👧", "👩", 0, Some(-1), Some(false)),
            ("👩\u{200d}👧", "👧", 0, Some(-1), Some(false)),
            ("a👩\u{200d}👧b", "👩\u{200d}👧", 1, Some(1), Some(true)),
            ("a\r\nb", "\r", 0, Some(-1), Some(false)),
            ("a\r\nb", "\n", 0, Some(-1), Some(false)),
            ("a\r\nb", "\r\n", 0, Some(1), Some(true)),
            ("a\r\nb", "b", 1, Some(2), Some(true)),
            ("a\r\nb", "b", 3, Some(-1), Some(false)),
            ("café", "", 0, Some(0), Some(true)),
            ("café", "", 4, Some(4), Some(true)),
            ("café", "", 5, Some(-1), Some(true)),
            ("a\u{1100}\u{1161}", "", 2, Some(2), Some(true)),
            ("a\u{1100}\u{1161}", "", 3, Some(-1), Some(true)),
            ("ééé", "e\u{301}é", 0, Some(0), Some(true)),
            ("ééé", "e\u{301}é", 1, Some(1), Some(true)),
            ("ééé", "e\u{301}é", 2, Some(-1), Some(false)),
            ("\u{600}é", "é", 0, Some(-1), Some(false)),
            ("a\u{1d15e}", "\u{1d157}\u{1d165}", 0, Some(1), Some(true)),
            ("abab", "ab", 1, Some(2), Some(true)),
            ("aab", "ab", 0, Some(1), Some(true)),
            ("", "", 0, Some(0), Some(true)),
            ("", "", 1, Some(-1), Some(true)),
            ("", "é", 0, Some(-1), Some(false)),
        ];
        let constants = Constants::default();
        let mut arena = Arena::default();
        for (text, part, start, expected_find, expected_contains) in cases {
            assert_eq!(
                unicode_find(text, part, start),
                expected_find,
                "unicode_find({text:?}, {part:?}, {start})"
            );
            assert_eq!(
                find(text, part, start),
                expected_find,
                "find({text:?}, {part:?}, {start})"
            );
            if start == 0 {
                assert_eq!(
                    contains(text, part),
                    expected_contains,
                    "contains({text:?}, {part:?})"
                );
            }
            let h = arena.push_text(text).unwrap();
            let n = arena.push_text(part).unwrap();
            assert_eq!(
                crate::builtins::call(&constants, &mut arena, 74, &[h, n, Value::Int(start as i64)]),
                Ok(Value::Int(expected_find.unwrap())),
                "builtins op 74 ({text:?}, {part:?}, {start})"
            );
            assert_eq!(
                call(&constants, &mut arena, 74, &[h, n, Value::Int(start as i64)]),
                Ok(Value::Int(expected_find.unwrap())),
                "table op 74 ({text:?}, {part:?}, {start})"
            );
            if start == 0 {
                assert_eq!(
                    crate::builtins::call(&constants, &mut arena, 11, &[h, n]),
                    Ok(Value::Bool(expected_contains.unwrap())),
                    "builtins op 11 ({text:?}, {part:?})"
                );
                assert_eq!(
                    call(&constants, &mut arena, 11, &[h, n]),
                    Ok(Value::Bool(expected_contains.unwrap())),
                    "table op 11 ({text:?}, {part:?})"
                );
            }
        }
        let within = "e\u{301}".repeat(MAX_BYTES / 3);
        assert!(within.len() <= MAX_BYTES);
        assert_eq!(unicode_find(&within, "é", 10), Some(10));
        assert_eq!(find(&within, "é", 10), Some(10));
        assert_eq!(contains(&within, "é"), Some(true));
        let over = "e\u{301}".repeat(MAX_BYTES / 3 + 1);
        assert!(over.len() > MAX_BYTES);
        assert_eq!(unicode_find(&over, "é", 0), None);
        assert_eq!(find(&over, "é", 0), None);
        assert_eq!(find(&over, "é", 1), None);
        assert_eq!(contains(&over, "é"), None);
        assert_eq!(unicode_find("é", &over, 0), None);
        assert_eq!(find("é", &over, 0), None);
        assert_eq!(contains("é", &over), None);
        let over_h = arena.push_text(&over).unwrap();
        let needle = arena.push_text("é").unwrap();
        assert!(crate::builtins::call(&constants, &mut arena, 11, &[over_h, needle]).is_err());
        assert!(crate::builtins::call(&constants, &mut arena, 74, &[over_h, needle, Value::Int(0)]).is_err());
        assert!(crate::builtins::call(&constants, &mut arena, 74, &[over_h, needle, Value::Int(1)]).is_err());
    }
}
