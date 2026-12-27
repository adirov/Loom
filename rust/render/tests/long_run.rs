#![forbid(unsafe_code)]

use host::CellsHost;
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    layout::box_model::Size,
    model::{SlotId, Trust},
    page::{Page, Scroll, Snapshot, Surface},
    session::{Event, Input},
};
use std::fs;
use wire::Val;

pub mod check {
    include!("../../runtime-proof/random/check.rs");
}
mod fixture {
    include!("../../runtime-proof/random/fixture.rs");
}
pub mod host {
    include!("../../runtime-proof/random/host.rs");
}
pub mod steps {
    include!("../../runtime-proof/random/steps.rs");
}
pub mod wire {
    include!("../../runtime-proof/random/wire.rs");
}

const PAGE: &str = r#"
state rows = range(12)
state text = "start"
state picture = "sky"
state badge = false
state hidden = false
VStack(spacing: 0) {
    HStack(spacing: 4) {
        Image(picture).frame(width: 16, height: 16)
        Text(text)
        if badge { Rect().fill("accent").frame(width: 12, height: 12).transition("fade/0.3|fade/0.3") }
    }.frame(width: 192, height: 24).background("card")
    ScrollView {
        List(spacing: 0) {
            for i in rows key i {
                Text("Row \(i)").frame(width: 192, height: 24).background(i % 2 == 0 ? "card" : "background")
            }
        }
    }.frame(width: 192, height: 96)
}.hidden(hidden)
"#;

const CYCLE: usize = 100;
const OFFSET: f64 = 13.;
const PICTURES: [&str; 3] = ["sky", "grass", "sand"];

fn compile() -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(PAGE, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}

#[derive(Debug)]
enum Change {
    Rows(Vec<Input<'static>>),
    NewRows,
    Text(String),
    Picture(usize),
    Badge(bool),
    Hidden(bool),
    Dark(bool),
    Scroll(f64),
    Advance(f64),
}

fn cycle(seed: u64) -> (Surface, Vec<Change>) {
    use Change::*;
    let end = [
        Badge(false),
        Rows(vec![]),
        Hidden(true),
        Text(format!("Seed {seed}")),
        Picture(0),
        Hidden(false),
        NewRows,
        Scroll(100_000.),
        Dark(true),
        Badge(true),
        Advance(0.06),
        Badge(false),
        Advance(0.06),
        Badge(true),
        Picture(1),
        Dark(false),
        Scroll(-100_000.),
        Scroll(OFFSET),
        Advance(1.),
        Advance(1.),
    ];
    let dir = std::env::temp_dir().join(format!(
        "loom-run-{}-{seed}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fixture::write(&dir, seed, CYCLE - end.len()).unwrap();
    let json = fs::read_to_string(dir.join("page.mock.json")).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let script = wire::parse_json(&json).unwrap();
    let surface = Surface {
        viewport: Size {
            width: 192.,
            height: 120.,
        },
        right_to_left: script.field("direction").unwrap().as_str() == Some("rtl"),
        accessibility: true,
        ..Surface::default()
    };
    let mut changes = Vec::with_capacity(CYCLE);
    let mut dark = false;
    let mut badge = true;
    for action in script.field("actions").unwrap().as_list().unwrap() {
        let [(op, arg)] = action.as_record().unwrap() else {
            panic!("{action:?}")
        };
        changes.push(match op.as_str() {
            "scroll" => Scroll(arg.as_f64().unwrap()),
            "advance" => Advance(arg.as_f64().unwrap() / 1000.),
            "type" => Text(arg.as_list().unwrap()[1].as_str().unwrap().into()),
            "select" => Picture(arg.as_list().unwrap()[1].as_int().unwrap() as usize),
            "set" => Rows(
                arg.field("rows")
                    .unwrap()
                    .as_list()
                    .unwrap()
                    .iter()
                    .map(|r| Input::Int(r.as_int().unwrap()))
                    .collect(),
            ),
            "tap" if arg.as_str() == Some("next") => {
                dark = !dark;
                Dark(dark)
            }
            "tap" if arg.as_str() == Some("toggle") => {
                badge = !badge;
                Badge(badge)
            }
            _ => panic!("{action:?}"),
        });
    }
    changes.extend(end);
    assert_eq!(changes.len(), CYCLE);
    (surface, changes)
}

fn step(page: &mut Page<'_>, surface: &mut Surface, change: &Change, round: usize) {
    let rows;
    let mut scroll = None;
    let mut set = None;
    surface.now += match change {
        Change::Advance(seconds) => *seconds,
        _ => 1. / 60.,
    };
    match change {
        Change::Rows(values) => set = Some((0, Input::List(values))),
        Change::NewRows => {
            rows = std::array::from_fn::<_, 12, _>(|i| Input::Int((round * 12 + i) as i64));
            set = Some((0, Input::List(&rows)));
        }
        Change::Text(text) => set = Some((1, Input::Text(text))),
        Change::Picture(i) => set = Some((2, Input::Text(PICTURES[*i]))),
        Change::Badge(on) => set = Some((3, Input::Bool(*on))),
        Change::Hidden(hidden) => {
            surface.inactive = *hidden;
            if *hidden {
                page.suspend_sources();
            } else {
                page.activate_sources(*surface, &mut CellsHost).unwrap();
            }
            set = Some((4, Input::Bool(*hidden)));
        }
        Change::Dark(dark) => surface.dark = *dark,
        Change::Scroll(distance) => {
            scroll = Some(Scroll {
                instance: page.scroll_instance(None).unwrap(),
                distance: *distance,
            });
        }
        Change::Advance(_) => {}
    }
    let event = set.map(|(slot, input)| Event::Set(SlotId(slot), input));
    page.step(
        event.as_slice(),
        scroll.as_slice(),
        *surface,
        &mut CellsHost,
    )
    .unwrap();
}

fn fresh<'a>(bytes: &'a [u8], mut surface: Surface, live: &Snapshot<'_, '_>) -> Page<'a> {
    let state: Vec<Val> = live
        .session
        .state()
        .iter()
        .map(|&v| wire::val_from_runtime(live.session.values(), v, 0).unwrap())
        .collect();
    let mut page = wire::with_inputs(&state, |inputs| {
        let initial: Vec<_> = inputs
            .iter()
            .enumerate()
            .map(|(i, &v)| (SlotId(i as u32), v))
            .collect();
        Page::open_bytes(bytes, Trust::App, &initial, &[], surface, &mut CellsHost).unwrap()
    });
    step(&mut page, &mut surface, &Change::Scroll(OFFSET), 0);
    step(&mut page, &mut surface, &Change::Advance(1.), 0);
    page
}

fn compare(live: &Snapshot<'_, '_>, new: &Snapshot<'_, '_>) {
    assert!(!live.moves_on && !new.moves_on);
    let left = live.session.instances();
    let right = new.session.instances();
    assert_eq!(left.len(), right.len());
    for i in 0..left.len() {
        let place = |s: &Snapshot<'_, '_>| {
            let item = &s.session.instances()[i];
            let e = s.layout.element(i).unwrap();
            let tree = &s.layout.layout.tree;
            let node = tree.n(e);
            (
                item.node,
                item.parent,
                node.kind,
                node.frame,
                tree.content(e),
                tree.offset(e),
            )
        };
        assert_eq!(place(live), place(new), "position {i}");
        let text = |s: &Snapshot<'_, '_>| s.layout.content(s.session, i as u32).unwrap().0;
        assert_eq!(text(live), text(new), "text {i}");
    }
    let access = |s: &Snapshot<'_, '_>| {
        let mut nodes = s.access.to_vec();
        for node in &mut nodes {
            assert_eq!(s.layout.element(node.instance as usize), Some(node.element));
            node.element = node.instance;
        }
        nodes
    };
    assert!(!live.access.is_empty());
    assert_eq!(access(live), access(new));
}

#[test]
fn the_same_page_survives_repeated_changes() {
    let bytes = compile();
    let (mut surface, changes) = cycle(1);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut CellsHost).unwrap();
    for round in 0..2 {
        for change in &changes {
            step(&mut page, &mut surface, change, round);
        }
        let live = page.snapshot().unwrap();
        let other = fresh(&bytes, surface, &live);
        compare(&live, &other.snapshot().unwrap());
    }
}
