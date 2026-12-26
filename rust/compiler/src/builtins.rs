use std::borrow::Cow;
use std::rc::Rc;

use crate::host::Host;
use crate::vm::{self, COLLECTION_LIMIT, STRING_LIMIT, binary, compare, equal, field, sort_order, string, to_int};
use crate::{BinaryOp, Builtin, ColorRef, Value, standard, text};

const REGEX_PATTERN_LIMIT: usize = 128;
const REGEX_INPUT_LIMIT: usize = 4_096;
const REGEX_WORK_LIMIT: usize = 65_536;

pub fn cost(f: Builtin, args: &[Value]) -> i64 {
    use Builtin::*;
    match f {
        DateParse | DateFormat | DateDayRange => 256,
        First | Last | IsEmpty | Abs | Round | Floor | Ceil | Fixed | Hex | Compact => 0,
        PxFloor | PxRound | PxCeil | PxCount => 0,
        RegexMatches | RegexExtract | RegexFindAll => {
            let (Some(text), Some(pattern)) =
                (args.first().and_then(Value::as_str), args.get(1).and_then(Value::as_str))
            else {
                return 0;
            };
            if text.len() > REGEX_INPUT_LIMIT || pattern.len() > REGEX_PATTERN_LIMIT {
                return 0;
            }
            let work = (text.len() + 1) * (pattern.len() + 1);
            if work <= REGEX_WORK_LIMIT { work as i64 } else { 0 }
        }
        Count => match args.first() {
            Some(Value::String(s)) => (s.len() >> 5) as i64,
            _ => 0,
        },
        Range => {
            let lo = if args.len() > 1 { args[0].as_int().unwrap_or(0) } else { 0 };
            let hi = if args.len() > 1 {
                args[1].as_int().unwrap_or(0)
            } else {
                args.first().and_then(Value::as_int).unwrap_or(0)
            };
            if hi <= lo {
                return 0;
            }
            let length = match hi.checked_sub(lo) {
                Some(length) => (length as usize).min(COLLECTION_LIMIT),
                None => COLLECTION_LIMIT,
            };
            (length >> 4) as i64
        }
        Sort | Keys => {
            let n = args.first().map(vm::size).unwrap_or(0);
            n * 1.max(64 - (n << 4).leading_zeros() as i64)
        }
        _ => args.iter().map(vm::size).sum(),
    }
}

fn clusters(text: &str) -> Vec<&str> {
    text::clusters(text).into_iter().map(|(s, e)| &text[s as usize..e as usize]).collect()
}

pub(crate) fn upper(text: &str) -> String {
    text.chars().flat_map(char::to_uppercase).collect()
}

pub(crate) fn lower(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

pub fn fixed(x: f64, digits: usize) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x.is_infinite() {
        if x > 0.0 { "inf".into() } else { "-inf".into() }
    } else {
        format!("{x:.digits$}")
    }
}

fn hex(i: i64) -> String {
    if i < 0 { format!("-{:x}", i.unsigned_abs()) } else { format!("{i:x}") }
}

fn list_of<'a>(args: &'a [Value], a0: &'a Value) -> Vec<Value> {
    if args.len() == 1 { a0.as_list().map(<[Value]>::to_vec).unwrap_or_default() } else { args.to_vec() }
}

pub(crate) fn fill(format: &str, values: &[String]) -> Option<String> {
    if format.len() > STRING_LIMIT {
        return None;
    }
    let bytes = format.as_bytes();
    let number = |from: usize| -> Option<(usize, usize)> {
        let mut j = from;
        let mut n = 0;
        while j < bytes.len() && j - from < 3 && bytes[j].is_ascii_digit() {
            n = n * 10 + (bytes[j] - b'0') as usize;
            j += 1;
        }
        if j > from { Some((n, j)) } else { None }
    };
    let is_conversion = |j: usize| j < bytes.len() && (bytes[j] == b'@' || bytes[j] == b'd');
    let mut out: Vec<u8> = Vec::new();
    let mut next = 0;
    let mut literal_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut replacement: Option<(&str, usize)> = None;
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'%' {
                replacement = Some(("%", i + 2));
            } else if is_conversion(i + 1) && next < values.len() {
                replacement = Some((&values[next], i + 2));
                next += 1;
            } else if let Some((n, end)) = number(i + 1)
                && end < bytes.len()
                && bytes[end] == b'$'
                && is_conversion(end + 1)
                && n >= 1
                && n <= values.len()
            {
                replacement = Some((&values[n - 1], end + 2));
            }
        } else if bytes[i] == b'{'
            && let Some((n, end)) = number(i + 1)
            && end < bytes.len()
            && bytes[end] == b'}'
            && n < values.len()
        {
            replacement = Some((&values[n], end + 1));
        }
        let Some((text, end)) = replacement else {
            i += 1;
            continue;
        };
        let literal = &bytes[literal_start..i];
        if out.len() + literal.len() + text.len() > STRING_LIMIT {
            return None;
        }
        out.extend_from_slice(literal);
        out.extend_from_slice(text.as_bytes());
        i = end;
        literal_start = i;
    }
    if literal_start == 0 {
        return Some(format.to_string());
    }
    let tail = &bytes[literal_start..];
    if out.len() + tail.len() > STRING_LIMIT {
        return None;
    }
    out.extend_from_slice(tail);
    Some(String::from_utf8_lossy(&out).into_owned())
}

fn precedes_ascii(lhs: &str, rhs: &str, upper_case: bool) -> bool {
    let converted = |byte: u8| {
        if upper_case { byte.to_ascii_uppercase() } else { byte.to_ascii_lowercase() }
    };
    let mut left = lhs.bytes();
    let mut right = rhs.bytes();
    for _ in 0..32 {
        let (Some(a), Some(b)) = (left.next(), right.next()) else { return lhs.len() < rhs.len() };
        if a == b {
            continue;
        }
        let (x, y) = (converted(a), converted(b));
        if x != y {
            return x < y;
        }
    }
    if upper_case { upper(lhs) < upper(rhs) } else { lower(lhs) < lower(rhs) }
}

fn ordered(a: &Value, b: &Value) -> std::cmp::Ordering {
    compare(a, b).unwrap_or(0).cmp(&0)
}

pub(crate) fn ask(host: &mut dyn Host, f: Builtin, args: &[Value]) -> Value {
    let answer = match f {
        Builtin::L10n => match args.split_first() {
            Some((key, rest)) => host.string(&key.text(), rest),
            None => None,
        },
        Builtin::L10nPlural => match (args.first().and_then(Value::as_str), args.get(1).and_then(Value::as_int)) {
            (Some(key), Some(count)) => {
                let key = if key.ends_with("_other") { Cow::Borrowed(key) } else { Cow::Owned(format!("{key}_other")) };
                let mut values = Vec::with_capacity(args.len() - 1);
                values.push(Value::Int(count));
                values.extend_from_slice(&args[2..]);
                host.string(&key, &values)
            }
            _ => None,
        },
        _ => None,
    };
    match answer {
        Some(text) if text.len() <= STRING_LIMIT => Value::String(text),
        Some(_) => Value::Null,
        None => call(f, args),
    }
}

fn scale_of(v: &Value) -> f64 {
    v.as_finite_double().filter(|s| *s > 0.0).unwrap_or(1.0)
}

fn pixels(v: f64, scale: f64) -> f64 {
    (v * scale).round()
}

pub fn pixel_number(f: Builtin, v: &Value, scale: &Value) -> Value {
    use Builtin::*;
    const EPSILON: f64 = 0.000_001;
    let scale = scale_of(scale);
    let Some(v) = v.as_finite_double() else { return Value::Null };
    Value::Double(match f {
        PxFloor => (v * scale + EPSILON).floor() / scale,
        PxRound => (v * scale).round() / scale,
        PxCeil => (v * scale - EPSILON).ceil() / scale,
        PxCount => pixels(v, scale),
        _ => return Value::Null,
    })
}

fn pixel(f: Builtin, args: &[Value]) -> Value {
    let null = Value::Null;
    pixel_number(f, args.first().unwrap_or(&null), args.last().unwrap_or(&null))
}

pub fn call(f: Builtin, args: &[Value]) -> Value {
    use Builtin::*;
    let null = Value::Null;
    let a0 = args.first().unwrap_or(&null);
    let a1 = args.get(1).unwrap_or(&null);
    match f {
        PxFloor | PxRound | PxCeil | PxCount => pixel(f, args),
        Count => Value::Int(match a0 {
            Value::List(l) => l.len() as i64,
            Value::String(s) => text::count(s) as i64,
            Value::Record(r) => r.len() as i64,
            Value::LongList(l) => l.len.min(i64::MAX as u64) as i64,
            _ => 0,
        }),
        Utf16 => Value::Int(a0.text().encode_utf16().count() as i64),
        Str => match a0 {
            Value::String(s) if s.len() <= STRING_LIMIT => a0.clone(),
            Value::String(_) => Value::Null,
            other => text::scratch(|out| {
                other.write_text(out);
                if out.len() <= STRING_LIMIT { Value::string(out) } else { Value::Null }
            }),
        },
        Upper | Lower => {
            let t = a0.as_text();
            if t.is_ascii() && t.len() <= STRING_LIMIT {
                let stays = |b: u8| if f == Upper { !b.is_ascii_lowercase() } else { !b.is_ascii_uppercase() };
                if matches!(a0, Value::String(_)) && t.bytes().all(stays) {
                    return a0.clone();
                }
                let mut out: Rc<str> = Rc::from(&*t);
                if let Some(text) = Rc::get_mut(&mut out) {
                    if f == Upper {
                        text.make_ascii_uppercase();
                    } else {
                        text.make_ascii_lowercase();
                    }
                }
                Value::String(out)
            } else if f == Upper {
                string(upper(&t))
            } else {
                string(lower(&t))
            }
        }
        Min => list_of(args, a0)
            .into_iter()
            .reduce(|best, v| if ordered(&v, &best).is_lt() { v } else { best })
            .unwrap_or_default(),
        Max => list_of(args, a0)
            .into_iter()
            .reduce(|best, v| if ordered(&best, &v).is_lt() { v } else { best })
            .unwrap_or_default(),
        Abs => match a0 {
            Value::Int(i) if *i != i64::MIN => Value::Int(i.abs()),
            _ => a0.as_double().map(|d| Value::Double(d.abs())).unwrap_or_default(),
        },
        Round => a0.as_double().map(|d| to_int(d.round())).unwrap_or_default(),
        Floor => a0.as_double().map(|d| to_int(d.floor())).unwrap_or_default(),
        Ceil => a0.as_double().map(|d| to_int(d.ceil())).unwrap_or_default(),
        Fixed => {
            let digits = a1.as_int().unwrap_or(0).clamp(0, 10) as usize;
            Value::string(&fixed(a0.as_double().unwrap_or(0.0), digits))
        }
        Contains => Value::Bool(match a0 {
            Value::List(l) => l.iter().any(|v| equal(v, a1)),
            Value::String(s) => {
                let part = a1.as_text();
                text::holds(s, &part)
            }
            Value::Record(r) => r.get(&a1.as_text()).is_some(),
            _ => false,
        }),
        Join => {
            let separator = if args.len() > 1 { a1.as_text() } else { Cow::Borrowed(", ") };
            text::scratch(|out| {
                for (i, v) in a0.as_list().unwrap_or(&[]).iter().enumerate() {
                    let t = v.as_text();
                    let added = t.len() + if i > 0 { separator.len() } else { 0 };
                    if out.len() + added > STRING_LIMIT {
                        return Value::Null;
                    }
                    if i > 0 {
                        out.push_str(&separator);
                    }
                    out.push_str(&t);
                }
                Value::string(out)
            })
        }
        L10n => {
            let format = a0.text();
            if args.len() <= 1 {
                return string(format);
            }
            let values: Vec<String> = args[1..].iter().map(Value::text).collect();
            fill(&format, &values).map(|s| Value::string(&s)).unwrap_or_default()
        }
        Plural => {
            let n = a0.as_int().unwrap_or(0);
            let forms = &args[args.len().min(1)..];
            if forms.is_empty() {
                return Value::Null;
            }
            let n10 = n.unsigned_abs() % 10;
            let n100 = n.unsigned_abs() % 100;
            let index = if forms.len() >= 3 {
                if n10 == 1 && n100 != 11 {
                    0
                } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
                    1
                } else {
                    2
                }
            } else if n == 1 {
                0
            } else {
                forms.len() - 1
            };
            let form = forms[index].text();
            if form.len() > STRING_LIMIT {
                return Value::Null;
            }
            let number = n.to_string();
            let marks = form.bytes().filter(|&b| b == b'#').count();
            if marks * (number.len() - 1) > STRING_LIMIT - form.len() {
                return Value::Null;
            }
            Value::string(&form.replace('#', &number))
        }
        Range => {
            let lo = if args.len() > 1 { a0.as_int().unwrap_or(0) } else { 0 };
            let hi = if args.len() > 1 { a1.as_int().unwrap_or(0) } else { a0.as_int().unwrap_or(0) };
            if hi <= lo {
                return Value::list(Vec::new());
            }
            let n = match hi.checked_sub(lo) {
                Some(span) => (span as usize).min(COLLECTION_LIMIT),
                None => COLLECTION_LIMIT,
            };
            Value::list((0..n as i64).map(|i| Value::Int(lo + i)).collect())
        }
        First => a0.as_list().and_then(|l| l.first().cloned()).unwrap_or_default(),
        Last => a0.as_list().and_then(|l| l.last().cloned()).unwrap_or_default(),
        Sum => sum(args, a0, a1),
        Sort => sort(args, a0, a1),
        Reverse => match a0 {
            Value::String(s) => string(clusters(s).into_iter().rev().collect()),
            _ => Value::list(a0.as_list().unwrap_or(&[]).iter().rev().cloned().collect()),
        },
        Slice => {
            let Some(l) = a0.as_list() else { return Value::Null };
            let from = a1.as_int().unwrap_or(0).clamp(0, l.len() as i64) as usize;
            let to = if args.len() > 2 {
                args[2].as_int().unwrap_or(l.len() as i64).min(l.len() as i64).max(from as i64) as usize
            } else {
                l.len()
            };
            Value::list(l[from..to].to_vec())
        }
        FilterEq => {
            let Some(l) = a0.as_list() else { return a0.clone() };
            if args.len() < 3 {
                return a0.clone();
            }
            let name = a1.text();
            Value::list(l.iter().filter(|v| equal(&field(v, &name), &args[2])).cloned().collect())
        }
        Keys => match a0 {
            Value::Record(r) => Value::list(r.shape().keys().iter().map(|k| Value::String(k.clone())).collect()),
            _ => Value::list(Vec::new()),
        },
        Trim => {
            let t = a0.as_text();
            let trimmed = t.trim_matches(char::is_whitespace);
            if trimmed.len() > STRING_LIMIT {
                Value::Null
            } else if trimmed.len() == t.len() && matches!(a0, Value::String(_)) {
                a0.clone()
            } else {
                Value::string(trimmed)
            }
        }
        IsEmpty => Value::Bool(!a0.is_truthy()),
        Hex => Value::string(&hex(a0.as_int().unwrap_or(0))),
        Compact => {
            let n = a0.as_double().unwrap_or(0.0);
            let magnitude = n.abs();
            if magnitude >= 1_000_000_000.0 {
                Value::string(&format!("{}B", fixed(n / 1_000_000_000.0, 1)))
            } else if magnitude >= 1_000_000.0 {
                Value::string(&format!("{}M", fixed(n / 1_000_000.0, 1)))
            } else if magnitude >= 10_000.0 {
                Value::string(&format!("{}K", fixed(n / 1000.0, 1)))
            } else {
                Value::string(&Value::Double(n).text())
            }
        }
        Substring => {
            let text = a0.as_text();
            let from = a1.as_int().unwrap_or(0).max(0) as usize;
            if text::simple(&text) {
                let n = text.len();
                if from > n {
                    return Value::string("");
                }
                let end = match args.get(2).and_then(Value::as_int) {
                    Some(to) => (from + (to.max(from as i64) - from as i64) as usize).min(n),
                    None => n,
                };
                if from == 0 && end == n && matches!(a0, Value::String(_)) {
                    return a0.clone();
                }
                return Value::string(&text[from..end]);
            }
            let parts = clusters(&text);
            if from > parts.len() {
                return Value::string("");
            }
            let end = match args.get(2).and_then(Value::as_int) {
                Some(to) => {
                    let length = (to.max(from as i64) - from as i64) as usize;
                    (from + length).min(parts.len())
                }
                None => parts.len(),
            };
            Value::string(&parts[from..end].concat())
        }
        PadStart | PadEnd => {
            let s = a0.as_text();
            let pad = if args.len() > 2 { args[2].as_text() } else { Cow::Borrowed(" ") };
            let width = a1.as_int().unwrap_or(0).clamp(0, STRING_LIMIT as i64) as usize;
            let count = text::count(&s);
            if width <= count || pad.is_empty() {
                return if matches!(a0, Value::String(_)) { a0.clone() } else { Value::string(&s) };
            }
            let missing = width - count;
            if text::simple(&pad) {
                let repetitions = missing / pad.len();
                let tail = &pad[..missing % pad.len()];
                if repetitions > STRING_LIMIT / pad.len()
                    || repetitions * pad.len() + tail.len() + s.len() > STRING_LIMIT
                {
                    return Value::Null;
                }
                return text::scratch(|out| {
                    if f == PadEnd {
                        out.push_str(&s);
                    }
                    for _ in 0..repetitions {
                        out.push_str(&pad);
                    }
                    out.push_str(tail);
                    if f == PadStart {
                        out.push_str(&s);
                    }
                    Value::string(out)
                });
            }
            let pad_parts = clusters(&pad);
            let repetitions = missing / pad_parts.len();
            let tail: String = pad_parts[..missing % pad_parts.len()].concat();
            if repetitions > STRING_LIMIT / pad.len() || repetitions * pad.len() + tail.len() + s.len() > STRING_LIMIT {
                return Value::Null;
            }
            let filler = pad.repeat(repetitions) + &tail;
            Value::string(&if f == PadStart { filler + &s } else { s.into_owned() + &filler })
        }
        Sin => a0.as_double().map(|d| Value::Double(d.sin())).unwrap_or_default(),
        Cos => a0.as_double().map(|d| Value::Double(d.cos())).unwrap_or_default(),
        Tan => a0.as_double().map(|d| Value::Double(d.tan())).unwrap_or_default(),
        Atan2 => match (a0.as_double(), a1.as_double()) {
            (Some(y), Some(x)) => Value::Double(y.atan2(x)),
            _ => Value::Null,
        },
        Sqrt => match a0.as_double() {
            Some(x) if x >= 0.0 => Value::Double(x.sqrt()),
            _ => Value::Null,
        },
        Pow => {
            let (Some(x), Some(y)) = (a0.as_double(), a1.as_double()) else { return Value::Null };
            let r = x.powf(y);
            if let (Value::Int(_), Value::Int(e)) = (a0, a1)
                && *e >= 0
                && r.abs() < 9e15
            {
                return Value::Int(r as i64);
            }
            if r.is_finite() { Value::Double(r) } else { Value::Null }
        }
        Random => {
            let mut z = (a0.as_int().unwrap_or(0) as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let unit = (z >> 11) as f64 / (1u64 << 53) as f64;
            if args.len() > 1
                && let Some(n) = a1.as_int()
                && n > 0
            {
                return Value::Int((unit * n as f64) as i64);
            }
            Value::Double(unit)
        }
        Color => color(args),
        Hsl => {
            if args.len() < 3 {
                return Value::Null;
            }
            let n: Vec<f64> = args.iter().map(|v| v.as_double().unwrap_or(0.0)).collect();
            let alpha = if n.len() > 3 { n[3] } else { 1.0 };
            Value::string(&ColorRef::Rgba(ColorRef::hsl(n[0], n[1], n[2], alpha)).string())
        }
        _ => standard::call(f, args),
    }
}

fn color(args: &[Value]) -> Value {
    let parse = |s: &str| if s == "clear" { Some(ColorRef::Rgba(0)) } else { ColorRef::parse(s) };
    let Some(mut c) = args.first().and_then(Value::as_str).and_then(parse) else { return Value::Null };
    let mut rest = &args[1..];
    if let Some(Value::String(second)) = rest.first() {
        let Some(dark) = parse(second) else { return Value::Null };
        c = ColorRef::Themed(Box::new(c), Box::new(dark));
        rest = &rest[1..];
    }
    if let Some(o) = rest.first().and_then(Value::as_double) {
        c = ColorRef::with_opacity(c, o);
    }
    let s = c.string();
    if s.len() <= ColorRef::MAX_LENGTH { Value::string(&s) } else { Value::Null }
}

fn sum(args: &[Value], a0: &Value, a1: &Value) -> Value {
    let Some(list) = a0.as_list() else { return Value::Int(0) };
    if args.len() > 1 {
        let name = a1.text();
        return list.iter().fold(Value::Int(0), |total, v| binary(BinaryOp::Add, &total, &field(v, &name)));
    }
    let mut total: i64 = 0;
    for (index, item) in list.iter().enumerate() {
        if let Value::Int(integer) = item
            && let Some(next) = total.checked_add(*integer)
        {
            total = next;
            continue;
        }
        let mut result = binary(BinaryOp::Add, &Value::Int(total), item);
        let mut next = index + 1;
        if let Value::Double(mut running) = result {
            while next < list.len() {
                match &list[next] {
                    Value::Double(number) => running += number,
                    Value::Int(integer) => running += *integer as f64,
                    _ => break,
                }
                next += 1;
            }
            result = Value::Double(running);
        }
        for value in &list[next..] {
            result = binary(BinaryOp::Add, &result, value);
        }
        return result;
    }
    Value::Int(total)
}

fn sort(args: &[Value], a0: &Value, a1: &Value) -> Value {
    let Some(l) = a0.as_list() else { return Value::Null };
    let mut out = l.to_vec();
    if args.len() <= 1 {
        out.sort_by(sort_order);
        return Value::list(out);
    }
    let name = a1.text();
    if (name == "upper" || name == "lower") && l.iter().any(|v| v.as_str().is_some()) {
        let plain = l.iter().all(|v| match v {
            Value::String(t) => t.len() <= STRING_LIMIT && t.len() == t.encode_utf16().count(),
            _ => false,
        });
        if plain {
            let upper_case = name == "upper";
            out.sort_by(|a, b| match (a, b) {
                (Value::String(x), Value::String(y)) => {
                    if precedes_ascii(x, y, upper_case) {
                        std::cmp::Ordering::Less
                    } else if precedes_ascii(y, x, upper_case) {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                }
                _ => std::cmp::Ordering::Equal,
            });
            return Value::list(out);
        }
        out.sort_by(|a, b| sort_order(&field(a, &name), &field(b, &name)));
        return Value::list(out);
    }
    let keys: Vec<Value> = l.iter().map(|v| field(v, &name)).collect();
    let mut order: Vec<usize> = (0..l.len()).collect();
    order.sort_by(|&a, &b| sort_order(&keys[a], &keys[b]));
    Value::list(order.into_iter().map(|i| l[i].clone()).collect())
}
