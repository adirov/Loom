use crate::types::Error;

pub(crate) fn max(a: f64, b: f64) -> f64 {
    if b >= a { b } else { a }
}

pub(crate) fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

pub(crate) fn positive(value: f64) -> f64 {
    if value >= 0.0 { value } else { 0.0 }
}

pub(crate) fn prefix_end(mut low: usize, mut high: usize, holds: impl Fn(usize) -> bool) -> usize {
    while low < high {
        let middle = low + (high - low) / 2;
        if holds(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

pub(crate) fn to_int(value: f64) -> Result<i64, Error> {
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if (-LIMIT..LIMIT).contains(&value) { Ok(value as i64) } else { Err(Error::OutOfRange) }
}

fn fixed(value: f64, digits: usize) -> String {
    if value.is_nan() { not_a_number(value).into() } else { format!("{value:.digits$}") }
}

fn not_a_number(value: f64) -> &'static str {
    const INDEFINITE: u64 = 0xfff8 << 48;
    if value.is_sign_positive() || cfg!(target_vendor = "apple") {
        "nan"
    } else if cfg!(windows) && value.to_bits() == INDEFINITE {
        "-nan(ind)"
    } else {
        "-nan"
    }
}

fn trimmed(value: f64, digits: usize) -> String {
    let mut text = fixed(value, digits);
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    text
}

fn grouped(value: i64) -> String {
    use std::fmt::Write;
    if value.unsigned_abs() < 1_000 {
        return value.to_string();
    }
    let mut text = String::with_capacity(26);
    write!(text, "{value}").unwrap();
    let mut end = text.len();
    let sign = usize::from(value < 0);
    while end > sign + 3 {
        end -= 3;
        text.insert(end, ' ');
    }
    text
}

pub fn scale_number(value: f64) -> String {
    let size = value.abs();
    if !value.is_finite() || size < 1e-6 {
        return "0".into();
    }
    let text = if size >= 999_950_000.0 {
        trimmed(size / 1_000_000_000.0, 1) + "B"
    } else if size >= 999_950.0 {
        trimmed(size / 1_000_000.0, 1) + "M"
    } else if size >= 999.95 {
        trimmed(size / 1_000.0, 1) + "K"
    } else if (size - size.round()).abs() < 1e-6 {
        (size.round() as i64).to_string()
    } else {
        trimmed(size, if size < 1.0 { 2 } else { 1 })
    };
    if value < 0.0 && text != "0" { format!("-{text}") } else { text }
}

pub fn detail_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".into();
    }
    if (value - value.round()).abs() < 1e-6 && value.abs() < 9e15 {
        return grouped(value.round() as i64);
    }
    let text = trimmed(value, 2);
    if !(999.0..9e15).contains(&value.abs()) {
        return text;
    }
    let whole = text.find('.').unwrap_or(text.len());
    text[..whole].parse().map_or_else(|_| text.clone(), |integer| grouped(integer) + &text[whole..])
}

pub fn currency_detail(value: f64, currency: &str) -> String {
    if currency == "TON" { trimmed(value / 1_000_000_000.0, 9) } else { detail_number(value) }
}

pub(crate) fn usd_amount(converted: f64) -> String {
    format!("~${}", fixed(converted, if converted.abs() > 1.0 { 1 } else { 3 }))
}

pub fn usd(value: f64, currency: &str, rate: f64) -> String {
    if !(rate > 0.0 && rate.is_finite()) {
        return String::new();
    }
    usd_amount(if currency == "TON" { value / 1_000_000_000.0 } else { value } * rate)
}
