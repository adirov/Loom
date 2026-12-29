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

pub fn fixed(value: f64, digits: usize) -> String {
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

fn hundredths(value: f64) -> String {
    let bits = value.to_bits();
    let shift = 1075 - ((bits >> 52) & 0x7ff);
    let rounded = if shift < 64 {
        let product = (bits & ((1 << 52) - 1) | 1 << 52) * 100;
        let integer = product >> shift;
        let rest = product & ((1 << shift) - 1);
        let half = 1 << (shift - 1);
        integer + u64::from(rest > half || rest == half && integer & 1 != 0)
    } else {
        0
    };
    let mut number = rounded / 100;
    let fraction = (rounded % 100) as u8;
    let mut digits = [0u8; 25];
    let mut at = digits.len();
    if fraction > 0 {
        if fraction % 10 != 0 {
            at -= 1;
            digits[at] = b'0' + fraction % 10;
        }
        at -= 2;
        digits[at] = b'.';
        digits[at + 1] = b'0' + fraction / 10;
    }
    let mut group = 0;
    loop {
        if group == 3 {
            at -= 1;
            digits[at] = b' ';
            group = 0;
        }
        at -= 1;
        digits[at] = b'0' + (number % 10) as u8;
        number /= 10;
        group += 1;
        if number == 0 { break }
    }
    if value.is_sign_negative() && value.abs() >= 1e-6 {
        at -= 1;
        digits[at] = b'-';
    }
    String::from_utf8(digits[at..].to_vec()).unwrap()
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
    if value.abs() < 4_503_599_627_370_496.0 {
        return hundredths(value);
    }
    if value.abs() >= 9e15 {
        return trimmed(value, 2);
    }
    let mut text = (value as i64).to_string();
    let sign = usize::from(value < 0.0);
    let mut end = text.len();
    while end > sign + 3 {
        end -= 3;
        text.insert(end, ' ');
    }
    text
}

pub fn currency_detail(value: f64, currency: &str) -> String {
    if currency == "TON" { trimmed(value / 1_000_000_000.0, 9) } else { detail_number(value) }
}

pub fn usd_amount(converted: f64) -> String {
    format!("~${}", fixed(converted, if converted.abs() > 1.0 { 1 } else { 3 }))
}

pub fn usd(value: f64, currency: &str, rate: f64) -> String {
    if !(rate > 0.0 && rate.is_finite()) {
        return String::new();
    }
    usd_amount(if currency == "TON" { value / 1_000_000_000.0 } else { value } * rate)
}

#[cfg(test)]
mod detail_tests {
    use super::{detail_number, trimmed};

    #[test]
    fn rounded_grouping_agrees_with_fixed_point() {
        for magnitude in [0.001, 0.125, 1., 999., 1024., 9e5, 1e11, 1e13, 1e15] {
            for i in -1100..1101 {
                let value = magnitude * i as f64 / 8.;
                let expected = if value.abs() < 1e-6 { "0".into() } else { trimmed(value, 2) };
                assert_eq!(detail_number(value).replace(' ', ""), expected, "{value}");
            }
        }
    }
}
