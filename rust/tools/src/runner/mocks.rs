use super::{
    values::export,
    viewport::{Fallback, rows},
};
use crate::{Value, json, protocol::encode};
use loom_runtime::{
    host::{PureHost, SourceHost},
    model::Value as Runtime,
    session::Input,
    values::{Error, Result, Values},
};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

fn field<'a>(value: Input<'a>, name: &str) -> Option<Input<'a>> {
    let Input::Record(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find_map(|&(key, v)| (key == name).then_some(v))
}

#[derive(Default)]
struct Trace {
    calls: Vec<(String, String)>,
    cursors: BTreeMap<String, usize>,
    failure: Option<String>,
    bytes: usize,
}
pub(super) struct Mocks<'a> {
    scripts: BTreeMap<&'a str, Input<'a>>,
    letters: Option<Fallback>,
    trace: Mutex<Trace>,
    playing: AtomicBool,
}
impl<'a> Mocks<'a> {
    pub(super) fn new(
        scripts: impl Iterator<Item = (&'a str, Input<'a>)>,
        letters: Option<Fallback>,
    ) -> Self {
        Self {
            scripts: scripts.collect(),
            letters,
            trace: Mutex::default(),
            playing: AtomicBool::new(false),
        }
    }
    pub(super) fn start(&self) {
        self.playing.store(true, Ordering::Relaxed)
    }
    fn script(&self, name: &str, args: &[Value], trace: &mut Trace) -> Option<Input<'a>> {
        let script = self.scripts.get(name).copied()?;
        if let Some(sequence) = field(script, "sequence") {
            let cursor = trace.cursors.entry(name.to_owned()).or_default();
            let entry = if let Input::List(items) = sequence {
                items.get(*cursor)
            } else {
                None
            };
            if entry.is_some() {
                *cursor += 1
            } else {
                let message = format!("{name}: mock responses exhausted at call {}", *cursor + 1);
                trace.failure.get_or_insert(message);
            }
            entry.copied()
        } else if let Some(table @ Input::Record(_)) = field(script, "byArgument") {
            field(table, &args.first().map(Value::text).unwrap_or_default())
        } else {
            Some(script)
        }
    }
    pub(super) fn take(
        &self,
        calls: &mut Vec<(String, Vec<Value>)>,
    ) -> std::result::Result<(), String> {
        let mut trace = self.trace.lock().map_err(|_| "mock trace unavailable")?;
        if let Some(err) = trace.failure.take() {
            return Err(err);
        }
        for (name, args) in trace.calls.drain(..) {
            let Some(Value::List(args)) = json::read(args.as_bytes(), 1 << 20, 66, false) else {
                return Err("invalid mock arguments".into());
            };
            calls.push((name, std::rc::Rc::unwrap_or_clone(args)));
        }
        Ok(())
    }
}
impl PureHost for Mocks<'_> {
    fn text_size(&self, text: &str, max_width: f64, line_limit: i64) -> Option<([f64; 2], i64)> {
        let (size, lines) = self.letters?.size(text, max_width, line_limit);
        Some(([size.width, size.height], lines as i64))
    }

    fn text_rows(&self, text: &str, max_width: f64) -> Option<Vec<usize>> {
        self.letters?;
        Some(rows(text, max_width).map(|(end, _)| end).collect())
    }

    fn reply(&self, name: &str, values: Values<'_>, args: &[Runtime]) -> Result<Option<Input<'_>>> {
        if name == "time.media" && !self.scripts.contains_key(name) {
            static ORIGIN: OnceLock<Instant> = OnceLock::new();
            let media = ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64();
            return Ok(Some(Input::Double(media)));
        }
        let system = ["format.", "text.", "time."];
        if system.iter().any(|library| name.starts_with(library)) && !self.scripts.contains_key(name)
        {
            return Ok(None);
        }
        let args = args
            .iter()
            .map(|&v| export(values, v).map_err(|_| Error::InvalidReference))
            .collect::<Result<Vec<_>>>()?;
        let mut trace = self.trace.lock().map_err(|_| Error::InvalidReference)?;
        let v = self.script(name, &args, &mut trace).unwrap_or(Input::Null);
        let encoded = encode(&Value::list(args));
        trace.bytes += name.len() + encoded.len() + 48;
        if trace.bytes > 16 << 20 {
            return Err(Error::Limit("mock calls"));
        }
        trace.calls.push((name.to_owned(), encoded));
        let wrapped = ["reply", "replies", "publish"]
            .iter()
            .any(|k| field(v, k).is_some());
        Ok(Some(field(v, "value").unwrap_or(if wrapped {
            Input::Null
        } else {
            v
        })))
    }
}
impl SourceHost for Mocks<'_> {
    fn initial(
        &self,
        name: &str,
        values: Values<'_>,
        args: &[Runtime],
    ) -> Result<Option<Input<'_>>> {
        if !self.playing.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if name == "theme.components" && !self.scripts.contains_key(name) {
            if let Some(component) = theme_component(values, args.first().copied()) {
                return Ok(Some(component));
            }
        }
        let args = args
            .iter()
            .map(|&v| export(values, v).map_err(|_| Error::InvalidReference))
            .collect::<Result<Vec<_>>>()?;
        let mut trace = self.trace.lock().map_err(|_| Error::InvalidReference)?;
        let script = self.script(name, &args, &mut trace);
        Ok(script.and_then(|v| {
            field(v, "value").or_else(|| {
                let wrapped = ["reply", "replies", "publish"];
                (!wrapped.iter().any(|k| field(v, k).is_some())).then_some(v)
            })
        }))
    }
}

fn theme_component(values: Values<'_>, value: Option<Runtime>) -> Option<Input<'static>> {
    let Runtime::String(id) = value? else {
        return None;
    };
    let name = values.string(id).ok()?;
    const TEXT: [Input<'static>; 4] = [
        Input::Double(0.),
        Input::Double(0.),
        Input::Double(0.),
        Input::Double(1.),
    ];
    const ACCENT: [Input<'static>; 4] = [
        Input::Double(36. / 255.),
        Input::Double(129. / 255.),
        Input::Double(204. / 255.),
        Input::Double(1.),
    ];
    const WHITE: [Input<'static>; 4] = [
        Input::Double(1.),
        Input::Double(1.),
        Input::Double(1.),
        Input::Double(1.),
    ];
    const SEPARATOR: [Input<'static>; 4] = [
        Input::Double(227. / 255.),
        Input::Double(227. / 255.),
        Input::Double(232. / 255.),
        Input::Double(1.),
    ];
    const RED: [Input<'static>; 4] = [
        Input::Double(1.),
        Input::Double(59. / 255.),
        Input::Double(48. / 255.),
        Input::Double(1.),
    ];
    const GREEN: [Input<'static>; 4] = [
        Input::Double(52. / 255.),
        Input::Double(199. / 255.),
        Input::Double(89. / 255.),
        Input::Double(1.),
    ];
    const BLUE: [Input<'static>; 4] = [
        Input::Double(0.),
        Input::Double(122. / 255.),
        Input::Double(1.),
        Input::Double(1.),
    ];
    let channels = match name {
        "text" => &TEXT,
        "accent" => &ACCENT,
        "accentText" | "background" | "card" => &WHITE,
        "separator" => &SEPARATOR,
        "red" => &RED,
        "green" => &GREEN,
        "blue" => &BLUE,
        _ => return None,
    };
    Some(Input::List(channels))
}
