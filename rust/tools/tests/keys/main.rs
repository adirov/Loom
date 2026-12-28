#![forbid(unsafe_code)]

#[path = "../recording/mod.rs"]
mod recording;

use loom_runtime::{
    controls::{Point, batch::Input as Touch, wheel::Phase},
    layout::{box_model::Size, tree::Kind},
    page::Surface,
    session::{Event as Call, Input},
};
use loom_tools::Value;
use recording::{Event, State, compile, number, replay, screen::Screen, unexpected};

fn open(source: &[Value], viewport: Size, now: f64) -> Screen {
    let surface = Surface {
        viewport,
        now,
        ..Surface::default()
    };
    Screen::open(&compile(source), surface)
}

fn is_on(event: &Event, name: &str) -> bool {
    matches!(event.value(name), Some(Value::Bool(true)))
}

fn press(screen: &mut Screen, key: &str, shift: bool, repeats: bool) {
    if key == "tab" {
        screen.input(Touch::Traverse { forward: !shift });
        return;
    }
    let held = [(shift, Touch::HoldShift), (repeats, Touch::RepeatsKey)];
    let mut events: Vec<_> = held
        .into_iter()
        .filter_map(|(is_held, event)| is_held.then_some(event))
        .collect();
    events.push(Touch::Key(key));
    screen.inputs(&events);
}

fn play(screen: &mut Screen, event: &Event) {
    let place = || Point {
        x: event.number("x").unwrap(),
        y: event.number("y").unwrap(),
    };
    match event.kind.as_str() {
        "wait" => (),
        "move" => {
            screen.input(Touch::Hover {
                point: place(),
                leave_local: None,
                content_changed: false,
            });
        }
        "leave" => {
            screen.input(Touch::Leave);
        }
        "key" => press(
            screen,
            event.text("key").unwrap(),
            is_on(event, "shift"),
            is_on(event, "repeats"),
        ),
        "wheel" => {
            screen.input(Touch::Wheel {
                point: place(),
                dx: 0.,
                dy: event.number("dy").unwrap(),
                phase: Phase::None,
                momentum: Phase::None,
                precise: true,
                modifiers: 0,
                inverted: false,
            });
        }
        "call" => screen.step(&[Call::Handler(event.text("name").unwrap(), &[])]),
        "set" => {
            let slot = screen.slot(event.text("state").unwrap());
            let value = match event.value("to").unwrap() {
                Value::Bool(value) => Input::Bool(*value),
                value => Input::Int(value.as_double().unwrap() as i64),
            };
            screen.step(&[Call::Set(slot, value)]);
        }
        kind => panic!("an unknown kind of event: {kind}"),
    }
}

fn offsets(screen: &Screen) -> Vec<(String, String)> {
    let shown = screen.page.snapshot().unwrap();
    let tree = &shown.layout.layout.tree;
    let elements = (0..shown.session.instances().len()).filter_map(|at| shown.layout.element(at));
    let scrolls = elements.filter_map(|e| {
        let id = shown.layout.id(shown.session, e);
        let offset = match tree.n(e).kind {
            Kind::Scroll => tree.offset(e).y,
            Kind::HScroll if !tree.is_pager(e) => tree.offset(e).x,
            _ => return None,
        };
        (!id.is_empty()).then(|| (id, number((offset * 100.).round() / 100.)))
    });
    scrolls.collect()
}

#[test]
fn keys_scroll_as_in_the_recording_of_swift() {
    let mut screen = None;
    let result = replay("scroll-keys", |event| {
        if event.kind == "open" {
            let [width, height] = ["width", "height"].map(|side| event.number(side).unwrap());
            screen = Some(open(event.list("loom"), Size { width, height }, event.at));
        }
        let screen = screen.as_mut().unwrap();
        screen.wait(event.at);
        if event.kind != "open" {
            play(screen, event);
            screen.wait(event.at);
        }
        let calls = std::mem::take(&mut screen.calls);
        State {
            happened: calls.into_iter().map(|(name, _)| name).collect(),
            values: offsets(screen),
        }
    });
    println!("{} sequences, {} states", result.sequences, result.states);
    let unexpected = unexpected("scroll-keys", &result.differences, "");
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n\n"));
}

fn column(rows: &str) -> Screen {
    let source = [Value::from(
        format!("ScrollView {{ VStack(spacing: 0) {{ {rows} }} }}.id(\"list\")").as_str(),
    )];
    open(
        &source,
        Size {
            width: 200.,
            height: 100.,
        },
        0.,
    )
}

fn offset(screen: &Screen) -> f64 {
    offsets(screen)[0].1.parse().unwrap()
}

#[test]
fn a_page_key_jumps_when_motion_is_reduced() {
    let mut screen = column("Rect().frame(width: 200, height: 1000)");
    screen.surface.reduces_motion = true;
    press(&mut screen, "pagedown", false, false);
    assert_eq!(offset(&screen), 76.);
    press(&mut screen, "end", false, false);
    assert_eq!(offset(&screen), 900.);
}

#[test]
fn a_page_key_ends_the_roll_of_the_wheel() {
    let mut screen = column("Rect().frame(width: 200, height: 1000)");
    let point = Point { x: 100., y: 50. };
    let notch = Touch::Wheel {
        point,
        dx: 0.,
        dy: -3.,
        phase: Phase::None,
        momentum: Phase::None,
        precise: false,
        modifiers: 0,
        inverted: false,
    };
    screen.inputs(&[Touch::WheelRules { rolls: true, embedded: false }, notch]);
    let roll = |screen: &mut Screen, now: f64| {
        screen.wait(now);
        screen.input(Touch::WheelFrame);
        offset(screen)
    };
    let caught = roll(&mut screen, 0.05);
    assert!(caught > 0. && caught < 119., "{caught}");
    press(&mut screen, "pagedown", false, false);
    for frame in 1..90 {
        roll(&mut screen, 0.05 + f64::from(frame) / 60.);
    }
    assert!(
        (offset(&screen) - caught - 76.).abs() < 0.02,
        "{} after {caught}",
        offset(&screen)
    );
}
