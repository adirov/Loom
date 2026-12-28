use super::{Fonts, Screen, compiled_with_observer, prepare, values::export};
use crate::{
    Record, Value, arguments::Arguments, export::pretty_with, files, protocol::printed,
    scenario::Scenarios,
};
use loom_runtime::{
    journal::{Journal, Moment, runs},
    model::Value as Runtime,
    values::Values,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::Path,
    rc::Rc,
    time::Instant,
};

const OPTIONS: [&str; 7] = [
    "--repo",
    "--profile",
    "--prelude",
    "--library",
    "--trust",
    "--scenario",
    "--journal",
];
const LIMIT: usize = 20_000;
const HIDDEN: &str = "<redacted>";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Call,
    Error,
    Event,
    Handled,
    Reply,
    Result,
    Source,
    State,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Error => "error",
            Self::Event => "event",
            Self::Handled => "handled",
            Self::Reply => "reply",
            Self::Result => "result",
            Self::Source => "source",
            Self::State => "state",
        }
    }
}

struct Entry {
    kind: Kind,
    name: String,
    fields: Vec<(&'static str, Value)>,
}

struct Redactor(Vec<String>);

impl Redactor {
    fn hides(&self, text: &str) -> bool {
        !text.is_empty()
            && self.0.iter().any(|secret| {
                text == secret
                    || (text.contains(secret.as_str())
                        && loom_strings::characters(secret).nth(2).is_some())
            })
    }
    fn value(&self, value: Value) -> Value {
        if self.0.is_empty() {
            return value;
        }
        match value {
            Value::String(text) if self.hides(&text) => Value::string(HIDDEN),
            Value::List(items) => {
                Value::list(items.iter().map(|item| self.value(item.clone())).collect())
            }
            Value::Record(fields) => Value::Record(Record::from_pairs(
                fields
                    .iter()
                    .map(|(name, item)| (name.clone(), self.value(item.clone()))),
            )),
            value => value,
        }
    }
    fn read(&self, values: Values<'_>, value: Runtime) -> Value {
        if let Runtime::Spans(_) = value {
            if values.text(value).is_ok_and(|text| self.hides(&text)) {
                return Value::string(HIDDEN);
            }
            return runs(values, value, export)
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
        }
        self.value(export(values, value).unwrap_or_default())
    }
}

#[derive(Default)]
pub(super) struct Log {
    names: RefCell<Vec<String>>,
    hidden: RefCell<BTreeSet<usize>>,
    entries: RefCell<VecDeque<Entry>>,
    discarded: Cell<usize>,
    playing: Cell<bool>,
    started: RefCell<BTreeMap<usize, (String, Instant)>>,
    faults: RefCell<Vec<String>>,
}

impl Log {
    fn push(&self, kind: Kind, name: &str, fields: Vec<(&'static str, Value)>) {
        let mut entries = self.entries.borrow_mut();
        if entries.len() == LIMIT {
            entries.drain(..LIMIT / 4);
            self.discarded.set(self.discarded.get() + LIMIT / 4);
        }
        entries.push_back(Entry {
            kind,
            name: name.to_owned(),
            fields,
        })
    }
    fn redactor(&self, values: Values<'_>, slots: &[Runtime]) -> Redactor {
        Redactor(
            self.hidden
                .borrow()
                .iter()
                .filter_map(|&slot| match slots.get(slot)? {
                    Runtime::String(id) => values.string(*id).ok(),
                    _ => None,
                })
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }
    pub(super) fn hide(&self, slots: impl Iterator<Item = usize>) {
        *self.hidden.borrow_mut() = slots.collect()
    }
    pub(super) fn fault(&self, message: String) {
        self.faults.borrow_mut().push(message)
    }
    pub(super) fn start(&self) {
        self.playing.set(true)
    }
    pub(super) fn replied(
        &self,
        values: Values<'_>,
        slots: &[Runtime],
        (name, started): &(String, Instant),
        handler: &str,
        arguments: &[Value],
    ) {
        let redactor = self.redactor(values, slots);
        let arguments = arguments.iter().map(|v| redactor.value(v.clone()));
        self.push(
            Kind::Reply,
            name,
            vec![
                ("arguments", Value::list(arguments.collect())),
                ("value", Value::string(handler)),
                ("durationMs", millis(started.elapsed().as_nanos() as u64)),
            ],
        )
    }
    fn failed(&self, message: &str) {
        self.push(Kind::Error, message, vec![])
    }
    fn errors(&self) -> Vec<Value> {
        self.entries
            .borrow()
            .iter()
            .filter(|entry| entry.kind == Kind::Error)
            .map(|entry| Value::string(&entry.name))
            .collect()
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        let discarded = self.discarded.get();
        let entries = self
            .entries
            .borrow()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let mut fields = Record::from_pairs([
                    ("sequence".into(), Value::Int((index + discarded) as i64)),
                    ("kind".into(), Value::string(entry.kind.name())),
                    ("name".into(), Value::string(&entry.name)),
                ]);
                for (name, value) in &entry.fields {
                    fields.set(name, value.clone())
                }
                Value::Record(fields)
            })
            .collect();
        let journal = Value::Record(Record::from_pairs([
            ("version".into(), Value::Int(1)),
            ("discarded".into(), Value::Int(discarded as i64)),
            ("entries".into(), Value::list(entries)),
        ]));
        super::bench::save(
            path,
            &pretty_with(&journal, printed, loom_strings::key_order),
        )
    }
}

fn millis(nanos: u64) -> Value {
    Value::Double(nanos as f64 / 1e6)
}

impl Journal for Log {
    fn record(&self, values: Values<'_>, slots: &[Runtime], moment: Moment<'_>) {
        let redactor = self.redactor(values, slots);
        let list = |arguments: &[Runtime]| {
            let arguments = arguments.iter().map(|&v| redactor.read(values, v));
            ("arguments", Value::list(arguments.collect()))
        };
        match moment {
            Moment::State {
                slot,
                value,
                previous,
            } => {
                let slot = slot.0 as usize;
                let secret = self.hidden.borrow().contains(&slot);
                let read = |value| match value {
                    Runtime::Null => Value::Null,
                    Runtime::String(id) if values.string(id) == Ok("") => Value::string(""),
                    _ if secret => Value::string(HIDDEN),
                    value => redactor.read(values, value),
                };
                let fields = vec![("value", read(value)), ("previous", read(previous))];
                if let Some(name) = self.names.borrow().get(slot) {
                    self.push(Kind::State, name, fields)
                }
            }
            Moment::Handled { name, arguments } => {
                self.push(Kind::Handled, name, vec![list(arguments)])
            }
            Moment::Emitted { name, arguments } => {
                self.push(Kind::Event, name, vec![list(arguments)])
            }
            Moment::Called { name, arguments } => self.push(
                Kind::Call,
                name,
                vec![list(arguments), ("durationMs", millis(0))],
            ),
            Moment::Asked {
                name,
                arguments,
                value,
                nanos,
            } => {
                let value = redactor.read(values, value);
                self.push(
                    Kind::Call,
                    name,
                    vec![
                        list(arguments),
                        ("value", value),
                        ("durationMs", millis(nanos)),
                    ],
                )
            }
            Moment::Subscribed { .. } if !self.playing.get() => self.entries.borrow_mut().clear(),
            Moment::Subscribed {
                slot,
                name,
                arguments,
            } => {
                self.push(Kind::Source, name, vec![list(arguments)]);
                let source = (name.to_owned(), Instant::now());
                self.started.borrow_mut().insert(slot.0 as usize, source);
            }
            Moment::Delivered { slot, value } => {
                let started = self.started.borrow();
                let Some((name, started)) = started.get(&(slot.0 as usize)) else {
                    return;
                };
                let spent = started.elapsed().as_nanos() as u64;
                let value = redactor.read(values, value);
                self.push(
                    Kind::Result,
                    name,
                    vec![("value", value), ("durationMs", millis(spent))],
                )
            }
        }
    }
    fn count(&self) -> usize {
        self.discarded.get() + self.entries.borrow().len()
    }
    fn keep(&self, count: usize) {
        let count = count.saturating_sub(self.discarded.get());
        self.entries.borrow_mut().truncate(count)
    }
}

pub fn command(args: &[String], fonts: Fonts) -> Result<String, String> {
    let parsed = Arguments::parse("run", args, &OPTIONS, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("run", 1..=1)?;
    let output = parsed
        .values
        .get("--journal")
        .ok_or("loomc run requires --journal <out.json>")?;
    let requested = Path::new(output);
    let output = crate::agent::task::standardized(requested);
    let file = files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let destination = output.canonicalize().ok();
    if let Some(destination) = &destination {
        if destination == &file {
            return Err("the journal path would overwrite the input source".into());
        }
        if super::shot::protected_inputs(Some(&file), &parsed, &configured).contains(destination) {
            return Err("the journal path would overwrite an input file".into());
        }
    }
    let env = &configured.env;
    let log = Rc::new(Log::default());
    let module_collision = Cell::new(false);
    let observe = |path: &Path| {
        if destination.as_deref() == Some(path) {
            module_collision.set(true);
        }
    };
    let played = (|| {
        let name = parsed.values.get("--scenario").copied();
        let scenarios = Scenarios::load(&file);
        let scenario = scenarios
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|scenarios| scenarios.resolve(name.unwrap_or("default")));
        let compile = || {
            let source = fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let libraries = super::registry(&file, env)?;
            let page = compiled_with_observer(&file, &source, env, &libraries, false, &observe)
                .map_err(|e| e.to_string())?;
            Ok::<_, String>((page, libraries))
        };
        // A failed scenario is written to the journal too. Resolve imports
        // before any such write to an existing file, but retain error order.
        let page = destination.is_some().then(compile);
        let scenario = scenario?;
        let (page, libraries) = page.unwrap_or_else(compile)?;
        if module_collision.get() {
            return Err("the journal path would overwrite an input file".into());
        }
        scenario.validate(&page.document, &libraries)?;
        let slots = page.document.state.iter().map(|slot| slot.name.to_string());
        *log.names.borrow_mut() = slots.collect();
        log.hide(super::profile::secret_slots(&page.document).into_iter());
        let mut page = prepare(page.document, &libraries, env, Default::default())?;
        page.journal = Some(log.clone());
        Screen::run(&page, scenario, |screen| {
            for action in &scenario.actions {
                screen.action(action)?
            }
            Ok(())
        })?;
        log.faults.borrow().first().cloned().map_or(Ok(()), Err)
    })();
    if module_collision.get() {
        return Err("the journal path would overwrite an input file".into());
    }
    if let Err(message) = &played {
        log.failed(message)
    }
    log.save(&output)?;
    played?;
    let count = log.entries.borrow().len();
    let errors = log.errors();
    let output = if requested.is_absolute() && destination.is_none() {
        files::absolute(requested).unwrap_or(output)
    } else {
        output
    };
    let output = output.to_string_lossy();
    if parsed.json {
        return Ok(printed(&Value::Record(Record::from_pairs([
            ("journal".into(), Value::string(&output)),
            ("entries".into(), Value::Int(count as i64)),
            ("errors".into(), Value::list(errors)),
            ("ok".into(), Value::Bool(true)),
        ]))));
    }
    let mut text = format!("Recorded {count} entries in {output}");
    for error in errors.iter().take(8) {
        text.push('\n');
        text.push_str(error.as_str().unwrap_or_default())
    }
    Ok(text)
}
