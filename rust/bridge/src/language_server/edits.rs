use loom_compiler::{Record, Value, edit, json, language::Fields};

pub(super) fn call(request: &Value) -> Result<String, String> {
    let edits = request.field("edits").as_list().ok_or("missing edits")?;
    edit::validate_count(edits.len())?;
    let mut index = request
        .integer("index")
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("missing index")?;
    let mut source = request.string("source").ok_or("missing source")?.to_owned();
    let mut result = Record::empty();
    while let Some(op) = edits.get(index) {
        index += 1;
        match edit::plan(&source, op, index)? {
            edit::Change::Structural(_) => {
                result.set("operation", op.clone());
                break;
            }
            edit::Change::Text(range, replacement) => {
                let old = &source[range.clone()];
                if old.starts_with(char::is_uppercase)
                    && replacement.starts_with(char::is_uppercase)
                {
                    let offset = source[..range.start].encode_utf16().count();
                    let mut structural = Record::empty();
                    structural.set("op", Value::string("replace"));
                    structural.set("offset", Value::string(&offset.to_string()));
                    structural.set("old", Value::string(old));
                    structural.set("value", Value::string(replacement));
                    result.set("operation", Value::Record(structural));
                    let mut fallback = source.clone();
                    fallback.replace_range(range, replacement);
                    result.set("fallback", Value::string(&fallback));
                    break;
                }
                source.replace_range(range, replacement);
            }
        }
    }
    result.set("source", Value::string(&source));
    result.set("next", Value::Int(index as i64));
    let mut text = String::new();
    json::write_value(&Value::Record(result), &mut text);
    Ok(text)
}
