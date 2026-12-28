use super::{Style, open, present, slide};
use crate::page::{Output, motion_tests, step};
use loom_runtime::layout::tree::Kind;

const PAGE: &str = "4c4f4f4d040002000723666630303030000000000002110003110005010a0003c8010b0003f02e000c00020a0003c8010b0003900301000100000700";

extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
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
    use std::cell::Cell;
    thread_local! { static COUNTS: Cell<[usize; 3]> = const { Cell::new([0; 3]) }; }
    extern "C" fn count(_: usize, event: u32, _: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        let mut counts = COUNTS.get();
        match event {
            2 => counts[0] += 1,
            8 | 9 if s.inner[1] != 0. => counts[1] += 1,
            8 | 9 => counts[2] += 1,
            _ => {}
        }
        COUNTS.set(counts);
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
    let id = open().id;
    scroll_on(page, scroll, true);
    assert_eq!(present(id, page, 2., 0, accept), Some(1));
    for step in 1..=60 {
        assert_eq!(slide::slide(id, page, scroll, f64::from(step * 2), 2., 0, count), Some(true), "step {step}");
    }
    assert_eq!(COUNTS.get(), [0, 120, 0]);
    assert!(crate::free(id) && crate::free(page));
}
