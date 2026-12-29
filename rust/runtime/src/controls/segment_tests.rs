use super::*;
use Change::{Layout as Relayout, Selection};
use SelectionChange::{Clear, Keep, Move};

const VALUES: [f64; 10] = [
    -1.,
    -0.5,
    0.,
    1.9,
    2.,
    3.,
    1e300,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
];
const EXACT: [Option<usize>; 10] = [
    None,
    Some(0),
    Some(0),
    Some(1),
    Some(2),
    None,
    None,
    None,
    None,
    None,
];

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn middle(s: &Segments) -> Point {
    p(
        center(&s.layout.slots(s.scroll_offset).nth(1).unwrap()),
        20.,
    )
}
fn state(overlapping: bool, width: f64, label: f64) -> Segments {
    let mut s = Segments::default();
    s.layout.set(
        Style {
            size: p(width, 40.),
            overlapping,
            ..Default::default()
        },
        &[label; 3],
    );
    s
}
fn pressed(overlapping: bool, selected: usize, pos: Option<f64>) -> Segments {
    let mut s = state(overlapping, 306., 40.);
    s.follow(Some(1), overlapping, Some(selected), 3);
    s.apply(Some(selected), pos, 3, false, false);
    assert!(s.press(middle(&s)));
    s.lift(true);
    s
}

#[test]
fn overlapping_titles_respect_a_document_selection_while_pressed() {
    for (overlap, next, hold) in [(true, 2, false), (true, 0, true), (false, 2, true)] {
        let mut s = state(overlap, 240., 30.);
        s.follow(Some(1), overlap, Some(0), 3);
        s.apply(Some(0), None, 3, false, true);
        let point = middle(&s);
        assert!(s.press(point));
        s.lift(true);
        s.follow(Some(1), overlap, Some(next), 3);
        s.apply(Some(next), None, 3, false, true);
        assert_eq!(s.tracking(), hold);
        if !hold {
            assert!(!s.lifted);
            assert_eq!(s.choice.index, Some(next));
        }
        assert_eq!(s.release(point).0.map(|p| p.index), hold.then_some(1));
    }
}
#[test]
fn exact_index_rejects_values_outside_the_titles() {
    assert_eq!(VALUES.map(|x| SegmentSelection::exact_index(x, 3)), EXACT);
    assert_eq!(SegmentSelection::exact_index(0., 0), None);
}
#[test]
fn nearest_index_clamps_values_to_the_titles() {
    assert_eq!(
        VALUES.map(|x| SegmentSelection::nearest_index(x, 3)),
        [
            Some(0),
            Some(0),
            Some(0),
            Some(1),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(0),
            None
        ]
    );
    assert_eq!(SegmentSelection::nearest_index(0., 0), None);
}

#[test]
fn only_some_controls_allow_no_selection() {
    assert_eq!(
        VALUES.map(|x| SegmentSelection::index(x, 3, false)),
        [
            None,
            Some(0),
            Some(0),
            Some(1),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(0),
            None
        ]
    );
    assert_eq!(VALUES.map(|x| SegmentSelection::index(x, 3, true)), EXACT);
    assert_eq!(
        VALUES.map(|x| SegmentSelection::allows_none(x, false)),
        VALUES.map(|x| x == -1.)
    );
    assert!(SegmentSelection::allows_none(1., true));
}

#[test]
fn a_press_goes_on_until_titles_change_or_disappear() {
    for (overlap, id, count, index, holds, restarts) in [
        (false, 1, 3, 0, true, false),
        (false, 1, 3, 2, true, false),
        (false, 2, 3, 0, true, false),
        (false, 3, 4, 0, true, false),
        (false, 4, 2, 0, false, false),
        (true, 1, 3, 0, true, false),
        (true, 1, 3, 2, false, true),
        (true, 2, 3, 0, false, true),
        (true, 4, 2, 0, false, true),
    ] {
        let mut s = pressed(overlap, 0, None);
        assert_eq!(
            s.follow(Some(id), overlap, Some(index), count),
            (
                restarts,
                if holds {
                    Change::None
                } else {
                    Selection(0., true)
                }
            )
        );
        assert_eq!((s.tracking(), s.lifted), (holds, holds));
        assert_eq!(
            s.follow(Some(id), overlap, Some(index), count),
            (false, Change::None)
        );
        assert_eq!(s.release(middle(&s)).0.map(|p| p.index), holds.then_some(1));
    }
}

#[test]
fn overlapping_titles_restart_once_and_after_reset() {
    let mut s = Segments::default();
    assert_eq!(
        [1, 2].map(|_| s.follow(Some(1), true, Some(0), 3).0),
        [true, false]
    );
    s.reset();
    assert!(s.follow(Some(1), true, Some(0), 3).0);
    assert!(s.follow(Some(1), false, Some(0), 3).0);
}

#[test]
fn fewer_titles_restore_document_position() {
    for (overlap, change) in [(false, Selection(0.5, false)), (true, Selection(0., true))] {
        let mut s = pressed(overlap, 0, Some(0.5));
        let (restarts, end) = s.follow(Some(2), overlap, Some(0), 2);
        assert_eq!(end, Selection(0., true));
        assert_eq!(s.apply(Some(0), Some(0.5), 2, restarts, false), change);
    }
}

#[test]
fn a_restart_forgets_the_requested_title() {
    let mut s = pressed(true, 0, None);
    s.request(Some(StringId(2)));
    s.follow(Some(1), true, Some(0), 3);
    assert!(!s.selected(StringId(1), 0));
    s.follow(Some(2), true, Some(0), 3);
    assert!(s.selected(StringId(1), 0));
}

#[test]
fn release_uses_the_current_document_value() {
    for (selected, next, changed) in [(0, 1, false), (1, 2, true)] {
        let mut s = pressed(false, selected, None);
        assert_eq!(s.apply(Some(next), None, 3, false, false), Relayout);
        assert_eq!(s.release(middle(&s)).0, Some(Pick { index: 1, changed }));
    }
    for (next, change) in [(Some(2), Selection(2., true)), (None, Relayout)] {
        let mut s = pressed(false, 0, None);
        s.select(1., false, 0., true);
        s.apply(next, None, 3, false, next.is_none());
        assert_eq!(s.release(p(153., 90.)).1, change);
        assert_eq!(s.position, next.map(|_| 1.));
    }
    let mut s = pressed(false, 0, None);
    s.apply(None, None, 3, false, false);
    assert_eq!(s.choice.index, Some(0));
}

#[test]
fn a_position_during_a_press_still_moves_the_pill_after_release() {
    let mut s = pressed(false, 0, Some(0.));
    s.apply(Some(1), Some(0.6), 3, false, false);
    assert_eq!(s.release(middle(&s)).1, Selection(1., true));
    assert_eq!(
        s.apply(Some(1), Some(0.6), 3, false, false),
        Selection(0.6, false)
    );
}
#[test]
fn only_alater_selection_is_animated() {
    let mut s = Segments::default();
    assert_eq!(
        s.choice.update(Some(1), None, None, 3, false, false),
        Move {
            target: 1.,
            animated: false
        }
    );
    assert_eq!(
        s.choice.update(Some(1), None, Some(1.), 3, false, false),
        Keep
    );
    assert_eq!(
        s.choice.update(Some(2), None, Some(1.), 3, false, false),
        Move {
            target: 2.,
            animated: true
        }
    );
    assert_eq!(s.choice.index, Some(2));
}

#[test]
fn amissing_selection_clears_only_overlapping_segments() {
    let mut s = Segments::default();
    s.choice.index = Some(1);
    assert_eq!(s.choice.update(None, None, Some(1.), 3, false, false), Keep);
    assert_eq!(s.choice.index, Some(1));
    assert_eq!(s.choice.update(None, None, Some(1.), 3, true, false), Clear);
    assert!(s.choice.index.is_none());
    assert_eq!(s.choice.update(None, None, None, 3, true, false), Keep);
    assert_eq!(s.choice.update(None, None, None, 3, true, true), Clear);
    assert_eq!(
        s.choice.update(Some(2), None, None, 3, true, false),
        Move {
            target: 2.,
            animated: false
        }
    );
}

#[test]
fn new_content_places_only_an_overlapping_selection_again() {
    let mut s = Segments::default();
    s.choice.index = Some(1);
    assert_eq!(
        s.choice.update(Some(1), None, Some(1.), 3, false, true),
        Keep
    );
    assert_eq!(
        s.choice.update(Some(1), None, Some(1.), 3, true, true),
        Move {
            target: 1.,
            animated: true
        }
    );
}

#[test]
fn anew_position_moves_the_selection_once() {
    let mut s = Segments::default();
    assert_eq!(
        s.choice.update(Some(0), Some(0.), None, 3, false, false),
        Move {
            target: 0.,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.4), Some(0.), 3, false, false),
        Move {
            target: 0.4,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.4), Some(0.), 3, false, false),
        Keep
    );
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.), Some(0.4), 3, false, false),
        Move {
            target: 0.,
            animated: true
        }
    );
    assert_eq!(
        s.choice.update(Some(0), None, Some(0.), 3, false, false),
        Keep
    );
    assert_eq!(s.choice.followed_position, Some(0.));
}

#[test]
fn aposition_stays_inside_the_titles() {
    let mut s = Segments::default();
    s.choice.index = Some(0);
    assert_eq!(
        s.choice
            .update(Some(0), Some(-3.), Some(0.), 3, false, false),
        Keep
    );
    assert_eq!(s.choice.followed_position, Some(-3.));
    assert_eq!(
        s.choice
            .update(Some(0), Some(9.), Some(0.), 3, false, false),
        Move {
            target: 2.,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(1), Some(-9.), Some(2.), 3, false, false),
        Move {
            target: 0.,
            animated: false
        }
    );
    assert_eq!(
        s.choice.update(None, Some(5.), Some(0.), 0, true, false),
        Clear
    );
    assert_eq!(s.choice.followed_position, Some(5.));
}

#[test]
fn aposition_given_with_anew_selection_places_it_there() {
    let mut s = Segments::default();
    assert_eq!(
        s.choice.update(Some(0), Some(0.), None, 3, false, false),
        Move {
            target: 0.,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(1), Some(0.6), Some(0.), 3, false, false),
        Move {
            target: 0.6,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(2), Some(0.6), Some(0.6), 3, false, false),
        Move {
            target: 2.,
            animated: true
        }
    );
    assert_eq!(
        s.choice
            .update(Some(1), Some(1.), Some(2.), 3, false, false),
        Move {
            target: 1.,
            animated: true
        }
    );
}

#[test]
fn arequested_segment_reads_as_selected_until_the_selection_changes() {
    let mut s = Segments::default();
    s.choice.index = Some(0);
    assert!(s.selected(StringId(1), 0));
    s.request(Some(StringId(2)));
    assert!(!s.selected(StringId(1), 0));
    assert!(s.selected(StringId(2), 1));
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.5), Some(0.), 3, false, false),
        Move {
            target: 0.5,
            animated: false
        }
    );
    assert_eq!(s.choice.requested_id, Some(StringId(2)));
    assert_eq!(
        s.choice
            .update(Some(1), Some(0.5), Some(0.5), 3, false, false),
        Move {
            target: 1.,
            animated: true
        }
    );
    assert!(s.choice.requested_id.is_none());
    assert!(!s.selected(StringId(2), 0));
    assert!(s.selected(StringId(2), 1));
}

fn regular() -> Segments {
    state(false, 306., 40.)
}
fn compact() -> Segments {
    let mut s = state(false, 150., 40.);
    s.layout.set(
        Style {
            compact: true,
            custom: Some(Compact {
                height: 28.,
                minimum: 50.,
                inset: 5.,
                selection: 0.,
                spring: 0.2,
                font: 12.,
                rtl: false,
            }),
            ..s.layout.style
        },
        &[40.; 3],
    );
    s
}
fn chosen(index: usize, changed: bool) -> Option<Pick> {
    Some(Pick { index, changed })
}
#[test]
fn tall_control_height() {
    for (fills_height, h) in [(false, 34.), (true, 94.)] {
        let mut s = regular();
        s.layout.style.size.y = 100.;
        s.layout.style.fills_height = fills_height;
        assert_eq!(
            s.layout.slots(0.).map(|s| s.height).collect::<Vec<_>>(),
            [h; 3]
        );
    }
}
#[test]
fn first_selection_placed_then_springs() {
    let mut s = regular();
    assert_eq!(
        s.apply(Some(0), None, 3, false, false),
        Selection(0., false)
    );
    assert_eq!(s.apply(Some(2), None, 3, false, false), Selection(2., true));
    assert_eq!(s.apply(Some(2), None, 3, false, false), Relayout);
    assert_eq!(s.apply(None, None, 3, false, false), Relayout);
    assert_eq!(s.choice.index, Some(2));
}
#[test]
fn pager_position_moves_pill() {
    let mut s = regular();
    s.apply(Some(0), Some(0.), 3, false, false);
    for (i, x, expect) in [
        (0, 0.4, Selection(0.4, false)),
        (0, 0.4, Relayout),
        (1, 9., Selection(2., false)),
        (1, 1., Selection(1., true)),
    ] {
        assert_eq!(s.apply(Some(i), Some(x), 3, false, false), expect);
    }
}
#[test]
fn slots_mirror_for_right_to_left() {
    let mut s = regular();
    let l = &mut s.layout;
    let label = p(50., 18.);
    assert_eq!(
        l.slots(0.).map(|f| f.x).collect::<Vec<_>>(),
        [3., 103., 203.]
    );
    assert_eq!(l.style.icon_frame(0, 30., label, 2.).x, 32.);
    l.style.rtl = true;
    assert_eq!(
        l.slots(0.).map(|f| f.x).collect::<Vec<_>>(),
        [203., 103., 3.]
    );
    assert_eq!(
        l.style.text_frame(p(30., 10.), label, 2.),
        Frame {
            x: 20.,
            y: 4.,
            width: 30.,
            height: 10.
        }
    );
    assert_eq!(
        l.style.icon_frame(0, 30., label, 2.),
        Frame {
            x: 0.,
            y: 0.,
            width: 18.,
            height: 18.
        }
    );
}
#[test]
fn labels_sit_on_whole_pixels() {
    let l = regular().layout;
    let slot = l.slots(0.).next().unwrap();
    for (scale, x) in [(2., 32.5), (0., 32.)] {
        assert_eq!(l.style.label_frame(p(40.7, 16.), slot, scale).x, x);
    }
}
#[test]
fn press_drag_and_release_pick_nearest() {
    let mut s = regular();
    s.apply(Some(0), None, 3, false, false);
    assert!(s.press(p(20., 20.)));
    assert_eq!(s.lift(true), Selection(0., true));
    assert!(s.lifted);
    assert_eq!(s.drag(p(21., 20.)), Change::None);
    assert_eq!(s.drag(p(170., 20.)), Selection(1.5, false));
    assert_eq!(
        s.release(p(170., 20.)),
        (chosen(2, true), Selection(2., true))
    );
    assert!(!s.lifted && !s.tracking());
}
#[test]
fn press_without_lens_keeps_selected_still() {
    let mut s = regular();
    s.apply(Some(1), None, 3, false, false);
    assert!(s.press(p(150., 20.)));
    assert_eq!(s.lift(false), Change::None);
    assert_eq!(s.release(p(150., 20.)).0, chosen(1, false));
}
#[test]
fn release_outside_restores_selection() {
    let mut s = regular();
    s.apply(Some(0), None, 3, false, false);
    s.press(p(250., 20.));
    assert_eq!(s.release(p(250., 90.)), (None, Selection(0., true)));
    let mut s = regular();
    s.press(p(250., 20.));
    assert_eq!(s.release(p(250., 90.)).1, Relayout);
    assert_eq!(s.position, None);
}
#[test]
fn requested_empty_selection_hides_pill() {
    let mut s = regular();
    s.apply(Some(1), None, 3, false, false);
    s.apply(None, None, 3, false, false);
    assert_eq!(s.choice.index, Some(1));
    assert_eq!(s.apply(None, None, 3, false, true), Relayout);
    assert_eq!(s.choice.index, None);
    assert_eq!(s.position, None);
    s.press(p(20., 20.));
    assert_eq!(s.release(p(20., 20.)).0, chosen(0, true));
}
#[test]
fn wide_strip_scrolls() {
    let mut s = state(false, 150., 60.);
    assert_eq!(s.layout.maximum, 132.);
    s.apply(Some(0), None, 3, false, false);
    s.press(p(100., 20.));
    assert_eq!(s.lift(true), Change::None);
    assert!(!s.lifted);
    assert_eq!(s.drag(p(60., 20.)), Relayout);
    assert_eq!(s.scroll_offset, 40.);
    assert_eq!(s.drag(p(-500., 20.)), Relayout);
    assert_eq!(s.scroll_offset, s.layout.maximum);
    assert_eq!(s.release(p(-500., 20.)).0, None);
    assert_eq!(s.choice.index, Some(0));
}
#[test]
fn wheel_needs_room_and_horizontal_direction() {
    assert_eq!(regular().wheel(-10., 0., false), None);
    let mut s = state(false, 150., 60.);
    assert_eq!(s.wheel(-4., 9., false), None);
    assert_eq!(s.wheel(-10., 0., false), Some(Relayout));
    assert_eq!(s.wheel(0., -10., true), Some(Relayout));
    assert_eq!(s.scroll_offset, 20.);
    assert_eq!(s.wheel(50., 0., false), Some(Relayout));
    assert_eq!(s.wheel(50., 0., false), Some(Change::None));
    s.layout.style.rtl = true;
    s.wheel(10., 0., false);
    assert_eq!(s.scroll_offset, 10.);
}
#[test]
fn selection_revealed_after_resize() {
    let mut s = state(false, 150., 60.);
    s.apply(Some(2), None, 3, false, false);
    assert_eq!(s.scroll_offset, 132.);
    s.fit_viewport();
    for (w, max) in [(120., 162.), (400., 0.)] {
        s.layout.set(
            Style {
                size: p(w, 40.),
                ..s.layout.style
            },
            &[60.; 3],
        );
        assert_eq!(s.fit_viewport(), max);
        assert_eq!(s.scroll_offset, max);
    }
}
#[test]
fn compact_drag_outside_then_back() {
    let mut s = compact();
    assert_eq!(
        s.layout.slots(0.).map(|f| f.width).collect::<Vec<_>>(),
        [50.; 3]
    );
    assert!(!s.press(p(151., 10.)));
    s.apply(Some(0), None, 3, false, false);
    s.press(p(75., 10.));
    assert_eq!(s.drag(p(75., 100.)), Selection(0., true));
    assert_eq!(s.drag(p(75., 101.)), Change::None);
    assert_eq!(s.drag(p(100., 10.)), Selection(1.5, false));
    assert_eq!(s.release(p(100., 100.)).1, Selection(0., true));
}
#[test]
fn compact_motion_respects_reduce_motion() {
    use Transition::*;
    let mut s = compact();
    assert_eq!(
        s.select(1., true, 5., true),
        Movement {
            transition: Immediate,
            fades_labels: false
        }
    );
    assert!(!s.keeps_settling(5.));
    assert_eq!(
        s.select(1., true, 5., false),
        Movement {
            transition: Spring(0.2),
            fades_labels: true
        }
    );
    assert!(s.keeps_settling(5.1));
    assert!(!s.keeps_settling(5.3));
    s.press(p(25., 10.));
    s.drag(p(60., 10.));
    assert_eq!(s.select(0.7, false, 5.1, false).transition, EaseOut(0.1));
    assert_eq!(s.select(0.7, false, 5.3, false).transition, Immediate);
    assert_eq!(regular().select(1., true, 5., true).transition, Spring(0.4));
}
#[test]
fn only_compact_labels_highlight() {
    let mut r = regular();
    r.select(1., false, 0., false);
    assert_eq!(r.highlight(), None);
    let mut s = compact();
    s.layout.style.compact = false;
    s.select(0.6, false, 0., false);
    assert_eq!(s.highlight(), Some((None, Some(1))));
    assert_eq!(s.highlight(), None);
    s.select(0.4, false, 0., false);
    assert_eq!(s.highlight(), Some((Some(1), Some(0))));
}
#[test]
fn overlapping_items_leave_selection_to_document() {
    let mut s = regular();
    s.layout.set(
        Style {
            overlapping: true,
            ..s.layout.style
        },
        &[40.; 3],
    );
    assert_eq!(s.layout.maximum, 0.);
    assert_eq!(s.apply(Some(0), None, 3, true, false), Selection(0., false));
    s.press(p(80., 20.));
    assert_eq!(
        s.release(p(80., 300.)),
        (chosen(1, true), Selection(1., true))
    );
    assert_eq!(s.choice.index, Some(0));
    s.press(p(20., 20.));
    s.drag(p(24., 20.));
    assert_eq!(s.release(p(24., 20.)).0, None);
    assert_eq!(s.apply(None, None, 3, false, false), Relayout);
    assert_eq!(s.position, None);
}
#[test]
fn cancel_and_accessibility_request() {
    let mut s = regular();
    s.apply(Some(1), None, 3, false, false);
    assert_eq!(s.cancel(), Change::None);
    s.press(p(20., 20.));
    assert_eq!(s.cancel(), Selection(1., true));
    s.request(Some(StringId(1)));
    assert!(s.selected(StringId(1), 0));
    assert!(!s.selected(StringId(2), 1));
    s.apply(Some(2), None, 3, false, false);
    assert!(s.selected(StringId(2), 2));
    s.reset();
    assert_eq!(s.choice.index, None);
    assert_eq!(s.layout.count(), 3);
}
