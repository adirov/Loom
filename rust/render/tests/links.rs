use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::{AccessHost, Allowed, Role, TextLink, allowed, text_links},
    controls::{
        Point,
        actions::Tap,
        batch::{Input, TimedInput},
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem, TextSpot},
    },
    model::{Frame, SlotId, Trust, Value},
    page::{AccessAction, Page, Surface},
    session::{Event, Input as Set, Session},
};

const LETTER: f64 = 10.;
const LINE: f64 = 20.;

#[derive(Default)]
struct Letters {
    asked: usize,
}

impl AccessHost for Letters {}
impl TextHost for Letters {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.chars().count() as f64 * LETTER;
        TextAnswer { size: Size { width, height: LINE }, reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn text_link(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<String> {
        self.asked += 1;
        let values = session.values();
        let Value::List(spans) = spot.spans else { return None };
        let mut left = spot.inner.x;
        for &span in values.list(spans).ok()? {
            let Value::Record(id) = span else { return None };
            let (names, fields) = values.record(id).ok()?;
            let field = |name| {
                let found = names.iter().position(|&key| values.string(key).ok() == Some(name))?;
                values.text(fields[found]).ok()
            };
            let text = field("text")?;
            let right = left + text.chars().count() as f64 * LETTER;
            if (left..right).contains(&spot.point.x) {
                return field("link");
            }
            left = right;
        }
        None
    }
    fn link_frames(&mut self, spot: TextSpot, links: &[TextLink], _: &Session<'_>) -> Vec<Option<Frame>> {
        let frame = |link: &TextLink| {
            let x = spot.inner.x + link.range.start as f64 * LETTER;
            Frame { x, y: spot.inner.y, width: link.range.len() as f64 * LETTER, height: LINE }
        };
        links.iter().map(|link| Some(frame(link)).filter(|frame| frame.x < spot.inner.width)).collect()
    }
}

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

struct Played {
    log: String,
    unhandled: Option<String>,
    asked: usize,
}

fn play(document: &str, events: &[(f64, Input<'_>)]) -> Played {
    let bytes = compiled(&format!("state log = \"\"\n{document}"));
    let surface = Surface { viewport: Size { width: 200., height: 200. }, ..Surface::default() };
    let mut host = Letters::default();
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    for &(time, event) in events {
        let surface = Surface { now: time, ..surface };
        let tap = |_, local: Option<Point>, _| Tap {
            local: local.unwrap_or_default(),
            window: Point::default(),
            modifiers: 0,
        };
        page.step_inputs(&[], &[TimedInput { time, event }], surface, &mut host, tap).unwrap();
    }
    let unhandled = page.take_unhandled_link();
    let session = page.snapshot().unwrap().session;
    let log = session.values().text(session.state()[0]).unwrap();
    Played { log, unhandled, asked: host.asked }
}

fn at(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn press(point: Point) -> Input<'static> {
    Input::ClickPress { point, clicks: 1 }
}

fn release(point: Point) -> Input<'static> {
    Input::Release { point, window_local: None, cancelled: false }
}

fn click(point: Point) -> [(f64, Input<'static>); 2] {
    [(0., press(point)), (0.1, release(point))]
}

fn clicked(document: &str, point: Point) -> String {
    play(document, &click(point)).log
}

const WORDS: &str =
    r#"["text": "see "], ["text": "here", "link": "a"], ["text": " or "], ["text": "there", "link": "b"]"#;

fn text(modifiers: &str) -> String {
    format!("Text(spans: [{WORDS}]).frame(width: 170, height: 20){modifiers}")
}

fn stack(content: &str) -> String {
    format!("ZStack(alignment: .topLeading) {{ {content} }}.frame(width: 200, height: 200)")
}

const FIRST: Point = Point { x: 55., y: 10. };
const SECOND: Point = Point { x: 125., y: 10. };
const PLAIN: Point = Point { x: 15., y: 10. };

#[test]
fn the_nearest_handler_around_the_text_gets_the_address() {
    let own = text(r#".onLink { log = log + "own " + url }"#);
    let around = |inside: &str| {
        format!(r#"{}.onLink {{ log = log + "around " + url }}"#, stack(&format!("VStack {{ {inside} }}")))
    };
    let document = |inside: &str| format!("on link(url) {{ log = log + \"page \" + url }}\n{inside}");
    assert_eq!(clicked(&stack(&own), FIRST), "own a");
    assert_eq!(clicked(&around(&own), SECOND), "own b");
    assert_eq!(clicked(&around(&text("")), SECOND), "around b");
    assert_eq!(clicked(&document(&around(&text(""))), FIRST), "around a");
    assert_eq!(clicked(&document(&stack(&text(""))), FIRST), "page a");
    assert_eq!(clicked(&document(&stack(&text(""))), PLAIN), "");
}

#[test]
fn an_address_without_a_handler_is_left_for_the_app() {
    let played = play(&stack(&text("")), &click(FIRST));
    assert_eq!((&*played.log, played.unhandled.as_deref()), ("", Some("a")));
    let played = play(&stack(&text(r#".onLink { log = url }"#)), &click(FIRST));
    assert_eq!((&*played.log, played.unhandled), ("a", None));
}

#[test]
fn a_link_opens_on_a_single_click_that_stays_in_place() {
    let page = stack(&text(".onLink { log = log + url }"));
    let played = |events: &[(f64, Input<'_>)]| play(&page, events).log;
    let moved = |x, y| at(FIRST.x + x, FIRST.y + y);
    assert_eq!(played(&[(0., press(FIRST)), (0.1, release(moved(3.9, 0.)))]), "a");
    assert_eq!(played(&[(0., press(FIRST)), (0.1, release(moved(0., 4.)))]), "");
    assert_eq!(played(&[(0., press(at(79., 10.))), (0.1, release(at(81., 10.)))]), "");
    assert_eq!(played(&[(0., press(FIRST)), (0.1, release(SECOND))]), "");
    assert_eq!(played(&[(0., press(PLAIN)), (0.1, release(FIRST))]), "");
    let cancelled = Input::Release { point: FIRST, window_local: None, cancelled: true };
    assert_eq!(played(&[(0., press(FIRST)), (0.1, cancelled)]), "");
    assert_eq!(played(&[(0., press(FIRST)), (0.1, Input::CancelPress), (0.2, release(FIRST))]), "");
    let again = [(0.2, Input::ClickPress { point: FIRST, clicks: 2 }), (0.3, release(FIRST))];
    assert_eq!(played(&again), "");
    assert_eq!(played(&[&click(FIRST)[..], &again].concat()), "a");
    assert_eq!(played(&[(0., Input::Press { point: SECOND }), (0.1, release(SECOND))]), "b");
}

#[test]
fn a_link_keeps_the_click_from_the_row_around_it() {
    let row = stack(&format!(
        r#"HStack {{ {} }}.onTap {{ log = log + "tap" }}.onDoubleTap {{ log = log + "double" }}.onLongPress {{ log = log + "hold" }}"#,
        text(r#".onLink { log = log + url }"#)
    ));
    let held = |point| {
        let check = Input::CheckHold { point, window_hit: true, shown: true };
        play(&row, &[(0., press(point)), (0.5, check), (0.6, release(point))]).log
    };
    assert_eq!(clicked(&row, FIRST), "a");
    assert_eq!(clicked(&row, PLAIN), "tap");
    assert_eq!(play(&row, &[(0., press(FIRST)), (0.1, release(at(FIRST.x + 10., FIRST.y)))]).log, "");
    assert_eq!(held(PLAIN), "hold");
    assert_eq!(held(FIRST), "a");
    let twice = |point| {
        let double = [
            (0.2, Input::ClickPress { point, clicks: 2 }),
            (0.3, release(point)),
            (0.3, Input::DoubleTap { point, clicks: 2 }),
        ];
        play(&row, &[&click(point)[..], &double].concat()).log
    };
    assert_eq!(twice(PLAIN), "taptapdouble");
    assert_eq!(twice(FIRST), "a");
}

#[test]
fn a_link_does_not_start_a_drag() {
    let row = stack(&format!(
        r#"HStack {{ {} }}.onDrag {{ log = log + "drag" }}"#,
        text(".onLink { log = log + url }")
    ));
    let dragged = |point: Point| {
        let to = at(point.x, point.y + 40.);
        let events = [
            (0., Input::DragBegin { point }),
            (0., press(point)),
            (0.1, Input::DragMove { point: to, threshold: 3., modifiers: 0 }),
            (0.2, Input::DragEnd { point: to, threshold: 3., modifiers: 0 }),
            (0.2, release(to)),
        ];
        play(&row, &events).log
    };
    assert_eq!(dragged(PLAIN), "dragdrag");
    assert_eq!(dragged(FIRST), "");
}

#[test]
fn only_text_that_can_be_clicked_has_links() {
    let link = |modifiers: &str| text(&format!("{modifiers}.onLink {{ log = log + url }}"));
    let covered = |cover: &str| stack(&format!("{} {cover}", link("")));
    assert_eq!(clicked(&stack(&link("")), FIRST), "a");
    assert_eq!(clicked(&stack(&link(".disabled(true)")), FIRST), "");
    assert_eq!(clicked(&stack(&format!("HStack {{ {} }}.busy(true)", link(""))), FIRST), "");
    assert_eq!(clicked(&covered(r#"Text("over").frame(width: 170, height: 20)"#), FIRST), "");
    assert_eq!(clicked(&covered(r#"Text("over").frame(width: 170, height: 20).disabled(true)"#), FIRST), "a");
    assert_eq!(clicked(&covered("Rect().frame(width: 170, height: 20)"), FIRST), "a");
    assert_eq!(clicked(&covered(r#"SearchField(value: "").frame(width: 170, height: 20)"#), FIRST), "");
}

#[test]
fn the_named_overlay_covers_links() {
    let page = stack(&format!(
        r#"{} Rect().frame(width: 60, height: 20).id("overlay") Rect().frame(width: 170, height: 20).id("other")"#,
        text(".onLink { log = log + url }")
    ));
    assert_eq!(clicked(&page, FIRST), "a");
    let named = format!("meta textInteractionOccluder = \"overlay\"\n{page}");
    assert_eq!(clicked(&named, FIRST), "");
    assert_eq!(clicked(&named, SECOND), "b");
}

#[test]
fn the_scroll_bar_covers_links() {
    let line = r#"Text(spans: [["text": "twenty letters in all", "link": "a"]]).frame(width: 200, height: 20)"#;
    let list = |lines: usize| {
        let content = vec![line; lines].join(" ");
        stack(&format!("ScrollView {{ VStack(spacing: 0) {{ {content} }} }}.frame(width: 200, height: 100).onLink {{ log = log + url }}"))
    };
    let on_bar = at(196., 10.);
    assert_eq!(clicked(&list(20), FIRST), "a");
    assert_eq!(clicked(&list(20), on_bar), "");
    assert_eq!(clicked(&list(2), on_bar), "a");
}

#[test]
fn only_a_press_and_its_release_ask_for_a_link() {
    let page = stack(&text(".onLink { log = log + url }"));
    let moves = [(0.1, Input::MovePress { point: FIRST, threshold: 3. }), (0.2, release(FIRST))];
    assert_eq!(play(&page, &[&[(0., press(FIRST))][..], &moves].concat()).asked, 2);
    assert_eq!(play(&page, &[&[(0., press(PLAIN))][..], &moves].concat()).asked, 1);
    assert_eq!(play(&page, &click(at(100., 150.))).asked, 0);
}

struct Told {
    page: Page<'static>,
    surface: Surface,
}

impl Told {
    fn open(document: &str) -> Self {
        let bytes = compiled(&format!("state log = \"\"\nstate off = false\n{document}"));
        let viewport = Size { width: 200., height: 200. };
        let surface = Surface { viewport, accessibility: true, ..Surface::default() };
        let page = Page::open_bytes(bytes.leak(), Trust::App, &[], &[], surface, &mut Letters::default()).unwrap();
        Told { page, surface }
    }

    fn links(&self) -> Vec<Vec<(String, String)>> {
        let view = self.page.snapshot().unwrap();
        let told = |node| text_links(view.session, view.layout, node).unwrap();
        view.access.iter().map(|node| told(node).into_iter().map(|link| (link.text, link.target)).collect()).collect()
    }

    fn act(&mut self, row: u32, action: AccessAction) -> bool {
        let revision = self.page.snapshot().unwrap().revision;
        self.page.accessibility_action(revision, row, action, Tap::default(), &mut Letters::default()).unwrap()
    }

    fn turn_off(&mut self) {
        let off = [Event::Set(SlotId(1), Set::Bool(true))];
        self.page.step(&off, &[], self.surface, &mut Letters::default()).unwrap();
    }

    fn log(&self) -> String {
        let session = self.page.snapshot().unwrap().session;
        session.values().text(session.state()[0]).unwrap()
    }
}

fn pairs(links: &[(&str, &str)]) -> Vec<(String, String)> {
    links.iter().map(|&(text, target)| (text.to_owned(), target.to_owned())).collect()
}

const RULES: &str = r#"VStack(spacing: 0) {
    Text("[Read the **full** rules](rules)").markdown()
    Text("See [the **full** rules](rules) or [help](help)").markdown()
    Text("[One](one)[Two](two)").markdown()
    Text("plain")
}"#;

#[test]
fn a_partly_styled_link_is_told_as_one_link_and_opens() {
    let mut told = Told::open(&format!(r#"{RULES}.onLink {{ log = log + url + " " }}"#));
    assert_eq!(told.links(), [
        pairs(&[("Read the full rules", "rules")]),
        pairs(&[("the full rules", "rules"), ("help", "help")]),
        pairs(&[("One", "one"), ("Two", "two")]),
        Vec::new(),
    ]);
    let view = told.page.snapshot().unwrap();
    assert_eq!(view.access.iter().map(|node| node.link.as_deref()).collect::<Vec<_>>(), [Some("rules"), None, None, None]);
    assert_eq!(view.access[0].role, Role::Link);
    let opened = [(0, AccessAction::Press), (1, AccessAction::Link(0)), (1, AccessAction::Link(1))];
    for (row, action) in opened.into_iter().chain([(2, AccessAction::Link(0)), (2, AccessAction::Link(1))]) {
        assert!(told.act(row, action));
    }
    assert_eq!(told.log(), "rules rules help one two ");
    assert!(!told.act(2, AccessAction::Link(2)) && !told.act(3, AccessAction::Link(0)));
    assert_eq!(told.page.take_unhandled_link(), None);
}

#[test]
fn a_link_without_an_address_counts_in_markdown_only() {
    let told = Told::open(r#"VStack { Text("Lost it? [Reset]()").markdown("links") Text(spans: [["text": "Reset", "link": ""]]) }"#);
    assert_eq!(told.links(), [pairs(&[("Reset", "")]), Vec::new()]);
}

#[test]
fn a_link_nobody_answers_is_left_for_the_app() {
    let mut told = Told::open(RULES);
    let answered = |told: &Told, row: usize| {
        let view = told.page.snapshot().unwrap();
        text_links(view.session, view.layout, &view.access[row]).unwrap()[0].is_answered
    };
    assert!(!answered(&told, 0) && !answered(&told, 1));
    assert!(told.act(1, AccessAction::Link(1)));
    assert_eq!(told.page.take_unhandled_link().as_deref(), Some("help"));
    assert!(told.act(0, AccessAction::Press));
    assert_eq!(told.page.take_unhandled_link().as_deref(), Some("rules"));
    let told = Told::open(&format!("on link(url) {{ log = url }}\n{RULES}"));
    assert!(answered(&told, 0) && answered(&told, 1));
}

#[test]
fn a_disabled_or_waiting_text_opens_no_link() {
    for modifier in ["disabled", "busy"] {
        let words = text(&format!(".{modifier}(off).onLink {{ log = log + url }}"));
        let mut told = Told::open(&stack(&words));
        assert!(told.act(0, AccessAction::Link(1)));
        told.turn_off();
        assert!(!told.act(0, AccessAction::Link(1)));
        assert_eq!(told.log(), "b");
    }
}

#[test]
fn a_link_with_a_press_of_its_own_still_opens() {
    let page = r#"Text("[Rules](rules)").markdown().onAccessibilityPress { log = log + "press" }.onLink { log = log + url }"#;
    let mut told = Told::open(page);
    let view = told.page.snapshot().unwrap();
    let node = &view.access[0];
    assert_eq!((node.role, node.link.as_deref()), (Role::Button, Some("rules")));
    assert!(allowed(view.session, node).unwrap().has(Allowed::PRESS));
    assert!(told.act(0, AccessAction::Press));
    assert_eq!(told.log(), "rules");
}

#[test]
fn the_header_of_a_quote_is_told_before_the_links_in_it() {
    let quote = r#""quote": ["id": "c", "header": "Swift", "link": "copy"]"#;
    let page = format!(r#"Text(spans: [["text": "let ", {quote}], ["text": "site", "link": "site", {quote}]])"#);
    let told = Told::open(&stack(&page));
    assert_eq!(told.links()[0], pairs(&[("Swift", "copy"), ("site", "site")]));
}

#[test]
fn each_link_is_told_with_the_place_the_host_gives_it() {
    let mut told = Told::open(&stack(&format!("{} {}", text(".padding(leading: 5)"), text("").replace("170", "100"))));
    let frames = |told: &mut Told, row| told.page.link_frames(row, &mut Letters::default()).unwrap();
    let frame = |x, width| Some(Frame { x, y: 0., width, height: LINE });
    assert_eq!(frames(&mut told, 0).len(), 2);
    assert_eq!(frames(&mut told, 1), [frame(40., 40.), None]);
    assert_eq!(frames(&mut told, 9), []);
}
