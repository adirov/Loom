use super::Constants;
use crate::model::Value::{self, *};
use crate::number::{double_text, parse_int};
use crate::values::{Arena, Result, Values, push_int};
use loom_numbers::Number;
use std::cmp::Ordering;
use std::fmt::Write;

pub(super) fn exact_int(value: Value) -> Option<i64> {
    match value {
        Int(integer) => Some(integer),
        Double(number) => loom_numbers::exact(number),
        _ => None,
    }
}

pub(crate) fn plain(op: u8, args: &[Value]) -> Option<Value> {
    let number = |at: usize| args.get(at).map_or(Some(Number::Null), |value| value.scalar());
    let is_number = |value: &Value| matches!(value, Int(_) | Double(_));
    Some(match op {
        6..=9 | 34..=39 => math(op, number(0)?, number(1)?),
        4 | 5 if args.len() == 2 && args.iter().all(is_number) => {
            let wanted = if op == 4 { Ordering::Less } else { Ordering::Greater };
            let order = loom_numbers::order(number(1)?, number(0)?);
            args[usize::from(order == Some(wanted))]
        }
        49 if args.len() == 3 && args.iter().all(is_number) => {
            let (value, low, high) = (number(0)?, number(1)?, number(2)?);
            if loom_numbers::order(low, high)?.is_gt() {
                Null
            } else if loom_numbers::order(value, low)?.is_lt() {
                args[1]
            } else if loom_numbers::order(value, high)?.is_gt() {
                args[2]
            } else {
                args[0]
            }
        }
        40 if let &[Int(seed)] = args => Double(random(seed)),
        _ => return None,
    })
}

pub(super) fn math(op: u8, a: Number, b: Number) -> Value {
    use loom_numbers::{abs, atan2, ceil, cos, floor, pow, round, sin, sqrt, tan};
    match op {
        6 => abs(a),
        7 => round(a),
        8 => floor(a),
        9 => ceil(a),
        34 => sin(a),
        35 => cos(a),
        36 => tan(a),
        37 => atan2(a, b),
        38 => pow(a, b),
        39 => sqrt(a),
        _ => Number::Null,
    }
    .into()
}

fn shift(value: i64, count: i64, left: bool) -> i64 {
    let magnitude = count.unsigned_abs();
    if left == (count >= 0) {
        if magnitude >= 64 {
            0
        } else {
            value << magnitude
        }
    } else {
        value >> magnitude.min(63)
    }
}

fn bits(op: u8, args: &[Value]) -> Value {
    let [first, second] = args else { return Null };
    let (Some(a), Some(b)) = (exact_int(*first), exact_int(*second)) else {
        return Null;
    };
    Int(match op {
        89 => a & b,
        90 => a | b,
        91 => a ^ b,
        92 | 93 => shift(a, b, op == 92),
        94 => a.wrapping_mul(b),
        95 => {
            let mut x = (a as u32).wrapping_mul(73_856_093) ^ (b as u32).wrapping_mul(19_349_663);
            x = (x ^ (x >> 13)).wrapping_mul(0x5bd1_e995);
            (x ^ (x >> 15)) as i64
        }
        _ => return Null,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FloatSyntax {
    Darwin,
    Linux,
    Windows,
}
fn nan_bits(unsigned: &str, sign: u64, syntax: FloatSyntax) -> Option<f64> {
    let (name, payload) = unsigned
        .split_once('(')
        .map_or((unsigned, None), |(name, body)| (name, Some(body)));
    let signaling = name.eq_ignore_ascii_case("snan");
    if !signaling && !name.eq_ignore_ascii_case("nan") {
        return None;
    }
    if syntax == FloatSyntax::Windows {
        if signaling && payload.is_some() {
            return None;
        }
        let tag = match payload {
            Some(body) => body.strip_suffix(')')?,
            None => "",
        };
        if !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        let bits = if signaling || tag.eq_ignore_ascii_case("snan") {
            0x7ff0_0000_0000_0001
        } else if tag.eq_ignore_ascii_case("ind") {
            0xfff8_0000_0000_0000
        } else {
            0x7fff_ffff_ffff_ffff
        };
        return Some(f64::from_bits(sign | bits));
    }
    let marker = if signaling {
        0x7ff4_0000_0000_0000
    } else {
        0x7ff8_0000_0000_0000
    };
    let Some(payload) = payload else {
        return Some(f64::from_bits(sign | marker));
    };
    let payload = payload.strip_suffix(')')?;
    let portable = syntax == FloatSyntax::Linux;
    if portable
        && (signaling
            || !payload
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    {
        return None;
    }
    let (digits, base) = if let Some(hex) = payload
        .strip_prefix("0x")
        .or_else(|| payload.strip_prefix("0X").filter(|_| portable))
    {
        (hex, 16)
    } else if payload.starts_with('0') {
        (payload, 8)
    } else {
        (payload, 10)
    };
    let mut bits = 0u64;
    for ch in digits.chars() {
        let Some(digit) = ch.to_digit(base) else {
            if portable {
                bits = 0;
                break;
            }
            return None;
        };
        bits = if portable {
            bits.saturating_mul(base as u64)
                .saturating_add(digit as u64)
        } else {
            bits.wrapping_mul(base as u64).wrapping_add(digit as u64)
        };
    }
    let mask = if portable {
        (1 << 51) - 1
    } else {
        (1 << 50) - 1
    };
    Some(f64::from_bits(sign | marker | (bits & mask)))
}

pub(crate) fn parse_double(text: &str) -> Option<f64> {
    let syntax = if cfg!(target_os = "windows") {
        FloatSyntax::Windows
    } else if cfg!(target_os = "linux") {
        FloatSyntax::Linux
    } else {
        FloatSyntax::Darwin
    };
    parse_with_syntax(text, syntax)
}

pub(super) fn parse_with_syntax(text: &str, syntax: FloatSyntax) -> Option<f64> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let sign = u64::from(text.starts_with('-')) << 63;
    if unsigned.starts_with(['n', 'N', 's', 'S']) {
        return nan_bits(unsigned, sign, syntax);
    }
    let Some(hex) = unsigned.strip_prefix("0x").or_else(|| {
        unsigned
            .strip_prefix("0X")
            .filter(|_| syntax != FloatSyntax::Darwin)
    }) else {
        return text.parse().ok();
    };
    let (digits, power) = hex.split_once(['p', 'P']).unwrap_or((hex, "0"));
    let exponent_digits = power.strip_prefix(['+', '-']).unwrap_or(power);
    if exponent_digits.is_empty() || !exponent_digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let magnitude = exponent_digits
        .bytes()
        .fold(0i32, |n, c| (10 * n + i32::from(c - b'0')).min(8_388_608));
    let power = if power.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let mut significant = 0i32;
    let mut top = 0u64;
    let mut sticky = false;
    for digit in whole.chars().chain(fraction.chars()) {
        let nibble = digit.to_digit(16)?;
        for bit in (0..4).rev() {
            let one = (nibble >> bit) & 1;
            if significant == 0 && one == 0 {
                continue;
            }
            significant += 1;
            if significant <= 54 {
                top = top << 1 | u64::from(one);
            } else {
                sticky |= one != 0;
            }
        }
    }
    if significant == 0 {
        return Some(f64::from_bits(sign));
    }
    if syntax == FloatSyntax::Windows && magnitude > 5200 {
        return Some(f64::from_bits(
            sign | if power > 0 { 0x7ff0_0000_0000_0000 } else { 0 },
        ));
    }
    let high = power - 4 * i32::try_from(fraction.len()).ok()? + significant - 1;
    if high < -1075 {
        return Some(f64::from_bits(sign));
    }
    if high > 1023 {
        return Some(f64::from_bits(sign | (0x7ff << 52)));
    }
    let places = 53.min(high + 1075);
    let available = significant.min(54);
    let mantissa = if places >= available {
        top << (places - available)
    } else {
        let discard = available - places;
        let retained = top >> discard;
        let round = 1u64 << (discard - 1);
        retained
            + u64::from(top & round != 0 && (top & (round - 1) != 0 || sticky || retained & 1 != 0))
    };
    if syntax == FloatSyntax::Windows && high == -1023 && mantissa == 1 << 52 {
        let extra = if significant <= 53 {
            0
        } else {
            1 + (significant - 54) % 4
        };
        return Some(f64::from_bits(sign | ((extra as u64) << 52)));
    }
    let biased = (high + 1022).max(0) as u64;
    Some(f64::from_bits(sign | ((biased << 52) + mantissa)))
}

const FIXED_BYTES: usize = 336;

fn decimal(out: &mut std::string::String, negative: bool, mut value: u64, digits: usize) {
    let mut bytes = [0u8; 32];
    let mut start = bytes.len();
    let point = start - digits;
    loop {
        if digits != 0 && start == point {
            start -= 1;
            bytes[start] = b'.';
        }
        start -= 1;
        bytes[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 && start < point {
            break;
        }
    }
    if negative {
        start -= 1;
        bytes[start] = b'-';
    }
    out.push_str(std::str::from_utf8(&bytes[start..]).unwrap());
}

fn nan(number: f64) -> &'static str {
    let bits = number.to_bits();
    if cfg!(target_os = "windows") {
        if bits == 0xfff8_0000_0000_0000 {
            return "-nan(ind)";
        }
        if bits & (1 << 51) == 0 {
            return if number.is_sign_negative() {
                "-nan(snan)"
            } else {
                "nan(snan)"
            };
        }
    }
    if !cfg!(target_vendor = "apple") && number.is_sign_negative() {
        "-nan"
    } else {
        "nan"
    }
}

fn fixed(out: &mut std::string::String, number: f64, digits: usize) {
    if number.is_nan() {
        return out.push_str(nan(number));
    }
    let bits = number.to_bits();
    let shift = 1075 - ((bits >> 52) & 2047) as i32;
    if digits <= 3 && shift > 0 {
        let mut rounded = 0;
        if shift < 64 {
            let product = ((bits & ((1 << 52) - 1)) | (1 << 52)) * [1, 10, 100, 1000][digits];
            let half = 1u64 << (shift - 1);
            let remainder = product & ((half << 1) - 1);
            rounded = product >> shift;
            rounded += u64::from(remainder > half || remainder == half && rounded & 1 != 0);
        }
        decimal(out, number.is_sign_negative(), rounded, digits);
    } else {
        let _ = write!(out, "{number:.digits$}");
    }
}

pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = args.first().copied().unwrap_or(Null);
    let b = args.get(1).copied().unwrap_or(Null);
    Ok(match op {
        10 => {
            let digits = v.integer(b).unwrap_or(0).clamp(0, 10) as usize;
            let number = v.double(a).unwrap_or(0.0);
            arena.written(|arena| {
                let out = arena.tail(FIXED_BYTES);
                if let Int(whole) = a {
                    push_int(out, whole);
                    if digits != 0 {
                        out.push('.');
                        out.extend(std::iter::repeat_n('0', digits));
                    }
                } else {
                    fixed(out, number, digits);
                }
                Ok(())
            })?
        }
        27 => {
            let value = v.double(a).unwrap_or(0.0);
            let (unit, suffix) = if value.abs() >= 999_950_000.0 {
                (1e9, 'B')
            } else if value.abs() >= 999_950.0 {
                (1e6, 'M')
            } else if value.abs() >= 10_000.0 {
                (1e3, 'K')
            } else {
                return arena.string(double_text(value));
            };
            arena.written(|arena| {
                let out = arena.tail(FIXED_BYTES);
                fixed(out, value / unit, 1);
                out.push(suffix);
                Ok(())
            })?
        }
        71 | 72 => match a {
            Int(i) if op == 72 => Double(i as f64),
            Int(_) => a,
            Double(d) if op == 71 => exact_int(Double(d.trunc())).map_or(Null, Int),
            Double(d) if d.is_finite() => a,
            String(id) => {
                let text = v
                    .string(id)?
                    .trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}');
                if op == 71 && text.len() <= 32 {
                    parse_int(text).map_or(Null, Int)
                } else if op == 72 && text.len() <= 64 {
                    parse_double(text)
                        .filter(|d| d.is_finite())
                        .map_or(Null, Double)
                } else {
                    Null
                }
            }
            _ => Null,
        },
        77 => {
            let Some(n) = v.double(a).filter(|n| *n > 0.0) else {
                return Ok(Null);
            };
            if args.len() == 1 {
                Double(n.ln())
            } else {
                let Some(base) = v.double(b).filter(|n| *n > 0.0 && *n != 1.0) else {
                    return Ok(Null);
                };
                let value = if base == 2.0 {
                    n.log2()
                } else if base == 10.0 {
                    n.log10()
                } else {
                    n.ln() / base.ln()
                };
                if value.is_finite() {
                    Double(value)
                } else {
                    Null
                }
            }
        }
        _ => bits(op, args),
    })
}

pub(super) fn random(seed: i64) -> f64 {
    let mut z = (seed as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins;

    #[test]
    fn numbers_are_written_as_the_standard_library_writes_them() {
        let constants = Constants::default();
        let mut wholes = vec![0, 1, 9, 10, 11, 99, 100, 101, i64::MAX, i64::MIN, i64::MIN + 1];
        wholes.extend((0..19).flat_map(|power| [10i64.pow(power) - 1, 10i64.pow(power)]));
        wholes.extend(wholes.clone().into_iter().map(i64::wrapping_neg));
        let mut numbers = vec![
            0.0, -0.0, 0.5, 1.5, 2.5, -0.5, 0.05, 0.15, 0.25, 0.0005, 0.9995, 9.995, 999.9995, 1e15, 9.2e18, 9.3e18,
            1e300, f64::MAX, f64::MIN_POSITIVE, 5e-324, f64::INFINITY, f64::NEG_INFINITY, 9_999.95, 10_000.0,
            999_949.9, 999_950.0, 999_949_999.0, 999_950_000.0, -1e9, -12_345.678, 4_503_599_627_370_495.5,
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..4000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            wholes.push(seed as i64 >> (seed % 64));
            numbers.push(f64::from_bits(seed));
            numbers.push((seed >> 40) as f64 / 1000.0 - 8000.0);
        }
        numbers.retain(|number| !number.is_nan());
        let check = |op: u8, args: &[Value], expected: std::string::String| {
            let (mut arena, mut plain) = (Arena::default(), Arena::default());
            for _ in 0..2 {
                let made = builtins::call(&constants, &mut arena, op, args).unwrap();
                assert_eq!(made, plain.push_text(&expected).unwrap(), "{op} {args:?}");
                assert_eq!(arena.used_bytes(), plain.used_bytes());
                assert_eq!(Values { constants: &constants, arena: &arena }.text(made).unwrap(), expected, "{op} {args:?}");
            }
        };
        for &whole in &wholes {
            check(1, &[Int(whole)], whole.to_string());
            check(10, &[Int(whole)], whole.to_string());
            check(10, &[Int(whole), Int(3)], format!("{whole}.000"));
        }
        for &number in &numbers {
            for digits in [0, 1, 2, 3, 4, 10] {
                check(10, &[Double(number), Int(digits as i64)], format!("{number:.digits$}"));
            }
            let short = match number.abs() {
                size if size >= 999_950_000.0 => format!("{:.1}B", number / 1e9),
                size if size >= 999_950.0 => format!("{:.1}M", number / 1e6),
                size if size >= 10_000.0 => format!("{:.1}K", number / 1e3),
                _ => double_text(number),
            };
            check(27, &[Double(number)], short);
            let whole = number.trunc() == number && number.abs() < 9.2e18;
            check(1, &[Double(number)], if whole { (number as i64).to_string() } else { double_text(number) });
        }
        for nothing in [f64::NAN, -f64::NAN] {
            check(10, &[Double(nothing), Int(2)], nan(nothing).to_owned());
        }
        check(1, &[Null], "".into());
        check(1, &[Bool(true)], "true".into());
    }

    #[test]
    fn every_value_costs_by_its_size() {
        let long = "x".repeat(999);
        let constants = Constants::of_texts(&["", "short", &long]);
        let mut arena = Arena::default();
        let mut sized = vec![(Null, 0), (Bool(true), 0), (Int(1 << 40), 0), (Double(f64::NAN), 0)];
        sized.extend((0..3).map(|at| (String(crate::model::StringId(at)), [0, 0, 31][at as usize])));
        for size in [0, 15, 16, 31, 32, 63, 64, 1000] {
            sized.push((arena.push_text(&"y".repeat(size)).unwrap(), size >> 5));
            sized.push((arena.list(&vec![Null; size]).unwrap(), size >> 4));
        }
        let keys: Vec<_> = (0..40).map(|_| crate::model::StringId(1)).collect();
        sized.push((arena.record_ordered(&constants, &keys, &[Null; 40]).unwrap(), 2));
        let v = Values { constants: &constants, arena: &arena };
        let missing = String(crate::model::StringId(77));
        for op in [1, 2, 3, 11, 12, 13, 24, 31, 32, 33, 48, 68] {
            for &(a, first) in &sized {
                assert_eq!(builtins::cost(v, op, &[a]), Ok(first), "{op} {a:?}");
                for &(b, second) in &sized {
                    assert_eq!(builtins::cost(v, op, &[a, b, a]), Ok(2 * first + second), "{op} {a:?} {b:?}");
                }
                assert_eq!(builtins::cost(v, op, &[a, missing]), Err(crate::values::Error::InvalidReference));
            }
        }
        for &(a, size) in &sized {
            let expected = if let String(_) = a { size } else { 0 };
            assert_eq!(builtins::cost(v, 0, &[a]), Ok(expected), "{a:?}");
        }
    }

    #[test]
    fn plain_numbers_answer_and_cost_like_any_other_values() {
        let numbers = [
            Null, Bool(true), Bool(false), Int(0), Int(1), Int(-7), Int(64), Int(i64::MIN), Int(i64::MAX),
            Double(0.0), Double(-0.0), Double(0.5), Double(-2.5), Double(1e15), Double(9.3e18),
            Double(f64::NAN), Double(-f64::NAN), Double(f64::INFINITY), Double(f64::NEG_INFINITY),
        ];
        let bits = |value| match value {
            Double(d) => (true, d.to_bits(), Null),
            other => (false, 0, other),
        };
        let (constants, mut arena) = (Constants::default(), Arena::default());
        let text = arena.string("4".into()).unwrap();
        let mut answered = [false; 256];
        let mut check = |args: &[Value]| {
            for op in 0..=255 {
                let v = Values { constants: &constants, arena: &arena };
                assert_eq!(builtins::cost(v, op, args), builtins::weigh(v, op, args), "{op} {args:?}");
                if let Some(value) = plain(op, args) {
                    let expected = builtins::call(&constants, &mut arena, op, args).unwrap();
                    assert_eq!(bits(value), bits(expected), "{op} {args:?}");
                    answered[op as usize] = true;
                }
            }
        };
        check(&[]);
        for a in numbers {
            check(&[a]);
            check(&[text, a]);
            check(&[a, text]);
            for b in numbers {
                check(&[a, b]);
                for c in numbers {
                    check(&[a, b, c]);
                }
            }
        }
        let expected = [4, 5, 6, 7, 8, 9, 34, 35, 36, 37, 38, 39, 40, 49];
        assert!((0..=255).all(|op| answered[op] == expected.contains(&op)));
    }
}
