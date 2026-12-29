#![forbid(unsafe_code)]

use crate::{
    Value,
    arguments::{Arguments, Configured},
    check::Environment,
    files, json,
    protocol::{Fields, encode},
};
use loom_compiler::{Prelude, libraries::Library};
use std::{fmt::Write, fs, path::Path};

pub(super) fn desktop(args: &Arguments<'_>) -> Result<Configured, String> {
    let mut setup = args.environment_from(Environment::default(), |_, _| {})?;
    let Some((path, source)) = &mut setup.prelude else {
        return Ok(setup);
    };
    if setup.env.trust == loom_compiler::Trust::App
        && args.values.contains_key("--prelude")
        && let Some(root) = path.as_deref().and_then(Path::parent)
    {
        if let Some(declarations) = resource(root, "TelegramLibraries.json")? {
            telegram(root, source, &mut setup.env, &declarations)?;
        }
        expand(source);
    }
    setup.env.prelude = Some(Prelude::parse(source).map_err(|e| e.to_string())?);
    Ok(setup)
}

fn telegram(
    root: &Path,
    source: &mut String,
    env: &mut Environment,
    declarations: &Value,
) -> Result<(), String> {
    for entry in declarations
        .as_list()
        .ok_or("expected a list of libraries")?
    {
        if entry.string("scope") != Some("host") {
            let library = Library::from_json(&encode(entry))?;
            env.libraries.declare_if_absent(library);
        }
    }
    for (name, text) in sources(root, "modules")? {
        env.modules
            .entry(format!("telegram:{name}"))
            .or_insert(text);
    }
    if source.lines().any(|line| line.starts_with("//@family ")) {
        return Ok(());
    }
    let families = sources(root, "families")?;
    if !families.is_empty() {
        source.push('\n');
        if let Some(catalog) = resource(root, "contracts.json")? {
            forward(source, &catalog)?;
        }
        for (name, text) in families {
            write!(source, "\n//@family {name}\n{text}").unwrap();
        }
    }
    Ok(())
}

fn resource(root: &Path, name: &str) -> Result<Option<Value>, String> {
    if !root.join(name).try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let data = files::bytes(&files::profile_path(root, name)?, 16 << 20, false)?;
    json::read(&data, 2_000_000, 48, true)
        .map(Some)
        .ok_or_else(|| format!("{name}: invalid JSON"))
}

fn sources(root: &Path, folder: &str) -> Result<Vec<(String, String)>, String> {
    if !root.join(folder).is_dir() {
        return Ok(Vec::new());
    }
    let dir = files::profile_path(root, folder)?;
    let mut sources = Vec::new();
    let mut left: usize = 16 << 20;
    for file in fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let file = file.map_err(|e| e.to_string())?.file_name();
        let Some(file) = file.to_str() else { continue };
        let Some(name) = file.strip_suffix(".loom") else {
            continue;
        };
        let path = files::profile_path(&dir, file)?;
        let text = String::from_utf8(files::bytes(&path, left.min(1 << 20), true)?)
            .map_err(|_| format!("{}: expected UTF-8", path.display()))?;
        left -= text.len();
        sources.push((name.to_owned(), text.replace("\r\n", "\n")));
    }
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(sources)
}

fn forward(source: &mut String, catalog: &Value) -> Result<(), String> {
    let links = catalog
        .field("contracts")
        .as_record()
        .ok_or("expected a contracts object")?;
    for (name, link) in links.iter() {
        let (Some(base), Some(params)) = (link.string("base"), link.field("parameters").as_list())
        else {
            continue;
        };
        let base = links
            .get(base)
            .and_then(|v| v.string("component"))
            .unwrap_or(base);
        let name = link.string("component").unwrap_or(name);
        let mut parameters = Vec::new();
        let mut args = Vec::new();
        for param in params {
            let param = param.as_str().ok_or("expected a parameter name")?;
            parameters.push(param);
            let key = param.split([' ', '=', ':']).next().unwrap();
            let mapped = link.field("map").string(key).unwrap_or(key);
            args.push(format!("{mapped}: {key}"));
        }
        if let Some(variant) = link.string("variant") {
            args.push(format!("variant: .{variant}"));
        }
        let content = if link.field("content") == &Value::Bool(true) {
            " { content }"
        } else {
            ""
        };
        writeln!(
            source,
            "component {name}({}) {{ {base}({}){content} }}",
            parameters.join(", "),
            args.join(", ")
        )
        .unwrap();
    }
    Ok(())
}

fn expand(source: &mut String) {
    if !source.contains("{{barFade") {
        return;
    }
    let mut colors = String::from("[color(.background, opacity: 0.6)");
    let mut stops = String::from("[0.0");
    for i in 0..=32 {
        let t = f64::from(i) / 32.0;
        let alpha = 0.6 * (1.0 - t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
        write!(colors, ", color(.background, opacity: {alpha:?})").unwrap();
        write!(stops, ", {:?}", 0.4 + 0.6 * t).unwrap();
    }
    colors.push(']');
    stops.push(']');
    *source = source
        .replace("{{barFadeColors}}", &colors)
        .replace("{{barFadeStops}}", &stops);
}
