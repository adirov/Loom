use crate::{Record, Value, files, fixture, json, protocol::Fields};
use loom_compiler::{Document, Lexer, Parser, TokenKind, libraries::Libraries, syntax::Expr};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Debug, Default)]
pub struct Scenario {
    pub state: BTreeMap<String, Value>,
    pub update: BTreeMap<String, Value>,
    pub libraries: BTreeMap<String, Value>,
    pub strings: BTreeMap<String, Value>,
    pub actions: Vec<Value>,
    pub theme: Option<String>,
    pub direction: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

fn merge(old: &mut Value, new: &Value) {
    if let (Value::Record(a), Value::Record(b)) = (&mut *old, new) {
        for (key, value) in b.iter() {
            let mut target = a.get(key).cloned().unwrap_or_default();
            merge(&mut target, value);
            a.set(key, target)
        }
    } else {
        *old = new.clone()
    }
}

fn merge_slots(fields: &mut BTreeMap<String, Value>, additions: &Record) {
    let mut inherited = BTreeMap::new();
    if !fields.is_empty()
        && (fields.keys().any(|name| !name.is_ascii())
            || additions.iter().any(|(name, _)| !name.is_ascii()))
    {
        for name in fields.keys() {
            inherited.insert(loom_strings::canonical(name).into_owned(), name.clone());
        }
    }
    for (name, value) in additions.iter() {
        let key = inherited
            .remove(loom_strings::canonical(name).as_ref())
            .unwrap_or_else(|| name.to_string());
        merge(fields.entry(key).or_default(), value)
    }
}

fn action(v: &Value) -> Result<(), String> {
    let options = || {
        let mut names = fixture::COMMANDS[1..].to_vec();
        names.sort();
        names.join(", ")
    };
    let Some((key, value)) = v
        .as_record()
        .filter(|r| r.len() == 1)
        .and_then(|r| r.iter().next())
    else {
        return Err(format!(
            r#"each scenario action is one command, such as {{"tap": "id"}}, {{"key": "down"}} or {{"handle": {{"name": "move", "args": [2, 5]}}}}; actions: {}"#,
            options()
        ));
    };
    let key = key.as_ref();
    if !fixture::COMMANDS[1..].contains(&key) {
        return Err(format!(
            "unknown scenario action {key}; actions: {}",
            options()
        ));
    }
    let valid = match key {
        "set" => value.as_record().is_some(),
        "handle" => {
            value.as_str().is_some()
                || value.string("name").is_some()
                    && value.as_record().is_some_and(|r| {
                        r.iter().all(|(k, _)| matches!(k.as_ref(), "name" | "args"))
                    })
                    && (!value.contains("args") || value.field("args").as_list().is_some())
        }
        "tap" | "focus" | "key" | "menu" => value.as_str().is_some(),
        "type" | "swipe" | "select" | "move" => value.as_list().is_some_and(|a| a.len() == 2),
        "scroll" | "advance" => {
            value.as_double().is_some()
                || value
                    .as_list()
                    .and_then(|a| a.first())
                    .and_then(Value::as_double)
                    .is_some()
        }
        "expect" => {
            if let Some(source) = value.as_str() {
                expression(source)?;
            }
            true
        }
        _ => true,
    };
    if valid {
        return Ok(());
    }
    let form = match key {
        "set" => r#"{"set": {"slot": value}}"#.into(),
        "handle" => r#"{"handle": "name"} or {"handle": {"name": "name", "args": […]}}"#.into(),
        "type" => r#"{"type": ["id", "text"]}"#.into(),
        "swipe" => r#"{"swipe": ["row-id", "option-id"]}"#.into(),
        "select" => r#"{"select": ["id", 1]}"#.into(),
        "move" => r#"{"move": ["row-id", 2]}"#.into(),
        "scroll" => r#"{"scroll": 180}"#.into(),
        "advance" => r#"{"advance": 25}"#.into(),
        _ => format!(r#"{{"{key}": "id"}}"#),
    };
    Err(format!(
        "scenario action {key} has the wrong form; write {form}"
    ))
}

pub fn expression(source: &str) -> Result<Expr, String> {
    let tokens = Lexer::new(source, 0, 1)
        .tokens()
        .map_err(|e| e.to_string())?;
    let places: Vec<_> = tokens
        .iter()
        .take_while(|token| token.kind != TokenKind::Eof)
        .map(|token| token.loc)
        .collect();
    let mut parser = Parser::new(tokens, false);
    let expr = parser.expr().map_err(|e| e.to_string())?;
    if let Some(at) = places.get(parser.place()) {
        return Err(format!(
            "{}:{}: unexpected token after test expression",
            at.line, at.column
        ));
    }
    Ok(expr)
}

fn response(name: &str, v: &Value, sequence: bool) -> Result<(), String> {
    let Some(fields) = v.as_record() else {
        return Ok(());
    };
    if let Some(items) = fields.get("sequence") {
        let replies = items
            .as_list()
            .filter(|_| sequence && fields.len() == 1)
            .ok_or_else(|| format!("{name}: sequence must be a list of responses"))?;
        for reply in replies {
            response(name, reply, false)?
        }
        return Ok(());
    }
    let delay = |item: &Value| {
        if item.contains("delayMs")
            && !item
                .field("delayMs")
                .as_double()
                .is_some_and(|d| (0.0..=3600000.).contains(&d))
        {
            return Err(format!("{name}: delayMs is out of range"));
        }
        Ok(())
    };
    delay(v)?;
    for key in ["reply", "replies", "publish"] {
        let Some(items) = fields.get(key) else {
            continue;
        };
        let items = if key == "reply" {
            std::slice::from_ref(items)
        } else {
            items
                .as_list()
                .ok_or_else(|| format!("{name}: {key} must be a list of records"))?
        };
        if items.iter().any(|v| v.as_record().is_none()) {
            return Err(format!("{name}: {key} must be records"));
        }
        for item in items {
            if key == "publish" {
                if !item.contains("value") {
                    return Err(format!("{name}: publication requires a value"));
                }
            } else {
                if item.string("handler").is_none_or(str::is_empty) {
                    return Err(format!("{name}: reply requires a handler"));
                }
                if item.contains("args") && item.field("args").as_list().is_none() {
                    return Err(format!("{name}: reply args must be a list"));
                }
            }
            delay(item)?
        }
    }
    Ok(())
}

pub(crate) fn state_slot(doc: &Document, name: &str) -> Option<usize> {
    doc.state
        .iter()
        .position(|slot| loom_strings::equal(&slot.name, name))
}

impl Scenario {
    pub fn validate(&self, doc: &Document, registry: &Libraries) -> Result<(), String> {
        if let Some(slot) = self
            .state
            .keys()
            .chain(self.update.keys())
            .filter(|name| state_slot(doc, name).is_none())
            .min()
        {
            return Err(format!("unknown scenario state slot {slot}"));
        }
        for item in &self.actions {
            action(item)?
        }
        for (name, v) in &self.libraries {
            if registry.function(name).is_none() {
                return Err(format!("unknown mocked library function {name}"));
            }
            response(name, v, true)?
        }
        Ok(())
    }
    pub(crate) fn apply(&mut self, input: &Record) -> Result<(), String> {
        for (k, _) in input.iter() {
            if !matches!(
                k.as_ref(),
                "state"
                    | "update"
                    | "libraries"
                    | "strings"
                    | "actions"
                    | "theme"
                    | "direction"
                    | "width"
                    | "height"
            ) {
                return Err(format!("unknown scenario field {k}"));
            }
        }
        for (key, fields) in [
            ("state", &mut self.state),
            ("update", &mut self.update),
            ("libraries", &mut self.libraries),
            ("strings", &mut self.strings),
        ] {
            let Some(value) = input.get(key) else {
                continue;
            };
            let additions = value
                .as_record()
                .ok_or_else(|| format!("{key} must be a record"))?;
            if matches!(key, "state" | "update") {
                merge_slots(fields, additions)
            } else {
                for (name, v) in additions.iter() {
                    fields.insert(name.to_string(), v.clone());
                }
            }
        }
        if self.strings.values().any(|v| v.as_str().is_none()) {
            return Err("strings must contain strings".into());
        }
        if let Some(v) = input.get("actions") {
            self.actions = v.as_list().ok_or("actions must be a list")?.to_vec()
        }
        for (key, slot, options) in [
            ("theme", &mut self.theme, ["light", "dark"]),
            ("direction", &mut self.direction, ["ltr", "rtl"]),
        ] {
            if let Some(v) = input.get(key) {
                *slot = Some(
                    v.as_str()
                        .filter(|s| options.contains(s))
                        .ok_or_else(|| format!("{key} must be {} or {}", options[0], options[1]))?
                        .into(),
                )
            }
        }
        for (key, slot) in [("width", &mut self.width), ("height", &mut self.height)] {
            if let Some(v) = input.get(key) {
                *slot = Some(
                    v.as_double()
                        .filter(|x| (1.0..=2048.).contains(x))
                        .ok_or_else(|| format!("{key} must be between 1 and 2048"))?,
                )
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Scenarios(BTreeMap<String, Scenario>);

impl Scenarios {
    fn build(input: &Record, mut variants: BTreeMap<String, Record>) -> Result<Self, String> {
        let mut base = Scenario::default();
        base.apply(input)?;
        if let Some(v) = variants.remove("default") {
            base.apply(&v)?
        }
        let mut out = BTreeMap::new();
        for (name, v) in variants {
            let mut s = base.clone();
            s.apply(&v)?;
            out.insert(name, s);
        }
        out.insert("default".into(), base);
        Ok(Self(out))
    }
    pub fn load(screen: &Path) -> Result<Self, String> {
        let json = screen.with_extension("mock.json");
        let loom = screen.with_extension("mock.loom");
        if json.exists() && loom.exists() {
            return Err(format!(
                "use one mock file for {}",
                screen.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        if json.exists() {
            files::bytes(&json, 2 << 20, true)
                .and_then(|b| Self::json(&b))
                .map_err(|e| format!("{}: {e}", json.display()))
        } else if loom.exists() {
            fs::read_to_string(&loom)
                .map_err(|e| e.to_string())
                .and_then(|s| Self::loom(s.trim_start_matches('\u{feff}')))
                .map_err(|e| format!("{}: {e}", loom.display()))
        } else {
            Self::build(&Record::empty(), BTreeMap::new())
        }
    }
    pub fn json(bytes: &[u8]) -> Result<Self, String> {
        let Value::Record(mut base) = json::read(bytes, 65536, 24, false).ok_or("Invalid JSON")?
        else {
            return Err("expected a scenario object".into());
        };
        let mut variants = BTreeMap::new();
        if let Some(v) = base.get("scenarios") {
            let error = "scenarios must be named objects";
            for (name, fields) in v.as_record().ok_or(error)?.iter() {
                variants.insert(name.to_string(), fields.as_record().ok_or(error)?.clone());
            }
            base.remove("scenarios")
        }
        Self::build(&base, variants)
    }
    pub fn loom(source: &str) -> Result<Self, String> {
        let mut variants = BTreeMap::new();
        for block in fixture::parse(source, "scenario").map_err(|e| e.to_string())? {
            let mut fields = Record::empty();
            let mut libraries = Record::empty();
            for step in block.steps {
                let line = step.line;
                let mut args = step
                    .arguments
                    .iter()
                    .map(|(k, v)| Ok((k, constant(v)?)))
                    .collect::<Result<Vec<_>, String>>()?;
                match step.name.as_str() {
                    "state" | "update" | "strings" => {
                        let additions = if args.len() == 1
                            && args[0].0.is_none()
                            && args[0].1.as_record().is_some()
                        {
                            args[0].1.as_record().unwrap().clone()
                        } else if !args.is_empty() && args.iter().all(|(k, _)| k.is_some()) {
                            Record::from_pairs(
                                args.into_iter()
                                    .map(|(k, v)| (k.as_deref().unwrap().into(), v)),
                            )
                        } else {
                            return Err(format!(
                                "line {line}: expected named arguments or a record"
                            ));
                        };
                        let previous = fields.get(&step.name).and_then(Value::as_record);
                        let added = previous
                            .map_or_else(|| additions.clone(), |old| old.merging(&additions));
                        fields.set(&step.name, Value::Record(added))
                    }
                    "library" => {
                        if args.len() != 2 || args[0].1.as_str().is_none() {
                            return Err(format!(
                                "line {line}: expected a library name and response"
                            ));
                        }
                        let value = args.pop().unwrap().1;
                        libraries.set(args[0].1.as_str().unwrap(), value)
                    }
                    _ => {
                        if args.len() != 1 {
                            return Err(format!("line {line}: expected one argument"));
                        }
                        fields.set(&step.name, args.pop().unwrap().1)
                    }
                }
            }
            if !libraries.is_empty() {
                fields.set("libraries", Value::Record(libraries))
            }
            variants.insert(block.name, fields);
        }
        Self::build(&Record::empty(), variants)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once("default").chain(
            self.0
                .keys()
                .map(String::as_str)
                .filter(|&s| s != "default"),
        )
    }
    pub fn resolve(&self, name: &str) -> Result<&Scenario, String> {
        let scenario = self.0.get(name).or_else(|| {
            self.0
                .iter()
                .find_map(|(key, value)| loom_strings::equal(key, name).then_some(value))
        });
        scenario.ok_or_else(|| {
            format!(
                "unknown scenario {name}. Available: {}",
                self.names().collect::<Vec<_>>().join(", ")
            )
        })
    }
    pub fn validate(&self, doc: &Document, libraries: &Libraries) -> Result<(), String> {
        for name in self.names() {
            self.0[name]
                .validate(doc, libraries)
                .map_err(|e| format!("{name}: {e}"))?
        }
        Ok(())
    }
}

fn constant(expr: &Expr) -> Result<Value, String> {
    use crate::runner::expression::{Constant, evaluate};
    evaluate(expr, &Constant)
}
