use super::*;
use crate::page::motion_tests::test_page;

fn collect(source: &str) -> Tree {
    let page = test_page(source);
    let mut presenter = Presenter::default();
    let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten();
    assert!(crate::free(page));
    tree.unwrap_or_else(|| panic!("{}", presenter.reason))
}

#[test]
fn a_translated_group_has_its_own_size_even_when_the_contents_overflow() {
    let tree = collect(r##"ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            Rect().fill("#aaddff").frame(width: 100, height: 100).offset(x: -20, y: -20)
            Rect().fill("#ffffff").frame(width: 12, height: 15)
        }.frame(width: 60, height: 60).opacity(0.75).offset(x: 40, y: 10).id("group")
    }"##);
    for kind in [5, 6] {
        let group = tree.nodes.iter().find(|(_, n)| n.style.kind == kind).unwrap();
        assert_eq!(&group.1.style.frame[2..], &[60., 60.]);
    }
}

#[test]
fn glass_is_below_the_contents_and_limited_to_its_own_group() {
    let tree = collect(include_str!("../../../../Tests/Fixtures/rust-page-glass.loom"));
    let node = |id: &u64| &tree.nodes.iter().find(|n| n.0 == *id).unwrap().1;
    let children = &node(&0).children;
    let group = node(&children[0]);
    assert_eq!(group.style.kind, GLASS_GROUP);
    assert_eq!(group.style.frame, [8., 12., 212., 40.]);
    assert_eq!(group.children.iter().map(|id| node(id).style.frame[0]).collect::<Vec<_>>(), [0., 46., 172.]);
    assert!(group.children.iter().all(|id| node(id).style.kind == 40));
    assert_eq!(children.len(), 3);
    assert_eq!(node(&children[2]).style.kind, 40);
}

#[test]
fn a_mask_counts_the_glass_container_once_and_keeps_both_shapes_in_the_stencil() {
    let tree = collect(include_str!("../../../../Tests/Fixtures/rust-masked-glass.loom"));
    let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
    let mask = &tree.nodes.iter().find(|(_, n)| n.style.kind == 19).unwrap().1;
    let group = node(mask.children[0]);
    assert_eq!(group.style.kind, GLASS_GROUP);
    assert_eq!(group.children.len(), 2);
    assert_eq!(mask.style.args[0], 1.);
    assert_eq!(mask.children.len(), 3);
}

#[test]
fn segments_paint_their_glass_only_once() {
    let tree = collect(r#"
        Segments(titles: ["Posts", "Media", "Files"], selected: 1, fit: true)
            .glass(radius: 20, tintAlpha: 0.3).frame(width: 220, height: 40)
    "#);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 13).count(), 1);
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 40));
}

#[test]
fn no_container_for_empty_or_baked_glass() {
    for source in [
        "Rect().fill(.accent).frame(width: 10, height: 10)",
        "ZStack { Rect().fill(.accent).frame(width: 10, height: 10) }.glassGroup(spacing: 5)",
        r#"ZStack { Rect().frame(width: 20, height: 20).glass(radius: 10, look: "baked") }.glassGroup(spacing: 5)"#,
    ] {
        assert!(collect(source).nodes.iter().all(|(_, n)| n.style.kind != GLASS_GROUP));
    }
}

#[test]
fn chat_header_and_composer_do_not_merge_with_each_other_or_with_the_tab_bar() {
    let tree = collect(r#"
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                Rect().fill(.accent).frame(width: 20, height: 12)
                ZStack { Rect().fill(.accent).frame(width: 20, height: 12) }.frame(width: 124, height: 40).glass(radius: 20, interactive: true)
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20, interactive: true)
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20, interactive: true)
            }.glassGroup(spacing: 5)
            ZStack { Rect().frame(width: 20, height: 20).glass(radius: 10) }.glassGroup(spacing: 8)
            ZStack { Rect().fill(.accent).frame(width: 20, height: 12) }.frame(width: 260, height: 48).glass(radius: 24, tintAlpha: 0.15)
            ZStack { Rect().fill(.accent).frame(width: 20, height: 12) }.frame(width: 120, height: 40).glass(radius: 20).aboveNatives()
        }
    "#);
    let groups = tree.nodes.iter().filter(|(_, n)| n.style.kind == GLASS_GROUP).collect::<Vec<_>>();
    assert_eq!(groups.iter().map(|(_, n)| (n.style.args[0], n.children.len())).collect::<Vec<_>>(), [(5., 3), (8., 1)]);
    let root = &tree.nodes.iter().find(|n| n.0 == 0).unwrap().1;
    assert_eq!(root.children[0], groups[0].0);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 6);
}

#[test]
fn text_and_image_backdrops_have_their_own_paint_and_change_independently() {
    use crate::page::{
        element_into, host::tests::hosted_document, motion_tests::test_document, with_display,
    };
    let doc = test_document(
        r#"VStack {
        Text("Title").frame(width: 74, height: 40).glass(radius: 20, appearance: "dark")
        Text("Title").frame(width: 74, height: 40).glass(radius: 10, appearance: "light")
        Image("icon").frame(width: 30, height: 30).glass(radius: 12)
    }"#,
    );
    let id = hosted_document(&doc, 1);
    let mut presenter = Presenter::default();
    let tree = with_display(id, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let panels = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 40)
        .collect::<Vec<_>>();
    assert_eq!(panels.len(), 3);
    assert_ne!(panels[0].look, panels[1].look);
    for panel in panels {
        for (resource, glass) in [(panel.resource_instance, true), (panel.instance, false)] {
            let mut bytes = [0; 512];
            let row = element_into(id, resource, &mut bytes);
            assert_eq!(row.state, crate::DONE);
            let row = &bytes[..row.length];
            assert_eq!(row.windows(5).any(|s| s == b"glass"), glass);
            assert_eq!(
                row.windows(5).any(|s| s == b"Title") || row.windows(4).any(|s| s == b"icon"),
                !glass
            );
        }
    }
    assert!(crate::free(id));
}
