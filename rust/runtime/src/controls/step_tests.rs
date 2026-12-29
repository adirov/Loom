use super::*;

fn size(width: f64, height: f64) -> Size {
    Size { width, height }
}
fn geometry(
    count: usize,
    titled: bool,
    width: f64,
    scale: f64,
    leading: f64,
    trailing: f64,
    markers: &[f64],
) -> Geometry {
    Geometry::new(
        size(width, if titled { 70. } else { 40. }),
        count,
        Insets {
            top: 12.,
            leading,
            bottom: 12.,
            trailing,
        },
        titled,
        markers,
        scale,
    )
}
fn track(count: usize) -> Geometry {
    geometry(count, true, 400., 2., 14., 14., &[])
}
fn shown(value: f64) -> StepSlider {
    let mut s = StepSlider::default();
    assert!(s.show(value, 4, false, 0.));
    s
}
fn press(s: &mut StepSlider, i: usize, reduce: bool, t: f64) -> Option<f64> {
    let g = geometry(4, true, 400., 1., 14., 14., &[]);
    s.press(
        Point {
            x: g.center(i),
            y: 47.,
        },
        &g,
        true,
        reduce,
        t,
    )
}
fn settle(from: f64, to: f64, begin: f64) -> Settle {
    Settle { from, to, begin }
}
fn pick(s: &mut StepSlider, i: usize, t: f64) -> bool {
    press(s, i, false, t);
    s.release(false, t).unwrap().changes
}

#[test]
fn overshoot_ends_on_step() {
    let curve = settle(1., 3., 10.);
    let p: Vec<_> = curve.samples().map(|(_, p)| p).collect();
    assert_eq!(p.first(), Some(&1.));
    assert_eq!(p.last(), Some(&3.));
    let peak = p.iter().copied().fold(0., f64::max);
    assert!(peak > 3.002 && peak < 3.02);
    assert_eq!(curve.position(9.), 1.);
    assert!((curve.position(10. + 0.35 / 2.) - p[30]).abs() < 1e-6);
    assert_eq!(curve.position(11.), 3.);
}

#[test]
fn dots_change_when_thumb_passes() {
    let mut passed = vec![];
    let mut times = vec![];
    let c = settle(0., 2., 0.);
    for i in [0, 3] {
        assert!(!c.dot_track(i, &mut passed, &mut times));
    }
    assert!(c.dot_track(1, &mut passed, &mut times));
    assert_eq!(passed, [false, true]);
    assert_eq!(times.len(), 3);
    assert_eq!(times[0], 0.);
    assert_eq!(times[2], 1.);
    let near = times[1];
    assert!(c.dot_track(2, &mut passed, &mut times));
    assert!(near < times[1]);
    assert!(settle(2., 0., 0.).dot_track(1, &mut passed, &mut times));
    assert_eq!(passed, [true, false]);
}

#[test]
fn press_moves_to_pointer_and_release_to_nearest_step() {
    let mut s = shown(0.);
    let g = geometry(4, true, 400., 1., 14., 14., &[]);
    assert_eq!(
        s.press(Point { x: 200., y: 8. }, &g, true, false, 10.),
        None
    );
    assert!(!s.tracking());
    assert_eq!(press(&mut s, 2, false, 10.), Some(0.));
    assert!(s.lifted());
    assert_eq!(s.settle(10.), Some(settle(0., 2., 10.)));
    assert!(s.drag(g.center(1) + g.per * 0.25, &g));
    assert_eq!(s.target(), 1.25);
    assert_eq!(s.settle(10.), None);
    assert_eq!(
        s.release(false, 11.),
        Some(StepRelease {
            from: 1.25,
            index: 1,
            changes: true
        })
    );
    assert_eq!(s.settle(11.3), Some(settle(1.25, 1., 11.)));
    assert_eq!(s.settle(11.4), None);
    assert!(!s.tracking());
    assert_eq!(s.target(), 1.);
    assert!(!s.drag(0., &g));
}
#[test]
fn press_during_settle_starts_at_visible_place() {
    let mut s = shown(0.);
    press(&mut s, 3, false, 10.);
    let from = press(&mut s, 1, false, 10.1).unwrap();
    assert!(from > 0.1 && from < 2.9);
    assert_eq!(s.settle(10.1), Some(settle(from, 1., 10.1)));
}
#[test]
fn reduce_motion_neither_lifts_nor_settles() {
    let mut s = shown(0.);
    assert_eq!(press(&mut s, 3, true, 10.), Some(0.));
    assert!(!s.lifted());
    assert_eq!(s.settle(10.), None);
    assert_eq!(s.position(10.), 3.);
    assert!(s.release(true, 10.).unwrap().changes);
    assert_eq!(s.settle(10.), None);
}
#[test]
fn lens_skips_idle_checks() {
    let mut s = shown(0.);
    assert_eq!(s.lens(false, false, || panic!()), Lens::Unchanged);
    press(&mut s, 2, false, 10.);
    let mut checks = 0;
    assert_eq!(
        s.lens(false, false, || {
            checks += 1;
            true
        }),
        Lens::Update
    );
    assert_eq!(checks, 1);
    assert_eq!(s.lens(true, false, || false), Lens::Remove);
    s.release(false, 10.1);
    assert_eq!(s.lens(true, false, || true), Lens::Update);
}
#[test]
fn thumb_fades_fast_at_first() {
    assert_eq!(
        [0., 0.05, 0.1, 0.15, 0.2].map(|t| (fade(t) * 100.).round() as i32),
        [0, 38, 68, 91, 100]
    );
}
#[test]
fn reduce_motion_on_release_keeps_selection() {
    let mut s = shown(0.);
    press(&mut s, 2, false, 10.);
    assert!(s.lifted() && s.settle(10.).is_some());
    let release = s.release(true, 10.1).unwrap();
    assert_eq!(release.index, 2);
    assert!(release.changes);
    assert_eq!(s.settle(10.1), None);
    assert_eq!(s.lens(true, true, || true), Lens::Remove);
}
#[test]
fn choice_held_until_host_replies_or_hold_ends() {
    let mut s = shown(0.);
    let end = 10. + 0.42 + 1.;
    let choose = |s: &mut StepSlider| {
        press(s, 2, false, 10.);
        s.release(true, 10.);
    };
    choose(&mut s);
    assert!(!s.show(0., 4, false, end));
    assert_eq!(s.current, 2);
    assert!(s.show(0., 4, false, end + 0.01));
    assert_eq!(s.current, 0);
    choose(&mut s);
    assert!(!s.show(2., 4, false, 10.5));
    assert!(s.show(1., 4, false, 10.6));
    assert_eq!(s.current, 1);
    choose(&mut s);
    assert!(s.show(1., 2, true, 10.1));
    assert_eq!(s.current, 1);
    choose(&mut s);
    s.drop_commit();
    assert!(s.show(0., 4, false, 10.1));
    assert_eq!(s.current, 0);
}
#[test]
fn releasing_on_host_step_changes_nothing() {
    let mut s = shown(1.);
    assert!(!pick(&mut s, 1, 10.));
    assert!(s.show(3., 4, false, 10.));
    assert_eq!(s.current, 3);
}
#[test]
fn returning_to_host_step_changes_while_another_is_reported() {
    let mut s = shown(0.);
    assert!(pick(&mut s, 3, 10.));
    assert!(!pick(&mut s, 0, 10.1));
    assert!(pick(&mut s, 3, 10.2));
    s.report(3);
    assert!(!s.show(0., 4, false, 10.7));
    assert!(pick(&mut s, 0, 10.8));
    s.report(0);
    assert!(!s.show(0., 4, false, 11.3));
    assert!(!pick(&mut s, 0, 11.4));
    assert!(pick(&mut s, 3, 11.5));
    s.report(3);
    assert!(s.show(3., 4, true, 11.6));
    assert!(!pick(&mut s, 3, 11.7));
}
#[test]
fn refused_step_forgotten_after_hold() {
    let mut s = shown(0.);
    pick(&mut s, 3, 10.);
    s.report(3);
    assert!(s.show(0., 4, false, 60.));
    assert!(!pick(&mut s, 0, 61.));
}
#[test]
fn cancel_returns_to_host() {
    let mut s = shown(1.);
    assert!(!s.cancel());
    press(&mut s, 3, false, 10.);
    assert!(s.cancel());
    assert_eq!(s.current, 1);
    assert_eq!(s.position(10.), 1.);
    assert!(s.release(false, 10.).is_none());
}
#[test]
fn release_without_steps_ends_press() {
    let mut s = shown(1.);
    press(&mut s, 3, false, 10.);
    assert!(s.show(1., 0, true, 10.));
    assert!(s.release(false, 11.).is_none());
    assert!(!s.tracking());
    assert!(s.show(1., 4, true, 12.));
    assert_eq!(s.position(12.), 1.);
}
#[test]
fn steps_stop_at_both_ends() {
    let mut s = shown(2.);
    assert_eq!(s.step(5), Some(3));
    assert_eq!(s.step(1), None);
    assert_eq!(s.step(-9), Some(0));
    assert_eq!(s.step(-1), None);
    let mut s = StepSlider::default();
    assert!(s.show(0., 0, false, 0.));
    assert_eq!(s.step(1), None);
}
fn titles(g: &Geometry) -> [f64; 4] {
    std::array::from_fn(|i| g.title(i, size(40., 14.), None, None).0.x)
}
#[test]
fn titles_fit_with_images() {
    let g = geometry(4, true, 400., 1., 14., 14., &[]);
    let s = size(40., 14.);
    assert_eq!(g.line(), frame(30., 46., 339., 2.));
    assert_eq!(g.square(1), frame(138., 42., 10., 10.));
    assert_eq!(g.dot(0), frame(28., 45., 4., 4.));
    assert_eq!(titles(&g), [14., 123., 236., 346.]);
    assert_eq!(
        g.title(1, s, Some(size(12., 10.)), None),
        (frame(130., 13., 40., 14.), Some(frame(116., 13., 12., 10.)))
    );
    assert_eq!(g.caption(s), frame(180., 12., 40., 14.));
    assert_eq!(g.marker(0, s).x, 14.);
    assert_eq!(g.marker(1, s).x + s.width, 386.);
    assert_eq!(g.remainder(1.), 226.);
    assert_eq!(g.remainder(9.), 0.);
}
#[test]
fn thumb_and_press_follow_line() {
    let g = track(4);
    for (pos, x) in [(0., 14.5), (1., 127.5), (3., 353.5)] {
        assert_eq!(g.thumb(pos), frame(x, 37., 32., 20.));
    }
    assert!(Geometry::lifted(g.thumb(0.)).x >= 0.);
    assert!(Geometry::lifted(g.thumb(3.)).x + 46. <= 400.);
    assert_eq!(Geometry::lifted(g.thumb(1.)), frame(120.5, 33., 46., 28.));
    assert_eq!(g.press_area(), Some(frame(10.5, 31., 379., 32.)));
    assert!(!track(0).contains(Point { x: 14., y: 47. }));
    assert_eq!(g.position(f64::NAN), 0.);
    assert_eq!(g.position(f64::INFINITY), 3.);
    let g = geometry(4, true, 400., 2., 0., 0., &[]);
    assert!(g.thumb(0.).x >= 0. && g.thumb(3.).x + 32. <= 400.);
}
#[test]
fn markers_inset_line() {
    let g = geometry(3, false, 400., 2., 14., 14., &[8., 11.]);
    assert_eq!(g.line(), frame(50., 19., 297., 2.));
    assert_eq!(g.per, 148.5);
    let first = g.marker(0, size(8., 14.));
    let last = g.marker(1, size(11., 18.));
    assert_eq!(first, frame(14., 13., 8., 14.));
    assert_eq!(last, frame(375., 11., 11., 18.));
    assert!(Geometry::lifted(g.thumb(0.)).x > first.x + first.width);
    assert!(Geometry::lifted(g.thumb(2.)).x + 46. < last.x);
}
#[test]
fn uneven_padding() {
    let g = geometry(4, true, 400., 2., 100., 0., &[]);
    assert_eq!(g.line(), frame(116.5, 46., 267., 2.));
    assert_eq!(g.min_x + g.line_width, 383.5);
    assert_eq!(g.remainder(3.), 0.);
    assert_eq!(g.remainder(0.), 267.);
    assert_eq!(titles(&g), [100., 185.5, 274.5, 360.]);
}
#[test]
fn steps_stay_on_pixels() {
    assert_eq!(
        [1., 2., 0., f64::NAN].map(|scale| geometry(12, true, 400., scale, 14., 14., &[]).per),
        [30., 30.5, 30., 30.]
    );
}
#[test]
fn crowded_steps_keep_track_without_marks() {
    let g = track(100000);
    assert!(g.marks().is_empty());
    assert!((g.position(370.) - 99999.).abs() < 0.001);
    assert!((g.center_x(99999.) - 370.).abs() < 0.001);
    assert_eq!(g.stride(), 1177);
    assert_eq!(track(4).marks(), 0..4);
    assert_eq!(track(4).stride(), 1);
    let g = geometry(5, true, 20., 2., 14., 14., &[]);
    assert_eq!(g.stride(), 5);
    assert_eq!(g.line_width, 0.);
    assert!(g.marks().is_empty());
    assert_eq!(g.position(400.), 0.);
}
#[test]
fn the_title_beside_the_last_one_keeps_clear_of_it() {
    let g = geometry(3, true, 260., 2., 14., 14., &[]);
    let first = g.title(0, size(20., 14.), None, None).0;
    let end = g.title(2, size(70., 14.), None, None);
    let room = Geometry::title_room(first, end);
    assert_eq!(room, (first.x + 24., end.0.x - 6.));
    let free = g.title(1, size(20., 14.), None, None);
    assert_eq!(g.title(1, size(20., 14.), None, Some(room)), free);
    let wide = g.title(1, size(120., 14.), None, Some(room)).0;
    assert_eq!((wide.x + wide.width, wide.width), (room.1, 120.));
    let (title, image) = g.title(1, size(120., 14.), Some(size(40., 14.)), Some(room));
    assert_eq!((title.width, image), (0., Some(title)));
}

#[test]
fn the_thumb_settles_at_the_same_step_when_the_slider_resizes() {
    let mut s = shown(0.);
    assert!(pick(&mut s, 3, 10.));
    let movement = s.settle(10.1).unwrap();
    assert_eq!(movement, settle(0., 3., 10.));
    for (width, time) in [(300., 10.1), (350., 11.1)] {
        let g = geometry(4, true, width, 2., 14., 14., &[]);
        assert_eq!(g.size.width, width);
        assert_eq!(g.thumb(s.target()).x + 16., g.center(3));
        assert_eq!(g.thumb(movement.from).x + 16., g.center(0));
        assert_eq!(s.settle(time).is_some(), width == 300.);
    }
}

#[test]
fn a_click_aims_at_the_pointer_and_snaps_to_the_step_on_release() {
    let g = track(4);
    let mut s = shown(1.);
    let point = Point { x: g.center(3) - 2., y: 47. };
    assert_eq!(s.press(point, &g, false, false, 10.), Some(1.));
    assert!(s.tracking());
    assert_eq!(s.current, 3);
    let movement = s.settle(10.).unwrap();
    assert_eq!(SETTLE.duration, 0.35);
    assert_eq!(SETTLE.kind, CurveKind::Bezier([0.5, 1. + 0.4 / 3., 1., 1.]));
    assert_eq!(g.center_x(movement.from), g.center(1));
    assert!((g.center_x(movement.to) - point.x).abs() < 0.001);
    let (mut passed, mut times) = (Vec::new(), Vec::new());
    assert!(movement.dot_track(2, &mut passed, &mut times));
    assert_eq!(passed, [false, true]);
    assert_eq!(times.len(), 3);
    assert!(s.release(false, 10.).unwrap().changes);
    assert!(!s.tracking());
    assert_eq!(g.thumb(s.target()).x + 16., g.center(3));
    assert_eq!(s.held_until(), Some(10. + 0.42 + 1.));
    assert!(!s.show(2., 4, false, 10.1));
    assert_eq!(s.current, 3);
    assert!(s.show(0., 4, false, 11.43));
    assert_eq!(s.current, 0);
}

#[test]
fn a_drag_moves_the_thumb_and_track_together_until_release_or_cancel() {
    let g = track(4);
    for cancel in [false, true] {
        let mut s = shown(0.);
        press(&mut s, 0, false, 10.);
        let x = g.center(1) + 30.;
        assert!(s.drag(x, &g));
        assert!((s.target() - (1. + 30. / g.per)).abs() < 1e-6);
        assert_eq!(s.current, 1);
        assert!((g.thumb(s.position(10.)).x + 16. - x).abs() < 1e-6);
        assert!((g.min_x + g.line_width - g.remainder(s.target()) - x).abs() < 1e-6);
        assert!(s.settle(10.).is_none());
        assert!(s.drag(g.center(2) - 20., &g));
        assert_eq!(s.current, 2);
        if cancel {
            assert!(s.cancel());
            assert_eq!(s.current, 0);
            assert_eq!(g.thumb(s.position(10.)).x + 16., g.center(0));
        } else {
            assert_eq!(s.release(false, 10.).unwrap().index, 2);
            assert!(s.settle(10.).is_some());
            assert_eq!(g.thumb(s.target()).x + 16., g.center(2));
        }
    }
}
