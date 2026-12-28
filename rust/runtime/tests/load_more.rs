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
            Effect::Emit { name, args } => {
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
