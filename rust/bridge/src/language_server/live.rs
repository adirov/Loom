use loom_compiler::{Record, Value, json, language::Fields};
#[cfg(feature = "language-server")]
use loom_tools::live::{LiveChange, LiveRules};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../../tools/src/live/paths.rs"]
mod paths;
#[cfg(not(feature = "language-server"))]
#[path = "../../../tools/src/live/rules.rs"]
mod rules;
#[cfg(not(feature = "language-server"))]
use rules::{LiveChange, LiveRules};

fn index_value(index: &BTreeMap<String, String>) -> Value {
    Value::Record(Record::from_pairs(
        index
            .iter()
            .map(|(name, path)| (name.as_str().into(), Value::string(path))),
    ))
}

fn list(strings: impl IntoIterator<Item = String>) -> Value {
    Value::list(strings.into_iter().map(|s| Value::string(&s)).collect())
}

fn response(request: &Value) -> Option<Value> {
    let path = |key| request.string(key).map(str::to_owned);
    let rules = LiveRules {
        theme_path: path("theme"),
        prelude_path: path("prelude"),
        libraries_path: path("libraries"),
        prelude_families_directory: path("families"),
    };
    let action = request.string("action")?;
    let index = || Some(rules.index_sources(Path::new(request.string("root")?)));
    if action == "index" {
        return Some(index_value(&index()?));
    }
    let names = |key| {
        request
            .field(key)
            .as_list()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<BTreeSet<_>>>()
    };
    let changes = names("changes")?;
    if action == "watch" {
        return Some(list(
            changes.into_iter().filter(|file| rules.is_watched(file)),
        ));
    }
    let flag = |key| matches!(request.field(key), Value::Bool(true));
    let change = LiveChange::new(&changes, flag("rescan"), &rules);
    let mut result = Record::empty();
    if action == "effects" {
        result.set("reloadsPrelude", Value::Bool(change.reloads_prelude));
        result.set("reloadsLibraries", Value::Bool(change.reloads_libraries));
        result.set("reloadsAppearance", Value::Bool(change.reloads_appearance));
        result.set("reloadsMocks", Value::Bool(change.reloads_mocks));
    } else if action == "plan" {
        let old = request.field("index").as_record()?;
        let paths = old
            .iter()
            .map(|(_, file)| file.as_str().map(str::to_owned))
            .collect::<Option<_>>()?;
        let next = if change.needs_index(&paths) {
            let files = index()?;
            result.set("index", index_value(&files));
            Some(files)
        } else {
            None
        };
        let location = |id: &str| {
            next.as_ref()
                .and_then(|files| files.get(id))
                .cloned()
                .or_else(|| old.get(id)?.as_str().map(str::to_owned))
        };
        let sources = change.source_ids(location);
        let dependents = names("imports")?
            .into_iter()
            .filter(|id| location(id).is_some_and(|path| change.touches_imports(&path)))
            .collect();
        let (compile, retry) = change.recompiles(
            &names("known")?,
            &sources,
            &dependents,
            flag("librariesChanged"),
        );
        result.set("sources", list(sources));
        result.set("compile", list(compile));
        result.set("retry", list(retry));
    } else {
        return None;
    }
    Some(Value::Record(result))
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let mut text = String::new();
    json::write_value(&response(request).ok_or("invalid live request")?, &mut text);
    Ok(text)
}
