use super::{
    keyboard::{Text, flags},
    lines::Lines,
    recording::{self, Event, State, compile, quoted, replay_only, screen::Host},
    screen::Screen,
};
use loom_runtime::{
    controls::{
        Point,
        batch::Input as PageInput,
        caret_places::CaretPlaces,
        input_keys::{System, code},
        typing::{Keeper, Press, Row, Rows, Typed},
        wheel::Phase,
    },
    layout::{box_model::Size, tree::Kind},
    model::Frame,
    page::Surface,
    session::{Event as PageEvent, Input},
};
use loom_tools::Value;

struct Held {
    screen: Screen,
    system: System,
    rows: Rows,
}

fn rows(lines: &Lines) -> Rows {
    let rows = lines.rows().enumerate().map(|(row, (units, letters, right_to_left))| Row {
        units,
        y: row as f64 * 10.,
        height: 10.,
        right_to_left,
        places: CaretPlaces::new(letters, right_to_left, false),
    });
    let rows: Vec<_> = rows.collect();
    let area = Frame { x: 0., y: 0., width: f64::MAX, height: rows.len() as f64 * 10. };
    Rows { rows, area }
}

impl Held {
    fn open(event: &Event, system: System) -> Self {
        let [width, height] = ["width", "height"].map(|side| event.number(side).unwrap());
        let surface = Surface { viewport: Size { width, height }, accessibility: true, now: event.at, ..Surface::default() };
        Self { screen: Screen::open(&compile(event.list("loom")), surface), system, rows: Rows::default() }
    }

    fn built_rows(&self) -> (std::ops::Range<u32>, Vec<u32>) {
        let session = self.screen.session();
        let list = session.instances().iter().find(|node| session.lazy_rows(node.identity).is_some()).unwrap().identity;
        (session.lazy_rows(list).unwrap().1, session.retained_rows(list).unwrap().to_vec())
    }

    fn send(&mut self, input: Typed<'_>) {
        let Screen { page, surface, .. } = &mut self.screen;
        let outcome = page.type_into(input, &Text, &self.rows, self.system, *surface, &mut Host).unwrap();
        let shown = page.snapshot().unwrap().layout.focused_field().map(|(_, field)| field.identity);
        assert_eq!(shown, page.focused_identity(), "the caret stands in another field");
        if let Some((Keeper::Slot(slot), text)) = outcome.stored {
            assert_eq!(self.screen.text(loom_runtime::model::SlotId(slot)), text);
        }
        self.screen.collect();
    }

    fn place(&self, id: &str) -> usize {
        let field = self.screen.named(id).unwrap();
        let fields = (0..field).filter(|node| {
            let kind = Kind::from_code(self.screen.instance(*node).kind);
            matches!(kind, Some(Kind::TextField | Kind::SearchField))
        });
        fields.count()
    }

    fn perform(&mut self, event: &Event) {
        let text = || event.text("text").unwrap();
        let point = || Point { x: event.number("x").unwrap(), y: event.number("y").unwrap() };
        match event.kind.as_str() {
            "open" | "wait" => {}
            "set" => {
                let value = match event.value("to").unwrap() {
                    Value::Bool(value) => Input::Bool(*value),
                    value => Input::Text(value.as_str().unwrap()),
                };
                let slot = self.screen.slot(event.text("state").unwrap());
                self.screen.step(&[PageEvent::Set(slot, value)]);
                self.send(Typed::Key { code: u16::MAX, letter: None, flags: 0 });
            }
            "focus" => self.send(Typed::Focus(event.text("id").map(|id| self.place(id)), None)),
            "type" => {
                for character in loom_strings::characters(text()) {
                    self.send(Typed::Text(character));
                }
            }
            "insert" => self.send(Typed::Text(text())),
            "paste" => self.send(Typed::Paste(text())),
            "mark" => {
                let ends: Vec<_> = event.list("selected").iter().filter_map(Value::as_int).collect();
                let end = text().encode_utf16().count();
                let (start, end) = match ends[..] {
                    [start, .., end] => (start as usize, end as usize),
                    _ => (end, end),
                };
                self.send(Typed::Marked { text: text(), start, end });
            }
            "unmark" => self.send(Typed::Unmark),
            "select" => {
                let [from, to] = ["from", "to"].map(|end| event.number(end).unwrap() as usize);
                self.send(Typed::Caret { offset: from, clicks: 1 });
                let arrow = code(if to < from { "left" } else { "right" }).unwrap();
                while self.screen.page.field_edit().is_some_and(|edit| edit.caret() != to) {
                    self.send(Typed::Key { code: arrow, letter: None, flags: flags(self.system, &["shift"]) });
                }
            }
            "down" => {
                self.screen.input(PageInput::ClickPress { point: point(), clicks: 1 });
                let press = Press { point: point(), clicks: 1, extends: event.has("modifiers", "shift") };
                self.send(Typed::Focus(None, Some(press)));
            }
            "up" => {
                self.screen.input(PageInput::Release { point: point(), window_local: None, cancelled: false });
            }
            "wheel" => {
                self.screen.input(PageInput::Wheel {
                    point: point(),
                    dx: 0.,
                    dy: event.number("dy").unwrap(),
                    phase: Phase::None,
                    momentum: Phase::None,
                    precise: true,
                    modifiers: 0,
                    inverted: false,
                });
            }
            "key" if event.text("key") == Some("tab") => {
                let forward = !event.has("modifiers", "shift");
                self.screen.inputs(&[PageInput::Traverse { forward }, PageInput::RevealFocus]);
            }
            "key" => {
                let name = event.text("key").unwrap();
                let held: Vec<_> = ["shift", "ctrl", "alt"].into_iter().filter(|key| event.has("modifiers", key)).collect();
                let letter = (name.len() == 1).then_some(name);
                self.send(Typed::Key { code: code(name).unwrap_or(0), letter, flags: flags(self.system, &held) });
            }
            kind => panic!("the window has no such event: {kind}"),
        }
    }

    fn state(&self) -> Vec<(String, String)> {
        let mut values = Vec::new();
        let focused = self.screen.page.snapshot().unwrap().layout.focused_field().map(|(_, field)| field.identity);
        let focused = focused.and_then(|identity| self.screen.id(self.screen.find(identity)?));
        values.extend(focused.map(|id| ("focus", id)));
        if let Some(edit) = self.screen.page.field_edit() {
            values.push(("text", quoted(edit.text())));
            values.push(("selection", format!("{} {}", edit.anchor(), edit.caret())));
            values.extend(edit.marked().map(|marked| ("marked", format!("{} {}", marked.start, marked.end))));
            values.push(("undo", edit.undo_depth().to_string()));
            values.push(("redo", edit.can_redo().to_string()));
        }
        let values = values.into_iter().map(|(key, value)| (key.to_owned(), value));
        values.chain(self.screen.read_out()).collect()
    }
}

fn play(name: &str, system: System) {
    let mut held: Option<Held> = None;
    let compared = |line: &str| {
        let key = line.split(' ').next().unwrap_or_default();
        let is_list = name == "typing-list";
        key == "!"
            || key.starts_with("reads.") && !(is_list && line.ends_with("\"\""))
            || ["focus", "text", "selection", "marked", "undo", "redo"].contains(&key)
    };
    let result = replay_only(name, compared, |event| {
        if event.kind == "open" {
            held = Some(Held::open(event, system));
        }
        let held = held.as_mut().unwrap();
        held.screen.surface.now = event.at;
        held.perform(event);
        let text = held.screen.page.field_edit().map_or("", |edit| edit.text()).to_owned();
        held.rows = rows(&Lines::new(&text, &event.measured));
        State {
            happened: held.screen.calls.drain(..).map(super::spoken).collect(),
            values: held.state().into_iter().filter(|(key, value)| compared(&format!("{key} {value}"))).collect(),
        }
    });
    println!("{name}, {system:?}: {} sequences, {} states", result.sequences, result.states);
    let unexpected = recording::unexpected(name, &result.differences, include_str!("known-held.txt"));
    assert!(unexpected.is_empty(), "{system:?}\n{}", unexpected.join("\n\n"));
}

macro_rules! recorded {
    ($($test:ident $name:literal $($system:ident)+;)+) => {$(
        #[test]
        fn $test() {
            $(play($name, System::$system);)+
        }
    )+};
}

recorded! {
    letters "typing" Windows Linux;
    emoji "typing-emoji" Windows Linux;
    accents "typing-accents" Windows Linux;
    words "typing-words" Windows Linux;
    lines "typing-lines" Windows Linux;
    undo "typing-undo" Windows Linux;
    paste "typing-paste" Windows Linux;
    return_key "typing-return" Windows Linux;
    right_to_left "typing-right-to-left" Windows Linux;
    composition "typing-composition" Windows Linux;
    focus "typing-focus" Windows Linux;
    search "typing-search" Windows Linux;
    page "typing-page" Windows Linux;
    rows_around_the_field "typing-rows" Windows Linux;
    rows_of_a_list "typing-list" Windows Linux;
    keys_of_windows "typing-keys-windows" Windows;
    keys_of_linux "typing-keys-linux" Linux;
}

#[test]
fn a_field_that_is_away_keeps_its_row_alone() {
    let mut held = None;
    replay_only("typing-list", |_| false, |event| {
        if event.kind == "open" {
            held = Some(Held::open(event, System::Linux));
        }
        let held = held.as_mut().unwrap();
        held.screen.surface.now = event.at;
        held.perform(event);
        held.screen.step(&[]);
        let (range, kept) = held.built_rows();
        assert!(range.len() <= 24 && kept.len() <= 1, "{event:?}: {range:?} {kept:?}");
        State::default()
    });
}
