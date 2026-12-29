use super::{Node, Presenter, Style, open, present};
use crate::page::{Output, motion_tests, step};
use std::sync::Mutex;

const TWO: &str = "4c4f4f4d06000f000573686f776e0665617365496e076f70616369747908726f746174696f6e0178086475726174696f6e067265706561740563757276650723666630303030114d312031204c31392031204c3139203139086f726967696e616c092366666666666666660b6175746f72657665727365097374726f6b65456e6401040d06070e0001010200010d00049a9999999999c93f0003020b020003000003d0050b020003000003120b0200030401000005020c060304050607080003110004110005090a0003280b000314480100001100075000050a7e00050b1400050c150003040a0003280b000328480008000204cdccccccccccf43f02060204000000000000e03f030200000000020001020000070000";

static CHANGES: Mutex<Vec<(u32, u32, usize)>> = Mutex::new(Vec::new());

extern "C" fn count(_: usize, event: u32, _: u64, _: u64, _: u32, style: &Style, _: *const u8, length: usize, _: *const u64, _: usize) -> bool {
    CHANGES.lock().unwrap().push((event, style.kind, length));
    true
}

extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    true
}

fn later(page: u64, seconds: f64) {
    let time = [b"LPI0".as_slice(), &seconds.to_le_bytes()].concat();
    assert_eq!(step(page, Some(&time), Output::Advance).state, crate::DONE);
}

fn moves_on(page: u64) -> bool {
    crate::with_page_snapshot(page, |s| s.moves_on).unwrap()
}

#[test]
fn a_late_title_is_rasterized_at_its_layout_width_throughout_the_animation() {
    let document = motion_tests::test_document(r#"
        state ready = false
        HStack { Text(ready ? "Edit Shortcut" : "").lineLimit(2).textAlign(.center).frame(width: ready ? 87 : 0, height: 17).animation(duration: 0.2, curve: "easeOut") }
    "#);
    let page = crate::page::host::tests::hosted_document(&document, 1);
    let id = open();
    assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    present(id.id, page, 2., 0, accept).unwrap();
    assert_eq!(step(page, Some(&motion_tests::packet(Some(true), None)), Output::Advance).state, crate::DONE);
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    assert!(moves_on(page));
    let width = |time| {
        later(page, start + time);
        present(id.id, page, 2., 0, accept).unwrap();
        let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        let state = state.lock().unwrap();
        state.previous.nodes.iter().find(|(_, n)| n.style.kind == 9 && n.name == "Edit Shortcut").unwrap().1.style.frame[2]
    };
    let first = width(0.05);
    let settled = width(0.3);
    assert_eq!(settled, 87.);
    assert_eq!(first, settled);
    assert!(crate::free(id.id) && crate::free(page));
}

fn playing(handle: u64) -> Vec<(u32, Vec<[f64; 7]>)> {
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let rows = |node: &Node| node.looped.as_ref().map_or_else(Vec::new, |looped| node.loop_rows(&looped.0, looped.1));
    let mut all: Vec<_> = state.previous.nodes.iter().map(|(_, node)| (node.style.kind, rows(node))).filter(|(_, rows)| !rows.is_empty()).collect();
    all.sort_by_key(|(kind, _)| *kind);
    all
}

#[cfg(not(debug_assertions))]
#[test]
fn a_moving_page_opens_lays_out_and_draws_on_a_64k_stack() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            let page = motion_tests::hosted(motion_tests::page(TWO));
            let display = open();
            let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
            later(page, start + 0.5);
            assert_eq!(present(display.id, page, 2., 0, accept), Some(1));
            assert_eq!(playing(display.id).len(), 3);
            let edit = motion_tests::packet(Some(false), None);
            assert_eq!(step(page, Some(&edit), Output::Advance).state, crate::DONE);
            assert_eq!(present(display.id, page, 2., 0, accept), Some(1));
            assert!(crate::free(display.id) && crate::free(page));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_new_list_row_hands_its_loop_to_the_compositor_while_scrolling() {
    use loom_runtime::layout::tree::Kind;
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            List {
                for i in range(40) key i {
                    ZStack {
                        Rect().fill("#dddddd").frame(width: 96, height: 80)
                        if i == 4 {
                            Circle().fill("#3388cc").frame(width: 6, height: 6)
                                .keyframes(y: [0, -4, 0], duration: 0.8, repeat: true)
                        }
                    }
                }.rowHeight(80)
            }
        }.fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    let mut packet = motion_tests::packet(None, Some(scroll));
    let end = packet.len() - 8;
    let mut wakes = 0;
    let mut loops = Vec::new();
    for offset in 1_i64..=48 {
        packet[end..].copy_from_slice(&offset.to_le_bytes());
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        assert!(present(id, page, 2., 0, accept).is_some());
        wakes += usize::from(moves_on(page));
        let shown = playing(id);
        if loops.last() != Some(&shown) {
            loops.push(shown);
        }
    }
    assert!(crate::free(id) && crate::free(page));
    assert_eq!(wakes, 0);
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].len(), 1);
    assert_eq!(loops[0][0].1[0][6], f64::INFINITY);
}

#[test]
fn a_display_callback_can_send_another_loop_while_reading_the_first() {
    extern "C" fn nested(handle: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, bytes: *const u8, length: usize, _: *const u64, _: usize) -> bool {
        extern "C" fn distinct(outer: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, inner: *const u8, len: usize, _: *const u64, _: usize) -> bool {
            len > 0 && outer != inner as usize
        }
        std::panic::catch_unwind(|| {
            let state = crate::find::<Mutex<Presenter>>(handle as u64).unwrap();
            let state = state.lock().unwrap();
            let (_, node) = state.previous.nodes.iter().find(|(_, node)| node.looped.is_some()).unwrap();
            length > 0 && super::send(distinct, bytes as usize, 2, 0, node)
        }).unwrap_or(false)
    }

    let page = motion_tests::hosted(motion_tests::page(TWO));
    let id = open().id;
    later(page, crate::with_page_snapshot(page, |s| s.seconds).unwrap() + 0.5);
    assert_eq!(present(id, page, 2., 0, accept), Some(1));
    let state = crate::find::<Mutex<Presenter>>(id).unwrap();
    let node = state.lock().unwrap().previous.nodes.iter().find(|(_, node)| node.looped.is_some()).unwrap().1.clone();
    assert!(super::send(nested, id as usize, 2, 0, &node));
    assert!(crate::free(id) && crate::free(page));
}

#[test]
fn endless_keyframes_are_sent_once_and_the_page_rests() {
    let page = motion_tests::hosted(motion_tests::page(TWO));
    let id = open();
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    later(page, start + 0.5);
    assert_eq!(present(id.id, page, 2., 0, count), Some(1));
    let shown = playing(id.id);
    assert_eq!(shown.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), [5, 6, 20]);
    let heads = |rows: &[[f64; 7]]| rows.iter().filter(|row| row[0] == 7.).map(|row| (row[1], row[2], row[4], row[5], row[6])).collect::<Vec<_>>();
    assert_eq!(heads(&shown[0].1), [(0., 2., 2., 0., f64::INFINITY)]);
    assert_eq!(heads(&shown[1].1), [(4., 2., 2., 0., f64::INFINITY), (5., 2., 2., 0., f64::INFINITY)]);
    assert_eq!(heads(&shown[2].1), [(8., 2., 1.3, 1., f64::INFINITY)]);
    assert_eq!(shown[1].1[2][2], std::f64::consts::TAU);
    assert!(!moves_on(page));
    let sent = CHANGES.lock().unwrap().iter().filter(|change| change.0 == 2 && matches!(change.1, 5 | 6 | 20) && change.2 >= 3 * 56).count();
    assert_eq!(sent, 3);
    CHANGES.lock().unwrap().clear();
    later(page, start + 7.3);
    assert_eq!(present(id.id, page, 2., 0, count), Some(0));
    assert!(CHANGES.lock().unwrap().is_empty());
    assert_eq!(step(page, Some(&motion_tests::packet(Some(false), None)), Output::Advance).state, crate::DONE);
    assert_eq!(present(id.id, page, 2., 0, count), Some(1));
    let once = playing(id.id);
    assert_eq!(once.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), [5, 6, 20]);
    assert_eq!(heads(&once[0].1).iter().chain(&heads(&once[1].1)).map(|head| (head.1, head.4)).collect::<Vec<_>>(), [(2., 1.); 3]);
    assert_eq!(heads(&once[2].1), heads(&shown[2].1));
    CHANGES.lock().unwrap().clear();
    later(page, start + 8.3);
    assert_eq!(present(id.id, page, 2., 0, count), Some(0));
    later(page, start + 9.4);
    assert_eq!(present(id.id, page, 2., 0, count), Some(0));
    assert!(!moves_on(page));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_repeating_stroke_and_the_arcs_of_a_pie_do_not_share_a_row_number() {
    let ring = motion_tests::hosted(motion_tests::page(TWO));
    let pie = motion_tests::test_page(r##"PieChart([["id": 1, "count": 3, "color": "#3478F6"]]).borderColor(.background).lineWidth(1).frame(width: 300, height: 200)"##);
    let numbers = |page| {
        let tree = crate::page::with_display(page, |s, labels| Presenter::default().collect_frame(s, 2., &mut None, Some(labels))).flatten().unwrap();
        let mut numbers = [Vec::new(), Vec::new()];
        for (_, node) in tree.nodes.iter() {
            numbers[0].extend(node.path.as_slice().iter().map(|row| row[0]));
            numbers[1].extend(node.looped.iter().flat_map(|looped| looped.0.rows(looped.1)).map(|row| row[0]));
        }
        numbers
    };
    let start = crate::with_page_snapshot(ring, |s| s.seconds).unwrap();
    later(ring, start + 0.5);
    let ([outline, moves], [arcs, _]) = (numbers(ring), numbers(pie));
    assert!(!outline.is_empty() && !moves.is_empty() && arcs.contains(&super::ARC_ROW));
    assert!(!outline.iter().chain(&arcs).any(|number| moves.contains(number)));
    assert!(crate::free(ring) && crate::free(pie));
}

#[test]
fn a_blur_whose_opacity_and_turn_never_end_keeps_its_movement() {
    let page = motion_tests::hosted(motion_tests::test_page(
        r#"Rect().backdrop(blur: 12).frame(width: 40, height: 20).keyframes(opacity: [0.3, 1, 0.3], rotation: [0, 360, 0], duration: 2, repeat: true)"#,
    ));
    let id = open();
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    let kinds = || {
        let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        let state = state.lock().unwrap();
        let mut kinds: Vec<_> = state.previous.nodes.iter().map(|(_, node)| node.style.kind).filter(|kind| matches!(kind, 5 | 6 | 23)).collect();
        kinds.sort_unstable();
        kinds
    };
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    assert_eq!(kinds(), [23]);
    later(page, start + 0.5);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    assert_eq!(kinds(), [5, 6, 23]);
    assert_eq!(playing(id.id).iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), [5, 6]);
    assert!(!moves_on(page));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn an_unsupported_moving_svg_stroke_does_not_hide_its_sibling() {
    let is_drawn = |more: &str| {
        let page = motion_tests::test_page(&format!(
            r##"VStack {{ Rect().fill("#ff0000").frame(width: 20, height: 10)
            Svg("""<svg viewBox="0 0 60 12"><path d="M0 6H60" stroke="#ffffff"/></svg>""").frame(width: 60, height: 12){more} }}"##
        ));
        let nodes = crate::with_page_snapshot(page, |s| Presenter::default().collect(s, 2., &mut None)).flatten();
        assert!(crate::free(page));
        let tree = nodes.unwrap();
        assert!(tree.nodes.iter().any(|(_, n)| n.style.color == [1., 0., 0., 1.]));
        tree.nodes.iter().any(|(_, n)| n.style.kind == 12 || !n.path.as_slice().is_empty())
    };
    let moves = [".keyframes(lineWidth: [2, 16], duration: 1)", ".keyframes(lineDashPhase: [0, 20], duration: 1)"];
    assert_eq!([is_drawn(""), is_drawn(".dash([5, 2])")], [true, true]);
    assert_eq!(moves.map(is_drawn), [false, false]);
}

#[test]
fn spinner_plays_in_the_compositor_without_another_page_frame() {
    let page = motion_tests::hosted(motion_tests::test_page(
        r##"Spinner().frame(width: 24, height: 24).color("#ff0000")"##,
    ));
    let id = open();
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    later(page, start + 0.04);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let handle = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    {
        let state = handle.lock().unwrap();
        let layers = &state.previous.nodes;
        assert!(!layers.iter().any(|(_, n)| n.style.kind == 13));
        let spin = &layers.iter().find(|(_, n)| n.style.kind == 47).unwrap().1;
        assert_eq!(spin.style.color, [1., 0., 0., 1.]);
        assert_eq!(spin.style.flags, 12);
    }
    assert!(!moves_on(page));
    later(page, start + 0.16);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(0));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn pictures_send_their_current_crossfade_duration_to_the_compositor() {
    let document = motion_tests::test_document(
        r#"state shown = true
        Image("off").crossfade(shown ? 0.35 : 0).frame(width: 24, height: 24)"#,
    );
    let hex = document.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let page = motion_tests::hosted(crate::page::host::tests::hosted(&hex, 1));
    let id = open();
    for shown in [true, false, true] {
        assert_eq!(step(page, Some(&motion_tests::packet(Some(shown), None)), Output::Advance).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let handle = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        let state = handle.lock().unwrap();
        let image = &state.previous.nodes.iter().find(|(_, n)| n.style.kind == 10).unwrap().1;
        assert_eq!(image.style.args[1], if shown { 0.35 } else { 0. });
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_checkbox_sends_the_two_images_and_the_target_to_the_compositor() {
    let document = motion_tests::test_document(
        r#"state shown = true
        Image("off").checkmark("on").selected(shown).frame(width: 24, height: 24)"#,
    );
    let hex = document.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let page = motion_tests::hosted(crate::page::host::tests::hosted(&hex, 1));
    let id = open();
    for selected in [true, false, true] {
        assert_eq!(step(page, Some(&motion_tests::packet(Some(selected), None)), Output::Advance).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let handle = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        let state = handle.lock().unwrap();
        let check = &state.previous.nodes.iter().find(|(_, n)| n.style.kind == 10).unwrap().1;
        assert_eq!(check.name, "off");
        assert_ne!(check.style.flags & 128, 0);
        assert_eq!(check.style.flags & 256 != 0, selected);
        assert!(!moves_on(page));
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_fitted_svg_becomes_compositor_paths_without_a_host_resource() {
    let page = motion_tests::test_page(
        r##"VStack { Svg("""<svg viewBox="0 0 10 10"><path d="M1 2L8 2L4 7Z" fill="#ff0000"/><path d="M1 9H9" fill="none" stroke="#ffffff" stroke-width="1"/></svg>""").frame(width: 40, height: 20) }"##,
    );
    let tree = crate::with_page_snapshot(page, |s| Presenter::default().collect(s, 2., &mut None)).flatten().unwrap();
    assert!(crate::free(page));
    assert!(tree.nodes.iter().all(|(_, node)| node.style.kind != 12));
    let paths: Vec<_> = tree.nodes.iter().map(|(_, node)| node).filter(|node| node.style.kind == 20).collect();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0].style.color, [1., 0., 0., 1.]);
    assert_eq!(paths[0].path.as_slice()[0][..3], [0., 12., 4.]);
    assert_eq!(paths[1].style.args[0], 2.);
    assert_eq!(paths[1].style.radii, [1.; 4]);
}

#[test]
fn progress_ring_is_present_even_before_the_first_visible_arc() {
    let page = motion_tests::hosted(motion_tests::test_page(
        "VStack { InfiniteProgress(lineWidth: 2).frame(width: 24, height: 24) }",
    ));
    let id = open();
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    later(page, start + 0.04);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let handle = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    {
        let state = handle.lock().unwrap();
        let layers = &state.previous.nodes;
        assert!(!layers.iter().any(|(_, n)| n.style.kind == 13));
        let ring = &layers.iter().find(|(_, n)| n.style.kind == 48).unwrap().1;
        assert_eq!(ring.style.args[..3], [11., 2., -1.]);
    }
    later(page, start + 0.5);
    assert_eq!(present(id.id, page, 2., 0, accept), Some(0));
    assert!(!moves_on(page));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_rasterized_vector_sends_a_prepared_shape_not_a_swift_layer() {
    let page = motion_tests::test_page(
        r##"VStack { Svg("<svg viewBox='0 0 6 6' width='6' height='6'><circle cx='3' cy='3' r='3' fill='currentColor'/></svg>").color("#ffffff80").rasterize(true).hardEdges().frame(width: 6, height: 6) }"##,
    );
    let tree = crate::with_page_snapshot(page, |s| Presenter::default().collect(s, 2., &mut None)).flatten().unwrap();
    assert!(crate::free(page));
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 12));
    let dot = &tree.nodes.iter().find(|(_, n)| n.style.kind == 49).unwrap().1;
    assert_eq!(dot.style.flags & 260, 260);
    assert_eq!(dot.style.args[5], 2.);
    assert!(!dot.path.as_slice().is_empty());
}

#[test]
fn direct_svg_strokes_keep_their_geometry_as_the_page_samples_width_trim_and_dash_phase() {
    let page = motion_tests::test_page(
        r##"VStack {
            Svg("""<svg viewBox="0 0 60 12"><path d="M0 6H60" fill="none" stroke="#ffffff"/></svg>""")
                .frame(width: 60, height: 12).dash([5, 2]).keyframes(lineWidth: [2, 10], lineDashPhase: [0, 12],
                    strokeStart: [0, 0.25], strokeEnd: [0.25, 0.75], curve: "linear", duration: 2)
        }"##,
    );
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let mut sample = || {
        let tree = crate::with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 12));
        let paths: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == 20 && n.style.flags & 8 != 0).collect();
        let [path] = paths.as_slice() else { panic!("expected one stroke") };
        let rows = path.path.as_slice();
        assert_eq!(rows.iter().filter(|r| r[0] == 5.).map(|r| r[1]).collect::<Vec<_>>(), [5., 2.]);
        (path.style.args, rows.to_vec())
    };
    let (first, shape) = sample();
    later(page, start + 1.);
    let (middle, later_shape) = sample();
    assert_eq!(shape, later_shape);
    for (actual, expected) in first[..4].iter().zip([2., 0., 0.25, 0.]).chain(middle[..4].iter().zip([6., 0.125, 0.5, 6.])) {
        assert!((*actual - expected).abs() < 1e-5, "{first:?} {middle:?}");
    }
    assert!(crate::free(page));
}

#[test]
fn direct_vector_pixels_keep_gradients_stable_and_reuse_them_only_at_the_same_scale() {
    let page = motion_tests::test_page(
        r##"VStack {
            Svg("""<svg viewBox="0 0 60 20"><defs><linearGradient id="g"><stop stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient><clipPath id="m"><circle cx="15" cy="10" r="8"/><circle cx="45" cy="10" r="8"/></clipPath></defs><rect width="60" height="20" fill="url(#g)" clip-path="url(#m)"/></svg>""").frame(width: 60, height: 20)
        }"##,
    );
    let collect = |presenter: &mut Presenter, scale| {
        crate::with_page_snapshot(page, |s| presenter.collect(s, scale, &mut None)).flatten().unwrap()
    };
    let ordinary = collect(&mut Presenter::default(), 2.);
    assert!(ordinary.nodes.iter().any(|(_, n)| n.style.kind == 12));
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let mut sample = |scale| {
        let tree = collect(&mut presenter, scale);
        assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 12));
        let node = &tree.nodes.iter().find(|(_, n)| n.style.kind == 22).unwrap().1;
        assert_eq!(node.style.args, [60. * scale, 20. * scale, 0., 0., 60., 20.]);
        node.pixels.clone().unwrap()
    };
    let image = sample(2.);
    let at = |x: usize| &image.bgra[(20 * 120 + x) * 4..(20 * 120 + x + 1) * 4];
    assert!(at(30)[2] > at(30)[0]);
    assert_eq!(at(60), [0; 4]);
    assert!(at(90)[0] > at(90)[2]);
    assert!(std::sync::Arc::ptr_eq(&image, &sample(2.)));
    assert!(!std::sync::Arc::ptr_eq(&image, &sample(1.)));
    assert!(crate::free(page));
}

#[test]
fn direct_vector_pixels_sample_each_stroke_of_a_raster_group() {
    let page = motion_tests::test_page(
        r##"VStack {
            Svg("""<svg viewBox="0 0 60 20"><path d="M0 5H60" fill="none" stroke="#ff0000"/><path d="M0 15H60" fill="none" stroke="#0000ff"/></svg>""")
                .frame(width: 60, height: 20).rasterize(true)
                .keyframes(lineWidth: [2, 6], strokeEnd: [0.25, 0.75], curve: "linear", duration: 2)
        }"##,
    );
    let start = crate::with_page_snapshot(page, |s| s.seconds).unwrap();
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let mut sample = || {
        let tree = crate::with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 12));
        let image = tree.nodes.iter().find_map(|(_, n)| n.pixels.clone()).unwrap();
        assert_eq!((image.width, image.height), (120, 40));
        image
    };
    let first = sample();
    later(page, start + 1.);
    let middle = sample();
    let alpha = |pixels: &[u8], x: usize, y: usize| pixels[(y * 120 + x) * 4 + 3];
    for y in [10, 30] {
        assert_eq!(alpha(&first.bgra, 10, y), 255);
        assert_eq!(alpha(&first.bgra, 10, y - 3), 0);
        assert_eq!(alpha(&first.bgra, 42, y), 0);
        assert_eq!(alpha(&middle.bgra, 10, y - 3), 255);
        assert_eq!(alpha(&middle.bgra, 42, y), 255);
        assert_eq!(alpha(&middle.bgra, 74, y), 0);
    }
    assert!(crate::free(page));
}

fn native_progress_page(document: &[u8]) -> u64 {
    if cfg!(target_vendor = "apple") {
        return crate::page::host::tests::hosted_document(document, 1);
    }
    let page = motion_tests::hosted(crate::page::host::tests::deferred_document(document, 1));
    later(page, 0.);
    page
}

fn change_progress(page: u64, value: bool, seconds: f64) {
    let mut next = motion_tests::packet(Some(value), None);
    next[32] = 4;
    next[33..41].copy_from_slice(&seconds.to_le_bytes());
    assert_eq!(step(page, Some(&next), Output::Advance).state, crate::DONE);
}

#[test]
fn media_progress_keeps_its_turn_while_the_stroke_retargets() {
    let document = motion_tests::test_document(r##"
        state later = false
        RadialProgress("fetching", progress: later ? 0.73 : 0.27)
            .background("#00000099").color(.white).frame(width: 40, height: 40)
    "##);
    let page = native_progress_page(&document);
    let display = super::open_with_controls(true).id;
    let layers = || {
        let handle = crate::find::<Mutex<Presenter>>(display).unwrap();
        let state = handle.lock().unwrap();
        let nodes = &state.previous.nodes;
        let track = |kind| {
            let (id, layer) = nodes.iter().find(|(_, node)| node.style.kind == kind && node.looped.is_some()).expect("compositor animation");
            let (animation, part) = layer.looped.as_deref().unwrap();
            (*id, animation.rows(*part))
        };
        assert!(nodes.iter().any(|(_, n)| n.style.kind == super::VECTOR_BITMAP && n.looped.is_none()));
        (track(6), track(20))
    };
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let (turn, (shape, grow)) = layers();
    assert_eq!(turn.1[0], [7., 4., 2., 0., 2., 0., f64::INFINITY]);
    assert_eq!(turn.1[2][2], std::f64::consts::TAU);
    assert_eq!(grow[0], [7., 8., 2., 0., 0.2, 0., 1.]);
    assert_eq!([grow[1][2], grow[2][2]], [0., 0.27]);
    assert!(!moves_on(page));
    change_progress(page, true, 0.1);
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let (kept, (stroke, retarget)) = layers();
    assert_eq!(kept, turn);
    assert_eq!(stroke, shape);
    assert_eq!(retarget[0], [7., 8., 2., 0.1, 0.2, 0., 1.]);
    assert_eq!([retarget[1][2], retarget[2][2]], [0.135, 0.73]);
    assert!(!moves_on(page));
    later(page, 1.1);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn gallery_progress_grows_without_turning_and_reverse_progress_moves_the_start() {
    let document = motion_tests::test_document(r#"
        VStack {
            RadialProgress("impossible", progress: ["value": 0.27, "updateID": 1], twist: false, animated: false)
                .frame(width: 40, height: 40)
            RadialProgress("impossible", progress: 0.6, clockwise: false).frame(width: 20, height: 20)
        }
    "#);
    let page = native_progress_page(&document);
    let display = super::open_with_controls(true).id;
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let tracks = playing(display);
    let mut channels: Vec<_> = tracks.iter().map(|(kind, rows)| (*kind, rows[0][1] as u8)).collect();
    channels.sort_unstable();
    assert_eq!(channels, [(6, 4), (20, 7), (20, 8)]);
    assert!(tracks.iter().any(|(_, rows)| rows[0][1] == 8. && rows[2][2] == 0.27));
    assert!(tracks.iter().any(|(_, rows)| rows[0][1] == 7. && rows[2][2] == 0.6));
    assert!(!moves_on(page));
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_turning_mask_can_grow_its_stroke_without_advancing_the_page() {
    let page = motion_tests::hosted(motion_tests::test_page(r#"
        state later = false
        Rect().background(.white).frame(width: 52, height: 52).mask {
            Path("M1 1 L51 1 L51 51").contentMode("original").border(.white, 2).lineCap("round")
                .stroke(start: 0, end: later ? 0.73 : 0.27).frame(width: 52, height: 52)
                .animation(duration: 0.3, curve: "easeInOut")
                .keyframes(rotation: [0, 360], duration: 2, repeat: true, curve: "linear")
        }
    "#));
    later(page, 0.5);
    let display = open().id;
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let turn = playing(display);
    assert_eq!(turn.len(), 1);
    assert_eq!(turn[0].0, 6);
    let change = |value, seconds: f64| {
        change_progress(page, value, seconds);
        assert_eq!(present(display, page, 2., 0, accept), Some(1));
        let tracks = playing(display);
        assert!(!moves_on(page));
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0], turn[0]);
        assert_eq!(tracks[1].0, 20);
        let stroke = &tracks[1].1;
        assert_eq!(stroke[0], [7., 8., 2., seconds, 0.3, 0., 1.]);
        assert_eq!(stroke[1][3..], [0.42_f32, 0., 0.58, 1.].map(f64::from));
        [stroke[1][2], stroke[2][2]]
    };
    assert_eq!(change(true, 0.6), [0.27, 0.73]);
    let [from, to] = change(false, 0.75);
    assert!((from - 0.5).abs() < 0.001 && to == 0.27);
    assert!(crate::free(display) && crate::free(page));
}

fn resting(page: u64, end: f64) {
    assert!(!moves_on(page));
    let (moving, due) = motion_tests::schedule(page);
    assert!(!moving && (due == end || (due - end).abs() < 1e-6), "moving={moving} due={due} expected {end}");
}

fn press_case(style: &str, path: f64, duration: f64, release: f64, expected: impl Fn(f64) -> f64) {
    let source = format!(r##"Rect().background("#ff0000").fillWidth().fillHeight().{style}.onTap {{ }}"##);
    let page = motion_tests::hosted(motion_tests::test_page(&source));
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    motion_tests::touch(page, 10., true);
    resting(page, 10. + duration);
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let active = playing(display);
    assert_eq!(active.len(), 1, "{style} {active:?}");
    let rows = &active[0].1;
    assert_eq!(rows[0][1], path);
    for pair in rows[1..].windows(2) {
        let t = (pair[0][1] + pair[1][1]) * duration / 2.;
        assert!(((pair[0][2] + pair[1][2]) / 2. - expected(t)).abs() * 1360. < 0.1);
    }
    let half = 10. + duration / 2.;
    later(page, half);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    assert_eq!(active, playing(display));
    motion_tests::touch(page, half, false);
    resting(page, half + release);
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    let returning = playing(display);
    assert_eq!(returning.len(), 1);
    assert!((returning[0].1[1][2] - expected(duration / 2.)).abs() < 1e-7);
    later(page, half + release + 0.01);
    resting(page, f64::INFINITY);
    present(display, page, 2., 0, accept).unwrap();
    assert!(playing(display).is_empty());
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_press_spring_reverses_on_its_own_curve_without_frames() {
    let change = loom_motion::PressScale { from: 1., to: 0.9 };
    press_case("pressScale(0.9)", 1., 0.3, 0.3, |t| change.value(t));
}

#[test]
fn a_press_dim_reverses_on_its_own_curve_without_frames() {
    let fade = loom_motion::PressFade { from: 1., to: 0.6, start: 0. };
    press_case("pressOpacity(0.6)", 0., 0.05, 0.2, |t| fade.opacity(t, false));
}

#[test]
fn a_press_wave_is_handed_over_once_and_asks_for_no_frames() {
    let page = motion_tests::hosted(motion_tests::test_page(r##"Rect().background("#00ff00").fillWidth().fillHeight().ripple("#0000ff").onTap { }"##));
    let display = open().id;
    motion_tests::touch(page, 10., true);
    resting(page, 10.65);
    present(display, page, 2., 0, accept).unwrap();
    let growing = playing(display);
    assert_eq!(growing.len(), 1);
    later(page, 10.3);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    motion_tests::touch(page, 10.3, false);
    resting(page, 10.5);
    present(display, page, 2., 0, accept).unwrap();
    assert_eq!(playing(display).len(), 2);
    later(page, 10.51);
    resting(page, f64::INFINITY);
    present(display, page, 2., 0, accept).unwrap();
    assert!(playing(display).is_empty());
    assert!(crate::free(display) && crate::free(page));
}

fn tracks(display: u64) -> Vec<Vec<[f64; 7]>> {
    let mut out = vec![];
    for (_, rows) in playing(display) {
        let mut rows = rows.as_slice();
        while !rows.is_empty() {
            let (track, rest) = rows.split_at(rows[0][2] as usize + 1);
            out.push(track.to_vec());
            rows = rest;
        }
    }
    out.sort_by_key(|track| track[0][1] as u32);
    out
}

fn sample(rows: &[[f64; 7]], t: f64, field: usize) -> f64 {
    let pair = rows[1..].windows(2).find(|pair| pair[1][1] >= t).unwrap();
    let u = (t - pair[0][1]) / (pair[1][1] - pair[0][1]);
    pair[0][field] * (1. - u) + pair[1][field] * u
}

#[test]
fn implicit_motion_sends_final_models_and_retargets_from_the_sampled_frame() {
    for curve in ["linear", "easeInOut", "spring"] {
        let page = motion_tests::hosted(motion_tests::test_page(&format!(r##"
            state large = false
            ZStack {{
                Rect().frame(width: large ? 160 : 80, height: large ? 70 : 40)
                    .background(large ? "#00ff00" : "#ff0000").cornerRadius(large ? 15 : 3)
                    .offset(x: large ? 60 : 0, y: large ? 8 : 0)
                    .scale(large ? 1.2 : 1).rotation(large ? 30 : 0).opacity(large ? 0.5 : 1)
                    .animation(duration: 0.4, curve: "{curve}").id("box")
            }}.fillWidth().fillHeight()
        "##)));
        let display = open().id;
        present(display, page, 2., 0, accept).unwrap();
        motion_tests::change(page, 10., true);
        resting(page, 10.4);
        present(display, page, 2., 0, accept).unwrap();
        let sent = tracks(display);
        let paths: Vec<_> = sent.iter().map(|rows| rows[0][1] as u8).collect();
        for code in [0, 1, 4, 5, 6, 17, 18, 19] {
            assert!(paths.contains(&code), "{curve} missing {code}, got {paths:?}");
        }
        let state = crate::find::<Mutex<Presenter>>(display).unwrap();
        {
            let state = state.lock().unwrap();
            let fill = &state.previous.nodes.iter().find(|(_, n)| n.style.kind == 28).unwrap().1.style;
            assert_eq!(&fill.frame[2..], &[160., 70.]);
            assert_eq!(fill.radii[0], 15.);
            assert_eq!(fill.color, [0., 1., 0., 1.]);
        }
        let mut expected = loom_motion::Curve::named(curve, 0.4, 0.);
        if curve == "spring" {
            expected = loom_motion::Curve::spring(0.5, 0., 0.);
            if let loom_motion::CurveKind::Spring { spring_duration, .. } = &mut expected.kind {
                *spring_duration = expected.duration;
            }
            expected.duration = 0.4;
        }
        let width = sent.iter().find(|rows| rows[0][1] == 19.).unwrap();
        for i in 0..1001 {
            let t = i as f64 / 1000.;
            let value = 80. + 80. * expected.progress(0.4 * t);
            assert!((sample(width, t, 2) - value).abs() < 0.1, "{curve} at {t}");
        }
        later(page, 10.2);
        assert_eq!(present(display, page, 2., 0, accept), Some(0));
        assert_eq!(sent, tracks(display));
        let frame = motion_tests::rect(page, "box");
        let p = expected.progress(0.2);
        let angle = (30. * p).to_radians();
        let span = (1. + 0.2 * p) * ((80. + 80. * p) * angle.cos() + (40. + 30. * p) * angle.sin());
        assert!((frame.width - span).abs() < 0.01, "{curve}: {frame:?} vs {span}");
        motion_tests::change(page, 10.2, false);
        resting(page, 10.6);
        present(display, page, 2., 0, accept).unwrap();
        let reversed = tracks(display);
        for path in [0., 1., 4., 17., 18., 19.] {
            let old = sent.iter().find(|rows| rows[0][1] == path).unwrap();
            let new = reversed.iter().find(|rows| rows[0][1] == path).unwrap();
            assert!((sample(old, 0.5, 2) - new[1][2]).abs() < 0.001);
        }
        later(page, 10.61);
        resting(page, f64::INFINITY);
        present(display, page, 2., 0, accept).unwrap();
        assert!(playing(display).is_empty());
        assert!(crate::free(display) && crate::free(page));
    }
}

fn hosted_page(source: &str) -> u64 {
    let document = motion_tests::test_document(source);
    motion_tests::hosted(crate::page::host::tests::hosted_document(&document, 1))
}

#[test]
fn entering_then_leaving_retargets_a_single_retained_subtree() {
    let page = hosted_page(r##"
        state shown = false
        ZStack {
            Rect().fill("#444444").frame(width: 80, height: 60)
            if shown {
                Rect().fill("#ff0000").frame(width: 40, height: 30)
                    .transition("fade/1/linear|shrink/1/linear")
            }
        }.fillWidth().fillHeight()
    "##);
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    motion_tests::change(page, 10., true);
    resting(page, 11.);
    present(display, page, 2., 0, accept).unwrap();
    let entry = tracks(display);
    assert_eq!(entry.len(), 1);
    assert_eq!(entry[0][0][1], 0.);
    later(page, 10.5);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    motion_tests::change(page, 10.5, false);
    resting(page, 11.5);
    present(display, page, 2., 0, accept).unwrap();
    let exit = tracks(display);
    assert_eq!(exit.iter().filter(|r| r[0][1] == 0.).count(), 1);
    assert!(exit.iter().any(|r| r[0][1] == 1.));
    assert!((sample(&entry[0], 0.5, 2) - exit[0][1][2]).abs() < 0.001);
    later(page, 11.);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    later(page, 11.51);
    resting(page, f64::INFINITY);
    present(display, page, 2., 0, accept).unwrap();
    assert!(playing(display).is_empty());
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_row_slide_follows_its_clock_when_inspected_or_interrupted() {
    let page = hosted_page(r##"
        List {
            Rect().fill("#ff0000").frame(width: 120, height: 40).id("row")
            Rect().fill("#aaaaaa").frame(width: 120, height: 40)
        }.fillWidth().fillHeight()
    "##);
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    let rest = motion_tests::rect(page, "row");
    motion_tests::slide(page, 1., 20.);
    resting(page, 2.);
    present(display, page, 2., 0, accept).unwrap();
    let slide = tracks(display);
    assert_eq!(slide.len(), 2);
    assert_eq!(slide[1][0][1], 6.);
    later(page, 1.5);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    assert!((motion_tests::rect(page, "row").y - rest.y - 10.).abs() < 0.01);
    motion_tests::slide(page, 1.5, -5.);
    resting(page, 2.5);
    present(display, page, 2., 0, accept).unwrap();
    let changed = tracks(display);
    assert!((changed[0][1][2] - sample(&slide[0], 0.5, 2)).abs() < 0.001);
    assert!((changed[1][1][2] - 5.).abs() < 0.01);
    later(page, 2.51);
    resting(page, f64::INFINITY);
    present(display, page, 2., 0, accept).unwrap();
    assert!(playing(display).is_empty());
    assert_eq!(motion_tests::rect(page, "row"), rest);
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_matched_row_travels_without_redrawing_its_children() {
    let page = hosted_page(r##"
        state moved = false
        VStack {
            if !moved {
                Rect().fill("#ff0000").frame(width: 40, height: 30).matchedGeometry("item").animation(duration: 1, curve: "linear").id("first")
            }
            Rect().fill("#444444").frame(width: 60, height: 60)
            if moved {
                Rect().fill("#ff0000").frame(width: 40, height: 30).matchedGeometry("item").animation(duration: 1, curve: "linear").id("last")
            }
        }
    "##);
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    let first = motion_tests::rect(page, "first");
    motion_tests::change(page, 1., true);
    resting(page, 2.);
    present(display, page, 2., 0, accept).unwrap();
    let sent = tracks(display);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][0][1], 6.);
    later(page, 1.5);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    let mid = motion_tests::rect(page, "last");
    assert!(mid.y > first.y);
    motion_tests::change(page, 1.5, false);
    resting(page, 2.5);
    present(display, page, 2., 0, accept).unwrap();
    let returned = motion_tests::rect(page, "first");
    assert!((returned.y - mid.y).abs() < 0.1, "{mid:?} {returned:?}");
    later(page, 2.51);
    resting(page, f64::INFINITY);
    present(display, page, 2., 0, accept).unwrap();
    assert!(playing(display).is_empty());
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_stroke_checkmark_or_switch_can_reverse_while_the_page_sleeps() {
    use loom_runtime::controls::widgets::ToggleDrag;
    for (body, paths, duration) in [
        (r#"Path("M0 5 L100 5").border(.white, 2).stroke(start: on ? 0.2 : 0, end: on ? 1 : 0.5)
            .frame(width: 100, height: 20).animation(duration: 0.4, curve: "spring")"#, [7., 8.], 0.4),
        (r#"Image("off").checkmark("on").selected(on).frame(width: 24, height: 24)"#, [0., 1.], loom_motion::PRESS_DURATION),
        ("Toggle(isOn: $on).frame(width: 44, height: 24)", [5., 17.], ToggleDrag::SETTLING),
    ] {
        let page = hosted_page(&format!("state on = false\n{body}"));
        let display = open().id;
        present(display, page, 2., 0, accept).unwrap();
        motion_tests::change(page, 10., true);
        resting(page, 10. + duration);
        present(display, page, 2., 0, accept).unwrap();
        let sent = tracks(display);
        assert_eq!(sent.iter().map(|r| r[0][1]).collect::<Vec<_>>(), paths, "{body}");
        let time = 10. + duration * 0.5;
        later(page, time);
        assert_eq!(present(display, page, 2., 0, accept), Some(0));
        motion_tests::change(page, time, false);
        resting(page, time + duration);
        present(display, page, 2., 0, accept).unwrap();
        let back = tracks(display);
        assert_eq!(back.len(), sent.len(), "{body}");
        for (old, new) in sent.iter().zip(&back) {
            let t = ((time - old[0][3]) / old[0][4]).min(1.);
            let from = sample(old, t, 2);
            let target = old.last().unwrap()[2];
            let shown = new[1][2] + if new[0][1] == 5. { old[1][2] } else { 0. };
            assert!((from - shown).abs() < 0.05, "{body} {from} {shown} {target}");
        }
        later(page, time + duration + 0.01);
        resting(page, f64::INFINITY);
        present(display, page, 2., 0, accept).unwrap();
        assert!(playing(display).is_empty());
        assert!(crate::free(display) && crate::free(page));
    }
}

#[test]
fn changing_prepared_content_waits_only_for_the_deadline() {
    for (body, duration) in [
        (r#"Image(on ? "two" : "one").frame(width: 24, height: 24).crossfade(0.4)"#, 0.4),
        (r#"Text(on ? "1120" : "1119").counter()"#, loom_motion::COUNTER_ROLL.duration),
        (r#"Text(on ? "new" : "old").contentTransition("push")"#, 0.22),
        (r#"ZStack { if on { Text("new") } else { Text("old") } }.contentTransition("fade")"#, 0.18),
        (r#"ZStack { if on { Text("new") } else { Text("old") } }.contentTransition("flip")"#, 0.4),
    ] {
        let page = hosted_page(&format!("state on = false\n{body}"));
        let display = open().id;
        present(display, page, 2., 0, accept).unwrap();
        let mid = 10. + duration * 0.5;
        for (start, on) in [(10., true), (mid, false)] {
            motion_tests::change(page, start, on);
            let (moving, due) = motion_tests::schedule(page);
            assert!(!moves_on(page) && !moving && (due - start - duration).abs() < 0.0001, "{body} {moving} {due}");
            assert_eq!(present(display, page, 2., 0, accept), Some(1), "{body}");
            later(page, start + duration * 0.25);
            assert_eq!(present(display, page, 2., 0, accept), Some(0), "{body}");
        }
        later(page, mid + duration + 0.01);
        resting(page, f64::INFINITY);
        present(display, page, 2., 0, accept).unwrap();
        assert!(crate::free(display) && crate::free(page));
    }
}

#[test]
fn a_third_image_replaces_the_fade_deadline_without_extra_presents() {
    let page = hosted_page(r#"state picture = "first"
        Image(picture).frame(width: 32, height: 32).crossfade(0.5)"#);
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    for (time, image) in [(1., "second"), (1.25, "third")] {
        motion_tests::change_slot(page, time, loom_runtime::session::Input::Text(image));
        resting(page, time + 0.5);
        assert_eq!(present(display, page, 2., 0, accept), Some(1));
        let state = crate::find::<Mutex<Presenter>>(display).unwrap();
        {
            let state = state.lock().unwrap();
            let picture = &state.previous.nodes.iter().find(|(_, n)| n.style.kind == 10).unwrap().1;
            assert_eq!(picture.name, image);
            assert_eq!(picture.style.args[1], 0.5);
        }
        later(page, time + 0.25);
        assert_eq!(present(display, page, 2., 0, accept), Some(0));
    }
    later(page, 1.76);
    resting(page, f64::INFINITY);
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_sent_row_keeps_one_clock_across_the_overlay_and_a_second_flight() {
    let doc = motion_tests::test_document(r#"
        state second = false
        VStack {
            ZStack { Rect().fill(.white).frame(width: 100, height: 70) }
              .keyframes(x: [30, 0], y: [50, 0], scaleX: [0.6, 1], scaleY: [0.7, 1],
                maskRect: [[5, 8, 60, 40], [-10000, -10000, 20000, 20000]], duration: 0.67, since: 9.9)
            if second {
                Rect().fill(.white).frame(width: 110, height: 50)
                  .keyframes(x: [10, 0], maskRect: [[10, 0, 30, 10], [0, 0, 80, 40]], duration: 0.67, since: 10.2)
            }
        }"#);
    let page = motion_tests::hosted(crate::page::host::tests::hosted_document(&doc, 1));
    let id = open().id;
    let check = |starts: &[f64]| {
        present(id, page, 2., 0, accept).unwrap();
        assert!(!moves_on(page));
        let tracks = playing(id);
        assert_eq!(tracks.len(), starts.len() * 2, "{tracks:?}");
        for &start in starts {
            for kind in [4, 6] {
                let rows = &tracks.iter().find(|(k, rows)| *k == kind && rows[0][3] == start).unwrap().1;
                assert!(rows.iter().filter(|r| r[0] == 7.).all(|r| r[3] == start && r[4] == 0.67));
                if kind == 4 {
                    assert_eq!([rows[0][1], rows[5][1]], [20., 21.]);
                    assert_eq!(rows[4], rows[9]);
                    assert!(rows[4][3] > 0. && rows[4][4] > 0.);
                }
            }
        }
    };
    later(page, 10.);
    check(&[9.9]);
    let row = crate::with_page_snapshot(page, |s| s.session.instances()[1].node.0).unwrap();
    super::route(id, page, 0, Some((row, 0))).unwrap();
    check(&[9.9]);
    motion_tests::change(page, 10.2, true);
    check(&[9.9, 10.2]);
    motion_tests::change(page, 10.4, false);
    check(&[9.9]);
    super::route(id, page, 0, None).unwrap();
    later(page, 10.58);
    check(&[]);
    let presenter = crate::find::<Mutex<Presenter>>(id).unwrap();
    assert!(presenter.lock().unwrap().previous.nodes.iter().all(|(_, node)| node.style.kind != 4));
    assert!(crate::free(id) && crate::free(page));
}

#[test]
fn rounded_clips_and_even_odd_cutouts_keep_their_curve_and_final_shape() {
    for (invert, kind, keys) in [(false, 4, vec![20, 21, 18]), (true, 21, vec![14])] {
        let page = motion_tests::hosted(motion_tests::test_page(&format!(r#"
            Rect().frame(width: 120, height: 80).fill(.white)
                .keyframes(maskWidth: [20, 80], maskHeight: [20, 80], maskRadius: [10, 40],
                    maskX: [-15, 0], maskInvert: {invert}, maskCurve: "circular", curve: [0.22, 1, 0.36, 1],
                    duration: 0.6, since: 10)
        "#)));
        let id = open().id;
        later(page, 10.1);
        present(id, page, 2., 0, accept).unwrap();
        assert!(!moves_on(page));
        let playing_now = playing(id);
        let rows = &playing_now.iter().find(|(k, _)| *k == kind).unwrap().1;
        assert_eq!(rows.iter().filter(|r| r[0] == 7.).map(|r| r[1] as u8).collect::<Vec<_>>(), keys);
        assert_eq!(rows[1][3..], [0.22_f32, 1., 0.36, 1.].map(f64::from));
        assert_eq!(motion_tests::schedule(page), (false, 10.6));
        later(page, 10.61);
        present(id, page, 2., 0, accept).unwrap();
        assert!(playing(id).is_empty());
        assert!(crate::find::<Mutex<Presenter>>(id).unwrap().lock().unwrap().previous.nodes.iter().any(|(_, n)| n.style.kind == kind));
        assert!(crate::free(id) && crate::free(page));
    }
}

#[test]
fn a_projected_card_hands_over_its_plane_clip_and_opacity() {
    let page = motion_tests::hosted(motion_tests::test_page(r#"
        Rect().frame(width: 128, height: 80).fill(.white)
            .keyframes(matrix: [[0.8,0.1,0,0.0004,-0.1,0.7,0,0.0007,0,0,1,0,32,16,0,1],
                                [1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]],
                       opacity: [0.5,1], maskRect: [[-10000,20,20000,10000],[-10000,-10000,20000,20000]],
                       duration: 0.67, since: 10)
    "#));
    let id = open().id;
    later(page, 10.15);
    present(id, page, 2., 0, accept).unwrap();
    assert!(!moves_on(page));
    let tracks = playing(id);
    assert_eq!(tracks.iter().map(|(k, _)| *k).collect::<Vec<_>>(), [4, 5, 24]);
    assert!(tracks.iter().all(|(_, rows)| rows[0][3..5] == [10., 0.67]));
    let matrix = &tracks[2].1;
    assert_eq!(matrix[0][1], 22.);
    assert_eq!(matrix[4][1..5], [32., 16., 0., 1.]);
    later(page, 10.68);
    present(id, page, 2., 0, accept).unwrap();
    assert!(playing(id).is_empty());
    assert!(crate::free(id) && crate::free(page));
}

#[test]
fn border_and_shadow_retarget_from_the_live_value() {
    for (style, paths) in [
        (r##"border(on ? "#00ff00" : "#ff0000", on ? 10 : 2)"##, &[25, 26][..]),
        (r##"shadow(color: "#ff0000", radius: on ? 12 : 4, x: on ? 24 : 0, y: on ? 12 : 4, opacity: on ? 0.75 : 0.25, path: true)"##, &[16, 23, 24][..]),
    ] {
        let page = hosted_page(&format!("state on = false\nRect().fill(.white).frame(width: 128, height: 80).{style}.animation(duration: 0.5, curve: \"linear\")"));
        let id = open().id;
        present(id, page, 2., 0, accept).unwrap();
        for (at, enabled) in [(10., true), (10.25, false)] {
            motion_tests::change(page, at, enabled);
            present(id, page, 2., 0, accept).unwrap();
            assert!(!moves_on(page));
            assert_eq!(motion_tests::schedule(page), (false, at + 0.5));
            let tracks = playing(id);
            assert_eq!(tracks.len(), 1, "{style}");
            let rows = &tracks[0].1;
            assert_eq!(rows.iter().filter(|r| r[0] == 7.).map(|r| r[1] as u8).collect::<Vec<_>>(), paths);
            if !enabled {
                assert!((rows[1][2] - if paths[0] == 25 { 6. } else { 0.5 }).abs() < 1e-5);
            }
        }
        later(page, 10.76);
        resting(page, f64::INFINITY);
        assert!(crate::free(id) && crate::free(page));
    }
}

#[test]
fn native_roll_keeps_the_media_start_and_retires_the_digits_together() {
    let doc = motion_tests::test_document(r#"
        state on = false
        Text("€123").roll(at: on ? 10 : 0, delay: 0.1, duration: 0.6, turns: 2)
    "#);
    let page = motion_tests::hosted(crate::page::host::tests::hosted_document(&doc, 14));
    let display = super::open_with_controls(true).id;
    motion_tests::change(page, 10.2, true);
    assert!(moves_on(page));
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    resting(page, 10.7);
    let labels = || {
        let state = crate::find::<Mutex<Presenter>>(display).unwrap();
        let state = state.lock().unwrap();
        let nodes = &state.previous.nodes;
        for (_, n) in nodes.iter().filter(|(_, n)| n.style.kind == 6) {
            assert_eq!(&n.style.radii[2..], &[1., 10.1]);
            let (track, part) = n.looped.as_deref().unwrap();
            assert_eq!(n.loop_rows(track, *part).iter().filter(|row| row[0] == 7.).count(), 4);
        }
        nodes.iter().filter(|(_, n)| n.style.kind == 9).map(|(_, n)| n.name.as_str()).collect::<String>()
    };
    assert_eq!(labels(), "€010123456789012012345678901234567890123");
    later(page, 10.4);
    assert_eq!(present(display, page, 2., 0, accept), Some(0));
    later(page, 10.71);
    resting(page, f64::INFINITY);
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    assert_eq!(labels(), "€123");
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_native_list_badge_samples_both_fades_without_retargeting_the_layers() {
    let page = motion_tests::hosted(motion_tests::test_page(r#"
        state swapped = false
        ScrollView {
            List(spacing: 0) {
                for i in range(100) key i {
                    ZStack {
                        if i == 5 {
                            ZStack {
                                Media("badge").frame(width: 64, height: 24).opacity(swapped ? 0.5 : 1)
                                    .animation(duration: 1, curve: "linear").id("badge")
                            }.frame(width: 64, height: 24).opacity(swapped ? 1 : 0.5)
                                .animation(duration: 1, curve: "linear")
                        }
                    }.frame(height: 40).fillWidth().opacity(0.5)
                }.rowHeight(40)
            }
        }
    "#));
    let display = open().id;
    let badge = || {
        let state = crate::find::<Mutex<Presenter>>(display).unwrap();
        let state = state.lock().unwrap();
        state.previous.nodes.iter().find(|(_, n)| n.style.kind == 11).unwrap().1.style.args
    };
    present(display, page, 2., 0, accept).unwrap();
    assert_eq!(badge()[1], 0.25);
    motion_tests::change(page, 10., true);
    present(display, page, 2., 0, accept).unwrap();
    assert_eq!(tracks(display).iter().filter(|track| track[0][1] == 0.).count(), 2);
    for (time, own, product) in [(10., 1., 0.25), (10.25, 0.875, 0.2734375),
                                 (10.5, 0.75, 0.28125), (10.75, 0.625, 0.2734375), (11.25, 0.5, 0.25)] {
        if time > 10. { later(page, time); }
        present(display, page, 2., 0, accept).unwrap();
        let media = badge();
        assert_eq!(media[0], 0.5);
        assert!((media[1] - product).abs() < 1e-6);
        assert!((media[3] - own).abs() < 1e-6);
        assert_eq!(present(display, page, 2., 0, accept), Some(0));
    }
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn resizing_clip_and_glass_share_the_row_clock() {
    use loom_runtime::session::Input;
    let source = r#"
state extra = 0
ZStack(alignment: .topLeading) {
    let h = 40 + extra
    let w = extra >= 51 ? 306 : 280
    Rect().frame(width: 120, height: 35).fill(.accent).margin(top: 586 - extra).animation(duration: 0.2, curve: "easeOut").id("row")
    ZStack(alignment: .topLeading) {
        ZStack {}.frame(width: w, height: h).glass(radius: 20, interactive: true)
            .margin(leading: 50, top: 630 - extra).animation(duration: 0.2, curve: "easeOut").id("field")
    }.frame(width: 420, height: 680).glassGroup(spacing: 5)
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 34, height: 34).fill(.accent).margin(leading: 3, top: h - 37).animation(duration: 0.2, curve: "easeOut").id("photo")
        Rect().frame(width: 20, height: 20).fill(.accent).margin(leading: 245, top: h - 30).animation(duration: 0.2, curve: "easeOut").id("smile")
        Rect().frame(width: 32, height: 15).fill(.accent).margin(leading: 48, top: 10).id("text")
        Rect().frame(width: 2, height: 17).fill(.accent).margin(leading: 82, top: h - 30).animation(duration: 0.2, curve: "easeOut").id("caret")
    }.frame(width: w, height: h).cornerRadius(20).margin(leading: 50, top: 630 - extra)
        .clip().animation(duration: 0.2, curve: "easeOut").id("crop")
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 32, height: 32).fill(.accent).margin(top: h - 36).animation(duration: 0.2, curve: "easeOut").id("button")
    }.frame(width: w - 240, height: h).margin(leading: 350, top: 630 - extra).clip().animation(duration: 0.2, curve: "easeOut")
}.frame(width: 420, height: 680)
"#;
    for native in [false, true] {
        let page = motion_tests::nesting_page(source);
        if native { motion_tests::hosted(page); }
        let display = open().id;
        present(display, page, 2., 0, accept).unwrap();
        for (at, extra, frames) in [(10., 17, 12), (10.4, 34, 3), (10.45, 51, 12), (11., 34, 12)] {
            motion_tests::change_slot(page, at, Input::Int(extra));
            present(display, page, 2., 0, accept).unwrap();
            if native {
                resting(page, at + 0.2);
                let state = crate::find::<Mutex<Presenter>>(display).unwrap();
                let state = state.lock().unwrap();
                let mut kinds = state.previous.nodes.iter()
                    .filter(|(_, n)| n.style.flags & super::RESIZE_FROM_BOTTOM != 0)
                    .map(|(_, n)| (n.style.kind, n.style.flags & super::BOTTOM_CONTENT != 0))
                    .collect::<Vec<_>>();
                kinds.sort();
                assert_eq!(kinds, [(4, false), (4, true), (6, false), (6, false), (6, false), (6, false), (40, false)]);
            }
            for i in 0..=frames {
                let t = at + f64::from(i) / 60.;
                later(page, t);
                let [field, clip, photo, smile, caret, text, row] = ["field", "crop", "photo", "smile", "caret", "text", "row"].map(|name| motion_tests::rect(page, name));
                let close = |a: f64, b: f64| assert!((a - b).abs() < 0.01, "native={native}, t={t}, {a} vs {b}");
                close(field.y + field.height, 670.);
                close(clip.y, field.y);
                close(clip.width, field.width);
                close(field.x, 50.);
                close(photo.y, 633.);
                if native {
                    assert_eq!(photo.y, 633., "pinned photo at {t}");
                    assert_eq!(smile.y, 640., "pinned smile at {t}");
                    assert_eq!(clip.y + clip.height, 670., "fixed edge at {t}");
                }
                close(smile.y, 640.);
                close(motion_tests::rect(page, "button").y, 634.);
                close(caret.y, 640.);
                assert!(caret.y >= clip.y && caret.y + caret.height <= clip.y + clip.height);
                close(text.y - field.y, 10.);
                close(field.y - row.y - row.height, 9.);
            }
        }
        assert!(crate::free(display) && crate::free(page));
    }
}

#[test]
fn a_bottom_child_measured_before_the_clip_uses_its_resize() {
    use loom_runtime::session::Input;
    let page = motion_tests::nesting_page(r#"
state step = 0
ZStack(alignment: .topLeading) {
    let h = step == 2 ? 40 : 170
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 30, height: 30).fill(.accent).margin(top: step == 0 ? 135 : 5).animation(duration: 0.2, curve: "easeOut").id("button")
    }.frame(width: step == 2 ? 311 : 361, height: h).margin(top: 668 - h).clip().animation(duration: 0.2, curve: "easeOut")
}.frame(width: 420, height: 680)
"#);
    motion_tests::hosted(page);
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    for (time, step) in [(10., 1), (10.01, 2)] {
        motion_tests::change_slot(page, time, Input::Int(step));
        present(display, page, 2., 0, accept).unwrap();
    }
    let presenter = crate::find::<Mutex<Presenter>>(display).unwrap();
    assert!(presenter.lock().unwrap().previous.nodes.iter().any(|(_, n)| n.style.kind == 4 && n.style.flags & super::BOTTOM_CONTENT != 0));
    for i in 0..=12 {
        let t = 10.01 + f64::from(i) / 60.;
        later(page, t);
        assert_eq!(motion_tests::rect(page, "button").y, 633., "at {t}");
    }
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_widening_bottom_child_stays_on_its_animated_clip() {
    let page = motion_tests::nesting_page(r#"
state wide = false
ZStack(alignment: .topLeading) {
    let w = wide ? 576 : 566
    let h = wide ? 92 : 74
    ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 30, height: 30).margin(leading: 2, top: 3).fill(.accent).id("icon")
        }.frame(width: w - 52, height: 38).margin(leading: 4, top: h - 38).animation(duration: 0.2, curve: "easeOut").id("bar")
    }.frame(width: w, height: h).margin(leading: 12, top: 588 - h).clip().animation(duration: 0.2, curve: "easeOut")
}.frame(width: 600, height: 600)
"#);
    motion_tests::hosted(page);
    let display = open().id;
    present(display, page, 2., 0, accept).unwrap();
    motion_tests::change(page, 10., true);
    present(display, page, 2., 0, accept).unwrap();
    resting(page, 10.2);
    for i in 0..=12 {
        let t = 10. + f64::from(i) / 60.;
        later(page, t);
        assert_eq!(motion_tests::rect(page, "icon").y, 553., "at {t}");
    }
    assert!(crate::free(display) && crate::free(page));
}
