use super::*;
use Axis::{Horizontal as H, Vertical as V};

fn target(index: u32, axis: Axis, offset: f64, limit: f64) -> Target {
    Target::new(InstanceId(index.into()), index, axis, offset, limit)
}
fn run(
    r: &mut Router,
    t: &[Target],
    dx: f64,
    dy: f64,
    precise: bool,
    time: f64,
) -> (Axis, Vec<(u32, f64, f64)>, f64) {
    let mut steps = Vec::new();
    let (axis, left) = r.route(t, Point { x: dx, y: dy }, precise, time, |s| {
        steps.push((s.instance, s.offset, s.consumed))
    });
    (axis, steps, left)
}

#[test]
fn diagonal_lock_expires() {
    let mut r = Router::default();
    let mut chain = [target(0, H, 0., 300.), target(1, V, 0., 1000.)];
    assert_eq!(
        run(&mut r, &chain, -30., -5., true, 0.),
        (H, vec![(0, 30., 30.)], 0.)
    );
    chain[0].offset = 30.;
    assert_eq!(
        run(&mut r, &chain, -10., -40., true, 0.016),
        (H, vec![(0, 40., 10.)], 0.)
    );
    assert_eq!(
        run(&mut r, &chain, -2., -50., true, 0.5),
        (V, vec![(1, 50., 50.)], 0.)
    );
}
#[test]
fn gesture_starts_without_overflow() {
    let mut r = Router::default();
    let strip = target(0, H, 0., 300.);
    let list = target(1, V, 0., 500.);
    let mut fitting = strip;
    fitting.limit = 0.;
    run(&mut r, &[fitting, list], -9., 0., true, 0.);
    assert_eq!(r.axis, None);
    assert_eq!(
        run(&mut r, &[strip, list], 0., -5., true, 0.016).1,
        [(1, 5., 5.)]
    );
    run(&mut r, &[strip], 0., -5., true, 1.);
    assert_eq!(r.axis, None);
    assert_eq!(run(&mut r, &[strip], -9., 0., true, 1.016).1, [(0, 9., 9.)]);
    run(&mut r, &[strip, list], 8., 0., true, 2.);
    assert_eq!(
        run(&mut r, &[strip, list], -5., -20., true, 2.016).1,
        [(0, 5., 5.)]
    );
}
#[test]
fn default_strip_maps_vertical_wheel() {
    let mut r = Router::default();
    let mut strip = target(0, H, 0., 80.);
    strip.redirects = true;
    let list = target(1, V, 0., 500.);
    assert_eq!(
        run(&mut r, &[strip, list], 0., -40., false, 0.).1,
        [(0, 40., 40.)]
    );
    strip.offset = 40.;
    assert_eq!(
        run(&mut r, &[strip], 50., -10., true, 1.).1,
        [(0, 50., 10.)]
    );
    strip.offset = 50.;
    assert_eq!(
        run(&mut r, &[strip, list], 0., -70., true, 1.01),
        (H, vec![(0, 80., 30.)], 40.)
    );
    strip.offset = 80.;
    assert_eq!(
        run(&mut r, &[strip], 20., 0., true, 1.02).1,
        [(0, 60., -20.)]
    );
    let mut inner = strip;
    inner.id = InstanceId(2);
    inner.instance = 2;
    inner.offset = 0.;
    strip.offset = 60.;
    assert_eq!(
        run(&mut r, &[inner, strip], 0., 10., true, 1.03).1,
        [(0, 50., -10.)]
    );
    let mut fitting = strip;
    fitting.limit = 0.;
    assert_eq!(
        run(&mut r, &[fitting, list], 0., -10., true, 2.).1,
        [(1, 10., 10.)]
    );
    assert_eq!(
        run(&mut r, &[strip, list], 0., -10., true, 2.01).1,
        [(1, 10., 10.)]
    );
}
#[test]
fn removal_transfers_ownership_and_reset_clears_it() {
    for axis in [H, V] {
        let mut r = Router::default();
        let strip = axis == H;
        let mut child = target(0, axis, 0., if strip { 100. } else { 200. });
        let mut parent = target(
            1,
            axis,
            if strip { 10. } else { 0. },
            if strip { 200. } else { 800. },
        );
        child.redirects = strip;
        parent.redirects = strip;
        let mut chain = vec![child, parent];
        if strip {
            chain.push(target(2, V, 0., 500.));
        }
        assert_eq!(run(&mut r, &chain, 0., -20., true, 0.).1, [(0, 20., 20.)]);
        assert_eq!(r.owner, Some(child.id));
        assert_eq!(
            run(&mut r, &chain[1..], 0., -30., true, 0.016),
            (axis, vec![(1, parent.offset + 30., 30.)], 0.)
        );
        assert_eq!(r.owner, Some(parent.id));
        r.reset();
        assert_eq!((r.owner, r.axis, r.last), (None, None, None));
    }
}

#[test]
fn precise_nested_vertical_wheel_hands_off_the_exact_remainder() {
    let mut r = Router::default();
    let chain = [target(0, V, 90., 100.), target(1, V, 20., 500.)];
    assert_eq!(
        run(&mut r, &chain, 0., -30., true, 0.),
        (V, vec![(0, 100., 10.), (1, 40., 20.)], 0.)
    );
}

#[test]
fn precise_outer_vertical_wheel_still_scrolls_without_nested_child() {
    let mut r = Router::default();
    assert_eq!(
        run(&mut r, &[target(1, V, 20., 500.)], 0., -30., true, 0.),
        (V, vec![(1, 50., 30.)], 0.)
    );
}

#[test]
fn precise_cross_axis_wheel_still_reaches_the_matching_parent() {
    let mut r = Router::default();
    let chain = [target(0, V, 100., 100.), target(1, H, 20., 500.)];
    assert_eq!(
        run(&mut r, &chain, -30., 0., true, 0.),
        (H, vec![(1, 50., 30.)], 0.)
    );
}

#[test]
fn parent_gets_exact_remainder() {
    let mut r = Router::default();
    assert_eq!(
        run(
            &mut r,
            &[target(0, V, 80., 100.), target(1, V, 10., 500.)],
            0.,
            -50.,
            false,
            0.
        ),
        (V, vec![(0, 100., 20.), (1, 40., 30.)], 0.)
    );
}
#[test]
fn shrink_does_not_inflate_handoff() {
    let mut r = Router::default();
    assert_eq!(
        run(
            &mut r,
            &[target(0, V, 120., 100.), target(1, V, 0., 500.)],
            0.,
            -10.,
            true,
            0.
        ),
        (V, vec![(1, 10., 10.)], 0.)
    );
}
#[test]
fn lost_horizontal_owner() {
    let tabs = target(0, H, 40., 300.);
    let fitting = target(0, H, 0., 0.);
    let list = target(1, V, 40., 500.);
    let pager = target(2, H, 0., 400.);
    for mut chain in [
        vec![list],
        vec![fitting, list],
        vec![list, pager],
        vec![fitting, list, pager],
    ] {
        let mut r = Router::default();
        run(&mut r, &[tabs, list, pager], -8., 0., true, 0.);
        assert_eq!((r.owner, r.axis), (Some(tabs.id), Some(H)));
        for step in 1..=3 {
            let result = run(&mut r, &chain, -1., -12., true, step as f64 * 0.016);
            assert_eq!(result, (V, vec![(1, 40. + 12. * step as f64, 12.)], 0.));
            assert_eq!(r.owner, Some(list.id));
            chain.iter_mut().find(|t| t.id == list.id).unwrap().offset = result.1[0].1;
        }
    }
    let mut r = Router::default();
    run(&mut r, &[tabs, list, pager], -8., 0., true, 0.);
    assert_eq!(
        run(&mut r, &[list, pager], -9., -4., true, 0.016).1,
        [(2, 9., 9.)]
    );
    let mut r = Router::default();
    let edge = target(0, H, 0., 300.);
    run(&mut r, &[edge, list], 8., 0., true, 0.);
    assert_eq!((r.axis, r.owner), (Some(H), None));
    assert_eq!(
        run(&mut r, &[list], 0., -12., true, 0.016).1,
        [(1, 52., 12.)]
    );
}
#[test]
fn lost_vertical_owner() {
    let inner = target(0, V, 0., 100.);
    let outer = target(1, V, 0., 500.);
    let tabs = target(2, H, 0., 300.);
    let mut r = Router::default();
    run(&mut r, &[inner, outer, tabs], 0., -12., true, 0.);
    assert_eq!(
        run(&mut r, &[outer, tabs], -3., -2., true, 0.016).1,
        [(1, 2., 2.)]
    );
    let mut r = Router::default();
    run(&mut r, &[inner, tabs], 0., -12., true, 0.);
    assert_eq!(run(&mut r, &[tabs], -9., -1., true, 0.016).1, [(2, 9., 9.)]);
    assert_eq!(r.axis, Some(H));
    let mut r = Router {
        axis: Some(V),
        owner: Some(inner.id),
        last: Some(0.),
        ..Default::default()
    };
    assert_eq!(
        run(&mut r, &[target(0, V, 0., 0.), tabs], -6., -1., true, 0.016).1,
        []
    );
    assert_eq!((r.axis, r.owner), (Some(V), Some(inner.id)));
}
#[test]
fn page_movement_clamps() {
    for (offset, direction, expected) in [(0., 1., 450.), (100., -1., 0.), (800., 1., 1000.)] {
        assert_eq!(
            Router::page_offset(offset, 1000., 500., direction),
            expected
        );
    }
}
#[test]
fn resizes_and_removals_keep_owner_offsets_and_end_requests() {
    for scale in [1., 2.] {
        let mut router = Router::default();
        let mut offsets = [0.; 2];
        let mut expected = [0.0_f64; 2];
        let (mut requests, mut expected_requests) = (0, 0);
        let mut times = Vec::with_capacity(10000);
        for i in 0..10000 {
            let gesture = i / 10;
            let tick = i % 10;
            let lost = tick >= 4 && gesture % 3 != 0;
            if tick == 4 && lost {
                offsets[0] = 0.;
                expected[0] = 0.;
            }
            let chain = [
                target(0, H, offsets[0], if lost { 0. } else { 5000. }),
                target(1, V, offsets[1], 200.),
            ];
            let chain = &chain[usize::from(lost && gesture % 3 == 1)..];
            let x = if tick < 4 { -8. } else { -1. } / scale;
            let y = if tick < 4 {
                -1.
            } else if gesture % 20 < 10 {
                -12.
            } else {
                12.
            } / scale;
            let owner = usize::from(lost);
            let limit = if lost { 200. } else { 5000. };
            let before = expected[owner];
            expected[owner] = (before - if lost { y } else { x }).clamp(0.0_f64, limit);
            if lost && before < limit && expected[owner] == limit {
                expected_requests += 1;
            }
            let start = std::time::Instant::now();
            let mut moved = None;
            router.route(
                chain,
                Point { x, y },
                true,
                gesture as f64 + tick as f64 * 0.016,
                |step| {
                    let id = step.instance as usize;
                    assert!(moved.replace(id).is_none());
                    if id == 1 && offsets[1] < 200. && step.offset == 200. {
                        requests += 1;
                    }
                    offsets[id] = step.offset;
                },
            );
            times.push(start.elapsed());
            if expected[owner] != before {
                assert_eq!(moved, Some(owner));
                assert_eq!(router.owner, Some(InstanceId(owner as u64)));
            }
            for j in 0..2 {
                assert!((offsets[j] - expected[j]).abs() <= 1.);
            }
        }
        times.sort_unstable();
        assert!(times[9499].as_secs_f64() < 0.001);
        assert!(expected_requests > 0);
        assert_eq!(requests, expected_requests);
    }
}
#[test]
fn high_volume_latency() {
    let mut r = Router::default();
    let mut offsets = [0.; 2];
    let mut times = Vec::with_capacity(10000);
    for i in 0..10000 {
        let chain = [
            target(0, V, offsets[0], 200.),
            target(1, V, offsets[1], 2000.),
        ];
        let start = std::time::Instant::now();
        r.route(
            &chain,
            Point {
                x: -1.,
                y: if i % 50 < 25 { -12. } else { 12. },
            },
            true,
            i as f64 * 0.008,
            |s| offsets[s.instance as usize] = s.offset,
        );
        times.push(start.elapsed());
    }
    times.sort_unstable();
    assert!(times[9499].as_secs_f64() < 0.001);
    assert!(offsets.iter().all(|v| v.is_finite()));
}
