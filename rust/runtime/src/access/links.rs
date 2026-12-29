use super::{AccessNode, items, key, named};
use super::actions::{last, properties};
use crate::controls::actions::answers_link;
use crate::layout::page::{PageLayout, plain_text};
use crate::layout::tree::Kind;
use crate::model::Value;
use crate::session::Session;
use crate::values::{Result, Values};
use std::ops::Range;

pub(super) struct Link {
    pub range: Range<usize>,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLink {
    pub range: Range<usize>,
    pub text: String,
    pub target: String,
    pub is_answered: bool,
}

struct Run {
    range: Range<usize>,
    attributes: Value,
}

fn runs(values: Values<'_>, spans: Value) -> Result<Vec<Run>> {
    let mut runs = Vec::new();
    match spans {
        Value::Spans(id) => {
            for run in values.spans(id)?.runs {
                let start = run.location as usize;
                runs.push(Run { range: start..start + run.length as usize, attributes: run.attributes });
            }
        }
        spans => {
            let mut at = 0;
            for &item in items(values, spans)? {
                let words = match item {
                    Value::Record(_) => named(values, item, "text")?.unwrap_or(Value::Null),
                    other => other,
                };
                let end = at + values.text(words)?.encode_utf16().count();
                runs.push(Run { range: at..end, attributes: item });
                at = end;
            }
        }
    }
    Ok(runs)
}

fn word(values: Values<'_>, record: Value, name: &str) -> Result<String> {
    named(values, record, name)?.map_or(Ok(String::new()), |value| values.text(value))
}

pub(super) fn read(values: Values<'_>, spans: Value) -> Result<Vec<Link>> {
    let is_parsed = matches!(spans, Value::Spans(_));
    let mut links: Vec<Link> = Vec::new();
    for Run { range, attributes } in runs(values, spans)? {
        let Some(target) = named(values, attributes, "link")?.filter(|target| *target != Value::Null) else { continue };
        let target = values.text(target)?;
        if range.is_empty() || target.is_empty() && !is_parsed {
            continue;
        }
        match links.last_mut() {
            Some(last) if last.range.end == range.start && last.target == target => last.range.end = range.end,
            _ => links.push(Link { range, target }),
        }
    }
    Ok(links)
}

fn headers(values: Values<'_>, spans: Value) -> Result<Vec<[String; 3]>> {
    let mut headers: Vec<[String; 3]> = Vec::new();
    for Run { range, attributes } in runs(values, spans)? {
        let Some(quote) = named(values, attributes, "quote")?.filter(|_| !range.is_empty()) else { continue };
        let header = [word(values, quote, "header")?, word(values, quote, "link")?, word(values, quote, "id")?];
        if !header[0].is_empty() && !header[1].is_empty() && headers.last() != Some(&header) {
            headers.push(header);
        }
    }
    Ok(headers)
}

pub(super) fn styled<T>(
    session: &Session<'_>,
    page: &PageLayout,
    instance: u32,
    read: impl FnOnce(String, Value, Values<'_>) -> Result<T>,
) -> Result<T> {
    let (properties, values) = (properties(session, instance)?, session.values());
    let (mut text, spans) = page.content(session, instance)?;
    let source = properties.iter().rev().find(|p| {
        p.action.is_none() && matches!(p.key, key::TEXT | key::BINDING | key::SPANS)
    });
    if spans != Value::Null && source.is_none_or(|p| p.key != key::SPANS) {
        text = plain_text(values, spans)?;
    }
    let is_text = Kind::from_code(session.instances()[instance as usize].kind) == Some(Kind::Text);
    let markdown = last(properties, key::MARKDOWN).filter(|p| is_text && p.action.is_none());
    values.with_markdown_runs(markdown.map_or(Value::Null, |p| p.value), text, spans, read)?
}

pub(crate) fn answers_pointer(session: &Session<'_>, page: &PageLayout, instance: u32) -> Result<bool> {
    styled(session, page, instance, |_, spans, values| {
        for run in runs(values, spans)? {
            for name in ["action", "spoiler", "host"] {
                if let Some(value) = named(values, run.attributes, name)? && values.truth(value)? {
                    return Ok(true);
                }
            }
        }
        Ok(!read(values, spans)?.is_empty() || !headers(values, spans)?.is_empty())
    })
}

pub fn text_links(session: &Session<'_>, page: &PageLayout, node: &AccessNode) -> Result<Vec<TextLink>> {
    let kind = Kind::from_code(session.instances()[node.instance as usize].kind);
    if kind != Some(Kind::Text) {
        return Ok(Vec::new());
    }
    Ok(linked_text(session, page, node)?.1)
}

pub(super) fn linked_text(
    session: &Session<'_>,
    page: &PageLayout,
    node: &AccessNode,
) -> Result<(String, Vec<TextLink>)> {
    let (text, headers, links) = styled(session, page, node.instance, |text, spans, values| {
        Ok((text, headers(values, spans)?, read(values, spans)?))
    })?;
    if headers.is_empty() && links.is_empty() {
        return Ok((text, Vec::new()));
    }
    let units: Vec<u16> = if links.is_empty() {
        Vec::new()
    } else {
        text.encode_utf16().collect()
    };
    let is_answered = answers_link(session, node.instance)?;
    let headers = headers.into_iter().map(|[text, target, _]| TextLink { range: 0..0, text, target, is_answered });
    let links = links.into_iter().filter_map(|Link { range, target }| {
        let text = String::from_utf16_lossy(units.get(range.clone())?);
        Some(TextLink { range, text, target, is_answered })
    });
    Ok((text, headers.chain(links).collect()))
}
