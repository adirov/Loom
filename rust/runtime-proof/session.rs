#![forbid(unsafe_code)]

#[path = "project.rs"]
pub(crate) mod project;

use loom_runtime::{
    environment::Environment,
    binary::DecodeProfile,
    document::{Document, decode},
    host::Binding,
    model::{SlotId, Trust, Value},
    session::{Event, Input, Session},
    values::Values,
};
use std::{
    env,
    fs::File,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

type Result<T> = std::result::Result<T, String>;
const LIMIT: usize = 64 << 20;

enum Item<'a> {
    Scalar(Input<'a>),
    List(Vec<usize>),
    Record(Vec<(&'a str, usize)>),
    Spans,
}

struct Node<'a> {
    item: Item<'a>,
    level: usize,
}

struct Reader<'a> {
    bytes: &'a [u8],
    nodes: Vec<Node<'a>>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (value, rest) = self.bytes.split_at_checked(count).ok_or("short value")?;
        self.bytes = rest;
        Ok(value)
    }

    fn count(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }

    fn parse(&mut self, depth: usize) -> Result<usize> {
        if depth > 64 || self.nodes.len() >= 2_000_000 {
            return Err("value limit".into());
        }
        let tag = self.take(1)?[0];
        let mut level = 0;
        let item = match tag {
            0 => Item::Scalar(Input::Null),
            1 | 2 => Item::Scalar(Input::Bool(tag == 2)),
            3 => Item::Scalar(Input::Int(i64::from_le_bytes(
                self.take(8)?.try_into().unwrap(),
            ))),
            4 => Item::Scalar(Input::Double(f64::from_le_bytes(
                self.take(8)?.try_into().unwrap(),
            ))),
            5 => {
                let count = self.count()?;
                Item::Scalar(Input::Text(
                    std::str::from_utf8(self.take(count)?).map_err(|_| "bad UTF-8")?,
                ))
            }
            6 | 7 => {
                let count = self.count()?;
                let mut list = Vec::new();
                let mut record = Vec::new();
                for _ in 0..count {
                    let key = if tag == 7 {
                        if self.take(1)? != [5] {
                            return Err("invalid record key".into());
                        }
                        let size = self.count()?;
                        Some(std::str::from_utf8(self.take(size)?).map_err(|_| "bad record key")?)
                    } else {
                        None
                    };
                    let child = self.parse(depth + 1)?;
                    level = level.max(self.nodes[child].level + 1);
                    if let Some(key) = key {
                        record.push((key, child));
                    } else {
                        list.push(child);
                    }
                }
                if tag == 7 {
                    Item::Record(record)
                } else {
                    Item::List(list)
                }
            }
            8 => {
                self.parse(depth + 1)?;
                Item::Spans
            }
            _ => return Err("unknown value tag".into()),
        };
        self.nodes.push(Node { item, level });
        Ok(self.nodes.len() - 1)
    }

    fn text(&self, index: usize) -> Result<&'a str> {
        match self.nodes[index].item {
            Item::Scalar(Input::Text(s)) => Ok(s),
            _ => Err("expected text".into()),
        }
    }

    fn record(&self, index: usize) -> Result<&[(&'a str, usize)]> {
        match &self.nodes[index].item {
            Item::Record(fields) => Ok(fields),
            _ => Err("expected record".into()),
        }
    }
}

fn inputs<T>(
    nodes: &[Node<'_>],
    level: usize,
    previous: Vec<Input<'_>>,
    work: &mut impl FnMut(&[Input<'_>]) -> Result<T>,
) -> Result<T> {
    let mut lists = Vec::new();
    let mut records = Vec::new();
    for node in nodes.iter().filter(|node| node.level == level) {
        match &node.item {
            Item::List(ids) => lists.push(ids.iter().map(|i| previous[*i]).collect::<Vec<_>>()),
            Item::Record(fields) => records.push(
                fields
                    .iter()
                    .map(|(k, i)| (*k, previous[*i]))
                    .collect::<Vec<_>>(),
            ),
            Item::Spans => return Err("unsupported span input".into()),
            _ => {}
        }
    }
    let mut current = previous;
    let mut lists = lists.iter();
    let mut records = records.iter();
    for (i, node) in nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.level == level)
    {
        current[i] = match node.item {
            Item::Scalar(value) => value,
            Item::List(_) => Input::List(lists.next().unwrap()),
            Item::Record(_) => Input::Record(records.next().unwrap()),
            Item::Spans => unreachable!(),
        };
    }
    if nodes.iter().any(|n| n.level > level) {
        inputs(nodes, level + 1, current, work)
    } else {
        work(&current)
    }
}

fn compare_value(reader: &Reader<'_>, id: usize, values: Values<'_>, actual: Value) -> Result<()> {
    let error = |e| format!(" {e:?}");
    let item = &reader.nodes[id].item;
    match (item, actual) {
        (Item::Scalar(Input::Null), Value::Null) => return Ok(()),
        (Item::Scalar(Input::Bool(a)), Value::Bool(b)) if *a == b => return Ok(()),
        (Item::Scalar(Input::Int(a)), Value::Int(b)) if *a == b => return Ok(()),
        (Item::Scalar(Input::Double(a)), Value::Double(b)) if a.to_bits() == b.to_bits() => {
            return Ok(());
        }
        (Item::Scalar(Input::Text(a)), Value::String(b))
            if *a == values.string(b).map_err(error)? =>
        {
            return Ok(());
        }
        (Item::List(ids), Value::List(range)) => {
            let items = values.list(range).map_err(error)?;
            if items.len() != ids.len() {
                return Err(format!(" length {} vs {}", ids.len(), items.len()));
            }
            for (at, (id, item)) in ids.iter().zip(items).enumerate() {
                compare_value(reader, *id, values, *item).map_err(|e| format!("[{at}]{e}"))?;
            }
            return Ok(());
        }
        (Item::Record(pairs), Value::Record(id)) => {
            let (keys, items) = values.record(id).map_err(error)?;
            if pairs.len() != keys.len() {
                return Err(format!(" field count {} vs {}", pairs.len(), keys.len()));
            }
            for (key, item) in keys.iter().zip(items) {
                let key = values.string(*key).map_err(error)?;
                let index = pairs
                    .binary_search_by_key(&key, |(name, _)| *name)
                    .map_err(|_| format!(".{key} only in Rust"))?;
                compare_value(reader, pairs[index].1, values, *item)
                    .map_err(|e| format!(".{key}{e}"))?;
            }
            return Ok(());
        }
        (Item::Spans, Value::Spans(_)) => return Err(" parsed spans unsupported".into()),
        _ => {}
    }
    let describe = |s: &str| format!("Text({:?})", s.chars().take(70).collect::<String>());
    let want = match item {
        Item::Scalar(Input::Text(t)) => describe(t),
        Item::Scalar(v) => format!("{v:?}"),
        Item::List(_) => "List".into(),
        Item::Record(_) => "Record".into(),
        Item::Spans => "Spans".into(),
    };
    let got = match actual {
        Value::String(id) => describe(values.string(id).map_err(error)?),
        Value::List(_) => "List".into(),
        Value::Record(_) => "Record".into(),
        Value::Spans(_) => "Spans".into(),
        other => format!("{other:?}"),
    };
    Err(format!(" {want} vs {got}"))
}

fn slot(doc: &Document<'_>, name: &str) -> Result<SlotId> {
    doc.slots
        .iter()
        .position(|s| doc.constants.string(s.name) == Some(name))
        .map(|i| SlotId(i as u32))
        .ok_or_else(|| "unknown state slot".into())
}

fn slots<'a>(
    doc: &Document<'_>,
    fields: &[(&str, usize)],
    items: &[Input<'a>],
) -> Result<Vec<(SlotId, Input<'a>)>> {
    fields
        .iter()
        .map(|(name, i)| Ok((slot(doc, name)?, items[*i])))
        .collect()
}

fn step<'a>(session: &mut Option<Session<'a>>, bytes: &'a [u8], frame: &[u8]) -> Result<bool> {
    step_with(session, bytes, frame, &[], false, |_| Ok(()))
}

pub type Strings<'a> = &'a [(&'a str, &'a str)];

fn open<'a>(
    doc: Document<'a>,
    initial: &[(SlotId, Input<'_>)],
    strings: Strings<'a>,
) -> loom_runtime::values::Result<Session<'a>> {
    let mut session = Session::open_with_state(doc, Trust::App, initial)?;
    if !strings.is_empty() {
        session.refresh_environment(Environment::new(strings, &[])?)?;
    }
    Ok(session)
}

pub fn give<'a>(
    session: &mut Option<Session<'a>>,
    bytes: &'a [u8],
    frame: &[u8],
    strings: Strings<'a>,
) -> Result<()> {
    let mut r = Reader {
        bytes: frame,
        nodes: Vec::new(),
    };
    let op = r.parse(0)?;
    let opens = r.text(op)? == "open";
    r.parse(0)?;
    let state = r.parse(0)?;
    let blank = vec![Input::Null; r.nodes.len()];
    let err = |e| format!("{e:?}");
    inputs(&r.nodes, 0, blank, &mut |items| {
        let fields = r.record(state)?;
        if opens || session.is_none() {
            let doc = decode(bytes, DecodeProfile::Bundled).map_err(|e| e.to_string())?;
            let all = slots(&doc, fields, items)?;
            *session = Some(open(doc, &all, strings).map_err(err)?);
            return Ok(());
        }
        let s = session.as_mut().ok_or("missing session")?;
        let mut events = Vec::new();
        for (at, (slot, actual)) in s.document().slots.iter().zip(s.state()).enumerate() {
            let name = s.values().string(slot.name).map_err(err)?;
            let i = fields
                .binary_search_by_key(&name, |(key, _)| *key)
                .map_err(|_| format!("missing state.{name}"))?;
            if compare_value(&r, fields[i].1, s.values(), *actual).is_err() {
                events.push(Event::Set(SlotId(at as u32), items[fields[i].1]));
            }
        }
        s.step(&events).map_err(err)
    })
}

pub fn with_state(
    bytes: &[u8],
    frame: &[u8],
    run: &mut dyn FnMut(&[(SlotId, Input<'_>)]) -> Result<()>,
) -> Result<()> {
    let mut r = Reader {
        bytes: frame,
        nodes: Vec::new(),
    };
    r.parse(0)?;
    let doc = decode(bytes, DecodeProfile::Bundled).map_err(|e| e.to_string())?;
    loom_runtime::session::packet::recorded(r.bytes, |state| {
        let Input::Record(fields) = state else {
            return Err("expected record".into());
        };
        let initial = fields
            .iter()
            .map(|&(name, value)| Ok((slot(&doc, name)?, value)))
            .collect::<Result<Vec<_>>>()?;
        run(&initial)
    })
    .ok_or("invalid initial state")?
}

pub fn step_with<'a>(
    session: &mut Option<Session<'a>>,
    bytes: &'a [u8],
    frame: &[u8],
    strings: Strings<'a>,
    scrolls: bool,
    settle: impl FnOnce(&mut Session<'a>) -> Result<()>,
) -> Result<bool> {
    run_step(session, bytes, frame, strings, scrolls, None, &[], false, false, |s, _| settle(s))
}

fn key_modifiers<'a>(fields: &[(&str, Input<'a>)]) -> Vec<Input<'a>> {
    let has = |key| fields.iter().any(|&(name, value)| name == key && matches!(value, Input::Bool(true)));
    let mut names = Vec::with_capacity(4);
    if has("shift") {
        names.push(Input::Text("shift"));
    }
    if has("command") {
        names.push(Input::Text("cmd"));
    }
    if has("option") {
        names.push(Input::Text("option"));
    }
    if has("control") {
        names.push(Input::Text("ctrl"));
    }
    names
}

fn run_step<'a>(
    session: &mut Option<Session<'a>>,
    bytes: &'a [u8],
    frame: &[u8],
    strings: Strings<'a>,
    scrolls: bool,
    bindings: Option<(&[Binding<'a>], Environment<'a>)>,
    asked: &[String],
    consumed: bool,
    pixel_keys: bool,
    settle: impl FnOnce(&mut Session<'a>, Option<(f64, f64)>) -> Result<()>,
) -> Result<bool> {
    let mut bindings = bindings;
    let mut r = Reader {
        bytes: frame,
        nodes: Vec::new(),
    };
    let op = r.parse(0)?;
    let op = r.text(op)?;
    if op != "open" && session.is_none() {
        return Ok(false);
    }
    let arg = r.parse(0)?;
    let input_count = r.nodes.len();
    let expected = r.parse(0)?;
    if !r.bytes.is_empty() {
        return Err("trailing frame bytes".into());
    }
    let mut viewport = None;
    inputs(
        &r.nodes[..input_count],
        0,
        vec![Input::Null; input_count],
        &mut |items| {
            let err = |e| format!("{op}: {e:?}");
            if op == "open" {
                let doc = decode(bytes, DecodeProfile::Bundled).map_err(|e| e.to_string())?;
                let initial = slots(&doc, r.record(arg)?, items)?;
                *session = Some(
                    match bindings.take() {
                        Some((host, environment)) => Session::open_with_environment(
                            doc,
                            Trust::App,
                            &initial,
                            host,
                            environment,
                        ),
                        None => open(doc, &initial, strings),
                    }
                    .map_err(err)?,
                );
            } else {
                let s = session.as_mut().ok_or("missing session")?;
                match op {
                    "advance" => {
                        let Input::Double(seconds) = items[arg] else {
                            return Err("expected clock time".into());
                        };
                        let clock = [Event::Clock(seconds)];
                        if consumed {
                            s.project(|s| s.step(&clock)).map_err(err)?;
                        } else {
                            s.step(&clock).map_err(err)?;
                        }
                    }
                    "set" => {
                        let input = slots(s.document(), r.record(arg)?, items)?;
                        let mut events = input.into_iter().map(|(id, value)| [Event::Set(id, value)]);
                        if events.len() == 1 {
                            events.try_for_each(|event| s.step(&event)).map_err(err)?;
                        } else {
                            s.project_changes(&[]).map_err(err)?;
                            s.project(|s| {
                                events.try_for_each(|event| s.step(&event))?;
                                s.finish_project_changes()
                            })
                            .map_err(err)?;
                        }
                    }
                    "handle" if consumed => {
                        let ids: Vec<_> = asked.iter().map(|id| [Input::Text(id)]).collect();
                        let events: Vec<_> = ids.iter().map(|id| Event::Handler("loadMore", id)).collect();
                        s.step(&events).map_err(err)?;
                    }
                    "handle" => {
                        let Input::List(args) = items[arg] else {
                            return Err("expected handler arguments".into());
                        };
                        let Some((Input::Text(name), args)) = args.split_first() else {
                            return Err("missing handler name".into());
                        };
                        let ids: Vec<_> = asked.iter().map(|id| [Input::Text(id)]).collect();
                        let more = ids.iter().map(|id| Event::Handler("loadMore", id));
                        let modifier_names = (pixel_keys && *name == "key")
                            .then(|| args.get(1))
                            .flatten()
                            .and_then(|value| match value {
                                Input::Record(fields) => Some(key_modifiers(fields)),
                                _ => None,
                            });
                        let mut adjusted = Vec::new();
                        let handler_args = if let Some(names) = modifier_names.as_deref() {
                            adjusted.extend_from_slice(args);
                            adjusted[1] = Input::List(names);
                            adjusted.as_slice()
                        } else {
                            args
                        };
                        let events: Vec<_> = more.chain([Event::Handler(name, handler_args)]).collect();
                        s.step(&events).map_err(err)?;
                    }
                    "resize" => {
                        let Input::List([Input::Double(w), Input::Double(h)]) = items[arg] else {
                            return Err("resize expects two dimensions".into());
                        };
                        if ![w, h].iter().all(|v| (1.0..=2048.0).contains(*v)) {
                            return Err("viewport outside 1...2048".into());
                        }
                        viewport = Some((*w, *h));
                        s.step(&[]).map_err(err)?;
                    }
                    "observe" | "idle" => s.step(&[]).map_err(err)?,
                    "tap" | "type" | "menu" | "focus" | "select" | "move" if bindings.is_some() => {
                        project::control(s, op, items[arg])?
                    }
                    "scroll" | "scrollIfPresent" | "hover" if scrolls => s.step(&[]).map_err(err)?,
                    other => return Err(format!("unsupported event {other}")),
                }
            }
            Ok(())
        },
    )?;
    settle(session.as_mut().ok_or("missing session")?, viewport)?;
    let s = session.as_ref().unwrap();
    let fields = r.record(expected)?;
    if fields.len() != s.state().len() {
        return Err("state slot count differs".into());
    }
    for (slot, actual) in s.document().slots.iter().zip(s.state()) {
        let name = s.values().string(slot.name).map_err(|e| format!("{e:?}"))?;
        let i = fields
            .binary_search_by_key(&name, |(key, _)| *key)
            .map_err(|_| format!("missing state.{name}"))?;
        compare_value(&r, fields[i].1, s.values(), *actual)
            .map_err(|e| format!("state.{name}{e}"))?;
    }
    Ok(true)
}

fn run() -> Result<bool> {
    let bundle = PathBuf::from(env::args_os().nth(1).ok_or("expected bundle")?);
    if let Some(mode) = env::args().nth(2) {
        return project::run(&bundle, &mode);
    }
    let io = |e: io::Error| e.to_string();
    let mut bytes = Vec::new();
    File::open(bundle.join("page.loomb"))
        .map_err(io)?
        .take((16 << 20) + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    let expected: usize = std::fs::read_to_string(bundle.join("steps"))
        .map_err(io)?
        .trim()
        .parse()
        .map_err(|_| "invalid step count")?;
    let mut stream = io::stdin().lock();
    let mut session = None;
    let (mut total, mut same) = (0, 0);
    let mut frame = Vec::new();
    let mut first = None;
    loop {
        let mut length = [0u8; 4];
        if stream.read(&mut length[..1]).map_err(io)? == 0 {
            break;
        }
        stream.read_exact(&mut length[1..]).map_err(io)?;
        let n = u32::from_le_bytes(length) as usize;
        if n > LIMIT || total >= expected {
            return Err("invalid frame length or count".into());
        }
        frame.resize(n, 0);
        stream.read_exact(&mut frame).map_err(io)?;
        match step(&mut session, &bytes, &frame) {
            Ok(true) => same += 1,
            Ok(false) => {}
            Err(error) => {
                first.get_or_insert_with(|| format!("step {total}, {error}"));
                session = None;
            }
        }
        total += 1;
    }
    println!("{same}/{expected} state steps match");
    if total != expected {
        first.get_or_insert_with(|| {
            format!("step {total}, reference ended before {expected} steps")
        });
    }
    if let Some(error) = first {
        let page = std::fs::read_to_string(bundle.join("name")).map_err(io)?;
        eprintln!("{}: {error}", page.trim_end());
    }
    Ok(expected > 0 && same == expected && total == expected)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
