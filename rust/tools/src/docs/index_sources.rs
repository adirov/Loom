use super::{heading, lines, pages, search::Section, names};
use std::collections::HashSet;

pub fn slug(text: &str) -> String {
    let lower = text.to_lowercase();
    let mut chars = lower.chars().peekable();
    let mut out = String::new();
    let mut dash = false;
    while let Some(c) = chars.next() {
        if c.is_alphanumeric()
            || c == '_'
            || (c == '.'
                && !dash
                && !out.is_empty()
                && chars.peek().is_some_and(|c| c.is_alphanumeric()))
        {
            if dash && !out.is_empty() {
                out.push('-')
            }
            out.push(c);
            dash = false;
        } else {
            dash = true
        }
    }
    if out.is_empty() {
        "section".into()
    } else {
        out
    }
}

pub fn clipped(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.into();
    }
    let mut used = 0;
    lines(text)
        .take_while(|l| {
            used += l.len() + 1;
            used <= limit
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn chunks(text: &str, limit: usize) -> Vec<String> {
    if text.len() <= limit {
        return vec![text.into()];
    }
    let mut out = Vec::new();
    let mut current = Vec::new();
    let mut paragraph = Vec::new();
    let mut fence = false;
    let mut size = 0;
    let mut flush = |paragraph: &mut Vec<&str>| {
        let length = paragraph.iter().map(|s| s.len() + 1).sum::<usize>();
        if size + length > limit && !current.is_empty() {
            out.push(current.join("\n").trim().to_owned());
            current.clear();
            size = 0
        }
        current.extend(paragraph.drain(..).map(str::to_owned));
        size += length;
    };
    for line in lines(text) {
        if line.starts_with("```") {
            fence = !fence
        }
        paragraph.push(line);
        if !fence && line.trim().is_empty() {
            flush(&mut paragraph)
        }
    }
    flush(&mut paragraph);
    if !current.is_empty() {
        out.push(current.join("\n").trim().into())
    }
    out.into_iter()
        .flat_map(|chunk| {
            if chunk.len() > 2 * limit {
                pages(&chunk, limit)
            } else {
                vec![chunk]
            }
        })
        .collect()
}

pub fn markdown(
    source: &str,
    base: &str,
    topic: &str,
    kind: &str,
    limit: usize,
    prior: f64,
) -> Vec<Section> {
    let mut blocks = vec![("", "", Vec::new())];
    let mut fence = false;
    let mut parent = "";
    let mut title = topic;
    for line in lines(source) {
        if line.starts_with("```") {
            fence = !fence
        }
        if !fence && let Some((level, name)) = heading(line) {
            let name = name.trim();
            if level == 1 {
                title = name;
                blocks[0].2.push(line);
                continue;
            }
            if level <= 3 {
                if level == 2 {
                    parent = name
                }
                blocks.push((name, if level == 2 { "" } else { parent }, vec![line]));
                continue;
            }
        }
        blocks.last_mut().unwrap().2.push(line);
    }
    let mut used = HashSet::new();
    let mut sections = Vec::new();
    for (head, parent, body) in blocks {
        let body = body.join("\n");
        let body = body.trim();
        if body.chars().count()
            <= if head.is_empty() {
                0
            } else {
                head.chars().count() + 6
            }
        {
            continue;
        }
        let prefix = if head.is_empty() {
            base.into()
        } else {
            format!("{base}/{}", slug(&head.replace('`', "")))
        };
        let mut id = prefix.clone();
        let mut n = 1;
        while !used.insert(id.clone()) {
            n += 1;
            id = format!("{prefix}-{n}")
        }
        let label_head = if head.is_empty() { title } else { head };
        let label = if parent.is_empty() {
            format!("{topic} › {label_head}")
        } else {
            format!("{topic} › {parent} › {label_head}")
        };
        let names = names(head).collect::<Vec<_>>().join(" ");
        for (i, text) in chunks(body, limit).into_iter().enumerate() {
            sections.push(Section {
                id: if i == 0 {
                    id.clone()
                } else {
                    format!("{id}#{}", i + 1)
                },
                title: if i == 0 {
                    label.clone()
                } else {
                    format!("{label} ({})", i + 1)
                },
                kind: kind.into(),
                names: names.clone(),
                keywords: parent.into(),
                text,
                prior,
            });
        }
    }
    sections
}
