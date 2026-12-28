#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        stretch::Motion,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    page::{Page, Surface},
    session::{Event, Input},
};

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

fn find(page: &Page<'_>, id: &str) -> (u32, f64) {
    let shown = page.snapshot().unwrap();
    let count = shown.session.instances().len();
    let mut elements = (0..count).filter_map(|i| Some((i, shown.layout.element(i)?)));
    let (instance, element) = elements.find(|&(_, e)| shown.layout.id(shown.session, e) == id).unwrap();
    let offset = shown.layout.layout.offset(element);
    (instance as u32, offset.x + offset.y)
}

fn play(page: &mut Page<'_>, surface: &mut Surface, step: &str) {
    let (name, number) = step.split_once(' ').map_or((step, None), |(name, number)| (name, Some(number)));
    let number: Option<f64> = number.map(|number| number.parse().unwrap());
    match name {
        "wait" => {
            surface.now += number.unwrap();
            page.step(&[], &[], *surface, &mut Host).unwrap();
        }
        "pull" => {
            surface.now += 0.02;
            let motion = Motion::Pull(number.unwrap());
            let event = Touch::ScrollMotion { instance: find(page, "list").0, motion, bounces: true };
            let pulls = [TimedInput { time: surface.now, event }];
            page.step_inputs(&[], &pulls, *surface, &mut Host, |_, _, _| Tap::default()).unwrap();
        }
        _ => {
            let arguments: Vec<_> = number.map(Input::Double).into_iter().collect();
            page.step(&[Event::Handler(name, &arguments)], &[], *surface, &mut Host).unwrap();
        }
    }
}

fn answer(recorded: &str) -> &str {
    match recorded.split_once(" or on Linux and Windows ") {
        Some((_, desktop)) if cfg!(any(target_os = "linux", target_os = "windows")) => desktop,
        Some((mac, _)) => mac,
        None => recorded,
    }
}

#[test]
fn a_scroll_command_moves_what_it_moves_in_swift() {
    let mut lines = include_str!("fixtures/scroll-commands.txt").lines();
    let code = lines.next().unwrap();
    let digits = (0..code.len()).step_by(2);
    let bytes: Vec<_> = digits.map(|i| u8::from_str_radix(&code[i..i + 2], 16).unwrap()).collect();
    let mut different = Vec::new();
    for line in lines {
        let [id, still, steps, swift] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let swift = answer(swift);
        let viewport = Size { width: 200., height: 240. };
        let mut surface = Surface { viewport, reduces_motion: still == "true", ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
        let places = steps.split("; ").map(|step| {
            play(&mut page, &mut surface, step);
            format!("{:?}", find(&page, id).1)
        });
        let rust = places.collect::<Vec<_>>().join(" ");
        if rust != swift {
            different.push(format!("{steps}\nSwift {swift}\nRust  {rust}"));
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}
