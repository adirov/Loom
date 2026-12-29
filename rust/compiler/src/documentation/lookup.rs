use super::{clip, heading, lines, sections};
use std::borrow::Cow;

pub const SECONDARY: &[&str] = &[
    "recipes",
    "screen-recipes",
    "agents",
    "shaders",
    "specialised",
    "physics",
    "scene3d",
    "glyphs3d",
    "emitters3d",
    "game",
    "audio",
];

pub fn definitions<'a>(term: &str, search: impl Iterator<Item = (&'a str, &'a str)>, limit: usize) -> Vec<String> {
    let lower = term.to_lowercase();
    let word = !lower.is_empty() && lower.chars().all(char::is_alphanumeric);
    let variant = lower.strip_suffix('s').map(str::to_owned).unwrap_or_else(|| format!("{lower}s"));
    let mentions = |s: &str| {
        word && s
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| !w.is_empty() && (w == lower || w == variant))
    };
    let code =
        [format!("`{term}("), format!("`{term}`"), format!("`{term} "), format!("`.{term}("), format!("`.{term}`")];
    let has_code = |s: &str| code.iter().any(|x| s.contains(x));
    let mut hits = Vec::new();
    for (topic, text) in search {
        let penalty = if SECONDARY.contains(&topic) { 40 } else { 0 };
        for section in sections(text) {
            let place = || format!("{topic} topic, {}\n\n", section.heading);
            if section.heading.replace('`', "").to_lowercase() == lower || mentions(section.heading) {
                hits.push((100 - penalty, place() + &clip(&section.text(), 1500)));
                continue;
            }
            let mut fence = false;
            let mut header = None;
            let mut best = (0, String::new());
            for line in section.body {
                if line.starts_with("```") {
                    fence = !fence
                }
                if fence {
                    continue;
                }
                if !line.starts_with('|') {
                    header = None
                } else if header.is_none() {
                    header = Some(line);
                    continue;
                }
                let lead = line.trim().trim_start_matches(['-', ' ']);
                let score = if header.is_some() {
                    if !line.starts_with("| ") {
                        continue;
                    }
                    let first = line[1..].split('|').next().unwrap_or_default().trim_start();
                    if code.iter().any(|s| first.starts_with(s)) {
                        85
                    } else if has_code(first) {
                        72
                    } else if mentions(first) {
                        70
                    } else {
                        0
                    }
                } else if let Some((bold, _)) = lead.strip_prefix("**").and_then(|s| s.split_once("**")) {
                    if has_code(bold) {
                        90
                    } else if mentions(bold) {
                        85
                    } else if has_code(lead) {
                        78
                    } else {
                        0
                    }
                } else if code.iter().take(3).any(|s| lead.starts_with(s)) {
                    75
                } else if penalty == 0 && has_code(lead) {
                    50
                } else {
                    0
                };
                let score = score - penalty;
                if score >= 50 && score > best.0 {
                    best = (
                        score,
                        match header {
                            Some(h) => format!("{h}\n|---|---|\n{line}"),
                            None => line.trim().to_owned(),
                        },
                    )
                }
            }
            if best.0 > 0 {
                hits.push((best.0, place() + &best.1))
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().take(limit).map(|(_, s)| s).collect()
}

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
    let start = lower[..at].chars().count().saturating_sub(50).min(length - 150);
    let piece = trimmed.chars().skip(start).take(150).collect::<String>();
    Cow::Owned(format!("{}{piece}{}", if start > 0 { "…" } else { "" }, if start + 150 < length { "…" } else { "" }))
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Miss {
    Silent,
    Explain,
    Only,
}

pub fn query_words(query: &str) -> impl Iterator<Item = &str> {
    query.split(|c: char| c.is_whitespace() && c != '\r').filter(|s| !s.is_empty())
}

pub fn grep(
    query: &str,
    topics: &[&str],
    search: &[(&str, &str)],
    limit: usize,
    max_hits: usize,
    miss: Miss,
) -> Option<String> {
    let query = query.to_lowercase().replace("\r\n", "\n");
    let words: Vec<_> = query_words(&query).collect();
    if words.is_empty() && miss != Miss::Only {
        return None;
    }
    let first = words.first().copied().unwrap_or("");
    let mut hits = Vec::new();
    let mut total = 0;
    let mut counts = vec![0usize; words.len()];
    for &(id, text) in search {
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
                if lower.contains(w) { counts[i] += 1 } else { all = false }
            }
            if all && miss != Miss::Only {
                total += 1;
                if hits.len() < max_hits {
                    hits.push(format!("{id} › {head}: {}", excerpt(line, first)))
                }
            }
        }
    }
    if total == 0 && words.len() > 1 && miss != Miss::Only {
        for &(id, text) in search {
            for s in sections(text) {
                let lower = s.text().to_lowercase();
                if words.iter().all(|w| lower.contains(w)) {
                    total += 1;
                    if hits.len() < max_hits {
                        hits.push(format!("{id} › {}: every word is in this section, not on one line; read it with `loomc docs {id} {}`",s.heading,s.heading));
                    }
                }
            }
        }
    }
    if total == 0 {
        if miss == Miss::Silent {
            return None;
        }
        hits.push(format!(
            "No line or section of the docs mentions {}{}.",
            if words.len() == 1 { "" } else { "all of " },
            words.join(", ")
        ));
        if words.len() > 1 {
            for (word, n) in words.iter().zip(counts) {
                hits.push(format!(
                    "- {word}: {}",
                    if n == 0 { "no lines".into() } else { format!("{n} lines; `loomc docs search {word}`") }
                ))
            }
        }
        hits.push(format!(
            "Try fewer or other words in English, a view or modifier name (`loomc docs ScrollView`), or a topic: {}.",
            topics.join(", ")
        ));
        return Some(hits.join("\n"));
    }
    if total > hits.len() {
        hits.push(format!("… {} more; add a word or read a topic", total - hits.len()))
    }
    Some(clip(&hits.join("\n"), limit))
}
