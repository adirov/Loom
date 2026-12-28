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
