#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        wheel::Phase,
    },
    display::{Affine, Command, Effect, Grid, Op, RowSlide, Step},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input, ListOp},
};

use loom_motion::element_transition::Pose;
use std::collections::HashMap;

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }

    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }
}

const RECORDED: &str = include_str!("fixtures/row-fades.txt");
const BACKDROP: &str = "2481cc";

type Fields = [(&'static str, Input<'static>); 5];
const PAPER: [f64; 4] = [239. / 255., 239. / 255., 243. / 255., 1.];

type Part = (String, [f64; 5]);

fn row(k: i64) -> Fields {
    let ink = |n: i64| {
        let text = format!("#{:02x}{:02x}{:02x}", 16 + n, k + 16, 200 - k);
        Input::Text(Box::leak(text.into_boxed_str()))
    };
    [("a", ink(0)), ("b", ink(64)), ("c", ink(128)), ("h", Input::Int(28 + k * 7 % 20)), ("k", Input::Int(k))]
}

fn shown(page: &Page<'_>) -> Vec<Part> {
    let snapshot = page.snapshot().unwrap();
    let scene = snapshot.display.drawing().unwrap();
    let mut parts = Vec::new();
    let mut groups = vec![(usize::MAX, Affine::moved(0., 0.), 1.)];
    for (at, command) in scene.commands.iter().enumerate() {
        while groups.last().unwrap().0 <= at {
            groups.pop();
        }
        let (_, turn, opacity) = *groups.last().unwrap();
        let (frame, color) = match command.step {
            Step::Group { effect, end } => {
                let (turn, opacity) = match effect {
                    Effect::Transform(own) => (own.then(turn), opacity),
                    Effect::Opacity(own) => (turn, opacity * own),
                    _ => (turn, opacity),
                };
                groups.push((end as usize, turn, opacity));
                continue;
            }
            Step::Fill { shell, color } => (shell.frame, color),
            Step::Content(Op::Fill { frame, color, .. }) => (frame, color),
            _ => continue,
        };
        let frame = turn.bounds(frame);
        parts.push((hex(color), [frame.x, frame.y, frame.width, frame.height, color[3] * opacity]));
    }
    parts.retain(|(name, [x, y, w, h, a])| name != "000000" && name != BACKDROP && *a > 0.001 && *x < 200. && x + w > 0. && *y < 200. && y + h > 0.);
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    parts
}

fn parts(text: &str) -> Vec<Part> {
    let parts = text.split(',').filter(|part| !part.is_empty()).map(|part| {
        let (name, numbers) = part.split_once(' ').unwrap();
        let numbers: Vec<f64> = numbers.split(' ').map(|word| word.parse().unwrap()).collect();
        (name.to_owned(), numbers.try_into().unwrap())
    });
    parts.collect()
}

fn play(page: &mut Page<'_>, step: &str, surface: &mut Surface) {
    let mut added = Vec::new();
    let words: Vec<Vec<&str>> = step.split(',').map(|word| word.split(' ').collect()).collect();
    let n = |word: &str| word.parse::<i64>().unwrap();
    for word in words.iter().filter(|word| word[0] == "insert") {
        added.push(row(n(word[2])));
    }
    let mut fresh = added.iter();
    let mut ops = Vec::new();
    match words[0][0] {
        "wait" => surface.now += words[0][1].parse::<f64>().unwrap(),
        "scroll" => {
            let by = n(words[0][1]) as f64;
            let event = Touch::Wheel {
                point: Point { x: 100., y: 30. },
                dx: 0.,
                dy: -by,
                phase: Phase::None,
                momentum: Phase::None,
                precise: true,
                modifiers: 0,
                inverted: false,
            };
            let input = TimedInput { time: surface.now, event };
            page.step_inputs(&[], &[input], *surface, &mut Host, |_, _, _| Tap::default()).unwrap();
        }
        _ => {
            for word in &words {
                ops.push(match word[0] {
                    "insert" => ListOp::Insert { at: n(word[1]), record: Input::Record(fresh.next().unwrap()) },
                    "move" => ListOp::Move { key: Input::Int(n(word[1])), to: n(word[2]), from: None },
                    _ => ListOp::Remove { key: Input::Int(n(word[1])), at: None },
                });
            }
        }
    }
    let event = Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops };
    page.step(if ops.is_empty() { &[] } else { std::slice::from_ref(&event) }, &[], *surface, &mut Host).unwrap();
}

fn open<'a>(bytes: &'a [u8], look: &str, surface: Surface) -> Page<'a> {
    let rows: Vec<_> = (1..=40).map(row).collect();
    let rows: Vec<_> = rows.iter().map(|row| Input::Record(row)).collect();
    let mut page = Page::open_bytes(bytes, Trust::App, &[(SlotId(0), Input::List(&rows))], &[], surface, &mut Host).unwrap();
    page.follow_row_moves(matches!(look, "fades" | "both"), matches!(look, "lifts" | "both").then_some("accent"));
    page
}

fn surface(rtl: bool, scale: f64) -> Surface {
    Surface {
        viewport: Size { width: 200., height: 200. },
        now: 1.,
        right_to_left: rtl,
        grid: Grid { backing: scale, factor: 1. },
        ..Default::default()
    }
}

fn code(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn page(name: &str) -> Vec<u8> {
    let start = format!("page {name} ");
    code(RECORDED.lines().find_map(|line| line.strip_prefix(start.as_str())).unwrap())
}

fn plays(kind: &str) -> Vec<[&'static str; 6]> {
    let start = format!("{kind}|");
    let lines = RECORDED.lines().filter_map(|line| line.strip_prefix(start.as_str()));
    lines.map(|line| line.split('|').collect::<Vec<_>>().try_into().unwrap()).collect()
}

fn at_leaving_row(row: &Part, before: &[Part], gone: &[[f64; 5]]) -> bool {
    let same = |old: &[f64; 5]| old.iter().zip(row.1).all(|(a, b)| (a - b).abs() < 0.0011);
    !before.iter().any(|old| old.0 == row.0) && gone.iter().any(same)
}

#[test]
fn moved_rows_stand_where_swift_draws_them() {
    let (mut wrong, mut reuses) = (Vec::new(), 0);
    for [name, look, rtl, scale, steps, expected] in plays("rows") {
        let bytes = page(name);
        let mut surface = surface(rtl == "true", scale.parse().unwrap());
        let mut page = open(&bytes, look, surface);
        let (mut before, mut reused) = (shown(&page), Vec::new());
        for (at, (step, expected)) in steps.split(';').zip(expected.split(';')).enumerate() {
            play(&mut page, step, &mut surface);
            let mut found = shown(&page);
            found.retain(|part| part.0.starts_with('9'));
            let mut expected = parts(expected);
            let gone = before.iter().filter(|old| !found.iter().any(|row| row.0 == old.0));
            let gone: Vec<_> = gone.map(|old| old.1).collect();
            reused.extend(expected.iter().filter(|row| at_leaving_row(row, &before, &gone)).map(|row| row.0.clone()));
            reuses += usize::from(expected.iter().any(|row| reused.contains(&row.0)) && look == "plain");
            assert!(look == "plain" || reused.is_empty());
            expected.retain(|row| !reused.contains(&row.0) || found.iter().any(|own| own.0 == row.0));
            before.clone_from(&found);
            let near = |(a, b): (&Part, &Part)| a.0 == b.0 && a.1.iter().zip(b.1).all(|(a, b)| (a - b).abs() < 0.0011);
            if found.len() != expected.len() || !found.iter().zip(&expected).all(near) {
                wrong.push(format!("{name} {look} rtl {rtl} x{scale} {steps}, step {at}\n  swift {expected:?}\n  rust  {found:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} differ\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(reuses, 28);
}

#[derive(Clone)]
struct Kept {
    commands: Vec<Command>,
    entered: Option<Pose>,
    opacity: f64,
}

struct Paint<'a> {
    commands: &'a [Command],
    ghosts: Vec<(usize, &'a [Command], Affine, f64)>,
    near_edge: bool,
    fades_parts: bool,
}

fn over([r, g, b, a]: [f64; 4], under: [f64; 4]) -> [f64; 4] {
    [r + under[0] * (1. - a), g + under[1] * (1. - a), b + under[2] * (1. - a), a + under[3] * (1. - a)]
}

fn faded(color: [f64; 4], by: f64) -> [f64; 4] {
    color.map(|v| v * by)
}

fn is_inserted(row: &[Command]) -> bool {
    let fill = row.iter().find_map(|command| match command.step {
        Step::Fill { color, .. } => Some(color),
        _ => None,
    });
    fill.is_none_or(|color| hex(color)[2..4] == hex([0., 66. / 255., 0., 1.])[2..4])
}

impl Paint<'_> {
    fn covers(&mut self, f: Frame, [x, y]: [f64; 2]) -> bool {
        let (right, bottom) = (f.x + f.width, f.y + f.height);
        let inside = |by: f64| x > f.x - by && x < right + by && y > f.y - by && y < bottom + by;
        self.near_edge |= inside(1.) && !inside(-1.);
        inside(0.)
    }

    fn color(&mut self, range: std::ops::Range<usize>, at: [f64; 2], alpha: f64, mut under: [f64; 4]) -> [f64; 4] {
        let mut next = range.start;
        while next < range.end {
            let here = next;
            for ghost in 0..self.ghosts.len() {
                let (before, commands, by, opacity) = self.ghosts[ghost];
                if before == here {
                    let mut own = Paint { commands, ghosts: Vec::new(), near_edge: false, fades_parts: self.fades_parts };
                    let color = own.color(0..commands.len(), back(by, at), 1., [0.; 4]);
                    self.near_edge |= own.near_edge;
                    under = over(faded(color, opacity), under);
                }
            }
            next += 1;
            let mut fill = |paint: &mut Self, frame, [r, g, b, a]: [f64; 4]| {
                let a = a * alpha;
                if paint.covers(frame, at) {
                    under = over([r * a, g * a, b * a, a], under);
                }
            };
            match self.commands[here].step {
                Step::Fill { shell, color } => fill(self, shell.frame, color),
                Step::Content(Op::Fill { frame, color, .. }) => fill(self, frame, color),
                Step::Group { effect, end } => {
                    next = end as usize;
                    under = match effect {
                        Effect::Transform(by) => self.color(here + 1..next, back(by, at), alpha, under),
                        Effect::Opacity(by) if self.fades_parts && !is_inserted(&self.commands[here + 1..next]) => {
                            self.color(here + 1..next, at, by * alpha, under)
                        }
                        Effect::Opacity(by) => over(faded(self.color(here + 1..next, at, 1., [0.; 4]), by * alpha), under),
                        Effect::Clip(shell) if !self.covers(shell.frame, at) => under,
                        _ => self.color(here + 1..next, at, alpha, under),
                    };
                }
                _ => {}
            }
        }
        under
    }
}

fn back(by: Affine, [x, y]: [f64; 2]) -> [f64; 2] {
    let start = by.bounds(Frame::default());
    [(x - start.x) / by.a, (y - start.y) / by.d]
}

fn hex(color: [f64; 4]) -> String {
    color[..3].iter().map(|v| format!("{:02x}", (v * 255.).round() as u8)).collect()
}

fn backdrops(page: &Page<'_>) -> Vec<Frame> {
    let snapshot = page.snapshot().unwrap();
    let commands = &snapshot.display.drawing().unwrap().commands;
    let backdrops = commands.iter().filter_map(|command| match command.step {
        Step::Fill { shell, color } if hex(color) == BACKDROP => Some(shell.frame),
        _ => None,
    });
    backdrops.collect()
}

fn colors(text: &str) -> Vec<[u8; 3]> {
    let runs = text.split(' ').map(|run| run.split_once(':').unwrap());
    runs.flat_map(|(count, color)| vec![code(color).try_into().unwrap(); count.parse().unwrap_or(1)]).collect()
}

fn keep(page: &Page<'_>) -> HashMap<u64, Kept> {
    let snapshot = page.snapshot().unwrap();
    let scene = snapshot.display.drawing().unwrap();
    let kept = scene.exits.sources.iter().map(|source| {
        let mut commands = scene.commands[source.start..source.end].to_vec();
        for command in &mut commands {
            if let Step::Group { end, .. } = &mut command.step {
                *end -= source.start as u32;
            }
        }
        (source.id, Kept { commands, entered: source.entered, opacity: 0. })
    });
    kept.collect()
}

#[test]
fn moved_rows_look_as_swift_draws_them() {
    let (mut wrong, mut points, mut faded_by_part) = (Vec::new(), 0, 0);
    for [name, look, _, _, steps, expected] in plays("picture") {
        let bytes = page(name);
        let mut surface = surface(false, 1.);
        let mut page = open(&bytes, look, surface);
        let mut leaving = HashMap::<u64, Kept>::new();
        let mut last = keep(&page);
        let mut done = String::new();
        for (step, expected) in steps.split(';').zip(expected.split(';')) {
            play(&mut page, step, &mut surface);
            done = format!("{done};{step}");
            {
                let snapshot = page.snapshot().unwrap();
                let scene = snapshot.display.drawing().unwrap();
                for sample in &scene.exits.samples {
                    if leaving.get(&sample.id).is_none_or(|known| known.opacity < sample.pose.opacity) {
                        leaving.insert(sample.id, last[&sample.id].clone());
                    }
                    leaving.get_mut(&sample.id).unwrap().opacity = sample.pose.opacity;
                }
                let ghosts = scene.exits.samples.iter().map(|sample| {
                    let kept = &leaving[&sample.id];
                    let (pose, by) = sample.since(kept.entered);
                    (sample.before.unwrap_or(usize::MAX), &kept.commands[..], by, pose.opacity)
                });
                let ghosts: Vec<_> = ghosts.collect();
                let mut different = Vec::new();
                for (at, expected) in colors(expected).iter().enumerate() {
                    let mut point = [[4, 62, 110, 190][at / 40] as f64 + 0.5, (at % 40 * 5 + 3) as f64 + 0.5];
                    if name == "across" {
                        point.reverse();
                    }
                    let painted = |fades_parts| {
                        let mut paint = Paint { commands: &scene.commands, ghosts: ghosts.clone(), near_edge: false, fades_parts };
                        let color = paint.color(0..scene.commands.len(), point, 1., PAPER);
                        (!paint.near_edge).then(|| [0, 1, 2].map(|at| (color[at] * 255.).round() as i32))
                    };
                    let Some(color) = painted(false) else { continue };
                    points += 1;
                    let fits = |color: [i32; 3]| color.iter().zip(expected).all(|(a, b)| (a - i32::from(*b)).abs() <= 3);
                    if fits(color) {
                        continue;
                    }
                    if painted(true).is_some_and(fits) {
                        faded_by_part += 1;
                    } else {
                        different.push(format!("{point:?} swift {expected:?} rust {color:?}"));
                    }
                }
                if !different.is_empty() {
                    let some = different.len().min(4);
                    wrong.push(format!("{name} {look} {done}: {} points\n  {}", different.len(), different[..some].join("\n  ")));
                }
            }
            last = keep(&page);
        }
    }
    assert!(wrong.is_empty(), "{} pictures differ, {points} points, {faded_by_part} fade by part\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(faded_by_part, 88);
}

#[test]
fn only_a_row_that_a_move_brings_in_has_a_backdrop() {
    let bytes = page("list");
    let grids = [(1., 1.), (1.25, 1.), (1.5, 1.), (1., 1.25), (1., 1.5), (1., 2.)];
    let shown = grids.map(|(factor, backing)| {
        let mut surface = surface(false, 1.);
        surface.grid = Grid { factor, backing };
        let mut page = open(&bytes, "both", surface);
        let steps = ["move 20 0", "wait 0.05", "wait 0.05", "move 21 0", "wait 0.05", "wait 0.05", "wait 0.05", "wait 1"];
        steps.map(|step| {
            play(&mut page, step, &mut surface);
            backdrops(&page).iter().map(|f| [f.y, f.height]).collect::<Vec<_>>()
        })
    });
    let (one, two) = (vec![[24., 28.]], vec![[24., 35.], [59., 28.]]);
    let expected = [&one, &one, &one, &two, &two, &two, &two, &Vec::new()].map(Vec::clone);
    assert_eq!(shown, grids.map(|_| expected.clone()));
    let drawn = |look: &str, steps: &[&str], (factor, backing): (f64, f64)| {
        let mut surface = surface(false, 1.);
        surface.grid = Grid { factor, backing };
        let mut page = open(&bytes, look, surface);
        steps.iter().map(|step| {
            play(&mut page, step, &mut surface);
            (page.snapshot().unwrap().display.drawing().unwrap().commands.clone(), backdrops(&page))
        }).collect::<Vec<_>>()
    };
    let inserted = ["insert 0 50", "wait 0.05", "wait 0.1"];
    for grid in grids {
        assert_eq!(drawn("both", &inserted, grid), drawn("plain", &inserted, grid));
        let moved = drawn("fades", &["move 20 0", "wait 0.05", "wait 0.1"], grid);
        assert!(moved.iter().all(|step| step.1.is_empty()));
    }
}

fn seen(bytes: &[u8], look: (bool, Option<&str>), steps: &[&str]) -> Vec<(Vec<Command>, Vec<String>)> {
    let mut surface = surface(false, 1.);
    let mut page = open(bytes, "plain", surface);
    page.follow_row_moves(look.0, look.1);
    page.step(&[], &[], surface, &mut Host).unwrap();
    let drawn = steps.iter().map(|step| {
        play(&mut page, step, &mut surface);
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let leaving = scene.exits.samples.iter().map(|sample| {
            let (pose, by) = sample.since(None);
            format!("{} {:?} {:?} {by:?} {}", sample.id, sample.before, sample.scope, pose.opacity)
        });
        (scene.commands.clone(), leaving.collect())
    });
    drawn.collect()
}

#[test]
fn a_row_that_a_move_takes_away_fades_whatever_its_own_transition_is() {
    let own = include_str!("fixtures/row-exits.txt");
    let steps = ["move 1 25", "wait 0.05", "wait 0.1", "wait 0.1", "wait 1"];
    let expected = seen(&page("list"), (true, None), &steps);
    assert_eq!(expected.iter().map(|step| step.1.len()).collect::<Vec<_>>(), [1, 1, 1, 1, 0]);
    for name in ["none", "below", "lift"] {
        let start = format!("page {name} ");
        let bytes = code(own.lines().find_map(|line| line.strip_prefix(start.as_str())).unwrap());
        assert_eq!(seen(&bytes, (true, None), &steps), expected, "{name}");
        let removed = seen(&bytes, (true, None), &["remove 1"]);
        assert_eq!(removed[0].1.is_empty(), name == "none");
    }
}

#[test]
fn a_backdrop_that_is_no_color_lifts_nothing() {
    let steps = ["move 20 0", "wait 0.05", "wait 0.1", "move 1 5", "wait 0.05"];
    for fades in [false, true] {
        let plain = seen(&page("list"), (fades, None), &steps);
        assert_eq!(seen(&page("list"), (fades, Some("no such color")), &steps), plain);
        assert_ne!(seen(&page("list"), (fades, Some("accent")), &steps), plain);
    }
}

fn leaving(page: &Page<'_>) -> Vec<(u64, f64)> {
    let snapshot = page.snapshot().unwrap();
    snapshot.display.drawing().unwrap().exits.samples.iter().map(|sample| (sample.id, sample.pose.opacity)).collect()
}

fn slide_a_row(page: &mut Page<'_>, start: f64) {
    let id = {
        let snapshot = page.snapshot().unwrap();
        let commands = &snapshot.display.drawing().unwrap().commands;
        let row = commands.iter().find(|command| matches!(command.step, Step::Fill { .. })).unwrap();
        snapshot.session.instances()[row.instance as usize].identity
    };
    let curve = loom_motion::Curve::named("linear", 1., 0.);
    page.slide_rows([(id, RowSlide { offset: Some([0., 20.]), fades: false, height: None, start, curve })]);
}

#[test]
fn a_leaving_row_stays_when_the_page_is_drawn_twice_at_one_time() {
    let bytes = page("list");
    let mut surface = surface(false, 1.);
    let mut page = open(&bytes, "fades", surface);
    play(&mut page, "wait 1", &mut surface);
    play(&mut page, "move 1 25", &mut surface);
    let first = leaving(&page);
    assert!(!first.is_empty());
    for _ in 0..2 {
        slide_a_row(&mut page, surface.now);
        play(&mut page, "wait 0", &mut surface);
        assert_eq!(leaving(&page), first);
    }
    play(&mut page, "wait 0.1", &mut surface);
    assert_eq!(leaving(&page).len(), first.len());
}

#[test]
fn a_removed_row_fades_also_with_reduced_motion() {
    let bytes = page("list");
    for calm in [false, true] {
        let mut surface = Surface { reduces_motion: calm, ..surface(false, 1.) };
        let mut page = open(&bytes, "plain", surface);
        play(&mut page, "wait 1", &mut surface);
        let id = page.snapshot().unwrap().session.instances().iter().find(|row| row.row_key == Some(Value::Int(3))).unwrap().identity;
        let faded = |page: &Page<'_>| leaving(page).into_iter().find(|leaving| leaving.0 == id.0).map(|leaving| leaving.1);
        page.watch_leaving_row(id);
        play(&mut page, "wait 0", &mut surface);
        assert_eq!(faded(&page), None);
        page.fade_leaving_row(id, [0., 60.], surface.now, 0.4);
        play(&mut page, "remove 3", &mut surface);
        play(&mut page, "wait 0.1", &mut surface);
        assert!(faded(&page).is_some_and(|opacity| opacity > 0. && opacity < 1.), "calm {calm}");
        play(&mut page, "wait 0.4", &mut surface);
        assert_eq!(faded(&page), None);
    }
}
