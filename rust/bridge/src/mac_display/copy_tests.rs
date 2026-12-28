use super::{Copies, Presenter, ROOTS, Style, is_root, last_layer, open, present, route, slide};
use crate::page::{Output, motion_tests, step};
use std::sync::Mutex;

extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    true
}

const FOUR: &str = "4c4f4f4d06000c00026f6e05636f756e7401780564656c617905616c7068610723666630303030056375727665086475726174696f6e06726570656174066c696e65617202676f0104070809030001010200020a01000804000308070500030400031400049a9999999999b93f0004000000000000d03f05010c0402030405010001010100000102110004110005060a0003140b00031448000800050a030202060203000314000200030a0003500b000350530100010001010b000000070000";

type Layers = Vec<(u64, Style, Vec<u64>)>;

fn frame(presenter: &mut Presenter, page: u64) -> Layers {
    let tree = crate::with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten();
    let tree = tree.unwrap_or_else(|| panic!("refused {}", presenter.reason));
    let layers = tree.nodes.iter().map(|(id, node)| (*id, node.style.clone(), node.children.clone())).collect();
    presenter.previous = tree;
    layers
}

#[test]
fn copies_with_a_delay_are_layers_with_their_own_place_and_opacity() {
    let page = motion_tests::page(FOUR);
    let mut presenter = Presenter::default();
    let first = frame(&mut presenter, page);
    let copies = |layers: &Layers| -> Vec<(u64, [f64; 6], f64, Vec<u64>)> {
        let shown = layers.iter().filter(|(_, style, _)| style.kind == 6 && style.flags & 64 != 0);
        shown.map(|(id, style, children)| (*id, style.args, style.color[3], children.clone())).collect()
    };
    let four = copies(&first);
    assert_eq!(four.iter().map(|copy| copy.1[4]).collect::<Vec<_>>(), [0., 10., 20., 30.]);
    assert_eq!(four.iter().map(|copy| copy.2).collect::<Vec<_>>(), [1., 0.75, 0.5, 0.25]);
    assert!(four.iter().all(|copy| copy.1[..4] == [1., 0., 0., 1.] && copy.3.len() == 1));
    let boxes = presenter.previous.nodes.iter().filter(|(_, node)| node.style.kind == 28);
    let names: std::collections::HashSet<_> = boxes.map(|(_, node)| node.identity).collect();
    assert_eq!(names.len(), 4);
    let next = frame(&mut presenter, page);
    assert_eq!(copies(&next), four);
    let answer = step(page, Some(&motion_tests::packet(Some(false), None)), Output::Host);
    assert_eq!(answer.state, crate::DONE);
    let last = frame(&mut presenter, page);
    assert_eq!(copies(&last), four[..2]);
    let gone: Vec<_> = four[2..].iter().flat_map(|copy| [copy.0, copy.3[0]]).collect();
    assert!(last.iter().all(|(id, ..)| !gone.contains(id)));
    assert!(last.iter().all(|(id, ..)| next.iter().any(|old| old.0 == *id)));
    assert!(crate::free(page));
}

#[test]
fn a_copy_keeps_its_number_when_another_one_draws_nothing() {
    let mut copies = Copies::default();
    let mut numbers = Vec::new();
    for (start, end) in [(3, 5), (5, 6), (6, 9)] {
        copies.open(7, start, end);
        numbers.push(copies.at(end - 1));
    }
    assert_eq!(numbers, [1, 2, 3]);
    assert_eq!(copies.at(9), 0);
    copies.open(7, 12, 20);
    assert_eq!(copies.at(12), 1);
    copies.open(8, 13, 15);
    let inner = copies.at(13);
    copies.open(8, 15, 17);
    assert_eq!(copies.at(15), inner + 1);
    assert!(inner > 3);
    assert_eq!((copies.at(17), copies.at(20)), (1, 0));
}

#[test]
fn a_scroll_area_in_copies_moves_in_every_copy_and_never_slides_alone() {
    let page = motion_tests::page("4c4f4f4d06000500072330306161303005636f756e740564656c617901780103020304000000010102000005110003110005010a0003500b00033c001000022700060903000302030403060308030a030c030e0310280100010000000001010c00020a0003500b00037801020200030a0003500b000378530008000306049a9999999999b93f03640103040000070000");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let tops = || -> [Vec<f64>; 2] {
        let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        let state = state.lock().unwrap();
        let boxes = state.previous.nodes.iter().filter(|(_, node)| node.style.kind == 28);
        let holders = state.previous.nodes.iter().filter(|(_, node)| node.style.inner != [0.; 2]);
        [boxes.map(|(_, node)| node.style.frame[1]).collect(), holders.map(|(_, node)| node.style.inner[1]).collect()]
    };
    let before = tops();
    let scroll = crate::with_page_snapshot(page, |s| {
        let kind = |at: &usize| s.session.instances()[*at].kind == loom_runtime::layout::tree::Kind::Scroll as u8;
        (0..s.session.instances().len()).find(kind).unwrap() as u32
    })
    .unwrap();
    assert_eq!(slide::slide(id.id, page, scroll, 7., 2., 0, accept), Some(false));
    let answer = step(page, Some(&motion_tests::packet(None, Some(scroll))), Output::Host);
    assert_eq!(answer.state, crate::DONE);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let after = tops();
    assert_ne!(before, after);
    for shown in &after {
        assert!(!shown.is_empty() && shown.len().is_multiple_of(3));
        let mut copies = shown.chunks(shown.len() / 3);
        let first = copies.next().unwrap();
        assert!(copies.all(|copy| copy == first));
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn an_element_shown_by_the_app_is_found_in_copies() {
    let page = motion_tests::page(FOUR);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let node = crate::with_page_snapshot(page, |s| s.session.instances().last().unwrap().node.0).unwrap();
    assert_eq!(route(id.id, page, 0, Some((node, 0))), Some(()));
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let nodes = &state.previous.nodes;
    let boxes: Vec<_> = nodes.iter().filter(|(_, node)| node.style.kind == 28).map(|(id, _)| *id).collect();
    assert_eq!(boxes.len(), 4);
    let routed = nodes.iter().filter(|(id, _)| is_root(*id)).skip(ROOTS.len());
    assert!(routed.map(|(_, node)| node.children.len()).sum::<usize>() > 0);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_scroll_area_knows_its_frame_and_its_last_layer() {
    let frame = |page, scroll| crate::page::scroll_frame(page, scroll, Default::default()).map(|f| [f.x, f.y, f.width, f.height]);
    let page = motion_tests::page("4c4f4f4d06000500072330306161303005636f756e740564656c617901780103020304000000010102000005110003110005010a0003500b00033c001000022700060903000302030403060308030a030c030e0310280100010000000001010c00020a0003500b00037801020200030a0003500b000378530008000306049a9999999999b93f03640103040000070000");
    let id = open();
    let (scroll, count) = crate::with_page_snapshot(page, |s| {
        let list = s.session.instances();
        let kind = |at: &usize| list[*at].kind == loom_runtime::layout::tree::Kind::Scroll as u8;
        ((0..list.len()).find(kind).unwrap() as u32, list.len() as u32)
    })
    .unwrap();
    assert_eq!(last_layer(id.id, page, scroll), None);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let last = last_layer(id.id, page, scroll).unwrap();
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let nodes = &state.previous.nodes;
    let holder = nodes.iter().find(|(_, node)| node.children.contains(&last)).unwrap();
    assert_eq!((holder.1.instance, holder.1.children.last()), (scroll, Some(&last)));
    assert_eq!(Some(holder.1.style.frame), frame(page, scroll));
    drop(state);
    assert_eq!((last_layer(id.id, page, count), frame(page, count)), (None, None));
    assert!(crate::free(id.id) && crate::free(page));
}

extern "C" fn count(sent: usize, action: u32, _: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    if action == 2 {
        crate::find::<Mutex<Vec<u32>>>(sent as u64).unwrap().lock().unwrap().push(style.kind);
    }
    true
}

#[test]
fn a_new_picture_of_the_host_does_not_send_the_texts_again() {
    let source = r#"VStack { Text("One") Image("photo").frame(width: 20, height: 20) Text("Two") }"#;
    let hex: String = motion_tests::test_document(source).iter().map(|byte| format!("{byte:02x}")).collect();
    let page = crate::page::host::tests::hosted(&hex, 1);
    let id = open();
    let sent = crate::keep(|_| 0, || Some(Mutex::new(Vec::<u32>::new()))).id;
    let shown = |resources: u8| {
        let mut packet = motion_tests::packet(None, None);
        packet[78] = resources;
        assert_ne!(step(page, Some(&packet), Output::Host).state, crate::FAILED);
        assert_eq!(present(id.id, page, 2., sent as usize, count), Some(1));
        let list = crate::find::<Mutex<Vec<u32>>>(sent).unwrap();
        let mut kinds: Vec<_> = list.lock().unwrap().drain(..).filter(|kind| matches!(kind, 9 | 10)).collect();
        kinds.sort_unstable();
        kinds
    };
    assert_eq!(shown(1), [9, 9, 10]);
    assert_eq!(shown(2), [10]);
    assert_eq!(shown(3), [10]);
    assert!(crate::free(id.id) && crate::free(page) && crate::free(sent));
}

#[test]
fn a_badge_updates_with_the_palette_but_ignores_a_new_picture() {
    let source = r##"VStack { Text { Span(" BETA ").badge(.accent).color("#ffffff").size(11).weight("bold") } }"##;
    let page = crate::page::host::tests::hosted_document(&motion_tests::test_document(source), 1);
    let id = open();
    let sent = crate::keep(|_| 0, || Some(Mutex::new(Vec::<u32>::new()))).id;
    let shown = |dark: bool, resources: u8| {
        let mut packet = motion_tests::packet(None, None);
        packet[60] = u8::from(dark);
        packet[78] = resources;
        assert_ne!(step(page, Some(&packet), Output::Host).state, crate::FAILED);
        let changed = present(id.id, page, 2., sent as usize, count).unwrap();
        let list = crate::find::<Mutex<Vec<u32>>>(sent).unwrap();
        (changed, list.lock().unwrap().drain(..).filter(|kind| *kind == 9).count())
    };
    assert_eq!(shown(false, 1), (1, 1));
    assert_eq!(shown(false, 2), (0, 0));
    assert_eq!(shown(true, 3), (1, 1));
    assert_eq!(shown(true, 4), (0, 0));
    assert_eq!(shown(false, 4), (1, 1));
    assert!(crate::free(id.id) && crate::free(page) && crate::free(sent));
}
