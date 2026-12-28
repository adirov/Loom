//! Answers the lines of `proof/live/change.swift` with `LiveChange` and `LiveRules`.

use std::collections::BTreeSet;
use std::io::BufRead;

use loom_tools::live::{LiveChange, LiveRules};

fn text(hex: &str) -> String {
    let hex = &hex[1..];
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn optional(field: &str) -> Option<String> {
    (field != "~").then(|| text(field))
}

fn list(field: &str) -> Vec<String> {
    if field == "-" {
        Vec::new()
    } else {
        field.split(',').map(text).collect()
    }
}

fn hex(value: &str) -> String {
    value.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn hexed<'a>(values: impl IntoIterator<Item = &'a String>) -> String {
    let values: Vec<String> = values.into_iter().map(|value| hex(value)).collect();
    if values.is_empty() {
        "-".into()
    } else {
        values.join(",")
    }
}

fn bit(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

fn main() {
    let mut out = String::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields: Vec<&str> = line.split(' ').collect();
        let rules = LiveRules {
            theme_path: optional(fields[1]),
            prelude_path: optional(fields[2]),
            libraries_path: optional(fields[3]),
            prelude_families_directory: optional(fields[4]),
        };
        let rescan = fields[0] == "1";
        let changes = list(fields[5]);
        let indexed: BTreeSet<String> = list(fields[6]).into_iter().collect();
        let locations: Vec<(String, String)> = list(fields[7])
            .into_iter()
            .map(|entry| {
                let (id, path) = entry.split_once('\t').unwrap();
                (id.to_string(), path.to_string())
            })
            .collect();
        let source = text(fields[8]);
        let known: BTreeSet<String> = list(fields[9]).into_iter().collect();
        let dependents: BTreeSet<String> = list(fields[10]).into_iter().collect();
        let libraries_changed = fields[11] == "1";
        let change = LiveChange::new(&changes.iter().cloned().collect(), rescan, &rules);
        let ids = change.source_ids(|id| {
            locations
                .iter()
                .rev()
                .find(|(key, _)| key == id)
                .map(|(_, path)| path.clone())
        });
        let (next, retrying) = change.recompiles(&known, &ids, &dependents, libraries_changed);
        let mut sorted_ids = ids.clone();
        sorted_ids.sort();
        let mut sorted_changes = changes.clone();
        sorted_changes.sort();
        let parts = [
            format!(
                "{}{}{}{}",
                bit(change.reloads_prelude),
                bit(change.reloads_libraries),
                bit(change.reloads_appearance),
                bit(change.reloads_mocks)
            ),
            hexed(&change.sources),
            bit(change.needs_index(&indexed)).to_string(),
            hexed(&sorted_ids),
            bit(change.touches_imports(&source)).to_string(),
            hexed(&next),
            hexed(&retrying),
            sorted_changes
                .iter()
                .map(|path| {
                    format!(
                        "{}{}",
                        bit(rules.is_watched(path)),
                        bit(rules.is_prelude_family(path))
                    )
                })
                .collect::<Vec<_>>()
                .join(","),
            sorted_changes
                .iter()
                .map(|path| {
                    format!(
                        "{}{}{}{}",
                        bit(LiveRules::is_strings(path)),
                        bit(LiveRules::is_mock(path)),
                        bit(LiveRules::is_screen_source(path)),
                        bit(LiveRules::contains_build_directory(path))
                    )
                })
                .collect::<Vec<_>>()
                .join(","),
        ];
        out.push_str(&parts.join(" "));
        out.push('\n');
    }
    print!("{out}");
}
