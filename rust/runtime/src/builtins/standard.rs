use crate::binary::Constants;
use crate::model::Value::{self, *};
use crate::values::{Arena, Error, Result, Values};
use std::borrow::Cow;
use std::string::String as Text;

fn currency(amount: i64, name: &str, trim: bool) -> Text {
    let mut code = [0u8; 3];
    if name.len() == 3 && name.is_ascii() {
        code.copy_from_slice(name.as_bytes());
        code.make_ascii_uppercase();
    } else if name.len() <= 12
        && name.bytes().any(|b| b.is_ascii_lowercase())
        && let Ok(bytes) = name.to_uppercase().as_bytes().try_into()
    {
        code = bytes;
    }
    let code = &code;
    let (prefix, suffix, group, decimal, places) = include!("currency_data.rs");
    let magnitude = amount.unsigned_abs();
    let mut digits = [b'0'; 20];
    let mut start = digits.len();
    let mut n = magnitude;
    loop {
        start -= 1;
        digits[start] += (n % 10) as u8;
        n /= 10;
        if n == 0 && start < digits.len() - places {
            break;
        }
    }
    let end = digits.len() - places;
    let mut last = digits.len();
    if trim {
        while last > end && digits[last - 1] == b'0' {
            last -= 1;
        }
    }
    let mut result = Text::with_capacity(40);
    if amount < 0 {
        result.push('-');
    }
    result.push_str(prefix);
    for (i, &digit) in digits.iter().enumerate().take(end).skip(start) {
        if i > start && (end - i).is_multiple_of(3) {
            result.push_str(group);
        }
        result.push(char::from(digit));
    }
    if last > end {
        result.push_str(decimal);
        for &digit in &digits[end..last] {
            result.push(char::from(digit));
        }
    }
    result.push_str(suffix);
    result
}

fn bytes(n: f64) -> Text {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n.max(0.0);
    let mut i = 0;
    while value >= 1024.0 && i + 1 < units.len() {
        value /= 1024.0;
        i += 1;
    }
    if i == 0 {
        return format!("{} B", value as u64);
    }
    let scaled = (value * 10.0).round();
    if scaled < 9007199254740992.0 {
        let n = scaled as u64;
        return if n.is_multiple_of(10) {
            format!("{} {}", n / 10, units[i])
        } else {
            format!("{}.{} {}", n / 10, n % 10, units[i])
        };
    }
    let shown = scaled / 10.0;
    if shown.trunc() == shown {
        format!("{shown:.0} {}", units[i])
    } else {
        format!("{shown:.1} {}", units[i])
    }
}

fn duration(seconds: f64, arena: &mut Arena) -> Result<Value> {
    fn pair(n: u32) -> [u8; 2] {
        [b'0' + (n / 10) as u8, b'0' + (n % 10) as u8]
    }

    let n = seconds.clamp(0.0, 1e9) as u32;
    let (h, m, s) = (n / 3600, n / 60 % 60, n % 60);
    let mut clock = *b"000000:00:00";
    clock[10..].copy_from_slice(&pair(s));
    clock[7..9].copy_from_slice(&pair(m));
    let mut start = if m < 10 { 8 } else { 7 };
    if h > 0 {
        start = 6;
        let mut hours = h;
        while hours != 0 {
            start -= 1;
            clock[start] += (hours % 10) as u8;
            hours /= 10;
        }
    }
    arena.push_text(std::str::from_utf8(&clock[start..]).unwrap())
}

const DECIMAL_BASES: [u32; 77] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50, 0x11D50, 0x11DA0,
    0x11DE0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE, 0x1D7D8, 0x1D7E2,
    0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

pub(crate) fn decimal_digit(ch: char) -> Option<u8> {
    let code = u32::from(ch);
    let idx = DECIMAL_BASES.partition_point(|&base| base <= code);
    let base = *DECIMAL_BASES.get(idx.checked_sub(1)?)?;
    let offset = code - base;
    (offset < 10).then(|| b'0' + offset as u8)
}

fn unicode_digits(text: &str) -> impl Iterator<Item = u8> {
    loom_strings::characters(text).filter_map(|cluster| {
        let mut chars = cluster.chars();
        let ch = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        decimal_digit(ch)
    })
}

fn digit_number(digits: impl Iterator<Item = u8>) -> Value {
    let mut n = None;
    for digit in digits.take(18) {
        n = Some(n.unwrap_or(0i64) * 10 + i64::from(digit - b'0'));
    }
    n.map_or(Null, Int)
}

pub(crate) fn call(c: &Constants<'_>, a: &mut Arena, name: &str, args: &[Value]) -> Result<Value> {
    resolve(c, a, name, args, &[])
}

fn string_reply(v: Values<'_>, facts: &[Value]) -> Result<Value> {
    match facts {
        [Null] => Ok(Null),
        [s @ String(id)] => {
            v.string(*id)?;
            Ok(*s)
        }
        [] => Err(Error::Unsupported("Foundation formatter")),
        _ => Err(Error::InvalidReference),
    }
}

fn named_day(c: &Constants<'_>, a: &mut Arena, seconds: f64, facts: &[Value]) -> Result<Value> {
    let v = Values {
        constants: c,
        arena: a,
    };
    let [
        original @ String(full),
        now,
        Int(offset),
        Int(current),
        String(name),
        Bool(numeric),
        Int(start),
        Int(end),
    ] = facts
    else {
        return string_reply(v, facts);
    };
    let text = v.string(*full)?;
    let name = v.string(*name)?;
    let now = v
        .double(*now)
        .filter(|n| n.abs() < 1e12)
        .ok_or(Error::InvalidReference)?;
    if offset.unsigned_abs() > 64800 || current.unsigned_abs() > 64800 {
        return Err(Error::InvalidReference);
    }
    let day = |s: f64, offset: i64| {
        let instant = (s - super::locale::EPOCH).floor() as i64;
        (instant + offset).div_euclid(86400)
    };
    if *numeric
        || (*start, *end) == (-1, -1)
        || day(seconds, *offset).abs_diff(day(now, *current)) > 2
    {
        return Ok(*original);
    }
    let first = usize::try_from(*start).map_err(|_| Error::InvalidReference)?;
    let last = usize::try_from(*end).map_err(|_| Error::InvalidReference)?;
    let written = text
        .get(first..last)
        .filter(|s| !s.is_empty())
        .ok_or(Error::InvalidReference)?;
    if written == name {
        return Ok(*original);
    }
    let length = text.len() - written.len() + name.len();
    if length > crate::values::STRING_BYTES {
        return Ok(Null);
    }
    let mut result = Text::with_capacity(length);
    result.push_str(&text[..first]);
    result.push_str(name);
    result.push_str(&text[last..]);
    a.string(result)
}

fn canonical_pattern(needle: &str) -> Option<(Vec<Cow<'_, str>>, Vec<usize>)> {
    let pat: Vec<_> = loom_strings::characters(needle)
        .map(loom_strings::canonical)
        .collect();
    if pat.is_empty() {
        return None;
    }
    let mut failure = vec![0usize; pat.len()];
    let mut matched = 0usize;
    for i in 1..pat.len() {
        while matched > 0 && pat[i].as_ref() != pat[matched].as_ref() {
            matched = failure[matched - 1];
        }
        if pat[i].as_ref() == pat[matched].as_ref() {
            matched += 1;
        }
        failure[i] = matched;
    }
    Some((pat, failure))
}

fn find_utf16(source: &str, needle: &str) -> Option<usize> {
    let (pat, failure) = canonical_pattern(needle)?;
    let mut starts = vec![0usize; pat.len()];
    let mut utf16_pos = 0usize;
    let mut matched = 0usize;
    for (idx, cluster) in loom_strings::characters(source).enumerate() {
        starts[idx % pat.len()] = utf16_pos;
        let canonical = loom_strings::canonical(cluster);
        while matched > 0 && canonical.as_ref() != pat[matched].as_ref() {
            matched = failure[matched - 1];
        }
        if canonical.as_ref() == pat[matched].as_ref() {
            matched += 1;
            if matched == pat.len() {
                return Some(starts[(idx + 1 - pat.len()) % pat.len()]);
            }
        }
        utf16_pos += cluster.encode_utf16().count();
    }
    None
}

fn replace_native(source: &str, needle: &str, replacement: &str) -> MatchResult {
    let Some((pat, failure)) = canonical_pattern(needle) else {
        return MatchResult::Original;
    };
    let mut starts = vec![0usize; pat.len()];
    let mut output = Text::new();
    let replacement_units = replacement.encode_utf16().count();
    let mut byte_pos = 0usize;
    let mut cursor = 0usize;
    let mut utf16_len = 0usize;
    let mut matched = 0usize;
    let mut changed = false;
    for (idx, cluster) in loom_strings::characters(source).enumerate() {
        starts[idx % pat.len()] = byte_pos;
        let canonical = loom_strings::canonical(cluster);
        while matched > 0 && canonical.as_ref() != pat[matched].as_ref() {
            matched = failure[matched - 1];
        }
        if canonical.as_ref() == pat[matched].as_ref() {
            matched += 1;
            if matched == pat.len() {
                let lo = starts[(idx + 1 - pat.len()) % pat.len()];
                let hi = byte_pos + cluster.len();
                let slice = &source[cursor..lo];
                utf16_len += slice.encode_utf16().count() + replacement_units;
                if utf16_len > 65536 {
                    return MatchResult::Missing;
                }
                if &source[lo..hi] != replacement {
                    changed = true;
                }
                output.push_str(slice);
                output.push_str(replacement);
                cursor = hi;
                matched = 0;
            }
        }
        byte_pos += cluster.len();
    }
    if cursor == 0 || !changed {
        return MatchResult::Original;
    }
    let tail = &source[cursor..];
    if utf16_len + tail.encode_utf16().count() > 65536 {
        return MatchResult::Missing;
    }
    output.push_str(tail);
    MatchResult::Replaced(output)
}

enum MatchResult {
    Missing,
    Original,
    Index(i64),
    Replaced(Text),
}
fn ranges(
    v: Values<'_>,
    facts: &[Value],
    source: &str,
    replacement: Option<&str>,
) -> Result<MatchResult> {
    let [List(id)] = facts else {
        return Err(Error::Unsupported("Foundation string ranges"));
    };
    let parts = v.list(*id)?;
    if parts.len() % 2 != 0 || parts.len() > 131072 {
        return Err(Error::InvalidReference);
    }
    if parts.is_empty() {
        return Ok(if replacement.is_none() {
            MatchResult::Missing
        } else {
            MatchResult::Original
        });
    }
    let mut output = Text::new();
    let replacement_units = replacement.map_or(0, |text| text.encode_utf16().count());
    let mut cursor = 0usize;
    let mut length = 0;
    for pair in parts.chunks_exact(2) {
        let [Int(lo), Int(hi)] = pair else {
            return Err(Error::InvalidReference);
        };
        let (lo, hi) = (
            usize::try_from(*lo).map_err(|_| Error::InvalidReference)?,
            usize::try_from(*hi).map_err(|_| Error::InvalidReference)?,
        );
        let slice = source.get(cursor..lo).ok_or(Error::InvalidReference)?;
        if hi <= lo || !source.is_char_boundary(hi) {
            return Err(Error::InvalidReference);
        }
        let Some(replacement) = replacement else {
            return Ok(MatchResult::Index(slice.encode_utf16().count() as i64));
        };
        length += slice.encode_utf16().count() + replacement_units;
        if length > 65536 {
            return Ok(MatchResult::Missing);
        }
        output.push_str(slice);
        output.push_str(replacement);
        cursor = hi;
    }
    let tail = &source[cursor..];
    if length + tail.encode_utf16().count() > 65536 {
        return Ok(MatchResult::Missing);
    }
    output.push_str(tail);
    Ok(MatchResult::Replaced(output))
}

fn is_whitespace_or_newline(c: char) -> bool {
    matches!(
        c as u32,
        0x0009..=0x000D
            | 0x0020
            | 0x0085
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200B
            | 0x2028..=0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

fn trimmed_bounds(text: &str) -> (usize, usize) {
    let start = text
        .char_indices()
        .find(|&(_, ch)| !is_whitespace_or_newline(ch))
        .map_or(text.len(), |(i, _)| i);
    let rest = &text[start..];
    let mut end = rest.len();
    while end > 0 {
        let mut after = None;
        let mut cluster_start = end;
        for ch in rest[..end].chars().rev() {
            if after.is_some_and(|after| loom_strings::splits_between(ch, after)) {
                break;
            }
            cluster_start -= ch.len_utf8();
            after = Some(ch);
        }
        while cluster_start < end {
            let len = loom_strings::character_length(&rest[cluster_start..end]);
            if cluster_start + len >= end {
                break;
            }
            cluster_start += len;
        }
        let cluster = &rest[cluster_start..end];
        if let Some((offset, _)) = cluster
            .char_indices()
            .find(|&(_, ch)| is_whitespace_or_newline(ch))
        {
            end = cluster_start + offset;
        } else {
            break;
        }
    }
    (start, start + end)
}

fn trim_characters_native(source: &str) -> Cow<'_, str> {
    if source.is_ascii() {
        return Cow::Borrowed(source.trim_matches(char::is_whitespace));
    }
    if source.contains('\u{2028}') {
        let normalized = source.replace('\u{2028}', "\n");
        let (start, end) = trimmed_bounds(&normalized);
        return Cow::Owned(normalized[start..end].to_owned());
    }
    let (start, end) = trimmed_bounds(source);
    Cow::Borrowed(&source[start..end])
}

fn trimmed<'s>(v: Values<'_>, s: &'s str, facts: &[Value]) -> Result<&'s str> {
    if s.is_ascii() {
        return Ok(s.trim_matches(char::is_whitespace));
    }
    let [String(id)] = facts else {
        return Err(Error::Unsupported(
            "Foundation whitespace and character boundaries",
        ));
    };
    let mut flags = v.string(*id)?.bytes();
    let mut start = 0;
    let mut end = 0;
    let mut trailing = false;
    for (i, ch) in s.char_indices() {
        let Some(flag @ b'A'..=b'D') = flags.next() else {
            return Err(Error::InvalidReference);
        };
        if i == 0 && flag & 1 != 0 {
            return Err(Error::InvalidReference);
        }
        let next = i + ch.len_utf8();
        if start == i && flag >= b'C' {
            start = next;
            end = start;
            continue;
        }
        if flag & 1 == 0 {
            trailing = false;
        }
        trailing |= flag >= b'C';
        if !trailing {
            end = next;
        }
    }
    if flags.next().is_some() {
        return Err(Error::InvalidReference);
    }
    Ok(&s[start..end])
}

pub(crate) fn resolve(
    c: &Constants<'_>,
    a: &mut Arena,
    name: &str,
    args: &[Value],
    facts: &[Value],
) -> Result<Value> {
    let v = Values {
        constants: c,
        arena: a,
    };
    let first = args.first().copied().unwrap_or(Null);
    let second = args.get(1).copied().unwrap_or(Null);
    let text = match name {
        "format.languageName" | "format.regionName" | "format.scriptName" => {
            if args.len() > 2
                || !matches!(first,String(id) if (1..=32).contains(&v.string(id)?.len()))
                || second != Null
                    && !matches!(second,String(id) if (1..=64).contains(&v.string(id)?.len()))
            {
                return Ok(Null);
            }
            let value = string_reply(v, facts)?;
            if matches!(value,String(id) if v.string(id)?.is_empty()) {
                return Ok(Null);
            }
            return Ok(value);
        }
        "text.glyphCount" => {
            let source = super::text::text(v, first)?;
            return Ok(match super::emoji::glyph_count(&source) {
                Some(count) => Int(count as i64),
                None => Null,
            });
        }
        "text.rightToLeft" => {
            let source = super::text::text(v, first)?;
            return Ok(Bool(super::text::is_right_to_left(&source)));
        }
        "text.withoutEmoji" => {
            let source = super::text::text(v, first)?;
            if source.is_ascii() {
                return if matches!(first, String(_)) {
                    Ok(first)
                } else {
                    a.string(source.into_owned())
                };
            }
            let removed = if facts.is_empty() {
                super::emoji::without_native(&source)
            } else {
                let [String(id)] = facts else {
                    return Err(Error::Unsupported("Unicode emoji properties"));
                };
                super::emoji::without(&source, v.string(*id)?.as_bytes())?
            };
            match removed {
                Some(s) => s,
                None if matches!(first, String(_)) => return Ok(first),
                None => source.into_owned(),
            }
        }
        "time.dayStart" => return super::locale::day_start(v, args, facts),
        "time.tzOffset" | "time.dateParts" => {
            let n = v.double(first).filter(|n| n.abs() < 1e12);
            if name == "time.dateParts" && n.is_none() {
                return Ok(Null);
            }
            let utc = name == "time.dateParts" && v.truth(second)?;
            if name == "time.dateParts" && facts.len() == 9 {
                return super::format_host::calendar_fields(c, a, facts, false);
            }
            let offset = if utc {
                0
            } else {
                let [Int(offset)] = facts else {
                    return Err(Error::Unsupported("system timezone"));
                };
                if offset.unsigned_abs() > 86400 {
                    return Err(Error::InvalidReference);
                }
                *offset
            };
            if name == "time.tzOffset" {
                return Ok(Int(offset));
            }
            return super::locale::date_parts(
                c,
                a,
                n.ok_or(Error::InvalidReference)?,
                offset as i32,
                false,
            );
        }
        "text.double" => {
            let [String(id)] = args else { return Ok(Null) };
            let input = v.string(*id)?;
            if input.len() > 1024 {
                return Ok(Null);
            }
            return Ok(super::numeric::parse_double(input)
                .filter(|n| n.is_finite())
                .map_or(Null, Double));
        }
        "text.number" | "text.digits" => {
            let s = super::text::text(v, first)?;
            let properties = if s.is_ascii() {
                s.as_ref()
            } else if facts.is_empty() {
                let digits = unicode_digits(&s);
                if name == "text.number" {
                    return Ok(digit_number(digits));
                }
                return a.string(digits.map(char::from).collect());
            } else {
                let [String(id)] = facts else {
                    return Err(Error::Unsupported("Unicode decimal digit values"));
                };
                let props = v.string(*id)?;
                if props.len() > s.len() || !props.bytes().all(|b| b == b'-' || b.is_ascii_digit())
                {
                    return Err(Error::InvalidReference);
                }
                props
            };
            let digits = properties.bytes().filter(u8::is_ascii_digit);
            if name == "text.number" {
                return Ok(digit_number(digits));
            }
            if matches!(first, String(_)) && s.bytes().all(|b| b.is_ascii_digit()) {
                return Ok(first);
            }
            digits.map(char::from).collect()
        }
        "text.find" | "text.replacing" | "text.trimCharacters" => {
            let arity = match name {
                "text.find" => 2,
                "text.replacing" => 3,
                _ => 1,
            };
            if args.len() != arity {
                return Ok(Null);
            }
            let mut texts = [""; 3];
            for (dest, &value) in texts.iter_mut().zip(args) {
                let String(id) = value else { return Ok(Null) };
                *dest = v.string(id)?;
                if dest.encode_utf16().count() > 65536 {
                    return Ok(Null);
                }
            }
            let [s, needle, replacement] = texts;
            if name == "text.find" && needle.is_empty() {
                return Ok(Null);
            }
            if name == "text.replacing" && needle.is_empty() {
                return Ok(first);
            }
            if name == "text.trimCharacters" {
                if facts.is_empty() {
                    return match trim_characters_native(s) {
                        Cow::Borrowed(trimmed) if trimmed.len() == s.len() => Ok(first),
                        trimmed => a.string(trimmed.into_owned()),
                    };
                }
                let trimmed = trimmed(v, s, facts)?;
                if !trimmed.contains('\u{2028}') {
                    if trimmed.len() == s.len() {
                        return Ok(first);
                    }
                    return a.string(trimmed.to_owned());
                }
                return a.string(trimmed.replace('\u{2028}', "\n"));
            }
            if !s.is_ascii() || !needle.is_ascii() || s.contains("\r\n") {
                let find = name == "text.find";
                if find && facts.is_empty() {
                    return Ok(find_utf16(s, needle).map_or(Null, |i| Int(i as i64)));
                }
                let value = if !find && facts.is_empty() {
                    replace_native(s, needle, replacement)
                } else {
                    ranges(v, facts, s, (!find).then_some(replacement))?
                };
                return match value {
                    MatchResult::Missing => Ok(Null),
                    MatchResult::Original => Ok(first),
                    MatchResult::Index(n) => Ok(Int(n)),
                    MatchResult::Replaced(t) => a.string(t),
                };
            }
            if name == "text.find" {
                return Ok(s.find(needle).map_or(Null, |i| Int(i as i64)));
            }
            {
                let count = s.matches(needle).count();
                if count == 0 || needle == replacement {
                    return Ok(first);
                }
                if s.len() - count * needle.len() + count * replacement.encode_utf16().count()
                    > 65536
                {
                    return Ok(Null);
                }
                s.replace(needle, replacement)
            }
        }
        "format.currency" => {
            let Some(amount) = v.integer(first).filter(|_| (2..=3).contains(&args.len())) else {
                return Ok(Null);
            };
            currency(
                amount,
                &super::text::text(v, second)?,
                args.len() == 3 && v.truth(args[2])?,
            )
        }
        "format.bytes" | "format.duration" | "format.double" | "format.number"
        | "format.percent" | "format.time" | "format.dateTime" => {
            let Some(n) = v.double(first).filter(|n| n.is_finite()) else {
                return Ok(Null);
            };
            match name {
                "format.bytes" => bytes(n),
                "format.duration" => return duration(n, a),
                "format.double" if args.len() == 1 => crate::number::description(n),
                "format.percent" => {
                    let digits = v.integer(second).unwrap_or(0).clamp(0, 4) as usize;
                    format!("{:.digits$}%", n * 100.0)
                }
                "format.number" => {
                    let Some(integer) =
                        super::locale_integer::LocaleInteger::library_number(v, first)
                    else {
                        return Ok(Null);
                    };
                    let [Int(observed), rest @ ..] = facts else {
                        return Err(Error::Unsupported("locale grouping"));
                    };
                    if integer != *observed {
                        return Err(Error::InvalidReference);
                    }
                    return string_reply(v, rest);
                }
                "format.time" if n.abs() < 1e12 => return string_reply(v, facts),
                "format.dateTime" if n.abs() < 1e12 => return named_day(c, a, n, facts),
                _ => return Ok(Null),
            }
        }
        _ if name.starts_with("motion.") => return super::motion::call(c, a, name, args),
        _ => return Err(Error::Unsupported("standard library function")),
    };
    a.string(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value::String as Str;

    fn text_of(c: &Constants<'_>, a: &Arena, value: Value) -> Text {
        Values {
            constants: c,
            arena: a,
        }
        .text(value)
        .unwrap()
    }

    #[test]
    fn duration_keeps_unpadded_leading_units_and_clamps_before_formatting() {
        let c = Constants::default();
        let mut a = Arena::default();
        for (seconds, expected) in [
            (-1.0, "0:00"),
            (9.9, "0:09"),
            (60.0, "1:00"),
            (599.0, "9:59"),
            (600.0, "10:00"),
            (3599.99, "59:59"),
            (3600.0, "1:00:00"),
            (36061.0, "10:01:01"),
            (1e12, "277777:46:40"),
        ] {
            let value = call(&c, &mut a, "format.duration", &[Double(seconds)]).unwrap();
            assert_eq!(text_of(&c, &a, value), expected);
        }
    }

    #[test]
    fn unicode_decimal_digits_extract_across_scripts_and_mixed_text() {
        let cases = [
            ("۵۰", "50", Some(50)),
            ("١٢٣", "123", Some(123)),
            ("१२३", "123", Some(123)),
            ("１２３", "123", Some(123)),
            ("𝟙𝟚𝟛", "123", Some(123)),
            ("Цена: 1,234 ₽", "1234", Some(1234)),
            ("Привет", "", None),
            ("Bot 🤖 42", "42", Some(42)),
            ("٠٩", "09", Some(9)),
            (
                "１２３４-۵۶۷۸-90-१२३४-٥٦٧8️⃣９０1",
                "12345678901234567901",
                Some(123_456_789_012_345_679),
            ),
        ];
        for (input, expected_digits, expected_number) in cases {
            let c = Constants::default();
            let mut a = Arena::default();
            let arg = a.push_text(input).unwrap();
            let digits = resolve(&c, &mut a, "text.digits", &[arg], &[]).unwrap();
            assert_eq!(text_of(&c, &a, digits), expected_digits, "{input:?}");
            let number = resolve(&c, &mut a, "text.number", &[arg], &[]).unwrap();
            assert_eq!(number, expected_number.map_or(Null, Int), "{input:?}");
        }
    }

    #[test]
    fn unicode_decimal_digits_match_swift_grapheme_and_category_edges() {
        let cases = [
            ("1\u{0301}", "", None),
            ("1\u{FE0F}\u{20E3}", "", None),
            ("\u{06F5}\u{0301}", "", None),
            ("²³", "", None),
            ("Ⅳ", "", None),
            ("1\u{200D}2", "2", Some(2)),
            ("0\u{0301}5", "5", Some(5)),
            ("1\u{FE0F}", "", None),
            ("1\u{20E3}", "", None),
            ("\u{0600}5", "", None),
            ("\u{064B}5", "5", Some(5)),
        ];
        for (input, expected_digits, expected_number) in cases {
            let c = Constants::default();
            let mut a = Arena::default();
            let arg = a.push_text(input).unwrap();
            let digits = resolve(&c, &mut a, "text.digits", &[arg], &[]).unwrap();
            assert_eq!(text_of(&c, &a, digits), expected_digits, "{input:?}");
            let number = resolve(&c, &mut a, "text.number", &[arg], &[]).unwrap();
            assert_eq!(number, expected_number.map_or(Null, Int), "{input:?}");
        }
    }

    #[test]
    fn unicode_decimal_digits_truncate_number_at_18_and_keep_all_digits() {
        let input = "۵".repeat(20);
        let c = Constants::default();
        let mut a = Arena::default();
        let arg = a.push_text(&input).unwrap();
        let digits = resolve(&c, &mut a, "text.digits", &[arg], &[]).unwrap();
        assert_eq!(text_of(&c, &a, digits), "5".repeat(20));
        let number = resolve(&c, &mut a, "text.number", &[arg], &[]).unwrap();
        assert_eq!(number, Int(555_555_555_555_555_555));
    }

    #[test]
    fn unicode_decimal_table_covers_adjacent_blocks_and_boundaries() {
        for &base in &DECIMAL_BASES {
            for offset in 0u32..10 {
                let ch = char::from_u32(base + offset).unwrap();
                assert_eq!(decimal_digit(ch), Some(b'0' + offset as u8));
            }
        }
        for code in [
            0x002Fu32, 0x003A, 0x065F, 0x066A, 0x06EF, 0x06FA, 0x116CF, 0x116E4, 0x1E5F0, 0x1E5FB,
            0x1FBEF, 0x1FBFA,
        ] {
            let ch = char::from_u32(code).unwrap();
            assert_eq!(decimal_digit(ch), None, "U+{code:04X}");
        }
    }

    #[test]
    fn unicode_decimal_digits_preserve_facts_validation() {
        let c = Constants::default();
        let mut a = Arena::default();
        let input = a.push_text("۵a").unwrap();
        let bad_facts = a.push_text("bad").unwrap();
        assert_eq!(
            resolve(&c, &mut a, "text.digits", &[input], &[bad_facts]),
            Err(Error::InvalidReference)
        );
        let too_long = a.push_text("12345").unwrap();
        assert_eq!(
            resolve(&c, &mut a, "text.number", &[input], &[too_long]),
            Err(Error::InvalidReference)
        );
        let wrong_type = Int(1);
        assert_eq!(
            resolve(&c, &mut a, "text.digits", &[input], &[wrong_type]),
            Err(Error::Unsupported("Unicode decimal digit values"))
        );
        let valid_facts = a.push_text("5-").unwrap();
        let out = resolve(&c, &mut a, "text.digits", &[input], &[valid_facts]).unwrap();
        assert_eq!(text_of(&c, &a, out), "5");
    }

    #[test]
    fn text_right_to_left_coerces_non_strings_to_false() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        for value in [Null, Int(0), Int(42), Bool(false), Bool(true)] {
            assert_eq!(
                call(&constants, &mut arena, "text.rightToLeft", &[value]),
                Ok(Bool(false))
            );
        }
    }
    #[test]
    fn text_glyph_count_coerces_non_strings() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        for (value, expected) in [
            (Null, Int(0)),
            (Int(42), Int(2)),
            (Bool(true), Int(4)),
        ] {
            assert_eq!(
                call(&constants, &mut arena, "text.glyphCount", &[value]),
                Ok(expected)
            );
        }
    }

    #[test]
    fn text_without_emoji_runs_natively_and_preserves_host_fact_validation() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let untouched = arena.push_text("Привет").unwrap();
        assert_eq!(
            call(&constants, &mut arena, "text.withoutEmoji", &[untouched]),
            Ok(untouched)
        );
        let input = arena.push_text("Привет 🌍").unwrap();
        let output = call(&constants, &mut arena, "text.withoutEmoji", &[input]).unwrap();
        assert_eq!(
            Values {
                constants: &constants,
                arena: &arena,
            }
            .text(output)
            .unwrap(),
            "Привет "
        );
        assert_eq!(
            resolve(
                &constants,
                &mut arena,
                "text.withoutEmoji",
                &[input],
                &[Int(1)]
            ),
            Err(Error::Unsupported("Unicode emoji properties"))
        );
    }

    #[test]
    fn text_find_runs_natively_with_utf16_and_canonical_matching() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let mut find = |source: &str, needle: &str| {
            let source = arena.push_text(source).unwrap();
            let needle = arena.push_text(needle).unwrap();
            call(&constants, &mut arena, "text.find", &[source, needle])
        };

        assert_eq!(find("a\n\n\nb", "\n\n\n"), Ok(Int(1)));
        assert_eq!(find("a\r\nb", "\n"), Ok(Null));
        assert_eq!(find("a\r\nb", "\r"), Ok(Null));
        assert_eq!(find("a\r\nb", "\r\n"), Ok(Int(1)));
        assert_eq!(find("a\r\nb", "b"), Ok(Int(3)));
        assert_eq!(find("a\r\n\n\nb", "\n\n"), Ok(Int(3)));
        assert_eq!(find("\r\n\r\na", "\r\na"), Ok(Int(2)));
        assert_eq!(find("caf\u{00E9}", "e\u{0301}"), Ok(Int(3)));
        assert_eq!(find("cafe\u{0301}", "\u{00E9}"), Ok(Int(3)));
        assert_eq!(find("cafe\u{0301}", "f\u{00E9}"), Ok(Int(2)));
        assert_eq!(find("a\u{0323}\u{0302}z", "a\u{0302}\u{0323}"), Ok(Int(0)));
        assert_eq!(find("\u{D55C}\u{AE00}", "\u{1112}\u{1161}\u{11AB}"), Ok(Int(0)));
        assert_eq!(find("\u{037E}", ";"), Ok(Int(0)));
        assert_eq!(find("Привет мир", "мир"), Ok(Int(7)));
        assert_eq!(find("😀x", "x"), Ok(Int(2)));
        assert_eq!(find("👍🏽x", "👍"), Ok(Null));
        assert_eq!(find("👍🏽x", "x"), Ok(Int(4)));
        assert_eq!(find("abc", ""), Ok(Null));
        assert_eq!(find("abc", "z"), Ok(Null));
        assert_eq!(find("a\u{0301}", "a"), Ok(Null));
        let long_ok = format!("{}x", "😀".repeat(32767));
        assert_eq!(find(&long_ok, "x"), Ok(Int(65534)));
        let long_over = format!("{}x", "a".repeat(65536));
        assert_eq!(find(&long_over, "x"), Ok(Null));
        let needle_over = "a".repeat(65537);
        assert_eq!(find("abc", &needle_over), Ok(Null));
    }

    #[test]
    fn text_find_keeps_facts_path_when_facts_are_provided() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let source = arena.push_text("Привет мир").unwrap();
        let needle = arena.push_text("мир").unwrap();
        let range = arena.list(&[Int(13), Int(19)]).unwrap();
        assert_eq!(
            super::resolve(&constants, &mut arena, "text.find", &[source, needle], &[range]),
            Ok(Int(7))
        );
    }

    #[test]
    fn text_replacing_runs_natively_with_canonical_and_grapheme_matching() {
        let cases = [
            ("a\n\n\n\nb", "\n\n\n", "\n\n", "a\n\n\nb"),
            ("\r\n\n\n\n", "\n\n\n", "\n\n", "\r\n\n\n"),
            ("\n\r\n\n\n", "\n\n\n", "\n\n", "\n\r\n\n\n"),
            ("a\r\nb\nc", "\n", " ", "a\r\nb c"),
            ("a\r\nb", "\r\n", " ", "a b"),
            ("a\r\nb", "\r", " ", "a\r\nb"),
            ("a\r\nb", "\r\n", "\r\n", "a\r\nb"),
            ("cafe\u{301} café", "é", "e", "cafe cafe"),
            ("caf\u{00E9}", "cafe\u{0301}", "cafe\u{0301}", "cafe\u{0301}"),
            ("cafe\u{0301}", "e\u{0301}", "e\u{0301}", "cafe\u{0301}"),
            ("cafe\u{0301}", "e", "E", "cafe\u{0301}"),
            ("e\u{301}\u{302}", "e\u{301}", "x", "e\u{301}\u{302}"),
            ("a\u{0323}\u{0302}z", "a\u{0302}\u{0323}", "X", "Xz"),
            ("\u{D55C}\u{AE00}", "\u{1112}\u{1161}\u{11AB}", "X", "X\u{AE00}"),
            ("\u{037E}", ";", "!", "!"),
            ("Привет мир", "мир", "всем", "Привет всем"),
            ("👨‍👩‍👧 👨", "👨", "M", "👨‍👩‍👧 M"),
            ("🇺🇸🇺🇸", "🇸🇺", "X", "🇺🇸🇺🇸"),
            ("👍🏽👍", "👍", "!", "👍🏽!"),
            ("aaa", "aa", "ba", "baa"),
            ("aaa\r\n", "aa", "ba", "baa\r\n"),
            ("aaaa", "aa", "a", "aa"),
            ("ééé", "e\u{0301}e\u{0301}", "x", "xé"),
            ("abc", "", "x", "abc"),
            ("", "a", "b", ""),
        ];
        let constants = Constants::default();
        let mut arena = Arena::default();
        for (source, needle, replacement, expected) in cases {
            let source_val = arena.push_text(source).unwrap();
            let needle_val = arena.push_text(needle).unwrap();
            let replacement_val = arena.push_text(replacement).unwrap();
            let result = call(
                &constants,
                &mut arena,
                "text.replacing",
                &[source_val, needle_val, replacement_val],
            )
            .unwrap();
            assert_eq!(
                text_of(&constants, &arena, result),
                expected,
                "{source:?} {needle:?} {replacement:?}"
            );
            if source == expected {
                assert_eq!(
                    result, source_val,
                    "unchanged text should return original handle for {source:?}"
                );
            }
        }
        let exact_ok = format!("{}éé", "a".repeat(32767));
        let source_val = arena.push_text(&exact_ok).unwrap();
        let needle_val = arena.push_text("a").unwrap();
        let replacement_val = arena.push_text("bb").unwrap();
        let result = call(
            &constants,
            &mut arena,
            "text.replacing",
            &[source_val, needle_val, replacement_val],
        )
        .unwrap();
        assert_eq!(
            text_of(&constants, &arena, result).encode_utf16().count(),
            65536
        );
        let over_tail = format!("{}é", "a".repeat(32768));
        let over_tail_val = arena.push_text(&over_tail).unwrap();
        assert_eq!(
            call(
                &constants,
                &mut arena,
                "text.replacing",
                &[over_tail_val, needle_val, replacement_val],
            ),
            Ok(Null)
        );
        let over_mid = format!("{}é", "a".repeat(32769));
        let over_mid_val = arena.push_text(&over_mid).unwrap();
        assert_eq!(
            call(
                &constants,
                &mut arena,
                "text.replacing",
                &[over_mid_val, needle_val, replacement_val],
            ),
            Ok(Null)
        );
        let over_in = format!("{}é", "a".repeat(65536));
        let over_in_val = arena.push_text(&over_in).unwrap();
        assert_eq!(
            call(
                &constants,
                &mut arena,
                "text.replacing",
                &[over_in_val, needle_val, replacement_val],
            ),
            Ok(Null)
        );
        let over_needle = arena.push_text(&"a".repeat(65537)).unwrap();
        assert_eq!(
            call(
                &constants,
                &mut arena,
                "text.replacing",
                &[source_val, over_needle, replacement_val],
            ),
            Ok(Null)
        );
        let over_rep = arena.push_text(&"a".repeat(65537)).unwrap();
        assert_eq!(
            call(
                &constants,
                &mut arena,
                "text.replacing",
                &[source_val, needle_val, over_rep],
            ),
            Ok(Null)
        );
        assert_eq!(
            call(
                &constants,
                &mut arena,
                "text.replacing",
                &[Int(1), needle_val, replacement_val],
            ),
            Ok(Null)
        );
    }

    #[test]
    fn text_replacing_keeps_facts_path_when_facts_are_provided() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let source = arena.push_text("Привет мир").unwrap();
        let needle = arena.push_text("мир").unwrap();
        let replacement = arena.push_text("всем").unwrap();
        let range = arena.list(&[Int(13), Int(19)]).unwrap();
        let out = super::resolve(
            &constants,
            &mut arena,
            "text.replacing",
            &[source, needle, replacement],
            &[range],
        )
        .unwrap();
        assert_eq!(text_of(&constants, &arena, out), "Привет всем");
        let empty = arena.list(&[]).unwrap();
        assert_eq!(
            super::resolve(
                &constants,
                &mut arena,
                "text.replacing",
                &[source, needle, replacement],
                &[empty],
            ),
            Ok(source)
        );
        assert_eq!(
            super::resolve(
                &constants,
                &mut arena,
                "text.replacing",
                &[source, needle, replacement],
                &[Int(1)],
            ),
            Err(Error::Unsupported("Foundation string ranges"))
        );
    }

    #[test]
    fn text_trim_characters_matches_swift_corpus_natively() {
        let corpus = [
            ("", ""),
            (" ", ""),
            ("\n", ""),
            ("x", "x"),
            ("  +15550100  ", "+15550100"),
            ("\n\nline\n", "line"),
            ("x \u{301}", "x"),
            (" \u{301}x", "\u{301}x"),
            ("x\u{301} ", "x\u{301}"),
            ("\r\nx\r\n", "x"),
            ("\u{2028}a\u{2028}", "a"),
            ("\t x \t", "x"),
            ("\u{00A0}x\u{00A0}", "x"),
            ("x\u{2029}", "x"),
            ("\u{3000}日本\u{3000}", "日本"),
            ("👍🏽 ", "👍🏽"),
            (" 👨‍👩‍👧 ", "👨‍👩‍👧"),
            ("e\u{301} ", "e\u{301}"),
            ("a\u{200B}", "a"),
            ("\u{FEFF}a", "\u{FEFF}a"),
            ("x \u{301}\u{302}", "x"),
            ("x\n\u{301}", "x\n\u{301}"),
            ("  \u{301}  ", "\u{301}"),
            ("\u{301}", "\u{301}"),
            ("ab c", "ab c"),
            ("x \u{20E3}", "x"),
            ("🇺🇸 \u{301}", "🇺🇸"),
            ("a\u{2028}b", "a\nb"),
            ("a \u{301} \u{302}", "a"),
            ("x\u{0600} \u{301}", "x\u{0600}"),
            ("\u{0600} x", "\u{0600} x"),
            ("a \u{200D}👍", "a \u{200D}👍"),
            ("x\r\u{2028}", "x"),
            ("x\u{200B}\u{301}", "x\u{200B}\u{301}"),
            ("x\u{0085}\u{301}", "x\u{0085}\u{301}"),
            ("x\u{1680}\u{301}", "x"),
            ("x\u{2000}\u{301}", "x"),
        ];
        let constants = Constants::default();
        let mut arena = Arena::default();
        for (input, expected) in corpus {
            let arg = arena.string(input.to_owned()).unwrap();
            let result = call(&constants, &mut arena, "text.trimCharacters", &[arg]).unwrap();
            let Str(id) = result else {
                panic!("expected string for {input:?}, got {result:?}");
            };
            let values = Values {
                constants: &constants,
                arena: &arena,
            };
            assert_eq!(values.string(id).unwrap(), expected, "{input:?}");
        }
    }

    #[test]
    fn text_trim_characters_rejects_oversized_non_string_and_invalid_facts() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let oversized = arena.string(" ".repeat(65_537)).unwrap();
        assert_eq!(
            call(&constants, &mut arena, "text.trimCharacters", &[oversized]),
            Ok(Null)
        );
        assert_eq!(
            call(&constants, &mut arena, "text.trimCharacters", &[Int(1)]),
            Ok(Null)
        );
        let non_ascii = arena.string("x\u{00A0}".to_owned()).unwrap();
        let bad_flags = arena.string("Z".to_owned()).unwrap();
        assert_eq!(
            resolve(
                &constants,
                &mut arena,
                "text.trimCharacters",
                &[non_ascii],
                &[bad_flags]
            ),
            Err(Error::InvalidReference)
        );
        assert_eq!(
            resolve(
                &constants,
                &mut arena,
                "text.trimCharacters",
                &[non_ascii],
                &[Int(1)]
            ),
            Err(Error::Unsupported(
                "Foundation whitespace and character boundaries"
            ))
        );
        let good_flags = arena.string("BD".to_owned()).unwrap();
        let result = resolve(
            &constants,
            &mut arena,
            "text.trimCharacters",
            &[non_ascii],
            &[good_flags],
        )
        .unwrap();
        let Str(id) = result else {
            panic!("expected string with valid facts, got {result:?}");
        };
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        assert_eq!(values.string(id).unwrap(), "x");
    }
}
