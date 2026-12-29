use super::{heading, lines, names, pages, search::Section};
use crate::{Value, language::Fields};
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

pub fn get<'a>(v: &'a Value, key: &str) -> &'a str {
    v.string(key).unwrap_or("")
}
pub fn functions(v: &Value) -> &[Value] {
    v.field("functions").as_list().unwrap_or_default()
}
pub fn entry_text(e: &Value, limit: usize) -> String {
    let summary = get(e, "summary");
    let mut out = format!("`{}`\n\n{summary}", get(e, "signature"));
    let params = e.field("parameters").as_list().unwrap_or_default();
    if !params.is_empty() {
        out.push('\n')
    }
    for p in params {
        out.push_str("\n- ");
        out.push_str(get(p, "name"));
        for (key, join) in [("type", ": "), ("default", " = "), ("summary", " — ")] {
            if let Some(s) = p.string(key) {
                out.push_str(join);
                out.push_str(s)
            }
        }
    }
    if let Some(s) = e.string("example") {
        out.push_str(&format!("\n\nExample: `{s}`"))
    }
    if let Some(s) = e.string("permission") {
        out.push_str(&format!("\n\nPermission: {s}"))
    }
    let detail = get(e, "detail");
    if !detail.is_empty() && detail != summary {
        out.push_str("\n\n");
        out.push_str(detail)
    }
    clipped(&out, limit)
}

pub fn catalog_entry(e: &Value) -> Section {
    let kind = get(e, "kind");
    let name = get(e, "name");
    Section {
        id: format!("{kind}/{name}"),
        title: format!("{}{name} {kind}", if kind == "modifier" { "." } else { "" }),
        kind: kind.into(),
        names: name.into(),
        keywords: get(e, "category").into(),
        text: entry_text(e, 4000),
        prior: 1.,
    }
}
pub fn language_pages<'a>(
    pages: impl Iterator<Item = (&'a str, &'a str)>,
    names: impl Iterator<Item = &'a str>,
) -> impl Iterator<Item = Section> {
    let covered: HashSet<_> = names.map(|name| name.trim_start_matches('.')).collect();
    pages.flat_map(move |(topic, text)| language_page(topic, text, |name| covered.contains(name)))
}

pub fn language_page(topic: &str, text: &str, covered: impl Fn(&str) -> bool) -> Vec<Section> {
    let prior = if super::lookup::SECONDARY.contains(&topic) {
        0.85
    } else {
        1.
    };
    markdown(text, topic, topic, "language", 4000, prior)
        .into_iter()
        .filter(|s| {
            s.names.is_empty() || s.id.contains('#') || !s.names.split_whitespace().all(&covered)
        })
        .collect()
}
fn function_kind(f: &Value) -> &str {
    match get(f, "kind") {
        "pure" => "value",
        kind => kind,
    }
}

pub fn libraries_reference(libraries: &[Value]) -> String {
    let mut out = String::from(include_str!("../../resources/library-intro.md"));
    for lib in libraries {
        out.push_str(&format!(
            "## {}\n\n{}\n\n| Function | Kind | Access | What it does |\n|---|---|---|---|\n",
            get(lib, "name"), get(lib, "summary"),
        ));
        for f in functions(lib) {
            let sensitive = if *f.field("sensitive") == Value::Bool(true) { ", sensitive" } else { "" };
            out.push_str(&format!(
                "| `{}` | {} | {}{} | {} |\n",
                get(f, "signature"), function_kind(f), get(f, "access"), sensitive, get(f, "summary"),
            ));
        }
        out.push('\n');
    }
    out
}

pub fn library(lib: &Value, kind: &str) -> Vec<Section> {
    let mut out = Vec::with_capacity(1 + functions(lib).len());
    let name = get(lib, "name");
    let summary = get(lib, "summary");
    let mut overview = format!("# {name} library\n\n{summary}\n\nUse with `import {name}`.\n");
    for f in functions(lib) {
        overview.push_str(&format!(
            "\n- `{}` — {}",
            get(f, "signature"),
            get(f, "summary")
        ))
    }
    out.push(Section {
        id: format!("library/{name}"),
        title: format!("{name} library"),
        kind: kind.into(),
        names: name.into(),
        keywords: summary.into(),
        text: clipped(&overview, 4000),
        prior: 0.9,
    });
    let qualify = |s: &str| {
        if s.starts_with(&format!("{name}.")) {
            s.to_owned()
        } else {
            format!("{name}.{s}")
        }
    };
    for f in functions(lib) {
        let fname = get(f, "name");
        let qualified = qualify(fname);
        let summary = get(f, "summary");
        let mut text = format!(
            "`{}`\n\n{summary}\n\nKind: {}. Access: {}. Library: {name} (`import {name}`).",
            qualify(get(f, "signature")),
            function_kind(f),
            get(f, "access")
        );
        if let Some(v) = crate::language::entries::permission(f.string("permission"), summary) {
            text.push_str(&format!("\nPermission: {v}."))
        }
        out.push(Section {
            id: format!("library/{qualified}"),
            title: qualified.clone(),
            kind: kind.into(),
            names: if fname == qualified {
                qualified
            } else {
                format!("{qualified} {fname}")
            },
            keywords: format!("{name} {}", summary.split(". ").next().unwrap_or("")),
            text,
            prior: match f.field("prior") {
                Value::Double(p) => *p,
                _ => 1.,
            },
        });
    }

    out
}
