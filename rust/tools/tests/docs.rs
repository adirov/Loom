#![forbid(unsafe_code)]

use loom_tools::docs::{catalog, index_sources, pages};

#[test]
fn language_headings_without_a_catalog_entry_are_searchable() {
    catalog::with(|catalog| {
        let index = catalog.index();
        for (name, id) in [
            ("onSwipeDrag", "lists/onswipedrag"),
            ("focusedField", "input/focusedfield"),
            (
                "accessibilityAdjustable",
                "accessibility/accessibilityadjustable",
            ),
        ] {
            assert_eq!(index.rank(name, None, 1)[0].section.id, id);
            assert!(index.read(id, 1).unwrap().contains(name));
        }
        for id in [
            "keyword/for",
            "lists/for",
            "library/text.measure",
            "text/text.measure",
        ] {
            assert!(index.read(id, 1).is_some(), "{id}");
        }
        for id in ["layout/padding", "lists/scrollview"] {
            assert!(index.read(id, 1).is_none(), "{id}");
        }
        assert!(index.read("lists/scrollview#2", 1).is_some());
    });
}

#[test]
fn a_shared_heading_needs_catalog_entries_for_all_its_names() {
    let page =
        "### .padding\n\nSpacing inside the view.\n\n### .padding, .inset\n\nRelated options.";
    let sections =
        index_sources::language_pages([("layout", page)].into_iter(), [".padding"].into_iter());
    assert_eq!(
        sections.map(|s| s.names).collect::<Vec<_>>(),
        ["padding inset"]
    );
}

#[test]
fn long_rows_keep_whole_characters_and_reopen_code_fences() {
    let row = "e\u{301}👩🏽‍💻".repeat(15);
    let pieces = pages(&row, 37);
    assert_eq!(pieces.concat(), row);
    assert!(pieces.iter().all(|s| !s.is_empty()
        && s.len() <= 37
        && s.replace("e\u{301}", "").replace("👩🏽‍💻", "").is_empty()));
    assert_eq!(
        pages(&format!("```loom\r\n{row}\r\n```"), 49),
        pieces
            .iter()
            .map(|s| format!("```loom\n{s}\n```"))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        pages("1234567890\n1234567\nend", 16),
        ["1234567890", "1234567\nend"]
    );
}

#[test]
fn fence_markers_do_not_hide_content_at_page_boundaries() {
    let row = format!("{} ```", "x".repeat(987));
    let parts = pages(&format!("```loom\n{row}\n```"), 1000);
    assert_eq!(parts.len(), 2);
    assert!(
        parts
            .iter()
            .all(|s| s.lines().filter(|line| line.starts_with("```")).count() == 2)
    );
    let accent = format!("e{}", "\u{301}".repeat(496));
    let block = format!("```loom\n{accent}\n```");
    let parts = pages(&block, 1000);
    assert!(parts.iter().all(|s| s.len() <= 1000));
    assert_eq!(parts.join("\n"), block);
    assert_eq!(pages(&format!("{accent}end"), 500), [accent, "end".into()]);
}
