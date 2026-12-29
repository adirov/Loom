use super::MAX_RUNS;
use crate::binary::Constants;
use crate::builtins::{color, locale};
use crate::model::Value;
use crate::values::{Arena, Error, Result, STRING_BYTES, Values};
use std::borrow::Cow;

use crate::span_storage::SpanRun;
fn string_value(
    c: &Constants<'_>,
    a: &mut Arena,
    v: Value,
    max: usize,
    empty: bool,
) -> Result<Value> {
    if v == Value::Null {
        return Ok(v);
    }
    let values = Values {
        constants: c,
        arena: a,
    };
    if let Value::String(id) = v {
        let s = values.string(id)?;
        return Ok(if s.len() <= max && (empty || !s.is_empty()) {
            v
        } else {
            Value::Null
        });
    }
    let s = values.text(v)?;
    if s.len() > max || !empty && s.is_empty() {
        return Ok(Value::Null);
    }
    a.string(s)
}

fn truncate_quote_header(text: &str) -> &str {
    let mut end = 0;
    for (count, cluster) in loom_strings::characters(text).enumerate() {
        if count == 256 {
            return &text[..end];
        }
        end += cluster.len();
    }
    text
}

pub(crate) fn quote(c: &Constants<'_>, a: &mut Arena, value: Value, ends: Option<&[u32]>) -> Result<Value> {
    use Value::*;
    let Record(_) = value else { return Ok(Null) };
    let get = |a: &Arena, k| {
        Values {
            constants: c,
            arena: a,
        }
        .lookup(value, k)
    };
    let id = get(a, "id")?;
    let id = if id == Null {
        a.string(std::string::String::new())?
    } else {
        string_value(c, a, id, STRING_BYTES, true)?
    };
    let color = color::canonical(c, a, get(a, "color")?, false)?;
    let color = if color == Null {
        a.push_text("accent")?
    } else {
        color
    };
    let space = Values {
        constants: c,
        arena: a,
    }
    .double(get(a, "space")?)
    .filter(|x| x.is_finite())
    .unwrap_or(4.0)
    .clamp(0.0, 40.0);
    let mut fields = vec![("id", id), ("color", color), ("space", Double(space))];
    for key in [
        "secondary",
        "tertiary",
        "icon",
        "header",
        "link",
        "code",
        "collapsible",
    ] {
        let item = get(a, key)?;
        let v = Values {
            constants: c,
            arena: a,
        };
        let made = match key {
            "secondary" | "tertiary" => color::canonical(c, a, item, false)?,
            "code" | "collapsible" => {
                if v.truth(item)? {
                    Bool(true)
                } else {
                    Null
                }
            }
            "header" if item != Null => {
                let text = v.text(item)?;
                if crate::builtins::text::utf16_count(&text) <= 256 {
                    string_value(c, a, item, STRING_BYTES, true)?
                } else if text.is_ascii() {
                    let end = (0..text.len())
                        .filter(|&i| i == 0 || &text.as_bytes()[i - 1..=i] != b"\r\n")
                        .nth(256)
                        .unwrap_or(text.len());
                    a.string(text[..end].to_owned())?
                } else if let Some(ends) = ends {
                    let mut n = 0;
                    if ends.len() > 256 {
                        return Err(Error::InvalidReference);
                    }
                    for &end in ends {
                        let end = end as usize;
                        if end <= n || !text.is_char_boundary(end) {
                            return Err(Error::InvalidReference);
                        }
                        n = end;
                    }
                    if n == text.len() {
                        string_value(c, a, item, STRING_BYTES, true)?
                    } else if ends.len() == 256 {
                        a.string(text[..n].to_owned())?
                    } else {
                        return Err(Error::InvalidReference);
                    }
                } else {
                    let truncated = truncate_quote_header(&text);
                    if truncated.len() == text.len() {
                        string_value(c, a, item, STRING_BYTES, true)?
                    } else {
                        a.string(truncated.to_owned())?
                    }
                }
            }
            _ => string_value(c, a, item, STRING_BYTES, false)?,
        };
        if made != Null {
            fields.push((key, made))
        }
    }
    locale::record(c, a, &fields)
}
fn style(c: &Constants<'_>, a: &mut Arena, item: Value, ends: Option<&[u32]>) -> Result<Value> {
    use Value::*;
    let Record(id) = item else { return Ok(Null) };
    let (keys, values) = Values {
        constants: c,
        arena: a,
    }
    .record(id)?;
    let fields = keys
        .iter()
        .copied()
        .zip(values.iter().copied())
        .collect::<Vec<_>>();
    let mut keys = Vec::new();
    let mut values = Vec::new();
    for (key, item) in fields {
        let v = Values {
            constants: c,
            arena: a,
        };
        let name = v.string(key)?;
        let made = match name {
            "weight" | "name" | "link" | "emoji" | "image" | "style" => {
                let max = match name {
                    "name" => 128,
                    "style" => 64,
                    _ => STRING_BYTES,
                };
                string_value(c, a, item, max, name == "weight")?
            }
            "italic" | "mono" | "rounded" | "badge" | "block" | "pill" | "strike" | "underline"
            | "code" | "spoiler" => {
                if v.truth(item)? {
                    Bool(true)
                } else {
                    Null
                }
            }
            "size" | "kern" | "backgroundPadding" => {
                let lower = if name == "kern" {
                    -100.0
                } else if name == "size" {
                    1.0
                } else {
                    0.0
                };
                let upper = if name == "kern" {
                    100.0
                } else if name == "size" {
                    200.0
                } else {
                    16.0
                };
                v.double(item)
                    .filter(|n| n.is_finite() && (name != "kern" || *n != 0.0))
                    .map_or(Null, |n| Double(n.clamp(lower, upper)))
            }
            "color" | "background" => color::canonical(c, a, item, name == "color")?,
            "quote" => quote(c, a, item, ends)?,
            _ => Null,
        };
        if made != Null {
            keys.push(key);
            values.push(made)
        }
    }
    if keys.is_empty() {
        Ok(Null)
    } else {
        a.record_ordered(c, &keys, &values)
    }
}
fn string_value_from(
    src: Values<'_>,
    dst: &mut Arena,
    v: Value,
    max: usize,
    empty: bool,
) -> Result<Value> {
    if v == Value::Null {
        return Ok(v);
    }
    if let Value::String(id) = v {
        let s = src.string(id)?;
        return if s.len() <= max && (empty || !s.is_empty()) {
            dst.push_text(s)
        } else {
            Ok(Value::Null)
        };
    }
    let s = src.text(v)?;
    if s.len() > max || !empty && s.is_empty() {
        return Ok(Value::Null);
    }
    dst.string(s)
}

fn quote_from(src: Values<'_>, c: &Constants<'_>, dst: &mut Arena, value: Value) -> Result<Value> {
    use Value::*;
    let Record(_) = value else { return Ok(Null) };
    let id = src.lookup(value, "id")?;
    let id = if id == Null {
        dst.string(std::string::String::new())?
    } else {
        string_value_from(src, dst, id, STRING_BYTES, true)?
    };
    let color = match src.lookup(value, "color")? {
        String(sid) => color::canonical_str(dst, src.string(sid)?, false)?,
        _ => Null,
    };
    let color = if color == Null {
        dst.push_text("accent")?
    } else {
        color
    };
    let space = src
        .double(src.lookup(value, "space")?)
        .filter(|x| x.is_finite())
        .unwrap_or(4.0)
        .clamp(0.0, 40.0);
    let mut fields = vec![("id", id), ("color", color), ("space", Double(space))];
    for key in [
        "secondary",
        "tertiary",
        "icon",
        "header",
        "link",
        "code",
        "collapsible",
    ] {
        let item = src.lookup(value, key)?;
        let made = match key {
            "secondary" | "tertiary" => match item {
                String(sid) => color::canonical_str(dst, src.string(sid)?, false)?,
                _ => Null,
            },
            "code" | "collapsible" => {
                if src.truth(item)? {
                    Bool(true)
                } else {
                    Null
                }
            }
            "header" if item != Null => {
                let text = src.text(item)?;
                if crate::builtins::text::utf16_count(&text) <= 256 {
                    string_value_from(src, dst, item, STRING_BYTES, true)?
                } else if text.is_ascii() {
                    let end = (0..text.len())
                        .filter(|&i| i == 0 || &text.as_bytes()[i - 1..=i] != b"\r\n")
                        .nth(256)
                        .unwrap_or(text.len());
                    dst.string(text[..end].to_owned())?
                } else {
                    let truncated = truncate_quote_header(&text);
                    if truncated.len() == text.len() {
                        string_value_from(src, dst, item, STRING_BYTES, true)?
                    } else {
                        dst.string(truncated.to_owned())?
                    }
                }
            }
            _ => string_value_from(src, dst, item, STRING_BYTES, false)?,
        };
        if made != Null {
            fields.push((key, made))
        }
    }
    locale::record(c, dst, &fields)
}

fn style_from(src: Values<'_>, c: &Constants<'_>, dst: &mut Arena, item: Value) -> Result<Value> {
    use Value::*;
    let Record(id) = item else { return Ok(Null) };
    let (src_keys, src_values) = src.record(id)?;
    let mut keys = Vec::with_capacity(src_keys.len());
    let mut values = Vec::with_capacity(src_keys.len());
    for (&key, &val) in src_keys.iter().zip(src_values) {
        let name = src.string(key)?;
        let made = match name {
            "weight" | "name" | "link" | "emoji" | "image" | "style" => {
                let max = match name {
                    "name" => 128,
                    "style" => 64,
                    _ => STRING_BYTES,
                };
                string_value_from(src, dst, val, max, name == "weight")?
            }
            "italic" | "mono" | "rounded" | "badge" | "block" | "pill" | "strike" | "underline"
            | "code" | "spoiler" => {
                if src.truth(val)? {
                    Bool(true)
                } else {
                    Null
                }
            }
            "size" | "kern" | "backgroundPadding" => {
                let lower = if name == "kern" {
                    -100.0
                } else if name == "size" {
                    1.0
                } else {
                    0.0
                };
                let upper = if name == "kern" {
                    100.0
                } else if name == "size" {
                    200.0
                } else {
                    16.0
                };
                src.double(val)
                    .filter(|n| n.is_finite() && (name != "kern" || *n != 0.0))
                    .map_or(Null, |n| Double(n.clamp(lower, upper)))
            }
            "color" | "background" => match val {
                String(sid) => color::canonical_str(dst, src.string(sid)?, name == "color")?,
                _ => Null,
            },
            "quote" => quote_from(src, c, dst, val)?,
            _ => Null,
        };
        if made != Null {
            let String(key_id) = dst.push_text(name)? else {
                return Err(Error::InvalidReference);
            };
            keys.push(key_id);
            values.push(made);
        }
    }
    if keys.is_empty() {
        Ok(Null)
    } else {
        dst.record_ordered(c, &keys, &values)
    }
}

pub(crate) fn attribute_bytes(v: Values<'_>, style: Value) -> Result<u32> {
    let Value::Record(id) = style else {
        return Ok(0);
    };
    let (keys, fields) = v.record(id)?;
    let mut bytes = 0usize;
    for (&key, &val) in keys.iter().zip(fields) {
        match v.string(key)? {
            "link" | "emoji" | "image" | "style" | "name" => {
                if let Value::String(sid) = val {
                    bytes += v.string(sid)?.len();
                }
            }
            "weight" => {
                if let Value::String(sid) = val {
                    let text = v.string(sid)?;
                    if !matches!(
                        text,
                        "regular"
                            | "medium"
                            | "semibold"
                            | "bold"
                            | "heavy"
                            | "black"
                            | "light"
                            | "thin"
                            | "ultralight"
                    ) {
                        bytes += text.len();
                    }
                }
            }
            "quote" => {
                if let Value::Record(qid) = val {
                    let (qkeys, qfields) = v.record(qid)?;
                    for (&qk, &qv) in qkeys.iter().zip(qfields) {
                        if matches!(v.string(qk)?, "id" | "icon" | "header" | "link")
                            && let Value::String(sid) = qv
                        {
                            bytes += v.string(sid)?.len();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    u32::try_from(bytes).map_err(|_| Error::Limit("span attributes"))
}
pub(crate) fn flags(v: Values<'_>, value: Value) -> Result<[bool; 3]> {
    let mut flags = [false; 3];
    let mut add = |style: Value| -> Result<()> {
        flags[0] |= v.lookup(style, "emoji")? != Value::Null;
        flags[1] |= v.truth(v.lookup(style, "spoiler")?)?;
        flags[2] |= v.truth(v.lookup(style, "underline")?)?;
        Ok(())
    };
    match value {
        Value::Spans(id) => {
            for run in v.spans(id)?.runs {
                add(run.attributes)?
            }
        }
        Value::List(range) => {
            for &item in v.list(range)?.iter().take(MAX_RUNS) {
                if matches!(item, Value::Record(_)) {
                    add(item)?
                }
            }
        }
        _ => (),
    }
    Ok(flags)
}
pub(crate) fn is_plain(v: Values<'_>, value: Value) -> Result<bool> {
    let items = match value {
        Value::Spans(id) => return Ok(v.spans(id)?.plain),
        Value::List(range) => v.list(range)?,
        _ => return Ok(true),
    };
    let mut only = None;
    for &item in items.iter().take(MAX_RUNS) {
        if crate::builtins::text::text(v, content(v, item)?)?.is_empty() {
            continue;
        }
        if only.replace(item).is_some() {
            return Ok(false);
        }
    }
    only.map_or(Ok(true), |item| {
        Ok(style_from(v, v.constants, &mut Arena::default(), item)? == Value::Null)
    })
}
fn content(v: Values<'_>, item: Value) -> Result<Value> {
    if matches!(item, Value::Record(_)) {
        v.lookup(item, "text")
    } else {
        Ok(item)
    }
}

fn visit_text<'a>(
    v: Values<'a>,
    value: Value,
    mut visit: impl FnMut(Cow<'a, str>) -> Result<()>,
) -> Result<()> {
    match value {
        Value::List(range) => {
            for &item in v.list(range)?.iter().take(MAX_RUNS) {
                visit(crate::builtins::text::text(v, content(v, item)?)?)?;
            }
        }
        Value::Spans(id) => visit(Cow::Borrowed(v.string(v.spans(id)?.text)?))?,
        _ => (),
    }
    Ok(())
}

pub(crate) fn plain_text(v: Values<'_>, value: Value) -> Result<Cow<'_, str>> {
    let mut output = Cow::Borrowed("");
    visit_text(v, value, |s| {
        if output.len() + s.len() > STRING_BYTES {
            return Err(Error::Limit("combined span text"));
        }
        if output.is_empty() {
            output = s;
        } else if !s.is_empty() {
            output.to_mut().push_str(&s);
        }
        Ok(())
    })?;
    Ok(output)
}

pub(crate) fn plain_utf16_count(v: Values<'_>, value: Value) -> Result<usize> {
    let mut count = 0usize;
    visit_text(v, value, |s| {
        count += crate::builtins::text::utf16_count(&s);
        Ok(())
    })?;
    Ok(count)
}

pub(crate) fn parse(c: &Constants<'_>, a: &mut Arena, value: Value) -> Result<Value> {
    parse_with_headers(c, a, value, &[])
}

pub(crate) fn parse_from(
    src: Values<'_>,
    c: &Constants<'_>,
    dst: &mut Arena,
    value: Value,
) -> Result<Value> {
    use Value::*;
    if let Spans(_) = value {
        return src.transfer(value, dst, 0);
    }
    let items = if let List(r) = value {
        let items = src.list(r)?;
        if let [String(id)] = items {
            let String(copied) = dst.push_text(src.string(*id)?)? else {
                return Err(Error::InvalidReference);
            };
            return dst.store_spans(c, copied, &[], true);
        }
        &items[..items.len().min(MAX_RUNS)]
    } else {
        &[]
    };
    let mut combined = std::string::String::new();
    let mut runs = Vec::with_capacity(items.len());
    let mut length = 0;
    for &item in items {
        let content = content(src, item)?;
        let text = crate::builtins::text::text(src, content)?;
        if text.is_empty() {
            continue;
        }
        if combined.len() + text.len() > STRING_BYTES {
            return Err(Error::Limit("combined span text"));
        }
        let units = crate::builtins::text::utf16_count(&text) as u32;
        combined.push_str(&text);
        let style = style_from(src, c, dst, item)?;
        let v = Values {
            constants: c,
            arena: dst,
        };
        runs.push(SpanRun {
            location: length,
            length: units,
            attributes: style,
            attribute_bytes: attribute_bytes(v, style)?,
        });
        length += units;
    }
    if runs.len() == 1 && runs[0].attributes == Null {
        runs.clear();
    }
    let String(text) = dst.string(combined)? else {
        return Err(Error::InvalidReference);
    };
    dst.store_spans(c, text, &runs, runs.is_empty())
}

pub(crate) fn parse_with_headers(
    c: &Constants<'_>,
    a: &mut Arena,
    value: Value,
    headers: &[&[u32]],
) -> Result<Value> {
    use Value::*;
    if let Spans(id) = value {
        Values {
            constants: c,
            arena: a,
        }
        .spans(id)?;
        return Ok(value);
    }
    let count = if let List(r) = value {
        let items = Values {
            constants: c,
            arena: a,
        }
        .list(r)?;
        if let [String(id)] = items {
            return a.store_spans(c, *id, &[], true);
        }
        items.len().min(MAX_RUNS)
    } else {
        0
    };
    let mut combined = std::string::String::new();
    let mut runs = Vec::with_capacity(count);
    let mut single = None;
    let mut length = 0;

    for i in 0..count {
        let v = Values {
            constants: c,
            arena: a,
        };
        let List(range) = value else {
            return Err(Error::InvalidReference);
        };
        let item = v.list(range)?[i];
        let content = content(v, item)?;
        let text = crate::builtins::text::text(v, content)?;
        if text.is_empty() {
            continue;
        }
        if let Some(previous) = single.take() {
            combined.push_str(v.string(previous)?);
        }
        if combined.len() + text.len() > STRING_BYTES {
            return Err(Error::Limit("combined span text"));
        }
        let units = crate::builtins::text::utf16_count(&text) as u32;
        if runs.is_empty() {
            single = if let String(id) = content {
                Some(id)
            } else {
                None
            }
        } else {
            single = None
        }
        if single.is_none() {
            combined.push_str(&text);
        }
        let style = style(c, a, item, headers.get(i).copied())?;
        let v = Values {
            constants: c,
            arena: a,
        };
        runs.push(SpanRun {
            location: length,
            length: units,
            attributes: style,
            attribute_bytes: attribute_bytes(v, style)?,
        });
        length += units;
    }
    if runs.len() == 1 && runs[0].attributes == Null {
        runs.clear()
    }
    let text = if let Some(id) = single {
        id
    } else {
        let String(id) = a.string(combined)? else {
            return Err(Error::InvalidReference);
        };
        id
    };
    a.store_spans(c, text, &runs, runs.is_empty())
}
pub(crate) fn as_list(c: &Constants<'_>, a: &mut Arena, id: u32) -> Result<Value> {
    use Value::*;
    let v = Values {
        constants: c,
        arena: a,
    };
    let parsed = v.spans(id)?;
    if v.string(parsed.text)?.is_empty() {
        return a.list(&[]);
    }
    if parsed.plain {
        let value = locale::record(c, a, &[("text", String(parsed.text))])?;
        return a.list(&[value]);
    }
    let runs = parsed.runs.to_vec();
    let units: Vec<_> = Values {
        constants: c,
        arena: a,
    }
    .string(parsed.text)?
    .encode_utf16()
    .collect();
    let String(text_key) = a.push_text("text")? else {
        return Err(Error::InvalidReference);
    };
    let mut parts = Vec::with_capacity(runs.len());
    for run in runs {
        let start = run.location as usize;
        let end = start + run.length as usize;
        let text =
            std::string::String::from_utf16(units.get(start..end).ok_or(Error::InvalidReference)?)
                .map_err(|_| Error::InvalidReference)?;
        let (mut keys, mut values) = if let Record(id) = run.attributes {
            let (k, v) = Values {
                constants: c,
                arena: a,
            }
            .record(id)?;
            (k.to_vec(), v.to_vec())
        } else {
            (vec![], vec![])
        };
        keys.push(text_key);
        values.push(a.string(text)?);
        parts.push(a.record(c, &keys, &values)?);
    }
    a.list(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote_record(c: &Constants<'_>, a: &mut Arena, header: &str) -> Value {
        let header = a.push_text(header).unwrap();
        locale::record(c, a, &[("header", header)]).unwrap()
    }

    fn header_of<'a>(c: &'a Constants<'a>, a: &'a Arena, value: Value) -> &'a str {
        let v = Values {
            constants: c,
            arena: a,
        };
        let Value::String(id) = v.lookup(value, "header").unwrap() else {
            panic!("expected string header");
        };
        v.string(id).unwrap()
    }

    #[test]
    fn a_single_run_without_a_look_of_its_own_is_plain() {
        let c = Constants::default();
        let mut a = Arena::default();
        let [word, empty, blue] = ["word", "", "#0000ff"].map(|text| a.push_text(text).unwrap());
        let mut span = |text, fields: &[(&str, Value)]| {
            let fields: Vec<_> = [("text", text)].into_iter().chain(fields.iter().copied()).collect();
            locale::record(&c, &mut a, &fields).unwrap()
        };
        let bare = span(word, &[]);
        let blank = span(empty, &[("color", blue)]);
        let looks = [
            ("mono", Value::Bool(false), true),
            ("mono", Value::Bool(true), false),
            ("kern", Value::Double(0.), true),
            ("kern", Value::Double(1.), false),
            ("size", Value::Double(13.), false),
            ("weight", word, false),
            ("link", empty, true),
            ("link", word, false),
            ("color", Value::Null, true),
            ("color", blue, false),
            ("background", blue, false),
            ("host", word, true),
        ]
        .map(|(key, value, is_plain)| (key, span(word, &[(key, value)]), is_plain));
        let mut check = |items: &[Value], expected, name| {
            let list = a.list(items).unwrap();
            let parsed = parse(&c, &mut a, list).unwrap();
            for spans in [list, parsed] {
                assert_eq!(is_plain(Values { constants: &c, arena: &a }, spans).unwrap(), expected, "{name}");
            }
        };
        for (name, item, is_plain) in looks {
            check(&[item], is_plain, name);
            check(&[item, blank], is_plain, name);
        }
        check(&[], true, "nothing");
        check(&[word], true, "text");
        check(&[bare, bare], false, "two runs");
    }

    #[test]
    fn quote_header_keeps_non_ascii_up_to_256_graphemes() {
        let c = Constants::default();
        let mut a = Arena::default();

        for input in [
            "🙂".repeat(256),
            "е\u{0301}".repeat(200),
            "е\u{0301}".repeat(256),
            format!("{}🇺🇸", "я".repeat(255)),
            format!("{}👨‍👩‍👧", "я".repeat(255)),
            format!("{}\r\n", "я".repeat(255)),
            "\r\n".repeat(256),
        ] {
            assert!(crate::builtins::text::utf16_count(&input) > 256);
            assert!(loom_strings::characters(&input).count() <= 256);

            let input_val = quote_record(&c, &mut a, &input);
            let out = quote(&c, &mut a, input_val, None).unwrap();
            assert_eq!(header_of(&c, &a, out), input);

            let mut dst = Arena::default();
            let src = Values {
                constants: &c,
                arena: &a,
            };
            let out_from = quote_from(src, &c, &mut dst, input_val).unwrap();
            assert_eq!(header_of(&c, &dst, out_from), input);
        }
    }

    #[test]
    fn quote_header_truncates_non_ascii_at_256th_grapheme() {
        let c = Constants::default();
        let mut a = Arena::default();

        let cases = [
            ("🙂".repeat(257), "🙂".repeat(256)),
            ("е\u{0301}".repeat(257), "е\u{0301}".repeat(256)),
            (
                format!("{}🇺🇸х", "я".repeat(255)),
                format!("{}🇺🇸", "я".repeat(255)),
            ),
            (
                format!("{}👨‍👩‍👧х", "я".repeat(255)),
                format!("{}👨‍👩‍👧", "я".repeat(255)),
            ),
            (
                format!("{}\r\nх", "я".repeat(255)),
                format!("{}\r\n", "я".repeat(255)),
            ),
            (format!("{}х", "\r\n".repeat(256)), "\r\n".repeat(256)),
        ];

        for (input, expected) in cases {
            assert!(crate::builtins::text::utf16_count(&input) > 256);
            assert_eq!(loom_strings::characters(&expected).count(), 256);

            let input_val = quote_record(&c, &mut a, &input);
            let out = quote(&c, &mut a, input_val, None).unwrap();
            assert_eq!(header_of(&c, &a, out), expected);

            let mut dst = Arena::default();
            let src = Values {
                constants: &c,
                arena: &a,
            };
            let out_from = quote_from(src, &c, &mut dst, input_val).unwrap();
            assert_eq!(header_of(&c, &dst, out_from), expected);
        }
    }

    #[test]
    fn quote_header_preserves_host_ends_validation() {
        let c = Constants::default();
        let mut a = Arena::default();

        let long_emoji = "🙂".repeat(257);
        let input_val = quote_record(&c, &mut a, &long_emoji);
        let ends_256: Vec<u32> = (1..=256).map(|i| i * 4).collect();
        let out = quote(&c, &mut a, input_val, Some(&ends_256)).unwrap();
        assert_eq!(header_of(&c, &a, out), "🙂".repeat(256));

        let exact_emoji = "🙂".repeat(256);
        let exact_val = quote_record(&c, &mut a, &exact_emoji);
        let out_exact = quote(&c, &mut a, exact_val, Some(&ends_256)).unwrap();
        assert_eq!(header_of(&c, &a, out_exact), exact_emoji);

        let too_many: Vec<u32> = (1..=257).map(|i| i * 4).collect();
        for bad in [
            &too_many[..],
            &[4, 5][..],
            &[4, 4][..],
            &[4, 8][..],
            &[4, 1032][..],
        ] {
            assert_eq!(
                quote(&c, &mut a, input_val, Some(bad)),
                Err(Error::InvalidReference)
            );
        }
    }
}
