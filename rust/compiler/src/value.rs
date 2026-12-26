use std::borrow::Cow;
use std::fmt::Write;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::number::{double_text, parse_double, parse_int};
use crate::{Record, limits};

#[derive(Clone, Debug, Default)]
#[repr(u64)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(Rc<str>),
    List(Rc<Vec<Value>>),
    Record(Record),
    LongList(Rc<LongList>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LongList {
    pub id: u64,
    pub len: u64,
    pub version: u64,
}

impl Value {
    pub fn string(text: &str) -> Value {
        Value::String(text.into())
    }

    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Rc::new(items))
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Double(d) => *d != 0.0,
            Value::String(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Record(r) => !r.is_empty(),
            Value::LongList(l) => l.len > 0,
        }
    }

    pub fn as_double(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Double(d) => Some(*d),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::String(s) => parse_double(s),
            _ => None,
        }
    }

    pub fn as_finite_double(&self) -> Option<f64> {
        self.as_double().filter(|d| d.is_finite())
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Double(d) => (d.is_finite() && d.abs() < 9.2e18).then_some(*d as i64),
            Value::Bool(b) => Some(*b as i64),
            Value::String(s) => parse_int(s),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_record(&self) -> Option<&Record> {
        match self {
            Value::Record(r) => Some(r),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Cow<'_, str> {
        match self {
            Value::String(s) => Cow::Borrowed(s),
            other => Cow::Owned(other.text()),
        }
    }

    pub fn write_text(&self, out: &mut String) {
        match self {
            Value::Null => {}
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(i) => {
                let _ = write!(out, "{i}");
            }
            Value::String(s) => out.push_str(s),
            other => out.push_str(&other.text()),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => if *b { "true" } else { "false" }.into(),
            Value::Int(i) => i.to_string(),
            Value::Double(d) => double_text(*d),
            Value::String(s) => s.to_string(),
            Value::List(_) | Value::Record(_) | Value::LongList(_) => {
                let mut out = String::new();
                let mut budget = limits::STRING_BYTES;
                append(self, &mut out, &mut budget);
                out
            }
        }
    }
}

fn emit(text: &str, out: &mut String, budget: &mut usize) {
    if *budget == 0 {
        return;
    }
    if text.len() <= *budget {
        out.push_str(text);
        *budget -= text.len();
        return;
    }
    let mut end = *budget;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    out.push_str(&text[..end]);
    if end < *budget {
        out.push(char::REPLACEMENT_CHARACTER);
    }
    *budget = 0;
}

fn append(value: &Value, out: &mut String, budget: &mut usize) {
    match value {
        Value::List(items) => {
            emit("[", out, budget);
            for (i, item) in items.iter().enumerate() {
                if *budget == 0 {
                    return;
                }
                if i > 0 {
                    emit(", ", out, budget);
                }
                append(item, out, budget);
            }
            emit("]", out, budget);
        }
        Value::Record(record) => {
            emit("{", out, budget);
            for (i, (key, item)) in record.iter().enumerate() {
                if *budget == 0 {
                    return;
                }
                if i > 0 {
                    emit(", ", out, budget);
                }
                emit(&format!("{key}: "), out, budget);
                append(item, out, budget);
            }
            emit("}", out, budget);
        }
        Value::LongList(l) => emit(&format!("[{} rows]", l.len), out, budget),
        _ => emit(&value.text(), out, budget),
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Double(a), Value::Double(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::List(a), Value::List(b)) => Rc::ptr_eq(a, b) || a == b,
            (Value::Record(a), Value::Record(b)) => a == b,
            (Value::LongList(a), Value::LongList(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Value {}

impl Hash for Value {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Value::Null => {}
            Value::Bool(b) => b.hash(state),
            Value::Int(i) => i.hash(state),
            Value::Double(d) => (if *d == 0.0 { 0.0f64 } else { *d }).to_bits().hash(state),
            Value::String(s) => s.hash(state),
            Value::List(l) => l.hash(state),
            Value::Record(r) => r.hash(state),
            Value::LongList(l) => l.hash(state),
        }
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(i: i64) -> Self {
        Value::Int(i)
    }
}

impl From<f64> for Value {
    fn from(d: f64) -> Self {
        Value::Double(d)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::string(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_take_at_most_24_bytes() {
        assert!(std::mem::size_of::<Value>() <= 24);
    }

    fn record(pairs: Vec<(&str, Value)>) -> Value {
        Value::Record(Record::from_pairs(pairs.into_iter().map(|(k, v)| (Rc::from(k), v))))
    }

    #[test]
    fn text_forms() {
        assert_eq!(Value::Null.text(), "");
        assert_eq!(Value::Double(40.0).text(), "40");
        assert_eq!(Value::Double(3.5).text(), "3.5");
        let nested = Value::list(vec![
            Value::Int(1),
            Value::string("a"),
            record(vec![("b", Value::Bool(true)), ("a", Value::Null)]),
        ]);
        assert_eq!(nested.text(), "[1, a, {a: , b: true}]");
    }

    #[test]
    fn long_text_stops_at_the_limit() {
        let item = Value::string(&"é".repeat(limits::STRING_BYTES));
        let text = Value::list(vec![item]).text();
        assert_eq!(text.len(), limits::STRING_BYTES + 2);
        assert!(text.ends_with(char::REPLACEMENT_CHARACTER));
    }

    #[test]
    fn truthiness_and_conversions() {
        assert!(!Value::Double(0.0).is_truthy());
        assert!(!Value::string("").is_truthy());
        assert!(Value::list(vec![Value::Null]).is_truthy());
        assert_eq!(Value::Double(-2.7).as_int(), Some(-2));
        assert_eq!(Value::Double(9.3e18).as_int(), None);
        assert_eq!(Value::string("12").as_int(), Some(12));
        assert_eq!(Value::string("1.5").as_double(), Some(1.5));
    }

    #[test]
    fn equality_keeps_kinds_apart() {
        assert_ne!(Value::Int(1), Value::Double(1.0));
        assert_eq!(Value::Double(0.0), Value::Double(-0.0));
        assert_ne!(Value::Double(f64::NAN), Value::Double(f64::NAN));
    }
}
