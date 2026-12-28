#![forbid(unsafe_code)]

use host::CellsHost;
use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame, TableRange,
    bindings::{PageResources, Prepared},
    geometry::Affine,
    list::{Command, DisplayList, Error, Picture, TextLine},
    page_images::ImageAsset,
    picture_layer::PictureLayer,
    runtime::{Op, packed},
    scene_drawing::SceneDrawing,
    software::{Bitmap, Glyph, GlyphMask, GlyphSource, PaintError, PictureSource, paint_with_pictures},
};
use loom_runtime::{
    layout::box_model::Size,
    model::{SlotId, Trust},
    page::{Page, Scroll, Snapshot, Surface},
    session::{Event, Input},
};
use std::{fs, time::Instant};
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
const SETTLED_ROWS: usize = 6;
const OFFSET: f64 = 13.;
const PICTURES: [&str; 3] = ["sky", "grass", "sand"];
const VIEWPORT: Size = Size {
    width: 192.,
    height: 120.,
};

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
    let night = seed.is_multiple_of(2);
    let end = [
        Badge(false),
        Rows(vec![]),
        Hidden(true),
        Text(format!("Seed {seed}")),
        Picture(0),
        Hidden(false),
        NewRows,
        Scroll(100_000.),
        Dark(!night),
        Badge(true),
        Advance(0.06),
        Badge(false),
        Advance(0.06),
        Badge(true),
        Picture(if night { 2 } else { 1 }),
        Dark(night),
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
        viewport: VIEWPORT,
        dark: night,
        right_to_left: script.field("direction").unwrap().as_str() == Some("rtl"),
        accessibility: true,
        ..Surface::default()
    };
    let mut changes = Vec::with_capacity(CYCLE);
    let mut dark = night;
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
            rows = std::array::from_fn::<_, SETTLED_ROWS, _>(|i| {
                Input::Int((10_000 + round * SETTLED_ROWS + i) as i64)
            });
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
    .unwrap_or_else(|error| panic!("round {round}, {change:?}: {error:?}"));
}

fn fresh<'a>(bytes: &'a [u8], mut surface: Surface, live: &Snapshot<'_, '_>) -> Page<'a> {
    surface.now -= 2. + 1. / 60.;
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
    step(&mut page, &mut surface, &Change::Advance(1.), 0);
    page
}

fn prepare(page: &Snapshot<'_, '_>, resources: &mut PageResources) {
    resources
        .text
        .prepare(page, |request, output| {
            let width = request.text.encode_utf16().count() as f64 * 8.;
            let [x, y] = request.block_origin(Size { width, height: 16. });
            output.line(TextLine {
                block: request.instance,
                line: 0,
                x: x as f32,
                baseline: y as f32 + 12.,
                scale: 1.,
                opacity: 1.,
                tint: Some(packed(request.color, 1.)),
            })
        })
        .unwrap();
    resources
        .images
        .prepare(page, Affine::IDENTITY, |request| {
            let handle = match request.name.as_ref() {
                "sky" => 0x3388ccff,
                "grass" => 0x44aa55ff,
                "sand" => 0xffcc88ff,
                _ => return Err(Error::Resource),
            };
            Ok(Some(ImageAsset {
                handle,
                size: Size {
                    width: 16.,
                    height: 16.,
                },
                tint: None,
                time: 0.,
                grows: 0.,
                viewport: None,
            }))
        })
        .unwrap();
}

struct Cells<'a, 's, 'd>(&'a Snapshot<'s, 'd>);

impl PictureSource for Cells<'_, '_, '_> {
    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        let [r, g, b, a] = handle.to_be_bytes();
        draw(Bitmap::new(&[b, g, r, a], 1, 1, 4).unwrap())
    }
}

impl GlyphSource for Cells<'_, '_, '_> {
    fn glyphs(
        &self,
        line: TextLine,
        scale: f32,
        draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        assert_eq!(scale, 1.);
        let text = self.0.layout.content(self.0.session, line.block).unwrap().0;
        let mut rgba = line
            .tint
            .unwrap()
            .to_be_bytes()
            .map(|n| f32::from(n) / 255.);
        rgba[3] *= line.opacity;
        for (i, unit) in text.encode_utf16().enumerate() {
            let mask =
                std::array::from_fn::<_, 16, _>(|bit| if unit & (1 << bit) != 0 { 255 } else { 0 });
            draw(GlyphMask {
                origin: [
                    line.x.round() as i32 + 8 * i as i32,
                    line.baseline.round() as i32 - 8,
                ],
                width: 4,
                coverage: &mask,
                rgba,
            }.into())?;
        }
        Ok(())
    }
}

fn picture(page: &Snapshot<'_, '_>, resources: &PageResources) -> Picture {
    let (index, layer) = page
        .display
        .layers
        .iter()
        .enumerate()
        .find(|(i, _)| {
            page.display
                .ops(*i)
                .iter()
                .any(|op| matches!(op, Op::Picture { .. }))
        })
        .unwrap();
    assert_eq!(page.display.ops(index).len(), 1);
    let images = resources.images.drawing(layer, page.into()).unwrap();
    let [image] = images.pictures else {
        panic!("expected a single picture at rest")
    };
    *image
}

fn pixels(page: &Snapshot<'_, '_>, resources: &PageResources) -> Result<PictureLayer, PaintError> {
    let prepared = resources.scene(page, Prepared::default());
    let frame = prepared.frame();
    let screen = loom_render::list::Surface {
        width: VIEWPORT.width as f32,
        height: VIEWPORT.height as f32,
        scale: 1.,
        effects: true,
    };
    let cells = Cells(page);
    if let Some(scene) = page.display.drawing() {
        let bounds = Frame {
            width: VIEWPORT.width,
            height: VIEWPORT.height,
            ..Frame::default()
        };
        let drawing =
            SceneDrawing::new(scene, bounds, frame.resources, page.display).map_err(|error| {
                if error == Error::Effect {
                    PaintError::Unsupported("scene effect")
                } else {
                    error.into()
                }
            })?;
        paint_with_pictures(
            screen,
            drawing.list(),
            drawing.frame(frame),
            Some(&cells),
            &cells,
        )
    } else {
        let count = page.display.layers.len() as u32;
        let list = DisplayList {
            commands: &[Command::Layers(TableRange { start: 0, count })],
            ..DisplayList::default()
        };
        paint_with_pictures(screen, list, frame, Some(&cells), &cells)
    }
}

fn compare(live: &Snapshot<'_, '_>, new: &Snapshot<'_, '_>, resources: &PageResources) {
    check::check_snapshot(live).unwrap();
    check::check_snapshot(new).unwrap();
    assert!(
        !live.moves_on,
        "live page: {}",
        check::moves_on_reason(live)
    );
    assert!(!new.moves_on, "fresh page: {}", check::moves_on_reason(new));
    let left = live.session.instances();
    let right = new.session.instances();
    assert_eq!(
        left.len(),
        right.len(),
        "six settled rows let both pages build the entire list regardless of scroll history"
    );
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
    let layers = |s: &Snapshot<'_, '_>| {
        s.display
            .layers
            .iter()
            .map(|l| (l.instance, l.frame, l.clip, l.opacity, l.ops))
            .collect::<Vec<_>>()
    };
    let commands = |s: &Snapshot<'_, '_>| {
        s.display.drawing().map(|scene| {
            scene
                .commands
                .iter()
                .map(|c| (c.instance, c.step))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(layers(live), layers(new), "layers");
    assert_eq!(live.display.ops, new.display.ops, "paint operations");
    assert_eq!(commands(live), commands(new), "scene");
    let mut other = PageResources::default();
    prepare(new, &mut other);
    let a = picture(live, resources);
    let b = picture(new, &other);
    assert_eq!(
        (a.handle, a.image, a.opacity),
        (b.handle, b.image, b.opacity)
    );
    match (pixels(live, resources), pixels(new, &other)) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.bgra().len(), b.bgra().len());
            assert!(a.bgra().iter().any(|&v| v != 0));
            let changed = a
                .bgra()
                .chunks_exact(4)
                .zip(b.bgra().chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(changed, 0, "different pixels");
        }
        (Err(PaintError::Unsupported(a)), Err(PaintError::Unsupported(b))) if a == b => {
            eprintln!("Compared display lists only: {a}");
        }
        (a, b) => panic!("paint: live {:?}, fresh {:?}", a.err(), b.err()),
    }
}

const METRICS: [&str; 9] = [
    "nodes",
    "layers",
    "reused layers",
    "motions",
    "pictures",
    "exit sources",
    "exits",
    "lines",
    "buffer bytes",
];
type Counts = [usize; METRICS.len()];

fn counts(s: &Snapshot<'_, '_>, resources: &PageResources) -> Counts {
    fn bytes<T>(v: &Vec<T>) -> usize {
        v.capacity() * size_of::<T>()
    }
    let tree = &s.layout.layout.tree;
    let display = s.display;
    let mut space =
        bytes(&tree.nodes) + bytes(&tree.lists.ids) + bytes(&display.layers) + bytes(&display.ops);
    let mut motions = (0..tree.nodes.len())
        .filter(|&i| s.layout.moves(i as u32))
        .count();
    let (sources, exits) = display.drawing().map_or((0, 0), |scene| {
        space += bytes(&scene.commands)
            + bytes(&scene.exits.sources)
            + bytes(&scene.exits.samples)
            + bytes(&scene.exits.out_of_sight)
            + bytes(&scene.exits.skipped);
        motions += scene.swaps().len();
        (scene.exits.sources.len(), scene.exits.samples.len())
    });
    let departing = resources.departing_pictures.len() + resources.departing_before.len();
    let pictures = resources.images.placed_pictures().flatten().count() + departing;
    let mut lines = 0;
    for (i, layer) in display.layers.iter().enumerate() {
        if display
            .ops(i)
            .iter()
            .any(|op| matches!(op, Op::Text { .. }))
        {
            lines += resources.text.lines(layer).unwrap().len();
        }
    }
    [
        tree.live_count(),
        display.layers.len(),
        display.kept_layers(),
        motions,
        pictures,
        sources,
        exits,
        lines,
        space,
    ]
}

#[derive(Default)]
struct Retention {
    last: Option<Counts>,
    increases: Counts,
}

impl Retention {
    fn record(&mut self, now: Counts) -> Option<&'static str> {
        let last = self.last.replace(now)?;
        for i in 0..METRICS.len() {
            if now[i] < last[i] {
                self.increases[i] = 0;
            } else if now[i] > last[i] {
                self.increases[i] += 1;
                if self.increases[i] == 3 {
                    return Some(METRICS[i]);
                }
            }
        }
        None
    }
}

#[test]
fn retaining_each_replaced_picture_is_detected() {
    let bytes = compile();
    let mut surface = Surface {
        viewport: VIEWPORT,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut CellsHost).unwrap();
    let mut resources = PageResources::default();
    let mut retained = Retention::default();
    for i in 0..4 {
        let live = page.snapshot().unwrap();
        prepare(&live, &mut resources);
        let sample = counts(&live, &resources);
        assert_eq!(
            retained.record(sample),
            (i == 3).then_some("pictures"),
            "{sample:?}"
        );
        let old = picture(&live, &resources);
        resources.departing_pictures.push(old);
        step(
            &mut page,
            &mut surface,
            &Change::Picture((i + 1) % PICTURES.len()),
            0,
        );
    }
}

fn rss_kib() -> Option<usize> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    std::str::from_utf8(&out.stdout).ok()?.trim().parse().ok()
}

fn run(bytes: &[u8], seed: u64, long: bool) {
    let (mut surface, changes) = cycle(seed);
    let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut CellsHost).unwrap();
    let mut resources = PageResources::default();
    let rounds = if long { 200_000 / CYCLE } else { 6 };
    let interval = if long { 5_000 / CYCLE } else { 3 };
    let mut retained = Retention::default();
    let mut scroll_ns = Vec::with_capacity(400);
    let mut rss = Vec::with_capacity(rounds / interval);
    let probe = changes
        .iter()
        .rposition(|c| matches!(c, Change::Scroll(_)))
        .unwrap();
    assert!(matches!(changes[probe], Change::Scroll(OFFSET)));
    let mut interrupted = false;
    for round in 0..rounds {
        let timed = long && ((10..210).contains(&round) || round >= rounds - 200);
        for (i, change) in changes.iter().enumerate() {
            if round == 0 && matches!(change, Change::Badge(false)) {
                interrupted |= page.snapshot().unwrap().layout.has_entrances();
            }
            let start = (timed && i == probe).then(Instant::now);
            step(&mut page, &mut surface, change, round);
            prepare(&page.snapshot().unwrap(), &mut resources);
            if let Some(start) = start {
                scroll_ns.push(start.elapsed().as_nanos());
            }
            if round == 0 && matches!(change, Change::Hidden(true)) {
                assert!(page.snapshot().unwrap().access.is_empty(), "hidden page");
            }
        }
        let live = page.snapshot().unwrap();
        assert!(interrupted, "badge was never removed during its entrance");
        let scroll = live
            .layout
            .element(page.scroll_instance(None).unwrap() as usize)
            .unwrap();
        assert_eq!(
            live.layout.layout.tree.offset(scroll).y,
            OFFSET,
            "round {round}"
        );
        assert!(
            !live.moves_on,
            "seed {seed} round {round}: {}",
            check::moves_on_reason(&live)
        );
        let kept = counts(&live, &resources);
        if round >= 2
            && let Some(metric) = retained.record(kept)
        {
            panic!(
                "seed {seed} step {}: {metric} kept rising, {kept:?}",
                (round + 1) * CYCLE
            );
        }
        if (round + 1) % interval == 0 {
            if long {
                rss.extend(rss_kib());
            }
            eprintln!(
                "seed {seed} step {}: {kept:?}, RSS KiB {:?}",
                (round + 1) * CYCLE,
                rss.last()
            );
            let other = fresh(bytes, surface, &live);
            compare(&live, &other.snapshot().unwrap(), &resources);
        }
    }
    if long {
        let quartiles = |times: &mut [u128]| {
            times.sort_unstable();
            [1, 2, 3].map(|q| times[times.len() * q / 4])
        };
        let early = quartiles(&mut scroll_ns[..200]);
        let late = quartiles(&mut scroll_ns[200..]);
        eprintln!("seed {seed}: scroll quartiles ns {early:?} -> {late:?}");
        assert!(late[0] <= early[2], "seed {seed}: slower scroll");
        if rss.len() == rounds / interval {
            let medians: Vec<_> = rss[4..]
                .chunks_exact_mut(9)
                .map(|part| {
                    part.sort_unstable();
                    part[4]
                })
                .collect();
            assert!(
                !medians.windows(2).all(|p| p[0] < p[1]),
                "seed {seed}: RSS grew across four windows {medians:?} KiB"
            );
        } else {
            eprintln!("seed {seed}: RSS unavailable, checked buffer capacities");
        }
    }
}

#[test]
fn the_same_page_survives_repeated_changes() {
    let range = std::env::var("LOOM_LONG_RUN").ok();
    let (start, end) = range
        .as_deref()
        .unwrap_or("1..=2")
        .split_once("..=")
        .expect("LOOM_LONG_RUN=1..=2");
    let seeds = start.parse().unwrap()..=end.parse().unwrap();
    assert!(!seeds.is_empty());
    eprintln!("{METRICS:?}");
    let bytes = compile();
    let mut failures = Vec::new();
    for seed in seeds {
        eprintln!("seed {seed}");
        if std::panic::catch_unwind(|| run(&bytes, seed, range.is_some())).is_err() {
            failures.push(seed);
        }
    }
    assert!(failures.is_empty(), "failed seeds: {failures:?}");
}
