use crate::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input, TimedInput},
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::Trust,
    page::{Page, Surface},
    session::{Event, Input as Argument},
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn positions(page: &Page<'_>) -> Vec<f64> {
    let s = page.snapshot().unwrap();
    let tree = &s.layout.layout.tree;
    (0..s.session.instances().len())
        .filter_map(|i| {
            let e = s.layout.element(i)?;
            let offset = tree.offset(e);
            match tree.n(e).kind {
                Kind::Scroll => Some(offset.y),
                Kind::HScroll => Some(offset.x),
                _ => None,
            }
        })
        .collect()
}

fn input(words: &[&str], right_to_left: bool, by_window: bool) -> Vec<Input<'static>> {
    let n = |i: usize| words[i].parse::<f64>().unwrap();
    let event = |point, dx, dy, phase, momentum, precise| Input::Wheel {
        point,
        dx,
        dy,
        phase,
        momentum,
        precise,
        modifiers: 0,
        inverted: true,
    };
    let wheel = |point, dx, dy, phase, precise| event(point, dx, dy, phase, Phase::None, precise);
    let glide = |point, dx, dy| event(point, dx, dy, Phase::None, Phase::Changed, true);
    if words[0] == "lift" {
        return vec![wheel(Point::default(), 0., 0., Phase::Ended, true)];
    }
    if words[0] == "cancel" {
        return vec![Input::CancelScroll];
    }
    let across = if right_to_left {
        3. - n(1) % 4.
    } else {
        n(1) % 4.
    };
    let point = Point {
        x: across * 100. + n(2),
        y: if n(1) < 4. { 0. } else { 150. } + n(3),
    };
    let hover = Input::Hover {
        point,
        leave_local: None,
        content_changed: false,
    };
    if by_window && matches!(words[0], "pull" | "turn") {
        return vec![wheel(point, n(4), n(5), Phase::None, true)];
    }
    if words[0] == "turn" {
        return vec![hover, wheel(point, n(4), n(5), Phase::Changed, true)];
    }
    vec![match words[0] {
        "pull" => wheel(point, n(4), n(5), Phase::Changed, true),
        "glide" => glide(point, n(4), n(5)),
        "end" => wheel(point, n(4), n(5), Phase::Ended, true),
        "notch" => wheel(point, 0., n(4), Phase::None, false),
        _ => hover,
    }]
}

pub(super) fn answer(recorded: &str) -> &str {
    match recorded.split_once(" or on Linux and Windows ") {
        Some((_, desktop)) if cfg!(any(target_os = "linux", target_os = "windows")) => desktop,
        Some((mac, _)) => mac,
        None => recorded,
    }
}

#[test]
fn pulls_past_the_end_of_a_list_match_swift() {
    let mut lines = include_str!("../../tests/fixtures/scroll-edge.txt").lines();
    let code = lines.next().unwrap();
    let bytes: Vec<_> = (0..code.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap())
        .collect();
    for line in lines {
        play(&bytes, line, false);
        let steps = line.split('|').nth(1).unwrap();
        if steps
            .split([';', ' '])
            .all(|word| !["move", "lift", "end", "glide", "cancel"].contains(&word))
        {
            play(&bytes, line, true);
        }
    }
}

fn play(bytes: &[u8], line: &str, by_window: bool) {
    let [rtl, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
        panic!("{line}");
    };
    let mut surface = Surface {
        viewport: Size {
            width: 400.,
            height: 300.,
        },
        now: 1.,
        right_to_left: rtl == "true",
        ..Default::default()
    };
    let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    for (index, (step, expected)) in steps.split(';').zip(answer(expected).split(';')).enumerate() {
        surface.now += 0.016;
        let words: Vec<_> = step.split(' ').collect();
        page.step(&[], &[], surface, &mut Host).unwrap();
        match words[0] {
            "wait" => surface.now += words[1].parse::<f64>().unwrap(),
            "calm" => surface.reduces_motion = words[1] == "true",
            _ => (),
        }
        if words[0] == "grow" {
            let more = Argument::Int(words[1].parse().unwrap());
            page.step(&[Event::Handler("grow", &[more])], &[], surface, &mut Host)
                .unwrap();
        } else if matches!(words[0], "wait" | "calm") {
            page.step(&[], &[], surface, &mut Host).unwrap();
        } else {
            let events: Vec<_> = input(&words, surface.right_to_left, by_window)
                .into_iter()
                .map(|event| TimedInput {
                    time: surface.now,
                    event,
                })
                .collect();
            let tap = |_, _, _| Tap::default();
            page.step_inputs(&[], &events, surface, &mut Host, tap)
                .unwrap();
        }
        let expected: Vec<f64> = expected.split(' ').map(|n| n.parse().unwrap()).collect();
        let shown = positions(&page);
        assert!(
            shown.len() == expected.len()
                && shown
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| (a - b).abs() < 1e-6),
            "window {by_window}, rtl {rtl}, {steps}, step {index} {step}: {shown:?}, not {expected:?}"
        );
    }
    for _ in 0..3 {
        surface.now += 3.;
        page.step(&[], &[], surface, &mut Host).unwrap();
    }
    assert!(!page.snapshot().unwrap().moves_on, "{steps}");
}
