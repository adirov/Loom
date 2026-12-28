#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{Point, batch::{Input as Touch, TimedInput}},
    display::{Grid, Op, Step},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}, tree::NIL},
    model::Trust,
    page::{Page, Snapshot, Surface},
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
