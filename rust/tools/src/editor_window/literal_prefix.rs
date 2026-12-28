use crate::{Value, preview::literal};

/// `Value.literalPrefix` of `EditorWindowPortable.swift`: the first `limit` characters of the literal of a value.
/// Lists and records are cut as they are written, without building the whole text.
pub fn literal_prefix(value: &Value, limit: i64) -> String {
    if limit <= 0 {
        return String::new();
    }
    let limit = limit as usize;
    match value {
        Value::List(_) | Value::Record(_) => {}
        _ => {
            return loom_strings::characters(&literal(value))
                .take(limit)
                .collect();
        }
    }
    let mut cut = Cut {
        text: String::new(),
        remaining: limit,
    };
    cut.visit(value);
    cut.text
}

struct Cut {
    text: String,
    remaining: usize,
}

impl Cut {
    fn append(&mut self, fragment: &str) {
        for character in loom_strings::characters(fragment).take(self.remaining) {
            self.text.push_str(character);
            self.remaining -= 1;
        }
    }

    fn visit(&mut self, value: &Value) {
        match value {
            Value::List(items) => {
                self.append("[");
                for (index, item) in items.iter().enumerate() {
                    if index != 0 {
                        self.append(", ");
                    }
                    if self.remaining == 0 {
                        return;
                    }
                    self.visit(item);
                }
                self.append("]");
            }
            Value::Record(record) if !record.is_empty() => {
                self.append("[");
                if self.remaining == 0 {
                    return;
                }
                let mut fields: Vec<_> = record.iter().collect();
                fields.sort_by(|a, b| loom_strings::precedence(a.0, b.0));
                for (index, (key, field)) in fields.into_iter().enumerate() {
                    if index != 0 {
                        self.append(", ");
                    }
                    if self.remaining == 0 {
                        return;
                    }
                    self.append(&format!("{}: ", literal(&Value::string(key))));
                    if self.remaining == 0 {
                        return;
                    }
                    self.visit(field);
                }
                self.append("]");
            }
            other => self.append(&literal(other)),
        }
    }
}
