use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input, TimedInput},
        wheel::Phase,
    },
    display::{Affine, Effect, Op, Rgba, Step},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input as Given, ListOp},
};

const ROWS: [&str; 18] = [
    "d94a4a", "4a90d9", "3fa35b", "c98a2b", "8a5bd1", "2ba5a5", "a54f7b", "101112", "202122",
    "303132", "404142", "505152", "112233", "223344", "334455", "445566", "556677", "667788",
];

#[derive(Default)]
struct Host {
    log: String,
}

impl AccessHost for Host {}

impl TextHost for Host {
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }

    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        self.log = item.text.to_owned();
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }
}

type Part = (String, [f64; 4]);

fn part([r, g, b, a]: Rgba, f: Frame) -> Option<Part> {
    let hex: String = [r, g, b]
        .iter()
        .map(|v| format!("{:02x}", (v * 255.).round() as u8))
        .collect();
    let is_row = ROWS.contains(&&hex[..]);
    if a == 0. || !is_row && (f.width >= 290. || !(2. ..40.).contains(&f.height)) {
        return None;
    }
    let name = if is_row { "row" } else { "fill" };
    Some((format!("{name} {hex}"), [f.x, f.y, f.width, f.height]))
}

fn in_window(mut parts: Vec<Part>) -> Vec<Part> {
    parts.retain(|(_, [x, _, width, _])| *x < 300. && x + width > 0.);
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    parts
}

fn shown(page: &Page<'_>) -> Vec<Part> {
    let snapshot = page.snapshot().unwrap();
    let scene = snapshot.display.drawing().unwrap();
    let mut parts = Vec::new();
    let mut turns = vec![(usize::MAX, Affine::moved(0., 0.))];
    for (at, command) in scene.commands.iter().enumerate() {
        while turns.last().unwrap().0 <= at {
            turns.pop();
        }
        let turn = turns.last().unwrap().1;
        match command.step {
            Step::Group {
                effect: Effect::Transform(t),
                end,
            } => turns.push((end as usize, t.then(turn))),
            Step::Fill { shell, color } => parts.extend(part(color, turn.bounds(shell.frame))),
            Step::Content(Op::Fill { frame, color, .. }) => {
                parts.extend(part(color, turn.bounds(frame)));
            }
            _ => (),
        }
    }
    in_window(parts)
}

fn bytes(code: &str) -> Vec<u8> {
    (0..code.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap())
        .collect()
}

struct Dragged<'a> {
    page: Page<'a>,
    host: Host,
    surface: Surface,
}

impl<'a> Dragged<'a> {
    fn open(bytes: &'a [u8], width: f64, height: f64) -> Self {
        let surface = Surface { viewport: Size { width, height }, now: 1., ..Default::default() };
        let mut host = Host::default();
        let page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        Self { page, host, surface }
    }

    fn wait(&mut self, seconds: f64) {
        self.surface.now += seconds;
        self.page.step(&[], &[], self.surface, &mut self.host).unwrap();
    }

    fn hear(&mut self, event: Input<'_>) {
        self.wait(0.016);
        let input = TimedInput { time: self.surface.now, event };
        self.page.step_inputs(&[], &[input], self.surface, &mut self.host, |_, _, _| Tap::default()).unwrap();
    }

    fn hold(&mut self, x: f64, y: f64) {
        self.hear(Input::ClickPress { point: Point { x, y }, clicks: 1 });
        self.wait(0.36);
    }

    fn drag(&mut self, x: f64, y: f64) {
        self.hear(Input::MovePress { point: Point { x, y }, threshold: 4. });
    }

    fn release(&mut self, x: f64, y: f64) {
        self.hear(Input::Release { point: Point { x, y }, window_local: None, cancelled: false });
        self.wait(1.);
    }

    fn show(&mut self, rows: &[&str]) {
        let rows: Vec<_> = rows.iter().map(|&row| Given::Text(row)).collect();
        self.page.step(&[Event::Set(SlotId(1), Given::List(&rows))], &[], self.surface, &mut self.host).unwrap();
    }

    fn held(&self) -> Vec<(String, f64)> {
        let mut rows: Vec<_> = shown(&self.page)
            .into_iter()
            .filter(|(_, [x, _, width, height])| (*x, *width, *height) == (155., 135., 30.))
            .map(|(name, [_, y, ..])| (name[4..].to_owned(), y))
            .collect();
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        let top = rows[0].1;
        rows.iter_mut().for_each(|row| row.1 -= top);
        rows
    }
}

fn places(rows: &[&str]) -> Vec<(String, f64)> {
    rows.iter().enumerate().map(|(i, row)| ((*row).to_owned(), 34. * i as f64)).collect()
}

fn page() -> Vec<u8> {
    bytes(include_str!("fixtures/row-drag.txt").lines().next().unwrap())
}

#[test]
fn a_list_that_changes_during_a_drag_keeps_the_page() {
    let bytes = page();
    let cases: [(&[&str], &[&str], &str); 3] = [
        (&["#8a5bd1", "#2ba5a5"], &["8a5bd1", "2ba5a5"], ""),
        (&["#8a5bd1"], &["8a5bd1"], ""),
        (
            &["#8a5bd1", "#2ba5a5", "#a54f7b", "#d94a4a"],
            &["2ba5a5", "a54f7b", "8a5bd1", "d94a4a"],
            "held 0>2 ",
        ),
    ];
    for (rows, order, log) in cases {
        let mut list = Dragged::open(&bytes, 300., 300.);
        list.hold(200., 26.);
        list.show(rows);
        list.drag(200., 94.);
        list.wait(0.3);
        list.release(200., 94.);
        assert_eq!((list.held(), &*list.host.log), (places(order), log), "{rows:?}");
        let mut list = Dragged::open(&bytes, 300., 300.);
        list.hold(200., 26.);
        list.drag(200., 94.);
        list.show(rows);
        list.drag(200., 60.);
        list.release(200., 60.);
        let order: Vec<_> = rows.iter().map(|row| &row[1..]).collect();
        assert_eq!((list.held(), &*list.host.log), (places(&order), ""), "{rows:?} after a move");
    }
}

#[test]
fn escape_and_a_lost_release_put_a_dragged_row_back() {
    let bytes = page();
    let away = Input::Hover { point: Point { x: 200., y: 94. }, leave_local: None, content_changed: false };
    for end in [Input::Key("escape"), away] {
        let mut list = Dragged::open(&bytes, 300., 300.);
        let still = list.held();
        list.hold(200., 26.);
        list.drag(200., 94.);
        list.wait(0.3);
        assert_ne!(list.held(), still);
        list.hear(end);
        assert_eq!(list.held(), still);
        list.release(200., 94.);
        assert_eq!((list.held(), &*list.host.log), (still, ""));
    }
}

#[test]
fn a_dragged_row_of_a_long_list_outlives_a_scroll() {
    let bytes = bytes(include_str!("fixtures/row-drag-lazy.txt").trim());
    let mut list = Dragged::open(&bytes, 200., 220.);
    list.hold(50., 20.);
    list.drag(50., 60.);
    for _ in 0..8 {
        list.hear(Input::Wheel {
            point: Point { x: 50., y: 60. },
            dx: 0.,
            dy: -100.,
            phase: Phase::None,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: false,
        });
        list.wait(0.1);
    }
    list.release(50., 60.);
    assert_eq!(list.host.log, "0>1");
}

#[test]
fn a_press_reaches_a_row_as_in_swift() {
    let bytes = bytes(include_str!("fixtures/row-drag-cover.txt").trim());
    let mut list = Dragged::open(&bytes, 200., 420.);
    let commands = |list: &Dragged<'_>| list.page.snapshot().unwrap().display.drawing().map(|scene| scene.commands.clone());
    let still = commands(&list);
    for (place, log) in ["empty 0>1", "through 0>1", "", "", ""].into_iter().enumerate() {
        let y = 80. * place as f64 + 20.;
        "none".clone_into(&mut list.host.log);
        list.hear(Input::ClickPress { point: Point { x: 50., y }, clicks: 1 });
        for _ in 0..4 {
            list.wait(0.1);
            assert!(!log.is_empty() || commands(&list) == still, "{place}");
        }
        list.drag(50., y + 40.);
        assert_eq!(commands(&list) == still, log.is_empty(), "{place}");
        list.release(50., y + 40.);
        assert_eq!(list.host.log, if log.is_empty() { "none" } else { log });
        list = Dragged::open(&bytes, 200., 420.);
    }
}

#[test]
fn a_row_dragged_past_the_edge_shows_the_scroll_bar() {
    let bytes = bytes(include_str!("fixtures/row-drag-lazy.txt").trim());
    let mut list = Dragged::open(&bytes, 200., 220.);
    list.hold(50., 180.);
    for (y, wait, shows) in [(190., 0., false), (210., 0., true), (190., 0., true), (190., 0.5, true), (191., 1., false)] {
        list.wait(wait);
        list.drag(50., y);
        let snapshot = list.page.snapshot().unwrap();
        let is_bar = |step| matches!(step, Step::Fill { shell, .. } if shell.frame.width == 3.);
        assert_eq!(snapshot.display.drawing().unwrap().commands.iter().any(|c| is_bar(c.step)), shows, "{y}");
    }
}

#[test]
fn moved_rows_do_not_fade_while_a_row_is_held() {
    let bytes = bytes(include_str!("fixtures/row-drag-lazy.txt").trim());
    let ops = [ListOp::Move { key: Given::Text("u"), to: 1, from: Some(20) }];
    let moved = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
    let drawn = |is_held: bool, fades: bool| {
        let mut list = Dragged::open(&bytes, 200., 220.);
        list.page.follow_row_moves(fades, None);
        if is_held {
            list.hear(Input::ClickPress { point: Point { x: 50., y: 20. }, clicks: 1 });
        }
        list.page.step(std::slice::from_ref(&moved), &[], list.surface, &mut list.host).unwrap();
        list.wait(0.1);
        list.page.snapshot().unwrap().display.drawing().unwrap().commands.clone()
    };
    assert_ne!(drawn(false, true), drawn(false, false));
    assert_eq!(drawn(true, true), drawn(true, false));
}

#[test]
fn rows_dragged_to_a_new_place_match_swift() {
    let mut lines = include_str!("fixtures/row-drag.txt").lines();
    let bytes = bytes(lines.next().unwrap());
    for line in lines {
        let [look, rtl, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let mut surface = Surface {
            viewport: Size {
                width: 300.,
                height: 300.,
            },
            now: 1.,
            right_to_left: rtl == "true",
            reduces_motion: look == "calm",
            ..Default::default()
        };
        let mut host = Host::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        for (index, (step, expected)) in steps.split(';').zip(expected.split(';')).enumerate() {
            let words: Vec<_> = step.split(' ').collect();
            let n = |i: usize| words[i].parse::<f64>().unwrap();
            surface.now += if words[0] == "wait" { n(1) } else { 0.016 };
            page.step(&[], &[], surface, &mut host).unwrap();
            let point = || Point { x: n(1), y: n(2) };
            let event = match words[0] {
                "press" => Some(Input::ClickPress {
                    point: point(),
                    clicks: 1,
                }),
                "drag" => Some(Input::MovePress {
                    point: point(),
                    threshold: 4.,
                }),
                "release" => Some(Input::Release {
                    point: point(),
                    window_local: None,
                    cancelled: false,
                }),
                "cancel" => Some(Input::CancelPress),
                _ => None,
            };
            if let Some(event) = event {
                let input = TimedInput {
                    time: surface.now,
                    event,
                };
                let tap = |_, _, _| Tap::default();
                page.step_inputs(&[], &[input], surface, &mut host, tap)
                    .unwrap();
            }
            let place = format!("{look}, rtl {rtl}, {steps}, step {index} {step}");
            let (parts, log) = expected.rsplit_once(',').unwrap();
            assert_eq!(host.log, log, "{place}");
            let expected: Vec<Part> = parts
                .split(',')
                .map(|part| {
                    let words: Vec<_> = part.split(' ').collect();
                    let frame = [2, 3, 4, 5].map(|i| words[i].parse().unwrap());
                    let name = if words[0] == "row" { "row" } else { "fill" };
                    (format!("{name} {}", words[1]), frame)
                })
                .collect();
            let expected = in_window(expected);
            let found = shown(&page);
            let near = |a: &Part, b: &Part| {
                a.0 == b.0 && a.1.iter().zip(b.1).all(|(a, b)| (a - b).abs() < 1e-6)
            };
            assert!(
                found.len() == expected.len()
                    && found.iter().zip(&expected).all(|(a, b)| near(a, b)),
                "{place}:\n{found:?}\nnot\n{expected:?}"
            );
        }
    }
}
