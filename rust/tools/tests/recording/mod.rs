pub mod screen;

use loom_tools::{Record, Value, json};
use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
    fs,
};

#[derive(Clone, Debug)]
pub struct Event {
    pub at: f64,
    pub kind: String,
    pub measured: BTreeMap<String, String>,
    line: String,
    values: Record,
}

impl Event {
    pub fn value(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.value(name)?.as_str()
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.value(name)?.as_double()
    }

    pub fn list(&self, name: &str) -> &[Value] {
        self.value(name)
            .and_then(Value::as_list)
            .unwrap_or_default()
    }

    pub fn has(&self, list: &str, text: &str) -> bool {
        self.list(list)
            .iter()
            .any(|value| value.as_str() == Some(text))
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub happened: Vec<String>,
    pub values: Vec<(String, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Difference {
    pub sequence: String,
    pub event: String,
    pub recorded: Vec<String>,
    pub played: Vec<String>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "== {}\n> {}", self.sequence, self.event)?;
        for (mark, lines) in [("-", &self.recorded), ("+", &self.played)] {
            for line in lines {
                write!(f, "\n  {mark} {line}")?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Replay {
    pub sequences: usize,
    pub states: usize,
    pub differences: Vec<Difference>,
}

fn escapes(c: char) -> bool {
    matches!(c as u32,
        0..=0x1f | 0x7f..=0xa0 | 0xad | 0x300..=0x36f | 0x61c | 0x200b..=0x200f | 0x20d0..=0x20ff |
        0x2028..=0x202f | 0x2060..=0x206f | 0xfe00..=0xfe0f | 0xfeff | 0x1f3fb..=0x1f3ff
    )
}

pub fn quoted(text: &str) -> String {
    let mut result = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if escapes(c) => write!(result, "\\u{{{:x}}}", c as u32).unwrap(),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

pub fn number(value: f64) -> String {
    if value == 0. {
        "0".into()
    } else {
        value.to_string()
    }
}

pub fn compile(lines: &[Value]) -> Vec<u8> {
    let lines: Vec<_> = lines.iter().filter_map(Value::as_str).collect();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let compiled = loom_compiler::compile(&lines.join("\n"), &options).unwrap();
    compiled.document.encoded().unwrap()
}

fn read(name: &str, extension: &str) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Tests/Fixtures/events");
    let path = format!("{folder}/{name}.{extension}");
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path}: {error}"))
        .replace('\r', "")
}

fn events(name: &str) -> Vec<Event> {
    let text = read(name, "json");
    let file = json::read(text.as_bytes(), 1 << 20, 24, true)
        .unwrap_or_else(|| panic!("{name}.json can't be read"));
    let field = |key: &str| {
        file.as_record()
            .and_then(|record| record.get(key))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let lines = text
        .lines()
        .map(|line| line.trim().trim_end_matches(','))
        .filter(|line| line.starts_with("{\"at\""));
    let (page, events, mut lines) = (field("page"), field("events"), lines);
    let events: Vec<_> = events
        .as_list()
        .unwrap()
        .iter()
        .map(|event| {
            let mut values = event.as_record().unwrap().clone();
            let kind = values
                .get("kind")
                .and_then(Value::as_str)
                .unwrap()
                .to_owned();
            if kind == "open" {
                values = page.as_record().unwrap().merging(&values);
            }
            Event {
                at: values.get("at").and_then(Value::as_double).unwrap(),
                kind,
                measured: BTreeMap::new(),
                line: lines
                    .next()
                    .expect("an event stands in a line of its own")
                    .into(),
                values,
            }
        })
        .collect();
    assert_eq!(
        events[0].kind, "open",
        "{name}.json starts with the opening of the page"
    );
    assert!(
        events.is_sorted_by_key(|event| event.at),
        "{name}.json isn't in the order of time"
    );
    events
}

fn alone(lines: &[String], others: &[String]) -> Vec<String> {
    let mut lines = lines.to_vec();
    lines.retain(|line| !others.contains(line));
    lines
}

fn compare(recorded: &State, played: &State) -> [Vec<String>; 2] {
    let happened = [&recorded.happened, &played.happened];
    let mut sides = [
        alone(happened[0], happened[1]),
        alone(happened[1], happened[0]),
    ];
    if happened[0] != happened[1] && sides.iter().all(Vec::is_empty) {
        sides = happened.map(Clone::clone);
    }
    for side in &mut sides {
        side.iter_mut().for_each(|line| line.insert_str(0, "! "));
    }
    let lines = |state: &State| {
        state
            .values
            .iter()
            .map(|(key, value)| format!("{key} {value}"))
            .collect::<Vec<_>>()
    };
    let values = [lines(recorded), lines(played)];
    sides[0].extend(alone(&values[0], &values[1]));
    sides[1].extend(alone(&values[1], &values[0]));
    sides
}

pub fn replay(name: &str, perform: impl FnMut(&Event) -> State) -> Replay {
    replay_only(name, |_| true, perform)
}

pub fn replay_only(name: &str, compared: impl Fn(&str) -> bool, perform: impl FnMut(&Event) -> State) -> Replay {
    replay_with(name, compared, |_, _| None, perform)
}

pub fn replay_with(
    name: &str,
    compared: impl Fn(&str) -> bool,
    expected: impl Fn(&str, &Event) -> Option<State>,
    mut perform: impl FnMut(&Event) -> State,
) -> Replay {
    let mut result = Replay::default();
    let answers = read(name, "txt");
    let mut answers = answers.lines().filter(|line| !line.is_empty()).peekable();
    let stale = || format!("{name}.txt doesn't belong to {name}.json, record it again");
    let mut sequence = String::new();
    let mut recorded = State::default();
    let mut measured = BTreeMap::new();
    let mut standing = Vec::new();
    for mut event in events(name) {
        if event.kind == "open" {
            result.sequences += 1;
            let about = event.text("about").unwrap_or_default();
            sequence = format!("{name}: {about}");
            recorded.values.clear();
            measured.clear();
            standing.clear();
            assert_eq!(
                answers.next(),
                Some(format!("== {about}").as_str()),
                "{}",
                stale()
            );
        }
        assert_eq!(
            answers.next(),
            Some(format!("> {}", event.line).as_str()),
            "{}",
            stale()
        );
        recorded.happened.clear();
        while let Some(line) = answers.next_if(|line| line.starts_with("  ")) {
            if !line.starts_with("  ? ") && !compared(&line[2..]) {
                continue;
            }
            if let Some(call) = line.strip_prefix("  ! ") {
                recorded.happened.push(call.to_owned());
                continue;
            }
            let answer = line.strip_prefix("  ? ");
            let (key, value) = answer
                .unwrap_or(&line[2..])
                .split_once(' ')
                .expect("a key and a value");
            if answer.is_some() {
                measured.remove(key);
                if value != "-" {
                    measured.insert(key.to_owned(), value.to_owned());
                }
                continue;
            }
            recorded.values.retain(|(other, _)| other != key);
            if value != "-" {
                recorded.values.push((key.to_owned(), value.to_owned()));
            }
        }
        result.states += 1;
        event.measured.clone_from(&measured);
        let frame = expected(&sequence, &event);
        let sides = compare(frame.as_ref().unwrap_or(&recorded), &perform(&event));
        let new = sides.each_ref().map(|side| {
            let mut lines = side.clone();
            lines.retain(|line| line.starts_with('!') || !standing.contains(line));
            lines
        });
        standing = sides.concat();
        let [recorded, played] = new;
        if !recorded.is_empty() || !played.is_empty() {
            result.differences.push(Difference {
                sequence: sequence.clone(),
                event: event.line,
                recorded,
                played,
            });
        }
    }
    assert_eq!(answers.next(), None, "{}", stale());
    result
}

pub fn unexpected(name: &str, differences: &[Difference], known: &str) -> Vec<String> {
    let known: Vec<_> = known
        .replace('\r', "")
        .split("\n\n")
        .map(|block| {
            block
                .lines()
                .filter(|line| !line.starts_with('#'))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|block| block.starts_with(&format!("== {name}: ")))
        .collect();
    let found: Vec<_> = differences.iter().map(Difference::to_string).collect();
    let new = found.iter().filter(|block| !known.contains(block));
    let gone = known.iter().filter(|block| !found.contains(block));
    new.map(|block| format!("a new difference:\n{block}"))
        .chain(gone.map(|block| format!("equal now, remove it from the list:\n{block}")))
        .collect()
}
