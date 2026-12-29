//! `loomc record`: plays a scenario, keeps what each redraw showed, and replays one step.
//!
//! The recording keeps the same things as the Swift `LoomRecordingTrace`: per frame the size, the state, the scroll offset, the
//! inputs since the previous frame and the frame rectangles of the element rows, in a ring of at most 600 frames and 8 MiB.
use super::{
    Arguments, Fields, Query, Record, Row, RowWindow, Scenarios, Screen, Surface, Value, files,
    inspected_rows, located, state, string,
};
use crate::{
    arguments::OPTIONS,
    protocol::{object, printed},
    runner::Fonts,
};
use loom_compiler::{NodeKind, PropKey};
use std::{
    cell::RefCell,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::Path,
    rc::Rc,
    time::Instant,
};

const SECONDS: f64 = 30.;
const SNAPSHOT_ROWS: usize = 513;
const DETAIL_ROWS: usize = 80;
const DETAIL_TOKENS: usize = 2400;
const SNAPSHOT_TOKENS: usize = 8000;
const STORAGE: usize = 8 << 20;
const FRAMES: usize = 600;
const EVENTS: usize = 256;
const EVENT_BYTES: usize = 524288;
const FRAME_BYTES: usize = 2 << 20;

struct Scroll {
    id: String,
    horizontal: bool,
    offset: f64,
}

struct Frame {
    time: f64,
    size: (f64, f64),
    slots: Vec<Value>,
    scroll: Option<Scroll>,
    events: Vec<Value>,
    geometry: Vec<Value>,
    content: Option<u64>,
    bytes: usize,
}

struct Inputs(RefCell<Vec<Value>>, Vec<String>);

impl loom_runtime::journal::Trace for Inputs {
    fn delivered(
        &self,
        values: loom_runtime::values::Values<'_>,
        slot: u32,
        value: loom_runtime::model::Value,
    ) {
        let value = super::export(values, value).unwrap_or(Value::Null);
        let name = self.1.get(slot as usize).map_or("", String::as_str);
        let event = object([
            ("kind", Value::string("source")),
            ("name", Value::string(name)),
            ("arguments", Value::list(vec![value])),
        ]);
        let mut pending = self.0.borrow_mut();
        // The mock runner offers the first value of a source twice, under two subscription numbers.
        if pending.last() != Some(&event) {
            pending.push(event)
        }
    }

    fn performed(
        &self,
        values: loom_runtime::values::Values<'_>,
        action: u32,
        element: loom_runtime::model::Value,
        arguments: &[loom_runtime::model::Value],
    ) {
        let convert = |value| super::export(values, value).unwrap_or(Value::Null);
        let id = match convert(element) {
            Value::String(id) => id.to_string(),
            _ => String::new(),
        };
        let mut list = vec![Value::string(&id)];
        list.extend(arguments.iter().map(|v| convert(*v)));
        self.0.borrow_mut().push(object([
            ("kind", Value::string("input")),
            ("name", Value::string(&action.to_string())),
            ("arguments", Value::list(list)),
        ]))
    }
}

struct Trace {
    inputs: Rc<Inputs>,
    origin: Instant,
    seconds: i64,
    live: bool,
    frames: Vec<Frame>,
    storage: usize,
    dropped: usize,
    cursor: usize,
    attached: bool,
    settle: bool,
}

/// The bytes the Swift runtime charges for a value that leaves the runtime, or nothing when it does not fit.
fn trace_size(value: &Value, limit: usize) -> Option<usize> {
    fn charge(value: &Value, remaining: &mut i64, depth: i32) -> bool {
        *remaining -= 16;
        if *remaining < 0 || depth < 0 {
            return false;
        }
        match value {
            Value::String(text) => {
                if text.len() > 1 << 20 {
                    return false;
                }
                *remaining -= text.len() as i64
            }
            Value::List(items) => {
                if items.len() > 100_000 {
                    return false;
                }
                for item in items.iter() {
                    if !charge(item, remaining, depth - 1) {
                        return false;
                    }
                }
            }
            Value::Record(fields) => {
                if fields.len() > 100_000 {
                    return false;
                }
                for (key, item) in fields.iter() {
                    if key.len() > 1 << 20 {
                        return false;
                    }
                    *remaining -= key.len() as i64;
                    if !charge(item, remaining, depth - 1) {
                        return false;
                    }
                }
            }
            _ => (),
        }
        *remaining >= 0
    }
    let mut remaining = limit as i64;
    charge(value, &mut remaining, 32).then(|| limit - remaining as usize)
}

fn mask(text: &str) -> String {
    "x".repeat(loom_strings::characters(text).count())
}

fn masked(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::string(&mask(text)),
        Value::List(items) => Value::list(items.iter().map(masked).collect()),
        Value::Record(fields) => {
            let mut pairs: Vec<_> = fields.iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(b.0));
            Value::list(
                pairs
                    .into_iter()
                    .map(|(key, item)| Value::list(vec![Value::string(&mask(key)), masked(item)]))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

fn masked_events(events: &[Value]) -> Value {
    Value::list(
        events
            .iter()
            .filter(|event| event.as_record().is_some())
            .map(|event| {
                object([
                    ("kind", Value::string(event.string("kind").unwrap_or(""))),
                    ("arguments", masked(event.field("arguments"))),
                ])
            })
            .collect(),
    )
}

/// The rows of one query, the way the Swift inspector marks a list that hit its limit.
fn inspected(screen: &mut Screen<'_>, query: Query<'_>) -> Result<Vec<Row>, String> {
    let limit = query.limit;
    let mut rows = inspected_rows(screen, &query)?;
    if rows.len() == limit && limit > 1 {
        rows.pop();
        if let Some(last) = rows.last_mut() {
            last.cut()
        }
    }
    Ok(rows)
}

fn snapshot(screen: &mut Screen<'_>) -> Result<Vec<Row>, String> {
    inspected(
        screen,
        Query {
            limit: SNAPSHOT_ROWS,
            budget: SNAPSHOT_TOKENS * 3,
            ..Default::default()
        },
    )
}

pub(super) fn snapshot_content(screen: &mut Screen<'_>) -> Result<i64, String> {
    let rows = snapshot(screen)?;
    Ok(layout(&rows).1.map_or(0, |hash| hash as i64))
}

/// What identifies a row for comparing a recorded frame with its replay, and the rectangles of the rows.
fn layout(rows: &[Row]) -> (Vec<Value>, Option<u64>) {
    let mut hash = DefaultHasher::new();
    for row in rows.iter().take(512) {
        for key in ["kind", "id", "text"] {
            row.fields.string(key).hash(&mut hash)
        }
        row.fields.integer("depth").hash(&mut hash);
        match row.fields.field("value") {
            Value::Double(n) => Some(n.to_bits()),
            _ => None,
        }
        .hash(&mut hash);
        match row.fields.field("tappable") {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
        .hash(&mut hash);
    }
    let geometry = rows
        .iter()
        .take(512)
        .filter(|row| row.fields.field("frame").as_list().is_some())
        .map(|row| row.fields.field("frame").clone())
        .collect();
    (geometry, (rows.len() <= 512).then(|| hash.finish()))
}

fn scroll_of(screen: &Screen<'_>) -> Option<Scroll> {
    let count = screen.runtime.instances().len();
    (0..count)
        .find(|&i| {
            screen.viewport.scrollable(i)
                && screen.viewport.furthest(i) > 0.
                && screen.viewport.active(i)
                && screen.viewport.bounds(i).1
                && !screen.ancestors(i).any(|n| screen.hidden(n))
        })
        .map(|i| Scroll {
            id: string(screen, i, PropKey::Id),
            horizontal: super::kind_of(screen, i) == Some(NodeKind::Hscroll),
            offset: screen.viewport.position(i),
        })
}

fn restore(screen: &mut Screen<'_>, saved: &Scroll) -> Result<(), String> {
    let target = if saved.id.is_empty() {
        let count = screen.runtime.instances().len();
        (0..count).find(|&i| {
            screen.viewport.scrollable(i)
                && (saved.horizontal || super::kind_of(screen, i) != Some(NodeKind::Hscroll))
                && screen.viewport.furthest(i) > 0.
                && screen.viewport.active(i)
                && screen.viewport.bounds(i).1
                && !screen.ancestors(i).any(|n| screen.hidden(n))
        })
    } else {
        screen.index(&saved.id)
    };
    let Some(target) = target else { return Ok(()) };
    let delta = saved.offset - screen.viewport.position(target);
    if delta.abs() > 0.001 && screen.viewport.scroll(target, delta) {
        screen.layout()?;
        screen.advance(0.)?
    }
    Ok(())
}

impl Trace {
    fn capture(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        if self.settle {
            screen.viewport.page.build_settled_rows()
        }
        let rows = snapshot(screen)?;
        let slots = state(screen)?;
        let scroll = scroll_of(screen);
        let pending = std::mem::take(&mut *self.inputs.0.borrow_mut());
        if !self.attached {
            return Ok(());
        }
        let time = self.origin.elapsed().as_secs_f64();
        let mut events = vec![];
        let mut event_bytes = 0;
        for event in pending {
            match trace_size(&event, EVENT_BYTES - event_bytes) {
                Some(bytes) if events.len() < EVENTS => {
                    event_bytes += bytes;
                    events.push(event)
                }
                _ => self.dropped += 1,
            }
        }
        let key = Value::list(vec![Value::list(slots.clone()), Value::Null]);
        let Some(bytes) = trace_size(&key, FRAME_BYTES) else {
            self.dropped += 1;
            return Ok(());
        };
        let (geometry, content) = layout(&rows);
        let size = bytes + event_bytes + 256 + geometry.len() * 80;
        while let Some(first) = self.frames.first() {
            if time - first.time > self.seconds as f64
                || self.frames.len() >= FRAMES
                || self.storage + size > STORAGE
            {
                self.storage -= self.frames.remove(0).bytes;
                self.cursor = self.cursor.saturating_sub(1);
            } else {
                break;
            }
        }
        let viewport = screen.viewport.size;
        self.frames.push(Frame {
            time,
            size: (viewport.width, viewport.height),
            slots,
            scroll,
            events,
            geometry,
            content,
            bytes: size,
        });
        self.storage += size;
        Ok(())
    }
}

struct Options<'a> {
    width: Option<f64>,
    step: i64,
    element: Option<&'a str>,
    anonymize: bool,
}

fn validate_screen(document: &loom_compiler::Document, seconds: i64) -> Result<(), String> {
    let sensitive = document.meta.get("sensitive").is_some_and(Value::is_truthy);
    let secret = !super::super::profile::secret_slots(document).is_empty();
    if !(1..=60).contains(&seconds) || sensitive || secret {
        return Err(
            "Recording requires a non-sensitive screen and a duration of 1 to 60 seconds".into(),
        );
    }
    Ok(())
}

fn has_live_secret(screen: &Screen<'_>) -> bool {
    (0..screen.runtime.instances().len()).any(|i| {
        screen.flag(i, PropKey::Secure)
            && screen
                .prop(i, PropKey::Binding)
                .and_then(|p| p.binding)
                .is_some_and(|s| (s.0 as usize) < screen.doc.state.len())
    })
}

pub(super) struct LiveRecording {
    trace: Trace,
}

impl LiveRecording {
    pub(super) fn start(screen: &mut Screen<'_>, seconds: i64) -> Result<Self, String> {
        validate_screen(screen.doc, seconds)?;
        if has_live_secret(screen) {
            return Err("Cannot record a secure or already recorded view".into());
        }
        let names = screen
            .doc
            .state
            .iter()
            .map(|s| s.name.to_string())
            .collect();
        let inputs = Rc::new(Inputs(RefCell::new(vec![]), names));
        let mut recording = Self {
            trace: Trace {
                inputs,
                origin: Instant::now(),
                seconds,
                live: true,
                frames: vec![],
                storage: 0,
                dropped: 0,
                cursor: 0,
                attached: true,
                settle: false,
            },
        };
        recording.trace.capture(screen)?;
        Ok(recording)
    }

    pub(super) fn is_recording(&self) -> bool {
        self.trace.attached
    }

    pub(super) fn inputs(&self) -> Rc<dyn loom_runtime::journal::Trace> {
        self.trace.inputs.clone()
    }

    pub(super) fn capture(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        if !self.trace.attached {
            return Ok(());
        }
        if has_live_secret(screen) {
            self.reset();
            return Ok(());
        }
        self.trace.capture(screen)
    }

    pub(super) fn detach(&mut self) {
        self.trace.attached = false;
        self.trace.inputs.0.borrow_mut().clear();
    }

    fn reset(&mut self) {
        self.detach();
        self.trace.frames.clear();
        self.trace.storage = 0;
        self.trace.cursor = 0;
    }

    pub(super) fn summary(&self) -> Record {
        let mut record = Record::empty();
        record.set("frames", Value::Int(self.trace.frames.len() as i64));
        record.set("recording", Value::Bool(self.trace.attached));
        record.set("seconds", Value::Int(self.trace.seconds));
        record.set(
            "mode",
            Value::string(if self.trace.live { "local" } else { "mock" }),
        );
        record.set("dropped", Value::Int(self.trace.dropped as i64));
        record
    }

    pub(super) fn export(&self) -> Result<String, String> {
        if self.trace.frames.is_empty() {
            return Err("No recorded frames".into());
        }
        let first = self.trace.frames[0].time;
        let rows: Vec<Value> = self
            .trace
            .frames
            .iter()
            .map(|frame| {
                object([
                    ("ms", Value::Int(((frame.time - first) * 1000.) as i64)),
                    (
                        "size",
                        Value::list(vec![
                            Value::Double(frame.size.0),
                            Value::Double(frame.size.1),
                        ]),
                    ),
                    (
                        "state",
                        Value::list(frame.slots.iter().map(masked).collect()),
                    ),
                    ("events", masked_events(&frame.events)),
                    ("frames", Value::list(frame.geometry.clone())),
                ])
            })
            .collect();
        let data = crate::inspector::protocol::sorted_json(&object([
            ("anonymized", Value::Bool(true)),
            ("steps", Value::list(rows)),
        ]));
        let folder = std::env::temp_dir().join("loom-recordings");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&folder)
                .map_err(|_| "Could not save recording".to_string())?;
            let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(&folder).map_err(|_| "Could not save recording".to_string())?;
        let file = folder.join(format!("{}.json", crate::inspector::generate_token()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        options
            .open(&file)
            .and_then(|mut out| out.write_all(data.as_bytes()))
            .map_err(|_| "Could not save recording".to_string())?;
        Ok(file.to_string_lossy().into_owned())
    }

    pub(super) fn replay_index(
        &self,
        index: Option<i64>,
        direction: Option<&str>,
    ) -> Result<i64, String> {
        let count = self.trace.frames.len() as i64;
        let mut next = index.unwrap_or(0);
        if let Some(direction) = direction {
            if direction != "back" && direction != "forward" {
                return Err("Expected back or forward".into());
            }
            next = self.trace.cursor as i64 + if direction == "back" { -1 } else { 1 };
        }
        if next == -1 && direction.is_none() {
            next = count - 1;
        }
        if !(0..count).contains(&next) {
            return Err(format!("No frame at step {next}, retained {count}"));
        }
        Ok(next)
    }

    pub(super) fn replay_on(
        &mut self,
        prepared: &mut super::Prepared<'_>,
        scenario: &crate::scenario::Scenario,
        index: Option<i64>,
        direction: Option<&str>,
        element: Option<&str>,
        anonymize: bool,
    ) -> Result<Record, String> {
        let next = self.replay_index(index, direction)?;
        let frame = &self.trace.frames[next as usize];
        let options = Options {
            width: None,
            step: next,
            element,
            anonymize,
        };
        let value = replay_page(prepared, scenario, &self.trace, frame, next, &options)?;
        self.trace.cursor = next as usize;
        match value {
            Value::Record(record) => Ok(record),
            _ => Err("Replay did not produce a record".into()),
        }
    }
}

pub(super) fn with_page<T>(
    file: &Path,
    env: &super::Environment,
    run: impl FnOnce(&mut super::Prepared<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let source =
        String::from_utf8(files::bytes(file, 1 << 20, false)?).map_err(|_| "invalid UTF-8")?;
    let (compiled, libraries) = super::compiled(file, &source, env, true)?;
    let mut prepared = located(file, compiled, &libraries, env, None)?;
    run(&mut prepared)
}

fn record(
    file: &Path,
    env: &super::Environment,
    case: &str,
    options: &Options<'_>,
) -> Result<Value, String> {
    if let Some(width) = options.width
        && !(width.is_finite() && (1.0..=4096.).contains(&width))
    {
        return Err("Invalid width".into());
    }
    let scenarios = Scenarios::load(file)?;
    let scenario = scenarios.resolve(case)?.clone();
    let trace = with_page(file, env, |prepared| {
        validate_screen(&prepared.compiled, SECONDS as i64)?;
        let names = prepared
            .compiled
            .state
            .iter()
            .map(|s| s.name.to_string())
            .collect();
        let inputs = Rc::new(Inputs(RefCell::new(vec![]), names));
        let trace = Rc::new(RefCell::new(Trace {
            inputs: inputs.clone(),
            origin: Instant::now(),
            seconds: SECONDS as i64,
            live: false,
            frames: vec![],
            storage: 0,
            dropped: 0,
            cursor: 0,
            attached: true,
            settle: false,
        }));
        let watcher = trace.clone();
        prepared.simulate_mocks = true;
        prepared.observer = Some(Rc::new(move |screen| watcher.borrow_mut().capture(screen)));
        scenario.validate(&prepared.compiled, prepared.registry)?;
        let _watching = loom_runtime::journal::Tracing::start(inputs);
        Screen::run_rows(prepared, &scenario, RowWindow::Nearest, |screen| {
            if has_live_secret(screen) {
                return Err("Cannot record a secure or already recorded view".into());
            }
            if !scenario.actions.is_empty() {
                screen.viewport.page.row_keep = Some(4.)
            }
            for action in &scenario.actions {
                screen.action(action)?;
                if action.contains("set") {
                    screen.updated()?
                }
                screen.updated()?
            }
            if let Some(width) = options.width {
                screen.viewport.size.width = width;
                screen.layout()?;
                screen.advance(0.)?;
                screen.updated()?
            }
            trace.borrow_mut().attached = false;
            Ok(())
        })?;
        drop(_watching);
        Ok(trace)
    })?;
    let trace = trace.borrow();
    replay(file, env, &scenario, &trace, options)
}

fn replay(
    file: &Path,
    env: &super::Environment,
    scenario: &crate::scenario::Scenario,
    trace: &Trace,
    options: &Options<'_>,
) -> Result<Value, String> {
    let count = trace.frames.len() as i64;
    let next = if options.step == -1 {
        count - 1
    } else {
        options.step
    };
    if !(0..count).contains(&next) {
        return Err(format!("No frame at step {next}, retained {count}"));
    }
    let frame = &trace.frames[next as usize];
    with_page(file, env, |prepared| {
        replay_page(prepared, scenario, trace, frame, next, options)
    })
}

fn replay_page(
    prepared: &mut super::Prepared<'_>,
    scenario: &crate::scenario::Scenario,
    trace: &Trace,
    frame: &Frame,
    next: i64,
    options: &Options<'_>,
) -> Result<Value, String> {
    let count = trace.frames.len() as i64;
    let names: Vec<String> = prepared
        .compiled
        .state
        .iter()
        .map(|s| s.name.to_string())
        .collect();
    let mut replayed = scenario.clone();
    replayed.actions.clear();
    replayed.width = Some(frame.size.0);
    replayed.height = Some(frame.size.1);
    replayed.state = names
        .iter()
        .cloned()
        .zip(frame.slots.iter().cloned())
        .collect();
    let window = if trace.live {
        RowWindow::Standard
    } else {
        RowWindow::Nearest
    };
    let surface = Surface {
        rows: window,
        suspend_sources: true,
        ..Surface::default()
    };
    let (rows, tree) = Screen::run_on(prepared, &replayed, surface, |screen| {
        if let Some(saved) = &frame.scroll {
            restore(screen, saved)?
        }
        let rows = snapshot(screen)?;
        let tree = inspected(
            screen,
            Query {
                limit: DETAIL_ROWS,
                budget: DETAIL_TOKENS * 3,
                element: options.element,
                question: None,
                detailed: true,
            },
        )?;
        Ok((rows, tree))
    })?;
    let (geometry, content) = layout(&rows);
    let first = trace.frames[0].time;
    let mask = options.anonymize || trace.live;
    let state: Record = Record::from_pairs(names.iter().zip(&frame.slots).map(|(name, value)| {
        let shown = if mask { masked(value) } else { value.clone() };
        (name.as_str().into(), shown)
    }));
    let tree: Vec<Value> = tree
        .into_iter()
        .map(|row| {
            if !mask {
                return row.fields;
            }
            let Value::Record(fields) = &row.fields else {
                return row.fields;
            };
            Value::Record(Record::from_pairs(
                fields
                    .iter()
                    .filter(|(key, _)| matches!(&***key, "kind" | "frame" | "depth"))
                    .map(|(key, value)| (key.clone(), value.clone())),
            ))
        })
        .collect();
    let events = if mask {
        masked_events(&frame.events)
    } else {
        Value::list(frame.events.clone())
    };
    Ok(object([
        ("frames", Value::Int(count)),
        ("recording", Value::Bool(trace.attached)),
        ("seconds", Value::Int(trace.seconds)),
        (
            "mode",
            Value::string(if trace.live { "local" } else { "mock" }),
        ),
        ("dropped", Value::Int(trace.dropped as i64)),
        ("step", Value::Int(next)),
        ("ms", Value::Int(((frame.time - first) * 1000.) as i64)),
        (
            "size",
            Value::list(vec![
                Value::Double(frame.size.0),
                Value::Double(frame.size.1),
            ]),
        ),
        (
            "complete",
            Value::Bool(frame.content.is_some() && content.is_some()),
        ),
        ("geometryMatched", Value::Bool(frame.geometry == geometry)),
        (
            "matched",
            Value::Bool(
                frame.content.is_some() && frame.content == content && frame.geometry == geometry,
            ),
        ),
        ("anonymized", Value::Bool(mask)),
        ("state", Value::Record(state)),
        ("events", events),
        ("tree", Value::list(tree)),
    ]))
}

pub fn command(args: &[String], fonts: Fonts) -> Result<String, String> {
    let mut allowed = OPTIONS.to_vec();
    allowed.retain(|name| *name == "--repo");
    allowed.extend([
        "--step",
        "--scenario",
        "--width",
        "--element",
        "--anonymize",
    ]);
    let parsed = Arguments::parse("record", args, &allowed, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("record", 1..=1)?;
    let value = |name: &str| parsed.values.get(name).copied();
    let anonymize = match value("--anonymize").unwrap_or("false") {
        "true" => true,
        "false" => false,
        _ => return Err("--anonymize takes true or false".into()),
    };
    let file = files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let width = parsed.number("--width")?;
    let step = value("--step")
        .map(|text| text.parse::<i64>().map_err(|_| "--step takes an integer"))
        .transpose()?
        .unwrap_or(-1);
    let options = Options {
        width,
        step,
        element: value("--element"),
        anonymize,
    };
    let mut report = record(
        &file,
        &configured.env,
        value("--scenario").unwrap_or("default"),
        &options,
    )?;
    if parsed.json
        && let Value::Record(fields) = &mut report
    {
        fields.set("ok", Value::Bool(true))
    }
    Ok(printed(&report))
}
