use loom_code_editor::{
    Access, CompletionItem, CompletionList, DocEntry, EditorEntryRow, EditorPopupLayout, ItemKind, NsRange, ParameterDoc, Point, Rect, Size,
    Title, popup_summary,
};

fn size(width: f64, height: f64) -> Size {
    Size { width, height }
}

fn item(label: &str, kind: ItemKind, doc: Option<DocEntry>) -> CompletionItem {
    CompletionItem { label: label.into(), detail: String::new(), kind, summary: String::new(), access: None, permission: None, doc }
}

fn doc(name: &str, kind: &str) -> DocEntry {
    DocEntry { name: name.into(), kind: kind.into(), parameters: vec![], return_type: None, access: None, permission: None, summary: String::new() }
}

#[test]
fn completion_flips_only_when_it_would_cross_the_bottom_edge() {
    let screen = Some(Rect::new(-1400.0, -60.0, 1400.0, 900.0));
    let origin = |x: f64, y: f64| {
        let frame = EditorPopupLayout::Completion.frame(size(450.0, 88.0), Rect::new(x, y, 1.0, 17.0), screen, Rect::default());
        Point { x: frame.x, y: frame.y }
    };
    assert_eq!(origin(-800.0, 300.0), Point { x: -824.0, y: 209.0 });
    assert_eq!(origin(-1399.0, 31.0), Point { x: -1400.0, y: -60.0 });
    assert_eq!(origin(-20.0, 30.5), Point { x: -450.0, y: 50.5 });
}

#[test]
fn help_prefers_above_and_respects_each_measurement_limit() {
    let screen = Some(Rect::new(0.0, 0.0, 1200.0, 900.0));
    let anchor = Rect::new(960.0, 534.0, 1.0, 20.0);
    let documentation = EditorPopupLayout::documentation_size(420.0);
    assert_eq!(EditorPopupLayout::Documentation.frame(documentation, anchor, screen, Rect::default()), Rect::new(800.0, 560.0, 400.0, 340.0));
    assert_eq!(EditorPopupLayout::Documentation.frame(documentation, anchor.offset_by(0.0, 1.0), screen, Rect::default()).min_y(), 189.0);
    assert_eq!(EditorPopupLayout::signature_width(15.0), 280.0);
    assert_eq!(EditorPopupLayout::signature_width(333.5), 369.5);
    assert_eq!(EditorPopupLayout::signature_width(560.0), 560.0);
    assert_eq!(EditorPopupLayout::signature_size(280.0, 12.0).height, 30.0);
    let signature = EditorPopupLayout::signature_size(560.0, 123.0);
    assert_eq!(EditorPopupLayout::Signature.frame(signature, anchor, screen, Rect::default()), Rect::new(640.0, 558.0, 560.0, 92.0));
}

#[test]
fn panels_use_the_parent_margins_when_there_is_no_screen() {
    let parent = Rect::new(100.0, 100.0, 600.0, 300.0);
    let anchor = Rect::new(100.0, 95.0, 1.0, 20.0);
    let list = EditorPopupLayout::Completion.frame(size(450.0, 88.0), anchor, None, parent);
    assert_eq!((list.x, list.y), (84.0, 118.0));
    let documentation = EditorPopupLayout::Documentation.frame(size(400.0, 340.0), anchor, None, parent);
    assert_eq!((documentation.x, documentation.y), (100.0, 88.0));
}

#[test]
fn completion_size_includes_details_even_for_a_later_row_and_shows_at_most_seven_rows() {
    let plain = item("title", ItemKind::Field, None);
    let view = item("Text", ItemKind::View, Some(doc("Text", "view")));
    let none = CompletionList::new(vec![], NsRange::default(), "");
    assert_eq!(none.row(-1, 1), None);
    assert_eq!(CompletionList::new(vec![plain.clone()], NsRange::default(), "").size(), size(450.0, 48.0));
    let items = CompletionList::new(vec![plain.clone(), view.clone()], NsRange::default(), "");
    assert_eq!(items.size(), size(811.0, 210.0));
    assert_eq!(items.item(-1), None);
    assert_eq!(items.item(2), None);
    assert_eq!(items.item(1).and_then(|item| item.doc.as_ref()), view.doc.as_ref());
    assert_eq!(items.row(1, -10), Some(0));
    assert_eq!(items.row(0, 20), Some(1));
    assert_eq!(items.row(1, i64::MAX), Some(1));
    assert_eq!(items.row(-1, i64::MIN), Some(0));
    let mut many = vec![plain; 8];
    many.push(view);
    let many = CompletionList::new(many, NsRange::default(), "");
    assert_eq!(many.size(), size(811.0, 288.0));
    assert_eq!(many.row(7, 1), Some(8));
}

#[test]
fn completion_and_browser_keep_their_own_labels_and_share_permission_precedence() {
    let parameter = ParameterDoc { name: "size".into(), type_name: Some("Int".into()), default_value: Some("3".into()), ..ParameterDoc::default() };
    let library = DocEntry {
        name: "📐Size".into(),
        kind: "component".into(),
        parameters: vec![parameter],
        return_type: Some("Rect".into()),
        access: Some(Access::App),
        permission: Some("draw".into()),
        summary: "From the library".into(),
    };
    let mut component = item(&library.name, ItemKind::Component, Some(library.clone()));
    component.detail = "Fallback".into();
    component.access = Some(Access::App);
    component.permission = Some("draw".into());
    let row = EditorEntryRow::for_item(&component, "📐s");
    assert_eq!(row.title, Title::Completion { matched: "📐S".into(), remaining: "ize".into(), suffix: "(size: Int = 3) -> Rect".into() });
    let modifier = item("frame", ItemKind::Modifier, Some(library.clone()));
    assert_eq!(
        EditorEntryRow::for_item(&modifier, "").title,
        Title::Completion { matched: "".into(), remaining: "frame".into(), suffix: "(size: Int = 3)".into() }
    );
    assert_eq!(row.badge, "comp");
    assert_eq!(row.summary, "Fallback");
    assert_eq!(row.trust_label().as_deref(), Some("draw"));
    let browser = EditorEntryRow::for_entry(&library);
    assert_eq!(browser.title, Title::Name(library.name.clone()));
    assert_eq!(browser.badge, "component");
    assert_eq!(browser.summary, library.summary);
    assert_eq!(browser.trust_label().as_deref(), Some("draw"));
}

#[test]
fn canonical_prefix_keeps_the_original_spelling_and_the_next_character() {
    for (name, partial) in [("É", "e\u{301}"), ("E\u{301}", "é")] {
        let row = EditorEntryRow::for_item(&item(&format!("{name}😀"), ItemKind::Field, None), partial);
        let Title::Completion { matched, remaining, .. } = row.title else { panic!("no completion title") };
        assert_eq!(matched.as_bytes(), name.as_bytes());
        assert_eq!(remaining, "😀");
    }
}

#[test]
fn compact_signatures_and_access_without_permission() {
    let mut entry = doc("value", "field");
    entry.return_type = Some("String".into());
    let row = |kind: ItemKind, access: Access| {
        let mut value = item("value", kind, Some(entry.clone()));
        value.access = Some(access);
        value.permission = Some(String::new());
        EditorEntryRow::for_item(&value, "different")
    };
    let suffix = |kind| match row(kind, Access::Public).title {
        Title::Completion { suffix, .. } => suffix,
        Title::Name(_) => String::new(),
    };
    assert_eq!(suffix(ItemKind::Field), ": String");
    assert_eq!(suffix(ItemKind::Function), "() -> String");
    assert_eq!(suffix(ItemKind::Modifier), "");
    assert_eq!(row(ItemKind::Field, Access::Public).trust_label(), None);
    assert_eq!(row(ItemKind::Field, Access::User).trust_label().as_deref(), Some("user"));
}

#[test]
fn signature_help_falls_back_when_no_active_parameter_is_documented() {
    let parameters = [
        ParameterDoc { name: "first".into(), ..ParameterDoc::default() },
        ParameterDoc { name: "second".into(), summary: Some("Second".into()), ..ParameterDoc::default() },
    ];
    let summary = |active| popup_summary(&parameters, active, "All");
    assert_eq!([-1, 0, 1, 2].map(summary), ["All", "All", "Second", "All"]);
}

#[test]
fn highlighted_prefix_keeps_original_label_boundaries() {
    for (name, partial, before, after) in [
        ("Style", "st", "St", "yle"),
        ("Style", "styleX", "", "Style"),
        ("e\u{301}tage", "É", "e\u{301}", "tage"),
        ("x\r\ny", "x\r", "", "x\r\ny"),
    ] {
        let row = EditorEntryRow::for_item(&item(name, ItemKind::Field, None), partial);
        let Title::Completion { matched, remaining, .. } = row.title else { panic!() };
        assert_eq!((matched.as_str(), remaining.as_str()), (before, after));
    }
}
