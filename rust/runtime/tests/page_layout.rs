#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::session::{Event, Input, Session};
use loom_runtime::values::Values;

const PAGE: &[u8] = include_bytes!("../../../Tests/Fixtures/format/format.v6.loomb");
const STRIP: &str = "4c4f4f4d040003000178047365656e0002010300020300000201020103010100030206000101000101041100020a00038c010b000328001000022700060903000302030403060308030a030c030e031028010001000100010100030001011e0004e40003000a000390030b00032824030001020300000700";
const CHAT: &str = "4c4f4f4d040006000167056669727374016e06626f74746f6d076561726c696572000301000203000303900300040301010102090f02010200090200000306060400030006050808000378070900032803010100033c06010101000103041100010b01020010000227010028010101000d00010100030001010c000255000504e500030001020301050000000700";
const TAP: u16 = 35;

#[derive(Default)]
struct Cells {
    asked: usize,
    size_only: bool,
}

impl TextHost for Cells {
    fn text_size_only(&self) -> bool {
        self.size_only
    }

    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        self.asked += 1;
        let columns = ((max_width.clamp(0.0, 8e6) / 8.0) as usize).max(1);
        let count = item.text.encode_utf16().count();
        TextAnswer {
            size: Size {
                width: columns.min(count) as f64 * 8.0,
                height: count.div_ceil(columns).max(1) as f64 * 16.0,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

fn frames(page: &PageLayout, session: &Session<'_>) -> Vec<[u64; 4]> {
    (0..session.instances().len())
        .map(|i| {
            let f = page.layout.n(page.element(i).unwrap()).frame;
            [f.x, f.y, f.width, f.height].map(f64::to_bits)
        })
        .collect()
}

fn fresh(session: &Session<'_>, viewport: Size) -> Vec<[u64; 4]> {
    let mut page = PageLayout::default();
    page.layout.scale = 1.0;
    page.layout(session, &mut Cells::default(), viewport).unwrap();
    frames(&page, session)
}

fn bytes(hex: &str) -> Vec<u8> {
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn scroll_of(page: &PageLayout, session: &Session<'_>) -> u32 {
    let elements = (0..session.instances().len()).map(|i| page.element(i).unwrap());
    let mut scrolls =
        elements.filter(|&e| matches!(page.layout.n(e).kind, Kind::Scroll | Kind::HScroll));
    scrolls.next().unwrap()
}

fn tap(session: &mut Session<'_>) {
    let instance = session
        .instances()
        .iter()
        .position(|i| {
            let props = i.properties.slice(session.properties()).unwrap();
            props.iter().any(|p| p.key == TAP && p.action.is_some())
        })
        .unwrap() as u32;
    session.step(&[Event::Activate { instance, property: TAP }]).unwrap();
}

#[test]
fn a_page_updated_in_place_has_the_frames_of_a_fresh_page() {
    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.layout.scale = 1.0;
    let mut host = Cells::default();
    let mut seen = Vec::new();
    for (step, width) in [400.0, 400.0, 90.0, 40.0, 400.0].into_iter().enumerate() {
        let viewport = Size { width, height: 700.0 };
        page.layout(&session, &mut host, viewport).unwrap();
        assert_eq!(frames(&page, &session), fresh(&session, viewport), "step {step}");
        seen.push(frames(&page, &session));
        tap(&mut session);
    }
    assert_ne!(seen[0], seen[1], "the tap changes the layout");
}

#[test]
fn size_only_hosts_need_no_second_measurement_for_placement() {
    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let session = Session::open(document, Trust::App).unwrap();
    let run = |size_only| {
        let mut host = Cells { size_only, ..Default::default() };
        let mut page = PageLayout::default();
        page.layout.scale = 2.0;
        page.layout.right_to_left = true;
        let mut seen = Vec::new();
        for width in [400.0, 40.0, 400.0] {
            page.layout(&session, &mut host, Size { width, height: 700.0 }).unwrap();
            seen.push(frames(&page, &session));
        }
        (host.asked, seen)
    };
    let (all, placed) = run(false);
    let (sizes, measured) = run(true);
    assert!(sizes > 0 && sizes < all, "{sizes} of {all}");
    assert_eq!(measured, placed);
}

#[test]
fn an_idle_frame_measures_and_places_nothing() {
    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut host = Cells::default();
    let viewport = Size { width: 400.0, height: 700.0 };
    page.layout(&session, &mut host, viewport).unwrap();
    let asked = host.asked;
    let work = (page.layout.measure_count, page.layout.arrange_count);
    assert!(asked > 0);
    page.layout(&session, &mut host, viewport).unwrap();
    assert_eq!(host.asked, asked);
    assert_eq!((page.layout.measure_count, page.layout.arrange_count), work);
}

#[test]
fn a_strip_from_right_to_left_tells_the_page_how_far_it_is_from_the_right() {
    let data = bytes(STRIP);
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.layout.right_to_left = true;
    let mut host = Cells::default();
    let viewport = Size { width: 300.0, height: 400.0 };
    page.show(&mut session, &mut host, viewport).unwrap();
    let strip = scroll_of(&page, &session);
    assert_eq!(page.layout.offset(strip).x, 330.0);
    assert_eq!(session.state()[..2], [Value::Int(0), Value::Int(0)]);
    page.scroll_by(strip, -100.0);
    page.show(&mut session, &mut host, viewport).unwrap();
    assert_eq!(page.layout.offset(strip).x, 230.0);
    assert_eq!(session.state()[..2], [Value::Int(100), Value::Int(1)]);
}

fn field(values: Values<'_>, record: Value, name: &str) -> i64 {
    let Value::Record(id) = record else { panic!("no geometry") };
    let (keys, fields) = values.record(id).unwrap();
    let at = keys.iter().position(|&k| values.string(k).unwrap() == name).unwrap();
    values.integer(fields[at]).unwrap()
}

#[test]
fn shown_rows_keep_their_place_when_rows_are_added_above_and_far_rows_are_measured() {
    let data = bytes(CHAT);
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.layout.scale = 2.0;
    page.row_keep = Some(4.0);
    let mut host = Cells::default();
    let viewport = Size { width: 300.0, height: 400.0 };
    let mut seen = Vec::new();
    for step in 0..4 {
        match step {
            1 | 3 => {
                let list = scroll_of(&page, &session);
                page.scroll_by(list, if step == 1 { -1500.0 } else { -1000.0 });
            }
            2 => session.step(&[Event::Handler("earlier", &[])]).unwrap(),
            _ => {}
        }
        for _ in 0..2 {
            page.show(&mut session, &mut host, viewport).unwrap();
        }
        let geometry = session.state()[0];
        seen.push(["contentHeight", "fromBottom", "y"].map(|f| field(session.values(), geometry, f)));
    }
    assert_eq!(
        seen,
        [[11520, 0, 11120], [10840, 940, 9500], [12640, 940, 11300], [12120, 1580, 10140]]
    );
}

#[test]
fn calm_scroll_without_new_rows_skips_relayout_and_still_fetches_across_window_edges() {
    let data = bytes(CHAT);
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.layout.scale = 2.0;
    page.row_keep = Some(4.0);
    let mut host = Cells::default();
    let viewport = Size { width: 300.0, height: 400.0 };
    page.show(&mut session, &mut host, viewport).unwrap();
    let list = scroll_of(&page, &session);
    assert!(page.scroll_by(list, -100.0));
    page.show(&mut session, &mut host, viewport).unwrap();
    assert!(page.scroll_by(list, 60.0));
    page.show(&mut session, &mut host, viewport).unwrap();
    let counts = (page.layout.measure_count, page.layout.arrange_count, page.layout.move_count);
    let start_y = page.layout.offset(list).y;
    for delta in [-10.0, 10.0, -10.0, 10.0] {
        assert!(page.scroll_by(list, delta));
        page.show(&mut session, &mut host, viewport).unwrap();
        assert_eq!(
            field(session.values(), session.state()[0], "y") as f64,
            page.layout.offset(list).y
        );
    }
    assert_eq!(page.layout.offset(list).y, start_y);
    assert_eq!(
        (page.layout.measure_count, page.layout.arrange_count, page.layout.move_count),
        counts
    );
    assert!(page.scroll_by(list, -1500.0));
    page.show(&mut session, &mut host, viewport).unwrap();
    assert!(page.layout.measure_count > counts.0);
    assert!(page.layout.offset(list).y < start_y);
}

#[test]
fn incremental_join_and_row_slots_match_full_sync_across_window_slides() {
    let scroll_pages = include_str!("fixtures/scroll-requests.txt");
    let nested = include_str!("fixtures/nested-lists.txt");
    let fixtures: Vec<Vec<u8>> = scroll_pages
        .lines()
        .filter_map(|line| line.strip_prefix("page ").filter(|h| h.starts_with("4c4f")))
        .chain([nested.trim_end()])
        .map(bytes)
        .collect();
    let snapshot = |page: &PageLayout, session: &Session<'_>| {
        let tree = &page.layout.tree;
        let instances = session.instances();
        let mut out = Vec::with_capacity(instances.len());
        for i in 0..instances.len() {
            let e = page.element(i).unwrap();
            let children: Vec<u32> = tree
                .children(e)
                .iter()
                .map(|&c| page.instance(c).unwrap())
                .collect();
            let row = tree.n(e).row;
            let lazy = if tree.is_lazy(e) {
                Some(
                    tree.rows(e)
                        .elements
                        .iter()
                        .map(|&r| if r == loom_runtime::layout::tree::NIL { None } else { page.instance(r) })
                        .collect::<Vec<_>>(),
                )
            } else {
                None
            };
            out.push((children, row, lazy, *tree.style(e)));
        }
        out
    };
    for (number, data) in fixtures.iter().enumerate() {
        let mut session = Session::open(decode(data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.sync(&session).unwrap();
        let lists: Vec<_> = session
            .instances()
            .iter()
            .filter_map(|i| Some((i.identity, session.lazy_rows(i.identity)?.0)))
            .collect();
        let Some(&(id, count)) = lists.iter().max_by_key(|&&(_, c)| c) else {
            continue;
        };
        if count < 10 {
            continue;
        }
        let width = 5u32.min(count / 2);
        let mut slides: Vec<(std::ops::Range<u32>, Vec<u32>)> = Vec::new();
        let mut start = 0;
        while start + width <= count.min(24) {
            let kept = if start >= 2 { vec![0] } else { vec![] };
            slides.push((start..start + width, kept));
            start += 2;
        }
        while start >= 2 {
            start -= 2;
            let kept = if start >= 2 { vec![0] } else { vec![] };
            slides.push((start..start + width, kept));
        }
        slides.push((0..0, vec![]));
        slides.push((3..3 + width, vec![0, count - 1]));
        for (step, (range, kept)) in slides.into_iter().enumerate() {
            session.step(&[Event::RowsWith(id, range, &kept)]).unwrap();
            page.sync(&session).unwrap();
            let mut oracle = PageLayout::default();
            oracle.sync(&session).unwrap();
            assert_eq!(
                snapshot(&page, &session),
                snapshot(&oracle, &session),
                "page {number} step {step}"
            );
        }
    }
}

#[test]
fn constant_ink_cache_invalidates_on_wear_and_theme_reset() {
    use loom_runtime::display::{Display, Grid, Theme};
    let document = decode(PAGE, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let viewport = Size { width: 320.0, height: 240.0 };
    let mut page = PageLayout::default();
    page.layout.scale = 1.0;
    page.theme = Theme::standard(false);
    page.layout(&session, &mut Cells::default(), viewport).unwrap();
    let mut got = Display::default();
    page.display(viewport, Grid::default(), &mut got);

    page.wear(Theme::standard(true), &session).unwrap();
    page.layout(&session, &mut Cells::default(), viewport).unwrap();
    page.display(viewport, Grid::default(), &mut got);

    let mut fresh_dark = PageLayout::default();
    fresh_dark.layout.scale = 1.0;
    fresh_dark.theme = Theme::standard(true);
    fresh_dark.layout(&session, &mut Cells::default(), viewport).unwrap();
    let mut want = Display::default();
    fresh_dark.display(viewport, Grid::default(), &mut want);
    assert_eq!(got.ops, want.ops);

    page.theme = Theme::standard(false);
    session.step(&[Event::Refresh]).unwrap();
    page.layout(&session, &mut Cells::default(), viewport).unwrap();
    page.display(viewport, Grid::default(), &mut got);

    let mut fresh_light = PageLayout::default();
    fresh_light.layout.scale = 1.0;
    fresh_light.theme = Theme::standard(false);
    fresh_light.layout(&session, &mut Cells::default(), viewport).unwrap();
    fresh_light.display(viewport, Grid::default(), &mut want);
    assert_eq!(got.ops, want.ops);

    page.theme.forget_inks();
    session.step(&[Event::Refresh]).unwrap();
    page.layout(&session, &mut Cells::default(), viewport).unwrap();
    page.display(viewport, Grid::default(), &mut got);
    assert_eq!(got.ops, want.ops);
}

#[test]
fn sticky_grid_headers_cover_hosted_cells_until_the_next_section_pushes_them_away() {
    use loom_runtime::display::{Display, Grid, Scene, Stage, Step};

    let data = bytes("4c4f4f4d0a00040008696e66696e697479037265640463656c6c00000000020102000702000003000605120c07020000030a060500081100050b0003280d00050111000502c600028800020013000001001700031d0005030a0003500b0003500013000001020f00012601010201031000022700060a03000302030403060308030a030c030e0310031228010001040d00032200030401000300c500035001050c00000106070000070000");
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let viewport = Size { width: 100.0, height: 80.0 };
    let mut display = Display::default();
    let mut host = Cells::default();
    page.show(&mut session, &mut host, viewport).unwrap();
    let scroll = scroll_of(&page, &session);
    let mut scene = Scene::default();
    let cases: &[(f64, &[f64])] = &[
        (0.0, &[0.0]),
        (40.0, &[60.0, 0.0]),
        (50.0, &[10.0, -10.0]),
        (20.0, &[0.0]),
        (-110.0, &[0.0]),
    ];
    for &(delta, expected) in cases {
        page.scroll_by(scroll, delta);
        page.show(&mut session, &mut host, viewport).unwrap();
        page.display_at(Stage::at(0.0), viewport, Grid::default(), &mut display);
        let kind = |e| page.layout.n(e).kind;
        let headers: Vec<_> = display.layers.iter()
            .filter(|l| kind(l.element) == Kind::Rect)
            .map(|l| l.frame.y)
            .collect();
        assert_eq!(headers, expected);
        assert!(page.display_scene(&display, &mut scene));
        let drawn: Vec<_> = scene.commands.iter().filter_map(|c| match c.step {
            Step::Fill { shell, .. } if kind(c.element) == Kind::Rect => Some(shell.frame.y),
            _ => None,
        }).collect();
        assert_eq!(drawn, expected);
        if delta > 0.0 {
            assert_eq!(kind(display.layers.last().unwrap().element), Kind::Rect);
            let last = scene.commands.iter().rposition(|c| kind(c.element) == Kind::Rect).unwrap();
            assert!(scene.commands[..last].iter().any(|c| kind(c.element) == Kind::Media));
            assert!(!scene.commands[last..].iter().any(|c| kind(c.element) == Kind::Media));
        }
    }
}

#[test]
fn a_distant_header_still_triggers_release_at_the_inner_boundary() {
    let data = bytes("4c4f4f4d04000100000000020102000502000003280604000300060500081100020b0003508800020013000001001100010b0003500013000001020f00012601010201031000022700061803000302030403060308030a030c030e03100312031403160318031a031c031e03200322032403260328032a032c032e28010001040d00010100030001050c000001060700000700");
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.row_keep = Some(1.0);
    let viewport = Size { width: 160.0, height: 80.0 };
    let mut host = Cells::default();
    page.show(&mut session, &mut host, viewport).unwrap();
    let scroll = scroll_of(&page, &session);
    let id = session.instances().iter()
        .find(|i| session.lazy_rows(i.identity).is_some())
        .unwrap().identity;
    let steps: &[(f64, std::ops::Range<u32>, &[u32])] = &[
        (400.0, 9..14, &[0]),
        (80.0, 9..16, &[0]),
        (1.0, 10..16, &[0]),
        (1.0, 10..16, &[0]),
        (-2.0, 10..16, &[0]),
        (360.0, 20..24, &[]),
    ];
    for (delta, range, retained) in steps {
        page.scroll_by(scroll, *delta);
        page.show(&mut session, &mut host, viewport).unwrap();
        assert_eq!(session.lazy_rows(id), Some((24, range.clone())));
        assert_eq!(session.retained_rows(id), Some(*retained));
    }
}

fn built(page: &PageLayout, session: &Session<'_>) -> usize {
    (0..session.instances().len()).filter(|&i| page.element(i).is_some()).count()
}

#[test]
fn a_chat_opens_with_the_rows_in_sight_and_builds_the_rest_in_the_next_frame() {
    let data = bytes(CHAT);
    let viewport = Size { width: 300.0, height: 400.0 };
    let open = |later: bool| {
        let session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.layout.scale = 2.0;
        page.row_keep = Some(4.0);
        page.builds_rows_later = later;
        (session, page)
    };
    let (mut now, mut whole) = open(false);
    whole.show(&mut now, &mut Cells::default(), viewport).unwrap();
    assert!(!whole.awaits_rows());
    for scrolls in [false, true] {
        let (mut later, mut page) = open(true);
        page.show(&mut later, &mut Cells::default(), viewport).unwrap();
        let first = built(&page, &later);
        assert!(page.awaits_rows());
        assert!(first < built(&whole, &now));
        page.show(&mut later, &mut Cells::default(), viewport).unwrap();
        assert_eq!(built(&page, &later), first);
        if scrolls {
            let list = scroll_of(&page, &later);
            assert!(page.scroll_by(list, -10.0));
        }
        page.build_more_rows();
        page.show(&mut later, &mut Cells::default(), viewport).unwrap();
        assert!(!page.awaits_rows());
        if !scrolls {
            assert_eq!(frames(&page, &later), frames(&whole, &now));
            let (a, b) = (scroll_of(&page, &later), scroll_of(&whole, &now));
            assert_eq!(page.layout.offset(a), whole.layout.offset(b));
        }
    }
}

#[test]
fn settling_lazy_rows_invalidates_without_layout_boundaries_like_swift() {
    let raw = bytes("4c4f4f4d04000400056974656d733d3031323334353637383930313233343536373839303132333435363738393031323334353637383930313233343536373839303132333435363738392006626f74746f6d000101062803000302030403060308030a030c030e03100312031403160318031a031c031e03200322032403260328032a032c032e03300332033403360338033a033c033e03400342034403460348034a034c034e00030101000102000300050202000a0200061100020a00038c030b000370000300010001020010000227010028010101010d00010100030001020c000255000503100003020103000003010003000a0003000b0003f80a0200040500000700");
    let document = decode(&raw, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.show(&mut session, &mut Cells::default(), Size { width: 400.0, height: 700.0 }).unwrap();
    let scroll = scroll_of(&page, &session);
    assert_eq!(page.layout.content(scroll), Size { width: 400.0, height: 10064.0 });
    assert_eq!(page.layout.offset(scroll).y, 9420.0);
}

#[test]
fn pose_update_keeps_prior_zero_sign_like_swift() {
    for hex in [
        "4c4f4f4d0400030004666c69700178000201010203000002060100080400030207050003000a010a0100080700040000000000e05840010106020501070a00040000000000e058400101060200020300030001002c01012d000300000200020a0003c8010b0003c80101000100000700",
        "4c4f4f4d0400030004666c69700178000201010203000003060100080400030207050003000a010a0100080700040000000000e05840010106020501070a00040000000000e058400101060201010000050300030001002c01012d000300001100020a0003020b0003020013000001010f000126010201020200020a0003c8010b0003c8010200030400000700",
    ] {
        let raw = bytes(hex);
        let document = decode(&raw, DecodeProfile::Bundled).unwrap();
        let mut session = Session::open(document, Trust::App).unwrap();
        let mut page = PageLayout::default();
        let viewport = Size { width: 200.0, height: 200.0 };
        page.show(&mut session, &mut Cells::default(), viewport).unwrap();
        let text = page.element(1).unwrap();
        assert_eq!(page.pose(text).offset[0].to_bits(), 0.0_f64.to_bits());
        session.step(&[Event::Set(SlotId(0), Input::Bool(true))]).unwrap();
        page.show(&mut session, &mut Cells::default(), viewport).unwrap();
        assert_eq!(page.pose(text).offset[0].to_bits(), 0.0_f64.to_bits());
    }
}

#[test]
fn a_scroll_area_with_no_whole_row_in_view_is_still_told_by_its_rows() {
    let data = bytes(include_str!("fixtures/row-in-view.txt").trim());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let viewport = Size { width: 300.0, height: 560.0 };
    page.show(&mut session, &mut Cells::default(), viewport).unwrap();
    let elements = (0..session.instances().len()).map(|i| page.element(i).unwrap());
    let scrolls: Vec<_> = elements.filter(|&e| matches!(page.layout.n(e).kind, Kind::Scroll | Kind::HScroll)).collect();
    let [chat, pairs, empty, two, grid, across] = scrolls[..] else { panic!("{} scroll areas", scrolls.len()) };
    let mut seen_at = |session: &mut Session<'_>, scroll: u32, y: f64| {
        page.show(session, &mut Cells::default(), viewport).unwrap();
        page.scroll_by(scroll, y - page.layout.offset(scroll).y);
        page.show(session, &mut Cells::default(), viewport).unwrap();
        assert_eq!(page.layout.offset(scroll).y, y);
        page.row_in_view(scroll)
    };
    let row = |seen: Option<(u32, usize, f64)>| seen.map(|(_, row, place)| (row, place));
    assert_eq!(row(seen_at(&mut session, chat, 1140.0)), Some((57, 0.0)));
    assert_eq!(row(seen_at(&mut session, chat, 1130.0)), Some((57, 10.0)));
    session.step(&[Event::Handler("answer", &[Input::Int(900)])]).unwrap();
    assert_eq!(row(seen_at(&mut session, chat, 1180.0)), Some((59, 0.0)));
    for (y, place) in [(1190.0, 10.0), (1200.0, 0.0), (1500.0, -300.0), (2000.0, -800.0)] {
        assert_eq!(row(seen_at(&mut session, chat, y)), Some((60, place)), "{y}");
    }
    session.step(&[Event::Handler("answer", &[Input::Int(1300)])]).unwrap();
    assert_eq!(row(seen_at(&mut session, chat, 2400.0)), Some((60, -1200.0)));
    assert_eq!(row(seen_at(&mut session, pairs, 2360.0)), Some((59, 0.0)));
    assert_eq!(row(seen_at(&mut session, pairs, 2365.0)), Some((60, 35.0)));
    assert_eq!(row(seen_at(&mut session, pairs, 2700.0)), Some((60, -300.0)));
    assert_eq!(seen_at(&mut session, empty, 200.0), None);
    let first = seen_at(&mut session, two, 0.0).unwrap();
    let gap = seen_at(&mut session, two, 1300.0).unwrap();
    assert_eq!(gap, (first.0, 60, -100.0));
    let second = seen_at(&mut session, two, 1700.0).unwrap();
    assert_eq!((second.1, second.2), (0, 0.0));
    assert_ne!(second.0, first.0);
    assert_eq!(seen_at(&mut session, two, 1990.0), Some((second.0, 29, 0.0)));
    assert_eq!(seen_at(&mut session, two, 2100.0), Some((second.0, 30, -100.0)));
    assert_eq!(seen_at(&mut session, two, 2900.0), Some((second.0, 60, -110.0)));
    assert_eq!(row(seen_at(&mut session, grid, 640.0)), Some((48, 0.0)));
    assert_eq!(row(seen_at(&mut session, grid, 650.0)), Some((50, 30.0)));
    assert_eq!(row(seen_at(&mut session, grid, 900.0)), Some((50, -220.0)));
    page.scroll_by(across, 1250.0);
    page.show(&mut session, &mut Cells::default(), viewport).unwrap();
    assert_eq!(page.row_in_view(across), None);
}
