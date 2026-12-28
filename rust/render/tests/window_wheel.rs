#![forbid(unsafe_code)]
use loom_compiler::libraries::Libraries;
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input, TimedInput},
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    page::{Page, Snapshot, Surface},
};

const PAGE: &str = include_str!("../../../Tests/Fixtures/window-wheel/page.loom");
const EVENTS: &str = include_str!("../../../Tests/Fixtures/window-wheel/events.txt");
const PLAIN: &str = "ScrollView { VStack(spacing: 0) { for i in range(30) key i { \
    Rect().frame(width: 100 + i, height: 40).background(.red) } } }.frame(width: 300, height: 400)";

const PAIR: &str = "HStack(spacing: 0) { \
    ScrollView { VStack(spacing: 0) { for i in range(30) key i { \
        Rect().frame(width: 100 + i, height: 40).background(.red) } } }.frame(width: 150, height: 400); \
    ScrollView { VStack(spacing: 0) { for i in range(30) key i { \
        Rect().frame(width: 50 + i, height: 40).background(.red) } } }.frame(width: 150, height: 400) }";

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

#[test]
fn the_wheel_of_the_window_moves_the_rows_as_the_swift_engine_does() {
    let shown = play(
        PAGE,
        EVENTS.lines().map(|row| row.split_once(" : ").unwrap().0),
        false,
    );
    for (line, (row, actual)) in EVENTS.lines().zip(shown).enumerate() {
        let (event, expected) = row.split_once(" : ").unwrap();
        assert_eq!(actual, expected, "event {line}: {event}");
    }
}

#[test]
fn a_rolling_notch_ends_where_an_instant_one_does() {
    let notches = [
        "1 150 300 0 -40 0",
        "2 150 300 0 -120 0",
        "3 150 300 0 40 0",
        "4 150 300 0 -4000 0",
        "5 150 300 0 -40 0",
        "6 150 300 0 4000 0",
    ];
    let instant = play(PLAIN, notches.into_iter(), false);
    assert_eq!(play(PLAIN, notches.into_iter(), true), instant);
    assert_ne!(instant[0], instant[1]);
    let shared = ["1 100 110 0 -120 0", "2 100 110 0 -120 0"];
    let instant = play(PAGE, shared.into_iter(), false);
    assert_eq!(play(PAGE, shared.into_iter(), true), instant);
}

#[test]
fn a_pulled_list_goes_back_while_the_window_asks_for_frames() {
    for (pull, scrolled) in [(20., 0.), (-20., -4000.)] {
        let mut surface = Surface {
            viewport: Size {
                width: 300.,
                height: 400.,
            },
            ..Default::default()
        };
        let document = compiled(PLAIN);
        let mut page =
            Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut Host).unwrap();
        let mut send = |time, event| {
            surface.now = time;
            let input = TimedInput { time, event };
            let (snapshot, changes) = page
                .step_inputs(&[], &[input], surface, &mut Host, |_, _, _| Tap::default())
                .unwrap();
            let asks = changes.contains(&Change::Consumed);
            (visible(&snapshot), asks)
        };
        let (rest, _) = send(1., wheel([150., 300., 0., scrolled], false));
        let (pulled, _) = send(2., wheel([150., 300., 0., pull], true));
        assert_ne!(pulled, rest);
        let mut frames = 1;
        while send(2. + f64::from(frames) / 60., Input::WheelFrame).1 {
            frames += 1;
            assert!(frames < 300, "the frames never stop");
        }
        assert!(frames > 10, "{frames} frames");
        let (shown, asks) = send(9., Input::WheelFrame);
        assert_eq!(shown, rest);
        assert!(!asks);

        send(10., Input::WheelRules { rolls: false, embedded: true });
        let (stopped, _) = send(11., wheel([150., 300., 0., pull], true));
        assert_eq!(stopped, rest);
        assert_eq!(send(11.1, Input::WheelFrame), (rest, false));
    }
}

#[test]
fn a_held_list_lets_go_when_the_wheel_turns_over_another_place() {
    let scrolled = settled(PAIR, &[(1.5, wheel([225., 300., 0., -60.], true))]);
    assert_ne!(scrolled, settled(PAIR, &[]));
    let pull = (1., wheel([75., 300., 0., 20.], true));
    let scroll = (1.5, wheel([225., 300., 0., -60.], true));
    assert_eq!(settled(PAIR, &[pull, scroll]), scrolled);
}

#[test]
fn a_notch_over_a_pulled_list_rolls_as_far_as_over_a_resting_one() {
    for (start, notch) in [(20., -40.), (-20., 40.)] {
        let end = if start > 0. { 0. } else { -4000. };
        let rest = (1., wheel([150., 300., 0., end], false));
        let pull = (4., wheel([150., 300., 0., start], true));
        let turn = (4.1, wheel([150., 300., 0., notch], false));
        let rolled = settled(PLAIN, &[rest.clone(), turn.clone()]);
        assert_ne!(rolled, settled(PLAIN, &[rest.clone()]));
        assert_eq!(settled(PLAIN, &[rest, pull, turn]), rolled);
    }
}

fn settled(source: &str, events: &[(f64, Input<'_>)]) -> String {
    let mut surface = Surface {
        viewport: Size {
            width: 300.,
            height: 400.,
        },
        ..Default::default()
    };
    let document = compiled(source);
    let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let mut send = |time: f64, event| {
        surface.now = time;
        let events = [
            TimedInput {
                time,
                event: Input::WheelRules { rolls: true, embedded: false },
            },
            TimedInput { time, event },
        ];
        let (snapshot, _) = page
            .step_inputs(&[], &events, surface, &mut Host, |_, _, _| Tap::default())
            .unwrap();
        visible(&snapshot)
    };
    let mut events = events.iter().peekable();
    let mut shown = String::new();
    for frame in 0..600 {
        let time = f64::from(frame) / 60.;
        while let Some((at, event)) = events.next_if(|(at, _)| *at <= time) {
            send(*at, event.clone());
        }
        shown = send(time, Input::WheelFrame);
    }
    shown
}

fn wheel<'a>([x, y, dx, dy]: [f64; 4], precise: bool) -> Input<'a> {
    let line = if precise { 1. } else { 40. };
    Input::Wheel {
        point: Point { x, y },
        dx: dx / line,
        dy: dy / line,
        phase: Phase::None,
        momentum: Phase::None,
        precise,
        modifiers: 0,
        inverted: false,
    }
}

fn compiled(source: &str) -> Vec<u8> {
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}

fn play<'a>(source: &str, events: impl Iterator<Item = &'a str>, rolls: bool) -> Vec<String> {
    let document = compiled(source);
    let mut surface = Surface {
        viewport: Size {
            width: 300.,
            height: 400.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let mut shown = Vec::new();
    for event in events {
        let mut fields = event.split(' ').map(|field| field.parse::<f64>().unwrap());
        let [time, x, y, dx, dy, precise] = std::array::from_fn(|_| fields.next().unwrap());
        surface.now = time;
        let input = TimedInput {
            time,
            event: wheel([x, y, dx, dy], precise == 1.),
        };
        let switch = TimedInput {
            time,
            event: Input::WheelRules { rolls, embedded: false },
        };
        let (mut snapshot, changes) = page
            .step_inputs(&[], &[switch, input], surface, &mut Host, |_, _, _| {
                Tap::default()
            })
            .unwrap();
        let consumed = changes
            .iter()
            .any(|change| matches!(change, Change::Consumed | Change::Scroll { .. }));
        let mut frames = 0;
        while rolls && frames < 120 {
            frames += 1;
            surface.now = time + f64::from(frames) / 60.;
            let frame = TimedInput {
                time: surface.now,
                event: Input::WheelFrame,
            };
            let (next, changes) = page
                .step_inputs(&[], &[frame], surface, &mut Host, |_, _, _| Tap::default())
                .unwrap();
            let rolls_on = changes.contains(&Change::Consumed);
            snapshot = next;
            if !rolls_on {
                break;
            }
        }
        shown.push(format!("{} {}", u8::from(consumed), visible(&snapshot)));
    }
    shown
}

fn visible(snapshot: &Snapshot<'_, '_>) -> String {
    let mut rows: Vec<String> = snapshot
        .display
        .layers
        .iter()
        .enumerate()
        .filter(|(i, layer)| {
            let (frame, clip) = (layer.frame, layer.clip);
            !snapshot.display.ops(*i).is_empty()
                && frame.x < clip.x + clip.width
                && frame.x + frame.width > clip.x
                && frame.y < clip.y + clip.height
                && frame.y + frame.height > clip.y
        })
        .map(|(_, layer)| {
            let f = layer.frame;
            format!("{:.0}x{:.0}@{:.1},{:.1}", f.width, f.height, f.x, f.y)
        })
        .collect();
    rows.sort();
    rows.join(" ")
}
