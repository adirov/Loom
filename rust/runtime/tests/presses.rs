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
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

const PAGE: &str = include_str!("fixtures/presses.txt");
const SWIFT: &str = include_str!("fixtures/presses-swift.txt");
const FIELDS: &str = include_str!("fixtures/press-fields.txt");
const FIELDS_SWIFT: &str = include_str!("fixtures/press-fields-swift.txt");
const HELD: &str = include_str!("fixtures/press-held.txt");
const HELD_SWIFT: &str = include_str!("fixtures/press-held-swift.txt");
const LAYERS: &str = include_str!("fixtures/press-layers.txt");
const LAYERS_SWIFT: &str = include_str!("fixtures/press-layers-swift.txt");
const GONE: &str = include_str!("fixtures/press-gone.txt");
const GONE_SWIFT: &str = include_str!("fixtures/press-gone-swift.txt");
const BARS: &str = include_str!("fixtures/press-bars.txt");
const BARS_SWIFT: &str = include_str!("fixtures/press-bars-swift.txt");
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
    pressed: Option<InstanceId>,
    pointed: Option<InstanceId>,
}

impl<'a> Pointer<'a> {
    fn open(data: &'a [u8]) -> Self {
        let surface = Surface { viewport: Size { width: 300., height: 300. }, ..Surface::default() };
        let mut page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.set_keeps_hovered(true);
        let (at, travel) = (Point::default(), PressTravel::new(Point::default()));
        Self { page, surface, at, travel, pressed: None, pointed: None }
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
        let (_, changes) = self.page.step_inputs(&[Event::Clock(time)], &inputs, self.surface, &mut Host, tap).unwrap();
        let mut again = false;
        for change in changes {
            match *change {
                Change::SearchHoverAgain => again = true,
                Change::PressLook(view) => self.pressed = view.map(|view| views[view as usize]),
                Change::HoverColor(view) => self.pointed = view.map(|view| views[view as usize]),
                _ => (),
            }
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

fn differences(page: &str, swift: &'static str) -> Vec<(&'static str, String)> {
    let data = bytes(page);
    let (mut script, mut different) = ("", Vec::new());
    let mut pointer = Pointer::open(&data);
    for swift in swift.lines() {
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
    different
}

#[test]
fn a_press_runs_what_it_runs_in_swift() {
    let different = differences(PAGE, SWIFT);
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_row_does_not_hear_the_press_on_its_field() {
    let different = differences(FIELDS, FIELDS_SWIFT);
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_held_button_moves_the_hover_color_only_with_a_pressed_view() {
    let different = differences(HELD, HELD_SWIFT);
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_view_that_goes_away_hears_that_the_pointer_left() {
    let different = differences(GONE, GONE_SWIFT);
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_page_that_does_not_keep_the_view_says_nothing_to_it() {
    let data = bytes(GONE);
    let mut pointer = Pointer::open(&data);
    pointer.page.set_keeps_hovered(false);
    ["move 20 10", "down 20 10", "up 20 10", "move 21 10"].map(|event| pointer.play(event));
    assert_eq!(pointer.log(), " clicked(true,20,10) clicked(true,20,10) tap under(true,21,10)");
}

#[test]
fn a_row_that_is_gone_keeps_its_values_until_it_hears_that_the_pointer_left() {
    let data = bytes(GONE);
    let mut pointer = Pointer::open(&data);
    let row = |id, name| [("id", Input::Int(id)), ("name", Input::Text(name))];
    let rows = [row(1, "first"), row(2, "second")];
    let rows = rows.each_ref().map(|fields| Input::Record(fields));
    pointer.page.step(&[Event::Set(SlotId(6), Input::List(&rows))], &[], pointer.surface, &mut Host).unwrap();
    pointer.play("move 40 90");
    pointer.press(1);
    let (time, point) = (pointer.surface.now, pointer.at);
    let click = [Touch::DoubleTap { point, clicks: 1 }, Touch::Release { point, window_local: None, cancelled: false }];
    let click = click.map(|event| TimedInput { time, event });
    let tap = |_, _, _| Tap::default();
    let (_, changes) = pointer.page.step_inputs(&[], &click, pointer.surface, &mut Host, tap).unwrap();
    assert!(changes.contains(&Change::SearchHoverAgain), "{changes:?}");
    for round in 0..200 {
        let text = "a long log ".repeat(4000 + round);
        let events = [Event::Set(SlotId(0), Input::Text(&text)), Event::Refresh];
        pointer.page.step(&events[..1 + round / 190], &[], pointer.surface, &mut Host).unwrap();
    }
    pointer.page.step(&[Event::Set(SlotId(0), Input::Text(""))], &[], pointer.surface, &mut Host).unwrap();
    pointer.send(&[pointer.hover(true)]);
    assert_eq!(pointer.log(), " first(false,40,10) second(true,40,10)");
}

#[test]
fn a_layer_and_a_field_at_one_place_share_the_press_as_in_swift() {
    let different = differences(LAYERS, LAYERS_SWIFT);
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn the_scroll_bar_takes_the_pointer_from_the_row_under_it() {
    let different = differences(BARS, BARS_SWIFT);
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn dragging_a_slider_does_not_drag_its_row() {
    let data = bytes(concat!(
        "4c4f4f4d04000700036c6f67056c6576656c06206472616728012c01290a746f704c656164696e670002010500020400",
        "0000000000e03f00020a01000005030200000504020100050402020005050a0706000101000101000000071100020a00",
        "03c8010b000350000a00032502010a0003c8010b000350000a00042502013a00020a0003c8010b000350000100020100",
        "03004a0300030001020300040001010a0003d8040b00033c300005010005000000000004010003000a0003d8040b0003",
        "d80402000506030304050600000700",
    ));
    let drag = |from, to| {
        let mut pointer = Pointer::open(&data);
        let point = Point { x: from, y: 20. };
        pointer.send(&[
            Touch::PressHandlerBegin { point, replacing: true },
            Touch::DragBegin { point },
            Touch::ClickPress { point, clicks: 1 },
        ]);
        let point = Point { x: to, y: 20. };
        pointer.send(&[
            Touch::DragMove { point, threshold: SLOP, modifiers: 0 },
            Touch::MovePress { point, threshold: SLOP },
        ]);
        pointer.send(&[
            Touch::PressHandlerEnd { point: Some(point) },
            Touch::DragEnd { point, threshold: SLOP, modifiers: 0 },
            Touch::Release { point, window_local: None, cancelled: false },
        ]);
        let session = pointer.page.snapshot().unwrap().session;
        (pointer.log(), session.values().double(session.state()[1]).unwrap())
    };
    let (log, level) = drag(150., 180.);
    assert!(level > 0.5, "{level}");
    assert_eq!(log, "");
    assert_eq!(drag(50., 130.), (" drag(80,0,false) drag(80,0,true)".into(), 0.5));
    assert_eq!(drag(250., 280.), (" drag(30,0,false) drag(30,0,true)".into(), 0.5));
    assert_eq!(drag(150., 50.), (String::new(), 0.));
}
