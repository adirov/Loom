use crate::{
    Record, Value,
    arguments::Arguments,
    files, json,
    protocol::{Fields, encode, object},
};
use loom_runtime::number::parse_double;
use loom_strings::canonical;
use std::{borrow::Cow, collections::HashMap, path::Path};

pub mod query;

fn read(path: &Path) -> Result<Value, String> {
    const EXPECTED: &str = "Expected an element tree";
    let bytes = files::bytes(path, 4 << 20, true)
        .map_err(|e| if path.is_file() { EXPECTED.into() } else { e })?;
    let value = json::read(&bytes, 200000, 32, false).ok_or(EXPECTED)?;
    let rows = if value.as_record().is_some() {
        value.field("elements").clone()
    } else {
        value
    };
    if rows
        .as_list()
        .is_none_or(|list| list.iter().any(|row| row.as_record().is_none()))
    {
        return Err(EXPECTED.into());
    }
    Ok(rows)
}
fn keyed(rows: &[Value]) -> impl Iterator<Item = (Cow<'_, str>, usize, &Value)> {
    let mut counts = HashMap::with_capacity(rows.len());
    rows.iter().enumerate().map(move |(i, row)| {
        let key = if let Some(id) = row.string("id") {
            Cow::Borrowed(id)
        } else {
            let name = row.string("kind").unwrap_or_default();
            Cow::Owned(match row.string("path") {
                Some(p) => format!("{name}{p}"),
                None => format!("{name}@{i}"),
            })
        };
        let identity = match &key {
            Cow::Borrowed(id) => canonical(id),
            Cow::Owned(path) => Cow::Owned(canonical(path).into_owned()),
        };
        let seen = counts.entry(identity).or_insert(0usize);
        *seen += 1;
        (key, *seen - 1, row)
    })
}

fn label(key: &str, occurrence: usize) -> Value {
    if occurrence == 0 {
        Value::string(key)
    } else {
        Value::string(&format!("{key}[{occurrence}]"))
    }
}

fn rgba(text: &str) -> Option<[u8; 4]> {
    let s = text.strip_prefix('#')?;
    let n = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some(((n << 8) | 255).to_be_bytes()),
        8 => Some(n.to_be_bytes()),
        _ => None,
    }
}
fn numbers(v: &Value) -> Option<[f64; 4]> {
    let f = v.as_list()?;
    if f.len() != 4 {
        return None;
    }
    let mut values = [0.; 4];
    for (n, v) in values.iter_mut().zip(f) {
        *n = match v {
            Value::Bool(v) => {
                if *v {
                    1.
                } else {
                    0.
                }
            }
            _ => v.as_double()?,
        }
    }
    Some(values)
}
fn same(a: &Value, b: &Value) -> bool {
    a == b
        || match (a, b) {
            (Value::Bool(v), num) | (num, Value::Bool(v)) => {
                num.as_double() == Some(if *v { 1. } else { 0. })
            }
            _ => false,
        }
}
fn change(old: &Value, new: &Value, points: f64, color: i64) -> Record {
    let mut delta = Record::empty();
    let a = old.field("frame");
    let b = new.field("frame");
    if let Some((x, y)) = numbers(a).zip(numbers(b)) {
        for (key, start) in [("moved", 0), ("resized", 2)] {
            let range = start..start + 2;
            if range.clone().any(|j| (x[j] - y[j]).abs() > points) {
                delta.set(
                    key,
                    Value::list(
                        [a, b]
                            .map(|v| Value::list(v.as_list().unwrap()[range.clone()].to_vec()))
                            .into(),
                    ),
                )
            }
        }
    }
    let pair = |a: &Value, b: &Value| Value::list(vec![a.clone(), b.clone()]);
    for key in ["kind", "visible", "text", "label", "role"] {
        let (a, b) = (old.field(key), new.field(key));
        if !same(a, b) {
            delta.set(key, pair(a, b))
        }
    }
    let (a, b) = (old.field("style"), new.field("style"));
    let mut colors = Record::empty();
    fn keys(v: &Value) -> impl Iterator<Item = &str> {
        v.as_record()
            .into_iter()
            .flat_map(|r| r.iter().map(|(k, _)| k.as_ref()))
    }
    for k in keys(a).chain(keys(b).filter(|k| !a.contains(k))) {
        let (x, y) = (a.field(k), b.field(k));
        if k.ends_with("From") || same(x, y) {
            continue;
        }
        if matches!(k, "foreground" | "background" | "tint" | "borderColor") {
            let read = |color: &Value| color.as_str().and_then(rgba);
            if let Some((x, y)) = read(x).zip(read(y))
                && x.into_iter()
                    .zip(y)
                    .all(|(l, r)| i64::from(l.abs_diff(r)) <= color)
            {
                continue;
            }
            colors.set(k, pair(x, y))
        } else {
            delta.set(k, pair(x, y))
        }
    }
    if colors.len() > 0 {
        delta.set("recolored", Value::Record(colors))
    }
    delta
}

pub fn compare(before: &[Value], after: &[Value], points: f64, color: i64, limit: usize) -> Value {
    let old = keyed(before).collect::<Vec<_>>();
    let mut positions = HashMap::with_capacity(old.len());
    let mut matched = vec![false; old.len()];
    for (index, (key, occurrence, _)) in old.iter().enumerate() {
        positions.insert((canonical(key), *occurrence), index);
    }
    let mut result = vec![];
    let mut add = |v| {
        if result.len() < limit {
            result.push(v)
        } else if let Some(Value::Record(last)) = result.last_mut() {
            last.set("more", Value::Bool(true))
        }
    };
    let frame = |row: &Value| {
        if row.contains("frame") {
            row.field("frame").clone()
        } else {
            Value::list(vec![])
        }
    };
    for (key, occurrence, row) in keyed(after) {
        let Some(&index) = positions.get(&(canonical(&key), occurrence)) else {
            add(object([
                ("element", label(&key, occurrence)),
                ("added", frame(row)),
            ]));
            continue;
        };
        matched[index] = true;
        let mut diff = change(&before[index], row, points, color);
        if diff.len() > 0 {
            diff.set("element", label(&key, occurrence));
            add(Value::Record(diff))
        }
    }
    for ((key, occurrence, row), found) in old.into_iter().zip(matched) {
        if !found {
            add(object([
                ("element", label(&key, occurrence)),
                ("removed", frame(row)),
            ]))
        }
    }
    if [before, after].iter().any(|rows| {
        rows.last()
            .is_some_and(|r| matches!(r.field("more"), Value::Bool(true)))
    }) {
        add(object([("incomplete", Value::Bool(true))]))
    }
    Value::list(result)
}

pub fn diff_files(before: &Path, after: &Path, points: &str, color: &str) -> Result<Value, String> {
    let points = parse_double(points)
        .filter(|n| n.is_finite() && *n >= 0.)
        .ok_or("--points takes a finite nonnegative number")?;
    let color = color
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 0)
        .ok_or("--color takes a nonnegative integer")?;
    let a = read(before)?;
    let b = read(after)?;
    Ok(compare(
        a.as_list().unwrap(),
        b.as_list().unwrap(),
        points,
        color,
        80,
    ))
}

pub fn command(args: &[String]) -> Result<String, String> {
    let parsed = Arguments::parse("diff", args, &["--repo", "--points", "--color"], &[])?;
    parsed.require("diff", 2..=2)?;
    let changes = diff_files(
        Path::new(parsed.words[0]),
        Path::new(parsed.words[1]),
        parsed.values.get("--points").copied().unwrap_or("0"),
        parsed.values.get("--color").copied().unwrap_or("0"),
    )?;
    Ok(if parsed.json {
        encode(&object([("changes", changes), ("ok", Value::Bool(true))]))
    } else {
        encode(&changes)
    })
}
