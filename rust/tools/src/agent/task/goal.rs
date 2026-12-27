use crate::{Value, protocol::object, runner::preview::Issue};

const RULES: [(&str, &str); 9] = [
    ("alignment", "align"),
    ("clipping", "clip"),
    ("contrast", "contrast"),
    ("fieldInsets", "inset"),
    ("overflow", "overflow"),
    ("overlap", "overlap"),
    ("spacing", "spacing"),
    ("target", "target"),
    ("truncation", "truncat"),
];

pub struct Goal<'a> {
    pub rule: &'static str,
    pub element: Option<&'a str>,
}

impl<'a> Goal<'a> {
    pub fn new(text: &str, element: Option<&'a str>) -> Result<Self, String> {
        let text = text.to_lowercase();
        let mut matches = RULES.iter().filter(|(_, word)| text.contains(word));
        match (matches.next(), matches.next()) {
            (Some((rule, _)), None) => Ok(Self { rule, element }),
            _ => Err(format!(
                "Choose one measurable goal: {}",
                RULES.map(|(rule, _)| rule).join(", ")
            )),
        }
    }

    pub fn covers(&self, issue: &Issue) -> bool {
        issue.rule == self.rule && self.element.is_none_or(|e| e == issue.element)
    }

    pub fn proposals(&self, screen: &str, issue: &Issue) -> Vec<Value> {
        let site = issue
            .source
            .as_deref()
            .and_then(|s| s.strip_prefix(screen)?.strip_prefix(".loom:"));
        let target = site.map_or_else(|| issue.element.clone(), |place| format!("@{place}"));
        if target.is_empty() || target.starts_with('@') && !target.contains(':') {
            return vec![];
        }
        let edit = |fields: &[(&str, &str)]| {
            let mut edit = crate::Record::empty();
            edit.set("element", Value::string(&target));
            for (key, value) in fields {
                edit.set(key, Value::string(value))
            }
            Value::list(vec![Value::Record(edit)])
        };
        let remove = |name| edit(&[("op", "removeModifier"), ("modifier", name)]);
        match self.rule {
            "spacing" => {
                let Some(gap) = issue
                    .detail
                    .split(' ')
                    .next()
                    .and_then(|n| n.parse::<f64>().ok())
                else {
                    return vec![];
                };
                let mut values = [4, 6, 8, 10, 12, 14, 16, 20, 30, 0];
                values.sort_by(|a, b| {
                    (f64::from(*a) - gap)
                        .abs()
                        .total_cmp(&(f64::from(*b) - gap).abs())
                });
                values[..2]
                    .iter()
                    .map(|v| {
                        edit(&[
                            ("op", "set"),
                            ("parameter", "spacing"),
                            ("value", &v.to_string()),
                        ])
                    })
                    .collect()
            }
            "truncation" => vec![remove("frame"), remove("lineLimit")],
            "clipping" | "overflow" => vec![remove("frame")],
            "fieldInsets" | "alignment" => vec![remove("padding")],
            _ => vec![],
        }
    }
}

pub fn finding(issue: &Issue) -> Value {
    let mut value = object([
        ("rule", Value::string(issue.rule)),
        ("element", Value::string(&issue.element)),
        ("detail", Value::string(&issue.detail)),
    ]);
    if let (Value::Record(fields), Some(source)) = (&mut value, &issue.source) {
        fields.set("source", Value::string(source))
    }
    value
}
