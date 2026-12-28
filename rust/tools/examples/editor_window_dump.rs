#![forbid(unsafe_code)]

//! The answers of the editor window logic to the command lines of `proof/editor_window.py`, in the format of `proof/editor_window/driver.swift`.

use loom_code_editor::{Access, DocEntry, ParameterDoc};
use loom_tools::{Value, editor_window::*, preview::double_description};
use std::{
    cell::Cell,
    io::{self, BufRead},
    rc::Rc,
};

fn unhex(text: &str) -> String {
    if text == "-" {
        return String::new();
    }
    let bytes: Vec<u8> = (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn hex_text(text: &str) -> String {
    if text.is_empty() {
        "-".into()
    } else {
        text.bytes().map(|b| format!("{b:02x}")).collect()
    }
}

fn bits(x: f64) -> String {
    format!("{:016x}", x.to_bits())
}

fn double(text: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(text, 16).unwrap())
}

fn canonical(value: &Value) -> String {
    match value {
        Value::Null => "N".into(),
        Value::Bool(b) => if *b { "B1" } else { "B0" }.into(),
        Value::Int(i) => format!("I{i}"),
        Value::Double(d) => format!("D{}", bits(*d)),
        Value::String(s) => format!("S{}", hex_text(s)),
        Value::List(items) => format!(
            "L[{}]",
            items.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        Value::Record(record) => {
            let mut pairs: Vec<_> = record
                .iter()
                .map(|(k, v)| (hex_text(k), canonical(v)))
                .collect();
            pairs.sort();
            format!(
                "R{{{}}}",
                pairs
                    .into_iter()
                    .map(|(k, v)| format!("{k}:{v}"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        Value::LongList(_) => "?".into(),
    }
}

fn value(tokens: &mut std::vec::IntoIter<&str>) -> Value {
    let token = tokens.next().unwrap();
    let body = &token[1..];
    match &token[..1] {
        "N" => Value::Null,
        "B" => Value::Bool(body == "1"),
        "I" => Value::Int(body.parse().unwrap()),
        "D" => Value::Double(double(body)),
        "S" => Value::string(&unhex(body)),
        "L" => Value::list((0..body.parse().unwrap()).map(|_| value(tokens)).collect()),
        _ => {
            let mut record = loom_tools::Record::empty();
            for _ in 0..body.parse::<usize>().unwrap() {
                let key = unhex(tokens.next().unwrap());
                record.set(&key, value(tokens));
            }
            Value::Record(record)
        }
    }
}

fn values(text: &str) -> Vec<Value> {
    let mut tokens = text.split('.').collect::<Vec<_>>().into_iter();
    let head = tokens.next().unwrap();
    (0..head[1..].parse().unwrap())
        .map(|_| value(&mut tokens))
        .collect()
}

fn color(c: ColorValue) -> String {
    format!("{:06x}:{}", c.hex, bits(c.alpha))
}

fn palette_line(dark: bool) -> String {
    let named: [(&str, fn(bool) -> ColorValue); 22] = [
        ("chromeBackground", chrome_background),
        ("sidebarBackground", sidebar_background),
        ("editorBackground", editor_background),
        ("gutterBackground", gutter_background),
        ("canvasBackground", canvas_background),
        ("surface", surface),
        ("surfaceStrong", surface_strong),
        ("card", card),
        ("separator", separator),
        ("accent", accent),
        ("listSelection", list_selection),
        ("listSelectionText", list_selection_text),
        ("sectionHeader", section_header),
        ("text", text),
        ("secondary", secondary),
        ("muted", muted),
        ("currentLine", current_line),
        ("bracketFill", bracket_fill),
        ("bracketBorder", bracket_border),
        ("error", error),
        ("warning", warning),
        ("success", success),
    ];
    let first = named
        .iter()
        .map(|(name, f)| format!("{name}={}", color(f(dark))))
        .collect::<Vec<_>>()
        .join(" ");
    let chrome = chrome_colors(dark);
    let mut keys: Vec<_> = chrome.keys().collect();
    keys.sort();
    format!(
        "{first} | {}",
        keys.into_iter()
            .map(|k| format!("{k}={}", color(chrome[k])))
            .collect::<Vec<_>>()
            .join(" ")
    )
}

fn build_tree(spec: &str) -> Vec<Rc<Element>> {
    let mut nodes: Vec<Rc<Element>> = vec![];
    let mut stack: Vec<Rc<Element>> = vec![];
    for item in spec.split(';') {
        let f: Vec<&str> = item.split('/').collect();
        let lazy = (f[5] != "-").then(|| f[5].parse().unwrap());
        let element = Element::with(f[1], &unhex(f[2]), f[3] == "1", f[4] == "1", lazy);
        let depth: usize = f[0].parse().unwrap();
        stack.truncate(depth);
        if let Some(parent) = stack.last() {
            Element::add_child(parent, &element);
        }
        stack.push(element.clone());
        nodes.push(element);
    }
    nodes
}

fn tree_line(spec: &str, limit: i64, detach: Option<usize>) -> String {
    let nodes = build_tree(spec);
    let mut parts = vec![];
    let found = rows(&nodes[0], limit, |element, index, depth| {
        format!(
            "{index},{depth},{},{}",
            hex_text(&label(element)),
            hex_text(&flags(element))
        )
    });
    parts.push(found.join(" "));
    parts.push(
        nodes
            .iter()
            .map(|node| {
                ancestors(node)
                    .iter()
                    .map(|a| hex_text(&label(a)))
                    .collect::<Vec<_>>()
                    .join(">")
            })
            .collect::<Vec<_>>()
            .join(" "),
    );
    let retained = |nodes: &[Rc<Element>]| {
        (0..nodes.len())
            .map(|i| {
                let marks: String = (0..nodes.len())
                    .map(|r| {
                        if retained_selection(Some(&nodes[i]), Some(&nodes[r]))
                            .is_some_and(|kept| Rc::ptr_eq(&kept, &nodes[i]))
                        {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect();
                format!("{marks}n")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    parts.push(retained(&nodes));
    if let Some(detach) = detach {
        Element::detach(&nodes[detach]);
        parts.push(retained(&nodes));
    }
    parts.join(" | ")
}

fn model_line(ops: &str) -> String {
    let mut roots: Vec<Option<Rc<Element>>> = vec![
        Some(Element::new("vstack", "")),
        Some(Element::new("vstack", "")),
        None,
    ];
    let mut model = EditorTreeModel::new();
    let mut out = vec![];
    for op in ops.split('/') {
        let f: Vec<&str> = op.split(',').collect();
        let slot: usize = f[1].parse().unwrap();
        match f[0] {
            "r" => {
                let evaluated = Cell::new(false);
                let generation = (f[2] != "-").then(|| f[2].parse().unwrap());
                let offscreen = f[3] == "1";
                let result = model.reload(roots[slot].as_ref(), generation, || {
                    evaluated.set(true);
                    offscreen
                });
                out.push(format!(
                    "{}{}",
                    if result == Reload::Cells {
                        "cells"
                    } else {
                        "hier"
                    },
                    if evaluated.get() { "+e" } else { "" }
                ));
            }
            "i" => {
                let result = model.initial_expansion(roots[slot].as_ref());
                out.push(result.map_or("nil".to_string(), |found| {
                    let index = roots
                        .iter()
                        .position(|r| r.as_ref().is_some_and(|r| Rc::ptr_eq(r, &found)));
                    format!("root{}", index.map_or(-1, |i| i as i64))
                }));
            }
            _ => {
                if slot < 2 {
                    roots[slot] = Some(Element::new("vstack", ""));
                }
                out.push("x".into());
            }
        }
    }
    out.join(" ")
}

// The kinds are those of `LoomDocEntry.Kind`; the editor's `DocEntry` names a kind as its badge reads, which is "enum" for `enumCase`.
fn badge_kind(raw: &str) -> String {
    if raw == "enumCase" {
        "enum".into()
    } else {
        raw.into()
    }
}

fn raw_kind(badge: &str) -> String {
    if badge == "enum" {
        "enumCase".into()
    } else {
        badge.into()
    }
}

fn entry(text: &str) -> BrowserEntry {
    let f: Vec<&str> = text.split(':').collect();
    let parameters = if f[7] == "-" {
        vec![]
    } else {
        f[7].split('+')
            .map(|item| {
                let p: Vec<&str> = item.split('~').collect();
                ParameterDoc {
                    name: unhex(p[0]),
                    type_name: (p[1] != "-").then(|| unhex(p[1])),
                    default_value: (p[2] != "-").then(|| unhex(p[2])),
                    optional: p[3] == "1",
                    summary: None,
                }
            })
            .collect()
    };
    let access = match f[3] {
        "p" => Some(Access::Public),
        "u" => Some(Access::User),
        "a" => Some(Access::App),
        _ => None,
    };
    BrowserEntry {
        doc: DocEntry {
            name: unhex(f[0]),
            kind: badge_kind(f[2]),
            parameters,
            return_type: (f[8] != "-").then(|| unhex(f[8])),
            access,
            permission: (f[4] != "-").then(|| unhex(f[4])),
            summary: unhex(f[5]),
        },
        qualified_name: unhex(f[1]),
        insert_template: (f[6] != "-").then(|| unhex(f[6])),
    }
}

fn sections(text: &str) -> Vec<Section> {
    if text == "-" {
        return vec![];
    }
    text.split(';')
        .map(|item| {
            let f: Vec<&str> = item.split('.').collect();
            Section {
                title: unhex(f[0]),
                library_name: (f[2] != "-").then(|| unhex(f[2])),
                imported: f[1] == "1",
                items: if f[3] == "-" {
                    vec![]
                } else {
                    f[3].split('|').map(entry).collect()
                },
            }
        })
        .collect()
}

fn describe(outcome: Outcome) -> String {
    match outcome {
        Outcome::None => "none".into(),
        Outcome::Changed => "changed".into(),
        Outcome::Close => "close".into(),
        Outcome::Insert {
            entry,
            missing_import,
        } => {
            format!(
                "insert:{}:{}:{}",
                hex_text(&entry.qualified_name),
                raw_kind(&entry.doc.kind),
                missing_import.map_or("~".to_string(), |m| hex_text(&m))
            )
        }
    }
}

fn selection(pair: Option<(BrowserEntry, Option<String>)>) -> String {
    pair.map_or("nil".into(), |(entry, missing)| {
        format!(
            "{}:{}:{}",
            hex_text(&entry.qualified_name),
            raw_kind(&entry.doc.kind),
            missing.map_or("~".to_string(), |m| hex_text(&m))
        )
    })
}

fn state(browser: &LibraryBrowserState) -> String {
    format!(
        "rows={} rev={} sel={} q={} f={}",
        browser.rows().len(),
        browser.revision(),
        browser.selected_row(),
        hex_text(&browser.query),
        browser
            .filter_tab()
            .map_or("nil".to_string(), |t| t.to_string())
    )
}

/// What the stub of `DocDetail` in `proof/editor_window/tools_stub.swift` makes of an entry.
fn page(entry: &BrowserEntry) -> DocPage {
    let doc = &entry.doc;
    let labels = doc
        .parameters
        .iter()
        .map(ParameterDoc::display_label)
        .collect::<Vec<_>>()
        .join(", ");
    let trust = match (doc.permission.as_deref(), doc.access) {
        (Some(permission), access) if !permission.is_empty() => Some(
            if let Some(access) = access.filter(|&a| a != Access::Public) {
                format!("{permission} · {}", access.name())
            } else {
                permission.to_string()
            },
        ),
        (_, access) => access.map(|a| a.name().to_string()),
    };
    DocPage {
        title: entry.qualified_name.clone(),
        kind: Badge {
            text: doc.kind.clone(),
            tint: tint_of_kind(&doc.kind),
        },
        trust: trust.map(|text| Badge {
            text,
            tint: tint_of_access(doc.access, doc.permission.as_deref()),
        }),
        category: raw_kind(&doc.kind).to_uppercase(),
        signature: format!("{}({labels})", doc.name),
        body: doc.summary.clone(),
        parameters: (!doc.parameters.is_empty())
            .then(|| vec![TextRun::new(&labels, Face::Code, Ink::Primary)]),
        returns: doc.return_type.as_ref().map(|result| {
            vec![
                TextRun::new(result, Face::Code, Ink::Secondary),
                TextRun {
                    underlined: true,
                    ..TextRun::new(
                        if result.is_empty() { "" } else { "!" },
                        Face::StrongCode,
                        Ink::Accent,
                    )
                },
                TextRun::new("?", Face::Plain, Ink::Tertiary),
            ]
        }),
        example: entry.insert_template.clone(),
        snippet: doc.permission.clone(),
    }
}

fn filter_of(name: &str) -> Filter {
    match name {
        "all" => Filter::All,
        "libraries" => Filter::Libraries,
        "prelude" => Filter::Prelude,
        "stdlib" => Filter::Stdlib,
        "views" => Filter::Views,
        "modifiers" => Filter::Modifiers,
        _ => Filter::Timers,
    }
}

fn browser_line(ops: &str) -> String {
    let mut browser = LibraryBrowserState::default();
    let mut canned: Vec<Section> = vec![];
    let mut out = vec![];
    for op in ops.split('/') {
        let f: Vec<&str> = op.split(',').collect();
        match f[0] {
            "L" => {
                if f[4] != "=" {
                    canned = sections(f[4]);
                }
                browser.has_module_resolver = f[3] == "1";
                let previous = if f[5] == "1" {
                    browser.selected().map(|s| s.0)
                } else {
                    None
                };
                let current = canned.clone();
                out.push(
                    browser
                        .reload(
                            f[1] == "1",
                            f[2] == "1",
                            previous.as_ref(),
                            move |_, _, _| current,
                        )
                        .to_string(),
                );
            }
            "H" => {
                if f[4] != "=" {
                    canned = sections(f[4]);
                }
                let current = canned.clone();
                out.push(describe(browser.handle(
                    &unhex(f[1]),
                    &values(f[2]),
                    f[3] == "1",
                    move |_, _, _| current,
                )));
            }
            "C" => out.push(browser.clear_search().to_string()),
            "F" => out.push(browser.select_filter(f[1].parse().unwrap()).to_string()),
            "S" => out.push(browser.select(f[1].parse().unwrap()).to_string()),
            "K" => out.push(selection(browser.selection_at(f[1].parse().unwrap()))),
            "I" => out.push(selection(
                browser
                    .selected()
                    .and_then(|s| browser.insertion(&s.0, f[1].parse().unwrap())),
            )),
            "N" => out.push(
                browser
                    .find_row(
                        &unhex(f[1]),
                        (f[2] != "-").then(|| badge_kind(f[2])).as_deref(),
                    )
                    .map_or("nil".to_string(), |r| r.to_string()),
            ),
            "W" => {
                browser.source = unhex(f[1]);
                browser.query = unhex(f[2]);
                browser.filter = filter_of(f[3]);
                out.push("w".into());
            }
            "T" => out.push(hex_text(&insert_title(
                (f[1] != "-").then(|| unhex(f[1])).as_deref(),
            ))),
            "P" => out.push(hex_text(&snippet(
                &entry(f[3]),
                &unhex(f[1]),
                f[2].parse().unwrap(),
            ))),
            "V" => {
                let dark = f[1] == "1";
                let all: Vec<_> = browser
                    .list_values(dark)
                    .into_iter()
                    .chain(browser.document_values(dark, page))
                    .collect();
                out.push(
                    all.iter()
                        .map(|(name, v)| format!("{name}={}", canonical(v)))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
            _ => out.push("?".into()),
        }
        out.push(format!("{{{}}}", state(&browser)));
    }
    out.push(hex_text(&browser.visible_entry_names().join("\n")));
    out.join(" ")
}

fn main() {
    let _ = double_description;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "PAL" => println!("{}", palette_line(f[1] == "1")),
            "PH" => println!(
                "{}",
                parse_hex(&unhex(f[1])).map_or("nil".to_string(), |c| format!(
                    "{:06x}:{}",
                    c.hex,
                    bits(c.alpha)
                ))
            ),
            "FH" => println!(
                "{}",
                hex_text(&format_hex(
                    double(f[1]),
                    double(f[2]),
                    double(f[3]),
                    double(f[4])
                ))
            ),
            "LP" => println!(
                "{}",
                hex_text(&literal_prefix(
                    &values(&format!("A1.{}", f[2]))[0],
                    f[1].parse().unwrap()
                ))
            ),
            "TR" => println!(
                "{}",
                tree_line(
                    f[1],
                    f[2].parse().unwrap(),
                    (f[3] != "-").then(|| f[3].parse().unwrap())
                )
            ),
            "TM" => println!("{}", model_line(f[1])),
            "LB" => println!("{}", browser_line(f[1])),
            _ => println!("?"),
        }
    }
}
