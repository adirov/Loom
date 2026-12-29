#![forbid(unsafe_code)]

#[path = "../recording/mod.rs"]
mod recording;

use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
        wheel::Phase,
    },
    display::Step,
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Scroll, Surface},
    session::{Event as Call, Input},
};
use loom_tools::Value;
use recording::{Difference, Event, State, compile, number, quoted, replay_with, unexpected};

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

struct Player {
    page: Page<'static>,
    surface: Surface,
    pointer: Option<Point>,
    happened: Vec<String>,
}

impl Player {
    fn open(event: &Event) -> Self {
        let [width, height] = ["width", "height"].map(|side| event.number(side).unwrap());
        Self::new(event.list("loom"), Size { width, height }, event.at)
    }

    fn new(source: &[Value], viewport: Size, now: f64) -> Self {
        let surface = Surface {
            viewport,
            now,
            ..Surface::default()
        };
        let bytes = compile(source);
        let mut page =
            Page::open_owned(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.set_keeps_tooltip(true);
        Self {
            page,
            surface,
            pointer: None,
            happened: Vec::new(),
        }
    }

    fn collect(&mut self) {
        let session = self.page.snapshot().unwrap().session;
        for effect in session.effects() {
            if let Effect::Emit { name, .. } = effect {
                let name = session.values().string(*name).unwrap();
                self.happened.push(name.to_owned());
            }
        }
    }

    fn step(&mut self, calls: &[Call<'_>]) {
        self.page
            .step(calls, &[], self.surface, &mut Host)
            .unwrap();
        self.collect();
    }

    fn touch(&mut self, events: &[Touch<'_>]) -> bool {
        let time = self.surface.now;
        let inputs: Vec<_> = events
            .iter()
            .map(|&event| TimedInput { time, event })
            .collect();
        let tap = |_, _, _| Tap::default();
        let (_, changes) = self
            .page
            .step_inputs(&[], &inputs, self.surface, &mut Host, tap)
            .unwrap();
        let moved = changes
            .iter()
            .any(|change| matches!(change, Change::Scroll { .. }));
        self.collect();
        moved
    }

    fn hover(&self, content_changed: bool) -> Touch<'static> {
        let point = self.pointer.unwrap_or(Point { x: -1., y: -1. });
        Touch::Hover {
            point,
            leave_local: None,
            content_changed,
        }
    }

    fn rest(&mut self, point: Point, now: f64) -> (Option<String>, f64) {
        self.surface.now = now;
        self.pointer = Some(point);
        self.touch(&[self.hover(false)]);
        self.wake(now)
    }

    fn wake(&mut self, now: f64) -> (Option<String>, f64) {
        self.surface.now = now;
        self.step(&[]);
        let (is_moving, due) = self.page.motion_schedule();
        assert!(!is_moving);
        let tip = self.page.tooltip();
        (tip.map(|tip| tip.text.to_owned()), due)
    }

    fn play(&mut self, event: &Event) {
        let place = || Point {
            x: event.number("x").unwrap(),
            y: event.number("y").unwrap(),
        };
        let secondary = event.number("button") == Some(1.);
        let threshold = 3.;
        match event.kind.as_str() {
            "wait" => (),
            "move" => {
                self.pointer = Some(place());
                self.touch(&[self.hover(false)]);
            }
            "drag" => {
                let point = place();
                self.pointer = Some(point);
                self.touch(&[
                    Touch::DragMove {
                        point,
                        threshold,
                        modifiers: 0,
                    },
                    Touch::MovePress { point, threshold },
                    self.hover(false),
                ]);
            }
            "down" => {
                let point = place();
                self.pointer = Some(point);
                self.touch(&[self.hover(false)]);
                if secondary {
                    let segments = None;
                    self.touch(&[Touch::ContextMenu { point, segments }]);
                } else {
                    let clicks = 1;
                    self.touch(&[
                        Touch::DragBegin { point },
                        Touch::ClickPress { point, clicks },
                    ]);
                }
            }
            "up" if secondary => (),
            "up" => {
                let point = place();
                self.touch(&[
                    Touch::DragEnd {
                        point,
                        threshold,
                        modifiers: 0,
                    },
                    Touch::Release {
                        point,
                        window_local: None,
                        cancelled: false,
                    },
                ]);
            }
            "wheel" => {
                let moved = self.touch(&[Touch::Wheel {
                    point: place(),
                    dx: 0.,
                    dy: event.number("dy").unwrap(),
                    phase: Phase::None,
                    momentum: Phase::None,
                    precise: true,
                    modifiers: 0,
                    inverted: false,
                }]);
                if moved {
                    self.touch(&[self.hover(true)]);
                }
            }
            "leave" => {
                self.pointer = None;
                self.touch(&[self.hover(false)]);
            }
            "key" => {
                self.touch(&[Touch::Key(event.text("key").unwrap())]);
            }
            "call" => self.step(&[Call::Handler(event.text("name").unwrap(), &[])]),
            "set" => {
                let slot = self.slot(event.text("state").unwrap());
                let value = match event.value("to").unwrap() {
                    Value::Bool(value) => Input::Bool(*value),
                    Value::Int(value) => Input::Int(*value),
                    value => Input::Text(value.as_str().unwrap()),
                };
                self.step(&[Call::Set(slot, value)]);
            }
            kind => panic!("an unknown kind of event: {kind}"),
        }
    }

    fn slot(&self, name: &str) -> SlotId {
        let session = self.page.snapshot().unwrap().session;
        let mut slots = session.document().slots.iter();
        let found = slots.position(|slot| session.values().string(slot.name).unwrap() == name);
        SlotId(found.unwrap() as u32)
    }

    fn offset(&self, name: &str) -> f64 {
        let shown = self.page.snapshot().unwrap();
        let mut elements = (0..shown.session.instances().len()).filter_map(|i| shown.layout.element(i));
        let found = elements.find(|&element| shown.layout.id(shown.session, element) == name);
        found.map_or(0., |element| shown.layout.layout.offset(element).y)
    }

    fn colored(&self) -> Option<String> {
        let shown = self.page.snapshot().unwrap();
        let commands = &shown.display.drawing().unwrap().commands;
        let mut fills = commands
            .iter()
            .filter(|command| matches!(command.step, Step::Fill { .. }))
            .map(|command| shown.layout.id(shown.session, command.element));
        let first = fills.next();
        assert_eq!(fills.next(), None);
        first
    }

    fn state(&mut self) -> State {
        let tip = self.page.tooltip();
        let values = tip.map(|tip| {
            let at = format!("{} {}", number(tip.at.x), number(tip.at.y));
            [("tip".to_owned(), quoted(tip.text)), ("at".to_owned(), at)]
        });
        State {
            values: values.into_iter().flatten().collect(),
            happened: std::mem::take(&mut self.happened),
        }
    }
}

fn play(name: &str, mut look: impl FnMut(&Player, &mut State)) -> Vec<Difference> {
    let mut player = None;
    let result = replay_with(name, |_| true, glide_state, |event| {
        if event.kind == "open" {
            player = Some(Player::open(event));
        }
        let player = player.as_mut().unwrap();
        player.surface.now = event.at;
        player.step(&[]);
        if event.kind != "open" {
            player.play(event);
            player.step(&[]);
        }
        let mut state = player.state();
        look(player, &mut state);
        state
    });
    println!("{} sequences, {} states", result.sequences, result.states);
    result.differences
}

fn assert_equal(name: &str, differences: &[Difference], known: &str) {
    let unexpected = unexpected(name, differences, known);
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n\n"));
}

#[test]
fn a_tooltip_opens_and_closes_as_in_the_recording_of_swift() {
    let differences = play("tooltips", |_, _| ());
    assert_equal("tooltips", &differences, include_str!("known.txt"));
}

#[test]
fn a_page_that_moves_under_a_resting_pointer_answers_as_in_the_recording_of_swift() {
    let differences = play("resting", |player, state| {
        let color = player.colored();
        state.values.extend(color.map(|name| ("color".to_owned(), quoted(&name))));
    });
    assert_equal("resting", &differences, "");
}

const GLIDES: [(&str, [f64; 15]); 2] = [
    ("resting: the list glides by itself while a tip is open", [
        67.68, 67.73, 67.78, 67.83, 67.88, 67.93, 67.98, 68.03, 68.08, 68.13, 68.18, 68.23, 68.28, 68.78, 69.88,
    ]),
    ("resting: the list glides by itself while a tip waits", [
        79.3, 79.35, 79.4, 79.45, 79.5, 79.55, 79.6, 79.65, 79.7, 79.75, 79.8, 79.85, 79.9, 80.4, 81.5,
    ]),
];

fn glide_state(sequence: &str, event: &Event) -> Option<State> {
    let (_, times) = GLIDES.iter().find(|(name, _)| *name == sequence)?;
    let i = times.iter().position(|&time| time == event.at)?;
    let color = quoted(GLIDE[i].1);
    let mut state = State::default();
    state.values.push(("color".into(), color.clone()));
    let visible = if sequence.ends_with("waits") { i == GLIDE.len() - 1 } else { i != 1 };
    if visible {
        state.values.push(("tip".into(), color));
        state.values.push(("at".into(), "20 330".into()));
    }
    Some(state)
}

const GLIDE: [(&str, &str); 15] = [
    ("0.000000", "Row 2"),
    ("45.569073", "Row 2"),
    ("88.764748", "Row 5"),
    ("108.614749", "Row 6"),
    ("116.143864", "Row 6"),
    ("118.751625", "Row 6"),
    ("119.608043", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
    ("120.000000", "Row 6"),
];

#[test]
fn a_glide_over_one_to_two_screens_starts_from_the_shown_rows_and_the_tip_follows_the_row_under_the_pointer() {
    let mut frames = Vec::new();
    play("resting", |player, state| {
        let tip = player.page.tooltip().map(|tip| tip.text.to_owned());
        let offset = format!("{:.6}", player.offset("list"));
        frames.push((player.surface.now, offset, player.colored(), tip, state.happened.len()));
    });
    let row = |name: &str| Some(name.to_owned());
    for (name, times) in GLIDES {
        let waits = name.ends_with("waits");
        let frames: Vec<_> = frames.iter().skip_while(|frame| frame.0 < times[0]).take(GLIDE.len()).collect();
        assert_eq!(frames.len(), GLIDE.len());
        for (i, (frame, (offset, color))) in frames.iter().zip(GLIDE).enumerate() {
            let shows = if waits { i == GLIDE.len() - 1 } else { i != 1 };
            let expected = (times[i], offset.to_owned(), row(color), row(color).filter(|_| shows), 0);
            assert_eq!(**frame, expected, "{name}");
        }
    }
}

#[test]
fn a_scroll_by_the_host_and_a_taller_window_change_the_tooltip_under_a_resting_pointer() {
    let source = [Value::from(
        r#"ScrollView { VStack(spacing: 0) { for i in range(4) key i { Rect().frame(width: 200, height: 40).tooltip("" + i) } } }"#,
    )];
    let (width, height) = (200., 100.);
    let mut player = Player::new(&source, Size { width, height }, 0.);
    player.rest(Point { x: 20., y: 30. }, 0.);
    let tip = |name: &str| Some(name.to_owned());
    assert_eq!(player.wake(1.).0, tip("0"));
    let scroll = Scroll { instance: 0, distance: 60. };
    player.page.step(&[], &[scroll], player.surface, &mut Host).unwrap();
    assert_eq!(player.wake(2.).0, tip("2"));
    player.surface.viewport.height = 160.;
    assert_eq!(player.wake(2.1).0, tip("0"));
}

#[test]
fn a_look_without_a_move_leaves_the_end_of_a_hover_to_the_host() {
    let source = [Value::from(
        r#"state gone = false
VStack(spacing: 0) {
    if !gone { Rect().frame(width: 100, height: 50).tooltip("First").onHover { emit("hover", hovering) } }
    Rect().frame(width: 100, height: 50).tooltip("Second")
    Spacer()
}"#,
    )];
    let (width, height) = (100., 100.);
    let mut player = Player::new(&source, Size { width, height }, 0.);
    player.page.set_keeps_hovered(true);
    let point = Point { x: 20., y: 20. };
    let tip = |name: &str| Some(name.to_owned());
    player.rest(point, 0.);
    assert_eq!(player.wake(1.).0, tip("First"));
    let gone = player.slot("gone");
    player.step(&[Call::Set(gone, Input::Bool(true))]);
    assert_eq!(player.wake(2.).0, tip("Second"));
    assert_eq!(std::mem::take(&mut player.happened), ["hover"]);
    assert_eq!(player.rest(point, 3.).0, tip("Second"));
    assert_eq!(player.happened, ["hover"]);
}

#[test]
fn a_page_wakes_up_when_its_tooltip_opens_and_when_it_closes() {
    let source = [Value::from("Rect().frame(width: 100, height: 100).tooltip(\"Tip\")")];
    let (width, height) = (100., 100.);
    let point = Point { x: 20., y: 20. };
    let mut player = Player::new(&source, Size { width, height }, 0.);
    let tip = || Some("Tip".to_owned());
    assert_eq!(player.wake(1.), (None, f64::INFINITY));
    assert_eq!(player.rest(point, 2.), (None, 3.));
    assert_eq!(player.wake(2.5), (None, 3.));
    assert_eq!(player.wake(3.), (tip(), 13.));
    assert_eq!(player.wake(13.), (None, f64::INFINITY));

    player.page.set_keeps_tooltip(false);
    assert_eq!(player.rest(point, 14.), (None, f64::INFINITY));
    assert_eq!(player.wake(16.), (None, f64::INFINITY));
}
