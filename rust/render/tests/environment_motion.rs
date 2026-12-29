#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_motion::{
    Rect,
    modal::{ModalMotion, springs},
};
use loom_render::{Frame, list, scene_drawing::SceneDrawing, software::paint};
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        batch::{Input as Control, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
        stretch::Motion,
    },
    display::Step,
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Snapshot, Surface},
    session::{Event, Input},
};

fn swift_label_size(action: &str) -> Size {
    match action {
        "normal" => Size {
            width: 34.,
            height: 16.,
        },
        "large" => Size {
            width: 59.,
            height: 31.,
        },
        _ => unreachable!(),
    }
}

struct Host {
    label: Size,
}

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: self.label,
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        unreachable!()
    }
}

fn number(value: f64) -> String {
    ((value * 1e6).round() / 1e6 + 0.).to_string()
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> String {
    [x, y, w, h].map(number).join(",")
}

fn words(parts: Vec<String>) -> String {
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(" ")
    }
}

fn change(page: &Page<'_>, key: &str, value: bool) -> Option<Event<'static>> {
    let doc = page.snapshot().unwrap().session.document();
    let index = doc
        .slots
        .iter()
        .position(|slot| doc.constants.string(slot.name) == Some(key))?;
    Some(Event::Set(SlotId(index as u32), Input::Bool(value)))
}

fn send(page: &mut Page<'_>, surface: &mut Surface, host: &mut Host, action: &str) {
    let mut events = Vec::new();
    let mut inputs = Vec::new();
    let point = Point {
        x: if action == "menu" {
            surface.viewport.width / 2.
        } else {
            64.
        },
        y: surface.viewport.height / 2.,
    };
    let edit;
    match action {
        "frame" | "show" => (),
        "start" | "disable" => events.push(Event::Handler(action, &[])),
        "dark" | "light" => surface.dark = action == "dark",
        "double" | "single" => surface.grid.backing = if action == "double" { 2. } else { 1. },
        "rtl" | "ltr" => {
            surface.right_to_left = action == "rtl";
            events.extend(change(page, "env.rtl", surface.right_to_left));
        }
        "reduce" => {
            surface.reduces_motion = true;
            events.extend(change(page, "env.reduceMotion", true));
        }
        "large" | "normal" => {
            host.label = swift_label_size(action);
            surface.resources += 1;
        }
        "down" => {
            inputs.push(Control::PressHandlerBegin {
                point,
                replacing: true,
            });
            inputs.push(Control::ClickPress { point, clicks: 1 });
        }
        "up" => {
            inputs.push(Control::PressHandlerEnd { point: Some(point) });
            inputs.push(Control::Release {
                point,
                window_local: None,
                cancelled: false,
            });
        }
        "menu" => inputs.push(Control::ContextMenu {
            point,
            segments: None,
        }),
        "select" | "active" | "inactive" => {
            surface.inactive = action == "inactive";
            if let Some(field) = page.named_instance("field") {
                let snapshot = page.snapshot().unwrap();
                let identity = snapshot.session.instances()[field as usize].identity;
                edit = if action == "select" {
                    inputs.push(Control::Focus(Some(field)));
                    let mut selected = TextEdit::new("Loom", 0, false);
                    selected.select(1, 3);
                    Some(selected)
                } else {
                    snapshot
                        .layout
                        .active_field(field)
                        .map(|active| active.edit.clone())
                };
                if let Some(edit) = &edit {
                    inputs.push(Control::Field(FieldUpdate {
                        identity,
                        edit,
                        key_window: !surface.inactive,
                    }));
                }
            }
        }
        "blur" => inputs.push(Control::Focus(None)),
        "bottom" => inputs.push(Control::ScrollBy {
            instance: page.named_instance("list").unwrap(),
            distance: 512.,
        }),
        "glide" | "tick" | "pull" | "over" | "release" => inputs.push(Control::ScrollMotion {
            instance: page.named_instance("list").unwrap(),
            motion: match action {
                "glide" => Motion::Glide(480.),
                "pull" => Motion::Pull(48.),
                "over" => Motion::Pull(-48.),
                "release" => Motion::Release,
                _ => Motion::Frame,
            },
            bounces: true,
        }),
        _ => panic!("unknown action {action}"),
    }
    let timed: Vec<_> = inputs
        .into_iter()
        .map(|event| TimedInput {
            time: surface.now,
            event,
        })
        .collect();
    page.step_inputs(&events, &timed, *surface, host, |_, _, _| {
        Default::default()
    })
    .unwrap();
}

fn sheet_frame(page: &Page<'_>) -> Rect {
    let index = page.named_instance("sheet").unwrap();
    let layout = page.snapshot().unwrap().layout;
    let f = layout
        .layout
        .tree
        .n(layout.element(index as usize).unwrap())
        .frame;
    Rect::new(f.x, f.y, f.width, f.height)
}

fn pixels(view: &Snapshot<'_, '_>, surface: Surface) -> String {
    let Size { width, height } = surface.viewport;
    let scale = surface.grid.backing;
    let frame = Frame {
        width,
        height,
        ..Frame::default()
    };
    let drawing =
        SceneDrawing::new(view.display.drawing().unwrap(), frame, &(), view.display).unwrap();
    let target = list::Surface {
        width: width as f32,
        height: height as f32,
        scale: scale as f32,
        effects: true,
    };
    let image = paint(target, drawing.list(), &drawing.content).unwrap();
    let mut rows = image.bgra().chunks_exact((width * scale) as usize * 4);
    let first = rows.next().unwrap();
    assert!(
        rows.remainder().is_empty()
            && image.bgra().len() == (width * height * scale * scale) as usize * 4
    );
    let mut code = format!("{}x", height * scale);
    if !rows.all(|row| row == first) {
        return format!("unequal rows {:?}", image.bgra());
    }
    for bgra in first.chunks_exact(4) {
        match bgra {
            [255, 255, 255, 255] => code.push('w'),
            [0, 0, 0, 255] => code.push('k'),
            [255, 0, 0, 255] => code.push('b'),
            [0, 0, 255, 255] => code.push('r'),
            [b, g, r, a] => code.push_str(&format!("[{b:02x}{g:02x}{r:02x}{a:02x}]")),
            _ => unreachable!(),
        }
    }
    code
}

fn reading(
    page: &mut Page<'_>,
    surface: Surface,
    flight: &mut Option<(ModalMotion, f64)>,
    name: &str,
) -> [String; 7] {
    let mut extra = "-".to_owned();
    if name == "open-menu"
        && let Some(f) = page.menu_frame(0)
    {
        extra = format!("row={}", rect(f.x, f.y, f.width, f.height));
    }
    let view = page.snapshot().unwrap();
    let session = view.session;
    let values = session.values();
    let mut slots: Vec<_> = session
        .document()
        .slots
        .iter()
        .zip(session.state())
        .map(|(slot, &v)| {
            format!(
                "{}={}",
                values.string(slot.name).unwrap(),
                values.text(v).unwrap()
            )
        })
        .collect();
    slots.sort();
    let calls = session
        .effects()
        .iter()
        .map(|effect| {
            let Effect::Emit { name, args, .. } = effect else {
                panic!("unexpected effect {effect:?}")
            };
            let args = args
                .iter()
                .map(|&v| values.text(v).unwrap())
                .collect::<Vec<_>>()
                .join(",");
            format!("{}({args})", values.string(*name).unwrap())
        })
        .collect();
    let layout = &view.layout.layout;
    let env = format!(
        "{}/{}/{}x",
        if view.layout.theme.dark {
            "dark"
        } else {
            "light"
        },
        if layout.right_to_left { "rtl" } else { "ltr" },
        layout.scale
    );
    let (immediate, deadline) = page.motion_schedule();
    let asks = immediate || deadline.is_finite() || view.moves_on;
    let mut frames = Vec::new();
    for index in 0..session.instances().len() {
        let Some(e) = view.layout.element(index) else {
            continue;
        };
        let id = view.layout.id(session, e);
        if id.is_empty() {
            continue;
        }
        let tree = &view.layout.layout.tree;
        let f = tree.n(e).frame;
        frames.push(format!("{id}={}", rect(f.x, f.y, f.width, f.height)));
        match id.as_str() {
            "mark" => {
                for cmd in &view.display.drawing().unwrap().commands {
                    if cmd.element == e
                        && let Step::Fill { shell, .. } = cmd.step
                    {
                        extra = format!("x={}", number(shell.frame.x));
                    }
                }
            }
            "list" => {
                let p = tree.offset(e);
                let size = tree.content(e);
                extra = format!("scroll={}", rect(p.x, p.y, size.width, size.height));
            }
            "field" => {
                if let Some(active) = view.layout.active_field(index as u32) {
                    extra = format!(
                        "selection={:?} key={}",
                        active.edit.selection(),
                        active.key_window
                    );
                }
            }
            _ => (),
        }
    }
    frames.sort();
    if let Some((motion, since)) = flight {
        let target = sheet_frame(page);
        if surface.now - *since < motion.duration && motion.can_retarget(target) {
            *motion = motion.retargeted(target, surface.now - *since, springs(true));
            *since = surface.now;
        }
        let fraction = ((surface.now - *since) / motion.duration).min(1.);
        let (r, _) = motion.sample(fraction);
        extra = format!(
            "shown={}",
            rect(r.min_x(), r.min_y(), r.width(), r.height())
        );
        extra.push_str(if fraction < 1. {
            " opening"
        } else {
            " settled"
        });
    }
    [
        env,
        words(slots),
        words(calls),
        words(frames),
        extra,
        if asks { "yes" } else { "no" }.into(),
        if matches!(name, "rest" | "theme" | "scale") {
            pixels(&view, surface)
        } else {
            "-".into()
        },
    ]
}

const CHANNELS: [&str; 7] = [
    "environment",
    "state",
    "calls",
    "frames",
    "position",
    "next frame",
    "pixels",
];

fn replay(page_bytes: &[u8], viewport: Size, name: &str, events: &[&str]) -> Vec<[String; 7]> {
    let mut surface = Surface {
        viewport,
        ..Surface::default()
    };
    let mut host = Host {
        label: swift_label_size("normal"),
    };
    let mut page = Page::open_bytes(page_bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut flight = None;
    assert_eq!(events[0], "0:open");
    let mut readings = vec![reading(&mut page, surface, &mut flight, name)];
    for &step in &events[1..] {
        let (ms, action) = step.split_once(':').unwrap();
        let now = ms.parse::<u32>().unwrap() as f64 / 1000.;
        assert!(now >= surface.now);
        surface.now = now;
        send(&mut page, &mut surface, &mut host, action);
        if action == "show" {
            let from = Rect::new(8., 96., 16., 16.);
            flight = Some((
                ModalMotion::new(from, sheet_frame(&page), true, None, springs(true)),
                now,
            ));
        }
        readings.push(reading(&mut page, surface, &mut flight, name));
    }
    readings
}

fn answer(recorded: &str) -> &str {
    match recorded.split_once(" or on Linux and Windows ") {
        Some((_, desktop)) if cfg!(any(target_os = "linux", target_os = "windows")) => desktop,
        Some((mac, _)) => mac,
        None => recorded,
    }
}

fn differences(
    name: &str,
    events: &[&str],
    expected: &[[&str; 7]],
    actual: &[[String; 7]],
) -> Vec<String> {
    let mut result = Vec::new();
    assert_eq!(expected.len(), actual.len());
    for (step, (want, got)) in expected.iter().zip(actual).enumerate() {
        for (i, key) in CHANNELS.iter().enumerate() {
            if want[i] != got[i] {
                result.push(format!(
                    "{name} step {step} {} {key}: Swift {} Rust {}",
                    events[step], want[i], got[i]
                ));
            }
        }
    }
    result
}

const KNOWN: &[&str] = &[
    "direction step 3 600:rtl next frame: Swift no Rust yes",
    "direction step 4 850:frame next frame: Swift no Rust yes",
    "direction step 5 850:ltr position: Swift x=8 Rust x=4",
    "direction step 5 850:ltr next frame: Swift no Rust yes",
    "direction step 6 1200:frame position: Swift x=8 Rust x=5.4",
    "direction step 6 1200:frame next frame: Swift no Rust yes",
    "glide step 0 0:open next frame: Swift yes Rust no",
    "glide step 2 150:tick next frame: Swift no Rust yes",
    "glide step 3 150:dark next frame: Swift no Rust yes",
    "glide step 4 200:tick next frame: Swift no Rust yes",
    "glide step 10 350:tick next frame: Swift no Rust yes",
    "glide step 11 2400:tick next frame: Swift no Rust yes",
    "glide step 12 3400:frame next frame: Swift no Rust yes",
    "bottom step 0 0:open next frame: Swift yes Rust no",
    "bottom step 3 120:dark next frame: Swift no Rust yes",
    "bottom step 4 140:rtl next frame: Swift no Rust yes",
    "bottom step 6 180:release next frame: Swift no Rust yes",
    "bottom step 9 280:tick next frame: Swift no Rust yes",
    "bottom step 10 1400:tick next frame: Swift no Rust yes",
    "bottom step 11 2400:frame next frame: Swift no Rust yes",
    "pull step 0 0:open next frame: Swift yes Rust no",
    "pull step 1 100:pull next frame: Swift no Rust yes",
    "pull step 2 120:dark next frame: Swift no Rust yes",
    "pull step 3 140:rtl next frame: Swift no Rust yes",
    "pull step 5 180:release next frame: Swift no Rust yes",
    "pull step 8 280:tick next frame: Swift no Rust yes",
    "pull step 9 1400:tick next frame: Swift no Rust yes",
    "pull step 10 2400:frame next frame: Swift no Rust yes",
    "held step 1 10:down next frame: Swift no Rust yes",
    "held step 2 40:dark next frame: Swift no Rust yes",
    "held step 3 60:double next frame: Swift no Rust yes",
    "held step 4 80:rtl next frame: Swift no Rust yes",
    "held step 6 120:up next frame: Swift no Rust yes",
    "held step 7 1000:frame next frame: Swift no Rust yes",
    "disabled step 2 10:down next frame: Swift no Rust yes",
    "disabled step 3 40:dark next frame: Swift no Rust yes",
    "disabled step 4 60:double next frame: Swift no Rust yes",
    "disabled step 5 80:rtl next frame: Swift no Rust yes",
    "disabled step 7 120:up next frame: Swift no Rust yes",
    "disabled step 8 1000:frame next frame: Swift no Rust yes",
    "open-menu step 5 100:down next frame: Swift no Rust yes",
    "open-menu step 6 120:up next frame: Swift no Rust yes",
    "selection step 4 70:rtl position: Swift - Rust selection=1..3 key=true",
    "selection step 5 90:inactive position: Swift - Rust selection=1..3 key=false",
    "selection step 6 110:light position: Swift - Rust selection=1..3 key=false",
    "selection step 7 130:active position: Swift - Rust selection=1..3 key=true",
    "font step 2 30:large frames: Swift label=75,16,34,16 tail=109,16,16,16 Rust label=62,8,59,31 tail=121,16,16,16",
    "font step 3 40:frame frames: Swift label=75,16,34,16 tail=109,16,16,16 Rust label=62,8,59,31 tail=121,16,16,16",
    "font step 5 70:normal frames: Swift label=79,8,59,31 tail=63,16,16,16 Rust label=91,16,34,16 tail=75,16,16,16",
    "font step 6 80:frame frames: Swift label=79,8,59,31 tail=63,16,16,16 Rust label=91,16,34,16 tail=75,16,16,16",
    "font step 7 90:up frames: Swift label=79,8,59,31 tail=63,16,16,16 Rust label=91,16,34,16 tail=75,16,16,16",
];

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

fn viewport(header: &str) -> Size {
    let mut sides = header.split_whitespace().skip(1).map(|side| side.parse().unwrap());
    Size {
        width: sides.next().unwrap(),
        height: sides.next().unwrap(),
    }
}

fn tells_focus(call: &&str) -> bool {
    call.starts_with("focus(")
}

fn without_focus(mut readings: Vec<[String; 7]>) -> Vec<[String; 7]> {
    for [_, _, calls, ..] in &mut readings {
        let others = calls.split(' ').filter(|call| !tells_focus(call));
        *calls = words(others.map(str::to_owned).collect());
    }
    readings
}

#[test]
fn a_field_tells_its_focus_once_when_it_comes_and_once_when_it_goes() {
    let input = include_str!("fixtures/environment-motion.txt").replace("\r\n", "\n");
    let mut told = Vec::new();
    for block in input.trim().split("\n\n") {
        let (header, body) = block.split_once('\n').unwrap();
        let mut cases = body.split("\n@ ");
        let bytes = compiled(cases.next().unwrap());
        for case in cases {
            let (name, line) = case.split_once(' ').unwrap();
            let events: Vec<_> = line.split_whitespace().collect();
            let readings = replay(&bytes, viewport(header), name, &events);
            for (event, [_, _, calls, ..]) in events.iter().zip(&readings) {
                told.extend(calls.split(' ').filter(tells_focus).map(|call| format!("{name} {event} {call}")));
            }
        }
    }
    assert_eq!(
        told,
        [
            "selection 10:select focus(true)",
            "selection 150:blur focus(false)",
            "window 10:select focus(true)",
            "window 90:blur focus(false)",
        ]
    );
}

#[test]
fn replay_live_environment_changes() {
    let input = include_str!("fixtures/environment-motion.txt").replace("\r\n", "\n");
    let mut swift = include_str!("fixtures/environment-swift.txt").lines();
    let mut gaps = Vec::new();
    let mut steps = 0;
    let mut pairs = 0;
    let mut unsettled = Vec::new();
    for block in input.trim().split("\n\n") {
        let (header, body) = block.split_once('\n').unwrap();
        let viewport = viewport(header);
        let mut cases = body.split("\n@ ");
        let source = cases.next().unwrap();
        let bytes = compiled(source);
        for case in cases {
            let (name, line) = case.split_once(' ').unwrap();
            assert_eq!(swift.next(), Some(name));
            let events: Vec<_> = line.split_whitespace().collect();
            let expected: Vec<[_; 7]> = events
                .iter()
                .map(|&event| {
                    let mut row = swift.next().unwrap().split(" | ");
                    assert_eq!(row.next(), Some(event));
                    row.map(answer).collect::<Vec<_>>().try_into().unwrap()
                })
                .collect();
            let actual = without_focus(replay(&bytes, viewport, name, &events));
            let found = differences(name, &events, &expected, &actual);
            if !found.is_empty() {
                println!("{name}: {line}\n{}", found.join("\n"));
            }
            gaps.extend(found);
            if name == "theme" {
                let mut omitted = events.clone();
                assert_eq!(omitted[4], "600:dark");
                omitted[4] = "600:frame";
                let broken = replay(&bytes, viewport, name, &omitted);
                let faults = differences(name, &events, &expected, &broken);
                assert_eq!(&actual[..4], &broken[..4]);
                assert_eq!(actual[4][6], expected[4][6]);
                assert_ne!(actual[4][6], broken[4][6]);
                assert!(
                    faults
                        .iter()
                        .any(|d| d.starts_with("theme step 4 600:dark pixels:")),
                    "{faults:?}"
                );
            }
            let last = events.len() - 1;
            assert_eq!(
                expected[last][5], "no",
                "Swift still requests frames in {name}"
            );
            assert_eq!(
                expected[last - 1],
                expected[last],
                "Swift has not settled in {name}"
            );
            if actual[last][5] != "no" || actual[last - 1] != actual[last] {
                unsettled.push(name);
            }
            pairs += 1;
            steps += events.len();
        }
    }
    assert!(swift.next().is_none());
    println!("{pairs} pairs, {steps} steps, {} differences", gaps.len());
    assert_eq!((pairs, steps), (16, 164));
    assert!(
        unsettled.is_empty(),
        "Rust has not settled in {unsettled:?}"
    );
    let new: Vec<_> = gaps
        .iter()
        .filter(|d| !KNOWN.contains(&d.as_str()))
        .map(String::as_str)
        .collect();
    assert!(
        new.is_empty(),
        "New or changed differences\n{}",
        new.join("\n")
    );
    for &known in KNOWN {
        if !gaps.iter().any(|gap| gap == known) {
            println!("repaired {known}");
        }
    }
}
