pub(crate) mod batch;
pub(crate) mod canonical;
pub(crate) mod collection;
pub(crate) mod color;
mod disc;
pub(crate) mod emoji;
pub(crate) mod format_batch;
pub(crate) mod format_host;
pub(crate) mod graphemes;
mod json;
mod keys;
pub(crate) mod locale;
pub(crate) mod locale_integer;
mod motion;
pub(crate) mod numeric;
#[path = "../spans/mod.rs"]
pub(crate) mod spans;
pub(crate) mod standard;
pub(crate) mod text;
pub(crate) mod text_rows;
mod wire;

use crate::binary::Constants;
use crate::letters;
use crate::model::Value::{self, *};
use crate::operations::{binary, character_count};
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, STRING_BYTES, Values};

#[inline]
pub(crate) fn cost(v: Values<'_>, op: u8, args: &[Value]) -> Result<usize> {
    let is_plain = |value: &Value| matches!(value, Null | Bool(_) | Int(_) | Double(_));
    if !matches!(op, 15 | 65..=67) && args.iter().all(is_plain) {
        return Ok(0);
    }
    weigh(v, op, args)
}

fn weigh(v: Values<'_>, op: u8, args: &[Value]) -> Result<usize> {
    let first = args.first().copied().unwrap_or(Null);
    let size = |value| -> Result<usize> {
        Ok(match value {
            String(id) => v.string_size(id)? >> 5,
            List(range) => v.list(range)?.len() >> 4,
            Record(id) => v.record(id)?.0.len() >> 4,
            Spans(id) => v.spans(id)?.runs.len() >> 4,
            _ => 0,
        })
    };
    Ok(match op {
        65..=67 => 256,
        6..=10 | 16 | 17 | 25..=27 => 0,
        0 => {
            if let String(id) = first {
                v.string_size(id)? >> 5
            } else {
                0
            }
        }
        15 => {
            let a = v.integer(first).unwrap_or(0);
            let (lo, hi) = args
                .get(1)
                .map_or((0, a), |&b| (a, v.integer(b).unwrap_or(0)));
            (hi.saturating_sub(lo).clamp(0, COLLECTION_LIMIT as i64) as usize) >> 4
        }
        19 | 23 => {
            let n = size(first)?;
            n * (usize::BITS - (n << 4).leading_zeros()).max(1) as usize
        }
        111 => {
            if let Record(id) = first {
                v.record(id)?.0.len()
            } else {
                0
            }
        }
        50 | 69 | 70 => {
            let [String(input), String(pattern), ..] = args else {
                return Ok(0);
            };
            let input = v.string(*input)?;
            let pattern = v.string(*pattern)?;
            loom_regex::evaluation_cost(input.len(), pattern)
        }
        _ => {
            let mut sum = 0usize;
            for &item in args {
                let more = match item {
                    Null | Bool(_) | Int(_) | Double(_) => continue,
                    String(id) => v.string_size(id)? >> 5,
                    _ => size(item)?,
                };
                sum = sum.checked_add(more).ok_or(Error::Limit("builtin work"))?;
            }
            sum
        }
    })
}

#[inline]
pub(crate) fn short(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Option<Value>> {
    match (op, args) {
        (2 | 3 | 32 | 33, _) => text::ascii(constants, arena, op, args),
        _ => Ok(numeric::plain(op, args)),
    }
}

pub(crate) fn join(
    v: Values<'_>,
    args: &[Value],
    separator: &str,
) -> Result<Option<std::string::String>> {
    use std::fmt::Write;
    let mut text = std::string::String::new();
    for (i, &arg) in args.iter().enumerate() {
        let sep = if i == 0 { "" } else { separator };
        if text.len() + sep.len() + 24 <= STRING_BYTES {
            match arg {
                Int(n) => {
                    text.push_str(sep);
                    let _ = write!(text, "{n}");
                    continue;
                }
                Double(d) if d.trunc() == d && d.abs() < 9.2e18 => {
                    text.push_str(sep);
                    let _ = write!(text, "{}", d as i64);
                    continue;
                }
                Double(d) if (0.0001..1e15).contains(&d.abs()) => {
                    text.push_str(sep);
                    let _ = write!(text, "{d}");
                    continue;
                }
                _ => {}
            }
        }
        let item = text::text(v, arg)?;
        if text.len() + sep.len() + item.len() > STRING_BYTES {
            return Ok(None);
        }
        text.push_str(sep);
        text.push_str(&item);
    }
    Ok(Some(text))
}

pub(crate) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = args.first().copied().unwrap_or(Null);
    let b = args.get(1).copied().unwrap_or(Null);
    let c = args.get(2).copied().unwrap_or(Null);
    let list = if let List(range) = a {
        v.list(range)?
    } else {
        &[]
    };
    Ok(match op {
        0 => Int(match a {
            Record(id) => v.record(id)?.0.len() as i64,
            Spans(id) => {
                let p = v.spans(id)?;
                if p.plain {
                    i64::from(!v.string(p.text)?.is_empty())
                } else {
                    p.runs.len() as i64
                }
            }
            String(id) => character_count(v.string(id)?)?,
            _ => list.len() as i64,
        }),
        1 => match a {
            String(_) => a,
            Spans(id) => String(v.spans(id)?.text),
            _ => arena.written(|arena| arena.write(constants, a))?,
        },
        6..=9 | 34..=39 => numeric::math(op, v.number(a), v.number(b)),
        2 | 3 | 24 | 31..=33 | 44 | 45 | 96..=100 | 105 | 108 => {
            return text::call(constants, arena, op, args);
        }
        10 | 27 | 71 | 72 | 77 | 89..=95 => return numeric::call(constants, arena, op, args),
        29 | 30 | 75 | 76 | 78..=80 | 88 | 110 => return color::call(constants, arena, op, args),
        74 if matches!(a, String(_)) => return text::call(constants, arena, op, args),
        4 | 5 | 19 | 41..=43 | 49 | 68 | 73 | 74 => {
            return collection::call(constants, arena, op, args);
        }
        109 => return disc::call(constants, arena, a),
        104 => return spans::text_runs(constants, arena, args),
        55..=60 | 65..=67 | 81..=87 | 102 | 103 => return locale::call(constants, arena, op, args),
        11 => match a {
            String(id) => Bool(text::contains(v.string(id)?, &text::text(v, b)?)?),
            _ => return collection::call(constants, arena, op, args),
        },
        12 => {
            if let [item @ String(_)] = list {
                return Ok(*item);
            }
            let sep = if args.len() > 1 {
                text::text(v, b)?
            } else {
                ", ".into()
            };
            match join(v, list, &sep)? {
                Some(text) => arena.string(text)?,
                None => Null,
            }
        }
        13 if args.len() == 1 && matches!(a, String(_)) => a,
        13 | 48 => {
            if op == 48 && !matches!(a, String(_)) {
                return Ok(Null);
            }
            let template = v.text(a)?;
            let mut strings = Vec::new();
            let mut bytes = 0;
            for &arg in args.iter().skip(1) {
                let text = v.text(arg)?;
                bytes += text.len();
                if bytes > crate::values::STATE_BYTES {
                    return Err(Error::Limit("format arguments"));
                }
                strings.push(text);
            }
            match crate::format::fill(&template, &strings) {
                Some(text) => arena.string(text)?,
                None => Null,
            }
        }
        14 => {
            let n = v.integer(a).unwrap_or(0);
            let forms = args.get(1..).unwrap_or_default();
            if forms.is_empty() {
                return Ok(Null);
            }
            let x = n.unsigned_abs();
            let index = if forms.len() >= 3 {
                if x % 10 == 1 && x % 100 != 11 {
                    0
                } else if (2..=4).contains(&(x % 10)) && !(12..=14).contains(&(x % 100)) {
                    1
                } else {
                    2
                }
            } else if x == 1 {
                0
            } else {
                forms.len() - 1
            };
            let text = text::text(v, forms[index])?;
            if matches!(forms[index], String(_)) && !text.contains('#') {
                return Ok(forms[index]);
            }
            let value = n.to_string();
            if text.len() + text.matches('#').count() * (value.len() - 1) > STRING_BYTES {
                return Ok(Null);
            }
            arena.string(text.replace('#', &value))?
        }
        61 => {
            let (String(id), Some(n)) = (a, v.integer(b)) else {
                return Ok(Null);
            };
            let key = v.string(id)?;
            let other = if key.ends_with("_other") {
                key.to_owned()
            } else {
                format!("{key}_other")
            };
            let mut values = vec![n.to_string()];
            for &arg in args.iter().skip(2) {
                values.push(v.text(arg)?)
            }
            match crate::format::fill(&other, &values) {
                Some(s) => arena.string(s)?,
                None => Null,
            }
        }
        40 => {
            let unit = numeric::random(v.integer(a).unwrap_or(0));
            if let Some(n) = v.integer(b).filter(|n| *n > 0) {
                Int((unit * n as f64) as i64)
            } else {
                Double(unit)
            }
        }
        106 if !matches!(a, String(id) if (1..=128).contains(&v.string(id)?.len())) => Bool(false),
        106 => return Err(Error::Unsupported("symbol availability")),
        107 if !matches!(a,String(id) if !v.string(id)?.is_empty()) => Null,
        107 => return Err(Error::Unsupported("image dimensions")),
        111 => {
            let Record(id) = a else { return Ok(a) };
            let (keys, values) = v.record(id)?;
            let fields: Vec<_> = keys.iter().zip(values).map(|(&k, &v)| (k, v)).collect();
            let String(key) = arena.push_text("key")? else {
                return Err(Error::InvalidReference);
            };
            let String(value) = arena.push_text("value")? else {
                return Err(Error::InvalidReference);
            };
            let mut entries = Vec::with_capacity(fields.len());
            for (name, item) in fields {
                entries.push(arena.record(constants, &[key, value], &[String(name), item])?)
            }
            arena.list(&entries)?
        }
        112 => {
            return keys::label(constants, arena, a, keys::Keys::HERE);
        }
        15 => {
            let first = v.integer(a).unwrap_or(0);
            let (lo, hi) = if args.len() > 1 {
                (first, v.integer(b).unwrap_or(0))
            } else {
                (0, first)
            };
            let count = hi.saturating_sub(lo).clamp(0, COLLECTION_LIMIT as i64);
            arena.import_items(None, count as usize, |_, i| Ok(Int(lo + i as i64)))?
        }
        16 => list.first().copied().unwrap_or(Null),
        17 => list.last().copied().unwrap_or(Null),
        18 => {
            let field = if args.len() > 1 {
                Some(v.text(b)?)
            } else {
                None
            };
            let count = match a {
                List(range) => range.count as usize,
                Record(id) if field.is_some() => v.record(id)?.0.len(),
                _ => 0,
            };
            let mut total = 0i64;
            let mut start = 0;
            if field.is_none() {
                while let Some(&Int(n)) = list.get(start) {
                    let Some(next) = total.checked_add(n) else {
                        break;
                    };
                    total = next;
                    start += 1;
                }
            }
            let mut sum = Int(total);
            for i in start..count {
                let v = Values { constants, arena };
                let term = match a {
                    List(range) => {
                        let item = v.list(range)?[i];
                        if let Some(key) = &field {
                            v.lookup(item, key)?
                        } else {
                            item
                        }
                    }
                    Record(id) => {
                        let (keys, items) = v.record(id)?;
                        match field.as_deref() {
                            Some("key") => String(keys[i]),
                            Some("value") => items[i],
                            _ => Null,
                        }
                    }
                    _ => unreachable!(),
                };
                sum = binary(constants, arena, 0, sum, term)?;
            }
            sum
        }
        20 if matches!(a, String(_)) => return text::call(constants, arena, op, args),
        20 => match a {
            List(_) if list.len() <= 1 => a,
            List(_) if list.len() > COLLECTION_LIMIT => Null,
            List(range) => arena.reversed_list(constants, range)?,
            _ => arena.empty_list(),
        },
        21 => {
            let List(mut range) = a else { return Ok(Null) };
            let len = i64::from(range.count);
            let start = v.integer(b).unwrap_or(0).clamp(0, len);
            let end = v.integer(c).unwrap_or(len).clamp(start, len);
            range.start += start as u32;
            range.count = (end - start) as u32;
            List(range)
        }
        22 => return collection::call(constants, arena, op, args),
        23 => {
            let keys = if let Record(id) = a {
                v.record(id)?.0
            } else {
                &[]
            };
            arena.list(&keys.iter().copied().map(String).collect::<Vec<_>>())?
        }
        25 => Bool(!v.truth(a)?),
        26 => {
            let i = v.integer(a).unwrap_or(0);
            let mut digits = [0; 17];
            let mut start = digits.len();
            let mut n = i.unsigned_abs();
            loop {
                start -= 1;
                digits[start] = b"0123456789abcdef"[(n & 15) as usize];
                n >>= 4;
                if n == 0 {
                    break;
                }
            }
            if i < 0 {
                start -= 1;
                digits[start] = b'-';
            }
            arena.push_text(std::str::from_utf8(&digits[start..]).unwrap())?
        }
        28 => {
            let source = text::text(v, a)?;
            let units = if source.len() < 8 {
                source.encode_utf16().count()
            } else {
                text::utf16_count(&source)
            };
            Int(units as i64)
        }
        46 | 47 => {
            let (String(text), String(part)) = (a, b) else {
                return Ok(Null);
            };
            let (text, part) = (v.string(text)?, v.string(part)?);
            if !text.is_ascii() || !part.is_ascii() {
                return letters::borders(text, part, op == 47)
                    .map(Bool)
                    .ok_or(Error::Unsupported("Unicode prefix or suffix"));
            }
            Bool(if op == 46 {
                text.starts_with(part)
                    && !(part.ends_with('\r') && text[part.len()..].starts_with('\n'))
            } else {
                text.ends_with(part)
                    && !(part.starts_with('\n') && text[..text.len() - part.len()].ends_with('\r'))
            })
        }
        101 => return emoji::normalize(constants, arena, a, None),
        50 | 69 | 70 => {
            let (String(input), String(pattern)) = (a, b) else {
                return Ok(Null);
            };
            static PROGRAMS: std::sync::LazyLock<loom_regex::Cache> =
                std::sync::LazyLock::new(loom_regex::Cache::default);
            let (text, pattern) = (v.string(input)?, v.string(pattern)?);
            match op {
                50 => PROGRAMS.matches(text, pattern).map_or(Null, Bool),
                69 => {
                    let group = v.integer(c).unwrap_or(0);
                    match PROGRAMS.extract(text, pattern, group) {
                        None => Null,
                        Some(part) if part.len() == text.len() => a,
                        Some(part) => arena.string(part.to_owned())?,
                    }
                }
                _ => {
                    let limit = v.integer(c).unwrap_or(32);
                    let group = args.get(3).and_then(|&value| v.integer(value)).unwrap_or(0);
                    let Some(parts) = PROGRAMS.find_all(text, pattern, limit, group) else {
                        return Ok(Null);
                    };
                    let owned: Vec<_> = parts
                        .into_iter()
                        .map(|part| (part.len() != text.len()).then(|| part.to_owned()))
                        .collect();
                    let mut results = [Null; loom_regex::MAX_MATCHES];
                    let count = owned.len();
                    for (slot, item) in results.iter_mut().zip(owned) {
                        *slot = match item {
                            Some(item) => arena.string(item)?,
                            None => a,
                        };
                    }
                    arena.list(&results[..count])?
                }
            }
        }
        63 => return json::encode(constants, arena, a),
        51..=54 | 62 | 64 => return wire::call(constants, arena, op, args),
        _ => return Err(Error::Builtin(op)),
    })
}

#[cfg(test)]
mod proof;
