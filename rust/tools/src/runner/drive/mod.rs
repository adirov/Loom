mod command;
mod font;
pub mod inspector;
mod query;
mod record;
mod report;
mod theme;
mod tree;
pub(super) mod validation;
use super::{
    Environment, Prepared, Screen, compiled, compiled_with_observer, prepare,
    screen::{Drawn, RowWindow, Surface},
    shot, sites,
    values::export,
};
use crate::{
    Record, Value,
    arguments::{Arguments, Configured},
    files, json,
    protocol::{Fields, encode, object, printed},
    scenario::{Scenario, Scenarios},
};
pub use command::survey::command as survey;
pub use inspector::command as inspect;
pub use command::{Request, command, run};
pub(crate) use command::{command_with_fonts, is_survey};
use loom_compiler::{Compiled, NodeKind, PropKey, libraries::Libraries};
use loom_runtime::display::Ink;
use loom_runtime::model::Frame;
use loom_runtime::number::parse_double;
pub use query::{command as query, tool as query_tool};
pub use record::command as record;
pub use report::Finding;
use std::{
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
};
pub(crate) use tree::{Query, TOKENS};
pub use tree::{command as tree, tool as tree_tool};
pub use validation::command as validate;
pub(crate) use query::inspect as inspect_query;
pub(crate) use tree::inspect as inspect_tree;

pub(crate) enum InspectionError {
    Compile(loom_compiler::CompileError),
    Request(String),
}

impl From<String> for InspectionError {
    fn from(error: String) -> Self {
        Self::Request(error)
    }
}

impl From<InspectionError> for String {
    fn from(error: InspectionError) -> Self {
        match error {
            InspectionError::Compile(e) => e.to_string(),
            InspectionError::Request(e) => e,
        }
    }
}

pub(crate) fn scale(args: &Arguments<'_>) -> Result<Option<f64>, String> {
    let Some(value) = args.values.get("--scale") else {
        return Ok(None);
    };
    let scale = parse_double(value)
        .filter(|s| s.is_finite())
        .ok_or("--scale needs 1 numbers")?;
    if !(0.5..=4.).contains(&scale) {
        return Err("--scale must be 0.5...4".into());
    }
    Ok(Some(scale))
}

fn open<T>(
    file: &Path,
    env: &Environment,
    case: &str,
    mut setup: Record,
    scale: Option<f64>,
    theme: Option<&str>,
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
        let palette = theme
            .map(|value| theme::load(value, &mut scenario))
            .transpose()?;
        let surface = Surface {
            scale,
            palette,
            ..Surface::default()
        };
        Screen::run_on(prepared, &scenario, surface, |screen| {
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
    run: impl FnOnce(&Prepared<'_>, &Scenarios) -> Result<T, String>,
) -> Result<T, String> {
    let source =
        String::from_utf8(files::bytes(file, 1 << 20, false)?).map_err(|_| "invalid UTF-8")?;
    let (compiled, libraries) = compiled(file, &source, env, true)?;
    let prepared = located(file, compiled, &libraries, env, None)?;
    run(&prepared, &Scenarios::load(file)?)
}
fn prepared<'a>(file: &Path, env: &'a Environment) -> Result<Prepared<'a>, InspectionError> {
    let source = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let compiled = compiled_with_observer(file, &source, env, &env.libraries, true, &|_| {})
        .map_err(InspectionError::Compile)?;
    Ok(located(file, compiled, &env.libraries, env, file.parent())?)
}
fn located<'a>(
    file: &Path,
    compiled: Compiled,
    libraries: &'a Libraries,
    env: &'a Environment,
    folder: Option<&Path>,
) -> Result<Prepared<'a>, String> {
    let sites = sites(&compiled, |module| {
        let path = module.map_or(file, Path::new);
        let shown = folder.and_then(|f| path.strip_prefix(f).ok());
        shown.unwrap_or(path).display().to_string()
    });
    let mut prepared = prepare(compiled.document, libraries, env, Default::default())?;
    prepared.sites = sites;
    Ok(prepared)
}
fn played<T>(
    prepared: &Prepared<'_>,
    scenario: &Scenario,
    run: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
) -> Result<T, String> {
    scenario.validate(&prepared.compiled, prepared.registry)?;
    Screen::run_rows(prepared, scenario, RowWindow::Deferred, |screen| {
        for action in &scenario.actions {
            screen.action(action)?
        }
        run(screen)
    })
}
fn chosen<T>(
    file: &Path,
    env: &Environment,
    parsed: &Arguments<'_>,
    run: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let value = |name: &str| parsed.values.get(name).copied();
    let width = parsed.number("--width")?;
    chosen_at(file, env, width, value("--scenario").unwrap_or("default"), run).map_err(String::from)
}

fn chosen_at<T>(
    file: &Path,
    env: &Environment,
    width: Option<f64>,
    case: &str,
    run: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
) -> Result<T, InspectionError> {
    let mut scenario = Scenarios::load(file)?.resolve(case)?.clone();
    if !(1.0..=4096.).contains(&width.unwrap_or(1.)) {
        return Err("width must be 1...4096".to_owned().into());
    }
    scenario.width = width.or(scenario.width);
    Ok(played(&prepared(file, env)?, &scenario, run)?)
}

fn string(screen: &Screen<'_>, i: usize, key: PropKey) -> String {
    screen
        .property(i, key)
        .map(|v| v.text())
        .unwrap_or_default()
}

fn foreground(screen: &Screen<'_>, index: usize) -> (usize, Ink) {
    let page = &screen.viewport.page;
    screen
        .ancestors(index)
        .find_map(|owner| {
            let ink = page.paint(page.element(owner)?).foreground;
            (!ink.is_none()).then_some((owner, ink))
        })
        .unwrap_or((index, Ink::NONE))
}

fn kind_of(screen: &Screen<'_>, i: usize) -> Option<NodeKind> {
    let kind = screen.runtime.instances()[i].kind;
    NodeKind::ALL.iter().copied().find(|k| *k as u8 == kind)
}
fn scrolls(screen: &Screen<'_>, i: usize) -> bool {
    matches!(kind_of(screen, i), Some(NodeKind::Scroll | NodeKind::List))
}
fn name_of(screen: &Screen<'_>, i: usize) -> String {
    let name = string(screen, i, PropKey::Id);
    if !name.is_empty() {
        return name;
    }
    let kind = kind_of(screen, i).map_or("", |kind| kind.name());
    format!("{kind}@{}", screen.runtime.instances()[i].node.0)
}

pub(super) struct Row {
    index: usize,
    pub fields: Value,
}
impl Row {
    pub fn is(&self, name: &str) -> bool {
        self.fields.field(name).is_truthy()
    }
    pub fn name(&self) -> &str {
        let id = self.fields.string("id");
        id.or_else(|| self.fields.string("path"))
            .unwrap_or_default()
    }
    fn cut(&mut self) {
        if let Value::Record(fields) = &mut self.fields {
            fields.set("more", Value::Bool(true))
        }
    }
}

pub(super) fn bounds(screen: &Screen<'_>) -> Frame {
    Frame {
        width: screen.viewport.size.width,
        height: screen.viewport.size.height,
        ..Default::default()
    }
}

fn secrets(screen: &Screen<'_>) -> Vec<String> {
    let mut slots = super::profile::secret_slots(screen.doc);
    for i in 0..screen.runtime.instances().len() {
        if screen.flag(i, PropKey::Secure)
            && let Some(slot) = screen
                .prop(i, PropKey::Binding)
                .or_else(|| screen.prop(i, PropKey::Text))
                .and_then(|p| p.binding)
                .map(|s| s.0 as usize)
            && slot < screen.doc.state.len()
        {
            slots.insert(slot);
        }
    }
    for node in &screen.doc.nodes {
        if node.kind == NodeKind::TextField
            && node.props.iter().any(|p| {
                p.key == PropKey::Secure
                    && !matches!(&p.value, loom_compiler::PropValue::Constant(v) if !v.is_truthy())
            })
            && let Some(slot) = node.props.iter().rev().find_map(|p| match (p.key, &p.value) {
                (PropKey::Text, loom_compiler::PropValue::Binding(slot)) => Some(*slot as usize),
                _ => None,
            })
            && slot < screen.doc.state.len()
        {
            slots.insert(slot);
        }
    }
    slots
        .into_iter()
        .filter_map(|slot| {
            let loom_runtime::model::Value::String(id) = screen.runtime.state().get(slot)? else {
                return None;
            };
            let s = screen.runtime.values().string(*id).ok()?;
            (!s.is_empty()).then(|| s.to_owned())
        })
        .collect()
}
fn hides(secrets: &[String], text: &str) -> bool {
    !text.is_empty()
        && secrets.iter().any(|secret| {
            text == secret
                || (text.contains(secret.as_str())
                    && loom_strings::characters(secret).nth(2).is_some())
        })
}
fn redact_value(secrets: &[String], value: Value) -> Value {
    if secrets.is_empty() {
        return value;
    }
    match value {
        Value::String(text) if hides(secrets, &text) => Value::string("<redacted>"),
        Value::List(items) => Value::list(
            items
                .iter()
                .map(|item| redact_value(secrets, item.clone()))
                .collect(),
        ),
        Value::Record(fields) => Value::Record(Record::from_pairs(
            fields
                .iter()
                .map(|(name, item)| (name.clone(), redact_value(secrets, item.clone()))),
        )),
        value => value,
    }
}
fn rows(screen: &mut Screen<'_>) -> Result<Vec<Row>, String> {
    let query = Query {
        limit: 5000,
        budget: 192000,
        ..Default::default()
    };
    inspected_rows(screen, &query)
}
pub(super) fn everything(screen: &mut Screen<'_>, detailed: bool) -> Result<Vec<Row>, String> {
    const LIMIT: usize = 5000;
    let query = Query {
        limit: LIMIT + 1,
        budget: 8 << 20,
        detailed,
        ..Default::default()
    };
    let mut rows = inspected_rows(screen, &query)?;
    if rows.len() > LIMIT {
        rows.truncate(LIMIT);
        rows[LIMIT - 1].cut()
    }
    Ok(rows)
}
fn is_transparent(kind: NodeKind) -> bool {
    use NodeKind::{Bind, Conditional, ForEach, Group};
    matches!(kind, Bind | Conditional | ForEach | Group)
}
struct Place {
    path: String,
    depth: usize,
    children: usize,
    hidden: bool,
    selected: bool,
    closed: bool,
}
pub(super) fn inspected_rows(
    screen: &mut Screen<'_>,
    query: &Query<'_>,
) -> Result<Vec<Row>, String> {
    let drawn = screen.drawn()?;
    let secrets = secrets(screen);
    let redact = |s: &str| hides(&secrets, s);
    let mut result = Vec::<Row>::new();
    let nodes = screen.runtime.instances();
    let mut tree = Vec::<Place>::with_capacity(nodes.len().min(query.limit));
    let mut remaining = query.budget;
    let mut found = query.element.is_none();
    let topics = query.topics();
    let bounds = bounds(screen);
    for (i, node) in nodes.iter().enumerate() {
        if result.len() >= query.limit || remaining == 0 {
            break;
        }
        let mut place = if let Some(parent) = screen.parent(i) {
            let Some(parent) = tree.get_mut(parent) else {
                break;
            };
            let path = format!("{}.{}", parent.path, parent.children);
            parent.children += 1;
            Place {
                path,
                children: 0,
                ..*parent
            }
        } else {
            Place {
                path: "@0".to_string(),
                depth: 0,
                children: 0,
                hidden: false,
                selected: query.element.is_none(),
                closed: false,
            }
        };
        place.hidden |= screen.hidden(i);
        let Some(kind) = kind_of(screen, i) else {
            break;
        };
        let active = screen.viewport.active(i);
        if !found && active && !place.closed {
            let name = string(screen, i, PropKey::Id);
            found = query.element == Some(&*name) || query.element == Some(&*place.path);
            place.selected = found
        }
        let shown = active && place.selected && !place.closed && !is_transparent(kind);
        let (path, depth, hidden) = (place.path.clone(), place.depth, place.hidden);
        place.depth += usize::from(shown);
        place.closed |= !active;
        tree.push(place);
        if !shown {
            continue;
        }
        let Drawn { frame, interactive } = drawn[i];
        let mut fields = Record::empty();
        fields.set("path", Value::string(&path));
        fields.set("kind", Value::string(kind.name()));
        fields.set("depth", Value::Int(depth as i64));
        fields.set(
            "frame",
            Value::list(
                [frame.x, frame.y, frame.width, frame.height]
                    .map(|n| {
                        Value::Int(if n.is_finite() {
                            n.clamp(-1e6, 1e6)
                        } else {
                            0.
                        } as i64)
                    })
                    .to_vec(),
            ),
        );
        let site = screen.sites.get(node.node.0 as usize);
        if let Some(source) = site.and_then(|site| site.place.clone()) {
            fields.set("source", source)
        }
        let mut clips = vec![];
        let reach = drawn_reach(
            screen,
            i,
            |index| drawn[index].frame,
            |clip| {
                clips.push(match clip {
                    Some(parent) => Value::string(&name_of(screen, parent)),
                    None => Value::string("viewport"),
                })
            },
        );
        if !clips.is_empty() {
            fields.set("clippedBy", Value::list(clips))
        }
        fields.set("visible", Value::Bool(reach.visible.is_some() && !hidden));
        if !meets(frame.x, frame.width, bounds.width)
            || !meets(frame.y, frame.height, bounds.height)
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
                    Value::string(
                        &loom_strings::characters(&text)
                            .take(256)
                            .collect::<String>(),
                    )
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
                    v if query.detailed && v.as_double().is_none() => Value::Int(0),
                    v => v,
                };
                if value.as_str().is_none_or(|s| !redact(s)) {
                    fields.set("value", redact_value(&secrets, value))
                }
            }
        }
        if let Some(selected) = screen.property(i, PropKey::AccessibilitySelected) {
            fields.set("selected", selected)
        }
        if topics.all && screen.flag(i, PropKey::Disabled) {
            fields.set("disabled", Value::Bool(true))
        }
        if interactive {
            fields.set("tappable", Value::Bool(true))
        }
        if query.detailed {
            tree::describe(screen, i, query, &mut fields)
        }
        let fields = Value::Record(fields);
        let Some(rest) = remaining.checked_sub(printed(&fields).len() + 1) else {
            if let Some(last) = result.last_mut() {
                last.cut()
            }
            break;
        };
        remaining = rest;
        result.push(Row { index: i, fields });
        if query.question.is_some() {
            break;
        }
    }
    Ok(result)
}
pub(super) struct Reach {
    pub frame: Frame,
    pub visible: Option<Frame>,
    pub clipped_by: Option<(usize, bool)>,
}

pub(super) fn drawn_reach(
    screen: &Screen<'_>,
    i: usize,
    drawn: impl Fn(usize) -> Frame,
    mut clipped: impl FnMut(Option<usize>),
) -> Reach {
    let frame = drawn(i);
    let bounds = bounds(screen);
    let mut visible = shared(frame, bounds);
    let mut clipped_by = None;
    if !contains(bounds, frame) {
        clipped(None);
    }
    for parent in screen.ancestors(i).skip(1) {
        let scroll = screen.viewport.scrollable(parent);
        if !scroll && !screen.flag(parent, PropKey::Clip) {
            continue;
        }
        let clip = drawn(parent);
        visible = visible.and_then(|v| shared(v, clip));
        if !contains(clip, frame) {
            clipped(Some(parent));
            if clipped_by.is_none() && shared(frame, clip).is_none() {
                clipped_by = Some((parent, scroll));
            }
        }
    }
    Reach {
        frame,
        visible,
        clipped_by,
    }
}

fn meets(start: f64, length: f64, limit: f64) -> bool {
    start == 0. || start < limit && start + length > 0.
}
fn contains(outer: Frame, inner: Frame) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}
fn shared(a: Frame, b: Frame) -> Option<Frame> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let width = (a.x + a.width).min(b.x + b.width) - x;
    let height = (a.y + a.height).min(b.y + b.height) - y;
    (width > 0. && height > 0.).then_some(Frame {
        x,
        y,
        width,
        height,
    })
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

fn target(
    screen: &mut Screen<'_>,
    rows: &[Row],
    request: &Value,
    key: &str,
) -> Result<usize, String> {
    let path = request
        .string(key)
        .filter(|s| s.starts_with("@0"))
        .ok_or_else(|| format!("missing {key}"))?;
    let row = rows
        .iter()
        .find(|r| r.fields.string("path") == Some(path))
        .ok_or_else(|| format!("stale element {path}"))?;
    let id = string(screen, row.index, PropKey::Id);
    if let Some(reason) = screen.hidden_reason(row.index, &id, false, None) {
        return Err(reason);
    }
    if !row.fields.field("visible").is_truthy() {
        return Err("it is hidden".into());
    }
    if screen
        .ancestors(row.index)
        .any(|i| screen.flag(i, PropKey::Disabled))
    {
        return Err("disabled".into());
    }
    if screen
        .ancestors(row.index)
        .any(|i| screen.flag(i, PropKey::Busy))
    {
        return Err("busy".into());
    }
    if !screen
        .drive_hit(row.index)
        .is_some_and(|hit| screen.ancestors(hit).any(|ancestor| ancestor == row.index))
    {
        return Err("covered by another element".into());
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
    input: impl BufRead,
    output: impl Write,
) -> Result<(), String> {
    serve_desktop(file, env, case, Desktop::default(), input, output)
}

#[derive(Default)]
pub(crate) struct Desktop<'a> {
    scale: Option<f64>,
    theme: Option<&'a str>,
    output: Option<PathBuf>,
    paint: Option<&'a shot::Paint<'a>>,
}

impl<'a> Desktop<'a> {
    pub(crate) fn new(
        file: &Path,
        parsed: &Arguments<'a>,
        setup: &Configured,
        paint: Option<&'a shot::Paint<'a>>,
    ) -> Result<Self, String> {
        let output = if let Some(destination) = parsed.values.get("--out") {
            let path = shot::output_path(destination)?;
            let mut protected = shot::protected_inputs(Some(file), parsed, setup);
            for key in ["--strings", "--theme", "--icons"] {
                if let Some(input) = parsed.values.get(key)
                    && let Ok(input) = Path::new(input).canonicalize()
                {
                    protected.push(input);
                }
            }
            shot::check_output(&path, &protected)?;
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                return Err("--out requires a PNG path".into());
            }
            Some(path)
        } else {
            None
        };
        Ok(Self {
            scale: scale(parsed)?,
            theme: parsed.values.get("--theme").copied(),
            output,
            paint,
        })
    }

    fn finish(&self, screen: &mut Screen<'_>) -> Result<(), String> {
        let Some(path) = &self.output else {
            return Ok(());
        };
        let png = if let Some(paint) = self.paint {
            let (_, image) = shot::rasterize_screen(screen, 1., None, paint)?;
            shot::encode_picture(&image).ok_or("could not encode screenshot PNG")?
        } else {
            shot::capture_screen(screen, 1., None)
                .map_err(|error| match error {
                    shot::CaptureError::EmptyArea => "empty screenshot".to_string(),
                    shot::CaptureError::Failed(message) => message,
                })?
                .2
        };
        shot::write_png(path, &png)
    }
}

pub(crate) fn serve_desktop(
    file: &Path,
    env: &Environment,
    case: &str,
    desktop: Desktop<'_>,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<(), String> {
    let setup = read(&mut input)?
        .and_then(|s| s.as_record().cloned())
        .unwrap_or_else(Record::empty);
    let Desktop { scale, theme, .. } = desktop;
    open(file, env, case, setup, scale, theme, |screen, scenario| {
        let missing = missing(screen, scenario);
        let mut previous = state(screen)?;
        let mut calls = screen.calls.len();
        let mut events = screen.events.len();
        let mut count: usize = 0;
        loop {
            screen.advance(0.)?;
            let mut frames = Vec::with_capacity(count);
            for _ in 0..count {
                screen.advance(1000. / 60.)?;
                let content = record::snapshot_content(screen)?;
                frames.push(object([
                    ("visible", Value::Record(Record::empty())),
                    ("content", Value::Int(content)),
                ]));
            }
            count = 0;
            let rows = rows(screen)?;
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
                ("frames", Value::list(frames)),
                ("sample", Value::Record(Record::empty())),
                (
                    "findings",
                    Value::list(
                        validation::validate(screen, &rows, bounds(screen))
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
                return desktop.finish(screen);
            };
            previous = current;
            calls = screen.calls.len();
            events = screen.events.len();
            if step.string("action") == Some("sample")
                && let Value::Int(n) = step.field("value")
                && (1..=120).contains(n)
            {
                count = *n as usize;
                continue;
            }
            dispatch(screen, &rows, &step)?
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_value_scrubs_lists_and_records_recursively() {
        let secrets = vec!["hunter2".to_owned(), "a\u{0301}b".to_owned()];
        let input = Value::Record(Record::from_pairs([
            ("safe".into(), Value::string("visible")),
            ("exact".into(), Value::string("a\u{0301}b")),
            ("short_inside".into(), Value::string("keep a\u{0301}b here")),
            ("count".into(), Value::Int(42)),
            (
                "items".into(),
                Value::list(vec![
                    Value::string("ok"),
                    Value::string("my hunter2 token"),
                    Value::Record(Record::from_pairs([
                        ("nested".into(), Value::string("hunter2")),
                    ])),
                ]),
            ),
        ]));
        let redacted = redact_value(&secrets, input);
        let record = redacted.as_record().unwrap();
        assert_eq!(record.get("safe").and_then(Value::as_str), Some("visible"));
        assert_eq!(
            record.get("exact").and_then(Value::as_str),
            Some("<redacted>")
        );
        assert_eq!(
            record.get("short_inside").and_then(Value::as_str),
            Some("keep a\u{0301}b here")
        );
        assert_eq!(record.get("count"), Some(&Value::Int(42)));
        let items = record.get("items").and_then(Value::as_list).unwrap();
        assert_eq!(items[0].as_str(), Some("ok"));
        assert_eq!(items[1].as_str(), Some("<redacted>"));
        assert_eq!(
            items[2].as_record().unwrap().get("nested").and_then(Value::as_str),
            Some("<redacted>")
        );
    }
}
