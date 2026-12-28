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
    },
    model::Trust,
    page::{Page, Surface},
    session::{Event, Input as Argument},
};
use std::collections::BTreeMap;

struct Host(BTreeMap<&'static str, Size>);

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: self.0[item.text.trim()], reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn state(page: &Page<'_>) -> (String, Vec<f64>) {
    let shown = page.snapshot().unwrap();
    let session = shown.session;
    let log = session.values().text(session.state()[0]).unwrap().replace(' ', ",");
    let rows = session.instances().iter().enumerate().filter_map(|(i, instance)| {
        let properties = instance.properties.slice(session.properties()).unwrap();
        properties.iter().any(|p| p.key == 137).then(|| {
            let row = shown.layout.row_flight(shown.layout.element(i).unwrap());
            row.map_or(0., |row| row.offset())
        })
    });
    (log, rows.collect())
}

fn recording(text: &'static str) -> (Vec<u8>, Host, &'static str) {
    let (document, text) = text.split_once('\n').unwrap();
    let (titles, cases) = text.split_once("\ncase ").unwrap();
    let byte = |i| u8::from_str_radix(&document[i..i + 2], 16).unwrap();
    let document: Vec<u8> = (0..document.len()).step_by(2).map(byte).collect();
    let titles = titles.split(';').map(|title| {
        let mut words = title.rsplitn(3, ' ');
        let mut size = || words.next().unwrap().parse().unwrap();
        let (height, width) = (size(), size());
        (words.next().unwrap(), Size { width, height })
    });
    (document, Host(titles.collect()), cases)
}

fn rows_answer_as_recorded(hands_over: bool) {
    let (document, mut host, cases) = recording(include_str!("../../tests/fixtures/row-swipes.txt"));
    let mut wrong = Vec::new();
    for case in cases.split("\ncase ") {
        let (name, steps) = case.split_once('\n').unwrap();
        let mut surface = Surface {
            viewport: Size { width: 400., height: 420. },
            now: 1.,
            right_to_left: name.contains(" true "),
            reduces_motion: name.ends_with(" true"),
            ..Default::default()
        };
        let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut host).unwrap();
        for step in steps.lines() {
            let mut parts = step.split(" | ");
            let action: Vec<_> = parts.next().unwrap().split(' ').collect();
            let number = |i: usize| action[i].parse::<f64>().unwrap();
            surface.now += if action[0] == "wait" { number(1) } else { 0.016 };
            if action[0] == "work" {
                let work = Event::Handler("work", &[Argument::Bool(action[1] == "true")]);
                page.step(&[work], &[], surface, &mut host).unwrap();
            } else {
                page.step(&[], &[], surface, &mut host).unwrap();
            }
            if action[0] == "wheel" {
                let event = Input::Wheel {
                    point: Point { x: 200., y: number(1) * 70. + 35. },
                    dx: number(2),
                    dy: number(3),
                    phase: match action[4] {
                        "began" => Phase::Began,
                        "changed" => Phase::Changed,
                        _ => Phase::Ended,
                    },
                    momentum: Phase::None,
                    precise: true,
                    modifiers: 0,
                    inverted: true,
                };
                let input = TimedInput { time: surface.now, event };
                page.step_inputs(&[], &[input], surface, &mut host, |_, _, _| unreachable!()).unwrap();
            }
            if hands_over {
                page.restore_swiped_rows(page.swiped_rows());
            }
            let log = parts.next().unwrap();
            let places: Vec<f64> = parts.next().unwrap().split(' ').map(|x| x.parse().unwrap()).collect();
            let shown = state(&page);
            let near = |(a, b): (&f64, &f64)| (a - b).abs() < 1e-6;
            if shown.0 != log || shown.1.len() != places.len() || !shown.1.iter().zip(&places).all(near) {
                wrong.push(format!("{name}: {step}, here {shown:?}"));
                break;
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn rows_answer_swipes_as_in_the_recording_of_swift() {
    rows_answer_as_recorded(false);
}

#[test]
fn rows_given_away_and_back_after_each_step_answer_as_in_the_recording_of_swift() {
    rows_answer_as_recorded(true);
}

#[test]
fn a_page_goes_on_with_a_row_that_another_page_swiped() {
    let (document, mut host, _) = recording(include_str!("../../tests/fixtures/row-swipes.txt"));
    let mut surface = Surface { viewport: Size { width: 400., height: 420. }, now: 1., ..Default::default() };
    let open = |host: &mut Host| Page::open_bytes(&document, Trust::App, &[], &[], surface, host).unwrap();
    let mut pages = [open(&mut host), open(&mut host)];
    let mut shown = Vec::new();
    for turn in 0..60 {
        surface.now += 0.016;
        if turn == 8 {
            let rows = pages[0].swiped_rows();
            assert_eq!(rows.len(), 1);
            pages[1].restore_swiped_rows(rows);
        }
        for page in &mut pages {
            page.step(&[], &[], surface, &mut host).unwrap();
        }
        if turn < 8 {
            let phase = if turn == 0 { Phase::Began } else if turn == 7 { Phase::Ended } else { Phase::Changed };
            let dx = if turn == 7 { 0. } else { -14. };
            let event = Input::Wheel { point: Point { x: 200., y: 35. }, dx, dy: 0., phase, momentum: Phase::None, precise: true, modifiers: 0, inverted: true };
            let input = TimedInput { time: surface.now, event };
            pages[0].step_inputs(&[], &[input], surface, &mut host, |_, _, _| unreachable!()).unwrap();
        } else {
            let [from, to] = pages.each_ref().map(|page| state(page).1);
            assert_eq!(from, to, "{turn}");
            shown.push(to[0]);
        }
    }
    assert!(shown.first() != shown.last() && shown.last().is_some_and(|x| *x < -50.), "{shown:?}");
}

#[test]
fn a_swiped_row_wears_the_icons_of_its_host() {
    use crate::controls::reveal::RowIcon;
    let (document, mut host, _) = recording(include_str!("../../tests/fixtures/row-swipes.txt"));
    let mut surface = Surface { viewport: Size { width: 400., height: 420. }, now: 1., ..Default::default() };
    let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut host).unwrap();
    for dx in [-60., -60.] {
        surface.now += 0.016;
        let event = Input::Wheel { point: Point { x: 200., y: 35. }, dx, dy: 0., phase: Phase::Changed, momentum: Phase::None, precise: true, modifiers: 0, inverted: true };
        page.step_inputs(&[], &[TimedInput { time: surface.now, event }], surface, &mut host, |_, _, _| unreachable!()).unwrap();
    }
    let mut rows = page.swiped_rows();
    assert!(!rows[0].needs_icons);
    let size = loom_motion::Size { width: 24., height: 20. };
    rows[0].icons = vec![Some(RowIcon { name: "swipe:7:own".into(), size, offset: 1., flipped: true })];
    page.restore_swiped_rows(rows);
    page.step(&[], &[], surface, &mut host).unwrap();
    let scene = page.snapshot().unwrap().display.drawing().unwrap();
    let icons: Vec<_> = scene.row_labels.iter().filter(|label| label.size.is_none()).collect();
    assert_eq!(icons.len(), 1, "{icons:?}");
    assert!(&*icons[0].text == "swipe:7:own" && icons[0].flipped);
}

#[test]
fn a_wheel_closes_rows_as_in_the_recording_of_swift() {
    let (document, mut host, cases) = recording(include_str!("../../tests/fixtures/row-wheels.txt"));
    let mut wrong = Vec::new();
    for case in cases.split("\ncase ") {
        let (name, steps) = case.split_once('\n').unwrap();
        let mut surface = Surface { viewport: Size { width: 400., height: 120. }, ..Default::default() };
        let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut host).unwrap();
        let (mut events, mut phase, mut point) = (Vec::new(), Phase::Began, Point::default());
        for step in steps.lines() {
            let [action, log, place] = step.split(" | ").collect::<Vec<_>>()[..] else { panic!("{step}") };
            let mut words = action.split(' ');
            let kind = words.next().unwrap();
            let numbers: Vec<f64> = words.map(|word| word.parse().unwrap()).collect();
            if let [x, y, ..] = numbers[..] {
                point = Point { x, y };
            }
            surface.now += if kind == "wait" { numbers[0] } else { 0.016 };
            let mut send = |event| events.push(TimedInput { time: surface.now, event });
            let mut roll = |dx, dy, phase, precise| {
                let momentum = Phase::None;
                send(Input::Wheel { point, dx, dy, phase, momentum, precise, modifiers: 0, inverted: true });
            };
            match kind {
                "wheel" => roll(numbers[2], numbers[3], std::mem::replace(&mut phase, Phase::Changed), true),
                "lift" => {
                    phase = Phase::Began;
                    roll(0., 0., Phase::Ended, true);
                }
                "notch" => roll(numbers[2] / 40., numbers[3] / 40., Phase::None, false),
                "click" => {
                    send(Input::ClickPress { point, clicks: 1 });
                    send(Input::Release { point, window_local: None, cancelled: false });
                }
                _ => (),
            }
            if place == "-" {
                continue;
            }
            page.step_inputs(&[], &events, surface, &mut host, |_, _, _| Tap::default()).unwrap();
            page.step(&[], &[], surface, &mut host).unwrap();
            events.clear();
            let (shown, places) = state(&page);
            if shown != log || places[0] != place.parse::<f64>().unwrap() {
                wrong.push(format!("{name}: {step}, here {shown} {places:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
