#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input, TimedInput},
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    page::{AccessAction, Page, Surface},
};

struct Lines;

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 8., height: 16. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

impl AccessHost for Lines {}

struct Heard {
    page: Page<'static>,
    surface: Surface,
}

impl Heard {
    fn open() -> Self {
        let source = r#"state log = ""
            Toggle(value: false).onChange { log = "\(log)\(newValue) " }.frame(width: 44, height: 24)"#;
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let surface = Surface { viewport: Size { width: 44., height: 24. }, accessibility: true, ..Surface::default() };
        Self { page: Page::open_bytes(bytes.leak(), Trust::App, &[], &[], surface, &mut Lines).unwrap(), surface }
    }

    fn click(&mut self) {
        let point = Point { x: 22., y: 12. };
        let click = [
            Input::ClickPress { point, clicks: 1 },
            Input::Release { point, window_local: None, cancelled: false },
        ];
        let click = click.map(|event| TimedInput { time: 0., event });
        self.page.step_inputs(&[], &click, self.surface, &mut Lines, |_, _, _| Tap::default()).unwrap();
    }

    fn press(&mut self) {
        let revision = self.page.snapshot().unwrap().revision;
        assert!(self.page.accessibility_action(revision, 0, AccessAction::Press, Tap::default(), &mut Lines).unwrap());
    }

    fn told(&self) -> (Option<bool>, String) {
        let view = self.page.snapshot().unwrap();
        (view.access[0].on, view.session.values().text(view.session.state()[0]).unwrap())
    }
}

#[test]
fn a_screen_reader_turns_a_switch_back_before_its_value_arrives() {
    for clicks_first in [false, true] {
        let mut heard = Heard::open();
        assert_eq!(heard.told(), (Some(false), String::new()));
        if clicks_first { heard.click() } else { heard.press() }
        assert_eq!(heard.told(), (Some(true), "true ".to_owned()));
        heard.press();
        assert_eq!(heard.told(), (Some(false), "true false ".to_owned()));
        heard.click();
        assert_eq!(heard.told(), (Some(true), "true false true ".to_owned()));
    }
}
