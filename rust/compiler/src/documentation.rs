#[path = "../../tools/src/docs/index_sources.rs"]
pub mod index_sources;
#[path = "../../tools/src/docs/search.rs"]
pub mod search;
#[path = "../../tools/src/docs/vocabulary.rs"]
pub mod vocabulary;

pub mod lookup;
pub mod reference;
mod descriptions;
pub use descriptions::{Symbol, bullet_names, descriptions};

pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut lines = text.split('\n').peekable();
    std::iter::from_fn(move || {
        let line = lines.next()?;
        Some(if lines.peek().is_some() {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        })
    })
}

pub fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=4).contains(&level) {
        return None;
    }
    Some((level, line[level..].strip_prefix(' ')?))
}

pub fn cluster_prefix(text: &str, bytes: usize, at_least_one: bool) -> &str {
    if text.len() <= bytes {
        return text;
    }
    if text.is_ascii() {
        return &text[..bytes.max(usize::from(at_least_one))];
    }
    let mut byte = bytes;
    while !text.is_char_boundary(byte) {
        byte -= 1
    }
    let units = text[..byte].encode_utf16().count();
    let mut low = 0;
    let mut high = units + 1;
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if crate::utf16_column(text, (mid + 1) as u32) <= units {
            low = mid
        } else {
            high = mid - 1
        }
    }
    let count = crate::utf16_column(text, (low.max(usize::from(at_least_one)) + 1) as u32);
    let mut remaining = count;
    let end = text
        .char_indices()
        .find_map(|(index, c)| {
            if remaining == 0 {
                Some(index)
            } else {
                remaining -= c.len_utf16();
                None
            }
        })
        .unwrap_or(text.len());
    &text[..end]
}

fn page_prefix(line: &str, bytes: usize) -> &str {
    let prefix = cluster_prefix(line, bytes, true);
    let piece = prefix.rfind(char::is_whitespace).map_or(prefix, |i| {
        &prefix[..i + prefix[i..].chars().next().unwrap().len_utf8()]
    });
    if line[piece.len()..].starts_with("```") && piece.chars().count() > 1 {
        cluster_prefix(piece, piece.len() - 1, true)
    } else {
        piece
    }
}

pub fn pages(text: &str, limit: usize) -> Vec<String> {
    if limit == 0 {
        return vec![String::new()];
    }
    let mut pages = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut used = 0;
    let mut fence = false;
    let mut opener = None;
    fn finish<'a>(
        pages: &mut Vec<String>,
        current: &mut Vec<&'a str>,
        opener: Option<&'a str>,
    ) -> usize {
        if opener.is_some() {
            current.push("```")
        }
        pages.push(current.join("\n"));
        current.clear();
        if let Some(line) = opener {
            current.push(line);
            line.len() + 1
        } else {
            0
        }
    }
    for line in lines(text) {
        let marker = line.starts_with("```");
        let repeat = marker && !fence && line.len() <= limit / 2 && line.len() + 5 < limit;
        let mut closing = if (marker && repeat) || (!marker && opener.is_some()) {
            4
        } else {
            0
        };
        if current.len() > usize::from(opener.is_some()) && used + line.len() + closing > limit {
            used = finish(&mut pages, &mut current, opener);
        }
        let mut rest = line;
        while rest.len() > limit.saturating_sub(used + closing) {
            let available = limit.saturating_sub(used + closing);
            let piece = page_prefix(rest, available);
            if piece.len() > available && opener.is_some() {
                opener = None;
                closing = 0;
                used = finish(&mut pages, &mut current, opener);
                continue;
            }
            if piece.len() == rest.len() {
                break;
            }
            current.push(piece);
            used = finish(&mut pages, &mut current, opener);
            rest = &rest[piece.len()..];
        }
        current.push(rest);
        used += rest.len() + 1;
        if marker {
            fence = !fence;
            opener = repeat.then_some(line);
        }
    }
    if !current.is_empty() {
        pages.push(current.join("\n"))
    }
    pages
}

pub fn names(heading: &str) -> impl Iterator<Item = &str> {
    heading.split(", ").filter_map(|part| {
        let name = part.trim_matches([' ', '`', '.']);
        let stop = name
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(name.len());
        (stop > 0 && (stop == name.len() || name[stop..].starts_with(" (")))
            .then_some(&name[..stop])
    })
}

pub struct Section<'a> {
    pub level: usize,
    pub heading: &'a str,
    pub body: Vec<&'a str>,
}

impl Section<'_> {
    pub fn text(&self) -> String {
        format!(
            "{} {}\n\n{}",
            "#".repeat(self.level),
            self.heading,
            self.body.join("\n")
        )
        .trim()
        .into()
    }
}

pub fn sections(text: &str) -> Vec<Section<'_>> {
    let mut sections = Vec::new();
    let mut fence = false;
    for line in lines(text) {
        if line.starts_with("```") {
            fence = !fence
        }
        if !fence && let Some((level @ 2..=4, name)) = heading(line) {
            sections.push(Section {
                level,
                heading: name.trim(),
                body: Vec::new(),
            })
        } else if let Some(last) = sections.last_mut() {
            last.body.push(line)
        }
    }
    sections
}

pub fn clip(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    if text.len() <= limit {
        return text.into();
    }
    let suffix =
        format!("\n\n… cut at {limit} bytes; read the whole topic with `loomc docs <topic>`");
    let suffix = if suffix.len() < limit {
        suffix.as_str()
    } else {
        ""
    };
    let cut = cluster_prefix(text, limit - suffix.len(), false);
    let end = cut
        .rfind([
            '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .map_or(cut.len(), |i| {
            if cut[..i].ends_with('\r') && cut.as_bytes()[i] == b'\n' {
                i - 1
            } else {
                i
            }
        });
    format!("{}{suffix}", &cut[..end])
}

pub fn section(text: &str, query: &str) -> Option<String> {
    section_with_limit(text, query, 4000)
}

pub fn section_with_limit(text: &str, query: &str, limit: usize) -> Option<String> {
    let all = sections(text);
    let lower = query.to_lowercase();
    let mut found: Vec<_> = all
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            names(s.heading).any(|name| name == query) || s.heading.to_lowercase() == lower
        })
        .map(|(i, _)| i)
        .collect();
    if found.is_empty() {
        found.extend(
            all.iter()
                .enumerate()
                .filter(|(_, s)| s.heading.to_lowercase().contains(&lower))
                .map(|(i, _)| i),
        )
    }
    if found.is_empty() {
        return None;
    }
    let mut end = 0;
    let mut out = Vec::new();
    for i in found {
        if i < end {
            continue;
        }
        out.push(all[i].text());
        end = i + 1;
        while end < all.len() && all[end].level > all[i].level {
            out.push(all[end].text());
            end += 1
        }
    }
    Some(clip(&out.join("\n\n"), limit))
}
