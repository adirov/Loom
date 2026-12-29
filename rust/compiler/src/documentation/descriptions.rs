use crate::language::units::trim;
use std::collections::{BTreeMap, HashSet};

pub struct Symbol<'a> {
    pub topic: &'a str,
    pub heading: &'a str,
    pub body: String,
    pub view: bool,
}

pub fn bullet_names(body: &str) -> impl Iterator<Item = &str> {
    let end = loom_strings::characters(body)
        .take(120)
        .map(str::len)
        .sum::<usize>();
    let mut rest = &body[..end];
    let mut found = false;
    std::iter::from_fn(move || {
        loop {
            let (before, after) = rest.split_once('`')?;
            if found && before.contains(':') {
                return None;
            }
            let (mark, tail) = after.split_once('`')?;
            rest = tail;
            let name = mark
                .strip_prefix('.')
                .unwrap_or(mark)
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()?;
            if name.starts_with(char::is_lowercase) {
                found = true;
                return Some(name);
            }
        }
    })
    .take(4)
}

fn hover(lines: &[&str], view: bool) -> String {
    let mut paragraphs = Vec::new();
    let mut current = Vec::new();
    let mut fenced = false;
    for line in lines.iter().copied().chain([""]) {
        let marker = line.starts_with("```");
        if marker {
            fenced = !fenced;
        } else if fenced || line.starts_with("    ") {
            continue;
        }
        let blank = line.trim().is_empty();
        if (marker || blank || line.starts_with("- ") || line.starts_with('|'))
            && !current.is_empty()
        {
            paragraphs.push(current.join(" "));
            current.clear();
        }
        if !marker && !blank {
            current.push(line.trim());
        }
    }
    if view {
        if paragraphs.first().is_some_and(|p| p.starts_with('`')) {
            paragraphs.remove(0);
        }
        paragraphs.retain(|p| !p.starts_with("Also written "));
    }
    paragraphs.join("\n")
}

pub fn descriptions<'a>(
    views: &HashSet<&str>,
    pages: impl Iterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<&'a str, Symbol<'a>> {
    let mut output = BTreeMap::new();
    for (topic, markdown) in pages {
        for entry in super::sections(markdown)
            .into_iter()
            .filter(|s| s.level == 3)
        {
            for name in super::names(entry.heading) {
                let view = views.contains(name);
                if view || name.chars().next().is_some_and(char::is_lowercase) {
                    output.entry(name).or_insert_with(|| Symbol {
                        topic,
                        heading: entry.heading,
                        body: hover(&entry.body, view),
                        view,
                    });
                }
            }
        }
        let mut heading = "";
        for line in super::lines(markdown) {
            if line.starts_with('#') {
                heading = trim(line.trim_start_matches('#'));
            }
            if line.starts_with("- `") {
                let body = &line[2..];
                for name in bullet_names(body) {
                    output.entry(name).or_insert_with(|| Symbol {
                        topic,
                        heading,
                        body: body.into(),
                        view: false,
                    });
                }
            }
        }
    }
    output
}
