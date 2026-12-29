#[path = "keyboard_outline.rs"]
mod keyboard_outline;
#[path = "tooltips.rs"]
mod tooltips;
use super::{
    Binding, Input, Item, Reader, Result, Session, Trust, Value, compare_value, inputs, run_step,
};
use loom_runtime::{
    display::{Display, Theme},
    environment::{Answer, Environment, Fact},
    host::{Effect, Kind, Reply},
    layout::{box_model::Size, page::{PageLayout, TextHost}, request::ScrollRequest, style::flag, tree::{Kind as Element, NIL}},
    session::Event,
};
use loom_runtime::page::Snapshot;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
};

#[path = "../runtime/examples/support/display_rows.rs"]
mod display_rows;
#[path = "locale.rs"]
mod locale;
#[path = "measure.rs"]
mod measure;
#[allow(dead_code)]
#[path = "../runtime/examples/page_layout.rs"]
mod page_layout;

fn plain(encoded: &str) -> String {
    encoded
        .strip_prefix('s')
        .and_then(|s| loom_wire_bytes::decode_base64(s.as_bytes()))
        .and_then(|v| String::from_utf8(v).ok())
        .unwrap_or_else(|| encoded.to_owned())
}

fn step_name(bytes: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(bytes).ok()?.lines().next()?;
    let mut fields = line.splitn(4, '\t');
    let (_, Some("-"), Some("step"), Some(value)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return None;
    };
    Some(plain(value))
}

fn packet_size(stream: &mut impl Read) -> Result<usize> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).map_err(|e| e.to_string())?;
    let size = u32::from_le_bytes(length) as usize;
    if size > 256 << 20 {
        return Err("packet too large".into());
    }
    Ok(size)
}

fn packet(stream: &mut impl Read) -> Result<Vec<u8>> {
    let mut bytes = vec![0; packet_size(stream)?];
    stream.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn instance(session: &Session<'_>, id: &str) -> Result<u32> {
    for (index, node) in session.instances().iter().enumerate() {
        let props = node
            .properties
            .slice(session.properties())
            .ok_or("bad properties")?;
        if props
            .iter()
            .any(|p| p.key == 48 && session.values().text(p.value).as_deref() == Ok(id))
        {
            return Ok(index as u32);
        }
    }
    Err(format!("missing element #{id}"))
}

pub(super) fn control(session: &mut Session<'_>, op: &str, input: Input<'_>) -> Result<()> {
    let Input::List(args) = input else {
        return Err(format!("unsupported event {op} with coordinates"));
    };
    let Some(Input::Text(id)) = args.first() else {
        return Err("missing target".into());
    };
    let index = instance(session, id)?;
    if op == "tap" {
        let mut target = Some(index);
        while let Some(at) = target {
            let node = &session.instances()[at as usize];
            let props = node.properties.slice(session.properties()).ok_or("tap properties")?;
            for prop in props {
                if (prop.key == 259 || (at == index && node.kind == 7 && prop.key == 58))
                    && session.values().truth(prop.value).map_err(|e| format!("tap #{id}: {e:?}"))?
                {
                    return session.step(&[]).map_err(|e| format!("tap #{id}: {e:?}"));
                }
            }
            target = node.parent;
        }
    }
    if op == "move" {
        let to = match args.get(1) {
            Some(Input::Int(n)) => u32::try_from(*n).ok(),
            Some(Input::Double(n)) if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n) => Some(*n as u32),
            _ => None,
        }.ok_or("invalid move index")?;
        let mut row = index;
        while let Some(parent) = session.instances()[row as usize].parent {
            let owner = &session.instances()[parent as usize];
            if owner.kind == 16
                && let Some(from) = session.instances()[row as usize].row_index
                && owner.properties.slice(session.properties()).ok_or("move properties")?
                    .iter().any(|p| p.key == 114 && p.action.is_some())
            {
                if from == to {
                    return session.step(&[]).map_err(|e| format!("move #{id}: {e:?}"));
                }
                return session.step(&[Event::Move { instance: parent, from, to }])
                    .map_err(|e| format!("move #{id}: {e:?}"));
            }
            row = parent;
        }
        return Err(format!("missing reorderable row #{id}"));
    }
    if op == "focus" {
        let blurred = [Input::Bool(false), Input::Bool(false), Input::Bool(true)];
        let focused = [Input::Bool(true), Input::Bool(true), Input::Bool(true)];
        let mut events = Vec::new();
        let previous = match args.get(1) {
            Some(Input::Text(old)) => instance(session, old).ok(),
            _ => None,
        };
        for (target, arguments) in [(previous, &blurred), (Some(index), &focused)] {
            if let Some(instance) = target {
                let props = session.instances()[instance as usize]
                    .properties
                    .slice(session.properties())
                    .ok_or("focus properties")?;
                if props.iter().any(|p| p.key == 204 && p.action.is_some()) {
                    events.push(Event::ActivateWith {
                        instance,
                        property: 204,
                        arguments,
                    });
                }
            }
        }
        return session
            .step(&events)
            .map_err(|e| format!("focus #{id}: {e:?}"));
    }
    if op == "menu" {
        let mut owner = Some(index);
        while let Some(e) = owner {
            let node = &session.instances()[e as usize];
            let props = node
                .properties
                .slice(session.properties())
                .ok_or("bad menu properties")?;
            if props.iter().any(|p| p.key == 61 && p.action.is_some()) {
                return session
                    .step(&[Event::ActivateWith {
                        instance: e,
                        property: 61,
                        arguments: &args[1..],
                    }])
                    .map_err(|e| format!("menu #{id}: {e:?}"));
            }
            owner = node.parent;
        }
        return Err(format!("missing menu #{id}"));
    }
    let properties = session.instances()[index as usize]
        .properties
        .slice(session.properties())
        .ok_or("bad properties")?;
    let binding = properties.iter().find_map(|p| p.binding);
    let activates = |key| {
        properties
            .iter()
            .any(|p| p.key == key && p.action.is_some())
    };
    let mut events = Vec::new();
    let updated;
    let changed;
    if op == "type" {
        let Some(Input::Text(text)) = args.get(1) else {
            return Err("missing text".into());
        };
        let (mut current, _) = PageLayout::default()
            .content(session, index)
            .map_err(|e| format!("text: {e:?}"))?;
        current.push_str(text);
        updated = current;
        changed = [Input::Text(&updated)];
        let on_change = activates(36);
        let change = |instance| Event::ActivateWith {
            instance,
            property: 36,
            arguments: &changed,
        };
        if let Some(slot) = binding {
            let field = session.instances()[index as usize];
            let write = Event::Set(slot, changed[0]);
            if on_change && field.kind == Element::TextField as u8
                && !loom_runtime::controls::field_capture::protected_ancestor(session, index as usize)
            {
                let error = |e| format!("type #{id}: {e:?}");
                session.step(&[write]).map_err(error)?;
                let target = session.instances().iter()
                    .position(|node| node.identity == field.identity)
                    .ok_or_else(|| format!("missing element #{id} after typing"))?;
                return session.project(|s| s.step(&[change(target as u32)])).map_err(error);
            }
            events.push(write);
        }
        if on_change {
            events.push(change(index));
        }
    } else {
        if op == "select" {
            let selection = *args.get(1).ok_or("missing segment index")?;
            if let Some(slot) = binding {
                events.push(Event::Set(slot, selection));
            }
            if activates(36) {
                events.push(Event::ActivateWith {
                    instance: index,
                    property: 36,
                    arguments: &args[1..],
                });
            }
        } else if session.instances()[index as usize].kind == 8 {
            let value = properties
                .iter()
                .rev()
                .find(|p| matches!(p.key, 30 | 37))
                .map(|p| p.value)
                .unwrap_or(Value::Bool(false));
            let on = !matches!(value, Value::Bool(true))
                && session.values().double(value).unwrap_or(0.0) == 0.0;
            changed = [Input::Bool(on)];
            if let Some(slot) = binding {
                events.push(Event::Set(slot, changed[0]));
            }
            if activates(36) {
                events.push(Event::ActivateWith {
                    instance: index,
                    property: 36,
                    arguments: &changed,
                });
            }
        }
        if activates(35) && !(session.instances()[index as usize].kind == 8 && activates(36)) {
            events.push(Event::ActivateWith {
                instance: index,
                property: 35,
                arguments: &args[1..],
            });
        }
    }
    if events.is_empty() {
        return Err(format!("unsupported event {op} #{id}"));
    }
    session
        .step(&events)
        .map_err(|e| format!("{op} #{id}: {e:?}"))
}

fn scrollable(page: &PageLayout, e: u32, size: Size, x: f64, y: f64, optional: bool) -> Option<u32> {
    scroll_target(page, e, [0.0, 0.0, size.width, size.height], x, y, optional)
}

fn scroll_target(page: &PageLayout, e: u32, area: [f64; 4], x: f64, y: f64, optional: bool) -> Option<u32> {
    let tree = &page.layout;
    let node = tree.n(e);
    let paint = page.paint(e);
    if tree.style(e).has(flag::HIDDEN) || optional && paint.opacity <= 0.0 {
        return None;
    }
    let (x, y) = (x + node.frame.x, y + node.frame.y);
    let [left, top, right, bottom] = area;
    let shown = [
        left.max(x),
        top.max(y),
        right.min(x + node.frame.width),
        bottom.min(y + node.frame.height),
    ];
    let visible = shown[0] < shown[2] && shown[1] < shown[3];
    let scrolls = matches!(node.kind, Element::Scroll | Element::HScroll);
    let distance = match node.kind {
        Element::Scroll => tree.max_offset(e),
        Element::HScroll => tree.content(e).width - node.frame.width,
        _ => 0.0,
    };
    if scrolls && (!optional || (visible && distance > 0.0)) {
        return Some(e);
    }
    let area = if scrolls || paint.clips { shown } else { area };
    let offset = tree.offset(e);
    let inside = |child| scroll_target(page, child, area, x - offset.x, y - offset.y, optional);
    if node.kind == Element::Fits {
        return Some(tree.chosen(e)).filter(|&child| child != NIL).and_then(inside);
    }
    tree.children(e).iter().copied().find_map(inside)
}

fn hover(frame: &[u8]) -> Result<loom_runtime::controls::Point> {
    let mut reader = Reader {
        bytes: frame,
        nodes: vec![],
    };
    let op = reader.parse(0)?;
    if reader.text(op)? != "hover" {
        return Err("invalid hover".into());
    }
    let arg = reader.parse(0)?;
    let Item::List(args) = &reader.nodes[arg].item else {
        return Err("invalid hover".into());
    };
    let [x, y] = args[..] else {
        return Err("invalid hover".into());
    };
    let number = |at: usize| match reader.nodes[at].item {
        Item::Scalar(Input::Int(v)) => Ok(v as f64),
        Item::Scalar(Input::Double(v)) => Ok(v),
        _ => Err("invalid hover".to_string()),
    };
    Ok(loom_runtime::controls::Point { x: number(x)?, y: number(y)? })
}

fn scroll(frame: &[u8], page: &mut PageLayout, session: &Session<'_>, size: Size) -> Result<()> {
    let mut reader = Reader {
        bytes: frame,
        nodes: vec![],
    };
    let op = reader.parse(0)?;
    let op = reader.text(op)?;
    if !matches!(op, "scroll" | "scrollIfPresent") {
        return Ok(());
    }
    let arg = reader.parse(0)?;
    let mut target = None;
    let mut absolute = false;
    let mut distance = 240.0;
    if let Item::List(args) = &reader.nodes[arg].item {
        if let Ok(id) = reader.text(args[0]) {
            let index = instance(session, id)?;
            target = Some(
                page.element(index as usize)
                    .ok_or("missing scroll target")?,
            );
        }
        absolute = args.len() == 2;
        distance = match reader.nodes[*args.last().unwrap()].item {
            Item::Scalar(Input::Int(v)) => v as f64,
            Item::Scalar(Input::Double(v)) => v,
            _ => return Err("invalid distance".into()),
        };
    }
    let optional = op == "scrollIfPresent";
    let Some(e) = target.or_else(|| scrollable(page, page.root(), size, 0.0, 0.0, optional)) else {
        return if optional { Ok(()) } else { Err("missing scrollable element".into()) };
    };
    if absolute {
        let point = page.layout.offset(e);
        distance -= if page.layout.n(e).kind == Element::HScroll {
            point.x
        } else {
            point.y
        };
    }
    page.follow_scroll(e, distance);
    Ok(())
}

fn row(path: &str, key: &str, value: String) -> [String; 3] {
    [path.to_owned(), key.to_owned(), value]
}

fn numbers(values: [f64; 4]) -> String {
    let [a, b, c, d] = values.map(f64::to_bits);
    format!("[d{a:016x},d{b:016x},d{c:016x},d{d:016x}]")
}

fn tree(
    page: &PageLayout,
    session: &Session<'_>,
    e: u32,
    path: &str,
    rows: &mut display_rows::Shown,
) -> Result<()> {
    let node = page.layout.n(e);
    let index = page.instance(e).ok_or("missing instance")?;
    let frame = node.frame;
    let point = page.layout.offset(e);
    let content = page.layout.content(e);
    rows.push(row(path, "kind", format!("{:?}", node.kind).to_lowercase()));
    rows.push(row(
        path,
        "node",
        format!("i{}", session.instances()[index as usize].node.0),
    ));
    rows.push(row(
        path,
        "frame",
        numbers([frame.x, frame.y, frame.width, frame.height]),
    ));
    rows.push(row(
        path,
        "scroll",
        numbers([point.x, point.y, content.width, content.height]),
    ));
    for (i, &child) in page.layout.children(e).iter().enumerate() {
        tree(page, session, child, &format!("{path}.{i}"), rows)?;
    }
    Ok(())
}

#[derive(Default)]
struct Reference {
    frames: display_rows::Shown,
    paint: display_rows::Shown,
    access: display_rows::Shown,
    asked: Vec<(&'static str, String)>,
}

impl Reference {
    fn parse(bytes: &[u8], index: usize) -> Result<Self> {
        let mut result = Self::default();
        for line in std::str::from_utf8(bytes)
            .map_err(|_| "invalid transcript")?
            .lines()
        {
            let mut fields = line.splitn(4, '\t');
            let (Some(step), Some(path), Some(key), Some(value)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err("truncated row".into());
            };
            if step.parse::<usize>().ok() != Some(index) {
                return Err("unexpected step number".into());
            }
            if !path.starts_with('@') {
                if let Some(kind) = ["call", "event"].into_iter().find(|&kind| kind == path) {
                    result.asked.push((kind, value.into()));
                }
                continue;
            }
            match key {
                "kind" => result
                    .frames
                    .push(row(path, key, plain(value).to_lowercase())),
                "node" | "frame" | "scroll" => result.frames.push(row(path, key, value.into())),
                _ if key.starts_with("access.") => result.access.push(row(path, key, value.into())),
                _ if key.starts_with("display.") || key.starts_with("paint.") => {
                    let mut payload = value.to_owned();
                    if key.starts_with("display.")
                        && let Some((tag, rest)) = value.split_once(',')
                        && tag.starts_with("[s")
                        && tag != "[stroke"
                    {
                        payload = format!("[{},{rest}", plain(&tag[1..]).to_lowercase());
                    }
                    result.paint.push(row(path, key, payload));
                }
                _ => {}
            }
        }
        if result.frames.is_empty() {
            return Err("empty frame transcript".into());
        }
        Ok(result)
    }
}

type ImageSize = fn(&str, bool) -> Option<Size>;

#[derive(Clone, Copy)]
pub(crate) struct Pictures {
    pub size: ImageSize,
    pub draws_symbol: fn(&str, bool) -> bool,
}

struct PureReplies<'a> {
    image_size: Option<ImageSize>,
    dark: bool,
    reader: &'a Reader<'a>,
    scripts: std::sync::Mutex<BTreeMap<&'a str, std::collections::VecDeque<(usize, Input<'a>)>>>,
    clock: std::sync::atomic::AtomicU64,
    clock_moves_with_frames: bool,
    physics: std::sync::atomic::AtomicU64,
}

impl PureReplies<'_> {
    fn begin_event(&self, seconds: f64) {
        if !self.clock_moves_with_frames {
            self.set_time(seconds);
        }
    }

    fn set_time(&self, seconds: f64) {
        self.clock.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

impl loom_runtime::host::PureHost for PureReplies<'_> {
    fn image_size(&self, name: &str) -> Option<[f64; 2]> {
        let size = self.image_size?(name, self.dark)?;
        Some([size.width, size.height])
    }

    fn reply(&self, name: &str, values: loom_runtime::values::Values<'_>, args: &[Value])
        -> loom_runtime::values::Result<Option<Input<'_>>>
    {
        use loom_runtime::values::Error;
        let mut scripts = self.scripts.lock().map_err(|_| Error::PageFault)?;
        if let Some(script) = scripts.get_mut(name) {
            let (arguments, answer) = script.pop_front().ok_or(Error::InvalidReference)?;
            let Item::List(ids) = &self.reader.nodes[arguments].item else { return Err(Error::InvalidReference) };
            if ids.len() != args.len() {
                return Err(Error::InvalidReference);
            }
            for (&id, &value) in ids.iter().zip(args) {
                compare_value(self.reader, id, values, value).map_err(|_| Error::InvalidReference)?;
            }
            return Ok(Some(answer));
        }
        if name == "p2d.time" && args.is_empty() {
            let time = f64::from_bits(self.physics.load(std::sync::atomic::Ordering::Relaxed));
            return Ok(Some(if time.is_finite() { Input::Double(time) } else { Input::Null }));
        }
        if name == "time.media" && args.is_empty() {
            let time = self.clock.load(std::sync::atomic::Ordering::Relaxed);
            return Ok(Some(Input::Double(f64::from_bits(time))));
        }
        Ok(None)
    }
}

#[derive(Default)]
struct Sources<'a>(std::sync::Mutex<BTreeMap<&'a str, std::collections::VecDeque<Option<Input<'a>>>>>);

impl loom_runtime::host::SourceHost for Sources<'_> {
    fn initial(&self, name: &str, _: loom_runtime::values::Values<'_>, _: &[Value])
        -> loom_runtime::values::Result<Option<Input<'_>>>
    {
        self.0.lock().map_err(|_| loom_runtime::values::Error::PageFault)?
            .get_mut(name).and_then(|queue| queue.pop_front())
            .ok_or(loom_runtime::values::Error::InvalidReference)
    }
}

struct Call<'a> {
    args: usize,
    answer: Option<Input<'a>>,
    raw: Input<'a>,
}

fn field<'a>(record: Input<'a>, key: &str) -> Option<Input<'a>> {
    let Input::Record(fields) = record else {
        return None;
    };
    fields.iter().find(|item| item.0 == key).map(|item| item.1)
}

fn milliseconds(value: Input<'_>) -> f64 {
    match value {
        Input::Double(n) => n,
        Input::Int(n) => n as f64,
        _ => 0.0,
    }
    .clamp(0.0, 3_600_000.0)
}

#[derive(Default)]
struct Host<'a> {
    calls: BTreeMap<&'a str, BTreeMap<&'a str, std::collections::VecDeque<Call<'a>>>>,
    pending: Vec<(f64, Event<'a>)>,
    scrolls: Vec<ScrollRequest>,
    scrolls_pages: bool,
    now: f64,
    asked: Vec<(&'static str, String)>,
    made: usize,
    awaited: BTreeMap<(u64, u8), String>,
}

impl<'a> Host<'a> {
    fn schedule(&mut self, response: Input<'a>, event: Event<'a>) {
        let due = self.now + field(response, "delayMs").map(milliseconds).unwrap_or(0.0);
        let at = self.pending.partition_point(|entry| entry.0 <= due);
        self.pending.insert(at, (due, event));
    }

    fn collect(&mut self, session: &Session<'_>, reader: &Reader<'a>) -> Result<()> {
        self.collect_from(session, reader, 0)
    }

    fn note(&mut self, session: &Session<'_>, effect: &Effect) {
        let values = session.values();
        let constant = |id: u32| session.document().constants.string(session.document().functions[id as usize]).unwrap_or("");
        let row = |name: &str, args: &[Value], first: Option<String>| {
            let args: Vec<_> = first.into_iter().chain(args.iter().map(|&v| display_rows::value(values, v))).collect();
            format!("[{},[{}]", display_rows::text(name), args.join(","))
        };
        let call = match effect {
            Effect::Action { function, .. } if constant(*function) == "time.cancelAwaits" => return,
            Effect::Subscribe { function, .. } if matches!(constant(*function), "theme.scale" | "theme.components") => return,
            Effect::Action { function, args, .. } => row(constant(*function), args, None),
            Effect::Subscribe { function, args, .. } => {
                self.asked.push(("read", row(constant(*function), args, None)));
                return;
            }
            Effect::Await { function, args, request, branch, .. } => {
                let name = constant(*function);
                let spelled = display_rows::text(name);
                self.awaited.insert((*request, *branch), row("await.cancel", args, Some(spelled)));
                row(name, args, None)
            }
            Effect::CancelAwait { request, branch } => match self.awaited.remove(&(*request, *branch)) {
                Some(row) => row,
                None => return,
            },
            Effect::Emit { name, args, .. } => {
                let event = format!("{},i{}]", row(values.string(*name).unwrap_or(""), args, None), self.made);
                self.asked.push(("event", event));
                return;
            }
            _ => return,
        };
        self.made += 1;
        self.asked.push(("call", call));
    }

    fn difference(&mut self, mut want: Vec<(&'static str, String)>) -> Option<String> {
        let listed = |kind: &str, name: &str| self.calls.get(kind).is_some_and(|names| names.contains_key(name));
        want.retain_mut(|(kind, row)| {
            let name = plain(row[1..].split(',').next().unwrap_or(""));
            if *kind == "call" && listed("source", &name) {
                *kind = "read";
            }
            *kind != "call" || listed("action", &name) || listed("async", &name)
        });
        let mut got = std::mem::take(&mut self.asked);
        for rows in [&mut want, &mut got] {
            rows.sort_by(|a, b| a.0.cmp(b.0).then_with(|| if a.0 == "read" { a.1.cmp(&b.1) } else { std::cmp::Ordering::Equal }));
        }
        let at = (0..want.len().max(got.len())).find(|&i| {
            !matches!((want.get(i), got.get(i)), (Some((a, want)), Some((b, got))) if a == b && want.starts_with(got.as_str()))
        })?;
        let spelled = |row: Option<&(&str, String)>| row.map_or_else(|| "nothing".into(), |(kind, row)| {
            format!("{kind} {}", row.split_inclusive(['[', ']', ',']).map(|part| {
                let word = part.trim_end_matches(['[', ']', ',']);
                plain(word) + &part[word.len()..]
            }).collect::<String>())
        });
        Some(format!("{at}: Swift {} Rust {}", spelled(want.get(at)), spelled(got.get(at))))
    }

    fn collect_from(&mut self, session: &Session<'_>, reader: &Reader<'a>, start: usize) -> Result<()> {
        for effect in &session.effects()[start..] {
            self.note(session, effect);
            let (function, args, kind) = match effect {
                Effect::Subscribe { function, args, .. } => (*function, args, "source"),
                Effect::Await { function, args, .. } => (*function, args, "async"),
                Effect::Action { function, args, .. } => (*function, args, "action"),
                _ => continue,
            };
            let name = session
                .document()
                .constants
                .string(session.document().functions[function as usize])
                .ok_or("host name")?;
            if self.scrolls_pages
                && kind == "action"
                && let Some(request) = ScrollRequest::read(session.values(), name, args).map_err(|e| format!("{name}: {e:?}"))?
            {
                self.scrolls.push(request);
                continue;
            }
            let Some(call) = self.calls.get_mut(kind)
                .and_then(|calls| calls.get_mut(name))
                .and_then(|queue| queue.pop_front())
            else {
                if self.scrolls_pages {
                    return Err(format!("unrecorded host call {name}"));
                }
                continue;
            };
            let Item::List(ids) = &reader.nodes[call.args].item else {
                return Err("host args".into());
            };
            if self.scrolls_pages {
                if args.len() != ids.len() {
                    return Err(format!("host arity {name}"));
                }
                for (id, actual) in ids.iter().zip(args) {
                    compare_value(reader, *id, session.values(), *actual)
                        .map_err(|e| format!("host arguments {name}{e}"))?;
                }
            }
            match *effect {
                Effect::Subscribe {
                    slot, generation, ..
                } => {
                    let send = |value| Event::Source {
                        slot,
                        generation,
                        value,
                    };
                    if let Some(Input::List(items)) = field(call.raw, "publish") {
                        for &item in items {
                            if let Some(value) = field(item, "value") {
                                self.schedule(item, send(value));
                            }
                        }
                    }
                }
                Effect::Await {
                    request, branch, ..
                } => {
                    let answer = match field(call.raw, "error") {
                        Some(failure) => Err(failure),
                        None => Ok(call.answer.unwrap_or(Input::Null)),
                    };
                    if name == "time.sleep" && call.answer.is_none() {
                        let duration = args
                            .first()
                            .and_then(|v| session.values().double(*v))
                            .unwrap_or(0.0);
                        let due = self.now + milliseconds(Input::Double(duration));
                        let at = self.pending.partition_point(|entry| entry.0 <= due);
                        self.pending.insert(
                            at,
                            (
                                due,
                                Event::Reply {
                                    request,
                                    branch,
                                    answer: Ok(Input::Bool(true)),
                                },
                            ),
                        );
                    } else {
                        self.schedule(
                            call.raw,
                            Event::Reply {
                                request,
                                branch,
                                answer,
                            },
                        );
                    }
                }
                Effect::Action { .. } => {
                    let list = match field(call.raw, "replies") {
                        Some(Input::List(items)) => items,
                        _ => &[],
                    };
                    for item in field(call.raw, "reply")
                        .into_iter()
                        .chain(list.iter().copied())
                    {
                        let Some(Input::Text(mut handler)) = field(item, "handler") else {
                            continue;
                        };
                        if handler == "$event" {
                            let Item::Scalar(Input::Text(value)) = reader.nodes[ids[0]].item else {
                                return Err("invalid event name".into());
                            };
                            handler = value;
                        }
                        if !session
                            .document()
                            .handlers
                            .iter()
                            .any(|h| session.document().constants.string(h.name) == Some(handler))
                        {
                            continue;
                        }
                        let arguments = match field(item, "args") {
                            Some(Input::List(items)) => items,
                            _ => &[],
                        };
                        self.schedule(item, Event::Handler(handler, arguments));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn advance(&mut self, session: &mut Session<'_>, reader: &Reader<'a>, end: f64, pure: &PureReplies<'_>) -> Result<()> {
        for _ in 0..10_000 {
            let next_reply = self.pending.first().map(|entry| entry.0);
            let timer = session.next_deadline().filter(|&seconds| seconds <= end / 1000.0
                && next_reply.is_none_or(|due| seconds <= due / 1000.0));
            if let Some(seconds) = timer {
                self.now = seconds * 1000.0;
                pure.begin_event(seconds);
                session.step(&[Event::Clock(seconds)]).map_err(|e| format!("clock: {e:?}"))?;
            } else if next_reply.is_none_or(|due| due > end) {
                self.now = end;
                pure.begin_event(end / 1000.0);
                return Ok(());
            } else if let Some(due) = next_reply.filter(|&due| due > self.now) {
                self.now = due;
                pure.begin_event(due / 1000.0);
                session.step(&[Event::Clock(due / 1000.0)]).map_err(|e| format!("clock: {e:?}"))?;
            } else {
                let (_, event) = self.pending.remove(0);
                session
                    .step(&[event])
                    .map_err(|e| format!("reply: {e:?}"))?;
            }
            self.collect(session, reader)?;
        }
        Err("host delivery limit".into())
    }
}

type Capture<'a> = dyn FnMut(usize, Size, &Snapshot<'_, '_>) -> Result<()> + 'a;

fn same_input(a: Input<'_>, b: Input<'_>) -> bool {
    use Input::*;
    match (a, b) {
        (Null, Null) => true,
        (Bool(a), Bool(b)) => a == b,
        (Int(a), Int(b)) => a == b,
        (Double(a), Double(b)) => a.to_bits() == b.to_bits(),
        (Text(a), Text(b)) => a == b,
        (List(a), List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| same_input(x, y)),
        (Record(a), Record(b)) => a.len() == b.len() && a.iter().zip(b).all(|(&(k, x), &(l, y))| k == l && same_input(x, y)),
        _ => false,
    }
}

fn repeated_sources<'a>(calls: impl Iterator<Item = &'a usize> + Clone, items: &[Input<'_>], count: usize) -> bool {
    let mut pairs = calls.clone().zip(calls.skip(count));
    (0..count).all(|_| matches!(pairs.next(), Some((&a, &b)) if same_input(items[a], items[b])))
}

fn replay_calls<'a>(calls: &'a [usize], items: &[Input<'_>], sources: usize) -> impl Iterator<Item = &'a usize> {
    let source = |id: &&usize| matches!(items[**id], Input::List([_, Input::Text("source"), ..]));
    let theme = |id: &&usize| matches!(items[**id],
        Input::List([Input::Text("theme.scale" | "theme.components"), Input::Text("source"), _, _, _]));
    let appended = calls.iter().filter(theme);
    let total = if sources == 0 { 0 } else { appended.clone().count() };
    let themes = total / 2;
    let opening = calls.iter()
        .take_while(|id| source(id) || matches!(items[**id], Input::List([_, Input::Text("pure"), ..])))
        .filter(|id| source(id) && !theme(id));
    let repeated = total == 2 * themes && themes <= sources
        && repeated_sources(appended, items, themes)
        && repeated_sources(opening, items, sources - themes);
    let mut skip = if repeated { sources - themes } else { 0 };
    let mut skip_theme = if repeated { themes } else { 0 };
    calls.iter().filter(move |id| {
        let remaining = if theme(id) { &mut skip_theme } else { &mut skip };
        if *remaining == 0 || !source(id) {
            return true;
        }
        *remaining -= 1;
        false
    })
}

#[derive(Default)]
struct Report {
    drawing_sources: usize,
    pictures: Option<Pictures>,
    index: usize,
    matched: [usize; 5],
    first: Option<String>,
}

impl Report {
    fn record(&mut self, lane: usize, problem: Option<String>) {
        if let Some(problem) = problem {
            let channel = ["state", "frame", "display", "access", "calls"][lane];
            self.first.get_or_insert_with(|| {
                format!(
                    "{}\t{channel}\t{}",
                    self.index,
                    problem.replace(['\n', '\t', '\r'], " ")
                )
            });
        } else {
            self.matched[lane] += 1;
        }
    }

    fn script(
        &mut self,
        bytes: &[u8],
        stream: &mut impl Read,
        header: &[u8],
        expected: usize,
        facts: &Resources,
        scale: f64,
        measure: &mut impl TextHost,
        capture: &mut Option<&mut Capture>,
    ) -> Result<()> {
        let mut reader = Reader {
            bytes: header,
            nodes: vec![],
        };
        let root = reader.parse(0)?;
        let Item::List(fields) = &reader.nodes[root].item else {
            return Err("missing header".into());
        };
        let Item::List(calls) = &reader.nodes[fields[4]].item else {
            return Err("missing calls".into());
        };
        let nodes = &reader.nodes;
        inputs(nodes, 0, vec![Input::Null; nodes.len()], &mut |items| {
            let Input::List(
                [
                    Input::Int(n),
                    Input::Double(w),
                    Input::Double(h),
                    Input::Bool(dark),
                    _,
                    Input::Bool(rtl),
                    extra @ ..,
                ],
            ) = items[root]
            else {
                return Err("invalid header".into());
            };
            if *n <= 0 || *n as usize > expected - self.index {
                return Err("invalid script length".into());
            }
            let pixel_grid = capture.is_some();
            let window = |points: f64| if pixel_grid { f64::from((points as f32 * scale as f32).round() / scale as f32) } else { points };
            let mut size = Size {
                width: window(*w),
                height: window(*h),
            };
            let mut answers = BTreeMap::new();
            let mut host = Host { scrolls_pages: capture.is_some(), ..Host::default() };
            let mut sources = Sources::default();
            let mut pure = PureReplies {
                image_size: self.pictures.map(|pictures| pictures.size),
                dark: *dark,
                reader: &reader,
                scripts: Default::default(),
                clock: Default::default(),
                clock_moves_with_frames: capture.is_some(),
                physics: std::sync::atomic::AtomicU64::new(f64::NAN.to_bits()),
            };
            for &id in replay_calls(calls, items, self.drawing_sources) {
                let Input::List(
                    [
                        Input::Text(name),
                        Input::Text(kind_name),
                        Input::List(args),
                        Input::Bool(present),
                        value,
                        tail @ ..,
                    ],
                ) = items[id]
                else {
                    return Err("invalid host call".into());
                };
                let kind = match *kind_name {
                    "pure" => Kind::Pure,
                    "source" => Kind::Source,
                    "action" => Kind::Action,
                    "async" => Kind::Async,
                    _ => continue,
                };
                let (_, replies) = answers.entry((*name, *kind_name)).or_insert((kind, Vec::new()));
                if kind == Kind::Source {
                    sources.0.get_mut().map_err(|_| "source host unavailable")?
                        .entry(*name).or_default().push_back(present.then_some(*value));
                }
                if kind != Kind::Pure {
                    let Item::List(call) = &nodes[id].item else {
                        unreachable!()
                    };
                    let calls = host.calls.entry(*kind_name).or_default();
                    calls.entry(*name).or_default().push_back(Call {
                        args: call[2],
                        answer: present.then_some(*value),
                        raw: tail.first().copied().unwrap_or(Input::Null),
                    });
                }
                let policy = tail.first();
                let is_idle_physics = *name == "p2d.time" && matches!(value, Input::Null) && matches!(policy, None | Some(Input::Null));
                let is_mocked_clock = *name == "time.media" && matches!(policy, Some(Input::Text("fixed" | "sequence")));
                if capture.is_some() && kind == Kind::Pure && args.is_empty() && (is_idle_physics || is_mocked_clock) {
                    continue;
                }
                if kind == Kind::Pure && (matches!(policy, Some(Input::Text("sequence"))) ||
                    (*name == "time.media" && matches!(policy, None | Some(Input::Null)))) {
                    let Item::List(call) = &nodes[id].item else { unreachable!() };
                    pure.scripts.get_mut().map_err(|_| "pure host unavailable")?.entry(*name)
                        .or_default().push_back((call[2], *value));
                } else if kind == Kind::Pure && !matches!(policy, Some(Input::Text("clock"))) {
                    replies.push(Reply {
                        arguments: args,
                        value: *value,
                    });
                }
            }
            answers.entry(("time.media", "pure")).or_insert((Kind::Pure, Vec::new()));
            let bindings: Vec<_> = answers
                .iter()
                .map(|(&(name, _), (kind, replies))| Binding {
                    name,
                    kind: *kind,
                    access: Trust::App,
                    min_arguments: 0,
                    max_arguments: 16,
                    replies,
                })
                .collect();
            let strings = match extra {
                [] => &[][..],
                [Input::Record(fields)] => fields,
                _ => return Err("invalid scenario strings".into()),
            };
            let mut page = PageLayout::default();
            page.wave_seed = capture.is_some().then_some(1);
            page.layout.scale = if capture.is_some() { scale } else { 2.0 };
            page.layout.right_to_left = *rtl;
            page.row_keep = capture.is_none().then_some(4.0);
            page.builds_rows_later = capture.is_some();
            page.theme = Theme::standard(*dark);
            page.without_tokens = capture.is_none();
            if capture.is_some() { page.theme = page.theme.with_desktop_defaults(); }
            let symbols = self.pictures.map(|pictures| move |name: &str| (pictures.draws_symbol)(name, *dark));
            let mut session: Option<Session<'_>> = None;
            let mut env = facts.environment(strings)?.with_millisecond_clock().with_pure_host(&pure).with_source_host(&sources);
            if let Some(draws) = &symbols {
                env = env.with_symbols(draws);
            }
            let mut environment = Some(env);
            let mut display = Display::default();
            let active = capture.is_some() && std::env::var("LOOM_PROOF_ACTIVE").as_deref() == Ok("1");
            let mut slides = loom_runtime::layout::slides::Slides::default();
            let mut outline = keyboard_outline::KeyboardOutline::default();
            let mut tooltips = tooltips::Tooltips::default();
            for at in 0..*n {
                let command = packet(stream)?;
                let text = packet(stream)?;
                if at > 0 && session.is_none() {
                    self.index += 1;
                    continue;
                }
                let result = (|| {
                    let mut asked = Vec::new();
                    let mut consumed = false;
                    let mut collected = 0;
                    if let Some(s) = session.as_mut() {
                        let mut input = Reader {
                            bytes: &command,
                            nodes: vec![],
                        };
                        let op = input.parse(0)?;
                        if input.text(op) == Ok("handle") {
                            asked = page.take_more_requests();
                        } else if page.asks_for_more() {
                            s.step_with_more(&mut page, &[]).map_err(|e| format!("unrecorded host call after loadMore: {e:?}"))?;
                            host.collect(s, &reader)?;
                        }
                        if capture.is_some() {
                            let before = s.revision();
                            let prior = s.effects().len();
                            consumed = outline.record(s, &mut page, &mut input, op, host.now / 1000.)?;
                            if s.revision() != before || s.effects().len() != prior {
                                host.collect_from(s, &reader, prior)?;
                            }
                        }
                        match input.text(op)? {
                            "advance" => {
                                let id = input.parse(0)?;
                                let Item::Scalar(Input::Double(end)) = input.nodes[id].item else {
                                    return Err("invalid time".into());
                                };
                                let before = s.revision();
                                host.advance(s, &reader, end * 1000.0, &pure)?;
                                if capture.is_some() {
                                    let prior = s.effects().len();
                                    if let Some(ticks) = display.drawing().and_then(|scene| scene.physics_ticks(end)) {
                                        pure.physics.store(ticks.time.to_bits(), std::sync::atomic::Ordering::Relaxed);
                                    }
                                    s.advance_physics(display.drawing(), end).map_err(|e| format!("physics: {e:?}"))?;
                                    s.advance_scene(end).map_err(|e| format!("scene clock: {e:?}"))?;
                                    host.collect_from(s, &reader, prior)?;
                                    consumed = s.revision() != before && s.animation_ms() > 0;
                                    if consumed {
                                        collected = s.effects().len();
                                    }
                                }
                            }
                            "scroll" | "scrollIfPresent" => scroll(&command, &mut page, s, size)?,
                            "hover" => {
                                let point = hover(&command)?;
                                page.point_at(Some([point.x, point.y]));
                                tooltips.hover(&mut page, s, point, host.now / 1000.)?;
                            }
                            "observe"
                                if capture.is_some()
                                    && step_name(&text).as_deref() == Some("scrollIfPresent") =>
                            {
                                if let Some(e) = scrollable(&page, page.root(), size, 0.0, 0.0, true) {
                                    page.follow_scroll(e, 240.0);
                                }
                            }
                            _ => {}
                        }
                    }
                    let mut shown = false;
                    let mut pager_turns = Vec::new();
                    let state = run_step(
                        &mut session,
                        bytes,
                        &command,
                        &[],
                        true,
                        Some((&bindings, environment.take().unwrap_or_default())),
                        &asked,
                        consumed,
                        capture.is_some(),
                        |s, viewport| {
                            if let Some((w, h)) = viewport {
                                size = Size { width: window(w), height: window(h) };
                            }
                            host.collect_from(s, &reader, collected)?;
                            if at == 0 && *rtl {
                                let doc = s.document();
                                if let Some(index) = doc.slots.iter().position(|slot| {
                                    doc.constants.string(slot.name) == Some("env.rtl")
                                }) {
                                    page.sync(s).map_err(|e| format!("sync: {e:?}"))?;
                                    s.step(&[Event::Set(
                                        super::SlotId(index as u32),
                                        Input::Bool(true),
                                    )])
                                    .map_err(|e| format!("env.rtl: {e:?}"))?;
                                    host.collect(s, &reader)?;
                                }
                            }
                            host.advance(s, &reader, host.now, &pure)?;
                            let moment = loom_runtime::layout::flights::Moment {
                                now: host.now / 1000.0,
                                reduces_motion: false,
                            };
                            slides.step(&mut page, moment);
                            page.build_more_rows();
                            if capture.is_some() {
                                pure.set_time(host.now / 1000.0);
                            }
                            for pass in 0..16 {
                                let prior = s.effects().len();
                                s.show(&mut page, measure, size)
                                .map_err(|e| format!("layout: {e:?}"))?;
                                page.follow_tokens(s, measure, size, 1)
                                    .map_err(|e| format!("token layout: {e:?}"))?;
                                host.collect_from(s, &reader, prior)?;
                                if host.pending.first().is_some_and(|(due, _)| *due <= host.now) {
                                    host.advance(s, &reader, host.now, &pure)?;
                                } else if pass > 0 || at > 0 {
                                    break;
                                }
                                if pass == 15 {
                                    return Err("layout delivery limit".into());
                                }
                            }
                            if capture.is_some() {
                                for request in host.scrolls.drain(..) {
                                    page.scroll_to(request);
                                }
                                let prior = s.effects().len();
                                let moved = page.move_scrolls(s, measure, size, moment)
                                    .map_err(|e| format!("scroll motion: {e:?}"))?;
                                pager_turns = moved.turns;
                                moved.strips.into_iter().for_each(|strip| slides.stop(strip));
                                host.collect_from(s, &reader, prior)?;
                                let prior = s.effects().len();
                                slides.start(&mut page, s, measure, size, moment)
                                    .map_err(|e| format!("slide: {e:?}"))?;
                                host.collect_from(s, &reader, prior)?;
                            }
                            shown = true;
                            Ok(())
                        },
                    );
                    if !shown {
                        return Err(state.err().unwrap_or_else(|| "missing open".into()));
                    }
                    self.record(0, state.err());
                    let s = session.as_ref().ok_or("missing session")?;
                    if let Some(capture) = capture {
                        let stage = loom_runtime::display::Stage {
                            active,
                            ..loom_runtime::display::Stage::at(host.now / 1000.0)
                        };
                        let grid = loom_runtime::display::Grid { factor: 1., backing: scale };
                        outline.update(&mut page, s)?;
                        if active { display.request_animation_frame(); }
                        if slides.display(&mut page, stage, size, grid, &mut display) {
                            display.append_field_labels(&page, s).map_err(|e| format!("field labels: {e:?}"))?;
                        }
                        let seconds = display.drawing().and_then(|scene| scene.physics_ticks(stage.time)).map(|ticks| ticks.time).unwrap_or(f64::NAN);
                        pure.physics.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
                        if !display.is_complete() {
                            return Err("incomplete runtime display".into());
                        }
                        page.look_for_more(s).map_err(|e| format!("look for more: {e:?}"))?;
                        let tooltip = tooltips.shown(&mut page, s, host.now / 1000.)?;
                        return capture(self.index, size, &Snapshot {
                            effects: &[],
                            seconds: host.now / 1000.0,
                            session_id: (self.index - at as usize) as u64 + 1,
                            revision: self.index as u64 + 1,
                            resources: 1,
                            moves_on: page.is_moving() || slides.moving(),
                            pager_turns: &pager_turns,
                            session: s,
                            layout: &page,
                            display: &display,
                            access: &[],
                            viewport: size,
                            tooltip,
                            edit_menus: Default::default(),
                        });
                    }
                    let want = Reference::parse(&text, self.index)?;
                    let mut got = vec![];
                    tree(&page, s, page.root(), "@0", &mut got)?;
                    self.record(1, display_rows::difference(&want.frames, &got));
                    let paint = display_rows::rows(
                        &mut page,
                        s,
                        size,
                        &mut display,
                        measure,
                    );
                    self.record(2, display_rows::difference(&want.paint, &paint));
                    let access = display_rows::spoken(&mut page, s);
                    self.record(3, display_rows::difference(&want.access, &access));
                    self.record(4, host.difference(want.asked));
                    Ok(())
                })();
                if let Err(error) = result {
                    if capture.is_some() { return Err(error); }
                    self.record(0, Some(error));
                    session = None;
                }
                self.index += 1;
            }
            Ok(())
        })
    }
}

pub(super) fn run(bundle: &Path, mode: &str) -> Result<bool> {
    let path = std::env::args_os().nth(3).ok_or("expected host file")?;
    replay(bundle, mode, Path::new(&path), 1., &mut page_layout::Cells, None, None)
}

pub(crate) fn replay(bundle: &Path, mode: &str, hosts: &Path, scale: f64, measure: &mut impl TextHost, pictures: Option<Pictures>, mut capture: Option<&mut Capture>) -> Result<bool> {
    let bytes = std::fs::read(bundle.join("page.loomb")).map_err(|e| e.to_string())?;
    let expected: usize = std::fs::read_to_string(bundle.join("steps"))
        .map_err(|e| e.to_string())?
        .trim()
        .parse()
        .map_err(|_| "invalid step count")?;
    let mut hosts = BufReader::new(File::open(hosts).map_err(|e| e.to_string())?);

    let translations = std::env::var_os("LOOM_PROOF_STRINGS")
        .map(std::fs::read)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let clusters = std::env::var_os("LOOM_PROOF_CLUSTERS")
        .map(std::fs::read)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let facts = Resources::new(&translations, &clusters)?;
    if mode == "measure" {
        return measure::run(&bytes, &packet(&mut hosts)?, &facts).map(|_| true);
    }
    if mode != "project" {
        return Err("expected project".into());
    }
    let mut stream = io::stdin().lock();
    let drawing_sources = if std::env::var_os("LOOM_PROOF_DRAWING_HOSTS").is_some() {
        super::decode(&bytes, super::DecodeProfile::Bundled).map_err(|e| e.to_string())?.sources.len()
    } else {
        0
    };
    let mut report = Report { pictures, drawing_sources, ..Report::default() };
    while report.index < expected {
        let header = packet(&mut hosts)?;
        report.script(&bytes, &mut stream, &header, expected, &facts, scale, measure, &mut capture)?;
    }
    if expected == 0
        || stream.read(&mut [0]).map_err(|e| e.to_string())? != 0
        || hosts.read(&mut [0]).map_err(|e| e.to_string())? != 0
    {
        return Err("invalid projection length".into());
    }
    if capture.is_some() { return Ok(true); }
    let [state, frame, paint, access, calls] = report.matched;
    if let Some(message) = &mut report.first {
        for prefix in ["UnboundFunction(", "MissingReply("] {
            if let Some((_, suffix)) = message.split_once(prefix)
                && let Some((index, _)) = suffix.split_once(')')
                && let Ok(index) = index.parse::<usize>()
                && let Ok(doc) = super::decode(&bytes, super::DecodeProfile::Bundled)
                && let Some(&id) = doc.functions.get(index)
                && let Some(name) = doc.constants.string(id)
            {
                message.push_str(&format!(" {name}"));
            }
        }
    }
    println!(
        "{expected}\t{state}\t{frame}\t{paint}\t{access}\t{calls}\t{}",
        report.first.as_deref().unwrap_or("")
    );
    Ok(report.first.is_none() && report.matched == [expected; 5])
}

struct Resources<'a> {
    locale: Option<locale::LocaleHost>,
    strings: std::sync::Arc<loom_runtime::environment::Translations>,
    initials: Vec<([Input<'a>; 3], Vec<(u32, u32, bool)>)>,
}

impl<'a> Resources<'a> {
    fn new(translations: &'a [u8], clusters: &'a [u8]) -> Result<Self> {
        let mut strings = Vec::new();
        if !translations.is_empty() {
            let mut r = Reader {
                bytes: translations,
                nodes: Vec::new(),
            };
            let root = r.parse(0)?;
            for &(key, id) in r.record(root)? {
                strings.push((key, r.text(id)?));
            }
        }
        let mut r = Reader {
            bytes: clusters,
            nodes: Vec::new(),
        };
        let mut initials = Vec::new();
        while !r.bytes.is_empty() {
            r.nodes.clear();
            let id = r.parse(0)?;
            let Item::List(item) = &r.nodes[id].item else {
                return Err("invalid word".into());
            };
            let name = r.text(item[0])?;
            let Item::List(data) = &r.nodes[item[1]].item else {
                return Err("invalid clusters".into());
            };
            let mut boundaries = Vec::new();
            for &i in data {
                let Item::List(cluster) = &r.nodes[i].item else {
                    return Err("invalid cluster".into());
                };
                let Item::Scalar(Input::Int(end)) = r.nodes[cluster[0]].item else {
                    return Err("invalid end".into());
                };
                let Item::Scalar(Input::Int(symbol)) = r.nodes[cluster[1]].item else {
                    return Err("invalid spelling".into());
                };
                let Item::Scalar(Input::Bool(space)) = r.nodes[cluster[2]].item else {
                    return Err("invalid whitespace".into());
                };
                boundaries.push((end as u32, symbol as u32, space));
            }
            initials.push((
                [Input::Text(name), Input::Int(0), Input::Int(1)],
                boundaries,
            ));
        }
        let strings = loom_runtime::environment::Translations::new(strings)
            .map_err(|e| format!("translations: {e:?}"))?;
        Ok(Self { strings: std::sync::Arc::new(strings), initials, locale: locale::LocaleHost::configured() })
    }

    fn environment<'b>(&'b self, overrides: &[(&'b str, Input<'b>)]) -> Result<Environment<'b>> {
        let facts = self
            .initials
            .iter()
            .map(|(arguments, clusters)| Fact {
                opcode: 31,
                arguments,
                answer: Answer::Graphemes(clusters, &[]),
            })
            .collect::<Vec<_>>();
        let strings = overrides.iter().map(|&(key, value)| match value {
            Input::Text(text) => Ok((key, text)),
            _ => Err("invalid translation"),
        }).collect::<std::result::Result<Vec<_>, _>>()?;
        let env = Environment::new(&strings, &facts).map_err(|e| format!("environment: {e:?}"))?
            .with_translations(self.strings.clone());
        Ok(match &self.locale {
            Some(host) => env.with_fact_host(locale::OPCODES, host),
            None => env,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Input, replay_calls, step_name};

    #[test]
    fn step_name_decodes_scroll_if_present_from_transcript_header() {
        let packet = b"57\t-\tstep\tsc2Nyb2xsSWZQcmVzZW50\n57\t@0\tkind\tsroot\n";
        assert_eq!(step_name(packet).as_deref(), Some("scrollIfPresent"));
        assert_eq!(step_name(b"57\t@0\tkind\tsroot\n"), None);
    }

    #[test]
    fn drawing_rebind_includes_theme_replies_appended_after_mock_calls() {
        use Input::{Bool, Int, List, Null, Text};
        let calls = [
            List(&[Text("items"), Text("source"), List(&[Bool(false)]), Bool(true), Int(3), Null]),
            List(&[Text("items"), Text("source"), List(&[Bool(true)]), Bool(true), Int(4), Null]),
            List(&[Text("go"), Text("action"), List(&[]), Bool(false), Null, Null]),
            List(&[Text("theme.scale"), Text("source"), List(&[]), Bool(true), Int(2)]),
            List(&[Text("theme.scale"), Text("source"), List(&[]), Bool(true), Int(1)]),
            List(&[Text("theme.components"), Text("source"), List(&[Int(1)]), Bool(true), Int(8)]),
        ];
        let replay = |ids: &[usize], count| replay_calls(ids, &calls, count).copied().collect::<Vec<_>>();
        assert_eq!(replay(&[0, 0, 2, 1, 3, 3], 2), [0, 2, 1, 3]);
        assert_eq!(replay(&[0, 0, 2, 1, 3, 5, 3, 5], 3), [0, 2, 1, 3, 5]);
        for order in [[0, 0, 2, 1, 3, 4], [0, 1, 2, 1, 3, 3], [0, 2, 0, 1, 3, 3]] {
            assert_eq!(replay(&order, 2), order);
        }
        assert_eq!(replay(&[0, 0, 2, 1, 3], 2), [0, 0, 2, 1, 3]);
    }

    #[test]
    fn drawing_rebind_preserves_queries_and_later_updates() {
        use Input::{Bool, Int, List, Text};
        let calls = [
            List(&[Text("format"), Text("pure"), List(&[]), Bool(true), Int(3)]),
            List(&[Text("items"), Text("source"), List(&[Int(1)]), Bool(true), Int(10)]),
            List(&[Text("items"), Text("source"), List(&[Int(2)]), Bool(true), Int(20)]),
            List(&[Text("items"), Text("source"), List(&[Int(1)]), Bool(true), Int(11)]),
            List(&[Text("go"), Text("action"), List(&[]), Bool(false), Input::Null]),
            List(&[Text("items"), Text("source"), List(&[Int(3)]), Bool(true), Int(20)]),
            List(&[Text("items"), Text("source"), List(&[Int(2)]), Bool(false), Int(20)]),
            List(&[Text("clock"), Text("pure"), List(&[]), Bool(true), Int(9)]),
            List(&[Text("load"), Text("async"), List(&[]), Bool(false), Input::Null]),
        ];
        let replay = |order: &[usize], sources| replay_calls(order, &calls, sources).copied().collect::<Vec<_>>();
        assert_eq!(replay(&[0, 1, 2, 1, 2, 4, 1, 2], 2), [0, 1, 2, 4, 1, 2]);
        assert_eq!(replay(&[1, 2, 1, 2, 1], 2), [1, 2, 1]);
        assert_eq!(replay(&[1, 0, 7, 2, 1, 2, 4, 1], 2), [0, 7, 1, 2, 4, 1]);
        assert_eq!(replay(&[7, 1, 0, 2, 1, 7, 0, 2, 1], 2), [7, 0, 1, 7, 0, 2, 1]);
        assert_eq!(replay(&[0, 1, 7, 1, 2], 1), [0, 7, 1, 2]);
        assert_eq!(replay(&[1, 0, 2, 4, 1, 2], 2), [1, 0, 2, 4, 1, 2]);
        assert_eq!(replay(&[1, 2, 8, 1, 2], 2), [1, 2, 8, 1, 2]);
        assert_eq!(replay(&[1, 0, 2, 1, 2], 0), [1, 0, 2, 1, 2]);
        assert_eq!(replay(&[0, 1, 7], 1), [0, 1, 7]);
        assert_eq!(replay(&[0, 1, 7, 3], 1), [0, 1, 7, 3]);
        for order in [[0, 1, 2, 1, 5], [0, 1, 2, 3, 2], [0, 1, 2, 1, 6], [0, 1, 1, 2, 2], [4, 1, 2, 1, 2]] {
            assert_eq!(replay(&order, 2), order);
        }
        assert_eq!(replay(&[1, 2, 1, 2], 3), [1, 2, 1, 2]);
        assert_eq!(replay(&[0, 1, 2, 1], 2), [0, 1, 2, 1]);
        assert_eq!(replay(&[0, 1, 2, 1, 2], 0), [0, 1, 2, 1, 2]);
    }
}
