use loom_compiler::{Value, language::Fields};
use loom_strings::canonical;
use std::fmt::Arguments;

#[derive(Clone, Copy)]
enum Ty {
    Text,
    Int,
    Bool,
    Object,
    Strings,
    Functions,
    Parameters,
}

impl Ty {
    fn expected(self) -> &'static str {
        match self {
            Self::Text => "String",
            Self::Int => "Int",
            Self::Bool => "Bool",
            Self::Object => "Dictionary<String, Any>",
            _ => "Array<Any>",
        }
    }

    fn mismatch(self, path: Arguments<'_>, value: &Value, source: &str) -> String {
        let expected = self.expected();
        let path = if path.as_str() == Some("") {
            String::new()
        } else {
            format!(" Path: {path}.")
        };
        let found = match value {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::String(_) => "a string",
            Value::List(_) | Value::LongList(_) => "an array",
            Value::Record(_) => "a dictionary",
            Value::Int(_) | Value::Double(_) => "number",
        };
        if matches!(self, Self::Int)
            && let Value::Double(d) = value
        {
            let raw = source
                .split(|c: char| !c.is_ascii_digit() && !matches!(c, '-' | '+' | '.' | 'E' | 'e'))
                .find(|s| s.parse::<f64>().ok() == Some(*d))
                .map(str::to_string)
                .unwrap_or_else(|| d.to_string());
            let error = format!("Number {raw} is not representable in Swift.");
            return format!(
                "DecodingError.dataCorrupted: Data was corrupted. Debug description: The given data was not valid JSON.. Underlying error: Error Domain=NSCocoaErrorDomain Code=3840 \"{error}\" UserInfo={{NSDebugDescription={error}}}"
            );
        }
        if matches!(value, Value::Null) && !matches!(self, Self::Bool) {
            let item = match self {
                Self::Object => "keyed decoding container".into(),
                Self::Text | Self::Int => format!("value of type {expected}"),
                _ => "unkeyed decoding container".into(),
            };
            return format!(
                "DecodingError.valueNotFound: Expected value of type {expected}.{path} Debug description: Cannot get {item} -- found null value instead"
            );
        }
        format!(
            "DecodingError.typeMismatch: Expected value of type {expected}.{path} Debug description: Expected to decode {expected} but found {found} instead."
        )
    }

    fn check(self, value: &Value, path: Arguments<'_>, source: &str) -> Result<(), String> {
        let valid = match self {
            Self::Text => value.as_str().is_some(),
            Self::Int => {
                matches!(value, Value::Int(_))
                    || matches!(value,Value::Double(d) if d.fract()==0. && *d>=i64::MIN as f64 && *d< -(i64::MIN as f64))
            }
            Self::Bool => matches!(value, Value::Bool(_)),
            Self::Object => value.as_record().is_some(),
            _ => {
                if let Some(list) = value.as_list() {
                    for (i, entry) in list.iter().enumerate() {
                        match self {
                            Self::Strings => {
                                Self::Text.check(entry, format_args!("{path}[{i}]"), source)?
                            }
                            Self::Functions => {
                                fields(entry, format_args!("{path}[{i}]"), FUNCTION, source)?
                            }
                            Self::Parameters => {
                                fields(entry, format_args!("{path}[{i}]"), PARAMETER, source)?
                            }
                            _ => unreachable!(),
                        }
                    }
                    true
                } else {
                    false
                }
            }
        };
        if valid {
            Ok(())
        } else {
            Err(self.mismatch(path, value, source))
        }
    }
}

use Ty::*;
type Schema = &'static [(&'static str, Ty)];
const LIBRARY: Schema = &[
    ("name", Text),
    ("summary", Text),
    ("?binding", Text),
    ("functions", Functions),
];
const FUNCTION: Schema = &[
    ("name", Text),
    ("parameters", Strings),
    ("?parameterDetails", Parameters),
    ("optional", Int),
    ("kind", Text),
    ("access", Text),
    ("summary", Text),
    ("?permission", Text),
    ("?returnType", Text),
    ("?examples", Strings),
    ("?sensitive", Text),
];
const PARAMETER: Schema = &[("name", Text), ("type", Text), ("nullable", Bool)];

fn fields(v: &Value, path: Arguments<'_>, schema: Schema, source: &str) -> Result<(), String> {
    Object.check(v, path, source)?;
    let root = path.as_str() == Some("");
    for &(name, ty) in schema {
        let key = name.strip_prefix('?').unwrap_or(name);
        let value = v.field(key);
        if matches!(value, Value::Null) {
            if key != name {
                continue;
            }
            if !v.contains(key) {
                let place = if root {
                    String::new()
                } else {
                    format!(" Path: {path}.")
                };
                return Err(format!(
                    "DecodingError.keyNotFound: Key '{key}' not found in keyed decoding container.{place} Debug description: No value associated with key CodingKeys(stringValue: \"{key}\", intValue: nil) (\"{key}\")."
                ));
            }
        }
        if root {
            ty.check(value, format_args!("{key}"), source)?
        } else {
            ty.check(value, format_args!("{path}.{key}"), source)?
        }
    }
    Ok(())
}

pub fn validate(value: &Value, source: &str) -> Result<(), String> {
    fields(value, format_args!(""), LIBRARY, source)?;
    let name = value.string("name").unwrap();
    if name.is_empty() || name.contains('.') {
        return Err(format!("invalid library name {name}"));
    }
    let mut seen = std::collections::HashSet::new();
    let prefix = format!("{}.", canonical(name));
    for f in value.field("functions").as_list().unwrap() {
        let full = f.string("name").unwrap();
        let kind = f.string("kind").unwrap();
        if !matches!(kind, "pure" | "source" | "action" | "async") {
            return Err(format!("invalid function kind {kind}"));
        }
        let key = canonical(full);
        if !key.starts_with(&prefix)
            || !seen.insert((key, kind == "async"))
            || !(0..=f.field("parameters").as_list().unwrap().len() as i64)
                .contains(&f.integer("optional").unwrap())
        {
            return Err(format!("invalid library declaration for {full}"));
        }
        let access = f.string("access").unwrap();
        if !matches!(access, "app" | "user" | "public") {
            return Err(format!("invalid function access {access}"));
        }
        if let Some(tag) = f.string("sensitive")
            && !matches!(
                tag,
                "signIn"
                    | "security"
                    | "sessions"
                    | "account"
                    | "secrets"
                    | "money"
                    | "developer"
                    | "connection"
            )
        {
            return Err(format!("invalid function sensitivity {tag}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_names_share_their_namespace_and_duplicate_check() {
        let function = |name: &str| format!(
            r#"{{"name":"{name}","kind":"action","parameters":[],"optional":0,"access":"app","summary":""}}"#
        );
        let check = |functions: String| {
            let source = format!(r#"{{"name":"café","summary":"","functions":[{functions}]}}"#);
            let value = loom_compiler::json::read(source.as_bytes(), 65536, 24, true).unwrap();
            validate(&value, &source)
        };
        let first = function("cafe\u{301}.buy");
        assert!(check(first.clone()).is_ok());
        let second = function("café.buy");
        assert_eq!(check(format!("{first},{second}")).unwrap_err(), "invalid library declaration for café.buy");
    }
}
