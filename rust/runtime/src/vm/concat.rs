use crate::builtins;
use crate::model::Value;
use crate::values::{Result, Values};
use std::borrow::Cow;
use std::fmt::{self, Write};

struct Buffer<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl Write for Buffer<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let dest = self.bytes[self.len..]
            .get_mut(..s.len())
            .ok_or(fmt::Error)?;
        dest.copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}

impl super::Machine<'_, '_> {
    #[inline(never)]
    pub(super) fn concat(
        &mut self,
        start: usize,
        slice: &mut usize,
        left: &mut usize,
    ) -> Result<Value> {
        let mut buffer = [0; 96];
        let Some(text) = text(self.values(), &self.stack[start..], &mut buffer)? else {
            return Ok(Value::Null);
        };
        let extra = text.len() >> 5;
        if extra <= *left {
            *left -= extra;
        } else {
            *slice = self.budget.step_slow(*slice - *left, extra)?;
            *left = *slice;
        }
        self.arena.push_text(&text)
    }
}

fn text<'a>(
    values: Values<'_>,
    args: &[Value],
    buffer: &'a mut [u8],
) -> Result<Option<Cow<'a, str>>> {
    let fallback = || builtins::join(values, args, "").map(|s| s.map(Cow::Owned));
    let mut out = Buffer {
        bytes: buffer,
        len: 0,
    };
    for &value in args {
        let written = match value {
            Value::String(id) => out.write_str(values.string(id)?),
            Value::Int(i) => write!(out, "{i}"),
            Value::Double(d) if d.trunc() == d && d.abs() < 9.2e18 => write!(out, "{}", d as i64),
            Value::Double(d) if (0.0001..1e15).contains(&d.abs()) => write!(out, "{d}"),
            Value::Bool(b) => out.write_str(if b { "true" } else { "false" }),
            Value::Null => continue,
            _ => return fallback(),
        };
        if written.is_err() {
            return fallback();
        }
    }
    let len = out.len;
    Ok(Some(Cow::Borrowed(
        std::str::from_utf8(&buffer[..len]).unwrap(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::model::StringId;
    use crate::values::{Arena, STRING_BYTES};

    #[test]
    fn interpolation_uses_the_same_text_for_inline_and_long_values() {
        let limit = "x".repeat(STRING_BYTES);
        let constants = Constants::from_strings(vec!["", "M", " é🌙 ", &limit]);
        let mut arena = Arena::default();
        let dynamic = arena.push_text("yес").unwrap();
        let data = arena.list(&[Value::Int(7), Value::Bool(true)]).unwrap();
        let spans = arena
            .store_spans(&constants, StringId(2), &[], true)
            .unwrap();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        assert!(matches!(
            text(
                values,
                &[Value::String(StringId(1)), Value::Int(42)],
                &mut [0; 96]
            ),
            Ok(Some(Cow::Borrowed("M42")))
        ));
        let numbers = [
            0.0,
            -0.0,
            1.0,
            -3.5,
            0.0001,
            0.00009999,
            1e15,
            9.2e18,
            f64::from_bits(4819237048693819860),
            f64::from_bits(4833863600044332373),
            f64::from_bits(4833863600044332375),
            f64::from_bits(1),
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        for value in numbers.into_iter().map(Value::Double).chain([
            Value::Int(i64::MIN),
            Value::Int(i64::MAX),
            Value::Null,
            Value::Bool(false),
            Value::Bool(true),
            Value::String(StringId(2)),
            dynamic,
            data,
            spans,
        ]) {
            let args = [
                Value::String(StringId(1)),
                value,
                Value::String(StringId(2)),
            ];
            let expected = builtins::join(values, &args, "").unwrap();
            for size in [0, 1, 7, 16, 32, 95, 96] {
                let mut buffer = [0; 96];
                let actual = text(values, &args, &mut buffer[..size]).unwrap();
                assert_eq!(actual.as_deref(), expected.as_deref());
            }
        }
        for n in [95, 96, 97] {
            let input = "x".repeat(n - 4) + "🌙";
            let constants = Constants::from_strings(vec![&input]);
            let v = Values {
                constants: &constants,
                arena: &arena,
            };
            let mut buf = [0; 96];
            let result = text(v, &[Value::String(StringId(0))], &mut buf)
                .unwrap()
                .unwrap();
            assert_eq!(result, input);
            assert_eq!(matches!(result, Cow::Borrowed(_)), n <= 96);
        }
        let large = Value::String(StringId(3));
        let invalid = Value::String(StringId(42));
        for args in [
            vec![],
            vec![large],
            vec![large, large, invalid],
            vec![invalid, large],
            vec![Value::Spans(7)],
        ] {
            let expected = builtins::join(values, &args, "");
            let mut buf = [0; 96];
            assert_eq!(
                text(values, &args, &mut buf).map(|value| value.map(Cow::into_owned)),
                expected
            );
        }
    }
}
