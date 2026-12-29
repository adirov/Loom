use loom_compiler::{PropKey, Value, language::Fields};
use loom_strings::canonical;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Names(BTreeMap<String, Option<String>>);

impl Names {
    pub fn insert(&mut self, name: String) {
        match canonical(&name) {
            Cow::Borrowed(_) => self.0.entry(name).or_default(),
            Cow::Owned(key) => self.0.entry(key).or_insert(Some(name)),
        };
    }

    pub fn contains(&self, name: &str) -> bool {
        self.0.contains_key(canonical(name).as_ref())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn spellings(self) -> Vec<String> {
        let mut names = Vec::with_capacity(self.len());
        names.extend(self.0.into_iter().map(|(key, name)| name.unwrap_or(key)));
        names.sort_unstable();
        names
    }
}

#[derive(Default)]
pub struct Outcome {
    pub failures: Vec<String>,
    pub events: Names,
    pub fired: Names,
    pub roles: Names,
    pub ids: BTreeSet<String>,
    pub frames: BTreeMap<String, [f64; 4]>,
}

pub fn strings<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    v.field(key)
        .as_list()
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
}

pub fn allows(c: &Value, name: &str, count: usize) -> bool {
    c.field("events")
        .field(name)
        .as_list()
        .is_some_and(|a| a.iter().any(|v| *v == Value::Int(count as i64)))
}

pub fn inputs(key: PropKey) -> Vec<Vec<Value>> {
    match key {
        PropKey::OnScrub | PropKey::OnDrag => ["start", "move", "end"]
            .into_iter()
            .map(|phase| {
                let mut args = vec![Value::string(phase)];
                if key == PropKey::OnDrag {
                    args.extend([1; 10].map(Value::Int))
                } else {
                    args.push(Value::Double(0.5))
                }
                args
            })
            .collect(),
        PropKey::OnPress | PropKey::OnHover => [true, false]
            .into_iter()
            .map(|b| vec![Value::Bool(b), Value::Int(1), Value::Int(1)])
            .collect(),
        _ => vec![vec![Value::Int(1); 3]],
    }
}

pub type Rule<'a> = (&'a str, &'a str, &'a str);

pub fn sizes(c: &Value) -> Vec<Rule<'_>> {
    let Some(sizes) = c.field("sizes").as_record() else {
        return Vec::new();
    };
    let mut rules: Vec<_> = sizes
        .iter()
        .flat_map(|(id, values)| {
            values
                .as_record()
                .into_iter()
                .flat_map(|entries| entries.iter())
                .filter_map(move |(key, v)| v.as_str().map(|expr| (&**id, &**key, expr)))
        })
        .collect();

    rules.sort_unstable_by_key(|&(id, key, _)| (id, key));
    rules
}

pub fn bounds(c: &Value, sample: &str, rules: &[Rule<'_>]) -> String {
    let params = strings(c, "parameters").collect::<Vec<_>>().join(", ");
    let probes = rules
        .iter()
        .enumerate()
        .map(|(i, (_, _, expression))| format!("Text(str({expression})).id(\"size.{i}\")"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "component SampleBounds({params}) {{ VStack {{\n{probes}\n}} }}\nSampleBounds({sample})"
    )
}

pub fn measure(
    failures: &mut Vec<String>,
    rules: &[Rule<'_>],
    expected: impl Fn(usize) -> Option<f64>,
    frame: impl Fn(&str) -> Option<(f64, f64)>,
) {
    for (i, (id, key, expression)) in rules.iter().enumerate() {
        let expected = expected(i).filter(|n| n.is_finite());
        let (Some((width, height)), Some(expected)) = (frame(id), expected) else {
            failures.push(format!("size {id}.{key} could not evaluate {expression}"));
            continue;
        };
        let actual = if key.to_lowercase().contains("height") {
            height
        } else {
            width
        };
        let valid = if key.starts_with("min") {
            actual >= expected - 0.01
        } else if key.starts_with("max") {
            actual <= expected + 0.01
        } else {
            (actual - expected).abs() < 0.01
        };
        if !valid {
            failures.push(format!(
                "size {id}.{key} measured {actual:?}, expected {expected:?}"
            ))
        }
    }
}

impl Outcome {
    pub fn emit(&mut self, c: &Value, name: &str, arity: usize) {
        if allows(c, name, arity) {
            self.fired.insert(name.to_owned());
        } else {
            self.failures
                .push(format!("unexpected event {name}/{}", arity))
        }
    }
    pub fn complete(&mut self, c: &Value) {
        for id in strings(c, "ids").filter(|id| !self.ids.contains(canonical(id).as_ref())) {
            self.failures.push(format!("missing id {id}"))
        }
        for role in strings(c, "roles").filter(|role| !self.roles.contains(role)) {
            self.failures.push(format!("missing role {role}"))
        }
        if let Some(events) = c.field("events").as_record() {
            for (name, _) in events.iter().filter(|(k, _)| !self.fired.contains(k)) {
                let reason = if self.events.contains(name) {
                    "did not fire"
                } else {
                    "missing"
                };
                self.failures.push(format!("event {reason} {name}"))
            }
        }
    }
}

pub fn suppress(c: &Value, failures: &mut Vec<String>, base: Option<&[String]>) -> Vec<String> {
    let mut conditional = Vec::new();
    let prefix = format!("{} emits ", c.string("name").unwrap_or_default());
    let known = base.map(|errors| errors.iter().map(|s| canonical(s)).collect::<BTreeSet<_>>());
    failures.retain(|error| {
        if (error.starts_with("event ") || error.starts_with(&prefix))
            && known.as_ref().is_none_or(|v| v.contains(&canonical(error)))
        {
            conditional.push(error.clone());
            false
        } else {
            true
        }
    });
    conditional
}
