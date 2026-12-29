use loom_compiler::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Budget {
    pub source: Option<String>,
    pub limits: BTreeMap<String, f64>,
    pub costs: BTreeMap<String, f64>,
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(i) => Some(*i as f64),
        Value::Double(d) if d.is_finite() => Some(*d),
        _ => None,
    }
}

impl Budget {
    pub fn parse(presentation: &str, file: &str, bytes: Option<&[u8]>) -> Result<Self, String> {
        let compact = matches!(presentation, "modal" | "popover" | "sheet");
        let mut result = Self {
            source: None,
            limits: [
                ("memoryMB", if compact { 12. } else { 32. }),
                ("cpuMs", if compact { 80. } else { 200. }),
                ("firstFrameMs", if compact { 50. } else { 100. }),
                ("prepareMs", if compact { 25. } else { 50. }),
                ("frameMs", 33.34),
                ("hitches", 1.),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            costs: BTreeMap::new(),
        };
        let Some(bytes) = bytes else {
            return Ok(result);
        };
        let malformed = || format!("Expected a numeric budget object in {file}");
        let Some(Value::Record(raw)) = json::read(bytes, 512, 8, true) else {
            return Err(malformed());
        };
        for (_, value) in raw.iter() {
            if number(value).is_none()
                && !value
                    .as_record()
                    .is_some_and(|r| r.iter().all(|(_, v)| number(v).is_some()))
            {
                return Err(malformed());
            }
        }
        for (name, value) in raw.iter() {
            let name = name.as_ref();
            if name == "cost" {
                result.source = Some(file.to_owned());
                let costs = value
                    .as_record()
                    .ok_or("Unknown or invalid screen budget: cost")?;
                for (key, v) in costs.iter() {
                    let key = key.as_ref();
                    let n = number(v).unwrap();
                    if !matches!(
                        key,
                        "views" | "layers" | "blurs" | "workPerRow" | "workPerFrame"
                    ) || n < 0.
                    {
                        return Err(format!("Unknown or invalid screen cost budget: {key}"));
                    }
                    result.costs.insert(key.to_owned(), n);
                }
            } else {
                let n = number(value)
                    .filter(|&n| {
                        n >= 0.
                            && (name != "hitches" || n.fract() == 0.)
                            && result.limits.contains_key(name)
                    })
                    .ok_or_else(|| format!("Unknown or invalid screen budget: {name}"))?;
                result.limits.insert(name.to_owned(), n);
            }
        }
        Ok(result)
    }
}

pub fn evaluate<T: AsRef<str>>(
    limits: &BTreeMap<String, f64>,
    samples: &[Vec<(T, f64)>],
) -> (BTreeMap<String, f64>, Vec<String>) {
    let mut over = vec![];
    let mut values = BTreeMap::new();
    for (key, limit) in limits {
        let mut numbers = samples
            .iter()
            .flatten()
            .filter(|(name, _)| name.as_ref() == key)
            .map(|(_, value)| *value)
            .collect::<Vec<_>>();
        if numbers.is_empty() {
            over.push(format!("{key} unavailable"));
            continue;
        }
        numbers.sort_by(f64::total_cmp);
        let value = numbers[numbers.len() / 2];
        values.insert(key.clone(), value);
        if value > *limit {
            over.push(format!("{key} {value:.3} > {limit:.3}"))
        }
    }
    (values, over)
}
