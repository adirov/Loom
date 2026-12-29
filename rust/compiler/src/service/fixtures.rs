use super::{Ask, FixtureHost, FixtureReply, Output, list, optional, record};
use crate::{
    CompileError, Expr, Instr, Lexer, Parser, Record, TokenKind, Value,
    fixture::{
        self, Block,
        expression::{self, EvaluationError, Resolver},
    },
    json, vm,
};
use std::{cell::RefCell, rc::Rc};

struct Cached {
    source: String,
    keyword: String,
    blocks: Rc<Vec<Block>>,
}

thread_local! {
    static LAST: RefCell<Option<Cached>> = const { RefCell::new(None) };
}

fn blocks(source: &str, keyword: &str) -> Result<Rc<Vec<Block>>, CompileError> {
    LAST.with_borrow_mut(|last| {
        if let Some(cached) = last
            && cached.source == source
            && cached.keyword == keyword
        {
            return Ok(cached.blocks.clone());
        }
        let blocks = Rc::new(fixture::parse(source, keyword)?);
        if source.len() + keyword.len() <= 1 << 20 {
            *last = Some(Cached { source: source.to_owned(), keyword: keyword.to_owned(), blocks: blocks.clone() });
        }
        Ok(blocks)
    })
}

fn block(b: &Block) -> Value {
    let steps = list(&b.steps, |s| {
        let args = list(&s.arguments, |(label, expression)| {
            record([("label", optional(label.as_deref())), ("source", Value::string(&expression::source(expression)))])
        });
        record([("name", Value::string(&s.name)), ("line", Value::Int(s.line.into())), ("arguments", args)])
    });
    record([("name", Value::string(&b.name)), ("line", Value::Int(b.line.into())), ("steps", steps)])
}

struct Host<'a> {
    ask: Ask<'a>,
    reply: FixtureReply,
    functions: &'a [Value],
    constant: bool,
}

fn fixture_json(value: &Value) -> String {
    let mut text = String::new();
    json::write_with(value, &mut text, |number, out| out.push_str(&crate::number::description(number)));
    text
}

impl Resolver for Host<'_> {
    fn resolve(&self, name: &str, args: &[Value]) -> Result<Value, String> {
        if self.constant {
            return Err(format!("expected a constant, got {name}"));
        }
        let mut request = vec![Value::string(name)];
        request.extend_from_slice(args);
        let response = (self.ask)(3, fixture_json(&Value::list(request)).into_bytes());
        response
            .and_then(|bytes| (self.reply)(&bytes).or_else(|| json::read(&bytes, 1 << 20, 48, true)))
            .ok_or_else(|| format!("cannot resolve {name}"))
    }

    fn document_function(&self, name: &str) -> bool {
        self.functions.iter().any(|v| v.as_str() == Some(name))
    }

    fn constant(&self) -> bool {
        self.constant
    }
}

pub(super) fn compute(code: Vec<Instr>) -> Result<Value, String> {
    let mut work = 0;
    Ok(vm::eval(&Expr::new(code), &[], &[], &mut work))
}

impl Output {
    pub(super) fn fixture(
        &mut self,
        source: &str,
        request: &Record,
        op: &str,
        ask: Ask,
        runtime: FixtureHost,
    ) -> Result<(), CompileError> {
        let bad = || CompileError::new("invalid fixture expression", 1, 1);
        let parsed;
        let group;
        let expression = if let Some(keyword) = request.get("keyword").and_then(Value::as_str) {
            group = blocks(source, keyword)?;
            if op == "fixtures" {
                self.fields.push(("blocks", list(group.iter(), block)));
                return Ok(());
            }
            let index =
                |key| request.get(key).and_then(Value::as_int).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad);
            &group
                .get(index("block")?)
                .ok_or_else(bad)?
                .steps
                .get(index("step")?)
                .ok_or_else(bad)?
                .arguments
                .get(index("arg")?)
                .ok_or_else(bad)?
                .1
        } else {
            let tokens = Lexer::new(source, 0, 1).tokens()?;
            let mut parser = Parser::new(tokens.clone(), false);
            parsed = parser.expr()?;
            let token = tokens.get(parser.place()).ok_or_else(bad)?;
            if token.kind != TokenKind::Eof {
                return Err(CompileError::new(
                    "unexpected token after test expression",
                    token.loc.line,
                    token.loc.column,
                ));
            }
            &parsed
        };
        let host = Host {
            ask,
            reply: runtime.reply,
            functions: request.get("functions").and_then(Value::as_list).unwrap_or_default(),
            constant: op == "constant",
        };
        let result = match op {
            "expression" => Ok(expression::source(expression)),
            "failure" => expression::failure_checked(expression, &host, runtime.compute),
            _ => expression::evaluate_checked(expression, &host, runtime.compute).map(|value| fixture_json(&value)),
        };
        match result {
            Ok(text) => self.fields.push(("text", Value::string(&text))),
            Err(EvaluationError::Message(message)) => self.fields.push(("fixtureError", Value::string(&message))),
            Err(EvaluationError::Diagnostic(error)) => {
                self.fields.push(("fixtureError", Value::string(&error.to_string())));
                return Err(*error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;
    use crate::Value;

    #[test]
    fn fixture_errors_keep_the_location_of_the_failing_expression() {
        let constant = r#"{"operation":"constant","keyword":"scenario","source":"scenario \"night\" {\n    theme(dark)\n}","block":0,"step":0,"arg":0}"#;
        let call = r#"{"operation":"evaluate","source":"true &&\n  round(1.25, 1) == 1"}"#;
        let explain = call.replace("evaluate", "failure");
        for (request, line, column, message) in [
            (constant, 2, 11, "expected a constant, got dark"),
            (call, 2, 3, "round takes one argument"),
            (&explain, 2, 3, "round takes one argument"),
        ] {
            let (reply, _) = run(request, &|_, _| None);
            let failure = reply.get("failure").and_then(Value::as_record).unwrap();
            assert_eq!(failure.get("line").and_then(Value::as_int), Some(line));
            assert_eq!(failure.get("column").and_then(Value::as_int), Some(column));
            assert_eq!(failure.get("message").and_then(Value::as_str), Some(message));
            let old = format!("{line}:{column}: {message}");
            assert_eq!(reply.get("fixtureError").and_then(Value::as_str), Some(old.as_str()));
        }
    }

    #[test]
    fn host_refusals_are_not_compiler_diagnostics() {
        let (reply, _) = run(r#"{"operation":"evaluate","source":"items"}"#, &|_, _| None);
        assert_eq!(reply.get("fixtureError").and_then(Value::as_str), Some("cannot resolve state"));
        assert!(reply.get("failure").is_none());
    }

    #[test]
    fn fixture_values_distinguish_integers_from_whole_doubles() {
        let input = r#"{"operation":"evaluate","source":"measure([4, 4.0, -0.0])","functions":["measure"]}"#;
        let (reply, _) = run(input, &|kind, data| {
            assert_eq!(kind, 3);
            assert_eq!(data, br#"["measure",[4,4.0,-0.0]]"#);
            Some(b"true".to_vec())
        });
        assert_eq!(reply.get("text").and_then(Value::as_str), Some("true"));
        let (reply, _) = run(r#"{"operation":"constant","source":"[4,4.0,-0.0]"}"#, &|_, _| None);
        assert_eq!(reply.get("text").and_then(Value::as_str), Some("[4,4.0,-0.0]"));
    }

    #[test]
    fn field_arguments_require_lambdas_for_both_spellings() {
        let input = r#"{"operation":"evaluate","source":"first(items, \"done\")"}"#;
        for op in ["first", "find", "count"] {
            let (reply, _) = run(&input.replace("first", op), &|_, _| None);
            assert!(reply.get("fixtureError").and_then(Value::as_str).unwrap().contains("takes a lambda"));
        }
    }

    #[test]
    fn preserves_fixture_arguments_and_resolves_state() {
        let input = r#"{"operation":"fixtures","source":"test \"math\" { expect(count(items) == 2) }","keyword":"test","block":0,"step":0,"arg":0}"#;
        let (reply, _) = run(input, &|_, _| None);
        assert_eq!(reply.get("blocks").unwrap().as_list().unwrap().len(), 1);
        let (reply, _) = run(&input.replace("fixtures", "evaluate"), &|kind, data| {
            assert_eq!(kind, 3);
            assert_eq!(data, br#"["state","items"]"#);
            Some(b"[1,2]".to_vec())
        });
        assert_eq!(reply.get("text").and_then(Value::as_str), Some("true"));
        let (reply, _) = run(&input.replace("fixtures", "failure"), &|_, _| Some(b"[]".to_vec()));
        assert!(reply.get("text").and_then(Value::as_str).unwrap().contains("expected 2"));
    }
}
