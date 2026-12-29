#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{Point, actions::Tap, batch::{Input as Touch, TimedInput}},
    display::{Effect, Grid, Op, Step},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}, tree::NIL},
    model::Trust,
    page::{ButtonFeedback, Page, Snapshot, Surface},
    session::{Event, Input},
};
use std::collections::BTreeMap;

struct Cells;

impl AccessHost for Cells {}
impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.encode_utf16().count() as f64 * 8.0;
        TextAnswer { size: Size { width, height: 16.0 }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

fn bytes(hex: &str) -> Vec<u8> {
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn ink(color: Option<[f64; 4]>) -> String {
    let part = |c: f64| format!("{:x}", (if c == 0. { 0. } else { c }).to_bits());
    color.map_or("-".into(), |color| color.map(part).join(","))
}

struct Look {
    fills: Vec<String>,
    text: String,
    picture: Option<u16>,
    tint: String,
}

fn drawn(shown: &Snapshot<'_, '_>, e: u32) -> (Vec<[f64; 4]>, Option<[f64; 4]>) {
    let (mut fills, mut text) = (Vec::new(), None);
    let mut take = |op: &Op| match *op {
        Op::Fill { color, .. } | Op::Corners { color, .. } => fills.push(color),
        Op::Text { color, .. } => text = Some(color),
        _ => {}
    };
    let Some(scene) = shown.display.drawing() else {
        let layers = shown.display.layers.iter().enumerate().filter(|(_, layer)| layer.element == e);
        layers.flat_map(|(index, _)| shown.display.ops(index)).for_each(take);
        return (fills, text);
    };
    for command in scene.commands.iter().filter(|command| command.element == e) {
        match command.step {
            Step::Fill { color, .. } | Step::Path { fill: Some(color), .. } => take(&Op::Corners { frame: Default::default(), color }),
            Step::Content(op) => take(&op),
            _ => {}
        }
    }
    (fills, text)
}

fn look(shown: &Snapshot<'_, '_>, e: u32) -> Look {
    let page = shown.layout;
    let seen = |color: Option<[f64; 4]>| ink(color.filter(|color| color[3] > 0.));
    let (fills, text) = drawn(shown, e);
    Look {
        fills: fills.into_iter().map(|color| seen(Some(color))).collect(),
        text: seen(text),
        picture: page.state_image(e),
        tint: seen(page.paint(e).tint.shown().map(|ink| page.theme.rgba(ink))),
    }
}

fn visit(shown: &Snapshot<'_, '_>, e: u32, into: &mut BTreeMap<String, u32>) {
    if e == NIL {
        return;
    }
    let id = shown.layout.id(shown.session, e);
    if !id.is_empty() {
        into.insert(id, e);
    }
    for &child in shown.layout.layout.tree.children(e) {
        visit(shown, child, into);
    }
}

fn touches(words: &[&str]) -> Vec<Touch<'static>> {
    let point = || Point { x: words[1].parse().unwrap(), y: words[2].parse().unwrap() };
    let hover = |point| Touch::Hover { point, leave_local: None, content_changed: false };
    match words[0] {
        "drag" => vec![Touch::MovePress { point: point(), threshold: 4. }],
        "press" => vec![Touch::MovePress { point: point(), threshold: 4. }, hover(point())],
        "move" => vec![hover(point())],
        "down" => vec![hover(point()), Touch::ClickPress { point: point(), clicks: 1 }],
        "lift" => vec![Touch::Release { point: point(), window_local: None, cancelled: false }, hover(point())],
        "up" => vec![Touch::Release { point: point(), window_local: None, cancelled: false }],
        "out" => vec![hover(Point { x: -1., y: -1. })],
        _ => Vec::new(),
    }
}

fn agree(shown: &Snapshot<'_, '_>, e: u32, line: &str, step: &str) {
    let (id, parts) = line.split_once(' ').unwrap();
    let theirs: BTreeMap<_, _> = parts.split(' ').map(|part| part.split_once('=').unwrap()).collect();
    let ours = look(shown, e);
    let first = ours.fills.first().map_or("-", String::as_str);
    let draws_parts = ["toggle", "progress", "divider"].contains(&id);
    let holds = draws_parts && (theirs["f"] == "-" || ours.fills.iter().any(|fill| fill == theirs["f"]));
    assert!(first == theirs["f"] || holds, "{step}\n{line}\n{:?}", ours.fills);
    let is_picture = theirs.contains_key("n");
    match theirs.get("t") {
        Some(&ink) if is_picture => assert_eq!(ours.tint, ink, "{step}\n{line}"),
        Some(&ink) if ink != "-" => assert_eq!(ours.text, ink, "{step}\n{line}"),
        _ => {}
    }
    if is_picture {
        let state = match theirs["n"] {
            "over" => Some(177),
            "down" => Some(178),
            _ => None,
        };
        assert_eq!(ours.picture, state, "{step}\n{line}");
    }
}

fn replay(text: &str) -> [usize; 3] {
    let mut lines = text.lines().peekable();
    let data = bytes(lines.next().unwrap().strip_prefix("page ").unwrap());
    let [mut seen, mut scenes, mut flat] = [0; 3];
    while let Some(line) = lines.next() {
        let words: Vec<_> = line.split(' ').collect();
        let mut surface = Surface {
            viewport: Size { width: 300., height: 260. },
            right_to_left: words[1] == "true",
            grid: Grid { backing: words[2].parse().unwrap(), ..Grid::default() },
            now: 1.,
            ..Surface::default()
        };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Cells).unwrap();
        let mut known = BTreeMap::new();
        while let Some(step) = lines.next_if(|line| line.starts_with("step ")) {
            let words: Vec<_> = step.split(' ').collect();
            surface.now = words[1].parse().unwrap();
            let input;
            let mut events = Vec::new();
            if words[2] == "do" {
                input = [Input::Int(words[4].parse().unwrap())];
                events.push(Event::Handler(words[3], &input));
            }
            let inputs = touches(&words[2..]).into_iter().map(|event| TimedInput { time: surface.now, event });
            let inputs: Vec<_> = inputs.collect();
            let (shown, _) = page.step_inputs(&events, &inputs, surface, &mut Cells, |_, _, _| unreachable!()).unwrap();
            for line in lines.by_ref().take_while(|line| *line != "end") {
                match line.split_once(' ').unwrap() {
                    ("gone", id) => known.remove(id),
                    (id, _) => known.insert(id, line),
                };
            }
            let mut elements = BTreeMap::new();
            visit(&shown, shown.layout.root(), &mut elements);
            for (&id, line) in &known {
                agree(&shown, elements[id], line, step);
            }
            seen += known.len();
            *(if shown.display.drawing().is_some() { &mut scenes } else { &mut flat }) += 1;
        }
    }
    [seen, scenes, flat]
}

#[test]
fn the_pointer_colors_elements_as_in_swift() {
    assert_eq!(replay(include_str!("fixtures/pointer-page.txt")), [5400, 200, 0]);
    assert_eq!(replay(include_str!("fixtures/pointer-list.txt")), [8000, 200, 0]);
    assert_eq!(replay(include_str!("fixtures/pointer-flat.txt")), [5800, 0, 200]);
    if let Ok(paths) = std::env::var("POINTED") {
        for path in paths.split(' ') {
            println!("{path} {:?}", replay(&std::fs::read_to_string(path).unwrap()));
        }
    }
}

struct Painted {
    page: Page<'static>,
    surface: Surface,
}

impl Painted {
    fn open(value: Input<'_>) -> Self {
        let data = bytes(include_str!("fixtures/no-color.txt").trim()).leak();
        let button_feedback = ButtonFeedback { enabled: true, hover: true };
        let surface = Surface { viewport: Size { width: 100., height: 620. }, now: 1., renders_frames: true, button_feedback, ..Surface::default() };
        let page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Cells).unwrap();
        let mut painted = Self { page, surface };
        painted.paint(value);
        painted
    }

    fn paint(&mut self, value: Input<'_>) {
        self.surface.now += 0.1;
        self.page.step(&[Event::Handler("paint", &[value])], &[], self.surface, &mut Cells).unwrap();
        self.page.ensure_display().unwrap();
    }

    fn act(&mut self, words: &str) {
        for event in touches(&words.split(' ').collect::<Vec<_>>()) {
            let input = TimedInput { time: self.surface.now, event };
            self.page.step_inputs(&[], &[input], self.surface, &mut Cells, |_, _, _| Tap::default()).unwrap();
        }
        for _ in 0..2 {
            self.page.ensure_display().unwrap();
            self.surface.now += 0.1;
            self.page.step(&[], &[], self.surface, &mut Cells).unwrap();
        }
        self.page.ensure_display().unwrap();
    }

    fn element(&self, id: &str) -> u32 {
        let shown = self.page.snapshot().unwrap();
        let mut elements = BTreeMap::new();
        visit(&shown, shown.layout.root(), &mut elements);
        elements[id]
    }

    fn instance(&self, id: &str) -> u32 {
        let (e, shown) = (self.element(id), self.page.snapshot().unwrap());
        (0..shown.session.instances().len()).find(|&i| shown.layout.element(i) == Some(e)).unwrap() as u32
    }

    fn plate(&self, id: &str) -> Option<[f64; 4]> {
        drawn(&self.page.snapshot().unwrap(), self.element(id)).0.first().copied()
    }

    fn dims(&self) -> bool {
        let is_dim = |step: &Step| matches!(step, Step::Group { effect: Effect::Opacity(share), .. } if *share == 0.6);
        self.page.snapshot().unwrap().display.drawing().is_some_and(|scene| scene.commands.iter().any(|c| is_dim(&c.step)))
    }

    fn token(&self, name: &str) -> Option<[f64; 4]> {
        Some(self.page.snapshot().unwrap().layout.theme.token(name))
    }
}

#[test]
fn a_clear_press_color_leaves_no_plate_under_a_held_view() {
    for (id, at) in [("cover", "80 30"), ("avatar", "40 40")] {
        let mut menu = Painted::open(Input::Null);
        for step in ["move", "down", "drag", "up"] {
            menu.act(&format!("{step} {at}"));
            assert_eq!(menu.plate(id), None, "{id} {step}");
        }
    }
}

#[test]
fn a_held_view_follows_its_press_color() {
    let mut row = Painted::open(Input::Null);
    row.act("down 50 320");
    assert_eq!((row.plate("press"), row.dims()), (None, true));
    for (name, plate) in [
        ("#ff0000", Some([1., 0., 0., 1.])), ("clear", None), ("highlight", row.token("highlight")), ("none", None),
        ("no such color", row.token("highlight")), ("#zz", None),
    ] {
        row.paint(Input::Text(name));
        assert_eq!(row.plate("press"), plate, "{name}");
    }
}

#[test]
fn what_is_no_color_counts_as_none() {
    use Input::{Bool, Int, Null, Text};
    let none = [Null, Text(""), Text("clear"), Text("none"), Text("#zz"), Text("a|b|c"), Int(5), Bool(true)];
    let colors = [Text("#ff0000"), Text("#00000000"), Text("highlight"), Text("clear|#fff")];
    for (value, counts) in none.map(|value| (value, false)).into_iter().chain(colors.map(|value| (value, true))) {
        let mut page = Painted::open(value);
        let at = |y| Point { x: 50., y };
        let field = page.instance("field");
        let takes = [page.page.takes_click(at(100.), false), page.page.foreground_hit(at(140.)), page.page.hides_native(field)];
        assert_eq!(takes.map(Result::unwrap), [counts; 3], "{value:?}: click, raised hit, hidden field");

        page.act("down 96 170");
        page.act("press 96 230");
        page.act("lift 96 230");
        let scroll = page.element("scroll");
        assert_eq!(page.page.snapshot().unwrap().layout.layout.tree.offset(scroll).y == 0., counts, "{value:?}: covered scroll bar");

        page.act("move 50 280");
        assert_eq!(page.plate("outer").is_none(), counts, "{value:?}: hovered inner view");
        page.act("move 50 440");
        assert_eq!(page.plate("button") == page.token("highlight"), !counts, "{value:?}: highlight of a hovered button");
        page.act("move 50 600");
        assert!(counts || page.plate("own") == page.token("highlight"), "{value:?}: highlight instead of its own hover color");

        for (id, y) in [("press", 320), ("hover", 360), ("ripple", 400)] {
            page.act(&format!("down 50 {y}"));
            assert_eq!(page.dims(), !counts, "{value:?}: {id}");
            page.act(&format!("up 50 {y}"));
            page.act("out");
        }

        page.act("down 50 480");
        let (tinted, shown) = (page.instance("tinted"), page.page.snapshot().unwrap());
        let tint = shown.layout.content_override(shown.session, &shown.session.instances()[tinted as usize]);
        assert_eq!(tint.is_some(), counts, "{value:?}: pressed tint");
    }
}

#[test]
fn a_view_that_is_not_captured_or_hides_its_back_lets_a_click_through() {
    let mut page = Painted::open(Input::Null).page;
    for y in [520., 560.] {
        assert!(!page.takes_click(Point { x: 50., y }, false).unwrap());
    }
}
