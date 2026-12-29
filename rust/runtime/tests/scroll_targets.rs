#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::host::{Binding, Effect, Kind as Call};
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::flights::Moment;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::request::{
    Aim, Anchor, Destination, ScrollRequest, Seen, element_offset, row_offset,
};
use loom_runtime::layout::tree::Point;
use loom_runtime::model::{Frame, SlotId, Trust};
use loom_runtime::session::{Event, Input, Session};

const PAGES: &str = include_str!("fixtures/scroll-pages.txt");
const VIEWPORT: Size = Size { width: 200.0, height: 200.0 };

struct Cells;

impl TextHost for Cells {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn page(name: &str) -> Vec<u8> {
    let line = PAGES.lines().find(|l| l.split(' ').next() == Some(name)).unwrap();
    let hex = &line[name.len() + 1..];
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn element(layout: &PageLayout, session: &Session<'_>, id: &str) -> u32 {
    let elements = (0..session.instances().len()).map(|i| layout.element(i).unwrap());
    elements.into_iter().find(|&e| layout.id(session, e) == id).unwrap()
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

#[test]
fn offsets_edges_elements_and_reveals_have_the_destinations_of_swift() {
    let bytes = page("dest");
    for mirrored in [false, true] {
        let mut session =
            Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut layout = PageLayout::default();
        layout.layout.right_to_left = mirrored;
        session.show(&mut layout, &mut Cells, VIEWPORT).unwrap();
        let of = |name| element(&layout, &session, name);
        let (list, strip, row, cell) = (of("list"), of("strip"), of("row"), of("cell"));
        let check = |layout: &PageLayout, e, aim, expected: Option<(u32, f64, bool)>| {
            let expected = expected.map(|(scroll, offset, sticks_to_bottom)| Destination {
                scroll,
                offset,
                sticks_to_bottom,
                animate: true,
            });
            assert_eq!(layout.destination(aim, e, None), expected, "{aim:?}");
        };
        let anchor = |name, offset| Aim::Anchor(Anchor::named(name), offset);
        let (along, back) = if mirrored { (370.0, 395.0) } else { (30.0, 45.0) };
        check(&layout, list, Aim::Offset(30.0), Some((list, 30.0, false)));
        check(&layout, strip, Aim::Offset(30.0), Some((strip, along, false)));
        check(&layout, row, Aim::Offset(30.0), None);
        let (start, end) = if mirrored { (400.0, 0.0) } else { (0.0, 400.0) };
        check(&layout, list, anchor("top", 7.0), Some((list, 0.0, false)));
        check(&layout, list, anchor("bottom", 7.0), Some((list, 600.0, true)));
        check(&layout, strip, anchor("leading", 0.0), Some((strip, start, false)));
        check(&layout, strip, anchor("trailing", 0.0), Some((strip, end, false)));

        if !mirrored {
            check(&layout, row, anchor("top", 5.0), Some((list, 205.0, false)));
            check(&layout, row, anchor("bottom", 0.0), Some((list, 100.0, false)));
            check(&layout, cell, anchor("center", 0.0), Some((strip, 100.0, false)));
            check(&layout, row, Aim::Reveal(12.0), Some((list, 188.0, false)));
            check(&layout, cell, Aim::Reveal(12.0), None);
            layout.layout.own_scroll(list).offset.y = 130.0;
            check(&layout, row, anchor("top", 5.0), Some((list, 205.0, false)));
            check(&layout, row, anchor("", 5.0), None);
            layout.layout.own_scroll(list).offset.y = 170.0;
            check(&layout, cell, Aim::Reveal(12.0), Some((list, 138.0, false)));
            check(&layout, list, Aim::Reveal(0.0), None);
            let scroll = layout.layout.own_scroll(list);
            (scroll.offset.y, scroll.inset_top) = (300.0, 20.0);
            let minimal = |previous| layout.destination(Aim::Minimal { top: true, previous }, row, None);
            let to = |offset, animate| Some(Destination { scroll: list, offset, sticks_to_bottom: false, animate });
            assert_eq!([minimal(10.0), minimal(190.0)], [to(170.0, true), to(0.0, false)]);
            layout.layout.own_scroll(list).inset_top = 0.0;
        }
        layout.layout.own_scroll(list).offset.y = 60.0;
        layout.layout.own_scroll(strip).offset.x = if mirrored { 380.0 } else { 60.0 };
        check(&layout, list, Aim::By(-15.0), Some((list, 45.0, false)));
        check(&layout, strip, Aim::By(-15.0), Some((strip, back, false)));
        check(&layout, row, Aim::By(10.0), None);
    }
}

#[test]
fn a_wide_element_from_right_to_left_shows_its_leading_end() {
    for current in [0.0, 400.0] {
        let seen = Seen {
            viewport: frame(0.0, 0.0, 100.0, 40.0),
            offset: Point { x: current, y: 0.0 },
            size: Size { width: 100.0, height: 40.0 },
            insets: [0.0; 2],
        };
        let e = frame(200.0 - current, 0.0, 150.0, 40.0);
        assert_eq!(element_offset(e, seen, true, true, Anchor::Nearest, 0.0), Some(250.0));
    }
}

#[test]
fn a_shown_row_stays_and_a_hidden_one_goes_under_the_inset() {
    let mut seen = Seen {
        viewport: frame(0.0, 10.0, 200.0, 100.0),
        offset: Point { x: 0.0, y: 50.0 },
        size: Size { width: 200.0, height: 100.0 },
        insets: [10.0; 2],
    };
    assert_eq!(row_offset(frame(0.0, 20.0, 200.0, 30.0), seen, 4.0), None);
    assert_eq!(row_offset(frame(0.0, 90.0, 200.0, 30.0), seen, 4.0), Some(116.0));

    seen.viewport.y = 0.0;
    seen.offset.y = 40.0;
    let row = frame(0.0, 120.0, 200.0, 20.0);
    assert_eq!(element_offset(row, seen, false, false, Anchor::Center, 5.0), Some(125.0));

    let seen = Seen {
        viewport: frame(0.0, 0.0, 100.0, 50.0),
        offset: Point { x: 20.0, y: 0.0 },
        size: Size { width: 100.0, height: 50.0 },
        insets: [0.0; 2],
    };
    let cell = frame(150.0, 0.0, 40.0, 20.0);
    assert_eq!(element_offset(cell, seen, true, true, Anchor::Start, 8.0), Some(102.0));
    assert_eq!(element_offset(cell, seen, true, false, Anchor::Start, 8.0), Some(178.0));
}

#[test]
fn a_page_asks_with_its_own_words_and_a_hidden_view_is_no_target() {
    let bytes = page("hidden");
    let names = [("scroll.to", 1, 4), ("scroll.by", 2, 3), ("scroll.toOffset", 2, 3), ("scroll.reveal", 1, 3)];
    let actions = names.map(|(name, min_arguments, max_arguments)| Binding {
        name,
        kind: Call::Action,
        access: Trust::App,
        min_arguments,
        max_arguments,
        replies: &[],
    });
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open_with_host(document, Trust::App, &[], &actions).unwrap();
    let mut layout = PageLayout::default();
    session.show(&mut layout, &mut Cells, VIEWPORT).unwrap();
    session.step(&[Event::Handler("ask", &[])]).unwrap();
    let functions = &session.document().functions;
    let mut asked = Vec::new();
    for effect in session.effects() {
        let Effect::Action { function, args, .. } = effect else { continue };
        let name = session.document().constants.string(functions[*function as usize]).unwrap();
        asked.extend(ScrollRequest::read(session.values(), name, args).unwrap());
    }
    let ask = |id: &str, aim, animated| ScrollRequest { id: id.to_owned(), aim, animated };
    let expected = [
        ask("row", Aim::Anchor(Anchor::Center, 12.0), false),
        ask("list", Aim::Anchor(Anchor::Nearest, 0.0), true),
        ask("list", Aim::By(-40.0), false),
        ask("list", Aim::Offset(125.0), true),
        ask("row", Aim::Reveal(16.0), true),
        ask("row", Aim::Reveal(0.0), true),
    ];
    assert_eq!(asked, expected);

    let list = element(&layout, &session, "list");
    layout.layout.own_scroll(list).offset.y = 20.0;
    let moment = Moment { now: 1.0, reduces_motion: false };
    for (id, place) in [("nested", 20.0), ("nobody", 20.0), ("shown", 0.0)] {
        let request = ask(id, Aim::Anchor(Anchor::Start, 0.0), false);
        assert_eq!(layout.scroll_moved_by(&mut session, &request).unwrap().is_some(), id == "shown", "{id}");
        layout.scroll_to(request);
        let moved = layout.move_scrolls(&mut session, &mut Cells, VIEWPORT, moment).unwrap();
        assert!(!moved.moves_on && moved.turns.is_empty());
        assert_eq!(layout.layout.offset(list).y, place, "{id}");
    }
}

#[test]
fn broken_numbers_ask_for_nothing() {
    use loom_runtime::model::Value;
    let bytes = page("dest");
    let session =
        Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let list = session.instances().iter().find_map(|i| {
        let props = i.properties.slice(session.properties()).unwrap();
        props.iter().find(|p| p.key == 48).map(|p| p.value)
    });
    let list = list.unwrap();
    let read = |name, args: &[Value]| ScrollRequest::read(session.values(), name, args).unwrap();
    let (bad, no) = (Value::Double(f64::NAN), Value::Double(f64::INFINITY));
    assert_eq!(read("scroll.to", &[]), None);
    assert_eq!(read("scroll.to", &[Value::Int(1)]), None);
    assert_eq!(read("scroll.by", &[list]), None);
    assert_eq!(read("scroll.by", &[list, no]), None);
    assert_eq!(read("scroll.toOffset", &[list, bad]), None);
    assert_eq!(read("scroll.away", &[list]), None);
    let to = read("scroll.to", &[list, Value::Null, Value::Bool(true), bad]).unwrap();
    assert_eq!((to.aim, to.animated), (Aim::Anchor(Anchor::Nearest, 0.0), true));
    let reveal = read("scroll.reveal", &[list, no, Value::Bool(false)]).unwrap();
    assert_eq!((reveal.aim, reveal.animated), (Aim::Reveal(0.0), false));
}

fn far_row(name: &str, id: &str, rows: &[(&str, &[&str])]) -> Option<u32> {
    let bytes = page(name);
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let cells: Vec<Vec<Input<'_>>> = rows
        .iter()
        .map(|(_, cells)| cells.iter().map(|&c| Input::Text(c)).collect())
        .collect();
    let records: Vec<_> = rows
        .iter()
        .zip(&cells)
        .enumerate()
        .map(|(key, ((start, _), cells))| {
            let start = if *start == "-" { Input::Null } else { Input::Text(start) };
            [("cells", Input::List(cells)), ("key", Input::Int(key as i64)), ("start", start)]
        })
        .collect();
    let records: Vec<_> = records.iter().map(|r| Input::Record(r)).collect();
    let initial = [(SlotId(0), Input::List(&records))];
    let initial = if rows.is_empty() { &[][..] } else { &initial[..] };
    let mut session = Session::open_with_state(document, Trust::App, initial).unwrap();
    let list = session.instances().iter().map(|i| i.identity);
    let list = list.into_iter().find(|&id| session.lazy_rows(id).is_some()).unwrap();
    session.row_with_id(list, id).unwrap()
}

#[test]
fn an_absent_id_is_conclusive_only_when_the_rows_can_be_checked() {
    let bytes = page("dest");
    let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    assert!(session.may_have_element("cell", false).unwrap());
    assert!(!session.may_have_element("missing", false).unwrap());
    assert!(session.may_have_element("cell", true).unwrap());
    assert!(!session.may_have_element("missing", true).unwrap());

    let bytes = page("choice");
    let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    assert!(session.may_have_element("row-39", false).unwrap());
    assert!(!session.has_built_element("row-39").unwrap());
}

#[test]
fn a_row_at_the_end_of_a_long_choice_is_found() {
    for row in [39, 35, 1] {
        assert_eq!(far_row("choice", &format!("row-{row}"), &[]), Some(row));
    }
    assert_eq!(far_row("choice", "row-40", &[]), None);
}

#[test]
fn an_id_that_loses_or_changes_its_start_is_found() {
    let find = |page, id, start, cells: &[&str]| {
        far_row(page, id, &[("other", &["1", "2"]), (start, cells)])
    };
    assert_eq!(find("id0", "a.b.2", "b", &["1", "2"]), Some(1));
    assert_eq!(find("id1", "K2", "\u{212A}", &["1", "2"]), Some(1));
    assert_eq!(find("id1", "\u{E9}2", "e", &["1", "\u{301}2"]), Some(1));
    assert_eq!(find("id2", "\u{E9}2", "-", &["1", "\u{301}2"]), Some(1));
    assert_eq!(find("id1", "2", "-", &["1", "2"]), Some(1));
    assert_eq!(find("id1", "", "", &["1", ""]), Some(1));
    assert_eq!(find("id3", "true", "a", &["b", "a"]), Some(1));
    assert_eq!(find("id4", "true2", "a", &["1", "2"]), Some(1));
    assert_eq!(find("id0", "fixed", "b", &["1", "2"]), Some(0));
    assert_eq!(find("id1", "other2", "other", &["1", "2"]), Some(0));
    assert_eq!(find("id1", "other3", "other", &["1", "2"]), None);
}

#[test]
fn the_first_unrealized_row_with_a_canonically_equivalent_id_wins() {
    let rows: &[(&str, &[&str])] = &[
        ("other", &["1", "2"]),
        ("e", &["1", "\u{301}2"]),
        ("\u{e9}", &["2"]),
    ];
    for id in ["\u{e9}2", "e\u{301}2"] {
        assert_eq!(far_row("id1", id, rows), Some(1));
        assert_eq!(far_row("id1", id, &rows[2..]), Some(0));
    }
}

#[test]
fn rows_follow_a_spacing_that_changes_while_the_list_is_open() {
    let bytes = page("spacing");
    let viewport = Size { width: 300.0, height: 400.0 };
    let mut session =
        Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut layout = PageLayout::default();
    let mut placed = |session: &mut Session<'_>, distance: f64| {
        session.show(&mut layout, &mut Cells, viewport).unwrap();
        if distance != 0.0 {
            assert!(layout.scroll_by(layout.root(), distance));
            session.show(&mut layout, &mut Cells, viewport).unwrap();
        }
        let tree = &layout.layout.tree;
        (tree.offset(layout.root()).y, tree.content(layout.root()).height)
    };
    let gap = |session: &mut Session<'_>, gap: i64| {
        session.step(&[Event::Set(SlotId(0), Input::Int(gap))]).unwrap();
    };
    assert_eq!(placed(&mut session, 0.0), (0.0, 1038.0));
    gap(&mut session, 0);
    assert_eq!(placed(&mut session, 150.0), (150.0, 960.0));
    gap(&mut session, 10);
    assert_eq!(placed(&mut session, 0.0), (210.0, 1350.0));
    for shown in [false, true] {
        session.step(&[Event::Set(SlotId(1), Input::Bool(shown))]).unwrap();
        gap(&mut session, 3);
        placed(&mut session, 0.0);
    }
    assert_eq!(placed(&mut session, 50.0), (50.0, 1077.0));
    gap(&mut session, 0);
    assert_eq!(placed(&mut session, 0.0), (47.0, 960.0));
}

#[test]
fn direct_wheel_hit_agrees_with_synced_controls_across_nested_scrolls() {
    use loom_runtime::{
        access::AccessHost,
        controls::Point as ControlPoint,
        page::{Page, Scroll, Surface},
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
    let bytes = page("dest");
    let surface = Surface { viewport: VIEWPORT, ..Surface::default() };
    let open = || {
        let session =
            Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        Page::open(session, surface, &mut Host).unwrap()
    };
    let mut direct = open();
    let mut synced = open();
    let points = [
        None,
        Some(ControlPoint { x: 10.0, y: 10.0 }),
        Some(ControlPoint { x: 100.0, y: 100.0 }),
        Some(ControlPoint { x: 100.0, y: 180.0 }),
        Some(ControlPoint { x: 250.0, y: 100.0 }),
    ];
    for scroll_y in [0.0, 120.0, 260.0] {
        if scroll_y > 0.0 {
            let list = direct.named_instance("list").unwrap();
            let list_s = synced.named_instance("list").unwrap();
            direct
                .step(&[], &[Scroll { instance: list, distance: scroll_y }], surface, &mut Host)
                .unwrap();
            synced
                .step(&[], &[Scroll { instance: list_s, distance: scroll_y }], surface, &mut Host)
                .unwrap();
        }
        let _ = synced.takes_click(ControlPoint { x: 10.0, y: 10.0 }, false).unwrap();
        for p in points {
            for horizontal in [false, true] {
                for bounce in [false, true] {
                    assert_eq!(
                        direct.wheel_hit(p, horizontal, bounce, None).unwrap(),
                        synced.wheel_hit(p, horizontal, bounce, None).unwrap(),
                        "y={scroll_y} p={p:?} h={horizontal} b={bounce}"
                    );
                }
            }
        }
        let probe = ControlPoint { x: 100.0, y: 100.0 };
        assert_eq!(direct.swipe_target(probe, true, None).unwrap(), synced.swipe_target(probe, true, None).unwrap());
        assert_eq!(direct.swipe_target(probe, false, None).unwrap(), synced.swipe_target(probe, false, None).unwrap());
        assert_eq!(direct.wheel_handler(probe, None).unwrap(), synced.wheel_handler(probe, None).unwrap());
        assert_eq!(direct.wheel_blocked(probe, false, None).unwrap(), synced.wheel_blocked(probe, false, None).unwrap());
        assert_eq!(direct.segment_wheel_at(probe, None).unwrap(), synced.segment_wheel_at(probe, None).unwrap());
    }
}

#[test]
fn minimal_reveal_only_moves_rows_outside_the_visible_edges() {
    use loom_runtime::layout::request::shows;
    let hidden = |offset, top, bottom| {
        (0..20)
            .filter(|i| !shows(top + f64::from(*i) * 30. - offset, 30., offset, top, bottom, 100.))
            .collect::<Vec<_>>()
    };
    assert_eq!(hidden(0., 0., 0.), (3..20).collect::<Vec<_>>());
    assert_eq!(hidden(20., 0., 0.), [0].into_iter().chain(4..20).collect::<Vec<_>>());
    assert_eq!(hidden(14., 24., 16.), (2..20).collect::<Vec<_>>());
    assert!(shows(0., 200., 0., 0., 0., 200.));
    assert!(!shows(-1., 40., 0., 0., 0., 200.));
    assert!(!shows(170., 40., 0., 0., 0., 200.));
    assert!(shows(110., 40., 0., 20., 50., 200.));
    assert!(!shows(111., 40., 0., 20., 50., 200.));
}

#[test]
fn minimal_reveal_preserves_neighbours_and_clamps_at_the_content_ends() {
    use loom_runtime::layout::request::minimal;
    let target = |y, offset, top, previous| {
        minimal(y - offset, 30., 100., offset, 600., 0., 0., 500., top, previous)
    };
    assert_eq!(target(150., 0., false, 0.), (80., true));
    assert_eq!(target(150., 0., false, 30.), (110., true));
    assert_eq!(target(150., 300., true, 0.), (150., true));
    assert_eq!(target(150., 300., true, 30.), (120., true));
    assert_eq!(target(570., 0., false, 30.), (500., true));
    assert_eq!(target(0., 0., true, 0.), (0., true));
    assert_eq!(target(150., 80., false, 0.), (80., true));
    assert_eq!(minimal(70., 30., 100., 14., 640., 24., 16., 540., false, 0.), (30., true));
    assert!(minimal(54., 30., 100., 0., 640., 24., 16., 540., true, 30.).1);
    assert!(!minimal(24., 30., 100., 0., 640., 24., 16., 540., true, 30.).1);
    assert_eq!(minimal(220., 40., 200., 100., 1000., 20., 10., 800., true, 30.), (270., true));
    assert_eq!(minimal(220., 40., 200., 100., 1000., 20., 10., 800., false, 30.), (200., true));
    assert_eq!(minimal(-50., 40., 200., 0., 1000., 20., 0., 800., true, 10.), (0., false));
}

#[test]
fn minimal_reveal_settles_in_one_scroll_including_oversized_rows() {
    use loom_runtime::layout::request::{minimal, shows};
    for (top, bottom) in [(0., 0.), (24., 16.)] {
        let content = top + 600. + bottom;
        let end = content - 100.;
        for index in 0..20 {
            let y = top + f64::from(index) * 30.;
            let visible = |offset| shows(y - offset, 30., offset, top, bottom, 100.);
            for start in (0..=end as usize).step_by(37) {
                let start = start as f64;
                if visible(start) {
                    continue;
                }
                let goal = |offset| minimal(y - offset, 30., 100., offset, content, top, bottom, end, y < start, 0.).0;
                let next = goal(start);
                assert_ne!(start, next);
                assert!(visible(next), "row {index} from {start}");
                assert_eq!(goal(next), next);
            }
        }
    }
    let target = |offset| minimal(320. - offset, 160., 100., offset, 3200., 0., 0., 3100., true, 0.).0;
    assert_eq!(target(0.), 320.);
    assert!(!shows(0., 160., 320., 0., 0., 100.));
    assert_eq!(target(320.), 320.);
}

#[test]
fn centered_reveal_is_independent_of_the_presented_offset() {
    use loom_runtime::layout::request::center;
    for offset in [0., 500., 910.] {
        let row = 40. + 1000. - offset;
        assert_eq!(center(200., 0., 0., 2000., 2., row - 40. + offset, 20.), 910.);
    }
    assert_eq!(center(200., 0., 0., 2000., 2., 1990., 10.), 1800.);
    assert_eq!(center(200., 0., 0., 2000., 2., 5., 20.), 0.);
    assert!(center(200., 0., 0., 190., 2., 100., 20.).is_nan());
    assert_eq!(center(200., 0., 0., 220., 2., 100., 20.), 10.);
}
