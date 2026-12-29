use crate::{cost::Cost, docs::quote, fixture, runner::Fonts};
use loom_compiler::{CompileError, Options, Prelude, ThemeVocabulary, Trust, libraries::Libraries};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) mod localization;
use crate::repair::{Change, Findings, Fix, repair};

#[derive(Clone, Debug)]
struct Issue {
    file: PathBuf,
    severity: &'static str,
    message: String,
    line: Option<u32>,
    column: Option<u32>,
    fix: Option<Fix>,
}

impl Issue {
    fn new(file: &Path, severity: &'static str, message: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            severity,
            message: message.into(),
            line: None,
            column: None,
            fix: None,
        }
    }

    fn compiler(file: &Path, severity: &'static str, error: CompileError) -> Self {
        let foreign = error.file.is_some();
        Self {
            file: error
                .file
                .map(PathBuf::from)
                .map(crate::files::report_path)
                .unwrap_or_else(|| file.into()),
            severity,
            message: error.message,
            line: Some(error.line),
            column: Some(error.column),
            fix: if foreign { None } else { error.fix.map(|f| *f) },
        }
    }

    fn place(&self) -> String {
        let mut place = self.file.display().to_string();
        if let Some(line) = self.line {
            place.push_str(&format!(":{line}"));
            if let Some(column) = self.column.filter(|&c| c > 0) {
                place.push_str(&format!(":{column}"))
            }
        }
        format!("{place} {}", self.message)
    }

    fn json(&self) -> String {
        let mut fields = Vec::new();
        if let Some(column) = self.column {
            fields.push(format!("\"column\":{column}"))
        }
        fields.push(format!("\"file\":{}", quote(&self.file.to_string_lossy())));
        if let Some(line) = self.line {
            fields.push(format!("\"line\":{line}"))
        }
        fields.push(format!("\"message\":{}", quote(&self.message)));
        if self.fix.is_some() {
            fields.push("\"repairable\":true".into())
        }
        fields.push(format!("\"severity\":{}", quote(self.severity)));
        format!("{{{}}}", fields.join(","))
    }
}

#[derive(Default)]
pub struct Report {
    files: usize,
    checked: usize,
    sidecars: usize,
    nodes: usize,
    issues: Vec<Issue>,
    repaired: Vec<Issue>,
    changes: Vec<Change>,
    costs: BTreeMap<PathBuf, Cost>,
    budgets: BTreeMap<PathBuf, crate::budget::Budget>,
    regressions: BTreeMap<PathBuf, Vec<String>>,
}

fn path_order(a: &Path, b: &Path) -> std::cmp::Ordering {
    loom_strings::key_order(&a.to_string_lossy(), &b.to_string_lossy())
}

impl Report {
    pub fn ok(&self) -> bool {
        self.issues.iter().all(|i| i.severity != "error")
    }

    pub(crate) fn use_report_paths(&mut self, paths: &BTreeMap<PathBuf, PathBuf>) {
        if paths.is_empty() {
            return;
        }
        fn relabel<T>(entries: &mut BTreeMap<PathBuf, T>, paths: &BTreeMap<PathBuf, PathBuf>) {
            *entries = std::mem::take(entries)
                .into_iter()
                .map(|(file, value)| (paths.get(&file).cloned().unwrap_or(file), value))
                .collect();
        }
        for issue in self.issues.iter_mut().chain(&mut self.repaired) {
            if let Some(path) = paths.get(&issue.file) {
                if let Some(old) = issue.file.to_str()
                    && let Some(rest) = issue.message.strip_prefix(old)
                    && rest.starts_with(": ")
                {
                    issue.message = format!("{}{rest}", path.display());
                }
                issue.file.clone_from(path);
            }
        }
        relabel(&mut self.costs, paths);
        relabel(&mut self.budgets, paths);
        relabel(&mut self.regressions, paths);
    }

    pub fn json(&self) -> String {
        self.formatted(false)
    }

    pub fn host_report(&self, fix: bool, dry: bool) -> String {
        let edits = |issues: &[Issue]| {
            let fixes = issues
                .iter()
                .map(|issue| match &issue.fix {
                    None => "null".into(),
                    Some(fix) => {
                        let edits = fix
                            .0
                            .iter()
                            .map(|edit| {
                                format!(
                                    r#"{{"offset":{},"old":{},"new":{}}}"#,
                                    edit.offset,
                                    quote(&edit.old),
                                    quote(&edit.new)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(",");
                        format!("[{edits}]")
                    }
                })
                .collect::<Vec<String>>()
                .join(",");
            format!("[{fixes}]")
        };
        format!(
            r#"{{"message":{},"report":{},"details":{},"fixes":{},"repairs":{}}}"#,
            quote(&self.text(fix, dry)),
            self.json(),
            self.formatted(true),
            edits(&self.issues),
            edits(&self.repaired)
        )
    }

    fn formatted(&self, detailed: bool) -> String {
        let cost = match self.costs.len() {
            0 => String::new(),
            1 if !detailed => format!(
                ",\"cost\":{}",
                self.costs.values().next().unwrap().json(true)
            ),
            _ => {
                let mut costs: Vec<_> = self.costs.iter().collect();
                costs.sort_unstable_by(|a, b| path_order(a.0, b.0));
                format!(
                    ",\"cost\":{{{}}}",
                    costs
                        .into_iter()
                        .map(|(path, cost)| format!(
                            "{}:{}",
                            quote(&path.to_string_lossy()),
                            cost.json(detailed || self.regressions.contains_key(path))
                        ))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
        };
        let extra = |key: &str, mut values: Vec<(&PathBuf, String)>| {
            if values.is_empty() {
                return String::new();
            }
            values.sort_unstable_by(|a, b| path_order(a.0, b.0));
            let body = if !detailed && self.costs.len() == 1 {
                values[0].1.clone()
            } else {
                format!(
                    "{{{}}}",
                    values
                        .into_iter()
                        .map(|(file, v)| format!("{}:{v}", quote(&file.to_string_lossy())))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            };
            format!(",{}:{body}", quote(key))
        };
        let limits = extra(
            "costLimit",
            self.budgets
                .iter()
                .map(|(f, b)| (f, b.cost_json()))
                .collect(),
        );
        let sources = extra(
            "costLimitSource",
            self.budgets
                .keys()
                .map(|f| {
                    (
                        f,
                        quote(
                            &f.with_extension("budget.json")
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy(),
                        ),
                    )
                })
                .collect(),
        );
        let regressions = extra(
            "costRegressions",
            self.regressions
                .iter()
                .map(|(f, items)| {
                    (
                        f,
                        format!(
                            "[{}]",
                            items.iter().map(|s| quote(s)).collect::<Vec<_>>().join(",")
                        ),
                    )
                })
                .collect(),
        );
        if detailed {
            return format!(
                "{{\"checked\":{}{cost}{limits}{sources}{regressions}}}",
                self.checked
            );
        }
        let (diff, repaired) = if self.repaired.is_empty() {
            (String::new(), String::new())
        } else {
            (
                format!(",\"diff\":{}", quote(&self.diff())),
                format!(
                    ",\"repaired\":[{}]",
                    self.repaired
                        .iter()
                        .map(Issue::json)
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            )
        };
        format!(
            "{{\"checked\":{}{cost}{limits}{sources}{regressions}{diff},\"files\":{},\"issues\":[{}],\"nodes\":{},\"ok\":{}{repaired}}}",
            self.checked,
            self.files,
            self.issues
                .iter()
                .map(Issue::json)
                .collect::<Vec<_>>()
                .join(","),
            self.nodes,
            self.ok()
        )
    }

    pub fn text(&self, fix: bool, dry: bool) -> String {
        let mut lines = Vec::new();
        if fix {
            let files = self
                .repaired
                .iter()
                .map(|i| &i.file)
                .collect::<HashSet<_>>()
                .len();
            lines.push(format!(
                "{} {} findings in {files} files",
                if dry {
                    "--fix would repair"
                } else {
                    "Repaired"
                },
                self.repaired.len()
            ));
            for i in self.repaired.iter().take(12) {
                lines.push(format!(
                    "  {}:{}:{}",
                    i.file.display(),
                    i.line.unwrap_or(0),
                    i.column.unwrap_or(0)
                ))
            }
            if dry && !self.changes.is_empty() {
                lines.push(self.diff())
            }
        }
        let errors = self.issues.iter().filter(|i| i.severity == "error").count();
        let skipped = self
            .issues
            .iter()
            .filter(|i| i.severity == "skipped")
            .count();
        let count = if self.sidecars == 0 {
            String::new()
        } else {
            format!(
                " ({} screens, {} sidecars)",
                self.files - self.sidecars,
                self.sidecars
            )
        };
        let skipped_text = if skipped == 0 {
            String::new()
        } else {
            format!(", {skipped} skipped")
        };
        lines.push(format!(
            "Checked {}/{} files{count}, {errors} errors, {} warnings{skipped_text}",
            self.checked,
            self.files,
            self.issues.len() - errors - skipped
        ));
        let n = self.issues.iter().filter(|i| i.fix.is_some()).count();
        if n > 0 {
            lines.push(format!(
                "--fix can repair {n}, {} need a person",
                self.issues.len() - skipped - n
            ))
        }
        let ranked = self
            .issues
            .iter()
            .filter(|i| i.severity == "error")
            .chain(self.issues.iter().filter(|i| i.severity != "error"));
        let mut sources = BTreeMap::new();
        for issue in ranked.take(12) {
            let mut line = issue.place();
            if issue.fix.is_some() {
                line.push_str(" [--fix repairs this]")
            }
            if let (Some(row), Some(col)) = (issue.line, issue.column)
                && col > 0
            {
                let text = sources
                    .entry(&issue.file)
                    .or_insert_with(|| fs::read_to_string(&issue.file).unwrap_or_default());
                if let Some(excerpt) = loom_compiler::excerpt(text, row, col, 96) {
                    for part in excerpt.lines() {
                        line.push_str("\n    ");
                        line.push_str(part);
                    }
                }
            }
            lines.push(line);
        }
        for (file, cost) in self
            .costs
            .iter()
            .filter(|(file, _)| self.costs.len() == 1 || self.regressions.contains_key(*file))
        {
            lines.push(cost.text(&file.to_string_lossy()));
            lines.extend(cost.top.iter().map(|c| c.text()));
        }
        lines.join("\n")
    }
}

pub mod discovery;
pub use discovery::input_files;
use discovery::{is_sidecar, sidecar_screen, groups};

pub struct Environment {
    pub strings: std::collections::HashMap<String, String>,
    pub modules: BTreeMap<String, String>,
    pub libraries: Libraries,
    pub prelude: Option<Prelude>,
    pub trust: Trust,
    pub fonts: Fonts,
    pub themes: Arc<[(String, crate::theme_export::Decoded)]>,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            libraries: Libraries::standard(),
            prelude: None,
            modules: BTreeMap::new(),
            strings: Default::default(),
            trust: Trust::App,
            fonts: Fonts::Fixed,
            themes: Arc::default(),
        }
    }
}

impl Environment {
    pub fn resolve(
        &self,
        root: &Path,
        name: &str,
        importer: Option<&str>,
    ) -> Result<loom_compiler::ModuleSource, String> {
        self.resolve_observing(root, name, importer, &|_| {})
    }

    pub(crate) fn resolve_observing(
        &self,
        root: &Path,
        name: &str,
        importer: Option<&str>,
        observe: &dyn Fn(&Path),
    ) -> Result<loom_compiler::ModuleSource, String> {
        if let Some(text) = self.modules.get(name) {
            return Ok(loom_compiler::ModuleSource {
                id: name.into(),
                text: text.clone(),
            });
        }
        crate::files::module_observing(root, name, importer, observe)
    }

    fn examine(
        &self,
        file: &Path,
        text: &str,
        all: &HashSet<&Path>,
        theme: Option<&ThemeVocabulary>,
        report: &mut Report,
        previous: &mut Option<(PathBuf, loom_compiler::Document)>,
    ) -> Result<(), Issue> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with(".test.loom") {
            let tests =
                fixture::parse(text, "test").map_err(|e| Issue::compiler(file, "error", e))?;
            if tests.is_empty() {
                return Err(Issue::new(file, "error", "expected at least one test"));
            }
            let before = report.issues.len();
            for (line, message) in tests.iter().flat_map(fixture::check) {
                report.issues.push(Issue {
                    line: Some(line),
                    ..Issue::new(file, "error", message)
                });
            }
            if report.issues.len() == before {
                report.checked += 1
            }
            return Ok(());
        }
        let is_mock = is_sidecar(file);
        let screen = if is_mock {
            sidecar_screen(file)
        } else {
            file.into()
        };
        let manifest = screen.with_extension("libraries.json");
        let mut local;
        let libraries = if manifest.exists() {
            let library =
                crate::profile::library(&manifest).map_err(|e| Issue::new(file, "error", e))?;
            if self.libraries.has_library(&library.name) {
                &self.libraries
            } else {
                local = self.libraries.clone();
                local.declare(library);
                &local
            }
        } else {
            &self.libraries
        };
        let root = crate::files::module_root(&screen);
        let resolve = |name: &str, importer: Option<&str>| self.resolve(root, name, importer);
        let options = Options {
            trust: self.trust,
            prelude: self.prelude.as_ref(),
            libraries,
            resolver: Some(&resolve),
            source_id: screen.to_str(),
            lints: true,
            pixels: false,
        };
        if is_mock {
            if previous.as_ref().is_none_or(|(p, _)| p != &screen) {
                let source = fs::read_to_string(&screen)
                    .map_err(|e| Issue::new(file, "error", crate::files::read_error(&screen, e)))?;
                match loom_compiler::check_with_assets(
                    source.strip_prefix('\u{feff}').unwrap_or(&source),
                    &options,
                    &|name| crate::files::text_resource(&screen, name),
                    &|name, importer| {
                        crate::files::module_file(root, name, importer).map(|(_, bytes)| bytes)
                    },
                    &mut || {},
                ) {
                    Ok(c) => *previous = Some((screen.clone(), c.document)),
                    Err(_) if all.contains(screen.as_path()) => {
                        return Err(Issue::new(
                            file,
                            "skipped",
                            format!(
                                "skipped: {} does not compile",
                                screen.file_name().unwrap_or_default().to_string_lossy()
                            ),
                        ));
                    }
                    Err(e) => return Err(Issue::compiler(&screen, "error", e)),
                }
            }
            let doc = &previous.as_ref().unwrap().1;
            crate::scenario::Scenarios::load(&screen)
                .and_then(|s| s.validate(doc, libraries))
                .map_err(|e| Issue::new(file, "error", e))?;
            report.checked += 1;
            return Ok(());
        }
        *previous = None;
        let compiled = match loom_compiler::check_with_assets_and_theme(
            text,
            &options,
            &|name| crate::files::text_resource(file, name),
            &|name, importer| {
                crate::files::module_file(root, name, importer).map(|(_, bytes)| bytes)
            },
            theme,
            &mut || localization::check(text, file, &self.strings, report),
        ) {
            Ok(c) => c,
            Err(e)
                if e.message == "no views" && e.file.is_none() && crate::files::is_module(text) =>
            {
                report.checked += 1;
                return Ok(());
            }
            Err(e) => return Err(Issue::compiler(file, "error", e)),
        };
        report.issues.extend(
            compiled
                .warnings
                .into_iter()
                .map(|e| Issue::compiler(file, if e.strict { "error" } else { "warning" }, e)),
        );
        report.nodes += compiled.document.nodes.len();
        let cost = Cost::estimate(&compiled.document, |i| {
            let site = compiled.symbols.as_ref()?.node_sites.get(&(i as i32))?;
            Some(crate::cost::Site::new(site, file))
        });
        let presentation = compiled
            .document
            .meta
            .get("presentation")
            .and_then(|v| v.as_str())
            .unwrap_or("screen");
        let budget = crate::budget::Budget::load(&file.with_extension("budget.json"), presentation)
            .map_err(|e| Issue::new(file, "error", e))?;
        if !budget.costs.is_empty() {
            let over = budget.regressions(&cost);
            if !over.is_empty() {
                report.issues.extend(
                    over.iter()
                        .map(|s| Issue::new(file, "warning", format!("screen cost budget: {s}"))),
                );
                report.regressions.insert(file.into(), over);
            }
            report.budgets.insert(file.into(), budget);
        }
        report.costs.insert(file.into(), cost);
        *previous = Some((screen, compiled.document));
        report.checked += 1;
        Ok(())
    }

    pub fn check(&self, path: &Path) -> Result<Report, String> {
        self.run(path, false, false)
    }
    pub fn run(&self, path: &Path, fix: bool, dry: bool) -> Result<Report, String> {
        let folder = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        self.run_files(&input_files(path)?, folder, fix, dry)
    }
    pub fn run_files(
        &self,
        paths: &[PathBuf],
        folder: &Path,
        fix: bool,
        dry: bool,
    ) -> Result<Report, String> {
        self.run_files_with_theme(paths, folder, fix, dry, None)
    }

    pub fn run_files_with_theme(
        &self,
        paths: &[PathBuf],
        folder: &Path,
        fix: bool,
        dry: bool,
        theme: Option<&ThemeVocabulary>,
    ) -> Result<Report, String> {
        let all = paths.iter().map(PathBuf::as_path).collect();
        let mut report = Report::default();
        let mut ordered;
        let mut remaining = paths;
        if fix && paths.len() > 1 && paths.iter().any(|p| is_sidecar(p)) {
            ordered = paths.to_vec();
            ordered.sort_by_cached_key(|path| {
                if is_sidecar(path) {
                    (sidecar_screen(path), true)
                } else {
                    (path.clone(), false)
                }
            });
            remaining = &ordered;
        }
        for group in groups(remaining, fix) {
            let file = &group[0];
            let source = fs::read_to_string(file);
            let examine = |override_text: Option<&str>| {
                let mut part = Report {
                    files: group.len(),
                    sidecars: group.iter().filter(|p| is_sidecar(p)).count(),
                    ..Default::default()
                };
                let mut previous = None;
                for path in group {
                    let read;
                    let text = if path == file {
                        match override_text {
                            Some(s) => Ok(s),
                            None => source.as_deref(),
                        }
                    } else if path.to_string_lossy().ends_with(".test.loom") {
                        read = fs::read_to_string(path);
                        read.as_deref()
                    } else {
                        Ok("")
                    };
                    let result = text
                        .map_err(|e| Issue::new(path, "error", e.to_string()))
                        .and_then(|s| {
                            self.examine(
                                path,
                                s.strip_prefix('\u{feff}').unwrap_or(s),
                                &all,
                                theme,
                                &mut part,
                                &mut previous,
                            )
                        });
                    if let Err(issue) = result {
                        part.issues.push(issue)
                    }
                }
                part
            };
            let mut part = examine(None);
            if fix
                && !is_sidecar(file)
                && !part.fixes().is_empty()
                && let Ok(before) = &source
            {
                let original = before.strip_prefix('\u{feff}').unwrap_or(before);
                let mut known = part.issues.clone();
                let (after, checked, fixed) = repair(original, part, |next| {
                    let current = examine(Some(next));
                    known.extend(current.issues.iter().cloned());
                    current
                });
                part = checked;
                if after != original {
                    let change = Change::new(file, before.clone(), after.into_owned());
                    for fix in fixed {
                        if let Some(i) = known.iter().position(|i| i.fix.as_ref() == Some(&fix)) {
                            part.repaired.push(known.remove(i))
                        }
                    }
                    part.changes.push(change)
                }
            }
            report.add(part);
        }
        let mut unique = HashSet::new();
        report.issues.retain(|i| unique.insert(i.place()));
        if !dry {
            for change in &report.changes {
                if let Err(e) = change.write(folder) {
                    report.issues.push(Issue::new(
                        &change.path,
                        "error",
                        format!("--fix wrote nothing to this file: {e}"),
                    ));
                    report.repaired.retain(|i| i.file != change.path)
                }
            }
        }
        Ok(report)
    }
}

impl Report {
    fn add(&mut self, other: Self) {
        self.files += other.files;
        self.checked += other.checked;
        self.sidecars += other.sidecars;
        self.nodes += other.nodes;
        self.issues.extend(other.issues);
        self.costs.extend(other.costs);
        self.budgets.extend(other.budgets);
        self.regressions.extend(other.regressions);
        self.repaired.extend(other.repaired);
        self.changes.extend(other.changes);
    }
    fn diff(&self) -> String {
        self.changes
            .iter()
            .map(|c| c.diff.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}
impl Findings for Report {
    fn total(&self) -> usize {
        self.issues.len()
    }
    fn has_error(&self) -> bool {
        !self.ok()
    }
    fn fixes(&self) -> Vec<&Fix> {
        self.issues.iter().filter_map(|i| i.fix.as_ref()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_compiler::Edit;

    fn sample_error(file: Option<&str>) -> CompileError {
        let mut error = CompileError::new("timeline warning", 3, 9);
        error.file = file.map(str::to_owned);
        error.fix = Some(Box::new(Fix(vec![Edit {
            offset: 12,
            old: "keyframes".into(),
            new: "opacity(0).keyframes".into(),
        }])));
        error
    }

    #[test]
    fn compiler_issue_strips_fix_for_foreign_file_and_keeps_local_fix() {
        let screen = Path::new("screen.loom");
        let foreign = Issue::compiler(screen, "warning", sample_error(Some("module.loom")));
        assert_eq!(foreign.file, PathBuf::from("module.loom"));
        assert!(foreign.fix.is_none());
        assert!(!foreign.json().contains("\"repairable\":true"));

        let local = Issue::compiler(screen, "warning", sample_error(None));
        assert_eq!(local.file, PathBuf::from("screen.loom"));
        assert!(local.fix.is_some());
        assert!(local.json().contains("\"repairable\":true"));
    }
}
