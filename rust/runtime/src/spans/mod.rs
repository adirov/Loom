pub(crate) mod emphasis;
pub(crate) mod highlight;
pub(crate) mod markdown;
pub(crate) mod ranges;
pub(crate) mod rich;
use crate::binary::Constants;
use crate::model::{StringId, Value};
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, STRING_BYTES, Values};
use loom_text_tools::{TextEdits, TextMark};
use std::collections::BTreeMap;
use std::ops::Range;

const MAX_RUNS: usize = 512;

fn read_marks<'a>(v: Values<'a>, items: &[Value]) -> Result<(Vec<u32>, Vec<TextMark<'a>>)> {
    let count = items.len().min(COLLECTION_LIMIT);
    let mut records = Vec::with_capacity(count);
    let mut marks = Vec::with_capacity(count);
    for &item in items.iter().take(count) {
        let Value::Record(id) = item else { continue };
        let Some(offset) = v.integer(v.lookup(item, "offset")?) else {
            continue;
        };
        let Some(length) = v.integer(v.lookup(item, "length")?) else {
            continue;
        };
        let replacement = match v.lookup(item, "replacement")? {
            Value::String(id) => Some(v.string(id)?),
            _ => None,
        };
        records.push(id);
        marks.push(TextMark {
            offset,
            length,
            replacement,
        });
    }
    Ok((records, marks))
}

fn excluded(name: &str) -> bool {
    matches!(name, "offset" | "length" | "replacement" | "text")
}

#[derive(Default)]
struct Style {
    base: Option<(StringId, Value)>,
    marks: BTreeMap<usize, (StringId, Value)>,
}

impl Style {
    fn current(&self) -> Option<(StringId, Value)> {
        self.marks
            .last_key_value()
            .map(|(_, &item)| item)
            .or(self.base)
    }
}

fn styles(
    v: Values<'_>,
    records: &[u32],
    ranges: &[Option<Range<usize>>],
    points: &[usize],
    base: Value,
    merged: bool,
) -> Result<Vec<(Vec<StringId>, Vec<Value>)>> {
    let mut fields = BTreeMap::<&str, Style>::new();
    if let Value::Record(id) = base {
        let (keys, values) = v.record(id)?;
        for (&key, &item) in keys.iter().zip(values) {
            let name = v.string(key)?;
            if !excluded(name) {
                fields.entry(name).or_default().base = Some((key, item));
            }
        }
    }
    let mut events = Vec::new();
    let mut spoiler_key = None;
    for (index, range) in ranges.iter().enumerate() {
        let Some(range) = range else { continue };
        let first = points.partition_point(|&p| p < range.start);
        let end = points.partition_point(|&p| p <= range.end) - 1;
        if first < end {
            events.push((first, true, index));
            events.push((end, false, index))
        }
        if merged
            && range.end > points[points.len() - 2]
            && v.truth(v.lookup(Value::Record(records[index]), "spoiler")?)?
        {
            let (keys, _) = v.record(records[index])?;
            for &key in keys {
                if v.string(key)? == "spoiler" {
                    spoiler_key = Some(key);
                    break;
                }
            }
        }
    }
    events.sort_unstable();
    let mut events = events.into_iter().peekable();
    let mut out = Vec::with_capacity(points.len() - 1);
    let mut value_nodes = 1usize;
    for i in 0..points.len() - 1 {
        while let Some((_, add, index)) = events.next_if(|event| event.0 == i) {
            let (keys, values) = v.record(records[index])?;
            for (&key, &item) in keys.iter().zip(values) {
                let name = v.string(key)?;
                if excluded(name) {
                    continue;
                }
                if add {
                    let field = fields.entry(name).or_default();
                    if points.len() == 2 {
                        field.base = Some((key, item));
                    } else {
                        field.marks.insert(index, (key, item));
                    }
                } else if let Some(field) = fields.get_mut(name) {
                    field.marks.remove(&index);
                    if field.marks.is_empty() && field.base.is_none() {
                        fields.remove(name);
                    }
                }
            }
        }
        if i + 2 == points.len()
            && let Some(key) = spoiler_key
        {
            let field = fields.entry("spoiler").or_default();
            field.base = Some((key, Value::Bool(true)));
            field.marks.clear();
        }
        value_nodes += fields.len() + 2;
        if value_nodes > 1 << 20 {
            return Err(Error::Limit("text run fields"));
        }
        let mut keys = Vec::with_capacity(fields.len() + 1);
        let mut values = Vec::with_capacity(fields.len() + 1);
        for (key, value) in fields.values().filter_map(Style::current) {
            keys.push(key);
            values.push(value);
        }
        out.push((keys, values));
    }
    Ok(out)
}

pub(crate) fn text_runs(
    constants: &Constants<'_>,
    arena: &mut Arena,
    args: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let [Value::String(text), Value::List(mark_list), ..] = args else {
        return Ok(Value::Null);
    };
    let base = args.get(2).copied().unwrap_or(Value::Null);
    let source = v.string(*text)?;
    if source.len() > STRING_BYTES || !matches!(base, Value::Null | Value::Record(_)) {
        return Ok(Value::Null);
    }
    let (records, marks) = read_marks(v, v.list(*mark_list)?)?;
    let Some(TextEdits { units, ranges }) = TextEdits::new(source, &marks) else {
        return Ok(Value::Null);
    };
    if units.is_empty() {
        return arena.list(&[]);
    }
    let mut points = Vec::with_capacity(2 * ranges.len() + 2);
    points.push(0);
    for range in ranges.iter().flatten() {
        points.push(range.start);
        points.push(range.end);
    }
    points.push(units.len());
    points.sort_unstable();
    points.dedup();
    let merged = points.len() > MAX_RUNS + 1;
    points.truncate(MAX_RUNS);
    if points.last() != Some(&units.len()) {
        points.push(units.len());
    }
    let fields = match styles(v, &records, &ranges, &points, base, merged) {
        Ok(f) => f,
        Err(Error::Limit("text run fields")) => return Ok(Value::Null),
        Err(e) => return Err(e),
    };
    let Value::String(text_key) = arena.push_text("text")? else {
        return Err(Error::InvalidReference);
    };
    let mut out = Vec::with_capacity(fields.len());
    for ((mut keys, mut values), range) in fields.into_iter().zip(points.windows(2)) {
        let text =
            String::from_utf16(&units[range[0]..range[1]]).map_err(|_| Error::InvalidReference)?;
        keys.push(text_key);
        values.push(arena.string(text)?);
        out.push(arena.record(constants, &keys, &values)?);
    }
    let list = arena.list(&out)?;
    crate::builtins::collection::admit(Values { constants, arena }, list)
}
