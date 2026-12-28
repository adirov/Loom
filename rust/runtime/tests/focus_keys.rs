#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        actions::Tap,
        batch::{Input, TimedInput},
    },
    display::Step,
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input as Argument},
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 8., height: 16. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Screen<'a> {
    page: Page<'a>,
    surface: Surface,
}

impl<'a> Screen<'a> {
    fn open(document: &'a [u8]) -> Self {
        let viewport = Size { width: 400., height: 400. };
        let surface = Surface { viewport, reduces_motion: true, accessibility: true, ..Surface::default() };
        let page = Page::open_bytes(document, Trust::App, &[], &[], surface, &mut Host).unwrap();
        Self { page, surface }
    }

    fn slot(&self, name: &str) -> SlotId {
        let session = self.page.snapshot().unwrap().session;
        let mut slots = session.document().slots.iter();
        SlotId(slots.position(|slot| session.values().string(slot.name) == Ok(name)).unwrap() as u32)
    }

    fn play(&mut self, step: &str) -> String {
        self.surface.now += 1.;
        let words: Vec<_> = step.split(' ').collect();
        match words[..] {
            ["key", key] => {
                let event = match key {
                    "tab" => Input::Traverse { forward: true },
                    "shift+tab" => Input::Traverse { forward: false },
                    _ => Input::Key(key),
                };
                let input = TimedInput { time: self.surface.now, event };
                self.page.step_inputs(&[], &[input], self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
            }
            ["set", name, value] => {
                let value = value.parse().map_or(Argument::Bool(value == "true"), Argument::Int);
                let change = Event::Set(self.slot(name), value);
                self.page.step(&[change], &[], self.surface, &mut Host).unwrap();
            }
            ["width", width] => {
                self.surface.viewport.width = width.parse().unwrap();
                self.page.step(&[], &[], self.surface, &mut Host).unwrap();
            }
            _ => panic!("{step}"),
        }
        self.shows(step)
    }

    fn shows(&self, step: &str) -> String {
        let shown = self.page.snapshot().unwrap();
        let session = shown.session;
        let focus = shown.access.iter().find(|node| node.focused).map(|node| {
            let properties = session.instances()[node.instance as usize].properties.slice(session.properties()).unwrap();
            properties.iter().find_map(|property| match property.value {
                Value::String(id) if property.key == 48 => Some(session.values().string(id).unwrap()),
                _ => None,
            })
        });
        let ring = shown.display.drawing().unwrap().commands.iter().find_map(|command| match &command.step {
            Step::Border { shell, stroke } if stroke.width == 2. => Some(shell.frame),
            _ => None,
        });
        let ring = ring.map(|place| [place.x, place.y, place.width, place.height].map(|side| format!("{side:?}")).join(" "));
        let pressed: Vec<_> = session.effects().iter().map(|effect| match effect {
            Effect::Emit { name, .. } => session.values().string(*name).unwrap(),
            _ => panic!("{effect:?}"),
        }).collect();
        let pressed = if pressed.is_empty() { "-".to_owned() } else { pressed.join(" ") };
        format!("{step} | {} | {} | {pressed}", focus.map_or("-", |id| id.unwrap_or("?")), ring.as_deref().unwrap_or("-"))
    }
}

#[test]
fn the_focus_moves_as_in_the_recording_of_swift() {
    let recording = include_str!("fixtures/focus-keys.txt");
    let (document, cases) = recording.split_once("\ncase ").unwrap();
    let cases: Vec<_> = cases.trim_end().split("\ncase ").collect();
    assert_eq!((cases.len(), recording.lines().count()), (30, 435), "the recording is not whole");
    let byte = |i| u8::from_str_radix(&document[i..i + 2], 16).unwrap();
    let document: Vec<u8> = (0..document.len()).step_by(2).map(byte).collect();
    let mut wrong = Vec::new();
    for case in cases {
        let (name, steps) = case.split_once('\n').unwrap();
        let mut screen = Screen::open(&document);
        for recorded in steps.lines() {
            let shown = screen.play(recorded.split(" | ").next().unwrap());
            if shown != recorded {
                wrong.push(format!("{name}\n  Swift {recorded}\n  Rust  {shown}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} steps differ\n{}", wrong.len(), wrong.join("\n"));
}
