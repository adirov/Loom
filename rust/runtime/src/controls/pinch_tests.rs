use super::super::hit::{HitEdge, HitNode};
use super::*;
use crate::model::{Frame, TableRange};
use Pinch::*;

const INSIDE: Point = Point { x: 130., y: 70. };
const AWAY: Point = Point { x: 270., y: 70. };

fn scene(test: impl FnOnce(&mut Controls, &mut Scene<'_>)) {
    let mut nodes = [HitNode {
        frame: Frame {
            x: 0.,
            y: 0.,
            width: 400.,
            height: 200.,
        },
        children: TableRange { start: 0, count: 2 },
        ..Default::default()
    }; 3];
    for (i, n) in nodes.iter_mut().enumerate().skip(1) {
        *n = HitNode {
            parent: Some(0),
            frame: Frame {
                x: 100. + 120. * (i - 1) as f64,
                y: 50.,
                width: 100.,
                height: 100.,
            },
            ..Default::default()
        };
    }
    let mut targets = [Target::default(); 3];
    targets[1].on_magnify = Some(ActionId(1));
    targets[1].on_rotate = Some(ActionId(2));
    let edges = [1, 2].map(|child| HitEdge {
        child,
        pinned_shift: None,
    });
    let mut scene = Scene {
        tree: HitTree {
            pin_offset: 0.,
            nodes: &mut nodes,
            edges: &edges,
            poses: &[],
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        },
        targets: &mut targets,
        sliders: &mut [],
        choices: &[],
        scale: 1.,
        focus_order: &[],
        focus_left_out: &[],
        root: 0,
    };
    test(&mut Controls::default(), &mut scene);
}

fn event(event: Input<'static>) -> TimedInput<'static> {
    TimedInput { time: 1., event }
}
fn pinch(kind: Pinch, point: Point, phase: Phase, amount: f64) -> TimedInput<'static> {
    event(Input::Pinch {
        kind,
        point,
        phase,
        amount,
    })
}

#[test]
fn magnify_runs_with_the_delta_and_ends_once() {
    scene(|controls, s| {
        let changes = controls.batch(
            s,
            &[
                pinch(Magnify, INSIDE, Phase::Began, 0.1),
                pinch(Magnify, Point { x: 5., y: 5. }, Phase::Changed, 0.1),
                pinch(Magnify, INSIDE, Phase::Ended, 0.),
                pinch(Magnify, INSIDE, Phase::Ended, 0.),
            ],
        );
        assert_eq!(changes.len(), 3);
        let mut scale = 1.;
        let mut ends = 0;
        for &change in changes {
            let Change::Pinch {
                kind: Magnify,
                amount,
                ended,
                cancelled: false,
                ..
            } = change
            else {
                panic!()
            };
            scale *= 1. + amount;
            ends += usize::from(ended);
        }
        assert!((scale - 1.21).abs() < 0.0001);
        assert_eq!(ends, 1);
        assert!(controls.pinches[0].instance.is_none());
    })
}

#[test]
fn rotate_runs_with_degrees_and_accumulates() {
    scene(|c, s| {
        let changes = c.batch(
            s,
            &[
                pinch(Rotate, INSIDE, Phase::Began, 3.),
                pinch(Rotate, INSIDE, Phase::Changed, -1.),
                event(Input::CancelPinches),
            ],
        );
        let mut angle = 0.;
        let mut ends = 0;
        for &change in changes {
            let Change::Pinch {
                kind: Rotate,
                amount,
                ended,
                cancelled,
                ..
            } = change
            else {
                panic!()
            };
            angle += amount;
            ends += usize::from(ended);
            assert_eq!(cancelled, ended);
        }
        assert_eq!(angle, 2.);
        assert_eq!(ends, 1);
        assert!(c.pinches[1].instance.is_none());
    })
}

#[test]
fn views_without_a_handler_let_the_event_pass() {
    scene(|c, s| {
        assert!(
            c.batch(
                s,
                &[
                    pinch(Magnify, AWAY, Phase::Began, 0.2),
                    pinch(Rotate, AWAY, Phase::Began, 5.)
                ]
            )
            .is_empty()
        );
    })
}

#[test]
fn a_gesture_that_began_outside_stays_unhandled_until_it_ends() {
    scene(|c, s| {
        assert!(
            c.batch(
                s,
                &[
                    pinch(Magnify, AWAY, Phase::Began, 0.2),
                    pinch(Magnify, INSIDE, Phase::Changed, 0.2),
                    pinch(Magnify, INSIDE, Phase::None, 0.2),
                    pinch(Magnify, INSIDE, Phase::Ended, 0.)
                ]
            )
            .is_empty()
        );
        assert!(matches!(
            c.batch(s, &[pinch(Magnify, INSIDE, Phase::Began, 0.5)]),
            [Change::Pinch { amount: 0.5, .. }]
        ));
    })
}

#[test]
fn documents_without_handlers_never_resolve_a_target() {
    scene(|c, s| {
        s.targets[1] = Target::default();
        assert!(
            c.batch(
                s,
                &[
                    pinch(Magnify, INSIDE, Phase::Began, 0.2),
                    pinch(Rotate, INSIDE, Phase::Began, 5.)
                ]
            )
            .is_empty()
        );
        assert!(c.pinches.iter().all(|t| !t.resolved));
    })
}

#[test]
fn magnify_and_rotate_pass_the_pointer_in_logical_coordinates() {
    scene(|c, s| {
        assert!(matches!(
            c.batch(
                s,
                &[
                    pinch(Magnify, INSIDE, Phase::Began, 0.1),
                    pinch(Rotate, Point { x: 150., y: 90. }, Phase::Began, 1.)
                ]
            ),
            [
                Change::Pinch {
                    kind: Magnify,
                    local: Point { x: 30., y: 20. },
                    ..
                },
                Change::Pinch {
                    kind: Rotate,
                    local: Point { x: 50., y: 40. },
                    ..
                }
            ]
        ));
        s.targets[1].rtl = true;
        assert!(matches!(
            c.batch(s, &[pinch(Magnify, INSIDE, Phase::Changed, 0.1)]),
            [Change::Pinch {
                local: Point { x: 70., y: 20. },
                ..
            }]
        ));
    })
}

#[test]
fn pinch_during_a_drag_reaches_the_dragged_view_anywhere_in_the_window() {
    scene(|c, s| {
        s.targets[1].on_drag = Some(ActionId(3));
        s.targets[2].on_magnify = Some(ActionId(4));
        c.batch(s, &[event(Input::DragBegin { point: INSIDE })]);
        assert!(c.monitors_pinches(s, true));
        let changes = c.batch(
            s,
            &[
                pinch(Magnify, AWAY, Phase::Began, 1.),
                pinch(Magnify, AWAY, Phase::Ended, 0.),
                pinch(Rotate, AWAY, Phase::Began, 30.),
                pinch(Rotate, AWAY, Phase::Ended, 0.),
            ],
        );
        assert!(matches!(
            changes,
            [
                Change::Pinch {
                    amount: 1.,
                    instance: 1,
                    ..
                },
                Change::Pinch {
                    ended: true,
                    instance: 1,
                    ..
                },
                Change::Pinch {
                    amount: 30.,
                    instance: 1,
                    ..
                },
                Change::Pinch {
                    ended: true,
                    instance: 1,
                    ..
                }
            ]
        ));
        c.batch(
            s,
            &[event(Input::DragEnd {
                point: AWAY,
                threshold: 4.,
                modifiers: 0,
            })],
        );
        assert!(!c.monitors_pinches(s, true));
    })
}

#[test]
fn the_drag_threshold_decides_between_tapping_and_dragging() {
    for (threshold, distance, tapped) in [(0., 0., true), (0., 1., false), (14., 10., true), (2., 2., false)] {
        scene(|c, s| {
            s.targets[1].on_drag = Some(ActionId(3));
            s.targets[1].control.tap = true;
            s.targets[1].on_double_tap = Some(ActionId(4));
            s.targets[1].drag_threshold = Some(threshold);
            let point = Point { x: INSIDE.x + distance, ..INSIDE };
            let mut inputs = vec![
                event(Input::DragBegin { point: INSIDE }),
                event(Input::ClickPress { point: INSIDE, clicks: 1 }),
            ];
            if distance > 0. {
                inputs.push(event(Input::DragMove { point, threshold: 3., modifiers: 0 }));
                inputs.push(event(Input::MovePress { point, threshold: 3. }));
            }
            inputs.push(event(Input::DoubleTap { point, clicks: 2 }));
            inputs.push(event(Input::DragEnd { point, threshold: 3., modifiers: 0 }));
            inputs.push(event(Input::Release { point, window_local: None, cancelled: false }));
            let changes = c.batch(s, &inputs);
            assert_eq!(changes.iter().any(|ch| matches!(ch, Change::DoubleTap { .. })), tapped);
            assert_eq!(changes.iter().any(|ch| matches!(ch, Change::Activate { .. })), tapped);
            assert_eq!(changes.iter().any(|ch| matches!(ch, Change::Drag { report, .. } if report.ended)), !tapped);
        });
    }
}

#[test]
fn gestures_run_while_drag_is_active() {
    scene(|c, s| {
        s.targets[1].on_drag = Some(ActionId(3));
        let drag = |x| {
            event(Input::DragMove {
                point: Point { x, y: 70. },
                threshold: 3.,
                modifiers: 0,
            })
        };
        let changes = c.batch(
            s,
            &[
                event(Input::DragBegin { point: INSIDE }),
                drag(145.),
                pinch(Magnify, INSIDE, Phase::Began, 0.5),
                drag(160.),
                pinch(Rotate, INSIDE, Phase::Began, 10.),
                event(Input::DragEnd {
                    point: AWAY,
                    threshold: 3.,
                    modifiers: 0,
                }),
            ],
        );
        assert!(matches!(
            changes,
            [
                Change::Drag { .. },
                Change::Pinch { amount: 0.5, .. },
                Change::Drag { .. },
                Change::Pinch { amount: 10., .. },
                Change::Drag { .. }
            ]
        ));
    })
}

#[test]
fn press_owns_a_pinch() {
    scene(|c, s| {
        s.targets[1].on_press = Some(ActionId(3));
        assert!(matches!(
            c.batch(
                s,
                &[
                    event(Input::PressHandlerBegin {
                        point: INSIDE,
                        replacing: true
                    }),
                    pinch(Magnify, AWAY, Phase::Began, 1.)
                ]
            ),
            [
                Change::PressHandler { pressed: true, .. },
                Change::Pinch {
                    instance: 1,
                    amount: 1.,
                    ..
                }
            ]
        ));
    })
}

#[test]
fn without_an_active_gesture_hit_test_the_pinch() {
    scene(|c, s| {
        s.targets[2].on_magnify = Some(ActionId(4));
        assert!(matches!(
            c.batch(s, &[pinch(Magnify, AWAY, Phase::Began, 1.)]),
            [Change::Pinch {
                instance: 2,
                amount: 1.,
                ..
            }]
        ));
        c.batch(
            s,
            &[
                event(Input::Detached(2)),
                pinch(Magnify, INSIDE, Phase::Changed, 1.),
            ],
        );
        assert!(c.changes().is_empty());
        assert!(!c.monitors_pinches(s, true));
    })
}

#[test]
fn double_tap_needs_exactly_two_clicks_and_uses_raw_local_coordinates() {
    scene(|c, s| {
        s.targets[1].on_double_tap = Some(ActionId(5));
        s.targets[1].rtl = true;
        let tap = |clicks| {
            event(Input::DoubleTap {
                point: INSIDE,
                clicks,
            })
        };
        assert!(matches!(
            c.batch(s, &[tap(1), tap(2), tap(3)]),
            [Change::DoubleTap {
                instance: 1,
                local: Point { x: 30., y: 20. },
                ..
            }]
        ));
        s.targets[1].control.disabled = true;
        assert!(c.batch(s, &[tap(2)]).is_empty());
    })
}

fn row_swipe() -> [TimedInput<'static>; 2] {
    let wheel = |dx, phase| {
        event(Input::Wheel {
            point: INSIDE,
            dx,
            dy: 0.,
            phase,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: false,
        })
    };
    [wheel(-60., Phase::Began), wheel(0., Phase::Ended)]
}

#[test]
fn a_busy_row_reveals_its_options_but_waits_for_a_new_press() {
    for (busy_at_start, busy_at_end) in [(false, false), (true, false), (false, true), (true, true)] {
        scene(|controls, scene| {
            scene.targets[0].has_swipe_handlers = Some(true);
            scene.targets[0].has_reveal_rows = true;
            let row = &mut scene.targets[1];
            *row = Target { reveal_edge: Some(0.), reveal_sides: 3, ..Default::default() };
            row.control.busy = busy_at_start;
            let choice = crate::controls::reveal::Choice {
                instance: 1,
                identity: row.identity,
                revision: 0,
                option: 0,
            };
            let [start, finish] = row_swipe();
            let [Change::RowSwipe(began), Change::RowSwipe(moved)] = controls.batch(scene, &[start]) else { panic!() };
            assert_eq!((began.instance, began.phase, began.translation), (1, Phase::Began, 0.));
            assert_eq!((moved.instance, moved.phase, moved.translation), (1, Phase::Changed, 60.));
            scene.targets[1].control.busy = busy_at_end;
            let [Change::RowSwipe(ended)] = controls.batch(scene, &[finish]) else { panic!() };
            assert_eq!((ended.instance, ended.phase, ended.translation), (1, Phase::Ended, 60.));
            let press = event(Input::RevealOption(choice));
            if busy_at_end {
                assert!(controls.batch(scene, &[press]).is_empty());
                scene.targets[1].control.busy = false;
                assert!(controls.batch(scene, &[]).is_empty());
            }
            assert_eq!(controls.batch(scene, &[press]), [Change::RevealOption(choice)]);
        });
    }
}

#[test]
fn a_busy_view_answers_no_gesture() {
    let point = INSIDE;
    let release = event(Input::Release {
        point,
        window_local: None,
        cancelled: false,
    });
    let press = event(Input::ClickPress { point, clicks: 1 });
    let action = Some(ActionId(3));
    type Handle = fn(&mut Target, Option<ActionId>);
    let cases: [(Handle, Vec<TimedInput<'static>>); 7] = [
        (|t, a| t.on_swipe = a, row_swipe().to_vec()),
        (
            |t, a| t.on_press = a,
            vec![event(Input::PressHandlerBegin {
                point,
                replacing: true,
            })],
        ),
        (
            |t, a| t.on_double_tap = a,
            vec![event(Input::DoubleTap { point, clicks: 2 })],
        ),
        (
            |t, a| t.on_drag = a,
            vec![
                event(Input::DragBegin { point }),
                event(Input::DragMove {
                    point: AWAY,
                    threshold: 3.,
                    modifiers: 0,
                }),
                event(Input::DragEnd {
                    point: AWAY,
                    threshold: 3.,
                    modifiers: 0,
                }),
            ],
        ),
        (
            |t, a| t.on_magnify = a,
            vec![event(Input::Pinch {
                kind: Magnify,
                point,
                phase: Phase::Began,
                amount: 1.,
            })],
        ),
        (|t, _| t.control.tap = true, vec![press, release]),
        (
            |t, _| (t.control.tap, t.press_feedback) = (true, true),
            vec![press],
        ),
    ];
    for (index, (handle, events)) in cases.into_iter().enumerate() {
        for busy in [false, true] {
            scene(|controls, scene| {
                scene.targets[0].has_swipe_handlers = Some(true);
                scene.targets[0].has_reveal_rows = true;
                scene.targets[1] = Target::default();
                handle(&mut scene.targets[1], action);
                scene.targets[1].control.busy = busy;
                let (last, first) = events.split_last().unwrap();
                let mut count = controls.batch(scene, first).len();
                if !first.is_empty() {
                    scene.targets[1].control.busy = false;
                }
                count += controls.batch(scene, &[*last]).len();
                assert_eq!(count == 0, busy, "gesture {index}, busy {busy}");
            });
        }
    }
}
