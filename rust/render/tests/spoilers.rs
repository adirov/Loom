#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    binary::DecodeProfile,
    display::{Grid, Scene, Stage},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
    },
    model::Trust,
    page::{Page, Surface},
    session::{Event, Session},
};

struct Letters;

impl AccessHost for Letters {}
impl TextHost for Letters {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.chars().count() as f64 * 10.;
        TextAnswer { size: Size { width, height: 20. }, reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const SIZE: Size = Size { width: 200., height: 100. };
const DUST: Option<f64> = Some(1. / 30.);
const HIDDEN: &str = r#"Text(spans: [["text": "It is "], ["text": "hidden", "spoiler": true]])"#;
const MEDIA: &str = r#"Rect().frame(width: 50, height: 50).particles(style: "spoiler", stationary: true, revealed: false)"#;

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

fn wakes(source: &str, stage: Stage, turns: usize) -> Vec<Option<f64>> {
    let bytes = compiled(source);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let mut show = |session: &mut Session<'_>, time| {
        page.show(session, &mut Letters, SIZE).unwrap();
        page.scene_at(Stage { time, ..stage }, SIZE, Grid::default(), &mut scene);
        assert!(scene.is_complete());
        scene.wake
    };
    let mut wakes = vec![show(&mut session, stage.time)];
    for turn in 1..=turns {
        session.step(&[Event::Handler("turn", &[])]).unwrap();
        wakes.push(show(&mut session, stage.time + turn as f64));
    }
    wakes
}

fn wake(source: &str) -> Option<f64> {
    wakes(source, Stage::at(5.), 0)[0]
}

#[test]
fn dust_over_hidden_words_asks_for_its_next_frame() {
    assert_eq!(wake(HIDDEN), DUST);
    assert_eq!(wake(HIDDEN), wake(MEDIA));
    assert_eq!(wake(r#"Text("It is ||hidden||").markdown("rich")"#), DUST);
    assert_eq!(wakes(HIDDEN, Stage { reduces_motion: true, ..Stage::at(5.) }, 0), [DUST]);
}

#[test]
fn a_text_without_hidden_words_asks_for_no_frame() {
    for source in [
        r#"Text("plain")"#,
        r#"Text(spans: [["text": "plain", "spoiler": false]])"#,
        r#"Text("a || b").markdown("rich")"#,
        r#"Text("It is ||shown||")"#,
    ] {
        assert_eq!(wake(source), None, "{source}");
    }
}

#[test]
fn dust_nobody_sees_asks_for_no_frame() {
    assert_eq!(wakes(HIDDEN, Stage { active: false, ..Stage::at(5.) }, 0), [None]);
    let below = |height| format!("ScrollView {{ VStack(spacing: 0) {{ Rect().frame(width: 50, height: {height}) {HIDDEN} }} }}.frame(width: 200, height: 100)");
    assert_eq!(wake(&below(40)), DUST);
    assert_eq!(wake(&below(400)), None);
}

#[test]
fn words_beyond_the_last_line_ask_for_no_frame() {
    let source = r#"
state lines = 1
on turn() { lines = 3 - lines }
Text(spans: [["text": "Hello\n"], ["text": "secret", "spoiler": true]]).lineLimit(lines)
"#;
    assert_eq!(wakes(source, Stage::at(5.), 3), [None, DUST, None, DUST]);
    assert_eq!(wake(&format!("{HIDDEN}.lineLimit(1)")), DUST);
    assert_eq!(wake(r#"Text("🦆\n||later||").markdown("rich").lineLimit(1)"#), None);
    assert_eq!(wake(r#"Text("🦆\n||later||").markdown("rich").lineLimit(1).truncation(.middle)"#), DUST);
    assert_eq!(wake(r#"Text("one\n||two||\n||later||").markdown("rich").lineLimit(2)"#), DUST);
    assert_eq!(wake(r#"Text(spans: [["text": "||first||\n"], ["text": "later", "spoiler": true]]).markdown("rich").lineLimit(1)"#), DUST);
    assert_eq!(wake(r#"Text(spans: [["text": "\n", "image": "star"], ["text": "secret", "spoiler": true]]).lineLimit(1)"#), DUST);
}

#[test]
fn opened_words_ask_for_no_frame() {
    let source = r#"
state hides = true
on turn() { hides = !hides }
VStack { Text(spans: [["text": "It is "], ["text": "hidden", "spoiler": hides]]) }
"#;
    assert_eq!(wakes(source, Stage::at(5.), 2), [DUST, None, DUST]);
}

#[test]
fn dust_goes_on_beside_views_that_stay_as_they_were() {
    let bytes = compiled(&format!("VStack {{ VStack {{ Text(\"plain\") VStack {{ {HIDDEN} }} }} }}"));
    let surface = |frame: u32| Surface { viewport: SIZE, now: 5. + f64::from(frame) / 20., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0), &mut Letters).unwrap();
    for frame in 1..6 {
        page.step(&[], &[], surface(frame), &mut Letters).unwrap();
        assert_eq!(page.motion_schedule(), (false, surface(frame).now + 1. / 30.), "frame {frame}");
    }
}

#[test]
fn dust_goes_on_after_the_dust_before_it_is_gone() {
    let source = r#"
state hides = true
on turn() { hides = false }
VStack {
    VStack { Text(spans: [["text": "first", "spoiler": hides]]) }
    VStack { Text(spans: [["text": "second", "spoiler": true]]) }
}
"#;
    assert_eq!(wakes(source, Stage::at(5.), 2), [DUST; 3]);
}

#[test]
fn a_page_of_hidden_words_moves_on_unless_the_display_moves_them() {
    let surface = |now| Surface { viewport: SIZE, now, ..Surface::default() };
    let bytes = compiled(HIDDEN);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(5.), &mut Letters).unwrap();
    assert_eq!(page.motion_schedule(), (false, 5. + 1. / 30.));
    page.set_native_loops();
    page.set_host_insets(Some([1., 0.])).unwrap();
    page.step(&[], &[], surface(6.), &mut Letters).unwrap();
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    let bytes = compiled(r#"Text("plain")"#);
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(5.), &mut Letters).unwrap();
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
}

#[test]
fn inactive_page_pauses_dust_clock_and_resumes_without_jump() {
    let surface = |now, inactive| Surface { viewport: SIZE, now, inactive, ..Surface::default() };
    for source in [HIDDEN, MEDIA] {
        let bytes = compiled(source);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(5., false), &mut Letters).unwrap();
        assert_eq!(page.snapshot().unwrap().display.drawing().unwrap().dust_time(), 5.);
        assert_eq!(page.motion_schedule(), (false, 5. + 1. / 30.));

        page.step(&[], &[], surface(8., true), &mut Letters).unwrap();
        assert_eq!(page.snapshot().unwrap().display.drawing().unwrap().dust_time(), 5.);
        assert_eq!(page.motion_schedule(), (false, f64::INFINITY));

        page.step(&[], &[], surface(10., false), &mut Letters).unwrap();
        assert_eq!(page.snapshot().unwrap().display.drawing().unwrap().dust_time(), 5.);
        assert_eq!(page.motion_schedule(), (false, 10. + 1. / 30.));

        page.step(&[], &[], surface(11., false), &mut Letters).unwrap();
        assert_eq!(page.snapshot().unwrap().display.drawing().unwrap().dust_time(), 6.);
    }
}
