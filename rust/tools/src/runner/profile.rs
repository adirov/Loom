use super::{
    Fonts, Prepared, Screen,
    bench::{can_scroll, resident},
    compiled, prepare,
};
use crate::{
    Record, Value,
    arguments::{Arguments, OPTIONS},
    cost::Site,
    files, json,
    protocol::object,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::{DebugSymbols, Document, NodeKind, PropKey, PropValue};
use loom_runtime::{
    display::Display,
    probe::{Count, Counts, Probe},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Instant,
};

const PHASES: [&str; 3] = ["open", "update", "scroll"];

struct Phase {
    millis: f64,
    memory: Option<i64>,
    elements: i64,
    leaves: i64,
    draws: i64,
    distance: f64,
}

struct Row {
    name: String,
    kind: &'static str,
    site: Option<Site>,
    count: Count,
}

struct Table {
    evaluations: u64,
    calls: u64,
    millis: f64,
    rows: Vec<Row>,
}

pub fn command(args: &[String]) -> Result<String, String> {
    command_with_fonts(args, Fonts::Fixed)
}

pub fn command_with_fonts(args: &[String], fonts: Fonts) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend(["--scenario", "--top"]);
    let parsed = Arguments::parse("profile", args, &options, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    parsed.require("profile", 1..=1)?;
    let file = files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let name = parsed
        .values
        .get("--scenario")
        .copied()
        .unwrap_or("default");
    let scenarios = Scenarios::load(&file)?;
    let mut scenario = scenarios.resolve(name)?.clone();
    let source = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let (compiled, libraries) = compiled(&file, &source, &configured.env, true)?;
    let symbols = compiled.symbols.unwrap_or_default();
    scenario.validate(&compiled.document, &libraries)?;
    if scenario.update.is_empty() {
        scenario.update = first_change(&compiled.document, &scenario.state);
    }
    let page = prepare(
        compiled.document,
        &libraries,
        &configured.env,
        Default::default(),
    )?;
    let mut tables = Vec::new();
    let probe = Probe::start();
    walk(&page, &scenario, &mut |phase| {
        let counts = probe.take();
        if phase {
            tables.push(table(&counts, &page.compiled, &symbols, &file));
        }
    })?;
    drop(probe);
    let phases = walk(&page, &scenario, &mut |_| {})?;
    let top = match parsed.values.get("--top") {
        None => 15,
        Some(top) => top
            .parse::<i64>()
            .ok()
            .filter(|&top| top > 0)
            .ok_or("--top takes a positive number")? as usize,
    };
    if !parsed.json {
        return Ok(summary(&phases, &tables, top));
    }
    let mut text = String::new();
    json::write_value(&report(name, &scenario, &phases, &tables), &mut text);
    Ok(text)
}

pub(super) fn secret_slots(document: &Document) -> BTreeSet<usize> {
    document
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::TextField)
        .filter(|node| {
            node.props.iter().any(|prop| {
                prop.key == PropKey::Secure
                    && !matches!(&prop.value, PropValue::Constant(v) if !v.is_truthy())
            })
        })
        .filter_map(|node| {
            node.props
                .iter()
                .rev()
                .find_map(|prop| match (prop.key, &prop.value) {
                    (PropKey::Binding, PropValue::Binding(slot)) => Some(*slot as usize),
                    _ => None,
                })
        })
        .collect()
}

fn first_change(document: &Document, state: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let secrets = secret_slots(document);
    document
        .state
        .iter()
        .enumerate()
        .filter(|(index, _)| !secrets.contains(index))
        .find_map(|(_, slot)| {
            let changed = match state.get(&*slot.name).unwrap_or(&slot.initial) {
                Value::Bool(value) => Value::Bool(!value),
                Value::String(text) => Value::string(&format!("{text} …")),
                Value::Int(value) => Value::Int(value.checked_add(1)?),
                _ => return None,
            };
            Some((slot.name.to_string(), changed))
        })
        .into_iter()
        .collect()
}

fn walk(
    page: &Prepared<'_>,
    scenario: &Scenario,
    mark: &mut dyn FnMut(bool),
) -> Result<Vec<Phase>, String> {
    let mut display = Display::default();
    let mut memory = resident();
    let mut start = Instant::now();
    Screen::run(page, scenario, |screen| {
        let mut phases = Vec::new();
        for name in PHASES {
            let mut draws = 0;
            let mut distance = 0.;
            if name == "update" {
                for action in &scenario.actions {
                    screen.action(action)?
                }
                mark(false);
            }
            if name != "open" {
                memory = resident();
                start = Instant::now();
            }
            if name == "update" && !scenario.update.is_empty() {
                screen.set(&scenario.update)?
            }
            if name == "scroll" {
                distance = scroll(screen, &mut |screen| {
                    draws += i64::from(screen.draw(&mut display));
                })?;
            } else {
                draws += i64::from(screen.draw(&mut display));
            }
            let millis = start.elapsed().as_secs_f64() * 1000.;
            mark(true);
            let memory = memory
                .zip(resident())
                .map(|(before, after)| ((after - before) * 1024.) as i64);
            let (elements, leaves) = elements(screen);
            phases.push(Phase {
                millis,
                memory,
                elements,
                leaves,
                draws,
                distance,
            });
        }
        Ok(phases)
    })
}

fn scroll(screen: &mut Screen<'_>, draw: &mut dyn FnMut(&mut Screen<'_>)) -> Result<f64, String> {
    let kinds = [NodeKind::Scroll as u8, NodeKind::Hscroll as u8];
    let nodes = screen.runtime.instances();
    let Some(mut at) = (0..nodes.len())
        .filter(|&i| kinds.contains(&nodes[i].kind))
        .find(|&i| can_scroll(screen, i))
    else {
        return Ok(0.);
    };
    let identity = nodes[at].identity;
    let before = screen.viewport.position(at);
    let step = if before >= screen.viewport.furthest(at) {
        -37.
    } else {
        37.
    };
    for _ in 0..8 {
        if let Some(e) = screen.viewport.page.element(at) {
            screen.viewport.page.follow_scroll(e, step);
        }
        screen.layout()?;
        draw(screen);
        at = screen
            .follow(at, identity)
            .ok_or("the scrolled element is gone")?;
    }
    Ok((screen.viewport.position(at) - before).abs())
}

fn elements(screen: &Screen<'_>) -> (i64, i64) {
    let nodes = screen.runtime.instances();
    let mut parents = vec![false; nodes.len()];
    for node in nodes {
        if let Some(parent) = node.parent {
            parents[parent as usize] = true;
        }
    }
    let transparent = [
        NodeKind::Bind as u8,
        NodeKind::Conditional as u8,
        NodeKind::ForEach as u8,
        NodeKind::Group as u8,
    ];
    let shown = (0..nodes.len())
        .filter(|&i| !transparent.contains(&nodes[i].kind) && screen.viewport.active(i));
    shown.fold((0, 0), |(all, leaves), i| {
        (all + 1, leaves + i64::from(!parents[i]))
    })
}

fn table(counts: &Counts, document: &Document, symbols: &DebugSymbols, file: &Path) -> Table {
    let mut owners = BTreeMap::new();
    for (index, node) in document.nodes.iter().enumerate() {
        for prop in &node.props {
            if let PropValue::Expr(expression) | PropValue::Binding(expression) = prop.value {
                owners
                    .entry(expression)
                    .or_insert((index as i32, node.kind, prop.key));
            }
        }
    }
    let mut calls = 0;
    let mut rows = Vec::new();
    for (index, &count) in counts.expressions.iter().enumerate() {
        if count.calls == 0 {
            continue;
        }
        let expression = index as i32;
        let owner = owners.get(&expression);
        let component = owner.and_then(|(node, ..)| {
            let call = symbols.node_calls.get(node)?;
            symbols.calls.get(usize::try_from(*call).ok()?)
        });
        let (name, kind, site) = if let Some(symbol) = symbols.expressions.get(&expression) {
            calls += count.calls - count.evaluations;
            let kind = if symbol.is_lambda {
                "lambda"
            } else {
                "function"
            };
            (symbol.name.clone(), kind, Some(&symbol.site))
        } else if let Some((node, kind, key)) = owner {
            let mut name = format!("{}.{}", kind.name(), key.name());
            if let Some(component) = component {
                name += &format!(" in {}", component.name);
            }
            let site = symbols.node_sites.get(node);
            (name, "expression", site.or(component.map(|c| &c.site)))
        } else {
            (format!("expression #{index}"), "expression", None)
        };
        rows.push(Row {
            name,
            kind,
            site: site.map(|site| Site::new(site, file)),
            count,
        });
    }
    rows.sort_by_key(|row| Reverse((row.count.own_nanos, row.count.calls)));
    Table {
        evaluations: counts.evaluations,
        calls,
        millis: millis(counts.nanos),
        rows,
    }
}

fn millis(nanos: u64) -> f64 {
    nanos as f64 / 1e6
}

fn summary(phases: &[Phase], tables: &[Table], top: usize) -> String {
    let mut lines = Vec::new();
    for ((name, phase), table) in PHASES.iter().zip(phases).zip(tables) {
        let memory = phase.memory.map_or("n/a".into(), |bytes| {
            format!("{:+.0}", bytes as f64 / 1024.)
        });
        lines.push(format!(
            "{name}  n/a instructions  {:.2} ms  {} elements ({} flat)  {} evaluations  {memory} KiB",
            phase.millis, phase.elements, phase.leaves, table.evaluations
        ));
    }
    lines.push("instructions n/a: this command has no instruction counter".into());
    for (name, table) in PHASES.iter().zip(tables) {
        lines.push(format!(
            "\n{name}: {} evaluations, {} function calls, {:.3} ms evaluating",
            table.evaluations, table.calls, table.millis
        ));
        if table.rows.is_empty() {
            continue;
        }
        lines.push("      self ms   total ms    calls  evals  name".into());
        for row in table.rows.iter().take(top) {
            let site = row.site.as_ref().map_or(String::new(), |site| {
                format!("  {}:{}:{}", site.file, site.line, site.column)
            });
            lines.push(format!(
                "  {:9.3}  {:9.3}  {:7}  {:5}  {}{site}",
                millis(row.count.own_nanos),
                millis(row.count.total_nanos),
                row.count.calls,
                row.count.evaluations,
                row.name
            ));
        }
        if table.rows.len() > top {
            lines.push(format!("  … {} more", table.rows.len() - top));
        }
    }
    lines.join("\n")
}

fn report(name: &str, scenario: &Scenario, phases: &[Phase], tables: &[Table]) -> Value {
    let count = |value: u64| Value::Int(value as i64);
    let nothing = || Value::Record(Record::empty());
    let measured = PHASES.iter().zip(phases).zip(tables);
    let phases = measured.map(|((name, phase), table)| {
        object([
            ("name", Value::string(name)),
            ("milliseconds", Value::Double(phase.millis)),
            (
                "memoryDeltaBytes",
                phase.memory.map_or(Value::Null, Value::Int),
            ),
            ("layers", Value::Int(phase.elements)),
            ("flatLayers", Value::Int(phase.leaves)),
            ("evaluations", count(table.evaluations)),
            ("renderPasses", Value::Int(phase.draws)),
            ("elementEvaluations", nothing()),
            ("dirtyCauses", nothing()),
            ("renderCauses", nothing()),
            ("scrollDistance", Value::Double(phase.distance)),
        ])
    });
    let functions = PHASES.iter().zip(tables).map(|(name, table)| {
        let rows = table.rows.iter().map(|row| {
            let mut fields = Record::from_pairs([
                ("name".into(), Value::string(&row.name)),
                ("kind".into(), Value::string(row.kind)),
                ("calls".into(), count(row.count.calls)),
                ("evaluations".into(), count(row.count.evaluations)),
                ("selfMs".into(), Value::Double(millis(row.count.own_nanos))),
                ("totalMs".into(), Value::Double(millis(row.count.total_nanos))),
            ]);
            if let Some(site) = &row.site {
                let place = object([
                    ("file", Value::string(&site.file)),
                    ("line", Value::Int(site.line.into())),
                    ("column", Value::Int(site.column.into())),
                ]);
                fields.set("site", place);
            }
            Value::Record(fields)
        });
        object([
            ("label", Value::string(name)),
            ("evaluations", count(table.evaluations)),
            ("functionCalls", count(table.calls)),
            ("evaluationMs", Value::Double(table.millis)),
            ("rows", Value::list(rows.collect())),
        ])
    });
    let slots = scenario.update.keys().map(|slot| Value::string(slot));
    object([
        ("ok", Value::Bool(true)),
        ("scenario", Value::string(name)),
        ("instrumentationAvailable", Value::Bool(false)),
        ("updateSlots", Value::list(slots.collect())),
        ("phases", Value::list(phases.collect())),
        ("functions", Value::list(functions.collect())),
        ("faults", Value::list(vec![])),
    ])
}
