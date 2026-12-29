use crate::binary::Constants;
use crate::host::{PureHost, TextCluster, TextFacts, TextFont, TextQuery, TextRow};
use crate::model::Value;
use crate::session::Input::{self, Bool, Double, Int, List, Null, Record, Text};
use crate::values::{Arena, Error, Result, Values};

const MOST_SPANS: usize = 512;
const MOST_UNITS: usize = 16_384;
const MOST_CLUSTERS: usize = 4096;
const MOST_INK_UNITS: usize = 1024;
const MOST_INK_SCALE: f64 = 16.;
const CONTAINER_PADDING: f64 = 5.;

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

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TextLimits {
    clusters: usize,
    lines: usize,
    ink: usize,
    spans: usize,
    padding: f64,
}

pub const LIMITS: TextLimits = TextLimits {
    clusters: MOST_CLUSTERS,
    lines: MOST_UNITS,
    ink: MOST_INK_UNITS,
    spans: MOST_SPANS,
    padding: CONTAINER_PADDING,
};

#[inline]
pub fn positive_width(raw: f64) -> Option<f64> {
    (raw.is_finite() && raw > 0.).then_some(raw)
}

#[inline]
pub fn line_limit(raw: i64) -> i64 {
    raw.max(0)
}

#[inline]
pub fn ink_scale(scale: f64) -> Option<f64> {
    (scale > 0. && scale <= MOST_INK_SCALE).then_some(scale)
}

#[inline]
pub fn container_room(width: f64) -> f64 {
    (width - CONTAINER_PADDING * 2.).max(1.)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct InkBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[inline]
pub fn outline(x: f64, y: f64, width: f64, height: f64, scale: f64) -> InkBounds {
    let margin = 2. / scale;
    InkBounds {
        x: ((x - margin) * scale).floor() / scale,
        y: ((y - margin) * scale).floor() / scale,
        width: ((width + margin * 2.) * scale + 1.).ceil() / scale,
        height: ((height + margin * 2.) * scale + 1.).ceil() / scale,
    }
}

fn width(v: Values<'_>, value: Option<&Value>) -> f64 {
    value.and_then(|&value| v.double(value)).and_then(positive_width).unwrap_or(f64::INFINITY)
}

fn limit(v: Values<'_>, value: Option<&Value>) -> i64 {
    line_limit(value.and_then(|&n| v.integer(n)).unwrap_or(0))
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
    matches!(name, "text.lines" | "text.clusters" | "text.ink") || needs_font(name)
}

fn needs_font(name: &str) -> bool {
    matches!(name, "text.font" | "text.containerSize" | "text.frames")
}

fn answer_of_font(
    c: &Constants<'_>,
    a: &mut Arena,
    host: &dyn PureHost,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>> {
    let v = Values {
        constants: c,
        arena: a,
    };
    let mut query = query(v, name, args);
    let mut container = f64::INFINITY;
    if name == "text.font" {
        (query.text, query.font) = (Value::Null, query.text);
    } else {
        let text = match source(v, args) {
            Err(Error::Limit(_)) => return Ok(Some(Value::Null)),
            text => text?,
        };
        let is_long = super::text::utf16_count(&text) > MOST_UNITS;
        if is_long || has_too_many_spans(v, args)? {
            return Ok(Some(Value::Null));
        }
        if name == "text.containerSize" {
            let text = text.replace("\r\n", "\n");
            let has_empty_row = text.split(['\n', '\r', '\u{2028}', '\u{2029}']).any(str::is_empty);
            container = query.max_width.max(if has_empty_row { CONTAINER_PADDING * 2. } else { 0. });
            query.max_width = container_room(query.max_width);
        } else if text.is_empty() {
            return Ok(host.text_facts(&query).map(|_| a.empty_list()));
        }
    }
    match host.text_facts(&query) {
        Some(TextFacts::Size([width, height], _)) if name == "text.containerSize" => {
            let size = [(width + CONTAINER_PADDING * 2.).min(container), height].map(Value::Double);
            a.list(&size).map(Some)
        }
        Some(facts) => records(c, a, &facts).map(Some),
        None => Ok(None),
    }
}

fn answer_of_ink(
    c: &Constants<'_>,
    a: &mut Arena,
    host: &dyn PureHost,
    args: &[Value],
) -> Result<Option<Value>> {
    let at = |index: usize| args.get(index).copied().unwrap_or(Value::Null);
    let (text, mut font, scale) = (at(0), at(1), at(2));
    let v = Values {
        constants: c,
        arena: a,
    };
    let Value::String(id) = text else {
        return Ok(Some(Value::Null));
    };
    let units = super::text::utf16_count(v.string(id)?);
    if units == 0 || units > MOST_INK_UNITS {
        return Ok(Some(Value::Null));
    }
    let is_mask = scale != Value::Null;
    let scale = v.double(scale).and_then(ink_scale);
    if is_mask && let Value::Record(id) = font {
        let (keys, fields) = v.record(id)?;
        if let Some(place) = keys.iter().position(|&key| v.string(key) == Ok("kern")) {
            let (keys, mut fields) = (keys.to_vec(), fields.to_vec());
            fields[place] = Value::Null;
            font = a.record(c, &keys, &fields)?;
        }
    }
    let v = Values {
        constants: c,
        arena: a,
    };
    let Some(TextFacts::Rows(rows)) = host.text_facts(&query(v, "text.lines", &[text, font]))
    else {
        return Ok(None);
    };
    let Some((mut ink, width)) = rows.first().and_then(|row| Some((row.ink?, row.width))) else {
        return Ok(Some(Value::Null));
    };
    if is_mask {
        let Some(scale) = scale else {
            return Ok(Some(Value::Null));
        };
        let [x, y, ink_width, ink_height] = ink;
        let bounds = outline(x - width / 2., y, ink_width, ink_height, scale);
        ink = [bounds.x, bounds.y, bounds.width, bounds.height];
    }
    if !ink.iter().all(|side| side.is_finite()) || ink[2] <= 0. || ink[3] <= 0. {
        return Ok(Some(Value::Null));
    }
    a.list(&ink.map(Value::Double)).map(Some)
}

fn has_too_many_spans(v: Values<'_>, args: &[Value]) -> Result<bool> {
    Ok(matches!(args.first(), Some(&Value::List(items)) if v.list(items)?.len() > MOST_SPANS))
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
    if name == "text.ink" {
        return answer_of_ink(c, a, host, args);
    }
    if needs_font(name) {
        return answer_of_font(c, a, host, name, args);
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
    if has_too_many_spans(v, args)? {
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
        TextFacts::Frames(frames) => {
            let records: Vec<_> = frames
                .iter()
                .map(|frame| {
                    [
                        ("height", Double(frame.height)),
                        ("rtl", Bool(frame.is_right_to_left)),
                        ("width", Double(frame.width.ceil())),
                        ("y", Double(frame.y)),
                    ]
                })
                .collect();
            list(c, a, records.iter().map(|fields| Record(fields)))
        }
        &TextFacts::Font(TextFont {
            ascent,
            descent,
            cap_height,
            x_height,
        }) => {
            let fields = [
                ("ascender", Double(ascent)),
                ("capHeight", Double(cap_height)),
                ("descender", Double(-descent)),
                ("leading", Double(0.)),
                ("xHeight", Double(x_height)),
            ];
            Record(&fields).value(c, a)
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
    let mut paragraph_rtl = None;
    for (line, &row) in rows.iter().take(limit).enumerate() {
        let base_rtl = *paragraph_rtl.get_or_insert_with(|| paragraph_direction(rows, line));
        let is_cut = line + 1 == limit && limit < rows.len();
        let mut pieces = Vec::new();
        let mut end = 0.;
        for text in loom_strings::characters(row) {
            let width = measure(text)[0];
            if is_cut && (text == "\n" || end + width + dots > room) {
                break;
            }
            let run = runs.partition_point(|&(end, _)| end <= at);
            let size = runs.get(run).map_or(base, |&(_, size)| size);
            pieces.push(Piece {
                text,
                index: Some(index),
                size,
                width,
            });
            end += width;
            (at, index) = (at + text.len(), index + super::text::utf16_count(text));
        }
        if is_cut {
            pieces.push(Piece {
                text: "…",
                index: None,
                size: base,
                width: dots,
            });
        }
        let has_rtl = base_rtl || super::text::contains_right_to_left(row);
        let (order, levels) = visual_order(&pieces, base_rtl, has_rtl);
        let mut x = 0.;
        for (glyph, &pos) in order.iter().enumerate() {
            let piece = &pieces[pos];
            let right = x + piece.width;
            let is_emoji = super::emoji::without_native(piece.text).is_some_and(|rest| rest.is_empty());
            found.push(TextCluster {
                text: piece.text.to_owned(),
                index: piece.index,
                line,
                edges: [x, right],
                is_backwards: levels[pos] % 2 == 1,
                top: line as f64 * height,
                baseline: (line + 1) as f64 * height,
                ascent: height,
                descent: 0.,
                font: if is_emoji { "ColorEmoji" } else { "" }.to_owned(),
                size: piece.size,
                glyphs: 1,
                glyph_index: glyph,
            });
            x = right;
        }
        if ends_paragraph(row) {
            paragraph_rtl = None;
        }
    }
    found
}

struct Piece<'a> {
    text: &'a str,
    index: Option<usize>,
    size: f64,
    width: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bidi {
    L,
    R,
    En,
    An,
    Ws,
    Other,
}

fn ends_paragraph(row: &str) -> bool {
    row.ends_with(['\n', '\r', '\u{2029}'])
}

fn paragraph_direction(rows: &[&str], from: usize) -> bool {
    for &row in &rows[from..] {
        if let Some(rtl) = super::text::strong_direction(row) {
            return rtl;
        }
        if ends_paragraph(row) {
            break;
        }
    }
    false
}

fn bidi_class(text: &str) -> Bidi {
    for c in text.chars() {
        if c == '\u{200e}' {
            return Bidi::L;
        }
        if matches!(c, '\u{200f}' | '\u{061c}') {
            return Bidi::R;
        }
        if c.is_ascii_digit() || ('\u{06f0}'..='\u{06f9}').contains(&c) {
            return Bidi::En;
        }
        if ('\u{0660}'..='\u{0669}').contains(&c) {
            return Bidi::An;
        }
        if c.is_ascii_alphabetic() {
            return Bidi::L;
        }
        if let Some(rtl) = super::text::strong_direction(c.encode_utf8(&mut [0; 4])) {
            return if rtl { Bidi::R } else { Bidi::L };
        }
    }
    if text.chars().all(char::is_whitespace) {
        Bidi::Ws
    } else {
        Bidi::Other
    }
}

fn is_number_separator(text: &str) -> bool {
    matches!(text, "." | "," | ":" | "/" | "+" | "-")
}

fn visual_order(pieces: &[Piece<'_>], base_rtl: bool, has_rtl: bool) -> (Vec<usize>, Vec<u8>) {
    let n = pieces.len();
    if !has_rtl || n == 0 {
        return ((0..n).collect(), vec![0; n]);
    }
    let base_dir = if base_rtl { Bidi::R } else { Bidi::L };
    let base_level = u8::from(base_rtl);
    let mut classes: Vec<Bidi> = pieces.iter().map(|piece| bidi_class(piece.text)).collect();
    for i in 1..n.saturating_sub(1) {
        if !is_number_separator(pieces[i].text) {
            continue;
        }
        if classes[i - 1] == Bidi::En && classes[i + 1] == Bidi::En {
            classes[i] = Bidi::En;
        } else if classes[i - 1] == Bidi::An
            && classes[i + 1] == Bidi::An
            && matches!(pieces[i].text, "." | ",")
        {
            classes[i] = Bidi::An;
        }
    }
    let mut prev_strong = base_dir;
    for class in &mut classes {
        match *class {
            Bidi::L | Bidi::R => prev_strong = *class,
            Bidi::En if prev_strong == Bidi::L => *class = Bidi::L,
            _ => {}
        }
    }
    let strong_for_neutral = |class| match class {
        Bidi::L => Bidi::L,
        _ => Bidi::R,
    };
    let mut i = 0;
    while i < n {
        if matches!(classes[i], Bidi::L | Bidi::R | Bidi::En | Bidi::An) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && !matches!(classes[i], Bidi::L | Bidi::R | Bidi::En | Bidi::An) {
            i += 1;
        }
        let before = if start == 0 {
            base_dir
        } else {
            strong_for_neutral(classes[start - 1])
        };
        let after = if i == n {
            base_dir
        } else {
            strong_for_neutral(classes[i])
        };
        let resolved = if before == after { before } else { base_dir };
        classes[start..i].fill(resolved);
    }
    let mut levels: Vec<u8> = classes
        .into_iter()
        .map(|class| match (base_rtl, class) {
            (false, Bidi::L) => 0,
            (false, Bidi::R) => 1,
            (false, Bidi::En | Bidi::An) => 2,
            (true, Bidi::R) => 1,
            (true, Bidi::L | Bidi::En | Bidi::An) => 2,
            _ => base_level,
        })
        .collect();
    for i in (0..n).rev() {
        if pieces[i].index.is_none() || pieces[i].text.chars().all(char::is_whitespace) {
            levels[i] = base_level;
        } else {
            break;
        }
    }
    let mut order = vec![0; n];
    crate::layout::text::visual_order(&levels, &mut order);
    (order, levels)
}

fn list<'a>(
    c: &Constants<'_>,
    a: &mut Arena,
    items: impl Iterator<Item = Input<'a>>,
) -> Result<Value> {
    List(&items.collect::<Vec<_>>()).value(c, a)
}

#[cfg(test)]
mod tests {
    use super::clusters;
    use crate::host::TextCluster;

    fn run(rows: &[&str], limit: usize, room: f64) -> Vec<TextCluster> {
        let measure = |part: &str| [part.chars().count() as f64 * 7., 16.];
        clusters(rows, limit, room, (13., Vec::new()), measure)
    }

    fn summary(items: &[TextCluster]) -> Vec<(&str, Option<usize>, bool, [f64; 2], usize)> {
        items
            .iter()
            .map(|c| (c.text.as_str(), c.index, c.is_backwards, c.edges, c.glyph_index))
            .collect()
    }

    fn reads_rtl(text: &str) -> bool {
        let dotted = format!("{text}.");
        run(&[&dotted], 1, f64::INFINITY)
            .first()
            .and_then(|c| c.index)
            .is_some_and(|index| index > 0)
    }

    #[test]
    fn mixed_bidi_paragraphs_keep_paragraph_direction() {
        assert!(reads_rtl("بيت hello"));
        assert!(!reads_rtl("hello بيت"));
        assert!(!reads_rtl(".NET"));
        assert!(!reads_rtl(""));
        assert!(reads_rtl("بيت"));
        assert!(!reads_rtl("\u{200e}بيت"));
        assert!(reads_rtl("\u{200f}hello"));
    }

    #[test]
    fn rtl_paragraph_orders_clusters_visually_with_backwards_flags() {
        let items = run(&["بيت hello."], 1, f64::INFINITY);
        let texts: Vec<_> = items.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec![".", "h", "e", "l", "l", "o", " ", "ت", "ي", "ب"]);
        assert_eq!(items[0].index, Some(9));
        assert!(items[0].is_backwards);
        assert_eq!(items[1].index, Some(4));
        assert!(!items[1].is_backwards);
        assert_eq!(items[7].index, Some(2));
        assert!(items[7].is_backwards);
        assert_eq!(items[9].index, Some(0));
        assert!(items[9].is_backwards);
        for (i, c) in items.iter().enumerate() {
            assert_eq!(c.glyph_index, i);
            assert_eq!(c.edges, [i as f64 * 7., (i + 1) as f64 * 7.]);
        }
    }

    #[test]
    fn ltr_paragraph_keeps_embedded_rtl_run_reversed_in_place() {
        let items = run(&["hello بيت."], 1, f64::INFINITY);
        let texts: Vec<_> = items.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec!["h", "e", "l", "l", "o", " ", "ت", "ي", "ب", "."]);
        assert_eq!(items[0].index, Some(0));
        assert!(!items[0].is_backwards);
        assert_eq!(items[6].index, Some(8));
        assert!(items[6].is_backwards);
        assert_eq!(items[8].index, Some(6));
        assert!(items[8].is_backwards);
        assert_eq!(items[9].index, Some(9));
        assert!(!items[9].is_backwards);
    }

    #[test]
    fn digits_and_number_separators_stay_left_to_right_in_rtl() {
        let items = run(&["بيت 12:30."], 1, f64::INFINITY);
        let texts: Vec<_> = items.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec![".", "1", "2", ":", "3", "0", " ", "ت", "ي", "ب"]);
        assert!(!items[1].is_backwards);
        assert!(!items[3].is_backwards);

        let mixed = run(&["بيت hello 12:30."], 1, f64::INFINITY);
        let mixed_texts: Vec<_> = mixed.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            mixed_texts,
            vec![".", "h", "e", "l", "l", "o", " ", "1", "2", ":", "3", "0", " ", "ت", "ي", "ب"]
        );
    }

    #[test]
    fn wrapped_lines_inherit_paragraph_direction_and_reset_on_newline() {
        let wrapped = run(&["بيت hello ", "hello."], 2, f64::INFINITY);
        let line0: Vec<_> = wrapped.iter().filter(|c| c.line == 0).map(|c| c.text.as_str()).collect();
        let line1: Vec<_> = wrapped.iter().filter(|c| c.line == 1).map(|c| c.text.as_str()).collect();
        assert_eq!(line0, vec![" ", "h", "e", "l", "l", "o", " ", "ت", "ي", "ب"]);
        assert_eq!(line1, vec![".", "h", "e", "l", "l", "o"]);

        let separated = run(&["بيت\n", "hello."], 2, f64::INFINITY);
        let first_line: Vec<_> = separated.iter().filter(|c| c.line == 0).map(|c| c.text.as_str()).collect();
        let second_line: Vec<_> = separated.iter().filter(|c| c.line == 1).map(|c| c.text.as_str()).collect();
        assert_eq!(first_line, vec!["\n", "ت", "ي", "ب"]);
        assert_eq!(second_line, vec!["h", "e", "l", "l", "o", "."]);
    }

    #[test]
    fn truncated_rtl_line_places_ellipsis_on_visual_left() {
        let items = run(&["بيت hello", "more"], 1, 56.);
        let got = summary(&items);
        assert_eq!(got[0], ("…", None, true, [0., 7.], 0));
        assert_eq!(got[1].0, "h");
        assert_eq!(got[2].0, "e");
        assert_eq!(got[3].0, "l");
        assert_eq!(got.last().unwrap().0, "ب");
    }

    #[test]
    fn empty_and_single_cluster_inputs_behave_cleanly() {
        assert!(run(&[], 1, f64::INFINITY).is_empty());
        assert!(run(&[""], 1, f64::INFINITY).is_empty());
        let single = run(&["ب"], 1, f64::INFINITY);
        assert_eq!(summary(&single), vec![("ب", Some(0), true, [0., 7.], 0)]);
    }
}
