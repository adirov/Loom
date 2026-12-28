use crate::arguments::{Arguments, OPTIONS};
use crate::{
    check::{Environment, Report, input_files},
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

fn named_inputs(
    requested: &Path,
    resolved: &Path,
    paths: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    let files = input_files(resolved)?;
    if resolved.is_file() {
        let shown = std::path::absolute(requested).map_err(|e| e.to_string())?;
        if shown != resolved
            && !shown.components().any(|part| part == Component::ParentDir)
            && let Some(folder) = shown.parent()
        {
            paths.extend(
                files
                    .iter()
                    .filter_map(|file| Some((file.clone(), folder.join(file.file_name()?)))),
            );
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
    requested: &Path,
    path: &Path,
    fix: bool,
    dry: bool,
    json: bool,
) -> Result<(bool, String), String> {
    let mut names = BTreeMap::new();
    let files = named_inputs(requested, path, &mut names)?;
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
    let config = parsed.runtime_environment()?;
    let env = config.env;
    let repo = config.root.as_deref();
    let words = parsed.words;
    let raw = words.first().copied().unwrap_or(".");
    if let Some(root) = repo
        && (words.is_empty() || !Path::new(raw).exists())
    {
        return repository(&env, root, words.first().copied(), fix, dry, json);
    }
    let path =
        check_path(Path::new(raw)).map_err(|_| format!("screen or path not found: {raw}"))?;
    target(&env, Path::new(raw), &path, fix, dry, json)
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
    let screens = crate::files::screens(root, true);
    if let Some(id) = id {
        let path = screens
            .get(id)
            .ok_or_else(|| format!("screen or path not found: {id}"))?;
        return target(
            env,
            path,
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
        files.extend(named_inputs(&file, &path, &mut names)?);
    }
    files.sort();
    let report = env.run_files(&files, root, fix, dry)?;
    Ok(outcome(report, &names, fix, dry, json))
}
