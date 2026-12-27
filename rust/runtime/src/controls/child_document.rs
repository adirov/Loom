use crate::{
    model::{Trust, Value},
    values::{Error, Result, VALUE_DEPTH, Values},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ChildValue {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(String),
    List(Vec<ChildValue>),
    Record(Vec<(String, ChildValue)>),
}

impl ChildValue {
    pub fn read(values: Values<'_>, value: Value) -> Result<Self> {
        Self::read_at(values, value, 0)
    }

    fn read_at(values: Values<'_>, value: Value, depth: usize) -> Result<Self> {
        if depth > VALUE_DEPTH {
            return Err(Error::Limit("value depth"));
        }
        Ok(match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(b),
            Value::Int(i) => Self::Int(i),
            Value::Double(d) => Self::Double(d),
            Value::String(id) => Self::String(values.string(id)?.to_owned()),
            Value::List(range) => {
                let items = values.list(range)?;
                let mut out = Vec::with_capacity(items.len());
                for &item in items {
                    out.push(Self::read_at(values, item, depth + 1)?);
                }
                Self::List(out)
            }
            Value::Record(id) => {
                let (keys, vals) = values.record(id)?;
                let mut out = Vec::with_capacity(keys.len());
                for (&key, &val) in keys.iter().zip(vals) {
                    out.push((
                        values.string(key)?.to_owned(),
                        Self::read_at(values, val, depth + 1)?,
                    ));
                }
                Self::Record(out)
            }
            Value::Spans(id) => {
                let spans = values.spans(id)?;
                Self::String(values.string(spans.text)?.to_owned())
            }
        })
    }

    pub fn field(&self, name: &str) -> Option<&Self> {
        let Self::Record(fields) = self else {
            return None;
        };
        fields
            .iter()
            .rfind(|(key, _)| key == name)
            .map(|(_, value)| value)
    }
}

pub fn trust(requested: Trust, parent: Trust) -> Trust {
    requested.min(parent)
}

pub fn initial_state(
    defaults: &BTreeMap<String, ChildValue>,
    state: &ChildValue,
) -> BTreeMap<String, ChildValue> {
    let mut initial = defaults.clone();
    if let ChildValue::Record(fields) = state {
        for (name, value) in fields {
            initial.insert(name.clone(), value.clone());
        }
    }
    initial
}

pub fn media_registration(has_documents: bool, has_factory: bool) -> Option<bool> {
    if has_documents {
        Some(true)
    } else if has_factory {
        None
    } else {
        Some(false)
    }
}

pub fn should_apply_theme(previous: Option<u64>, next: u64) -> bool {
    previous.is_some_and(|prev| prev != next)
}

pub fn measurement_width(max_width: f64) -> f64 {
    if max_width.is_finite() {
        max_width
    } else {
        10_000.0
    }
}

pub fn identical(a: &ChildValue, b: &ChildValue) -> bool {
    match (a, b) {
        (ChildValue::Null, ChildValue::Null) => true,
        (ChildValue::Bool(x), ChildValue::Bool(y)) => x == y,
        (ChildValue::Int(x), ChildValue::Int(y)) => x == y,
        (ChildValue::Double(x), ChildValue::Double(y)) => x.to_bits() == y.to_bits(),
        (ChildValue::String(x), ChildValue::String(y)) => x.as_bytes() == y.as_bytes(),
        (ChildValue::List(x), ChildValue::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(lhs, rhs)| identical(lhs, rhs))
        }
        (ChildValue::Record(x), ChildValue::Record(y)) => {
            x.len() == y.len()
                && x.iter().zip(y).all(|((kx, vx), (ky, vy))| {
                    kx.as_bytes() == ky.as_bytes() && identical(vx, vy)
                })
        }
        _ => false,
    }
}

pub fn is_same(previous: Option<&ChildValue>, next: &ChildValue) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    values_same(previous, next)
}

fn values_same(a: &ChildValue, b: &ChildValue) -> bool {
    match (a, b) {
        (ChildValue::Null, ChildValue::Null) => true,
        (ChildValue::Bool(x), ChildValue::Bool(y)) => x == y,
        (ChildValue::Int(x), ChildValue::Int(y)) => x == y,
        (ChildValue::Double(x), ChildValue::Double(y)) => x.to_bits() == y.to_bits(),
        (ChildValue::String(x), ChildValue::String(y)) => x.as_bytes() == y.as_bytes(),
        (ChildValue::List(x), ChildValue::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(lhs, rhs)| values_same(lhs, rhs))
        }
        (ChildValue::Record(x), ChildValue::Record(y)) => {
            let mut left = BTreeMap::new();
            for (k, v) in x {
                left.insert(k.as_str(), v);
            }
            let mut right = BTreeMap::new();
            for (k, v) in y {
                right.insert(k.as_str(), v);
            }
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(k, lv)| right.get(k).is_some_and(|rv| values_same(lv, rv)))
        }
        _ => false,
    }
}

pub fn write_changes<'a>(
    previous: &ChildValue,
    next: &'a ChildValue,
    mut set: impl FnMut(&'a str, &'a ChildValue),
) -> bool {
    let ChildValue::Record(fields) = next else {
        return false;
    };
    let old = match previous {
        ChildValue::Record(_) => Some(previous),
        _ => None,
    };
    let mut changed = false;
    for (name, value) in fields {
        let prev = old.and_then(|record| record.field(name));
        if !is_same(prev, value) {
            set(name.as_str(), value);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(fields: impl IntoIterator<Item = (&'static str, ChildValue)>) -> ChildValue {
        ChildValue::Record(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        )
    }

    #[test]
    fn trust_and_initial_overrides_match_swift() {
        assert_eq!(trust(Trust::App, Trust::User), Trust::User);
        assert_eq!(trust(Trust::Untrusted, Trust::App), Trust::Untrusted);

        let mut defaults = BTreeMap::new();
        defaults.insert("a".to_owned(), ChildValue::Int(1));
        defaults.insert("b".to_owned(), ChildValue::Int(2));
        assert_eq!(initial_state(&defaults, &ChildValue::Null), defaults);

        let mut expected = defaults.clone();
        expected.insert("a".to_owned(), ChildValue::Int(3));
        assert_eq!(
            initial_state(&defaults, &rec([("a", ChildValue::Int(3))])),
            expected
        );
    }

    #[test]
    fn write_changes_diffs_fields_and_double_bits() {
        let old = rec([
            ("gone", ChildValue::Int(1)),
            ("same", ChildValue::Int(2)),
            ("changed", ChildValue::Int(3)),
        ]);
        let next = rec([
            ("same", ChildValue::Int(2)),
            ("changed", ChildValue::Int(4)),
            ("new", ChildValue::Null),
        ]);
        let mut writes = BTreeMap::new();
        assert!(write_changes(&old, &next, |k, v| {
            writes.insert(k.to_owned(), v.clone());
        }));
        let mut want = BTreeMap::new();
        want.insert("changed".to_owned(), ChildValue::Int(4));
        want.insert("new".to_owned(), ChildValue::Null);
        assert_eq!(writes, want);

        assert!(!write_changes(&next, &ChildValue::Null, |_, _| panic!()));
        assert!(!write_changes(
            &old,
            &rec([("same", ChildValue::Int(2))]),
            |_, _| panic!()
        ));

        let nans = rec([
            ("ratio", ChildValue::Double(f64::NAN)),
            ("point", ChildValue::List(vec![ChildValue::Double(f64::NAN)])),
        ]);
        let nans_same = rec([
            ("ratio", ChildValue::Double(f64::NAN)),
            ("point", ChildValue::List(vec![ChildValue::Double(f64::NAN)])),
        ]);
        assert!(!write_changes(&nans, &nans_same, |_, _| panic!()));

        let mut nan_to_one = Vec::new();
        assert!(write_changes(
            &nans,
            &rec([("ratio", ChildValue::Double(1.0))]),
            |k, v| nan_to_one.push((k.to_owned(), v.clone()))
        ));
        assert_eq!(nan_to_one, vec![("ratio".to_owned(), ChildValue::Double(1.0))]);

        let pos_zero = rec([("z", ChildValue::Double(0.0))]);
        let neg_zero = rec([("z", ChildValue::Double(-0.0))]);
        let mut zero_writes = Vec::new();
        assert!(write_changes(&pos_zero, &neg_zero, |k, v| {
            zero_writes.push((k.to_owned(), v.clone()));
        }));
        assert_eq!(zero_writes.len(), 1);
        assert_eq!(zero_writes[0].0, "z");
        assert!(matches!(
            zero_writes[0].1,
            ChildValue::Double(d) if d.to_bits() == (-0.0_f64).to_bits()
        ));

        let quiet_a = f64::from_bits(0x7ff8_0000_0000_0001);
        let quiet_b = f64::from_bits(0x7ff8_0000_0000_0002);
        assert!(write_changes(
            &rec([("n", ChildValue::Double(quiet_a))]),
            &rec([("n", ChildValue::Double(quiet_b))]),
            |_, _| {}
        ));
        assert!(!write_changes(
            &rec([("n", ChildValue::Double(quiet_a))]),
            &rec([("n", ChildValue::Double(quiet_a))]),
            |_, _| panic!()
        ));

        let reordered_a = rec([
            ("a", ChildValue::Int(1)),
            ("b", ChildValue::Int(2)),
        ]);
        let reordered_b = rec([
            ("b", ChildValue::Int(2)),
            ("a", ChildValue::Int(1)),
        ]);
        assert!(!identical(&reordered_a, &reordered_b));
        assert!(is_same(Some(&reordered_a), &reordered_b));
        assert!(!write_changes(
            &rec([("nested", reordered_a)]),
            &rec([("nested", reordered_b)]),
            |_, _| panic!()
        ));
    }

    #[test]
    fn theme_registration_and_measurement_match_swift() {
        assert!(!should_apply_theme(None, 1));
        assert!(!should_apply_theme(Some(1), 1));
        assert!(should_apply_theme(Some(1), 2));

        assert_eq!(media_registration(true, false), Some(true));
        assert_eq!(media_registration(true, true), Some(true));
        assert_eq!(media_registration(false, true), None);
        assert_eq!(media_registration(false, false), Some(false));

        assert_eq!(measurement_width(42.5), 42.5);
        assert_eq!(measurement_width(f64::INFINITY), 10_000.0);
        assert_eq!(measurement_width(f64::NEG_INFINITY), 10_000.0);
        assert_eq!(measurement_width(f64::NAN), 10_000.0);
    }
}
