#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    binary::DecodeProfile,
    controls::{
        Point,
        actions::{Actions, Tap},
        batch::{Controls, Input as Touch, TimedInput},
        page::ControlPage,
    },
    display::{Effect, Grid, Scene, Stage, Step, TabLook, TabParts, Theme},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input, Session},
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const SIZE: Size = Size {
    width: 440.,
    height: 100.,
};
const PILL: f64 = 0.08;
const TAB: [f64; 3] = [0., 192. / 255., 0.];
const ROW: [f64; 3] = [0., 0., 192. / 255.];

fn document() -> Vec<u8> {
    let hex = include_str!("fixtures/tab-group.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    digits
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

struct Bar<'a> {
    session: Session<'a>,
    page: PageLayout,
    scene: Scene,
    view: ControlPage,
    controls: Controls,
    actions: Actions,
    stage: Stage,
}

impl<'a> Bar<'a> {
    fn open(bytes: &'a [u8], lens: bool) -> Self {
        let session =
            Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut bar = Self {
            session,
            page: PageLayout::default(),
            scene: Scene::default(),
            view: ControlPage::default(),
            controls: Controls::default(),
            actions: Actions::default(),
            stage: Stage::at(0.),
        };
        bar.scene.set_reduced_transparency(!lens);
        bar
    }

    fn set(&mut self, name: &str, value: Input<'_>) {
        let document = self.session.document();
        let slot = document
            .slots
            .iter()
            .position(|slot| document.constants.string(slot.name) == Some(name))
            .unwrap();
        self.session
            .step(&[Event::Set(SlotId(slot as u32), value)])
            .unwrap();
    }

    fn group(&mut self, selected: i64, reorder: bool, hidden: bool) {
        let fields = [
            ("selected", Input::Int(selected)),
            ("reorder", Input::Bool(reorder)),
            ("hidden", Input::Bool(hidden)),
        ];
        self.set("group", Input::Record(&fields));
    }

    fn show(&mut self, time: f64) {
        self.stage.time = time;
        self.session.show(&mut self.page, &mut Host, SIZE).unwrap();
        self.page.scene_at(
            self.stage,
            SIZE,
            Grid {
                factor: 1.,
                backing: 2.,
            },
            &mut self.scene,
        );
    }

    fn touch(&mut self, event: Touch<'_>) {
        self.view.sync(&self.session, &mut self.page).unwrap();
        let input = [TimedInput {
            time: self.stage.time,
            event,
        }];
        let tap = |_, _, _| Tap {
            local: Point::default(),
            window: Point::default(),
            modifiers: 0,
        };
        self.view
            .step(
                &mut self.controls,
                &mut self.actions,
                &mut self.session,
                &mut self.page,
                &input,
                tap,
                |_, _| None,
            )
            .unwrap();
    }

    fn press(&mut self, point: Point) {
        self.touch(Touch::Press { point });
    }

    fn drag(&mut self, point: Point) {
        self.touch(Touch::MovePress {
            point,
            threshold: 0.,
        });
    }

    fn release(&mut self, point: Point) {
        self.touch(Touch::Release {
            point,
            window_local: None,
            cancelled: false,
        });
    }

    fn log(&self) -> String {
        let document = self.session.document();
        let slot = document
            .slots
            .iter()
            .position(|slot| document.constants.string(slot.name) == Some("log"))
            .unwrap();
        let Value::String(text) = self.session.state()[slot] else {
            return String::new();
        };
        self.session.values().string(text).unwrap().into()
    }

    fn fills(&self) -> impl Iterator<Item = (usize, Frame, [f64; 4])> {
        self.scene
            .commands
            .iter()
            .enumerate()
            .filter_map(|(at, command)| match command.step {
                Step::Fill { shell, color } => Some((at, shell.frame, color)),
                _ => None,
            })
    }

    fn pill(&self) -> Option<(usize, Frame, f64)> {
        let text = Theme::standard(false).token("text");
        self.fills()
            .find(|(_, _, color)| color[..3] == text[..3] && color[3] <= PILL)
            .map(|(at, frame, color)| (at, frame, color[3]))
    }

    fn painted(&self, color: [f64; 3]) -> Vec<(usize, Frame)> {
        self.fills()
            .filter(|(_, _, fill)| (0..3).all(|i| (fill[i] - color[i]).abs() < 1e-3))
            .map(|(at, frame, _)| {
                let place =
                    self.scene.commands[..at]
                        .iter()
                        .filter_map(|command| match command.step {
                            Step::Group {
                                effect: Effect::Transform(turn),
                                end,
                            } if end as usize > at => Some(turn),
                            _ => None,
                        });
                let place = place.fold(frame, |frame, turn| turn.bounds(frame));
                (at, place)
            })
            .collect()
    }

    fn plate(&self) -> Option<(usize, Frame, f64)> {
        self.scene
            .commands
            .iter()
            .enumerate()
            .find_map(|(at, command)| {
                let Step::Group {
                    effect:
                        Effect::Shadow {
                            offset,
                            radius,
                            color,
                        },
                    end,
                } = command.step
                else {
                    return None;
                };
                assert_eq!((offset, radius, color), ([0., 2.], 10., [0., 0., 0., 0.2]));
                let [fill, border] = [at + 1, at + 2].map(|at| self.scene.commands[at].step);
                let (
                    Step::Fill { shell, color },
                    Step::Border {
                        shell: edge,
                        stroke,
                    },
                ) = (fill, border)
                else {
                    panic!("a plate has a fill and an edge")
                };
                assert_eq!(
                    (shell, color[3], stroke.width, stroke.color[3]),
                    (edge, 0.85, 0.5, 0.1)
                );
                let faded =
                    self.scene.commands[..at]
                        .iter()
                        .find_map(|command| match command.step {
                            Step::Group {
                                effect: Effect::Opacity(opacity),
                                end: last,
                            } if last == end => Some(opacity),
                            _ => None,
                        });
                Some((at, shell.frame, faded.unwrap_or(1.)))
            })
    }

    fn look(&self) -> TabLook {
        let [look] = self.scene.tabs[..] else {
            panic!("one lens")
        };
        look
    }
}

fn slot(index: usize) -> Frame {
    Frame {
        x: 24. + 98. * index as f64,
        y: 14.,
        width: 98.,
        height: 40.,
    }
}

fn lifted(frame: Frame) -> Frame {
    Frame {
        x: frame.x - 8.,
        y: frame.y - 8.,
        width: frame.width + 16.,
        height: frame.height + 16.,
    }
}

fn item(index: usize) -> Point {
    Point {
        x: slot(index).x + 49.,
        y: 34.,
    }
}

fn near(a: Frame, b: Frame, by: f64) {
    let sides = |f: Frame| [f.x, f.y, f.width, f.height];
    assert!(
        sides(a)
            .iter()
            .zip(sides(b))
            .all(|(a, b)| (a - b).abs() < by),
        "{a:?} {b:?}"
    );
}

#[test]
fn the_marker_rests_under_the_selected_tab_and_under_what_the_tabs_draw() {
    let bytes = document();
    for lens in [false, true] {
        for (selected, shown) in [(0, 0), (1, 1), (2, 2), (3, 3), (9, 3), (-1, 0)] {
            let mut bar = Bar::open(&bytes, lens);
            bar.group(selected, false, false);
            bar.show(0.);
            let (at, frame, alpha) = bar.pill().unwrap();
            assert_eq!((frame, alpha), (slot(shown), PILL));
            assert_eq!(bar.scene.wake, None);
            let Step::Fill { shell, .. } = bar.scene.commands[at].step else {
                unreachable!()
            };
            assert_eq!((shell.radii, shell.smooth), ([20.; 4], true));
            let [(row, _)] = bar.painted(ROW)[..] else {
                panic!("one row")
            };
            assert_eq!(row < at, lens);
            assert!(bar.painted(TAB).iter().all(|&(tab, _)| tab > at));
            assert_eq!(bar.plate(), None);
        }
        let mut bar = Bar::open(&bytes, lens);
        bar.page.layout.right_to_left = true;
        bar.show(0.);
        assert_eq!(bar.pill().unwrap().1, slot(3));
    }
}

#[test]
fn a_dark_theme_marks_the_tab_more_strongly() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.page.theme = Theme::standard(true);
    bar.show(0.);
    let text = Theme::standard(true).token("text");
    assert!(bar.fills().any(|(_, frame, color)| frame == slot(0) && color == [text[0], text[1], text[2], 0.12]));
}

#[test]
fn tabs_beside_their_slot_are_drawn_in_it() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.show(0.);
    let tabs = bar.painted(TAB);
    assert_eq!(tabs.len(), 4);
    for (index, (_, frame)) in tabs.into_iter().enumerate() {
        near(
            frame,
            Frame {
                x: slot(index).x + 9.,
                width: 80.,
                ..slot(index)
            },
            1e-6,
        );
    }
}

#[test]
fn the_marker_slides_to_the_tab_that_the_document_selects() {
    let bytes = document();
    let curve = loom_motion::slide_curve(0.4);
    let mut bar = Bar::open(&bytes, false);
    bar.show(0.);
    bar.group(2, false, false);
    bar.show(1.);
    assert_eq!(bar.pill().unwrap().1, slot(0));
    assert!(bar.scene.wake.is_some());
    bar.show(1.1);
    let x = 24. + 196. * curve.progress(0.1);
    near(bar.pill().unwrap().1, Frame { x, ..slot(0) }, 1e-6);
    bar.group(1, false, false);
    bar.show(1.1);
    near(bar.pill().unwrap().1, Frame { x, ..slot(0) }, 1e-6);
    bar.show(1.6);
    assert_eq!(bar.pill().unwrap().1, slot(1));
    assert_eq!(bar.scene.wake, None);
    bar.stage.reduces_motion = true;
    bar.group(3, false, false);
    bar.show(2.);
    assert_eq!(bar.pill().unwrap().1, slot(3));
    assert_eq!(bar.scene.wake, None);
}

#[test]
fn a_lens_slides_on_its_own_springs() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, true);
    bar.show(0.);
    bar.group(2, false, false);
    bar.show(1.);
    bar.show(1.1);
    let between = bar.pill().unwrap().1;
    assert!(between.x > slot(0).x + 1. && between.x < slot(2).x - 1.);
    assert!((between.x - (24. + 196. * loom_motion::slide_curve(0.4).progress(0.1))).abs() > 1.);
    for frame in 0..180 {
        bar.show(1.1 + f64::from(frame) / 60.);
    }
    near(bar.pill().unwrap().1, slot(2), 1e-2);
    assert_eq!(bar.scene.wake, None);
}

#[test]
fn a_new_tab_and_a_returning_bar_place_the_marker_at_once() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.show(0.);
    bar.group(1, false, false);
    bar.set("tabs", Input::List(&[Input::Text("a"), Input::Text("b")]));
    bar.show(1.);
    assert_eq!(
        bar.pill().unwrap().1,
        Frame {
            x: 220.,
            width: 196.,
            ..slot(0)
        }
    );
    assert_eq!(bar.scene.wake, None);
    bar.set("shown", Input::Bool(false));
    bar.show(2.);
    assert_eq!(bar.pill(), None);
    bar.set("shown", Input::Bool(true));
    bar.group(0, false, false);
    bar.show(3.);
    assert_eq!(
        bar.pill().unwrap().1,
        Frame {
            x: 24.,
            width: 196.,
            ..slot(0)
        }
    );
    assert_eq!(bar.scene.wake, None);
}

#[test]
fn a_click_previews_then_selects_and_a_press_lifts_the_marker() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.show(0.);
    bar.press(item(1));
    bar.show(0.);
    bar.show(1.);
    let (_, plate, opacity) = bar.plate().unwrap();
    assert_eq!((plate, opacity), (lifted(slot(1)), 1.));
    assert_eq!(bar.pill().unwrap().1, lifted(slot(1)));
    near(
        bar.painted(TAB)[1].1,
        Frame {
            x: slot(1).x + 3.,
            y: 11.,
            width: 92.,
            height: 46.,
        },
        1e-6,
    );
    assert_eq!(bar.scene.wake, None);
    bar.release(item(1));
    assert_eq!(bar.log(), "p1a;s1;p-1a;");
    bar.show(1.);
    bar.show(2.);
    assert_eq!((bar.pill().unwrap().1, bar.plate()), (slot(1), None));
    bar.press(item(1));
    bar.release(item(1));
    assert_eq!(bar.log(), "p1a;s1;p-1a;p1a;r1;p-1a;");
}

#[test]
fn a_drag_carries_the_marker_and_a_lost_press_returns_it() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.show(0.);
    bar.press(item(0));
    bar.drag(Point {
        x: item(0).x + 50.,
        y: 34.,
    });
    bar.show(1.);
    assert_eq!(
        bar.pill().unwrap().1,
        lifted(Frame {
            x: slot(0).x + 50.,
            ..slot(0)
        })
    );
    bar.drag(item(2));
    bar.touch(Touch::CancelPress);
    bar.show(1.);
    bar.show(2.);
    assert_eq!(
        (bar.log().as_str(), bar.pill().unwrap().1),
        ("p0a;p1;p2;p-1a;", slot(0))
    );
}

#[test]
fn disabled_busy_and_hidden_groups_let_presses_through_and_end_a_drag() {
    let bytes = document();
    let close = |bar: &mut Bar<'_>, name: &str| match name {
        "group" => bar.group(0, false, true),
        _ => bar.set(name, Input::Bool(true)),
    };
    for name in ["locked", "waiting", "group"] {
        let mut bar = Bar::open(&bytes, false);
        close(&mut bar, name);
        bar.show(0.);
        bar.press(item(2));
        bar.release(item(2));
        assert_eq!(bar.log(), "");
        assert_eq!(bar.pill().is_some(), name != "group");
        let mut bar = Bar::open(&bytes, false);
        bar.show(0.);
        bar.press(item(0));
        bar.drag(item(2));
        close(&mut bar, name);
        bar.show(1.);
        bar.release(item(2));
        bar.show(1.);
        assert_eq!(bar.log(), "p0a;p2;p-1;");
    }
}

#[test]
fn a_field_in_a_tab_takes_the_press_and_a_button_leaves_it_to_the_group() {
    let bytes = document();
    for (inside, log) in [("field", ""), ("button", "p2a;s2;p-1a;")] {
        let mut bar = Bar::open(&bytes, false);
        bar.set("inside", Input::Text(inside));
        bar.show(0.);
        bar.press(item(2));
        bar.release(item(2));
        assert_eq!(bar.log(), log, "{inside}");
    }
}

#[test]
fn a_right_to_left_bar_counts_its_slots_from_the_right() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.page.layout.right_to_left = true;
    bar.show(0.);
    bar.press(item(0));
    bar.release(item(0));
    assert_eq!(bar.log(), "p3a;s3;p-1a;");
    bar.show(0.);
    bar.show(1.);
    assert_eq!((bar.pill().unwrap().1, bar.scene.wake), (slot(0), None));
}

#[test]
fn a_held_tab_is_drawn_last_over_its_own_plate_and_lands_in_its_new_slot() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, false);
    bar.group(0, true, false);
    bar.show(0.);
    bar.press(item(0));
    bar.show(1.);
    assert!(!bar.page.holds_tab());
    bar.drag(Point {
        x: item(1).x + 30.,
        y: 34.,
    });
    assert!(bar.page.holds_tab());
    bar.show(1.);
    bar.show(2.);
    let tabs = bar.painted(TAB);
    near(
        tabs[3].1,
        Frame {
            x: slot(1).x + 39.,
            width: 80.,
            ..slot(1)
        },
        1e-6,
    );
    near(
        tabs[0].1,
        Frame {
            x: slot(0).x + 9.,
            width: 80.,
            ..slot(0)
        },
        1e-6,
    );
    let (at, plate, opacity) = bar.plate().unwrap();
    near(
        plate,
        Frame {
            x: slot(1).x + 31.,
            y: 6.,
            width: 96.,
            height: 56.,
        },
        1e-6,
    );
    assert_eq!((opacity, at < tabs[0].0, bar.pill()), (1., true, None));
    bar.release(Point {
        x: item(1).x + 30.,
        y: 34.,
    });
    assert_eq!(bar.log(), "p0a;p-1;m01;");
    assert!(!bar.page.holds_tab());
    bar.show(2.);
    bar.show(2.1);
    let passed = loom_motion::Curve::named("easeOut", 0.22, 0.).progress(0.1);
    assert!((bar.plate().unwrap().2 - (1. - passed)).abs() < 1e-6);
    assert!((bar.pill().unwrap().2 - PILL * passed).abs() < 1e-6);
    near(
        bar.painted(TAB)[3].1,
        Frame {
            x: slot(1).x + 9. + 30. * (1. - passed),
            width: 80.,
            ..slot(1)
        },
        1e-6,
    );
    bar.show(3.);
    let tabs = bar.painted(TAB);
    assert!((0..4).all(|index| (tabs[index].1.x - slot(index).x - 9.).abs() < 1e-6));
    assert_eq!(
        (bar.plate(), bar.pill().unwrap().1, bar.scene.wake),
        (None, slot(1), None)
    );
}

#[test]
fn a_pressed_lens_rises_over_a_row_without_glass_and_rests_as_a_plain_pill() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, true);
    bar.show(0.);
    assert!(bar.scene.tabs.is_empty());
    bar.press(item(1));
    for frame in 0..180 {
        bar.show(f64::from(frame) / 60.);
    }
    let look = bar.look();
    near(look.frame, lifted(slot(1)), 1e-2);
    assert_eq!((look.optics, look.lift, look.whole), (1., 1., false));
    assert_eq!(
        look.bar,
        Frame {
            x: 20.,
            y: 10.,
            width: 400.,
            height: 48.
        }
    );
    assert_eq!((bar.plate(), bar.scene.wake), (None, None));
    near(
        bar.painted(TAB)[1].1,
        Frame {
            x: slot(1).x + 9.,
            width: 80.,
            ..slot(1)
        },
        1e-6,
    );
}

#[test]
fn a_lens_inks_what_it_covers_in_the_selected_colour_unless_it_is_whole_or_its_tab_is_picked() {
    let bytes = document();
    let mut bar = Bar::open(&bytes, true);
    bar.show(0.);
    bar.press(item(1));
    for frame in 0..180 {
        bar.show(f64::from(frame) / 60.);
    }
    let look = bar.look();
    let shell = look.lens();
    let half = look.frame.width.min(look.frame.height) / 2.;
    assert_eq!((shell.frame, shell.radii, shell.smooth), (look.frame, [half; 4], true));
    assert!(look.is_raised() && look.lift > 0.5);
    assert_eq!(look.magnification(), 1. + 0.16 * look.lift);
    assert_eq!(TabLook { lift: 0., ..look }.magnification(), 1.);
    let mut parts = TabParts::default();
    assert_eq!(parts.inks_for(&look), None);
    parts.inks = Some([[0., 0., 0., 1.], [0., 0.5, 1., 0.5]]);
    let [neutral, selected] = parts.inks_for(&look).unwrap();
    assert_eq!((neutral.is_selected, selected.is_selected), (false, true));
    assert_eq!(parts.inks_for(&TabLook { picked: true, ..look }), None);
    assert_eq!(parts.inks_for(&TabLook { whole: true, ..look }), None);
    let fill = Step::Fill { shell, color: [1., 0., 0., 0.5] };
    assert_eq!(neutral.inked(fill), Some(Step::Fill { shell, color: [0., 0., 0., 0.5] }));
    assert_eq!(selected.inked(fill), Some(Step::Fill { shell, color: [0., 0.5, 1., 0.25] }));
    assert_eq!(selected.inked(Step::Pixels { shell, picture: 0, frame: look.frame }), None);
    let copied = |command: &loom_runtime::display::Command| matches!(command.step, Step::Group { effect: Effect::Replica { .. }, .. });
    assert!(!bar.scene.commands.iter().any(copied));
}

#[test]
fn a_page_moves_its_tabs_by_the_lens_and_motion_settings_of_the_app() {
    let bytes = document();
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let group = document.slots.iter().position(|slot| document.constants.string(slot.name) == Some("group")).unwrap();
    let group = SlotId(group as u32);
    let fields = [("selected", Input::Int(2)), ("reorder", Input::Bool(false)), ("hidden", Input::Bool(false))];
    let slide = 24. + 196. * loom_motion::slide_curve(0.4).progress(0.1);
    let text = Theme::standard(false).token("text");
    let moved = |flat, reduces_motion, differs| {
        let mut surface = Surface { viewport: SIZE, reduces_motion, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.set_flat_tabs(flat);
        page.set_tab_motion(differs);
        page.step(&[], &[], surface, &mut Host).unwrap();
        surface.now = 1.;
        page.step(&[Event::Set(group, Input::Record(&fields))], &[], surface, &mut Host).unwrap();
        surface.now = 1.1;
        let shown = page.step(&[], &[], surface, &mut Host).unwrap();
        let commands = &shown.display.drawing().unwrap().commands;
        let pill = commands.iter().find_map(|command| match command.step {
            Step::Fill { shell, color } if color[..3] == text[..3] && color[3] <= PILL => Some(shell.frame.x),
            _ => None,
        });
        pill.unwrap()
    };
    assert!((moved(true, false, false) - slide).abs() < 1e-6);
    let lens = moved(false, false, false);
    assert!(lens > slot(0).x + 1. && lens < slot(2).x - 1. && (lens - slide).abs() > 1.);
    for flat in [false, true] {
        assert_eq!(moved(flat, false, true), slot(2).x);
        assert_eq!(moved(flat, true, false), slot(2).x);
        assert_eq!(moved(flat, true, true), moved(flat, false, false));
    }
}
