use super::*;
fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn at(x: f64) -> Point {
    point(x, 24.)
}
fn frames(width: f64, height: f64, count: usize, scale: f64, rtl: bool) -> Frames {
    let mut f = Frames::default();
    f.update(
        Geometry {
            width,
            height,
            scale,
            rtl,
            overlap: 0.,
        },
        count,
    );
    f
}
fn layout(rtl: bool) -> Frames {
    frames(408., 48., 4, 2., rtl)
}
fn settings(selected: i64, reorder: bool) -> Settings {
    Settings {
        selected,
        reorder,
        hidden: false,
    }
}
fn state(selected: i64, reorder: bool, elastic: bool) -> State {
    let mut s = State {
        elastic,
        ..State::default()
    };
    s.apply(
        settings(selected, reorder),
        point(408., 48.),
        &[0, 1, 2, 3],
        &[],
    );
    s
}
fn press(s: &mut State, index: usize, f: &Frames) {
    let x = center(f.items[index]);
    s.press(index, at(x), x, x, 10., &f.layout())
}
#[test]
fn frames_floor_to_pixels_and_mirror() {
    let items = frames(109., 40., 3, 2., false);
    for (i, (x, width)) in [(4., 33.5), (37.5, 33.5), (71., 34.)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            items.items[i],
            Frame {
                x,
                y: 4.,
                width,
                height: 32.
            }
        )
    }
    assert_eq!(
        frames(109., 40., 3, 0., false).items[1],
        Frame {
            x: 37.,
            y: 4.,
            width: 34.,
            height: 32.
        }
    );
    assert_eq!(
        layout(true).items[0],
        Frame {
            x: 304.,
            y: 4.,
            width: 100.,
            height: 40.
        }
    );
    assert!(frames(0., 0., 0, 2., false).items.is_empty());
}
#[test]
fn positions_clamp_and_lift() {
    let f = layout(false);
    let l = f.layout();
    assert_eq!([-50., 104., 900.].map(|x| l.position(x)), [0., 0.5, 3.]);
    assert_eq!(layout(true).layout().position(304.), 0.5);
    assert_eq!(
        l.selection_frame(0.5, true, true),
        Frame {
            x: 44.,
            y: -4.,
            width: 120.,
            height: 56.
        }
    );
    assert_eq!(l.selection_frame(9., false, false), f.items[3]);
}
#[test]
fn lens_stops_at_edge() {
    for rtl in [false, true] {
        let f = layout(rtl);
        assert_eq!(
            [204., 52., -50., 356., 900.].map(|x| f.layout().overshoot(x)),
            [0., -2., -4., 2., 4.]
        );
    }
    assert_eq!(Frames::default().layout().overshoot(10.), 0.);
    let f = layout(false);
    let mut s = state(3, false, false);
    press(&mut s, 3, &f);
    assert_eq!(s.drag(at(356.), 10.1, &f.layout()), Drag::Still);
    for (x, v) in [
        (357., 3.),
        (400., 4.),
        (420., 4.),
        (354., 0.),
        (356., 2.),
        (900., 4.),
    ] {
        assert_eq!(s.drag(at(x), 10.1, &f.layout()), Drag::Selects(false));
        assert_eq!(s.shown(), 3.);
        assert_eq!(s.gesture.unwrap().overshoot, v)
    }
}
#[test]
fn quick_drag_moves_selection() {
    let mut s = state(0, true, false);
    let f = layout(false);
    press(&mut s, 0, &f);
    let mut g = s.gesture.unwrap();
    assert_eq!(g.drag(point(56.5, 90.), 11., &f.layout(), true), None);
    assert!(!g.dragging);
    assert_eq!(
        g.drag(at(114.), 10.25, &f.layout(), true),
        Some((true, true))
    );
    assert!(!g.reorders);
    assert_eq!(g.nearest(4), 1);
    assert_eq!(g.nearest(1), 0);
    assert_eq!(
        g.drag(point(114., 25.), 12., &f.layout(), true),
        Some((false, false))
    );
    assert_eq!(g.slot(1), 1);
}
#[test]
fn held_drag_slack() {
    for rtl in [false, true] {
        let f = layout(rtl);
        let mut s = state(0, true, false);
        press(&mut s, 1, &f);
        let start = center(f.items[1]);
        for (delta, target) in [(53., 1), (55., 2), (47., 2), (45., 1)] {
            s.drag(
                at(start + if rtl { -delta } else { delta }),
                11.,
                &f.layout(),
            );
            assert_eq!(s.reordering().unwrap().destination, target)
        }
    }
}
#[test]
fn selection_follows_moving_item_and_stretch() {
    let item = Frame {
        x: 120.,
        y: 6.,
        width: 60.,
        height: 36.,
    };
    let f = layout(false);
    assert_eq!(
        f.layout().over(item, 1, 10.),
        Frame {
            x: 110.,
            width: 100.,
            ..item
        }
    );
    assert_eq!(f.layout().over(item, 7, 10.), Frame { x: 130., ..item });
    assert_eq!(
        stretched(item, point(2., 0.), point(12., 0.003)),
        Frame {
            x: 122.,
            y: 7.,
            ..item
        }
    );
}
#[test]
fn press_previews_release_selects_or_repeats() {
    let mut s = state(0, false, false);
    let f = layout(false);
    assert_eq!(s.update_preview(), None);
    press(&mut s, 2, &f);
    assert_eq!(s.update_preview(), Some(2));
    assert_eq!(s.update_preview(), None);
    assert_eq!(s.drag(point(256.5, 90.), 11., &f.layout()), Drag::Still);
    let g = s.end().unwrap();
    assert!(!g.dragging);
    assert_eq!(s.choose(g), Choice::Selected(2));
    assert_eq!(s.choose(g), Choice::Repeated(2));
    assert_eq!(s.update_preview(), Some(-1));
    assert!(s.end().is_none());
    assert_eq!(s.drag(at(0.), 3., &f.layout()), Drag::None);
}
#[test]
fn preview_follows_drag() {
    let mut s = state(0, false, false);
    let f = layout(false);
    press(&mut s, 0, &f);
    assert_eq!(s.drag(at(104.), 19., &f.layout()), Drag::Selects(true));
    assert_eq!(s.shown(), 0.5);
    assert_eq!(
        s.drag(point(104., 60.), 19., &f.layout()),
        Drag::Selects(false)
    );
    assert_eq!(s.drag(at(340.), 19., &f.layout()), Drag::Selects(true));
    assert_eq!(s.item_scale(3, false, false), 1.15);
    assert_eq!(s.item_scale(0, false, false), 1.);
    assert_eq!(s.item_scale(3, true, false), 1.);
    assert_eq!(s.item_scale(3, false, true), 1.);
    let g = s.end().unwrap();
    assert_eq!(s.choose(g), Choice::Selected(3));
}
#[test]
fn held_only_where_allowed() {
    for (time, allow, reorder) in [
        (10.25, true, false),
        (10.251, true, true),
        (11., false, false),
    ] {
        let mut s = state(0, allow, false);
        let f = layout(false);
        press(&mut s, 0, &f);
        for (x, t, start) in [(154., time, true), (254., 19., false)] {
            assert_eq!(
                s.drag(at(x), t, &f.layout()),
                if reorder {
                    Drag::Reorders(start)
                } else {
                    Drag::Selects(true)
                }
            )
        }
        assert_eq!(s.reordering().is_some(), reorder);
        assert_eq!(s.selecting().is_none(), reorder);
    }
    let f = frames(408., 48., 1, 2., false);
    let mut s = state(0, true, false);
    s.keys.truncate(1);
    press(&mut s, 0, &f);
    assert_eq!(s.drag(at(254.), 19., &f.layout()), Drag::Selects(false));
}
#[test]
fn reorder_slots_and_centers() {
    let f = layout(false);
    for (source, x, destination, slots, order, centers) in [
        (
            0,
            260.,
            2,
            [0, 0, 1, 3],
            [2, 0, 1, 3],
            [260., 54., 154., 354.],
        ),
        (
            3,
            154.,
            1,
            [0, 2, 3, 3],
            [0, 2, 3, 1],
            [54., 254., 354., 154.],
        ),
    ] {
        let mut s = state(0, true, false);
        press(&mut s, source, &f);
        s.drag(at(x), 11., &f.layout());
        let g = s.reordering().unwrap();
        let indices = [0, 1, 2, 3];
        assert_eq!(g.destination, destination);
        assert_eq!(indices.map(|i| g.slot(i)), slots);
        assert_eq!(indices.map(|i| g.moved_index(i)), order);
        assert_eq!(g.followed_position(source), Some(g.position));
        assert_eq!(g.followed_position(2), None);
        assert_eq!(
            indices.map(|i| f.item_center(i, 80., s.gesture).unwrap()),
            centers
        );
    }
    assert_eq!(
        [0, 1, 2, 3].map(|i| f.item_center(i, 80.5, None).unwrap()),
        [53.75, 153.75, 253.75, 353.75]
    );
}
#[test]
fn moving_tab_is_held_where_shown() {
    let f = layout(false);
    let mut s = state(0, false, false);
    s.press(1, at(154.), 129., 154., 10., &f.layout());
    assert_eq!(s.gesture.unwrap().held_position, Some(0.75));
    assert_eq!(f.item_center(1, 80., s.gesture), Some(129.));
    assert_eq!(f.item_center(2, 80., s.gesture), Some(254.));
    s.press(1, at(154.), 179., 154., 10., &f.layout());
    s.drag(at(204.), 10.1, &f.layout());
    let g = s.gesture.unwrap();
    assert_eq!(g.followed_position(1), Some(1.25));
    assert_eq!(g.followed_position(0), None);
    press(&mut s, 1, &f);
    assert_eq!(s.gesture.unwrap().held_position, None);
}
#[test]
fn selection_preserved_through_reordering() {
    let f = layout(false);
    for (index, from, to, expected) in [
        (0, 0, 2, 2),
        (1, 0, 2, 0),
        (3, 0, 2, 3),
        (1, 3, 0, 2),
        (2, 1, 1, 2),
    ] {
        let mut s = state(index, true, false);
        press(&mut s, from, &f);
        s.drag(
            at(center(f.items[to]) + if from == to { 10. } else { 0. }),
            15.,
            &f.layout(),
        );
        s.reorder(s.reordering().unwrap());
        assert_eq!(s.selected(), expected);
    }
    assert!(f.keeps_reorder(point(-15., -19.)));
    assert!(!f.keeps_reorder(at(-17.)));
    assert!(!f.keeps_reorder(point(24., 69.)));
}
#[test]
fn group_changes_interrupt_press() {
    let size = point(408., 48.);
    let keys = &[0, 1, 2, 3];
    let order = &[3, 1, 2, 0];
    let plain = state(0, false, false);
    let elastic = state(0, false, true);
    let both = state(0, true, true);
    let check = |s: &State, settings, size, keys: &[u64], group_changed| {
        let c = s.change(settings, size, keys, &[], group_changed);
        [c.selects, c.rebuilds, c.cancels]
    };
    let default = Settings::default();
    assert_eq!(check(&plain, default, size, keys, false), [false; 3]);
    assert_eq!(
        check(&plain, default, size, keys, true),
        [false, false, true]
    );
    assert_eq!(
        check(&plain, default, point(300., 48.), keys, false),
        [false, true, true]
    );
    assert_eq!(
        check(&plain, default, size, &keys[..3], false),
        [false, true, true]
    );
    assert_eq!(
        check(
            &plain,
            Settings {
                hidden: true,
                ..default
            },
            size,
            keys,
            false
        ),
        [false, false, true]
    );
    assert_eq!(
        check(&plain, settings(0, true), size, keys, false),
        [false, false, true]
    );
    assert_eq!(
        check(&plain, settings(2, false), size, order, false),
        [true, false, false]
    );
    assert_eq!(
        check(&elastic, settings(2, false), size, keys, false),
        [true, false, true]
    );
    assert_eq!(
        check(&elastic, default, size, order, false),
        [false, false, true]
    );
    assert_eq!(
        check(&both, settings(2, true), size, order, false),
        [true, false, false]
    );
}
#[test]
fn missing_tabs_clamp_once() {
    for (i, n) in [(9, 4), (-1, 4), (1, 0)] {
        let mut s = state(i, false, true);
        let keys = &[0, 1, 2, 3][..n];
        let setting = settings(i, false);
        s.apply(setting, s.size, keys, &[]);
        assert_eq!(
            s.change(setting, s.size, keys, &[], false),
            Change::default()
        );
    }
    assert_eq!(state(9, false, false).selected, 3);
    assert_eq!(state(-4, false, false).selected, 0);
    assert_eq!(state(i64::MAX, false, false).selected, 3);
    let mut s = state(3, false, false);
    assert!(
        s.change(settings(2, false), s.size, &s.keys, &[], false)
            .selects
    );
    s.remove_items();
    assert_eq!(s.count(), 0);
    assert_eq!(s.size.x, 408.);
    s.apply(settings(2, false), Point::default(), &[], &[]);
    assert_eq!(s.selected, 0);
}

#[test]
fn pill_follows_selection_lift_and_pickup() {
    use crate::controls::tab_feedback::{Pill, Stretch};

    let f = layout(false);
    let read = |s: &State, native, reduced, origin, stretch| {
        s.pill(&f.layout(), native, reduced, origin, stretch, |i| (f.items[i], 30.))
    };
    let zero = Point::default();
    let idle = state(2, false, false);
    let flat = Pill { frame: Frame { x: 200., y: 3., ..f.items[2] }, lifted: false, lens: false, pill: true, plate: false };
    assert_eq!(read(&idle, false, false, point(4., 1.), None), flat);
    assert_eq!(read(&idle, true, false, zero, None), Pill { frame: f.items[2], pill: false, lens: true, ..flat });
    let stretch = Stretch { scale: point(2., 1.), translation: point(12., 3.) };
    for elastic in [false, true] {
        let mut s = state(0, false, elastic);
        assert_eq!(s.bar_stretch(zero), None);
        s.press(1, point(154., 20.), 154., 154., 10., &f.layout());
        let raised = Pill { frame: Frame { x: 96., y: -4., width: 116., height: 56. }, lifted: true, plate: true, ..flat };
        assert_eq!(read(&s, false, false, zero, None), raised);
        assert_eq!(read(&s, true, false, zero, None), Pill {
            frame: Frame { x: 94., width: 120., ..raised.frame }, lens: true, pill: false, plate: false, ..raised
        });
        assert_eq!(read(&s, false, true, zero, Some(stretch)), Pill { frame: f.items[1], ..flat });
        let moved = if elastic { Frame { x: 98., y: -3., ..raised.frame } } else { raised.frame };
        assert_eq!(read(&s, false, false, zero, Some(stretch)).frame, moved);
        assert_eq!(s.bar_stretch(point(159., 18.)), elastic.then(|| Stretch::tracking(point(408., 48.), point(5., -2.), 4.)));
        let mut held = state(0, false, elastic);
        held.glass = true;
        press(&mut held, 3, &f);
        held.drag(at(500.), 11., &f.layout());
        let frame = Frame { x: if elastic { 300. } else { 296. }, ..raised.frame };
        assert_eq!(read(&held, true, false, zero, Some(stretch)).frame, frame);
    }
    let mut s = state(1, true, false);
    press(&mut s, 0, &f);
    s.drag(at(200.), 11., &f.layout());
    assert!(s.reordering().is_some());
    assert_eq!(read(&s, false, false, zero, None), Pill { frame: Frame { x: 134., ..f.items[1] }, pill: false, ..flat });
    assert!(!read(&s, true, false, zero, None).lens);
    assert!(read(&s, false, true, zero, None).pill);
    assert_eq!(Pill::dropped(Frame { x: 0., y: 0., width: 100., height: 40. }), Frame { x: 10., y: 8., width: 80., height: 24. });
}

#[test]
fn glass_follows_in_whole_points_after_lift_until_pickup() {
    use crate::controls::tab_feedback::{Spring, Stretch};

    let f = layout(false);
    let touch = point(158.6, 18.4);
    for elastic in [false, true] {
        for glass in [false, true] {
            let mut s = state(0, false, elastic);
            s.glass = glass;
            assert_eq!(s.stretches(), elastic);
            assert_eq!(s.followed(touch), touch);
            assert!(!glass || !s.bar_follows(20.));
            assert!(s.bar_stretch(touch).is_none());
            let start = point(154., 20.);
            s.press(1, start, 154., 154., 10., &f.layout());
            assert_eq!(s.followed(touch), if glass && elastic { point(159., 18.4) } else { touch });
            assert_eq!([10., 10.44, 10.46].map(|t| s.bar_follows(t)), [!glass, !glass, true]);
            if glass {
                assert_eq!(s.bar_stretch(touch), elastic.then(|| Stretch::bar(point(408., 48.), start, touch)));
            }
            let mut held = state(0, true, elastic);
            held.glass = glass;
            press(&mut held, 0, &f);
            assert_eq!(held.stretches(), elastic && glass);
            held.drag(at(200.), 11., &f.layout());
            assert!(held.reordering().is_some());
            assert!(!held.stretches());
        }
    }
    let springs = [Spring::Lift, Spring::Drop, Spring::BarLift, Spring::BarDrop];
    assert_eq!(springs.map(|spring| spring.parameters().1), [568., 460., 411., 311.5]);
}
