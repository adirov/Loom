use crate::binary::Constants;
use crate::host::PureHost;
use crate::model::Value;
use crate::session::Input::{self, Bool, Double, Int, List, Null, Record, Text};
use crate::values::{Arena, Result, Values};

const MOST_SPANS: usize = 512;
const MOST_UNITS: usize = 16_384;
const MOST_CLUSTERS: usize = 4096;

pub(crate) fn source(v: Values<'_>, args: &[Value]) -> Result<String> {
    let first = args.first().copied().unwrap_or(Value::Null);
    if let Value::List(_) | Value::Spans(_) = first {
        return crate::layout::page::plain_text(v, first);
    }
    let style = match args.get(1) {
        Some(&font @ Value::Record(_)) => v.lookup(font, "markdown")?,
        _ => Value::Null,
    };
    v.with_markdown_runs(style, v.text(first)?, Value::Null, |text, _, _| text)
}

pub(crate) fn width(v: Values<'_>, value: Option<&Value>) -> f64 {
    value
        .and_then(|&value| v.double(value))
        .filter(|w| w.is_finite() && *w > 0.)
        .unwrap_or(f64::INFINITY)
}

pub(crate) fn limit(v: Values<'_>, value: Option<&Value>) -> i64 {
    value.and_then(|&n| v.integer(n)).unwrap_or(0).max(0)
}

fn size(v: Values<'_>, font: Value) -> Result<Option<f64>> {
    Ok(match font {
        Value::Record(_) => v.double(v.lookup(font, "size")?),
        Value::Int(_) | Value::Double(_) => v.double(font),
        _ => None,
    })
}

fn sizes(v: Values<'_>, args: &[Value]) -> Result<(f64, Vec<(usize, f64)>)> {
    let base = args.get(1).copied().unwrap_or(Value::Null);
    let base = size(v, base)?.unwrap_or(13.);
    let mut runs = Vec::new();
    if let Some(&Value::List(items)) = args.first() {
        let mut end = 0;
        for &item in v.list(items)? {
            let (mut text, mut own) = (item, None);
            if let Value::Record(_) = item {
                text = v.lookup(item, "text")?;
                own = size(v, v.lookup(item, "font")?)?.or(size(v, item)?);
            }
            end += v.text(text)?.len();
            runs.push((end, own.unwrap_or(base)));
        }
    }
    Ok((base, runs))
}

pub(crate) fn answers(name: &str) -> bool {
    matches!(name, "text.lines" | "text.clusters")
}

pub(crate) fn answer(
    c: &Constants<'_>,
    a: &mut Arena,
    host: &dyn PureHost,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>> {
    if !answers(name) {
        return Ok(None);
    }
    let v = Values {
        constants: c,
        arena: a,
    };
    let text = source(v, args)?;
    let room = width(v, args.get(2));
    let Some(ends) = host.text_rows(&text, room) else {
        return Ok(None);
    };
    if matches!(args.first(), Some(&Value::List(items)) if v.list(items)?.len() > MOST_SPANS) {
        return Ok(Some(Value::Null));
    }
    if text.is_empty() {
        return Ok(Some(a.empty_list()));
    }
    let mut start = 0;
    let rows: Vec<_> = ends
        .into_iter()
        .map(|end| &text[std::mem::replace(&mut start, end)..end])
        .collect();
    let measure = |part: &str| {
        host.text_size(part, f64::INFINITY, 0)
            .map_or([0.; 2], |(size, _)| size)
    };
    if name == "text.lines" {
        return lines(c, a, &rows, measure).map(Some);
    }
    let limit = limit(v, args.get(3)) as usize;
    let sizes = sizes(v, args)?;
    let limit = if limit == 0 { rows.len() } else { limit };
    clusters(c, a, &rows, limit, room, sizes, measure).map(Some)
}

fn lines(
    c: &Constants<'_>,
    a: &mut Arena,
    rows: &[&str],
    measure: impl Fn(&str) -> [f64; 2],
) -> Result<Value> {
    if rows
        .iter()
        .map(|row| super::text::utf16_count(row))
        .sum::<usize>()
        > MOST_UNITS
    {
        return Ok(Value::Null);
    }
    let height = measure(" ")[1];
    let inks: Vec<_> = rows
        .iter()
        .map(|row| {
            let (ink, blank) = (row.trim(), row.len() - row.trim_start().len());
            let frame = [measure(&row[..blank])[0], -height, measure(ink)[0], height];
            (!ink.is_empty()).then_some(frame.map(Double))
        })
        .collect();
    let mut index = 0;
    let records: Vec<_> = rows
        .iter()
        .zip(&inks)
        .map(|(&row, ink)| {
            let length = super::text::utf16_count(row) as i64;
            index += length;
            [
                ("baseline", Double(height)),
                ("index", Int(index - length)),
                ("ink", ink.as_ref().map_or(Null, |ink| List(ink))),
                ("length", Int(length)),
                ("text", Text(row)),
                ("width", Double(measure(row)[0])),
            ]
        })
        .collect();
    list(c, a, records.iter().map(|fields| Record(fields)))
}

fn clusters(
    c: &Constants<'_>,
    a: &mut Arena,
    rows: &[&str],
    limit: usize,
    room: f64,
    (base, runs): (f64, Vec<(usize, f64)>),
    measure: impl Fn(&str) -> [f64; 2],
) -> Result<Value> {
    let (height, dots) = (measure(" ")[1], measure("…")[0]);
    let mut records = Vec::new();
    let (mut index, mut at) = (0, 0);
    for (line, row) in rows.iter().take(limit).enumerate() {
        let is_cut = line + 1 == limit && limit < rows.len();
        let (mut x, mut glyph) = (0., 0);
        let mut add = |text, index, length, size| {
            let width = measure(text)[0];
            let is_emoji = super::emoji::without_native(text).is_some_and(|rest| rest.is_empty());
            records.push([
                ("baseline", Double((line + 1) as f64 * height)),
                ("caret", Double(x)),
                ("caretEnd", Double(x + width)),
                ("font", Text(if is_emoji { "ColorEmoji" } else { "" })),
                ("glyphIndex", Int(glyph)),
                ("glyphs", Int(1)),
                ("index", Int(index)),
                ("length", Int(length)),
                ("line", Int(line as i64)),
                ("lineAscent", Double(height)),
                ("lineDescent", Double(0.)),
                ("size", Double(size)),
                ("text", Text(text)),
                ("top", Double(line as f64 * height)),
                ("truncation", Bool(length == 0)),
                ("width", Double(width)),
                ("x", Double(x)),
            ]);
            (x, glyph) = (x + width, glyph + 1);
            x
        };
        let mut end = 0.;
        for text in loom_strings::characters(row) {
            if is_cut && (text == "\n" || end + measure(text)[0] + dots > room) {
                break;
            }
            let run = runs.partition_point(|&(end, _)| end <= at);
            let size = runs.get(run).map_or(base, |&(_, size)| size);
            let length = super::text::utf16_count(text) as i64;
            end = add(text, index, length, size);
            (at, index) = (at + text.len(), index + length);
        }
        if is_cut {
            add("…", -1, 0, base);
        }
    }
    if records.len() > MOST_CLUSTERS {
        return Ok(Value::Null);
    }
    list(c, a, records.iter().map(|fields| Record(fields)))
}

fn list<'a>(
    c: &Constants<'_>,
    a: &mut Arena,
    items: impl Iterator<Item = Input<'a>>,
) -> Result<Value> {
    List(&items.collect::<Vec<_>>()).value(c, a)
}
