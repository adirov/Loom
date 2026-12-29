use super::{catalog::SYMBOL_PAGES, page, reference::VIEWS};
use std::{collections::HashMap, sync::LazyLock};

pub(super) static DESCRIPTIONS: LazyLock<HashMap<&str, String>> =
    LazyLock::new(|| descriptions(SYMBOL_PAGES.iter().filter_map(|topic| page(topic))));

fn descriptions<'a>(pages: impl Iterator<Item = &'a str>) -> HashMap<&'a str, String> {
    let views = VIEWS.iter().copied().collect();
    loom_compiler::documentation::descriptions(&views, pages.map(|text| ("", text)))
        .into_iter()
        .map(|(name, symbol)| (name, symbol.body))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_compiler::documentation::bullet_names;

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
