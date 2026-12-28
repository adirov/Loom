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

fn playing(handle: u64) -> Vec<(u32, Vec<[f64; 7]>)> {
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let rows = |node: &Node| node.looped.as_ref().map_or_else(Vec::new, |looped| looped.0.rows(looped.1));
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
fn a_page_with_a_moving_stroke_on_an_svg_is_left_to_swift() {
    let is_drawn = |more: &str| {
        let page = motion_tests::test_page(&format!(
            r##"VStack {{ Svg("""<svg viewBox="0 0 60 12"><path d="M0 6H60" stroke="#ffffff"/></svg>""").frame(width: 60, height: 12){more} }}"##
        ));
        let nodes = crate::with_page_snapshot(page, |s| Presenter::default().collect(s, 2., &mut None)).flatten();
        assert!(crate::free(page));
        nodes.is_some()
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
