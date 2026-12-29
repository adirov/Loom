use super::{
    Screen, Value, chosen,
    font::Font,
    inspected_rows, is_transparent, kind_of, name_of, string,
    validation::{channels, measured},
};
use crate::{
    Record,
    arguments::{Arguments, OPTIONS},
    protocol::{Fields, object, printed},
    runner::Fonts,
};
use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    display::{Ink, Theme},
    layout::box_model::Insets,
};

const LIMIT: usize = 5000;
pub const TOKENS: i64 = 8000;

#[derive(Clone, Copy, Default)]
pub struct Query<'a> {
    pub limit: usize,
    pub budget: usize,
    pub element: Option<&'a str>,
    pub question: Option<&'a str>,
    pub detailed: bool,
}

impl<'a> Query<'a> {
    pub fn new(element: Option<&'a str>, question: Option<&'a str>, tokens: i64) -> Self {
        Self {
            limit: LIMIT,
            budget: tokens.clamp(256, 64000) as usize * 3,
            element,
            question,
            detailed: true,
        }
    }
    pub fn topics(&self) -> Topics {
        let words = self.question.unwrap_or_default().to_lowercase();
        let asks = |names: &[&str]| names.iter().any(|name| words.contains(name));
        let color = asks(&["color", "colour"]);
        let text = asks(&["truncat", "clip"]);
        let position = asks(&["here", "position", "size"]);
        Topics {
            all: !color && !text && !position,
            color,
            text,
            position,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Topics {
    pub all: bool,
    color: bool,
    text: bool,
    position: bool,
}

fn axis(fixed: f64, limit: f64) -> String {
    match (fixed, limit) {
        (n, _) if n.is_finite() => format!("fixed {n:?}"),
        (n, _) if !n.is_nan() => "fill".into(),
        (_, n) if n.is_finite() => format!("max {n:?}"),
        (_, n) if !n.is_nan() => "fill".into(),
        _ => "content".into(),
    }
}
fn padding(insets: Insets) -> Option<Value> {
    (insets != Insets::default()).then(|| {
        let sides = [insets.top, insets.leading, insets.bottom, insets.trailing];
        Value::list(sides.map(Value::Double).to_vec())
    })
}
fn set(fields: &mut Record, name: &str, value: Option<Value>) {
    if let Some(value) = value {
        fields.set(name, value)
    }
}
fn number(value: f64, usual: f64) -> Option<Value> {
    (value != usual && !value.is_nan()).then_some(Value::Double(value))
}

struct Facts<'a, 'b> {
    screen: &'a Screen<'b>,
    index: usize,
    kind: NodeKind,
}

impl Facts<'_, '_> {
    fn word(&self, index: usize, key: PropKey) -> Option<Value> {
        let value = self.screen.property(index, key)?;
        value.as_str().is_some().then_some(value)
    }
    fn number(&self, key: PropKey, usual: f64) -> Option<Value> {
        let value = self.screen.property(self.index, key)?.as_double()?;
        number(if value.is_finite() { value } else { usual }, usual)
    }
    fn containers(&self, limit: usize) -> (Option<String>, Vec<Value>) {
        let page = &self.screen.viewport.page;
        let mut nearest = None;
        let mut found = vec![];
        for parent in self.screen.ancestors(self.index).skip(1) {
            if found.len() == limit {
                break;
            }
            let Some((kind, element)) = kind_of(self.screen, parent).zip(page.element(parent))
            else {
                break;
            };
            if is_transparent(kind) {
                continue;
            }
            let name = name_of(self.screen, parent);
            let node = page.layout.tree.n(element);
            let style = page.layout.tree.style(element);
            let mut fields = Record::empty();
            fields.set("parent", Value::string(&name));
            fields.set("kind", Value::string(kind.name()));
            let size = [node.frame.width, node.frame.height];
            fields.set("size", Value::list(size.map(Value::Double).to_vec()));
            set(&mut fields, "spacing", number(style.spacing, f64::NAN));
            set(&mut fields, "align", self.word(parent, PropKey::Align));
            set(&mut fields, "padding", padding(style.padding));
            if !style.width.is_nan() || !style.height.is_nan() {
                let frame = [
                    axis(style.width, style.max_width),
                    axis(style.height, style.max_height),
                ];
                fields.set(
                    "frame",
                    Value::list(frame.map(|s| Value::string(&s)).to_vec()),
                );
            }
            nearest.get_or_insert(name);
            found.push(Value::Record(fields));
        }
        (nearest, found)
    }
    fn layout(&self, containers: Vec<Value>) -> Option<(String, String, Value)> {
        let tree = &self.screen.viewport.page.layout.tree;
        let style = tree.style(self.screen.viewport.page.element(self.index)?);
        let width = axis(style.width, style.max_width);
        let height = axis(style.height, style.max_height);
        let mut fields = Record::empty();
        fields.set("width", Value::string(&width));
        fields.set("height", Value::string(&height));
        if style.grow > 0. {
            fields.set("grow", Value::Double(style.grow))
        }
        set(&mut fields, "padding", padding(style.padding));
        set(&mut fields, "spacing", number(style.spacing, f64::NAN));
        set(&mut fields, "align", self.word(self.index, PropKey::Align));
        let own = self.word(self.index, PropKey::AlignSelf);
        set(&mut fields, "alignSelf", own);
        if !containers.is_empty() {
            fields.set("containers", Value::list(containers))
        }
        Some((width, height, Value::Record(fields)))
    }
    fn colors(&self, style: &mut Record) -> Option<Vec<String>> {
        let page = &self.screen.viewport.page;
        let own = self.index;
        let paint = page.paint(page.element(own)?);
        let (owner, foreground) = super::foreground(self.screen, own);
        let mut sources = vec![];
        for (name, key, ink, index) in [
            ("foreground", PropKey::Foreground, foreground, owner),
            ("background", PropKey::Background, paint.background, own),
            ("tint", PropKey::Tint, paint.tint, own),
            ("borderColor", PropKey::BorderColor, paint.border_ink, own),
        ] {
            let color = string(self.screen, index, key);
            let source = if ink == Ink::NONE {
                (key == PropKey::Foreground && self.kind == NodeKind::Text).then_some("text")
            } else {
                Some(&*color)
            };
            let Some(source) = source.and_then(Theme::color_source) else {
                continue;
            };
            let [r, g, b, a] = channels(page.theme.color(ink, "text"));
            style.set(
                name,
                Value::string(&format!("#{r:02X}{g:02X}{b:02X}{a:02X}")),
            );
            style.set(&format!("{name}From"), Value::string(&source));
            sources.push(format!("{name} from {source}"));
        }
        Some(sources)
    }
}

pub fn describe(screen: &Screen<'_>, index: usize, query: &Query<'_>, fields: &mut Record) {
    let topics = query.topics();
    let Some(kind) = kind_of(screen, index) else {
        return;
    };
    let facts = Facts {
        screen,
        index,
        kind,
    };
    let node = screen.runtime.instances()[index].node.0 as usize;
    if let Some(site) = screen.sites.get(node).filter(|s| !s.components.is_empty()) {
        fields.set("components", Value::list(site.components.clone()))
    }
    if topics.all {
        if screen.is_active(index) {
            fields.set("focused", Value::Bool(true))
        }
        if screen
            .prop(index, PropKey::OnHover)
            .is_some_and(|prop| prop.action.is_some())
        {
            fields.set("hoverable", Value::Bool(true))
        }
    }
    let deep = topics.position || topics.text;
    let (nearest, containers) = facts.containers(if deep { 8 } else { 1 });
    let layout = facts.layout(containers);
    let mut style = Record::empty();
    let mut sources = vec![];
    if topics.all || topics.color {
        sources = facts.colors(&mut style).unwrap_or_default();
        for (name, key, usual) in [
            ("borderWidth", PropKey::BorderWidth, 0.),
            ("opacity", PropKey::Opacity, 1.),
            ("cornerRadius", PropKey::CornerRadius, 0.),
        ] {
            set(&mut style, name, facts.number(key, usual))
        }
    }
    let mut truncated = false;
    if !topics.color
        && kind == NodeKind::Text
        && let Some(text) = measured(screen, index)
    {
        let font = Font::of(screen, index);
        let size = format!("{} {:?}", font.name(), font.size);
        style.set("font", Value::string(&size));
        style.set("fontFrom", Value::string(font.source()));
        truncated = text.truncated;
        let measurement = [
            ("fullWidth", Value::Double(text.full)),
            ("availableWidth", Value::Double(text.available)),
            ("lines", Value::Int(text.limit as i64)),
            ("truncated", Value::Bool(truncated)),
        ];
        fields.set("measurement", object(measurement))
    }
    if let Some((width, height, layout)) = layout {
        if query.question.is_some_and(|question| !question.is_empty()) {
            let clips = fields.get("clippedBy").and_then(Value::as_list);
            let why = if topics.text && truncated {
                "Text exceeds the available width at the configured line limit.".into()
            } else if topics.text {
                clips.map_or("No clipping or truncation detected.".into(), |clips| {
                    let names: Vec<_> = clips.iter().filter_map(Value::as_str).collect();
                    format!("Clipped by {}", names.join(", "))
                })
            } else if topics.color {
                sources.join(", ")
            } else if topics.position {
                let parent = nearest.as_deref().unwrap_or("viewport");
                format!("{width} × {height} in {parent}")
            } else {
                String::new()
            };
            if !topics.all {
                fields.set("why", Value::string(&why))
            }
        }
        if !topics.color {
            fields.set("layout", layout)
        }
    }
    if style.len() > 0 {
        fields.set("style", Value::Record(style))
    }
}

fn outline(rows: &[Value]) -> String {
    let line = |row: &Value| {
        let depth = row.integer("depth").unwrap_or_default().max(0) as usize;
        let mut line = "  ".repeat(depth) + row.string("kind").unwrap_or("?");
        if let Some(id) = row.string("id") {
            line += &format!(" #{id}")
        }
        if let Some([x, y, width, height]) = row.field("frame").as_list() {
            let [x, y, width, height] = [x, y, width, height].map(Value::text);
            line += &format!(" ({x}, {y}, {width}×{height})")
        }
        if let Some(text) = row.string("text") {
            line += &format!(" \"{text}\"")
        }
        if row.field("tappable").is_truthy() {
            line += " tappable"
        }
        line
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The rows of `loomc tree` for a tool call: the same list the command prints, not rendered to text.
pub fn tool(
    file: &std::path::Path,
    env: &super::Environment,
    query: Query<'_>,
    width: Option<f64>,
) -> Result<Value, String> {
    inspect(file, env, query, width).map_err(String::from)
}

pub(crate) fn inspect(
    file: &std::path::Path,
    env: &super::Environment,
    query: Query<'_>,
    width: Option<f64>,
) -> Result<Value, super::InspectionError> {
    let rows = super::chosen_at(file, env, width, "default", |screen| {
        inspected_rows(screen, &query)
    })?;
    if let Some(element) = query.element
        && rows.is_empty()
    {
        return Err(format!("No element {element} within the budget").into());
    }
    Ok(Value::list(rows.into_iter().map(|row| row.fields).collect()))
}

pub fn command(args: &[String], fonts: Fonts) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend([
        "--element",
        "--question",
        "--tokens",
        "--width",
        "--scenario",
    ]);
    let parsed = Arguments::parse("tree", args, &options, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("tree", 1..=1)?;
    let file = crate::files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let value = |name: &str| parsed.values.get(name).copied();
    let tokens = value("--tokens").map(str::parse::<i64>).transpose();
    let tokens = tokens.map_err(|_| "--tokens takes an integer")?;
    let element = value("--element");
    let question = value("--question");
    let query = Query::new(element, question, tokens.unwrap_or(TOKENS));
    let list = |screen: &mut Screen<'_>| inspected_rows(screen, &query);
    let rows = chosen(&file, &configured.env, &parsed, list)?;
    if let Some(element) = element
        && rows.is_empty()
    {
        return Err(format!("No element {element} within the budget"));
    }
    let rows: Vec<_> = rows.into_iter().map(|row| row.fields).collect();
    Ok(if parsed.json {
        printed(&object([
            ("elements", Value::list(rows)),
            ("ok", Value::Bool(true)),
        ]))
    } else if question.is_some() {
        printed(&Value::list(rows))
    } else {
        outline(&rows)
    })
}
