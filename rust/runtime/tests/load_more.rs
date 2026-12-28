#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::{Trust, Value},
    page::{Page, Scroll, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: 8., height: 16. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct List<'a> {
    page: Page<'a>,
    surface: Surface,
    scroll: u32,
}

impl List<'_> {
    fn asks(&mut self, events: &[Event<'_>], distance: f64) -> Vec<(String, i64)> {
        self.surface.now += 1. / 60.;
        let scrolls = [Scroll { instance: self.scroll, distance }];
        let scrolls = if distance == 0. { &scrolls[..0] } else { &scrolls };
        let shown = self.page.step(events, scrolls, self.surface, &mut Host).unwrap();
        let values = shown.session.values();
        let asked = shown.session.effects().iter().map(|effect| match effect {
            Effect::Emit { name, args, .. } => {
                assert_eq!(values.string(*name).unwrap(), "asked");
                let Value::Int(size) = args[1] else { panic!() };
                (values.text(args[0]).unwrap().to_owned(), size)
            }
            _ => panic!(),
        });
        asked.collect()
    }
}

#[test]
fn a_list_asks_for_more_once_near_its_end_and_again_after_rows_arrive() {
    let hex = include_str!("fixtures/load-more.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    let data: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let surface = Surface { viewport: Size { width: 320., height: 150. }, ..Surface::default() };
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let shown = page.snapshot().unwrap();
    let scroll = (0..shown.session.instances().len())
        .find(|&i| shown.layout.element(i).is_some_and(|e| shown.layout.layout.n(e).kind == Kind::Scroll))
        .unwrap() as u32;
    let mut list = List { page, surface, scroll };
    let asked = |size| vec![("list".to_owned(), size)];
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[], 540.).is_empty());
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[], 9.).is_empty());
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[], 1.).is_empty());
    assert!(list.page.snapshot().unwrap().moves_on);
    assert_eq!(list.asks(&[], 0.), asked(40));
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[], 40.).is_empty());
    assert!(list.asks(&[Event::Handler("arrive", &[Input::Int(2)])], 0.).is_empty());
    assert_eq!(list.asks(&[], 0.), asked(42));
    assert!(list.asks(&[Event::Handler("arrive", &[Input::Int(40)])], 0.).is_empty());
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[Event::Handler("finish", &[])], 2000.).is_empty());
    assert!(list.asks(&[], 0.).is_empty());
}

#[test]
fn a_page_shows_the_place_it_scrolls_itself_to_in_the_same_frame() {
    let hex = include_str!("fixtures/bound-scroll.txt").trim();
    let digits = (0..hex.len()).step_by(2);
    let data: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let surface = Surface { viewport: Size { width: 320., height: 300. }, ..Surface::default() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let shown = page.step(&[Event::Handler("jump", &[])], &[], surface, &mut Host).unwrap();
    let find = |kind| {
        let elements = (0..shown.session.instances().len()).filter_map(|i| shown.layout.element(i));
        elements.into_iter().find(|&e| shown.layout.layout.n(e).kind == kind).unwrap()
    };
    assert_eq!(shown.layout.layout.offset(find(Kind::Scroll)).y, 120.);
    assert_eq!(shown.layout.layout.n(find(Kind::Rect)).frame.height, 121.);
}

#[test]
fn scroll_only_frames_keep_pagination_and_new_rows_refresh_it() {
    use loom_runtime::{binary::DecodeProfile, document::decode, model::SlotId};
    let hex = include_str!("fixtures/load-more.txt").trim();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i+2],16).unwrap()).collect();
    let doc = decode(&data, DecodeProfile::Bundled).unwrap();
    let size = doc.slots.iter().position(|slot| doc.constants.string(slot.name) == Some("size")).unwrap() as u32;
    let surface = Surface { viewport: Size { width: 320., height: 150. }, ..Surface::default() };
    let page = Page::open_bytes(&data, Trust::App, &[(SlotId(size), Input::Int(1000))], &[], surface, &mut Host).unwrap();
    let shown = page.snapshot().unwrap();
    let scroll = (0..shown.session.instances().len())
        .find(|&i| shown.layout.element(i).is_some_and(|e| shown.layout.layout.n(e).kind == Kind::Scroll))
        .unwrap() as u32;
    let mut list = List { page, surface, scroll };
    let asked = |size| vec![("list".to_owned(), size)];
    for i in 0..256 {
        assert!(list.asks(&[], if i / 8 % 2 == 0 { 8. } else { -8. }).is_empty());
    }
    assert!(list.asks(&[], 30000.).is_empty());
    assert_eq!(list.asks(&[], 0.), asked(1000));
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[Event::Handler("arrive", &[Input::Int(40)])], 0.).is_empty());
    assert!(list.asks(&[], 0.).is_empty());
    assert!(list.asks(&[], 30000.).is_empty());
    assert_eq!(list.asks(&[], 0.), asked(1040));
    assert!(list.asks(&[Event::Handler("finish", &[])], 0.).is_empty());
    assert!(list.asks(&[], 2000.).is_empty());
    assert!(list.asks(&[], 0.).is_empty());
}

impl List<'_> {
    fn batch(&mut self, ids: &[i64], start: usize, edit: bool) {
        use loom_runtime::model::SlotId;
        use loom_runtime::session::ListOp;
        let row = |id, h| [("id", Input::Int(id)), ("h", Input::Int(h))];
        let head = row(-1, if start == 2 { 134 } else { 64 });
        let pins = [row(0, 70), row(1, 70)];
        let pinned = pins.iter().map(|r| Input::Record(r)).collect::<Vec<_>>();
        let records: Vec<_> = ids[start..start + 100].iter().map(|&id| row(id, 64 + id % 9)).collect();
        let rest: Vec<_> = records.iter().map(|r| Input::Record(r)).collect();
        let fields = [
            ("head", Input::List(&[Input::Record(&head)])),
            ("pinned", Input::List(if start == 2 { &pinned } else { &[] })),
            ("rest", Input::List(&rest)),
        ];
        if edit {
            let ops = [ListOp::Splice { at: 0, count: 100, records: &rest }];
            self.asks(
                &[Event::ListOps { slot: SlotId(0), field: Some("rest"), generation: None, ops: &ops }],
                0.,
            );
        } else {
            self.asks(&[Event::Set(SlotId(0), Input::Record(&fields))], 0.);
        }
    }

    fn check_rows(&mut self, ids: &[i64], start: usize, requesting_newer: bool) -> Vec<(i64, f64)> {
        let shown = self.page.snapshot().unwrap();
        let scroll = shown.layout.element(self.scroll as usize).unwrap();
        let offset = shown.layout.layout.offset(scroll).y;
        let mut visible = Vec::new();
        let mut groups = Vec::new();
        for (i, row) in shown.session.instances().iter().enumerate() {
            if let Some((count, _)) = shown.session.lazy_rows(row.identity) {
                groups.push((row.identity, count));
            }
            let (Some(Value::Int(id)), Some(index)) = (row.row_key, row.row_index) else { continue };
            let list = shown.layout.element(row.parent.unwrap() as usize).unwrap();
            let e = shown.layout.element(i).unwrap();
            if let Some((y, _, _)) = shown.layout.visible_row_place(list, index as usize, e) {
                visible.push((id, y));
            }
        }
        assert!(
            offset > 0. || requesting_newer || visible.iter().any(|&(id, _)| id == 0),
            "false top at {start}"
        );
        let (list, index, y) = shown.layout.held_row_in_view(scroll, 0.).unwrap();
        let expected = if start == 2 { &ids[..102] } else { &ids[start..start + 100] };
        let chats: Vec<_> = visible.iter().filter(|r| r.0 >= 0).map(|r| r.0).collect();
        let at = expected.iter().position(|id| *id == chats[0]).unwrap();
        assert_eq!(chats, expected[at..at + chats.len()]);
        let first = visible.first().unwrap();
        let key = self
            .page
            .with_session(|s| s.with_row_keys(list, index as u32..index as u32 + 1, |_, values| values[0]))
            .unwrap();
        assert_eq!(key, Value::Int(first.0));
        assert!((first.1 - y).abs() <= 1.);
        let mut keys = Vec::new();
        for (id, count) in groups {
            self.page
                .with_session(|s| {
                    s.with_row_keys(id, 0..count, |_, values| {
                        keys.extend(values.iter().copied());
                    })
                })
                .unwrap();
        }
        assert_eq!(
            keys,
            std::iter::once(Value::Int(-1)).chain(expected.iter().copied().map(Value::Int)).collect::<Vec<_>>()
        );
        visible
    }
}

fn paged_list() -> Vec<u8> {
    let hex = include_str!("fixtures/paged-list.txt").trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn a_missing_height_estimates_unbuilt_chats_but_an_explicit_zero_stays_collapsed() {
    use loom_runtime::model::SlotId;

    let data = paged_list();
    let surface = Surface { viewport: Size { width: 360., height: 800. }, ..Surface::default() };
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let mut list = List { page, surface, scroll: 0 };
    for (start, mut offset) in [(100, 0.), (0, 7000.)] {
        let records: Vec<_> = (start..start + 198).map(|id| [("id", Input::Int(id))]).collect();
        let mut rest: Vec<_> = records.iter().map(|r| Input::Record(r)).collect();
        rest.push(Input::Record(&[("id", Input::Int(400)), ("h", Input::Int(0))]));
        let fields = [("head", Input::List(&[])), ("pinned", Input::List(&[])), ("rest", Input::List(&rest))];
        if start == 0 {
            list.page.hold_row(Some(0), Some(Input::Int(100)), 0., true).unwrap();
        }
        list.asks(&[Event::Set(SlotId(0), Input::Record(&fields))], 0.);
        for step in [None, Some(70.), Some(-70.)] {
            if let Some(step) = step {
                list.asks(&[], step);
                offset += step;
            }
            let shown = list.page.snapshot().unwrap();
            let scroll = shown.layout.element(0).unwrap();
            assert_eq!(shown.layout.layout.content(scroll).height, 198. * 70.);
            assert_eq!(shown.layout.layout.offset(scroll).y, offset);
        }
    }
}

#[test]
fn delayed_window_swaps_keep_a_chat_in_place_in_both_directions() {
    let data = paged_list();
    let surface = Surface { viewport: Size { width: 360., height: 640. }, ..Surface::default() };
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let mut list = List { page, surface, scroll: 0 };
    let mut ids: Vec<_> = (0..602).collect();
    let mut start = 2;
    list.batch(&ids, start, false);
    list.check_rows(&ids, start, false);
    for sign in [1., -1.] {
        for n in 0..10 {
            let newer = sign < 0.;
            let fling = n % 2 == 1 || n == 0;
            for delta in [17., 53., 410., 1230., 587., if fling { 4800. } else { 270. }] {
                list.asks(&[], sign * delta);
                list.check_rows(&ids, start, newer);
            }
            list.surface.now += 3.5;
            list.asks(&[], 0.);
            let before = list.check_rows(&ids, start, newer);
            let mut chats = before.iter().filter(|r| r.0 >= 2);
            if n == 3 {
                let moved = chats.next().unwrap().0;
                ids.remove(ids.iter().position(|id| *id == moved).unwrap());
                ids.insert(2, moved);
            }
            let &(key, y) = chats.next().unwrap();
            if newer && before[0] == (-1, 0.) {
                list.page.hold_row(Some(list.scroll), Some(Input::Int(key)), y, true).unwrap();
            }
            start = if newer { start - 50 } else { start + 50 };
            list.batch(&ids, start, n % 2 == 1 && start != 2);
            let after = list.check_rows(&ids, start, false);
            let next = after.iter().find(|r| r.0 == key);
            assert!(next.is_some_and(|r| (r.1 - y).abs() <= 1.), "{start}: {key} at {y} became {after:?}");
        }
    }
    list.asks(&[], -10000.);
    assert_eq!(list.check_rows(&ids, start, false)[1].0, 0);
}
