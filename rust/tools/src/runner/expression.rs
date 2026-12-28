use super::values::compute;
use crate::Value;
use loom_compiler::{fixture::expression, syntax::Expr};

pub use expression::{ALLOWED, Constant, Resolver, source};

pub fn evaluate(expr: &Expr, context: &impl Resolver) -> Result<Value, String> {
    expression::evaluate(expr, context, compute)
}

pub fn failure(e: &Expr, resolver: &impl Resolver) -> Result<String, String> {
    expression::failure(e, resolver, compute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::expression;
    #[test]
    fn expectations_use_runtime_semantics() {
        for (text, expected) in [
            ("2 + 3 * 4", Value::Int(14)),
            ("3 == 3", Value::Bool(true)),
            ("count([1,2,3])", Value::Int(3)),
            ("false && missing", Value::Bool(false)),
            (r#"["a": 1].a"#, Value::Int(1)),
            ("[1,2][1]", Value::Int(2)),
            ("!false", Value::Bool(true)),
        ] {
            assert_eq!(
                evaluate(&expression(text).unwrap(), &Constant).unwrap(),
                expected,
                "{text}"
            );
        }
        assert_eq!(
            failure(&expression("true && count([1]) == 3").unwrap(), &Constant).unwrap(),
            "count([1]) == 3: count([1]) is 1, expected 3"
        );
    }
}
