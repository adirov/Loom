#![forbid(unsafe_code)]

mod keyboard;
mod lines;
#[path = "../recording/mod.rs"]
mod recording;
mod screen;

use keyboard::Keyboard;
use loom_runtime::{
    controls::{field::EditKind, input_keys::System},
    layout::box_model::Size,
    page::Surface,
    session::{Event as PageEvent, Input},
};
use loom_tools::Value;
use recording::{Event, State, compile, number, quoted, replay, unexpected};
use screen::Screen;

fn perform(screen: &mut Screen, keyboard: &mut Keyboard, event: &Event) {
    let text = || event.text("text").unwrap();
    let unit = |name| event.number(name).unwrap() as usize;
    match event.kind.as_str() {
        "set" => {
            let value = match event.value("to").unwrap() {
                Value::Bool(value) => Input::Bool(*value),
                value => Input::Text(value.as_str().unwrap()),
            };
            screen.step(&[PageEvent::Set(
                screen.slot(event.text("state").unwrap()),
                value,
            )]);
            keyboard.follow(screen);
        }
        "focus" => {
            let field = event.text("id").map(|id| screen.named(id).unwrap());
            keyboard.focus(screen, field);
        }
        "type" => {
            for character in loom_strings::characters(text()) {
                keyboard.insert(screen, character, EditKind::Typing);
            }
        }
        "insert" if text().is_empty() => keyboard.cancel(screen),
        "insert" => keyboard.insert(screen, text(), EditKind::Typing),
        "paste" => keyboard.insert(screen, text(), EditKind::Other),
        "mark" => {
            let selected: Vec<_> = event
                .list("selected")
                .iter()
                .filter_map(Value::as_int)
                .collect();
            let selected = selected
                .first()
                .zip(selected.last())
                .map(|(from, to)| *from as usize..*to as usize);
            keyboard.mark(screen, text(), selected);
        }
        "unmark" => keyboard.unmark(screen),
        "select" => keyboard.select(screen, unit("from")..unit("to")),
        "key" => {
            let held = ["shift", "ctrl", "alt"]
                .into_iter()
                .filter(|key| event.has("modifiers", key));
            keyboard.key(
                screen,
                event.text("key").unwrap(),
                &held.collect::<Vec<_>>(),
            );
        }
        kind => panic!("an unknown kind of event: {kind}"),
    }
}

fn state(screen: &Screen, keyboard: &Keyboard) -> Vec<(String, String)> {
    let mut values = Vec::new();
    let mut add = |key: &str, value: String| values.push((key.to_owned(), value));
    if let Some((instance, edit)) = keyboard.instance().zip(keyboard.edit()) {
        add("focus", screen.id(instance).unwrap());
        add("text", quoted(edit.text()));
        add("selection", format!("{} {}", edit.anchor(), edit.caret()));
        if let Some(marked) = edit.marked() {
            add("marked", format!("{} {}", marked.start, marked.end));
        }
        add("undo", edit.undo_depth().to_string());
        add("redo", edit.can_redo().to_string());
        if let Some((row, column)) = keyboard.caret() {
            add("caret", format!("{row} {column}"));
        }
    }
    values.extend(screen.read_out());
    values
}

fn spoken((name, arguments): (String, Vec<Value>)) -> String {
    let shown = |value: &Value| match value {
        Value::String(text) => quoted(text),
        Value::Double(value) => number(*value),
        value => value.text(),
    };
    let words: Vec<_> = std::iter::once(name)
        .chain(arguments.iter().map(shown))
        .collect();
    words.join(" ")
}

fn play(name: &str, known: &str, system: System) {
    let mut opened: Option<(Screen, Keyboard)> = None;
    let result = replay(name, |event| {
        if event.kind == "open" {
            let [width, height] = ["width", "height"].map(|side| event.number(side).unwrap());
            let surface = Surface {
                viewport: Size { width, height },
                accessibility: true,
                now: event.at,
                ..Surface::default()
            };
            let screen = Screen::open(&compile(event.list("loom")), surface);
            opened = Some((screen, Keyboard::new(system)));
        }
        let (screen, keyboard) = opened.as_mut().unwrap();
        if event.kind != "open" {
            screen.calls.clear();
            screen.wait(event.at);
            perform(screen, keyboard, event);
        }
        keyboard.measure(&event.measured);
        State {
            happened: screen.calls.drain(..).map(spoken).collect(),
            values: state(screen, keyboard),
        }
    });
    println!(
        "{name}, {system:?}: {} sequences, {} states",
        result.sequences, result.states
    );
    let unexpected = unexpected(name, &result.differences, known);
    assert!(
        unexpected.is_empty(),
        "{system:?}\n{}",
        unexpected.join("\n\n")
    );
}

macro_rules! recorded {
    ($($test:ident $name:literal $($system:ident)+;)+) => {$(
        #[test]
        fn $test() {
            $(play($name, include_str!("known.txt"), System::$system);)+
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
    limits "typing-limits" Windows Linux;
    search "typing-search" Windows Linux;
    secret "typing-secret" Windows Linux;
    focus "typing-focus" Windows Linux;
    page "typing-page" Windows Linux;
    keys_of_windows "typing-keys-windows" Windows;
    keys_of_linux "typing-keys-linux" Linux;
}
