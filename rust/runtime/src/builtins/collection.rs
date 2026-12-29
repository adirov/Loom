use super::numeric::exact_int;
use crate::binary::Constants;
use crate::model::{
    TableRange,
    Value::{self, *},
};
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, Values};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasher, Hash, Hasher};

fn consume(v: Values<'_>, value: Value, left: &mut usize, depth: usize) -> Result<bool> {
    let Some(remaining) = left.checked_sub(1) else {
        return Ok(false);
    };
    *left = remaining;
    let items = match value {
        List(range) => v.list(range)?,
        Record(id) => v.record(id)?.1,
        _ => return Ok(true),
    };
    if items.is_empty() {
        return Ok(true);
    }
    if depth == 0 || items.len() > *left {
        return Ok(false);
    }
    for &item in items {
        if !consume(v, item, left, depth - 1)? {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(crate) fn admit(v: Values<'_>, value: Value) -> Result<Value> {
    Ok(if v.consumed(value)? <= crate::values::VALUE_NODES {
        value
    } else {
        Null
    })
}

fn hash(
    forms: &super::canonical::Forms,
    v: Values<'_>,
    value: Value,
    state: &mut impl Hasher,
) -> Result<()> {
    std::mem::discriminant(&value).hash(state);
    match value {
        Null => (),
        Bool(b) => b.hash(state),
        Int(i) => i.hash(state),
        Double(d) => (if d == 0.0 { 0 } else { d.to_bits() }).hash(state),
        String(id) => {
            let s = v.string(id)?;
            forms.spelling(s).hash(state)
        }
        List(range) => {
            range.count.hash(state);
            for &x in v.list(range)? {
                hash(forms, v, x, state)?
            }
        }
        Record(id) => {
            let (keys, items) = v.record(id)?;
            keys.len().hash(state);
            for (&key, &x) in keys.iter().zip(items) {
                hash(forms, v, String(key), state)?;
                hash(forms, v, x, state)?
            }
        }
        Spans(id) => {
            let parsed = v.spans(id)?;
            forms.spelling(v.string(parsed.text)?).hash(state);
            parsed.plain.hash(state);
            for run in parsed.runs {
                run.location.hash(state);
                run.length.hash(state);
                hash(forms, v, run.attributes, state)?;
            }
        }
    }
    Ok(())
}
fn unique_integers(items: &[Value]) -> Option<Vec<Value>> {
    let mut seen = HashSet::with_capacity(items.len());
    let mut output = None;
    for (i, &value) in items.iter().enumerate() {
        let Int(n) = value else { unreachable!() };
        if seen.insert(n) {
            if let Some(out) = &mut output {
                Vec::push(out, value);
            }
        } else if output.is_none() {
            let mut out = Vec::with_capacity(items.len() - 1);
            out.extend_from_slice(&items[..i]);
            output = Some(out);
        }
    }
    output
}

fn unique(forms: &super::canonical::Forms, v: Values<'_>, items: &[Value]) -> Result<Vec<Value>> {
    let hasher = std::collections::hash_map::RandomState::new();
    let mut seen = HashMap::<u64, usize>::with_capacity(items.len());
    let mut previous = Vec::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for &value in items {
        let key = exact_int(value).map_or(value, Int);
        let mut state = hasher.build_hasher();
        hash(forms, v, key, &mut state)?;
        let hash = state.finish();
        let first = seen.get(&hash).copied();
        let mut next = first;
        let mut duplicate = false;
        while let Some(index) = next {
            if forms.equal(v, key, out[index])? {
                duplicate = true;
                break;
            }
            next = previous[index];
        }
        if !duplicate {
            seen.insert(hash, out.len());
            previous.push(first);
            out.push(value);
        }
    }
    Ok(out)
}
fn sort(
    forms: &super::canonical::Forms,
    v: Values<'_>,
    items: &[Value],
    field: Option<&str>,
) -> Result<Option<Vec<Value>>> {
    if field.is_none() && items.iter().all(|v| matches!(v, Int(_))) {
        let integer = |item: &Value| match item {
            Int(n) => *n,
            _ => unreachable!(),
        };
        if items.is_sorted_by_key(integer) {
            return Ok(None);
        }
        let mut output = items.to_vec();
        output.sort_unstable_by_key(integer);
        return Ok(Some(output));
    }
    let case =
        matches!(field, Some("upper" | "lower")) && items.iter().any(|i| matches!(i, String(_)));
    if case && !items.iter().all(|i| matches!(i, String(_))) {
        let mode = field.unwrap_or_default();
        let keys = items
            .iter()
            .map(|&item| match item {
                String(_) => Ok(item),
                _ => v.lookup(item, mode),
            })
            .collect::<Result<Vec<_>>>()?;
        return ordered(forms, v, items, &keys, Some(mode));
    }
    if case || field.is_none() {
        return ordered(
            forms,
            v,
            items,
            items,
            case.then_some(field.unwrap_or_default()),
        );
    }
    let field = field.unwrap_or_default();
    let keys = items
        .iter()
        .map(|&item| v.lookup(item, field))
        .collect::<Result<Vec<_>>>()?;
    ordered(forms, v, items, &keys, None)
}
fn compare_spellings(a: &str, alen: usize, b: &str, blen: usize) -> Ordering {
    if a.len() != b.len()
        && (a.len() != alen || b.len() != blen)
        && (a.starts_with(b) || b.starts_with(a))
    {
        alen.cmp(&blen)
    } else {
        a.cmp(b)
    }
}

fn ordered(
    forms: &super::canonical::Forms,
    v: Values<'_>,
    items: &[Value],
    keys: &[Value],
    case: Option<&str>,
) -> Result<Option<Vec<Value>>> {
    if keys.len() != items.len() {
        return Err(Error::InvalidReference);
    }
    let mut strings = false;
    let mut ascii = true;
    let mut numbers = false;
    let mut partial = false;
    for &key in keys {
        match key {
            String(id) => {
                strings = true;
                ascii &= v.string(id)?.is_ascii();
            }
            Int(_) | Bool(_) => numbers = true,
            Double(d) if !d.is_nan() => numbers = true,
            Null => (),
            _ => partial = true,
        }
    }
    partial |= numbers && strings;
    let spellings = if strings && !ascii {
        let mut keys_normalized = Vec::with_capacity(keys.len());
        for (i, &key) in keys.iter().enumerate() {
            let spelling = if let String(id) = key {
                let s = v.string(id)?;
                if let Some(mode) = case.filter(|_| matches!(items[i], String(_))) {
                    let converted = super::text::transform(if mode == "upper" { 2 } else { 3 }, s)?;
                    let len = converted.len();
                    let normalized = forms.normalized(converted);
                    partial |= normalized.len() != len;
                    (normalized, len)
                } else {
                    let normalized = forms.spelling(s);
                    partial |= normalized.len() != s.len();
                    (normalized, s.len())
                }
            } else {
                (std::borrow::Cow::Borrowed(""), 0)
            };
            keys_normalized.push(spelling);
        }
        keys_normalized
    } else {
        Vec::new()
    };
    let compare = |&i: &usize, &j: &usize| {
        let (x, y) = (keys[i], keys[j]);
        match (x, y) {
            (Null, Null) => Ordering::Equal,
            (Null, _) => Ordering::Greater,
            (_, Null) => Ordering::Less,
            (String(x), String(y)) if ascii => {
                let (left, right) = (v.string(x).unwrap(), v.string(y).unwrap());
                if let Some(mode) = case {
                    let upper = mode == "upper";
                    let fold = |i, byte: u8| {
                        if !matches!(items[i], String(_)) {
                            byte
                        } else if upper {
                            byte.to_ascii_uppercase()
                        } else {
                            byte.to_ascii_lowercase()
                        }
                    };
                    left.bytes()
                        .map(|b| fold(i, b))
                        .cmp(right.bytes().map(|b| fold(j, b)))
                } else {
                    left.cmp(right)
                }
            }
            (String(_), String(_)) => {
                let (a, alen) = &spellings[i];
                let (b, blen) = &spellings[j];
                compare_spellings(a, *alen, b, *blen)
            }
            _ => v.compare(x, y).ok().flatten().unwrap_or(Ordering::Equal),
        }
    };
    if (1..items.len()).all(|i| !compare(&(i - 1), &i).is_gt()) {
        return Ok(None);
    }
    let mut order: Vec<_> = (0..items.len()).collect();
    if partial {
        loom_sorting::sort(&mut order, |i, j| compare(&i, &j).is_lt());
    } else {
        order.sort_by(compare);
    }
    Ok(Some(order.into_iter().map(|i| items[i]).collect()))
}
pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    if let (68, &[Record(left), Record(right)]) = (op, args) {
        if let Some(record) = arena.merged(constants, left, right)? {
            return admit(Values { constants, arena }, record);
        }
        let forms = arena.forms.clone();
        let plain = Default::default();
        let forms = forms.as_deref().unwrap_or(&plain);
        let record = with_forms(constants, arena, op, args, forms)?;
        arena.learn_merge(constants, left, right, record)?;
        return Ok(record);
    }
    let forms = arena.forms.clone();
    with_forms(
        constants,
        arena,
        op,
        args,
        forms.as_deref().unwrap_or(&Default::default()),
    )
}
pub(crate) fn with_forms(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
    forms: &super::canonical::Forms,
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = args.first().copied().unwrap_or(Null);
    let b = args.get(1).copied().unwrap_or(Null);
    let compare = |a, b| {
        if let (String(x), String(y)) = (a, b) {
            let (x, y) = (v.string(x)?, v.string(y)?);
            if x == y {
                return Ok(Some(Ordering::Equal));
            }
            Ok(Some(compare_spellings(
                &forms.spelling(x),
                x.len(),
                &forms.spelling(y),
                y.len(),
            )))
        } else {
            v.compare(a, b)
        }
    };
    if op == 49 {
        let [value, low, high] = args else {
            return Ok(Null);
        };
        return Ok(
            match (
                compare(*value, *low)?,
                compare(*value, *high)?,
                compare(*low, *high)?,
            ) {
                (Some(below), Some(above), Some(bounds)) if !bounds.is_gt() => {
                    if below.is_lt() {
                        *low
                    } else if above.is_gt() {
                        *high
                    } else {
                        *value
                    }
                }
                _ => Null,
            },
        );
    }
    if matches!(op, 4 | 5) {
        let values = match args {
            [List(range)] => v.list(*range)?,
            [_] => &[],
            other => other,
        };
        let mut best = Null;
        for &item in values {
            if item == Null {
                continue;
            }
            if best == Null {
                best = item;
                continue;
            }
            let order = compare(item, best)?;
            if order
                == Some(if op == 4 {
                    Ordering::Less
                } else {
                    Ordering::Greater
                })
            {
                best = item;
            }
        }
        return Ok(best);
    }
    if op == 11
        && let Record(id) = a
    {
        let key = super::text::text(v, b)?;
        for &name in v.record(id)?.0 {
            let name = v.string(name)?;
            if forms.same(name, &key) {
                return Ok(Bool(true));
            }
        }
        return Ok(Bool(false));
    }
    if op == 68 {
        let mut fields = BTreeMap::new();
        for &val in args {
            if val == Null {
                continue;
            }
            let Record(id) = val else { return Ok(Null) };
            let (keys, values) = v.record(id)?;
            if keys.len() > 256 {
                return Ok(Null);
            }
            for (&key, &value) in keys.iter().zip(values) {
                let field = fields
                    .entry(forms.spelling(v.string(key)?))
                    .or_insert((key, value));
                field.1 = value;
            }
            if fields.len() > 256 {
                return Ok(Null);
            }
        }
        let (keys, values): (Vec<_>, Vec<_>) = fields.into_values().unzip();
        let result = arena.record_ordered(constants, &keys, &values)?;
        return admit(Values { constants, arena }, result);
    }
    let List(range) = a else {
        return Ok(match op {
            73 | 22 => a,
            11 => Bool(false),
            _ => Null,
        });
    };
    let items = v.list(range)?;
    Ok(match op {
        19 => {
            let field = if args.len() > 1 {
                Some(v.text(b)?)
            } else {
                None
            };
            if let Some(ordered) = sort(forms, v, items, field.as_deref())? {
                arena.list(&ordered)?
            } else {
                a
            }
        }
        41 if items.len() < (1 << 20) && items.iter().all(|v| matches!(v, Int(_))) => {
            if let Some(ordered) = unique_integers(items) {
                arena.list(&ordered)?
            } else {
                a
            }
        }
        41 => {
            if admit(v, a)? == Null {
                return Ok(Null);
            }
            let ordered = unique(forms, v, items)?;
            if ordered.len() == items.len() {
                a
            } else {
                arena.list(&ordered)?
            }
        }
        42 => {
            let List(right) = b else { return Ok(Null) };
            let count = items.len().min(v.list(right)?.len());
            if items.len() > COLLECTION_LIMIT || v.list(right)?.len() > COLLECTION_LIMIT {
                return Ok(Null);
            }
            let mut output = Vec::with_capacity(count);
            let mut budget: usize = (1 << 20) - 1;
            for i in 0..count {
                let v = Values { constants, arena };
                let pair = [v.list(range)?[i], v.list(right)?[i]];
                let Some(left) = budget.checked_sub(1usize) else {
                    return Ok(Null);
                };
                budget = left;
                for &item in &pair {
                    if !consume(v, item, &mut budget, 30)? {
                        return Ok(Null);
                    }
                }
                output.push(arena.list(&pair)?);
            }
            arena.list(&output)?
        }
        43 => {
            let Some(size) = v.integer(b).filter(|&s| s > 0) else {
                return Ok(Null);
            };
            if items.len() > COLLECTION_LIMIT {
                return Ok(Null);
            }
            let mut chunks = Vec::new();
            for start in (0..items.len()).step_by((size as usize).min(COLLECTION_LIMIT)) {
                let n = (size as usize).min(items.len() - start);
                chunks.push(List(TableRange {
                    start: range.start + start as u32,
                    count: n as u32,
                }));
            }
            let result = arena.list(&chunks)?;
            admit(Values { constants, arena }, result)?
        }
        73 => {
            let Some(index) = v
                .integer(b)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&i| i < items.len())
            else {
                return Ok(a);
            };
            if index == 0 || index + 1 == items.len() {
                List(TableRange {
                    start: range.start + u32::from(index == 0),
                    count: range.count - 1,
                })
            } else {
                let mut output = Vec::with_capacity(items.len() - 1);
                output.extend_from_slice(&items[..index]);
                output.extend_from_slice(&items[index + 1..]);
                arena.list(&output)?
            }
        }
        11 => {
            for &item in items {
                if forms.equal(v, item, b)? {
                    return Ok(Bool(true));
                }
            }
            Bool(false)
        }
        22 => {
            let Some(&target) = args.get(2) else {
                return Ok(a);
            };
            let field = super::text::text(v, b)?;
            let mut filtered = Vec::new();
            let mut kept = 0;
            for &item in items {
                if forms.equal(v, v.lookup(item, &field)?, target)? {
                    if filtered.capacity() != 0 {
                        filtered.push(item);
                    }
                    kept += 1;
                } else if filtered.capacity() == 0 {
                    filtered.reserve(items.len());
                    filtered.extend_from_slice(&items[..kept]);
                }
            }
            if kept == items.len() {
                a
            } else {
                arena.list(&filtered)?
            }
        }
        74 => {
            let start = args
                .get(2)
                .and_then(|&v0| v.integer(v0))
                .unwrap_or(0)
                .max(0) as usize;
            for (i, &item) in items.iter().enumerate().skip(start) {
                if forms.equal(v, item, b)? {
                    return Ok(Int(i as i64));
                }
            }
            Int(-1)
        }
        _ => return Err(Error::Builtin(op)),
    })
}

pub(crate) fn finish_each(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    source: Value,
    keys: &[Value],
) -> Result<Value> {
    let forms = arena.forms.clone();
    finish_each_with_forms(
        constants,
        arena,
        op,
        source,
        keys,
        forms.as_deref().unwrap_or(&Default::default()),
    )
}

pub(crate) fn finish_each_with_forms(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    source: Value,
    keys: &[Value],
    forms: &super::canonical::Forms,
) -> Result<Value> {
    let v = Values { constants, arena };
    let items = if let List(range) = source {
        v.list(range)?
    } else {
        &[]
    };
    if items.len() != keys.len() {
        return Err(Error::InvalidReference);
    }
    if op == 3 {
        return match ordered(forms, v, items, keys, None)? {
            Some(result) => arena.list(&result),
            None if matches!(source, List(_)) => Ok(source),
            None => arena.list(&[]),
        };
    }
    if op != 12 {
        return Err(Error::Unsupported("collection operation"));
    }
    let mut groups = BTreeMap::new();
    let mut counts = Vec::new();
    let mut assignments = Vec::with_capacity(keys.len());
    for &key in keys {
        if matches!(key, Null | List(_) | Record(_)) {
            return Ok(Null);
        }
        let (name, existing) = match key {
            String(id) => (forms.spelling(v.string(id)?), Some(id)),
            Spans(id) => {
                let text = v.spans(id)?.text;
                (forms.spelling(v.string(text)?), Some(text))
            }
            _ => (Cow::Owned(v.text(key)?), None),
        };
        let next = counts.len();
        let (index, _) = *groups.entry(name).or_insert((next, existing));
        if index == next {
            counts.push(0);
        }
        counts[index] += 1;
        assignments.push(index);
    }
    let mut offsets = Vec::with_capacity(counts.len() + 1);
    offsets.push(0);
    for count in counts {
        offsets.push(offsets.last().copied().unwrap_or(0) + count)
    }
    let mut cursors = offsets.clone();
    let mut grouped = vec![Null; items.len()];
    for (&item, index) in items.iter().zip(assignments) {
        grouped[cursors[index]] = item;
        cursors[index] += 1
    }
    enum GroupName {
        Existing(crate::model::StringId),
        Generated(std::string::String),
    }
    let names: Vec<_> = groups
        .into_iter()
        .map(|(name, (i, existing))| {
            let field = match existing {
                Some(key) => GroupName::Existing(key),
                None => GroupName::Generated(name.into_owned()),
            };
            (field, i)
        })
        .collect();
    let mut field_keys = Vec::with_capacity(names.len());
    let mut field_values = Vec::with_capacity(names.len());
    for (name, i) in names {
        let key = match name {
            GroupName::Existing(id) => id,
            GroupName::Generated(text) => {
                let String(id) = arena.string(text)? else {
                    return Ok(Null);
                };
                id
            }
        };
        field_keys.push(key);
        field_values.push(arena.list(&grouped[offsets[i]..offsets[i + 1]])?);
    }
    let result = arena.record_ordered(constants, &field_keys, &field_values)?;
    admit(Values { constants, arena }, result)
}
