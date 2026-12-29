use super::*;
use Action::*;
use Key::*;
fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn f(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}
#[test]
fn arrows_walk_tokens_and_return_to_text() {
    for (key, selected, n, out) in [
        (Left, None, 3, Select(Some(2))),
        (Left, Some(2), 3, Select(Some(1))),
        (Left, Some(0), 3, Select(Some(0))),
        (Left, None, 0, Keep),
        (Right, Some(1), 3, Select(Some(2))),
        (Right, Some(2), 3, Edit),
    ] {
        assert_eq!(step(Some(key), true, 0..0, selected, n, false), (out, true));
    }
    assert_eq!(step(Some(Right), true, 0..0, None, 3, false), (Keep, false));
}
#[test]
fn backspace_selects_before_removing() {
    let back = |selection, n, remove| step(Some(Backspace), true, 0..0, selection, n, remove);
    assert_eq!(back(None, 2, false), (Select(Some(1)), true));
    assert_eq!(back(Some(1), 2, false), (Remove(1), true));
    assert_eq!(back(None, 0, true), (RemoveAtStart, true));
    assert!(!back(None, 0, false).1);
    assert_eq!(after_removing(0, 2), Select(Some(0)));
    assert_eq!(after_removing(2, 2), Edit);
    assert_eq!(after_removing(3, 2), Select(Some(1)));
    assert_eq!(after_removing(1, 0), Edit);
}
#[test]
fn text_takes_precedence() {
    assert_eq!(
        step(Some(Backspace), true, 0..3, Some(1), 2, false),
        (Select(None), false)
    );
    assert_eq!(
        step(Some(Left), true, 2..2, Some(1), 2, false),
        (Keep, false)
    );
    assert!(!step(None, true, 0..0, Some(1), 2, false).1);
}
#[test]
fn disabled_and_newline_swallow_key() {
    for k in [Some(Left), Some(Right), Some(Backspace), None] {
        assert_eq!(step(k, false, 1..2, Some(0), 2, true), (Keep, true));
    }
    assert_eq!(
        step(Some(Newline), true, 4..6, None, 0, false),
        (Keep, true)
    );
}
#[test]
fn follows_moving_end() {
    let mut c = Caret::default();
    assert_eq!(c.character(4..7, true, 10), 3..4);
    c.moved(Some(4..6), 4..7);
    assert_eq!(c.character(4..7, true, 10), 6..7);
    c.moved(Some(4..7), 3..7);
    assert_eq!(c.character(3..7, true, 10), 2..3);
    c.moved(None, 3..7);
    assert_eq!(c.forward, Caret::default().forward);
}
#[test]
fn empty_or_unfocused_shows_start() {
    let c = Caret::default();
    assert_eq!(c.character(8..8, false, 10), 0..1);
    assert_eq!(c.character(0..0, true, 0), 0..0);
}
#[test]
fn line_is_at_least_field_width() {
    assert_eq!(Caret::line_width(20.2, 100., 5.), 100.);
    assert_eq!(Caret::line_width(120.2, 100., 5.), 131.);
}
#[test]
fn caret_moves_only_as_far_as_needed() {
    let offset = |x, v, w| Caret::offset(f(x, 0., 10., 16.), 5., v, 100., w);
    for (x, v, expected) in [
        (50., 0., 0.),
        (120., 0., 35.),
        (120., 60., 60.),
        (40., 60., 35.),
        (0., 60., 0.),
        (290., 0., 200.),
    ] {
        assert_eq!(offset(x, v, 300.), expected);
    }
    assert_eq!(offset(20., 0., 100.), 0.);
}
fn find(x: f64, y: f64, ids: &[u64]) -> Option<Hit> {
    hit(
        p(x, y),
        ids,
        |id| {
            f(
                match id {
                    1 => 70.,
                    2 => 30.,
                    _ => 5.,
                },
                4.,
                60.,
                22.,
            )
        },
        |_| f(39., 4., 13., 13.),
        true,
        |_| true,
    )
}
fn at(x: f64) -> Option<Hit> {
    find(x, 15., &[0, 1])
}
fn click(from: Option<Hit>, to: Option<Hit>) -> Option<Click> {
    let mut press = Press::default();
    press.press(from, true, false);
    press.release(true, || to)
}
#[test]
fn hit_names_token_and_clear_button() {
    assert_eq!(
        at(10.),
        Some(Hit {
            token: 0,
            clear: false
        })
    );
    assert!(at(50.).unwrap().clear);
    assert_eq!(
        at(115.),
        Some(Hit {
            token: 1,
            clear: true
        })
    );
    assert!(at(67.).is_none());
    assert!(find(10., 27., &[0, 1]).is_none());
}
#[test]
fn active_tokens_use_absolute_clear_frames() {
    let hit = |active: fn(u64) -> bool| {
        hit(
            p(20., 15.),
            &[1, 2],
            |_| f(10., 4., 60., 22.),
            |i| f(if i == 1 { 14. } else { 49. }, 8., 13., 13.),
            false,
            active,
        )
    };
    assert_eq!(
        hit(|_| true),
        Some(Hit {
            token: 2,
            clear: false
        })
    );
    assert_eq!(
        hit(|i| i == 1),
        Some(Hit {
            token: 1,
            clear: true
        })
    );
    assert_eq!(hit(|_| false), None);
}
#[test]
fn topmost_moving_token_wins() {
    assert_eq!(find(40., 15., &[0, 2]).unwrap().token, 2);
    assert_eq!(find(20., 15., &[0, 2]).unwrap().token, 0);
}
#[test]
fn only_a_clear_press_and_release_removes() {
    assert_eq!(click(at(50.), at(52.)), Some(Click::Remove(0)));
    for (x, y) in [(10., 50.), (50., 10.), (10., 12.)] {
        assert_eq!(click(at(x), at(y)), Some(Click::Select(0)));
    }
}
#[test]
fn leaving_token_does_nothing() {
    assert_eq!(click(at(10.), at(80.)), None);
    assert_eq!(click(at(10.), None), None);
    assert_eq!(click(None, at(10.)), None);
    assert_eq!(click(at(10.), find(10., 15., &[3])), None);
}
#[test]
fn placeholder_only_gets_focus_beside_tokens() {
    let mut press = Press::default();
    assert!(press.press(None, true, true));
    assert!(!press.press(None, true, false));
    assert!(!press.press(at(10.), true, true));
    assert!(!press.press(None, false, true));
}
#[test]
fn disabled_or_cancelled_ignores_release() {
    let mut press = Press::default();
    press.press(at(10.), true, false);
    assert_eq!(press.release(false, || panic!()), None);
    assert_eq!(press.release(true, || panic!()), None);
    press.press(at(10.), true, false);
    press.cancel();
    assert_eq!(press.release(true, || panic!()), None);
}
fn scroll() -> Scroll {
    Scroll {
        size: p(340., 108.),
        offset: 0.,
        content: 186.,
    }
}
#[test]
fn offset_stays_inside_tokens() {
    let mut tall = scroll();
    assert!(tall.overflows());
    assert_eq!(tall.limit(), 78.);
    assert!(!tall.move_to(-20.));
    assert!(tall.move_to(500.));
    assert_eq!(tall.bounds(), f(0., 78., 340., 108.));
    assert!(!tall.move_to(78.));
    tall.content = 134.;
    assert!(tall.move_to(tall.offset));
    assert_eq!(tall.offset, 26.);
}
#[test]
fn fitting_field_has_no_knob() {
    let mut short = Scroll {
        content: 108.,
        ..scroll()
    };
    assert!(!short.overflows());
    assert!(!short.move_to(40.));
    assert!(short.knob().is_none());
    assert!(scroll().knob().is_some());
    assert!(!Scroll::new(p(340., 30.)).overflows());
}
#[test]
fn wheel_notch_is_ten_points() {
    let mut tall = scroll();
    tall.move_to(40.);
    assert_eq!(tall.wheel_target(-3., true), 43.);
    assert_eq!(tall.wheel_target(-3., false), 70.);
    assert_eq!(tall.wheel_target(1., false), 30.);
}
#[test]
fn rects_follow_field_offset() {
    let mut tall = scroll();
    tall.move_to(20.);
    let field = f(10., 50., 340., 108.);
    let first = f(5., 4., 60., 22.);
    assert_eq!(tall.host_rect(first, field), f(15., 34., 60., 22.));
    assert_eq!(tall.visible_rect(first, field), Some(f(15., 50., 60., 6.)));
    tall.move_to(30.);
    assert_eq!(tall.visible_rect(first, field), None);
}
fn t(id: i64) -> Token {
    Token {
        id,
        title: StringId(id as u32),
    }
}
#[test]
fn separates_removed_added_and_rearranged() {
    let [a, b, c, d] = [1, 2, 3, 4].map(t);
    let mut diff = Difference::default();
    diff.update(&[a, b, c], &[c, d]);
    assert_eq!(diff.removed, [0, 1]);
    diff.update(&[c], &[c, d]);
    assert_eq!(diff.added, [1]);
    assert!(!diff.rearranged);
    diff.update(&[a, b], &[a, c, b]);
    assert!(diff.rearranged);
    diff.update(&[a, b], &[b, a]);
    assert!(diff.rearranged);
    diff.update(
        &[a],
        &[Token {
            id: 1,
            title: b.title,
        }],
    );
    assert!(diff.rearranged);
    diff.update(&[a, b], &[a, b]);
    assert!(!diff.rearranged);
    diff.update(&[a, b], &[b]);
    assert!(!diff.rearranged);
    diff.update(
        &[b, b],
        &[
            Token {
                id: 2,
                title: a.title,
            },
            Token {
                id: 2,
                title: c.title,
            },
        ],
    );
    assert!(!diff.rearranged);
    diff.update(&[], &[b, b]);
    assert!(!diff.rearranged);
}
#[test]
fn reports_each_change_once() {
    let mut field = Field::default();
    assert!(field.typed("a"));
    assert!(!field.typed("a"));
    let list = [t(1), t(2)];
    assert!(field.update(&list));
    assert!(!field.update(&list));
    assert_eq!(field.removed(&list[1..]), [t(1)]);
    assert!(field.removed(&list[1..]).is_empty());
    assert!(field.update(&list));
    assert!(!field.failed(&[]));
    assert!(field.failed(&[2]));
    assert!(!field.failed(&[2]));
    assert!(field.failed(&[]));
}
#[test]
fn bound_text_wins_and_cleared_query_is_reported() {
    let mut state = Field::default();
    assert_eq!(state.text("ann", ""), TextChange::Show);
    assert_eq!(state.text("ann", "ann"), TextChange::None);
    assert_eq!(state.text("ann", ""), TextChange::Report);
    assert!(state.typed(""));
    assert_eq!(state.text("", ""), TextChange::None);
    assert_eq!(state.text("bob", "bob"), TextChange::None);
}

#[test]
fn id_changes_match_membership_across_the_small_list_boundary() {
    let mut diff = Difference::default();
    for size in [0, 1, 32, SMALL_LIST, SMALL_LIST + 1, 137] {
        let ids: Vec<_> = (0..size).map(|i| (i as i64 * 73) % 149 - 75).collect();
        assert!(Difference::removed_ids(&ids, &ids).is_empty());
        assert!(Difference::removed_ids(&ids, &[ids.as_slice(), &[91]].concat()).is_empty());
        let mut reversed = ids.clone();
        reversed.reverse();
        diff.update_ids(&ids, &reversed, ids == reversed);
        assert_eq!(diff.rearranged, size > 1);
        assert!(diff.added.is_empty() && diff.removed.is_empty());
        let mut duplicates = reversed.clone();
        duplicates.extend([i64::MAX, i64::MAX]);
        diff.update_ids(&ids, &duplicates, duplicates.starts_with(&ids));
        assert_eq!(diff.added, [size, size + 1]);
        assert!(!diff.rearranged);
        let mut next = vec![i64::MIN];
        next.extend(ids.iter().step_by(2).copied());
        next.push(i64::MIN);
        for (old, new) in [(&duplicates, &next), (&next, &duplicates)] {
            let missing = |a: &[i64], b: &[i64]| a.iter().enumerate()
                .filter_map(|(i, id)| (!b.contains(id)).then_some(i)).collect::<Vec<_>>();
            diff.update_ids(old, new, new.starts_with(old));
            assert_eq!(diff.added, missing(new, old));
            assert_eq!(diff.removed, missing(old, new));
            assert_eq!(Difference::removed_ids(old, new), diff.removed);
            assert!(!diff.rearranged);
        }
    }
}

#[test]
fn chip_frames_at_three_image_scales() {
    for scale in [1., 1.5, 2.] {
        let clear = p(26. / scale, 26. / scale);
        for rasterized in [true, false] {
            let item = chip(p(40., 18.), clear, rasterized);
            assert_eq!(item.size, p(74., 22.));
            assert_eq!(item.title, f(9., if rasterized { 1. } else { 2. }, 40., 18.));
            let y = (22. - clear.y) / 2.;
            let expected = if rasterized { y.round() } else { y };
            assert_eq!(item.clear, f(66. - clear.x, expected, clear.x, clear.y));
        }
    }
}

#[test]
fn bulk_slots_match_measurement_and_editor_insets() {
    for s in [1., 1.5, 2.] {
        for widths in [vec![], vec![60., 90., 120., 200.], vec![300.; 120]] {
            let widths: Vec<_> = widths.into_iter().map(|w| w / s).collect();
            let mut slots: Vec<_> = widths.iter().map(|&width| Slot { width, ..Slot::default() }).collect();
            let end = place(&mut slots, 340.);
            let full = flow(&widths, 340., false);
            assert_eq!(end, full.end);
            assert_eq!(slots.iter().map(|slot| p(slot.x, slot.y)).collect::<Vec<_>>(), full.origins);
            assert_eq!(content_height(end).min(108.), flow(&widths, 340., true).height.min(108.));
        }
    }
    assert_eq!(editor(p(5., 4.), 340.), (f(5., 7., 330., 16.), p(11., 7.)));
    assert_eq!(editor(p(210., 30.), 340.), (f(210., 33., 125., 16.), p(216., 33.)));
}

#[test]
fn motion_and_height_preserve_the_first_layout_and_reduced_motion() {
    for fresh in [true, false] {
        for reduced in [true, false] {
            assert_eq!(Motion::new(fresh, false, reduced), Motion::default());
            let motion = Motion::new(fresh, true, reduced);
            assert_eq!(motion.fades, fresh);
            assert_eq!(motion.pops, fresh && !reduced);
            assert_eq!(motion.movement, if fresh { 0 } else if reduced { 1 } else { 2 });
        }
    }
    let initial = resize(30., None, true);
    assert!(initial.changed && initial.first && !initial.animate && !initial.notify);
    assert!(!resize(56., None, true).notify);
    let grown = resize(500., Some(30.), true);
    assert_eq!(grown.height, 108.);
    assert!(grown.animate && grown.notify && !grown.first);
    assert!(!resize(900., Some(108.), true).changed);
}
