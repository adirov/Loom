use std::borrow::Cow;

const INDEX: &[&str] = &[
    "start",
    "state",
    "language",
    "layout",
    "lists",
    "overlays",
    "input",
    "accessibility",
    "controls",
    "views",
    "text",
    "theme",
    "skins",
    "surface",
    "animation",
    "testing",
    "troubleshooting",
    "stdlib",
    "recipes",
    "screens",
    "agents",
    "metrics",
    "effect-metrics",
    "cost-metrics",
    "hosting",
    "hosting-surfaces",
    "hosting-editor",
    "hosting-windows",
    "specialised",
    "shaders",
    "physics",
    "scene3d",
    "glyphs3d",
    "emitters3d",
    "game",
    "audio",
];
const PAGES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/pages.rs"));
const PRELUDE: &str = "No host profile is loaded, so there are no prelude components. The built-in views are listed in `loomc docs reference`. A host's prelude comes with its profile: pass `--profile <dir>`, a folder written by `loomc export-profile`, or use the host's own loomc.\n";

pub fn topics() -> Vec<&'static str> {
    INDEX
        .iter()
        .copied()
        .filter(|id| page(id).is_some())
        .chain(
            PAGES
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| !INDEX.contains(id)),
        )
        .chain(["prelude", "reference", "libraries"])
        .collect()
}

pub fn page(id: &str) -> Option<&'static str> {
    PAGES
        .binary_search_by_key(&id, |(name, _)| *name)
        .ok()
        .map(|i| PAGES[i].1)
}

pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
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

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=4).contains(&level) {
        return None;
    }
    Some((level, line[level..].strip_prefix(' ')?))
}

fn cluster_prefix(text: &str, bytes: usize, at_least_one: bool) -> &str {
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
        if loom_compiler::utf16_column(text, (mid + 1) as u32) <= units {
            low = mid
        } else {
            high = mid - 1
        }
    }
    let count = loom_compiler::utf16_column(text, (low.max(usize::from(at_least_one)) + 1) as u32);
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

pub fn bounded<'a>(topic: &str, markdown: &'a str, part: usize) -> Cow<'a, str> {
    const LIMIT: usize = 12000;
    if markdown.len() <= LIMIT {
        return Cow::Borrowed(markdown);
    }
    let mut fence = false;
    let mut toc = String::new();
    for line in lines(markdown) {
        if line.starts_with("```") {
            fence = !fence
        }
        if !fence && let Some((level @ 2..=3, name)) = heading(line) {
            if !toc.is_empty() {
                toc.push('\n')
            }
            if level == 3 {
                toc.push_str("  ")
            }
            toc.push_str("- ");
            toc.push_str(name);
        }
    }
    if toc.len() > LIMIT / 4 {
        let mut used = 0;
        let end = toc
            .lines()
            .take_while(|s| {
                used += s.len() + 1;
                used <= LIMIT / 4
            })
            .map(|s| s.len() + 1)
            .sum::<usize>()
            .saturating_sub(1);
        toc.truncate(end);
        toc.push_str("\n  …");
    }
    let all = pages(markdown, LIMIT.saturating_sub(toc.len() + 400).max(1000));
    let index = part.clamp(1, all.len());
    let mut output = format!(
        "{topic}: part {index} of {} ({:.1} KB in all)",
        all.len(),
        markdown.len() as f64 / 1024.0
    );
    if !toc.is_empty() {
        output.push_str("\n\nContents:\n");
        output.push_str(&toc)
    }
    output.push_str("\n\n");
    output.push_str(&all[index - 1]);
    if index < all.len() {
        output.push_str(&format!(
            "\n\n… next part: `loom docs {topic} {}`",
            index + 1
        ))
    }
    Cow::Owned(output)
}

pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) use reference::HostVocabulary;

pub fn lookup(query: &str, desktop: bool) -> Option<Cow<'static, str>> {
    lookup_with_components(query, desktop, "", String::new)
}

pub(crate) fn lookup_with_components(
    query: &str,
    desktop: bool,
    prelude: &str,
    components: impl FnOnce() -> String,
) -> Option<Cow<'static, str>> {
    lookup_with_host(query, desktop, prelude, components, &HostVocabulary::default())
}

pub(crate) fn lookup_with_host(
    query: &str,
    desktop: bool,
    prelude: &str,
    components: impl FnOnce() -> String,
    host: &HostVocabulary,
) -> Option<Cow<'static, str>> {
    if query == "prelude" {
        return Some(Cow::Borrowed(PRELUDE));
    }
    let words: Vec<_> = query.split_whitespace().collect();
    match words.as_slice() {
        ["libraries"] | ["libraries", _] if words.len() == 1 || words[1].parse::<i64>().is_ok() => {
            let part = words
                .get(1)
                .and_then(|n| n.parse::<i64>().ok())
                .unwrap_or(1)
                .max(1) as usize;
            Some(Cow::Owned(catalog::with(|c| {
                bounded("libraries", c.reference(), part).into_owned()
            })))
        }
        ["search", terms @ ..] if !terms.is_empty() => {
            let query = terms.join(" ");
            catalog::with(|c| {
                c.index()
                    .search(&query, 6000)
                    .or_else(|| sections::grep(&query, c.reference()))
            })
            .map(Cow::Owned)
        }
        [id] | [id, _]
            if (id.contains('/') || id.contains('.'))
                && (words.len() == 1 || words[1].parse::<i64>().is_ok()) =>
        {
            let part = words
                .get(1)
                .and_then(|n| n.parse::<i64>().ok())
                .unwrap_or(1)
                .max(1) as usize;
            catalog::with(|c| c.index().read(id, part))
                .or_else(|| catalog::symbol(query))
                .map(Cow::Owned)
        }
        ["reference"] | ["reference", _] if words.len() == 1 || words[1].parse::<i64>().is_ok() => {
            let part = words
                .get(1)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(1)
                .max(1) as usize;
            let text = reference::with_host(desktop, prelude, &components(), host);
            Some(Cow::Owned(bounded("reference", &text, part).into_owned()))
        }
        ["grep", terms @ ..] if !terms.is_empty() => {
            catalog::with(|c| sections::grep(&terms.join(" "), c.reference())).map(Cow::Owned)
        }
        [topic] => page(topic)
            .map(|p| bounded(topic, p, 1))
            .or_else(|| catalog::symbol(query).map(Cow::Owned)),
        [topic, number] if number.parse::<i64>().is_ok() => Some(bounded(
            topic,
            page(topic)?,
            number.parse::<i64>().ok()?.max(1) as usize,
        )),
        [topic, rest @ ..] if !rest.is_empty() => {
            sections::section(page(topic)?, &rest.join(" ")).map(Cow::Owned)
        }
        _ => None,
    }
}
pub mod catalog;
mod descriptions;
pub mod index_sources;
pub mod reference;
pub mod search;
mod sections;
mod vocabulary;

mod command;
pub(crate) use command::run;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_default_host_vocabulary_matches_builtins() {
        let with_default = lookup_with_host(
            "reference",
            true,
            "",
            String::new,
            &HostVocabulary::default(),
        )
        .unwrap();
        let plain = lookup("reference", true).unwrap();
        assert_eq!(with_default, plain);
        assert!(plain.contains(
            "## Theme colour tokens\n\naccent, accentText, background, black, blue, card, clear, gray, green, groupedBackground, indigo, muted, orange, overlay, pink, purple, red, secondary, separator, surface, systemBlue, systemOrange, systemTeal, systemYellow, teal, text, track, white, yellow\n\n"
        ));
        assert!(plain.contains(
            "## Font styles\n\nbody, callout, caption, footnote, headline, largeTitle, subheadline, title, title2\n\n"
        ));
        assert!(!plain.contains("## Images"));
    }

    #[test]
    fn reference_formats_custom_host_vocabulary_sections() {
        let host = HostVocabulary {
            colors: vec!["zeta".into(), "alpha".into()],
            fonts: vec!["display".into(), "body".into()],
            images: vec!["logo".into(), "arrow".into()],
        };
        let text = lookup_with_host("reference", true, "", String::new, &host).unwrap();
        assert!(text.ends_with(
            "## Theme colour tokens\n\nalpha, zeta\n\n## Font styles\n\nbody, display\n\n## Images\n\narrow, logo\n\nAny other name is drawn as an SF Symbol.\n\n"
        ));

        let empty = HostVocabulary {
            colors: Vec::new(),
            fonts: Vec::new(),
            images: Vec::new(),
        };
        let text = lookup_with_host("reference", true, "", String::new, &empty).unwrap();
        assert!(!text.contains("## Theme colour tokens"));
        assert!(!text.contains("## Font styles"));
        assert!(!text.contains("## Images"));
    }
}
