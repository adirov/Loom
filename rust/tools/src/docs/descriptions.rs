use super::{catalog::SYMBOL_PAGES, lines, page, reference::VIEWS, sections};
use std::{collections::HashMap, sync::LazyLock};

pub(super) static DESCRIPTIONS: LazyLock<HashMap<&str, String>> =
    LazyLock::new(|| descriptions(SYMBOL_PAGES.iter().filter_map(|topic| page(topic))));

fn descriptions<'a>(pages: impl Iterator<Item = &'a str>) -> HashMap<&'a str, String> {
    let mut result = HashMap::new();
    for text in pages {
        for section in sections::sections(text)
            .into_iter()
            .filter(|s| s.level == 3)
        {
            for name in sections::names(section.heading) {
                let view = VIEWS.contains(&name);
                if view || name.starts_with(char::is_lowercase) {
                    result
                        .entry(name)
                        .or_insert_with(|| hover(&section.body, view));
                }
            }
        }
        for line in lines(text).filter(|line| line.starts_with("- `")) {
            let body = &line[2..];
            for name in bullet_names(body) {
                result.entry(name).or_insert_with(|| body.to_owned());
            }
        }
    }
    result
}

fn bullet_names(body: &str) -> impl Iterator<Item = &str> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_win_within_a_page_and_the_first_page_wins_across_pages() {
        let first = "- `.glass`, `.glassGroup(spacing:)`: see `.other`\n\n### .glass\n\n`.glass()`\n\nFirst\nparagraph.";
        let later = "### .glassGroup\n\nLater.\n\n### .glass\n\nLast.";
        let docs = descriptions([first, later].into_iter());
        assert_eq!(docs.len(), 2);
        assert_eq!(docs["glass"], "`.glass()`\nFirst paragraph.");
        assert_eq!(
            docs["glassGroup"],
            "`.glass`, `.glassGroup(spacing:)`: see `.other`"
        );
    }

    #[test]
    fn view_hover_keeps_prose_and_lists_without_signatures_or_code() {
        let text = "### Text\n`Text(value)`\n\nAlso written `Text()`.\n\nBody.\n```loom\nText()\n```\n    code\n- first\n  continued\n- second\n| key | value |";
        let docs = descriptions([text].into_iter());
        assert_eq!(
            docs["Text"],
            "Body.\n- first continued\n- second\n| key | value |"
        );
    }

    #[test]
    fn bullet_scans_at_most_four_names_in_the_first_120_characters() {
        let body = format!("`Type` {}`.one` `two`", "🙂".repeat(107));
        assert_eq!(bullet_names(&body).collect::<Vec<_>>(), ["one"]);
        let list = "`a`, `b`, `c`, `d`, `e`";
        assert_eq!(bullet_names(list).collect::<Vec<_>>(), ["a", "b", "c", "d"]);
    }
}
