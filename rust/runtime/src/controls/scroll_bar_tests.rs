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

fn shown(page: &Page<'_>) -> String {
    let s = page.snapshot().unwrap();
    let log = s
        .session
        .values()
        .text(s.session.state()[0])
        .unwrap()
        .to_string();
    let tree = &s.layout.layout.tree;
    let offsets: Vec<_> = (0..s.session.instances().len())
        .filter_map(|i| {
            let e = s.layout.element(i)?;
            let offset = tree.offset(e);
            match tree.n(e).kind {
                Kind::Scroll => Some(format!("{:?}", offset.y)),
                Kind::HScroll => Some(format!("{:?}", offset.x)),
                _ => None,
            }
        })
        .collect();
    format!("{},{}", log.trim(), offsets.join(" "))
}

#[test]
fn scroll_bar_presses_and_drags_match_swift() {
    let mut lines = include_str!("../../tests/fixtures/scroll-bar.txt").lines();
    let code = lines.next().unwrap();
    let bytes: Vec<_> = (0..code.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap())
        .collect();
    for line in lines {
        let [rtl, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let right_to_left = rtl == "true";
        let mut surface = Surface {
            viewport: Size {
                width: 400.,
                height: 450.,
            },
            now: 1.,
            right_to_left,
            ..Default::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
        let expected = expected
            .split_once(" or at 1x ")
            .map_or(expected, |(raw, _)| raw);
        let expected = super::edge_tests::answer(expected);
        assert_eq!(
            steps.split(';').count(),
            expected.split(';').count(),
            "{line}"
        );
        for (step, expected) in steps.split(';').zip(expected.split(';')) {
            surface.now += 0.016;
            let words: Vec<_> = step.split(' ').collect();
            if words[0] == "wait" {
                surface.now += words[1].parse::<f64>().unwrap();
                page.step(&[], &[], surface, &mut Host).unwrap();
            } else if words[0] == "busy" {
                let event = Event::Handler("work", &[Argument::Bool(words[1] == "true")]);
                page.step(&[event], &[], surface, &mut Host).unwrap();
            } else if words[0] == "grow" {
                let event = Event::Handler("grow", &[Argument::Int(words[1].parse().unwrap())]);
                page.step(&[event], &[], surface, &mut Host).unwrap();
            } else {
                let n = |i: usize| words[i].parse::<f64>().unwrap();
                let across = if right_to_left {
                    3. - n(1) % 4.
                } else {
                    n(1) % 4.
                };
                let point = Point {
                    x: across * 100. + n(2),
                    y: (n(1) / 4.).floor() * 150. + n(3),
                };
                let wheel = |phase, dx: f64, dy| Input::Wheel {
                    point,
                    dx: if right_to_left { -dx } else { dx },
                    dy,
                    phase,
                    momentum: Phase::None,
                    precise: true,
                    modifiers: 0,
                    inverted: true,
                };
                page.step(&[], &[], surface, &mut Host).unwrap();
                let events = match words[0] {
                    "swipe" => vec![wheel(Phase::Changed, -20., 0.)],
                    "lift" => vec![wheel(Phase::Ended, 0., 0.)],
                    "end" => vec![wheel(Phase::Ended, 0., n(4))],
                    "pull" => vec![wheel(Phase::Changed, 0., n(4))],
                    "press" => vec![
                        Input::PressHandlerBegin {
                            point,
                            replacing: true,
                        },
                        Input::ClickPress { point, clicks: 1 },
                        Input::DragBegin { point },
                    ],
                    "drag" => vec![
                        Input::MovePress {
                            point,
                            threshold: 3.,
                        },
                        Input::DragMove {
                            point,
                            threshold: 3.,
                            modifiers: 0,
                        },
                    ],
                    _ => vec![
                        Input::PressHandlerEnd { point: Some(point) },
                        Input::DragEnd {
                            point,
                            threshold: 3.,
                            modifiers: 0,
                        },
                        Input::Release {
                            point,
                            window_local: Some(point),
                            cancelled: false,
                        },
                    ],
                };
                let events: Vec<_> = events
                    .into_iter()
                    .map(|event| TimedInput {
                        time: surface.now,
                        event,
                    })
                    .collect();
                let tap = |_, _, _| Tap {
                    local: point,
                    window: point,
                    modifiers: 0,
                };
                page.step_inputs(&[], &events, surface, &mut Host, tap)
                    .unwrap();
            }
            assert_eq!(shown(&page), expected, "rtl {rtl}, {steps}, after {step}");
        }
    }
}
