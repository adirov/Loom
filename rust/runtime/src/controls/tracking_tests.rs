use super::super::{
    batch::{Controls, Input, Scene, TimedInput},
    hit::{HitNode, HitTree},
    widgets::Kind,
};
use super::*;
use crate::model::ActionId;

fn input(event: Input<'static>) -> TimedInput<'static> {
    TimedInput { time: 0., event }
}
fn down(x: f64) -> TimedInput<'static> {
    input(Input::Press {
        point: Point { x, y: 12. },
    })
}
fn drag(x: f64) -> TimedInput<'static> {
    input(Input::MovePress {
        point: Point { x, y: 12. },
        threshold: 3.,
    })
}
fn up(x: f64) -> TimedInput<'static> {
    input(Input::Release {
        point: Point { x, y: 12. },
        window_local: None,
        cancelled: false,
    })
}
fn scene(kind: Kind, test: impl FnOnce(&mut Controls, &mut Scene<'_>)) {
    let mut target = Target::default();
    target.control.kind = kind;
    target.control.binding = true;
    target.scrub_hover = kind == Kind::Slider;
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 100.,
        height: 24.,
    };
    let content = Frame {
        x: 10.,
        width: 80.,
        ..frame
    };
    let mut sliders = [SliderInput {
        instance: 0,
        slider: Slider {
            min: 0.,
            max: 100.,
            step: None,
        },
        current: 0.,
        origin: Some(44.),
        size: Point { x: 100., y: 24. },
        content,
        track: Track::Seek {
            linear: Some(content),
            control_width: true,
            live: false,
        },
        scrubber: Scrubber {
            id: InstanceId(10),
            action: Some(ActionId(9)),
            ..Default::default()
        },
    }];
    let mut s = Scene {
        tree: HitTree {
            pin_offset: 0.,
            nodes: &mut [HitNode {
                frame,
                ..Default::default()
            }],
            edges: &[],
            poses: &[],
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        },
        targets: &mut [target],
        sliders: &mut sliders,
        choices: &[],
        scale: 1.,
        focus_order: &[],
        focus_left_out: &[],
        root: 0,
    };
    test(&mut Controls::default(), &mut s);
}

#[test]
fn preview_and_commit_use_their_own_widths() {
    scene(Kind::Slider, |c, s| {
        assert!(matches!(
            c.batch(s, &[down(10.), drag(30.), up(70.)]),
            [
                Change::Scrub {
                    phase: Phase::Start,
                    ..
                },
                Change::Preview {
                    fraction: Some(0.),
                    ..
                },
                Change::Scrub {
                    phase: Phase::Move,
                    value: None,
                    ..
                },
                Change::Preview {
                    fraction: Some(0.25),
                    ..
                },
                Change::Scrub {
                    phase: Phase::Move,
                    value: Some(30.),
                    ..
                },
                Change::Preview { fraction: None, .. },
                Change::Scrub {
                    phase: Phase::End,
                    ..
                },
                Change::Slider { value: 75., .. },
                Change::Scrub {
                    phase: Phase::Move,
                    value: None,
                    ..
                }
            ]
        ));
    });
}

#[test]
fn cancellation_and_busy_transitions_end_once_without_committing() {
    scene(Kind::Slider, |c, s| {
        c.batch(s, &[down(40.)]);
        assert!(matches!(
            c.batch(s, &[input(Input::CancelPress), input(Input::CancelPress)]),
            [
                Change::Preview { fraction: None, .. },
                Change::Scrub {
                    phase: Phase::End,
                    ..
                }
            ]
        ));
        c.batch(s, &[down(40.)]);
        s.sliders[0].scrubber.busy = true;
        assert!(matches!(
            c.batch(s, &[up(60.)]),
            [
                Change::Preview { fraction: None, .. },
                Change::Scrub {
                    phase: Phase::End,
                    ..
                }
            ]
        ));
        assert_eq!(s.sliders[0].current, 0.);
    })
}

#[test]
fn a_knob_reset_skips_the_following_drag_and_release() {
    scene(Kind::Slider, |c, s| {
        s.sliders[0].track = Track::Knob { diameter: 20. };
        let reset = input(Input::ClickPress {
            point: Point { x: 15., y: 10. },
            clicks: 2,
        });
        assert!(matches!(
            c.batch(s, &[reset, drag(85.), up(90.)]),
            [Change::Slider { value: 44., .. }]
        ));
    })
}

#[test]
fn click_before_motion_starts_hover_in_the_sliders_reading_direction() {
    scene(Kind::Slider, |c, s| {
        s.targets[0].control.mirrored = true;
        let click = input(Input::ClickPress {
            point: Point { x: 70., y: 12. },
            clicks: 1,
        });
        assert!(matches!(
            c.batch(s, &[click, drag(50.)]),
            [
                Change::Scrub { phase: Phase::Hover, value: Some(30.), .. },
                Change::Scrub { phase: Phase::Start, .. },
                Change::Preview { fraction: Some(0.25), .. },
                Change::Scrub { phase: Phase::Move, value: None, .. },
                Change::Scrub { phase: Phase::Hover, value: Some(50.), .. },
                Change::Preview { fraction: Some(0.5), .. },
                Change::Scrub { phase: Phase::Move, value: Some(50.), .. },
            ]
        ));
    });
}

#[test]
fn scrub_hover_reports_changes_and_the_exit_once() {
    scene(Kind::Slider, |c, s| {
        let hover = |x| {
            input(Input::Hover {
                point: Point { x, y: 12. },
                leave_local: None,
                content_changed: false,
            })
        };
        assert!(matches!(
            c.batch(
                s,
                &[hover(40.), hover(40.), hover(50.), hover(150.), hover(160.)]
            ),
            [
                Change::Scrub {
                    phase: Phase::Hover,
                    value: Some(40.),
                    ..
                },
                Change::Scrub {
                    phase: Phase::Hover,
                    value: Some(50.),
                    ..
                },
                Change::Scrub {
                    phase: Phase::Hover,
                    value: None,
                    ..
                }
            ]
        ));
    })
}

#[test]
fn switches_drag_in_reading_order_and_commit_the_requested_side() {
    for mirrored in [false, true] {
        scene(Kind::Toggle, |c, s| {
            s.targets[0].control.mirrored = mirrored;
            let x = if mirrored { 30. } else { 70. };
            assert!(matches!(
                c.batch(s, &[down(50.), drag(x), up(x)]),
                [
                    Change::SwitchPreview { side: true, .. },
                    Change::EndSwitchPreview { .. },
                    Change::Turn {
                        side: true,
                        local: Point { x: 50., y: 12. },
                        ..
                    }
                ]
            ));
            s.targets[0].toggled = true;
            assert!(matches!(
                c.batch(s, &[down(50.), drag(x), up(x)]),
                [
                    Change::SwitchPreview { side: true, .. },
                    Change::EndSwitchPreview { .. }
                ]
            ));
            assert!(matches!(
                c.batch(s, &[down(50.), up(50.)]),
                [Change::Activate { .. }]
            ));
        });
    }
}

#[test]
fn escape_cancels_a_dragged_switch_without_changing_its_value() {
    for mirrored in [false, true] {
        scene(Kind::Toggle, |c, s| {
            s.targets[0].control.mirrored = mirrored;
            let x = if mirrored { 30. } else { 70. };
            assert!(matches!(
                c.batch(s, &[down(50.), drag(x)]),
                [Change::SwitchPreview { side: true, .. }]
            ));
            assert_eq!(
                c.held_switch()
                    .map(|(id, preview)| (id, preview.map(|(side, _)| side))),
                Some((0, Some(true)))
            );
            assert!(matches!(
                c.batch(s, &[input(Input::Key("escape"))]),
                [Change::EndSwitchPreview { instance: 0 }, Change::Consumed]
            ));
            assert_eq!(c.held_switch(), None);
            assert!(!s.targets[0].toggled);
            let released = c.batch(s, &[up(x)]);
            assert!(
                !released
                    .iter()
                    .any(|change| matches!(change, Change::Turn { .. }))
            );
        });
    }
}
