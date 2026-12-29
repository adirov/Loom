use super::steps;
use loom_compiler::{Value, language::Fields};

pub(super) fn call(request: &Value) -> Result<String, String> {
    let name = request.string("name").ok_or("missing name")?;
    let count = request
        .integer("count")
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("missing count")?;
    if let Some(kind) = request.string("function") {
        use loom_compiler::DocumentFunction;
        let function = match kind {
            "pure" => Some(DocumentFunction::Pure {
                index: 0,
                arity: request
                    .integer("arity")
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("missing arity")?,
            }),
            "async" | "action" => Some(DocumentFunction::Action {
                asynchronous: kind == "async",
            }),
            "higherOrder" => Some(DocumentFunction::HigherOrder),
            _ => None,
        };
        steps::invocation(name, count, function, || kind == "handler")?;
        return Ok(String::new());
    }
    if let Some(command) = request.string("expectation") {
        steps::expect_count(command, name, request.field("expected"), count)?;
        return Ok(String::new());
    }
    if let Some(index) = request.field("index").as_finite_double() {
        steps::select_index(name, index, count, || {
            request.string("text").unwrap_or_default().to_owned()
        })?;
        return Ok(String::new());
    }
    let keys = request.field("keys").as_list().ok_or("missing keys")?;
    let keys = keys
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()
        .ok_or("invalid key")?;
    steps::validate(name, count, &keys, request.field("unary").is_truthy())?;
    Ok(String::new())
}
