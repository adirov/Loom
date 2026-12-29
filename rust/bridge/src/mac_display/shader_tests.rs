use super::*;
use crate::page::{Output, motion_tests, step};
use std::cell::Cell;

fn update(name: &str) -> bool {
    thread_local! { static SENT: Cell<bool> = const { Cell::new(false) }; }
    extern "C" fn note(target: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if event == 2 && id == target as u64 { SENT.set(true); }
        true
    }
    let page = motion_tests::page(include_str!("../../../runtime/tests/fixtures/shader-update.txt").trim());
    let display = open().id;
    let state = find::<Mutex<Presenter>>(display).unwrap();
    let shader = || {
        let state = state.lock().unwrap();
        let (id, node) = state.previous.nodes.iter().find(|(_, n)| n.name == name).unwrap();
        (*id, node.instance)
    };
    assert_eq!(present(display, page, 2., 0, note), Some(1));
    let (id, before) = shader();
    SENT.set(false);
    let update = motion_tests::packet(Some(true), None);
    assert_eq!(step(page, Some(&update), Output::Advance).state, crate::DONE);
    assert_eq!(present(display, page, 2., id as usize, note), Some(1));
    let (after_id, after) = shader();
    assert_eq!(id, after_id);
    assert_eq!(before != after, name == "aurora");
    assert!(crate::free(display) && crate::free(page));
    SENT.get()
}

#[test]
fn replacing_thirty_glyph_instances_and_the_atlas_with_eight_letters_updates_the_title() {
    assert!(update("walletAmountGlyph"));
}

#[test]
fn changing_only_the_bevel_pass_scale_updates_the_card() {
    assert!(update("walletCardClear"));
}

#[test]
fn an_index_change_alone_does_not_update_the_shader() {
    assert!(!update("aurora"));
}

#[test]
fn a_single_identity_blur_binds_its_source_without_a_piece() {
    let page = motion_tests::test_page(r##"
        ZStack {
            ZStack { Rect().fill("#3187ee") }.frame(width: 21, height: 21)
                .layerEffect("identity", passes: [["blur": [11, 7], "edge": "extend"]])
            ZStack { Rect().fill("#3187ee") }.frame(width: 21, height: 21)
                .layerEffect("identity", passes: [["blur": 2, "scale": [1, 0.5], "linear": true, "within": [1, 2, 10, 12]]])
            ZStack { Rect().fill("#3187ee") }.frame(width: 21, height: 21)
                .layerEffect("identity", passes: [["blur": 3], ["blur": 4]])
        }
    "##);
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let display = open().id;
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(display).unwrap();
    let state = state.lock().unwrap();
    let layers: Vec<_> = state.previous.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == 41).collect();
    assert_eq!(layers.len(), 3);
    assert!(layers.iter().all(|n| !n.children.is_empty()));
    assert_eq!(layers[0].style.args, [11., 7., 1., 1., 1., 2.]);
    assert_eq!(layers[1].style.args, [2., 2., 1., 0.5, 7., 2.]);
    assert_eq!(layers[1].style.color, [1., 2., 10., 12.]);
    assert_eq!(layers.iter().map(|n| n.style.flags & LAYER_BLUR != 0).collect::<Vec<_>>(), [true, true, false]);
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn fill_resources_carry_the_rust_program_arguments_and_leave_the_node_addressable() {
    let page = motion_tests::page(include_str!("../../../runtime/tests/fixtures/shader-update.txt").trim());
    check_shader_resources(page, 29);
}

#[test]
fn scatter_binds_its_program_and_keeps_the_source_group() {
    let page = motion_tests::test_page(r##"
        ZStack { Rect().fill("#3187ee") }.frame(width: 90, height: 30)
            .layerEffect("scatter", [1], [0.444], [1, 0], [168, 0.5], [0, -480], [0.35, 0.75, 0.7, 0.356], animated: true)
    "##);
    check_shader_resources(page, 41);
}

fn check_shader_resources(page: u64, kind: u32) {
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let plates: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == kind).collect();
    assert!(!plates.is_empty());
    for node in plates {
        if kind == 41 {
            assert_eq!(node.name, "scatter");
            assert!(!node.children.is_empty());
        }
        assert_ne!(node.instance, node.resource_instance);
        let mut bytes = [0; 8192];
        let reply = crate::page::element_into(page, node.resource_instance, &mut bytes);
        assert_eq!((reply.state, reply.id, bytes[0]), (crate::DONE, 0, 255));
        let args = &bytes[reply.length - 32 * 8..reply.length];
        assert!(args.chunks_exact(8).zip(&node.operands[1..]).all(|(a, v)| a == v.to_le_bytes()));
    }
    assert!(crate::free(page));
}

#[test]
fn a_view_that_a_shader_shows_has_one_layer_with_all_that_is_inside() {
    let layers = |shown: &str, pin: &str| {
        let page = motion_tests::test_page(&format!(r##"
            ZStack {{
                VStack {{
                    Rect().frame(width: 18, height: 12).fill("#ff3040")
                    Rect().frame(width: 14, height: 14).fill("#2060ff")
                }}{pin}.id("source")
                MetalView("aurora", textures: [["element": "{shown}"]]).frame(width: 48, height: 40)
            }}
        "##));
        extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
            true
        }
        let display = open().id;
        assert_eq!(present(display, page, 2., 0, accept), Some(1));
        let state = find::<Mutex<Presenter>>(display).unwrap();
        let holders = state.lock().unwrap().previous.nodes.iter().filter(|(_, n)| n.style.kind == HELD).map(|(_, n)| n.children.len()).collect::<Vec<_>>();
        assert!(crate::free(display) && crate::free(page));
        holders
    };
    assert_eq!(layers("source", ""), [2]);
    assert!(layers("source", r#".rowPin(id: "a", from: 0, until: 1, line: 0)"#).is_empty());
    assert!(layers("missing", "").is_empty());
}

#[test]
fn a_tint_of_an_outline_is_told_in_linear_light() {
    let page = motion_tests::test_page(r##"ZStack { Rect().fill("black").frame(width: 12, height: 12) }.alphaMorphology(radius: 2, color: "#FF8040")"##);
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let display = open().id;
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(display).unwrap();
    let state = state.lock().unwrap();
    let tint = state.previous.nodes.iter().find(|(_, n)| n.style.kind == 26).map(|(_, n)| n.operands[n.operands.len() - 3..].to_vec()).unwrap();
    assert!(tint.iter().zip([1., 0.21586, 0.05127]).all(|(a, b)| (a - b).abs() < 1e-4), "{tint:?}");
    assert!(crate::free(display) && crate::free(page));
}
