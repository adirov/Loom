use super::{
    navigation::{self, ByPath},
    server::{Host, Local, Open, range},
    text::Text,
};
use crate::{Value, check::Environment, files, fixture, profile};
use loom_compiler::{CompileError, Options};
use loom_wire_bytes::xxhash64;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Default)]
pub(super) struct Report {
    pub revision: Option<u64>,
    pub issues: Vec<Value>,
    saved: Option<Box<(PathBuf, u64)>>,
}

pub(super) type Found = BTreeMap<String, Report>;

pub(super) fn single(uri: String, issues: Vec<Value>) -> Found {
    let report = Report {
        issues,
        ..Report::default()
    };
    BTreeMap::from([(uri, report)])
}

pub(super) fn refresh_saved(reports: &mut BTreeMap<String, Found>) {
    let mut current = BTreeMap::new();
    for (uri, report) in reports.values_mut().flatten() {
        let Some((path, saved)) = report.saved.as_deref() else {
            continue;
        };
        let actual = current.entry(uri).or_insert_with(|| {
            if path.canonicalize().ok()? != *path {
                return None;
            }
            Some(xxhash64(&files::bytes(path, 1 << 20, true).ok()?))
        });
        if actual.as_ref() != Some(saved) {
            *report = Report::default();
        }
    }
}

pub(super) fn issue(text: &Text, error: &CompileError, is_error: bool) -> Value {
    let mut units = 0;
    let mut place = 0..1;
    for (i, whole) in text.as_str().split_inclusive('\n').enumerate() {
        if i == error.line.max(1) as usize - 1 {
            let line = whole.strip_suffix('\n').unwrap_or(whole);
            let line = line.strip_suffix('\r').unwrap_or(line);
            place = loom_compiler::error_range(line, error.column.max(1));
            break;
        }
        units += whole.encode_utf16().count();
    }
    let range = range(text, units + place.start, units + place.end);
    super::server::diagnostic(range, is_error, &error.message)
}

pub(super) fn local(file: &Path, env: &Environment) -> Result<Option<Local>, CompileError> {
    let path = file.with_extension("libraries.json");
    if !path.exists() {
        return Ok(None);
    }
    let (library, manifest) = profile::manifest(&path).map_err(|e| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        CompileError::new(format!("{name}: {e}"), 1, 1)
    })?;
    if env.libraries.has_library(&library.name) {
        return Ok(None);
    }
    let mut libraries = env.libraries.clone();
    libraries.declare(library);
    Ok(Some(Local {
        libraries,
        manifest,
    }))
}

fn module_path<'a>(host: &'a Host, id: &'a str) -> &'a Path {
    host.module_paths
        .get(id)
        .map_or_else(|| Path::new(id), |path| path.as_path())
}

pub(super) fn resolve(
    file: Option<&Path>,
    docs: &ByPath<'_>,
    env: &Environment,
    host: &Host,
    name: &str,
    from: Option<&str>,
) -> Result<loom_compiler::ModuleSource, String> {
    if let Some(path) = host.module_paths.get(name) {
        return Ok(loom_compiler::ModuleSource {
            id: name.into(),
            text: docs.profile_module(path)?,
        });
    }
    let root = files::module_root(file.unwrap_or(Path::new("")));
    let mut module = env.resolve(root, name, from)?;
    if let Some((_, open)) = docs.find(Path::new(&module.id)) {
        module.text = open.text.as_str().into();
    }
    Ok(module)
}

pub(super) fn has_modules(file: Option<&Path>, source: &str, env: &Environment) -> bool {
    file.is_some()
        || !env.modules.is_empty()
            && loom_compiler::parse(source).is_ok_and(|parsed| {
                let mut paths = parsed.module_imports.iter().map(|i| &i.path);
                paths.all(|path| path.starts_with("loom:") || env.modules.contains_key(path))
            })
}

pub(super) fn check(
    uri: &str,
    doc: &Open,
    docs: &BTreeMap<String, Rc<Open>>,
    env: &Environment,
    host: &Host,
    prelude_error: Option<&CompileError>,
) -> (Found, bool) {
    let file = navigation::file(uri);
    let docs = &ByPath::new(docs);
    let name = file
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let source = doc.text.as_str();
    let mut errors = Vec::new();
    let mut stops = false;
    let (local, manifest_error) = match file.as_deref().map(|f| local(f, env)) {
        Some(Ok(local)) => (local, None),
        Some(Err(error)) => (None, Some((true, error))),
        None => (None, None),
    };
    if name.ends_with(".test.loom") || name.ends_with(".mock.loom") {
        let test = name.ends_with(".test.loom");
        match fixture::parse(source, if test { "test" } else { "scenario" }) {
            Err(e) => {
                stops = true;
                errors.push((true, e))
            }
            Ok(blocks) if test => errors.extend(
                blocks
                    .iter()
                    .flat_map(fixture::check)
                    .map(|(row, s)| (true, CompileError::new(s, row, 1))),
            ),
            _ => {}
        }
    } else if prelude_error.is_some() && host.prelude_path.is_some() {
        if let Err(error) = loom_compiler::parse(source) {
            stops = true;
            errors.push((true, error))
        }
    } else {
        let resolve =
            |name: &str, from: Option<&str>| resolve(file.as_deref(), docs, env, host, name, from);
        let options = Options {
            trust: env.trust,
            prelude: env.prelude.as_ref(),
            libraries: local.as_ref().map_or(&env.libraries, |l| &l.libraries),
            source_id: file.as_deref().and_then(Path::to_str),
            resolver: if has_modules(file.as_deref(), source, env) {
                Some(&resolve)
            } else {
                None
            },
            lints: true,
            pixels: false,
        };
        let compiled = match prelude_error {
            Some(error) => Err(error.clone()),
            None => files::check(source, &options, &mut || {
                crate::check::localization::unknown(source, &host.strings, |text, line| {
                    errors.push((true, CompileError::new(text, line, 1)))
                })
            }),
        };
        match compiled {
            Err(e) if e.message == "no views" && e.file.is_none() && files::is_module(source) => {}
            Err(mut e) => {
                e.file = e
                    .file
                    .filter(|file| file != "prelude" && !file.starts_with("prelude/"));
                stops = e.file.is_none() || e.file.as_deref() == options.source_id;
                errors.push((true, e))
            }
            Ok(c) => errors.extend(c.warnings.into_iter().map(|e| (e.strict, e))),
        }
    }
    doc.local.get_or_init(|| local.map(Rc::new));
    if let Some(e) = manifest_error {
        errors.insert(0, e)
    }
    let mut found = single(uri.into(), vec![]);
    let mut closed: BTreeMap<String, Text> = BTreeMap::new();
    for (severity, e) in errors.into_iter().take(500) {
        let target = e
            .file
            .as_deref()
            .filter(|&f| Some(Path::new(f)) != file.as_deref() && f != name);
        let (uri, text) = if let Some(target) = target {
            let target = module_path(host, target);
            if let Some((u, d)) = docs.find(target) {
                (u.to_owned(), &d.text)
            } else {
                let u = navigation::uri(target);
                let text = closed.entry(u.clone()).or_insert_with(|| {
                    let bytes = files::bytes(target, 1 << 20, true);
                    if target.is_absolute()
                        && let Ok(data) = &bytes
                    {
                        found.entry(u.clone()).or_default().saved =
                            Some(Box::new((target.to_owned(), xxhash64(data))));
                    }
                    let body = bytes
                        .and_then(files::module_text)
                        .unwrap_or_else(|_| source.into());
                    Text::new(body)
                });
                (u, &*text)
            }
        } else {
            (uri.into(), &doc.text)
        };
        found
            .entry(uri)
            .or_default()
            .issues
            .push(issue(text, &e, severity))
    }
    (found, stops)
}
