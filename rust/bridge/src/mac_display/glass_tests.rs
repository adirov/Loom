use super::*;
use crate::page::motion_tests::{nesting_page, test_page};

fn collect(source: &str) -> Tree {
    collected(test_page(source))
}

fn collected(page: u64) -> Tree {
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
fn a_mask_counts_a_wallpaper_and_its_pattern_as_one_layer() {
    let paper = r##"Rect().gradient(type: "wallpaper", colors: ["#ff0000", "#0000ff"], pattern: "pattern", patternSize: [40, 40]).frame(width: 100, height: 100)"##;
    let shape = r##"Rect().fill("#000000").frame(width: 60, height: 60)"##;
    for (content, mask, expected) in [(paper, shape, [1, 2]), (paper, "Spacer()", [1, 1]), (shape, paper, [1, 2]), (paper, paper, [1, 2])] {
        let tree = collect(&format!("ZStack {{ {content}.mask {{ {mask} }} }}"));
        let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
        let masked = &tree.nodes.iter().find(|(_, n)| n.style.kind == 19).unwrap().1;
        assert_eq!([masked.style.args[0] as usize, masked.children.len()], expected, "{content} {mask}");
        assert_eq!(node(masked.children[0]).style.kind, if content == paper { 42 } else { 28 });
        let patterns = tree.nodes.iter().filter(|(_, n)| n.style.kind == 42).map(|(_, n)| n.children.len()).collect::<Vec<_>>();
        assert_eq!(patterns, vec![1; [content, mask].iter().filter(|&&part| part == paper).count()]);
    }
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
fn an_unblended_group_leaves_the_covered_pane_in_paint_order() {
    let tree = collect(r#"ZStack(alignment: .topLeading) {
        Rect().fill(.accent).frame(width: 60, height: 24)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10).offsetY(40)
    }.frame(width: 160, height: 100).glassGroup()"#);
    let group = &tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap().1;
    assert_eq!(group.children.len(), 1);
    let pane = tree.nodes.iter().find(|(id, _)| group.children.contains(id)).unwrap();
    assert_eq!(pane.1.style.frame[1], 40.);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 2);
}

#[test]
fn pressing_a_card_keeps_panes_at_rest_and_scales_about_the_card_center() {
    let mut tree = Tree::default();
    let mut card = Node::default();
    card.style.kind = 6;
    card.style.flags = 4;
    card.style.frame = [140., 110., 120., 80.];
    card.style.args = [1.05, 0., 0., 1.05, -3., -2.];
    tree.nodes.push((1, card));
    let frame = [218., 152., 20., 20.];
    let groups = [(0, 1, 0), (1, 0, 0)];
    let GroupedPanel { frame: resting, press, .. } = grouped_panel(&tree, &groups, 0, 1, 0, frame, 5., |_| Some(1.1)).unwrap();
    assert_eq!(resting, frame);
    assert_eq!(press[0], 1.1);
    assert!((press[1] - 2.8).abs() < 1e-8 && (press[2] - 1.2).abs() < 1e-8);
    tree.nodes[0].1.style.flags = 0;
    assert!(grouped_panel(&tree, &groups, 0, 1, 0, frame, 5., |_| None).is_none());
}

#[test]
fn an_entering_pane_stays_in_its_blending_group_and_carries_its_fade() {
    let mut tree = Tree::default();
    let mut fade = Node::default();
    fade.style.kind = 5;
    fade.style.args[0] = 0.25;
    tree.nodes.push((1, fade));
    let frame = [20., 14., 40., 40.];
    let groups = [(0, 1, 0), (1, 0, 0)];
    let pane = grouped_panel(&tree, &groups, 0, 1, 0, frame, 5., |_| None).unwrap();
    assert_eq!((pane.frame, pane.opacity), (frame, 0.25));
    assert!(grouped_panel(&tree, &groups, 0, 1, 0, frame, 0., |_| None).is_none());
}

#[test]
fn only_plain_ancestors_share_their_glass_group_with_nested_panes() {
    let tree = collect(r#"ZStack {
        ZStack {}.frame(width: 40, height: 40).glass(radius: 16).aboveNatives()
        ZStack { ZStack {}.frame(width: 20, height: 20).glass(radius: 10) }
            .frame(width: 40, height: 40).glass(radius: 16, interactive: true)
        ZStack { ZStack {}.frame(width: 20, height: 20).glass(radius: 10) }
            .frame(width: 40, height: 40).glass(radius: 16)
    }.glassGroup(spacing: 5)"#);
    let group = &tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap().1;
    assert_eq!(group.children.len(), 3);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 5);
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

#[test]
fn a_held_or_pinned_row_stays_in_the_content_of_its_mask() {
    use crate::page::motion_tests::hosted;
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = |pin: &str| hosted(test_page(&format!(r##"
        ScrollView {{ VStack(spacing: 0) {{
            for i in range(3) key i {{ ZStack {{ Rect().fill("#dddddd").frame(width: 100, height: 40) }}{pin} }}
        }}.mask {{ Rect().fill("#000000").frame(width: 60, height: 120) }} }}.fillHeight()
    "##)));
    let pinned = page(".rowPin(id: str(i), from: i, until: i + 1, line: 0)");
    let plain = page("");
    let rows: Vec<_> = with_page_snapshot(plain, |s| {
        s.session.instances().iter().filter(|one| one.kind == Kind::ZStack as u8).map(|one| one.identity.0).collect()
    }).unwrap();
    for (page, held, holders) in [(plain, None, 0), (plain, Some(rows[0]), 1), (plain, Some(rows[2]), 1), (pinned, None, 3)] {
        let id = open().id;
        if let Some(row) = held {
            hold(id, row, true);
        }
        assert_eq!(present(id, page, 2., 0, accept), Some(1));
        let state = find::<Mutex<Presenter>>(id).unwrap();
        let state = state.lock().unwrap();
        let nodes = &state.previous.nodes;
        assert_eq!(nodes.iter().filter(|(_, node)| matches!(node.style.kind, HELD | PINNED)).count(), holders);
        let mask = &nodes.iter().find(|(_, node)| node.style.kind == 19).unwrap().1;
        if page == pinned {
            assert_eq!((mask.style.args[0], mask.children.len()), (1., 2));
            let content = &nodes.iter().find(|(id, _)| *id == mask.children[0]).unwrap().1;
            assert_eq!(content.style.kind, PIN_SCROLL);
            assert_eq!(content.children, nodes.iter().filter(|(_, n)| n.style.kind == PINNED).map(|(id, _)| *id).collect::<Vec<_>>());
        } else {
            assert_eq!((mask.style.args[0], mask.children.len()), (3., 4), "{holders} {held:?}");
        }
        drop(state);
        assert!(crate::free(id));
    }
    assert!(crate::free(plain) && crate::free(pinned));
}

#[test]
fn pins_in_a_stencil_scroll_separately_from_its_content() {
    let tree = collected(crate::page::motion_tests::hosted(test_page(r##"
        ZStack {
            Rect().fill("#dddddd").frame(width: 80, height: 40).rowPin(id: "a", from: 0, line: 0)
        }.mask {
            Rect().fill("#000000").frame(width: 60, height: 40).rowPin(id: "b", from: 1, line: 0)
        }
    "##)));
    let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
    let mask = &tree.nodes.iter().find(|(_, n)| n.style.kind == 19).unwrap().1;
    assert_eq!((mask.style.args[0], mask.children.len()), (1., 2));
    for &id in &mask.children {
        assert_eq!(node(id).style.kind, PIN_SCROLL);
        assert_eq!(node(id).children.len(), 1);
        assert_eq!(node(node(id).children[0]).style.kind, PINNED);
    }
}

#[test]
fn a_forced_blur_sits_above_the_panels_background_and_below_its_children() {
    let tree = collect(r##"
        ZStack {
            Rect().fill("#ff0000").frame(width: 10, height: 10)
        }.frame(width: 340, height: 138).background("#ffffff80").cornerRadius(20)
            .backdrop(["material": "glass", "radius": 20, "tint": "card@0.35", "appearance": "dark", "shadow": false, "border": false, "forceBlur": true])
    "##);
    let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
    let layers = node(0).children.iter().map(|&id| node(id)).collect::<Vec<_>>();
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[1].style.kind, 40);
    assert_eq!(layers[0].style.frame, layers[1].style.frame);
    assert_eq!(&layers[0].style.color[..3], &[1.; 3]);
    assert_eq!(layers[2].style.color, [1., 0., 0., 1.]);
}

#[test]
fn a_nesting_surface_holds_group_content_and_lensed_content() {
    let source = |spacing: u32, lensing: bool| format!(r##"ZStack(alignment: .topLeading) {{
        ZStack(alignment: .topLeading) {{
            ZStack {{ Rect().fill("#ff0000").frame(width: 10, height: 10) }}.frame(width: 40, height: 40).glass(radius: 20)
            ZStack {{}}.frame(width: 40, height: 40).glass(radius: 12).margin(leading: 50)
        }}.frame(width: 90, height: 40).glassGroup(spacing: {spacing}).margin(leading: 8, top: 12)
        ZStack {{ Rect().fill("#0000ff").frame(width: 10, height: 10) }}.frame(width: 40, height: 40)
            .glass(radius: 8, contentLensing: {lensing}).margin(leading: 120, top: 12)
    }}.fillWidth().fillHeight()"##);
    let node = |tree: &Tree, id: u64| tree.nodes.iter().find(|n| n.0 == id).unwrap().1.clone();
    for spacing in [0, 8] {
        for lensing in [false, true] {
            let tree = collected(nesting_page(&source(spacing, lensing)));
            let children = node(&tree, 0).children;
            assert_eq!(children.len(), if lensing { 2 } else { 3 });
            let group = node(&tree, children[0]);
            assert_eq!((group.style.kind, group.style.flags, group.style.args[0]), (GLASS_GROUP, 1, f64::from(spacing)));
            assert_eq!(group.style.frame, [8., 12., 90., 40.]);
            let panels = group.children.iter().map(|&id| node(&tree, id)).filter(|n| n.style.kind == 40).collect::<Vec<_>>();
            assert_eq!(panels.iter().map(|n| (n.style.frame[0], n.style.args[4])).collect::<Vec<_>>(), [(8., 20.), (58., 12.)]);
            assert_eq!((panels[0].style.flags, panels[0].children.len(), panels[1].children.len()), (3, 1, 0));
            let alone = node(&tree, children[1]);
            assert_eq!((alone.style.kind, alone.style.flags, alone.children.len()), (40, if lensing { 3 } else { 2 }, usize::from(lensing)));
        }
    }
    let tree = collect(&source(0, true));
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 40 || n.children.is_empty() && n.style.flags == 0));
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != GLASS_GROUP || n.style.flags == 0));
}

#[test]
fn row_pin_layers_cover_their_own_boxes_in_page_coordinates() {
    let tree = collect(r##"ZStack(alignment: .topLeading) {
        Rect().fill("#aaddff").frame(width: 36, height: 36).margin(leading: 12)
            .rowPin(id: "photo", from: 0, to: 4, edge: .bottom)
        Rect().fill("#ffaa55").frame(width: 110, height: 24).margin(leading: 125)
            .rowPin(id: "header", from: 0, to: 19, line: 8)
    }.fillWidth().fillHeight()"##);
    let pins = tree.nodes.iter().filter(|(_, n)| n.style.kind == PINNED).map(|(_, n)| n.style.frame).collect::<Vec<_>>();
    assert_eq!(pins, [[12., 0., 36., 36.], [125., 0., 110., 24.]]);
}

#[test]
fn inactive_motion_tracks_keep_the_interactive_panes_in_one_blending_group() {
    let tree = collect(r#"
        ZStack(alignment: .topLeading) {
            for m in [["id": "clip", "x": 0, "w": 40], ["id": "field", "x": 46, "w": 120], ["id": "voice", "x": 172, "w": 40]] key m.id {
                ZStack {}.frame(width: m.w, height: 40).glass(radius: 20, interactive: true)
                    .margin(leading: m.x).id(m.id)
                    .keyframes(scale: [], x: [], y: [], opacity: [], duration: 0, curve: "linear")
            }
            ZStack {}.frame(width: 40, height: 40).glass(radius: 20).keyframes(scale: [1, 2], duration: 1)
        }.frame(width: 212, height: 40).glassGroup(spacing: 5)
    "#);
    let groups = tree.nodes.iter().filter(|(_, n)| n.style.kind == GLASS_GROUP).collect::<Vec<_>>();
    assert_eq!(groups.len(), 1);
    let group = &groups[0].1;
    assert_eq!(group.style.args[0], 5.);
    assert_eq!(group.children.len(), 3);
}
