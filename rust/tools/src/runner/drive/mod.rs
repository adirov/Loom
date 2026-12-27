mod command;
mod report;
pub(super) mod validation;
use super::{Environment, Screen, compiled, prepare, values::export};
use crate::{
    Record, Value, files, json,
    protocol::{Fields, encode, object},
    scenario::{Scenario, Scenarios},
};
pub use command::survey::command as survey;
pub use command::{Request, command, run};
use loom_compiler::{NodeKind, PropKey};
use std::{
    io::{BufRead, Read, Write},
    path::Path,
};

fn open<T>(
    file: &Path,
    env: &Environment,
    case: &str,
    mut setup: Record,
    run: impl FnOnce(&mut Screen<'_>, &Scenario) -> Result<T, String>,
) -> Result<T, String> {
    with_prepared(file, env, |prepared, scenarios| {
        let mut scenario = scenarios.resolve(case)?.clone();
        if let Some(value) = setup.get("reducedMotion") {
            scenario
                .libraries
                .insert("motion.reduced".into(), value.clone());
            setup.remove("reducedMotion");
        }
        if setup.get("actions").is_some() {
            return Err("supply actions as driver steps".into());
        }
        setup.remove("motion");
        scenario.apply(&setup)?;
        scenario.validate(&prepared.compiled, prepared.registry)?;
        Screen::run(prepared, &scenario, |screen| {
            for action in &scenario.actions {
                screen.action(action)?
            }
            run(screen, &scenario)
        })
    })
}
fn with_prepared<T>(
    file: &Path,
    env: &Environment,
    run: impl FnOnce(&super::Prepared<'_>, &Scenarios) -> Result<T, String>,
) -> Result<T, String> {
    let source =
        String::from_utf8(files::bytes(file, 1 << 20, false)?).map_err(|_| "invalid UTF-8")?;
    let (compiled, libraries) = compiled(file, &source, env, false)?;
    let root = files::module_root(file);
    let resolve = |name: &str, from: Option<&str>| env.resolve(root, name, from);
    let mut prepared = prepare(compiled.document, &libraries, env, Default::default())?;
    prepared.sites = crate::check::locations(
        file,
        source.trim_start_matches('\u{feff}'),
        &prepared.compiled,
        &resolve,
    );
    run(&prepared, &Scenarios::load(file)?)
}

fn string(screen: &Screen<'_>, i: usize, key: PropKey) -> String {
    screen
        .property(i, key)
        .map(|v| v.text())
        .unwrap_or_default()
}

pub(super) struct Row {
    index: usize,
    pub fields: Value,
}

fn secrets(screen: &Screen<'_>) -> Vec<String> {
    use loom_compiler::PropValue;
    screen
        .doc
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::TextField)
        .filter_map(|n| {
            if !n.props.iter().any(|p| {
                p.key == PropKey::Secure
                    && !matches!(&p.value,PropValue::Constant(value) if !value.is_truthy())
            }) {
                return None;
            }
            let slot = n.props.iter().rev().find_map(|p| match (p.key, &p.value) {
                (PropKey::Binding | PropKey::Text, PropValue::Binding(slot)) => Some(*slot),
                _ => None,
            })?;
            let v = screen.runtime.state().get(slot as usize)?;
            let loom_runtime::model::Value::String(id) = v else {
                return None;
            };
            let s = screen.runtime.values().string(*id).ok()?;
            (!s.is_empty()).then(|| s.to_owned())
        })
        .collect()
}
fn rows(screen: &Screen<'_>) -> Vec<Row> {
    let secrets = secrets(screen);
    let redact = |s: &str| {
        secrets.iter().any(|secret| {
            s == secret || (secret.chars().take(3).count() == 3 && s.contains(secret))
        })
    };
    let mut result = Vec::new();
    let nodes = screen.runtime.instances();
    let mut tree = Vec::<(String, usize, usize, bool)>::with_capacity(nodes.len().min(5000));
    let mut remaining = 192000usize;
    for (i, node) in nodes.iter().enumerate() {
        if result.len() >= 5000 {
            break;
        }
        let (path, depth, hidden) = if let Some(parent) = screen.parent(i) {
            let Some((path, depth, child, hidden)) = tree.get_mut(parent) else {
                break;
            };
            let next = format!("{path}.{child}");
            *child += 1;
            (next, *depth, *hidden)
        } else {
            ("@0".to_string(), 0, false)
        };
        let hidden = hidden || screen.hidden(i);
        let Some(kind) = NodeKind::ALL
            .iter()
            .find(|k| **k as u8 == node.kind)
            .copied()
        else {
            break;
        };
        let transparent = matches!(
            kind,
            NodeKind::Bind | NodeKind::Conditional | NodeKind::ForEach | NodeKind::Group
        );
        tree.push((path.clone(), depth + usize::from(!transparent), 0, hidden));
        if transparent {
            continue;
        }
        let (frame, mut visible) = screen.viewport.bounds(i);
        let mut fields = Record::empty();
        fields.set("path", Value::string(&path));
        fields.set("kind", Value::string(kind.name()));
        fields.set("depth", Value::Int(depth as i64));
        fields.set(
            "frame",
            Value::list(
                [frame.x, frame.y, frame.width, frame.height]
                    .map(|n| Value::Int(n.clamp(-1e6, 1e6) as i64))
                    .to_vec(),
            ),
        );
        if let Some(Some(source)) = screen.sites.get(node.node.0 as usize) {
            fields.set("source", source.clone())
        }
        let mut clips = vec![];
        let contained = |x: f64, y: f64, w: f64, h: f64| {
            frame.x >= x
                && frame.y >= y
                && frame.x + frame.width <= x + w
                && frame.y + frame.height <= y + h
        };
        if !contained(
            0.,
            0.,
            screen.viewport.size.width,
            screen.viewport.size.height,
        ) {
            clips.push(Value::string("viewport"))
        }
        for parent in screen.ancestors(i).skip(1) {
            let p = &nodes[parent];
            if p.kind != NodeKind::Scroll as u8
                && p.kind != NodeKind::List as u8
                && !screen.flag(parent, PropKey::Clip)
            {
                continue;
            }
            let (f, _) = screen.viewport.bounds(parent);
            if !contained(f.x, f.y, f.width, f.height) {
                let mut name = string(screen, parent, PropKey::Id);
                if name.is_empty() {
                    let kind = NodeKind::ALL
                        .iter()
                        .find(|k| **k as u8 == p.kind)
                        .map(|k| k.name())
                        .unwrap_or("");
                    name = format!("{kind}@{}", p.node.0)
                }
                clips.push(Value::string(&name));
                visible &= frame.x < f.x + f.width
                    && frame.y < f.y + f.height
                    && frame.x + frame.width > f.x
                    && frame.y + frame.height > f.y;
            }
        }
        if !clips.is_empty() {
            fields.set("clippedBy", Value::list(clips))
        }
        fields.set("visible", Value::Bool(visible && !hidden));
        if frame.x + frame.width <= 0.
            || frame.y + frame.height <= 0.
            || frame.x >= screen.viewport.size.width
            || frame.y >= screen.viewport.size.height
        {
            fields.set("offscreen", Value::Bool(true))
        }
        for (name, key) in [("id", PropKey::Id), ("role", PropKey::AccessibilityRole)] {
            let v = string(screen, i, key);
            if !v.is_empty() {
                fields.set(name, Value::string(&v))
            }
        }
        let secure = screen.flag(i, PropKey::Secure)
            || [PropKey::SecretText, PropKey::SecretField]
                .iter()
                .any(|&key| !string(screen, i, key).is_empty());
        let text = screen.text(i);
        if secure {
            fields.set("secure", Value::Bool(true))
        }
        if !text.is_empty() {
            fields.set(
                "text",
                if secure || redact(&text) {
                    Value::string("<redacted>")
                } else {
                    Value::string(&text.chars().take(256).collect::<String>())
                },
            );
        }
        if !secure {
            let label = string(screen, i, PropKey::AccessibilityLabel);
            if !label.is_empty() {
                fields.set(
                    "label",
                    Value::string(if redact(&label) { "<redacted>" } else { &label }),
                )
            }
            if kind == NodeKind::Toggle || screen.prop(i, PropKey::Binding).is_some() {
                let value = match screen.control_value(i) {
                    Value::Bool(v) => Value::Int(i64::from(v)),
                    v => v,
                };
                if value.as_str().is_none_or(|s| !redact(s)) {
                    fields.set("value", value)
                }
            }
        }
        if let Some(selected) = screen.property(i, PropKey::AccessibilitySelected) {
            fields.set("selected", selected)
        }
        if screen.flag(i, PropKey::Disabled) {
            fields.set("disabled", Value::Bool(true))
        }
        if kind == NodeKind::Button
            || screen
                .prop(i, PropKey::OnTap)
                .is_some_and(|p| p.action.is_some())
        {
            fields.set("tappable", Value::Bool(true))
        }
        let fields = Value::Record(fields);
        let Some(rest) = remaining.checked_sub(encode(&fields).len() + 1) else {
            break;
        };
        remaining = rest;
        result.push(Row { index: i, fields });
    }
    result
}

fn missing(screen: &Screen<'_>, scenario: &Scenario) -> Value {
    Value::list(
        screen
            .doc
            .sources
            .iter()
            .filter_map(|s| {
                let name = &*screen.doc.state.get(s.slot as usize)?.name;
                let function = &*screen.doc.functions.get(s.function as usize)?;
                (!scenario.state.contains_key(name)
                    && !scenario.libraries.contains_key(function.as_ref())
                    && matches!(
                        screen.runtime.state().get(s.slot as usize),
                        Some(loom_runtime::model::Value::Null)
                    ))
                .then(|| Value::string(&format!("{name} ({function})")))
            })
            .collect(),
    )
}

fn target(screen: &Screen<'_>, rows: &[Row], request: &Value, key: &str) -> Result<usize, String> {
    let path = request
        .string(key)
        .filter(|s| s.starts_with("@0"))
        .ok_or_else(|| format!("missing {key}"))?;
    let row = rows
        .iter()
        .find(|r| r.fields.string("path") == Some(path))
        .ok_or_else(|| format!("stale element {path}"))?;
    if !row.fields.field("visible").is_truthy() {
        return Err("it is hidden".into());
    }
    if screen
        .ancestors(row.index)
        .any(|i| screen.flag(i, PropKey::Disabled))
    {
        return Err("disabled".into());
    }
    let (frame, _) = screen.viewport.bounds(row.index);
    for r in rows.iter().rev().take_while(|r| r.index != row.index) {
        if r.fields.field("tappable").is_truthy()
            && r.fields.field("visible").is_truthy()
            && screen.parent(r.index) == screen.parent(row.index)
        {
            let (above, _) = screen.viewport.bounds(r.index);
            if above.x <= frame.x
                && above.y <= frame.y
                && above.x + above.width >= frame.x + frame.width
                && above.y + above.height >= frame.y + frame.height
            {
                return Err("covered by another element".into());
            }
        }
    }
    Ok(row.index)
}

fn dispatch(screen: &mut Screen<'_>, rows: &[Row], request: &Value) -> Result<(), String> {
    let verb = request.string("action").ok_or("expected an action")?;
    let value = request.field("value");
    if matches!(verb, "key" | "advance") {
        return screen.drive(verb, None, vec![value.clone()]);
    }
    let i = target(screen, rows, request, "target")?;
    let mut args = vec![Value::string(&string(screen, i, PropKey::Id))];
    match verb {
        "scroll"
            if screen.viewport.scrollable(i)
                && value.as_double().is_some_and(|v| v.abs() <= 1e5) =>
        {
            if screen.viewport.scroll(i, value.as_double().unwrap()) {
                screen.layout()?;
                screen.advance(0.)?
            }
            return Ok(());
        }
        "move" => {
            let to = target(screen, rows, request, "to")?;
            let Some(((_, _), (_, index))) = screen
                .reorder(i)
                .zip(screen.reorder(to))
                .filter(|(a, b)| a.0 == b.0)
            else {
                return Err("drag requires two rows in the same reorderable list".into());
            };
            args.push(Value::Int(index as i64))
        }
        "type" | "select" => args.push(value.clone()),
        "tap" | "focus" | "menu" => {}
        _ => return Err(format!("unsupported action {verb}")),
    }
    screen.drive(verb, Some(i), args)
}

fn read(input: &mut impl BufRead) -> Result<Option<Value>, String> {
    const MAX: usize = 2 << 20;
    let mut bytes = vec![];
    input
        .take(MAX as u64 + 2)
        .read_until(b'\n', &mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if bytes.len() <= MAX
        && let Some(v @ Value::Record(_)) = json::read(&bytes, 65536, 24, true)
    {
        return Ok(Some(v));
    }
    Err("expected a JSON object of at most 2 MiB".into())
}

fn state(screen: &Screen<'_>) -> Result<Vec<Value>, String> {
    screen
        .runtime
        .state()
        .iter()
        .map(|&v| export(screen.runtime.values(), v))
        .collect()
}

fn names(items: &[(String, Vec<Value>)]) -> Value {
    Value::list(items.iter().map(|(k, _)| Value::string(k)).collect())
}

pub fn serve(
    file: &Path,
    env: &Environment,
    case: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<(), String> {
    let setup = read(&mut input)?
        .and_then(|s| s.as_record().cloned())
        .unwrap_or_else(Record::empty);
    open(file, env, case, setup, |screen, scenario| {
        let missing = missing(screen, scenario);
        let mut previous = state(screen)?;
        let mut calls = screen.calls.len();
        let mut events = screen.events.len();
        loop {
            let rows = rows(screen);
            let current = state(screen)?;
            let changed = Value::list(
                previous
                    .iter()
                    .zip(&current)
                    .zip(&screen.doc.state)
                    .filter(|((a, b), _)| a != b)
                    .map(|(_, s)| Value::string(&s.name))
                    .collect(),
            );
            let report = object([
                (
                    "rows",
                    Value::list(rows.iter().map(|r| r.fields.clone()).collect()),
                ),
                ("changed", changed),
                ("missing", missing.clone()),
                ("calls", names(&screen.calls[calls..])),
                ("events", names(&screen.events[events..])),
                ("frames", Value::list(vec![])),
                ("sample", Value::Record(Record::empty())),
                (
                    "findings",
                    Value::list(
                        validation::validate(screen, &rows)
                            .iter()
                            .map(|f| f.value())
                            .collect(),
                    ),
                ),
            ]);
            writeln!(output, "{}", encode(&report))
                .and_then(|_| output.flush())
                .map_err(|e| e.to_string())?;
            let Some(step) = read(&mut input)? else {
                return Ok(());
            };
            previous = current;
            calls = screen.calls.len();
            events = screen.events.len();
            dispatch(screen, &rows, &step)?
        }
    })
}
