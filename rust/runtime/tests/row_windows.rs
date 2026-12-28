#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::identity::InstanceId;
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::session::{Event, Input, Session};
use loom_runtime::values::Error;

const PAGES: &str = include_str!("fixtures/scroll-requests.txt");
const NESTED: &str = include_str!("fixtures/nested-lists.txt");

fn bytes(hex: &str) -> Vec<u8> {
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn pages() -> Vec<Vec<u8>> {
    let hex = PAGES.lines().filter_map(|line| line.strip_prefix("page ").filter(|h| h.starts_with("4c4f")));
    hex.chain([NESTED.trim_end()]).map(bytes).collect()
}

struct Chance(u64);

impl Chance {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

fn picture(session: &Session<'_>) -> Vec<String> {
    let text = |value: Value| session.values().text(value).unwrap();
    let instances = session.instances().iter();
    let mut lines: Vec<_> = instances
        .map(|i| {
            let properties = i.properties.slice(session.properties()).unwrap().iter();
            let properties: Vec<_> = properties
                .map(|p| (p.key, text(p.value), p.action, p.binding))
                .collect();
            let (id, row, key) = (i.identity, i.row_index, i.row_key.map(text));
            let rows = session.lazy_rows(id).map(|(count, _)| count);
            format!("{id:?} {:?} {row:?} {key:?} {:?} {} {properties:?} {rows:?}", i.node, i.parent, i.locals.count)
        })
        .collect();
    lines.push(session.properties().len().to_string());
    lines
}

fn same(moved: &Session<'_>, built: &Session<'_>, place: &str) {
    let (moved, built) = (picture(moved), picture(built));
    for (line, (moved, built)) in moved.iter().zip(&built).enumerate() {
        assert_eq!(moved, built, "{place} line {line}");
    }
    assert_eq!(moved.len(), built.len(), "{place}");
}

fn lists(session: &Session<'_>) -> Vec<(InstanceId, u32)> {
    let ids = session.instances().iter().map(|i| i.identity);
    ids.filter_map(|id| Some((id, session.lazy_rows(id)?.0))).collect()
}

fn other(value: Value) -> Option<Input<'static>> {
    match value {
        Value::Bool(on) => Some(Input::Bool(!on)),
        Value::Int(number) => Some(Input::Int(number ^ 1)),
        Value::Double(number) => Some(Input::Double(number + 1.0)),
        _ => None,
    }
}

#[test]
fn moved_windows_leave_the_page_that_a_full_build_gives() {
    let mut nested = 0;
    for (number, bytes) in pages().iter().enumerate() {
        let open = || Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        for seed in 1..=3 {
            let (mut moved, mut built) = (open(), open());
            let mut chance = Chance(seed * 7919 + number as u64);
            for step in 0..60 {
                let known = lists(&moved);
                assert_eq!(known, lists(&built));
                nested = nested.max(known.len());
                let mut windows = Vec::new();
                for _ in 0..1 + chance.below(3) {
                    let (id, count) = known[chance.below(known.len())];
                    let start = chance.below(count.min(60) as usize) as u32;
                    let end = (start + chance.below(9) as u32).min(count);
                    let kept = (0..chance.below(3)).filter(|_| count > 0);
                    let kept: Vec<_> = kept.map(|_| chance.below(count as usize) as u32).collect();
                    windows.push((id, start..end, kept));
                }
                let events: Vec<_> = windows
                    .iter()
                    .map(|(id, range, kept)| Event::RowsWith(*id, range.clone(), kept))
                    .collect();
                moved.step(&events).unwrap();
                built.step(&events).unwrap();
                built.step(&[Event::Refresh]).unwrap();
                same(&moved, &built, &format!("page {number} seed {seed} step {step}"));
                if chance.below(4) == 0 {
                    let slot = chance.below(moved.state().len());
                    if let Some(input) = other(moved.state()[slot]) {
                        moved.step(&[Event::Set(SlotId(slot as u32), input)]).unwrap();
                        built.step(&[Event::Set(SlotId(slot as u32), input)]).unwrap();
                        same(&moved, &built, &format!("page {number} seed {seed} step {step} slot {slot}"));
                    }
                }
            }
        }
    }
    assert!(nested > 8);
}

#[test]
fn a_nested_window_can_split_a_kept_row_or_remove_its_last_child() {
    let bytes = bytes(NESTED.trim());
    let mut page = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let outer = lists(&page)[0].0;
    page.step(&[Event::Rows(outer, 1..3)]).unwrap();
    let inner = lists(&page)[1].0;
    page.step(&[Event::Rows(inner, 0..2)]).unwrap();
    page.step(&[Event::Rows(outer, 0..4), Event::Rows(inner, 1..3)]).unwrap();
    assert_eq!(page.reused_instances(), &[10..18, 22..27, 16..18]);
    page.step(&[Event::Rows(outer, 0..3), Event::Rows(inner, 0..2)]).unwrap();
    assert_eq!(page.reused_instances(), &[4..9, 10..10, 22..27, 19..21]);
}

#[test]
fn a_window_that_fails_leaves_the_page_as_it_was() {
    let pages = pages();
    let page = &pages[0];
    let mut session =
        Session::open(decode(page, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (id, count) = lists(&session)[0];
    session.step(&[Event::Rows(id, 0..8)]).unwrap();
    let before = picture(&session);
    let failed = session.step(&[Event::Rows(id, 4..12), Event::Rows(id, 0..count + 1)]);
    assert_eq!(failed, Err(Error::InvalidReference));
    assert_eq!(picture(&session), before);
    session.step(&[Event::Rows(id, 4..12)]).unwrap();
    assert_eq!(session.lazy_rows(id), Some((count, 4..12)));
}

#[test]
fn sliding_forward_and_backward_with_retained_rows_matches_full_build() {
    for (number, bytes) in pages().iter().enumerate() {
        let open = || Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut moved, mut built) = (open(), open());
        let known = lists(&moved);
        let Some(&(id, count)) = known.iter().max_by_key(|&&(_, c)| c) else {
            continue;
        };
        if count < 12 {
            continue;
        }
        let width = 6u32.min(count / 2);
        let mut steps: Vec<(std::ops::Range<u32>, Vec<u32>)> = Vec::new();
        let mut start = 0;
        while start + width <= count.min(30) {
            let retained = if start >= 2 { vec![0] } else { vec![] };
            steps.push((start..start + width, retained));
            start += 2;
        }
        while start >= 2 {
            start -= 2;
            let retained = if start >= 2 { vec![0] } else { vec![] };
            steps.push((start..start + width, retained));
        }
        steps.push((0..0, vec![]));
        steps.push((2..2 + width, vec![0, count - 1]));
        for (at, (range, retained)) in steps.into_iter().enumerate() {
            let events = [Event::RowsWith(id, range, &retained)];
            moved.step(&events).unwrap();
            built.step(&events).unwrap();
            built.step(&[Event::Refresh]).unwrap();
            same(&moved, &built, &format!("page {number} slide step {at}"));
        }
    }
}
