use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use crate::builtins::fill;
use crate::vm::{COLLECTION_LIMIT, STRING_LIMIT, admitted, compare, equal, int_exactly};
use crate::{Builtin, Record, Value, date, json, limits, number, regex, text};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

struct ByNumber<'a>(&'a Value);

impl PartialEq for ByNumber<'_> {
    fn eq(&self, other: &Self) -> bool {
        equal(self.0, other.0)
    }
}

impl Eq for ByNumber<'_> {}

impl Hash for ByNumber<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let mut each = |values: &[Value]| values.iter().for_each(|v| ByNumber(v).hash(state));
        match self.0 {
            Value::List(items) => each(items),
            Value::Record(record) => each(record.values()),
            Value::Double(number) => match int_exactly(*number) {
                Some(integer) => Value::Int(integer).hash(state),
                None => self.0.hash(state),
            },
            value => value.hash(state),
        }
    }
}

pub fn call(f: Builtin, args: &[Value]) -> Value {
    use Builtin::*;
    let null = Value::Null;
    let first = args.first().unwrap_or(&null);
    let second = args.get(1).unwrap_or(&null);
    match f {
        JsonParse => first.as_str().and_then(json::parse).unwrap_or_default(),
        JsonEncode => json::encode(first).map(|s| Value::string(&s)).unwrap_or_default(),
        JsonDecode => {
            let Some(value) = first.as_str().and_then(json::parse) else { return Value::Null };
            if json::matches(&value, second, json::DEPTH_LIMIT as isize) { value } else { Value::Null }
        }
        DateParse => first.as_str().map(date::parse).unwrap_or_default(),
        DateFormat | DateDayRange => {
            let Some(seconds) = date::instant(first) else { return Value::Null };
            if !second.is_null() {
                return Value::Null;
            }
            if f == DateFormat { date::format_utc(seconds) } else { date::day_range_utc(seconds) }
        }
        Unique => {
            let Some(items) = first.as_list() else { return Value::Null };
            if crate::vm::consumed(first) > limits::VALUE_NODES {
                return Value::Null;
            }
            let mut seen = HashSet::new();
            Value::list(items.iter().filter(|&item| seen.insert(ByNumber(item))).cloned().collect())
        }
        Zip => {
            let (Some(left), Some(right)) = (first.as_list(), second.as_list()) else { return Value::Null };
            if left.len() > COLLECTION_LIMIT || right.len() > COLLECTION_LIMIT {
                return Value::Null;
            }
            admitted(Value::list(
                left.iter().zip(right).map(|(a, b)| Value::list(vec![a.clone(), b.clone()])).collect(),
            ))
        }
        Chunk => {
            let Some(items) = first.as_list() else { return Value::Null };
            let Some(size) = second.as_int().filter(|&s| s > 0) else { return Value::Null };
            if items.len() > COLLECTION_LIMIT {
                return Value::Null;
            }
            let size = size as u64;
            let step = size.min(COLLECTION_LIMIT as u64) as usize;
            let chunks = (0..items.len())
                .step_by(step)
                .map(|start| {
                    let length = (size as usize).min(items.len() - start);
                    Value::list(items[start..start + length].to_vec())
                })
                .collect();
            admitted(Value::list(chunks))
        }
        Split => split(first, second),
        Replace => replace(args, first, second),
        StartsWith | EndsWith => {
            let (Some(text), Some(part)) = (first.as_str(), second.as_str()) else { return Value::Null };
            Value::Bool(if f == StartsWith { has_prefix(text, part) } else { has_suffix(text, part) })
        }
        Format => {
            let Some(template) = first.as_str() else { return Value::Null };
            let values: Vec<String> = args[1..].iter().map(Value::text).collect();
            fill(template, &values).map(|s| Value::string(&s)).unwrap_or_default()
        }
        Clamp => {
            if args.len() != 3 {
                return Value::Null;
            }
            let (Some(low), Some(high), Some(bounds)) =
                (compare(first, second), compare(first, &args[2]), compare(second, &args[2]))
            else {
                return Value::Null;
            };
            if bounds > 0 {
                return Value::Null;
            }
            if low < 0 {
                second.clone()
            } else if high > 0 {
                args[2].clone()
            } else {
                first.clone()
            }
        }
        RegexMatches => {
            let (Some(text), Some(pattern)) = (first.as_str(), second.as_str()) else { return Value::Null };
            regex::matches(text, pattern).map(Value::Bool).unwrap_or_default()
        }
        RegexExtract => {
            let (Some(text), Some(pattern)) = (first.as_str(), second.as_str()) else { return Value::Null };
            let group = if args.len() > 2 { args[2].as_int().unwrap_or(0) } else { 0 };
            regex::extract(text, pattern, group).map(|s| Value::string(&s)).unwrap_or_default()
        }
        RegexFindAll => {
            let (Some(text), Some(pattern)) = (first.as_str(), second.as_str()) else { return Value::Null };
            let limit = if args.len() > 2 { args[2].as_int().unwrap_or(32) } else { 32 };
            let group = if args.len() > 3 { args[3].as_int().unwrap_or(0) } else { 0 };
            regex::find_all(text, pattern, limit, group)
                .map(|items| Value::list(items.iter().map(|s| Value::string(s)).collect()))
                .unwrap_or_default()
        }
        ParseInt => match first {
            Value::Int(n) => Value::Int(*n),
            Value::Double(d) if d.is_finite() && d.abs() < 9.2e18 => Value::Int(*d as i64),
            Value::String(s) => {
                numeric_text(s, 32).and_then(|t| t.parse::<i64>().ok()).map(Value::Int).unwrap_or_default()
            }
            _ => Value::Null,
        },
        ParseDouble => match first {
            Value::Int(n) => Value::Double(*n as f64),
            Value::Double(d) if d.is_finite() => Value::Double(*d),
            Value::String(s) => numeric_text(s, 64)
                .and_then(number::parse_double)
                .filter(|d| d.is_finite())
                .map(Value::Double)
                .unwrap_or_default(),
            _ => Value::Null,
        },
        IndexOf => {
            let start = if args.len() > 2 { args[2].as_int().unwrap_or(0).max(0) } else { 0 } as usize;
            match first {
                Value::List(items) => Value::Int(
                    items.iter().enumerate().skip(start).find(|(_, v)| equal(v, second)).map_or(-1, |(i, _)| i as i64),
                ),
                Value::String(text) => {
                    let Some(part) = second.as_str() else { return Value::Null };
                    if text.len() > STRING_LIMIT || part.len() > STRING_LIMIT {
                        return Value::Null;
                    }
                    Value::Int(character_index(part, text, start))
                }
                _ => Value::Null,
            }
        }
        RemoveAt => {
            let Value::List(items) = first else { return first.clone() };
            match second.as_int() {
                Some(i) if i >= 0 && (i as usize) < items.len() => {
                    let mut items = items.to_vec();
                    items.remove(i as usize);
                    Value::list(items)
                }
                _ => first.clone(),
            }
        }
        MoveAt => {
            let Value::List(items) = first else { return first.clone() };
            let len = items.len() as i64;
            match (second.as_int(), args.get(2).and_then(Value::as_int)) {
                (Some(from), Some(to)) if (0..len).contains(&from) && (0..len).contains(&to) && from != to => {
                    let mut items = items.to_vec();
                    let (from, to) = (from as usize, to as usize);
                    if from < to {
                        items[from..=to].rotate_left(1);
                    } else {
                        items[to..=from].rotate_right(1);
                    }
                    Value::list(items)
                }
                _ => first.clone(),
            }
        }
        MergeRecord => merge_record(args, first, second),
        Sha256 | Uuid => {
            let Some(text) = first.as_str().filter(|t| t.len() <= STRING_LIMIT) else { return Value::Null };
            let mut digest = sha256(text.as_bytes());
            if f == Sha256 {
                return Value::string(&hexadecimal(&digest));
            }
            digest[6] = (digest[6] & 0x0f) | 0x80;
            digest[8] = (digest[8] & 0x3f) | 0x80;
            Value::string(&formatted_uuid(&digest))
        }
        Base64 => {
            let Some(text) = first.as_str().filter(|t| t.len() <= (STRING_LIMIT / 4) * 3) else { return Value::Null };
            Value::string(&base64_encode(text.as_bytes()))
        }
        Base64Decode => {
            let Some(text) = first.as_str().filter(|t| t.len() <= STRING_LIMIT) else { return Value::Null };
            base64_decode(text)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .map(|s| Value::string(&s))
                .unwrap_or_default()
        }
        L10nPlural => {
            let (Some(key), Some(count)) = (first.as_str(), second.as_int()) else { return Value::Null };
            let mut values = vec![Value::Int(count).text()];
            values.extend(args[2..].iter().map(Value::text));
            fill(key, &values).map(|s| Value::string(&s)).unwrap_or_default()
        }
        _ => Value::Null,
    }
}

fn split(first: &Value, second: &Value) -> Value {
    let (Some(text), Some(separator)) = (first.as_str(), second.as_str()) else { return Value::Null };
    if separator.is_empty() || text.len() > STRING_LIMIT || separator.len() > STRING_LIMIT {
        return Value::Null;
    }
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(separator) {
        if parts.len() >= COLLECTION_LIMIT - 1 {
            return Value::Null;
        }
        parts.push(Value::string(&rest[..at]));
        rest = &rest[at + separator.len()..];
    }
    if parts.is_empty() {
        return Value::list(vec![first.clone()]);
    }
    parts.push(Value::string(rest));
    Value::list(parts)
}

fn replace(args: &[Value], first: &Value, second: &Value) -> Value {
    let (Some(text), Some(needle)) = (first.as_str(), second.as_str()) else { return Value::Null };
    let Some(replacement) = (args.len() == 3).then(|| args[2].as_str()).flatten() else { return Value::Null };
    if text.len() > STRING_LIMIT || needle.len() > STRING_LIMIT || replacement.len() > STRING_LIMIT {
        return Value::Null;
    }
    if needle.is_empty() || !text.contains(needle) {
        return first.clone();
    }
    text::scratch(|out| {
        let mut rest = text;
        while let Some(at) = rest.find(needle) {
            if out.len() + at + replacement.len() > STRING_LIMIT {
                return Value::Null;
            }
            out.push_str(&rest[..at]);
            out.push_str(replacement);
            rest = &rest[at + needle.len()..];
        }
        if out.len() + rest.len() > STRING_LIMIT {
            return Value::Null;
        }
        out.push_str(rest);
        Value::string(out)
    })
}

fn boundaries(text: &str) -> Vec<usize> {
    text::clusters(text).into_iter().map(|(start, _)| start as usize).chain([text.len()]).collect()
}

fn has_prefix(text: &str, part: &str) -> bool {
    text.starts_with(part) && boundaries(text).contains(&part.len())
}

fn has_suffix(text: &str, part: &str) -> bool {
    text.ends_with(part) && (part.is_empty() || boundaries(text).contains(&(text.len() - part.len())))
}

fn numeric_text(text: &str, limit: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    if let (Some(first), Some(last)) = (bytes.first(), bytes.last())
        && (33..=126).contains(first)
        && (33..=126).contains(last)
    {
        return (bytes.len() <= limit).then_some(text);
    }
    let trimmed = text.trim_matches(char::is_whitespace);
    (!trimmed.is_empty() && trimmed.len() <= limit).then_some(trimmed)
}

fn character_index(part: &str, text: &str, start: usize) -> i64 {
    let independent = |b: u8| b < 128 && b != b'\r';
    if part.bytes().all(independent) && text.bytes().all(independent) {
        if start > text.len() {
            return -1;
        }
        return pattern_index(part.as_bytes(), &text.as_bytes()[start..], start);
    }
    let clusters: Vec<&str> = text::clusters(text).into_iter().map(|(s, e)| &text[s as usize..e as usize]).collect();
    if start > clusters.len() {
        return -1;
    }
    let needle: Vec<&str> = text::clusters(part).into_iter().map(|(s, e)| &part[s as usize..e as usize]).collect();
    pattern_index(&needle, &clusters[start..], start)
}

fn pattern_index<T: PartialEq>(needle: &[T], text: &[T], start: usize) -> i64 {
    if needle.is_empty() {
        return start as i64;
    }
    let mut failure = vec![0; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[i] != needle[k] {
            k = failure[k - 1];
        }
        if needle[i] == needle[k] {
            k += 1;
        }
        failure[i] = k;
    }
    let mut matched = 0;
    for (offset, element) in text.iter().enumerate() {
        while matched > 0 && *element != needle[matched] {
            matched = failure[matched - 1];
        }
        if *element == needle[matched] {
            matched += 1;
        }
        if matched == needle.len() {
            return (start + offset + 1 - needle.len()) as i64;
        }
    }
    -1
}

fn merge_record(args: &[Value], first: &Value, second: &Value) -> Value {
    const FIELD_LIMIT: usize = 256;
    if args.len() == 2
        && let (Value::Record(base), Value::Record(patch)) = (first, second)
        && base.len() <= FIELD_LIMIT
    {
        if std::rc::Rc::ptr_eq(base.shape(), patch.shape()) {
            return admitted(second.clone());
        }
        if patch.len() <= base.len() {
            let indices: Vec<usize> = patch.shape().keys().iter().map_while(|key| base.shape().index_of(key)).collect();
            if indices.len() == patch.len() {
                let mut values = base.values().to_vec();
                for (index, replacement) in indices.into_iter().zip(patch.values()) {
                    values[index] = replacement.clone();
                }
                return admitted(Value::Record(Record::new(base.shape().clone(), values)));
            }
        }
    }
    let mut merged: Vec<(std::rc::Rc<str>, Value)> = Vec::new();
    for arg in args {
        match arg {
            Value::Null => continue,
            Value::Record(r) => {
                for (k, v) in r.iter() {
                    if let Some(entry) = merged.iter_mut().find(|(key, _)| key == k) {
                        entry.1 = v.clone();
                    } else {
                        if merged.len() >= FIELD_LIMIT {
                            return Value::Null;
                        }
                        merged.push((k.clone(), v.clone()));
                    }
                }
            }
            _ => return Value::Null,
        }
    }
    admitted(Value::Record(Record::from_pairs(merged)))
}

fn hexadecimal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
        out.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn formatted_uuid(digest: &[u8]) -> String {
    let mut out = String::with_capacity(36);
    for (index, byte) in digest[..16].iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
        out.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

const ROUND: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

pub fn sha256(input: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut message = input.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((input.len() as u64).wrapping_mul(8)).to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let choice = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(choice).wrapping_add(ROUND[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let majority = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(majority);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (state, add) in h.iter_mut().zip(v) {
            *state = state.wrapping_add(add);
        }
    }
    let mut digest = [0u8; 32];
    for (chunk, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    digest
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let bits = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[(bits >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn base64_decode(source: &str) -> Option<Vec<u8>> {
    let count = source.len();
    if !count.is_multiple_of(4) {
        return None;
    }
    let mut output = Vec::with_capacity(count / 4 * 3);
    let (mut bits, mut position, mut padding) = (0u32, 0usize, 0);
    for byte in source.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'a'..=b'z' => u32::from(byte - b'a') + 26,
            b'0'..=b'9' => u32::from(byte - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                if position + 2 < count {
                    return None;
                }
                padding += 1;
                0
            }
            _ => return None,
        };
        if padding != 0 && byte != b'=' {
            return None;
        }
        bits = (bits << 6) | digit;
        position += 1;
        if position.is_multiple_of(4) {
            output.push((bits >> 16) as u8);
            if padding < 2 {
                output.push((bits >> 8) as u8);
            }
            if padding == 0 {
                output.push(bits as u8);
            }
            bits = 0;
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: Builtin, args: &[Value]) -> Value {
        crate::builtins::call(f, args)
    }

    fn s(text: &str) -> Value {
        Value::string(text)
    }

    #[test]
    fn hashes_and_encodings() {
        assert_eq!(
            run(Builtin::Sha256, &[s("abc")]),
            s("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(run(Builtin::Uuid, &[s("abc")]), s("ba7816bf-8f01-8fea-8141-40de5dae2223"));
        assert_eq!(run(Builtin::Base64, &[s("hello!?")]), s("aGVsbG8hPw=="));
        assert_eq!(run(Builtin::Base64Decode, &[s("aGVsbG8hPw==")]), s("hello!?"));
        assert_eq!(run(Builtin::Base64Decode, &[s("aGVsb=8h")]), Value::Null);
    }

    #[test]
    fn regular_expressions() {
        assert_eq!(run(Builtin::RegexMatches, &[s("abc123"), s("^[a-z]+\\d+$")]), Value::Bool(true));
        assert_eq!(run(Builtin::RegexMatches, &[s("abc"), s("a{2}")]), Value::Null);
        assert_eq!(run(Builtin::RegexExtract, &[s("key=value; k2=v2"), s("(\\w+)=(\\w+)"), Value::Int(2)]), s("value"));
        let all = run(Builtin::RegexFindAll, &[s("a1 b22 c333"), s("\\d+")]);
        assert_eq!(all, Value::list(vec![s("1"), s("22"), s("333")]));
        assert_eq!(run(Builtin::RegexFindAll, &[s("aaa"), s("a*")]), Value::list(vec![s("aaa"), s("")]));
    }

    #[test]
    fn text_and_lists() {
        assert_eq!(run(Builtin::Split, &[s("a,b,,c"), s(",")]), Value::list(vec![s("a"), s("b"), s(""), s("c")]));
        assert_eq!(run(Builtin::Replace, &[s("a-b-c"), s("-"), s("+")]), s("a+b+c"));
        assert_eq!(run(Builtin::StartsWith, &[s("e\u{301}x"), s("e")]), Value::Bool(false));
        assert_eq!(run(Builtin::IndexOf, &[s("hello"), s("l")]), Value::Int(2));
        assert_eq!(run(Builtin::ParseInt, &[s(" 42 ")]), Value::Int(42));
        assert_eq!(run(Builtin::ParseDouble, &[s("1e3")]), Value::Double(1000.0));
        assert_eq!(
            run(Builtin::Unique, &[Value::list(vec![Value::Int(1), Value::Double(1.0), Value::Int(2)])]),
            Value::list(vec![Value::Int(1), Value::Int(2)])
        );
        assert_eq!(run(Builtin::Clamp, &[Value::Int(9), Value::Int(0), Value::Int(5)]), Value::Int(5));
        assert_eq!(run(Builtin::Format, &[s("{0} and %@"), s("a"), s("b")]), s("a and a"));
    }

    #[test]
    fn json_round_trip() {
        let value = run(Builtin::JsonParse, &[s(r#"{"b":[1,2.5,"x/y"],"a":null}"#)]);
        assert_eq!(run(Builtin::JsonEncode, &[value]), s(r#"{"a":null,"b":[1,2.5,"x\/y"]}"#));
    }
}
