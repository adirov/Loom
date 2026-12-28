use super::{Presenter, Style};

pub(super) fn config() -> Vec<u8> {
    let list = |out: &mut Vec<u8>, count: u32| {
        out.push(6);
        out.extend(count.to_le_bytes());
    };
    let mut bytes = b"LPI1".to_vec();
    list(&mut bytes, 4);
    list(&mut bytes, 8);
    for n in [220_i64, 100, 0, 1, 2, 0, 1, 1] {
        bytes.push(3);
        bytes.extend(n.to_le_bytes());
    }
    (0..3).for_each(|_| list(&mut bytes, 0));
    bytes
}

fn boxes() -> Vec<Style> {
    let hex = include_str!("../../../runtime/tests/fixtures/clipped-cards.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    let page: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let id = crate::page::open(Some(&page), 2, Some(&config())).id;
    let mut presenter = Presenter::default();
    let tree = crate::with_page_snapshot(id, |s| presenter.collect(s, 2., &mut None)).flatten();
    assert!(crate::free(id));
    let tree = tree.unwrap_or_else(|| panic!("{}", presenter.reason));
    tree.nodes.into_iter().map(|(_, node)| node.style).filter(|style| style.kind == 4).collect()
}

#[test]
fn a_clipped_card_with_a_colored_shadow_keeps_its_round_corners() {
    let cards = boxes();
    assert_eq!(cards.iter().map(|card| card.radii).collect::<Vec<_>>(), [[16.; 4], [12.; 4]]);
    assert!(cards.iter().all(|card| card.flags & 32 == 0));
    assert_eq!(cards.iter().map(|card| card.args[0]).collect::<Vec<_>>(), [2., 0.]);
}

#[test]
fn patterned_cards_keep_opacity_on_each_picture() {
    let page = crate::page::motion_tests::test_page(r#"
        state shown = false
        ZStack {
            for spot in [1,2,3] key spot {
                if shown { Image("spot").tint(.accent).frame(width: 16, height: 16).opacity(spot / 4) }
            }
        }.frame(width: 180, height: 60).clip()
    "#);
    crate::page::motion_tests::show_with_image(page, "spot", loom_runtime::layout::box_model::Size { width: 16., height: 16. });
    let tree = crate::with_page_snapshot(page, |s| Presenter::default().collect(s, 2., &mut None)).flatten().unwrap();
    assert!(crate::free(page));
    assert!(tree.nodes.iter().all(|(_, node)| node.style.kind != 5));
    let pictures = tree.nodes.iter().map(|(_, node)| &node.style).filter(|s| s.kind == 10 && s.flags & 64 != 0);
    assert_eq!(pictures.map(|s| s.args[0]).collect::<Vec<_>>(), [0.25, 0.5, 0.75]);
}

#[test]
fn scaled_fading_icon_effects_stay_with_the_icon() {
    let page = crate::page::motion_tests::test_page(r##"
        ZStack(alignment: .topLeading) {
            ZStack {
                Rect().fill("#ff0000").frame(width: 30, height: 30)
                Rect().fill("#00ff00").frame(width: 30, height: 30)
            }.frame(width: 30, height: 30).scale(0.5).opacity(0.6).blur(3).margin(leading: 350, top: 700)
        }.frame(width: 420, height: 900)
    "##);
    let tree = crate::with_page_snapshot(page, |s| Presenter::default().collect(s, 2., &mut None)).flatten().unwrap();
    assert!(crate::free(page));
    let styles: Vec<_> = tree.nodes.iter().map(|(_, node)| &node.style).filter(|s| (5..=8).contains(&s.kind)).collect();
    assert_eq!(styles.iter().map(|s| s.kind).collect::<Vec<_>>(), [6, 5, 8]);
    for style in &styles {
        assert_eq!(style.frame, [350., 700., 30., 30.]);
    }
    assert_eq!(styles[0].args, [0.5, 0., 0., 0.5, 7.5, 7.5]);
}
