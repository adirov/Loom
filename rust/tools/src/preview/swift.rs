//! The few Foundation behaviours the preview code of the Swift side leans on.

pub use loom_code_editor::preview::{Rect, Size};

/// `String(Double)` of Swift: the shortest digits that read back, plain from 1e-4 up to 2^53, else `1e-05` or `1.5e+16`.
pub fn double_description(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.into();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0.0");
    }
    let mut scientific = format!("{:e}", value.abs());
    // Among the shortest digits that read back Swift takes the nearest one, a tie to the even digit.
    let digits_count = scientific.split('e').next().unwrap_or("").chars().filter(char::is_ascii_digit).count();
    let nearest = format!("{:.*e}", digits_count - 1, value.abs());
    if nearest.parse::<f64>() == Ok(value.abs()) {
        scientific = nearest;
    }
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if !(-4..16).contains(&exponent) || value.abs() > 9007199254740992.0 {
        let fraction = if digits.len() > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        let marker = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{}{fraction}e{marker}{:02}", &digits[..1], exponent.abs());
    }
    if exponent < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1) as usize));
    }
    let integer = exponent as usize + 1;
    if digits.len() <= integer {
        format!("{sign}{digits}{}.0", "0".repeat(integer - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..integer], &digits[integer..])
    }
}

/// `Double(_: String)`: decimal, `inf`, `nan` and the hexadecimal floats `strtod` reads.
pub fn parse_double(text: &str) -> Option<f64> {
    let (negative, body) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        let (mantissa, exponent) = match hex.split_once(['p', 'P']) {
            Some((m, e)) => (m, e.parse::<i32>().ok()?),
            None => (hex, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if whole.is_empty() && fraction.is_empty() {
            return None;
        }
        let mut result = 0.0f64;
        for digit in whole.chars() {
            result = result * 16.0 + f64::from(digit.to_digit(16)?);
        }
        let mut scale = 1.0 / 16.0;
        for digit in fraction.chars() {
            result += f64::from(digit.to_digit(16)?) * scale;
            scale /= 16.0;
        }
        let value = result * 2f64.powi(exponent);
        return Some(if negative { -value } else { value });
    }
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-')) {
        return None;
    }
    let value: f64 = body.parse().ok()?;
    Some(if negative { -value } else { value })
}
