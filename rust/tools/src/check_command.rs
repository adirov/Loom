use crate::arguments::{Arguments, OPTIONS};
use crate::{
    check::{Environment, Report, input_files, report_path},
    docs::quote,
};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

fn check_path(path: &Path) -> std::io::Result<PathBuf> {
    if path.is_symlink()
        && path.is_file()
        && let Some(name) = path.file_name()
    {
        return Ok(path.with_file_name(".").canonicalize()?.join(name));
    }
    path.canonicalize()
}

enum Input<'a> {
    Argument(&'a Path),
    Registered(&'a Path),
}

fn named_inputs(
    input: Input<'_>,
    resolved: &Path,
    paths: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    let files = input_files(resolved)?;
    if !resolved.is_file() {
        return Ok(files);
    }
    let requested = match input {
        Input::Registered(_) if cfg!(target_os = "macos") => return Ok(files),
        Input::Argument(path) | Input::Registered(path) => path,
    };
    let absolute = std::path::absolute(requested).map_err(|e| e.to_string())?;
    let path = if absolute
        .components()
        .any(|part| part == Component::ParentDir)
    {
        resolved
    } else {
        &absolute
    };
    if (path != resolved || cfg!(target_os = "macos"))
        && let Some(folder) = path.parent()
    {
        for file in &files {
            if let Some(name) = file.file_name() {
                let shown = report_path(folder.join(name));
                if shown != *file {
                    paths.insert(file.clone(), shown);
                }
            }
        }
    }
    Ok(files)
}

fn outcome(
    mut report: Report,
    paths: &BTreeMap<PathBuf, PathBuf>,
    fix: bool,
    dry: bool,
    json: bool,
) -> (bool, String) {
    report.use_report_paths(paths);
    (
        report.ok(),
        if json {
            report.json()
        } else {
            report.text(fix, dry)
        },
    )
}

fn target(
    env: &Environment,
    input: Input<'_>,
    path: &Path,
    fix: bool,
    dry: bool,
    json: bool,
) -> Result<(bool, String), String> {
    let mut names = BTreeMap::new();
    let files = named_inputs(input, path, &mut names)?;
    let folder = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let report = env.run_files(&files, folder, fix, dry)?;
    Ok(outcome(report, &names, fix, dry, json))
}

fn check(args: &[String], json: bool) -> Result<(bool, String), String> {
    let parsed = Arguments::parse("check", args, OPTIONS, &["--fix", "--dry-run"])?;
    parsed.require("check", 0..=1)?;
    let fix = parsed.flags.contains("--fix");
    let dry = parsed.flags.contains("--dry-run");
    if dry && !fix {
        return Err("--dry-run needs --fix".into());
    }
    let mut config = parsed.runtime_environment()?;
    let id = parsed.words.first().copied();
    if id.is_none_or(|name| !Path::new(name).exists()) {
        if id.is_some() {
            config = config.discover_repository()?;
        }
        if let Some(root) = config.root.as_deref() {
            return repository(&config.env, root, id, fix, dry, json);
        }
    }
    let raw = id.unwrap_or(".");
    let path =
        check_path(Path::new(raw)).map_err(|_| format!("screen or path not found: {raw}"))?;
    target(
        &config.env,
        Input::Argument(Path::new(raw)),
        &path,
        fix,
        dry,
        json,
    )
}

pub fn run(args: &[String]) -> ExitCode {
    let json = args.iter().any(|s| s == "--json");

    match check(args, json) {
        Ok((ok, text)) => {
            println!("{text}");
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            if json {
                println!("{{\"error\":{},\"ok\":false}}", quote(&error))
            } else {
                eprintln!("{error}")
            }
            ExitCode::FAILURE
        }
    }
}

fn repository(
    env: &Environment,
    root: &Path,
    id: Option<&str>,
    fix: bool,
    dry: bool,
    json: bool,
) -> Result<(bool, String), String> {
    let screens = crate::files::matching_screens(root, true, id);
    if let Some(id) = id {
        let path = screens
            .get(id)
            .ok_or_else(|| format!("screen or path not found: {id}"))?;
        return target(
            env,
            Input::Registered(path),
            &check_path(path).map_err(|e| e.to_string())?,
            fix,
            dry,
            json,
        );
    }
    if screens.is_empty() {
        return Err(format!("no Loom screens in {}", root.display()));
    }
    let mut files = Vec::new();
    let mut names = BTreeMap::new();
    for file in screens.into_values() {
        let path = check_path(&file).map_err(|e| e.to_string())?;
        files.extend(named_inputs(Input::Registered(&file), &path, &mut names)?);
    }
    files.sort();
    let report = env.run_files(&files, root, fix, dry)?;
    Ok(outcome(report, &names, fix, dry, json))
}
