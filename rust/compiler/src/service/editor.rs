use super::{Output, list, record};
use crate::{CompileError, Parser, Record, SyntaxScan, Token, TokenKind, Value, syntax::Stmt};
use std::collections::BTreeSet;

fn position(l: &crate::syntax::Location) -> Value {
    Value::list(vec![Value::Int(l.line.into()), Value::Int(l.column.into()), Value::Int(l.offset as i64)])
}

pub fn token_values(tokens: &[Token]) -> Value {
    list(tokens, token)
}

fn token(t: &Token) -> Value {
    let (kind, data) = match &t.kind {
        TokenKind::Ident(v) => ("id", Value::string(v)),
        TokenKind::Number(n, integral) => (if *integral { "int" } else { "number" }, Value::string(&n.to_string())),
        TokenKind::Pixels(n) => ("number", Value::string(&n.to_string())),
        TokenKind::String(s) => ("string", Value::string(s)),
        TokenKind::Symbol(s) => ("symbol", Value::string(s)),
        TokenKind::Eof => ("end", Value::Null),
    };
    record([
        ("kind", kind.into()),
        ("value", data),
        ("start", position(&t.loc)),
        ("end", Value::Int(t.end as i64)),
        ("interpolations", list(&t.interpolations, position)),
    ])
}

fn names(request: &Record, field: &str) -> BTreeSet<String> {
    request
        .get(field)
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn endpoint(source: &str, request: &Record) -> Result<(i64, bool), CompileError> {
    let error = || CompileError::new("invalid local declaration", 1, 1);
    let start = request.get("start").and_then(Value::as_int).and_then(|i| u64::try_from(i).ok()).ok_or_else(error)?;
    let mut tokens = SyntaxScan::new(source, false).tokens;
    if tokens.last().is_none_or(|t| t.kind != TokenKind::Eof) {
        let mut end = tokens.last().cloned().ok_or_else(error)?;
        end.kind = TokenKind::Eof;
        end.loc.offset = end.end;
        tokens.push(end);
    }
    let index = tokens.partition_point(|t| t.loc.offset < start);
    if index >= tokens.len() {
        return Err(error());
    }
    let mut parser = Parser::new(tokens.clone(), false).knowing(
        names(request, "libraries"),
        names(request, "aliases"),
        names(request, "enums"),
    );
    parser.seek(index);
    let timer = match request.get("mode").and_then(Value::as_str) {
        Some("action") => matches!(parser.statement(), Ok(Stmt::Timer { .. })),
        Some("view") => {
            let _ = parser.view();
            false
        }
        Some("expression") => {
            if parser.expr().is_ok() {
                return Ok((tokens[parser.place().saturating_sub(1)].end as i64, false));
            }
            if tokens.get(parser.place()).is_none_or(|t| t.kind == TokenKind::Eof) {
                return Ok((i64::MAX, false));
            }
            false
        }
        _ => return Err(error()),
    };
    Ok((tokens.get(parser.place()).unwrap_or_else(|| tokens.last().unwrap()).loc.offset as i64, timer))
}

fn exports(source: &str) -> Result<Value, CompileError> {
    let file = crate::parse(source)?;
    if !crate::codegen::is_module(&file) {
        return Err(CompileError::new("expected a module", 1, 1));
    }
    let parameter = |name: &str, ty: Option<&crate::syntax::LoomType>, optional: bool| {
        record([
            ("name", name.into()),
            ("type", ty.map_or(Value::Null, |t| Value::string(&t.to_string()))),
            ("optional", optional.into()),
        ])
    };
    let mut entries = Vec::new();
    for (name, c) in &file.components {
        let params = list(&c.params, |(n, value)| parameter(n, c.param_types.get(n), value.is_some()));
        entries.push(record([("name", Value::string(name)), ("kind", "component".into()), ("parameters", params)]));
    }
    for f in &file.functions {
        let types = file.function_types.get(&f.name);
        let params = list(&f.params, |n| parameter(n, types.and_then(|t| t.parameters.get(n)), false));
        let result = types.and_then(|t| t.result.as_ref()).map_or(Value::Null, |t| Value::string(&t.to_string()));
        entries.push(record([
            ("name", Value::string(&f.name)),
            ("kind", "function".into()),
            ("parameters", params),
            ("result", result),
        ]));
    }
    for name in &file.constant_names {
        entries.push(record([
            ("name", Value::string(name)),
            ("kind", "constant".into()),
            ("parameters", Value::list(vec![])),
        ]));
    }
    Ok(Value::list(entries))
}

impl Output {
    pub(super) fn editor(&mut self, source: &str, request: &Record, op: &str) -> Result<(), CompileError> {
        if op == "exports" {
            self.fields.push(("exports", exports(source)?));
            return Ok(());
        }
        if op == "endpoint" {
            let (end, timer) = endpoint(source, request)?;
            self.fields.push(("end", end.into()));
            self.fields.push(("timer", timer.into()));
            return Ok(());
        }
        let points = matches!(request.get("points"), Some(Value::Bool(true)));
        let scan = if op == "lex" {
            let (scan, spanning, failure) = SyntaxScan::strict(source, points);
            if let Some(failure) = failure {
                self.fields.push(("lexFailure", super::diagnostic(&failure)));
            }
            self.fields.push(("spanning", list(&spanning, position)));
            scan
        } else {
            SyntaxScan::new(source, points)
        };
        let tokens = &scan.tokens;
        self.fields.push(("tokens", token_values(tokens)));
        self.fields.push(("result", scan.is_closed.into()));
        let mut index = 0;
        let mut points = Vec::new();
        for (at, line) in scan.restart_points {
            while index < tokens.len() && tokens[index].loc.offset < at {
                index += 1;
            }
            points.push(Value::list(vec![Value::Int(at as i64), Value::Int(line.into()), Value::Int(index as i64)]));
        }
        self.fields.push(("points", Value::list(points)));
        self.fields.push((
            "comments",
            list(scan.comments, |(a, b)| Value::list(vec![Value::Int(a as i64), Value::Int(b as i64)])),
        ));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;

    #[test]
    fn lexer_keeps_the_partial_stream_and_failure() {
        let (reply, _) = run(r#"{"operation":"lex","source":"name /* ⚡ */ &"}"#, &|_, _| None);
        assert_eq!(reply.get("tokens").unwrap().as_list().unwrap().len(), 1);
        assert!(reply.get("lexFailure").is_some());
        assert_eq!(reply.get("comments").unwrap().as_list().unwrap().len(), 1);
    }

    #[test]
    fn editor_recovers_and_preserves_positions() {
        let (reply, _) = run(
            r#"{"operation":"syntax","source":"Text(\"🦆\") // ok\n\"broken\n$state","points":true}"#,
            &|_, _| None,
        );
        let tokens = reply.get("tokens").unwrap().as_list().unwrap();
        assert_eq!(tokens[2].as_record().unwrap().get("end").unwrap().as_int(), Some(9));
        assert!(!reply.get("comments").unwrap().as_list().unwrap().is_empty());
        assert!(
            tokens.iter().any(|t| t.as_record().unwrap().get("value").and_then(crate::Value::as_str) == Some("state"))
        );
        let (reply, _) =
            run(r#"{"operation":"endpoint","source":"x + 1\nText(1)","start":0,"mode":"expression"}"#, &|_, _| None);
        assert_eq!(reply.get("end").unwrap().as_int(), Some(5));
    }
}
