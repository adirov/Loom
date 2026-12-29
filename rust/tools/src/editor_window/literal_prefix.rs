use super::double_description;
use loom_compiler::Value;
use loom_runtime::session::{Input, packet};

pub fn literal(value: &Value) -> String {
    literal_prefix(value, i64::MAX)
}

pub fn literal_prefix(value: &Value, limit: i64) -> String {
    let mut cut = Cut::new(limit);
    cut.visit(value);
    cut.text
}

pub fn packet_literal(input: &[u8], limit: i64) -> Option<Vec<u8>> {
    packet::unpacked(input, 2_000_000, |value| {
        let mut cut = Cut::new(limit);
        cut.visit_input(value);
        cut.text.into_bytes()
    })
}

struct Cut {
    text: String,
    remaining: usize,
}

impl Cut {
    fn new(limit: i64) -> Self {
        Self {
            text: String::new(),
            remaining: if limit == i64::MAX { usize::MAX } else { limit.max(0) as usize },
        }
    }

    fn append(&mut self, fragment: &str) {
        if self.remaining == usize::MAX {
            self.text.push_str(fragment);
        } else {
            for character in loom_strings::characters(fragment).take(self.remaining) {
                self.text.push_str(character);
                self.remaining -= 1;
            }
        }
    }

    fn list<T>(&mut self, items: &[T], visit: impl Fn(&mut Self, &T)) {
        self.append("[");
        for (index, item) in items.iter().enumerate() {
            if index != 0 { self.append(", "); }
            if self.remaining == 0 { return; }
            visit(self, item);
        }
        self.append("]");
    }

    fn record<'a, T>(&mut self, mut fields: Vec<(&'a str, T)>, visit: impl Fn(&mut Self, &T)) {
        if fields.is_empty() {
            self.append("[:]");
            return;
        }
        fields.sort_by(|a, b| loom_strings::precedence(a.0, b.0));
        self.list(&fields, |out, (key, item)| {
            out.append(&quoted(key));
            out.append(": ");
            if out.remaining != 0 { visit(out, item); }
        });
    }

    fn visit(&mut self, value: &Value) {
        match value {
            Value::Null => self.visit_input(Input::Null),
            Value::Bool(b) => self.visit_input(Input::Bool(*b)),
            Value::Int(i) => self.visit_input(Input::Int(*i)),
            Value::Double(d) => self.visit_input(Input::Double(*d)),
            Value::String(s) => self.visit_input(Input::Text(s)),
            Value::List(items) => self.list(items, Self::visit),
            Value::Record(fields) => self.record(fields.iter().map(|(key, value)| (key.as_ref(), value)).collect(), |out, item| out.visit(item)),
            Value::LongList(_) => self.append("[]"),
        }
    }

    fn visit_input(&mut self, value: Input<'_>) {
        if self.remaining == 0 { return; }
        match value {
            Input::Null => self.append("nil"),
            Input::Bool(b) => self.append(if b { "true" } else { "false" }),
            Input::Int(i) => self.append(&i.to_string()),
            Input::Double(d) => self.append(&plain_decimal(d)),
            Input::Text(s) => self.append(&quoted(s)),
            Input::List(items) => self.list(items, |out, item| out.visit_input(*item)),
            Input::Record(fields) => self.record(fields.to_vec(), |out, item| out.visit_input(*item)),
            Input::Rows(_) => self.append("[]"),
        }
    }
}

fn plain_decimal(number: f64) -> String {
    let text = double_description(number);
    let Some((mantissa, exponent)) = text.split_once('e') else { return text };
    let Ok(exponent) = exponent.parse::<i64>() else { return text };
    let sign = if number < 0.0 { "-" } else { "" };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if exponent <= 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1).max(0) as usize));
    }
    format!("{sign}{digits}{}.0", "0".repeat((exponent + 1 - digits.chars().count() as i64).max(0) as usize))
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c)
            }
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
