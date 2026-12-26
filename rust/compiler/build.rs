#![forbid(unsafe_code)]
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use std::{env, fs};

const SOURCE: &str = "FEATURES.md";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Language,
    View,
    Modifier,
    Function,
    Library,
}

fn status(cell: &str) -> Option<&'static str> {
    Some(match cell {
        "Supported" => "Supported",
        "Partly" => "Partly",
        "Not yet" => "NotYet",
        _ => return None,
    })
}

fn cells(row: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    for c in row.trim().trim_start_matches('|').trim_end_matches('|').chars() {
        match c {
            '`' => {
                quoted = !quoted;
                cell.push(c);
            }
            '|' if !quoted => cells.push(std::mem::take(&mut cell).trim().to_owned()),
            _ => cell.push(c),
        }
    }
    cells.push(cell.trim().to_owned());
    cells
}

fn names(cell: &str) -> Vec<String> {
    cell.split('`').skip(1).step_by(2).filter(|name| !name.contains(' ')).map(str::to_owned).collect()
}

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    let text = fs::read_to_string(SOURCE).expect("FEATURES.md");
    let mut kind = None;
    let mut tables: BTreeMap<(u8, String), (&'static str, String, usize)> = BTreeMap::new();
    let mut errors = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if let Some(heading) = line.strip_prefix("## ") {
            kind = match heading {
                "Language" => Some(Kind::Language),
                "Views" => Some(Kind::View),
                "Modifiers" => Some(Kind::Modifier),
                "Functions" => Some(Kind::Function),
                _ => None,
            };
            continue;
        }
        if line == "### Loom's libraries" {
            kind = Some(Kind::Library);
            continue;
        }
        let Some(kind) = kind else { continue };
        if !line.starts_with('|') {
            continue;
        }
        let row = cells(line);
        if row.iter().all(|c| c.chars().all(|c| c == '-')) || row.iter().any(|c| c == "Status") {
            continue;
        }
        let (names, status_cell, notes) = match (kind, row.as_slice()) {
            (Kind::Library, [library, functions, status, notes]) => {
                let library = names(library);
                let functions = names(functions);
                let [library] = library.as_slice() else {
                    errors.push(format!("{SOURCE}:{number}: a library row names one library"));
                    continue;
                };
                let names = if functions.is_empty() {
                    vec![format!("{library}.*")]
                } else {
                    functions.iter().map(|f| format!("{library}.{f}")).collect()
                };
                (names, status.as_str(), notes.as_str())
            }
            (Kind::Library, _) => {
                errors.push(format!("{SOURCE}:{number}: a library row has four cells"));
                continue;
            }
            (_, [first, status, notes]) => (names(first), status.as_str(), notes.as_str()),
            _ => {
                errors.push(format!("{SOURCE}:{number}: a row has three cells"));
                continue;
            }
        };
        let Some(status) = status(status_cell) else {
            errors.push(format!("{SOURCE}:{number}: unknown status {status_cell:?}"));
            continue;
        };
        if names.is_empty() {
            continue;
        }
        for name in names {
            let key = (kind as u8, name.clone());
            match tables.get(&key) {
                Some((other, _, line)) if *other != status => {
                    errors.push(format!("{SOURCE}:{number}: {name} is also on line {line}, with another status"));
                }
                Some(_) => {}
                None => {
                    tables.insert(key, (status, notes.to_owned(), number));
                }
            }
        }
    }
    if !errors.is_empty() {
        panic!("{}", errors.join("\n"));
    }
    let mut out = String::new();
    for (kind, table) in [
        (Kind::Language, "LANGUAGE"),
        (Kind::View, "VIEWS"),
        (Kind::Modifier, "MODIFIERS"),
        (Kind::Function, "FUNCTIONS"),
        (Kind::Library, "LIBRARIES"),
    ] {
        writeln!(out, "pub(crate) static {table}: &[Feature] = &[").unwrap();
        for ((k, name), (status, notes, _)) in &tables {
            if *k == kind as u8 {
                writeln!(out, "    Feature {{ name: {name:?}, status: Status::{status}, notes: {notes:?} }},").unwrap();
            }
        }
        writeln!(out, "];").unwrap();
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("features.rs"), out).unwrap();
}
