use crate::binary::Constants;
use crate::host::{PureHost, TextCluster, TextFacts, TextQuery, TextRow};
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

pub(crate) fn query<'a>(v: Values<'a>, name: &'a str, args: &[Value]) -> TextQuery<'a> {
    let at = |index: usize| args.get(index).copied().unwrap_or(Value::Null);
    TextQuery {
        name,
        text: at(0),
        font: at(1),
        max_width: width(v, args.get(2)),
        line_limit: limit(v, args.get(3)),
        values: v,
    }
}

fn width(v: Values<'_>, value: Option<&Value>) -> f64 {
    value
        .and_then(|&value| v.double(value))
        .filter(|w| w.is_finite() && *w > 0.)
        .unwrap_or(f64::INFINITY)
}

fn limit(v: Values<'_>, value: Option<&Value>) -> i64 {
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
    let query = query(v, name, args);
    let known = host.text_facts(&query);
    let ends = match &known {
        Some(_) => Vec::new(),
        None => match host.text_rows(&text, query.max_width) {
            Some(ends) => ends,
            None => return Ok(None),
        },
    };
    if matches!(args.first(), Some(&Value::List(items)) if v.list(items)?.len() > MOST_SPANS) {
        return Ok(Some(Value::Null));
    }
    if text.is_empty() {
        return Ok(Some(a.empty_list()));
    }
    let facts = match known {
        Some(facts) => facts,
        None => {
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
                TextFacts::Rows(lines(&rows, measure))
            } else {
                let limit = match query.line_limit as usize {
                    0 => rows.len(),
                    limit => limit,
                };
                let sizes = sizes(v, args)?;
                TextFacts::Clusters(clusters(&rows, limit, query.max_width, sizes, measure))
            }
        }
    };
    records(c, a, &facts).map(Some)
}

fn records(c: &Constants<'_>, a: &mut Arena, facts: &TextFacts) -> Result<Value> {
    match facts {
        TextFacts::Rows(rows) => {
            let mut end = 0;
            let ends: Vec<_> = rows
                .iter()
                .map(|row| {
                    end += super::text::utf16_count(&row.text);
                    end
                })
                .collect();
            if end > MOST_UNITS {
                return Ok(Value::Null);
            }
            let inks: Vec<_> = rows.iter().map(|row| row.ink.map(|ink| ink.map(Double))).collect();
            let mut start = 0;
            let records: Vec<_> = rows
                .iter()
                .zip(&inks)
                .zip(ends)
                .map(|((row, ink), end)| {
                    let index = std::mem::replace(&mut start, end);
                    [
                        ("baseline", Double(row.baseline)),
                        ("index", Int(index as i64)),
                        ("ink", ink.as_ref().map_or(Null, |ink| List(ink))),
                        ("length", Int((end - index) as i64)),
                        ("text", Text(&row.text)),
                        ("width", Double(row.width)),
                    ]
                })
                .collect();
            list(c, a, records.iter().map(|fields| Record(fields)))
        }
        TextFacts::Clusters(clusters) if clusters.len() <= MOST_CLUSTERS => {
            let records: Vec<_> = clusters
                .iter()
                .map(|cluster| {
                    let [left, right] = cluster.edges;
                    let [caret, caret_end] = if cluster.is_backwards { [right, left] } else { [left, right] };
                    let length = cluster.index.map_or(0, |_| super::text::utf16_count(&cluster.text));
                    [
                        ("baseline", Double(cluster.baseline)),
                        ("caret", Double(caret)),
                        ("caretEnd", Double(caret_end)),
                        ("font", Text(&cluster.font)),
                        ("glyphIndex", Int(cluster.glyph_index as i64)),
                        ("glyphs", Int(cluster.glyphs as i64)),
                        ("index", Int(cluster.index.map_or(-1, |index| index as i64))),
                        ("length", Int(length as i64)),
                        ("line", Int(cluster.line as i64)),
                        ("lineAscent", Double(cluster.ascent)),
                        ("lineDescent", Double(cluster.descent)),
                        ("size", Double(cluster.size)),
                        ("text", Text(&cluster.text)),
                        ("top", Double(cluster.top)),
                        ("truncation", Bool(cluster.index.is_none())),
                        ("width", Double(right - left)),
                        ("x", Double(left)),
                    ]
                })
                .collect();
            list(c, a, records.iter().map(|fields| Record(fields)))
        }
        _ => Ok(Value::Null),
    }
}

fn lines(rows: &[&str], measure: impl Fn(&str) -> [f64; 2]) -> Vec<TextRow> {
    let height = measure(" ")[1];
    rows.iter()
        .map(|&row| {
            let (ink, blank) = (row.trim(), row.len() - row.trim_start().len());
            let frame = [measure(&row[..blank])[0], -height, measure(ink)[0], height];
            TextRow {
                text: row.to_owned(),
                width: measure(row)[0],
                baseline: height,
                ink: (!ink.is_empty()).then_some(frame),
            }
        })
        .collect()
}

fn clusters(
    rows: &[&str],
    limit: usize,
    room: f64,
    (base, runs): (f64, Vec<(usize, f64)>),
    measure: impl Fn(&str) -> [f64; 2],
) -> Vec<TextCluster> {
    let (height, dots) = (measure(" ")[1], measure("…")[0]);
    let mut found = Vec::new();
    let (mut index, mut at) = (0, 0);
    for (line, row) in rows.iter().take(limit).enumerate() {
        let is_cut = line + 1 == limit && limit < rows.len();
        let (mut x, mut glyph) = (0., 0);
        let mut add = |text: &str, index, size| {
            let right = x + measure(text)[0];
            let is_emoji = super::emoji::without_native(text).is_some_and(|rest| rest.is_empty());
            found.push(TextCluster {
                text: text.to_owned(),
                index,
                line,
                edges: [x, right],
                is_backwards: false,
                top: line as f64 * height,
                baseline: (line + 1) as f64 * height,
                ascent: height,
                descent: 0.,
                font: if is_emoji { "ColorEmoji" } else { "" }.to_owned(),
                size,
                glyphs: 1,
                glyph_index: glyph,
            });
            (x, glyph) = (right, glyph + 1);
            x
        };
        let mut end = 0.;
        for text in loom_strings::characters(row) {
            if is_cut && (text == "\n" || end + measure(text)[0] + dots > room) {
                break;
            }
            let run = runs.partition_point(|&(end, _)| end <= at);
            let size = runs.get(run).map_or(base, |&(_, size)| size);
            end = add(text, Some(index), size);
            (at, index) = (at + text.len(), index + super::text::utf16_count(text));
        }
        if is_cut {
            add("…", None, base);
        }
    }
    found
}

fn list<'a>(
    c: &Constants<'_>,
    a: &mut Arena,
    items: impl Iterator<Item = Input<'a>>,
) -> Result<Value> {
    List(&items.collect::<Vec<_>>()).value(c, a)
}
