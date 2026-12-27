#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
        pointer::PressTravel,
        wheel::Phase,
    },
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    page::{Page, Surface},
};

const PAGE: &str = include_str!("fixtures/presses.txt");
const SWIFT: &str = include_str!("fixtures/presses-swift.txt");
const STILL_DIFFERENT: [(&str, &str); 8] = [
    ("a disabled view", "down 30 60 | | - | -"),
    ("a press is told", "drag 100 100 | | - | both"),
    ("a press is told", "up 100 100 | press(false,100,20) | - | both"),
    ("in and out", "move 270 100 | hover(false,35,21) | - | only"),
    ("in and out while a button is held", "drag 30 20 | hover(false,35,20) | tap | -"),
    ("a view that goes away under the press", "down 30 180 | press(true,30,20) nextover(true) | - | next"),
    ("nothing under the press", "drag 150 140 | in(true) | - | inner"),
    ("nothing under the press", "up 150 140 | | - | inner"),
];
const ID: u16 = 48;
const SLOP: f64 = 3.;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn bytes(source: &str) -> Vec<u8> {
    let hex = source.trim_end();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

struct Pointer<'a> {
    page: Page<'a>,
    surface: Surface,
    at: Point,
    travel: PressTravel,
    over: Option<InstanceId>,
    pressed: Option<InstanceId>,
    pointed: Option<InstanceId>,
}

impl<'a> Pointer<'a> {
    fn open(data: &'a [u8]) -> Self {
        let surface = Surface { viewport: Size { width: 300., height: 300. }, ..Surface::default() };
        let page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        let (at, travel) = (Point::default(), PressTravel::new(Point::default()));
        Self { page, surface, at, travel, over: None, pressed: None, pointed: None }
    }

    fn views(&self) -> Vec<InstanceId> {
        self.page.snapshot().unwrap().session.instances().iter().map(|instance| instance.identity).collect()
    }

    fn name(&self, view: Option<InstanceId>) -> String {
        let session = self.page.snapshot().unwrap().session;
        let Some(instance) = session.instances().iter().find(|instance| Some(instance.identity) == view) else {
            return "-".into();
        };
        let mut properties = instance.properties.slice(session.properties()).unwrap().iter();
        session.values().text(properties.find(|p| p.key == ID).unwrap().value).unwrap()
    }

    fn log(&self) -> String {
        let session = self.page.snapshot().unwrap().session;
        session.values().text(session.state()[0]).unwrap()
    }

    fn send(&mut self, inputs: &[Touch<'_>]) {
        let time = self.surface.now;
        let inputs: Vec<_> = inputs.iter().map(|&event| TimedInput { time, event }).collect();
        let views = self.views();
        let tap = |_, local: Option<Point>, _| Tap { local: local.unwrap_or_default(), ..Tap::default() };
        let (_, changes) = self.page.step_inputs(&[], &inputs, self.surface, &mut Host, tap).unwrap();
        let mut again = false;
        for change in changes {
            match *change {
                Change::Hover { instance, inside, .. } => self.over = inside.then(|| views[instance as usize]),
                Change::SearchHoverAgain => again = true,
                Change::PressLook(view) => self.pressed = view.map(|view| views[view as usize]),
                Change::HoverColor(view) => self.pointed = view.map(|view| views[view as usize]),
                _ => (),
            }
        }
        if self.over.is_some_and(|view| !self.views().contains(&view)) {
            self.over = None;
            again = true;
        }
        if again {
            self.send(&[self.hover(true)]);
        }
    }

    fn hover(&self, content_changed: bool) -> Touch<'static> {
        Touch::Hover { point: self.at, leave_local: None, content_changed }
    }

    fn press(&mut self, clicks: u32) {
        let point = self.at;
        self.send(&[self.hover(false)]);
        self.travel = PressTravel::new(point);
        self.send(&[
            self.hover(true),
            Touch::DragBegin { point },
            Touch::PressHandlerBegin { point, replacing: true },
            Touch::ClickPress { point, clicks },
        ]);
    }

    fn drag(&mut self, point: Point) {
        self.at = point;
        self.travel.move_to(point, SLOP);
        self.send(&[Touch::MovePress { point, threshold: SLOP }, self.hover(false)]);
    }

    fn release(&mut self, clicks: u32) {
        let point = self.at;
        let mut inputs = vec![Touch::PressHandlerEnd { point: Some(point) }];
        if !self.travel.is_drag {
            inputs.push(Touch::DoubleTap { point, clicks });
        }
        inputs.push(Touch::Release { point, window_local: None, cancelled: false });
        self.send(&inputs);
    }

    fn play(&mut self, event: &str) {
        let mut words = event.split(' ');
        let name = words.next().unwrap();
        let numbers: Vec<f64> = words.map(|word| word.parse().unwrap()).collect();
        if name == "wait" {
            self.surface.now += numbers[0];
            return self.send(&[Touch::CheckHold { point: self.at, window_hit: true, shown: true }]);
        }
        let point = Point { x: numbers[0], y: numbers[1] };
        if name == "drag" {
            return self.drag(point);
        }
        self.at = point;
        match name {
            "move" => self.send(&[self.hover(false)]),
            "down" => self.press(1),
            "up" => self.release(1),
            "again" => {
                let clicks = numbers[4] as u32;
                self.press(clicks);
                self.drag(Point { x: numbers[2], y: numbers[3] });
                self.release(clicks);
            }
            "wheel" => {
                let (phase, momentum) = (Phase::None, Phase::None);
                self.send(&[Touch::Wheel { point, dx: 0., dy: numbers[2], phase, momentum, precise: true, modifiers: 0, inverted: false }]);
                self.send(&[self.hover(true)]);
            }
            _ => panic!("{event}"),
        }
    }
}

#[test]
fn a_press_runs_what_it_runs_in_swift() {
    let data = bytes(PAGE);
    let (mut script, mut different) = ("", Vec::new());
    let mut pointer = Pointer::open(&data);
    for swift in SWIFT.lines() {
        let Some((event, _)) = swift.split_once(" |") else {
            script = swift.strip_prefix("# ").unwrap();
            pointer = Pointer::open(&data);
            continue;
        };
        let known = pointer.log().len();
        pointer.play(event);
        let (log, pressed, pointed) = (pointer.log(), pointer.name(pointer.pressed), pointer.name(pointer.pointed));
        let pointed = if pointed == pressed { "-" } else { &pointed };
        let rust = format!("{event} |{} | {pressed} | {pointed}", &log[known..]);
        if rust != swift {
            different.push((script, rust));
        }
    }
    let different: Vec<_> = different.iter().map(|(script, line)| (*script, line.as_str())).collect();
    assert_eq!(different, STILL_DIFFERENT);
}
