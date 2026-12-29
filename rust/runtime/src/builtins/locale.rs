use crate::binary::Constants;
use crate::model::Value::{self, *};
use crate::values::{Arena, Error, Result, Values};
use std::borrow::Cow;

pub(super) fn record(
    constants: &Constants<'_>,
    arena: &mut Arena,
    fields: &[(&str, Value)],
) -> Result<Value> {
    let sorted = fields.windows(2).all(|w| w[0].0 < w[1].0);
    let values: Vec<_> = fields.iter().map(|&(_, value)| value).collect();
    if sorted
        && let Some(shape) =
            arena.shared_shape(constants, fields.iter().map(|&(name, _)| Ok(name)))?
    {
        return arena.shaped(shape, &values);
    }
    let mut keys = Vec::with_capacity(fields.len());
    for &(name, _) in fields {
        let String(id) = arena.push_text(name)? else {
            return Err(Error::InvalidReference);
        };
        keys.push(id);
    }
    if sorted {
        arena.record_ordered(constants, &keys, &values)
    } else {
        arena.record(constants, &keys, &values)
    }
}
pub(super) const EPOCH: f64 = 978_307_200.0;
const FIRST: f64 = -62_135_596_800.0;
const LAST: f64 = 253_402_300_799.999;
const OFFSETS: [i64; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];

fn days(year: i64) -> i64 {
    let y = year - 1;
    (year - 1970) * 365 + y / 4 - y / 100 + y / 400 - 477
}
fn month_days(year: i64, month: usize) -> i64 {
    OFFSETS[month - 1]
        + i64::from(month > 2 && year % 4 == 0 && (year % 100 != 0 || year % 400 == 0))
}
fn parse(s: &str, historical: Option<(f64, i64)>) -> Result<Option<f64>> {
    let b = s.as_bytes();
    if !(20..=29).contains(&b.len()) || [b[4], b[7], b[10], b[13], b[16]] != *b"--T::" {
        return Ok(None);
    }
    fn digits(b: &[u8]) -> Option<i64> {
        b.iter().try_fold(0i64, |n, &d| {
            d.is_ascii_digit().then(|| n * 10 + i64::from(d - b'0'))
        })
    }
    let (Some(y), Some(m), Some(day), Some(h), Some(min), Some(sec)) = (
        digits(&b[0..4]),
        digits(&b[5..7]),
        digits(&b[8..10]),
        digits(&b[11..13]),
        digits(&b[14..16]),
        digits(&b[17..19]),
    ) else {
        return Ok(None);
    };
    if y < 1
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&day)
        || h >= 24
        || min >= 60
        || sec >= 60
    {
        return Ok(None);
    }
    let mut zone = &b[19..];
    let mut fraction = 0.0;
    if zone[0] == b'.' {
        let count = zone[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if !(1..=3).contains(&count) {
            return Ok(None);
        }
        fraction =
            digits(&zone[1..=count]).unwrap_or_default() as f64 / [10.0, 100.0, 1000.0][count - 1];
        zone = &zone[count + 1..];
    }
    let offset = if zone == b"Z" {
        0
    } else {
        if zone.len() != 6 || !matches!(zone[0], b'+' | b'-') || zone[3] != b':' {
            return Ok(None);
        }
        let (Some(h), Some(m)) = (digits(&zone[1..3]), digits(&zone[4..6])) else {
            return Ok(None);
        };
        if h >= 24 || m >= 60 {
            return Ok(None);
        }
        (h * 3600 + m * 60) * if zone[0] == b'-' { -1 } else { 1 }
    };
    let seconds = if y <= 1582 {
        let (seconds, observed_day) =
            historical.ok_or(Error::Unsupported("Foundation historical calendar"))?;
        if !seconds.is_finite() || seconds.fract() != 0.0 || !(1..=31).contains(&observed_day) {
            return Err(Error::InvalidReference);
        }
        if (y == 1582 || day > 28) && observed_day != day {
            return Ok(None);
        }
        seconds
    } else {
        let m = m as usize;
        if day > month_days(y, m + 1) - month_days(y, m) {
            return Ok(None);
        }
        ((days(y) + month_days(y, m) + day - 1) * 86400 + h * 3600 + min * 60 + sec) as f64
    };
    let value = ((seconds - EPOCH) + (fraction - offset as f64)) + EPOCH;
    Ok((FIRST..=LAST).contains(&value).then_some(value))
}

fn instant(c: &Constants<'_>, arena: &mut Arena, seconds: Option<f64>) -> Result<Value> {
    match seconds {
        Some(seconds) => record(c, arena, &[("seconds", Double(seconds))]),
        None => Ok(Null),
    }
}

pub(super) fn historical_instant(
    c: &Constants<'_>,
    arena: &mut Arena,
    input: Value,
    seconds: f64,
    day: i64,
) -> Result<Value> {
    let String(id) = input else {
        return Ok(Null);
    };
    let source = Values {
        constants: c,
        arena,
    }
    .string(id)?;
    let parsed = parse(source, Some((seconds, day)))?;
    instant(c, arena, parsed)
}

pub(crate) fn date_parts(
    c: &Constants<'_>,
    arena: &mut Arena,
    seconds: f64,
    offset: i32,
    include_ordinal: bool,
) -> Result<Value> {
    let local = (seconds - EPOCH).floor() + EPOCH + f64::from(offset);
    if !(-62_135_769_600.0..=LAST + 86_400.0).contains(&local) {
        return Err(Error::Unsupported("Foundation historical calendar"));
    }
    let day = (local / 86400.0).floor() as i64;
    let second = local as i64 - day * 86400;
    let start = |year: i64| {
        if year > 1582 {
            days(year)
        } else {
            (year - 1) * 365 + (year - 1).div_euclid(4) - 719_164
        }
    };
    let mut year = 1970 + (day as f64 / 365.2425).floor() as i64;
    if day < start(year) {
        year -= 1;
    } else if day >= start(year + 1) {
        year += 1;
    }
    let ordinal = day - start(year) + 1;
    let (shape, date) = if day < -141_427 {
        (if year % 4 == 0 { 4 } else { 1 }, ordinal)
    } else {
        (year, day - days(year) + 1)
    };
    let month = (1..=12)
        .rev()
        .find(|&m| month_days(shape, m) < date)
        .unwrap_or(1);
    let fields = [
        ("year", Int(year)),
        ("month", Int(month as i64)),
        ("day", Int(date - month_days(shape, month))),
        ("weekday", Int((day + 4).rem_euclid(7) + 1)),
        ("hour", Int(second / 3600)),
        ("minute", Int(second / 60 % 60)),
        ("second", Int(second % 60)),
        ("tzOffset", Int(i64::from(offset))),
        ("dayOfYear", Int(ordinal)),
    ];
    record(c, arena, &fields[..8 + usize::from(include_ordinal)])
}

pub fn locale_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._@=".contains(&b))
}

pub fn valid_time(hour: i64, minute: i64) -> bool {
    (0..24).contains(&hour) && (0..60).contains(&minute)
}

pub fn date_pattern(len: usize) -> bool {
    (1..=64).contains(&len)
}

pub fn calendar(name: &str) -> Option<bool> {
    match name {
        "current" => Some(true),
        "locale" => Some(false),
        _ => None,
    }
}

pub fn valid_date(n: f64) -> bool {
    n.abs() <= 253_402_300_799.0
}

pub fn valid_duration(n: f64) -> bool {
    n >= 0.0 && valid_date(n)
}

pub fn template(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b"GyYuUQqMLwWdDFgEecabBhHKkjJmsSAzZOvVXx ',-./:".contains(&b))
}
fn style(s: &str) -> bool {
    matches!(
        s,
        "short"
            | "medium"
            | "long"
            | "full"
            | "time"
            | "dateTime"
            | "shortDateTime"
            | "longDateTime"
            | "mediumDateTime"
            | "dateTimeSeconds"
    )
}
fn date_option(v: Values<'_>, option: Value) -> Result<bool> {
    Ok(match option {
        Null => true,
        String(id) => {
            let name = v.string(id)?;
            style(name) || template(name)
        }
        Record(id) => {
            let (keys, fields) = v.record(id)?;
            if keys.len() > 3 {
                return Ok(false);
            }
            let mut specified = false;
            for (&key, &field) in keys.iter().zip(fields) {
                match (v.string(key)?, field) {
                    ("pattern" | "style" | "calendar", Null) => (),
                    ("calendar", String(id)) if v.string(id)? == "gregorian" => (),
                    ("pattern", String(id))
                        if !specified && (1..=64).contains(&v.string(id)?.len()) =>
                    {
                        specified = true
                    }
                    ("style", String(id)) if !specified && style(v.string(id)?) => specified = true,
                    _ => return Ok(false),
                }
            }
            true
        }
        _ => false,
    })
}

pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = |i: usize| args.get(i).copied().unwrap_or(Null);
    let num = |i| v.double(a(i));
    let integer = |i| v.integer(a(i));
    let string = |i| -> Result<Option<&str>> {
        Ok(if let String(id) = a(i) {
            Some(v.string(id)?)
        } else {
            None
        })
    };
    let locale = |i| -> Result<bool> {
        if a(i) == Null {
            return Ok(true);
        }
        Ok(string(i)?.is_some_and(locale_name))
    };
    let zone = |i| -> Result<bool> {
        if a(i) == Null {
            return Ok(true);
        }
        Ok(string(i)?.is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-/_".contains(&b))
        }))
    };
    let date = |i| num(i).is_some_and(valid_date);
    let currency = |i, upper| -> Result<bool> {
        Ok(string(i)?.is_some_and(|s| {
            s.len() == 3
                && s.bytes().all(|b| {
                    if upper {
                        b.is_ascii_uppercase()
                    } else {
                        b.is_ascii_alphabetic()
                    }
                })
        }))
    };
    let system = match op {
        55 => num(0).is_some_and(f64::is_finite),
        56 => num(0).is_some_and(f64::is_finite) && currency(1, true)?,
        57 => date(0) && date_option(v, a(1))? && locale(2)? && zone(3)?,
        58 => date(0) && date(1),
        59 => num(0).is_some_and(|n| n.is_finite() && n >= 0.0),
        60 => num(0).is_some_and(valid_duration),
        65 => {
            let Some(source) = string(0)? else {
                return Ok(Null);
            };
            let seconds = parse(source, None)?;
            return instant(constants, arena, seconds);
        }
        66 | 67 => {
            let Record(id) = a(0) else { return Ok(Null) };
            let valid = v.record(id)?.0.len() == 1
                && matches!(v.lookup(a(0), "seconds")?, Int(_) | Double(_))
                && v.double(v.lookup(a(0), "seconds")?)
                    .is_some_and(|n| (FIRST..=LAST).contains(&n))
                && zone(1)?;
            let utc =
                a(1) == Null || matches!(string(1)?, Some("UTC" | "GMT" | "Etc/UTC" | "Etc/GMT"));
            if valid && utc && op == 67 {
                let seconds = v.double(v.lookup(a(0), "seconds")?).unwrap();
                let start = (((seconds - EPOCH).floor() + EPOCH) / 86400.0).floor() * 86400.0;
                let end = start + 86400.0;
                if start >= -12_212_553_600.0 {
                    if end > LAST {
                        return Ok(Null);
                    }
                    let lo = record(constants, arena, &[("seconds", Double(start))])?;
                    let hi = record(constants, arena, &[("seconds", Double(end))])?;
                    return arena.list(&[lo, hi]);
                }
            }
            valid
        }
        81 => {
            if date(0) && matches!(string(1)?, Some("UTC" | "GMT" | "Etc/UTC" | "Etc/GMT")) {
                return date_parts(constants, arena, num(0).unwrap(), 0, true);
            }
            date(0) && zone(1)?
        }
        82 => {
            integer(0).zip(integer(1)).is_some_and(|(hour, minute)| valid_time(hour, minute))
                && locale(2)?
        }
        83 => locale(0)?,
        84 => string(0)?.is_some_and(template) && locale(1)?,
        85 => {
            num(0).is_some_and(f64::is_finite)
                && (a(1) == Null || integer(1).is_some())
                && locale(2)?
        }
        86 => currency(0, false)? && locale(1)?,
        87 => {
            let raw = match a(0) {
                Int(i) => Cow::Owned(i.to_string()),
                Double(d) if d.fract() == 0.0 && d.abs() < 9_007_199_254_740_992.0 => {
                    Cow::Owned((d as i64).to_string())
                }
                String(id) => Cow::Borrowed(v.string(id)?),
                _ => return Ok(Null),
            };
            let digits = raw.strip_prefix(['+', '-']).unwrap_or(&raw);
            if digits.is_empty() || digits.len() > 80 || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return Ok(Null);
            }
            let Some(dec) = integer(1).filter(|n| (0..=30).contains(n)) else {
                return Ok(Null);
            };
            let max = if a(2) == Null {
                dec
            } else {
                let Some(n) = integer(2) else { return Ok(Null) };
                n.clamp(0, dec)
            };
            let min = if a(3) == Null {
                0
            } else {
                let Some(n) = integer(3) else { return Ok(Null) };
                n.clamp(0, max)
            };
            let dec_sep = string(4)?;
            let group = string(5)?;
            if (a(4) != Null && dec_sep.is_none_or(|s| s.len() > 8))
                || (a(5) != Null && group.is_none_or(|s| s.len() > 8))
            {
                return Ok(Null);
            }
            let digits = digits.trim_start_matches('0');
            let negative = raw.starts_with('-') && !digits.is_empty();
            let digits = if digits.is_empty() { "0" } else { digits };
            let cut = digits.len().saturating_sub(dec as usize);
            let whole = if cut == 0 { "0" } else { &digits[..cut] };
            let mut fraction = "0".repeat((dec as usize).saturating_sub(digits.len()));
            fraction.push_str(&digits[cut..]);
            fraction.truncate(max as usize);
            while fraction.len() > min as usize && fraction.ends_with('0') {
                fraction.pop();
            }
            if (dec_sep.is_none() && !fraction.is_empty()) || (group.is_none() && whole.len() > 3) {
                true
            } else {
                let mut made = std::string::String::new();
                if negative {
                    made.push('-')
                }
                for (i, b) in whole.bytes().enumerate() {
                    if i != 0 && (whole.len() - i) % 3 == 0 {
                        made.push_str(group.unwrap_or_default())
                    }
                    made.push(b as char)
                }
                if !fraction.is_empty() {
                    made.push_str(dec_sep.unwrap_or_default());
                    made.push_str(&fraction)
                }
                return arena.string(made);
            }
        }
        102 => {
            let n = match a(0) {
                Int(i) => i,
                Double(d) if d.fract() == 0.0 && d.abs() < 9.2e18 => d as i64,
                _ => return Ok(Null),
            };
            if !locale(1)? {
                return Ok(Null);
            }
            if n.unsigned_abs() < 1000 {
                return arena.string(n.to_string());
            }
            let mut n = n;
            for suffix in ["K", "M", "B", "T"] {
                let scaled = (n / 100) as f64 / 10.0;
                if scaled.abs() >= 1000.0 {
                    n = scaled as i64;
                    continue;
                }
                if scaled.fract() != 0.0 {
                    return Err(Error::Unsupported("locale formatter"));
                }
                return arena.string(format!("{}{suffix}", scaled as i64));
            }
            return Ok(Null);
        }
        103 => {
            date(0)
                && string(1)?.is_some_and(|s| date_pattern(s.len()))
                && locale(2)?
                && zone(3)?
                && (a(4) == Null || string(4)?.and_then(calendar).is_some())
        }
        _ => return Err(Error::Builtin(op)),
    };
    if system {
        Err(Error::Unsupported("locale formatter"))
    } else {
        Ok(Null)
    }
}

pub(super) fn day_start(v: Values<'_>, args: &[Value], facts: &[Value]) -> Result<Value> {
    let [y, m, d] = args else {
        return Ok(Null);
    };
    let (Some(year @ 1..=9999), Some(month @ 1..=12), Some(day @ 1..=31)) =
        (v.integer(*y), v.integer(*m), v.integer(*d))
    else {
        return Ok(Null);
    };
    let month = month as usize;
    let start = month_days(year, month);
    if year > 1582 && day > month_days(year, month + 1) - start {
        return Ok(Null);
    }
    match facts {
        [Int(before), Int(after)]
            if year > 1582 && before == after && before.unsigned_abs() <= 86400 =>
        {
            Ok(Int((days(year) + start + day - 1) * 86400 - before))
        }
        [Int(observed), Double(seconds)] if seconds.is_finite() && seconds.abs() < 1e12 => {
            Ok(if day == *observed {
                Int(*seconds as i64)
            } else {
                Null
            })
        }
        [Null] => Ok(Null),
        [] => Err(Error::Unsupported("local day boundaries")),
        _ => Err(Error::InvalidReference),
    }
}
