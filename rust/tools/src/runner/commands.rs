use super::{
    expression::{self, Resolver, evaluate},
    screen::Screen,
    values::with_inputs,
};
use crate::{
    Value,
    fixture::{self, Step},
    protocol::Fields,
    scenario,
};
use loom_compiler::{NodeKind, PropKey, syntax::Expr};
use loom_runtime::session::Event;
use std::collections::BTreeMap;

pub(super) struct Args<'a> {
    name: &'a str,
    pos: Vec<Value>,
    named: BTreeMap<String, Value>,
}
impl<'a> Args<'a> {
    pub fn read(step: &'a Step, resolver: &impl Resolver) -> Result<Self, String> {
        let mut args = Self::new(&step.name);
        for (k, e) in &step.arguments {
            let value = evaluate(e, resolver)?;
            if let Some(k) = k {
                args.named.insert(k.clone(), value);
            } else {
                args.pos.push(value)
            }
        }
        Ok(args)
    }
    fn new(name: &'a str) -> Self {
        Self {
            name,
            pos: vec![],
            named: BTreeMap::new(),
        }
    }
    pub fn validate(&self, count: usize, labels: &[&str]) -> Result<(), String> {
        if self.pos.len() == count && self.named.keys().all(|k| labels.contains(&k.as_str())) {
            return Ok(());
        }
        let extra = if labels.is_empty() {
            String::new()
        } else {
            let mut names = labels.to_vec();
            names.sort();
            format!(" and optional {}", names.join(", "))
        };
        Err(format!(
            "{} expects {count} positional arguments{extra}",
            self.name
        ))
    }
    pub fn string(&self, i: usize) -> Result<&str, String> {
        self.pos
            .get(i)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{} argument {} must be a string", self.name, i + 1))
    }
    fn number(&self, i: usize) -> Result<f64, String> {
        self.pos
            .get(i)
            .and_then(Value::as_finite_double)
            .ok_or_else(|| format!("{} argument {} must be a finite number", self.name, i + 1))
    }
    fn arguments(&self) -> Result<Option<&[Value]>, String> {
        self.named
            .get("args")
            .map(|v| v.as_list().ok_or_else(|| "args must be a list".to_owned()))
            .transpose()
    }
}

fn same_arguments(expected: &[Value], actual: &[Value]) -> bool {
    expected.len() == actual.len()
        && expected.iter().zip(actual).all(|(a, b)| {
            std::mem::discriminant(a) == std::mem::discriminant(b) && loom_compiler::vm::equal(a, b)
        })
}

impl Screen<'_> {
    fn expect(&mut self, e: &Expr) -> Result<(), String> {
        let resolver = super::screen::ScreenResolver(std::cell::RefCell::new(&mut *self));
        let value = evaluate(e, &resolver)?;
        if value.is_truthy() {
            return self.settle();
        }
        let message = expression::failure(e, &resolver)
            .unwrap_or_else(|_| format!("{} is {}", expression::source(e), value.text()));
        Err(format!("expectation failed: {message}"))
    }
    pub fn command(&mut self, step: &Step) -> Result<(), String> {
        if step.name == "expect"
            && let [(None, e)] = step.arguments.as_slice()
        {
            return self.expect(e);
        }
        let args = Args::read(step, &super::screen::ScreenResolver(std::cell::RefCell::new(&mut *self)))?;
        self.execute(args)
    }
    pub fn action(&mut self, v: &Value) -> Result<(), String> {
        let Some((name, value)) = v
            .as_record()
            .filter(|r| r.len() == 1)
            .and_then(|r| r.iter().next())
        else {
            return Err("each scenario action must contain one command".into());
        };
        let mut args = Args::new(name);
        match (&**name, value) {
            ("expect", Value::String(s)) => return self.expect(&scenario::expression(s)?),
            ("set", Value::Record(fields)) => {
                args.named = fields
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect()
            }
            ("handle", Value::Record(fields)) => {
                let Some(handler) = fields.get("name").filter(|_| {
                    fields
                        .iter()
                        .all(|(k, _)| matches!(k.as_ref(), "name" | "args"))
                }) else {
                    return Err(
                        "a handle action is {\"handle\": \"name\"} or {\"handle\": {\"name\": \"name\", \"args\": […]}}"
                            .into(),
                    );
                };
                args.pos.push(handler.clone());
                if let Some(extra) = fields.get("args") {
                    args.named.insert("args".into(), extra.clone());
                }
            }
            (_, Value::List(items)) => args.pos = items.as_ref().clone(),
            _ => args.pos.push(value.clone()),
        }
        self.execute(args)
    }
    fn test_obstacle(
        &mut self,
        i: usize,
        id: &str,
        with_duplicates: bool,
    ) -> Result<Option<String>, String> {
        let reach = self.transformed_reach(i)?;
        Ok(self.hidden_reason(i, id, with_duplicates, reach))
    }
    pub(super) fn hidden_reason(
        &self,
        i: usize,
        id: &str,
        with_duplicates: bool,
        reach: Option<super::drive::Reach>,
    ) -> Option<String> {
        let (frame, visible) = match &reach {
            Some(reach) => (reach.frame, reach.visible.is_some()),
            None => self.viewport.bounds(i),
        };
        if visible && !self.ancestors(i).any(|j| self.hidden(j)) {
            return None;
        }
        let duplicates = if with_duplicates {
            self.duplicates(id)
        } else {
            String::new()
        };
        if let Some(ancestor) = self.ancestors(i).find(|&j| self.hidden(j)) {
            let who = if ancestor == i {
                "it".into()
            } else {
                let name = self
                    .property(ancestor, PropKey::Id)
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .filter(|s| !s.is_empty());
                format!(
                    "{} around it",
                    name.map(|s| format!("#{s}"))
                        .unwrap_or_else(|| "a view".into())
                )
            };
            return Some(format!(
                "{who} is hidden or fully transparent{duplicates}"
            ));
        }
        let whole = |v: f64| {
            if v.is_finite() {
                v.clamp(-1_000_000., 1_000_000.) as i64
            } else {
                0
            }
        };
        let place = format!(
            "x {}, y {}, {}×{}",
            whole(frame.x),
            whole(frame.y),
            whole(frame.width),
            whole(frame.height)
        );
        if !(frame.width > 0. && frame.height > 0.) {
            return Some(format!("it has no size ({place}){duplicates}"));
        }
        let (vw, vh) = (self.viewport.size.width, self.viewport.size.height);
        if !(vw > 0.
            && vh > 0.
            && frame.x < vw
            && frame.y < vh
            && frame.x + frame.width > 0.
            && frame.y + frame.height > 0.)
        {
            return Some(format!(
                "it is outside the {}×{} viewport ({place}); scroll to it with scroll(…) or set width and height in the mock file{duplicates}",
                whole(vw),
                whole(vh)
            ));
        }
        let clipped = match reach {
            Some(reach) => reach.clipped_by.map(|(i, scrolls)| (Some(i), scrolls)),
            None => self.viewport.clipping_ancestor(i),
        };
        if let Some((ancestor, scrolls)) = clipped {
            let name = ancestor
                .and_then(|j| self.property(j, PropKey::Id))
                .and_then(|v| v.as_str().map(str::to_owned))
                .filter(|s| !s.is_empty())
                .map(|s| format!("#{s}"))
                .unwrap_or_else(|| {
                    if scrolls {
                        "its scroll view".into()
                    } else {
                        "a clipping view around it".into()
                    }
                });
            return Some(format!(
                "it is clipped by {name} ({place}); scroll to it with scroll(…, id:){duplicates}"
            ));
        }
        Some(format!("it is not visible ({place}){duplicates}"))
    }
    fn existing(&self, id: &str, verb: &str) -> Result<usize, String> {
        self.index(id).ok_or_else(||format!("cannot {verb} #{id}: no element has this id. Rows of a lazy List exist only near the viewport; scroll(…) first"))
    }
    fn target(&self, i: usize, key: PropKey) -> Option<usize> {
        self.ancestors(i)
            .find(|j| self.prop(*j, key).is_some_and(|p| p.action.is_some()))
    }
    pub(super) fn activate(
        &mut self,
        i: usize,
        key: PropKey,
        values: &[Value],
    ) -> Result<(), String> {
        with_inputs(&values.iter().collect::<Vec<_>>(), |args| {
            self.step(&[Event::ActivateWith {
                instance: i as u32,
                property: key as u16,
                arguments: args,
            }])
        })
    }
    pub(super) fn enter(&mut self, i: usize, key: PropKey, value: Value) -> Result<bool, String> {
        let binding = self
            .prop(i, key)
            .and_then(|p| p.binding)
            .or_else(|| self.prop(i, PropKey::Binding).and_then(|p| p.binding));
        let change = self.prop(i, PropKey::OnChange).and_then(|p| p.action);
        if binding.is_none() && change.is_none() {
            return Ok(false);
        }
        with_inputs(&[&value], |args| {
            let mut events = Vec::new();
            if let Some(slot) = binding {
                events.push(Event::Set(slot, args[0]))
            }
            if change.is_some() {
                events.push(Event::ActivateWith {
                    instance: i as u32,
                    property: PropKey::OnChange as u16,
                    arguments: args,
                })
            }
            self.step(&events)
        })?;
        Ok(true)
    }

    pub(super) fn drive(
        &mut self,
        name: &str,
        target: Option<usize>,
        values: Vec<Value>,
    ) -> Result<(), String> {
        let mut args = Args::new(name);
        args.pos = values;
        self.dispatch(args, target)
    }
    fn execute(&mut self, args: Args<'_>) -> Result<(), String> {
        self.dispatch(args, None)
    }
    fn dispatch(&mut self, args: Args<'_>, target: Option<usize>) -> Result<(), String> {
        self.settled = false;
        let waits = args.name == "advance";
        self.perform(args, target)?;
        if waits || !self.settled {
            self.settle()?
        }
        Ok(())
    }
    fn perform(&mut self, args: Args<'_>, target: Option<usize>) -> Result<(), String> {
        match args.name {
            "set" => {
                args.validate(
                    0,
                    &args.named.keys().map(String::as_str).collect::<Vec<_>>(),
                )?;
                self.set(&args.named)
            }
            "advance" => {
                args.validate(1, &[])?;
                self.advance(args.number(0)?)
            }
            "handle" => {
                args.validate(1, &["args"])?;
                let name = args.string(0)?;
                let values = args.arguments()?.unwrap_or_default();
                let Some(handler) = self
                    .doc
                    .handlers
                    .iter()
                    .find(|h| loom_strings::equal(&h.name, name))
                else {
                    return Err(format!("unknown handler {name}"));
                };
                with_inputs(&values.iter().collect::<Vec<_>>(), |a| {
                    self.step(&[Event::Handler(&handler.name, a)])
                })
            }
            "expect" => {
                args.validate(1, &[])?;
                if args.pos[0].is_truthy() {
                    Ok(())
                } else {
                    Err(format!("expectation failed (got {})", args.pos[0].text()))
                }
            }
            "expectEvent" | "expectCall" => {
                args.validate(1, &["args", "count"])?;
                let name = args.string(0)?;
                let source = if args.name == "expectEvent" {
                    &self.events
                } else {
                    &self.calls
                };
                let values = args.arguments()?;
                let count = source
                    .iter()
                    .filter(|(n, v)| {
                        loom_strings::equal(n, name) && values.is_none_or(|a| same_arguments(a, v))
                    })
                    .count();
                let expected = match args.named.get("count") {
                    None => 1,
                    Some(Value::Int(n)) if *n >= 0 => *n,
                    _ => return Err("count must be a non-negative integer".into()),
                };
                if count as i64 != expected {
                    return Err(format!(
                        "{} {name}: expected {expected}, got {count}",
                        args.name
                    ));
                }
                Ok(())
            }
            "tap" | "menu" => {
                args.validate(1, &["x", "y"])?;
                let id = args.string(0)?;
                let menu = args.name == "menu";
                let verb = if menu { "open the menu of" } else { "tap" };
                let i = match target {
                    Some(i) => i,
                    None => self.existing(id, verb)?,
                };
                if !menu && self.runtime.instances()[i].kind == NodeKind::Segments as u8 {
                    return Err(format!(
                        "cannot tap #{id}: it is a Segments control, and a tap does not say which segment; use select(\"{id}\", index)"
                    ));
                }
                let reach = self.transformed_reach(i)?;
                let prepared = reach.is_some();
                if let Some(reason) = self.hidden_reason(i, id, !menu, reach) {
                    return Err(format!("cannot {verb} #{id}: {reason}"));
                }
                let local = if args.named.is_empty() {
                    None
                } else if let (Some(x), Some(y)) = (
                    args.named.get("x").and_then(Value::as_finite_double),
                    args.named.get("y").and_then(Value::as_finite_double),
                ) {
                    Some(loom_runtime::controls::Point { x, y })
                } else {
                    return Err(format!(
                        "{} takes x and y together, as numbers: {}(\"id\", x: 30, y: 10)",
                        args.name, args.name
                    ));
                };
                if prepared {
                    self.prepared_pointer(i, id, local, menu)
                } else {
                    self.pointer(i, id, local, menu)
                }
            }
            "type" => {
                args.validate(2, &[])?;
                let id = args.string(0)?;
                let i = match target {
                    Some(i) => i,
                    None => self.existing(id, "type into")?,
                };
                if let Some(reason) = self.test_obstacle(i, id, true)? {
                    return Err(format!("cannot type into #{id}: {reason}"));
                }
                let kind = self.runtime.instances()[i].kind;
                let secret = self
                    .property(i, PropKey::SecretField)
                    .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()));
                if kind != NodeKind::TextField as u8
                    && kind != NodeKind::SearchField as u8
                    && !(kind == NodeKind::CodeField as u8 && secret)
                {
                    return Err(format!(
                        "cannot type into #{id}: it is not a TextField or SearchField"
                    ));
                }
                if self.flag(i, PropKey::Disabled) {
                    return Err(format!("cannot type into #{id}: it is disabled"));
                }
                let mut text = self.text(i);
                text.push_str(args.string(1)?);
                if !self.enter(i, PropKey::Text, Value::string(&text))? {
                    return Err(format!(
                        "cannot type into #{id}: it has no text: $binding or onChange, or its secret field is not on screen"
                    ));
                }
                Ok(())
            }
            "select" => {
                args.validate(2, &[])?;
                let id = args.string(0)?;
                let i = match target {
                    Some(i) => i,
                    None => self.existing(id, "select in")?,
                };
                if self.runtime.instances()[i].kind != NodeKind::Segments as u8 {
                    return Err(format!(
                        "cannot select in #{id}: it is not a Segments control"
                    ));
                }
                if let Some(reason) = self.test_obstacle(i, id, false)? {
                    return Err(format!("cannot select in #{id}: {reason}"));
                }
                let index = args.number(1)?;
                let count = self
                    .property(i, PropKey::Steps)
                    .and_then(|v| v.as_list().map(<[_]>::len))
                    .unwrap_or(0);
                if index.fract() != 0.
                    || index < 0.
                    || index >= i64::MAX as f64
                    || count > 0 && index >= count as f64
                {
                    let suffix = if count > 0 {
                        format!("; it has {count} segments, from 0")
                    } else {
                        String::new()
                    };
                    return Err(format!(
                        "cannot select in #{id}: index {} is out of range{suffix}",
                        args.pos[1].text()
                    ));
                }
                if !self.select(i, index as usize)? {
                    return Err(format!("cannot select in #{id}: it is disabled or busy"));
                }
                Ok(())
            }
            "swipe" => {
                args.validate(2, &[])?;
                let id = args.string(0)?;
                let option = args.string(1)?;
                let i = match target {
                    Some(i) => i,
                    None => self.existing(id, "swipe")?,
                };
                let Some(row) = self.target(i, PropKey::OnReveal) else {
                    return Err(format!(
                        "cannot swipe #{id}: neither it nor a view around it has .reveal(…) {{ … }}"
                    ));
                };
                let reveal = self.property(row, PropKey::Reveal).unwrap_or_default();
                let options = ["leading", "trailing"]
                    .iter()
                    .flat_map(|k| reveal.field(k).as_list().unwrap_or_default())
                    .filter_map(|v| v.string("id"))
                    .collect::<Vec<_>>();
                if !options.iter().any(|id| loom_strings::equal(id, option)) {
                    return Err(format!(
                        "#{id} has no swipe action \"{option}\"; its actions: {}",
                        options.join(", ")
                    ));
                }
                if self.flag(row, PropKey::Disabled) {
                    return Err(format!("cannot swipe #{id}: the row is disabled"));
                }
                self.activate(row, PropKey::OnReveal, &[Value::string(option)])
            }
            "focus" => {
                args.validate(1, &[])?;
                let id = args.string(0)?;
                let i = match target {
                    Some(i) => i,
                    None => self.existing(id, "focus")?,
                };
                if let Some(reason) = self.test_obstacle(i, id, false)? {
                    return Err(format!("cannot focus #{id}: {reason}"));
                }
                self.focus(i)
            }
            "key" => {
                args.validate(1, &[])?;
                self.key(args.string(0)?)
            }
            "scroll" => {
                let absolute = args.named.get("to");
                args.validate(usize::from(absolute.is_none()), &["id", "to"])?;
                let target = match args.named.get("id") {
                    Some(id) => id.as_str().and_then(|id| self.index(id)),
                    None => (0..self.runtime.instances().len()).find(|&i| {
                        self.viewport.scrollable(i)
                            && self.viewport.active(i)
                            && !self.ancestors(i).any(|n| self.flag(n, PropKey::Hidden))
                    }),
                };
                let i = target
                    .filter(|&i| self.viewport.scrollable(i))
                    .ok_or("no matching scroll element")?;
                let by = match absolute {
                    Some(v) => {
                        v.as_finite_double()
                            .ok_or("scroll to must be a finite number")?
                            - self.viewport.position(i)
                    }
                    None => args.number(0)?,
                };
                if self.viewport.scroll(i, by) {
                    self.layout()?;
                    self.advance(0.)?
                }
                Ok(())
            }
            "move" => {
                let index = args
                    .named
                    .get("to")
                    .or_else(|| args.pos.get(1))
                    .and_then(Value::as_finite_double)
                    .filter(|v| v.fract() == 0. && v.abs() < 1e9);
                let Some(index) = index.filter(|_| {
                    args.pos.len() == if args.named.contains_key("to") { 1 } else { 2 }
                        && args.named.keys().all(|k| k == "to")
                }) else {
                    return Err(
                        "move takes a row id and its new index: move(\"row-id\", to: 2)".into(),
                    );
                };
                let id = args.string(0)?;
                let i = match target {
                    Some(i) => i,
                    None => self.existing(id, "move")?,
                };
                self.move_row(i, id, index as i64)
            }
            other => Err(format!(
                "unknown test command {other}; commands: {}",
                fixture::COMMANDS.join(", ")
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check::Environment, files, json, runner::prepare, scenario::Scenario};
    use loom_compiler::Options;

    #[test]
    fn handle_action_object_requires_name_and_rejects_unknown_keys() {
        let env = Environment::default();
        let options = Options {
            libraries: &env.libraries,
            trust: env.trust,
            prelude: env.prelude.as_ref(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let compiled = files::compile_file(
            r#"state count = 0
on saved(n) { count = count + (n ?? 1) }
Text(count).id("count")
"#,
            &options,
            false,
        )
        .unwrap();
        let page = prepare(
            compiled.document,
            &env.libraries,
            &env,
            compiled.document_functions,
        )
        .unwrap();
        let expected =
            r#"a handle action is {"handle": "name"} or {"handle": {"name": "name", "args": […]}}"#;
        let scenario = Scenario::default();

        Screen::run(&page, &scenario, |screen| {
            let unknown_key = json::parse(r#"{"handle":{"name":"saved","arg":[1]}}"#).unwrap();
            assert_eq!(screen.action(&unknown_key).unwrap_err(), expected);

            let missing_name = json::parse(r#"{"handle":{"args":[1]}}"#).unwrap();
            assert_eq!(screen.action(&missing_name).unwrap_err(), expected);

            for raw in [
                r#"{"handle":"saved"}"#,
                r#"{"handle":{"name":"saved"}}"#,
                r#"{"handle":{"name":"saved","args":[2]}}"#,
            ] {
                let action = json::parse(raw).unwrap();
                screen.action(&action).unwrap();
            }
            screen.command(&fixture::parse("test \"t\" { expect(count == 4) }", "test").unwrap()[0].steps[0])
        })
        .unwrap();
    }
}
