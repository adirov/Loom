//! The tests of `EditorWindowPortableTests`, `LibraryBrowserDocumentTests` and `EditorTreeTests` (`Tests/LoomToolsPortableTests`) that test logic.
//! What those drive through the runtime of the preview (keys, clicks, the divider of the document) is not here.
use loom_code_editor::{Access, DocEntry};
use loom_tools::{Record, Value, editor_window::*};
use std::rc::Rc;

fn string(text: &str) -> Value {
    Value::string(text)
}

fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Record(Record::from_pairs(
        fields
            .into_iter()
            .map(|(key, value)| (Rc::from(key), value)),
    ))
}

// EditorWindowPortableTests

#[test]
fn literal_prefix_truncates_lists_and_sorted_records() {
    let list = Value::list(vec![string("alpha"), Value::Int(2)]);
    assert_eq!(literal_prefix(&list, 12), "[\"alpha\", 2]");
    assert_eq!(literal_prefix(&list, 5), "[\"alp");
    let fields = record(vec![("b", Value::Int(2)), ("a", string("x"))]);
    assert_eq!(literal_prefix(&fields, 14), "[\"a\": \"x\", \"b\"");
    assert_eq!(literal_prefix(&Value::Int(42), 0), "");
}

#[test]
fn hex_parsing_and_formatting_match_editor_rules() {
    assert_eq!(
        parse_hex("#12AB34"),
        Some(ColorValue::with_alpha(0x12AB34, 1.0))
    );
    let alpha = parse_hex("#12AB3480").unwrap();
    assert_eq!(alpha.hex, 0x12AB34);
    assert!((alpha.alpha - 128.0 / 255.0).abs() < 1e-6);
    assert_eq!(parse_hex("12AB34"), None);
    assert_eq!(parse_hex("#1234"), None);
    assert_eq!(parse_hex("#ZZZZZZ"), None);

    assert_eq!(format_hex(1.0, 0.0, 0.5, 1.0), "#FF0080");
    assert_eq!(format_hex(1.0, 0.0, 0.5, 0.996), "#FF0080");
    assert_eq!(format_hex(1.0, 0.0, 0.5, 0.5), "#FF0080 (50%)");
    assert_eq!(format_hex(-0.2, 1.5, 0.0, 1.0), "#00FF00");
}

#[test]
fn chrome_palette_contains_light_and_dark_tokens() {
    let dark = chrome_colors(true);
    let light = chrome_colors(false);
    assert_eq!(dark.len(), 33);
    assert_eq!(light.len(), 33);
    assert_eq!(dark["background"], chrome_background(true));
    assert_eq!(light["background"], chrome_background(false));
    assert_eq!(dark["accent"], accent(true));
    assert_eq!(light["accent"], accent(false));
}

// LibraryBrowserDocumentTests

fn entry(name: &str, kind: &str, access: Option<Access>) -> BrowserEntry {
    BrowserEntry {
        doc: DocEntry {
            name: name.into(),
            kind: kind.into(),
            parameters: vec![],
            return_type: None,
            access,
            permission: None,
            summary: format!("{name} summary"),
        },
        qualified_name: name.into(),
        insert_template: None,
    }
}

fn section(
    title: &str,
    library: Option<&str>,
    imported: bool,
    items: Vec<BrowserEntry>,
) -> Section {
    Section {
        title: title.into(),
        library_name: library.map(Into::into),
        imported,
        items,
    }
}

/// The sections of the document of the Swift test: two states of the source and, with the library filter, one function of a library.
fn sections(source: &str, query: &str, filter: Filter) -> Vec<Section> {
    let _ = source;
    let query = query.trim().to_lowercase();
    let mut found = vec![];
    if filter == Filter::All {
        let items: Vec<_> = ["probeLeft", "probeRight"]
            .iter()
            .filter(|name| name.to_lowercase().contains(&query))
            .map(|name| entry(name, "state", None))
            .collect();
        if !items.is_empty() {
            found.push(section("Document", None, false, items));
        }
    }
    if filter == Filter::Libraries && "group.call".contains(&query) {
        found.push(section(
            "sample",
            Some("sample"),
            false,
            vec![entry("group.call", "pure", None)],
        ));
    }
    found
}

fn page(entry: &BrowserEntry) -> DocPage {
    DocPage {
        title: entry.qualified_name.clone(),
        kind: Badge {
            text: entry.doc.kind.clone(),
            tint: tint_of_kind(&entry.doc.kind),
        },
        trust: None,
        category: String::new(),
        signature: String::new(),
        body: entry.doc.summary.clone(),
        parameters: None,
        returns: None,
        example: None,
        snippet: None,
    }
}

fn model() -> LibraryBrowserState {
    let mut model = LibraryBrowserState::with_source(
        "state probeLeft = 1\nstate probeRight = 2\nText(probeLeft)",
    );
    model.reload(false, false, None, sections);
    model
}

fn value_of(values: &[(&'static str, Value)], name: &str) -> Value {
    values
        .iter()
        .find(|(key, _)| *key == name)
        .unwrap()
        .1
        .clone()
}

#[test]
fn selection_skips_headers_and_double_click_inserts() {
    let mut model = model();
    let entries: Vec<i64> = (0..model.rows().len() as i64)
        .filter(|&row| !model.rows()[row as usize].is_header())
        .collect();
    assert_eq!(model.selected_row(), entries[0]);
    assert_eq!(
        model.handle("select", &[Value::Int(entries[1])], false, sections),
        Outcome::Changed
    );
    assert_eq!(model.selected().unwrap().0.doc.name, "probeRight");
    let Outcome::Insert { entry, .. } = model.handle("insert", &[], false, sections) else {
        panic!("no insertion")
    };
    assert_eq!(entry.doc.name, "probeRight");
    assert_eq!(
        model.handle("select", &[Value::Int(0)], false, sections),
        Outcome::None
    );
    assert_eq!(model.selected_row(), entries[1]);
}

#[test]
fn search_tabs_and_close_drive_the_model() {
    let mut model = model();
    assert_eq!(
        model.handle("query", &[string("probeR")], false, sections),
        Outcome::Changed
    );
    assert_eq!(model.visible_entry_names(), ["probeRight"]);
    assert_eq!(
        value_of(&model.list_values(false), "countText"),
        string("1 items")
    );
    for (index, tab) in FILTER_TABS.iter().enumerate() {
        model.handle("filter", &[Value::Int(index as i64)], false, sections);
        assert_eq!(model.filter, tab.1);
    }
    assert_eq!(model.handle("close", &[], false, sections), Outcome::Close);
}

#[test]
fn insert_names_a_missing_import_and_is_off_without_a_selection() {
    let mut model = model();
    model.filter = Filter::Libraries;
    model.reload(false, false, None, sections);
    assert_eq!(
        value_of(&model.document_values(false, page), "insertTitle"),
        string("Insert + import sample")
    );
    let Outcome::Insert { missing_import, .. } = model.handle("insert", &[], false, sections)
    else {
        panic!("no import")
    };
    assert_eq!(missing_import.as_deref(), Some("sample"));
    assert_eq!(
        model.handle("query", &[string("nothing has this name")], false, sections),
        Outcome::Changed
    );
    let values = model.document_values(false, page);
    assert_eq!(value_of(&values, "detail"), Value::Null);
    assert_eq!(value_of(&values, "insertEnabled"), Value::Bool(false));
    assert_eq!(model.handle("insert", &[], false, sections), Outcome::None);
}

#[test]
fn dark_changes_the_colours() {
    let model = model();
    for (dark, plate) in [(false, "#F7F7F8"), (true, "#141E28")] {
        assert_eq!(
            value_of(&model.document_values(dark, page), "plate"),
            string(plate)
        );
    }
}

// EditorTreeModelTests

fn tree() -> (Rc<Element>, Rc<Element>, Rc<Element>) {
    let root = Element::new("vstack", "");
    let branch = Element::new("vstack", "");
    let selected = Element::new("text", "selected");
    Element::add_child(&root, &branch);
    Element::add_child(&branch, &selected);
    (root, branch, selected)
}

#[test]
fn refresh_uses_root_generation_and_viewport() {
    let root = Element::new("vstack", "");
    let mut model = EditorTreeModel::new();
    assert_eq!(
        model.reload(Some(&root), Some(1), || true),
        Reload::Hierarchy
    );
    assert!(Rc::ptr_eq(
        &model.initial_expansion(Some(&root)).unwrap(),
        &root
    ));
    assert_eq!(model.reload(Some(&root), Some(1), || true), Reload::Cells);
    assert_eq!(
        model.reload(Some(&root), Some(1), || false),
        Reload::Hierarchy
    );
    assert!(model.initial_expansion(Some(&root)).is_none());

    assert_eq!(
        model.reload(Some(&root), Some(2), || true),
        Reload::Hierarchy
    );
    assert!(model.initial_expansion(Some(&root)).is_none());

    let replacement = Element::new("vstack", "");
    assert_eq!(
        model.reload(Some(&replacement), Some(2), || true),
        Reload::Hierarchy
    );
    assert!(Rc::ptr_eq(
        &model.initial_expansion(Some(&replacement)).unwrap(),
        &replacement
    ));
}

#[test]
fn selection_follows_the_attached_element_and_its_ancestors() {
    let (root, branch, selected) = tree();
    assert_eq!(label(&selected), "text #selected");
    let parents = ancestors(&selected);
    assert!(
        parents.len() == 2 && Rc::ptr_eq(&parents[0], &root) && Rc::ptr_eq(&parents[1], &branch)
    );
    assert!(Rc::ptr_eq(
        &retained_selection(Some(&selected), Some(&root)).unwrap(),
        &selected
    ));
    assert!(Rc::ptr_eq(
        &retained_selection(Some(&root), Some(&root)).unwrap(),
        &root
    ));

    Element::detach(&selected);
    assert!(retained_selection(Some(&selected), Some(&root)).is_none());
}

#[test]
fn rows_use_preorder_with_an_exact_limit_and_shared_flags() {
    let root = Element::new("vstack", "");
    let first = Element::with("text", "first", true, true, None);
    let nested_row = Element::new("hstack", "");
    let nested = Element::new("text", "nested");
    let last = Element::new("text", "last");
    Element::add_child(&root, &first);
    Element::add_child(&root, &nested_row);
    Element::add_child(&nested_row, &nested);
    Element::add_child(&root, &last);
    let found = rows(&root, 4, |element, index, depth| {
        (element.clone(), index, depth)
    });
    let labels: Vec<_> = found.iter().map(|row| label(&row.0)).collect();
    assert_eq!(labels, ["vstack", "text #first", "hstack", "text #nested"]);
    assert_eq!(
        found.iter().map(|row| row.1).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert_eq!(
        found.iter().map(|row| row.2).collect::<Vec<_>>(),
        [0, 1, 1, 2]
    );
    assert!(rows(&root, 0, |element, _, _| element.clone()).is_empty());

    first.set_rendered(false);
    assert_eq!(flags(&first), "hidden");
    nested.set_rendered(false);
    assert_eq!(flags(&nested), "culled");
    nested.set_rendered(true);
    assert_eq!(flags(&nested), "");
    assert_eq!(
        flags(&Element::with("list", "", false, true, Some(500))),
        "lazy 500"
    );
    assert_eq!(
        flags(&Element::with("list", "", true, false, Some(3))),
        "hidden lazy 3"
    );
}

#[test]
fn the_expanded_root_is_held_weakly() {
    let mut model = EditorTreeModel::new();
    let root = Element::new("vstack", "");
    model.initial_expansion(Some(&root));
    drop(root);
    // The root of the Swift model is `weak`: with no root and none expanded the two are the same.
    assert_eq!(model.reload(None, Some(1), || true), Reload::Hierarchy);
    assert_eq!(model.reload(None, Some(1), || true), Reload::Cells);
}
