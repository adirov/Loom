use super::*;
use loom_runtime::layout::tree::Kind;

fn string(value: &str) -> Vec<u8> {
    [vec![5], (value.len() as u32).to_le_bytes().to_vec(), value.as_bytes().to_vec()].concat()
}
fn real(value: f64) -> Vec<u8> { [vec![4], value.to_le_bytes().to_vec()].concat() }

extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
    if !matches!(kind, 0 | 1 | 6 | 10) { return }
    let reply = packed(&[int(40), int(16)]);
    let _ = loom_page_answer(request, reply.as_ptr(), reply.len());
}

struct Page(u64);
impl Page {
    fn surface(now: f64) -> Vec<u8> {
        list(&[int(300), int(480), real(now), int(1), int(1), int(0), vec![0], int(1)])
    }
    fn open(source: &str) -> Self {
        let doc = crate::page::motion_tests::test_document(source);
        let config = packed(&[Self::surface(0.), list(&[]), list(&[]), vec![7, 0, 0, 0, 0], vec![0]]);
        let page = loom_page_open_hosted(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len(), 1, Some(measure));
        assert_eq!(page.state, DONE);
        Self(page.id)
    }
    fn input(&self, now: f64, event: &[Vec<u8>]) -> Option<Vec<u8>> {
        let input = packed(&[Self::surface(now), list(&[]), list(&[int(0), int(0), int(0)]), list(&[list(event)])]);
        let result = loom_page_input(self.0, input.as_ptr(), input.len());
        if result.state == REFUSED { return None }
        Some(read(result))
    }
    fn named(&self, name: &str, found: i64) -> bool {
        self.input(0.1, &[int(16), string(name), int(found)]).unwrap()[4] & 1 != 0
    }
    fn index(&self, index: i64) -> bool {
        self.input(0.1, &[int(16), int(index)]).unwrap()[4] & 1 != 0
    }
    fn focused(&self) -> Option<(Kind, String, [usize; 2], usize, bool)> {
        crate::with_page_snapshot(self.0, |snapshot| {
            let (instance, field) = snapshot.layout.focused_field()?;
            let kind = Kind::from_code(snapshot.session.instances().get(instance as usize)?.kind)?;
            let edit = &field.edit;
            Some((kind, edit.text().to_owned(), [edit.anchor(), edit.caret()], edit.undo_depth(), edit.can_redo()))
        }).unwrap()
    }
    fn typed(&self, text: &str) -> bool {
        self.input(0.2, &[int(12), string(text)]).unwrap()[4] & 1 != 0
    }
}
impl Drop for Page {
    fn drop(&mut self) { assert!(loom_bridge_free(self.0)); }
}

#[test]
fn hosted_search_field_named_focus_matches_index() {
    let source = r#"state find = ""
SearchField("Search", text: $find).id("find").frame(width: 280, height: 30)"#;
    let index = Page::open(source);
    assert!(index.index(0));
    let before = index.focused();
    assert_eq!(before, Some((Kind::SearchField, String::new(), [0, 0], 0, false)));
    assert!(index.typed("x"));
    let named = Page::open(source);
    let handled = named.named("find", 0);
    println!("named handled {handled}; index before {before:?}, named before {:?}", named.focused());
    assert!(handled);
    assert_eq!(named.focused(), before);
    assert!(named.typed("x"));
    assert_eq!(named.focused(), index.focused());
}

#[test]
fn hosted_search_field_named_focus_preserves_disabled_hidden_and_text_fields() {
    let page = Page::open(r#"state text = "abc"
state find = "one"
VStack(spacing: 0) {
    SearchField("Off").id("off").disabled(true).frame(width: 280, height: 30)
    SearchField("Hidden").hidden(true).id("hidden").frame(width: 280, height: 30)
    VStack { SearchField("Nested").id("nested").frame(width: 280, height: 30) }.hidden(true)
    if false { SearchField("Absent").id("absent").frame(width: 280, height: 30) }
    HStack { SearchField("Search", text: $find).frame(width: 280, height: 30) }.id("row")
    TextField("Name", text: $text).id("text").frame(width: 280, height: 30)
}"#);
    for unavailable in ["off", "hidden", "nested", "absent", "missing"] {
        assert!(!page.named(unavailable, 0));
        assert!(page.focused().is_none());
    }
    assert!(page.named("text", 1));
    let text = page.focused().unwrap();
    assert_eq!((text.0, text.1.as_str(), text.2), (Kind::TextField, "abc", [0, 3]));
    for unavailable in ["off", "hidden", "nested", "absent", "missing"] {
        assert!(!page.named(unavailable, 0));
        assert_eq!(page.focused(), Some(text.clone()));
    }
    assert!(page.named("row", 1));
    let search = page.focused().unwrap();
    assert_eq!((search.0, search.1.as_str(), search.2), (Kind::SearchField, "one", [0, 3]));
    assert!(!page.named("row", 2));
    assert_eq!(page.focused(), Some(search.clone()));
    assert!(page.named("", 1));
    assert_eq!(page.focused(), Some(search));
}
