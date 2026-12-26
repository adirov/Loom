use crate::{Record, Value};

const FIRST_SECOND: f64 = -62_135_596_800.0;
const LAST_SECOND: f64 = 253_402_300_799.999;
const REFERENCE: f64 = 978_307_200.0;
const UNIX_DAY: i64 = 2_440_588;
const GREGORIAN_START: i64 = 2_299_161;
const COMMON_YEAR_MONTH_OFFSETS: [i64; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];

pub fn instant(value: &Value) -> Option<f64> {
    let Value::Record(record) = value else { return None };
    if record.len() != 1 {
        return None;
    }
    let seconds = match record.get("seconds")? {
        Value::Int(v) => *v as f64,
        Value::Double(v) => *v,
        _ => return None,
    };
    (FIRST_SECOND..=LAST_SECOND).contains(&seconds).then_some(seconds)
}

pub fn value(seconds: f64) -> Value {
    if !(FIRST_SECOND..=LAST_SECOND).contains(&seconds) {
        return Value::Null;
    }
    Value::Record(Record::from_pairs([("seconds".into(), Value::Double(seconds))]))
}

fn leap_years_before(year: i64) -> i64 {
    let last = year - 1;
    last.div_euclid(4) - last.div_euclid(100) + last.div_euclid(400)
}

fn gregorian_day(year: i64, month: i64, day: i64) -> i64 {
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    day + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045
}

fn julian_day(year: i64, month: i64, day: i64) -> i64 {
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    day + (153 * m + 2) / 5 + 365 * y + y / 4 - 32083
}

fn civil(day_number: i64) -> (i64, i64, i64) {
    let (b, c) = if day_number >= GREGORIAN_START {
        let a = day_number + 32044;
        let b = (4 * a + 3) / 146_097;
        (b, a - 146_097 * b / 4)
    } else {
        (0, day_number + 32082)
    };
    let d = (4 * c + 3) / 1461;
    let e = c - 1461 * d / 4;
    let m = (5 * e + 2) / 153;
    let day = e - (153 * m + 2) / 5 + 1;
    let month = m + 3 - 12 * (m / 10);
    let year = 100 * b + d - 4800 + m / 10;
    (year, month, day)
}

fn calendar_day(year: i64, month: i64, day: i64) -> Option<i64> {
    let gregorian = gregorian_day(year, month, day);
    let number = if gregorian >= GREGORIAN_START { gregorian } else { julian_day(year, month, day) };
    (civil(number) == (year, month, day)).then_some(number)
}

pub fn parse(text: &str) -> Value {
    let bytes = text.as_bytes();
    if !(20..=29).contains(&bytes.len()) {
        return Value::Null;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return Value::Null;
    }
    let number = |start: usize, count: usize| -> Option<i64> {
        let mut value = 0;
        for &byte in &bytes[start..start + count] {
            if !byte.is_ascii_digit() {
                return None;
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Some(value)
    };
    let fields = (|| {
        let year = number(0, 4).filter(|&y| y >= 1)?;
        let month = number(5, 2).filter(|m| (1..=12).contains(m))?;
        let day = number(8, 2).filter(|d| (1..=31).contains(d))?;
        let hour = number(11, 2).filter(|&h| h < 24)?;
        let minute = number(14, 2).filter(|&m| m < 60)?;
        let second = number(17, 2).filter(|&s| s < 60)?;
        Some((year, month, day, hour, minute, second))
    })();
    let Some((year, month, day, hour, minute, second)) = fields else { return Value::Null };
    let mut zone_start = 19;
    let mut fraction = 0.0;
    if bytes[zone_start] == b'.' {
        zone_start += 1;
        let start = zone_start;
        while zone_start < bytes.len() && bytes[zone_start].is_ascii_digit() {
            zone_start += 1;
        }
        let digits = zone_start - start;
        if !(1..=3).contains(&digits) {
            return Value::Null;
        }
        let Some(value) = number(start, digits) else { return Value::Null };
        let scale = match digits {
            1 => 10.0,
            2 => 100.0,
            _ => 1000.0,
        };
        fraction = value as f64 / scale;
    }
    let mut offset = 0;
    if bytes.len() == zone_start + 1 {
        if bytes[zone_start] != b'Z' {
            return Value::Null;
        }
    } else {
        if bytes.len() != zone_start + 6 || !matches!(bytes[zone_start], b'+' | b'-') || bytes[zone_start + 3] != b':' {
            return Value::Null;
        }
        let (Some(hours), Some(minutes)) = (number(zone_start + 1, 2), number(zone_start + 4, 2)) else {
            return Value::Null;
        };
        if hours >= 24 || minutes >= 60 {
            return Value::Null;
        }
        offset = (hours * 3600 + minutes * 60) * if bytes[zone_start] == b'-' { -1 } else { 1 };
    }
    let days = if year > 1582 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let month_start = COMMON_YEAR_MONTH_OFFSETS[month as usize - 1];
        let month_length = COMMON_YEAR_MONTH_OFFSETS[month as usize] - month_start + i64::from(leap && month == 2);
        if day > month_length {
            return Value::Null;
        }
        let days_before_year = (year - 1970) * 365 + leap_years_before(year) - leap_years_before(1970);
        days_before_year + month_start + i64::from(leap && month > 2) + day - 1
    } else {
        let Some(number) = calendar_day(year, month, day) else { return Value::Null };
        number - UNIX_DAY
    };
    let seconds = (days * 86_400 + hour * 3600 + minute * 60 + second) as f64;
    let stored = (seconds - REFERENCE) + (fraction - offset as f64);
    value(stored + REFERENCE)
}

pub fn format_utc(seconds: f64) -> Value {
    let whole = seconds.floor();
    let fractional = seconds.trunc() != seconds;
    let days = (whole / 86_400.0).floor() as i64;
    let in_day = (whole - days as f64 * 86_400.0) as i64;
    let (year, month, day) = civil(days + UNIX_DAY);
    let mut out =
        format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", in_day / 3600, in_day / 60 % 60, in_day % 60);
    if fractional {
        let millis = ((seconds - whole) * 1000.0).floor() as i64;
        out.push_str(&format!(".{:03}", millis.clamp(0, 999)));
    }
    out.push('Z');
    Value::string(&out)
}

pub fn day_range_utc(seconds: f64) -> Value {
    let start = (seconds / 86_400.0).floor() * 86_400.0;
    let (first, last) = (value(start), value(start + 86_400.0));
    if first.is_null() || last.is_null() {
        return Value::Null;
    }
    Value::list(vec![first, last])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(text: &str) -> Option<f64> {
        instant(&parse(text))
    }

    #[test]
    fn parses_and_formats() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(seconds("2024-02-29T12:00:00+01:00"), Some(1_709_204_400.0));
        assert_eq!(seconds("2023-02-29T12:00:00Z"), None);
        assert_eq!(seconds("0001-01-01T00:00:00Z"), None);
        assert_eq!(seconds("1582-10-10T00:00:00Z"), None);
        assert_eq!(seconds("1582-10-04T00:00:00Z"), Some(-12_219_379_200.0));
        assert_eq!(seconds("1582-10-15T00:00:00Z"), Some(-12_219_292_800.0));
        assert_eq!(format_utc(1_709_204_400.5), Value::string("2024-02-29T11:00:00.500Z"));
        assert_eq!(format_utc(-12_219_379_200.0), Value::string("1582-10-04T00:00:00Z"));
        let range = day_range_utc(86_400.0 * 3.5);
        assert_eq!(range.as_list().map(|l| l.len()), Some(2));
    }
}
