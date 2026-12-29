use crate::{Record, Value, docs::quote};

pub fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(Record::from_pairs(
        fields.into_iter().map(|(k, v)| (k.into(), v)),
    ))
}

pub use loom_compiler::language::Fields;

pub fn encode(value: &Value) -> String {
    serialize(value, &[])
}
pub fn printed(value: &Value) -> String {
    let mut out = String::new();
    if cfg!(target_os = "macos") {
        crate::json::write_with(value, &mut out, write_long)
    } else {
        crate::json::write_value(value, &mut out)
    }
    out
}
fn write_long(number: f64, out: &mut String) {
    let scientific = format!("{number:.16e}");
    let (digits, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent = exponent.parse::<i32>().unwrap_or(0);
    let short = |text: &str| text.trim_end_matches('0').trim_end_matches('.').to_owned();
    if (-4..17).contains(&exponent) {
        let places = (16 - exponent) as usize;
        let text = format!("{number:.places$}");
        out.push_str(&if places > 0 { short(&text) } else { text })
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        out.push_str(&format!("{}e{sign}{:02}", short(digits), exponent.abs()))
    }
}
pub(crate) fn rpc(value: &Value, orders: &[&[&str]]) -> String {
    serialize(value, orders)
}
fn serialize(value: &Value, orders: &[&[&str]]) -> String {
    fn write(v: &Value, out: &mut String, orders: &[&[&str]]) {
        match v {
            Value::Null => out.push_str("null"),
            Value::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
            Value::Int(i) => out.push_str(&i.to_string()),
            Value::Double(d) => out.push_str(&d.to_string()),
            Value::String(s) => out.push_str(&quote(s)),
            Value::List(items) => {
                out.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',')
                    }
                    write(v, out, orders)
                }
                out.push(']')
            }
            Value::Record(fields) => {
                out.push('{');
                let ordered = orders.iter().find(|keys| {
                    keys.len() == fields.len() && keys.iter().all(|k| fields.get(k).is_some())
                });
                let mut pair = |i: usize, k: &str, v: &Value| {
                    if i > 0 {
                        out.push(',')
                    }
                    out.push_str(&quote(k));
                    out.push(':');
                    write(v, out, orders)
                };
                if let Some(keys) = ordered {
                    for (i, key) in keys.iter().enumerate() {
                        pair(i, key, fields.get(key).unwrap())
                    }
                } else {
                    for (i, (k, v)) in fields.iter().enumerate() {
                        pair(i, k, v)
                    }
                }
                out.push('}')
            }
            Value::LongList(_) => out.push_str("null"),
        }
    }
    let mut out = String::new();
    write(value, &mut out, orders);
    out
}

#[cfg(test)]
mod tests {
    use super::write_long;

    #[test]
    fn long_doubles_are_written_as_the_mac_does() {
        for (number, text) in [
            (33.34, "33.340000000000003"),
            (0.1, "0.10000000000000001"),
            (12345678.9, "12345678.9"),
            (0.5, "0.5"),
            (200., "200"),
            (-0., "-0"),
            (0.0001, "0.0001"),
            (1e-5, "1.0000000000000001e-05"),
            (1e16, "10000000000000000"),
            (1e17, "1e+17"),
            (1e300, "1.0000000000000001e+300"),
            (5e-324, "4.9406564584124654e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
        ] {
            let mut out = String::new();
            write_long(number, &mut out);
            assert_eq!(out, text);
        }
    }
}
