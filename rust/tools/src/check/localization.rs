use super::{Issue, Report};
use std::{collections::HashMap, path::Path};

pub(super) fn check(
    source: &str,
    file: &Path,
    strings: &HashMap<String, String>,
    report: &mut Report,
) {
    unknown(source, strings, |text, line| {
        let mut issue = Issue::new(file, "error", text);
        issue.line = Some(line);
        report.issues.push(issue);
    })
}

pub(crate) fn unknown(
    source: &str,
    strings: &HashMap<String, String>,
    mut found: impl FnMut(String, u32),
) {
    if strings.is_empty() || !(source.contains("l10n") || source.contains("tr")) {
        return;
    }
    let _ = loom_compiler::source_index::scan(
        source,
        |key, line| {
            if !strings.contains_key(key) {
                found(format!("unknown localization key {key}"), line);
            }
        },
        |_| {},
    );
}
