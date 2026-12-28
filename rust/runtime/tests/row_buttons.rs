use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input, TimedInput},
        wheel::Phase,
    },
    display::{Affine, Effect, Rgba, Step},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, Trust},
    page::{Page, Surface},
};
use std::collections::HashMap;

struct Host(HashMap<String, Size>);

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }

    fn line_size(&mut self, text: &str, size: f32, _: f32, _: Option<f64>) -> Option<Size> {
        self.0
            .get(&format!("{}/{size}", text.trim().replace(' ', "_")))
            .copied()
    }

    fn image(&mut self, name: &str) -> Size {
        self.icon_size(name).unwrap_or_default()
    }

    fn icon_size(&mut self, name: &str) -> Option<Size> {
        (name != "missing").then_some(Size {
            width: 24.,
            height: 24.,
        })
    }
}

struct Part {
    kind: String,
    numbers: Vec<f64>,
    color: Rgba,
}

fn part(kind: &str, f: Frame, more: Option<f64>, color: Rgba, opacity: f64) -> Part {
    let [r, g, b, a] = color;
    Part {
        kind: kind.into(),
        numbers: [f.x, f.y, f.width, f.height]
            .into_iter()
            .chain(more)
            .collect(),
        color: [r, g, b, a * opacity],
    }
}

fn shown(page: &Page<'_>) -> Vec<Part> {
    let snapshot = page.snapshot().unwrap();
    let Some(scene) = snapshot.display.drawing() else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    let mut turn = Affine::moved(0., 0.);
    let mut end = 0;
    for (at, command) in scene.commands.iter().enumerate() {
        match command.step {
            Step::Group {
                effect: Effect::Clip(shell),
                end: last,
            } => {
                end = last as usize;
                parts.push(part("clip", shell.frame, None, [0.; 4], 1.));
            }
            Step::Group {
                effect: Effect::Transform(t),
                ..
            } => turn = t,
            Step::Fill { shell, color } => {
                let kind = if at < end { "fill" } else { "surface" };
                parts.push(part(kind, shell.frame, Some(shell.radii[0]), color, 1.));
            }
            Step::RowLabel { label, frame } => {
                let label = &scene.row_labels[label as usize];
                let name = label.text.replace(' ', "_");
                let kind = match label.size {
                    Some(size) => format!("title {name} {size}"),
                    None => format!("icon {name}"),
                };
                let frame = turn.bounds(frame);
                parts.push(part(&kind, frame, None, label.color, label.opacity));
            }
            _ => (),
        }
    }
    parts
}

fn recorded(text: &str) -> Part {
    let words: Vec<_> = text.split(' ').collect();
    let named = match words[0] {
        "title" => 3,
        "icon" => 2,
        _ => 1,
    };
    let count = if matches!(words[0], "fill" | "surface") {
        5
    } else {
        4
    };
    let numbers = &words[named..named + count];
    let color = words.get(named + count).map_or([0.; 4], |hex| {
        let [r, g, b, a] = u32::from_str_radix(hex, 16)
            .unwrap()
            .to_be_bytes()
            .map(|v| f64::from(v) / 255.);
        [
            r,
            g,
            b,
            a * words[named + count + 1].parse::<f64>().unwrap(),
        ]
    });
    Part {
        kind: words[..named].join(" "),
        numbers: numbers.iter().map(|n| n.parse().unwrap()).collect(),
        color,
    }
}

fn near(a: &[f64], b: &[f64], by: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < by)
}

fn wheel(phase: Phase, dx: f64, point: Point) -> Input<'static> {
    Input::Wheel {
        point,
        dx,
        dy: 0.,
        phase,
        momentum: Phase::None,
        precise: true,
        modifiers: 0,
        inverted: true,
    }
}

fn recording() -> (Vec<u8>, Host, std::str::Lines<'static>) {
    let mut lines = include_str!("fixtures/row-buttons.txt").lines();
    let code = lines.next().unwrap();
    let bytes: Vec<_> = (0..code.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap())
        .collect();
    let sizes = lines.next().unwrap().split(',').map(|line| {
        let words: Vec<_> = line.split(' ').collect();
        let size = Size {
            width: words[1].parse().unwrap(),
            height: words[2].parse().unwrap(),
        };
        (words[0].to_owned(), size)
    });
    let host = Host(sizes.collect());
    (bytes, host, lines)
}

#[test]
fn buttons_of_a_swiped_row_match_swift() {
    let (bytes, mut host, lines) = recording();
    for line in lines {
        let [look, rtl, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let mut surface = Surface {
            viewport: Size {
                width: 300.,
                height: 240.,
            },
            now: 1.,
            right_to_left: rtl == "true",
            reduces_motion: look == "calm",
            ..Default::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        for (index, (step, expected)) in steps.split(';').zip(expected.split(';')).enumerate() {
            let words: Vec<_> = step.split(' ').collect();
            let n = |i: usize| words[i].parse::<f64>().unwrap();
            surface.now += if words[0] == "wait" { n(1) } else { 0.016 };
            page.step(&[], &[], surface, &mut host).unwrap();
            let event = match words[0] {
                "wheel" => Some(wheel(Phase::Changed, n(3), Point { x: n(1), y: n(2) })),
                "lift" => Some(wheel(Phase::Ended, 0., Point::default())),
                "press" => Some(Input::ClickPress {
                    point: Point { x: n(1), y: n(2) },
                    clicks: 1,
                }),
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
            let found = shown(&page);
            let expected: Vec<_> = expected
                .split(',')
                .filter(|part| !part.is_empty())
                .map(recorded)
                .collect();
            let kinds = |parts: &[Part]| parts.iter().map(|p| p.kind.clone()).collect::<Vec<_>>();
            assert_eq!(kinds(&found), kinds(&expected), "{place}");
            for (found, expected) in found.iter().zip(&expected) {
                assert!(
                    near(&found.numbers, &expected.numbers, 1e-6)
                        && near(&found.color, &expected.color, 0.003),
                    "{place}: {} {:?} {:?}, not {:?} {:?}",
                    found.kind,
                    found.numbers,
                    found.color,
                    expected.numbers,
                    expected.color
                );
            }
        }
    }
}

#[test]
fn an_open_row_takes_the_colors_of_a_new_theme() {
    let (bytes, mut host, _) = recording();
    for (y, dx) in [(96., -20.), (96., 20.), (210., -20.)] {
        let mut show = |opens_dark: bool, turns_dark: bool| {
            let mut surface = Surface {
                viewport: Size {
                    width: 300.,
                    height: 240.,
                },
                now: 1.,
                dark: opens_dark,
                ..Default::default()
            };
            let mut page =
                Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
            for (phase, dx) in [Phase::Changed; 3]
                .map(|phase| (phase, dx))
                .into_iter()
                .chain([(Phase::Ended, 0.)])
            {
                surface.now += 0.016;
                let input = TimedInput {
                    time: surface.now,
                    event: wheel(phase, dx, Point { x: 150., y }),
                };
                page.step_inputs(&[], &[input], surface, &mut host, |_, _, _| Tap::default())
                    .unwrap();
            }
            surface.now += 1.;
            page.step(&[], &[], surface, &mut host).unwrap();
            surface.dark = turns_dark;
            page.step(&[], &[], surface, &mut host).unwrap();
            let parts = shown(&page).into_iter();
            parts.map(|p| (p.kind, p.color)).collect::<Vec<_>>()
        };
        let [light, dark, turned] = [(false, false), (true, true), (false, true)]
            .map(|(opens, turns)| show(opens, turns));
        assert_ne!(light, dark, "row at {y}, {dx}");
        assert_eq!(turned, dark, "row at {y}, {dx}");
    }
}
