#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}};
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::page::{Page, Surface};
use loom_runtime::session::{Event, Input, ListOp, Session};

const PAGE: &str = include_str!("fixtures/kept-rows.txt");
const TAP: u16 = 35;

struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as i64
    }
}

fn write(session: &Session<'_>, value: Value, out: &mut String) {
    let values = session.values();
    match value {
        Value::List(range) => {
            out.push('[');
            for &item in values.list(range).unwrap() {
                write(session, item, out);
                out.push(',');
            }
            out.push(']');
        }
        Value::Record(id) => {
            let (keys, items) = values.record(id).unwrap();
            for (&key, &item) in keys.iter().zip(items) {
                *out += values.string(key).unwrap();
                out.push(':');
                write(session, item, out);
                out.push(' ');
            }
        }
        other => *out += &values.text(other).unwrap(),
    }
}

fn tree(session: &Session<'_>) -> Vec<String> {
    let line = |i: &loom_runtime::session::Instance| {
        let mut out = format!("{:?} {:?} {} {:?} {:?} ", i.identity, i.node, i.kind, i.parent, i.row_index);
        if let Some(key) = i.row_key {
            write(session, key, &mut out);
        }
        for property in i.properties.slice(session.properties()).unwrap() {
            out += &format!(" {} {:?} {:?} ", property.key, property.action, property.binding);
            write(session, property.value, &mut out);
        }
        out
    };
    session.instances().iter().map(line).collect()
}

fn play(data: &[u8], seed: u64, steps: usize) -> usize {
    let mut dice = Dice(seed * 0x9e37_79b9 + 1);
    let open = || Session::open(decode(data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut kept, mut built) = (open(), open());
    let mut fresh = 100;
    let mut changes = 0;
    for step in 0..steps {
        let count = kept.lazy_rows(lists(&kept)[0]).unwrap().0 as i64;
        let at = dice.below(count.max(1));
        let (name, args): (&str, Vec<i64>) = match dice.below(16) {
            0 | 1 => {
                fresh += 1;
                ("insert", vec![at, fresh])
            }
            2 if count > 20 => ("remove", vec![at]),
            3 | 4 => ("move", vec![at, dice.below(count)]),
            5 => ("day", vec![at, dice.below(9)]),
            6 => ("tag", vec![at, dice.below(4)]),
            7 => ("tone", vec![dice.below(8)]),
            8 => ("turn", vec![at]),
            9 => ("word", vec![dice.below(8)]),
            10 => ("other", vec![dice.below(8)]),
            11 => ("again", vec![]),
            12 | 13 => {
                let list = dice.below(2) as usize;
                let start = dice.below(count) as u32;
                let end = (start + dice.below(12) as u32).min(count as u32);
                let retained: Vec<u32> = (0..dice.below(3)).map(|_| dice.below(count) as u32).collect();
                for session in [&mut kept, &mut built] {
                    let id = lists(session)[list];
                    session.step(&[Event::RowsWith(id, start..end, &retained)]).unwrap();
                }
                ("", vec![])
            }
            14 => {
                let taps = kept.instances().iter().enumerate().filter(|(_, i)| {
                    i.properties.slice(kept.properties()).unwrap().iter().any(|p| p.key == TAP)
                });
                let taps: Vec<_> = taps.map(|(at, _)| at as u32).collect();
                if !taps.is_empty() {
                    let instance = taps[dice.below(taps.len() as i64) as usize];
                    let event = Event::Activate { instance, property: TAP };
                    kept.step(std::slice::from_ref(&event)).unwrap();
                    built.step(&[event, Event::Refresh]).unwrap();
                }
                ("", vec![])
            }
            _ => ("patch", vec![at]),
        };
        if !name.is_empty() {
            let args: Vec<_> = args.into_iter().map(Input::Int).collect();
            kept.step(&[Event::Handler(name, &args)]).unwrap();
            built.step(&[Event::Handler(name, &args), Event::Refresh]).unwrap();
            changes += 1;
        }
        assert_eq!(tree(&kept), tree(&built), "seed {seed} step {step} {name}");
    }
    changes
}

fn lists(session: &Session<'_>) -> Vec<loom_runtime::identity::InstanceId> {
    let ids = session.instances().iter().map(|i| i.identity);
    ids.filter(|&id| session.lazy_rows(id).is_some()).collect()
}

#[test]
fn rows_kept_by_a_change_read_the_same_as_rows_built_again() {
    let data: Vec<_> = (0..PAGE.trim().len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&PAGE[at..at + 2], 16).unwrap())
        .collect();
    let changes: usize = (0..12).map(|seed| play(&data, seed, 160)).sum();
    assert!(changes > 1000);
}

struct Lines;

impl loom_runtime::access::AccessHost for Lines {}

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 7., height: 16. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

#[test]
fn steps_before_a_frame_read_only_what_they_changed() {
    let page = include_str!("fixtures/several-lists.txt").trim();
    let data: Vec<_> = (0..page.len()).step_by(2).map(|at| u8::from_str_radix(&page[at..at + 2], 16).unwrap()).collect();
    let mut surface = Surface { viewport: Size { width: 300., height: 400. }, app_active: true, renders_frames: true, ..Default::default() };
    let [mut apart, mut whole] = [0, 1].map(|_| {
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        page.set_structural_animation(0.2);
        page
    });
    let mut dice = Dice(11);
    let mut keys: [Vec<i64>; 2] = [(0..5).collect(), (100..160).collect()];
    let (mut read, mut built) = (0, 0);
    for frame in 0..400 {
        let animates = dice.below(6) == 0;
        let steps: Vec<_> = (0..2 + dice.below(3)).map(|step| {
            let text = "x".repeat(dice.below(12) as usize) + &format!("{frame}.{step}");
            let slot = dice.below(3) as usize;
            let Some(keys) = keys.get_mut(slot) else { return (slot, 0, 0, 0, text) };
            let at = dice.below(keys.len().min(20) as i64) as usize;
            let (mut kind, mut key) = (dice.below(10), keys[at]);
            match kind {
                0 => {
                    key = 1000 + frame * 8 + step;
                    keys.insert(at, key);
                }
                1 if keys.len() > 3 => _ = keys.remove(at),
                2 if at > 0 => keys[..=at].rotate_right(1),
                _ => kind = 3,
            }
            (slot, kind, at, key, text)
        }).collect();
        let step = |session: &mut Session<'_>, (slot, kind, at, key, text): &(usize, i64, usize, i64, String)| {
            let (key, text) = (Input::Int(*key), Input::Text(text));
            let record = [("id", key), ("text", text), ("unread", Input::Int(*at as i64 % 3))];
            let op = match kind {
                0 => ListOp::Insert { at: *at as i64, record: Input::Record(&record) },
                1 => ListOp::Remove { key, at: Some(*at) },
                2 => ListOp::Move { key, to: 0, from: Some(*at) },
                _ => ListOp::Patch { key, at: Some(*at), fields: &record[1..] },
            };
            let slot = SlotId(*slot as u32);
            let edit = if slot.0 == 2 { Event::Set(slot, text) } else { Event::ListOps { slot, field: None, generation: None, ops: &[op] } };
            let events = [Event::Animate(loom_motion::Curve::named("easeOut", 0.3, 0.)), edit];
            session.step(&events[usize::from(!animates)..])
        };
        for one in &steps {
            apart.with_session(|session| step(session, one)).unwrap();
        }
        whole.with_session(|session| steps.iter().try_for_each(|one| step(session, one))).unwrap();
        surface.now = frame as f64 / 20.;
        let [shown, expected] = [&mut apart, &mut whole].map(|page| {
            let shown = page.step(&[], &[], surface, &mut Lines).unwrap();
            let revision = shown.session.revision() as u32;
            let elements: Vec<_> = (0..shown.session.instances().len()).map(|at| shown.layout.element(at).unwrap()).collect();
            let refreshed = elements.iter().filter(|&&e| shown.layout.described(e).unwrap().1 == revision).count();
            let frames: Vec<_> = elements.iter().map(|&e| shown.layout.layout.tree.n(e).frame).collect();
            (tree(shown.session), frames, format!("{:?}", shown.display.drawing().unwrap().commands), refreshed)
        });
        assert_eq!((&shown.0, &shown.1, &shown.2), (&expected.0, &expected.1, &expected.2), "frame {frame} {steps:?}");
        read += shown.3;
        built += expected.3;
    }
    assert!(read * 2 < built, "{read} of {built}");
}
