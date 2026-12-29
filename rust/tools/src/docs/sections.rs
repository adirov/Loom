use super::{heading, lines, page, topics};
use std::borrow::Cow;

pub use loom_compiler::documentation::{clip, names, section, sections};

fn excerpt<'a>(line: &'a str, needle: &str) -> Cow<'a, str> {
    let trimmed = line.trim();
    let length = trimmed.chars().count();
    if length <= 150 {
        return Cow::Borrowed(trimmed);
    }
    let lower = trimmed.to_lowercase();
    let Some(at) = lower.find(needle) else {
        return Cow::Borrowed(trimmed);
    };
    let start = lower[..at]
        .chars()
        .count()
        .saturating_sub(50)
        .min(length - 150);
    let piece = trimmed.chars().skip(start).take(150).collect::<String>();
    Cow::Owned(format!(
        "{}{piece}{}",
        if start > 0 { "…" } else { "" },
        if start + 150 < length { "…" } else { "" }
    ))
}

pub fn grep(query: &str, libraries: &str) -> Option<String> {
    grep_with(query, libraries, std::iter::empty())
}
pub fn grep_with<'a>(
    query: &str,
    libraries: &'a str,
    extra: impl Iterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let query = query.to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let first = *words.first()?;
    let topics = topics();
    let search: Vec<_> = topics
        .iter()
        .filter_map(|&id| page(id).map(|text| (id, text)))
        .chain([("libraries", libraries)])
        .chain(extra)
        .collect();
    let mut hits = Vec::new();
    let mut total = 0;
    let mut counts = vec![0usize; words.len()];
    for &(id, text) in &search {
        let mut head = "";
        let mut fence = false;
        for line in lines(text) {
            if line.starts_with("```") {
                fence = !fence
            }
            if !fence && let Some((_, name)) = heading(line) {
                head = name
            }
            let lower = line.to_lowercase();
            let mut all = true;
            for (i, w) in words.iter().enumerate() {
                if lower.contains(w) {
                    counts[i] += 1
                } else {
                    all = false
                }
            }
            if all {
                total += 1;
                if hits.len() < 40 {
                    hits.push(format!("{id} › {head}: {}", excerpt(line, first)))
                }
            }
        }
    }
    if total == 0 && words.len() > 1 {
        for &(id, text) in &search {
            for s in sections(text) {
                let lower = s.text().to_lowercase();
                if words.iter().all(|w| lower.contains(w)) {
                    total += 1;
                    if hits.len() < 40 {
                        hits.push(format!("{id} › {}: every word is in this section, not on one line; read it with `loomc docs {id} {}`",s.heading,s.heading));
                    }
                }
            }
        }
    }
    if total == 0 {
        hits.push(format!(
            "No line or section of the docs mentions {}{}.",
            if words.len() == 1 { "" } else { "all of " },
            words.join(", ")
        ));
        if words.len() > 1 {
            for (word, n) in words.iter().zip(counts) {
                hits.push(format!(
                    "- {word}: {}",
                    if n == 0 {
                        "no lines".into()
                    } else {
                        format!("{n} lines; `loomc docs search {word}`")
                    }
                ))
            }
        }
        hits.push(format!("Try fewer or other words in English, a view or modifier name (`loomc docs ScrollView`), or a topic: {}.",topics.join(", ")));
        return Some(hits.join("\n"));
    }
    if total > hits.len() {
        hits.push(format!(
            "… {} more; add a word or read a topic",
            total - hits.len()
        ))
    }
    Some(clip(&hits.join("\n"), 4000))
}
