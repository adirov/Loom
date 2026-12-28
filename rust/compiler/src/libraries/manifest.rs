use super::{Function, FunctionKind, Library};
use crate::{Record, Trust, Value, json};
use std::collections::HashSet;

pub fn metadata(bytes: &[u8]) -> Result<Record, String> {
    if bytes.is_empty() || bytes.len() > 2 << 20 {
        return Err("Invalid file size or type".into());
    }
    match json::read(bytes, 65536, 24, true) {
        Some(Value::Record(record)) => Ok(record),
        _ => Err("Invalid JSON".into()),
    }
}

pub fn required<'a>(record: &'a Record, key: &str) -> Result<&'a Value, String> {
    record.get(key).ok_or_else(||format!("DecodingError.keyNotFound: Key '{key}' not found in keyed decoding container. Debug description: No value associated with key CodingKeys(stringValue: \"{key}\", intValue: nil) (\"{key}\")."))
}

fn text(value: &Value) -> Result<&str, String> {
    value.as_str().ok_or_else(|| "Expected a string".into())
}

fn optional<'a>(fields: &'a Record, key: &str) -> Result<Option<&'a str>, String> {
    fields.get(key).filter(|v| !matches!(v, Value::Null)).map(text).transpose()
}

fn strings(fields: &Record, key: &str) -> Result<Vec<String>, String> {
    required(fields, key)?.as_list().ok_or("Expected an array")?.iter().map(|v| text(v).map(String::from)).collect()
}

impl Library {
    pub fn from_manifest(bytes: &[u8]) -> Result<Self, String> {
        let manifest = metadata(bytes)?;
        let name = text(required(&manifest, "name")?)?;
        let summary = text(required(&manifest, "summary")?)?.into();
        let binding = optional(&manifest, "binding")?.map(String::from);
        let list = required(&manifest, "functions")?.as_list().ok_or("Expected an array")?;
        if name.is_empty() || name.contains('.') {
            return Err(format!("invalid library name {name}"));
        }
        let mut functions = Vec::with_capacity(list.len());
        let mut seen = HashSet::new();
        let prefix = format!("{name}.");
        for item in list {
            let fields = item.as_record().ok_or("Expected a function")?;
            let field = |key: &str| text(required(fields, key)?);
            let function = field("name")?;
            let parameters = strings(fields, "parameters")?;
            if let Some(value) = fields.get("parameterDetails").filter(|v| !matches!(v, Value::Null)) {
                for value in value.as_list().ok_or("Expected an array")? {
                    let detail = value.as_record().ok_or("Expected a parameter")?;
                    text(required(detail, "name")?)?;
                    text(required(detail, "type")?)?;
                    if !matches!(required(detail, "nullable")?, Value::Bool(_)) {
                        return Err("Expected a boolean".into());
                    }
                }
            }
            let count = required(fields, "optional")?.as_int().ok_or("Expected an integer")?;
            let (kind, access) = (field("kind")?, field("access")?);
            field("summary")?;
            optional(fields, "permission")?;
            let return_type = optional(fields, "returnType")?.map(str::to_owned);
            if fields.get("examples").is_some_and(|v| !matches!(v, Value::Null)) {
                strings(fields, "examples")?;
            }
            let kind = match kind {
                "pure" => FunctionKind::Pure,
                "async" => FunctionKind::Async,
                "action" => FunctionKind::Action,
                "source" => FunctionKind::Source,
                _ => return Err(format!("invalid function kind {kind}")),
            };
            if !function.starts_with(&prefix)
                || !seen.insert((function, kind == FunctionKind::Async))
                || !(0..=parameters.len() as i64).contains(&count)
            {
                return Err(format!("invalid library declaration for {function}"));
            }
            let access = match access {
                "public" => Trust::Untrusted,
                "user" => Trust::User,
                "app" => Trust::App,
                _ => return Err(format!("invalid function access {access}")),
            };
            let sensitive = optional(fields, "sensitive")?.map(str::to_owned);
            if let Some(s) = sensitive.as_deref()
                && !matches!(
                    s,
                    "signIn" | "security" | "sessions" | "account" | "secrets" | "money" | "developer" | "connection"
                )
            {
                return Err(format!("invalid function sensitivity {s}"));
            }
            functions.push(Function {
                name: function.into(),
                parameters,
                optional: count as usize,
                kind,
                access,
                waits: false,
                refusal: None,
                sensitive,
                return_type,
            });
        }
        Ok(Self { name: name.into(), summary, binding, functions, modifiers: Vec::new() })
    }
}
