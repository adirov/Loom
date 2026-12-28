#![forbid(unsafe_code)]
#[allow(dead_code)]
#[path = "page_layout.rs"]
mod page_layout;
#[allow(dead_code)]
#[path = "../../runtime-proof/session.rs"]
mod proof;

use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Display, Grid, Scene};
use loom_runtime::document::{Document, decode};
use loom_runtime::environment::Environment;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::page::PageLayout;
use loom_runtime::layout::style::flag;
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::session::{Event, Input, Session};
use std::hint::black_box;
use std::time::Instant;

struct Open<'a> {
    session: Session<'a>,
    page: PageLayout,
    display: Display,
    viewport: Size,
    shown: u128,
    drawn: u128,
    scene: Scene,
}

fn opened<'a>(document: Document<'a>, state: &[(SlotId, Input<'_>)]) -> Session<'a> {
    let environment = Environment::default();
    Session::open_with_environment(document, Trust::App, state, &[], environment).unwrap()
}

impl<'a> Open<'a> {
    fn new(bytes: &'a [u8], state: &[(SlotId, Input<'_>)], viewport: Size) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let session = opened(document, state);
        let mut page = PageLayout::default();
        page.layout.scale = 1.0;
        page.row_keep = Some(4.0);
        let mut open = Self {
            session,
            page,
            display: Display::default(),
            viewport,
            shown: 0,
            drawn: 0,
            scene: Scene::default(),
        };
        open.update();
        open
    }

    fn update(&mut self) {
        let start = Instant::now();
        self.page.show(&mut self.session, &mut page_layout::Cells, self.viewport).unwrap();
        self.shown = start.elapsed().as_nanos();
        self.page.display(self.viewport, Grid::default(), &mut self.display);
        self.drawn = start.elapsed().as_nanos() - self.shown;
        black_box(self.display.ops.len());
    }

    fn scrollable(&self, e: u32) -> Option<u32> {
        let tree = &self.page.layout.tree;
        if tree.style(e).has(flag::HIDDEN) {
            return None;
        }
        if tree.n(e).kind == Kind::Scroll && tree.max_offset(e) > 0.0 {
            return Some(e);
        }
        tree.children(e).iter().find_map(|&child| self.scrollable(child))
    }
}

fn input(text: &str) -> Input<'_> {
    match text {
        "true" => Input::Bool(true),
        "false" => Input::Bool(false),
        _ => match (text.parse::<i64>(), text.parse::<f64>()) {
            (Ok(v), _) => Input::Int(v),
            (_, Ok(v)) => Input::Double(v),
            _ => Input::Text(text),
        },
    }
}

fn integer_list(text: &str) -> Result<Vec<Input<'static>>, &'static str> {
    let inner = text.trim().strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or("expected [integer, ...] for a list slot")?;
    if inner.trim().is_empty() {
        return Ok(Vec::new());
    }
    inner.split(',')
        .map(|item| item.trim().parse().map(Input::Int).map_err(|_| "expected integer list item"))
        .collect()
}

fn report(name: &str, mut times: Vec<u128>) {
    if times.is_empty() {
        return;
    }
    times.sort_unstable();
    println!("{name}\t{}\t{}", times[times.len() / 2], times[0]);
}

fn staged(name: &str, count: usize, open: &mut Open<'_>, mut run: impl FnMut(&mut Open<'_>, usize)) {
    let mut stages = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for at in 0..count {
        let start = Instant::now();
        run(open, at);
        let total = start.elapsed().as_nanos();
        let start = Instant::now();
        open.page.scene(open.viewport, Grid::default(), &mut open.scene);
        let painted = start.elapsed().as_nanos();
        for (all, time) in stages.iter_mut().zip([total, open.shown, open.drawn, painted]) {
            all.push(time);
        }
    }
    let [total, shown, drawn, painted] = stages;
    report(name, total);
    report(&format!("{name}.show"), shown);
    report(&format!("{name}.display"), drawn);
    report(&format!("{name}.scene"), painted);
}

fn timed(count: usize, mut run: impl FnMut(usize)) -> Vec<u128> {
    (0..count)
        .map(|at| {
            let start = Instant::now();
            run(at);
            start.elapsed().as_nanos()
        })
        .collect()
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [bundle, width, height, slot, first, second, mode] = &arguments[..] else {
        eprintln!("page_bench BUNDLE WIDTH HEIGHT SLOT FIRST SECOND time|hold|open|change|scroll|travel\nlist slots: [integer, ...]");
        std::process::exit(2);
    };
    let bytes = std::fs::read(format!("{bundle}/page.loomb")).unwrap();
    let viewport = Size {
        width: width.parse().unwrap(),
        height: height.parse().unwrap(),
    };
    let core = std::fs::read(format!("{bundle}/core")).unwrap();
    let length = u32::from_le_bytes(core[..4].try_into().unwrap()) as usize;
    let mut held = None;
    let mut run = |state: &[(SlotId, Input<'_>)]| {
        if mode == "time" {
            report("open", timed(15, |_| drop(black_box(Open::new(&bytes, state, viewport)))));
            report("open.decode", timed(15, |_| drop(black_box(decode(&bytes, DecodeProfile::Bundled).unwrap()))));
            report("open.session", timed(15, |_| {
                let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
                black_box(opened(document, state));
            }));
            let mut display = Vec::new();
            timed(15, |_| display.push(Open::new(&bytes, state, viewport).drawn));
            report("open.display", display);
        }
        if mode == "open" {
            timed(3000, |_| drop(black_box(Open::new(&bytes, state, viewport))));
        }
        held = Some(Open::new(&bytes, state, viewport));
        Ok(())
    };
    proof::with_state(&bytes, &core[4..4 + length], &mut run).unwrap();
    drop(core);
    let mut open = held.unwrap();
    if mode == "hold" {
        println!("ready");
        let _ = std::io::stdin().read_line(&mut String::new());
        black_box(&open);
        return;
    }
    let document = open.session.document();
    let mut slots = document.slots.iter();
    let index = slots.position(|s| document.constants.string(s.name) == Some(slot));
    let slot = SlotId(index.unwrap() as u32);
    let changes = [200, 200_000][usize::from(mode == "change")];
    let names = [second.as_str(), first.as_str()];
    let lists;
    let values = if matches!(open.session.state()[slot.0 as usize], Value::List(_)) {
        lists = names.map(|text| integer_list(text).unwrap_or_else(|error| {
            eprintln!("{error}: {text}");
            std::process::exit(2);
        }));
        lists.each_ref().map(|items| Input::List(items.as_slice()))
    } else {
        names.map(input)
    };
    staged("change", changes, &mut open, |open, at| {
        let value = values[at % 2];
        open.session.step(&[Event::Set(slot, value)]).unwrap();
        open.update();
    });
    if let Some(target) = open.scrollable(open.page.root()) {
        let back = open.page.layout.offset(target).y > 0.0;
        let distance = if back { -40.0 } else { 40.0 };
        let frames = [300, 200_000][usize::from(matches!(mode.as_str(), "scroll" | "travel"))];
        staged("scroll", frames, &mut open, |open, at| {
            let turns = match mode.as_str() {
                "scroll" => at / 8 % 2 == 1,
                "travel" => at / 150 % 2 == 1,
                _ => false,
            };
            open.page.scroll_by(target, if turns { -distance } else { distance });
            open.update();
        });
    }
    staged("idle", 1000, &mut open, |open, _| {
        open.session.step(&[]).unwrap();
        open.update();
    });
    println!("counts\t{}\t{}", open.session.instances().len(), open.display.ops.len());
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn benchmark_selection_uses_integer_ids_without_changing_text_slots() {
        assert!(integer_list("[]").unwrap().is_empty());
        assert!(matches!(
            integer_list("[1, 4, -7]").unwrap().as_slice(),
            [Input::Int(1), Input::Int(4), Input::Int(-7)]
        ));
        for text in ["[1,]", "[x]", "1"] {
            assert!(integer_list(text).is_err());
        }
        assert!(matches!(input("[1]"), Input::Text("[1]")));
    }
}
