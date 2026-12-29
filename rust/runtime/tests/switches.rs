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
    display::Step,
    model::Trust,
    page::{Page, Surface},
};

const PAGE: &str = include_str!("fixtures/switches.txt");
const SWIFT: &str = include_str!("fixtures/switches-swift.txt");
const SLOP: f64 = 3.;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: 0., height: 16. }, reusable: true }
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
        let surface = Surface { viewport: Size { width: 300., height: 320. }, ..Surface::default() };
        let page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        let (at, travel) = (Point::default(), PressTravel::new(Point::default()));
        Self { page, surface, at, travel, over: None, pressed: None, pointed: None }
    }

    fn views(&self) -> Vec<InstanceId> {
        self.page.snapshot().unwrap().session.instances().iter().map(|instance| instance.identity).collect()
    }

    fn log(&self) -> String {
        let session = self.page.snapshot().unwrap().session;
        let values = session.values();
        let state = session.state();
        let on = |at: usize| values.truth(state[at]).unwrap();
        format!("{} a={} d={} e={} g={}", values.text(state[0]).unwrap(), on(1), on(2), on(3), on(4))
    }

    fn knobs(&mut self) -> Vec<[f64; 4]> {
        self.surface.now += 2.;
        let shown = self.page.step(&[], &[], self.surface, &mut Host).unwrap();
        let commands = &shown.display.drawing().unwrap().commands;
        commands
            .iter()
            .filter_map(|command| match command.step {
                Step::Fill { shell, color } if color == [1.; 4] => Some(shell.frame),
                _ => None,
            })
            .map(|frame| [frame.x, frame.y, frame.width, frame.height])
            .collect()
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
fn a_switch_runs_what_it_runs_in_swift() {
    let data = bytes(PAGE);
    let (mut script, mut different) = ("", Vec::new());
    let mut pointer = Pointer::open(&data);
    for swift in SWIFT.lines() {
        let Some((event, _)) = swift.split_once(" |") else {
            script = swift.strip_prefix("# ").unwrap();
            pointer = Pointer::open(&data);
            continue;
        };
        pointer.play(event);
        let rust = format!("{event} |{}", pointer.log());
        if rust != swift {
            different.push((script, swift.to_string(), rust));
        }
    }
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_held_knob_grows_follows_the_pointer_and_keeps_the_side_it_was_let_go_on() {
    let data = bytes(PAGE);
    let mut pointer = Pointer::open(&data);
    assert_eq!(pointer.knobs()[..2], [[2., 12., 26., 16.], [2., 52., 26., 16.]]);
    pointer.play("down 10 20");
    assert_eq!(pointer.knobs()[0], [-5., 8., 40., 24.]);
    pointer.play("drag 30 20");
    assert_eq!(pointer.knobs()[0], [11., 8., 40., 24.]);
    pointer.play("drag 10 20");
    assert_eq!(pointer.knobs()[0], [-5., 8., 40., 24.]);
    pointer.play("up 10 20");
    assert_eq!(pointer.knobs()[0], [2., 12., 26., 16.]);
    for event in ["down 10 60", "drag 30 60", "up 30 60"] {
        pointer.play(event);
    }
    assert_eq!(pointer.knobs()[1], [16., 52., 26., 16.]);
}

#[test]
fn a_page_whose_host_plays_the_knob_raises_the_glass_only_where_the_host_mounts_it() {
    let data = bytes(PAGE);
    for mounts in [false, true] {
        let mut pointer = Pointer::open(&data);
        pointer.page.set_native_loops();
        pointer.surface.raises_thumbs = mounts;
        let glass = |pointer: &mut Pointer<'_>, later: f64| {
            pointer.surface.now += later;
            let shown = pointer.page.step(&[], &[], pointer.surface, &mut Host).unwrap();
            shown.display.drawing().unwrap().raised_switches.first().map(|look| look.glass)
        };
        assert_eq!(glass(&mut pointer, 1.), None);
        pointer.play("down 10 20");
        let half = glass(&mut pointer, 0.1);
        let held = glass(&mut pointer, 2.);
        pointer.play("drag 30 20");
        let dragged = glass(&mut pointer, 2.);
        pointer.play("drag 10 20");
        pointer.play("up 10 20");
        let leaving = glass(&mut pointer, 0.1);
        let gone = glass(&mut pointer, 5.);
        if !mounts {
            assert_eq!([half, held, dragged, leaving, gone], [None; 5]);
            continue;
        }
        assert!((half.unwrap().opacity - 0.5).abs() < 0.01);
        let held = held.unwrap();
        let frame = |glass: loom_runtime::display::ThumbGlass| [glass.frame.x, glass.frame.y, glass.frame.width, glass.frame.height];
        assert_eq!((frame(held), held.opacity), ([-5., 8., 40., 24.], 0.));
        assert!((held.lift - 1.).abs() < 1e-3);
        assert_eq!(frame(dragged.unwrap()), [11., 8., 40., 24.]);
        assert!((leaving.unwrap().opacity - 0.5).abs() < 0.01);
        assert_eq!(gone, None);
    }
}
