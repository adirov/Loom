use crate::{
    BinaryOp as Op, Builtin, CompileError, EachOp, Instr, Record, UnaryOp, Value,
    syntax::{Expr, Location},
};

type Compute = fn(Vec<Instr>) -> Result<Value, String>;

pub(crate) enum EvaluationError {
    Message(String),
    Diagnostic(Box<CompileError>),
}

impl EvaluationError {
    fn at(loc: &Location, message: String) -> Self {
        Self::Diagnostic(Box::new(CompileError::new(message, loc.line, loc.column)))
    }

    fn into_message(self) -> String {
        match self {
            Self::Message(message) => message,
            Self::Diagnostic(error) => error.to_string(),
        }
    }
}

pub const ALLOWED: &str = "A test expression holds literals, operators, .field, [index], a ? b : c, slot names or state(\"slot\"), element(\"id\"), the document's pure functions (statusText([\"count\": 3]), or call(\"statusText\", [[\"count\": 3]])) and built-in functions without lambdas (count, where, contains, indexOf, first, last, slice, keys, join, …); lambdas, handlers and action functions are not available";

pub trait Resolver {
    fn resolve(&self, name: &str, args: &[Value]) -> Result<Value, String>;
    fn localize(&self, code: Vec<Instr>, compute: Compute) -> Result<Value, String> {
        compute(code)
    }
    fn document_function(&self, _name: &str) -> bool {
        false
    }
    fn constant(&self) -> bool {
        false
    }
}

pub struct Constant;
impl Resolver for Constant {
    fn constant(&self) -> bool {
        true
    }
    fn resolve(&self, name: &str, _: &[Value]) -> Result<Value, String> {
        Err(format!("expected a constant, got {name}"))
    }
}

pub fn evaluate(expr: &Expr, context: &impl Resolver, compute: Compute) -> Result<Value, String> {
    evaluate_checked(expr, context, compute).map_err(EvaluationError::into_message)
}

pub(crate) fn evaluate_checked(
    expr: &Expr,
    context: &impl Resolver,
    compute: Compute,
) -> Result<Value, EvaluationError> {
    let eval = |e: &Expr| evaluate_checked(e, context, compute);
    let args = |items: &[Expr]| items.iter().map(eval).collect::<Result<Vec<_>, _>>();
    let run = |code| compute(code).map_err(EvaluationError::Message);
    match expr {
        Expr::Literal(v) => Ok(v.clone()),
        Expr::EnumCase(name) => Ok(Value::string(name)),
        Expr::Interpolation(parts) => {
            let mut text = String::new();
            for part in parts {
                eval(part)?.write_text(&mut text)
            }
            Ok(Value::string(&text))
        }
        Expr::Record(items) => {
            let mut r = Record::empty();
            for (name, v) in items {
                r.set(name, eval(v)?)
            }
            Ok(Value::Record(r))
        }
        Expr::List(items) => Ok(Value::list(args(items)?)),
        Expr::Field(base, k, _) => {
            let v = eval(base)?;
            if let Expr::Call(name, items, _) = &**base
                && name == "element"
                && let Some(fields) = v.as_record()
                && fields.get(k).is_none()
            {
                let id = items.first().and_then(|e| eval(e).ok()).unwrap_or_default().text();
                if fields.get("exists") == Some(&Value::Bool(false)) {
                    return Err(EvaluationError::Message(format!(
                        "no element has id {id}, so element(\"{id}\").{k} has no value; check element(\"{id}\").exists first. Rows of a lazy List exist only near the viewport; scroll(…) first"
                    )));
                }
                return Err(EvaluationError::Message(format!(
                    "element(\"{id}\") has no {k}; it has {}",
                    fields.iter().map(|(k, _)| k.as_ref()).collect::<Vec<_>>().join(", ")
                )));
            }
            if let Some(r) = v.as_record() {
                return Ok(r.get(k).cloned().unwrap_or_default());
            }
            run(vec![Instr::Push(v), Instr::Field(k.as_str().into())])
        }
        Expr::Index(base, i) => run(vec![Instr::Push(eval(base)?), Instr::Push(eval(i)?), Instr::Index]),
        Expr::Unary(op, v) => run(vec![Instr::Push(eval(v)?), Instr::Unary(*op)]),
        Expr::Binary(op, lhs, rhs) => {
            let a = eval(lhs)?;
            if matches!(op, Op::And) && !a.is_truthy()
                || matches!(op, Op::Or) && a.is_truthy()
                || matches!(op, Op::Coalesce) && !a.is_null()
            {
                return Ok(a);
            }
            run(vec![Instr::Push(a), Instr::Push(eval(rhs)?), Instr::Binary(*op)])
        }
        Expr::Ternary(cond, a, b) => eval(if eval(cond)?.is_truthy() { a } else { b }),
        Expr::Ident(name, loc) | Expr::Binding(name, loc) => {
            if context.constant() {
                return Err(EvaluationError::at(loc, format!("expected a constant, got {name}")));
            }
            context.resolve("state", &[Value::string(name)]).map_err(EvaluationError::Message)
        }
        Expr::Call(name, items, loc) => {
            let builtin = Builtin::named(name);
            let custom = context.document_function(name);
            if !custom
                && let Some(each) = EachOp::named(name)
                && (builtin.is_none()
                    || matches!(each, EachOp::Count | EachOp::Find)
                        && matches!(items.as_slice(), [_, Expr::Literal(Value::String(_))]))
            {
                return Err(EvaluationError::at(
                    loc,
                    format!(
                        "{name} takes a lambda (x => …), which a test expression cannot hold; count matching records with count(where(list, \"field\", value)). {ALLOWED}"
                    ),
                ));
            }
            let values = args(items)?;
            if !custom
                && let Some(op) = builtin
                && !matches!(op, Builtin::Random | Builtin::ImageSize)
                && let Ok(n) = u8::try_from(values.len())
            {
                op.check_count(name, values.len()).map_err(|e| EvaluationError::at(loc, e))?;
                let mut code = Vec::with_capacity(values.len() + 1);
                code.extend(values.into_iter().map(Instr::Push));
                code.push(Instr::Call(op, n));
                if matches!(op, Builtin::L10n | Builtin::L10nPlural) {
                    return context.localize(code, compute).map_err(EvaluationError::Message);
                }
                return run(code);
            }
            context.resolve(name, &values).map_err(EvaluationError::Message)
        }
        Expr::Lambda(_, _, loc) => Err(EvaluationError::at(
            loc,
            format!(
                "a test expression cannot hold a lambda (x => …); count matching records with count(where(list, \"field\", value)). {ALLOWED}"
            ),
        )),
        Expr::Await { loc, .. } => Err(EvaluationError::at(loc, format!("a test expression cannot await. {ALLOWED}"))),
    }
}

fn describe(v: &Value) -> String {
    fn limited(items: impl Iterator<Item = String>, len: usize, what: &str) -> String {
        let mut s = items.take(8).collect::<Vec<_>>().join(", ");
        if len > 8 {
            s.push_str(&format!(", … {len} {what}"))
        }
        format!("[{s}]")
    }
    match v {
        Value::Null => "nil".into(),
        Value::String(s) => format!("\"{s}\""),
        Value::List(items) => limited(items.iter().map(describe), items.len(), "items"),
        Value::Record(fields) if fields.is_empty() => "[:]".into(),
        Value::Record(fields) => limited(
            fields.iter().map(|(k, v)| format!("{k}: {}", describe(v))),
            fields.len(),
            "fields",
        ),
        _ => v.text(),
    }
}

fn symbol(op: Op) -> &'static str {
    match op {
        Op::Add => "+",
        Op::Sub => "-",
        Op::Mul => "*",
        Op::Div => "/",
        Op::Mod => "%",
        Op::Eq => "==",
        Op::Ne => "!=",
        Op::Gt => ">",
        Op::Lt => "<",
        Op::Ge => ">=",
        Op::Le => "<=",
        Op::And => "&&",
        Op::Or => "||",
        Op::Coalesce => "??",
    }
}

pub fn source(e: &Expr) -> String {
    let nested = |e: &Expr| {
        if matches!(e, Expr::Binary(..) | Expr::Ternary(..)) {
            format!("({})", source(e))
        } else {
            source(e)
        }
    };
    let items = |args: &[Expr]| args.iter().map(source).collect::<Vec<_>>().join(", ");
    match e {
        Expr::Literal(v) => describe(v),
        Expr::EnumCase(k) => format!(".{k}"),
        Expr::Interpolation(parts) => format!(
            "\"{}\"",
            parts
                .iter()
                .map(|e| match e {
                    Expr::Literal(Value::String(s)) => s.to_string(),
                    _ => format!("\\({})", source(e)),
                })
                .collect::<String>()
        ),
        Expr::List(v) => format!("[{}]", items(v)),
        Expr::Record(fields) if fields.is_empty() => "[:]".into(),
        Expr::Record(fields) => format!(
            "[{}]",
            fields
                .iter()
                .map(|(k, e)| format!("\"{k}\": {}", source(e)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Expr::Unary(op, v) => format!(
            "{}{}",
            if *op == UnaryOp::Not { "!" } else { "-" },
            nested(v)
        ),
        Expr::Binary(op, a, b) => format!("{} {} {}", nested(a), symbol(*op), nested(b)),
        Expr::Ternary(c, a, b) => format!("{} ? {} : {}", nested(c), nested(a), nested(b)),
        Expr::Field(v, k, _) => format!("{}.{k}", nested(v)),
        Expr::Index(v, i) => format!("{}[{}]", nested(v), source(i)),
        Expr::Ident(name, _) => name.clone(),
        Expr::Binding(name, _) => format!("${name}"),
        Expr::Call(n, v, _) => format!("{}({})", n.trim_start_matches('$'), items(v)),
        _ => "…".into(),
    }
}

fn literal(e: &Expr) -> bool {
    match e {
        Expr::Literal(_) | Expr::EnumCase(_) => true,
        Expr::Unary(UnaryOp::Neg, v) => literal(v),
        _ => false,
    }
}

pub fn failure(e: &Expr, resolver: &impl Resolver, compute: Compute) -> Result<String, String> {
    failure_checked(e, resolver, compute).map_err(EvaluationError::into_message)
}

pub(crate) fn failure_checked(e: &Expr, resolver: &impl Resolver, compute: Compute) -> Result<String, EvaluationError> {
    let eval = |arg| evaluate_checked(arg, resolver, compute);
    let s = source(e);
    match e {
        Expr::Binary(Op::And, a, b) => failure_checked(if eval(a)?.is_truthy() { b } else { a }, resolver, compute),
        Expr::Binary(op @ (Op::Eq | Op::Ne | Op::Gt | Op::Lt | Op::Ge | Op::Le), a, b) => {
            let left = describe(&eval(a)?);
            let right = describe(&eval(b)?);
            let part = if literal(a) {
                left
            } else {
                format!("{} is {left}", source(a))
            };
            if literal(b) {
                let cmp = if *op == Op::Eq {
                    String::new()
                } else {
                    format!("{} ", symbol(*op))
                };
                Ok(format!("{s}: {part}, expected {cmp}{right}"))
            } else {
                Ok(format!("{s}: {part} and {} is {right}", source(b)))
            }
        }
        Expr::Unary(UnaryOp::Not, arg) => {
            Ok(format!("{s}: {} is {}", source(arg), describe(&eval(arg)?)))
        }
        _ => Ok(format!("{s} is {}", describe(&eval(e)?))),
    }
}

