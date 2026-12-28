use crate::{
    Record, Value,
    arguments::{Arguments, Configured, OPTIONS},
    files,
    protocol::{Fields, encode, object},
};
use loom_compiler::{
    ActionOp, Document, Options,
    syntax::{Component, View},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    rc::Rc,
};

type Names = BTreeSet<String>;
type Edges = BTreeMap<&'static str, Names>;

fn calls(views: &[View], names: &mut Names) {
    for view in views {
        match view {
            View::Conditional(_, yes, no) => {
                calls(yes, names);
                if let Some(no) = no {
                    calls(no, names)
                }
            }
            View::ForEach { body, .. } | View::Slot(_, _, Some(body), _) => calls(body, names),
            View::Call {
                name,
                children,
                modifiers,
                ..
            } => {
                names.insert(name.clone());
                if let Some(body) = children {
                    calls(body, names)
                }
                for m in modifiers {
                    if let Some(body) = &m.views {
                        calls(body, names)
                    }
                }
            }
            _ => {}
        }
    }
}

type Components = BTreeMap<String, Rc<Component>>;
fn used(
    source: &str,
    file: &Path,
    resolve: loom_compiler::Resolver<'_>,
    prelude: &Components,
) -> Names {
    let mut names = Names::new();
    let Ok(ast) = loom_compiler::parse(source) else {
        return names;
    };
    let mut local = ast.components;
    let mut remaining = 4 << 20;
    for import in &ast.module_imports {
        if let Ok(module) = resolve(&import.path, file.to_str()) {
            if module.text.len() > remaining {
                break;
            }
            remaining -= module.text.len();
            if let Ok(module) = loom_compiler::parse(&module.text) {
                for (name, c) in module.components {
                    let key = import
                        .alias
                        .as_ref()
                        .map(|prefix| format!("{prefix}.{name}"))
                        .unwrap_or(name);
                    local.entry(key).or_insert(c);
                }
            }
        }
    }
    let mut pending = Names::new();
    calls(&ast.roots, &mut pending);
    while let Some(name) = pending.pop_first() {
        if let Some(c) = local.get(&name).or_else(|| prelude.get(&name))
            && names.insert(name)
        {
            calls(&c.body, &mut pending)
        }
    }
    names
}

fn effects(ops: &[ActionOp], doc: &Document, writes: &mut Names, actions: &mut Names) {
    for op in ops {
        use ActionOp::*;
        match op {
            Set { slot, .. }
            | Append { slot, .. }
            | Remove { slot, .. }
            | Toggle { slot }
            | SetField { slot, .. }
            | SetIndex { slot, .. } => {
                if let Some(state) = doc.state.get(*slot as usize) {
                    writes.insert(state.name.to_string());
                }
            }
            Host { function, .. } | AwaitHost { function, .. } => {
                if let Some(f) = doc.functions.get(*function as usize) {
                    actions.insert(f.to_string());
                }
            }
            AwaitGroup { branches, .. } => {
                for b in branches {
                    if let Some(f) = doc.functions.get(b.function as usize) {
                        actions.insert(f.to_string());
                    }
                }
            }
            Animate { ops, .. } | Timer { ops, .. } => effects(ops, doc, writes, actions),
            IfElse {
                then, otherwise, ..
            } => {
                effects(then, doc, writes, actions);
                effects(otherwise, doc, writes, actions)
            }
            _ => {}
        }
    }
}

fn edges(doc: &Document, components: Names, config: &Configured) -> Edges {
    let mut actions = Names::new();
    let mut writes = Names::new();
    for action in &doc.actions {
        effects(&action.ops, doc, &mut writes, &mut actions)
    }
    let contracts = components
        .iter()
        .filter(|n| {
            config.profile.as_ref().is_some_and(|p| {
                p.contracts
                    .values()
                    .any(|c| c.string("name") == Some(n.as_str()))
            })
        })
        .cloned()
        .collect();
    Edges::from([
        ("contracts", contracts),
        ("components", components),
        (
            "sources",
            doc.sources
                .iter()
                .filter_map(|s| {
                    doc.functions
                        .get(s.function as usize)
                        .map(ToString::to_string)
                })
                .collect(),
        ),
        ("actions", actions),
        ("writes", writes),
        (
            "state",
            doc.state.iter().map(|s| s.name.to_string()).collect(),
        ),
        (
            "functions",
            doc.functions.iter().map(ToString::to_string).collect(),
        ),
        (
            "libraries",
            doc.functions
                .iter()
                .filter_map(|s| s.split('.').next().map(str::to_owned))
                .collect(),
        ),
        (
            "handlers",
            doc.handlers.iter().map(|h| h.name.to_string()).collect(),
        ),
    ])
}

fn compile(file: &Path, config: &Configured, prelude: &Components) -> Result<Edges, String> {
    let env = &config.env;
    let text = String::from_utf8(files::bytes(file, 1 << 20, true)?).map_err(|e| e.to_string())?;
    let source = text.trim_start_matches('\u{feff}');
    let libraries = super::registry(file, env)?;
    let root = files::module_root(file);
    let resolve = |name: &str, from: Option<&str>| env.resolve(root, name, from);
    let options = Options {
        libraries: &libraries,
        trust: env.trust,
        prelude: env.prelude.as_ref(),
        resolver: Some(&resolve),
        source_id: file.to_str(),
        lints: false,
        pixels: false,
    };
    let compiled = loom_compiler::compile(source, &options).map_err(|e| e.to_string())?;
    Ok(edges(
        &compiled.document,
        used(source, file, &resolve, prelude),
        config,
    ))
}

fn definitions(config: &Configured, allow_overrides: bool) -> Components {
    config
        .prelude
        .as_ref()
        .and_then(|(_, source)| {
            let tokens = loom_compiler::Lexer::new(source, 0, 1).tokens().ok()?;
            loom_compiler::Parser::new(tokens, false)
                .file(allow_overrides)
                .ok()
        })
        .map(|ast| ast.components)
        .unwrap_or_default()
}

type Usage = Option<Vec<&'static str>>;
fn scan(
    parsed: &Arguments,
    config: &Configured,
    pages: &[&Path],
    query: &str,
    limit: usize,
    workers: usize,
    allow_overrides: bool,
) -> Result<Vec<Usage>, String> {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    const FIELDS: [&str; 6] = [
        "components",
        "contracts",
        "sources",
        "actions",
        "functions",
        "libraries",
    ];
    let next = AtomicUsize::new(0);
    let hits = AtomicUsize::new(0);
    let worker = |config: &Configured| {
        let prelude = definitions(config, allow_overrides);
        let mut results = vec![];
        while hits.load(Relaxed) < limit {
            let i = next.fetch_add(1, Relaxed);
            let Some(file) = pages.get(i) else { break };
            let result = compile(file, config, &prelude).ok().map(|graph| {
                let matched: Vec<_> = FIELDS
                    .into_iter()
                    .filter(|&key| graph[key].contains(query))
                    .collect();
                if !matched.is_empty() {
                    hits.fetch_add(1, Relaxed);
                }
                matched
            });
            results.push((i, result))
        }
        results
    };
    let mut results = std::thread::scope(|scope| {
        let mut handles = vec![];
        for _ in 1..workers.min(pages.len().div_ceil(16)) {
            handles.push(
                std::thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, || parsed.environment().map(|config| worker(&config)))
                    .map_err(|e| e.to_string())?,
            );
        }
        let mut results = worker(config);
        for handle in handles {
            results.extend(handle.join().map_err(|_| "graph worker stopped")??)
        }
        Ok::<_, String>(results)
    })?;
    results.sort_unstable_by_key(|(i, _)| *i);
    Ok(results.into_iter().map(|(_, v)| v).collect())
}

pub fn command(args: &[String]) -> Result<String, String> {
    run(args, 5, usize::MAX)
}
fn run(args: &[String], workers: usize, batch: usize) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend(["--limit", "--offset"]);
    let parsed = Arguments::parse("graph", args, &options, &[])?;
    parsed.require("graph", 1..=1)?;
    let query = parsed.words[0];
    let integer = |name: &str, default: &str| {
        parsed
            .values
            .get(name)
            .copied()
            .unwrap_or(default)
            .parse::<i64>()
            .map_err(|_| format!("{name} takes an integer"))
    };
    let limit = integer("--limit", "80")?.min(200);
    let offset = integer("--offset", "0")?;
    let config = parsed.environment()?;
    let root = config.root.as_deref().ok_or("A project root is required")?;
    let files = files::screens(root, true);
    let page = Page {
        query,
        limit,
        offset,
        workers,
        batch,
        allow_overrides: false,
    };
    slice(&parsed, || Ok(&config), &files, page).map(|v| encode(&v))
}

pub(crate) struct Page<'a> {
    pub query: &'a str,
    pub limit: i64,
    pub offset: i64,
    pub workers: usize,
    pub batch: usize,
    pub allow_overrides: bool,
}

pub(crate) fn slice<'a>(
    parsed: &Arguments,
    configure: impl FnOnce() -> Result<&'a Configured, String>,
    files: &BTreeMap<String, std::path::PathBuf>,
    page: Page,
) -> Result<Value, String> {
    let Page {
        query,
        limit,
        offset,
        workers,
        batch,
        allow_overrides,
    } = page;
    if query.is_empty() || limit <= 0 || !(0..=1_000_000).contains(&offset) {
        return Err("Expected a graph query, a positive limit and a nonnegative offset".into());
    }
    let limit = limit as usize;
    let offset = offset as usize;
    let mut output = Record::empty();
    if parsed.json {
        output.set("ok", Value::Bool(true))
    }
    if let Some(file) = files.get(query) {
        let config = configure()?;
        let edges = compile(file, config, &definitions(config, allow_overrides))?;
        output.set("screen", Value::string(query));
        output.set("symbols", Value::Bool(!edges["components"].is_empty()));
        for (key, values) in edges {
            if values.len() > offset + limit {
                output.set("next", Value::Int((offset + limit) as i64))
            }
            output.set(
                key,
                Value::list(
                    values
                        .iter()
                        .skip(offset)
                        .take(limit)
                        .map(|s| Value::string(s))
                        .collect(),
                ),
            )
        }
    } else {
        let mut users = vec![];
        let mut failed = vec![];
        let mut errors = 0;
        let mut scanned = 0;
        let pages = files
            .values()
            .skip(offset)
            .take(batch)
            .map(|p| p.as_path())
            .collect::<Vec<_>>();
        let scanned_pages = if pages.is_empty() {
            Vec::new()
        } else {
            match configure() {
                Ok(config) => scan(
                    parsed,
                    config,
                    &pages,
                    query,
                    limit,
                    workers,
                    allow_overrides,
                )?,
                Err(_) => vec![None; pages.len()],
            }
        };
        for (name, usage) in files.keys().skip(offset).zip(scanned_pages) {
            scanned += 1;
            let Some(used) = usage else {
                errors += 1;
                if failed.len() < 10 {
                    failed.push(Value::string(name))
                }
                continue;
            };
            if !used.is_empty() {
                users.push(object([
                    ("screen", Value::string(name)),
                    (
                        "edges",
                        Value::list(used.into_iter().map(Value::string).collect()),
                    ),
                ]));
                if users.len() == limit {
                    break;
                }
            }
        }
        output.set("query", Value::string(query));
        output.set("users", Value::list(users));
        output.set("scanned", Value::Int(scanned as i64));
        if errors > 0 {
            output.set("errors", Value::Int(errors));
            output.set("unavailable", Value::list(failed))
        }
        if offset + scanned < files.len() {
            output.set("next", Value::Int((offset + scanned) as i64))
        }
    }
    Ok(Value::Record(output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json, protocol::Fields};
    #[test]
    fn pages_are_the_same_with_any_worker_count() {
        let root = std::env::temp_dir().join(format!("graph-pages-{}", std::process::id()));
        let folder = root.join("packages/Shop/Sources/Shop/Loom");
        std::fs::create_dir_all(&folder).unwrap();
        for i in (0..140).rev() {
            let source = if i % 7 == 0 {
                "VStack { Text( }"
            } else if i % 3 == 0 {
                "component Tag(label) { Text(label) }\nTag(label: \"a\")"
            } else {
                "Text(\"b\")"
            };
            std::fs::write(folder.join(format!("screen{}.loom", 100 + i)), source).unwrap()
        }
        let page = |workers, offset: i64, limit: usize| {
            run(
                &[
                    "Tag".into(),
                    "--repo".into(),
                    root.display().to_string(),
                    "--limit".into(),
                    limit.to_string(),
                    "--offset".into(),
                    offset.to_string(),
                ],
                workers,
                90,
            )
        };
        let pages = |workers, limit| {
            let mut output = vec![];
            let mut offset = 0;
            loop {
                let text = page(workers, offset, limit).unwrap();
                let next = json::parse(&text).unwrap().integer("next");
                output.push(text);
                let Some(n) = next else { break };
                assert!(n > offset);
                offset = n
            }
            output
        };
        for limit in [1, 5, 200] {
            let expected = pages(1, limit);
            assert!(expected.len() > 1);
            for workers in [2, 6] {
                assert_eq!(pages(workers, limit), expected)
            }
        }
        assert!(page(6, -1, 1).is_err());
        assert_eq!(
            json::parse(&page(6, 500, 1).unwrap())
                .unwrap()
                .integer("scanned"),
            Some(0)
        );
        std::fs::remove_dir_all(root).unwrap()
    }
}
