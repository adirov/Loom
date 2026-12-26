use std::rc::Rc;

use crate::{Record, Value};

pub const BYTE_LIMIT: usize = 65_536;
pub const DEPTH_LIMIT: usize = 24;
pub const NODE_LIMIT: usize = 8_192;

pub fn parse(text: &str) -> Option<Value> {
    if text.len() > BYTE_LIMIT {
        return None;
    }
    read(text.as_bytes(), NODE_LIMIT, DEPTH_LIMIT, false)
}

pub fn read(bytes: &[u8], nodes: usize, depth: usize, unique_keys: bool) -> Option<Value> {
    let start = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
    let mut reader = Reader { bytes, cursor: start, nodes, unique_keys };
    let value = reader.value(depth)?;
    reader.skip_whitespace();
    (reader.cursor == bytes.len()).then_some(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    cursor: usize,
    nodes: usize,
    unique_keys: bool,
}

impl Reader<'_> {
    fn byte(&self) -> Option<u8> {
        self.bytes.get(self.cursor).copied()
    }

    fn take(&mut self, expected: u8) -> bool {
        if self.byte() == Some(expected) {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: u8) -> Option<()> {
        self.take(expected).then_some(())
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.byte(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.cursor += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if self.nodes == 0 {
            return None;
        }
        self.nodes -= 1;
        self.skip_whitespace();
        match self.byte()? {
            b'"' => Some(Value::String(self.string()?.into())),
            b'-' | b'0'..=b'9' => self.number(),
            b'[' => Some(Value::list(self.array(depth)?)),
            b'{' => Some(Value::Record(self.record(depth)?)),
            b'n' => self.literal(b"null").map(|_| Value::Null),
            b't' => self.literal(b"true").map(|_| Value::Bool(true)),
            b'f' => self.literal(b"false").map(|_| Value::Bool(false)),
            _ => None,
        }
    }

    fn literal(&mut self, text: &[u8]) -> Option<()> {
        for &byte in text {
            self.expect(byte)?;
        }
        Some(())
    }

    fn array(&mut self, depth: usize) -> Option<Vec<Value>> {
        if depth == 0 {
            return None;
        }
        self.cursor += 1;
        self.skip_whitespace();
        let mut values = Vec::new();
        while !self.take(b']') {
            values.push(self.value(depth - 1)?);
            self.skip_whitespace();
            if self.take(b']') {
                break;
            }
            self.expect(b',')?;
            self.skip_whitespace();
        }
        Some(values)
    }

    fn record(&mut self, depth: usize) -> Option<Record> {
        if depth == 0 {
            return None;
        }
        self.cursor += 1;
        self.skip_whitespace();
        let mut fields: Vec<(Rc<str>, Value)> = Vec::new();
        while !self.take(b'}') {
            let key = self.string()?;
            self.skip_whitespace();
            self.expect(b':')?;
            let value = self.value(depth - 1)?;
            if fields.iter().any(|(k, _)| **k == *key) {
                if self.unique_keys {
                    return None;
                }
            } else {
                fields.push((key.into(), value));
            }
            self.skip_whitespace();
            if self.take(b'}') {
                break;
            }
            self.expect(b',')?;
            self.skip_whitespace();
        }
        Some(Record::from_pairs(fields))
    }

    fn string(&mut self) -> Option<String> {
        self.expect(b'"')?;
        let mut start = self.cursor;
        let mut output: Option<Vec<u8>> = None;
        while let Some(byte) = self.byte() {
            match byte {
                b'"' => {
                    let mut bytes = output.unwrap_or_default();
                    bytes.extend_from_slice(&self.bytes[start..self.cursor]);
                    self.cursor += 1;
                    return Some(String::from_utf8_lossy(&bytes).into_owned());
                }
                b'\\' => {
                    let out = output.get_or_insert_with(Vec::new);
                    out.extend_from_slice(&self.bytes[start..self.cursor]);
                    self.cursor += 1;
                    let scalar = self.escape()?;
                    let mut buffer = [0; 4];
                    output.as_mut()?.extend_from_slice(scalar.encode_utf8(&mut buffer).as_bytes());
                    start = self.cursor;
                }
                0..32 => return None,
                _ => self.cursor += 1,
            }
        }
        None
    }

    fn escape(&mut self) -> Option<char> {
        let byte = self.byte()?;
        self.cursor += 1;
        match byte {
            b'"' | b'/' | b'\\' => Some(byte as char),
            b'b' => Some('\u{8}'),
            b'f' => Some('\u{c}'),
            b'n' => Some('\n'),
            b'r' => Some('\r'),
            b't' => Some('\t'),
            b'u' => {
                let first = self.hex_unit()?;
                if (0xd800..=0xdbff).contains(&first) {
                    self.expect(b'\\')?;
                    self.expect(b'u')?;
                    let second = self.hex_unit()?;
                    if !(0xdc00..=0xdfff).contains(&second) {
                        return None;
                    }
                    return char::from_u32(0x10000 + ((first - 0xd800) << 10) + second - 0xdc00);
                }
                char::from_u32(first)
            }
            _ => None,
        }
    }

    fn hex_unit(&mut self) -> Option<u32> {
        let mut result = 0;
        for _ in 0..4 {
            let digit = (self.byte()? as char).to_digit(16)?;
            result = (result << 4) | digit;
            self.cursor += 1;
        }
        Some(result)
    }

    fn digits(&mut self) -> usize {
        let start = self.cursor;
        while matches!(self.byte(), Some(b'0'..=b'9')) {
            self.cursor += 1;
        }
        self.cursor - start
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.cursor;
        let negative = self.take(b'-');
        let significand_start = self.cursor;
        let mut whole = 0;
        let mut magnitude: u64 = 0;
        if self.take(b'0') {
            whole = 1;
        } else {
            while let Some(byte @ b'0'..=b'9') = self.byte() {
                if whole < 19 {
                    magnitude = magnitude * 10 + u64::from(byte - b'0');
                }
                whole += 1;
                self.cursor += 1;
            }
        }
        if whole == 0 {
            return None;
        }
        let mut fraction = 0;
        if self.take(b'.') {
            fraction = self.digits();
            if fraction == 0 {
                return None;
            }
        }
        let significand_end = self.cursor;
        let mut exponent: i64 = 0;
        let has_exponent = self.take(b'e') || self.take(b'E');
        if has_exponent {
            let negative_exponent = self.take(b'-');
            if !negative_exponent {
                self.take(b'+');
            }
            let exponent_start = self.cursor;
            if self.digits() == 0 {
                return None;
            }
            let text = std::str::from_utf8(&self.bytes[exponent_start..self.cursor]).ok()?;
            exponent = text.parse::<i64>().unwrap_or(100_000).min(100_000) * if negative_exponent { -1 } else { 1 };
        }
        if fraction == 0 && !has_exponent && whole <= 19 {
            if negative && magnitude == i64::MAX as u64 + 1 {
                return Some(Value::Int(i64::MIN));
            }
            if let Ok(integer) = i64::try_from(magnitude) {
                return Some(Value::Int(if negative { -integer } else { integer }));
            }
        }
        let token = std::str::from_utf8(&self.bytes[start..self.cursor]).ok()?;
        let scalar: f64 = token.parse().ok()?;
        if !scalar.is_finite() {
            return None;
        }
        if scalar == 0.0 {
            return Some(Value::Int(0));
        }
        if scalar.trunc() == scalar {
            let digits = whole + fraction;
            let shift = exponent - fraction as i64;
            if let Some(integer) =
                exact_integer(&self.bytes[significand_start..significand_end], negative, digits, shift)
            {
                return Some(Value::Int(integer));
            }
        }
        Some(Value::Double(scalar))
    }
}

fn exact_integer(significand: &[u8], negative: bool, digits: usize, shift: i64) -> Option<i64> {
    if shift < -(digits as i64) || shift > 19 {
        return None;
    }
    let kept = digits as i64 + shift.min(0);
    let mut magnitude: u64 = 0;
    for (count, &byte) in (0_i64..).zip(significand.iter().filter(|&&b| b != b'.')) {
        if count >= kept {
            if byte != b'0' {
                return None;
            }
        } else {
            magnitude = magnitude.checked_mul(10)?.checked_add(u64::from(byte - b'0'))?;
        }
    }
    for _ in 0..shift.max(0) {
        magnitude = magnitude.checked_mul(10)?;
    }
    if negative && magnitude == i64::MAX as u64 + 1 {
        return Some(i64::MIN);
    }
    let value = i64::try_from(magnitude).ok()?;
    Some(if negative { -value } else { value })
}

pub fn encode(value: &Value) -> Option<String> {
    if let Value::List(items) = value
        && (32..NODE_LIMIT).contains(&items.len())
        && let Some(size) = flat_scalar_size(items)
    {
        if size > BYTE_LIMIT {
            return None;
        }
        let mut out = String::with_capacity(size);
        write_value(value, &mut out);
        return Some(out);
    }
    let mut remaining = BYTE_LIMIT as isize;
    let mut nodes = NODE_LIMIT as isize;
    if !admits(value, DEPTH_LIMIT as isize, true, &mut nodes, &mut remaining) {
        return None;
    }
    let mut out = String::new();
    write_value(value, &mut out);
    (out.len() <= BYTE_LIMIT).then_some(out)
}

fn flat_scalar_size(items: &[Value]) -> Option<usize> {
    let mut size = items.len() + 1;
    for item in items {
        match item {
            Value::Int(number) => size += number.to_string().len(),
            Value::Bool(flag) => size += if *flag { 4 } else { 5 },
            Value::Null => size += 4,
            Value::String(text) => {
                if text.len() > BYTE_LIMIT.saturating_sub(size + 2) {
                    return Some(BYTE_LIMIT + 1);
                }
                if !text.bytes().all(|b| (32..=126).contains(&b) && b != b'"' && b != b'/' && b != b'\\') {
                    return None;
                }
                size += text.len() + 2;
            }
            _ => return None,
        }
    }
    Some(size)
}

fn admits(value: &Value, depth: isize, top: bool, nodes: &mut isize, remaining: &mut isize) -> bool {
    if depth < 0 || *nodes <= 0 || *remaining <= 0 {
        return false;
    }
    *nodes -= 1;
    *remaining -= 1;
    match value {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::LongList(_) => true,
        Value::Double(d) => d.is_finite(),
        Value::String(s) => {
            *remaining -= s.len() as isize;
            *remaining >= 0
        }
        Value::List(items) => {
            if items.len() as isize > *nodes {
                return false;
            }
            if top && items.len() >= 32 && items.iter().all(|v| v.as_str().is_some()) {
                for item in items.iter() {
                    *remaining -= item.as_str().map_or(0, str::len) as isize + 1;
                    if *remaining < 0 {
                        return false;
                    }
                }
                *nodes -= items.len() as isize;
                return true;
            }
            items.iter().all(|item| admits(item, depth - 1, false, nodes, remaining))
        }
        Value::Record(record) => {
            if record.len() as isize > *nodes {
                return false;
            }
            record.iter().all(|(key, item)| {
                *remaining -= key.len() as isize;
                admits(item, depth - 1, false, nodes, remaining)
            })
        }
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_double(d: f64, out: &mut String) {
    let scientific = format!("{d:.16e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..17).contains(&exponent) {
        let fixed = format!("{d:.0$}", (16 - exponent) as usize);
        out.push_str(trim_fraction(&fixed));
    } else {
        out.push_str(trim_fraction(mantissa));
        out.push_str(&format!("e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs()));
    }
}

fn trim_fraction(text: &str) -> &str {
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text }
}

fn key_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < x.len() && x[i].is_ascii_digit() {
                i += 1;
            }
            while j < y.len() && y[j].is_ascii_digit() {
                j += 1;
            }
            let (p, q) = (a[si..i].trim_start_matches('0'), b[sj..j].trim_start_matches('0'));
            let order = p.len().cmp(&q.len()).then_with(|| p.cmp(q));
            if order.is_ne() {
                return order;
            }
            continue;
        }
        let order = x[i].to_ascii_lowercase().cmp(&y[j].to_ascii_lowercase());
        if order.is_ne() {
            return order;
        }
        i += 1;
        j += 1;
    }
    let letters =
        |t: &str| t.bytes().filter(u8::is_ascii_alphabetic).map(|c| c.is_ascii_uppercase()).collect::<Vec<_>>();
    (x.len() - i)
        .cmp(&(y.len() - j))
        .then_with(|| letters(a).cmp(&letters(b)))
        .then_with(|| a.len().cmp(&b.len()))
        .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null | Value::LongList(_) => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Double(d) => write_double(*d, out),
        Value::String(s) => write_string(s, out),
        Value::List(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Record(record) => {
            let mut fields: Vec<(&Rc<str>, &Value)> = record.iter().collect();
            fields.sort_by(|a, b| key_order(a.0, b.0));
            out.push('{');
            for (index, (key, item)) in fields.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(item, out);
            }
            out.push('}');
        }
    }
}

pub fn matches(value: &Value, schema: &Value, depth: isize) -> bool {
    if depth < 0 {
        return false;
    }
    if let Some(name) = schema.as_str() {
        return match (name, value) {
            ("any" | "value", _)
            | ("int", Value::Int(_))
            | ("double" | "number", Value::Int(_) | Value::Double(_))
            | ("string", Value::String(_))
            | ("bool", Value::Bool(_))
            | ("record", Value::Record(_)) => true,
            ("date", Value::Record(_)) => crate::date::instant(value).is_some(),
            _ => false,
        };
    }
    let Some(parts) = schema.as_list() else { return false };
    if parts.len() != 2 {
        return false;
    }
    let Some(kind) = parts[0].as_str() else { return false };
    let member = &parts[1];
    match kind {
        "optional" => value.is_null() || matches(value, member, depth - 1),
        "list" => value.as_list().is_some_and(|items| items.iter().all(|v| matches(v, member, depth - 1))),
        "dictionary" => value.as_record().is_some_and(|r| r.values().iter().all(|v| matches(v, member, depth - 1))),
        "enum" => {
            let Some(definition) = member.as_record() else { return false };
            if value.as_str().is_some() {
                return definition.get("bare").and_then(Value::as_list).is_some_and(|bare| bare.contains(value));
            }
            let Some(record) = value.as_record() else { return false };
            if record.len() != 3 || record.get("$enum") != definition.get("name") {
                return false;
            }
            let (Some(tag), Some(payload)) = (record.get("$case").and_then(Value::as_str), record.get("$payload"))
            else {
                return false;
            };
            let Some(ty) = definition.get("payloads").and_then(Value::as_record).and_then(|p| p.get(tag)) else {
                return false;
            };
            matches(payload, ty, depth - 1)
        }
        "record" => {
            let (Some(fields), Some(values)) = (member.as_record(), value.as_record()) else { return false };
            if !values.iter().all(|(k, _)| fields.get(k).is_some()) {
                return false;
            }
            fields.iter().all(|(key, ty)| match values.get(key) {
                None => ty.as_list().and_then(|l| l.first()).and_then(Value::as_str) == Some("optional"),
                Some(v) => matches(v, ty, depth - 1),
            })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keep_their_kind() {
        assert_eq!(parse("12"), Some(Value::Int(12)));
        assert_eq!(parse("-0"), Some(Value::Int(0)));
        assert_eq!(parse("1.5e1"), Some(Value::Int(15)));
        assert_eq!(parse("2.5"), Some(Value::Double(2.5)));
        assert_eq!(parse("-9223372036854775808"), Some(Value::Int(i64::MIN)));
        assert_eq!(parse("1e400"), None);
        assert_eq!(parse("01"), None);
    }

    #[test]
    fn records_keep_the_first_key() {
        let value = parse(r#"{"b": 1, "a": "é😀", "b": 2}"#).unwrap();
        let record = value.as_record().unwrap();
        assert_eq!(record.get("b"), Some(&Value::Int(1)));
        assert_eq!(record.get("a").and_then(Value::as_str), Some("é😀"));
        assert_eq!(read(br#"{"a":1,"a":2}"#, 10, 4, true), None);
    }

    #[test]
    fn depth_and_nodes_are_limited() {
        assert_eq!(read(b"[[1]]", 10, 1, false), None);
        assert!(read(b"[[1]]", 10, 2, false).is_some());
        assert_eq!(read(b"[1,2,3]", 3, 4, false), None);
    }

    #[test]
    fn doubles_have_seventeen_digits() {
        let cases = [
            (0.1, "0.10000000000000001"),
            (1e-7, "9.9999999999999995e-08"),
            (1e16, "10000000000000000"),
            (1e17, "1e+17"),
            (5e-324, "4.9406564584124654e-324"),
            (1e-4, "0.0001"),
            (1e-5, "1.0000000000000001e-05"),
            (-0.0, "-0"),
            (123456789.123, "123456789.123"),
            (f64::MAX, "1.7976931348623157e+308"),
            (1.0 / 3.0, "0.33333333333333331"),
            (9.999999999999998e16, "99999999999999984"),
        ];
        for (d, text) in cases {
            let mut out = String::new();
            write_double(d, &mut out);
            assert_eq!(out, text);
        }
    }
}
