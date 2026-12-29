use std::cell::RefCell;

pub fn clusters(source: &str) -> Vec<(u32, u32)> {
    let mut start = 0;
    loom_strings::characters(source)
        .map(|character| {
            let from = start;
            start += character.len() as u32;
            (from, start)
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn source_columns(source: &str) -> Vec<(u32, u32)> {
    let mut columns = Vec::with_capacity(source.len());
    let mut start = 0;
    while start < source.len() {
        let end = start + first_column(&source[start..]).len();
        columns.push((start as u32, end as u32));
        start = end;
    }
    columns
}

pub(crate) fn columns(mut source: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if source.is_empty() {
            return None;
        }
        let column = first_column(source);
        source = &source[column.len()..];
        Some(column)
    })
}

pub(crate) fn first_column(source: &str) -> &str {
    let length = if source.starts_with(['"', ')']) { 1 } else { loom_strings::character_length(source) };
    &source[..length]
}

pub(crate) fn extends(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8
        | 0x06EA..=0x06ED | 0x0900..=0x0903 | 0x093A..=0x093C | 0x093E..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C..=0x200D
        | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F
        | 0xE0100..=0xE01EF)
}

pub fn is_mark(c: char) -> bool {
    extends(c)
}

pub fn simple(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii() && b != b'\r')
}

pub fn count(text: &str) -> usize {
    if simple(text) { text.len() } else { loom_strings::characters(text).count() }
}

pub(crate) fn surely_splits(text: &str, at: usize) -> bool {
    match (text[..at].chars().next_back(), text[at..].chars().next()) {
        (Some(before), Some(after)) => loom_strings::splits_between(before, after),
        _ => true,
    }
}

pub(crate) fn find(text: &str, part: &str) -> Option<usize> {
    const SHORT: usize = 64;
    if text.len() > SHORT {
        return text.find(part);
    }
    let (text, part) = (text.as_bytes(), part.as_bytes());
    let Some((&first, rest)) = part.split_first() else { return Some(0) };
    let mut from = 0;
    while let Some(p) = text[from..].iter().position(|&b| b == first) {
        from += p + 1;
        match text.get(from..from + rest.len()) {
            Some(next) if next == rest => return Some(from - 1),
            Some(_) => {}
            None => return None,
        }
    }
    None
}

pub(crate) fn scratch<R>(build: impl FnOnce(&mut String) -> R) -> R {
    thread_local! {
        static SCRATCH: RefCell<String> = const { RefCell::new(String::new()) };
    }
    SCRATCH.with(|cell| match cell.try_borrow_mut() {
        Ok(mut text) => {
            text.clear();
            build(&mut text)
        }
        Err(_) => build(&mut String::new()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(source: &str) -> Vec<&str> {
        clusters(source).into_iter().map(|(s, e)| &source[s as usize..e as usize]).collect()
    }

    #[test]
    fn quotes_and_brackets_are_columns_of_their_own() {
        let source = "\"\u{301}\u{302}x)\u{200d}👩e\u{301}\r\n\u{600}\"";
        let columns: Vec<_> =
            source_columns(source).into_iter().map(|(s, e)| &source[s as usize..e as usize]).collect();
        assert_eq!(columns, ["\"", "\u{301}\u{302}", "x", ")", "\u{200d}", "👩", "e\u{301}", "\r\n", "\u{600}\""]);
    }

    #[test]
    fn a_short_text_is_searched_like_a_long_one() {
        let texts = ["", "a", "aab", "abcabd", "chen 12", "e\u{301}é", "ééé", &"ab".repeat(40), &"é".repeat(30)];
        let parts = ["", "a", "b", "ab", "abd", "aab", "n 1", "12", "é", "\u{301}é", "éé", "bab", "ba", "c"];
        for text in texts {
            for part in parts {
                assert_eq!(find(text, part), text.find(part), "{text:?} {part:?}");
            }
            for end in (0..=text.len()).filter(|&e| text.is_char_boundary(e)) {
                assert!(find(text, &text[..end]).is_some() && find(text, &text[end..]).is_some());
            }
        }
    }

    #[test]
    fn a_sure_split_is_the_edge_of_a_character() {
        let texts = [
            "e\u{301}x",
            "a\r\nb\r\r\n",
            "\n\u{301}",
            "🇮🇹🇫🇷",
            "👩\u{200D}💻!",
            "мир й",
            "กำ",
            "क्षत्रिय",
            "\u{1100}가\u{11a8}",
            "\u{600}1",
        ];
        for text in texts {
            let edges: Vec<usize> =
                clusters(text).iter().map(|&(start, _)| start as usize).chain([text.len()]).collect();
            for at in (0..=text.len()).filter(|&at| text.is_char_boundary(at)) {
                assert!(!surely_splits(text, at) || edges.contains(&at), "{text:?} {at}");
            }
        }
        assert!(surely_splits("мир", 2));
        assert!(!surely_splits("\u{1100}\u{1161}", 3) && !surely_splits("\u{304b}\u{3099}", 3));
    }

    #[test]
    fn diagnostic_ranges_reuse_earlier_rows_after_the_end_of_the_source() {
        let requests = [(3, 1), (6, 3), (2, 1), (0, 1), (2, 24), (3, 4), (1, 0)];
        assert_eq!(
            super::diagnostic_ranges("\n📦\r\nA9 x\n", requests),
            [5..7, 10..11, 1..3, 0..0, 3..4, 8..9, 0..1]
        );
    }

    #[test]
    fn joins_marks_line_ends_and_flags() {
        assert_eq!(split("e\u{301}x"), ["e\u{301}", "x"]);
        assert_eq!(split("a\r\nb\r\r\n"), ["a", "\r\n", "b", "\r", "\r\n"]);
        assert_eq!(split("\n\u{301}"), ["\n", "\u{301}"]);
        assert_eq!(split("🇮🇹🇫🇷"), ["🇮🇹", "🇫🇷"]);
        assert_eq!(split("👩\u{200D}💻!"), ["👩\u{200D}💻", "!"]);
    }
}

pub fn utf16_column(line: &str, column: u32) -> usize {
    columns(line).take(column.saturating_sub(1) as usize).map(|c| c.encode_utf16().count()).sum()
}

pub fn diagnostic_ranges(
    source: &str,
    locations: impl IntoIterator<Item = (u32, u32)>,
) -> Vec<std::ops::Range<usize>> {
    let mut pending = Some(source);
    let mut rows = Vec::new();
    let mut offset = 0;
    locations.into_iter().map(|(line, column)| {
        if line == 0 {
            return 0..0;
        }
        while rows.len() < line as usize {
            let Some(rest) = pending.take() else {
                return offset..offset + 1;
            };
            if let Some((head, tail)) = rest.split_once('\n') {
                rows.push((offset, head.strip_suffix('\r').unwrap_or(head)));
                offset += head.encode_utf16().count() + 1;
                pending = Some(tail);
            } else {
                rows.push((offset, rest));
                offset += rest.encode_utf16().count();
            }
        }
        let (start, text) = rows[line as usize - 1];
        let range = error_range(text, column);
        start + range.start..start + range.end
    }).collect()
}

pub fn error_range(line: &str, column: u32) -> std::ops::Range<usize> {
    let (mut units, mut current) = (0, 1);
    let mut rest = loom_strings::characters(line).skip_while(|character| {
        let is_before = current < column as usize;
        if is_before {
            units += character.encode_utf16().count();
            current += columns(character).count();
        }
        is_before
    });
    let first = rest.next().unwrap_or(" ");
    let mut length = first.encode_utf16().count();
    if crate::lexer::is_identifier_part(first) {
        let more = rest.take_while(|character| crate::lexer::is_identifier_part(character));
        length += more.map(|character| character.encode_utf16().count()).sum::<usize>();
    }
    units..units + length
}

pub(crate) fn is_letter(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_alphabetic)
}

pub(crate) fn is_number(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_numeric)
}

pub(crate) fn is_whitespace(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_whitespace)
}
