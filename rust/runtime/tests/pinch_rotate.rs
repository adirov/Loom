#![forbid(unsafe_code)]

#[allow(dead_code)]
#[rustfmt::skip]
#[path = "../../runtime-proof/random/wire.rs"]
mod wire;

use loom_motion::{self as motion, scale};
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        batch::{Change, Input as Gesture, Pinch, TimedInput},
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input},
};
use wire::Val;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        unreachable!()
    }

    fn image(&mut self, _: &str) -> Size {
        unreachable!()
    }
}

fn number(event: &Val, key: &str) -> f64 {
    event.field(key).and_then(Val::as_f64).unwrap()
}

fn kind(event: &Val) -> &str {
    event.field("kind").unwrap().as_str().unwrap()
}

fn content(page: &mut Page<'_>) -> Frame {
    let instance = page.named_instance("content").unwrap();
    page.control_frame(instance).unwrap()
}

fn smart_magnify(page: &mut Page<'_>, surface: Surface, point: Point) -> bool {
    let frame = content(page);
    let past = motion::Rect::new(frame.x, frame.y, frame.width, frame.height);
    let view = page.snapshot().unwrap();
    let revision = view.session.revision();
    let viewport = motion::Size {
        width: surface.viewport.width,
        height: surface.viewport.height,
    };
    let zoom = view
        .session
        .values()
        .double(view.session.state()[2])
        .unwrap();
    let delta = scale::smart_delta(viewport, past.size, zoom);
    let next = scale::clamped_magnify(zoom, delta, 1., 8.);
    let original = scale::content_frame(past, zoom).size;
    let size = scale::magnified_size(original, next, surface.grid.backing);
    let location = motion::Point {
        x: point.x,
        y: point.y,
    };
    let origin = scale::zoomed_origin(location, past, viewport, size, surface.grid.backing);
    let args = [
        Input::Double(next),
        Input::Double(origin.x),
        Input::Double(origin.y),
    ];
    let event = Event::Handler("hostZoom", &args);
    let updated = page.step(&[event], &[], surface, &mut Host).unwrap();
    updated.session.revision() != revision
}

fn send(page: &mut Page<'_>, mut surface: Surface, event: &Val) -> &'static str {
    surface.now = number(event, "at");
    let point = || Point {
        x: number(event, "x"),
        y: number(event, "y"),
    };
    let input = match kind(event) {
        "open" => return "-",
        "remove" => {
            page.step(
                &[Event::Set(SlotId(0), Input::Bool(false))],
                &[],
                surface,
                &mut Host,
            )
            .unwrap();
            return "-";
        }
        "smartMagnify" => {
            return if smart_magnify(page, surface, point()) {
                "taken"
            } else {
                "passed"
            };
        }
        "magnify" | "rotate" => Gesture::Pinch {
            kind: if kind(event) == "magnify" {
                Pinch::Magnify
            } else {
                Pinch::Rotate
            },
            point: point(),
            phase: match event.field("phase").map(|v| v.as_str().unwrap()) {
                Some("began") => Phase::Began,
                Some("changed") => Phase::Changed,
                Some("ended") => Phase::Ended,
                Some("cancelled") => Phase::Cancelled,
                None => Phase::None,
                Some(other) => panic!("unknown phase {other}"),
            },
            amount: number(event, "by"),
        },
        "wheel" => Gesture::Wheel {
            point: point(),
            dx: -event.field("sideways").map_or(0., |v| v.as_f64().unwrap()),
            dy: -number(event, "by"),
            phase: Phase::None,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: true,
        },
        other => panic!("unknown gesture {other}"),
    };
    let timed = TimedInput {
        time: surface.now,
        event: input,
    };
    let (_, changes) = page
        .step_inputs(&[], &[timed], surface, &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    if changes.iter().any(|change| {
        matches!(
            change,
            Change::Pinch { .. } | Change::Wheel { .. } | Change::Consumed
        )
    }) {
        "taken"
    } else {
        "passed"
    }
}

fn reading(page: &mut Page<'_>, route: &str, heard: &mut usize) -> String {
    let frame = content(page);
    let view = page.snapshot().unwrap();
    let (Value::List(log), state) = view.session.state().split_last().unwrap() else {
        panic!("missing gesture log")
    };
    let values = view.session.values();
    let mut line = route.to_owned();
    for &value in state {
        line.push(' ');
        line.push_str(&values.text(value).unwrap());
    }
    line.push_str(&format!(
        " {},{},{},{}",
        frame.x, frame.y, frame.width, frame.height
    ));
    let calls = values.list(*log).unwrap();
    for &call in &calls[*heard..] {
        line.push(' ');
        line.push_str(&values.text(call).unwrap());
    }
    *heard = calls.len();
    line
}

#[test]
fn recorded_pinch_rotate_and_smart_magnify() {
    let source = include_str!("fixtures/pinch-rotate.json").replace("\r\n", "\n");
    let recording = wire::parse_json(&source).unwrap();
    let viewport = recording.field("page").unwrap();
    let mut reference = include_str!("fixtures/pinch-rotate.txt").lines();
    let checksum = format!("crc32 {:08x}", loom_wire_bytes::crc32(source.as_bytes()));
    assert_eq!(
        reference.next(),
        Some(checksum.as_str()),
        "record Swift again after changing the page or its events"
    );
    let bytes = loom_wire_bytes::decode_base64(reference.next().unwrap().as_bytes()).unwrap();
    let columns = reference.next().unwrap();
    println!("{columns}");
    let mut unexpected = Vec::new();
    let events = recording.field("events").unwrap().as_list().unwrap();
    assert!(events.is_sorted_by(|a, b| number(a, "at") < number(b, "at")));
    let mut lines = source
        .lines()
        .map(|line| line.trim().trim_end_matches(','))
        .filter(|line| line.starts_with("{\"at\""));
    for sequence in events.chunk_by(|_, next| kind(next) != "open") {
        let case = &sequence[0];
        assert_eq!(kind(case), "open");
        let name = case.field("about").unwrap().as_str().unwrap();
        assert_eq!(reference.next(), Some(name));
        let flag = |key| case.field(key).is_some_and(|v| v.as_bool().unwrap());
        let mut surface = Surface {
            now: number(case, "at"),
            viewport: Size {
                width: number(viewport, "width"),
                height: number(viewport, "height"),
            },
            right_to_left: flag("rightToLeft"),
            ..Surface::default()
        };
        surface.grid.backing = 2.;
        let scale = |key| Input::Double(case.field(key).map_or(1., |v| v.as_f64().unwrap()));
        let state = [
            (SlotId(1), Input::Bool(flag("locked"))),
            (SlotId(6), scale("outerScale")),
            (SlotId(7), scale("innerScale")),
            (SlotId(8), Input::Bool(flag("outerLTR"))),
        ];
        let mut page =
            Page::open_bytes(&bytes, Trust::App, &state, &[], surface, &mut Host).unwrap();
        let mut heard = 0;
        for (step, event) in sequence.iter().enumerate() {
            let action = lines.next().expect("one event per line");
            let route = send(&mut page, surface, event);
            let actual = reading(&mut page, route, &mut heard);
            let swift = reference.next().unwrap();
            if actual != swift {
                unexpected.push(format!(
                    "{name}, step {step}, {action}\nSwift {swift}\nRust  {actual}"
                ));
            }
        }
    }
    assert!(lines.next().is_none() && reference.next().is_none());
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n"));
}
