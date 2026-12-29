#![forbid(unsafe_code)]
use loom_runtime::{
    controls::{
        Point,
        drops::{DropContents, DropKinds, DropShield},
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

struct Room;

impl TextHost for Room {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: 10.,
                height: 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

impl loom_runtime::access::AccessHost for Room {}

const SURFACE: Surface = Surface {
    viewport: Size {
        width: 400.,
        height: 300.,
    },
    now: 0.,
    indicator: None,
    reduces_motion: false,
    rests: false,
    reduces_transparency: false,
    flat_glass: false,
    nests_glass: false,
    raises_thumbs: false,
    overflows_viewport: false,
    button_feedback: loom_runtime::page::ButtonFeedback { enabled: false, hover: false },
    inactive: false,
    app_active: false,
    draws_below: 0.,
    fields: loom_runtime::controls::field_style::FieldHost::PLAIN,
    grid: loom_runtime::display::Grid {
        factor: 1.,
        backing: 1.,
    },
    dark: false,
    right_to_left: false,
    row_keep: None,
    resources: 0,
    accessibility: false,
    renders_frames: false,
    capturing: false,
    layout_only: false,
};

const SEEN: u32 = 0;
const SWITCH: u32 = 1;

fn page(source: &str, trust: Trust) -> Page<'static> {
    use loom_compiler::{Options, libraries::Libraries};
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let compiled = loom_compiler::compile(source, &options).unwrap();
    let bytes = compiled.document.encoded().unwrap().leak();
    Page::open_bytes(bytes, trust, &[], &[], SURFACE, &mut Room).unwrap()
}

fn over(page: &mut Page<'_>, x: f64, y: f64, contents: &DropContents) -> bool {
    page.drag_over(Point { x, y }, contents, SURFACE, &mut Room)
        .unwrap()
}

fn drop_at(page: &mut Page<'_>, x: f64, y: f64, contents: &DropContents) -> bool {
    page.drop_at(Point { x, y }, contents, SURFACE, &mut Room)
        .unwrap()
}

fn leave(page: &mut Page<'_>, contents: &DropContents) {
    page.drag_left(contents, SURFACE, &mut Room).unwrap();
}

fn switch(page: &mut Page<'_>, on: bool) {
    let event = Event::Set(SlotId(SWITCH), Input::Bool(on));
    page.step(&[event], &[], SURFACE, &mut Room).unwrap();
}

fn seen(page: &Page<'_>) -> String {
    let shown = page.snapshot().unwrap();
    let session = shown.session;
    session
        .values()
        .text(session.state()[SEEN as usize])
        .unwrap()
}

fn files() -> DropContents {
    DropContents::new(vec!["/a".into()], false, None, String::new())
}

const CARDS: &str = r#"
state seen = ""
state locked = false
ZStack(alignment: .topLeading) {
    Rect().frame(width: 100, height: 100).disabled(locked)
        .onDropHover { seen = seen + (hovering ? " card in" : " card out") }.onDrop { seen = seen + " card drop" }
    Rect().frame(width: 100, height: 100).margin(leading: 100)
        .onDropHover { seen = seen + (hovering ? " sign in" : " sign out") }
    Rect().frame(width: 100, height: 100).margin(leading: 200).dropKinds("text")
        .onDrop { seen = seen + " note drop" }
}.frame(width: 400, height: 300)
    .onDropHover { seen = seen + (hovering ? " page in" : " page out") }.onDrop { seen = seen + " page drop" }
"#;

#[test]
fn a_view_hears_the_drag_once_when_it_enters_and_once_when_it_leaves() {
    let (mut page, files) = (page(CARDS, Trust::App), files());
    assert!(page.takes_drops().unwrap());
    assert!(over(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " page in card in");
    assert!(over(&mut page, 60., 60., &files));
    assert_eq!(seen(&page), " page in card in");
    assert!(over(&mut page, 150., 50., &files));
    assert_eq!(seen(&page), " page in card in card out sign in");
    assert!(!over(&mut page, 450., 50., &files));
    assert_eq!(
        seen(&page),
        " page in card in card out sign in sign out page out"
    );
}

#[test]
fn the_end_of_a_drag_is_reported_once_from_the_inside_out() {
    let (mut page, files) = (page(CARDS, Trust::App), files());
    over(&mut page, 50., 50., &files);
    leave(&mut page, &files);
    assert_eq!(seen(&page), " page in card in card out page out");
    leave(&mut page, &files);
    assert_eq!(seen(&page), " page in card in card out page out");
}

#[test]
fn a_view_that_the_hover_brings_under_the_pointer_hears_the_drag_at_once() {
    let source = r#"
state seen = ""
state open = false
ZStack(alignment: .topLeading) { VStack(alignment: .leading, spacing: 0) {
    if open { Rect().frame(width: 100, height: 100).onDropHover { seen = seen + (hovering ? " banner in" : " banner out") } }
    Rect().frame(width: 100, height: 100).onDropHover {
        seen = seen + (hovering ? " card in" : " card out")
        if hovering { open = true }
    }
} }.frame(width: 400, height: 300)
"#;
    let (mut page, files) = (page(source, Trust::App), files());
    assert!(over(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " card in card out banner in");
}

#[test]
fn views_that_keep_swapping_under_the_pointer_are_looked_for_twice_and_not_more() {
    let source = r#"
state seen = ""
state open = false
ZStack(alignment: .topLeading) { VStack(alignment: .leading, spacing: 0) {
    if open { Rect().frame(width: 100, height: 100).onDropHover { if hovering { seen = seen + " banner"; open = false } } }
    Rect().frame(width: 100, height: 100).onDropHover { if hovering { seen = seen + " card"; open = true } }
} }.frame(width: 400, height: 300)
"#;
    let (mut page, files) = (page(source, Trust::App), files());
    over(&mut page, 50., 50., &files);
    assert_eq!(seen(&page), " card banner");
    over(&mut page, 50., 50., &files);
    assert_eq!(seen(&page), " card banner card banner");
}

#[test]
fn a_drag_with_nothing_to_offer_is_not_looked_for() {
    let mut page = page(CARDS, Trust::App);
    let nothing = DropContents::new(Vec::new(), false, None, String::new());
    assert!(!over(&mut page, 50., 50., &nothing));
    assert!(!drop_at(&mut page, 50., 50., &nothing));
    assert_eq!(seen(&page), "");
}

#[test]
fn a_drop_goes_to_the_innermost_view_that_takes_it_and_not_to_one_that_only_hears() {
    let (mut page, files) = (page(CARDS, Trust::App), files());
    assert!(drop_at(&mut page, 50., 50., &files));
    assert!(drop_at(&mut page, 150., 50., &files));
    assert!(drop_at(&mut page, 250., 50., &files));
    assert!(!drop_at(&mut page, 450., 50., &files));
    assert_eq!(seen(&page), " card drop page drop page drop");
    let text = DropContents::new(Vec::new(), false, Some("a".into()), String::new());
    assert!(drop_at(&mut page, 250., 50., &text));
    assert_eq!(seen(&page), " card drop page drop page drop note drop");
}

#[test]
fn a_drop_comes_before_the_views_hear_that_the_drag_left() {
    let (mut page, files) = (page(CARDS, Trust::App), files());
    over(&mut page, 50., 50., &files);
    assert!(drop_at(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " page in card in card drop card out page out");
    over(&mut page, 50., 50., &files);
    assert!(!drop_at(&mut page, 450., 50., &files));
    assert!(seen(&page).ends_with(" page in card in card out page out"));
}

#[test]
fn a_view_disabled_under_the_pointer_leaves_the_drag_to_its_parent() {
    let (mut page, files) = (page(CARDS, Trust::App), files());
    over(&mut page, 50., 50., &files);
    switch(&mut page, true);
    assert!(over(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " page in card in card out");
    assert!(drop_at(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " page in card in card out page drop page out");
}

#[test]
fn a_busy_view_takes_no_drag_and_neither_does_the_view_around_it() {
    let source = r#"
state seen = ""
state wait = false
ZStack(alignment: .topLeading) {
    Rect().frame(width: 100, height: 100).busy(wait)
        .onDropHover { seen = seen + (hovering ? " card in" : " card out") }.onDrop { seen = seen + " card drop" }
}.frame(width: 400, height: 300)
    .onDropHover { seen = seen + (hovering ? " page in" : " page out") }.onDrop { seen = seen + " page drop" }
"#;
    let (mut page, files) = (page(source, Trust::App), files());
    over(&mut page, 50., 50., &files);
    switch(&mut page, true);
    assert!(!over(&mut page, 50., 50., &files));
    assert!(!drop_at(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " page in card in card out page out");
}

#[test]
fn a_view_that_leaves_the_page_during_a_drag_is_not_reported() {
    let source = r#"
state seen = ""
state gone = false
ZStack(alignment: .topLeading) {
    if !gone { Rect().frame(width: 100, height: 100).onDropHover { seen = seen + (hovering ? " card in" : " card out") } }
}.frame(width: 400, height: 300)
"#;
    let (mut page, files) = (page(source, Trust::App), files());
    assert!(over(&mut page, 50., 50., &files));
    switch(&mut page, true);
    assert!(!over(&mut page, 50., 50., &files));
    assert_eq!(seen(&page), " card in");
}

#[test]
fn only_a_page_of_the_app_sees_the_files_before_the_drop() {
    let source = r#"
state seen = ""
Rect().frame(width: 400, height: 300)
    .onDropHover { seen = seen + str(kinds) + str(files) + "<" + text + ">" }
    .onDrop { seen = seen + str(kinds) + str(files) + "<" + text + "|" + pasteboard + ">" }
"#;
    let contents = DropContents::new(
        vec!["/a".into(), "/b".into()],
        false,
        Some("note".into()),
        "drag".into(),
    );
    for trust in [Trust::Untrusted, Trust::User, Trust::App] {
        let mut page = page(source, trust);
        over(&mut page, 50., 50., &contents);
        let hovered = seen(&page);
        let shows = trust == Trust::App;
        assert_eq!(hovered.contains("/a"), shows, "{trust:?} {hovered}");
        assert_eq!(hovered.contains("<note>"), shows, "{trust:?} {hovered}");
        assert!(hovered.contains("files") && hovered.contains("text"));
        assert!(drop_at(&mut page, 50., 50., &contents));
        let dropped = seen(&page);
        let dropped = &dropped[hovered.len()..];
        assert!(
            dropped.contains("/a") && dropped.contains("/b"),
            "{dropped}"
        );
        assert!(dropped.contains("<note|drag>"), "{dropped}");
        assert_eq!(dropped.matches("/a").count(), 1 + usize::from(shows));
    }
}

#[test]
fn a_view_takes_the_kinds_that_the_page_names() {
    for (written, taken) in [
        (r#""files""#, "files"),
        (r#""file,text""#, "files text"),
        (r#""images string""#, "image text"),
        (r#"["image", "text"]"#, "image text"),
        (r#""nothing""#, "files image text"),
        ("[]", "files image text"),
        ("3", "files image text"),
    ] {
        let source = format!(
            "state seen = \"\"\nRect().frame(width: 400, height: 300).onDrop {{ seen = \"x\" }}.dropKinds({written})\n"
        );
        let mut page = page(&source, Trust::App);
        let found: Vec<_> = [
            ("files", DropKinds::FILES),
            ("image", DropKinds::IMAGE),
            ("text", DropKinds::TEXT),
        ]
        .into_iter()
        .filter(|&(_, kinds)| over(&mut page, 50., 50., &DropContents { kinds, ..files() }))
        .map(|(name, _)| name)
        .collect();
        assert_eq!(found.join(" "), taken, "{written}");
    }
}

#[test]
fn a_text_that_is_too_long_for_the_page_is_refused_and_the_page_goes_on() {
    let mut page = page(CARDS, Trust::App);
    let long = DropContents::new(Vec::new(), false, Some("a".repeat(80 << 20)), String::new());
    let point = Point { x: 50., y: 50. };
    assert!(page.drag_over(point, &long, SURFACE, &mut Room).is_err());
    assert!(page.drop_at(point, &long, SURFACE, &mut Room).is_err());
    assert_eq!(seen(&page), "");
    assert!(over(&mut page, 50., 50., &files()));
    assert_eq!(seen(&page), " page in card in");
}

#[test]
fn the_shield_lies_over_the_raised_views_that_take_drops() {
    let source = r#"
state seen = ""
state off = false
ZStack(alignment: .topLeading) {
    Rect().frame(width: 40, height: 30).margin(leading: 20, top: 10).aboveNatives().onDrop { seen = "a" }.dropKinds("files")
    Rect().frame(width: 40, height: 30).margin(leading: 200, top: 100).aboveNatives().onDropHover { seen = "b" }.dropKinds("text").disabled(off)
    Rect().frame(width: 40, height: 30).margin(leading: 300, top: 200).onDrop { seen = "c" }
    Rect().frame(width: 40, height: 30).margin(leading: 340, top: 250).aboveNatives()
    Rect().frame(width: 40, height: 30).margin(leading: 350, top: 260).aboveNatives().onDrop { seen = "d" }.hidden(true)
}.frame(width: 400, height: 300)
"#;
    let mut page = page(source, Trust::App);
    let frame = |x, y, width, height| Frame {
        x,
        y,
        width,
        height,
    };
    let bounds = frame(0., 0., 400., 300.);
    assert_eq!(
        page.drop_shield(bounds).unwrap(),
        Some(DropShield {
            area: frame(20., 10., 220., 120.),
            kinds: DropKinds::FILES | DropKinds::TEXT
        })
    );
    switch(&mut page, true);
    assert_eq!(
        page.drop_shield(bounds).unwrap(),
        Some(DropShield {
            area: frame(20., 10., 40., 30.),
            kinds: DropKinds::FILES
        })
    );
    assert_eq!(page.drop_shield(frame(100., 0., 10., 10.)).unwrap(), None);
}

#[test]
fn a_timer_started_by_hover_preserves_the_earlier_drag_effect() {
    use loom_runtime::host::Effect;

    let source = r#"
state deadline = 0.0
ZStack(alignment: .topLeading) {
    Rect().frame(width: 100, height: 100).dropKinds("files")
        .onDropHover {
            if hovering { emit("drag-enter"); deadline = 110.0 }
            else { emit("drag-leave") }
        }
        .onDrop { emit("drop", files[0]) }
    FireTimer(deadline: deadline, timeout: 10.0).frame(width: 40, height: 40).margin(top: 100)
        .onChange { if newValue == "half" { emit("timer-half") } else { emit("timer-timeout") } }
}.frame(width: 400, height: 300)
"#;

    let mut page = page(source, Trust::App);
    let names = |page: &Page<'_>| {
        let session = page.snapshot().unwrap().session;
        session
            .effects()
            .iter()
            .map(|effect| match effect {
                Effect::Emit { name, .. } => session.values().string(*name).unwrap().to_owned(),
                effect => panic!("unexpected effect: {effect:?}"),
            })
            .collect::<Vec<_>>()
    };
    let files = files();
    page.set_timer_wall(Some(120.));
    assert!(over(&mut page, 50., 50., &files));
    assert_eq!(names(&page), ["drag-enter", "timer-half", "timer-timeout"]);
    assert!(drop_at(&mut page, 50., 50., &files));
    assert_eq!(names(&page), ["drop", "drag-leave"]);
    leave(&mut page, &files);
    assert!(names(&page).is_empty());
}
