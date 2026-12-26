#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use loom_compiler::syntax::*;
use loom_compiler::{BinaryOp, TimerKind, UnaryOp, Value};
use loom_compiler::{CompileError, Lexer, Parser};

fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        if (' '..'\u{7f}').contains(&c) && c != '"' && c != '\\' {
            o.push(c);
        } else {
            o += &format!("\\u{{{:x}}}", c as u32);
        }
    }
    o + "\""
}

fn set(s: &BTreeSet<String>) -> String {
    s.iter().map(|k| esc(k)).collect::<Vec<_>>().join(" ")
}

fn loc(l: &Location) -> String {
    format!("{}:{}@{}", l.line, l.column, l.offset)
}

fn val(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => format!("int {i}"),
        Value::Double(d) => format!("double {:x}", d.to_bits()),
        Value::String(s) => format!("str {}", esc(s)),
        other => panic!("literal {other:?}"),
    }
}

fn ty(t: Option<&LoomType>) -> String {
    t.map(|t| esc(&t.to_string())).unwrap_or("-".into())
}

fn unary(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "not",
        UnaryOp::Neg => "neg",
    }
}

fn binary(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "add",
        Sub => "sub",
        Mul => "mul",
        Div => "div",
        Mod => "mod",
        Eq => "eq",
        Ne => "ne",
        Lt => "lt",
        Le => "le",
        Gt => "gt",
        Ge => "ge",
        And => "and",
        Or => "or",
        Coalesce => "coalesce",
    }
}

fn timer(kind: TimerKind) -> &'static str {
    match kind {
        TimerKind::After => "after",
        TimerKind::Every => "every",
        TimerKind::Debounce => "debounce",
        TimerKind::Throttle => "throttle",
    }
}

fn opt(e: Option<&Expr>) -> String {
    e.map(expr).unwrap_or("-".into())
}

fn name(n: Option<&String>) -> String {
    n.map(|n| esc(n)).unwrap_or("-".into())
}

fn list(es: &[Expr]) -> String {
    format!("[{}]", es.iter().map(expr).collect::<Vec<_>>().join(" "))
}

fn names(ns: &[String]) -> String {
    ns.iter().map(|n| esc(n)).collect::<Vec<_>>().join(" ")
}

fn expr(e: &Expr) -> String {
    match e {
        Expr::Literal(v) => format!("(lit {})", val(v)),
        Expr::Ident(n, l) => format!("(id {} {})", esc(n), loc(l)),
        Expr::Binding(n, l) => format!("(bind {} {})", esc(n), loc(l)),
        Expr::EnumCase(n) => format!("(case {})", esc(n)),
        Expr::Interpolation(p) => format!("(interp {})", list(p)),
        Expr::List(p) => format!("(list {})", list(p)),
        Expr::Record(f) => format!(
            "(rec [{}])",
            f.iter().map(|(k, v)| format!("({} {})", esc(k), expr(v))).collect::<Vec<_>>().join(" ")
        ),
        Expr::Unary(op, x) => format!("({} {})", unary(*op), expr(x)),
        Expr::Binary(op, a, b) => format!("({} {} {})", binary(*op), expr(a), expr(b)),
        Expr::Ternary(c, a, b) => format!("(? {} {} {})", expr(c), expr(a), expr(b)),
        Expr::Field(x, n, l) => format!("(field {} {} {})", expr(x), esc(n), l.as_ref().map(loc).unwrap_or("-".into())),
        Expr::Index(x, i) => format!("(index {} {})", expr(x), expr(i)),
        Expr::Call(n, a, l) => format!("(call {} {} {})", esc(n), loc(l), list(a)),
        Expr::Lambda(ps, b, l) => format!("(lambda [{}] {} {})", names(ps), expr(b), loc(l)),
        Expr::Await { name, args, timeout, loc: l } => {
            format!("(await {} {} {} {})", esc(name), loc(l), opt(timeout.as_deref()), list(args))
        }
    }
}

fn block(s: &[Stmt]) -> String {
    format!("[{}]", s.iter().map(stmt).collect::<Vec<_>>().join(" "))
}

fn stmt(s: &Stmt) -> String {
    match s {
        Stmt::Assign(n, e, l) => format!("(assign {} {} {})", esc(n), expr(e), loc(l)),
        Stmt::Compound(n, op, e, l) => format!("(compound {} {} {} {})", esc(n), binary(*op), expr(e), loc(l)),
        Stmt::Toggle(n, l) => format!("(toggle {} {})", esc(n), loc(l)),
        Stmt::Append(n, e, l) => format!("(append {} {} {})", esc(n), expr(e), loc(l)),
        Stmt::Remove(n, e, l) => format!("(remove {} {} {})", esc(n), expr(e), loc(l)),
        Stmt::SetField(n, i, f, v, l) => {
            format!("(setField {} {} {} {} {})", esc(n), expr(i), esc(f), expr(v), loc(l))
        }
        Stmt::SetIndex(n, i, v, l) => format!("(setIndex {} {} {} {})", esc(n), expr(i), expr(v), loc(l)),
        Stmt::Emit(n, a, _) => format!("(emit {} {})", esc(n), list(a)),
        Stmt::Animate(d, b) => format!("(animate {:x} {})", d.to_bits(), block(b)),
        Stmt::Timer { kind, key, delay, binding, body, loc: l } => {
            let target = match binding {
                TimerBinding::Discard => "discard".into(),
                TimerBinding::Local { name, mutable } => format!("(local {} {mutable})", esc(name)),
                TimerBinding::Assign(n) => format!("(assign {})", esc(n)),
            };
            format!(
                "(timer {} {} {} {target} {} {})",
                timer(*kind),
                opt(key.as_ref()),
                expr(delay),
                block(body),
                loc(l)
            )
        }
        Stmt::CancelTimer(n, l) => format!("(cancel {} {})", esc(n), loc(l)),
        Stmt::IfElse(c, t, o) => format!("(if {} {} {})", expr(c), block(t), block(o)),
        Stmt::Host(n, a, l) => format!("(host {} {} {})", esc(n), loc(l), list(a)),
        Stmt::Local { name, value, mutable, loc: l, declared } => {
            format!("(local {} {} {mutable} {} {})", esc(name), expr(value), loc(l), ty(declared.as_ref()))
        }
        Stmt::Await { name, args, timeout, loc: l } => {
            format!("(await {} {} {} {})", esc(name), loc(l), opt(timeout.as_ref()), list(args))
        }
        Stmt::ForEach { item, index, items, body, loc: l } => {
            format!("(for {} {} {} {} {})", esc(item), name(index.as_ref()), expr(items), block(body), loc(l))
        }
        Stmt::TryCatch { body, error, catch_body, loc: l } => {
            format!("(try {} {} {} {})", block(body), name(error.as_ref()), block(catch_body), loc(l))
        }
        Stmt::CallAction { name, args, loc: l } => format!("(callAction {} {} {})", esc(name), loc(l), list(args)),
        Stmt::Return(e, l) => format!("(return {} {})", opt(e.as_ref()), loc(l)),
    }
}

fn arg(a: &Arg) -> String {
    let value = match &a.value {
        ArgValue::Expr(e) => expr(e),
        ArgValue::Action(b) => format!("(action {})", block(b)),
    };
    format!("(arg {} {value})", name(a.label.as_ref()))
}

fn args(a: &[Arg]) -> String {
    a.iter().map(arg).collect::<Vec<_>>().join(" ")
}

fn views(v: Option<&Vec<View>>) -> String {
    v.map(|v| format!("[{}]", v.iter().map(view).collect::<Vec<_>>().join(" "))).unwrap_or("-".into())
}

fn modifiers(m: &[Modifier]) -> String {
    let items: Vec<String> = m
        .iter()
        .map(|m| format!("(mod {} {} [{}] {})", esc(&m.name), loc(&m.loc), args(&m.args), views(m.views.as_ref())))
        .collect();
    format!("[{}]", items.join(" "))
}

fn view(v: &View) -> String {
    match v {
        View::Call { name, args: a, children, trailing_action, modifiers: m, loc: l } => format!(
            "(view {} {} [{}] {} {} {})",
            esc(name),
            loc(l),
            args(a),
            views(children.as_ref()),
            trailing_action.as_deref().map(block).unwrap_or("-".into()),
            modifiers(m)
        ),
        View::Conditional(c, t, o) => format!("(if {} {} {})", expr(c), views(Some(t)), views(o.as_ref())),
        View::ForEach { item, index, items, key, body, modifiers: m, loc: l } => format!(
            "(for {} {} {} {} {} {} {})",
            esc(item),
            name(index.as_ref()),
            expr(items),
            opt(key.as_ref()),
            views(Some(body)),
            modifiers(m),
            loc(l)
        ),
        View::Local(n, e, l, t) => format!("(let {} {} {} {})", esc(n), expr(e), loc(l), ty(t.as_ref())),
        View::Content => "(content)".into(),
        View::Slot(n, a, body, l) => format!("(slot {} {} {} {})", esc(n), list(a), views(body.as_ref()), loc(l)),
    }
}

fn labelled(a: &[(Option<String>, Expr)]) -> String {
    format!("[{}]", a.iter().map(|(l, e)| format!("({} {})", name(l.as_ref()), expr(e))).collect::<Vec<_>>().join(" "))
}

fn typed(m: &BTreeMap<String, LoomType>) -> String {
    m.iter().map(|(k, t)| format!("({} {})", esc(k), ty(Some(t)))).collect::<Vec<_>>().join(" ")
}

fn dump(f: &FileAst) -> String {
    let mut out = Vec::new();
    for (k, v) in &f.spans {
        out.push(format!("span {k} {v}"));
    }
    out.push(format!("imports {}", set(&f.imports)));
    for m in &f.module_imports {
        out.push(format!("import {} {} {}", esc(&m.path), name(m.alias.as_ref()), loc(&m.loc)));
    }
    out.push(format!("constants {}", set(&f.constant_names)));
    for (k, t) in &f.types {
        let shape = match &t.shape {
            TypeShape::Record(fields) => format!("(record [{}])", typed(fields)),
            TypeShape::Enumeration(cases) => format!("(enum {})", set(cases)),
        };
        out.push(format!(
            "type {} {shape} {} [{}] [{}]",
            esc(k),
            loc(&t.loc),
            typed(&t.payloads),
            names(&t.ordered_cases)
        ));
    }
    for (k, t) in &f.state_types {
        out.push(format!("stateType {} {}", esc(k), ty(Some(t))));
    }
    for (k, t) in &f.function_types {
        out.push(format!(
            "functionTypes {} [{}] {} [{}]",
            esc(k),
            typed(&t.parameters),
            ty(t.result.as_ref()),
            set(&t.generics)
        ));
    }
    for (k, bindings) in &f.func_bindings {
        for b in bindings {
            out.push(format!(
                "binding {} {} {} {} {}",
                esc(k),
                esc(&b.name),
                ty(b.declared.as_ref()),
                expr(&b.value),
                loc(&b.loc)
            ));
        }
    }
    for h in &f.handlers {
        out.push(format!(
            "on {} [{}] {} {} {}",
            esc(&h.name),
            names(&h.params),
            h.exclusive,
            block(&h.body),
            loc(&h.loc)
        ));
    }
    for s in &f.sources {
        out.push(format!("source {} {} {} {}", esc(&s.slot), esc(&s.call), list(&s.args), loc(&s.loc)));
    }
    for m in &f.meta {
        out.push(format!("meta {} {} {}", esc(&m.key), expr(&m.value), loc(&m.loc)));
    }
    for s in &f.shaders {
        out.push(format!("shader {} {} {}", esc(&s.name), esc(&s.source), loc(&s.loc)));
    }
    out.push(format!("title {}", esc(&f.title)));
    for (n, e, l) in &f.state {
        out.push(format!("state {} {} {}", esc(n), expr(e), loc(l)));
    }
    for (k, c) in &f.components {
        let params: Vec<String> = c.params.iter().map(|(n, d)| format!("({} {})", esc(n), opt(d.as_ref()))).collect();
        out.push(format!(
            "component {} {} [{}] {} [{}]",
            esc(k),
            esc(&c.name),
            params.join(" "),
            views(Some(&c.body)),
            typed(&c.param_types)
        ));
    }
    for function in &f.functions {
        out.push(format!(
            "func {} [{}] {} {}",
            esc(&function.name),
            names(&function.params),
            expr(&function.body),
            loc(&function.loc)
        ));
    }
    for (k, a) in &f.action_functions {
        out.push(format!(
            "action {} {} [{}] {} {} {}",
            esc(k),
            esc(&a.name),
            names(&a.params),
            a.is_async,
            block(&a.body),
            loc(&a.loc)
        ));
    }
    for v in &f.voxels {
        out.push(format!("voxels {} {} {}", esc(&v.name), labelled(&v.args), loc(&v.loc)));
    }
    for g in &f.game_assets {
        out.push(format!("asset {} {} {} {}", esc(&g.keyword), esc(&g.name), labelled(&g.args), loc(&g.loc)));
    }
    for r in &f.roots {
        out.push(format!("root {}", view(r)));
    }
    out.join("\n")
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:x}")
}

fn parse(source: &str) -> Result<FileAst, CompileError> {
    let tokens = Lexer::new(source, 0, 1).tokens()?;
    Parser::new(tokens, true).file(false)
}

fn outcome(source: &str) -> String {
    match parse(source) {
        Ok(file) => format!("ok {}", fnv(&dump(&file))),
        Err(error) => format!("{}:{} {}", error.line, error.column, error.message),
    }
}

fn oracle(source: &str) -> String {
    let mut out = vec![match parse(source) {
        Ok(file) => dump(&file),
        Err(error) => format!("error {}:{} {}", error.line, error.column, error.message),
    }];
    let lines: Vec<&str> = source.split('\n').collect();
    for n in 0..lines.len() {
        let head = lines[..n].join("\n");
        let count = lines[n].chars().count();
        let half: String = lines[n].chars().take(count / 2).collect();
        let separator = if n > 0 { "\n" } else { "" };
        out.push(format!("half {n}: {}", outcome(&format!("{head}{separator}{half}"))));
        let mut rest = lines.clone();
        rest.remove(n);
        out.push(format!("drop {n}: {}", outcome(&rest.join("\n"))));
    }
    out.join("\n") + "\n"
}

#[test]
fn parse_trees_and_errors_match_swift() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut checked = 0;
    let mut mismatches = Vec::new();
    for folder in ["swift", "edge"] {
        for entry in fs::read_dir(tests.join("pages").join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "loom") {
                continue;
            }
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let expected = fs::read_to_string(tests.join("parsed").join(format!("{stem}.ast"))).unwrap();
            let actual = oracle(&fs::read_to_string(&path).unwrap());
            for (i, (e, a)) in expected.lines().zip(actual.lines()).enumerate() {
                checked += 1;
                if e != a {
                    mismatches.push(format!("{stem}.ast:{}\n  swift: {e}\n  rust:  {a}", i + 1));
                }
            }
            assert_eq!(expected.lines().count(), actual.lines().count(), "{stem}");
        }
    }
    assert!(checked > 0);
    assert!(
        mismatches.is_empty(),
        "{} of {checked} differ:\n{}",
        mismatches.len(),
        mismatches[..mismatches.len().min(12)].join("\n")
    );
}
