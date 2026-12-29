use super::frame::Writer;
use crate::{LoomBridgeAnswer, bytes};
use loom_runtime::{
    model::Value,
    session::{Input, packet},
    span_storage::{Spans, composed},
    values::Values,
};

pub(crate) fn parse(kind: u64, data: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        packet::page(data, |input| {
            if kind == 1 {
                return loom_runtime::span_storage::normalized_quote(input, |values, quote| {
                    let mut w = Writer(Vec::new());
                    w.value(values, quote, 0)?;
                    Some(w.0)
                });
            }
            let Input::List([spans, Input::Text(mode), ink, Input::Text(weight)]) = input else {
                return None;
            };
            if (mode.is_empty() || *mode == "rich")
                && matches!(ink, Input::Null)
                && let Input::List(items) = spans
                && let Some(output) = simple(items, mode)
            {
                return Some(output);
            }
            composed(*spans, mode, *ink, weight, encode)
        })?
    })
}

fn encode(values: Values<'_>, spans: Spans<'_>) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    let string = values.string(spans.text).ok()?;
    w.string(string)?;
    w.count(spans.runs.len())?;
    for run in spans.runs {
        w.u32(run.location)?;
        w.u32(run.length)?;
        let mut bits = 0u32;
        let mut slots = [Value::Null; 12];
        if let Value::Record(id) = run.attributes {
            let (keys, items) = values.record(id).ok()?;
            for (&key, &value) in keys.iter().zip(items) {
                let Some(i) = slot(values.string(key).ok()?) else {
                    continue;
                };
                if i >= 12 {
                    slots[i - 12] = value;
                }
                bits |= 1 << i;
            }
        }
        w.u32(bits)?;
        for (index, value) in slots.into_iter().enumerate() {
            if bits & (1 << (index + 12)) == 0 {
                continue;
            }
            match value {
                Value::String(id) => w.string(values.string(id).ok()?)?,
                Value::Double(n) => w.floats(&[n])?,
                Value::Record(_) if index == 11 => w.value(values, value, 0)?,
                _ => return None,
            }
        }
    }
    Some(w.0)
}

fn slot(name: &str) -> Option<usize> {
    Some(match name {
        "italic" => 0,
        "mono" => 1,
        "rounded" => 2,
        "badge" => 3,
        "block" => 4,
        "strike" => 5,
        "underline" => 6,
        "code" => 7,
        "spoiler" => 8,
        "pill" => 11,
        "weight" => 12,
        "link" => 13,
        "name" => 14,
        "emoji" => 15,
        "image" => 16,
        "style" => 17,
        "color" => 18,
        "background" => 19,
        "size" => 20,
        "kern" => 21,
        "backgroundPadding" => 22,
        "quote" => 23,
        _ => return None,
    })
}

fn simple(items: &[Input<'_>], mode: &str) -> Option<Vec<u8>> {
    use loom_runtime::span_storage::{
        inline_color, inline_marked, inline_style, rich_markdown, span_limits,
    };
    let (max_runs, max_bytes) = span_limits();
    if items.len() > max_runs {
        return None;
    }
    let mut text = String::new();
    let mut body = Writer(Vec::with_capacity(128));
    let mut count = 0usize;
    let mut at = 0u32;
    for &item in items.iter().take(max_runs) {
        let mut bits = 0u32;
        let mut color = None;
        let source = match item {
            Input::Text(s) => s,
            Input::Record(fields) => {
                let mut text = None;
                for &(key, value) in fields {
                    match (key, value) {
                        ("text", Input::Text(s)) => text = Some(s),
                        ("color", Input::Text(s)) => color = Some(inline_color(s)?),
                        (_, Input::Bool(flag)) => {
                            let i = slot(key)?;
                            if i >= 12 {
                                return None;
                            }
                            bits |= u32::from(flag) << i;
                        }
                        _ => return None,
                    }
                }
                text?
            }
            _ => return None,
        };
        if source.is_empty() || source.len() > max_bytes {
            return None;
        }
        let mut emit = |length: u32, style: u8, link: Option<&str>| -> Option<()> {
            if length == 0 {
                return Some(());
            }
            let (bold, italic, strike, spoiler, code) = inline_style(style);
            let flags = bits
                | u32::from(italic)
                | u32::from(strike) << 5
                | u32::from(spoiler) << 8
                | u32::from(code) << 1
                | u32::from(code) << 7
                | u32::from(code) << 19
                | u32::from(bold) << 12
                | u32::from(link.is_some()) << 13
                | u32::from(color.is_some()) << 18;
            body.u32(at)?;
            body.u32(length)?;
            body.u32(flags)?;
            if bold {
                body.string("bold")?;
            }
            if let Some(link) = link {
                body.string(link)?;
            }
            if let Some(color) = color {
                body.string(color)?;
            }
            if code {
                body.string("secondary@0.12")?;
            }
            count += 1;
            at = at.checked_add(length)?;
            Some(())
        };
        if mode == "rich" && inline_marked(source) {
            let parsed = rich_markdown(source).ok()?;
            for (range, style, link) in parsed.runs() {
                emit(
                    range.end - range.start,
                    style,
                    link.map(|i| parsed.links[i as usize].as_str()),
                )?;
            }
            text.push_str(&parsed.text);
        } else {
            emit(source.encode_utf16().count() as u32, 0, None)?;
            text.push_str(source);
        }
        if text.len() > max_bytes {
            return None;
        }
    }
    let mut out = Writer(Vec::with_capacity(text.len() + body.0.len() + 8));
    out.string(&text)?;
    out.count(count)?;
    out.0.extend_from_slice(&body.0);
    Some(out.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Input::{Bool, List, Null, Record, Text};

    #[test]
    fn direct_and_stored_styles_agree_on_inline_attributes() {
        for source in [
            "🙂**a**",
            "Hello **world** and [a link](https://example.org) ",
            "Some `code`",
            "||hidden||",
            "~~text~~",
        ] {
            let first = [
                ("text", Text(source)),
                ("color", Text("text")),
                ("italic", Bool(true)),
            ];
            let second = [("text", Text("more ~~here~~")), ("underline", Bool(true))];
            let spans = [Record(&first), Record(&second)];
            for mode in ["", "rich"] {
                let full = composed(List(&spans), mode, Null, "", encode).unwrap();
                let direct = simple(&spans, mode).unwrap();
                assert_eq!(direct, full, "{source:?} in {mode:?}");
            }
        }
    }

    #[test]
    fn direct_styles_refuse_more_than_the_run_limit_instead_of_truncating() {
        let fields = [("text", Text("x"))];
        let (max_runs, _) = loom_runtime::span_storage::span_limits();
        let items: Vec<_> = (0..=max_runs).map(|_| Record(&fields)).collect();
        assert!(simple(&items, "").is_none());
    }
}
