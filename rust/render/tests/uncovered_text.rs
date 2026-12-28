use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input, TimedInput},
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem, TextPress, TextSpot},
    },
    model::{Trust, Value},
    page::{Page, Surface},
    session::Session,
};

const LETTER: f64 = 10.;
const LINE: f64 = 20.;
fn surface(now: f64) -> Surface {
    Surface { viewport: Size { width: 200., height: 200. }, now, ..Surface::default() }
}

struct Letters;

impl AccessHost for Letters {}
impl TextHost for Letters {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.chars().count() as f64 * LETTER;
        TextAnswer { size: Size { width, height: LINE }, reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn text_press(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<TextPress> {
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
            let right = left + field("text")?.chars().count() as f64 * LETTER;
            if (left..right).contains(&spot.point.x) {
                if field("spoiler").is_some() && spot.uncovered == 0. {
                    return Some(TextPress::Hidden);
                }
                return field("link").map(TextPress::Link);
            }
            left = right;
        }
        None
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

fn uncovered(page: &Page<'_>) -> f64 {
    let view = page.snapshot().unwrap();
    let elements = (0..view.session.instances().len()).filter_map(|instance| view.layout.element(instance));
    elements.map(|element| view.layout.uncovered(element)).fold(0., f64::max)
}

struct Played {
    log: String,
    shown: Vec<f64>,
}

fn play(document: &str, events: &[(f64, Input<'_>)]) -> Played {
    let bytes = compiled(&format!("state log = \"\"\nstate word = \"here\"\n{document}"));
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Letters).unwrap();
    let mut shown = Vec::new();
    for &(time, event) in events {
        let tap = |_, local: Option<Point>, _| Tap {
            local: local.unwrap_or_default(),
            window: Point::default(),
            modifiers: 0,
        };
        page.step_inputs(&[], &[TimedInput { time, event }], surface(time), &mut Letters, tap).unwrap();
        shown.push(uncovered(&page));
    }
    let session = page.snapshot().unwrap().session;
    Played { log: session.values().text(session.state()[0]).unwrap(), shown }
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

fn click(time: f64, point: Point) -> [(f64, Input<'static>); 2] {
    [(time, press(point)), (time, release(point))]
}

const HIDDEN: Point = Point { x: 55., y: 10. };
const PLAIN: Point = Point { x: 15., y: 10. };
const AWAY: Point = Point { x: 100., y: 150. };

fn text(modifiers: &str) -> String {
    format!(
        r#"Text(spans: [["text": "see "], ["text": word, "spoiler": true, "link": "a"], ["text": " now"]]).frame(width: 120, height: 20){modifiers}"#
    )
}

fn stack(content: &str) -> String {
    format!("ZStack(alignment: .topLeading) {{ {content} }}.frame(width: 200, height: 200)")
}

fn row() -> String {
    stack(&format!(
        r#"HStack {{ {} }}.onTap {{ log = log + "tap" }}.onDoubleTap {{ log = log + "double" }}.onLongPress {{ log = log + "hold" }}"#,
        text(r#".onLink { log = log + "link" }"#)
    ))
}

#[test]
fn a_click_on_hidden_text_uncovers_it_in_a_fifth_of_a_second() {
    let still = [0.1, 0.2, 5.].map(|time| (time, Input::CancelPress));
    let played = play(&row(), &[&click(0., HIDDEN)[..], &still].concat());
    assert_eq!(played.log, "");
    assert_eq!(played.shown[..2], [0., 0.]);
    assert!((played.shown[2] - 0.5).abs() < 1e-9);
    assert_eq!(played.shown[3..], [1., 1.]);
    let played = play(&row(), &[&click(0., PLAIN)[..], &still].concat());
    assert_eq!((&*played.log, played.shown[4]), ("tap", 0.));
}

#[test]
fn a_host_uncovers_hidden_text_from_the_moment_of_its_click() {
    let bytes = compiled(&format!("state log = \"\"\nstate word = \"here\"\n{}", row()));
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Letters).unwrap();
    let text = {
        let view = page.snapshot().unwrap();
        let instances = view.session.instances();
        let at = (0..instances.len()).find(|&at| view.layout.content(view.session, at as u32).unwrap().0 == "see here now").unwrap();
        instances[at].identity
    };
    let mut shown = |page: &mut Page<'_>, time| {
        page.step_inputs(&[], &[], surface(time), &mut Letters, |_, _, _| unreachable!()).unwrap();
        uncovered(page)
    };
    assert_eq!(shown(&mut page, 1.), 0.);
    assert!(!page.uncover_text(text, None).unwrap());
    assert!(!page.uncover_text(loom_runtime::identity::InstanceId(u64::MAX), Some(1.)).unwrap());
    assert!(page.uncover_text(text, Some(1.)).unwrap());
    assert!((shown(&mut page, 1.1) - 0.5).abs() < 1e-9);
    assert_eq!(shown(&mut page, 2.), 1.);
    assert!(page.uncover_text(text, None).unwrap());
}

#[test]
fn a_link_in_hidden_text_opens_only_after_it_is_uncovered() {
    let played = play(&row(), &[click(0., HIDDEN), click(1., HIDDEN)].concat());
    assert_eq!(played.log, "link");
    assert_eq!(play(&row(), &click(0., HIDDEN)).log, "");
}

#[test]
fn hidden_text_keeps_the_press_from_the_row_around_it() {
    let held = |point| {
        let check = Input::CheckHold { point, window_hit: true, shown: true };
        play(&row(), &[(0., press(point)), (0.5, check), (0.6, release(point))]).log
    };
    assert_eq!((&*held(PLAIN), &*held(HIDDEN)), ("hold", ""));
    let twice = [
        (0., Input::ClickPress { point: HIDDEN, clicks: 2 }),
        (0., release(HIDDEN)),
        (0., Input::DoubleTap { point: HIDDEN, clicks: 2 }),
        (1., Input::CancelPress),
    ];
    let played = play(&row(), &twice);
    assert_eq!((&*played.log, played.shown[3]), ("", 1.));
    let dragged = |point: Point| {
        let to = at(point.x, point.y + 40.);
        let events = [
            (0., Input::DragBegin { point }),
            (0., press(point)),
            (0.1, Input::DragMove { point: to, threshold: 3., modifiers: 0 }),
            (0.2, Input::DragEnd { point: to, threshold: 3., modifiers: 0 }),
            (0.2, release(to)),
        ];
        play(&stack(&text(r#".onDrag { log = log + "drag" }"#)), &events).log
    };
    assert_eq!((&*dragged(PLAIN), &*dragged(HIDDEN)), ("dragdrag", ""));
}

#[test]
fn hidden_text_does_not_press_the_button_around_it() {
    let row = stack(&format!(r##"HStack {{ {} }}.pressColor("#ff0000").onTap {{ log = "tap" }}"##, text("")));
    let bytes = compiled(&format!("state log = \"\"\nstate word = \"here\"\n{row}"));
    let drawn = |point: Option<Point>| {
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Letters).unwrap();
        let inputs = point.map(|point| TimedInput { time: 0., event: press(point) });
        let tap = |_, _: Option<Point>, _| Tap { local: PLAIN, window: PLAIN, modifiers: 0 };
        let (view, _) = page.step_inputs(&[], inputs.as_slice(), surface(0.), &mut Letters, tap).unwrap();
        let ops = (0..view.display.layers.len()).flat_map(|layer| view.display.ops(layer));
        ops.map(|op| format!("{op:?}")).collect::<Vec<_>>()
    };
    assert_ne!(drawn(Some(PLAIN)), drawn(None));
    assert_eq!(drawn(Some(HIDDEN)), drawn(None));
}

#[test]
fn the_release_uncovers_only_the_text_that_was_pressed() {
    let later = (1., Input::CancelPress);
    let shown = |events: &[(f64, Input<'static>)]| play(&row(), &[events, &[later]].concat()).shown.pop();
    assert_eq!(shown(&[(0., press(HIDDEN)), (0., release(at(75., 15.)))]), Some(1.));
    assert_eq!(shown(&[(0., press(HIDDEN)), (0., release(AWAY))]), Some(0.));
    assert_eq!(shown(&[(0., press(PLAIN)), (0., release(HIDDEN))]), Some(0.));
    let cancelled = Input::Release { point: HIDDEN, window_local: None, cancelled: true };
    assert_eq!(shown(&[(0., press(HIDDEN)), (0., cancelled)]), Some(0.));
    let two = stack(&format!("VStack(spacing: 0) {{ {} {} }}", text(""), text("")));
    let across = [(0., press(HIDDEN)), (0., release(at(HIDDEN.x, 30.))), later];
    assert_eq!(play(&two, &across).shown[2], 0.);
}

#[test]
fn the_nearest_text_action_hears_of_the_uncovered_text() {
    let action = |name: &str| {
        format!(".onTextAction {{ log = log + \"{name} \" + phase + \" \" + id + \" \" + str(payload == null) + \" \" + str(x) + \" \" + str(y) + \" \" + str(width) + \" \" + str(height) }}")
    };
    let around = |own: &str| stack(&format!("VStack {{ {} }}{}", text(own), action("around")));
    assert_eq!(play(&around(""), &click(0., HIDDEN)).log, "around reveal spoiler true 0 0 120 20");
    assert_eq!(play(&around(&action("own")), &click(0., HIDDEN)).log, "own reveal spoiler true 0 0 120 20");
    assert_eq!(play(&around(""), &click(0., PLAIN)).log, "");
}

#[test]
fn a_changed_text_is_hidden_again() {
    let page = |change: &str| {
        stack(&format!(
            r#"{} Rect().frame(width: 50, height: 50).offset(x: 80, y: 130).onTap {{ {change} }}"#,
            text("")
        ))
    };
    let events = [&click(0., HIDDEN)[..], &[(1., Input::CancelPress)], &click(2., AWAY)].concat();
    let shown = |change| play(&page(change), &events).shown[2..].to_vec();
    assert_eq!(shown(r#"log = "same""#), [1., 1., 1.]);
    assert_eq!(shown(r#"word = "gone""#), [1., 1., 0.]);
}

#[test]
fn text_that_cannot_be_clicked_stays_hidden() {
    let shown = |content: &str| {
        play(&stack(content), &[&click(0., HIDDEN)[..], &[(1., Input::CancelPress)]].concat()).shown[2]
    };
    assert_eq!(shown(&text("")), 1.);
    assert_eq!(shown(&text(".disabled(true)")), 0.);
    let covered = format!(r#"{} Text("over").frame(width: 170, height: 20)"#, text(""));
    assert_eq!(shown(&covered), 0.);
}

#[test]
fn a_press_on_hidden_media_runs_its_own_tap() {
    let media = r#"Rect().frame(width: 100, height: 60).particles(style: "spoiler", revealed: log == "seen").onTap { log = "seen" }"#;
    assert_eq!(play(&stack(media), &click(0., HIDDEN)).log, "seen");
}

#[test]
fn a_row_that_scrolls_away_takes_its_uncovered_text_along() {
    let row = r#"Text(spans: [["text": "see "], ["text": "here", "spoiler": true]]).frame(width: 100, height: 40)"#;
    let list = format!("ScrollView {{ LazyVStack(spacing: 0) {{ for i in range(60) key i {{ {row} }} }} }}.frame(width: 200, height: 200)");
    let bytes = compiled(&list);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Letters).unwrap();
    let tap = |_, _: Option<Point>, _| Tap { local: PLAIN, window: PLAIN, modifiers: 0 };
    let play = |page: &mut Page<'_>, time, event| {
        page.step_inputs(&[], &[TimedInput { time, event }], surface(time), &mut Letters, tap).unwrap();
    };
    let texts = |page: &Page<'_>| -> Vec<_> {
        let view = page.snapshot().unwrap();
        let instances = view.session.instances().iter().enumerate();
        instances.filter_map(|(at, instance)| Some((view.layout.element(at)?, instance.identity))).collect()
    };
    let scroll = |dy| Input::Wheel {
        point: AWAY,
        dx: 0.,
        dy,
        phase: Phase::None,
        momentum: Phase::None,
        precise: true,
        modifiers: 0,
        inverted: false,
    };
    let point = at(HIDDEN.x, 20.);
    play(&mut page, 0., press(point));
    play(&mut page, 0., release(point));
    play(&mut page, 1., Input::CancelPress);
    assert_eq!(uncovered(&page), 1.);
    let view = page.snapshot().unwrap();
    let element = texts(&page).into_iter().find(|(element, _)| view.layout.uncovered(*element) == 1.).unwrap();
    let mut is_reused = false;
    for step in 0..40 {
        play(&mut page, 2. + f64::from(step), scroll(-50.));
        let shown = texts(&page);
        is_reused |= shown.iter().any(|(number, owner)| *number == element.0 && *owner != element.1);
        assert!(shown.contains(&element) || uncovered(&page) == 0., "{step}");
    }
    assert!(is_reused && !texts(&page).contains(&element));
    play(&mut page, 50., scroll(4000.));
    // Past its start the list is held for up to two seconds, then it goes back.
    for time in [51., 53., 55.] {
        play(&mut page, time, Input::CancelPress);
    }
    assert_eq!(uncovered(&page), 0.);
    play(&mut page, 56., press(point));
    play(&mut page, 56., release(point));
    play(&mut page, 57., Input::CancelPress);
    assert_eq!(uncovered(&page), 1.);
}

#[test]
fn an_uncovered_text_asks_for_no_more_frames_of_its_dust() {
    let change = r#"Rect().frame(width: 50, height: 50).offset(x: 80, y: 130).onTap { word = "gone" }"#;
    let tap = |_, _: Option<Point>, _| Tap { local: PLAIN, window: PLAIN, modifiers: 0 };
    let schedule = |texts: &str| {
        let bytes = compiled(&format!("state log = \"\"\nstate word = \"here\"\n{}", stack(&format!("VStack(spacing: 0) {{ {texts} }} {change}"))));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Letters).unwrap();
        let mut after = |time, event| {
            page.step_inputs(&[], &[TimedInput { time, event }], surface(time), &mut Letters, tap).unwrap();
            page.step(&[], &[], surface(time), &mut Letters).unwrap();
            let (moves, due) = page.motion_schedule();
            (moves, due - time)
        };
        let covered = after(1., Input::CancelPress);
        after(2., press(HIDDEN));
        let opening = after(2., release(HIDDEN)).0 || after(2.1, Input::CancelPress).0;
        let open = after(3., Input::CancelPress);
        after(4., press(AWAY));
        after(4., release(AWAY));
        after(5., Input::CancelPress);
        (covered, opening, open, after(6., Input::CancelPress))
    };
    let dust = |(moves, due): (bool, f64)| !moves && (due - 1. / 30.).abs() < 1e-9;
    let (covered, opening, open, changed) = schedule(&text(""));
    assert!(dust(covered) && opening && dust(changed), "{covered:?} {opening} {changed:?}");
    assert_eq!(open, (false, f64::INFINITY));
    let (covered, _, open, _) = schedule(&format!("{} {}", text(""), text("")));
    assert!(dust(covered) && dust(open), "{covered:?} {open:?}");
}
