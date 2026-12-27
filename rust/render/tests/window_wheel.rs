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
    page::{Page, Surface},
};

const PAGE: &str = include_str!("../../../Tests/Fixtures/window-wheel/page.loom");
const EVENTS: &str = include_str!("../../../Tests/Fixtures/window-wheel/events.txt");
const PLAIN: &str = "ScrollView { VStack(spacing: 0) { for i in range(30) key i { \
    Rect().frame(width: 100 + i, height: 40).background(.red) } } }.frame(width: 300, height: 400)";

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

fn play<'a>(source: &str, events: impl Iterator<Item = &'a str>, rolls: bool) -> Vec<String> {
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let document = loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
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
        let line = if precise == 1. { 1. } else { 40. };
        let input = TimedInput {
            time,
            event: Input::Wheel {
                point: Point { x, y },
                dx: dx / line,
                dy: dy / line,
                phase: Phase::None,
                momentum: Phase::None,
                precise: precise == 1.,
                modifiers: 0,
                inverted: false,
            },
        };
        let switch = TimedInput {
            time,
            event: Input::RollsWheel(rolls),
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
        shown.push(format!("{} {}", u8::from(consumed), rows.join(" ")));
    }
    shown
}
