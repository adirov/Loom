use super::{
    Point,
    batch::{Change, Controls, Input, Scene, Target, TimedInput},
    focus::*,
    hit::{HitEdge, HitNode, HitTree},
    widgets::Kind,
};
use crate::model::{ActionId, Frame, TableRange};

#[test]
fn preview_and_disabled_fields_keep_focus() {
    assert_eq!(request(Some(1), false, false), Request::Focus(1));
    assert_eq!(request(Some(1), true, false), Request::Ignore);
    assert_eq!(request(Some(1), false, true), Request::Ignore);
    assert_eq!(request(None, false, false), Request::Clear);
    assert_eq!(request(None, true, false), Request::Clear);
    let mut fixture = Fixture::default();
    let mut scene = fixture.scene();
    scene.targets[1].control.kind = Kind::Field;
    scene.targets[1].control.disabled = true;
    scene.targets[2].control.kind = Kind::Button;
    scene.targets[2].control.disabled = true;
    let mut c = Controls::default();
    let events = [2, 1, 2].map(|id| TimedInput {
        time: 0.,
        event: Input::Focus(Some(id)),
    });
    assert_eq!(c.batch(&mut scene, &events), [Change::Focus(Some(2))]);
}

#[test]
fn input_control_answers_before_text_or_view() {
    use FieldKind::*;
    let answer = |kind: FieldKind, control, field| {
        let r = kind.responder(|| control, || field);
        let name = match r {
            Responder::Control(n) | Responder::Field(n) => n,
            Responder::View => "view",
        };
        (name, r.keeps_ring())
    };
    assert_eq!(
        answer(Text, Some("control"), Some("text")),
        ("control", false)
    );
    assert_eq!(answer(Text, None, Some("text")), ("text", true));
    assert_eq!(answer(Text, None, None), ("view", true));
    assert_eq!(
        answer(Input, Some("control"), Some("text")),
        ("control", false)
    );
    assert_eq!(answer(Input, None, Some("text")), ("view", true));
    assert_eq!(answer(Other, Some("control"), Some("text")), ("view", true));
}

#[test]
fn responder_is_held_by_input_or_view() {
    use FieldKind::*;
    assert!(Text.holds(1, Some(1), false));
    assert!(!Text.holds(1, Some(2), true));
    assert!(!Text.holds(1, None, true));
    assert!(Other.holds(1, None, true));
    assert!(!Other.holds(1, Some(1), false));
}

#[test]
fn without_window_the_focused_field_is_the_input() {
    let field = Some((1, FieldKind::Text));
    assert_eq!(input(false, None, field), Some(1));
    assert_eq!(input(false, Some(1), Some((2, FieldKind::Other))), None);
    assert_eq!(input(false, Some(1), None), None);
    assert_eq!(input(true, None, field), None);
    assert_eq!(input(true, Some(1), None), Some(1));
}

#[test]
fn focused_field_published_once_per_change() {
    assert_eq!(published(Some("name"), ""), Some("name"));
    assert_eq!(published(Some("name"), "name"), None);
    assert_eq!(published(None, "name"), Some(""));
    assert_eq!(published(None, ""), None);
    assert_eq!(published(Some(""), ""), None);
}

struct Fixture {
    nodes: [HitNode; 4],
    edges: [HitEdge; 3],
    targets: [Target; 4],
    controls: Controls,
}

impl Default for Fixture {
    fn default() -> Self {
        let mut nodes = [HitNode::default(); 4];
        let mut targets = [Target::default(); 4];
        nodes[0].frame = Frame {
            x: 0.,
            y: 0.,
            width: 120.,
            height: 30.,
        };
        nodes[0].children = TableRange { start: 0, count: 3 };
        for i in 1..=3 {
            nodes[i].parent = Some(0);
            nodes[i].frame = Frame {
                x: i as f64 * 30.,
                y: 0.,
                width: 30.,
                height: 30.,
            };
            targets[i].on_hover = Some(ActionId(i as u32));
            targets[i].hover_point = i != 3;
        }
        Self {
            nodes,
            edges: [1, 2, 3].map(|child| HitEdge {
                child,
                pinned_shift: None,
            }),
            targets,
            controls: Controls::default(),
        }
    }
}

impl Fixture {
    fn scene(&mut self) -> Scene<'_> {
        Scene {
            targets: &mut self.targets,
            sliders: &mut [],
            choices: &[],
            scale: 1.,
            focus_order: &[],
            focus_left_out: &[],
            root: 0,
            tree: HitTree {
                pin_offset: 0.,
                nodes: &mut self.nodes,
                edges: &self.edges,
                poses: &[],
                lazy: &[],
                offsets: &[],
                grid_starts: &[],
                row_edges: &[],
                content_poses: &[],
            },
        }
    }

    fn events(&mut self, events: &[(u32, i32, i32, bool)], leave: bool) -> Vec<String> {
        let mut c = std::mem::take(&mut self.controls);
        let mut scene = self.scene();
        let mut result = Vec::new();
        for &(id, x, y, content_changed) in events {
            let event = Input::Hover {
                point: Point {
                    x: (id * 30) as f64 + x as f64,
                    y: y as f64,
                },
                leave_local: leave.then_some(Point { x: -1., y: -2. }),
                content_changed,
            };
            for change in c.batch(&mut scene, &[TimedInput { event, time: 0. }]) {
                match change {
                    Change::Hover {
                        instance,
                        inside,
                        local,
                        ..
                    } => {
                        let mut text = format!(
                            "{} {}",
                            ["", "a", "b", "plain"][*instance as usize],
                            if *inside { "in" } else { "out" }
                        );
                        if let Some(p) = local {
                            text += &format!(" {} {}", p.x, p.y);
                        }
                        result.push(text);
                    }
                    Change::SearchHoverAgain => (),
                    _ => panic!(),
                }
            }
        }
        self.controls = c;
        result
    }
}

#[test]
fn revealing_nested_focus_preserves_fractional_scroll_geometry() {
    use super::scroll::ScrollPosition;

    let mut fixture = Fixture::default();
    let mut scene = fixture.scene();
    for (index, value) in [(0, 90.), (1, 0.1)] {
        scene.tree.nodes[index].frame.height = 100.;
        scene.tree.nodes[index].scroll_offset = Some(Point { x: 0., y: value });
        scene.targets[index].scroll = Some(ScrollPosition {
            value,
            furthest: 200.,
            viewport: 100.,
            page_length: 76.,
            horizontal: false,
            sticks_to_bottom: false,
        });
    }
    scene.targets[0].insets = [10., 10.];
    scene.tree.nodes[1].frame.y = 100.;
    scene.tree.nodes[2].parent = Some(1);
    scene.tree.nodes[2].frame.y = 16.;
    scene.tree.nodes[2].frame.height = 200.;
    scene.targets[2].control.kind = Kind::Field;

    let [(inner, _)] = scene.tab_reveal(2)[..] else {
        panic!("expected only the inner scroll view to move");
    };
    assert_eq!(inner, 1);
    assert_eq!(scene.tree.nodes[1].scroll_offset.unwrap().y, 0.1);

    let mut controls = Controls::default();
    let events = [Input::Focus(Some(2)), Input::RevealFocus].map(|event| TimedInput { time: 0., event });
    controls.batch(&mut scene, &events);
    assert_eq!(scene.targets[0].scroll.unwrap().value, 90.);
    assert_eq!(scene.focus_frame(2).unwrap().y, 10.);
}

#[test]
fn old_view_before_new_on_move() {
    let mut f = Fixture::default();
    assert_eq!(
        f.events(
            &[
                (1, 1, 2, false),
                (1, 1, 2, false),
                (2, 3, 4, false),
                (3, 5, 6, false),
                (3, 7, 8, false),
                (0, 0, 0, false),
                (0, 0, 0, false)
            ],
            true
        ),
        [
            "a in 1 2",
            "a in 1 2",
            "a out -1 -2",
            "b in 3 4",
            "b out -1 -2",
            "plain in",
            "plain out"
        ]
    );
    assert_eq!(f.controls.hovered(), None);
    assert!(!f.controls.needs_hover_search());
}

#[test]
fn missing_leave_location_uses_last_point() {
    let mut f = Fixture::default();
    assert_eq!(f.events(&[(1, 1, 2, false)], false), ["a in 1 2"]);
    f.nodes[0].children = TableRange { start: 1, count: 2 };
    assert_eq!(f.events(&[(0, 0, 0, false)], false), ["a out 1 2"]);
}

#[test]
fn a_view_hears_where_the_pointer_left_it() {
    let mut f = Fixture::default();
    assert_eq!(
        f.events(
            &[(1, 1, 2, false), (2, 3, 4, false), (0, 5, -6, false)],
            false
        ),
        ["a in 1 2", "a out 33 4", "b in 3 4", "b out -55 -6"]
    );
    for hidden in [false, true] {
        (f.nodes[1].frame.y, f.nodes[1].hidden) = (0., false);
        assert_eq!(f.events(&[(1, 1, 2, false)], false), ["a in 1 2"]);
        (f.nodes[1].frame.y, f.nodes[1].hidden) = (-40., hidden);
        assert_eq!(f.events(&[(1, 1, 2, true)], false), ["a out 1 42"]);
    }
}

#[test]
fn a_view_that_is_left_for_the_scroll_bar_hears_its_last_point() {
    let mut f = Fixture::default();
    f.nodes[0].frame.width = 150.;
    f.targets[0].scroll = Some(super::scroll::ScrollPosition {
        value: 0.,
        furthest: 90.,
        viewport: 30.,
        page_length: 6.,
        horizontal: false,
        sticks_to_bottom: false,
    });
    for (beside, left) in [(5, "a out 95 2"), (25, "a out 1 2")] {
        assert_eq!(
            f.events(&[(1, 1, 2, false), (4, beside, 2, false)], false),
            ["a in 1 2", left]
        );
    }
}

#[test]
fn moved_content_does_not_repeat_stationary_coordinates() {
    let mut f = Fixture::default();
    assert_eq!(
        f.events(&[(1, 1, 2, true), (1, 1, 2, true), (1, 1, 3, true)], true),
        ["a in 1 2", "a in 1 3"]
    );
}

#[test]
fn content_searches_again_after_leave() {
    let mut f = Fixture::default();
    assert_eq!(
        f.events(&[(1, 1, 2, false), (2, 3, 4, true)], true),
        ["a in 1 2", "a out -1 -2"]
    );
    assert!(f.controls.needs_hover_search());
    assert_eq!(f.events(&[(3, 0, 0, true)], true), ["plain in"]);
    assert_eq!(f.controls.hovered(), Some(3));
}

#[test]
fn reaction_finding_view_supersedes_search() {
    let mut f = Fixture::default();
    assert_eq!(
        f.events(&[(1, 1, 2, false), (3, 0, 0, true), (2, 9, 9, true)], true),
        ["a in 1 2", "a out -1 -2", "b in 9 9"]
    );
    assert!(!f.controls.needs_hover_search());
}

#[test]
fn detached_views_release_hover() {
    let mut f = Fixture::default();
    f.events(&[(1, 1, 2, false)], true);
    let mut c = std::mem::take(&mut f.controls);
    assert_eq!(c.hovered(), Some(1));
    c.batch(
        &mut f.scene(),
        &[TimedInput {
            time: 1.,
            event: Input::Detached(1),
        }],
    );
    assert_eq!(c.hovered(), None);
}

#[test]
fn ring_uses_drawn_frames() {
    let mut f = Fixture::default();
    f.targets[0].scroll = Some(super::scroll::ScrollPosition {
        value: 0.,
        viewport: 30.,
        page_length: 6.,
        horizontal: false,
        furthest: 200.,
        sticks_to_bottom: false,
    });
    let scene = f.scene();
    let moved = |i| {
        let mut rect = scene.focus_frame(i)?;
        rect.x += 10.;
        rect.y += 30.;
        Some(rect)
    };
    let ring = scene.ring(1, 3., moved).unwrap();
    assert_eq!(
        ring.frame,
        Frame {
            x: 37.,
            y: 27.,
            width: 36.,
            height: 36.
        }
    );
    assert_eq!(ring.radius, 6.);
    assert_eq!(
        scene.ring(1, 3., |i| {
            let mut rect = moved(i)?;
            if i == 1 {
                rect.y += 500.;
            }
            Some(rect)
        }),
        None
    );
}

#[test]
fn hover_color_and_handler_choose_their_own_targets() {
    let mut fixture = Fixture::default();
    let mut controls = Controls::default();
    let mut scene = fixture.scene();
    scene.targets[0].hover_color = true;
    let event = TimedInput {
        time: 1.,
        event: Input::Hover {
            point: Point { x: 31., y: 1. },
            leave_local: None,
            content_changed: false,
        },
    };
    assert!(
        controls
            .batch(&mut scene, &[event])
            .contains(&Change::HoverColor(Some(0)))
    );
    assert_eq!(controls.hovered(), Some(1));
    assert!(
        !controls
            .batch(&mut scene, &[event])
            .iter()
            .any(|c| matches!(c, Change::HoverColor(_)))
    );
    scene.targets[1].hover_color = true;
    scene.targets[1].control.busy = true;
    assert!(
        controls
            .batch(&mut scene, &[event])
            .contains(&Change::HoverColor(None))
    );
    scene.targets[1].control.busy = false;
    scene.targets[1].control.disabled = true;
    assert!(
        controls
            .batch(&mut scene, &[event])
            .contains(&Change::HoverColor(Some(0)))
    );
    scene.targets[1].control.disabled = false;
    assert!(
        controls
            .batch(&mut scene, &[event])
            .contains(&Change::HoverColor(Some(1)))
    );
    assert!(
        controls
            .batch(
                &mut scene,
                &[TimedInput {
                    time: 2.,
                    event: Input::Detached(1)
                }]
            )
            .contains(&Change::HoverColor(None))
    );
}

#[test]
fn wheel_on_child_moves_nearest_area_then_parent_in_the_same_turn() {
    use super::{scroll::ScrollPosition, wheel::Phase};
    use crate::identity::InstanceId;
    let mut f = Fixture::default();
    let mut c = Controls::default();
    let mut scene = f.scene();
    let state = ScrollPosition {
        value: 10.,
        horizontal: false,
        furthest: 500.,
        viewport: 30.,
        page_length: 6.,
        sticks_to_bottom: false,
    };
    scene.targets[0].scroll = Some(state);
    scene.targets[1].scroll = Some(ScrollPosition {
        value: 80.,
        furthest: 100.,
        ..state
    });
    scene.targets[1].identity = InstanceId(1);
    let wheel = |point: Point, dy, precise| Input::Wheel {
        point,
        dx: 0.,
        dy,
        precise,
        phase: Phase::None,
        momentum: Phase::None,
        modifiers: 0,
        inverted: false,
    };
    let event = wheel(Point { x: 31., y: 1. }, -50., true);
    assert_eq!(
        c.batch(&mut scene, &[TimedInput { time: 1., event }]),
        [
            Change::Scroll {
                instance: 1,
                offset: 100.,
                sticks_to_bottom: true
            },
            Change::Scroll {
                instance: 0,
                offset: 40.,
                sticks_to_bottom: false
            }
        ]
    );
    assert_eq!(scene.tree.nodes[0].scroll_offset.unwrap().y, 40.);
    assert_eq!(scene.tree.nodes[1].scroll_offset.unwrap().y, 100.);
    let coarse = wheel(Point { x: 5., y: 5. }, 1., false);
    assert_eq!(
        c.batch(
            &mut scene,
            &[TimedInput {
                time: 2.,
                event: coarse
            }]
        ),
        [Change::Scroll {
            instance: 0,
            offset: 0.,
            sticks_to_bottom: false
        }]
    );
    scene.targets[0].swallows_in_tree = true;
    scene.targets[0].swallows_scroll = true;
    assert_eq!(
        c.batch(&mut scene, &[TimedInput { time: 3., event }]),
        [Change::Consumed]
    );
}

#[test]
fn press_look_tracks_exit_return_cancellation_and_busy_controls() {
    let mut f = Fixture::default();
    let mut c = Controls::default();
    let mut scene = f.scene();
    let point = Point { x: 31., y: 1. };
    scene.targets[1].control.tap = true;
    scene.targets[1].press_feedback = true;
    let events = [
        Input::Press { point },
        Input::MovePress {
            point: Point { x: 105., y: 1. },
            threshold: 3.,
        },
        Input::MovePress {
            point,
            threshold: 3.,
        },
        Input::MovePress {
            point,
            threshold: 3.,
        },
        Input::Release {
            point,
            window_local: None,
            cancelled: true,
        },
    ]
    .map(|event| TimedInput { time: 1., event });
    assert_eq!(
        c.batch(&mut scene, &events),
        [
            Change::PressLook(Some(1)),
            Change::PressLook(None),
            Change::PressLook(Some(1)),
            Change::PressLook(None)
        ]
    );
    scene.targets[1].control.busy = true;
    assert!(c.batch(&mut scene, &events).is_empty());
}

#[test]
fn nested_buttons_own_their_state_images() {
    let mut nodes = [HitNode::default(); 4];
    let mut targets = [Target::default(); 4];
    let edges = [1, 2, 3].map(|child| HitEdge {
        child,
        pinned_shift: None,
    });
    for i in 0..3 {
        nodes[i].children = TableRange {
            start: i as u32,
            count: 1,
        };
    }
    targets[0].control.kind = Kind::Button;
    targets[2].control.tap = true;
    targets[3].state_content = true;
    assert!(super::appearance::content_targets(&nodes, &edges, &mut targets).unwrap());
    assert_eq!(
        targets.map(|t| t.state_content),
        [false, false, true, false]
    );
    targets[2].state_content = false;
    targets[3].state_content = true;
    nodes[3].hidden = true;
    assert!(!super::appearance::content_targets(&nodes, &edges, &mut targets).unwrap());
}

#[test]
fn horizontal_wheel_skips_disabled_child_and_keeps_owner_outside_row() {
    use super::wheel::Phase;
    let mut fixture = Fixture::default();
    fixture.targets[0].on_swipe = Some(ActionId(6));
    fixture.targets[1].on_swipe = Some(ActionId(7));
    fixture.targets[1].control.disabled = true;
    let mut c = Controls::default();
    let wheel = |time, x, dx, phase| TimedInput {
        time,
        event: Input::Wheel {
            point: Point { x, y: 15. },
            dx,
            dy: 0.,
            precise: true,
            phase,
            momentum: Phase::None,
            modifiers: 0,
            inverted: true,
        },
    };
    let mut scene = fixture.scene();
    let changes = c.batch(
        &mut scene,
        &[
            wheel(0., 35., -10., Phase::Began),
            wheel(0.01, 180., -40., Phase::Changed),
            wheel(0.02, 180., -1., Phase::Changed),
            wheel(0.03, 180., 0., Phase::Ended),
        ],
    );
    assert_eq!(
        changes.last(),
        Some(&Change::Swipe {
            instance: 0,
            action: ActionId(6),
            direction: 1
        })
    );
    for end in [Phase::Ended, Phase::Cancelled] {
        let dx = if end == Phase::Ended { -50. } else { -80. };
        let changes = c.batch(
            &mut scene,
            &[wheel(1., 35., dx, Phase::Began), wheel(1.1, 35., 0., end)],
        );
        assert_eq!(changes, [Change::Consumed, Change::Consumed]);
    }
}

#[test]
fn an_offered_row_precedes_the_enclosing_swipe_at_its_edges() {
    use super::wheel::Phase;
    let mut fixture = Fixture::default();
    fixture.targets[0].on_swipe = Some(ActionId(11));
    fixture.targets[0].has_reveal_rows = true;
    fixture.targets[1].reveal_edge = Some(6.);
    fixture.targets[1].reveal_sides = 1;
    let mut controls = Controls::default();
    let mut scene = fixture.scene();
    let wheel = |phase, x, dx, inverted| TimedInput {
        time: 0.,
        event: Input::Wheel {
            point: Point { x, y: 4. },
            dx,
            dy: 0.,
            phase,
            momentum: Phase::None,
            modifiers: 0,
            precise: true,
            inverted,
        },
    };
    for (x, dx, inverted, claims) in [
        (31., 60., true, true),
        (31., -60., false, true),
        (45., 60., true, false),
        (31., -60., true, false),
    ] {
        let changes = controls.batch(
            &mut scene,
            &[
                wheel(Phase::Began, x, dx, inverted),
                wheel(Phase::Changed, 119., 2., inverted),
                wheel(Phase::Ended, 119., 0., inverted),
            ],
        );
        if claims {
            assert_eq!(changes.len(), 4);
            let rows = changes
                .iter()
                .map(|c| {
                    let Change::RowSwipe(g) = c else { panic!() };
                    assert_eq!(g.instance, 1);
                    (g.phase, g.translation)
                })
                .collect::<Vec<_>>();
            let distance = if inverted { 62. } else { 58. };
            assert_eq!(
                rows,
                [
                    (Phase::Began, 0.),
                    (Phase::Changed, 60.),
                    (Phase::Changed, distance),
                    (Phase::Ended, distance)
                ]
            );
        } else {
            assert!(matches!(
                changes.last(),
                Some(Change::Swipe { instance: 0, .. })
            ));
        }
    }
}

#[test]
fn swipe_drag_reports_start_relative_moves_and_cancellation_in_row_coordinates() {
    use super::wheel::Phase;
    let mut f = Fixture::default();
    f.targets[0].has_reveal_rows = true;
    f.targets[0].has_reveal_drags = true;
    f.targets[1].reveal_edge = Some(0.);
    f.targets[1].reveal_drag = true;
    f.targets[1].reveal_sides = 2;
    f.targets[1].rtl = true;
    let wheel = |time, dx, phase| TimedInput {
        time,
        event: Input::Wheel {
            point: Point { x: 35., y: 15. },
            dx,
            dy: 0.,
            phase,
            momentum: Phase::None,
            precise: true,
            inverted: true,
            modifiers: 0,
        },
    };
    let events = [
        wheel(0., 3., Phase::Began),
        wheel(0.015625, 12., Phase::Changed),
        wheel(0.03125, 0., Phase::Cancelled),
    ];
    let mut c = Controls::default();
    let mut scene = f.scene();
    let reports: Vec<_> = c
        .batch(&mut scene, &events)
        .iter()
        .map(|c| {
            let Change::SwipeDrag { instance, report } = c else {
                panic!()
            };
            assert_eq!(*instance, 1);
            (
                report.phase,
                report.translation,
                report.progress,
                report.velocity,
            )
        })
        .collect();
    assert_eq!(
        reports,
        [
            ("began", -0., 0., -0.),
            ("changed", -3., -0.1, -0.),
            ("changed", -15., -0.5, -960.),
            ("cancelled", -15., -0.5, -960.)
        ]
    );
}

#[test]
fn pressing_a_scroll_bar_stops_the_glide_and_leaves_the_row_behind_it() {
    use super::{scroll::ScrollPosition, stretch::Motion};
    let mut f = Fixture::default();
    f.targets[0].scroll = Some(ScrollPosition {
        value: 0.,
        furthest: 90.,
        viewport: 30.,
        page_length: 6.,
        horizontal: false,
        sticks_to_bottom: false,
    });
    f.targets[3].on_press = Some(ActionId(4));
    f.targets[3].on_double_tap = Some(ActionId(5));
    let mut scene = f.scene();
    let mut c = Controls::default();
    let point = Point { x: 110., y: 10. };
    let hover = |x| Input::Hover {
        point: Point { x, y: 10. },
        leave_local: None,
        content_changed: false,
    };
    let left = Change::Hover {
        instance: 3,
        action: ActionId(3),
        inside: false,
        local: None,
    };
    let glide = Input::ScrollMotion {
        instance: 0,
        motion: Motion::Glide(300.),
        bounces: true,
    };
    let mut run = |event| {
        let changes = c.batch(&mut scene, &[TimedInput { time: 1., event }]).to_vec();
        (changes, c.settling().count())
    };
    assert_eq!(run(hover(100.)).0.len(), 1);
    assert_eq!(run(glide).1, 1);
    let (changes, gliding) = run(Input::Press { point });
    assert!(matches!(changes[..], [Change::Scroll { offset: 0., .. }, last] if last == left));
    assert_eq!(gliding, 0);
    let begin = Input::PressHandlerBegin {
        point,
        replacing: false,
    };
    let release = Input::Release {
        point,
        window_local: None,
        cancelled: false,
    };
    let twice = Input::DoubleTap { point, clicks: 2 };
    for event in [begin, hover(point.x), twice, release, twice] {
        assert!(run(event).0.is_empty());
    }
}

#[test]
fn a_wheel_that_nothing_takes_is_left_to_the_window_when_it_does_not_bounce() {
    use super::{scroll::ScrollPosition, stretch::Policy, wheel::Phase};
    let list = |value, furthest| ScrollPosition {
        value,
        horizontal: false,
        furthest,
        viewport: 30.,
        page_length: 6.,
        sticks_to_bottom: false,
    };
    let wheel = |dy| Input::Wheel {
        point: Point { x: 5., y: 5. },
        dx: 0.,
        dy,
        precise: true,
        phase: Phase::None,
        momentum: Phase::None,
        modifiers: 0,
        inverted: false,
    };
    // A list at its end, a page that fits: each can stretch and the window does not mind.
    for (name, position) in [("list at its end", list(100., 100.)), ("page that fits", list(0., 0.))] {
        for bounces in [true, false] {
            let mut f = Fixture::default();
            let mut c = Controls::default();
            let mut scene = f.scene();
            scene.targets[0].scroll = Some(position);
            scene.targets[0].scroll_policy = Policy { elastic_start: true, elastic_end: true, ..Default::default() };
            let before = position.value;
            let changes = c.batch(
                &mut scene,
                &[
                    TimedInput { time: 1., event: Input::HostBounces(bounces) },
                    TimedInput { time: 1., event: wheel(-30.) },
                ],
            );
            let moved = changes.iter().any(|change| matches!(change, Change::Scroll { offset, .. } if *offset != before));
            // The stretch is the only thing that may take the wheel, and only while the window allows it.
            assert_eq!(moved, bounces, "{name}, bounces {bounces}: {changes:?}");
            if !bounces {
                assert!(changes.is_empty(), "{name} must reach the window: {changes:?}");
            }
        }
    }
    // A view that swallows the wheel keeps it from the window whether or not the window bounces.
    for bounces in [true, false] {
        let mut f = Fixture::default();
        let mut c = Controls::default();
        let mut scene = f.scene();
        scene.targets[0].scroll = Some(list(100., 100.));
        scene.targets[0].swallows_in_tree = true;
        scene.targets[0].swallows_scroll = true;
        let changes = c.batch(
            &mut scene,
            &[
                TimedInput { time: 1., event: Input::HostBounces(bounces) },
                TimedInput { time: 1., event: wheel(-30.) },
            ],
        );
        assert_eq!(changes, [Change::Consumed], "bounces {bounces}");
    }
}

#[test]
fn a_list_pulled_past_its_end_comes_back_when_the_window_stops_bouncing() {
    use super::{scroll::ScrollPosition, stretch::Policy, wheel::Phase};
    let mut f = Fixture::default();
    let mut c = Controls::default();
    let mut scene = f.scene();
    scene.targets[0].scroll = Some(ScrollPosition {
        value: 100.,
        horizontal: false,
        furthest: 100.,
        viewport: 30.,
        page_length: 6.,
        sticks_to_bottom: false,
    });
    scene.targets[0].scroll_policy = Policy { elastic_start: true, elastic_end: true, ..Default::default() };
    let pull = Input::Wheel {
        point: Point { x: 5., y: 5. },
        dx: 0.,
        dy: -30.,
        precise: true,
        phase: Phase::None,
        momentum: Phase::None,
        modifiers: 0,
        inverted: false,
    };
    let pulled = c.batch(&mut scene, &[TimedInput { time: 1., event: pull }]);
    assert!(pulled.iter().any(|change| matches!(change, Change::Scroll { offset, .. } if *offset > 100.)), "{pulled:?}");
    let released = c.batch(&mut scene, &[TimedInput { time: 1.1, event: Input::HostBounces(false) }]);
    assert!(released.iter().any(|change| matches!(change, Change::Scroll { offset, .. } if *offset == 100.)), "{released:?}");
    assert_eq!(scene.targets[0].scroll.unwrap().value, 100.);
}

#[test]
fn a_pulled_list_lets_go_after_a_quiet_wheel_only_where_the_host_ends_scrolls_at_rest() {
    use super::{scroll::ScrollPosition, stretch::Policy, wheel::Phase};
    for rests in [false, true] {
        let mut f = Fixture::default();
        let mut c = Controls::default();
        let mut scene = f.scene();
        scene.targets[0].scroll = Some(ScrollPosition {
            value: 100.,
            horizontal: false,
            furthest: 100.,
            viewport: 30.,
            page_length: 6.,
            sticks_to_bottom: false,
        });
        scene.targets[0].scroll_policy = Policy { elastic_start: true, elastic_end: true, ..Default::default() };
        let pull = Input::Wheel {
            point: Point { x: 5., y: 5. },
            dx: 0.,
            dy: -30.,
            precise: true,
            phase: Phase::None,
            momentum: Phase::None,
            modifiers: 0,
            inverted: false,
        };
        let pulled = c.batch(
            &mut scene,
            &[
                TimedInput { time: 1., event: Input::HostRests(rests) },
                TimedInput { time: 1., event: pull },
            ],
        );
        assert!(pulled.iter().any(|change| matches!(change, Change::Scroll { offset, .. } if *offset > 100.)), "{pulled:?}");
        let held = scene.targets[0].scroll.unwrap().value;
        // No lift arrives; the quiet that follows is what ends the pull.
        for time in [1.2, 1.4, 1.6] {
            c.batch(&mut scene, &[TimedInput { time, event: Input::ReportSteps }]);
        }
        let now = scene.targets[0].scroll.unwrap().value;
        if rests {
            assert!(now < held, "the pull lets go at rest: {held} then {now}");
        } else {
            assert_eq!(now, held, "the pull is held for as long as Rust holds it");
        }
    }
}

#[test]
fn a_lift_after_a_pull_too_small_to_show_is_still_taken() {
    use super::{scroll::ScrollPosition, stretch::Policy, wheel::Phase};
    for pulls in [true, false] {
        let mut f = Fixture::default();
        let mut c = Controls::default();
        let mut scene = f.scene();
        scene.targets[0].scroll = Some(ScrollPosition {
            value: 0.,
            horizontal: false,
            furthest: 100.,
            viewport: 30.,
            page_length: 6.,
            sticks_to_bottom: false,
        });
        scene.targets[0].scroll_policy = Policy { elastic_start: true, elastic_end: true, ..Default::default() };
        let wheel = |dy, phase| Input::Wheel {
            point: Point { x: 5., y: 5. },
            dx: 0.,
            dy,
            precise: true,
            phase,
            momentum: Phase::None,
            modifiers: 0,
            inverted: false,
        };
        // Nine pixels at the start of a list stretch it by less than one pixel.
        let pull = if pulls { 9. } else { -9. };
        c.batch(&mut scene, &[TimedInput { time: 1., event: wheel(pull, Phase::None) }]);
        let lifted = c.batch(&mut scene, &[TimedInput { time: 1.01, event: wheel(0., Phase::Ended) }]);
        assert_eq!(lifted.contains(&Change::Consumed), pulls, "pulled {pulls}: {lifted:?}");
    }
}

#[test]
fn a_page_in_a_window_stretches_a_list_only_where_the_window_hands_the_pull_back() {
    use super::{scroll::ScrollPosition, stretch::Policy, wheel::Phase};
    let mut f = Fixture::default();
    let mut c = Controls::default();
    let mut scene = f.scene();
    scene.targets[0].scroll = Some(ScrollPosition {
        value: 0.,
        horizontal: false,
        furthest: 100.,
        viewport: 30.,
        page_length: 6.,
        sticks_to_bottom: false,
    });
    scene.targets[0].scroll_policy = Policy { elastic_start: true, elastic_end: true, ..Default::default() };
    let point = Point { x: 5., y: 5. };
    let pull = Input::Wheel {
        point,
        dx: 0.,
        dy: 30.,
        precise: true,
        phase: Phase::None,
        momentum: Phase::None,
        modifiers: 0,
        inverted: false,
    };
    let moved = |changes: &[Change]| changes.iter().any(|change| matches!(change, Change::Scroll { offset, .. } if *offset < 0.));
    // An embedded page leaves a pull at the start of its list to the window.
    let kept = c.batch(
        &mut scene,
        &[
            TimedInput { time: 1., event: Input::WheelRules { rolls: false, embedded: true } },
            TimedInput { time: 1., event: pull },
        ],
    );
    assert!(!moved(&kept), "{kept:?}");
    // The window had no list for it and hands it back.
    let stretched = c.batch(&mut scene, &[TimedInput { time: 1.01, event: Input::StretchEdge { point, delta: 30., vertical: true } }]);
    assert!(moved(&stretched), "{stretched:?}");
    assert!(scene.targets[0].scroll.unwrap().value < 0.);
}
