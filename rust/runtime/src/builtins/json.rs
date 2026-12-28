use crate::binary::Constants;
use crate::model::Value;
use crate::values::{Arena, Error, Result, Values};
use loom_strings::key_order;
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

const LIMIT: usize = 65_536;
type Orders<'a> = HashMap<Vec<&'a str>, Vec<usize>>;

fn orders<'a>(v: Values<'a>, facts: &[Value]) -> Result<Orders<'a>> {
    use Value::*;
    if facts.len() > 1000 {
        return Err(Error::Limit("JSON key orders"));
    }
    let mut orders = HashMap::new();
    let mut keys_left = 8192usize;
    let mut bytes_left = LIMIT;
    for &value in facts {
        let List(pair) = value else {
            return Err(Error::InvalidReference);
        };
        let &[List(names), List(indices)] = v.list(pair)? else {
            return Err(Error::InvalidReference);
        };
        let (names, indices) = (v.list(names)?, v.list(indices)?);
        if names.len() < 2 || names.len() != indices.len() {
            return Err(Error::InvalidReference);
        }
        keys_left = keys_left
            .checked_sub(names.len())
            .ok_or(Error::Limit("JSON keys"))?;
        let mut used = vec![false; names.len()];
        let mut keys = Vec::with_capacity(names.len());
        let mut order = Vec::with_capacity(names.len());
        for (&key, &position) in names.iter().zip(indices) {
            let (String(id), Int(index)) = (key, position) else {
                return Err(Error::InvalidReference);
            };
            let key = v.string(id)?;
            bytes_left = bytes_left
                .checked_sub(key.len())
                .ok_or(Error::Limit("JSON keys"))?;
            let i = usize::try_from(index).map_err(|_| Error::InvalidReference)?;
            if i >= used.len() || used[i] {
                return Err(Error::InvalidReference);
            }
            used[i] = true;
            keys.push(key);
            order.push(i);
        }
        if orders.insert(keys, order).is_some() {
            return Err(Error::InvalidReference);
        }
    }
    Ok(orders)
}

const RECENT_SCHEMAS: usize = 4;

struct Writer<'a> {
    names: Vec<&'a str>,
    recent: Vec<(Vec<&'a str>, Rc<[usize]>)>,
    next_recent: usize,
    output: String,
    remaining: usize,
    nodes: usize,
    slack: usize,
    system: bool,
}
impl<'a> Writer<'a> {
    fn push(&mut self, text: &str) -> bool {
        if self.output.len() + text.len() > LIMIT {
            return false;
        }
        self.output.push_str(text);
        true
    }
    fn quoted(&mut self, text: &str) -> bool {
        if !self.push("\"") {
            return false;
        }
        let mut from = 0;
        for (i, ch) in text.char_indices() {
            let escaped = match ch {
                '"' => "\\\"",
                '\\' => "\\\\",
                '/' => "\\/",
                '\u{8}' => "\\b",
                '\t' => "\\t",
                '\n' => "\\n",
                '\u{c}' => "\\f",
                '\r' => "\\r",
                '\0'..='\u{1f}' => "",
                _ => {
                    if cfg!(target_vendor = "apple")
                        && matches!(
                            ch,
                            '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{fffd}'
                        )
                    {
                        self.system = true
                    }
                    continue;
                }
            };
            if !self.push(&text[from..i]) {
                return false;
            }
            if escaped.is_empty() {
                if self.output.len() + 6 > LIMIT {
                    return false;
                }
                let _ = write!(self.output, "\\u{:04x}", ch as u32);
            } else {
                if !self.push(escaped) {
                    return false;
                }
            }
            from = i + ch.len_utf8();
        }
        self.push(&text[from..]) && self.push("\"")
    }
    fn places(&mut self) -> Option<Rc<[usize]>> {
        if let Some((_, places)) = self.recent.iter().find(|(names, _)| names == &self.names) {
            return Some(places.clone());
        }
        let is_printable = |key: &&str| key.bytes().all(|b| matches!(b, b' '..=b'~'));
        if !self.names.iter().all(is_printable) {
            return None;
        }
        let mut places: Vec<usize> = (0..self.names.len()).collect();
        places.sort_by(|&a, &b| key_order(self.names[a], self.names[b]));
        let places: Rc<[usize]> = places.into();
        if self.recent.len() < RECENT_SCHEMAS {
            self.recent.push((self.names.clone(), places.clone()));
        } else {
            self.recent[self.next_recent] = (self.names.clone(), places.clone());
            self.next_recent = (self.next_recent + 1) % RECENT_SCHEMAS;
        }
        Some(places)
    }
    fn value(
        &mut self,
        v: Values<'a>,
        value: Value,
        depth: usize,
        orders: &Orders<'_>,
    ) -> Result<bool> {
        use Value::*;
        if self.remaining == 0 || self.nodes == 0 {
            return Ok(false);
        }
        self.remaining -= 1;
        self.nodes -= 1;
        Ok(match value {
            Null => self.push("null"),
            Bool(b) => self.push(if b { "true" } else { "false" }),
            Int(i) => self.push(&i.to_string()),
            Double(d) => {
                if !d.is_finite() {
                    return Ok(false);
                }
                if cfg!(target_vendor = "apple") {
                    if d.trunc() != d || d.abs() >= 1e17 {
                        self.slack += 24
                    } else if d.abs() >= 9_007_199_254_740_992.0 {
                        return Ok(self.push(&(d as i64).to_string()));
                    }
                }
                let number = crate::number::description(d);
                self.push(number.strip_suffix(".0").unwrap_or(&number))
            }
            String(id) => {
                let s = v.string(id)?;
                let Some(n) = self.remaining.checked_sub(s.len()) else {
                    return Ok(false);
                };
                self.remaining = n;
                self.quoted(s)
            }
            List(range) => {
                let items = v.list(range)?;
                if depth == 0 || items.len() > self.nodes || !self.push("[") {
                    return Ok(false);
                }
                for (i, &item) in items.iter().enumerate() {
                    if (i != 0 && !self.push(",")) || !self.value(v, item, depth - 1, orders)? {
                        return Ok(false);
                    }
                }
                self.push("]")
            }
            Record(id) => {
                let (keys, items) = v.record(id)?;
                if depth == 0 || keys.len() > self.nodes || !self.push("{") {
                    return Ok(false);
                }
                let mut sorted = true;
                for &id in keys {
                    let key = v.string(id)?;
                    let Some(left) = self.remaining.checked_sub(key.len()) else {
                        return Ok(false);
                    };
                    self.remaining = left;
                    sorted &= key.bytes().all(|b| b.is_ascii_lowercase());
                }
                let is_ordered = keys.len() <= 1 || sorted;
                self.names.clear();
                if !is_ordered {
                    for &id in keys {
                        self.names.push(v.string(id)?);
                    }
                }
                let recent;
                let order = if is_ordered {
                    None
                } else if let Some(places) = self.places() {
                    recent = places;
                    Some(&*recent)
                } else if orders.is_empty() {
                    self.system = true;
                    None
                } else {
                    Some(&**orders.get(&self.names).ok_or(Error::InvalidReference)?)
                };
                for i in 0..keys.len() {
                    let index = order.map_or(i, |order| order[i]);
                    let (key, item) = (keys[index], items[index]);
                    let s = v.string(key)?;
                    if (i != 0 && !self.push(","))
                        || !self.quoted(s)
                        || !self.push(":")
                        || !self.value(v, item, depth - 1, orders)?
                    {
                        return Ok(false);
                    }
                }
                self.push("}")
            }
            Spans(_) => false,
        })
    }
}
pub(super) fn encode(c: &Constants<'_>, a: &mut Arena, value: Value) -> Result<Value> {
    with_orders(c, a, value, &[])
}
pub(super) fn with_orders(
    c: &Constants<'_>,
    a: &mut Arena,
    value: Value,
    facts: &[Value],
) -> Result<Value> {
    let orders = orders(
        Values {
            constants: c,
            arena: a,
        },
        facts,
    )?;
    let mut w = Writer {
        names: Vec::new(),
        recent: Vec::new(),
        next_recent: 0,
        output: String::new(),
        remaining: LIMIT,
        nodes: 8192,
        slack: 0,
        system: false,
    };
    if !w.value(
        Values {
            constants: c,
            arena: a,
        },
        value,
        24,
        &orders,
    )? {
        if w.slack > 0 && w.output.len() + 24 >= LIMIT {
            return Err(Error::Unsupported("Foundation JSON representation"));
        }
        return Ok(Value::Null);
    }
    if w.system || w.output.len() + w.slack > LIMIT {
        return Err(Error::Unsupported("Foundation JSON representation"));
    }
    a.string(w.output)
}

#[test]
fn records_are_written_in_the_order_of_swift_without_the_host() {
    let c = Constants::default();
    let mut a = Arena::default();
    let names = ["{0}", "A", "a", "chat_id", "chatId", "chat2", "chat10"];
    let mut sorted = names;
    sorted.sort_unstable();
    let keys = sorted.map(|name| match a.push_text(name).unwrap() {
        Value::String(id) => id,
        _ => panic!(),
    });
    let values: Vec<Value> = (0..keys.len() as i64).map(Value::Int).collect();
    let record = a.record(&c, &keys, &values).unwrap();
    let text = encode(&c, &mut a, record).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    assert_eq!(
        v.text(text).unwrap(),
        r#"{"{0}":6,"a":1,"A":0,"chat_id":5,"chat2":3,"chat10":2,"chatId":4}"#
    );
}

#[test]
fn records_of_different_keys_keep_their_own_order() {
    let c = Constants::default();
    let mut a = Arena::default();
    let mut key = |name| match a.push_text(name).unwrap() {
        Value::String(id) => id,
        _ => panic!(),
    };
    let (outer, inner) = (
        [key("item"), key("userId")],
        [key("chat_id"), key("x10"), key("x2")],
    );
    let item = a
        .record(&c, &inner, &[Value::Int(1), Value::Int(2), Value::Int(3)])
        .unwrap();
    let row = a.record(&c, &outer, &[item, Value::Int(4)]).unwrap();
    let rows = a.list(&[row, item, row]).unwrap();
    let text = encode(&c, &mut a, rows).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    let item = r#"{"chat_id":1,"x2":3,"x10":2}"#;
    let row = format!(r#"{{"item":{item},"userId":4}}"#);
    assert_eq!(v.text(text).unwrap(), format!("[{row},{item},{row}]"));
}

#[cfg(target_vendor = "apple")]
#[test]
fn whole_numbers_are_written_as_foundation_does() {
    let c = Constants::default();
    let mut a = Arena::default();
    let numbers = [
        9_007_199_254_740_992.0,
        -9_007_199_254_740_992.0,
        99_999_999_999_999_984.0,
        1e17,
        -0.0,
    ];
    let list = a.list(&numbers.map(Value::Double)).unwrap();
    let text = encode(&c, &mut a, list).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    assert_eq!(
        v.text(text).unwrap(),
        "[9007199254740992,-9007199254740992,99999999999999984,1e+17,-0]"
    );
    let long = a.list(&[Value::Double(1e23); 3000]).unwrap();
    assert!(matches!(
        encode(&c, &mut a, long),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn json_orders_require_a_bounded_permutation_of_the_requested_shape() {
    use Value::*;
    let c = Constants::default();
    let mut a = Arena::default();
    let x = a.string("é10".into()).unwrap();
    let y = a.string("é2".into()).unwrap();
    let (String(first), String(second)) = (x, y) else {
        panic!()
    };
    let record = a.record(&c, &[first, second], &[Int(7), Int(8)]).unwrap();
    let names = a.list(&[x, y]).unwrap();
    for indices in [
        vec![Int(0)],
        vec![Int(1), Int(1)],
        vec![Int(-1), Int(0)],
        vec![Int(2), Int(0)],
        vec![Int(0), Bool(true)],
    ] {
        let order = a.list(&indices).unwrap();
        let pair = a.list(&[names, order]).unwrap();
        let before = a.used_bytes();
        assert_eq!(
            with_orders(&c, &mut a, record, &[pair]),
            Err(Error::InvalidReference)
        );
        assert_eq!(before, a.used_bytes());
    }
    let order = a.list(&[Int(1), Int(0)]).unwrap();
    let pair = a.list(&[names, order]).unwrap();
    assert_eq!(
        with_orders(&c, &mut a, record, &[pair, pair]),
        Err(Error::InvalidReference)
    );
    assert_eq!(
        with_orders(&c, &mut a, record, &[pair; 1001]),
        Err(Error::Limit("JSON key orders"))
    );
    let wrong = a.list(&[y, x]).unwrap();
    let swapped = a.list(&[wrong, order]).unwrap();
    assert_eq!(
        with_orders(&c, &mut a, record, &[swapped]),
        Err(Error::InvalidReference)
    );
    let values = a.list(&[record; 3]).unwrap();
    let reply = with_orders(&c, &mut a, values, &[pair]).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    assert_eq!(
        v.text(reply).unwrap(),
        r#"[{"é2":8,"é10":7},{"é2":8,"é10":7},{"é2":8,"é10":7}]"#
    );
}
