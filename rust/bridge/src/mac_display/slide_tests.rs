use super::{HELD, Presenter, Style, hold, is_root, open, present, slide};
use crate::page::{Output, motion_tests, step};
use loom_runtime::layout::tree::Kind;
use std::{collections::HashMap, sync::Mutex};

const PAGE: &str = "4c4f4f4d040002000723666630303030000000000002110003110005010a0003c8010b0003f02e000c00020a0003c8010b0003900301000100000700";

thread_local! { static REPAINTED: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) }; }

pub(crate) fn follows_scroll(handle: u64, page: u64, row: (u32, u32)) -> bool {
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter()
        .position(|i| i.kind == Kind::Scroll as u8).unwrap()).unwrap();
    let group = super::slide::inside_layers(handle, page, u32::MAX, scroll as u32).unwrap();
    let row = super::slide::inside_layers(handle, page, row.0, row.1).unwrap();
    assert!(!group.is_empty() && !row.is_empty());
    row.iter().any(|id| group.contains(id))
}

pub(crate) fn sample_rows(handle: u64, page: u64, target: u64) -> (usize, usize) {
    REPAINTED.with_borrow_mut(Vec::clear);
    present(handle, page, 2., 1, accept).unwrap();
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    crate::with_page_snapshot(page, |s| {
        let items = s.session.instances();
        let at = items.iter().position(|item| item.identity.0 == target).unwrap();
        let row = s.layout.element(at).unwrap();
        let mut other = 0;
        let mut moving = 0;
        for (id, node) in &state.previous.nodes {
            if is_root(*id) { continue; }
            let Some(element) = s.layout.element(node.instance as usize) else { continue };
            if s.layout.is_inside(element, row) {
                moving += 1;
            } else if row != element && !s.layout.is_inside(row, element) && REPAINTED.with_borrow(|ids| ids.contains(id)) {
                other += 1;
            }
        }
        (moving, other)
    }).unwrap()
}

extern "C" fn accept(track: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    if track == 1 && event == 2 { REPAINTED.with_borrow_mut(|ids| ids.push(id)); }
    true
}

fn on_a_page(body: impl Fn(u64, u32, &dyn Fn(f64) -> Option<bool>)) {
    let page = motion_tests::page(PAGE);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    body(page, scroll, &|distance| slide::slide(id.id, page, scroll, distance, 2., 0, accept));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_fresh_page_can_be_pulled_over_its_edge() {
    on_a_page(|_, _, slide| {
        assert_eq!([-2., -40., -182.5, 0.].map(slide), [Some(true); 4]);
    });
}

#[test]
fn a_fresh_page_never_slides_into_what_is_not_drawn() {
    on_a_page(|_, _, slide| {
        assert_eq!([0.5, 40.].map(slide), [Some(false); 2]);
        assert_eq!(slide(-40.), Some(true));
        assert_eq!(slide(0.5), Some(false));
    });
}

fn scroll_on(page: u64, scroll: u32, looks_ahead: bool) {
    let mut packet = motion_tests::packet(None, Some(scroll));
    packet[60] = if looks_ahead { 16 } else { 0 };
    assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
}

#[test]
fn a_page_that_moved_on_waits_for_its_next_picture() {
    on_a_page(|page, scroll, slide| {
        scroll_on(page, scroll, true);
        assert_eq!(slide(-1.), Some(false));
    });
}

#[test]
fn away_from_its_edges_a_page_slides_only_as_far_as_it_looked_ahead() {
    for (looks_ahead, expected) in [(false, [0., 0.]), (true, [f64::NEG_INFINITY, 480.])] {
        on_a_page(|page, scroll, _| {
            scroll_on(page, scroll, looks_ahead);
            let range = crate::with_page_snapshot(page, |s| {
                let e = s.layout.element(scroll as usize)?;
                Some(s.layout.slides_freely(s.session, e, s.display.surface()?.0)?.1)
            });
            assert_eq!(range.flatten(), Some(expected));
        });
    }
}

#[test]
fn a_grid_and_its_raised_heading_slide_without_repainting() {
    use std::cell::RefCell;
    thread_local! { static SENT: RefCell<Vec<(u32, u64, [f64; 2])>> = const { RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 2 | 8 | 9) {
            SENT.with_borrow_mut(|updates| updates.push((event, id, s.inner)));
        }
        true
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill("#ff0000").frame(width: 100, height: 100).aboveNatives()
                LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                    for i in range(60) key i {
                        Rect().fill("#3388cc").frame(width: 116, height: 154)
                    }
                }.frame(width: 368)
            }
        }.fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    scroll_on(page, scroll, true);
    for (raised, planes) in [(false, 1), (true, 2)] {
        let id = open().id;
        assert_eq!(super::raise_in_scrolls(id, raised), Some(()));
        assert_eq!(present(id, page, 2., 0, accept), Some(1));
        let mut clips = slide::inside_layers(id, page, u32::MAX - 1, 0).unwrap();
        assert_eq!(clips.len(), planes);
        clips.sort_unstable();
        for step in 1..=60 {
            let distance = f64::from(step * 2);
            assert_eq!(slide::slide(id, page, scroll, distance, 2., 0, record), Some(true), "step {step}");
            let mut updates = SENT.take();
            updates.sort_unstable_by_key(|&(_, layer, _)| layer);
            let expected: Vec<_> = clips.iter().map(|&layer| (8, layer, [0., distance])).collect();
            assert_eq!(updates, expected, "raised {raised}, step {step}");
        }
        assert!(crate::free(id));
    }
    assert!(crate::free(page));
}

#[test]
fn a_held_row_keeps_its_content_in_place_while_the_list_scrolls() {
    static SENT: Mutex<Option<HashMap<u64, Style>>> = Mutex::new(None);
    extern "C" fn keep(_: usize, event: u32, id: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 2 | 8 | 9) {
            SENT.lock().unwrap().get_or_insert_default().insert(id, style.clone());
        }
        true
    }
    fn misplaced(handle: u64) -> Vec<[f64; 2]> {
        let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
        let state = state.lock().unwrap();
        let sent = SENT.lock().unwrap();
        let sent = sent.as_ref().unwrap();
        let mut found = Vec::new();
        let mut open: Vec<_> = state.previous.nodes.iter().filter(|(id, _)| is_root(*id)).map(|(id, _)| (*id, [0.; 2])).collect();
        while let Some((id, around)) = open.pop() {
            let node = &state.previous.nodes.iter().find(|(other, _)| *other == id).unwrap().1;
            let style = sent.get(&id).cloned().unwrap_or_default();
            let place = [0, 1].map(|axis| around[axis] + style.frame[axis] + style.shift[axis]);
            let start = if is_root(id) || matches!(style.kind, 4 | HELD) { [0, 1].map(|axis| style.frame[axis] + style.inner[axis]) } else { [0.; 2] };
            if !is_root(id) && [0, 1].iter().any(|&axis| (place[axis] - node.style.frame[axis]).abs() > 1e-6) {
                found.push([place[1], node.style.frame[1]]);
            }
            open.extend(node.children.iter().map(|&child| (child, [place[0] - start[0], place[1] - start[1]])));
        }
        found
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView { VStack(spacing: 0) {
            for i in range(9) key i {
                ZStack {
                    Rect().fill("#dddddd").frame(width: 100, height: 600)
                    Rect().fill("#cc0000").frame(width: 20, height: 20)
                }
            }
        } }.fillHeight()
    "##));
    let (scroll, rows) = crate::with_page_snapshot(page, |s| {
        let list = s.session.instances();
        let rows: Vec<_> = list.iter().filter(|one| one.kind == Kind::ZStack as u8).map(|one| one.identity.0).collect();
        (list.iter().position(|one| one.kind == Kind::Scroll as u8).unwrap() as u32, rows)
    }).unwrap();
    for held in [None, Some(rows[0]), Some(rows[1])] {
        SENT.lock().unwrap().take();
        let id = open().id;
        for (offset, is_held) in [(0_i64, true), (23, true), (140, true), (90, true), (117, false), (60, false), (0, false)] {
            if let Some(row) = held {
                hold(id, row, is_held);
            }
            let mut packet = motion_tests::packet(None, Some(scroll));
            let end = packet.len() - 8;
            packet[end..].copy_from_slice(&offset.to_le_bytes());
            assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
            assert!(present(id, page, 2., 0, keep).is_some());
            assert_eq!(misplaced(id), Vec::<[f64; 2]>::new(), "held {held:?} at {offset}");
        }
        assert!(crate::free(id));
    }
    assert!(crate::free(page));
}

#[test]
fn an_empty_hit_target_scrolls_with_the_badge_it_covers() {
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().background("#45779daa").frame(width: 112, height: 22).cornerRadius(11, curve: "continuous")
                            .offset(x: 154, y: 4).animation(duration: 0.25, curve: "easeOut")
                        Rect().fill("#ffffff").frame(width: 96, height: 17).offset(x: 162, y: 7)
                        Rect().frame(width: 112, height: 22).offset(x: 154, y: 4)
                            .accessibility("Today", role: "button").onAccessibilityPress { emit("choose", i) }
                    }.frame(height: 144).fillWidth()
                }.rowHeight(144)
            }
        }.fillWidth().fillHeight()
    "##));
    assert_shared_slide(page, 1., 20);
}

#[test]
fn a_picture_and_its_centered_overlay_share_fractional_scroll_steps() {
    let doc = motion_tests::test_document(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#3366ff").frame(width: 4, height: 116).offset(x: 38, y: 12)
                        Image("cover").frame(width: 292, height: 108).offset(x: 48, y: 16)
                        ZStack {
                            Image("play").frame(width: 28, height: 28)
                        }.frame(width: 292, height: 108).offset(x: 48, y: 16).hitThrough()
                        ZStack {}.frame(width: 292, height: 108).offset(x: 48, y: 16).hitThrough()
                        Image("photo").frame(width: 56, height: 56).cornerRadius(8).offset(x: 352, y: 8)
                        Image("tile").frame(width: 26, height: 24).cornerRadius(3).offset(x: 352, y: 68)
                        Image("tile").frame(width: 26, height: 24).cornerRadius(3).offset(x: 382, y: 68)
                        Image("thumbnail").frame(width: 30, height: 30).offset(x: 352, y: 96)
                        HStack {
                            Image("reaction").frame(width: 12, height: 12)
                            Text("47")
                        }.frame(width: 44, height: 20).background("#3377ffaa").cornerRadius(10).offset(x: 56, y: 98)
                        Image("share").frame(width: 28, height: 28).glass(radius: 14).offset(x: 300, y: 82)
                    }.frame(height: 144).fillWidth()
                }.rowHeight(144)
            }
        }.scrollIndicators(false).fillWidth().fillHeight()
    "##);
    assert_shared_slide(crate::page::host::tests::hosted_document(&doc, 1), 1.125, 40);
}

#[test]
fn a_counter_bar_and_its_hit_area_scroll_with_the_post() {
    let doc = motion_tests::test_document(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().background("#168acd26").frame(width: 315, height: 1).offset(x: 46, y: 72)
                        for j in range(3) key j {
                            Image("avatar").frame(width: 22, height: 22).cornerRadius(11)
                                .offset(x: 65 + j * 19, y: 82)
                        }
                        Text("24 Comments").font(size: 13).lineLimit(1).counter().offset(x: 132, y: 84)
                        Image("arrow").frame(width: 12, height: 12).offset(x: 348, y: 87)
                        ZStack {}.frame(width: 315, height: 42).offset(x: 46, y: 72).hitThrough().id("comments-\(i)")
                    }.frame(height: 144).fillWidth()
                }.rowHeight(144)
            }
        }.scrollIndicators(false).fillWidth().fillHeight()
    "##);
    assert_shared_slide(crate::page::host::tests::hosted_document(&doc, 1), 1., 60);
    assert_shared_slide(crate::page::host::tests::hosted_document(&doc, 1), 1.125, 60);
}

fn assert_shared_slide(page: u64, delta: f64, transforms: usize) {
    thread_local! { static WRITES: std::cell::RefCell<Vec<(u32, u64, u32)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 0 | 2 | 8 | 9) {
            WRITES.with_borrow_mut(|writes| writes.push((event, id, style.kind)));
        }
        true
    }
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    let mut packet = motion_tests::packet(None, Some(scroll));
    let last = packet.len() - 8;
    packet[last - 1] = 4;
    packet[last..].copy_from_slice(&delta.to_le_bytes());
    let mut content = Vec::new();
    for y in 1..=61 {
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        present(id, page, 2., 0, record).unwrap();
        let writes = WRITES.take();
        if y == 1 {
            assert!(writes.iter().filter(|&&(event, _, kind)| event == 2 && kind == 6).count() >= transforms, "{writes:?}");
            content = slide::inside_layers(id, page, u32::MAX, scroll).unwrap();
            assert_eq!(content.len(), 1);
        } else {
            assert_eq!(writes, [(8, content[0], 5)], "step {y}");
        }
    }
    assert!(crate::free(id) && crate::free(page));
}

pub(crate) fn jump_rows(handle: u64, page: u64, scroll: u32) -> (HashMap<i64, u64>, Vec<u64>, usize) {
    thread_local! { static WRITTEN: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 2 | 8 | 9) {
            WRITTEN.with_borrow_mut(|ids| ids.push(id));
        }
        true
    }
    present(handle, page, 2., 0, record).unwrap();
    let layers = slide::inside_layers(handle, page, u32::MAX, scroll).unwrap();
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let rows = state.previous.nodes.iter().filter_map(|(id, n)| {
        (n.style.frame[2..] == [300., 56.]).then_some((n.style.frame[1].round() as i64, *id))
    }).collect();
    (rows, WRITTEN.take(), layers.len())
}

#[test]
fn grouped_rows_stay_in_content_coordinates_while_a_heading_collapses() {
    thread_local! { static CHANGES: std::cell::RefCell<Vec<(u32, u64, u32)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 0 | 2 | 3 | 8 | 9) {
            CHANGES.with_borrow_mut(|updates| updates.push((event, id, s.kind)));
        }
        true
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    ZStack(alignment: .topLeading) {
                        Rect().gradient(space: "tint").frame(height: 69).fillWidth().cornerRadius(26)
                        Rect().fill("#ff0000").frame(width: 52, height: 52).cornerRadius(26)
                        Rect().fill("#445566").frame(width: 20, height: 20).margin(leading: 140, top: 6)
                    }.frame(width: 380, height: 69).margin(top: 100)
                    Rect().fill("#112233").frame(height: 16).fillWidth()
                    ZStack(alignment: .topLeading) {
                        VStack(spacing: 0) {
                            for i in range(4) key i {
                                Rect().gradient(space: "tint").cornerRadius(0.01, curve: "path").frame(height: 57).fillWidth()
                            }
                        }.fillWidth()
                        VStack(spacing: 0) {
                            for i in range(4) key i {
                                Rect().fill("#ff0000").frame(width: 80, height: 18).margin(top: 19, bottom: 20)
                            }
                        }
                    }.frame(width: 380, height: 228).cornerRadius(18, curve: "path").clip()
                    Rect().fill("#112233").frame(height: 16).fillWidth()
                    Spacer().frame(height: 1800)
                }.fillWidth()
            }.fillHeight()
            Rect().fill("#445566").frame(width: 90, height: 22)
                .offset(x: 125, y: 110).scrollPath(offset: 0, at: [0, 60], x: [125, 145], y: [110, 50], scale: [1, 0.8])
        }.fillWidth().fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    let mut packet = motion_tests::packet(None, Some(scroll));
    let last = packet.len() - 8;
    packet[last..].copy_from_slice(&1i64.to_le_bytes());
    let mut heading = None;
    for y in 1..=90 {
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        present(id, page, 2., 0, record).unwrap();
        let changes = CHANGES.take();
        if y == 1 {
            assert_eq!(changes.iter().filter(|&&(event, _, kind)| event == 0 && kind == 15).count(), 2);
            let state = crate::find::<Mutex<Presenter>>(id).unwrap();
            let state = state.lock().unwrap();
            for (_, gradient) in state.previous.nodes.iter().filter(|(_, n)| n.style.kind == 15) {
                assert_eq!(gradient.style.frame[3], 1360.);
            }
            heading = changes.iter().find(|&&(event, _, kind)| event == 2 && kind == 6).map(|&(_, id, _)| id);
            continue;
        }
        let mut expected = vec![(8, 4), (8, 5), (8, 5)];
        if y <= 60 {
            expected.extend([(0, 6), (2, 6)]);
        }
        let mut actual = changes.iter().map(|&(event, id, kind)| {
            if kind == 6 { assert_eq!(Some(id), heading); }
            (event, kind)
        }).collect::<Vec<_>>();
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected, "step {y}");
    }
    assert!(crate::free(id) && crate::free(page));
}

#[test]
fn headings_travelling_together_share_their_raised_plane() {
    thread_local! { static WRITES: std::cell::RefCell<Vec<(u32, u32, f64)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, _: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 0 | 2 | 3 | 8 | 9) {
            WRITES.with_borrow_mut(|updates| updates.push((event, s.kind, s.inner[1])));
        }
        true
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ZStack(alignment: .topLeading) {
            ScrollView {
                Rect().fill("#112233").frame(height: 2200).fillWidth()
            }.fillHeight()
            ZStack(alignment: .topLeading) {
                Rect().fill("#445566").frame(width: 90, height: 22)
                    .offset(y: 110).scrollPath(offset: 0, at: [0, 60], y: [110, 50])
                Rect().fill("#778899").frame(width: 80, height: 18)
                    .offset(y: 134).scrollPath(offset: 0, at: [0, 60], y: [134, 74])
            }.fillWidth().fillHeight().aboveNatives()
        }.fillWidth().fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    present(id, page, 2., 0, record).unwrap();
    WRITES.take();
    let mut packet = motion_tests::packet(None, Some(scroll));
    let last = packet.len() - 8;
    for direction in [1i64, -1] {
        packet[last..].copy_from_slice(&direction.to_le_bytes());
        for step_no in 1..=60 {
            assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
            present(id, page, 2., 0, record).unwrap();
            let offset = f64::from(if direction > 0 { step_no } else { 60 - step_no });
            let mut changes = WRITES.take();
            changes.sort_by_key(|change| change.0);
            assert_eq!(changes, [(8, 4, offset), (9, 0, offset)]);
        }
    }
    assert!(crate::free(id) && crate::free(page));
}
