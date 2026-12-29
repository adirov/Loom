use super::numeric::exact_int;
use crate::binary::Constants;
use crate::letters;
use crate::model::Value::{self, *};
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, STRING_BYTES, Values};
use std::borrow::Cow;

pub(super) fn text(v: Values<'_>, value: Value) -> Result<Cow<'_, str>> {
    Ok(match value {
        Null => Cow::Borrowed(""),
        Bool(flag) => Cow::Borrowed(if flag { "true" } else { "false" }),
        String(id) => Cow::Borrowed(v.string(id)?),
        Spans(id) => Cow::Borrowed(v.string(v.spans(id)?.text)?),
        _ => Cow::Owned(v.text(value)?),
    })
}

pub(crate) fn utf16_count(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    let (chunks, tail) = text.as_bytes().as_chunks::<64>();
    let width = |&byte: &u8| u8::from((byte as i8) >= -64) + u8::from(byte >= 240);
    chunks
        .iter()
        .map(|bytes| usize::from(bytes.iter().map(width).sum::<u8>()))
        .sum::<usize>()
        + usize::from(tail.iter().map(width).sum::<u8>())
}

fn is_right_to_left_script(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}

pub fn contains_right_to_left(mut text: &str) -> bool {
    while text.as_bytes().first_chunk::<16>().is_some_and(|chunk| chunk.is_ascii()) {
        text = &text[16..];
    }
    text.chars().any(|c| c == '\u{200f}' || is_right_to_left_script(c))
}

pub(crate) fn strong_direction(paragraph: &str) -> Option<bool> {
    let mut isolates = 0usize;
    for c in paragraph.chars() {
        match c as u32 {
            0x2066..=0x2068 => isolates += 1,
            0x2069 => isolates = isolates.saturating_sub(1),
            _ if isolates != 0 => continue,
            0x200e => return Some(false),
            0x200f | 0x61c => return Some(true),
            _ if c.is_ascii_alphabetic() => return Some(false),
            _ if c.is_alphabetic() && loom_regex::is_letter(c) => {
                return Some(is_right_to_left_script(c));
            }
            _ => {}
        }
    }
    None
}

pub fn starts_right_to_left(text: &str) -> bool {
    strong_direction(text).unwrap_or(false)
}

pub(crate) fn is_right_to_left(text: &str) -> bool {
    utf16_count(text) <= 4096 && starts_right_to_left(text)
}

const GRAPHEMES: Error = Error::Unsupported("Swift grapheme boundaries");

fn plain(text: &str) -> Result<()> {
    if text.is_ascii() {
        Ok(())
    } else {
        Err(GRAPHEMES)
    }
}

fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    (0..=text.len())
        .filter(|&i| i == 0 || i == text.len() || &text.as_bytes()[i - 1..=i] != b"\r\n")
}

fn offset(text: &str, count: usize) -> usize {
    if text.as_bytes().contains(&b'\r') {
        boundaries(text).nth(count).unwrap_or(text.len())
    } else {
        count.min(text.len())
    }
}

fn cluster_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0 || i == bytes.len() || &bytes[i - 1..=i] != b"\r\n"
}

fn slice_graphemes(text: &str, from: usize, through: Option<usize>) -> Result<&str> {
    if text.len() > letters::MAX_BYTES {
        return Err(GRAPHEMES);
    }
    if through.is_some_and(|end| end <= from) {
        return Ok("");
    }
    if from == 0 && through.is_none() {
        return Ok(text);
    }
    let mut clusters = loom_strings::characters(text);
    let start: usize = clusters.by_ref().take(from).map(str::len).sum();
    let end = match through {
        Some(limit) => start + clusters.take(limit - from).map(str::len).sum::<usize>(),
        None => text.len(),
    };
    Ok(&text[start..end])
}

fn trim_graphemes(text: &str) -> Result<&str> {
    if text.len() > letters::MAX_BYTES {
        return Err(GRAPHEMES);
    }
    let mut start = text.len();
    let mut end = 0;
    let mut at = 0;
    for cluster in loom_strings::characters(text) {
        let next = at + cluster.len();
        if !cluster.starts_with(char::is_whitespace) {
            if start == text.len() {
                start = at;
            }
            end = next;
        }
        at = next;
    }
    if start == text.len() {
        Ok("")
    } else {
        Ok(&text[start..end])
    }
}

fn count_graphemes(text: &str) -> Result<usize> {
    if text.is_ascii() {
        return Ok(text.len() - text.matches("\r\n").count());
    }
    letters::count(text).ok_or(GRAPHEMES)
}

fn words_graphemes(text: &str) -> Result<Vec<&str>> {
    if text.len() > letters::MAX_BYTES {
        return Err(GRAPHEMES);
    }
    let mut parts = Vec::new();
    let mut start = None;
    let mut at = 0;
    for cluster in loom_strings::characters(text) {
        let next = at + cluster.len();
        if cluster.starts_with(char::is_whitespace) {
            if let Some(begin) = start.take() {
                parts.push(&text[begin..at]);
                if parts.len() > COLLECTION_LIMIT {
                    return Ok(parts);
                }
            }
        } else if start.is_none() {
            start = Some(at);
        }
        at = next;
    }
    if let Some(begin) = start {
        parts.push(&text[begin..at]);
    }
    Ok(parts)
}

pub(super) fn find(text: &str, needle: &str, start: usize) -> Result<i64> {
    if needle.is_empty() && start == 0 {
        return Ok(0);
    }
    if let Some(place) = letters::find(text, needle, start) {
        return Ok(place);
    }
    plain(text)?;
    plain(needle)?;
    let count = text.len() - text.matches("\r\n").count();
    if start > count {
        return Ok(-1);
    }
    if needle.is_empty() {
        return Ok(start as i64);
    }
    let byte = offset(text, start);
    if !text.as_bytes().contains(&b'\r') {
        return Ok(text[byte..].find(needle).map_or(-1, |i| (byte + i) as i64));
    }
    let haystack = text.as_bytes();
    let pat = needle.as_bytes();
    let mut failure = vec![0; pat.len()];
    let mut matched = 0;
    for i in 1..pat.len() {
        while matched > 0 && pat[i] != pat[matched] {
            matched = failure[matched - 1]
        }
        if pat[i] == pat[matched] {
            matched += 1
        }
        failure[i] = matched;
    }
    matched = 0;
    for (i, &b) in haystack.iter().enumerate().skip(byte) {
        while matched > 0 && b != pat[matched] {
            matched = failure[matched - 1]
        }
        if b == pat[matched] {
            matched += 1
        }
        if matched == pat.len() {
            let begin = i + 1 - matched;
            if cluster_boundary(haystack, begin) && cluster_boundary(haystack, i + 1) {
                return Ok((begin - text[..begin].matches("\r\n").count()) as i64);
            }
            matched = failure[matched - 1];
        }
    }
    Ok(-1)
}

pub(super) fn contains(text: &str, needle: &str) -> Result<bool> {
    match letters::contains(text, needle) {
        Some(found) => Ok(found),
        None => Ok(find(text, needle, 0)? >= 0),
    }
}

fn swift_cased(c: char) -> bool {
    let contains = |bounds: &[[u8; 4]]| {
        bounds.partition_point(|&edge| u32::from_le_bytes(edge) <= u32::from(c)) % 2 == 1
    };
    c.is_ascii()
        || contains(include_bytes!("cased.bin").as_chunks().0)
        || (cfg!(target_vendor = "apple")
            && contains(include_bytes!("cased-darwin.bin").as_chunks().0))
}

pub(crate) fn has_no_case(c: char) -> bool {
    matches!(c, '\0'..='\u{7f}' | '\u{600}'..='\u{109f}' | '\u{2e80}'..='\u{a63f}' | '\u{1f000}'..)
}

fn change_case<const UPPER: bool>(text: &str) -> Cow<'_, str> {
    let ascii = if UPPER {
        text.to_ascii_uppercase()
    } else {
        text.to_ascii_lowercase()
    };
    let bytes = text.as_bytes();
    let mut result = std::string::String::new();
    let (mut copied, mut at) = (0, 0);
    while let Some(&byte) = bytes.get(at) {
        if byte < 0x80 {
            let word = bytes[at..]
                .first_chunk()
                .map_or(!0, |word| u64::from_le_bytes(*word));
            at += ((word & 0x8080_8080_8080_8080).trailing_zeros() / 8).max(1) as usize;
            continue;
        }
        let start = at;
        let Some(c) = text[start..].chars().next() else {
            break;
        };
        at += c.len_utf8();
        let changed = match c {
            c if has_no_case(c) => continue,
            '\u{430}'..='\u{45f}' if !UPPER => continue,
            '\u{400}'..='\u{42f}' if UPPER => continue,
            '\u{410}'..='\u{42f}' => char::from_u32(c as u32 + 32),
            '\u{430}'..='\u{44f}' => char::from_u32(c as u32 - 32),
            _ => None,
        };
        let mut letters = [changed, None, None];
        if changed.is_none() {
            let (mut upper, mut lower) = (c.to_uppercase(), c.to_lowercase());
            letters = std::array::from_fn(|_| if UPPER { upper.next() } else { lower.next() });
            if letters == [Some(c), None, None] || !swift_cased(c) {
                continue;
            }
        }
        if copied == 0 {
            result.reserve(text.len());
        }
        result.push_str(&ascii[copied..start]);
        result.extend(letters.into_iter().flatten());
        copied = at;
    }
    if copied > 0 {
        result.push_str(&ascii[copied..]);
        Cow::Owned(result)
    } else if ascii == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(ascii)
    }
}

pub(super) fn transform(op: u8, source: &str) -> Result<Cow<'_, str>> {
    Ok(match op {
        2 | 3 if source.is_ascii() => {
            if op == 2 && source.bytes().any(|b| b.is_ascii_lowercase()) {
                Cow::Owned(source.to_ascii_uppercase())
            } else if op == 3 && source.bytes().any(|b| b.is_ascii_uppercase()) {
                Cow::Owned(source.to_ascii_lowercase())
            } else {
                Cow::Borrowed(source)
            }
        }
        2 => change_case::<true>(source),
        3 => change_case::<false>(source),
        24 => Cow::Borrowed(if source.is_ascii() {
            source.trim_matches(|c| matches!(c, ' ' | '\t'..='\r'))
        } else {
            match letters::trimmed(source) {
                Some(trimmed) => trimmed,
                None => trim_graphemes(source)?,
            }
        }),
        _ => return Err(Error::Builtin(op)),
    })
}

pub(super) fn ascii(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Option<Value>> {
    let v = Values { constants, arena };
    let &[a @ String(id), ref rest @ ..] = args else { return Ok(None) };
    let source = v.string(id)?;
    if !source.is_ascii() {
        return Ok(None);
    }
    let size = source.len();
    let changes = match op {
        2 => source.bytes().any(|b| b.is_ascii_lowercase()),
        3 => source.bytes().any(|b| b.is_ascii_uppercase()),
        _ => {
            let pad = match rest.get(1) {
                None => " ",
                Some(&String(id)) => v.string(id)?,
                _ => return Ok(None),
            };
            let &[pad] = pad.as_bytes() else { return Ok(None) };
            let width = rest.first().and_then(|&b| v.integer(b)).unwrap_or(0).clamp(0, STRING_BYTES as i64);
            let missing = (width as usize).saturating_sub(count_graphemes(source)?);
            if missing == 0 {
                return Ok(Some(a));
            }
            if size + missing > STRING_BYTES {
                return Ok(Some(Null));
            }
            let made = arena.written(|arena| {
                if op == 33 {
                    arena.write(constants, a)?;
                }
                arena.tail(missing).extend(std::iter::repeat_n(char::from(pad), missing));
                if op == 32 {
                    arena.write(constants, a)?;
                }
                Ok(())
            });
            return made.map(Some);
        }
    };
    if !changes {
        return Ok(Some(a));
    }
    let made = arena.written(|arena| {
        arena.write(constants, a)?;
        let text = arena.tail(0);
        let start = text.len() - size;
        if op == 2 {
            text[start..].make_ascii_uppercase();
        } else {
            text[start..].make_ascii_lowercase();
        }
        Ok(())
    });
    made.map(Some)
}

pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = args.first().copied().unwrap_or(Null);
    let b = args.get(1).copied().unwrap_or(Null);
    let c = args.get(2).copied().unwrap_or(Null);
    if op == 98 {
        let List(range) = a else { return Ok(Null) };
        let items = v.list(range)?;
        if items.len() > COLLECTION_LIMIT {
            return Ok(Null);
        }
        let mut out = std::string::String::with_capacity(items.len());
        for &item in items {
            let Some(scalar) = exact_int(item)
                .and_then(|i| u32::try_from(i).ok())
                .and_then(char::from_u32)
            else {
                return Ok(Null);
            };
            out.push(scalar);
        }
        return arena.string(out);
    }
    if (44..=47).contains(&op) || (96..=101).contains(&op) {
        if !matches!(a, String(_)) {
            return Ok(Null);
        }
    }
    let source = text(v, a)?;
    if matches!(op, 2 | 3 | 24) {
        let result = transform(op, &source)?;
        if matches!(a, String(_))
            && matches!(result, Cow::Borrowed(_))
            && result.len() == source.len()
        {
            return Ok(a);
        }
        return arena.string(result.into_owned());
    }
    if source.len() > STRING_BYTES {
        return Ok(Null);
    }
    let result = match op {
        20 => {
            if source.len() <= 1 || source == "\r\n" {
                return Ok(a);
            }
            if !source.is_ascii() {
                if source.len() > letters::MAX_BYTES {
                    return Err(GRAPHEMES);
                }
                let clusters: Vec<_> = loom_strings::characters(&source).collect();
                if clusters.len() <= 1 && matches!(a, String(_)) {
                    return Ok(a);
                }
                let mut out = std::string::String::with_capacity(source.len());
                for cluster in clusters.into_iter().rev() {
                    out.push_str(cluster);
                }
                out
            } else {
                let mut out = std::string::String::with_capacity(source.len());
                let mut end = source.len();
                while end > 0 {
                    let start = if source[..end].ends_with("\r\n") {
                        end - 2
                    } else {
                        end - 1
                    };
                    out.push_str(&source[start..end]);
                    end = start;
                }
                out
            }
        }
        31 => {
            let from = v.integer(b).unwrap_or(0).max(0) as usize;
            let through = v.integer(c).map(|n| n.max(0) as usize);
            let bytes = source.as_bytes();
            let (start, end) = if let Some(end) = through
                && end <= bytes.len()
                && from <= end
                && bytes[..(end + 1).min(bytes.len())].is_ascii()
                && !bytes[..end].contains(&b'\r')
            {
                (from, end)
            } else if !source.is_ascii() {
                let slice = match letters::slice(&source, from, through) {
                    Some(slice) => slice,
                    None => slice_graphemes(&source, from, through)?,
                };
                if slice.len() == source.len() && matches!(a, String(_)) {
                    return Ok(a);
                }
                return arena.string(slice.to_owned());
            } else {
                let start = offset(&source, from);
                (
                    start,
                    through
                        .map_or(source.len(), |n| offset(&source, n))
                        .max(start),
                )
            };
            if start == 0 && end == source.len() && matches!(a, String(_)) {
                return Ok(a);
            }
            let slice = &source[start..end];
            let mut short = [0; 32];
            if let Some(dest) = short.get_mut(..slice.len()) {
                dest.copy_from_slice(slice.as_bytes());
                return arena.push_text(std::str::from_utf8(dest).unwrap());
            }
            slice.to_owned()
        }
        32 | 33 => {
            let pad = if args.len() > 2 {
                text(v, c)?
            } else {
                Cow::Borrowed(" ")
            };
            let is_unicode = !source.is_ascii() || !pad.is_ascii();
            if is_unicode && (source.len() > letters::MAX_BYTES || pad.len() > letters::MAX_BYTES) {
                return Err(GRAPHEMES);
            }
            let width = v.integer(b).unwrap_or(0).clamp(0, STRING_BYTES as i64) as usize;
            let count = count_graphemes(&source)?;
            if width <= count || pad.is_empty() {
                if matches!(a, String(_)) {
                    return Ok(a);
                }
                source.into_owned()
            } else {
                let period = count_graphemes(&pad)?;
                let repeats = (width - count) / period;
                let rem = (width - count) % period;
                let tail = if pad.is_ascii() {
                    offset(&pad, rem)
                } else {
                    slice_graphemes(&pad, 0, Some(rem))?.len()
                };
                let Some(size) = repeats
                    .checked_mul(pad.len())
                    .and_then(|n| n.checked_add(source.len()))
                    .and_then(|n| n.checked_add(tail))
                    .filter(|&size| size <= STRING_BYTES)
                else {
                    return Ok(Null);
                };
                let mut out = std::string::String::with_capacity(size);
                if op == 33 {
                    out.push_str(&source)
                }
                for _ in 0..repeats {
                    out.push_str(&pad)
                }
                out.push_str(&pad[..tail]);
                if op == 32 {
                    out.push_str(&source)
                }
                out
            }
        }
        44 | 96 => {
            let parts: Vec<_> = if op == 44 {
                let String(id) = b else { return Ok(Null) };
                let separator = v.string(id)?;
                if separator.is_empty() || separator.len() > STRING_BYTES {
                    return Ok(Null);
                }
                source.split(separator).take(COLLECTION_LIMIT + 1).collect()
            } else if source.is_ascii() {
                source
                    .split(|c| matches!(c, ' ' | '\t'..='\r'))
                    .filter(|s| !s.is_empty())
                    .take(COLLECTION_LIMIT + 1)
                    .collect()
            } else {
                words_graphemes(&source)?
            };
            if parts.len() > COLLECTION_LIMIT {
                return Ok(Null);
            }
            if parts.len() == 1 && parts[0].len() == source.len() {
                return arena.list(&[a]);
            }
            let mut joined =
                std::string::String::with_capacity(parts.iter().map(|part| part.len()).sum());
            let ranges: Vec<_> = parts
                .into_iter()
                .map(|part| {
                    let start = joined.len();
                    joined.push_str(part);
                    start..joined.len()
                })
                .collect();
            let items = ranges
                .into_iter()
                .map(|range| arena.push_text(&joined[range]))
                .collect::<Result<Vec<_>>>()?;
            return arena.list(&items);
        }
        45 => {
            let (String(n), String(r)) = (b, c) else {
                return Ok(Null);
            };
            if args.len() != 3 {
                return Ok(Null);
            }
            let needle = v.string(n)?;
            let replacement = v.string(r)?;
            if let ([from], [to]) = (needle.as_bytes(), replacement.as_bytes()) {
                if from == to || !source.as_bytes().contains(from) {
                    return Ok(a);
                }
                return arena.string(source.replace(needle, replacement));
            }
            if needle.len() > STRING_BYTES || replacement.len() > STRING_BYTES {
                return Ok(Null);
            }
            if needle.is_empty() || replacement == needle {
                return Ok(a);
            }
            if needle.len() == 1 {
                let byte = needle.as_bytes()[0];
                if !source.as_bytes().contains(&byte) {
                    return Ok(a);
                }
                let count = source.bytes().filter(|&b| b == byte).count();
                let size = source.len() - count + count * replacement.len();
                if size > STRING_BYTES {
                    return Ok(Null);
                }
                let mut out = Vec::with_capacity(size);
                match replacement.as_bytes() {
                    [one, two] => {
                        for b in source.bytes() {
                            if b == byte {
                                out.push(*one);
                                out.push(*two);
                            } else {
                                out.push(b);
                            }
                        }
                    }
                    [] => out.extend(source.bytes().filter(|&b| b != byte)),
                    bytes => {
                        for b in source.bytes() {
                            if b == byte {
                                out.extend_from_slice(bytes);
                            } else {
                                out.push(b);
                            }
                        }
                    }
                }
                return arena.string(
                    std::string::String::from_utf8(out).map_err(|_| Error::InvalidReference)?,
                );
            }
            if !source.contains(needle) {
                return Ok(a);
            }
            if replacement.len() > needle.len() {
                let extra = replacement.len() - needle.len();
                let capacity = (STRING_BYTES - source.len()) / extra;
                if capacity < source.len() / needle.len()
                    && source.matches(needle).nth(capacity).is_some()
                {
                    return Ok(Null);
                }
            }
            source.replace(needle, replacement)
        }
        74 => {
            let String(id) = b else { return Ok(Null) };
            return Ok(Int(find(
                &source,
                v.string(id)?,
                v.integer(c).unwrap_or(0).max(0) as usize,
            )?));
        }
        105 => match loom_strings::capitalized(&source) {
            Cow::Borrowed(_) if matches!(a, String(_)) => return Ok(a),
            capitalized if capitalized.len() > STRING_BYTES => return Ok(Null),
            capitalized => capitalized.into_owned(),
        },
        108 => {
            let mode = match b {
                Null => "path",
                String(id) => v.string(id)?,
                _ => return Ok(Null),
            };
            let Some(encoded) = loom_strings::percent_encoded(&source, mode) else {
                return Ok(Null);
            };
            if encoded.len() > STRING_BYTES {
                return Ok(Null);
            }
            if matches!(encoded, Cow::Borrowed(_)) && matches!(a, String(_)) {
                return Ok(a);
            }
            encoded.into_owned()
        }
        97 => {
            let items: Vec<_> = source
                .chars()
                .take(COLLECTION_LIMIT + 1)
                .map(|c| Int(c as i64))
                .collect();
            return arena.list(&items);
        }
        99 => {
            let removed = |c: char| matches!(c, '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}');
            if !source.contains(removed) {
                return Ok(a);
            }
            source.chars().filter(|&c| !removed(c)).collect()
        }
        100 => {
            let String(id) = b else { return Ok(Null) };
            let modifier = v.string(id)?;
            if modifier.is_empty() {
                return Ok(a);
            }
            let count = source.matches('\u{200d}').count();
            let added = count.max(1) * modifier.len();
            if added > STRING_BYTES - source.len() {
                return Ok(Null);
            }
            let mut out = std::string::String::with_capacity(source.len() + added);
            for c in source.chars() {
                if c == '\u{200d}' {
                    out.push_str(modifier)
                }
                out.push(c);
            }
            if count == 0 {
                out.push_str(modifier)
            }
            out
        }
        _ => return Err(Error::Builtin(op)),
    };
    arena.string(result)
}

#[cfg(test)]
mod tests {
    use super::{GRAPHEMES, call, change_case, is_right_to_left, swift_cased};
    use crate::binary::Constants;
    use crate::letters;
    use crate::model::Value;
    use crate::values::{Arena, STRING_BYTES, Values};
    use std::borrow::Cow;

    #[test]
    fn search_matches_recorded_swift_character_offsets_and_membership() {
        let recorded = include_bytes!("../../tests/fixtures/swift-search.bin");
        let generator = |mut seed: u64| move |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let mut next = generator(7);
        let alphabet = [
            "a", "й", "и\u{306}", "и", "\u{306}", "é", "e\u{301}", "e", "\u{301}", "K",
            "\u{212A}", "한", "\u{1112}\u{1161}\u{11AB}", "하", "\u{11AB}", "が", "か\u{3099}", "\u{F900}", "豈", "س",
            "\u{64E}", "🎉", "👨", "\u{200D}", "🏽", "🇧", "🇷", "\r", "\n", " ",
            "কো", "ক", "\u{9C7}", "\u{9BE}", "\u{344}",
        ];
        let mut text = |bound| {
            (0..=next(bound)).map(|_| alphabet[next(alphabet.len())]).collect::<String>()
        };
        let (offsets, matches) = recorded.split_at(20_000);
        for &encoded in offsets {
            let input = text(10);
            let query = text(2);
            let expected = i64::from(encoded) - 1;
            assert_eq!(super::find(&input, &query, 0).unwrap(), expected, "{input:?} / {query:?}");
            assert_eq!(super::contains(&input, &query).unwrap(), expected >= 0, "{input:?} / {query:?}");
        }

        let mut position = 0_usize;
        let mut check = |value: &str, needle: &str| {
            let expected = matches[position / 8] & (1 << (position % 8)) != 0;
            assert_eq!(super::contains(value, needle).unwrap(), expected, "{value:?} / {needle:?}");
            position += 1;
        };
        let alphabet = [
            "a", "e", "s", "k", "K", " ", ";", "`", "<", "\r",
            "\n", "п", "р", "и", "й", "е", "ё", "Я", "é", "ß",
            "\u{301}", "\u{306}", "\u{308}", "\u{338}", "\u{200D}", "\u{FE0F}", "\u{600}", "\u{93C}", "\u{903}", "\u{212A}",
            "\u{37E}", "\u{1FEF}", "\u{AD}", "\u{85}", "👍", "🏽", "🇺", "🇦", "ا", "ل",
            "日", "ᄀ", "ᅡ", "क", "\u{94D}", "—", "…",
        ];
        let mut next = generator(0x5eed_cafe_babe_0004);
        let mut word = |min: usize, range: usize| {
            let n = min + next(range);
            (0..n).map(|_| alphabet[next(alphabet.len())]).collect::<String>()
        };
        for _ in 0..60_000 {
            check(&word(0, 10), &word(1, 3));
        }
        for after in alphabet {
            for before in alphabet {
                for needle in ["a", "s", "п", "и", "ри", "a s"] {
                    check(&format!("{before}{needle}{after}"), needle);
                    check(&format!("{needle}{before}{after}"), needle);
                    check(&format!("{before}{after}{needle}"), needle);
                }
            }
        }
        assert_eq!(position.div_ceil(8), matches.len());
    }

    #[test]
    fn plain_letters_are_changed_and_padded_like_any_other_text() {
        let whole = "z".repeat(STRING_BYTES - 1);
        let texts = [
            "", "a", "A", "f0", "FF", "a\r\nb", "\r", "\n", "Mixed Case, 16 b", "MIXED CASE, 16 B", "é", "aé", " ", "0", "ab", &whole,
        ];
        let filled = || {
            let mut arena = Arena::default();
            arena.app = true;
            let mut values = texts.map(|text| arena.push_text(text).unwrap()).to_vec();
            values.extend([Value::Null, Value::Int(7), Value::Double(-2.5), Value::Bool(true)]);
            (arena, values)
        };
        let constants = Constants::of_texts(&texts);
        let (mut arena, values) = filled();
        let (mut plain, _) = filled();
        let mut check = |op: u8, args: &[Value]| {
            let made = crate::builtin_table::call(&constants, &mut arena, op, args);
            assert_eq!(made, call(&constants, &mut plain, op, args), "{op} {args:?}");
            assert_eq!(arena.used_bytes(), plain.used_bytes(), "{op} {args:?}");
            if let Ok(made) = made {
                let text = |arena| Values { constants: &constants, arena }.text(made).unwrap();
                assert!(text(&arena) == text(&plain), "{op} {args:?}");
            }
        };
        let kept = (0..texts.len() as u32).map(|at| Value::String(crate::model::StringId(at)));
        let sources: Vec<_> = values.iter().copied().chain(kept).collect();
        for &source in &sources {
            for op in [2, 3] {
                check(op, &[source]);
                check(op, &[source]);
                check(op, &[source, Value::Null]);
            }
        }
        for &source in sources.iter().filter(|&&source| source != values[15] && source != sources[35]) {
            for op in [32, 33] {
                check(op, &[source]);
                for width in [-1, 0, 1, 2, 3, 17, 40, i64::MIN] {
                    check(op, &[source, Value::Int(width)]);
                    for &pad in &values[..15] {
                        check(op, &[source, Value::Int(width), pad]);
                    }
                    check(op, &[source, Value::Int(width), Value::Int(0)]);
                }
                check(op, &[source, values[13], values[13]]);
            }
        }
        for op in [2, 3, 32, 33] {
            check(op, &[]);
            check(op, &[Value::String(crate::model::StringId(99)), Value::Int(3)]);
        }
        for source in [values[1], values[5], values[15]] {
            for width in [STRING_BYTES as i64 - 1, STRING_BYTES as i64, i64::MAX] {
                check(32, &[source, Value::Int(width), values[13]]);
                check(33, &[source, Value::Int(width), values[13]]);
            }
        }
    }

    #[test]
    fn trim_handles_unicode_grapheme_clusters() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut trim = |input: &str| {
            let source = arena.push_text(input).unwrap();
            let result = call(&constants, &mut arena, 24, &[source]).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            (values.text(result).unwrap(), result == source)
        };

        assert_eq!(trim("\u{00A0}привет\u{3000}"), ("привет".into(), false));
        assert_eq!(trim(" \u{301}日本語\u{00A0}\u{301}"), ("日本語".into(), false));
        assert_eq!(trim(" \u{301}a\u{301} \u{301}"), ("a\u{301}".into(), false));
        assert_eq!(trim("\r\n\u{301}a\r\n\u{301}"), ("\u{301}a\r\n\u{301}".into(), false));
        assert_eq!(trim("\t\u{301}a\n\u{301}"), ("\u{301}a\n\u{301}".into(), false));
        assert_eq!(
            trim("\u{0085}\u{1680}\u{2000}\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}ё\u{00A0}"),
            ("ё".into(), false)
        );
        assert_eq!(trim("\u{200B}a\u{200B}"), ("\u{200B}a\u{200B}".into(), true));
        assert_eq!(trim(" \u{200B}a\u{200B} "), ("\u{200B}a\u{200B}".into(), false));
        assert_eq!(trim("\u{0600} a"), ("\u{0600} a".into(), true));
        assert_eq!(trim(" \u{301}\u{00A0}\u{3000}\r\n"), ("".into(), false));
        assert_eq!(trim(" \u{200D}a"), ("a".into(), false));
        assert_eq!(trim(" \u{301}🇺🇸\u{00A0}👨\u{200d}👩\u{200d}👧\u{3000}"), ("🇺🇸\u{00A0}👨\u{200d}👩\u{200d}👧".into(), false));
        assert_eq!(trim("🇺🇸👨\u{200d}👩\u{200d}👧"), ("🇺🇸👨\u{200d}👩\u{200d}👧".into(), true));
        assert_eq!(trim(" \u{301}e\u{301}\u{3000}"), ("e\u{301}".into(), false));

        let within = format!("{}e\u{301}", "\u{00A0}".repeat(letters::MAX_BYTES / 2 - 2));
        assert!(within.len() <= letters::MAX_BYTES);
        assert_eq!(trim(&within), ("e\u{301}".into(), false));

        let over = "e\u{301}".repeat(letters::MAX_BYTES / 3 + 1);
        assert!(over.len() > letters::MAX_BYTES);
        let source = arena.push_text(&over).unwrap();
        assert_eq!(call(&constants, &mut arena, 24, &[source]), Err(GRAPHEMES));
    }

    #[test]
    fn reverse_handles_unicode_grapheme_clusters() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut reverse = |input: &str| {
            let source = arena.push_text(input).unwrap();
            let result = call(&constants, &mut arena, 20, &[source]).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            (values.text(result).unwrap(), result == source)
        };

        assert_eq!(reverse("привет"), ("тевирп".into(), false));
        assert_eq!(reverse("日本語"), ("語本日".into(), false));
        assert_eq!(
            reverse("e\u{301}a\r\nb🇺🇸👨\u{200d}👩\u{200d}👧"),
            ("👨\u{200d}👩\u{200d}👧🇺🇸b\r\nae\u{301}".into(), false)
        );
        assert_eq!(reverse(" \u{301}x"), ("x \u{301}".into(), false));
        assert_eq!(reverse("a\u{200B}b"), ("b\u{200B}a".into(), false));
        assert_eq!(reverse("\u{00A0}x\u{3000}"), ("\u{3000}x\u{00A0}".into(), false));
        assert_eq!(reverse("🇺🇸"), ("🇺🇸".into(), true));
        assert_eq!(reverse("👨\u{200d}👩\u{200d}👧"), ("👨\u{200d}👩\u{200d}👧".into(), true));
        assert_eq!(reverse("e\u{301}"), ("e\u{301}".into(), true));
        assert_eq!(reverse("é"), ("é".into(), true));

        let within = format!("{}x", "e\u{301}".repeat(letters::MAX_BYTES / 3 - 1));
        assert!(within.len() <= letters::MAX_BYTES);
        let reversed_within = format!("x{}", "e\u{301}".repeat(letters::MAX_BYTES / 3 - 1));
        assert_eq!(reverse(&within), (reversed_within, false));

        let over = "e\u{301}".repeat(letters::MAX_BYTES / 3 + 1);
        assert!(over.len() > letters::MAX_BYTES);
        let source = arena.push_text(&over).unwrap();
        assert_eq!(call(&constants, &mut arena, 20, &[source]), Err(GRAPHEMES));
    }

    #[test]
    fn pad_handles_unicode_grapheme_clusters_and_limits() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut pad = |op: u8, input: &str, width: i64, fill: Option<&str>| {
            let source = arena.push_text(input).unwrap();
            let mut args = vec![source, Value::Int(width)];
            if let Some(fill) = fill {
                args.push(arena.push_text(fill).unwrap());
            }
            let result = call(&constants, &mut arena, op, &args).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            (values.text(result).unwrap(), result == source)
        };

        assert_eq!(pad(32, "прив", 6, Some("·")), ("··прив".into(), false));
        assert_eq!(pad(33, "прив", 6, Some("·")), ("прив··".into(), false));
        assert_eq!(pad(32, "日本", 5, Some("語テ")), ("語テ語日本".into(), false));
        assert_eq!(pad(33, "日本", 5, Some("語テ")), ("日本語テ語".into(), false));
        assert_eq!(pad(32, "e\u{301}", 4, Some("🇺🇸👨\u{200d}👩\u{200d}👧")), ("🇺🇸👨\u{200d}👩\u{200d}👧🇺🇸e\u{301}".into(), false));
        assert_eq!(pad(33, "e\u{301}", 4, Some("🇺🇸👨\u{200d}👩\u{200d}👧")), ("e\u{301}🇺🇸👨\u{200d}👩\u{200d}👧🇺🇸".into(), false));
        assert_eq!(pad(32, " \u{301}", 3, Some("\r\n\u{00A0}")), ("\r\n\u{00A0} \u{301}".into(), false));
        assert_eq!(pad(33, " \u{301}", 3, Some("\r\n\u{00A0}")), (" \u{301}\r\n\u{00A0}".into(), false));
        assert_eq!(pad(32, "a", 3, Some("\u{200B}\u{3000}")), ("\u{200B}\u{3000}a".into(), false));
        assert_eq!(pad(32, "🇺🇸", 3, None), ("  🇺🇸".into(), false));
        assert_eq!(pad(33, "🇺🇸", 3, None), ("🇺🇸  ".into(), false));
        assert_eq!(pad(32, "🇺🇸", 1, Some("🔥")), ("🇺🇸".into(), true));
        assert_eq!(pad(33, "🇺🇸", 5, Some("")), ("🇺🇸".into(), true));
        assert_eq!(pad(32, "a\r\nb", 4, Some("é")), ("éa\r\nb".into(), false));

        let source = arena.push_text("🇺🇸").unwrap();
        let emoji = arena.push_text("🔥").unwrap();
        assert_eq!(
            call(&constants, &mut arena, 32, &[source, Value::Int(STRING_BYTES as i64), emoji]),
            Ok(Value::Null)
        );
        assert_eq!(
            call(&constants, &mut arena, 33, &[source, Value::Int((STRING_BYTES / 4) as i64), emoji]),
            Ok(Value::Null)
        );

        let e_acute = arena.push_text("é").unwrap();
        assert_eq!(
            call(&constants, &mut arena, 32, &[source, Value::Int(1 + (STRING_BYTES as i64 - 8) / 2), e_acute])
                .map(|v| Values { constants: &constants, arena: &arena }.text(v).unwrap().len()),
            Ok(STRING_BYTES)
        );
        assert_eq!(
            call(&constants, &mut arena, 32, &[source, Value::Int(2 + (STRING_BYTES as i64 - 8) / 2), e_acute]),
            Ok(Value::Null)
        );

        let over = "e\u{301}".repeat(letters::MAX_BYTES / 3 + 1);
        let over_val = arena.push_text(&over).unwrap();
        let space = arena.push_text(" ").unwrap();
        assert_eq!(call(&constants, &mut arena, 32, &[over_val, Value::Int(10), space]), Err(GRAPHEMES));
        assert_eq!(call(&constants, &mut arena, 33, &[source, Value::Int(10), over_val]), Err(GRAPHEMES));
        assert_eq!(call(&constants, &mut arena, 32, &[space, Value::Int(10), over_val]), Err(GRAPHEMES));
        assert_eq!(call(&constants, &mut arena, 32, &[over_val, Value::Int(1), space]), Err(GRAPHEMES));
    }

    #[test]
    fn split_preserves_empty_fields_and_multibyte_text() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let source = arena.push_text("::👩‍🔬::::e\u{301}::").unwrap();
        let separator = arena.push_text("::").unwrap();
        let Value::List(range) = call(&constants, &mut arena, 44, &[source, separator]).unwrap()
        else {
            panic!("expected fields");
        };
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let fields = values.list(range).unwrap();
        let texts: Vec<_> = fields
            .iter()
            .map(|&field| values.text(field).unwrap())
            .collect();
        assert_eq!(texts, ["", "👩‍🔬", "", "e\u{301}", ""]);
        assert_eq!(fields[0], fields[2]);
        assert_eq!(fields[0], fields[4]);
    }

    #[test]
    fn replacing_single_bytes_keeps_the_limit_and_reuses_an_unchanged_string() {
        let c = Constants::default();
        let mut a = Arena::default();
        let body = "é".repeat((STRING_BYTES - 4) / 2);
        let source = a.string(format!("\n{body}\r\n\n")).unwrap();
        let newline = a.push_text("\n").unwrap();
        let space = a.push_text(" ").unwrap();
        let result = call(&c, &mut a, 45, &[source, newline, space]).unwrap();
        let Value::String(id) = result else { panic!() };
        let v = Values { constants: &c, arena: &a };
        assert_eq!(v.string(id).unwrap(), format!(" {body}\r  "));
        let before = a.used_bytes();
        assert_eq!(call(&c, &mut a, 45, &[result, newline, space]), Ok(result));
        assert_eq!(a.used_bytes(), before);
    }

    #[test]
    fn words_handles_unicode_grapheme_clusters() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut words = |input: &str| {
            let source = arena.push_text(input).unwrap();
            let result = call(&constants, &mut arena, 96, &[source]).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            let Value::List(range) = result else {
                panic!("expected list, got {result:?}");
            };
            let items = values.list(range).unwrap();
            let same = items.len() == 1 && items[0] == source;
            let strings: Vec<_> = items
                .iter()
                .map(|&item| values.text(item).unwrap())
                .collect();
            (strings, same)
        };

        assert_eq!(words("привет\u{00A0}мир"), (vec!["привет".into(), "мир".into()], false));
        assert_eq!(words("日本\u{3000}語"), (vec!["日本".into(), "語".into()], false));
        assert_eq!(
            words(" \u{301}a\u{00A0}b\u{200B}c\u{3000}d\r\n\u{301}e\u{0085}"),
            (vec!["a".into(), "b\u{200B}c".into(), "d".into(), "\u{301}e".into()], false)
        );
        assert_eq!(
            words("\u{0085}\u{1680}\u{2000}\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}"),
            (Vec::<String>::new(), false)
        );
        assert_eq!(
            words("🇺🇸\u{00A0}👨\u{200d}👩\u{200d}👧\r\ne\u{301}"),
            (vec!["🇺🇸".into(), "👨\u{200d}👩\u{200d}👧".into(), "e\u{301}".into()], false)
        );
        assert_eq!(words("日本語"), (vec!["日本語".into()], true));
        assert_eq!(words("a\u{200B}b"), (vec!["a\u{200B}b".into()], true));
        assert_eq!(words(" \u{301}\r\n\u{00A0}\u{3000}"), (Vec::<String>::new(), false));
        assert_eq!(words("\t\u{301}x\n\u{301}"), (vec!["\u{301}x".into(), "\u{301}".into()], false));

        let within = format!("{}e\u{301}", "a\u{00A0}".repeat(letters::MAX_BYTES / 3 - 2));
        assert!(within.len() <= letters::MAX_BYTES);
        assert_eq!(words(&within).0.last().map(String::as_str), Some("e\u{301}"));

        let over = "e\u{301}".repeat(letters::MAX_BYTES / 3 + 1);
        assert!(over.len() > letters::MAX_BYTES);
        let source = arena.push_text(&over).unwrap();
        assert_eq!(call(&constants, &mut arena, 96, &[source]), Err(GRAPHEMES));
    }

    #[test]
    fn slice_handles_unicode_grapheme_clusters() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut slice = |input: &str, from: Option<i64>, through: Option<i64>| {
            let source = arena.push_text(input).unwrap();
            let args = match (from, through) {
                (None, None) => vec![source],
                (Some(from), None) => vec![source, Value::Int(from)],
                (from, Some(through)) => vec![
                    source,
                    from.map_or(Value::Null, Value::Int),
                    Value::Int(through),
                ],
            };
            let result = call(&constants, &mut arena, 31, &args).unwrap();
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            (values.text(result).unwrap(), result == source)
        };

        assert_eq!(slice("привет", Some(1), Some(4)), ("рив".into(), false));
        assert_eq!(slice("日本語テスト", Some(1), Some(4)), ("本語テ".into(), false));
        assert_eq!(slice("e\u{301}x", Some(0), Some(1)), ("e\u{301}".into(), false));
        assert_eq!(slice("e\u{301}x", Some(1), Some(2)), ("x".into(), false));
        assert_eq!(slice("a\r\nbé", Some(0), Some(2)), ("a\r\n".into(), false));
        assert_eq!(slice("a\r\nbé", Some(1), Some(2)), ("\r\n".into(), false));
        assert_eq!(slice("a\r\nbé", Some(1), Some(3)), ("\r\nb".into(), false));
        assert_eq!(slice("a\r\nbé", Some(2), None), ("bé".into(), false));
        assert_eq!(slice("🇺🇸🇺🇦", Some(0), Some(1)), ("🇺🇸".into(), false));
        assert_eq!(slice("🇺🇸🇺🇦", Some(1), Some(2)), ("🇺🇦".into(), false));
        assert_eq!(slice("a👨\u{200d}👩\u{200d}👧b", Some(1), Some(2)), ("👨\u{200d}👩\u{200d}👧".into(), false));
        assert_eq!(slice("👍🏽é", Some(0), Some(1)), ("👍🏽".into(), false));
        assert_eq!(slice("👍🏽é", Some(1), Some(2)), ("é".into(), false));
        assert_eq!(slice("น้ำใจ", Some(0), Some(1)), ("น้ำ".into(), false));
        assert_eq!(slice("น้ำใจ", Some(1), None), ("ใจ".into(), false));
        assert_eq!(slice("क्षम", Some(0), Some(1)), ("क्ष".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(5), Some(8)), ("".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(2), Some(1)), ("".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(1), Some(1)), ("".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(0), Some(0)), ("".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(-2), Some(-1)), ("".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", None, Some(1)), ("e\u{301}".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(1), None), ("👍🏽".into(), false));
        assert_eq!(slice("e\u{301}👍🏽", Some(0), None), ("e\u{301}👍🏽".into(), true));
        assert_eq!(slice("e\u{301}👍🏽", Some(0), Some(2)), ("e\u{301}👍🏽".into(), true));
        assert_eq!(slice("e\u{301}👍🏽", Some(0), Some(10)), ("e\u{301}👍🏽".into(), true));

        let within = "e\u{301}".repeat(letters::MAX_BYTES / 3);
        assert!(within.len() <= letters::MAX_BYTES);
        assert_eq!(slice(&within, Some(0), Some(1)), ("e\u{301}".into(), false));

        let over = "e\u{301}".repeat(letters::MAX_BYTES / 3 + 1);
        assert!(over.len() > letters::MAX_BYTES);
        let source = arena.push_text(&over).unwrap();
        assert_eq!(
            call(&constants, &mut arena, 31, &[source, Value::Int(0), Value::Int(1)]),
            Err(GRAPHEMES)
        );
    }

    #[test]
    fn right_to_left_matches_swift_text_direction_cases() {
        for text in [
            "\u{05E2}\u{05D5}\u{05D3}",
            "\u{0627}\u{0644}\u{0645}\u{0632}\u{064A}\u{062F}",
            "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}",
            "\u{0710}\u{0712}",
            "\u{10D00}\u{10D01}",
            "12 \u{05E2}\u{05D5}\u{05D3}",
            "(\u{0627}\u{0644}\u{0645}\u{0632}\u{064A}\u{062F})",
            "\u{05D0} more",
            "\u{200F}more",
            "\u{2066}one \u{2068}two\u{2069}\u{2069} \u{05D0}",
            "\u{2069}\u{05D0}",
            "\u{0345}\u{2160}\u{05D0}",
        ] {
            assert!(is_right_to_left(text), "{text:?}");
        }
        for text in [
            "",
            "more",
            "ещё",
            "更多",
            "เพิ่ม",
            "12:45",
            "...",
            "😀",
            "12 more",
            "more \u{05D0}",
            "\u{200E}\u{05D0}",
            "\u{0661}\u{0662} more",
            "\u{05B0}ещё",
            "\u{2067}\u{05D0}\u{2069} more",
            "1 \u{2067}\u{05D0} more",
        ] {
            assert!(!is_right_to_left(text), "{text:?}");
        }
        assert!(is_right_to_left(&"\u{05D0}".repeat(4096)));
        assert!(["a \u{5d0} b", "a\u{200f}", "\u{1e900}"].into_iter().all(super::contains_right_to_left));
        for n in [15, 16, 17, 31, 32, 33] {
            let prefix = "a".repeat(n);
            assert!(!super::contains_right_to_left(&prefix));
            assert!(super::contains_right_to_left(&format!("{prefix}\u{061c}")));
            assert!(super::contains_right_to_left(&format!("{prefix}🪐\u{200f}")));
        }
        assert!(!super::contains_right_to_left("a\u{200e} \u{4e2d}"));
        assert!(!is_right_to_left(&"\u{05D0}".repeat(4097)));
        assert!(is_right_to_left(&"\u{10D00}".repeat(2048)));
        assert!(!is_right_to_left(&"\u{10D00}".repeat(2049)));
    }

    #[test]
    fn every_letter_changes_its_case_like_before() {
        let slow = |text: &str, is_upper: bool| -> String {
            let change = |c: char| -> String {
                if is_upper {
                    c.to_uppercase().collect()
                } else {
                    c.to_lowercase().collect()
                }
            };
            text.chars()
                .map(|c| {
                    if swift_cased(c) {
                        change(c)
                    } else {
                        c.to_string()
                    }
                })
                .collect()
        };
        for c in '\0'..=char::MAX {
            for text in [format!("{c}"), format!("aB{c}é{c}ZÉ, maybe LATER{c}")] {
                let found = [change_case::<true>(&text), change_case::<false>(&text)];
                for (found, is_upper) in found.into_iter().zip([true, false]) {
                    assert_eq!(found, slow(&text, is_upper));
                    assert_eq!(matches!(found, Cow::Borrowed(_)), found == text);
                }
            }
        }
    }
}
